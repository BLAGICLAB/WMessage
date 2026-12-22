// ChatPanel 子模块：计划面板的状态源。
//
// 两条口径缺一不可：
// - `bot-plan` 事件是变化流（实时订阅与回放补齐共用同一批处理器，写进
//   planStore）；
// - `bot_plan_state` 命令是当前快照——面板晚挂载（开面板之前计划就更新过）
//   会错过事件那一条，所以挂载 / 切会话时用命令拉一次；
// 两条都比 updatedAt，旧的不许盖新的（判据单源，在 planStore 里）。
//
// 状态放模块级 store 而不放组件 state：浮层是条件挂载的，状态放组件里，
// 关着时发生的更新没人收，且实时与回放两条来路会各写各的。
//
// 「状态可能已过期」由 turnStartedAt 判：本轮开始之后模型没再更新过计划，
// 面板上的 in_progress 就不该继续冒充实时状态——进度是模型自报，模型不报
// 就不等于没在做。

import { useEffect, useRef, useSyncExternalStore } from "react";
import { invoke } from "@tauri-apps/api/core";
import * as planStore from "./planStore";
import type { PlanView } from "./planStore";
import { handleCommandError } from "../../lib/errorHandler";
import { useTauriListen } from "../../lib/useTauriListen";

/** 订阅回调（模块级，引用稳定）：store 变了就通知 React，不反复重订阅 */
function subscribeStore(cb: () => void): () => void {
  return planStore.subscribePlans(() => cb());
}

/** 本会话当前计划 + 「可能已过期」标记 */
export function usePlanState(sessionId: string | null) {
  // 计划状态在模块级 store 里（外部系统）：用 useSyncExternalStore 读它，
  // 不在 effect 里同步 setState 派生渲染值。按会话归位，别的会话的计划
  // 天然不会显示（切会话不闪旧数据）。
  const plan = useSyncExternalStore(
    subscribeStore,
    () => (sessionId ? (planStore.planOf(sessionId) ?? null) : null),
  );

  // 当前快照：命令是状态源，事件是变化流——面板晚挂载会错过事件那一条
  useEffect(() => {
    if (!sessionId) return;
    let alive = true;
    invoke<PlanView | null>("bot_plan_state", { sessionId })
      .then((v) => {
        if (!alive) return;
        planStore.applySnapshot(sessionId, v ?? null);
      })
      .catch(() => {
        // 取不到就当没有计划：面板不编一份空清单出来
        if (alive) planStore.applySnapshot(sessionId, null);
      });
    return () => {
      alive = false;
    };
  }, [sessionId]);

  // 回合开始重拉快照：turnStartedAt 只有后端知道（stream_log::run_started_at）。
  // 不订这个事件、面板又一直开着时，下一轮没调 update_plan 的会话拿不到新起点，
  // 「本轮尚未更新」就永远不出现——只有关掉重开才刷新。
  const sidRef = useRef(sessionId);
  useEffect(() => {
    sidRef.current = sessionId;
  }, [sessionId]);
  const lastStartedRef = useRef<number | null>(null);
  useTauriListen<{
    status?: string;
    sessionId?: string | null;
    startedAt?: number | null;
  }>("bot-turn-status", (p) => {
    const sid = sidRef.current;
    if (!sid || p?.sessionId !== sid || p?.status !== "running") return;
    const started = p?.startedAt ?? null;
    if (started != null && lastStartedRef.current === started) return;
    lastStartedRef.current = started;
    invoke<PlanView | null>("bot_plan_state", { sessionId: sid })
      .then((v) => {
        if (v) planStore.applySnapshot(sid, v);
      })
      .catch((e) => {
        // 刷新失败保留现有快照：下一回合开始会再拉，此处只留诊断日志
        handleCommandError(e, "bot_plan_state", { silent: true });
      });
  });

  const stale =
    !!plan &&
    plan.turnStartedAt != null &&
    plan.updatedAt < plan.turnStartedAt;
  return { plan, stale };
}
