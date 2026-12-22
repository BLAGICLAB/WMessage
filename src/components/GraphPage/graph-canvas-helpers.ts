// GraphCanvas 共享常量与纯 helper：相机/泛光参数、点击手势判据、
// 布局缓存复用判据与节点半径换算。渲染引擎、组件壳与单测共用同一份。

import type * as THREE from "three";
import type { BuiltGraph, GraphColorMode } from "./graph-build";
import type {
  GraphEdgeWidth,
  GraphLabelDensity,
  GraphLooseness,
} from "../../lib/graphPrefs";
import type { Rect } from "./graph-declutter";
import type { Scene } from "./graph-scene";

/** Bloom 参数。threshold 是「星体发光 / 云团不发光」那条分界线：
 *  星体与星轨芯部越过它起辉，云团粒子恒在它之下。压低了云就开始自己发光。 */
export const BLOOM_STRENGTH = 1.35;
export const BLOOM_RADIUS = 0.82;
export const BLOOM_THRESHOLD = 0.42;

/** 相机：74° 广角（纵深夸张一点，星云才铺得开），近远裁剪面按场景外径给 */
export const FOV = 74;
export const NEAR_RATIO = 0.004;
export const FAR_RATIO = 12;

/** 定稿机位（相对布局外径）：视线方向与距离都照抄视觉小样 */
export const CAMERA_DIR = { x: -0.372, y: 0.899, z: 2.713 } as const;

/** 机位距离 / 布局外径：星点的屏幕大小 ∝ 1/它（场景层的星点尺寸下限按它换算） */
export const CAMERA_DIST_RATIO = Math.hypot(
  CAMERA_DIR.x,
  CAMERA_DIR.y,
  CAMERA_DIR.z,
);

/** 每条边的角点数（窄带 = 2 个三角形 = 4 个角） */
export const EDGE_SEG = 4;

/** 力场每帧时间切片预算（毫秒） */
export const STEP_BUDGET_MS = 10;

/** separate() 是 O(N²)，超过这个规模就不跑了：万级任务宁可在几处小重叠上让步 */
export const SEPARATE_MAX_N = 1200;
/** 补间距时每颗节点的半径倍率（nodeRadius 已经含 √ 度数压缩） */
export const SEPARATE_GAP = 2.2;

/** 外观刷新写完颜色/尺寸后必须标脏，否则画面停在上一帧。
 *  这里曾经只标了边、漏了星体：收敛之后 pushGeometry 不再被调用，切着色维度
 *  就成了「连线变色、星体不变」。两边的规则收成一个函数，再漏时单测直接红。 */
export function markAppearanceDirty(
  nodeGeo: THREE.BufferGeometry,
  edgeGeo: THREE.BufferGeometry,
): void {
  nodeGeo.attributes.aColor.needsUpdate = true;
  nodeGeo.attributes.aSize.needsUpdate = true;
  edgeGeo.attributes.aColor.needsUpdate = true;
  edgeGeo.attributes.aAlpha.needsUpdate = true;
}

export interface GraphCanvasProps {
  graph: BuiltGraph;
  colorMode: GraphColorMode;
  /** 标签密度（少=仅焦点 / 标准 / 多=全部） */
  labelDensity: GraphLabelDensity;
  /** 连线粗细 */
  edgeWidth: GraphEdgeWidth;
  /** 打开时自动跑布局动画（关 = 直接给静态构图，「重新布局」仍可手动跑） */
  autoLayout: boolean;
  /** 布局松散度：切换即重建 */
  looseness: GraphLooseness;
  /** 标签 → 同义组键（键缺失 = 独立组） */
  tagGroups?: Map<string, string>;
  /** 成员注入序（与 chips 色点共用同一事实源） */
  ownerOrder: Map<string, number>;
  /** 标签注入序（与 chips 色点共用同一事实源） */
  tagOrder: Map<string, number>;
  /** 成员语义键 → 显示名（锚点铭牌要印真名，不是 owner:0） */
  ownerNames?: Map<string, string>;
  /** 「重新布局」触发信号：+1 重新暖机跑一轮力场 */
  relayoutSignal: number;
  selectedId: string | null;
  hoverId: string | null;
  searchMatchIds: Set<string> | null;
  onHover: (id: string | null) => void;
  onSelect: (id: string | null) => void;
  /** 画布外可点的区域（详情面板、图例等）：铭牌避让要把它们当障碍 */
  obstacleRects: () => Rect[];
}

/**
 * 键盘游标接口：画布里的节点按连接度依次可及。
 * 画布是纯 WebGL，屏幕上没有可聚焦的元素——键盘要能走图，只能自己
 * 维护一个游标（当前落在哪个节点），并把它报给读屏。
 */
export interface GraphKeyboardApi {
  /** 游标前后移动一格 */
  move(delta: number): void;
  /** 游标跳到头 / 尾 */
  edge(to: "first" | "last"): void;
  /** 选中游标所在节点 */
  activate(): void;
  /** 清除选择与游标 */
  clear(): void;
}

/**
 * 点选判定：按下与松开的位移不超过这个像素数才算点击。
 *
 * 旋转视角是按住拖的：从空白处起手转一下、松手正好压在某颗星上，
 * 会被当成点选——用户转个视角就随机选中了一张卡。
 */
export const CLICK_SLOP_PX = 4;

/** 位移是否在「点击」的范围内（纯函数，单测直接钉住这条阈值） */
export function isClickGesture(
  down: { x: number; y: number },
  up: { x: number; y: number },
): boolean {
  return Math.hypot(up.x - down.x, up.y - down.y) <= CLICK_SLOP_PX;
}

/** 系统是否声明「减少动效」（媒体查询缺失的环境按未开启处理）。 */
export function prefersReducedMotion(): boolean {
  return (
    typeof window !== "undefined" &&
    typeof window.matchMedia === "function" &&
    window.matchMedia("(prefers-reduced-motion: reduce)").matches
  );
}

export interface MotionPolicy {
  damping: boolean;
  autoRotate: boolean;
  animateLayout: boolean;
  cloudDrift: boolean;
}

/** 减少动效档的运动策略：开启时相机不阻尼、不自转，布局不播中间态，
 *  云噪声不漂——四件事必须一起关，漏一件画面还在自己动。 */
export function motionPolicy(reduced: boolean): MotionPolicy {
  return reduced
    ? {
        damping: false,
        autoRotate: false,
        animateLayout: false,
        cloudDrift: false,
      }
    : {
        damping: true,
        autoRotate: true,
        animateLayout: true,
        cloudDrift: true,
      };
}

/** 上一次的构图与机位（模块级，跨重建与卸载都在）。
 *  改一条依赖只是换了几条边：节点集合与外径都没变。这时候把整场拆掉重建，等于
 *  把用户刚摆好的视角弹回定稿机位、再让整片星云从种子重排一遍——数据没大动，
 *  画面却整个重来。 */
interface LayoutCache {
  ids: string[];
  radius: number;
  pos: Float32Array;
  camera: [number, number, number];
  target: [number, number, number];
}
let layoutCache: LayoutCache | null = null;

export function getLayoutCache(): LayoutCache | null {
  return layoutCache;
}

export function setLayoutCache(cache: LayoutCache | null): void {
  layoutCache = cache;
}

/** 能不能接着上次的画面走：必须是同一批节点（逐位一致）与同一外径。
 *  换了松散度、增删了任务、动了过滤器——构图含义已经变了，重新来。 */
export function canReuseLayout(
  cache: LayoutCache | null,
  ids: string[],
  radius: number,
): cache is LayoutCache {
  if (!cache || cache.ids.length !== ids.length) return false;
  // R = k·√N，同一份输入每次算出的是同一个数，不需要容差
  if (cache.radius !== radius) return false;
  return cache.ids.every((id, i) => id === ids[i]);
}

/** 场景的平均节点半径（最小间距换算用） */
export function nodeRadiusOf(scene: Scene): number {
  if (scene.nodes.length === 0) return 2.6;
  let sum = 0;
  for (const n of scene.nodes) sum += n.radius;
  return sum / scene.nodes.length;
}
