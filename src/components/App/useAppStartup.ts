import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import {
  isPermissionGranted,
  requestPermission,
} from "@tauri-apps/plugin-notification";
import { applyBubbleStyle, getBubbleStyle } from "../../bubbleStyle";
import { handleCommandError } from "../../lib/errorHandler";
import { migrateGraphLooseness } from "../../lib/graphPrefs";
import {
  applyArchiveRule,
  loadArchiveDaysFromConfig,
} from "../../lib/archiveRule";
import { unlistenSafe } from "../../lib/useTauriListen";
import { loadTasksFromDb, sortByOrder, upsertTasks } from "../../storage";
import type { Task } from "../../types";
import { applyTodayRule } from "./taskRules";

/** 应用启动型副作用：机器人开关、归档补标、外观/图谱偏好、通知授权、首屏任务加载。 */
export function useAppStartup(args: {
  tasks: Task[];
  tasksRef: { current: Task[] };
  setTasks: (value: Task[] | ((prev: Task[]) => Task[])) => void;
}): { botOn: boolean } {
  const { tasks, tasksRef, setTasks } = args;
  // 机器人总开关（设置页 bot_set_enabled 后广播 bot-changed）。
  // ChatPanel 未开启时跳过全部对外 invoke，聊天页不给用户一个必然报错的界面。
  const [botOn, setBotOn] = useState(false);
  useEffect(() => {
    let cancelled = false;
    invoke<boolean>("bot_get_enabled")
      .then((v) => {
        if (!cancelled) setBotOn(v);
      })
      .catch((e) => console.error("bot_get_enabled 失败:", e));
    const un = listen<boolean>("bot-changed", (e) => setBotOn(e.payload));
    return () => {
      cancelled = true;
      unlistenSafe(un);
    };
  }, []);

  // 归档自动打标（任务图谱设计 §2）：观测「已加载任务从未归档 → 归档且无标签」
  // 转变，fire-and-forget 调后端一次性 LLM 打标；失败仅留 console 痕迹。
  // 首屏（prev 为 null）不触发——防启动时对历史归档卡批量调用；「prev 有该行」
  // 同时挡住导入场景（导入的归档卡带着别人的标签体系进来，不代打）
  const prevTasksForTagRef = useRef<Task[] | null>(null);
  useEffect(() => {
    const prev = prevTasksForTagRef.current;
    prevTasksForTagRef.current = tasks;
    if (!prev || prev.length === 0) return;
    const prevMap = new Map(prev.map((t) => [t.id, t]));
    for (const t of tasks) {
      const p = prevMap.get(t.id);
      if (!p) continue;
      if (!t.archived || p.archived) continue;
      if (t.column !== "done" || t.deletedAt || t.ownerId) continue;
      if (t.tags && t.tags.length > 0) continue;
      invoke("task_autotag", { id: t.id }).catch((e) =>
        console.error("[task_autotag] failed", t.id, e),
      );
    }
  }, [tasks]);

  // 聊天气泡外观：启动应用（单窗口，无跨页同步面；设置页改动即时落 DOM）
  useEffect(() => {
    applyBubbleStyle(getBubbleStyle());
  }, []);

  // 图谱偏好搬迁：旧档位键写进新键（写成了才删旧键）。
  // 放在启动时做，而不是塞进读函数——偏好是在渲染期读的，
  // 读函数里写 localStorage 是渲染副作用
  useEffect(() => {
    migrateGraphLooseness();
  }, []);

  // 系统通知权限（任务卡截止提醒由 Rust 侧 due_notify 经 tauri-plugin-notification 发送）。
  // 平台差异：macOS 必须显式授权（UNUserNotificationCenter），未授权时通知静默失败，
  // 且未签名/开发构建可能不弹横幅（系统限制）；Windows 的 toast 无需此授权流程
  // （requestPermission 直接 granted），但会被「专注助手/勿扰」抑制、数秒后自动收入
  // 通知中心——两平台系统行为差异，代码层面统一走插件 API。
  useEffect(() => {
    (async () => {
      try {
        if (!(await isPermissionGranted())) {
          const perm = await requestPermission();
          // 未授权 = 提醒/截止通知会静默失败——转服务告警让用户知道为什么
          //（此前只留 console 痕迹，用户以为功能坏了）；告警失败再回退 console
          if (perm !== "granted") {
            await invoke("frontend_service_alert", {
              title: "系统通知未授权",
              body: "提醒与任务截止通知将静默失败。请在系统设置 → 通知里允许本应用，重启应用后生效。",
            });
          }
        }
      } catch (e) {
        // 授权流程失败只留 console 痕迹：通知是增强功能，不打扰主流程
        console.error("[notify] requestPermission failed", e);
      }
    })();
  }, []);

  // 初始加载：SQLite（旧 data.json 的迁移在 Rust 侧）
  useEffect(() => {
    (async () => {
      try {
        // 归档天数先于首套规则到位：首屏就按配置阈值归档，而不是先按默认 7 打错标
        await loadArchiveDaysFromConfig();
        const res = await loadTasksFromDb();
        if (!res.ok) {
          // 读失败 ≠ 空库：保持内存空数组并明确告警，不往任何库里写
          // recoverable=true 时 handleCommandError 会弹 confirm 提供「重试」（重载重新加载）
          handleCommandError(res.error, "db_load", {
            onRetry: () => window.location.reload(),
          });
          return;
        }
        const list = res.tasks;
        // 空库就是空库：不注入任何数据。空库也可能是**读到了错误的库**（数据目录
        // 解析漂移 / 便携目录劫持），往里写的东西用户无从分辨「我的任务卡呢」
        let next = applyArchiveRule(applyTodayRule(list));
        // 老数据补 order / updatedAt（updatedAt 缺失视为最旧 0），一次性落盘
        if (
          next.some((t) => t.order === undefined || t.updatedAt === undefined)
        ) {
          next = next.map((t, i) => ({
            ...t,
            order: t.order ?? i,
            updatedAt: t.updatedAt ?? 0,
          }));
          await upsertTasks(next);
        }
        next = sortByOrder(next);
        tasksRef.current = next;
        setTasks(next);
      } catch (e) {
        // 初始化失败不静默：setTasks 没跑到 → 界面停在空列表，用户会误判成
        // 「任务卡全没了」而去做不可逆操作（导入/覆盖）。报错 + 重载重试。
        handleCommandError(e, "init load", {
          onRetry: () => window.location.reload(),
        });
      }
    })();
  }, [setTasks, tasksRef]);

  return { botOn };
}
