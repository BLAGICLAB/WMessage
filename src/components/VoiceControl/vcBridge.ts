import { invoke } from "@tauri-apps/api/core";
import { emitTo } from "@tauri-apps/api/event";

/** 主窗口 → 语音浮窗的桥事件（只发给 vc-pill 窗口）。
 *  turnId 用于浮窗丢弃迟到旧事件；payload 结构与 useVcPillState 的订阅一致。 */
const VC_PILL_WINDOW_LABEL = "vc-pill";

type VcTurnRejectReason = "exec_watch" | "busy" | "no_session";

/** 主窗口把一轮语音指令交给聊天发送链时携带的标识 */
export type VcVoiceTurn = { turnId: string; text: string };

export type VcTurnAcceptedPayload = {
  turnId: string;
  sessionId: string;
  text: string;
};

export type VcTurnRejectedPayload = {
  turnId: string;
  reason: VcTurnRejectReason;
  message: string;
  sessionId?: string | null;
};

export type VcTurnFailedPayload = {
  turnId: string;
  message: string;
};

export function emitVcTurnAccepted(p: VcTurnAcceptedPayload): void {
  // 先绑定后端在途回合的会话：按下同热键才能命中停止而不是开新录音
  void invoke("vc_turn_bind", {
    turnId: p.turnId,
    sessionId: p.sessionId,
  }).catch((e) => console.error("vc_turn_bind 失败：", e));
  void emitTo(VC_PILL_WINDOW_LABEL, "vc-turn-accepted", p).catch((e) =>
    console.error("vc-turn-accepted 发送失败：", e),
  );
}

export function emitVcTurnRejected(p: VcTurnRejectedPayload): void {
  void invoke("vc_turn_end", { turnId: p.turnId }).catch((e) =>
    console.error("vc_turn_end 失败：", e),
  );
  void emitTo(VC_PILL_WINDOW_LABEL, "vc-turn-rejected", p).catch((e) =>
    console.error("vc-turn-rejected 发送失败：", e),
  );
}

export function emitVcTurnFailed(p: VcTurnFailedPayload): void {
  void invoke("vc_turn_end", { turnId: p.turnId }).catch((e) =>
    console.error("vc_turn_end 失败：", e),
  );
  void emitTo(VC_PILL_WINDOW_LABEL, "vc-turn-failed", p).catch((e) =>
    console.error("vc-turn-failed 发送失败：", e),
  );
}
