import { useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { unlistenSafe } from "../../lib/useTauriListen";

/** 全局快捷键与命令面板：快速新建（Rust 事件 + 前端 keydown）、⌘K 开合。 */
export function useAppShortcuts(addTask: () => void) {
  const [paletteOpen, setPaletteOpen] = useState(false);

  // 全局快捷键快速新建（Rust 侧 Cmd+Ctrl+N / Ctrl+Alt+N）：当前页上层滑出新建浮窗
  useEffect(() => {
    const unlisten = listen("quick-add", () => {
      startNewTaskRef.current();
    });
    return () => {
      unlistenSafe(unlisten);
    };
  }, []);

  // 快捷新建（⌘/Ctrl+N 与 quick-add 事件共用）：关面板 + 当前页上层滑出新建浮窗
  const startNewTaskRef = useRef<() => void>(() => {});
  useEffect(() => {
    startNewTaskRef.current = () => {
      setPaletteOpen(false);
      addTaskRef.current();
    };
  });

  // 全局快捷键纯前端 keydown 实现，不碰 Rust 全局注册）：
  // ⌘/Ctrl+N 新建任务、⌘/Ctrl+K 命令面板开合。
  // isComposing 跳过：中文输入法组合期不得触发（防选词按到修饰键误新建）
  const addTaskRef = useRef(addTask);
  addTaskRef.current = addTask;
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.isComposing) return;
      if (!(e.metaKey || e.ctrlKey) || e.altKey || e.shiftKey) return;
      const k = e.key.toLowerCase();
      if (k === "n") {
        e.preventDefault();
        startNewTaskRef.current();
      } else if (k === "k") {
        e.preventDefault();
        setPaletteOpen((v) => !v);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  return { paletteOpen, setPaletteOpen };
}
