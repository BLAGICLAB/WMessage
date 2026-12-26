import { useEffect, useRef } from "react";
import { invoke } from "@tauri-apps/api/core";
import { respondTaskQuestion } from "../../lib/taskAsk";
import { VcPill } from "./VcPill";

/** 桌面浮窗入口（`index.html?window=vc-pill`）：在独立透明置顶小窗里渲染胶囊。
 *  内容尺寸随状态变化（待命圆钮 / 录音条 / 文字卡片 / 报错卡片），用 ResizeObserver
 *  量出后把窗口收拢到内容大小，避免透明区域挡住桌面点击；按钮命令统一在这里调用。 */
export function VcPillWindow() {
  const rootRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const el = rootRef.current;
    if (!el) return;
    let lastW = 0;
    let lastH = 0;
    const report = () => {
      const rect = el.getBoundingClientRect();
      const width = Math.ceil(rect.width);
      const height = Math.ceil(rect.height);
      if (width <= 0 || height <= 0) return;
      if (width === lastW && height === lastH) return;
      lastW = width;
      lastH = height;
      invoke("vc_pill_resize", { width, height }).catch(() => {});
    };
    const observer = new ResizeObserver(report);
    observer.observe(el);
    report();
    return () => observer.disconnect();
  }, []);

  return (
    <div ref={rootRef} className="vc-pill-root inline-flex w-max p-1.5">
      <VcPill
        onOpenSettings={() => {
          void invoke("vc_pill_open_settings").catch(() => {});
        }}
        onOpenMain={(sessionId) => {
          void invoke("vc_pill_open_main", { sessionId: sessionId ?? null }).catch(
            () => {},
          );
        }}
        onCancel={() => {
          void invoke("vc_cancel").catch(() => {});
        }}
        onHandsfreeStart={() => {
          void invoke("vc_handsfree_start").catch(() => {});
        }}
        onHandsfreeStop={() => {
          void invoke("vc_handsfree_stop").catch(() => {});
        }}
        onStop={async (sessionId) => {
          const stopped = await invoke<number>("vc_stop", { sessionId });
          return typeof stopped === "number" ? stopped : 0;
        }}
        onConfirmRespond={async (confirm, approved, always) => {
          await invoke("bot_confirm_response", {
            requestId: confirm.id,
            approved,
            always,
          });
        }}
        onAskRespond={async (ask, action, answer) => {
          // MCP elicitation 走独立命令（空文本 = 拒绝）；普通提问走通知表应答
          if (ask.source === "mcp_elicit") {
            await invoke("elicit_respond", {
              qid: ask.questionId,
              text: action === "answer" ? (answer ?? "") : "",
            });
            return;
          }
          await respondTaskQuestion(
            ask.questionId,
            action,
            action === "answer" ? answer : undefined,
          );
        }}
      />
    </div>
  );
}
