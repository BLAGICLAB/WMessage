import { describe, expect, it } from "vitest";
import {
  INITIAL_VC_PILL_STATE,
  vcPillReducer,
  type VcPillAction,
  type VcPillState,
} from "./vcPillReducer";

function run(actions: VcPillAction[]): VcPillState {
  return actions.reduce(vcPillReducer, INITIAL_VC_PILL_STATE);
}

const recording: VcPillAction = {
  type: "vc_phase",
  payload: { phase: "recording" },
};
const partial = (
  utteranceId: string,
  seq: number,
  text: string,
): VcPillAction => ({ type: "partial", utteranceId, seq, text });

describe("vcPillReducer 临时字", () => {
  it("录音中接收首条并绑定句 id，同句 seq 递增刷新，不改 transcript", () => {
    let s = run([recording]);
    expect(s.phase).toBe("recording");
    s = { ...s, transcript: "旧终稿" };
    s = vcPillReducer(s, partial("u1", 1, "帮我"));
    expect(s.partial).toBe("帮我");
    expect(s.partialUtteranceId).toBe("u1");
    expect(s.partialSeq).toBe(1);
    expect(s.transcript).toBe("旧终稿");
    s = vcPillReducer(s, partial("u1", 2, "帮我打开"));
    expect(s.partial).toBe("帮我打开");
    expect(s.partialSeq).toBe(2);
  });

  it("乱序/重复 seq 与错句/空文本丢弃", () => {
    let s = run([
      recording,
      partial("u1", 2, "第二"),
      partial("u1", 1, "第一"),
      partial("u1", 2, "重复"),
      partial("u2", 3, "错句"),
      partial("u1", 3, "   "),
    ]);
    expect(s.partial).toBe("第二");
    expect(s.partialSeq).toBe(2);
    expect(s.partialUtteranceId).toBe("u1");
  });

  it("非录音态一律不接收迟到临时字", () => {
    const nonRecording: VcPillAction[] = [
      { type: "vc_phase", payload: { phase: "idle" } },
      { type: "vc_phase", payload: { phase: "finalizing" } },
      { type: "vc_phase", payload: { phase: "cancelled" } },
      {
        type: "vc_phase",
        payload: { phase: "error", code: "VC_BUSY", message: "忙" },
      },
    ];
    for (const phase of nonRecording) {
      const s = vcPillReducer(run([phase]), partial("u1", 1, "迟到"));
      expect(s.partial).toBe("");
      expect(s.partialUtteranceId).toBeNull();
    }
    const sending = run([{ type: "transcript", turnId: "t1", text: "你好" }]);
    expect(vcPillReducer(sending, partial("u1", 1, "迟到")).partial).toBe("");
  });

  it("终稿、识别中/取消/空闲/新一轮录音与收起都会清空临时字", () => {
    const withPartial = (): VcPillState =>
      run([recording, partial("u1", 1, "临时")]);
    expect(withPartial().partial).toBe("临时");

    const clearedBy: VcPillAction[] = [
      { type: "transcript", turnId: "t1", text: "终稿" },
      { type: "vc_phase", payload: { phase: "finalizing" } },
      { type: "vc_phase", payload: { phase: "cancelled" } },
      { type: "vc_phase", payload: { phase: "idle" } },
      {
        type: "vc_phase",
        payload: { phase: "error", code: "VC_BUSY", message: "忙" },
      },
      recording,
    ];
    for (const action of clearedBy) {
      const next = vcPillReducer(withPartial(), action);
      expect(next.partial).toBe("");
      expect(next.partialUtteranceId).toBeNull();
      expect(next.partialSeq).toBe(0);
    }

    const done = { ...INITIAL_VC_PILL_STATE, phase: "done" as const, partial: "残留", partialUtteranceId: "u1", partialSeq: 1 };
    const dismissed = vcPillReducer(done, { type: "dismiss" });
    expect(dismissed.partial).toBe("");
    expect(dismissed.partialUtteranceId).toBeNull();
  });
});
