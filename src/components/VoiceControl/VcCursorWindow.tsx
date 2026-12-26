import { useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";

/** agent 光标浮窗的状态（后端经 vc-cursor-visual 广播） */
type CursorVisualState =
  | "active"
  | "click"
  | "right-click"
  | "middle-click"
  | "scroll-up"
  | "scroll-down"
  | "drag-start"
  | "drag"
  | "drag-end"
  | "idle";

const STATES: ReadonlySet<string> = new Set([
  "active",
  "click",
  "right-click",
  "middle-click",
  "scroll-up",
  "scroll-down",
  "drag-start",
  "drag",
  "drag-end",
  "idle",
]);

/** 一次性涟漪状态：脉冲后自动回落 active（拖拽中的 drag 不在内） */
const PULSE_STATES: ReadonlySet<string> = new Set([
  "click",
  "right-click",
  "middle-click",
  "scroll-up",
  "scroll-down",
  "drag-start",
  "drag-end",
]);

function parseState(raw: unknown): CursorVisualState | null {
  if (typeof raw !== "string" || !STATES.has(raw)) return null;
  return raw as CursorVisualState;
}

/** 桌面光标浮窗入口（`index.html?window=vc-cursor`）：显示独立于系统指针的
 *  agent 光标；动作期间显示点击 / 拖拽涟漪，动作结束后保持可见，由后端延迟隐藏窗口。 */
export function VcCursorWindow() {
  const [state, setState] = useState<CursorVisualState>("active");
  const [pulse, setPulse] = useState(0);
  const resetTimerRef = useRef<number | null>(null);

  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | null = null;
    void listen<{ state?: string }>("vc-cursor-visual", (event) => {
      if (disposed) return;
      const next = parseState(event.payload?.state);
      if (!next) return;
      setState(next);
      if (PULSE_STATES.has(next)) {
        setPulse((n) => n + 1);
        if (resetTimerRef.current !== null) {
          window.clearTimeout(resetTimerRef.current);
        }
        resetTimerRef.current = window.setTimeout(() => {
          resetTimerRef.current = null;
          setState((cur) => (cur === next ? "active" : cur));
        }, 560);
      }
    })
      .then((off) => {
        if (disposed) off();
        else unlisten = off;
      })
      .catch(() => {});
    return () => {
      disposed = true;
      unlisten?.();
      if (resetTimerRef.current !== null) {
        window.clearTimeout(resetTimerRef.current);
        resetTimerRef.current = null;
      }
    };
  }, []);

  const ringVisible = state !== "active" && state !== "idle";

  return (
    <div
      className={`vc-agent-cursor vc-agent-cursor--${state}`}
      data-testid="vc-agent-cursor"
      aria-hidden="true"
    >
      {ringVisible && <span key={pulse} className="vc-agent-cursor-ring" />}
      <svg
        className="vc-agent-cursor-arrow"
        viewBox="0 0 96 96"
        width="96"
        height="96"
        aria-hidden="true"
      >
        <path d="M30 28 L30 72 L41 61 L49 77 L56.5 73.5 L48.5 58 L63 57.5 Z" />
      </svg>
    </div>
  );
}
