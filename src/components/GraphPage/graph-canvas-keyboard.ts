// 键盘游标：画布是纯 WebGL，屏幕上没有可聚焦元素，键盘用户无从下手。
// 自己维护一个游标（当前落在哪个任务节点），方向键移动、回车选中、
// Esc 清除；落点用 aria-live 报给读屏。游标只在任务节点间走：
// 锚点不是可选对象（点选也拾取不到它们）。

import type { GraphCanvasProps, GraphKeyboardApi } from "./graph-canvas-helpers";
import type { Scene } from "./graph-scene";

export interface KeyboardCursor {
  api: GraphKeyboardApi;
  /** 当前游标命中的节点下标（未落点 = -1） */
  currentIndex(): number;
  /** 屏幕外播报元素（卸载时移除） */
  live: HTMLDivElement;
}

export function createKeyboardCursor(
  scene: Scene,
  order: number[],
  container: HTMLElement,
  propsRef: { current: GraphCanvasProps },
): KeyboardCursor {
  const kbOrder = order.filter((i) => scene.nodes[i].kind === "task");
  let kbIndex = -1;
  const live = document.createElement("div");
  live.className = "sr-only";
  live.setAttribute("aria-live", "polite");
  container.appendChild(live);
  const announceKb = () => {
    if (kbIndex < 0) return;
    live.textContent = `任务：${scene.nodes[kbOrder[kbIndex]].label}`;
  };
  const api: GraphKeyboardApi = {
    move: (delta) => {
      if (kbOrder.length === 0) return;
      kbIndex =
        kbIndex < 0
          ? delta > 0
            ? 0
            : kbOrder.length - 1
          : (kbIndex + delta + kbOrder.length) % kbOrder.length;
      announceKb();
    },
    edge: (to) => {
      if (kbOrder.length === 0) return;
      kbIndex = to === "first" ? 0 : kbOrder.length - 1;
      announceKb();
    },
    activate: () => {
      if (kbIndex < 0) return;
      propsRef.current.onSelect(scene.nodes[kbOrder[kbIndex]].id);
    },
    clear: () => {
      kbIndex = -1;
      live.textContent = "";
      propsRef.current.onSelect(null);
    },
  };
  return {
    api,
    currentIndex: () => (kbIndex >= 0 ? kbOrder[kbIndex] : -1),
    live,
  };
}
