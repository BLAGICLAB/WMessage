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
    expect(asrError.error?.openSettings).toBe(false);

    // 设置类错误码（大小写兼容）才引导去设置页
    for (const code of ["VC_MIC_DENIED", "vc_disabled", "blocked_app"]) {
      const e = run([
        { type: "vc_phase", payload: { phase: "error", code, message: "错" } },
      ]);
      expect(e.error?.openSettings).toBe(true);
    }
    const pending = run([
      {
        type: "vc_phase",
        payload: { phase: "error", code: "turn_pending", message: "稍候" },
      },
    ]);
    expect(pending.error?.openSettings).toBe(false);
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
    expect(recording.phase).toBe("working");
    expect(recording.ask?.questionId).toBe("q1");
    expect(recording.askVoicePhase).toBe("recording");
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
      kind: "danger",
      reason: null,
      severity: null,
      trustApp: null,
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

    // 停止中保留确认卡（卡面切「正在停止…」并禁用按钮）；由后端
    // vc-confirm-resolved 或终态收敛清除，停止失败时用户仍可继续操作
    const stopping = vcPillReducer(pending, { type: "stop_requested" });
    expect(stopping.stopping).toBe(true);
    expect(stopping.confirm?.id).toBe("c1");
    expect(
      vcPillReducer(stopping, { type: "stop_failed" }).confirm?.id,
    ).toBe("c1");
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

  it("vc-confirm 携带分级元数据：kind/reason/severity/trustApp 规范化，同 id 重放幂等", () => {
    const base = run([transcript(), accepted()]);
    const s = vcPillReducer(base, {
      type: "confirm_required",
      id: "c-meta",
      tool: "ui_click",
      detail: " 在「Chrome」里点击「购买」 ",
      kind: "danger",
      reason: " untrusted_app ",
      severity: " normal ",
      trustApp: " Google Chrome ",
      sessionId: "s1",
      turnId: "t1",
    });
    expect(s.confirm).toEqual({
      id: "c-meta",
      tool: "ui_click",
      detail: "在「Chrome」里点击「购买」",
      kind: "danger",
      reason: "untrusted_app",
      severity: "normal",
      trustApp: "Google Chrome",
    });
    expect(
      vcPillReducer(s, {
        type: "confirm_required",
        id: "c-meta",
        tool: "ui_click",
        detail: "同 id 重放不得覆盖当前确认卡",
        sessionId: "s1",
        turnId: "t1",
      }),
    ).toBe(s);

    const file = vcPillReducer(base, {
      type: "confirm_required",
      id: "c-file",
      tool: "read_text_file",
      detail: "读取白名单外路径",
      kind: "file_access",
      reason: "file_access",
      severity: "normal",
    });
    expect(file.confirm?.kind).toBe("file_access");
    expect(file.confirm?.trustApp).toBeNull();
  });

  it("accepted 先于 transcript 到达：从 idle/finalizing 直接进 working，迟到 transcript 只补正文", () => {
    const fromIdle = run([accepted("t1", "s1", "打开计算器")]);
    expect(fromIdle.phase).toBe("working");
    expect(fromIdle.turnId).toBe("t1");
    expect(fromIdle.sessionId).toBe("s1");
    expect(fromIdle.transcript).toBe("打开计算器");
    expect(fromIdle.handshakePending).toBe(false);

    const fromFinalizing = run([
      { type: "vc_phase", payload: { phase: "finalizing" } },
      accepted("t1", "s1", "打开计算器"),
    ]);
    expect(fromFinalizing.phase).toBe("working");
    expect(fromFinalizing.transcript).toBe("打开计算器");

    // 同回合迟到 transcript：保留 working / 会话，只更新转录正文
    const patched = vcPillReducer(fromFinalizing, transcript("t1", "打开计算器吧"));
    expect(patched.phase).toBe("working");
    expect(patched.sessionId).toBe("s1");
    expect(patched.transcript).toBe("打开计算器吧");
    expect(patched.handshakePending).toBe(false);

    // 空文本不覆盖已有转录
    expect(vcPillReducer(patched, transcript("t1", "")).transcript).toBe("打开计算器吧");

    // 录音中不接受 accepted，避免旧回合劫持新录音
    const recording = run([
      { type: "vc_phase", payload: { phase: "recording" } },
      accepted("t1", "s1"),
    ]);
    expect(recording.phase).toBe("recording");
  });

  it("snapshot_phase 只在本地 idle 时对齐；过期快照不得冲掉事件流已推进的状态", () => {
    expect(
      vcPillReducer(INITIAL_VC_PILL_STATE, {
        type: "snapshot_phase",
        payload: { phase: "idle" },
      }),
    ).toBe(INITIAL_VC_PILL_STATE);

    const rec = vcPillReducer(INITIAL_VC_PILL_STATE, {
      type: "snapshot_phase",
      payload: { phase: "recording" },
    });
    expect(rec.phase).toBe("recording");

    const err = vcPillReducer(INITIAL_VC_PILL_STATE, {
      type: "snapshot_phase",
      payload: { phase: "error", code: "VC_MIC_DENIED", message: "麦克风" },
    });
    expect(err.phase).toBe("error");
    expect(err.error?.openSettings).toBe(true);

    // 录音中收到过期 idle / error 快照：保持录音
    expect(
      vcPillReducer(rec, {
        type: "snapshot_phase",
        payload: { phase: "idle" },
      }).phase,
    ).toBe("recording");

    // 已进入 working：过期 idle / finalizing / error 快照一律忽略
    const working = run([transcript(), accepted()]);
    for (const payload of [
      { phase: "idle" },
      { phase: "finalizing" },
      { phase: "error", code: "VC_MIC_DENIED", message: "x" },
    ] as const) {
      expect(
        vcPillReducer(working, { type: "snapshot_phase", payload }).phase,
      ).toBe("working");
    }
  });

  it("stopping 独立于字幕：状态更新不清停止态，stop_failed 恢复可再点，终态/accepted 收敛", () => {
    const stopped = run([transcript(), accepted(), { type: "stop_requested" }]);
    expect(stopped.stopping).toBe(true);

    // 后端状态字幕更新不清 stopping
    let s = vcPillReducer(stopped, {
      type: "bot_turn_status",
      sessionId: "s1",
      status: "running",
      detail: "正在思考",
    });
    expect(s.stopping).toBe(true);
    expect(s.statusDetail).toBe("正在思考");

    const failed = vcPillReducer(s, { type: "stop_failed" });
    expect(failed.stopping).toBe(false);
    expect(failed.statusDetail).toBeNull();
    expect(failed.phase).toBe("working");

    // 未停止 / 非 working 时 stop_failed 不改状态
    expect(vcPillReducer(failed, { type: "stop_failed" })).toBe(failed);
    expect(
      vcPillReducer(run([transcript()]), { type: "stop_failed" }).phase,
    ).toBe("sending");

    // 各终态都清 stopping
    const completed = vcPillReducer(stopped, {
      type: "bot_turn_status",
      sessionId: "s1",
      status: "completed",
    });
    expect(completed.stopping).toBe(false);
    const failedTurn = vcPillReducer(stopped, {
      type: "turn_failed",
      turnId: "t1",
      message: "中断",
    });
    expect(failedTurn.stopping).toBe(false);
    const rejected = vcPillReducer(stopped, {
      type: "turn_rejected",
      turnId: "t1",
      reason: "busy",
      message: "忙",
      sessionId: "s1",
    });
    expect(rejected.stopping).toBe(false);

    // 停止中不接受迟到的 vc-confirm
    const confirming = vcPillReducer(stopped, {
      type: "confirm_required",
      id: "c1",
      tool: "ui_click",
      detail: "点击删除",
      sessionId: "s1",
      turnId: "t1",
    });
    expect(confirming.confirm).toBeNull();

    // accepted 重试清 stopping
    expect(vcPillReducer(stopped, accepted("t1", "s1")).stopping).toBe(false);
  });

  it("vc-confirm 归属校验：错会话/错回合忽略，confirm_resolved 只清匹配 id", () => {
    const base = run([transcript(), accepted()]);
    expect(
      vcPillReducer(base, {
        type: "confirm_required",
        id: "c1",
        tool: "ui_click",
        detail: "点击删除",
        sessionId: "s2",
        turnId: "t1",
      }).confirm,
    ).toBeNull();
    expect(
      vcPillReducer(base, {
        type: "confirm_required",
        id: "c1",
        tool: "ui_click",
        detail: "点击删除",
        sessionId: "s1",
        turnId: "t0",
      }).confirm,
    ).toBeNull();

    const s = vcPillReducer(base, {
      type: "confirm_required",
      id: "c1",
      tool: "ui_click",
      detail: "点击删除",
      sessionId: "s1",
      turnId: "t1",
    });
    expect(s.confirm?.id).toBe("c1");
    expect(s.statusDetail).toBeNull();

    // 旧 id 的 resolved 不清当前确认；匹配的才清
    expect(vcPillReducer(s, { type: "confirm_resolved", id: "c0" }).confirm?.id).toBe(
      "c1",
    );
    const resolved = vcPillReducer(s, { type: "confirm_resolved", id: "c1" });
    expect(resolved.confirm).toBeNull();
    expect(resolved.phase).toBe("working");
  });
  it("视觉降级说明按会话与 turn 围栏写入并保留到完成态，新一轮清空", () => {
    let s = run([transcript("t1", "帮我点发送"), accepted("t1", "s1", "帮我点发送")]);
    s = vcPillReducer(s, {
      type: "vision_fallback",
      sessionId: "s2",
      detail: "别的会话",
    });
    expect(s.visionNote).toBeNull();
    s = vcPillReducer(s, {
      type: "vision_fallback",
      sessionId: "s1",
      voiceTurnId: "t0",
      detail: "旧回合",
    });
    expect(s.visionNote).toBeNull();

    s = vcPillReducer(s, {
      type: "vision_fallback",
      sessionId: "s1",
      voiceTurnId: "t1",
      detail: "当前模型（x）不支持看图，本轮只用控件树文本",
    });
    expect(s.visionNote).toBe("当前模型（x）不支持看图，本轮只用控件树文本");

    s = vcPillReducer(s, {
      type: "bot_turn_status",
      sessionId: "s1",
      status: "completed",
      detail: "",
    });
    expect(s.phase).toBe("done");
    expect(s.visionNote).toBe("当前模型（x）不支持看图，本轮只用控件树文本");

    // 新一轮转录重置状态（说明不跨轮残留）
    s = vcPillReducer(s, transcript("t2", "下一轮"));
    expect(s.visionNote).toBeNull();

    // 非 working 阶段到达的降级事件忽略
    const idle = vcPillReducer(INITIAL_VC_PILL_STATE, {
      type: "vision_fallback",
      sessionId: "s1",
      detail: "迟到",
    });
    expect(idle.visionNote).toBeNull();
  });

})

describe("vcPillReducer 暂停卡（hook 同源 reducer）", () => {
  it("暂停卡 30 秒自动收起语义由 paused_dismiss 落地，PTT 回待命", () => {
    let s = run([
      { type: "transcript", turnId: "t1", text: "打开设置" },
      { type: "turn_accepted", turnId: "t1", sessionId: "s1", text: "打开设置" },
      { type: "paused", reason: "mouse", turnId: "t1" },
    ]);
    expect(s.paused).toBe(true);
    s = vcPillReducer(s, { type: "paused_dismiss" });
    expect(s.phase).toBe("idle");
    expect(s.paused).toBe(false);
    expect(s.handsFree).toBe(false);
  });
});

describe("vcPillReducer 语音确认（PTT 录音阶段保留确认卡）", () => {
  it("working+confirm 时 recording/finalizing 置录音答复阶段且不清确认卡；idle/cancel 清提示，resolved 清确认", () => {
    const base = run([
      transcript("t1", "帮我点发送"),
      accepted("t1", "s1", "帮我点发送"),
      {
        type: "confirm_required",
        id: "c1",
        tool: "ui_click",
        detail: "点击发送",
        sessionId: "s1",
        turnId: "t1",
      },
    ]);
    expect(base.phase).toBe("working");
    expect(base.confirm?.id).toBe("c1");
    expect(base.confirmVoicePhase).toBeNull();

    const recording = vcPillReducer(base, {
      type: "vc_phase",
      payload: { phase: "recording" },
    });
    expect(recording.phase).toBe("working");
    expect(recording.confirm?.id).toBe("c1");
    expect(recording.confirmVoicePhase).toBe("recording");

    const partial = vcPillReducer(recording, {
      type: "partial",
      utteranceId: "u-answer",
      seq: 1,
      text: "确认",
    });
    expect(partial.phase).toBe("working");
    expect(partial.confirm?.id).toBe("c1");
    expect(partial.partial).toBe("确认");
    expect(partial.confirmVoicePhase).toBe("recording");

    const finalizing = vcPillReducer(partial, {
      type: "vc_phase",
      payload: { phase: "finalizing" },
    });
    expect(finalizing.phase).toBe("working");
    expect(finalizing.confirm?.id).toBe("c1");
    expect(finalizing.confirmVoicePhase).toBe("finalizing");

    const idle = vcPillReducer(finalizing, {
      type: "vc_phase",
      payload: { phase: "idle" },
    });
    expect(idle.phase).toBe("working");
    expect(idle.confirm?.id).toBe("c1");
    expect(idle.confirmVoicePhase).toBeNull();
    expect(idle.partial).toBe("");

    const cancelled = vcPillReducer(recording, {
      type: "vc_phase",
      payload: { phase: "cancelled" },
    });
    expect(cancelled.phase).toBe("working");
    expect(cancelled.confirm?.id).toBe("c1");
    expect(cancelled.confirmVoicePhase).toBeNull();

    const resolved = vcPillReducer(idle, {
      type: "confirm_resolved",
      id: "c1",
    });
    expect(resolved.phase).toBe("working");
    expect(resolved.confirm).toBeNull();
    expect(resolved.confirmVoicePhase).toBeNull();

    // 没有确认卡时 recording 照旧进入录音态（普通按下不受影响）
    const plain = run([
      transcript("t2", "打开设置"),
      accepted("t2", "s1", "打开设置"),
    ]);
    expect(
      vcPillReducer(plain, {
        type: "vc_phase",
        payload: { phase: "recording" },
      }).phase,
    ).toBe("recording");
  });
});

describe("vcPillReducer 语音作答（PTT 录音阶段保留提问卡）", () => {
  const openAsk = (): VcPillState =>
    run([
      transcript("t1", "帮我选一个方案"),
      accepted("t1", "s1", "帮我选一个方案"),
      {
        type: "ask_asked",
        sessionId: "s1",
        questionId: "q1",
        question: "选哪个方案？",
        options: ["甲方案", "乙方案"],
        assumption: "甲方案",
      },
    ]);

  it("working+ask 时 recording/finalizing 置作答阶段且不清提问卡；idle/cancel/error 清提示保留卡", () => {
    const base = openAsk();
    expect(base.phase).toBe("working");
    expect(base.ask?.questionId).toBe("q1");
    expect(base.askVoicePhase).toBeNull();

    const recording = vcPillReducer(base, {
      type: "vc_phase",
      payload: { phase: "recording" },
    });
    expect(recording.phase).toBe("working");
    expect(recording.ask?.questionId).toBe("q1");
    expect(recording.askVoicePhase).toBe("recording");

    const partial = vcPillReducer(recording, {
      type: "partial",
      utteranceId: "u-answer",
      seq: 1,
      text: "选 B",
    });
    expect(partial.phase).toBe("working");
    expect(partial.ask?.questionId).toBe("q1");
    expect(partial.partial).toBe("选 B");
    expect(partial.askVoicePhase).toBe("recording");

    const finalizing = vcPillReducer(partial, {
      type: "vc_phase",
      payload: { phase: "finalizing" },
    });
    expect(finalizing.phase).toBe("working");
    expect(finalizing.ask?.questionId).toBe("q1");
    expect(finalizing.askVoicePhase).toBe("finalizing");

    const idle = vcPillReducer(finalizing, {
      type: "vc_phase",
      payload: { phase: "idle" },
    });
    expect(idle.phase).toBe("working");
    expect(idle.ask?.questionId).toBe("q1");
    expect(idle.askVoicePhase).toBeNull();
    expect(idle.partial).toBe("");

    const cancelled = vcPillReducer(recording, {
      type: "vc_phase",
      payload: { phase: "cancelled" },
    });
    expect(cancelled.phase).toBe("working");
    expect(cancelled.ask?.questionId).toBe("q1");
    expect(cancelled.askVoicePhase).toBeNull();

    const failed = vcPillReducer(recording, {
      type: "vc_phase",
      payload: {
        phase: "error",
        code: "asr_unavailable",
        message: "识别暂不可用",
      },
    });
    expect(failed.phase).toBe("working");
    expect(failed.ask?.questionId).toBe("q1");
    expect(failed.askVoicePhase).toBeNull();
    expect(failed.error).toBeNull();
  });

  it("非作答录音阶段不接收 partial；新提问 / 终态 / 回合失败清空作答阶段", () => {
    const base = openAsk();
    const ignored = vcPillReducer(base, {
      type: "partial",
      utteranceId: "u-stray",
      seq: 1,
      text: "无关",
    });
    expect(ignored.partial).toBe("");

    const recording = vcPillReducer(base, {
      type: "vc_phase",
      payload: { phase: "recording" },
    });
    const nextAsk = vcPillReducer(recording, {
      type: "ask_asked",
      sessionId: "s1",
      questionId: "q2",
      question: "下一题？",
      options: ["继续"],
    });
    expect(nextAsk.ask?.questionId).toBe("q2");
    expect(nextAsk.askVoicePhase).toBeNull();

    const resolved = vcPillReducer(recording, {
      type: "ask_resolved",
      sessionId: "s1",
      questionId: "q1",
      action: "answer",
      answer: "乙方案",
    });
    expect(resolved.ask?.resolved?.answer).toBe("乙方案");
    expect(resolved.askVoicePhase).toBeNull();

    const rejected = vcPillReducer(recording, {
      type: "turn_rejected",
      turnId: "t1",
      reason: "busy",
      message: "忙",
    });
    expect(rejected.ask).toBeNull();
    expect(rejected.askVoicePhase).toBeNull();

    const failed = vcPillReducer(recording, {
      type: "turn_failed",
      turnId: "t1",
      message: "模型失败",
    });
    expect(failed.ask).toBeNull();
    expect(failed.askVoicePhase).toBeNull();
  });
});
