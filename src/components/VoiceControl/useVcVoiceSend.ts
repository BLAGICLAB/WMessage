import { useRef } from "react";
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

/** 语音转录直发（独立语音会话执行档）。
 *
 *  每条转录先向后端取当前语音会话（`vc_voice_session`：空闲窗口内复用、
 *  超时轮换；会话行 `session_kind='voice'` 不进聊天会话列表），再以该会话
 *  发起 `bot_chat`（带 voiceTurnId 触发语音档）。不碰聊天面板状态：不切会话、
 *  不动消息列表、不占当前聊天会话的 in-flight 槽。 */
export function useVcVoiceSend(): void {
  const inflightRef = useRef<VoiceInflight | null>(null);
  const lastSessionRef = useRef<string | null>(null);

  const sendVoiceTurn = async (turnId: string, rawText: string) => {
    const text = rawText.trim();
    if (!text) return;
    // 同一窗口上一轮还没结束：当场回执 busy（守卫同步落 ref，不等渲染）
    if (inflightRef.current) {
      emitVcTurnRejected({
        turnId,
        reason: "busy",
        message: "当前语音回合尚未结束，可先停止本条或等待完成",
        sessionId: inflightRef.current.sessionId ?? lastSessionRef.current,
      });
      return;
    }
    inflightRef.current = { turnId, sessionId: lastSessionRef.current };
    let sid: string;
    try {
      sid = await invoke<string>("vc_voice_session");
    } catch (e) {
      inflightRef.current = null;
      emitVcTurnRejected({
        turnId,
        reason: "no_session",
        message: `语音会话准备失败：${formatCommandError(e)}`,
        sessionId: null,
      });
      return;
    }
    if (!sid) {
      inflightRef.current = null;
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
      const result = await invoke<{ text: string; busy?: boolean }>("bot_chat", {
        sessionId: sid,
        content: text,
        clientMsgId: newMsgId(),
        refsJson: null,
        reasoningEffort: null,
        voiceTurnId: turnId,
      });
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
    } finally {
      if (inflightRef.current?.turnId === turnId) inflightRef.current = null;
    }
  };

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
}
