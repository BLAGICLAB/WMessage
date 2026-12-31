import { useEffect, useRef, useState, type ReactNode } from "react";
import {
  Check,
  ChevronRight,
  Clock,
  Headphones,
  Loader2,
  MessageCircleQuestionMark,
  Mic,
  Plug,
  SkipForward,
  TriangleAlert,
  X,
} from "lucide-react";
import type { LucideIcon } from "lucide-react";
import { formatCommandError } from "../../lib/errorHandler";
import { askOptionLabel } from "../AskAnswerFields";
import {
  useVcPillState,
  type VcPillAsk,
  type VcPillConfirm,
} from "./useVcPillState";

export type VcPillProps = {
  onOpenSettings: () => void;
  /** 「在主窗口查看」：聚焦主窗口并打开语音页；带 sessionId 时定位到该语音会话 */
  onOpenMain?: (sessionId?: string | null) => void;
  /** 录音中取消（vc_cancel） */
  onCancel?: () => void;
  /** 回复中停止（vc_stop）：返回生效停止数（0 = 没停到）或抛错 */
  onStop?: (sessionId: string) => void | Promise<number>;
  /** 回答浮窗里的提问：answer 带选项文本，assume 按假设继续（MCP 输入请求走拒绝） */
  onAskRespond?: (
    ask: VcPillAsk,
    action: "answer" | "assume",
    answer?: string,
  ) => Promise<void>;
  /** 浮窗确认卡回传：approved / always 经 bot_confirm_response 交回后端 */
  onConfirmRespond?: (
    confirm: VcPillConfirm,
    approved: boolean,
    always: boolean | null,
  ) => Promise<void>;
  /** 待命胶囊「免提」入口：显式开启免提会话 */
  onHandsfreeStart?: () => void;
  /** 免提条「结束免提」：停止当前轮并退出、关闭麦克风 */
  onHandsfreeStop?: () => void;
};

const SHELL = "nm-card flex items-center rounded-full text-[var(--t2)]";
/** 录音波形柱数量与采样间隔（后端约 20Hz 广播电平） */
const WAVE_BARS = 9;
const WAVE_INTERVAL_MS = 80;
/** 浮窗展开卡里「你说」的完整转录：自动换行不截断，超长时卡片内滚动 */
const TRANSCRIPT_SCROLL =
  "vc-pill-scroll max-h-[96px] overflow-y-auto whitespace-pre-wrap break-words leading-5 text-[var(--t4)]";

function RecordingBar({
  level,
  partial,
  onCancel,
}: {
  level: number;
  partial: string;
  onCancel: () => void;
}) {
  const [sec, setSec] = useState(0);
  const [bars, setBars] = useState<{ id: number; v: number }[]>(() =>
    Array.from({ length: WAVE_BARS }, (_, i) => ({ id: i, v: 0 })),
  );
  const levelRef = useRef(level);
  const barSeq = useRef(WAVE_BARS);
  useEffect(() => {
    levelRef.current = level;
  }, [level]);
  useEffect(() => {
    const id = window.setInterval(() => setSec((s) => s + 1), 1000);
    return () => window.clearInterval(id);
  }, []);
  // 固定节奏采样最新电平，静音时也会自然衰减成低柱
  useEffect(() => {
    const id = window.setInterval(() => {
      const v = Math.max(0, Math.min(1, levelRef.current));
      const barId = barSeq.current;
      barSeq.current += 1;
      setBars((prev) => [...prev.slice(1), { id: barId, v }]);
    }, WAVE_INTERVAL_MS);
    return () => window.clearInterval(id);
  }, []);
  const mm = Math.floor(sec / 60);
  const ss = String(sec % 60).padStart(2, "0");
  return (
    <div className="vc-pill-recording flex flex-col items-end gap-1.5">
      <div
        role="status"
        aria-label="语音操控：录音中，松开热键结束"
        title="录音中——松开热键结束"
        className={`${SHELL} h-9 gap-2 whitespace-nowrap rounded-full px-3 text-xs`}
      >
        <span
          aria-hidden
          className="vc-pill-rec-dot h-2 w-2 rounded-full bg-red-500"
        />
        <span aria-hidden className="vc-pill-wave flex h-4 items-end gap-[2px]">
          {bars.map((bar) => (
            <span
              key={bar.id}
              className="vc-pill-wave-bar w-[2px] rounded-full bg-[var(--t4)]"
              style={{ height: `${Math.max(15, Math.round(bar.v * 100))}%` }}
            />
          ))}
        </span>
        <span className="tabular-nums">
          录音中 {mm}:{ss}
        </span>
        <span className="text-[var(--t5)]">松开发送</span>
        <button
          type="button"
          aria-label="取消录音"
          title="取消录音"
          onClick={onCancel}
          className="ml-1 rounded-full px-1 text-sm leading-none text-[var(--t5)] hover:bg-[var(--hover-bg)]"
        >
          ×
        </button>
      </div>
      {partial && (
        <p
          aria-live="polite"
          aria-label="识别中的临时文字"
          className="nm-card vc-pill-partial w-[340px] max-w-full overflow-y-auto whitespace-pre-wrap break-words rounded-2xl px-3 py-2 text-xs leading-5 text-[var(--t2)]"
          style={{ maxHeight: "4.5em" }}
        >
          {partial}
        </p>
      )}
    </div>
  );
}

/** 免提常驻条：标识、波形、提示、停止当前回合与结束免提 */
function HandsfreeBar({
  level,
  notice,
  partial,
  canStop,
  stopping,
  onStop,
  onEnd,
}: {
  level: number;
  notice: string | null;
  partial: string;
  canStop: boolean;
  stopping: boolean;
  onStop: () => void;
  onEnd: () => void;
}) {
  const v = Math.max(0, Math.min(1, Number.isFinite(level) ? level : 0));
  return (
    <div className="vc-pill-handsfree-bar flex w-[360px] max-w-full flex-col items-end gap-1.5">
      <div
        role="status"
        aria-label="语音操控：免提中"
        title="免提中——直接说话即可；开口可打断当前回合"
        className={`${SHELL} h-9 w-full gap-2 whitespace-nowrap rounded-full px-3 text-xs`}
      >
        <span
          aria-hidden
          className="vc-pill-rec-dot h-2 w-2 rounded-full bg-[var(--brand)]"
        />
        <span className="font-medium text-[var(--t1)]">免提中</span>
        <span aria-hidden className="vc-pill-wave flex h-4 items-end gap-[2px]">
          {[0.4, 0.75, 1, 0.55, 0.85].map((factor) => (
            <span
              key={factor}
              className="vc-pill-wave-bar w-[2px] rounded-full bg-[var(--t4)]"
              style={{
                height: `${Math.max(15, Math.round(v * factor * 100))}%`,
              }}
            />
          ))}
        </span>
        <span className="min-w-0 flex-1 truncate text-[var(--t5)]">
          直接说即可
        </span>
        <button
          type="button"
          className="btn-sm-action nm-outset shrink-0"
          title={
            canStop
              ? stopping
                ? "正在停止…"
                : "只停止当前回合，保持免提"
              : "当前没有可停止的回合"
          }
          onClick={onStop}
          disabled={!canStop || stopping}
        >
          停止
        </button>
        <button
          type="button"
          className="btn-sm-action nm-outset shrink-0"
          title="结束免提并关闭麦克风"
          onClick={onEnd}
        >
          结束免提
        </button>
      </div>
      {notice && (
        <p
          role="note"
          className="nm-card w-full rounded-xl px-2.5 py-1 text-[11px] leading-4 text-[var(--t5)]"
        >
          {notice}
        </p>
      )}
      {partial && (
        <p
          aria-live="polite"
          aria-label="识别中的临时文字"
          className="nm-card vc-pill-partial w-full max-w-full overflow-y-auto whitespace-pre-wrap break-words rounded-2xl px-3 py-2 text-xs leading-5 text-[var(--t2)]"
          style={{ maxHeight: "4.5em" }}
        >
          {partial}
        </p>
      )}
    </div>
  );
}

/** 免提态统一外框：常驻条 + 当前卡片（420×420 上限内必要时内部滚动） */
function HandsfreeFrame({
  level,
  notice,
  partial,
  canStop,
  stopping,
  onStop,
  onEnd,
  children,
}: {
  level: number;
  notice: string | null;
  partial: string;
  canStop: boolean;
  stopping: boolean;
  onStop: () => void;
  onEnd: () => void;
  children?: ReactNode;
}) {
  return (
    <div className="vc-pill-handsfree flex max-h-[400px] w-max max-w-[380px] flex-col items-end gap-1.5 overflow-y-auto">
      <HandsfreeBar
        level={level}
        notice={notice}
        partial={partial}
        canStop={canStop}
        stopping={stopping}
        onStop={onStop}
        onEnd={onEnd}
      />
      {children}
    </div>
  );
}

function ReplyArea({
  text,
  placeholder,
  follow = false,
}: {
  text: string;
  placeholder: string;
  /** 流式追加时贴底滚动；终稿卡片保持顶部可见 */
  follow?: boolean;
}) {
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!follow) return;
    const el = ref.current;
    if (!el) return;
    el.scrollTop = el.scrollHeight;
  }, [follow, text]);
  return (
    <div
      ref={ref}
      aria-label="机器人回复"
      className="vc-pill-scroll vc-pill-reply whitespace-pre-wrap break-words text-xs leading-5 text-[var(--t2)]"
    >
      {text || <span className="text-[var(--t5)]">{placeholder}</span>}
    </div>
  );
}

const ASK_OPTION_BTN =
  "nm-outset flex w-full items-start gap-2 rounded-[var(--r-sm)] px-3 py-1.5 text-left text-xs text-[var(--t2)] disabled:opacity-50";

/** 提问终态结论行：与主窗口 AskCard 同一套文案口径（MCP 应答不回显应答值） */
function resolvedAskView(ask: VcPillAsk): {
  Icon: LucideIcon;
  tone: string;
  text: string;
} {
  const r = ask.resolved;
  const isElicit = ask.source === "mcp_elicit";
  const assumed = ask.assumption ? `：${ask.assumption}` : "";
  if (r?.action === "answer") {
    return {
      Icon: Check,
      tone: "text-[var(--success)]",
      text: isElicit ? "已提交（应答值不回显）" : r.answer || "已回答",
    };
  }
  if (r?.action === "expired") {
    return {
      Icon: Clock,
      tone: "text-[var(--t4)]",
      text: isElicit
        ? "未获应答，已按拒绝处理"
        : `未获回答，已按假设继续${assumed}`,
    };
  }
  if (isElicit) {
    return { Icon: X, tone: "text-[var(--t4)]", text: "已拒绝该输入请求" };
  }
  return {
    Icon: SkipForward,
    tone: "text-[var(--t4)]",
    text: `已按假设继续${assumed}`,
  };
}

function ResolvedAskRow({ ask }: { ask: VcPillAsk }) {
  const { Icon, tone, text } = resolvedAskView(ask);
  return (
    <div className="rounded-[var(--r-md)] px-2.5 py-1.5 nm-inset">
      <p className="flex items-start gap-1.5 text-[11px] leading-4 text-[var(--t4)]">
        <Icon size={12} aria-hidden className={`mt-0.5 shrink-0 ${tone}`} />
        <span className="line-clamp-2 min-w-0 break-words" title={ask.question}>
          {ask.question}
        </span>
      </p>
      <p
        className="mt-0.5 line-clamp-2 break-words pl-[18px] text-[11px] leading-4 text-[var(--t2)]"
        title={text}
      >
        → {text}
      </p>
    </div>
  );
}

/** 浮窗提问卡：题目与选项放在可滚动区（窗口上限 420×420），操作行固定在底部；
 *  浮窗不可聚焦输入文字，选项点按即提交，自定义回答走「在主窗口查看」。 */
function AskPanel({
  ask,
  transcript,
  sessionId,
  stopping,
  handsFree = false,
  voiceAnswerPhase,
  level,
  partial,
  onRespond,
  onStop,
  onOpenMain,
}: {
  ask: VcPillAsk;
  transcript: string;
  sessionId: string | null;
  stopping: boolean;
  handsFree?: boolean;
  voiceAnswerPhase: "recording" | "finalizing" | null;
  level: number;
  partial: string;
  onRespond?: VcPillProps["onAskRespond"];
  onStop: () => void;
  onOpenMain: () => void;
}) {
  const [pending, setPending] = useState<{
    action: "answer" | "assume";
    answer?: string;
  } | null>(null);
  const [error, setError] = useState<string | null>(null);
  const busy = pending !== null;
  const locked = busy || stopping;
  const isElicit = ask.source === "mcp_elicit";
  const SourceIcon = isElicit ? Plug : MessageCircleQuestionMark;
  const levelV = Math.max(0, Math.min(1, Number.isFinite(level) ? level : 0));
  const respond = async (action: "answer" | "assume", answer?: string) => {
    if (locked || !onRespond) return;
    setError(null);
    setPending({ action, answer });
    try {
      await onRespond(ask, action, answer);
    } catch (e) {
      setError(formatCommandError(e) || "提交失败，请重试");
    } finally {
      setPending(null);
    }
  };
  return (
    <div
      role="region"
      aria-label={
        isElicit ? "语音操控：MCP 输入请求" : "语音操控：需要你决定"
      }
      className="nm-card vc-pill-anim w-[360px] space-y-2 rounded-2xl p-3 text-xs text-[var(--t2)]"
    >
      <div className="flex items-center justify-between gap-2">
        <div className="flex min-w-0 items-center gap-1.5 text-[11px] font-medium text-[var(--t5)]">
          <SourceIcon
            size={12}
            aria-hidden
            className="shrink-0 text-[var(--brand)]"
          />
          <span className="shrink-0">
            {isElicit ? "MCP 输入请求" : "需要你决定"}
          </span>
          {stopping ? (
            <span className="min-w-0 truncate text-[var(--t4)]">正在停止…</span>
          ) : (
            transcript && (
              <span
                className="min-w-0 truncate text-[var(--t4)]"
                title={transcript}
              >
                {transcript}
              </span>
            )
          )}
        </div>
        {!handsFree && (
          <button
            type="button"
            aria-label="停止生成"
            title="停止生成"
            className="btn-sm-action nm-outset shrink-0"
            onClick={onStop}
            disabled={!sessionId || stopping}
          >
            停止
          </button>
        )}
      </div>
      <div className="vc-pill-scroll max-h-[100px] space-y-1.5 overflow-y-auto pr-0.5">
        {voiceAnswerPhase === "recording" ? (
          <div
            role="status"
            aria-label="正在听你回答"
            data-testid="vc-pill-ask-listening"
            className="flex items-center gap-1.5 rounded-xl border border-[var(--edge)] px-2 py-1.5 text-[11px] leading-4 text-[var(--t5)]"
          >
            <span
              aria-hidden
              className="vc-pill-rec-dot h-2 w-2 shrink-0 rounded-full bg-red-500"
            />
            <span className="min-w-0 flex-1 truncate text-[var(--t2)]">
              {ask.options.length > 0
                ? "正在听你回答…说 A / B / C / D 或选项内容"
                : isElicit
                  ? "正在听你回答…说「忽略」拒绝"
                  : "正在听你回答…说「按假设继续」或「忽略」"}
            </span>
            <span
              aria-hidden
              className="vc-pill-wave flex h-3 shrink-0 items-end gap-[2px]"
            >
              {[0.4, 0.75, 1, 0.55, 0.85].map((factor) => (
                <span
                  key={factor}
                  className="vc-pill-wave-bar w-[2px] rounded-full bg-[var(--t4)]"
                  style={{
                    height: `${Math.max(15, Math.round(levelV * factor * 100))}%`,
                  }}
                />
              ))}
            </span>
          </div>
        ) : voiceAnswerPhase === "finalizing" ? (
          <p
            role="status"
            aria-label="正在识别回答"
            data-testid="vc-pill-ask-transcribing"
            className="flex items-center gap-1.5 text-[11px] leading-4 text-[var(--t5)]"
          >
            <Loader2 size={12} aria-hidden className="wmsg-activity" />
            正在识别回答…
          </p>
        ) : null}
        {voiceAnswerPhase === "recording" && partial && (
          <p
            aria-live="polite"
            aria-label="识别中的临时文字"
            data-testid="vc-pill-ask-partial"
            className="nm-inset max-h-[4.5em] overflow-y-auto whitespace-pre-wrap break-words rounded px-2 py-1 text-[11px] leading-4 text-[var(--t2)]"
          >
            {partial}
          </p>
        )}
        <p className="whitespace-pre-line break-words text-sm font-medium leading-5 text-[var(--t1)]">
          {ask.question}
        </p>
        {ask.why && (
          <p className="break-words text-[11px] leading-4 text-[var(--t5)]">
            问这个：{ask.why}
          </p>
        )}
        {ask.assumption && !isElicit && (
          <p className="break-words text-[11px] leading-4 text-[var(--t5)]">
            未回答时按：{ask.assumption} 继续
          </p>
        )}
        <p
          className="break-words text-[10px] leading-4 text-[var(--t4)]"
          data-testid="vc-pill-ask-hint"
        >
          {ask.options.length > 0
            ? isElicit
              ? "可直接说：A / B / C / D 或选项内容；说「忽略」拒绝，说「取消」停止"
              : "可直接说：A / B / C / D 或选项内容；说「按假设继续」跳过，说「取消」停止"
            : isElicit
              ? "可说「忽略」拒绝；填写文字请点「在主窗口查看」"
              : "可说「按假设继续」或「忽略」；自由回答请点「在主窗口查看」"}
        </p>
      </div>
      {ask.options.length > 0 ? (
        <div
          role="group"
          aria-label="回答选项"
          className="vc-pill-scroll flex max-h-[132px] flex-col gap-1.5 overflow-y-auto pr-0.5"
        >
          {ask.options.map((opt, index) => {
            const submitting =
              pending?.action === "answer" && pending.answer === opt;
            const label = askOptionLabel(index);
            return (
              <button
                key={opt}
                type="button"
                className={ASK_OPTION_BTN}
                disabled={locked || !onRespond}
                aria-label={label ? `选项 ${label}：${opt}` : opt}
                aria-busy={submitting || undefined}
                title={submitting ? "提交中…" : undefined}
                onClick={() => void respond("answer", opt)}
              >
                {submitting ? (
                  <Loader2
                    size={12}
                    aria-hidden
                    className="mt-0.5 wmsg-activity shrink-0"
                  />
                ) : label ? (
                  <span
                    aria-hidden
                    className="mt-0.5 flex h-4 w-4 shrink-0 items-center justify-center rounded-[4px] border border-[var(--edge-strong)] text-[10px] font-medium leading-none text-[var(--t4)]"
                  >
                    {label}
                  </span>
                ) : (
                  <ChevronRight
                    size={12}
                    aria-hidden
                    className="mt-0.5 shrink-0 text-[var(--t5)]"
                  />
                )}
                <span className="min-w-0 flex-1 break-words">{opt}</span>
              </button>
            );
          })}
        </div>
      ) : (
        <p className="break-words text-[11px] leading-4 text-[var(--t4)]">
          {isElicit
            ? "这项输入需要填写文字，请点「在主窗口查看」回答。"
            : "这道题没有选项，请点「在主窗口查看」输入回答。"}
        </p>
      )}
      {error && (
        <p
          role="alert"
          title={error}
          className="line-clamp-2 break-words text-[11px] leading-4 text-[var(--danger)]"
        >
          {error}
        </p>
      )}
      <div className="flex flex-wrap items-center justify-between gap-1.5 border-t border-[var(--edge)] pt-2">
        <button
          type="button"
          className="btn-sm-action nm-outset"
          disabled={locked || !onRespond}
          title={
            isElicit
              ? "忽略（拒绝该输入请求）"
              : ask.assumption
                ? `不回答，按 AI 假设继续：${ask.assumption}`
                : "不回答，按继续处理"
          }
          onClick={() => void respond("assume")}
        >
          {pending?.action === "assume" ? (
            <span className="flex items-center gap-1">
              <Loader2 size={12} aria-hidden className="wmsg-activity" />
              提交中…
            </span>
          ) : isElicit ? (
            "忽略"
          ) : (
            "按假设继续"
          )}
        </button>
        <button
          type="button"
          className="btn-sm-action nm-outset"
          title="在主窗口查看并可自定义回答"
          onClick={onOpenMain}
        >
          在主窗口查看
        </button>
      </div>
    </div>
  );
}

const CONFIRM_REASON_LABELS: Record<string, string> = {
  untrusted_app: "应用不在信任名单",
  untitled_control: "无标题控件",
  irreversible_action: "不可逆动作",
  enter_key: "回车等于确认 / 发送",
  screen_target: "整屏坐标（窗口外目标）操作",
  generic_danger: "危险操作",
  file_access: "文件访问",
};

function confirmReasonLabel(confirm: VcPillConfirm): string {
  const key = confirm.reason?.trim();
  return key ? (CONFIRM_REASON_LABELS[key] ?? "") : "";
}

/** 浮窗确认卡：语音会话的确认只在浮窗呈现与应答（不弹主窗口 ConfirmMap）。
 *  内容区可滚动（窗口上限 420×420），操作行固定在底部；非激活浮窗点按即提交。 */
function ConfirmPanel({
  confirm,
  transcript,
  sessionId,
  stopping,
  handsFree = false,
  voiceAnswerPhase,
  level,
  partial,
  onRespond,
  onStop,
}: {
  confirm: VcPillConfirm;
  transcript: string;
  sessionId: string | null;
  stopping: boolean;
  handsFree?: boolean;
  voiceAnswerPhase: "recording" | "finalizing" | null;
  level: number;
  partial: string;
  onRespond?: VcPillProps["onConfirmRespond"];
  onStop: () => void;
}) {
  const [pending, setPending] = useState<{
    approved: boolean;
    always: boolean | null;
  } | null>(null);
  const [error, setError] = useState<string | null>(null);
  const busy = pending !== null;
  const locked = busy || stopping;
  const isFile = confirm.kind === "file_access";
  const highRisk = confirm.kind === "danger" && confirm.severity !== "normal";
  const badge = isFile ? "文件访问" : highRisk ? "高危" : "需确认";
  const badgeClass = highRisk
    ? "bg-red-100 text-red-700"
    : "bg-amber-100 text-amber-700";
  const reasonText = confirmReasonLabel(confirm);
  const levelV = Math.max(0, Math.min(1, Number.isFinite(level) ? level : 0));
  const submitting = (approved: boolean, always: boolean | null) =>
    pending?.approved === approved && pending.always === always;
  const respond = async (approved: boolean, always: boolean | null) => {
    if (locked || !onRespond) return;
    setError(null);
    setPending({ approved, always });
    try {
      await onRespond(confirm, approved, always);
    } catch (e) {
      setError(formatCommandError(e) || "提交失败，请重试");
    } finally {
      setPending(null);
    }
  };
  const btn = "btn-sm-action nm-outset min-w-0 px-2.5 text-xs";
  return (
    <div
      role="region"
      aria-label="语音操控：待确认"
      className="nm-card vc-pill-anim w-[360px] space-y-2 rounded-2xl p-3 text-xs text-[var(--t2)]"
    >
      <div className="flex items-start justify-between gap-2">
        <div className="flex min-w-0 flex-1 items-center gap-1.5 text-[11px] font-medium text-[var(--t5)]">
          <TriangleAlert
            size={12}
            aria-hidden
            className="shrink-0 text-[var(--brand)]"
          />
          <span className="shrink-0" title={confirm.tool}>
            待确认：{confirm.tool}
          </span>
          <span
            data-testid="vc-pill-confirm-badge"
            className={`shrink-0 rounded px-1.5 py-0.5 text-[10px] ${badgeClass}`}
          >
            {badge}
          </span>
          {stopping ? (
            <span className="min-w-0 truncate text-[var(--t4)]">正在停止…</span>
          ) : (
            transcript && (
              <span
                className="min-w-0 truncate text-[var(--t4)]"
                title={transcript}
              >
                {transcript}
              </span>
            )
          )}
        </div>
        {!handsFree && (
          <button
            type="button"
            aria-label="停止生成"
            title="停止生成"
            className={btn}
            onClick={onStop}
            disabled={!sessionId || stopping}
          >
            停止
          </button>
        )}
      </div>
      <div className="vc-pill-scroll max-h-[150px] space-y-1.5 overflow-y-auto pr-0.5">
        {reasonText && (
          <p
            className="text-[11px] leading-4 text-[var(--t5)]"
            data-testid="vc-pill-confirm-reason"
          >
            触发原因：{reasonText}
          </p>
        )}
        <pre
          className="nm-inset whitespace-pre-wrap break-words rounded p-2 text-[11px] leading-4 text-[var(--t2)]"
          data-testid="vc-pill-confirm-detail"
        >
          {confirm.detail || "（无详情）"}
        </pre>
      </div>
      <p
        className="text-[10px] leading-4 text-[var(--t4)]"
        data-testid="vc-pill-confirm-hint"
      >
        60 秒无响应将自动拒绝 · 也可语音说「确认」或「取消」直接答复
      </p>
      {voiceAnswerPhase === "recording" ? (
        <div
          role="status"
          aria-label="正在听你答复"
          data-testid="vc-pill-confirm-listening"
          className="flex items-center gap-1.5 rounded-xl border border-[var(--edge)] px-2 py-1.5 text-[11px] leading-4 text-[var(--t5)]"
        >
          <span
            aria-hidden
            className="vc-pill-rec-dot h-2 w-2 shrink-0 rounded-full bg-red-500"
          />
          <span className="min-w-0 flex-1 truncate text-[var(--t2)]">
            正在听你答复…直接说「确认」或「取消」
          </span>
          <span
            aria-hidden
            className="vc-pill-wave flex h-3 shrink-0 items-end gap-[2px]"
          >
            {[0.4, 0.75, 1, 0.55, 0.85].map((factor) => (
              <span
                key={factor}
                className="vc-pill-wave-bar w-[2px] rounded-full bg-[var(--t4)]"
                style={{
                  height: `${Math.max(15, Math.round(levelV * factor * 100))}%`,
                }}
              />
            ))}
          </span>
        </div>
      ) : voiceAnswerPhase === "finalizing" ? (
        <p
          role="status"
          aria-label="正在识别答复"
          data-testid="vc-pill-confirm-transcribing"
          className="flex items-center gap-1.5 text-[11px] leading-4 text-[var(--t5)]"
        >
          <Loader2 size={12} aria-hidden className="wmsg-activity" />
          正在识别答复…
        </p>
      ) : null}
      {voiceAnswerPhase === "recording" && partial && (
        <p
          aria-live="polite"
          aria-label="识别中的临时文字"
          data-testid="vc-pill-confirm-partial"
          className="nm-inset max-h-[4.5em] overflow-y-auto whitespace-pre-wrap break-words rounded px-2 py-1 text-[11px] leading-4 text-[var(--t2)]"
        >
          {partial}
        </p>
      )}
      {error && (
        <p
          role="alert"
          title={error}
          className="line-clamp-2 break-words text-[11px] leading-4 text-[var(--danger)]"
        >
          {error}
        </p>
      )}
      <div
        className="flex flex-nowrap items-center justify-end gap-1.5 border-t border-[var(--edge)] pt-2"
        data-testid="vc-pill-confirm-actions"
      >
        {isFile ? (
          <>
            <button
              type="button"
              className={btn}
              disabled={locked || !onRespond}
              aria-busy={submitting(false, null) || undefined}
              onClick={() => void respond(false, null)}
              data-testid="vc-pill-confirm-deny"
            >
              {submitting(false, null) ? "提交中…" : "拒绝"}
            </button>
            <button
              type="button"
              className={btn}
              disabled={locked || !onRespond}
              aria-busy={submitting(true, true) || undefined}
              onClick={() => void respond(true, true)}
              data-testid="vc-pill-confirm-always"
            >
              {submitting(true, true) ? "提交中…" : "始终允许该目录"}
            </button>
            <button
              type="button"
              className={btn}
              disabled={locked || !onRespond}
              aria-busy={submitting(true, null) || undefined}
              onClick={() => void respond(true, null)}
              data-testid="vc-pill-confirm-approve"
            >
              {submitting(true, null) ? "提交中…" : "允许一次"}
            </button>
          </>
        ) : (
          <>
            <button
              type="button"
              className={btn}
              disabled={locked || !onRespond}
              aria-busy={submitting(false, null) || undefined}
              onClick={() => void respond(false, null)}
              data-testid="vc-pill-confirm-deny"
            >
              {submitting(false, null) ? "提交中…" : "拒绝"}
            </button>
            {confirm.trustApp && (
              <button
                type="button"
                className={btn}
                disabled={locked || !onRespond}
                aria-busy={submitting(true, true) || undefined}
                onClick={() => void respond(true, true)}
                data-testid="vc-pill-confirm-trust-app"
                title={`始终信任「${confirm.trustApp}」`}
              >
                {submitting(true, true) ? (
                  "提交中…"
                ) : (
                  <span className="max-w-[128px] truncate">
                    始终信任「{confirm.trustApp}」
                  </span>
                )}
              </button>
            )}
            <button
              type="button"
              className={btn}
              disabled={locked || !onRespond}
              aria-busy={submitting(true, null) || undefined}
              onClick={() => void respond(true, null)}
              data-testid="vc-pill-confirm-approve"
            >
              {submitting(true, null) ? "提交中…" : "确认"}
            </button>
          </>
        )}
      </div>
    </div>
  );
}

/** D-9 鼠标抢占暂停卡：继续/收起均收起暂停卡（PTT 回待命；免提回聆听） */
function PausedCard({ onDismiss }: { onDismiss: () => void }) {
  const btn = "btn-sm-action nm-outset";
  return (
    <div
      role="region"
      aria-label="语音操控：已暂停"
      className="nm-card vc-pill-anim w-[320px] space-y-2 rounded-2xl p-3 text-xs text-[var(--t2)]"
    >
      <p className="flex items-start gap-1.5 leading-5">
        <TriangleAlert size={14} aria-hidden className="mt-0.5 shrink-0" />
        <span>已暂停：检测到你在操作鼠标</span>
      </p>
      <div className="flex items-center justify-end gap-1.5 border-t border-[var(--edge)] pt-2">
        <button
          type="button"
          className={btn}
          onClick={onDismiss}
          data-testid="vc-pill-paused-continue"
        >
          继续
        </button>
        <button
          type="button"
          className={btn}
          onClick={onDismiss}
          data-testid="vc-pill-paused-collapse"
        >
          收起
        </button>
      </div>
    </div>
  );
}

/** 语音操控状态浮窗本体（渲染在桌面独立浮窗里）。
 *  待命圆钮 → 录音条 → 识别中 → 识别文字卡片 → 执行/流式回复卡片（含提问卡）→ 完成/错误卡片；
 *  浮窗创建/销毁由后端按开关管理（voice/pill.rs），事件投影见 useVcPillState。 */
export function VcPill({
  onOpenSettings,
  onOpenMain,
  onCancel,
  onStop,
  onAskRespond,
  onConfirmRespond,
  onHandsfreeStart,
  onHandsfreeStop,
}: VcPillProps) {
  const { state, dispatch, hotkey, level } = useVcPillState();

  const openSettings = () => {
    dispatch({ type: "dismiss" });
    onOpenSettings();
  };
  const openMain = () => {
    const sid = state.sessionId;
    dispatch({ type: "dismiss" });
    onOpenMain?.(sid);
  };
  const collapse = () => dispatch({ type: "dismiss" });
  const respondConfirm = async (
    confirm: VcPillConfirm,
    approved: boolean,
    always: boolean | null,
  ) => {
    if (!onConfirmRespond) return;
    await onConfirmRespond(confirm, approved, always);
    dispatch({ type: "confirm_resolved", id: confirm.id });
  };
  const stop = () => {
    const sid = state.sessionId;
    if (!sid) return;
    dispatch({ type: "stop_requested" });
    // 停止失败（命令拒绝 / 返回 0 没有可停的回合）恢复到可再次点击的状态，
    // 不再永远卡在「正在停止…」
    void Promise.resolve(onStop?.(sid))
      .then((count) => {
        if (typeof count === "number" && count <= 0) {
          dispatch({ type: "stop_failed" });
        }
      })
      .catch(() => {
        dispatch({ type: "stop_failed" });
      });
  };
  const handsFreeCanStop =
    !!state.sessionId &&
    (state.phase === "working" ||
      state.phase === "sending" ||
      (state.phase === "error" && state.error?.reason === "busy")) &&
    !state.stopping;
  const handsFreeWrap = (children?: ReactNode) => (
    <HandsfreeFrame
      level={level}
      notice={state.notice}
      partial={state.partial}
      canStop={handsFreeCanStop}
      stopping={state.stopping}
      onStop={stop}
      onEnd={() => onHandsfreeStop?.()}
    >
      {children}
    </HandsfreeFrame>
  );

  if (state.paused) {
    const pausedCard = (
      <PausedCard onDismiss={() => dispatch({ type: "paused_dismiss" })} />
    );
    return state.handsFree ? handsFreeWrap(pausedCard) : pausedCard;
  }

  if (state.phase === "error" && state.error?.openSettings) {
    const errorButton = (
      <button
        type="button"
        aria-label={`语音操控出错：${state.error.message}`}
        title={`${state.error.message}——点按打开设置`}
        className={`${SHELL} h-8 max-w-[300px] gap-1.5 px-3 text-xs`}
        onClick={openSettings}
      >
        <TriangleAlert size={14} aria-hidden />
        <span className="truncate">{state.error.message}</span>
      </button>
    );
    return state.handsFree ? handsFreeWrap(errorButton) : errorButton;
  }

  if (state.phase === "error") {
    const message = state.error?.message ?? "语音操控出错";
    const canStop = state.error?.reason === "busy" && !!state.sessionId;
    const card = (
      <div
        role="alert"
        className="nm-card vc-pill-anim w-[300px] space-y-2 rounded-2xl p-3 text-xs text-[var(--t2)]"
      >
        <div className="flex items-start gap-1.5">
          <TriangleAlert size={14} aria-hidden className="mt-0.5 shrink-0" />
          <div className="min-w-0 space-y-1">
            <p className="break-words leading-5">{message}</p>
            {state.transcript && (
              <p
                className="break-words whitespace-pre-wrap text-[11px] leading-4 text-[var(--t5)]"
                title={state.transcript}
              >
                你说：{state.transcript}
              </p>
            )}
          </div>
        </div>
        <div className="flex flex-wrap items-center justify-end gap-1.5">
          {canStop && !state.handsFree && (
            <button
              type="button"
              className="btn-sm-action nm-outset"
              onClick={stop}
            >
              停止
            </button>
          )}
          <button
            type="button"
            className="btn-sm-action nm-outset"
            onClick={openMain}
          >
            打开主窗口
          </button>
          <button
            type="button"
            className="btn-sm-action nm-outset"
            onClick={collapse}
          >
            收起
          </button>
        </div>
      </div>
    );
    return state.handsFree ? handsFreeWrap(card) : card;
  }

  if (state.phase === "recording") {
    return (
      <RecordingBar
        level={level}
        partial={state.partial}
        onCancel={() => onCancel?.()}
      />
    );
  }

  if (state.phase === "finalizing") {
    return (
      <div
        role="status"
        aria-label="语音操控：识别中"
        title="识别中……"
        className={`${SHELL} h-8 gap-2 px-3 text-xs`}
      >
        <Loader2 size={14} aria-hidden className="wmsg-activity" />
        识别中…
      </div>
    );
  }

  if (state.phase === "sending") {
    const card = (
      <div
        role="region"
        aria-label="语音操控：发送中"
        className="nm-card vc-pill-anim w-[340px] space-y-2 rounded-2xl p-3 text-xs text-[var(--t2)]"
      >
        <p className="text-[11px] font-medium text-[var(--t5)]">你说</p>
        <p
          className={`${TRANSCRIPT_SCROLL} text-[var(--t2)]`}
          title={state.transcript}
        >
          {state.transcript}
        </p>
        <p className="flex items-center gap-1.5 text-[11px] text-[var(--t5)]">
          <Loader2 size={12} aria-hidden className="wmsg-activity" />
          发送中…
        </p>
      </div>
    );
    return state.handsFree ? handsFreeWrap(card) : card;
  }

  if (state.phase === "working") {
    if (state.ask && !state.ask.resolved) {
      const askCard = (
        <AskPanel
          key={state.ask.questionId}
          ask={state.ask}
          transcript={state.transcript}
          sessionId={state.sessionId}
          stopping={state.stopping}
          handsFree={state.handsFree}
          voiceAnswerPhase={state.askVoicePhase}
          level={level}
          partial={state.partial}
          onRespond={onAskRespond}
          onStop={stop}
          onOpenMain={openMain}
        />
      );
      return state.handsFree ? handsFreeWrap(askCard) : askCard;
    }
    if (state.confirm) {
      const confirmCard = (
        <ConfirmPanel
          key={state.confirm.id}
          confirm={state.confirm}
          transcript={state.transcript}
          sessionId={state.sessionId}
          stopping={state.stopping}
          handsFree={state.handsFree}
          voiceAnswerPhase={state.confirmVoicePhase}
          level={level}
          partial={state.partial}
          onRespond={onConfirmRespond ? respondConfirm : undefined}
          onStop={stop}
        />
      );
      return state.handsFree ? handsFreeWrap(confirmCard) : confirmCard;
    }
    const statusLine = state.interrupting
      ? "正在听你改口…"
      : (state.caption ?? state.statusDetail ?? "正在思考…");
    const shown = statusLine.endsWith("…") ? statusLine : `${statusLine}…`;
    const card = (
      <div
        role="region"
        aria-label="语音操控：处理中"
        className="nm-card vc-pill-anim w-[360px] space-y-2 rounded-2xl p-3 text-xs text-[var(--t2)]"
      >
        <div className="flex items-start justify-between gap-2">
          <div className="min-w-0 flex-1">
            <p className="text-[11px] font-medium text-[var(--t5)]">你说</p>
            <p
              className={TRANSCRIPT_SCROLL}
              title={state.transcript}
            >
              {state.transcript}
            </p>
          </div>
          {!state.handsFree && (
            <button
              type="button"
              aria-label="停止生成"
              title={state.stopping ? "正在停止…" : "停止生成"}
              className="btn-sm-action nm-outset shrink-0"
              onClick={stop}
              disabled={!state.sessionId || state.stopping}
              aria-busy={state.stopping || undefined}
            >
              停止
            </button>
          )}
        </div>
        {state.handsFree && (
          <p className="text-[11px] text-[var(--t5)]">免提中 · 可直接开口打断</p>
        )}
        <div className="flex items-center gap-1.5 border-t border-[var(--edge)] pt-2 text-[11px] text-[var(--t4)]">
          <span
            aria-hidden
            className="vc-pill-rec-dot h-1.5 w-1.5 rounded-full bg-[var(--brand)]"
          />
          <span className="truncate" title={shown}>
            {shown}
          </span>
        </div>
        {state.visionNote && (
          <p className="text-[11px] leading-5 text-[var(--t5)]" role="note">
            {state.visionNote}
          </p>
        )}
        {state.ask?.resolved && <ResolvedAskRow ask={state.ask} />}
        <ReplyArea text={state.reply} placeholder="等待回复…" follow />
        <div className="flex items-center justify-end border-t border-[var(--edge)] pt-2">
          <button
            type="button"
            className="btn-sm-action nm-outset"
            onClick={openMain}
          >
            在主窗口查看
          </button>
        </div>
      </div>
    );
    return state.handsFree ? handsFreeWrap(card) : card;
  }

  if (state.phase === "done") {
    const outcomeLabel =
      state.outcome === "interrupted"
        ? "已停止"
        : state.outcome === "failed"
          ? `失败：${state.detail ?? "本轮失败"}`
          : "完成";
    const placeholder =
      state.outcome === "interrupted"
        ? "已停止"
        : state.outcome === "failed"
          ? "本轮失败"
          : "没有回复内容";
    const card = (
      <div
        role="region"
        aria-label={`语音操控：${state.outcome === "interrupted" ? "已停止" : state.outcome === "failed" ? "失败" : "完成"}`}
        className="nm-card vc-pill-anim w-[360px] space-y-2 rounded-2xl p-3 text-xs text-[var(--t2)]"
      >
        <div>
          <p className="text-[11px] font-medium text-[var(--t5)]">你说</p>
          <p className={TRANSCRIPT_SCROLL} title={state.transcript}>
            {state.transcript}
          </p>
        </div>
        <div className="border-t border-[var(--edge)] pt-2">
          <ReplyArea text={state.reply} placeholder={placeholder} />
          {state.visionNote && (
            <p className="mt-1.5 text-[11px] leading-5 text-[var(--t5)]" role="note">
              {state.visionNote}
            </p>
          )}
        </div>
        <div className="flex items-center justify-between gap-2 border-t border-[var(--edge)] pt-2 text-[11px]">
          <span className="min-w-0 truncate text-[var(--t5)]" title={outcomeLabel}>
            {outcomeLabel}
          </span>
          <div className="flex shrink-0 items-center gap-1.5">
            <button
              type="button"
              className="btn-sm-action nm-outset"
              onClick={openMain}
            >
              在主窗口查看
            </button>
            <button
              type="button"
              className="btn-sm-action nm-outset"
              onClick={collapse}
            >
              收起
            </button>
          </div>
        </div>
        {state.reply.length > 800 && (
          <p className="text-[11px] leading-5 text-[var(--t5)]">
            内容较长，已在主窗口完整显示
          </p>
        )}
      </div>
    );
    return state.handsFree ? handsFreeWrap(card) : card;
  }

  // idle（cancelled 短暂态在 reducer 里也落回 idle）
  if (state.handsFree) {
    return handsFreeWrap();
  }
  const keyLabel = hotkey?.display ?? "热键";
  const unregistered = hotkey !== null && !hotkey.registered;
  const title = unregistered
    ? `语音操控待命中——热键 ${keyLabel} 未注册${hotkey?.error ? `（${hotkey.error}）` : "（可能被占用）"}，点按打开设置`
    : `语音操控待命中——按住 ${keyLabel} 说话；点按打开设置`;
  return (
    <div className="vc-pill-idle nm-card flex items-center gap-0.5 rounded-full p-1">
      <button
        type="button"
        aria-label="语音操控：待命中"
        title={title}
        className="relative flex h-9 w-9 shrink-0 items-center justify-center rounded-full bg-[var(--brand)] text-white transition-transform duration-[var(--dur-chip)] ease-[var(--ease-out)] hover:scale-105 active:scale-95"
        onClick={onOpenSettings}
      >
        <Mic size={17} aria-hidden />
        {unregistered && (
          <span
            aria-hidden
            className="absolute right-0.5 top-0.5 h-2 w-2 rounded-full bg-amber-400 ring-1 ring-white/70"
          />
        )}
      </button>
      <button
        type="button"
        aria-label="开启免提"
        title="开启免提：连续对话，开口即可打断"
        className="flex h-9 items-center gap-1 whitespace-nowrap rounded-full px-2.5 text-xs font-medium text-[var(--t2)] transition-colors duration-[var(--dur-chip)] ease-[var(--ease-out)] hover:bg-[var(--hover-bg)]"
        onClick={() => onHandsfreeStart?.()}
      >
        <Headphones size={13} aria-hidden />
        免提
      </button>
    </div>
  );
}
