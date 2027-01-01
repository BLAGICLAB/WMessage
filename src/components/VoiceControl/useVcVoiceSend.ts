import { useEffect, useRef } from "react";
import { invoke } from "@tauri-apps/api/core";
import { useTauriListen } from "../../lib/useTauriListen";
import { formatCommandError } from "../../lib/errorHandler";
import { newMsgId } from "../../lib/msgId";
import {
  emitVcTurnAccepted,
  emitVcTurnFailed,
  emitVcTurnRejected,
} from "./vcBridge";

type VoiceInflight = { turnId: string; sessionId: string | null };
type VoicePending = { turnId: string; text: string; timer: number | null };

/** 待发槽等待旧回合 settle 的上限（与后端打断等待上限一致） */
const PENDING_TIMEOUT_MS = 10_000;

/** 语音转录直发（独立语音会话执行档）。
 *
 *  每条转录先向后端取当前语音会话（`vc_voice_session`：空闲窗口内复用、
 *  超时轮换；会话行 `session_kind='voice'` 不进聊天会话列表），再以该会话
 *  发起 `bot_chat`（带 voiceTurnId 触发语音档）。不碰聊天面板状态：不切会话、
 *  不动消息列表、不占当前聊天会话的 in-flight 槽。
 *
 *  免提打断兜底：旧 `bot_chat` promise 尚未 settle 时到达的新终稿进单槽
 *  `pending`（latest-wins），旧 promise 收尾后自动发送；普通 PTT 仍保持
 *  原有的 busy 拒绝语义。 */
export function useVcVoiceSend(): void {
  const inflightRef = useRef<VoiceInflight | null>(null);
  const lastSessionRef = useRef<string | null>(null);
  const pendingRef = useRef<VoicePending | null>(null);
  const handsFreeRef = useRef(false);
  const sessionEventSeenRef = useRef(false);

  function clearPendingTimer(entry: VoicePending | null): void {
    if (entry && entry.timer !== null) {
      window.clearTimeout(entry.timer);
    }
  }

  function rejectPending(turnId: string, message: string): void {
    emitVcTurnRejected({
      turnId,
      reason: "busy",
      message,
      sessionId: inflightRef.current?.sessionId ?? lastSessionRef.current,
    });
  }

  function queuePending(turnId: string, text: string): void {
    const old = pendingRef.current;
    if (old) {
      clearPendingTimer(old);
      rejectPending(old.turnId, "已由新语音指令替换，请稍候");
    }
    const entry: VoicePending = { turnId, text, timer: null };
    entry.timer = window.setTimeout(() => {
      if (pendingRef.current?.turnId !== turnId) return;
      pendingRef.current = null;
      rejectPending(turnId, "上一轮还在停止中，请再说一次");
    }, PENDING_TIMEOUT_MS);
    pendingRef.current = entry;
  }

  function finishTurn(turnId: string): void {
    if (inflightRef.current?.turnId === turnId) inflightRef.current = null;
    if (inflightRef.current) return;
    const next = pendingRef.current;
    if (!next) return;
    pendingRef.current = null;
    clearPendingTimer(next);
    void sendVoiceTurn(next.turnId, next.text);
  }

  async function runTurn(turnId: string, text: string): Promise<void> {
    inflightRef.current = { turnId, sessionId: lastSessionRef.current };
    try {
      let sid: string;
      try {
        sid = await invoke<string>("vc_voice_session");
      } catch (e) {
        emitVcTurnRejected({
          turnId,
          reason: "no_session",
          message: `语音会话准备失败：${formatCommandError(e)}`,
          sessionId: null,
        });
        return;
      }
      if (!sid) {
        emitVcTurnRejected({
          turnId,
          reason: "no_session",
          message: "语音会话准备失败：未返回会话 id",
          sessionId: null,
        });
        return;
      }
      inflightRef.current = { turnId, sessionId: sid };
      lastSessionRef.current = sid;
      emitVcTurnAccepted({ turnId, sessionId: sid, text });
      try {
        const result = await invoke<{ text: string; busy?: boolean }>(
          "bot_chat",
          {
            sessionId: sid,
            content: text,
            clientMsgId: newMsgId(),
            refsJson: null,
            reasoningEffort: null,
            voiceTurnId: turnId,
          },
        );
        if (result?.busy) {
          emitVcTurnRejected({
            turnId,
            reason: "busy",
            message: "当前对话正在回复中",
            sessionId: sid,
          });
        }
      } catch (e) {
        emitVcTurnFailed({ turnId, message: formatCommandError(e) });
      }
    } finally {
      finishTurn(turnId);
    }
  }

  async function sendVoiceTurn(turnId: string, rawText: string): Promise<void> {
    const text = rawText.trim();
    if (!text) return;
    // 同一窗口上一轮还没结束：免提打断或已有待发槽时排队（latest-wins），
    // 普通 PTT 无打断场景保持当场 busy 拒绝
    if (inflightRef.current) {
      if (handsFreeRef.current || pendingRef.current) {
        queuePending(turnId, text);
        return;
      }
      emitVcTurnRejected({
        turnId,
        reason: "busy",
        message: "当前语音回合尚未结束，可先停止本条或等待完成",
        sessionId: inflightRef.current.sessionId ?? lastSessionRef.current,
      });
      return;
    }
    await runTurn(turnId, text);
  }

  useTauriListen<{ active?: unknown; handsFree?: unknown }>(
    "vc-session",
    (payload) => {
      if (!payload || typeof payload !== "object") return;
      sessionEventSeenRef.current = true;
      const active = payload.active === true && payload.handsFree === true;
      handsFreeRef.current = active;
      if (!active && pendingRef.current) {
        const dropped = pendingRef.current;
        pendingRef.current = null;
        clearPendingTimer(dropped);
        rejectPending(dropped.turnId, "免提已结束，待发送的语音指令已取消");
      }
    },
  );

  useTauriListen<{ turnId?: unknown; text?: unknown }>(
    "vc-transcript-ready",
    (payload) => {
      if (!payload || typeof payload !== "object") return;
      const { turnId, text } = payload;
      if (typeof turnId !== "string" || !turnId) return;
      if (typeof text !== "string") return;
      void sendVoiceTurn(turnId, text);
    },
  );

  useEffect(() => {
    let cancelled = false;
    // 挂载时恢复免提态：后台不跨重启保留，但主窗口可能晚于免提启动挂载
    void invoke<unknown>("vc_session_state")
      .then((raw) => {
        if (cancelled || sessionEventSeenRef.current) return;
        if (!raw || typeof raw !== "object") return;
        if ((raw as { handsFree?: unknown }).handsFree === true) {
          handsFreeRef.current = true;
        }
      })
      .catch(() => {});
    return () => {
      cancelled = true;
      clearPendingTimer(pendingRef.current);
      pendingRef.current = null;
      inflightRef.current = null;
      handsFreeRef.current = false;
    };
  }, []);
}
