import { useEffect, useReducer, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { useTauriListen } from "../../lib/useTauriListen";
import {
  INITIAL_VC_PILL_STATE,
  confirmRequiredAction,
  normalizeAskResolvedAction,
  vcPillReducer,
  type VcConfirmWire,
  type VcPhasePayload,
} from "./vcPillReducer";

export * from "./vcPillReducer";

const HANDSHAKE_TIMEOUT_MS = 8000;
/** 完成后自动收起延迟（毫秒） */
const VC_AUTO_COLLAPSE_MS = 3000;
/** 鼠标抢占暂停卡 30 秒无操作自动回待命（免提保持聆听） */
const VC_PAUSED_AUTO_DISMISS_MS = 30000;

type HotkeyHint = { display: string; registered: boolean; error: string | null };

function isHotkeyHint(v: unknown): v is HotkeyHint {
  return (
    !!v &&
    typeof v === "object" &&
    typeof (v as { display?: unknown }).display === "string"
  );
}

function normalizeHotkey(v: unknown): HotkeyHint | null {
  if (!isHotkeyHint(v)) return null;
  const raw = v as { registered?: unknown; error?: unknown };
  return {
    display: v.display,
    registered: raw.registered === true,
    error: typeof raw.error === "string" ? raw.error : null,
  };
}

/** 浮窗状态：事件 reducer + 后端事件订阅 + 8 秒握手超时 + 当前热键展示 + 实时电平与自动收起 */
export function useVcPillState() {
  const [state, dispatch] = useReducer(vcPillReducer, INITIAL_VC_PILL_STATE);
  const [hotkey, setHotkey] = useState<HotkeyHint | null>(null);
  const [level, setLevel] = useState(0);
  const [autoCollapse, setAutoCollapse] = useState(false);
  const idle = state.phase === "idle";

  // 挂载读取自动收起设置（错误按默认关处理，不让浮窗意外消失）
  useEffect(() => {
    let cancelled = false;
    invoke<unknown>("vc_auto_collapse_get")
      .then((v) => {
        if (!cancelled && typeof v === "boolean") setAutoCollapse(v);
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, []);

  // 挂载对齐内核状态（事件是主通道，命令是兜底）
  useEffect(() => {
    let cancelled = false;
    invoke<VcPhasePayload>("vc_state")
      .then((s) => {
        if (!cancelled && s && typeof s === "object" && "phase" in s) {
          dispatch({ type: "snapshot_phase", payload: s });
        }
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, []);

  // 挂载恢复免提会话状态（后台不跨重启保留，重启后快照必为 handsFree=false）
  useEffect(() => {
    let cancelled = false;
    invoke<unknown>("vc_session_state")
      .then((raw) => {
        if (cancelled || !raw || typeof raw !== "object") return;
        const snap = raw as {
          phase?: unknown;
          code?: unknown;
          message?: unknown;
          handsFree?: unknown;
        };
        const handsFree = snap.handsFree === true;
        if (handsFree) {
          dispatch({ type: "session", active: true, handsFree: true });
        }
        const phase = snap.phase;
        if (phase === "error") {
          if (typeof snap.code === "string" && typeof snap.message === "string") {
            dispatch({
              type: "snapshot_phase",
              payload: {
                phase: "error",
                code: snap.code,
                message: snap.message,
              },
            });
          }
        } else if (phase === "recording" || phase === "finalizing") {
          dispatch({ type: "snapshot_phase", payload: { phase } });
        }
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, []);

  // 待命提示里的热键文案与注册状态：空闲时刷新一次（改键后回到待命即可见）
  useEffect(() => {
    if (!idle) return;
    let cancelled = false;
    invoke<unknown>("vc_hotkey_get")
      .then((info) => {
        if (cancelled) return;
        const next = normalizeHotkey(info);
        if (next) setHotkey(next);
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, [idle]);

  useTauriListen<VcPhasePayload>("vc-state", (payload) => {
    if (payload && typeof payload.phase === "string") {
      // 阶段切换时清掉上一轮电平，新录音从 0 起步
      setLevel(0);
      dispatch({ type: "vc_phase", payload });
    }
  });
  useTauriListen<{ level?: unknown }>("vc-level", (payload) => {
    const raw = payload?.level;
    if (typeof raw !== "number" || !Number.isFinite(raw)) return;
    setLevel(Math.max(0, Math.min(1, raw)));
  });
  useTauriListen<{ enabled?: unknown }>("vc-auto-collapse", (payload) => {
    if (payload && typeof payload.enabled === "boolean") {
      setAutoCollapse(payload.enabled);
    }
  });
  useTauriListen<unknown>("vc-stop-requested", () => {
    dispatch({ type: "stop_requested" });
  });
  useTauriListen<{
    active?: unknown;
    handsFree?: unknown;
    notice?: unknown;
  }>("vc-session", (p) => {
    if (!p || typeof p !== "object") return;
    dispatch({
      type: "session",
      active: p.active === true,
      handsFree: p.handsFree === true,
      notice: typeof p.notice === "string" ? p.notice : null,
    });
  });
  useTauriListen<{ reason?: unknown; turnId?: unknown }>("vc-paused", (p) => {
    if (!p || typeof p !== "object") return;
    dispatch({
      type: "paused",
      reason: typeof p.reason === "string" ? p.reason : null,
      turnId: typeof p.turnId === "string" ? p.turnId : null,
    });
  });
  useTauriListen<{ interruptedTurnId?: unknown; utteranceId?: unknown }>(
    "vc-barge-in",
    (p) => {
      if (!p || typeof p !== "object") return;
      dispatch({
        type: "barge_in",
        interruptedTurnId:
          typeof p.interruptedTurnId === "string"
            ? p.interruptedTurnId
            : null,
        utteranceId: typeof p.utteranceId === "string" ? p.utteranceId : null,
      });
    },
  );
  useTauriListen<VcConfirmWire>("vc-confirm", (p) => {
    const action = confirmRequiredAction(p);
    if (action) dispatch(action);
  });
  useTauriListen<{ id?: unknown }>("vc-confirm-resolved", (p) => {
    if (p && typeof p.id === "string") {
      dispatch({ type: "confirm_resolved", id: p.id });
    }
  });
  // 进入语音回合后重查在途语音确认（事件丢失/浮窗重载兜底）；主窗口
  // bot_pending_confirms 已按宿主分流，不会拿走或拒掉语音确认
  const workingSession = state.phase === "working" ? state.sessionId : null;
  useEffect(() => {
    if (!workingSession) return;
    let cancelled = false;
    invoke<unknown[]>("vc_pending_confirms")
      .then((rows) => {
        if (cancelled || !Array.isArray(rows)) return;
        for (const row of rows) {
          if (!row || typeof row !== "object") continue;
          const remaining = (row as { remainingSecs?: unknown }).remainingSecs;
          if (typeof remaining === "number" && remaining <= 0) continue;
          const action = confirmRequiredAction(row);
          if (action) dispatch(action);
        }
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, [workingSession]);
  useTauriListen<{
    sessionId?: unknown;
    voiceTurnId?: unknown;
    detail?: unknown;
  }>("vc-vision-fallback", (p) => {
    if (p && typeof p.sessionId === "string") {
      dispatch({
        type: "vision_fallback",
        sessionId: p.sessionId,
        voiceTurnId: typeof p.voiceTurnId === "string" ? p.voiceTurnId : null,
        detail: typeof p.detail === "string" ? p.detail : null,
      });
    }
  });
  // 临时字仅视觉反馈：只在录音态按句/序号栅栏写入 reducer
  useTauriListen<{ utteranceId?: unknown; seq?: unknown; text?: unknown }>(
    "vc-partial",
    (p) => {
      if (
        p &&
        typeof p.utteranceId === "string" &&
        typeof p.seq === "number" &&
        Number.isFinite(p.seq) &&
        typeof p.text === "string"
      ) {
        dispatch({
          type: "partial",
          utteranceId: p.utteranceId,
          seq: p.seq,
          text: p.text,
        });
      }
    },
  );
  useTauriListen<{ turnId?: unknown; text?: unknown }>(
    "vc-transcript-ready",
    (p) => {
      if (p && typeof p.turnId === "string" && typeof p.text === "string") {
        dispatch({ type: "transcript", turnId: p.turnId, text: p.text });
      }
    },
  );
  useTauriListen<{
    turnId?: unknown;
    sessionId?: unknown;
    text?: unknown;
  }>("vc-turn-accepted", (p) => {
    if (
      p &&
      typeof p.turnId === "string" &&
      typeof p.sessionId === "string"
    ) {
      dispatch({
        type: "turn_accepted",
        turnId: p.turnId,
        sessionId: p.sessionId,
        text: typeof p.text === "string" ? p.text : "",
      });
    }
  });
  useTauriListen<{
    turnId?: unknown;
    reason?: unknown;
    message?: unknown;
    sessionId?: unknown;
  }>("vc-turn-rejected", (p) => {
    if (p && typeof p.turnId === "string" && typeof p.message === "string") {
      dispatch({
        type: "turn_rejected",
        turnId: p.turnId,
        reason: typeof p.reason === "string" ? p.reason : "rejected",
        message: p.message,
        sessionId: typeof p.sessionId === "string" ? p.sessionId : null,
      });
    }
  });
  useTauriListen<{ turnId?: unknown; message?: unknown }>(
    "vc-turn-failed",
    (p) => {
      if (p && typeof p.turnId === "string" && typeof p.message === "string") {
        dispatch({
          type: "turn_failed",
          turnId: p.turnId,
          message: p.message,
        });
      }
    },
  );
  useTauriListen<{
    sessionId?: unknown;
    seq?: unknown;
    voiceTurnId?: unknown;
    text?: unknown;
  }>("bot-chat-delta", (p) => {
    if (p && typeof p.sessionId === "string" && typeof p.text === "string") {
      dispatch({
        type: "bot_delta",
        sessionId: p.sessionId,
        seq: typeof p.seq === "number" ? p.seq : null,
        voiceTurnId:
          typeof p.voiceTurnId === "string" ? p.voiceTurnId : null,
        text: p.text,
      });
    }
  });
  useTauriListen<{
    sessionId?: unknown;
    id?: unknown;
    name?: unknown;
  }>("bot-tool", (p) => {
    if (p && typeof p.sessionId === "string") {
      dispatch({
        type: "bot_tool",
        sessionId: p.sessionId,
        id: typeof p.id === "string" ? p.id : null,
        name: typeof p.name === "string" ? p.name : null,
      });
    }
  });
  useTauriListen<{
    sessionId?: unknown;
    id?: unknown;
    name?: unknown;
  }>("bot-tool-name", (p) => {
    if (p && typeof p.sessionId === "string") {
      dispatch({
        type: "bot_tool",
        sessionId: p.sessionId,
        id: typeof p.id === "string" ? p.id : null,
        name: typeof p.name === "string" ? p.name : null,
      });
    }
  });
  useTauriListen<{
    sessionId?: unknown;
    id?: unknown;
    name?: unknown;
  }>("bot-tool-running", (p) => {
    if (p && typeof p.sessionId === "string") {
      dispatch({
        type: "bot_tool",
        sessionId: p.sessionId,
        id: typeof p.id === "string" ? p.id : null,
        name: typeof p.name === "string" ? p.name : null,
      });
    }
  });
  useTauriListen<{
    sessionId?: unknown;
    id?: unknown;
  }>("bot-tool-done", (p) => {
    if (p && typeof p.sessionId === "string") {
      dispatch({
        type: "bot_tool_done",
        sessionId: p.sessionId,
        id: typeof p.id === "string" ? p.id : null,
      });
    }
  });
  useTauriListen<{
    sessionId?: unknown;
    index?: unknown;
    total?: unknown;
    action?: unknown;
    status?: unknown;
    detail?: unknown;
  }>("bot-ui-step", (p) => {
    if (
      !p ||
      typeof p.sessionId !== "string" ||
      typeof p.action !== "string" ||
      typeof p.status !== "string" ||
      typeof p.index !== "number" ||
      typeof p.total !== "number"
    ) {
      return;
    }
    dispatch({
      type: "bot_ui_step",
      sessionId: p.sessionId,
      index: p.index,
      total: p.total,
      action: p.action,
      status: p.status,
      detail: typeof p.detail === "string" ? p.detail : null,
    });
  });
  useTauriListen<{
    sessionId?: unknown;
    status?: unknown;
    detail?: unknown;
  }>("bot-turn-status", (p) => {
    if (p && typeof p.sessionId === "string" && typeof p.status === "string") {
      dispatch({
        type: "bot_turn_status",
        sessionId: p.sessionId,
        status: p.status,
        detail: typeof p.detail === "string" ? p.detail : null,
      });
    }
  });
  useTauriListen<{
    sessionId?: unknown;
    text?: unknown;
  }>("bot-chat-report", (p) => {
    if (p && typeof p.sessionId === "string" && typeof p.text === "string") {
      dispatch({
        type: "bot_report",
        sessionId: p.sessionId,
        text: p.text,
      });
    }
  });
  useTauriListen<{
    sessionId?: unknown;
    voiceTurnId?: unknown;
    role?: unknown;
    content?: unknown;
  }>("bot-msg-upserted", (p) => {
    if (p && typeof p.sessionId === "string") {
      dispatch({
        type: "bot_upserted",
        sessionId: p.sessionId,
        voiceTurnId:
          typeof p.voiceTurnId === "string" ? p.voiceTurnId : null,
        role: typeof p.role === "string" ? p.role : null,
        content: typeof p.content === "string" ? p.content : null,
      });
    }
  });

  useTauriListen<{
    sessionId?: unknown;
    questionId?: unknown;
    question?: unknown;
    why?: unknown;
    options?: unknown;
    assumption?: unknown;
    source?: unknown;
  }>("bot-ask", (p) => {
    if (
      !p ||
      typeof p.sessionId !== "string" ||
      typeof p.questionId !== "string" ||
      typeof p.question !== "string"
    ) {
      return;
    }
    const options = Array.isArray(p.options)
      ? p.options.filter((o): o is string => typeof o === "string")
      : [];
    dispatch({
      type: "ask_asked",
      sessionId: p.sessionId,
      questionId: p.questionId,
      question: p.question,
      why: typeof p.why === "string" ? p.why : null,
      options,
      assumption: typeof p.assumption === "string" ? p.assumption : null,
      source: typeof p.source === "string" ? p.source : null,
    });
  });
  useTauriListen<{
    sessionId?: unknown;
    questionId?: unknown;
    action?: unknown;
    answer?: unknown;
  }>("bot-ask-resolved", (p) => {
    if (
      !p ||
      typeof p.sessionId !== "string" ||
      typeof p.questionId !== "string" ||
      typeof p.action !== "string"
    ) {
      return;
    }
    const action = normalizeAskResolvedAction(p.action);
    if (!action) return;
    dispatch({
      type: "ask_resolved",
      sessionId: p.sessionId,
      questionId: p.questionId,
      action,
      answer: typeof p.answer === "string" ? p.answer : null,
    });
  });

  // 握手超时：transcript 到达后 8 秒内既无 accepted 也无 rejected → 错误兜底
  useEffect(() => {
    if (!state.handshakePending || !state.turnId || state.phase !== "sending") {
      return;
    }
    const turnId = state.turnId;
    const timer = window.setTimeout(() => {
      dispatch({ type: "handshake_timeout", turnId });
    }, HANDSHAKE_TIMEOUT_MS);
    return () => window.clearTimeout(timer);
  }, [state.handshakePending, state.turnId, state.phase]);

  // 完成后自动收起：done 卡片停留 3 秒回待命；新状态 / 新回合自动取消旧定时器
  useEffect(() => {
    if (!autoCollapse || state.phase !== "done") return;
    const timer = window.setTimeout(() => {
      dispatch({ type: "dismiss" });
    }, VC_AUTO_COLLAPSE_MS);
    return () => window.clearTimeout(timer);
  }, [autoCollapse, state.phase, state.turnId]);

  // 暂停卡 30 秒无操作自动回待命（免提保持免提状态回聆听）
  useEffect(() => {
    if (!state.paused) return;
    const timer = window.setTimeout(() => {
      dispatch({ type: "paused_dismiss" });
    }, VC_PAUSED_AUTO_DISMISS_MS);
    return () => window.clearTimeout(timer);
  }, [state.paused, state.pausedTurnId]);

  return { state, dispatch, hotkey, level, autoCollapse };
}
