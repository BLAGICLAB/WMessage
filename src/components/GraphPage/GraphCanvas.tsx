// 图谱画布（星云方案）：Three.js 三维场景 + 自研三维力场。
//
// 为什么不用 Sigma：Sigma 是严格二维的，没有相机和投影，拖拽旋转与纵深
// 这两样都做不出来——星云方案的核心恰恰是它们。旧版
// 「Sigma + ForceAtlas2 worker」整套已下线（含首页速览卡共用的 graph-adapter）。
//
// 交互契约与旧版一致：hover 邻接高亮其余淡出、点选详情、拖拽旋转视图、
// 节点拖拽固定、搜索描环、Esc 清除选择、「重新布局」重跑一轮力场。
//
// 布局不在渲染循环里：rAF 每帧只花固定毫秒预算推进力场（时间切片），
// 收敛后停机。大图一次性同步跑完会卡住首帧，万级任务更是会卡十几秒。
//
// 场景构建 / 交互与渲染循环在 graph-canvas-engine.ts，组件壳只保留
// effect 接线与键盘事件。

import { useEffect, useRef } from "react";
import {
  setLayoutCache,
  type GraphCanvasProps,
  type GraphKeyboardApi,
} from "./graph-canvas-helpers";
import { mountGraphCanvas } from "./graph-canvas-engine";
export {
  CAMERA_DIST_RATIO,
  CLICK_SLOP_PX,
  canReuseLayout,
  isClickGesture,
  markAppearanceDirty,
} from "./graph-canvas-helpers";
export type { GraphCanvasProps } from "./graph-canvas-helpers";
export {
  EDGE_DEPTH_CLAMP_MAX,
  EDGE_DEPTH_CLAMP_MIN,
  EDGE_DEPTH_REF,
  EDGE_NDC_SCALE,
  EDGE_WIDTH,
  NODE_POINT_MAX_PX,
  NODE_POINT_SCALE,
  createEdgeMaterial,
  createNodeMaterial,
} from "./graph-materials";

export default function GraphCanvas(props: GraphCanvasProps) {
  const containerRef = useRef<HTMLDivElement>(null);
  const propsRef = useRef(props);
  propsRef.current = props;
  /** 键盘游标接口：画布建好时填进来，键盘事件从这里驱动 */
  const kbApi = useRef<GraphKeyboardApi | null>(null);

  // ── 建图 → 场景 + 力场 + Three 实例（场景输入变更时重建） ──
  useEffect(() => {
    const container = containerRef.current;
    if (!container) return;
    return mountGraphCanvas(container, propsRef, kbApi);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [
    props.graph,
    props.tagGroups,
    props.ownerOrder,
    props.ownerNames,
    props.tagOrder,
    props.looseness,
  ]);

  // ── 「重新布局」信号 ──
  useEffect(() => {
    if (props.relayoutSignal > 0) {
      window.dispatchEvent(new CustomEvent("graph:relayout"));
    }
  }, [props.relayoutSignal]);

  // ── 外观态变化：只在力场之上重算着色/淡出/铭牌资格，不碰布局 ──
  useEffect(() => {
    window.dispatchEvent(new CustomEvent("graph:appearance"));
  }, [
    props.hoverId,
    props.selectedId,
    props.searchMatchIds,
    props.colorMode,
    props.labelDensity,
    props.edgeWidth,
  ]);

  // 离开图谱页就把缓存丢掉：下次进来仍是定稿机位，只有页内改数据才接着走。
  // 声明在主 effect 之后，卸载时清理按声明顺序跑——先存后清。
  useEffect(() => () => {
    setLayoutCache(null);
  }, []);

  // ── 键盘：方向键走图、回车选中、Esc 清除选择 ──
  const onKeyDown = (e: React.KeyboardEvent<HTMLDivElement>) => {
    const api = kbApi.current;
    if (!api) return;
    switch (e.key) {
      case "ArrowRight":
      case "ArrowDown":
        api.move(1);
        e.preventDefault();
        break;
      case "ArrowLeft":
      case "ArrowUp":
        api.move(-1);
        e.preventDefault();
        break;
      case "Home":
        api.edge("first");
        e.preventDefault();
        break;
      case "End":
        api.edge("last");
        e.preventDefault();
        break;
      case "Enter":
      case " ":
        api.activate();
        e.preventDefault();
        break;
      case "Escape":
        api.clear();
        e.preventDefault();
        break;
      default:
        break;
    }
  };

  return (
    <div
      ref={containerRef}
      className="graph-canvas h-full w-full"
      data-testid="graph-canvas"
      // 画布自身可聚焦：键盘用户要能进得来（里面没有可聚焦的 DOM 元素）
      tabIndex={0}
      role="application"
      aria-label="任务图谱三维画布"
      aria-describedby="graph-canvas-hint"
      onKeyDown={onKeyDown}
    >
      <p id="graph-canvas-hint" className="sr-only">
        方向键在任务节点间移动，回车选中当前节点，Esc 清除选择。
      </p>
    </div>
  );
}
