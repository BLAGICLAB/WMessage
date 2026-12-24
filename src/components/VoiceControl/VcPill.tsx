import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Loader2, Mic, TriangleAlert } from "lucide-react";
import { useTauriListen } from "../../lib/useTauriListen";

/** 内核状态（与后端 VcPhase 的 serde 序列化一一对应：tag = phase） */
type VcState =
  | { phase: "idle" }
  | { phase: "recording" }
  | { phase: "finalizing" }
  | { phase: "error"; code: string; message: string }
  | { phase: "cancelled" };

/** 语音操控状态胶囊本体（渲染在桌面独立浮窗里，不再嵌在主窗口页面内）。
 *  待命 = 小圆图标；按住热键 → 录音中（红点）；松手 → 识别中（转圈）；
 *  出错 → 警示态（title 带行动指引，点按打开设置）。浮窗的创建/销毁由
 *  后端按开关管理（voice/pill.rs）。 */
export function VcPill({ onOpenSettings }: { onOpenSettings: () => void }) {
  const [state, setState] = useState<VcState>({ phase: "idle" });

  // 浮窗可能在录音进行中才建起来：挂载时对齐内核当前状态（事件是主通道）
  useEffect(() => {
    let cancelled = false;
    invoke<VcState>("vc_state")
      .then((s) => {
        if (!cancelled && s && typeof s === "object" && "phase" in s) {
          setState(s);
        }
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, []);
  useTauriListen<VcState>("vc-state", (s) => setState(s));

  const shell = "nm-card flex items-center rounded-full text-[var(--t2)]";
  if (state.phase === "error") {
    return (
      <button
        type="button"
        aria-label={`语音操控出错：${state.message}`}
        title={`${state.message}——点按打开设置`}
        className={`${shell} h-8 max-w-[280px] gap-1.5 px-3 text-xs`}
        onClick={onOpenSettings}
      >
        <TriangleAlert size={14} aria-hidden />
        <span className="truncate">{state.message}</span>
      </button>
    );
  }
  if (state.phase === "recording") {
    return (
      <div
        role="status"
        aria-label="语音操控：录音中，松开热键结束"
        title="录音中——松开热键结束"
        className={`${shell} h-8 gap-2 px-3 text-xs`}
      >
        <span aria-hidden className="h-2 w-2 rounded-full bg-red-500" />
        录音中
      </div>
    );
  }
  if (state.phase === "finalizing") {
    return (
      <div
        role="status"
        aria-label="语音操控：识别中"
        title="识别中……"
        className={`${shell} h-8 gap-2 px-3 text-xs`}
      >
        <Loader2 size={14} aria-hidden className="wmsg-activity" />
        识别中…
      </div>
    );
  }
  // idle（cancelled 短暂态与 idle 同形）
  return (
    <button
      type="button"
      aria-label="语音操控：待命中"
      title="语音操控待命中——按住热键说话；点按打开设置"
      className={`${shell} h-10 w-10 justify-center transition-colors duration-[var(--dur-chip)] ease-[var(--ease-out)] hover:bg-[var(--hover-bg)]`}
      onClick={onOpenSettings}
    >
      <Mic size={16} aria-hidden />
    </button>
  );
}
