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

describe("vcPillReducer 免提会话与开口打断", () => {
  const handsFreeOn: VcPillAction = {
    type: "session",
    active: true,
    handsFree: true,
  };
  const handsFreeOff: VcPillAction = {
    type: "session",
    active: false,
    handsFree: false,
  };
  const workingTurn: VcPillAction[] = [
    { type: "transcript", turnId: "t1", text: "帮我查天气" },
    { type: "turn_accepted", turnId: "t1", sessionId: "s1", text: "帮我查天气" },
  ];

  it("开启免提保留当前卡片，notice 可更新；结束免提整体清空回待命", () => {
    let s = run([
      handsFreeOn,
      ...workingTurn,
      { type: "session", active: true, handsFree: true, notice: "单句已达 30 秒上限" },
    ]);
    expect(s.phase).toBe("working");
    expect(s.turnId).toBe("t1");
    expect(s.handsFree).toBe(true);
    expect(s.notice).toBe("单句已达 30 秒上限");

    s = vcPillReducer(s, handsFreeOff);
    expect(s.phase).toBe("idle");
    expect(s.handsFree).toBe(false);
    expect(s.notice).toBeNull();
    expect(s.turnId).toBeNull();
    expect(s.transcript).toBe("");
  });

  it("免提中任意阶段接收临时字并允许新句重绑；PTT 仍只在录音态接收", () => {
    let s = run([handsFreeOn, ...workingTurn]);
    expect(s.phase).toBe("working");
    s = vcPillReducer(s, partial("u1", 1, "我先说"));
    expect(s.partial).toBe("我先说");
    expect(s.partialUtteranceId).toBe("u1");

    s = vcPillReducer(s, partial("u2", 1, "改口"));
    expect(s.partial).toBe("改口");
    expect(s.partialUtteranceId).toBe("u2");
    // 同句低序号/重复丢弃（旧句迟到由后端当前句栅栏拦截）
    s = vcPillReducer(s, partial("u2", 1, "重复"));
    expect(s.partial).toBe("改口");
    expect(s.partialSeq).toBe(1);

    const ptt = run([
      { type: "transcript", turnId: "t2", text: "打字" },
      { type: "turn_accepted", turnId: "t2", sessionId: "s2", text: "打字" },
    ]);
    expect(vcPillReducer(ptt, partial("u3", 1, "迟到")).partial).toBe("");
  });

  it("开口打断只命中当前回合：置正在听你改口并清字幕，错 turnId / 非免提忽略", () => {
    const base = run([
      handsFreeOn,
      ...workingTurn,
      { type: "bot_tool", sessionId: "s1", id: "c1", name: "ui_click" },
    ]);
    expect(base.caption).toBe("正在点击控件");
    const stale = vcPillReducer(base, {
      type: "barge_in",
      interruptedTurnId: "t0",
      utteranceId: "u9",
    });
    expect(stale).toBe(base);

    let s = vcPillReducer(base, {
      type: "barge_in",
      interruptedTurnId: "t1",
      utteranceId: "u2",
    });
    expect(s.interrupting).toBe(true);
    expect(s.stopping).toBe(true);
    expect(s.caption).toBeNull();
    expect(s.statusDetail).toBe("正在听你改口…");

    const ptt = run(workingTurn);
    expect(
      vcPillReducer(ptt, { type: "barge_in", interruptedTurnId: "t1" }),
    ).toBe(ptt);

    s = vcPillReducer(s, { type: "transcript", turnId: "t2", text: "换个歌" });
    expect(s.phase).toBe("sending");
    expect(s.turnId).toBe("t2");
    expect(s.interrupting).toBe(false);
    expect(s.stopping).toBe(false);
    expect(s.handsFree).toBe(true);
  });

  it("免提中错误盖住处理中卡片；PTT 保持旧卡片不受影响", () => {
    const hf = run([handsFreeOn, ...workingTurn]);
    const err = vcPillReducer(hf, {
      type: "vc_phase",
      payload: {
        phase: "error",
        code: "vad_unavailable",
        message: "语音识别不可用",
      },
    });
    expect(err.phase).toBe("error");
    expect(err.error?.message).toBe("语音识别不可用");
    expect(err.handsFree).toBe(true);

    const ptt = run(workingTurn);
    const kept = vcPillReducer(ptt, {
      type: "vc_phase",
      payload: { phase: "error", code: "no_speech", message: "没有识别到语音" },
    });
    expect(kept).toBe(ptt);
  });

  it("收起与终态保留免提态与提示，直到会话结束", () => {
    let s = run([
      { type: "session", active: true, handsFree: true, notice: "单句已达 30 秒上限" },
      ...workingTurn,
      { type: "bot_turn_status", sessionId: "s1", status: "completed" },
    ]);
    expect(s.phase).toBe("done");
    s = vcPillReducer(s, { type: "dismiss" });
    expect(s.phase).toBe("idle");
    expect(s.handsFree).toBe(true);
    expect(s.notice).toBe("单句已达 30 秒上限");
  });
});

describe("vcPillReducer PTT 处理中轻提示", () => {
  const turnPending: VcPillAction = {
    type: "vc_phase",
    payload: {
      phase: "error",
      code: "turn_pending",
      message: "上一轮语音指令正在处理中，请稍候",
    },
  };
  const turnPendingText = "上一轮语音指令正在处理中，请稍候";

  it("sending/working 非免提收到 turn_pending 保留卡片并写轻提示", () => {
    const sending = run([{ type: "transcript", turnId: "t1", text: "帮我查天气" }]);
    const hinted = vcPillReducer(sending, turnPending);
    expect(hinted.phase).toBe("sending");
    expect(hinted.turnId).toBe("t1");
    expect(hinted.error).toBeNull();
    expect(hinted.turnPendingNote).toBe(turnPendingText);

    const working = run([
      { type: "transcript", turnId: "t1", text: "帮我查天气" },
      { type: "turn_accepted", turnId: "t1", sessionId: "s1", text: "帮我查天气" },
    ]);
    const wHinted = vcPillReducer(working, turnPending);
    expect(wHinted.phase).toBe("working");
    expect(wHinted.error).toBeNull();
    expect(wHinted.turnPendingNote).toBe(turnPendingText);
  });

  it("新动作、非 turn_pending 错误与免提会话清空轻提示；免提仍走错误卡", () => {
    const workingWithNote = vcPillReducer(
      run([
        { type: "transcript", turnId: "t1", text: "帮我查天气" },
        { type: "turn_accepted", turnId: "t1", sessionId: "s1", text: "帮我查天气" },
      ]),
      turnPending,
    );
    const otherErr = vcPillReducer(workingWithNote, {
      type: "vc_phase",
      payload: { phase: "error", code: "no_speech", message: "没有识别到语音" },
    });
    expect(otherErr.phase).toBe("working");
    expect(otherErr.turnPendingNote).toBeNull();

    expect(
      vcPillReducer(workingWithNote, {
        type: "transcript",
        turnId: "t1",
        text: "补充说明",
      }).turnPendingNote,
    ).toBeNull();

    const hfOn = vcPillReducer(workingWithNote, {
      type: "session",
      active: true,
      handsFree: true,
    });
    expect(hfOn.phase).toBe("working");
    expect(hfOn.turnPendingNote).toBeNull();

    const hfBase = run([
      { type: "session", active: true, handsFree: true },
      { type: "transcript", turnId: "t1", text: "帮我查天气" },
      { type: "turn_accepted", turnId: "t1", sessionId: "s1", text: "帮我查天气" },
    ]);
    const hfErr = vcPillReducer(hfBase, turnPending);
    expect(hfErr.phase).toBe("error");
    expect(hfErr.turnPendingNote).toBeNull();
  });
});

describe("vcPillReducer 鼠标抢占暂停卡", () => {
  const workingTurn: VcPillAction[] = [
    { type: "transcript", turnId: "t1", text: "帮我查天气" },
    { type: "turn_accepted", turnId: "t1", sessionId: "s1", text: "帮我查天气" },
  ];

  it("working 时收到 vc-paused 置暂停；错回合/非鼠标/空闲态忽略", () => {
    const working = run(workingTurn);
    const paused = vcPillReducer(working, {
      type: "paused",
      reason: "mouse",
      turnId: "t1",
    });
    expect(paused.paused).toBe(true);
    expect(paused.pausedTurnId).toBe("t1");
    expect(paused.phase).toBe("working");

    expect(
      vcPillReducer(working, { type: "paused", reason: "mouse", turnId: "t0" }),
    ).toBe(working);
    expect(
      vcPillReducer(working, { type: "paused", reason: "other", turnId: "t1" }),
    ).toBe(working);
    const idle = run([]);
    expect(
      vcPillReducer(idle, { type: "paused", reason: "mouse", turnId: "t1" }),
    ).toBe(idle);
  });

  it("暂停后迟到终态只更新底层阶段，不遮暂停卡；继续/收起清空并保留免提态", () => {
    let s = run([
      { type: "session", active: true, handsFree: true, notice: "提示" },
      ...workingTurn,
      { type: "paused", reason: "mouse", turnId: "t1" },
    ]);
    s = vcPillReducer(s, {
      type: "bot_turn_status",
      sessionId: "s1",
      status: "interrupted",
      detail: "已暂停",
    });
    expect(s.phase).toBe("done");
    expect(s.paused).toBe(true);
    // 旧轮迟到的暂停事件按回合栅栏丢弃
    const before = s;
    s = vcPillReducer(s, { type: "paused", reason: "mouse", turnId: "t0" });
    expect(s).toBe(before);

    s = vcPillReducer(s, { type: "paused_dismiss" });
    expect(s.paused).toBe(false);
    expect(s.pausedTurnId).toBeNull();
    expect(s.phase).toBe("idle");
    expect(s.handsFree).toBe(true);
    expect(s.notice).toBe("提示");

    // 新一轮终稿会自然清空暂停
    const pausedPtt = run([
      ...workingTurn,
      { type: "paused", reason: "mouse", turnId: "t1" },
    ]);
    const next = vcPillReducer(pausedPtt, {
      type: "transcript",
      turnId: "t2",
      text: "换一条",
    });
    expect(next.paused).toBe(false);
    expect(next.pausedTurnId).toBeNull();
  });
});
