import { useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { applyFontSizeSync } from "../../lib/botConfig";
import { unlistenSafe } from "../../lib/useTauriListen";
import {
  applySetting,
  getSetting,
  subscribeSystem,
  toggleTheme,
} from "../../theme";
import type { ThemeSetting } from "../../theme";

/** 主题与字号同步：主题落 DOM、跟随系统外观、全局快捷键切主题、
 *  字号配置启动拉取并在变更广播时回调（主窗口据此重套归档规则）。 */
export function useAppTheme(
  onFontConfig: (archiveAfterDays: number | null | undefined) => void,
): { theme: ThemeSetting; setTheme: (theme: ThemeSetting) => void } {
  const [theme, setTheme] = useState<ThemeSetting>(getSetting);
  const onFontConfigRef = useRef(onFontConfig);
  useEffect(() => {
    onFontConfigRef.current = onFontConfig;
  });

  useEffect(() => {
    applySetting(theme);
  }, [theme]);
  useEffect(() => subscribeSystem(setTheme), []);
  useEffect(
    () =>
      applyFontSizeSync((c) => {
        onFontConfigRef.current(c.archiveAfterDays);
      }),
    [],
  );
  // 全局快捷键 Cmd/Ctrl+Alt+T：Rust 侧发 toggle-theme 给主窗口
  useEffect(() => {
    const unlisten = listen("toggle-theme", () => setTheme(toggleTheme()));
    return () => {
      unlistenSafe(unlisten);
    };
  }, []);

  return { theme, setTheme };
}
