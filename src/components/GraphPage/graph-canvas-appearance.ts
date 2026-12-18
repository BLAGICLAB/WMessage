// 外观控制器：基础色/尺寸 → 选中与 hover 注意力 → 边透明度与宽度 →
// 铭牌资格。不碰布局：切着色模式/标签密度/连线粗细时只重算这一层。

import type * as THREE from "three";
import { hexToRgb01 } from "./NebulaField";
import { HUB_COLOR, resolveNodeColor } from "./graph-palette";
import type { GraphColorMode } from "./graph-build";
import type { Scene } from "./graph-scene";
import { EDGE_WIDTH } from "./graph-materials";
import {
  EDGE_SEG,
  markAppearanceDirty,
  type GraphCanvasProps,
} from "./graph-canvas-helpers";
import type { Plaque } from "./graph-canvas-plaques";

export interface AppearanceDeps {
  scene: Scene;
  adjacency: Array<Set<number>>;
  nodeGeo: THREE.BufferGeometry;
  edgeGeo: THREE.BufferGeometry;
  edgeMat: THREE.ShaderMaterial;
  plaques: Plaque[];
  ringMat: THREE.MeshBasicMaterial;
  labelFloor: number;
  propsRef: { current: GraphCanvasProps };
  markCloudsDirty: () => void;
  nodeColor: Float32Array;
  nodeSize: Float32Array;
  alphaBase: Float32Array;
  edgeColor: Float32Array;
  edgeAlpha: Float32Array;
}

export function createAppearanceController(deps: AppearanceDeps): {
  refreshAppearance: () => void;
  baseColor: Array<[number, number, number]>;
} {
  const {
    scene,
    adjacency,
    nodeGeo,
    edgeGeo,
    edgeMat,
    plaques,
    ringMat,
    labelFloor,
    propsRef,
    markCloudsDirty,
    nodeColor,
    nodeSize,
    alphaBase,
    edgeColor,
    edgeAlpha,
  } = deps;
  const N = scene.nodes.length;
  const E = scene.edges.length;

  // ── 语义键 → 颜色（建图时固化，切着色模式只重算颜色，不动布局） ──
  const rgbOf = (hex: string) => hexToRgb01(hex);
  const HUB_RGB = rgbOf(HUB_COLOR);
  const baseColor: Array<[number, number, number]> = scene.nodes.map((node) =>
    node.kind === "task"
      ? rgbOf(resolveNodeColor("status", node))
      : HUB_RGB,
  );
  const baseSize = new Float32Array(N);
  scene.nodes.forEach((node, i) => {
    baseSize[i] = node.kind === "task" ? node.radius : node.radius * 1.15;
  });

  const writeColors = (mode: GraphColorMode) => {
    let changed = false;
    scene.nodes.forEach((node, i) => {
      const c = node.kind === "task" ? rgbOf(resolveNodeColor(mode, node)) : HUB_RGB;
      if (baseColor[i][0] !== c[0] || baseColor[i][1] !== c[1] || baseColor[i][2] !== c[2]) {
        changed = true;
      }
      baseColor[i] = c;
    });
    // 云色是按附近星体的颜色采样的：颜色没变就别重采样
    // （悬停/选中只改亮度，改亮度也动不了云的颜色）
    if (changed) markCloudsDirty();
  };

  // ── 注意力（选中优先，无选中才用 hover）：全场只压暗一次 ──
  const focusIndex = () => {
    const p = propsRef.current;
    if (p.selectedId) return scene.indexOf.get(p.selectedId) ?? -1;
    if (p.hoverId) return scene.indexOf.get(p.hoverId) ?? -1;
    return -1;
  };

  // 搜索命中节点（≤18 个时全体亮铭牌，超过只留计数——一片亮字等于没亮）
  const searchHits = () => {
    const ids = propsRef.current.searchMatchIds;
    if (!ids || ids.size === 0) return [] as number[];
    return [...ids]
      .map((id) => scene.indexOf.get(id))
      .filter((i): i is number => i !== undefined);
  };

  const refreshAppearance = () => {
    const p = propsRef.current;
    writeColors(p.colorMode);
    const focus = focusIndex();
    const near = new Set<number>();
    if (focus >= 0) {
      near.add(focus);
      adjacency[focus].forEach((j) => near.add(j));
    }
    const hits = new Set(searchHits());
    const inFocus = (i: number) => focus < 0 || near.has(i);

    for (let i = 0; i < N; i++) {
      const isFocus = i === focus;
      const isHit = hits.has(i);
      // 别把非注意力节点压成背景尘：压太狠整片星云看着像被清空了
      const lit = inFocus(i) && scene.nodes[i].kind === "task";
      alphaBase[i] = lit ? (isFocus || isHit ? 1 : 0.85) : 0.26;
      nodeSize[i] = baseSize[i] * (isFocus ? 1.5 : isHit ? 1.2 : 1);
      const c = baseColor[i];
      nodeColor[i * 3] = c[0];
      nodeColor[i * 3 + 1] = c[1];
      nodeColor[i * 3 + 2] = c[2];
    }
    // 锚点：结构骨架常驻，不参与筛选淡出（它不是检索对象）
    for (let i = 0; i < N; i++) {
      if (scene.nodes[i].kind === "hub") {
        alphaBase[i] = focus < 0 || near.has(i) ? 0.5 : 0.22;
      }
    }

    // 边：只保留注意力邻域内的，其余退成尘。
    // 加色混合下 alpha 会被混和方式平方衰减，所以这里的数值看着虚高是刻意的：
    // 平方之后语义边才刚好爬到 Bloom 阈值起辉，弱边仍留在阈值下当淡光路
    edgeMat.uniforms.uWidth.value = EDGE_WIDTH[p.edgeWidth];
    for (let e = 0; e < E; e++) {
      const { a, b } = scene.edges[e];
      const on = focus < 0 || a === focus || b === focus ||
        (near.has(a) && near.has(b));
      // 只压 alpha 不换色：星轨要的是「这束光从哪颗星发出来」，
      // 换成中性灰整片就退化成一张灰网，分不出连线归属
      const alpha = on ? (focus < 0 ? 0.72 : 0.95) : 0.2;
      const c = baseColor[a];
      for (let k = 0; k < EDGE_SEG; k++) {
        const v = (e * EDGE_SEG + k) * 3;
        edgeColor[v] = c[0];
        edgeColor[v + 1] = c[1];
        edgeColor[v + 2] = c[2];
        edgeAlpha[e * EDGE_SEG + k] = alpha;
      }
    }
    markAppearanceDirty(nodeGeo, edgeGeo);

    // 铭牌资格：锚点常驻；任务按密度档位 + 注意力
    const dense = p.labelDensity === "dense";
    const sparse = p.labelDensity === "sparse";
    // hits 就是 searchHits() 那一份，同一次刷新里搜命中不会变，不必再算一遍
    const showAllHits = hits.size > 0 && hits.size <= 18;
    // 选中态只放行焦点 + 最重的 12 个邻居，否则节点一选中就是一片字墙
    const topNeighbors = new Set<number>();
    if (focus >= 0) {
      topNeighbors.add(focus);
      [...adjacency[focus]]
        .sort((x, y) => scene.nodes[y].degree - scene.nodes[x].degree)
        .slice(0, 12)
        .forEach((j) => topNeighbors.add(j));
    }
    for (let i = 0; i < N; i++) {
      const node = scene.nodes[i];
      let want: boolean;
      if (node.kind === "hub") {
        want = true;
      } else if (showAllHits && hits.has(i)) {
        want = true;
      } else if (focus >= 0) {
        want = topNeighbors.has(i);
      } else {
        want = dense || (!sparse && node.degree >= labelFloor);
      }
      if (want && focus >= 0 && !inFocus(i) && !showAllHits) want = false;
      plaques[i].want = want;
      plaques[i].obj.visible = want;
      plaques[i].el.style.opacity = want ? "1" : "0";
      // 合成层提升只给显示中的铭牌（见 main.css 的 .graph-plaque.is-on）
      plaques[i].el.classList.toggle("is-on", want);
    }
    ringMat.opacity = 0.85;
  };

  return { refreshAppearance, baseColor };
}
