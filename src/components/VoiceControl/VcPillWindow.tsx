import { useEffect, useRef } from "react";
import { invoke } from "@tauri-apps/api/core";
import { VcPill } from "./VcPill";

/** 桌面浮窗入口（`index.html?window=vc-pill`）：在独立透明置顶小窗里渲染胶囊。
 *  内容尺寸随状态变化（待命圆钮 / 录音条 / 报错长条），用 ResizeObserver
 *  量出后把窗口收拢到内容大小，避免透明区域挡住桌面点击；点按胶囊唤回
 *  主窗口并深链设置页。 */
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
    <div ref={rootRef} className="vc-pill-root inline-flex p-1.5">
      <VcPill
        onOpenSettings={() => {
          void invoke("vc_pill_open_settings").catch(() => {});
        }}
      />
    </div>
  );
}
