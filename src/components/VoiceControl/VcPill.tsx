import { useEffect, useState } from "react";
import { Loader2, Mic, TriangleAlert } from "lucide-react";
import { invoke } from "@tauri-apps/api/core";
import { useAppsSession } from "../AppsPage/AppsSessionContext";
import { useTauriListen } from "../../lib/useTauriListen";

/** 内核状态（与后端 VcPhase 的 serde 序列化一一对应：tag = phase） */
type VcState =
  | { phase: "idle" }
  | { phase: "recording" }
  | { phase: "finalizing" }
  | { phase: "error"; code: string; message: string }
  | { phase: "cancelled" };

/** 语音操控状态胶囊：功能开启时右下角常驻。待命 = 小圆图标；
 *  按住热键 → 录音中（红点脉冲）；松手 → 识别中（转圈）；出错 → 警示态
 *  （title 带行动指引，点按打开设置）。开关关闭（vc-config-changed = false）
 *  即退出；画中画可见时让位（同角互斥）。 */
export function VcPill({ onOpenSettings }: { onOpenSettings: () => void }) {
  const { pip } = useAppsSession();
  const [enabled, setEnabled] = useState(false);
  const [state, setState] = useState<VcState>({ phase: "idle" });

  useEffect(() => {
    let cancelled = false;
    invoke<boolean>("vc_get_enabled")
      .then((v) => {
        if (!cancelled) setEnabled(v);
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, []);
  useTauriListen<boolean>("vc-config-changed", (v) => setEnabled(v));
  useTauriListen<VcState>("vc-state", (s) => setState(s));

  if (!enabled || pip) return null;
  if (state.phase === "error") {
    return (
      <button
        type="button"
        aria-label={`语音操控出错：${state.message}`}
        title={`${state.message}——点按打开设置`}
        className="nm-card fixed right-4 bottom-4 z-30 flex h-8 max-w-[280px] items-center gap-1.5 rounded-full px-3 text-xs text-[var(--t2)]"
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
        className="nm-card fixed right-4 bottom-4 z-30 flex h-8 items-center gap-2 rounded-full px-3 text-xs text-[var(--t2)]"
      >
        <span
          aria-hidden
          className="h-2 w-2 animate-pulse rounded-full bg-red-500"
        />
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
        className="nm-card fixed right-4 bottom-4 z-30 flex h-8 items-center gap-2 rounded-full px-3 text-xs text-[var(--t2)]"
      >
        <Loader2 size={14} className="animate-spin" aria-hidden />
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
      className="nm-card fixed right-4 bottom-4 z-30 flex h-10 w-10 items-center justify-center rounded-full text-[var(--t2)] transition-colors duration-[var(--dur-chip)] ease-[var(--ease-out)] hover:bg-[var(--hover-bg)]"
      onClick={onOpenSettings}
    >
      <Mic size={16} aria-hidden />
    </button>
  );
}
