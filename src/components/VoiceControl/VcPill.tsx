import { useEffect, useRef, useState } from "react";
import { Loader2, Mic, TriangleAlert } from "lucide-react";
import { useVcPillState } from "./useVcPillState";

export type VcPillProps = {
  onOpenSettings: () => void;
  /** 「在主窗口查看」：聚焦主窗口；带 sessionId 时切到该会话 */
  onOpenMain?: (sessionId?: string | null) => void;
  /** 录音中取消（vc_cancel） */
  onCancel?: () => void;
  /** 回复中停止（bot_stop） */
  onStop?: (sessionId: string) => void;
};

const SHELL = "nm-card flex items-center rounded-full text-[var(--t2)]";
/** 录音波形柱数量与采样间隔（后端约 20Hz 广播电平） */
const WAVE_BARS = 9;
const WAVE_INTERVAL_MS = 80;

function RecordingBar({
  level,
  onCancel,
}: {
  level: number;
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
    <div
      role="status"
      aria-label="语音操控：录音中，松开热键结束"
      title="录音中——松开热键结束"
      className={`${SHELL} h-9 gap-2 rounded-full px-3 text-xs`}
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

/** 语音操控状态浮窗本体（渲染在桌面独立浮窗里）。
 *  待命圆钮 → 录音条 → 识别中 → 识别文字卡片 → 执行/流式回复卡片 → 完成/错误卡片；
 *  浮窗创建/销毁由后端按开关管理（voice/pill.rs），事件投影见 useVcPillState。 */
export function VcPill({
  onOpenSettings,
  onOpenMain,
  onCancel,
  onStop,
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
  const stop = () => {
    if (!state.sessionId) return;
    dispatch({ type: "stop_requested" });
    onStop?.(state.sessionId);
  };

  if (state.phase === "error" && state.error?.openSettings) {
    return (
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
  }

  if (state.phase === "error") {
    const message = state.error?.message ?? "语音操控出错";
    const canStop = state.error?.reason === "busy" && !!state.sessionId;
    return (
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
                className="truncate text-[11px] text-[var(--t5)]"
                title={state.transcript}
              >
                你说：{state.transcript}
              </p>
            )}
          </div>
        </div>
        <div className="flex flex-wrap items-center justify-end gap-1.5">
          {canStop && (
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
  }

  if (state.phase === "recording") {
    return <RecordingBar level={level} onCancel={() => onCancel?.()} />;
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
    return (
      <div
        role="region"
        aria-label="语音操控：发送中"
        className="nm-card vc-pill-anim w-[340px] space-y-2 rounded-2xl p-3 text-xs text-[var(--t2)]"
      >
        <p className="text-[11px] font-medium text-[var(--t5)]">你说</p>
        <p
          className="vc-pill-clamp break-words leading-5 text-[var(--t2)]"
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
  }

  if (state.phase === "working") {
    const statusLine =
      state.caption ?? state.statusDetail ?? "正在思考…";
    const shown = statusLine.endsWith("…") ? statusLine : `${statusLine}…`;
    return (
      <div
        role="region"
        aria-label="语音操控：处理中"
        className="nm-card vc-pill-anim w-[360px] space-y-2 rounded-2xl p-3 text-xs text-[var(--t2)]"
      >
        <div className="flex items-start justify-between gap-2">
          <div className="min-w-0 flex-1">
            <p className="text-[11px] font-medium text-[var(--t5)]">你说</p>
            <p
              className="truncate text-[var(--t4)]"
              title={state.transcript}
            >
              {state.transcript}
            </p>
          </div>
          <button
            type="button"
            aria-label="停止生成"
            title="停止生成"
            className="btn-sm-action nm-outset shrink-0"
            onClick={stop}
            disabled={!state.sessionId}
          >
            停止
          </button>
        </div>
        <div className="flex items-center gap-1.5 border-t border-[var(--edge)] pt-2 text-[11px] text-[var(--t4)]">
          <span
            aria-hidden
            className="vc-pill-rec-dot h-1.5 w-1.5 rounded-full bg-[var(--brand)]"
          />
          <span className="truncate" title={shown}>
            {shown}
          </span>
        </div>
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
    return (
      <div
        role="region"
        aria-label={`语音操控：${state.outcome === "interrupted" ? "已停止" : state.outcome === "failed" ? "失败" : "完成"}`}
        className="nm-card vc-pill-anim w-[360px] space-y-2 rounded-2xl p-3 text-xs text-[var(--t2)]"
      >
        <div>
          <p className="text-[11px] font-medium text-[var(--t5)]">你说</p>
          <p className="truncate text-[var(--t4)]" title={state.transcript}>
            {state.transcript}
          </p>
        </div>
        <div className="border-t border-[var(--edge)] pt-2">
          <ReplyArea text={state.reply} placeholder={placeholder} />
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
  }

  // idle（cancelled 短暂态在 reducer 里也落回 idle）
  const keyLabel = hotkey?.display ?? "热键";
  const unregistered = hotkey !== null && !hotkey.registered;
  const title = unregistered
    ? `语音操控待命中——热键 ${keyLabel} 未注册${hotkey?.error ? `（${hotkey.error}）` : "（可能被占用）"}，点按打开设置`
    : `语音操控待命中——按住 ${keyLabel} 说话；点按打开设置`;
  return (
    <button
      type="button"
      aria-label="语音操控：待命中"
      title={title}
      className={`${SHELL} relative h-10 w-10 justify-center transition-colors duration-[var(--dur-chip)] ease-[var(--ease-out)] hover:bg-[var(--hover-bg)]`}
      onClick={onOpenSettings}
    >
      <Mic size={16} aria-hidden />
      {unregistered && (
        <span
          aria-hidden
          className="absolute right-1 top-1 h-2 w-2 rounded-full bg-amber-400"
        />
      )}
    </button>
  );
}
