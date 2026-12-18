// 铭牌：CSS2D 元素创建（锚点常驻 / 任务带度数字）与屏幕空间避让。
// 铭牌拼装走 createElement + textContent：label 是任务标题，来源不可信
// （bot 写卡 / 外来 tasks.json 信封 / HTTP API）——innerHTML 会把尖括号当标记解析。

import type * as THREE from "three";
import { CSS2DObject } from "three/examples/jsm/renderers/CSS2DRenderer.js";
import {
  declutterPass,
  type DeclutterTarget,
  type Rect,
} from "./graph-declutter";
import type { Scene, SceneNode } from "./graph-scene";

export interface Plaque {
  el: HTMLDivElement;
  /** 承载避让偏移的里层（外层 transform 由 CSS2DRenderer 每帧覆写） */
  off: HTMLSpanElement;
  obj: CSS2DObject;
  w: number;
  h: number;
  dx: number;
  dy: number;
  /** 找不着落点：压透明度隐藏，而不是置 visible=false——
   *  置 false 之后它就永远退出摆位，下个机位明明空出来了也回不来 */
  cull: boolean;
  want: boolean;
  lift: number;
}

/** 铭牌避让每帧的预算。摆位是 O(M²)：3200 块实测 15ms、12800 块 68ms，
 *  一帧 16ms 根本放不下。预算耗尽后剩下的铭牌先隐一帧，下一帧接着摆。 */
const DECLUTTER_BUDGET_MS = 4;

function hubRole(node: SceneNode): string {
  return node.hubKind === "owner" ? "成员" : node.hubKind === "tag" ? "标签" : "状态";
}

/** 为场景节点建铭牌 DOM 并挂进 world（CSS2D 承载文字 + 屏幕空间避让） */
export function createPlaques(scene: Scene, world: THREE.Scene): Plaque[] {
  return scene.nodes.map((node) => {
    const el = document.createElement("div");
    el.className = `graph-plaque${node.kind === "task" ? "" : " is-hub"}`;
    // 偏移挂在里层：CSS2DRenderer 每帧覆写外层 transform（定位用），
    // 避让位移再写在外层等于两者相乘，铭牌实际会跑出避让模型算出的落点
    const off = document.createElement("span");
    off.className = "graph-plaque-off";
    // 铭牌拼装走 createElement + textContent：label 是任务标题，
    // 来源不可信（bot 写卡 / 外来 tasks.json 信封 / HTTP API）——
    // innerHTML 会把它当标记解析，标题里的尖括号会变成真的元素。
    if (node.kind === "task") {
      off.appendChild(document.createTextNode(node.label));
      const sub = document.createElement("span");
      sub.className = "graph-plaque-sub";
      sub.textContent = String(node.degree);
      off.appendChild(sub);
    } else {
      const kind = document.createElement("span");
      kind.className = "graph-plaque-kind";
      kind.textContent = hubRole(node);
      off.appendChild(kind);
      off.appendChild(document.createTextNode(node.label));
    }
    el.appendChild(off);
    el.style.opacity = "0";
    const obj = new CSS2DObject(el);
    world.add(obj);
    return {
      el,
      off,
      obj,
      w: 0,
      h: 0,
      dx: 0,
      dy: 0,
      cull: false,
      want: false,
      lift: node.kind === "task" ? -16 : -22,
    };
  });
}

/** 一帧铭牌避让：收集可见铭牌 → 屏幕坐标避让 → 写回落位与透明度。 */
export function declutterPlaques(params: {
  plaques: Plaque[];
  order: number[];
  screen: Float32Array;
  obstacles: Rect[];
  width: number;
  height: number;
  obstacleRects: () => Rect[];
}): void {
  const { plaques, order, screen, obstacles, width, height, obstacleRects } =
    params;
  obstacles.length = 0;
  for (const o of obstacleRects()) obstacles.push(o);
  const wanted: Plaque[] = [];
  const targets: DeclutterTarget[] = [];
  for (const i of order) {
    const pl = plaques[i];
    if (!pl.want) continue;
    if (!pl.w) {
      // 首帧元素还没被 CSS2DRenderer 挂进 DOM，量不到尺寸就等下一帧
      pl.w = pl.el.offsetWidth;
      pl.h = pl.el.offsetHeight;
      if (!pl.w) continue;
    }
    wanted.push(pl);
    targets.push({
      cx: screen[i * 3],
      cy: screen[i * 3 + 1],
      behind: screen[i * 3 + 2] > 1,
      w: pl.w,
      h: pl.h,
      lift: pl.lift,
      dx: pl.dx,
      dy: pl.dy,
    });
  }
  const results = declutterPass(targets, obstacles, width, height, {
    budgetMs: DECLUTTER_BUDGET_MS,
  });
  for (let k = 0; k < wanted.length; k++) {
    const pl = wanted[k];
    const r = results[k];
    pl.cull = r.culled;
    pl.dx = r.dx;
    pl.dy = r.dy;
    if (r.culled) continue;
    pl.off.style.setProperty("--dx", `${r.dx.toFixed(0)}px`);
    pl.off.style.setProperty("--dy", `${r.dy.toFixed(0)}px`);
    pl.el.style.opacity = "1";
  }
}
