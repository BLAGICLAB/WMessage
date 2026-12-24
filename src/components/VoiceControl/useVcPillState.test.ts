import { describe, expect, it } from "vitest";
import {
  INITIAL_VC_PILL_STATE,
  toolActionLabel,
  vcPillReducer,
  type VcPillAction,
  type VcPillState,
} from "./useVcPillState";

function run(actions: VcPillAction[]): VcPillState {
  return actions.reduce(vcPillReducer, INITIAL_VC_PILL_STATE);
}

const transcript = (turnId = "t1", text = "帮我打开计算器"): VcPillAction => ({
  type: "transcript",
  turnId,
  text,
});
const accepted = (
  turnId = "t1",
  sessionId = "s1",
  text = "帮我打开计算器",
): VcPillAction => ({ type: "turn_accepted", turnId, sessionId, text });

describe("vcPillReducer", () => {
  it("识别文字 → accepted → 流式增量按 seq 去重 → 终态 → 终稿替换", () => {
    let s = run([transcript()]);
    expect(s.phase).toBe("sending");
    expect(s.transcript).toBe("帮我打开计算器");
    expect(s.handshakePending).toBe(true);

    s = vcPillReducer(s, accepted());
    expect(s.phase).toBe("working");
    expect(s.sessionId).toBe("s1");
    expect(s.handshakePending).toBe(false);

    s = vcPillReducer(s, {
      type: "bot_delta",
      sessionId: "s1",
      seq: 1,
      text: "好的，",
    });
    s = vcPillReducer(s, {
      type: "bot_delta",
      sessionId: "s1",
      seq: 2,
      text: "正在打开",
    });
    // 重放的同序号 / 更小序号 / 错会话一律忽略
    s = vcPillReducer(s, {
      type: "bot_delta",
      sessionId: "s1",
      seq: 2,
      text: "正在打开",
    });
    s = vcPillReducer(s, {
      type: "bot_delta",
      sessionId: "s1",
      seq: 1,
      text: "旧片段",
    });
    s = vcPillReducer(s, {
      type: "bot_delta",
      sessionId: "s2",
      seq: 3,
      text: "别的会话",
    });
    expect(s.reply).toBe("好的，正在打开");
    expect(s.lastDeltaSeq).toBe(2);

    s = vcPillReducer(s, {
      type: "bot_turn_status",
      sessionId: "s1",
      status: "completed",
      detail: "",
    });
    expect(s.phase).toBe("done");
    expect(s.outcome).toBe("completed");
    expect(s.awaitingFinal).toBe(true);
    expect(s.detail).toBeNull();

    // 终态后迟到 delta 不再追加
    s = vcPillReducer(s, {
      type: "bot_delta",
      sessionId: "s1",
      seq: 3,
      text: "迟到片段",
    });
    expect(s.reply).toBe("好的，正在打开");

    s = vcPillReducer(s, {
      type: "bot_upserted",
      sessionId: "s1",
      role: "assistant",
      content: "好的，已经打开计算器。",
    });
    expect(s.reply).toBe("好的，已经打开计算器。");
    expect(s.final).toBe(true);
    expect(s.awaitingFinal).toBe(false);

    // 终稿只收一次：第二条 assistant 终稿（如后台子任务汇报）不再覆盖
    s = vcPillReducer(s, {
      type: "bot_upserted",
      sessionId: "s1",
      role: "assistant",
      content: "子任务汇报",
    });
    expect(s.reply).toBe("好的，已经打开计算器。");
  });

  it("voiceTurnId 围栏：旧回合迟到 delta / 终稿行不渗入新回合，无信封仍兼容", () => {
    let s = run([transcript("t1"), accepted("t1", "s1")]);
    s = vcPillReducer(s, transcript("t2"));
    s = vcPillReducer(s, accepted("t2", "s1"));

    // 同会话上一轮 t1 的迟到增量与终稿行必须被丢弃
    s = vcPillReducer(s, {
      type: "bot_delta",
      sessionId: "s1",
      seq: 9,
      voiceTurnId: "t1",
      text: "旧轮迟到",
    });
    expect(s.reply).toBe("");
    s = vcPillReducer(s, {
      type: "bot_upserted",
      sessionId: "s1",
      voiceTurnId: "t1",
      role: "assistant",
      content: "旧轮终稿",
    });
    expect(s.reply).toBe("");
    expect(s.final).toBe(false);

    // 本轮 t2 事件正常生效
    s = vcPillReducer(s, {
      type: "bot_delta",
      sessionId: "s1",
      seq: 1,
      voiceTurnId: "t2",
      text: "新轮",
    });
    expect(s.reply).toBe("新轮");
    s = vcPillReducer(s, {
      type: "bot_upserted",
      sessionId: "s1",
      voiceTurnId: "t2",
      role: "assistant",
      content: "新轮终稿",
    });
    expect(s.reply).toBe("新轮终稿");
    expect(s.final).toBe(true);
  });

  it("工具事件映射动作字幕并按 id 清除；未知工具回落人话", () => {
    let s = run([transcript(), accepted()]);
    s = vcPillReducer(s, {
      type: "bot_tool",
      sessionId: "s1",
      id: "call-1",
      name: "ui_click",
    });
    expect(s.caption).toBe("正在点击控件");
    expect(s.activeToolId).toBe("call-1");

    // 其他工具完成不清当前字幕
    s = vcPillReducer(s, {
      type: "bot_tool_done",
      sessionId: "s1",
      id: "call-other",
    });
    expect(s.caption).toBe("正在点击控件");

    s = vcPillReducer(s, {
      type: "bot_tool_done",
      sessionId: "s1",
      id: "call-1",
    });
    expect(s.caption).toBeNull();
    expect(s.activeToolId).toBeNull();

    s = vcPillReducer(s, {
      type: "bot_tool",
      sessionId: "s1",
      id: "call-2",
      name: "mystery_tool",
    });
    expect(s.caption).toBe("正在执行操作");
    expect(toolActionLabel("mystery_tool")).toBe("执行操作");
  });

  it("批量动作步骤事件映射字幕：按序号/状态显示，错会话与非 working 忽略，工具完成清空", () => {
    expect(toolActionLabel("ui_batch")).toBe("批量操作界面");
    let s = run([transcript(), accepted()]);
    s = vcPillReducer(s, {
      type: "bot_tool",
      sessionId: "s1",
      id: "call-batch",
      name: "ui_batch",
    });
    expect(s.caption).toBe("正在批量操作界面");

    const step = (
      over: Partial<Extract<VcPillAction, { type: "bot_ui_step" }>> = {},
    ): VcPillAction => ({
      type: "bot_ui_step",
      sessionId: "s1",
      index: 1,
      total: 3,
      action: "ui_click",
      status: "running",
      ...over,
    });

    s = vcPillReducer(s, step());
    expect(s.caption).toBe("批量操作 1/3：点击控件");
    s = vcPillReducer(s, step({ status: "ok" }));
    expect(s.caption).toBe("批量操作 1/3 完成：点击控件");
    s = vcPillReducer(s, step({ index: 2, action: "ui_type", status: "warn" }));
    expect(s.caption).toBe("批量操作 2/3 完成（有提示）：输入文字");
    s = vcPillReducer(s, step({ index: 2, action: "ui_key", status: "failed" }));
    expect(s.caption).toBe("批量操作 2/3 失败：按键");
    s = vcPillReducer(s, step({ index: 2, status: "denied" }));
    expect(s.caption).toBe("批量操作 2/3 被拒绝：点击控件");
    s = vcPillReducer(s, step({ index: 3, status: "skipped" }));
    expect(s.caption).toBe("批量操作 3/3 已跳过：点击控件");
    s = vcPillReducer(s, step({ status: "unknown" }));
    expect(s.caption).toBe("批量操作 1/3：点击控件");

    // 错会话 / 非法序号不改字幕
    const before = s.caption;
    s = vcPillReducer(s, step({ sessionId: "other", status: "failed" }));
    s = vcPillReducer(s, step({ index: 4, status: "failed" }));
    s = vcPillReducer(s, step({ index: 0, status: "failed" }));
    expect(s.caption).toBe(before);

    // 非 working 阶段（尚未绑定会话）忽略
    const sending = vcPillReducer(run([transcript()]), step());
    expect(sending.caption).toBeNull();

    // 工具完成后清空字幕
    s = vcPillReducer(s, {
      type: "bot_tool_done",
      sessionId: "s1",
      id: "call-batch",
    });
    expect(s.caption).toBeNull();
  });

  it("迟到 / 旧 turn 事件按 turnId 丢弃，不污染当前轮", () => {
    let s = run([
      transcript("t2", "新指令"),
      accepted("t2", "s1", "新指令"),
    ]);
    s = vcPillReducer(s, { type: "turn_accepted", turnId: "t1", sessionId: "s9", text: "旧" });
    s = vcPillReducer(s, {
      type: "turn_rejected",
      turnId: "t1",
      reason: "busy",
      message: "旧拒绝",
    });
    s = vcPillReducer(s, {
      type: "turn_failed",
      turnId: "t1",
      message: "旧失败",
    });
    expect(s.phase).toBe("working");
    expect(s.sessionId).toBe("s1");
    expect(s.transcript).toBe("新指令");
  });

  it("busy 拒绝覆盖 working 并清空流式正文；done 后迟到拒绝也能翻成错误卡", () => {
    let s = run([transcript(), accepted()]);
    s = vcPillReducer(s, {
      type: "bot_delta",
      sessionId: "s1",
      seq: 1,
      text: "别人的回复",
    });
    s = vcPillReducer(s, {
      type: "turn_rejected",
      turnId: "t1",
      reason: "busy",
      message: "当前对话正在回复中",
      sessionId: "s1",
    });
    expect(s.phase).toBe("error");
    expect(s.error?.reason).toBe("busy");
    expect(s.error?.openSettings).toBe(false);
    expect(s.reply).toBe("");

    // full.busy 与另一轮终态赛跑：终态先到时拒绝仍要覆盖
    let raced = run([transcript(), accepted()]);
    raced = vcPillReducer(raced, {
      type: "bot_turn_status",
      sessionId: "s1",
      status: "completed",
    });
    expect(raced.phase).toBe("done");
    raced = vcPillReducer(raced, {
      type: "turn_rejected",
      turnId: "t1",
      reason: "busy",
      message: "当前对话正在回复中",
      sessionId: "s1",
    });
    expect(raced.phase).toBe("error");
    expect(raced.error?.reason).toBe("busy");
  });

  it("握手超时转错误；迟到 accepted 可恢复，迟到 rejected 展示真实原因", () => {
    let s = run([transcript("t1")]);
    s = vcPillReducer(s, { type: "handshake_timeout", turnId: "t1" });
    expect(s.phase).toBe("error");
    expect(s.error?.reason).toBe("handshake_timeout");
    const recovered = vcPillReducer(s, accepted("t1"));
    expect(recovered.phase).toBe("working");
    expect(recovered.error).toBeNull();
    expect(recovered.reply).toBe("");

    const lateRejected = vcPillReducer(s, {
      type: "turn_rejected",
      turnId: "t1",
      reason: "no_session",
      message: "先打开一个聊天会话",
      sessionId: null,
    });
    expect(lateRejected.phase).toBe("error");
    expect(lateRejected.error?.reason).toBe("no_session");
  });

  it("turn_failed 保留已流出的回复并落到失败终态；终态后到达也能补上错误详情", () => {
    let s = run([transcript(), accepted()]);
    s = vcPillReducer(s, {
      type: "bot_delta",
      sessionId: "s1",
      seq: 1,
      text: "做了一半",
    });
    s = vcPillReducer(s, {
      type: "turn_failed",
      turnId: "t1",
      message: "网络断开",
    });
    expect(s.phase).toBe("done");
    expect(s.outcome).toBe("failed");
    expect(s.detail).toBe("网络断开");
    expect(s.reply).toBe("做了一半");

    let settled = run([transcript(), accepted()]);
    settled = vcPillReducer(settled, {
      type: "bot_turn_status",
      sessionId: "s1",
      status: "failed",
      detail: "",
    });
    settled = vcPillReducer(settled, {
      type: "turn_failed",
      turnId: "t1",
      message: "落库失败",
    });
    expect(settled.outcome).toBe("failed");
    expect(settled.detail).toBe("落库失败");
  });

  it("interrupted 终态映射已停止；bot-chat-report 只在 working 时替换并封口", () => {
    let s = run([transcript(), accepted()]);
    s = vcPillReducer(s, {
      type: "bot_report",
      sessionId: "s1",
      text: "汇报正文",
    });
    expect(s.reply).toBe("汇报正文");
    expect(s.final).toBe(true);

    // final 后 delta 不再追加
    s = vcPillReducer(s, {
      type: "bot_delta",
      sessionId: "s1",
      seq: 5,
      text: "晚到增量",
    });
    expect(s.reply).toBe("汇报正文");

    const interrupted = run([
      transcript(),
      accepted(),
      {
        type: "bot_turn_status",
        sessionId: "s1",
        status: "interrupted",
        detail: "用户停止",
      },
    ]);
    expect(interrupted.phase).toBe("done");
    expect(interrupted.outcome).toBe("interrupted");
    expect(interrupted.detail).toBe("用户停止");
  });

  it("vc-state 事件：识别后紧随的 idle 不清卡片；cancelled 只在非活跃期清空", () => {
    let s = run([transcript()]);
    s = vcPillReducer(s, { type: "vc_phase", payload: { phase: "idle" } });
    expect(s.phase).toBe("sending");
    expect(s.transcript).toBe("帮我打开计算器");

    s = vcPillReducer(s, accepted());
    s = vcPillReducer(s, {
      type: "vc_phase",
      payload: { phase: "cancelled" },
    });
    expect(s.phase).toBe("working");

    const idleCancelled = run([
      transcript(),
      accepted(),
      { type: "vc_phase", payload: { phase: "cancelled" } },
    ]);
    expect(idleCancelled.phase).toBe("working");

    const recording = run([{ type: "vc_phase", payload: { phase: "recording" } }]);
    expect(recording.phase).toBe("recording");
    const back = vcPillReducer(recording, {
      type: "vc_phase",
      payload: { phase: "cancelled" },
    });
    expect(back.phase).toBe("idle");

    const asrError = run([
      { type: "vc_phase", payload: { phase: "error", code: "no_speech", message: "没有识别到语音" } },
    ]);
    expect(asrError.phase).toBe("error");
    expect(asrError.error?.openSettings).toBe(true);
  });

  it("stop_requested 只在 working 生效；dismiss 不打断进行中回合", () => {
    let s = run([transcript(), accepted()]);
    s = vcPillReducer(s, { type: "stop_requested" });
    expect(s.statusDetail).toBe("正在停止…");
    expect(s.caption).toBeNull();

    s = vcPillReducer(s, { type: "dismiss" });
    expect(s.phase).toBe("working");

    const sending = vcPillReducer(run([transcript()]), { type: "dismiss" });
    expect(sending.phase).toBe("sending");

    const done = vcPillReducer(
      run([
        transcript(),
        accepted(),
        { type: "bot_turn_status", sessionId: "s1", status: "completed" },
      ]),
      { type: "dismiss" },
    );
    expect(done.phase).toBe("idle");
    expect(done.turnId).toBeNull();
  });

  it("bot-ask 只在 working 且同会话生效：记录问题/选项/假设，重复 qid 幂等", () => {
    type AskAction = Extract<VcPillAction, { type: "ask_asked" }>;
    const ask = (over: Partial<AskAction> = {}): VcPillAction => ({
      type: "ask_asked",
      sessionId: "s1",
      questionId: "q1",
      question: "用哪个方案？",
      why: "需要你定方向",
      options: [" 甲方案 ", "甲方案", " ", "乙方案"],
      assumption: "甲方案",
      ...over,
    });

    // 非 working 阶段忽略（还没绑定会话）
    const sending = run([transcript()]);
    expect(vcPillReducer(sending, ask()).ask).toBeNull();

    let s = run([transcript(), accepted()]);
    s = vcPillReducer(s, ask({ sessionId: "other" }));
    expect(s.ask).toBeNull();

    s = vcPillReducer(s, ask());
    expect(s.ask).toEqual({
      questionId: "q1",
      question: "用哪个方案？",
      why: "需要你定方向",
      options: ["甲方案", "乙方案"],
      assumption: "甲方案",
      source: null,
      resolved: null,
    });

    // 并入终态后同 qid 重放不得复活
    s = vcPillReducer(s, {
      type: "ask_resolved",
      sessionId: "s1",
      questionId: "q1",
      action: "answer",
      answer: "乙方案",
    });
    const replayed = vcPillReducer(s, ask());
    expect(replayed.ask?.resolved).toEqual({
      action: "answer",
      answer: "乙方案",
    });
  });

  it("ask_resolved 按 qid 并入终态：错会话/未知 qid/重复终态忽略；新提问替换旧卡", () => {
    const asked = run([
      transcript(),
      accepted(),
      {
        type: "ask_asked",
        sessionId: "s1",
        questionId: "q1",
        question: "去哪？",
        options: ["北京"],
        assumption: "北京",
      },
    ]);
    let s = vcPillReducer(asked, {
      type: "ask_resolved",
      sessionId: "s2",
      questionId: "q1",
      action: "answer",
      answer: "上海",
    });
    expect(s.ask?.resolved).toBeNull();

    s = vcPillReducer(s, {
      type: "ask_resolved",
      sessionId: "s1",
      questionId: "q9",
      action: "expired",
    });
    expect(s.ask?.resolved).toBeNull();

    s = vcPillReducer(s, {
      type: "ask_resolved",
      sessionId: "s1",
      questionId: "q1",
      action: "assume",
      answer: "忽略非 answer 动作的文本",
    });
    expect(s.ask?.resolved).toEqual({ action: "assume", answer: null });

    // 已有终态不被后到事件覆盖
    s = vcPillReducer(s, {
      type: "ask_resolved",
      sessionId: "s1",
      questionId: "q1",
      action: "expired",
    });
    expect(s.ask?.resolved?.action).toBe("assume");

    // 新一轮提问替换旧卡（旧终态不带过来）
    s = vcPillReducer(s, {
      type: "ask_asked",
      sessionId: "s1",
      questionId: "q2",
      question: "几个人？",
      options: [],
      assumption: "两人",
      source: "mcp_elicit",
    });
    expect(s.ask).toEqual({
      questionId: "q2",
      question: "几个人？",
      why: null,
      options: [],
      assumption: "两人",
      source: "mcp_elicit",
      resolved: null,
    });
  });

  it("回合终态清空 ask；stop_requested 先保留等后端发 resolved 终态", () => {
    const base = run([
      transcript(),
      accepted(),
      {
        type: "ask_asked",
        sessionId: "s1",
        questionId: "q1",
        question: "继续吗？",
        options: ["继续"],
        assumption: "继续",
      },
    ]);
    const stopping = vcPillReducer(base, { type: "stop_requested" });
    expect(stopping.ask?.questionId).toBe("q1");

    const failed = vcPillReducer(base, {
      type: "turn_failed",
      turnId: "t1",
      message: "网络断开",
    });
    expect(failed.phase).toBe("done");
    expect(failed.ask).toBeNull();

    const rejected = vcPillReducer(base, {
      type: "turn_rejected",
      turnId: "t1",
      reason: "busy",
      message: "当前对话正在回复中",
      sessionId: "s1",
    });
    expect(rejected.ask).toBeNull();

    const finished = vcPillReducer(base, {
      type: "bot_turn_status",
      sessionId: "s1",
      status: "completed",
      detail: "",
    });
    expect(finished.phase).toBe("done");
    expect(finished.ask).toBeNull();

    const recording = vcPillReducer(base, {
      type: "vc_phase",
      payload: { phase: "recording" },
    });
    expect(recording.ask).toBeNull();
  });

  it("vc-confirm 只在 working 生效：置待确认，停止/工具完成/终态清除，非法载荷忽略", () => {
    const base = run([transcript(), accepted()]);
    const sending = run([transcript()]);
    expect(
      vcPillReducer(sending, {
        type: "confirm_required",
        id: "c1",
        tool: "ui_click",
        detail: "点击删除",
      }).confirm,
    ).toBeNull();

    const pending = vcPillReducer(base, {
      type: "confirm_required",
      id: "c1",
      tool: " ui_click ",
      detail: " 点击删除 ",
    });
    expect(pending.confirm).toEqual({
      id: "c1",
      tool: "ui_click",
      detail: "点击删除",
    });

    // 空 id / 空 tool 忽略；再次确认替换上一条
    expect(
      vcPillReducer(pending, {
        type: "confirm_required",
        id: "",
        tool: "ui_type",
        detail: "",
      }).confirm?.id,
    ).toBe("c1");
    const second = vcPillReducer(pending, {
      type: "confirm_required",
      id: "c2",
      tool: "ui_type",
      detail: "",
    });
    expect(second.confirm?.tool).toBe("ui_type");

    expect(
      vcPillReducer(pending, { type: "stop_requested" }).confirm,
    ).toBeNull();
    expect(
      vcPillReducer(pending, {
        type: "bot_tool_done",
        sessionId: "s1",
        id: "tool-1",
      }).confirm,
    ).toBeNull();
    expect(
      vcPillReducer(pending, {
        type: "bot_turn_status",
        sessionId: "s1",
        status: "completed",
      }).confirm,
    ).toBeNull();
  });
})
