import { useEffect, useState } from "react";
import { Mic } from "lucide-react";
import { invoke } from "@tauri-apps/api/core";
import { useAppsSession } from "../AppsPage/AppsSessionContext";
import { useTauriListen } from "../../lib/useTauriListen";

/** 语音操控状态胶囊：功能开启时右下角常驻的待命小图标（会话进行中的六态
 *  随语音内核批次接入事件后展开）。点按打开设置页的「语音操控」分区；
 *  开关关闭（含本胶囊面板内或设置页里）即退出——显隐完全跟随
 *  `vc_get_enabled` + `vc-config-changed` 事件，不在本地做第二份真相。
 *  与页内画中画同层但互斥：画中画开着时让位（同在右下角，画中画优先）。 */
export function VcPill({ onOpenSettings }: { onOpenSettings: () => void }) {
  const { pip } = useAppsSession();
  const [enabled, setEnabled] = useState(false);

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

  if (!enabled || pip) return null;
  return (
    <button
      type="button"
      aria-label="语音操控：待命中"
      title="语音操控待命中——语音内核就绪后按住热键说话；点按打开设置"
      className="nm-card fixed right-4 bottom-4 z-30 flex h-10 w-10 items-center justify-center rounded-full text-[var(--t2)] transition-colors duration-[var(--dur-chip)] ease-[var(--ease-out)] hover:bg-[var(--hover-bg)]"
      onClick={onOpenSettings}
    >
      <Mic size={16} aria-hidden />
    </button>
  );
}
