import { useCallback, useEffect } from "react";
import { invoke } from "@tauri-apps/api/core";
import { emit, listen } from "@tauri-apps/api/event";
import { open, save } from "@tauri-apps/plugin-dialog";
import { isDueToday } from "../../format";
import { applyArchiveRule } from "../../lib/archiveRule";
import { handleCommandError } from "../../lib/errorHandler";
import { isBackendPersisted, KNOWN_SOURCES } from "../../lib/mutationOrigin";
import { unlistenSafe } from "../../lib/useTauriListen";
import { useAppMessage, useConfirm } from "../../lib/useConfirm";
import {
  deleteTaskRows,
  diffTaskRows,
  exportTasksToFile,
  exportWorkspaceToFile,
  importTasksFromFile,
  importWorkspaceFromFile,
  loadTasksFromDb,
  sortByOrder,
  taskEq,
  upsertTasks,
} from "../../storage";
import type { ColumnId, Task } from "../../types";
import { dayKey } from "../HomePage/homeData";
import { applyTodayRule } from "./taskRules";
import type { EditorState, TasksUpdatedPayload } from "./types";

/** 任务动作层：串行落盘队列、后端行级变更合并、导入导出、定向读写与删除。
 *  `mutating` 链由调用方按模块级单例传入（不能在每个实例里各自新建）。 */
export function useTaskActions(args: {
  mutating: { chain: Promise<void> };
  tasksRef: { current: Task[] };
  setTasks: (value: Task[] | ((prev: Task[]) => Task[])) => void;
  setEditor: (
    value:
      | EditorState
      | null
      | ((prev: EditorState | null) => EditorState | null),
  ) => void;
  openEditor: (id: string, autoFocus: boolean, isNew?: boolean) => void;
}) {
  const { mutating, tasksRef, setTasks, setEditor, openEditor } = args;
  const confirm = useConfirm();
  const info = useAppMessage();

  // 验证修复：mutate 串行化（并发保护）。
  // 修法：mutating 链已抬到模块作用域；此处只保留 mutate 闭包，
  //   闭包每 render 新建但读到的 mutating 引用恒为模块同一对象 → 链跨 render 衔接。
  // 验证限于：机制与顺序（并发场景无确定性回归测试）。
  const mutate = useCallback((fn: (prev: Task[]) => Task[]) => {
    const p = mutating.chain.then(async () => {
      const prev = tasksRef.current;
      const next = fn(prev);
      // 打最后修改时间戳（合并导入按此比较同 id 取舍）；
      // 纯排序变更保留原 updatedAt（diffTaskRows 内部判定）
      const { upserts, deletes } = diffTaskRows(prev, next, Date.now());
      // 先落盘再广播：收到 tasks-changed 的读取方必须读到已提交的快照
      await upsertTasks(upserts);
      try {
        await deleteTaskRows(deletes);
      } catch (e) {
        // delete 失败不阻断 UI 更新与广播（与 tasks-updated #18=B 同 rationale）：
        // 失败行仍留在库中，下次 db_load 自愈回来
        console.error("[mutate] deleteTaskRows failed", e);
      }
      // 快照必须存「已落库」的行：diffTaskRows 给变更行打了新 updatedAt（= DB 真值），
      // next 里还是旧值——不换的话同一行第二次整行写的基线必落后于库，
      // RMW 守卫拒写（生成子任务卡 → × 实测复现的写冲突根因）
      const stamped = new Map(upserts.map((u) => [u.id, u]));
      const persisted = next.map((t) => stamped.get(t.id) ?? t);
      tasksRef.current = persisted;
      setTasks(persisted);
      if (upserts.length || deletes.length) {
        try {
          await emit("tasks-changed");
        } catch (e) {
          console.error("emit tasks-changed failed", e);
        }
      }
    });
    // 推进链；then 空 catch 避免 unhandled rejection 阻塞后续
    mutating.chain = p.then(
      () => undefined,
      () => undefined,
    );
    return p;
  }, [mutating, setTasks, tasksRef]);

  // mutate 的 fire-and-forget 入口：失败时 mutate 抛错（见上），这里终止 promise 链——
  // 错误已经由 storage 层 alert 提示用户，call site 只留 console 痕迹，
  // 避免 unhandled rejection 噪音
  const mutateFire = useCallback((fn: (prev: Task[]) => Task[]) => {
    void mutate(fn).catch((e) => console.error("[mutate] persist failed", e));
  }, [mutate]);

  // 后端（bot / api / migration）行级变更（tasks-updated：{upserts, deletes}），
  // 主窗口统一落盘后广播（单写者架构）
  useEffect(() => {
    // 事件处理串行化——原先 async 监听器内有多个 await 让出点，
    // 连续两个事件（bot 一轮多工具调用）都从同一个旧 tasksRef 出发合并、后完成者
    // 整体覆盖，先处理的事件在主窗口 state 里丢失（DB 不受影响）。Promise 链排队，逐个处理。
    // 单个事件失败 catch 住不阻断后续队列。
    const handle = async (payload: TasksUpdatedPayload) => {
      const upserts = payload?.upserts ?? [];
      const deletes = payload?.deletes ?? [];
      if (!upserts.length && !deletes.length) return;
      // source = Bot/Api/Migration：已由后端线程落盘（mutation.rs MutationOrigin 协议，
      // bot/tools.rs + api_handlers/commands.rs 实发），这里只合并 UI 状态，不回写，
      // 否则主窗口的异步回写会用旧事件快照覆盖后端的新写入（归档/软删被回滚）。
      // 非法 source（协议外字符串）：WARN 观测 + 按未落盘处理（宁可多写不丢数据）
      const source = payload?.source;
      const persisted = isBackendPersisted(source);
      if (source !== undefined && !KNOWN_SOURCES.has(source)) {
        console.warn(
          `[tasks-updated] unknown source: ${String(source)}，按未落盘处理`,
        );
      }
      if (!persisted) {
        // await 落盘完成后再合并/广播，避免其他读取方读到未提交快照
        await upsertTasks(upserts);
        try {
          await deleteTaskRows(deletes);
        } catch (e) {
          // delete 失败不阻断合并广播：行已从内存 map 移除（UI 消失）
          // 但库中仍在——下次 db_load 会重新出现，后续事件自愈；storage 层已 alert
          console.error("[tasks-updated] deleteTaskRows failed", e);
        }
      }
      // 合并 + 套规则（在 setTasks 之外基于 tasksRef 计算，保证 updater 纯净）
      const map = new Map(tasksRef.current.map((t) => [t.id, t]));
      upserts.forEach((t) => map.set(t.id, t));
      deletes.forEach((id) => map.delete(id));
      const merged = sortByOrder([...map.values()]);
      const next = applyArchiveRule(applyTodayRule(merged));
      // 规则改动（今日归位/超时归档）也要落盘——
      // 否则只改内存，重启后读 db 又回到原始数据，三端长期不一致
      const mergedMap = new Map(merged.map((t) => [t.id, t]));
      const ruleChanged = next.filter((t) => !taskEq(mergedMap.get(t.id)!, t));
      if (ruleChanged.length) {
        const now = Date.now();
        ruleChanged.forEach((t) => {
          // RMW 基线 = 规则改动前的合并快照 updatedAt
          t.expectedUpdatedAt = mergedMap.get(t.id)?.updatedAt;
          t.updatedAt = now;
        });
        await upsertTasks(ruleChanged);
        // 观测行（py_audit 是 Rust 内部函数、未暴露为前端命令，前端用 console 同格式记录）
        console.info(
          `[tasks-updated] merge_tasks | ${ruleChanged.length} changed`,
        );
      }
      tasksRef.current = next;
      setTasks(next);
      try {
        await emit("tasks-changed");
      } catch (err) {
        console.error("emit tasks-changed failed", err);
      }
    };
    const unlisten = listen<TasksUpdatedPayload>("tasks-updated", (e) => {
      // SYNC-1：并入全局 mutating.chain（与 UI mutate/每分钟规则定时器同一条串行链）。
      // 原先独立局部 queue 与 mutate 链互不感知：handle 的 await 让出窗口内，
      // UI 写从另一条链读到旧 tasksRef，merge 落盘后该写基线过期 →
      // db_upsert RMW 守卫拒写 →「写冲突」弹窗（实测：主窗完成列取消✅）。
      // 合并后「读快照→落盘→更新 tasksRef」全窗口严格串行。单事件失败
      // catch 住不阻断后续（落盘冲突靠下次事件/db_load 自愈）。
      mutating.chain = mutating.chain
        .then(() => handle(e.payload ?? {}))
        .catch((err) => {
          console.error("[tasks-updated] handler failed", err);
        });
    });
    return () => {
      unlistenSafe(unlisten);
    };
  }, [mutating, setTasks, tasksRef]);

  // 每分钟重套今日规则 + 归档规则：覆盖跨零点归位、完成超时归档（diff 后行级落盘）
  useEffect(() => {
    const id = setInterval(
      () => mutateFire((prev) => applyArchiveRule(applyTodayRule(prev))),
      60_000,
    );
    return () => clearInterval(id);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const addTask = useCallback(() => {
    const id = crypto.randomUUID();
    // 落盘完成后才开浮窗：浮窗按 tasks 快照解析任务，先开窗会撞「任务未入列」空窗
    void mutate((prev) => {
      const max = prev.reduce((m, t) => Math.max(m, t.order ?? 0), 0);
      return [...prev, { id, title: "新任务", column: "todo", order: max + 1 }];
    }).then(
      () => openEditor(id, true, true),
      (e) => console.error("[mutate] persist failed", e),
    );
  }, [mutate, openEditor]);

  // 子任务行 ×：删行；若该行已生成子任务卡，两边解除关联（parentId 清空）但
  // 保留子卡（退化为普通卡）。同一 mutate 原子提交，删行/解关联不会半截落库
  const deleteSubtaskRow = (motherId: string, subId: string) => {
    mutateFire((prev) => {
      const childId = prev
        .find((t) => t.id === motherId)
        ?.subtasks?.find((s) => s.id === subId)?.taskId;
      return prev.map((t) => {
        if (t.id === motherId) {
          return {
            ...t,
            subtasks: (t.subtasks ?? []).filter((s) => s.id !== subId),
          };
        }
        if (childId && t.id === childId) {
          return { ...t, parentId: null };
        }
        return t;
      });
    });
  };

  // 子任务行一键生成子任务卡：新卡进待办（todo）带 parentId 指回母卡；
  // 同一 mutate 内原子回写子任务行的 taskId（行上 ↗ 标记），写失败整批不落
  const createSubtaskCard = (motherId: string, subId: string, title: string) => {
    const childId = crypto.randomUUID();
    mutateFire((prev) => {
      const max = prev.reduce((m, t) => Math.max(m, t.order ?? 0), 0);
      const child: Task = {
        id: childId,
        title,
        column: "todo",
        order: max + 1,
        parentId: motherId,
      };
      return [
        ...prev.map((t) =>
          t.id === motherId
            ? {
                ...t,
                subtasks: (t.subtasks ?? []).map((s) =>
                  s.id === subId ? { ...s, taskId: childId } : s,
                ),
              }
            : t,
        ),
        child,
      ];
    });
  };

  // 导入导出四胞胎（任务/工作区 × 导出/导入）同形：save/open JSON 对话框 →
  // 传输（返回条数）→ 成功提示 → 失败可重试。差异全部参数化；导入侧的
  // 落库/刷新动作并进 transfer（任务=重读全量套规则广播；工作区=广播
  // workspace-changed 让子视图自刷）。
  const jsonTransfer = (opts: {
    kind: "export" | "import";
    /** 默认文件名词干（导出对话框，自动拼本地日期后缀） */
    stem: string;
    /** 路径 → 条数 */
    transfer: (path: string) => Promise<number>;
    done: (count: number) => void;
    /** handleCommandError 命令名（错误弹窗标签 + 重试） */
    label: string;
  }) => {
    const run = async () => {
      try {
        if (opts.kind === "export") {
          const path = await save({
            defaultPath: `${opts.stem}-${dayKey(new Date())}.json`,
            filters: [{ name: "JSON", extensions: ["json"] }],
          });
          if (!path) return; // 用户取消
          opts.done(await opts.transfer(path));
        } else {
          const selected = await open({
            multiple: false,
            directory: false,
            filters: [{ name: "JSON", extensions: ["json"] }],
          });
          if (typeof selected !== "string") return; // 用户取消
          opts.done(await opts.transfer(selected));
        }
      } catch (e) {
        handleCommandError(e, opts.label, { onRetry: () => void run() });
      }
    };
    return run();
  };

  // 导出任务数据：全量任务卡（含归档、回收站）写 JSON 文件
  const exportTasks = () =>
    jsonTransfer({
      kind: "export",
      stem: "wmessage-tasks",
      transfer: exportTasksToFile,
      done: (count) => void info(`导出完成：共 ${count} 条任务卡`),
      label: "tasks_export",
    });

  // 导入任务数据：JSON 文件按 id 合并，同 id 保留更晚修改；导入后重读全量 + 套规则 + 广播
  const importTasks = () =>
    jsonTransfer({
      kind: "import",
      stem: "wmessage-tasks",
      transfer: async (path) => {
        const merged = await importTasksFromFile(path);
        await reloadTasks();
        return merged;
      },
      done: (count) => void info(`导入完成：本次写入 ${count} 条任务卡`),
      label: "tasks_import",
    });

  // 重读全量任务：套规则 → 排序 → 更新状态 → 广播。
  // 主体并入全局 mutating.chain（SYNC-1 同款）：reload 完成时若链上恰有在途
  // mutate 停在 await 窗口，那条 mutate 恢复后会拿导入前的旧基线无条件回写
  // tasksRef——弹出「导入完成 N 条」界面却没有新卡。
  const reloadTasks = async () => {
    const run = async () => {
      const res = await loadTasksFromDb();
      if (!res.ok) throw res.error;
      const next = applyArchiveRule(applyTodayRule(sortByOrder(res.tasks)));
      tasksRef.current = next;
      setTasks(next);
      emit("tasks-changed").catch(() => {});
    };
    const p = mutating.chain.then(run);
    // 链推进沿用 mutate 的双分支写法：失败不把 rejection 留在链上毒化后续
    mutating.chain = p.then(
      () => undefined,
      () => undefined,
    );
    await p;
  };

  // 导出工作区链接：全量 WorkspaceItem 写 JSON 文件（与任务数据管理风格一致；workspace 数据独立存于 workspace_items 表）
  const exportWorkspace = () =>
    jsonTransfer({
      kind: "export",
      stem: "wmessage-workspace",
      transfer: exportWorkspaceToFile,
      done: (count) => void info(`导出完成：共 ${count} 个工作区条目`),
      label: "workspace_export",
    });

  // 导入工作区链接：JSON 文件按 id 合并，同 id 保留更晚修改；导入后广播（App.tsx 不持 workspace 顶层 state，子组件 WorkspaceView 自管）
  const importWorkspace = () =>
    jsonTransfer({
      kind: "import",
      stem: "wmessage-workspace",
      transfer: async (path) => {
        const merged = await importWorkspaceFromFile(path);
        emit("workspace-changed").catch(() => {});
        return merged;
      },
      done: (count) => void info(`导入完成：本次写入 ${count} 个工作区条目`),
      label: "workspace_import",
    });

  // TP-1：✅ 状态切换走服务端定向命令——服务端同一把 DB 写锁内读现值打基线写库，
  // 前端快照不参与，规则定时器/迁移/实例重启并发不再触发写冲突弹窗
  const setTaskColumn = async (taskId: string, col: ColumnId) => {
    try {
      const row = await invoke<Task>("task_set_column", { id: taskId, col });
      applyRemoteRows([row]);
    } catch (e) {
      handleCommandError(e, "切换任务状态");
    }
  };

  // 远端行合并进本地快照（与 tasks-updated 合并同规则；本地不回写）
  const applyRemoteRows = (rows: Task[]) => {
    const map = new Map(tasksRef.current.map((t) => [t.id, t]));
    rows.forEach((t) => map.set(t.id, t));
    const next = applyArchiveRule(
      applyTodayRule(sortByOrder([...map.values()])),
    );
    tasksRef.current = next;
    setTasks(next);
  };

  // TP-2：单任务定向补丁——undefined 归一为 null（JSON 序列化丢 undefined 键，
  // 不归一则「清空」语义静默丢失）；服务端同锁内读现值打基线，前端快照不参与
  const patchTask = async (taskId: string, patch: Partial<Task>) => {
    const normalized = Object.fromEntries(
      Object.entries(patch).map(([k, v]) => [k, v === undefined ? null : v]),
    );
    try {
      const row = await invoke<Task>("task_patch", {
        id: taskId,
        patch: normalized,
      });
      if (row) applyRemoteRows([row]);
    } catch (e) {
      handleCommandError(e, "更新任务");
    }
  };

  const updateTask = (taskId: string, patch: Partial<Task>) => {
    // due 设为今天且当前在待办 → 同一补丁内立即套用今日规则
    const p: Partial<Task> = { ...patch };
    if ("due" in patch && patch.due && isDueToday(patch.due)) {
      const cur = tasksRef.current.find((t) => t.id === taskId);
      if (cur && cur.column === "todo") p.column = "doing";
    }
    void patchTask(taskId, p);
  };

  // 软删除：进回收站
  // 软删只写 deletedAt：排期（planStart/planEnd）是周网格里的「位置」，不是到点触发器
  // ——旧的 tasks.schedule / sched_last 列早已退役，定时作业走独立的 scheduled_jobs 表，
  // 回收站里的卡不会被任何定时器读到。位置留着：软删是可逆的，恢复时原样回到网格。
  // 有子任务卡时先询问：一并软删 or 仅删母卡（子卡保留，parentId 悬挂不清理——
  // 母卡从回收站恢复后关联仍成立）
  const deleteTask = async (taskId: string) => {
    const children = tasksRef.current.filter(
      (t) => t.parentId === taskId && !t.deletedAt,
    );
    let deleteIds = [taskId];
    if (children.length > 0) {
      const withChildren = await confirm({
        title: "删除任务卡",
        message: `任务卡「${
          tasksRef.current.find((t) => t.id === taskId)?.title ?? ""
        }」有 ${children.length} 张子任务卡，是否一并移入回收站？`,
        okLabel: "一并删除子卡",
        cancelLabel: "仅删母卡",
      });
      if (withChildren) deleteIds = deleteIds.concat(children.map((c) => c.id));
    }
    const now = Date.now();
    deleteIds.forEach((id) => {
      void patchTask(id, {
        deletedAt: now,
      });
    });
    // 删的是正在编辑的任务 → 浮窗跟着关（走退场动画）
    setEditor((cur) =>
      cur && deleteIds.includes(cur.id) ? { ...cur, closing: true } : cur,
    );
  };

  // 彻底删除（回收站，逐卡删除）
  const hardDeleteTask = (taskId: string) => {
    mutateFire((prev) => prev.filter((t) => t.id !== taskId));
  };

  return {
    mutateFire,
    addTask,
    deleteSubtaskRow,
    createSubtaskCard,
    exportTasks,
    importTasks,
    exportWorkspace,
    importWorkspace,
    setTaskColumn,
    patchTask,
    updateTask,
    deleteTask,
    hardDeleteTask,
  };
}
