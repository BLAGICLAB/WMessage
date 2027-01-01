/** 后端 vc-state 线协议（与 Rust VcPhase 的 tag=phase 序列化一致） */
export type VcPhasePayload =
  | { phase: "idle" }
  | { phase: "recording" }
  | { phase: "finalizing" }
  | { phase: "error"; code: string; message: string }
  | { phase: "cancelled" };

/** 浮窗阶段：待命 / 录音 / 识别 / 发送中 / 机器人执行或回复 / 终态卡片 / 错误卡片 */
type VcPillPhase =
  | "idle"
  | "recording"
  | "finalizing"
  | "sending"
  | "working"
  | "done"
  | "error";

type VcPillError = {
  message: string;
  /** 后端 vc-state 的前置 / ASR 错误：点按打开设置；拒绝 / 超时类错误走卡片按钮 */
  openSettings: boolean;
  reason?: string;
};

type VcPillOutcome = "completed" | "interrupted" | "failed";

type VcPillAskResolvedAction = "answer" | "assume" | "dismiss" | "expired";

type VcPillAskResolved = {
  action: VcPillAskResolvedAction;
  answer: string | null;
};

/** 机器人提问（ask_user / MCP elicitation）：浮窗展示问题与选项并直接作答 */
export type VcPillAsk = {
  questionId: string;
  question: string;
  why: string | null;
  options: string[];
  assumption: string | null;
  /** 来源标记：mcp_elicit = MCP 输入请求（应答走 elicit_respond） */
  source: string | null;
  resolved: VcPillAskResolved | null;
};

/** 语音会话中需要用户确认的动作（由 vc-confirm 投影，浮窗确认卡内直接应答） */
export type VcPillConfirm = {
  id: string;
  tool: string;
  detail: string;
  /** danger | file_access */
  kind: string;
  /** 触发原因：untrusted_app / untitled_control / irreversible_action / enter_key / screen_target / generic_danger / file_access */
  reason: string | null;
  /** 分级：high = 高危；normal = 普通需确认（缺省按历史口径当高危） */
  severity: string | null;
  /** 仅名单外应用确认带：可点「始终信任此应用」写入名单 */
  trustApp: string | null;
};

export type VcPillState = {
  phase: VcPillPhase;
  /** 本轮语音 turn 标识（识别完成即确定，迟到事件按它丢弃） */
  turnId: string | null;
  transcript: string;
  /** 绑定的聊天会话（vc-turn-accepted 后才有） */
  sessionId: string | null;
  reply: string;
  /** 动作字幕（由 bot-tool* 映射的人话，不展示参数 / 思考链） */
  caption: string | null;
  /** 回合状态详情（后端 turnDetail，如「正在思考 · 第 N 轮」） */
  statusDetail: string | null;
  activeToolId: string | null;
  /** 是否已拿到终稿（终稿替换流式正文后不再追加 delta） */
  final: boolean;
  /** 终态已到、终稿行（bot-msg-upserted）还没到：只收第一条 assistant 终稿 */
  awaitingFinal: boolean;
  outcome: VcPillOutcome | null;
  detail: string | null;
  error: VcPillError | null;
  /** 已应用的 delta 序号（同会话内去重） */
  lastDeltaSeq: number;
  /** transcript 已到但尚未收到 accepted/rejected：8 秒握手超时兜底 */
  handshakePending: boolean;
  /** 当前提问（提问阻塞模型轮，同一时刻至多一张；答完保留结论到下一问/回合收尾） */
  ask: VcPillAsk | null;
  /** 当前待确认动作（只由浮窗确认卡呈现并应答） */
  confirm: VcPillConfirm | null;
  /** 确认卡悬挂时 PTT 语音答复的录音阶段（不改变 working 主阶段） */
  confirmVoicePhase: "recording" | "finalizing" | null;
  /** 提问卡悬挂时 PTT 语音作答的录音阶段（不改变 working 主阶段） */
  askVoicePhase: "recording" | "finalizing" | null;
  /** 已请求停止、等待后端收敛：独立于 statusDetail，不被工具/状态字幕清掉 */
  stopping: boolean;
  /** 视觉降级说明（模型不能看图或探针失败时由 vc-vision-fallback 写入，保留到完成卡片） */
  visionNote: string | null;
  /** 当前句临时识别文字（只做视觉反馈，不参与发送/快车道/审计） */
  partial: string;
  /** 临时字所属句 id（首条 partial 绑定；错句/迟到丢弃） */
  partialUtteranceId: string | null;
  /** 已接收的临时字序号（同句必须递增） */
  partialSeq: number;
  /** 免提会话聆听中（后端 vc-session 事件维护；不跨重启保留） */
  handsFree: boolean;
  /** 开口打断已发出，等待旧轮停止与新终稿 */
  interrupting: boolean;
  /** 免提会话提示（如单句 30 秒截断），仅作展示 */
  notice: string | null;
  /** PTT 处理中重复按下时的轻提示（不改阶段，下一动作/免提即清空） */
  turnPendingNote: string | null;
  /** D-9 鼠标抢占暂停卡（检测到用户操作鼠标后覆盖当前卡片） */
  paused: boolean;
  /** 触发暂停的语音回合 id（按回合栅栏过滤迟到事件） */
  pausedTurnId: string | null;
};

const NO_PARTIAL = {
  partial: "",
  partialUtteranceId: null,
  partialSeq: 0,
} as const;

export const INITIAL_VC_PILL_STATE: VcPillState = {
  phase: "idle",
  turnId: null,
  transcript: "",
  sessionId: null,
  reply: "",
  caption: null,
  statusDetail: null,
  activeToolId: null,
  final: false,
  awaitingFinal: false,
  outcome: null,
  detail: null,
  error: null,
  lastDeltaSeq: 0,
  handshakePending: false,
  ask: null,
  confirm: null,
  confirmVoicePhase: null,
  askVoicePhase: null,
  stopping: false,
  visionNote: null,
  ...NO_PARTIAL,
  handsFree: false,
  interrupting: false,
  notice: null,
  turnPendingNote: null,
  paused: false,
  pausedTurnId: null,
};

export type VcPillAction =
  | { type: "vc_phase"; payload: VcPhasePayload }
  | {
      type: "session";
      active: boolean;
      handsFree?: boolean;
      notice?: string | null;
    }
  | {
      type: "barge_in";
      interruptedTurnId?: string | null;
      utteranceId?: string | null;
    }
  | { type: "partial"; utteranceId: string; seq: number; text: string }
  | { type: "paused"; reason?: string | null; turnId?: string | null }
  | { type: "paused_dismiss" }
  | { type: "transcript"; turnId: string; text: string }
  | { type: "turn_accepted"; turnId: string; sessionId: string; text: string }
  | {
      type: "turn_rejected";
      turnId: string;
      reason: string;
      message: string;
      sessionId?: string | null;
    }
  | { type: "turn_failed"; turnId: string; message: string }
  | { type: "handshake_timeout"; turnId: string }
  | { type: "stop_requested" }
  | { type: "stop_failed" }
  | { type: "snapshot_phase"; payload: VcPhasePayload }
  | {
      type: "confirm_required";
      id: string;
      tool: string;
      detail: string;
      kind?: string | null;
      reason?: string | null;
      severity?: string | null;
      trustApp?: string | null;
      sessionId?: string | null;
      turnId?: string | null;
    }
  | { type: "confirm_resolved"; id: string }
  | {
      type: "bot_delta";
      sessionId: string;
      seq?: number | null;
      voiceTurnId?: string | null;
      text: string;
    }
  | { type: "bot_tool"; sessionId: string; id?: string | null; name?: string | null }
  | { type: "bot_tool_done"; sessionId: string; id?: string | null }
  | {
      type: "bot_ui_step";
      sessionId: string;
      index: number;
      total: number;
      action: string;
      status: string;
      detail?: string | null;
    }
  | { type: "bot_turn_status"; sessionId: string; status?: string | null; detail?: string | null }
  | { type: "bot_report"; sessionId: string; text: string }
  | {
      type: "bot_upserted";
      sessionId: string;
      voiceTurnId?: string | null;
      role?: string | null;
      content?: string | null;
    }
  | {
      type: "ask_asked";
      sessionId: string;
      questionId: string;
      question: string;
      why?: string | null;
      options: string[];
      assumption?: string | null;
      source?: string | null;
    }
  | {
      type: "ask_resolved";
      sessionId: string;
      questionId: string;
      action: VcPillAskResolvedAction;
      answer?: string | null;
    }
  | {
      type: "vision_fallback";
      sessionId: string;
      voiceTurnId?: string | null;
      detail?: string | null;
    }
  | { type: "dismiss" };

const TOOL_ACTIONS: Record<string, string> = {
  ui_inspect: "查看界面",
  ui_click: "点击控件",
  ui_type: "输入文字",
  ui_key: "按键",
  ui_scroll: "滚动",
  ui_batch: "批量操作界面",
  screenshot: "看屏幕",
  list_windows: "查找窗口",
  activate_window: "切换窗口",
  wait_for_element: "等待界面元素",
  open_url: "打开链接",
  open_app: "打开应用",
  clipboard_write: "写入剪贴板",
  copy_file_to_clipboard: "写入剪贴板",
  read_text_file: "读取文件",
  read_own_card: "读取文件",
  grep_files: "读取文件",
  list_files: "读取文件",
  lookup_receipt: "读取文件",
  ast_inspect: "读取文件",
  edit_file: "编辑文件",
  write_file: "写入文件",
  write_artifact_file: "写入文件",
  manage_file: "整理文件",
  reveal_path: "定位文件",
  pack_archive: "打包文件",
  unpack_archive: "解压文件",
  run_python: "运行脚本",
  http_request: "查询网络",
  fetch_url: "查询网络",
  web_search: "查询网络",
  apps_invoke: "运行程序",
  apps_list: "查看程序",
  apps_create: "创建程序",
  apps_update_files: "更新程序",
  create_word: "生成文档",
  create_excel: "生成文档",
  create_ppt: "生成文档",
  create_pdf: "生成文档",
  create_word_revisions: "生成文档",
  extract_document: "读取文档",
  ocr_image: "识别图片",
  ask_user: "等待你回答",
  update_plan: "更新计划",
  complete_task: "更新任务",
  create_task: "更新任务",
  edit_task: "更新任务",
  delete_task: "更新任务",
  query_tasks: "查询任务",
  query_single_task: "查询任务",
  spawn_subagent: "处理子任务",
  check_subagent: "处理子任务",
  resume_subagent: "处理子任务",
  cancel_subagent: "处理子任务",
  start_service: "管理服务",
  stop_service: "管理服务",
  list_services: "管理服务",
};

/** 语音回合可达工具名 → 动作人话（不暴露参数与思考链） */
export function toolActionLabel(name: string): string {
  return TOOL_ACTIONS[name] ?? "执行操作";
}

function fresh(prev?: VcPillState): VcPillState {
  return {
    ...INITIAL_VC_PILL_STATE,
    handsFree: prev?.handsFree ?? false,
    notice: prev?.notice ?? null,
  };
}

/** 清掉挂起卡片的语音作答阶段与临时字（无变化时返回原 state） */
function clearVoiceStage(
  state: VcPillState,
  field: "confirmVoicePhase" | "askVoicePhase",
): VcPillState {
  if (
    state[field] === null &&
    state.partial === "" &&
    state.partialUtteranceId === null &&
    state.partialSeq === 0
  ) {
    return state;
  }
  return field === "confirmVoicePhase"
    ? { ...state, ...NO_PARTIAL, confirmVoicePhase: null }
    : { ...state, ...NO_PARTIAL, askVoicePhase: null };
}

function matchesSession(state: VcPillState, sessionId: string): boolean {
  return state.sessionId !== null && state.sessionId === sessionId;
}

/** turn 级围栏：信封带 voiceTurnId 时必须命中当前语音回合（普通打字事件不带，保持兼容） */
function matchesTurn(
  state: VcPillState,
  voiceTurnId?: string | null,
): boolean {
  return !voiceTurnId || state.turnId === voiceTurnId;
}

/** 需要打开设置页处理的错误码（大小写兼容 CommandErrorCode 与手写 code）：
 *  模型 / 权限 / 前后置开关 / 遮蔽名单 / VAD 类才引导去设置；
 *  no_speech / turn_pending 等有别的出路，不把用户往设置页推 */
const SETTINGS_ERROR_CODES = new Set([
  "vc_disabled",
  "vc_ui_automation_off",
  "vc_mic_denied",
  "vc_model_unavailable",
  "vc_hotkey_taken",
  "blocked_app",
  "blocklist_unavailable",
  "vad_unavailable",
  "asr_unavailable",
]);

function errorOpensSettings(code: string): boolean {
  return SETTINGS_ERROR_CODES.has(code.trim().toLowerCase());
}

function terminalOutcome(status: string): VcPillOutcome {
  if (status === "completed") return "completed";
  if (status === "interrupted") return "interrupted";
  return "failed";
}

function normalizeAskOptions(raw: string[]): string[] {
  const out: string[] = [];
  for (const item of raw) {
    const opt = item.trim();
    if (opt && !out.includes(opt)) out.push(opt);
  }
  return out;
}

export function normalizeAskResolvedAction(
  raw: string,
): VcPillAskResolvedAction | null {
  switch (raw) {
    case "answer":
    case "assume":
    case "dismiss":
    case "expired":
      return raw;
    default:
      return null;
  }
}

export type VcConfirmWire = {
  id?: unknown;
  tool?: unknown;
  detail?: unknown;
  kind?: unknown;
  reason?: unknown;
  severity?: unknown;
  trustApp?: unknown;
  sessionId?: unknown;
  turnId?: unknown;
};

/** vc-confirm / vc_pending_confirms 行 → confirm_required 动作（字段缺失按兼容缺省） */
export function confirmRequiredAction(p: unknown): VcPillAction | null {
  if (!p || typeof p !== "object") return null;
  const r = p as VcConfirmWire;
  if (typeof r.id !== "string" || typeof r.tool !== "string") return null;
  return {
    type: "confirm_required",
    id: r.id,
    tool: r.tool,
    detail: typeof r.detail === "string" ? r.detail : "",
    kind: typeof r.kind === "string" ? r.kind : null,
    reason: typeof r.reason === "string" ? r.reason : null,
    severity: typeof r.severity === "string" ? r.severity : null,
    trustApp: typeof r.trustApp === "string" ? r.trustApp : null,
    sessionId: typeof r.sessionId === "string" ? r.sessionId : null,
    turnId: typeof r.turnId === "string" ? r.turnId : null,
  };
}

export function vcPillReducer(
  state: VcPillState,
  action: VcPillAction,
): VcPillState {
  switch (action.type) {
    case "vc_phase": {
      const p = action.payload;
      if (p.phase === "idle") {
        if (state.phase === "working" && state.confirm) {
          return clearVoiceStage(state, "confirmVoicePhase");
        }
        if (state.phase === "working" && state.ask) {
          return clearVoiceStage(state, "askVoicePhase");
        }
        if (state.phase === "recording" || state.phase === "finalizing") {
          return fresh(state);
        }
        // 识别完成紧随的 idle 不能把刚到的识别文字 / 回复卡片清掉
        return state;
      }
      if (p.phase === "cancelled") {
        if (state.phase === "working" && state.confirm) {
          return clearVoiceStage(state, "confirmVoicePhase");
        }
        if (state.phase === "working" && state.ask) {
          return clearVoiceStage(state, "askVoicePhase");
        }
        if (state.phase === "sending" || state.phase === "working") return state;
        return fresh(state);
      }
      if (p.phase === "recording") {
        // 待确认卡挂着时热键按下是语音答复（确认 / 取消）：不冲掉
        // working + 确认卡，只标记录音答复阶段供确认卡显示录音反馈
        if (state.phase === "working" && state.confirm) {
          return {
            ...state,
            confirmVoicePhase: "recording",
            turnPendingNote: null,
            ...NO_PARTIAL,
          };
        }
        // 待答提问卡挂着时热键按下是语音作答：保留提问卡，只标记录音阶段
        if (state.phase === "working" && state.ask && !state.ask.resolved) {
          return {
            ...state,
            askVoicePhase: "recording",
            turnPendingNote: null,
            ...NO_PARTIAL,
          };
        }
        return { ...fresh(state), phase: "recording" };
      }
      if (p.phase === "finalizing") {
        if (state.phase === "working" && state.confirm) {
          return {
            ...state,
            confirmVoicePhase: "finalizing",
            turnPendingNote: null,
          };
        }
        if (state.phase === "working" && state.ask && !state.ask.resolved) {
          return {
            ...state,
            askVoicePhase: "finalizing",
            turnPendingNote: null,
          };
        }
        return { ...fresh(state), phase: "finalizing" };
      }
      if (state.phase === "working" && state.confirm && !state.handsFree) {
        // PTT 语音答复阶段出错：确认卡交给后端超时 / 结果收口，只清录音提示
        return {
          ...clearVoiceStage(state, "confirmVoicePhase"),
          turnPendingNote: null,
        };
      }
      if (state.phase === "working" && state.ask && !state.handsFree) {
        // PTT 语音作答阶段出错：提问卡交给后端事件收口，只清录音提示
        return {
          ...clearVoiceStage(state, "askVoicePhase"),
          turnPendingNote: null,
        };
      }
      if (
        p.code === "turn_pending" &&
        !state.handsFree &&
        (state.phase === "sending" || state.phase === "working")
      ) {
        // 上一轮仍在处理：保留当前卡片，只用轻提示回应重复按下
        return { ...state, turnPendingNote: p.message };
      }
      if (state.phase === "sending" || state.phase === "working") {
        // 普通 PTT 保持现状不打断处理中卡片；免提错误需要盖住旧卡给错误反馈
        if (!state.handsFree) {
          return state.turnPendingNote === null
            ? state
            : { ...state, turnPendingNote: null };
        }
      }
      return {
        ...fresh(state),
        phase: "error",
        error: {
          message: p.message,
          openSettings: errorOpensSettings(p.code),
        },
      };
    }
    case "session": {
      if (!action.active || action.handsFree === false) {
        return fresh();
      }
      const notice =
        action.notice === undefined ? state.notice : action.notice;
      if (state.phase === "sending" || state.phase === "working") {
        return { ...state, handsFree: true, notice, turnPendingNote: null };
      }
      return { ...fresh(state), handsFree: true, notice };
    }
    case "barge_in": {
      if (!state.handsFree) return state;
      if (state.phase !== "working" && state.phase !== "sending") return state;
      if (
        action.interruptedTurnId &&
        state.turnId &&
        action.interruptedTurnId !== state.turnId
      ) {
        return state;
      }
      return {
        ...state,
        interrupting: true,
        stopping: true,
        caption: null,
        statusDetail: "正在听你改口…",
      };
    }
    case "snapshot_phase": {
      // 挂载快照只做初始对齐：本地已有状态（录音/识别/发送/工作/终态）时
      // 一律忽略，过期快照不得冲掉事件流里刚到的状态
      if (state.phase !== "idle") return state;
      const p = action.payload;
      if (p.phase === "recording") {
        return { ...fresh(state), phase: "recording" };
      }
      if (p.phase === "finalizing") {
        return { ...fresh(state), phase: "finalizing" };
      }
      if (p.phase === "error") {
        return {
          ...fresh(state),
          phase: "error",
          error: {
            message: p.message,
            openSettings: errorOpensSettings(p.code),
          },
        };
      }
      return state;
    }
    case "paused": {
      // 只接受鼠标抢占暂停；回合栅栏过滤上一轮迟到的暂停事件
      if (action.reason && action.reason !== "mouse") return state;
      if (action.turnId && state.turnId !== action.turnId) return state;
      if (
        state.phase !== "working" &&
        state.phase !== "sending" &&
        state.phase !== "done" &&
        !state.paused
      ) {
        return state;
      }
      return {
        ...state,
        paused: true,
        pausedTurnId: action.turnId ?? state.turnId,
        stopping: false,
        interrupting: false,
      };
    }
    case "paused_dismiss": {
      if (!state.paused) return state;
      // PTT 回待命；免提保持 handsFree（fresh 保留 handsFree/notice）回聆听
      return fresh(state);
    }
    case "partial": {
      // PTT 只在录音中接收；免提中任何阶段都能看到新句临时字并允许换句重绑
      const handsFree = state.handsFree;
      const answeringConfirm =
        state.phase === "working" &&
        state.confirm !== null &&
        state.confirmVoicePhase === "recording";
      const answeringAsk =
        state.phase === "working" &&
        state.ask !== null &&
        !state.ask.resolved &&
        state.askVoicePhase === "recording";
      if (
        !handsFree &&
        state.phase !== "recording" &&
        !answeringConfirm &&
        !answeringAsk
      ) {
        return state;
      }
      const uid = action.utteranceId.trim();
      if (!uid || !Number.isFinite(action.seq) || action.seq <= 0) return state;
      const text = action.text.trim();
      if (!text) return state;
      if (state.partialUtteranceId === uid) {
        if (action.seq <= state.partialSeq) return state;
      } else if (state.partialUtteranceId !== null && !handsFree) {
        return state;
      }
      return {
        ...state,
        partial: text,
        partialUtteranceId: uid,
        partialSeq: action.seq,
      };
    }
    case "transcript": {
      if (!action.turnId || typeof action.text !== "string") return state;
      // accepted 先到（同一回合已进 working / sending）：只补转录文本，不再重置阶段
      if (
        state.turnId === action.turnId &&
        (state.phase === "working" || state.phase === "sending")
      ) {
        return {
          ...state,
          transcript: action.text || state.transcript,
          turnPendingNote: null,
          ...NO_PARTIAL,
        };
      }
      return {
        ...fresh(state),
        phase: "sending",
        turnId: action.turnId,
        transcript: action.text,
        handshakePending: true,
      };
    }
    case "turn_accepted": {
      if (!action.turnId) return state;
      const fromTimeout =
        state.phase === "error" && state.error?.reason === "handshake_timeout";
      // 乱序兜底：accepted 可能先于 transcript 到达（此时停在 idle/finalizing），
      // 直接进 working，转录文本用 action.text 兜住；录音中不接受，避免劫持新录音
      const fromIdleOrFinalizing =
        state.phase === "idle" || state.phase === "finalizing";
      if (!fromIdleOrFinalizing && state.turnId !== action.turnId) return state;
      if (
        !fromIdleOrFinalizing &&
        state.phase !== "sending" &&
        state.phase !== "working" &&
        !fromTimeout
      ) {
        return state;
      }
      return {
        ...state,
        phase: "working",
        turnId: action.turnId,
        sessionId: action.sessionId,
        transcript: state.transcript || action.text,
        turnPendingNote: null,
        handshakePending: false,
        stopping: false,
        interrupting: false,
        error: null,
        reply: fromTimeout ? "" : state.reply,
        final: fromTimeout ? false : state.final,
        awaitingFinal: false,
        lastDeltaSeq: fromTimeout ? 0 : state.lastDeltaSeq,
        visionNote: fromTimeout ? null : state.visionNote,
      };
    }
    case "turn_rejected": {
      if (state.turnId !== action.turnId) return state;
      if (
        state.phase === "recording" ||
        state.phase === "finalizing" ||
        state.phase === "idle"
      ) {
        return state;
      }
      return {
        ...state,
        phase: "error",
        sessionId: action.sessionId ?? state.sessionId,
        turnPendingNote: null,
        handshakePending: false,
        stopping: false,
        interrupting: false,
        reply: "",
        caption: null,
        activeToolId: null,
        statusDetail: null,
        final: false,
        awaitingFinal: false,
        ask: null,
        confirm: null,
        askVoicePhase: null,
        visionNote: null,
        error: {
          message: action.message,
          openSettings: false,
          reason: action.reason,
        },
      };
    }
    case "turn_failed": {
      if (state.turnId !== action.turnId) return state;
      const fromTimeout =
        state.phase === "error" && state.error?.reason === "handshake_timeout";
      if (
        state.phase !== "sending" &&
        state.phase !== "working" &&
        state.phase !== "done" &&
        !fromTimeout
      ) {
        return state;
      }
      return {
        ...state,
        phase: "done",
        turnPendingNote: null,
        handshakePending: false,
        stopping: false,
        interrupting: false,
        awaitingFinal: false,
        outcome: "failed",
        detail: action.message || null,
        caption: null,
        activeToolId: null,
        statusDetail: null,
        ask: null,
        confirm: null,
        askVoicePhase: null,
        error: null,
      };
    }
    case "handshake_timeout": {
      if (state.turnId !== action.turnId) return state;
      if (!state.handshakePending || state.phase !== "sending") return state;
      return {
        ...state,
        phase: "error",
        turnPendingNote: null,
        handshakePending: false,
        error: {
          message: "发送状态未确认，请到主窗口查看",
          openSettings: false,
          reason: "handshake_timeout",
        },
      };
    }
    case "stop_requested": {
      if (state.phase !== "working") return state;
      return {
        ...state,
        stopping: true,
        caption: null,
        statusDetail: "正在停止…",
      };
    }
    case "stop_failed": {
      if (state.phase !== "working" || !state.stopping) return state;
      return { ...state, stopping: false, statusDetail: null };
    }
    case "confirm_required": {
      if (state.phase !== "working" || state.stopping) return state;
      // 带归属的确认只认当前回合：上一轮迟到的 vc-confirm 不得让浮窗转待确认
      if (action.sessionId && action.sessionId !== state.sessionId) return state;
      if (action.turnId && action.turnId !== state.turnId) return state;
      const tool = action.tool.trim();
      if (!action.id || !tool) return state;
      if (state.confirm?.id === action.id) return state;
      return {
        ...state,
        confirm: {
          id: action.id,
          tool,
          detail: action.detail.trim(),
          kind: action.kind?.trim() || "danger",
          reason: action.reason?.trim() || null,
          severity: action.severity?.trim() || null,
          trustApp: action.trustApp?.trim() || null,
        },
        confirmVoicePhase: null,
        ...NO_PARTIAL,
        statusDetail: null,
      };
    }
    case "confirm_resolved": {
      if (!state.confirm || state.confirm.id !== action.id) return state;
      return clearVoiceStage({ ...state, confirm: null }, "confirmVoicePhase");
    }
    case "bot_delta": {
      if (state.phase !== "working" || state.final) return state;
      if (!matchesSession(state, action.sessionId)) return state;
      if (!matchesTurn(state, action.voiceTurnId)) return state;
      if (!action.text) return state;
      if (
        action.seq != null &&
        Number.isFinite(action.seq) &&
        action.seq <= state.lastDeltaSeq
      ) {
        return state;
      }
      return {
        ...state,
        reply: state.reply + action.text,
        lastDeltaSeq:
          action.seq != null && Number.isFinite(action.seq)
            ? action.seq
            : state.lastDeltaSeq,
      };
    }
    case "bot_tool": {
      if (state.phase !== "working") return state;
      if (!matchesSession(state, action.sessionId)) return state;
      const name = action.name?.trim() ?? "";
      return {
        ...state,
        activeToolId: action.id ?? state.activeToolId,
        caption: name ? `正在${toolActionLabel(name)}` : state.caption ?? "正在执行操作",
      };
    }
    case "bot_tool_done": {
      if (state.phase !== "working") return state;
      if (!matchesSession(state, action.sessionId)) return state;
      if (
        state.activeToolId !== null &&
        action.id != null &&
        action.id !== state.activeToolId
      ) {
        return state;
      }
      return { ...state, activeToolId: null, caption: null, confirm: null };
    }
    case "bot_ui_step": {
      if (state.phase !== "working") return state;
      if (!matchesSession(state, action.sessionId)) return state;
      if (
        !Number.isFinite(action.index) ||
        !Number.isFinite(action.total) ||
        action.index < 1 ||
        action.total < 1 ||
        action.index > action.total
      ) {
        return state;
      }
      const name = action.action.trim();
      const label = toolActionLabel(name);
      const head = `批量操作 ${action.index}/${action.total}`;
      let caption: string;
      switch (action.status) {
        case "running":
          caption = `${head}：${label}`;
          break;
        case "ok":
          caption = `${head} 完成：${label}`;
          break;
        case "warn":
          caption = `${head} 完成（有提示）：${label}`;
          break;
        case "failed":
          caption = `${head} 失败：${label}`;
          break;
        case "denied":
          caption = `${head} 被拒绝：${label}`;
          break;
        case "skipped":
          caption = `${head} 已跳过：${label}`;
          break;
        default:
          caption = `${head}：${label}`;
          break;
      }
      return { ...state, caption };
    }
    case "ask_asked": {
      if (state.phase !== "working") return state;
      if (!matchesSession(state, action.sessionId)) return state;
      if (!action.questionId || !action.question.trim()) return state;
      // 同 qid 重放（实时与回放重叠）保持原样，不把已并入的终态复活
      if (state.ask?.questionId === action.questionId) return state;
      return {
        ...state,
        ask: {
          questionId: action.questionId,
          question: action.question,
          why: action.why?.trim() || null,
          options: normalizeAskOptions(action.options),
          assumption: action.assumption?.trim() || null,
          source: action.source ?? null,
          resolved: null,
        },
        askVoicePhase: null,
      };
    }
    case "ask_resolved": {
      if (!matchesSession(state, action.sessionId)) return state;
      const cur = state.ask;
      if (!cur || cur.questionId !== action.questionId) return state;
      if (cur.resolved) return state;
      return {
        ...state,
        ask: {
          ...cur,
          resolved: {
            action: action.action,
            answer:
              action.action === "answer" ? (action.answer ?? null) : null,
          },
        },
        askVoicePhase: null,
      };
    }
    case "vision_fallback": {
      if (state.phase !== "working") return state;
      if (!matchesSession(state, action.sessionId)) return state;
      if (!matchesTurn(state, action.voiceTurnId)) return state;
      const detail = action.detail?.trim();
      return {
        ...state,
        visionNote: detail || "当前模型不支持看图，本轮只用控件树文本",
      };
    }
    case "bot_turn_status": {
      if (!matchesSession(state, action.sessionId)) return state;
      const status = action.status;
      if (!status) return state;
      const detail =
        typeof action.detail === "string" && action.detail.trim()
          ? action.detail
          : null;
      if (status === "running" || status === "settling") {
        if (state.phase !== "working") return state;
        return {
          ...state,
          statusDetail:
            detail ??
            (status === "settling" ? "正在收尾…" : state.statusDetail),
          caption: status === "settling" ? null : state.caption,
        };
      }
      if (state.phase === "working") {
        return {
          ...state,
          phase: "done",
          turnPendingNote: null,
          outcome: terminalOutcome(status),
          detail,
          caption: null,
          activeToolId: null,
          statusDetail: null,
          stopping: false,
          interrupting: false,
          ask: null,
          confirm: null,
          askVoicePhase: null,
          awaitingFinal: !state.final,
        };
      }
      return state;
    }
    case "bot_report": {
      if (state.phase !== "working") return state;
      if (!matchesSession(state, action.sessionId)) return state;
      if (typeof action.text !== "string") return state;
      return { ...state, reply: action.text, final: true, confirm: null };
    }
    case "bot_upserted": {
      if (!matchesSession(state, action.sessionId)) return state;
      if (!matchesTurn(state, action.voiceTurnId)) return state;
      if (action.role !== "assistant") return state;
      if (typeof action.content !== "string") return state;
      if (state.phase === "working") {
        return {
          ...state,
          reply: action.content,
          final: true,
          confirm: null,
        };
      }
      if (state.phase === "done" && state.awaitingFinal) {
        return {
          ...state,
          reply: action.content,
          final: true,
          awaitingFinal: false,
        };
      }
      return state;
    }
    case "dismiss": {
      if (
        state.phase === "recording" ||
        state.phase === "finalizing" ||
        state.phase === "sending" ||
        state.phase === "working"
      ) {
        return state;
      }
      return fresh(state);
    }
    default:
      return state;
  }
}

