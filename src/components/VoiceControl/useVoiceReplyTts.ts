import { useEffect, useRef } from "react";
import { invoke } from "@tauri-apps/api/core";
import { useTauriListen } from "../../lib/useTauriListen";
import { TtsSentenceBuffer } from "./ttsText";
import {
  getVoiceTtsSettings,
  normalizeVoiceTtsSettings,
  setVoiceTtsSettings,
  subscribeVoiceTtsSettings,
  type VoiceTtsSettings,
} from "./voiceTtsStore";

type ChatDeltaPayload = {
  text?: string;
  sessionId?: string | null;
  voiceTurnId?: string | null;
  seq?: number;
};

type TurnStatus = "running" | "settling" | "completed" | "interrupted" | "failed";

const TURN_STATUSES: ReadonlySet<string> = new Set<TurnStatus>([
  "running",
  "settling",
  "completed",
  "interrupted",
  "failed",
]);
const TERMINAL_STATUSES: ReadonlySet<string> = new Set<TurnStatus>([
  "completed",
  "interrupted",
  "failed",
]);

type TurnStatusPayload = {
  status?: string;
  sessionId?: string | null;
  seq?: number;
};

type TurnRestartPayload = { sessionId?: string | null };
type VcStatePayload = { phase?: string };
type VcSessionPayload = { active?: boolean; handsFree?: boolean };

type TtsStatePayload = {
  phase?: string;
  turnId?: string | null;
  seq?: number;
};

type ActiveSpeech = { sid: string; turnId: string; seq: number };

/** 语音回复（ChatPanel 常驻挂载）：消费流式正文并按句入队朗读。
 *
 *  - `bot-chat-delta`：按会话去重 seq，Markdown 清洗 + 按句切分后调
 *    `tts_speak`（序号经链式队列保序，避免并发乱序）；
 *  - `bot-turn-status` / `bot-turn-restart`：本轮完成冲刷尾句，打断/失败/重发
 *    作废缓冲并停该会话正在播的语音；done→running 视作下一轮；
 *  - `vc-state` / `vc-session`：开始录音/收口或进入免提常听立即清缓冲并停播
 *    （配合后端录音前 stop 与采集期门控，防回声）；
 *  - 设置关闭、切换聊天会话、卸载时清缓冲并按需停播。 */
export function useVoiceReplyTts(
  sessionId: string | null,
  sessionIdRef: { current: string | null },
): void {
  const settingsRef = useRef<VoiceTtsSettings>(getVoiceTtsSettings());
  const settingsReadyRef = useRef(false);
  const pendingEventsRef = useRef<Array<() => void>>([]);
  const buffersRef = useRef<Map<string, TtsSentenceBuffer>>(new Map());
  const seqBySessionRef = useRef<Map<string, number>>(new Map());
  const statusBySessionRef = useRef<Map<string, TurnStatus>>(new Map());
  const voiceTurnBySessionRef = useRef<Map<string, string>>(new Map());
  const activeSpeechBySessionRef = useRef<Map<string, ActiveSpeech>>(
    new Map(),
  );
  const epochRef = useRef(0);
  const speakSeqRef = useRef(0);
  const chainRef = useRef<Promise<void>>(Promise.resolve());
  const prevChatSidRef = useRef<string | null>(sessionId);

  const logFailure = (label: string, error: unknown) => {
    console.warn(`[tts] ${label}失败`, error);
  };

  const markSettingsReady = () => {
    if (settingsReadyRef.current) return;
    settingsReadyRef.current = true;
    const pending = pendingEventsRef.current;
    pendingEventsRef.current = [];
    for (const run of pending) run();
  };

  const whenSettingsReady = (run: () => void) => {
    if (settingsReadyRef.current) run();
    else pendingEventsRef.current.push(run);
  };

  const pushChain = (label: string, task: () => Promise<unknown>) => {
    chainRef.current = chainRef.current.then(async () => {
      try {
        await task();
      } catch (e) {
        logFailure(label, e);
      }
    });
  };

  const stopPlayback = () => {
    epochRef.current += 1;
    const hadActive = activeSpeechBySessionRef.current.size > 0;
    activeSpeechBySessionRef.current.clear();
    if (hadActive) {
      pushChain("停止朗读", () => invoke("tts_stop"));
    }
  };

  const resetSessionBuffer = (sid: string) => {
    buffersRef.current.get(sid)?.reset();
    buffersRef.current.delete(sid);
  };

  const clearAllBuffers = () => {
    for (const buffer of buffersRef.current.values()) buffer.reset();
    buffersRef.current.clear();
  };

  const speakSentence = (sid: string, turnId: string, text: string) => {
    const epoch = epochRef.current;
    const seq = ++speakSeqRef.current;
    activeSpeechBySessionRef.current.set(sid, { sid, turnId, seq });
    pushChain("朗读入队", () => {
      if (epochRef.current !== epoch) return Promise.resolve();
      return invoke("tts_speak", { turnId, seq, text, preview: false });
    });
  };

  const stopIfSpeaking = (sid: string) => {
    if (!activeSpeechBySessionRef.current.has(sid)) return;
    // 后端 tts_stop 全局停播：任一会话命中即统一清空并只发一次
    stopPlayback();
  };

  const flushSession = (sid: string) => {
    const buffer = buffersRef.current.get(sid);
    if (!buffer) return;
    const sentences = buffer.flush();
    buffersRef.current.delete(sid);
    if (!settingsRef.current.enabled) return;
    const turnId = voiceTurnBySessionRef.current.get(sid) ?? sid;
    for (const sentence of sentences) speakSentence(sid, turnId, sentence);
  };

  // 挂载时从后端读取已保存设置，写入共享 store；之后跟随 store 变更
  useEffect(() => {
    let alive = true;
    void invoke<unknown>("tts_get_settings")
      .then((raw) => {
        if (!alive) return;
        const next = normalizeVoiceTtsSettings(raw);
        settingsRef.current = next;
        setVoiceTtsSettings(next);
        markSettingsReady();
      })
      .catch((e) => {
        console.warn("[tts] 读取朗读设置失败", e);
        if (alive) markSettingsReady();
      });
    return () => {
      alive = false;
      pendingEventsRef.current = [];
    };
  }, []);

  useEffect(() => {
    const apply = (next: VoiceTtsSettings) => {
      const prev = settingsRef.current;
      settingsRef.current = next;
      if (
        (prev.enabled && !next.enabled) ||
        prev.engine !== next.engine ||
        prev.naturalVoice !== next.naturalVoice
      ) {
        clearAllBuffers();
        stopPlayback();
      }
    };
    apply(getVoiceTtsSettings());
    return subscribeVoiceTtsSettings(apply);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // 切换当前聊天会话：旧会话缓冲作废并按需停播；语音会话朗读不受影响
  useEffect(() => {
    const prev = prevChatSidRef.current;
    if (prev && prev !== sessionId) {
      resetSessionBuffer(prev);
      stopIfSpeaking(prev);
    }
    prevChatSidRef.current = sessionId;
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [sessionId]);

  // 卸载清理：清空缓冲并停播（若有活跃朗读）
  useEffect(() => {
    return () => {
      clearAllBuffers();
      stopPlayback();
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  useTauriListen<ChatDeltaPayload>("bot-chat-delta", (payload) => {
    whenSettingsReady(() => {
      const settings = settingsRef.current;
      if (!settings.enabled) return;
      const text = payload?.text;
      if (!text) return;
      const sid =
        typeof payload?.sessionId === "string" && payload.sessionId
          ? payload.sessionId
          : null;
      if (!sid) return;
      const vt =
        typeof payload?.voiceTurnId === "string" && payload.voiceTurnId
          ? payload.voiceTurnId
          : null;
      if (settings.scope === "voice" && vt === null) return;
      if (settings.scope === "all" && vt === null && sid !== sessionIdRef.current) {
        return;
      }
      if (typeof payload.seq === "number") {
        const last = seqBySessionRef.current.get(sid);
        if (last !== undefined && payload.seq <= last) return;
        seqBySessionRef.current.set(sid, payload.seq);
      }
      if (vt !== null) {
        const prevVt = voiceTurnBySessionRef.current.get(sid);
        if (prevVt && prevVt !== vt) {
          resetSessionBuffer(sid);
          stopIfSpeaking(sid);
        }
        voiceTurnBySessionRef.current.set(sid, vt);
      } else {
        voiceTurnBySessionRef.current.delete(sid);
      }
      let buffer = buffersRef.current.get(sid);
      if (!buffer) {
        buffer = new TtsSentenceBuffer();
        buffersRef.current.set(sid, buffer);
      }
      const sentences = buffer.push(text);
      const turnId = vt ?? sid;
      for (const sentence of sentences) speakSentence(sid, turnId, sentence);
    });
  });

  useTauriListen<TurnStatusPayload>("bot-turn-status", (payload) => {
    whenSettingsReady(() => {
      const sid =
        typeof payload?.sessionId === "string" && payload.sessionId
          ? payload.sessionId
          : null;
      const status = payload?.status;
      if (!sid || !status || !TURN_STATUSES.has(status)) return;
      const next = status as TurnStatus;
      const prev = statusBySessionRef.current.get(sid);
      if (next === "running" && prev && TERMINAL_STATUSES.has(prev)) {
        resetSessionBuffer(sid);
        stopIfSpeaking(sid);
      }
      statusBySessionRef.current.set(sid, next);
      if (next === "completed") {
        flushSession(sid);
      } else if (next === "interrupted" || next === "failed") {
        resetSessionBuffer(sid);
        stopIfSpeaking(sid);
      }
    });
  });

  useTauriListen<TurnRestartPayload>("bot-turn-restart", (payload) => {
    whenSettingsReady(() => {
      const sid =
        typeof payload?.sessionId === "string" && payload.sessionId
          ? payload.sessionId
          : null;
      if (!sid) return;
      resetSessionBuffer(sid);
      stopIfSpeaking(sid);
    });
  });

  useTauriListen<VcStatePayload>("vc-state", (payload) => {
    whenSettingsReady(() => {
      const phase = payload?.phase;
      if (phase !== "recording" && phase !== "finalizing") return;
      clearAllBuffers();
      stopPlayback();
    });
  });

  useTauriListen<VcSessionPayload>("vc-session", (payload) => {
    whenSettingsReady(() => {
      if (payload?.active !== true || payload?.handsFree !== true) return;
      clearAllBuffers();
      stopPlayback();
    });
  });

  useTauriListen<TtsStatePayload>("vc-tts-state", (payload) => {
    const phase = payload?.phase;
    if (phase !== "idle" && phase !== "error") return;
    const activeBySession = activeSpeechBySessionRef.current;
    if (activeBySession.size === 0) return;
    for (const [sid, active] of activeBySession) {
      const turnMatches = !payload?.turnId || payload.turnId === active.turnId;
      const seqMatches = payload?.seq == null || payload.seq === active.seq;
      if (turnMatches && seqMatches) activeBySession.delete(sid);
    }
  });
}
