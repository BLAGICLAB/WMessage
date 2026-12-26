import { useEffect, useReducer, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { useTauriListen } from "../../lib/useTauriListen";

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
  code: string;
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
  /** 已请求停止、等待后端收敛：独立于 statusDetail，不被工具/状态字幕清掉 */
  stopping: boolean;
  /** 视觉降级说明（模型不能看图或探针失败时由 vc-vision-fallback 写入，保留到完成卡片） */
  visionNote: string | null;
};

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
  stopping: false,
  visionNote: null,
};

export type VcPillAction =
  | { type: "vc_phase"; payload: VcPhasePayload }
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

/** 工具名 → 动作人话（不暴露参数与思考链） */
export function toolActionLabel(name: string): string {
  return TOOL_ACTIONS[name] ?? "执行操作";
}

function fresh(): VcPillState {
  return { ...INITIAL_VC_PILL_STATE };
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

function normalizeAskResolvedAction(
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

type VcConfirmWire = {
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
function confirmRequiredAction(p: unknown): VcPillAction | null {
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
        if (state.phase === "recording" || state.phase === "finalizing") {
          return fresh();
        }
        // 识别完成紧随的 idle 不能把刚到的识别文字 / 回复卡片清掉
        return state;
      }
      if (p.phase === "cancelled") {
        if (state.phase === "sending" || state.phase === "working") return state;
        return fresh();
      }
      if (p.phase === "recording") {
        return { ...fresh(), phase: "recording" };
      }
      if (p.phase === "finalizing") {
        return { ...fresh(), phase: "finalizing" };
      }
      if (state.phase === "sending" || state.phase === "working") return state;
      return {
        ...fresh(),
        phase: "error",
        error: {
          code: p.code,
          message: p.message,
          openSettings: errorOpensSettings(p.code),
        },
      };
    }
    case "snapshot_phase": {
      // 挂载快照只做初始对齐：本地已有状态（录音/识别/发送/工作/终态）时
      // 一律忽略，过期快照不得冲掉事件流里刚到的状态
      if (state.phase !== "idle") return state;
      const p = action.payload;
      if (p.phase === "recording") return { ...fresh(), phase: "recording" };
      if (p.phase === "finalizing") return { ...fresh(), phase: "finalizing" };
      if (p.phase === "error") {
        return {
          ...fresh(),
          phase: "error",
          error: {
            code: p.code,
            message: p.message,
            openSettings: errorOpensSettings(p.code),
          },
        };
      }
      return state;
    }
    case "transcript": {
      if (!action.turnId || typeof action.text !== "string") return state;
      // accepted 先到（同一回合已进 working / sending）：只补转录文本，不再重置阶段
      if (
        state.turnId === action.turnId &&
        (state.phase === "working" || state.phase === "sending")
      ) {
        return { ...state, transcript: action.text || state.transcript };
      }
      return {
        ...fresh(),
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
        handshakePending: false,
        stopping: false,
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
        handshakePending: false,
        stopping: false,
        reply: "",
        caption: null,
        activeToolId: null,
        statusDetail: null,
        final: false,
        awaitingFinal: false,
        ask: null,
        confirm: null,
        visionNote: null,
        error: {
          code: action.reason,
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
        handshakePending: false,
        stopping: false,
        awaitingFinal: false,
        outcome: "failed",
        detail: action.message || null,
        caption: null,
        activeToolId: null,
        statusDetail: null,
        ask: null,
        confirm: null,
        error: null,
      };
    }
    case "handshake_timeout": {
      if (state.turnId !== action.turnId) return state;
      if (!state.handshakePending || state.phase !== "sending") return state;
      return {
        ...state,
        phase: "error",
        handshakePending: false,
        error: {
          code: "handshake_timeout",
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
        statusDetail: null,
      };
    }
    case "confirm_resolved": {
      if (!state.confirm || state.confirm.id !== action.id) return state;
      return { ...state, confirm: null };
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
          outcome: terminalOutcome(status),
          detail,
          caption: null,
          activeToolId: null,
          statusDetail: null,
          stopping: false,
          ask: null,
          confirm: null,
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
      return fresh();
    }
    default:
      return state;
  }
}

const HANDSHAKE_TIMEOUT_MS = 8000;
/** 完成后自动收起延迟（毫秒） */
const VC_AUTO_COLLAPSE_MS = 3000;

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

  return { state, dispatch, hotkey, level, autoCollapse };
}
