// GraphCanvas 渲染引擎：建图 → 场景/力场/Three 实例 → 交互与渲染循环 → 清理。
// 从 GraphCanvas.tsx 的建场 effect 搬出；交互契约与清理顺序不变。

import * as THREE from "three";
import { OrbitControls } from "three/examples/jsm/controls/OrbitControls.js";
import { CSS2DRenderer } from "three/examples/jsm/renderers/CSS2DRenderer.js";
import { EffectComposer } from "three/examples/jsm/postprocessing/EffectComposer.js";
import { RenderPass } from "three/examples/jsm/postprocessing/RenderPass.js";
import { UnrealBloomPass } from "three/examples/jsm/postprocessing/UnrealBloomPass.js";
import { CloudField, Starfield } from "./NebulaField";
import { Force3D, KINETIC_EPSILON } from "./graph-force3d";
import { buildScene, isHub, labelDegreeFloor } from "./graph-scene";
import type { Scene } from "./graph-scene";
import type { Rect } from "./graph-declutter";
import {
  BLOOM_RADIUS,
  BLOOM_STRENGTH,
  BLOOM_THRESHOLD,
  CAMERA_DIR,
  EDGE_SEG,
  FAR_RATIO,
  FOV,
  NEAR_RATIO,
  SEPARATE_GAP,
  SEPARATE_MAX_N,
  STEP_BUDGET_MS,
  canReuseLayout,
  getLayoutCache,
  isClickGesture,
  nodeRadiusOf,
  setLayoutCache,
  type GraphCanvasProps,
  type GraphKeyboardApi,
} from "./graph-canvas-helpers";
import { createPlaques, declutterPlaques } from "./graph-canvas-plaques";
import { createAppearanceController } from "./graph-canvas-appearance";
import { createKeyboardCursor } from "./graph-canvas-keyboard";
import { createEdgeMaterial, createNodeMaterial } from "./graph-materials";

export function mountGraphCanvas(
  container: HTMLDivElement,
  propsRef: { current: GraphCanvasProps },
  kbApi: { current: GraphKeyboardApi | null },
): () => void {
    const p = propsRef.current;
    const scene: Scene = buildScene(p.graph, {
      ownerOrder: p.ownerOrder,
      tagOrder: p.tagOrder,
      tagGroups: p.tagGroups,
      ownerNames: p.ownerNames,
      looseness: p.looseness,
      now: Date.now(),
    });
    const N = scene.nodes.length;
    const E = scene.edges.length;
    const force = new Force3D(scene);

    // ── 力场：rAF 时间切片推进 ──
    let settled = false;
    let running = false;
    const pos = force.pos;
    /** 唤醒力场。所有「让它继续跑」的路径都必须走这里——曾经拖拽松手那条漏了，
     *  结果节点停在松手处再也不动，注释却写着「从新位置继续平衡」。
     *  停机只有一处（收敛），恢复却有好几条，漏一条就是一块死区。 */
    const resumeForce = () => {
      force.reheat();
      settled = false;
      running = true;
    };
    const labelFloor = labelDegreeFloor(scene.nodes);

    // ── 落位顺序与键盘游标 ──
    // 锚点先占（它们是骨架，路牌比任务名重要），任务按连接度降序：
    // 谁重要谁先占位，撞上了才让
    const order = scene.nodes
      .map((node, i) => ({ node, i }))
      .sort((a, b) =>
        (a.node.kind === "task" ? 1 : 0) - (b.node.kind === "task" ? 1 : 0) ||
        b.node.degree - a.node.degree,
      )
      .map((x) => x.i);

    // 画布是纯 WebGL，屏幕上没有一个可聚焦的元素，键盘用户无从下手。
    // 自己维护一个游标（当前落在哪个任务节点），方向键移动、回车选中、
    // Esc 清除；落点用 aria-live 报给读屏。
    // 游标只在任务节点间走：锚点不是可选对象（点选也拾取不到它们）。
    const kbCursor = createKeyboardCursor(scene, order, container, propsRef);
    kbApi.current = kbCursor.api;

    // ── WebGL2 能力探测 ──
    // 起不来画布时（虚拟机、老显卡、禁用硬件加速）要在画布位置说明原因：
    // 白屏加一句报错没人看得懂，也不能把异常吞掉当没事发生
    let renderer: THREE.WebGLRenderer;
    try {
      renderer = new THREE.WebGLRenderer({
        antialias: true,
        powerPreference: "high-performance",
      });
    } catch (e) {
      console.error("[graph] WebGL2 context unavailable", e);
      const note = document.createElement("div");
      note.className = "graph-notice";
      note.textContent = "这台机器没有可用的 WebGL2，图谱画不出来";
      container.appendChild(note);
      return () => {
        kbCursor.live.remove();
        note.remove();
        kbApi.current = null;
      };
    }
    let pixelRatio = Math.min(window.devicePixelRatio || 1, 2);
    renderer.setPixelRatio(pixelRatio);
    // 纯黑真空：没有星雾底色，背景就是宇宙本身
    renderer.setClearColor(0x000000, 1);
    // 不接 OutputPass、也不开色调映射：着色器直出的就是设计稿里的原始 sRGB 色值，
    // 再过一层 sRGB 转换等于把整套调色板整体抬亮一档
    renderer.toneMapping = THREE.NoToneMapping;
    renderer.outputColorSpace = THREE.LinearSRGBColorSpace;
    container.appendChild(renderer.domElement);

    const labelHost = document.createElement("div");
    labelHost.className = "graph-labels";
    container.appendChild(labelHost);
    const labelRenderer = new CSS2DRenderer({ element: labelHost });

    const world = new THREE.Scene();
    const camera = new THREE.PerspectiveCamera(FOV, 1, 1, 6000);
    const R = scene.radius;
    // 视觉小样的定稿机位：(-96, 232, 700) / R 258 = 2.882R。视线方向同比例保留，
    // 长度也照抄——这条距离直接决定星点的屏幕大小（点径 ∝ 1/距离），
    // 凑近了就等于把粒子相对云胀一圈，云一叠就自己发起光来
    camera.position.set(R * CAMERA_DIR.x, R * CAMERA_DIR.y, R * CAMERA_DIR.z);
    camera.near = R * NEAR_RATIO;
    camera.far = R * FAR_RATIO;

    const controls = new OrbitControls(camera, renderer.domElement);
    // 系统声明「减少动效」时，整张画布都不许自己动：相机不自转、不带阻尼
    // 滑行（松手后还在飘），云噪声不漂，布局也不播中间态
    const reducedMotion =
      typeof window.matchMedia === "function" &&
      window.matchMedia("(prefers-reduced-motion: reduce)").matches;
    controls.enableDamping = !reducedMotion;
    controls.dampingFactor = 0.06;
    controls.rotateSpeed = 0.62;
    controls.zoomSpeed = 0.72;
    controls.minDistance = R * 0.9;
    controls.maxDistance = R * 7.5;
    // 静止时极缓自转：图谱是「活着」的，但不抢注意力
    controls.autoRotate = !reducedMotion;
    controls.autoRotateSpeed = 0.22;

    // 同一批节点、同一外径：接着上次的坐标与机位走，别把用户正在看的视角弹回去
    const cache = getLayoutCache();
    if (canReuseLayout(cache, scene.nodes.map((n) => n.id), R)) {
      for (let i = 0; i < N; i++) {
        pos[i * 3] = cache.pos[i * 3];
        pos[i * 3 + 1] = cache.pos[i * 3 + 1];
        pos[i * 3 + 2] = cache.pos[i * 3 + 2];
      }
      camera.position.set(...cache.camera);
      controls.target.set(...cache.target);
      controls.update();
    }

    const stars = new Starfield({ sceneRadius: scene.radius, pixelRatio });
    stars.addTo(world);
    // 云团挂在结构锚点上：一团正好罩一组同类星体，颜色才有得可反射
    const clouds = new CloudField({
      anchors: scene.nodes.map((n, i) => (n.kind === "hub" ? i : -1)).filter((i) => i >= 0),
      samplable: scene.nodes.map((n, i) => (n.kind === "task" ? i : -1)).filter((i) => i >= 0),
      sceneRadius: scene.radius,
      pixelRatio,
    });
    clouds.addTo(world);
    // 云色只在调色板/筛选变过时重算；跟随锚点的位移则每帧更新
    let cloudsDirty = true;
    const markCloudsDirty = () => {
      cloudsDirty = true;
    };

    // ── 节点点云 ──
    const nodePos = new Float32Array(N * 3);
    const nodeColor = new Float32Array(N * 3);
    const nodeSize = new Float32Array(N);
    const nodeAlpha = new Float32Array(N);
    // 注意力/筛选层算出的基础亮度。nodeAlpha 是它乘上深度衰减后的结果——
    // 相机一直在自转，远近关系每帧都在变，两者得分开存
    const alphaBase = new Float32Array(N);
    const nodeGeo = new THREE.BufferGeometry();
    nodeGeo.setAttribute("position", new THREE.BufferAttribute(nodePos, 3));
    nodeGeo.setAttribute("aColor", new THREE.BufferAttribute(nodeColor, 3));
    nodeGeo.setAttribute("aSize", new THREE.BufferAttribute(nodeSize, 1));
    nodeGeo.setAttribute("aAlpha", new THREE.BufferAttribute(nodeAlpha, 1));
    const nodeMat = createNodeMaterial(pixelRatio);
    const nodePoints = new THREE.Points(nodeGeo, nodeMat);
    world.add(nodePoints);

    // ── 边：星轨窄带 ──
    const edgeStart = new Float32Array(E * EDGE_SEG * 3);
    const edgeEnd = new Float32Array(E * EDGE_SEG * 3);
    const edgeColor = new Float32Array(E * EDGE_SEG * 3);
    const edgeAlpha = new Float32Array(E * EDGE_SEG);
    const edgeCorner = new Float32Array(E * EDGE_SEG * 2);
    const edgeIdx = new Uint32Array(E * 6);
    for (let e = 0; e < E; e++) {
      const v = e * EDGE_SEG;
      const o = e * 6;
      // 角点按 (-1,0) (+1,0) (-1,1) (+1,1) 铺开，索引连成两张同向三角形
      edgeIdx[o] = v; edgeIdx[o + 1] = v + 1; edgeIdx[o + 2] = v + 3;
      edgeIdx[o + 3] = v; edgeIdx[o + 4] = v + 3; edgeIdx[o + 5] = v + 2;
      for (let c = 0; c < EDGE_SEG; c++) {
        edgeCorner[(v + c) * 2] = c & 1 ? 1 : -1;
        edgeCorner[(v + c) * 2 + 1] = c >> 1;
      }
    }
    const edgeGeo = new THREE.BufferGeometry();
    edgeGeo.setAttribute("aStart", new THREE.BufferAttribute(edgeStart, 3));
    edgeGeo.setAttribute("aEnd", new THREE.BufferAttribute(edgeEnd, 3));
    edgeGeo.setAttribute("aColor", new THREE.BufferAttribute(edgeColor, 3));
    edgeGeo.setAttribute("aAlpha", new THREE.BufferAttribute(edgeAlpha, 1));
    edgeGeo.setAttribute("aCorner", new THREE.BufferAttribute(edgeCorner, 2));
    edgeGeo.setIndex(new THREE.BufferAttribute(edgeIdx, 1));
    // 顶点是着色器里才展开的，包围球只能给个假值，否则算出来是 NaN
    edgeGeo.boundingSphere = new THREE.Sphere(new THREE.Vector3(), 1e6);
    const edgeMat = createEdgeMaterial(p.edgeWidth);
    const edgeLines = new THREE.Mesh(edgeGeo, edgeMat);
    edgeLines.frustumCulled = false;
    world.add(edgeLines);

    const composer = new EffectComposer(renderer);
    composer.addPass(new RenderPass(world, camera));
    const bloom = new UnrealBloomPass(
      new THREE.Vector2(1, 1),
      BLOOM_STRENGTH,
      BLOOM_RADIUS,
      BLOOM_THRESHOLD,
    );
    composer.addPass(bloom);

    // ── 选中环：全场唯一允许「动」的结构件 ──
    const ringMat = new THREE.MeshBasicMaterial({
      color: 0x8ff2e0,
      transparent: true,
      opacity: 0,
      side: THREE.DoubleSide,
      depthWrite: false,
      blending: THREE.AdditiveBlending,
    });
    const ring = new THREE.Mesh(new THREE.RingGeometry(1, 1.16, 72), ringMat);
    ring.visible = false;
    world.add(ring);

    // ── 铭牌（CSS2D 承载文字 + 屏幕空间避让） ──
    const plaques = createPlaques(scene, world);

    // ── 邻接表：hover/选中高亮、拾取都用它 ──
    const adjacency: Array<Set<number>> = scene.nodes.map(() => new Set());
    scene.edges.forEach((e) => {
      adjacency[e.a].add(e.b);
      adjacency[e.b].add(e.a);
    });

    // ── 外观控制器：基础色 / 注意力 / 连线与铭牌资格（不碰布局） ──
    const { refreshAppearance, baseColor } = createAppearanceController({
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
    });

    refreshAppearance();

    // ── 视口 ──
    let width = 0;
    let height = 0;
    const resize = () => {
      const w = container.clientWidth;
      const h = container.clientHeight;
      if (w < 2 || h < 2) return;
      width = w;
      height = h;
      // devicePixelRatio 会变（窗口拖到另一块不同缩放的屏幕）：只在建场取一次
      // 的话，拖过去之后画布仍按旧倍率渲染（要么糊，要么过采样）
      const pr = Math.min(window.devicePixelRatio || 1, 2);
      if (pr !== pixelRatio) {
        pixelRatio = pr;
        renderer.setPixelRatio(pr);
        nodeMat.uniforms.uPR.value = pr;
        stars.setPixelRatio(pr);
        clouds.setPixelRatio(pr);
      }
      // 第三参必须留默认 true：置 false 时 three 只改绘图缓冲、不写 style，
      // canvas 就按「缓冲像素」去布局（= CSS 尺寸 × devicePixelRatio），
      // 直接撑成容器的两倍再被 overflow 裁掉左上一角——看着像没居中
      renderer.setSize(w, h);
      composer.setSize(w, h);
      labelRenderer.setSize(w, h);
      edgeMat.uniforms.uRes.value.set(w, h);
      camera.aspect = w / h;
      camera.updateProjectionMatrix();
    };
    resize();
    const ro = new ResizeObserver(resize);
    ro.observe(container);

    // ── 拾取：屏幕空间最近点（点云没有实体可射线求交，
    //    而且铭牌避让本来就要每个节点投影一次，顺手复用） ──
    const proj = new THREE.Vector3();
    let screen: Float32Array = new Float32Array(N * 3);
    const projectAll = () => {
      for (let i = 0; i < N; i++) {
        proj.set(pos[i * 3], pos[i * 3 + 1], pos[i * 3 + 2]).project(camera);
        screen[i * 3] = (proj.x * 0.5 + 0.5) * width;
        screen[i * 3 + 1] = (-proj.y * 0.5 + 0.5) * height;
        screen[i * 3 + 2] = proj.z;
      }
    };
    const pick = (mx: number, my: number): number => {
      let best = -1;
      let bestD = 22 * 22;
      let bestZ = Infinity;
      for (let i = 0; i < N; i++) {
        if (isHub(scene.nodes[i].id)) continue;
        if (screen[i * 3 + 2] > 1) continue; // 相机背后
        const dx = screen[i * 3] - mx;
        const dy = screen[i * 3 + 1] - my;
        const d = dx * dx + dy * dy;
        if (d > bestD) continue;
        // 屏幕上更近优先；距离几乎相同时取离相机更近的（视觉上在前面那个）
        if (d > bestD * 0.7 && screen[i * 3 + 2] > bestZ) continue;
        best = i;
        bestD = Math.min(bestD, d);
        bestZ = screen[i * 3 + 2];
      }
      return best;
    };

    const idAt = (i: number) => (i >= 0 ? scene.nodes[i].id : null);

    // ── 指针事件 ──
    const ray = new THREE.Raycaster();
    const grabNormal = new THREE.Vector3();
    const grabHit = new THREE.Vector3();
    const grabOffset = new THREE.Vector3();
    const grabPlane = new THREE.Plane();
    const ndc = new THREE.Vector2();
    const lastPointer = { clientX: 0, clientY: 0 };
    let dragging = -1;
    // 按下点与「拖过了」标记：旋转视角时用来把松手从点选里剔出去
    let pressX = 0;
    let pressY = 0;
    let pressMoved = false;
    const ndcOf = (p: { clientX: number; clientY: number }, rect: DOMRect) => {
      ndc.set(
        ((p.clientX - rect.left) / rect.width) * 2 - 1,
        -((p.clientY - rect.top) / rect.height) * 2 + 1,
      );
      return ndc;
    };

    const onPointerMove = (e: PointerEvent) => {
      lastPointer.clientX = e.clientX;
      lastPointer.clientY = e.clientY;
      if (!pressMoved && !isClickGesture({ x: pressX, y: pressY }, e)) {
        pressMoved = true;
      }
      const rect = renderer.domElement.getBoundingClientRect();
      // 当帧重新拾取：hover 状态可能来自上一帧的相机位置，直接拿旧命中会错
      propsRef.current.onHover(idAt(pick(e.clientX - rect.left, e.clientY - rect.top)));
    };
    const onPointerDown = (e: PointerEvent) => {
      if (e.button !== 0) return;
      // 按下位置先记下来（哪怕没按在节点上）：旋转视角也是从空白处起手的，
      // 松手压在节点上时靠这个位移判定把它从「点选」里剔出去
      pressX = e.clientX;
      pressY = e.clientY;
      pressMoved = false;
      const rect = renderer.domElement.getBoundingClientRect();
      const i = pick(e.clientX - rect.left, e.clientY - rect.top);
      if (i < 0) return;
      // 按在业务节点上 = 固定它（拖走），否则交给 OrbitControls 转视角
      controls.enabled = false;
      dragging = i;
      camera.getWorldDirection(grabNormal);
      grabPlane.setFromNormalAndCoplanarPoint(
        grabNormal,
        new THREE.Vector3(pos[i * 3], pos[i * 3 + 1], pos[i * 3 + 2]),
      );
      ray.setFromCamera(ndcOf(e, rect), camera);
      ray.ray.intersectPlane(grabPlane, grabHit);
      grabOffset.set(
        pos[i * 3] - grabHit.x,
        pos[i * 3 + 1] - grabHit.y,
        pos[i * 3 + 2] - grabHit.z,
      );
    };
    const onPointerUp = () => {
      if (dragging < 0) return;
      controls.enabled = true;
      dragging = -1;
      // 拖拽是在力场之外改的坐标，松手得让它重新参与平衡，否则全场就此定格
      resumeForce();
    };
    const onClick = (e: MouseEvent) => {
      if (pressMoved) return; // 拖过了：这是旋转视角，不是点选
      const rect = renderer.domElement.getBoundingClientRect();
      const i = pick(e.clientX - rect.left, e.clientY - rect.top);
      propsRef.current.onSelect(idAt(i));
    };
    const onLeave = () => propsRef.current.onHover(null);

    const el = renderer.domElement;
    el.addEventListener("pointermove", onPointerMove);
    el.addEventListener("pointerdown", onPointerDown);
    window.addEventListener("pointerup", onPointerUp);
    el.addEventListener("click", onClick);
    el.addEventListener("pointerleave", onLeave);

    const pushGeometry = () => {
      for (let i = 0; i < N; i++) {
        nodePos[i * 3] = pos[i * 3];
        nodePos[i * 3 + 1] = pos[i * 3 + 1];
        nodePos[i * 3 + 2] = pos[i * 3 + 2];
        plaques[i].obj.position.set(pos[i * 3], pos[i * 3 + 1], pos[i * 3 + 2]);
      }
      for (let e = 0; e < E; e++) {
        const { a, b } = scene.edges[e];
        for (let k = 0; k < EDGE_SEG; k++) {
          const v = (e * EDGE_SEG + k) * 3;
          edgeStart[v] = pos[a * 3];
          edgeStart[v + 1] = pos[a * 3 + 1];
          edgeStart[v + 2] = pos[a * 3 + 2];
          edgeEnd[v] = pos[b * 3];
          edgeEnd[v + 1] = pos[b * 3 + 1];
          edgeEnd[v + 2] = pos[b * 3 + 2];
        }
      }
      nodeGeo.attributes.position.needsUpdate = true;
      nodeGeo.attributes.aColor.needsUpdate = true;
      nodeGeo.attributes.aSize.needsUpdate = true;
      applyDepthFade();
      nodeGeo.attributes.aAlpha.needsUpdate = true;
      edgeGeo.attributes.aStart.needsUpdate = true;
      edgeGeo.attributes.aEnd.needsUpdate = true;
      nodeGeo.computeBoundingSphere();
    };

    /**
     * 深度衰减：远处退进黑场，深度感靠亮度差而不是描边。
     *
     * 少了这一层，远半边星云和近半边一样亮。加色混合下几百个亮点在同一块
     * 像素上逐粒累加，远侧不压暗就会直接顶过 Bloom 阈值糊成一片过曝白斑——
     * 那是「云自己在发光」的观感，正好把星云的分层拆了。
     * 系数折算自小样（260 / 620 @ R=258，相机 2.87R），按 R 等比放大。
     */
    const applyDepthFade = () => {
      const cam = camera.position;
      for (let i = 0; i < N; i++) {
        const dx = pos[i * 3] - cam.x;
        const dy = pos[i * 3 + 1] - cam.y;
        const dz = pos[i * 3 + 2] - cam.z;
        const d = Math.sqrt(dx * dx + dy * dy + dz * dz);
        const fade = Math.min(Math.max(1.4 - (d - R) / (R * 2.403), 0.46), 1);
        nodeAlpha[i] = alphaBase[i] * fade;
      }
    };

    /**
     * 收敛收尾，顺序不能换：先 separate 再 normalize。
     *
     * separate 按绝对间距把还贴在一起的两点推开，normalize 是把全场整体乘一个
     * 系数去命中 R——反过来的话，推开的距离会被随后的缩放再改一次，最后外径
     * 就不是 R 了。开不开布局动画走的是同一个函数，否则同一份数据开和关
     * 会长出两张不同的图。
     */
    const finishLayout = () => {
      // 小图补一遍最小间距：收敛后仍贴在一起的两个点，光点和铭牌会叠成一坨
      if (N <= SEPARATE_MAX_N) force.separate(nodeRadiusOf(scene) * SEPARATE_GAP);
      force.normalize(R);
    };

    const restLayout = () => {
      finishLayout();
      // 手动重跑一律播中间态：用户点了「重新布局」就是要看它长出来。
      // （画面这期间照常渲染，不需要「构图计算中」那句）
      animated = true;
      resumeForce();
    };
    // 两条路径都走 rAF 时间切片（每帧 ≤10ms 且 ≤400 步）。
    // 「不播布局动画」只是不画中间态，不是把 700 步同步跑完——万级任务
    // 那一下能把主线程冻住一秒多（实测 700 步 ≈ 1.1s），期间整个应用无响应。
    let animated = p.autoLayout && !reducedMotion;
    running = true;
    settled = false;

    // 静态构图期间的黑屏给个说法：否则用户以为画布坏了
    const computing = document.createElement("div");
    computing.className = "graph-notice";
    computing.textContent = "构图计算中…";
    if (!animated) container.appendChild(computing);

    // THREE.Clock 已废弃且只为拿一个 elapsed，自己记起点即可
    const startedAt = performance.now();
    let raf = 0;
    const obstacles: Rect[] = [];

    const tick = () => {
      raf = requestAnimationFrame(tick);
      const t = (performance.now() - startedAt) / 1000;

      if (running && !settled) {
        // 时间切片：一帧只花固定预算跑力场，大图也不会卡住主线程
        const deadline = performance.now() + STEP_BUDGET_MS;
        let steps = 0;
        while (performance.now() < deadline && steps < 400) {
          force.step();
          steps++;
          if (force.kinetic() < KINETIC_EPSILON) {
            settled = true;
            break;
          }
        }
        if (settled) {
          finishLayout();
          running = false;
          // 位置整场变了，云色（按附近星体采样）要重采一次
          markCloudsDirty();
          refreshAppearance();
          computing.remove();
        }
        // 静态构图不画中间态：画了就是布局动画，这一档开关就没意义了。
        // 但收敛那一帧要照常上传——归一后的坐标得进顶点缓冲，否则画的是
        // 归一前那一份（相机按 R 摆、画面却是旧尺度）
        if (animated || settled) pushGeometry();
      }

      // 静态构图还没收敛：这一帧不出画（黑屏 + 「构图计算中」提示），
      // 等布局就绪再一次性出图
      if (!animated && !settled) return;

      if (dragging >= 0) {
        // 拖拽固定：节点跟着指针走，跑在力场之外，松手后从新位置继续平衡
        const rect = el.getBoundingClientRect();
        ray.setFromCamera(ndcOf(lastPointer, rect), camera);
        if (ray.ray.intersectPlane(grabPlane, grabHit)) {
          pos[dragging * 3] = grabHit.x + grabOffset.x;
          pos[dragging * 3 + 1] = grabHit.y + grabOffset.y;
          pos[dragging * 3 + 2] = grabHit.z + grabOffset.z;
          pushGeometry();
        }
      }

      controls.update();
      applyDepthFade();
      nodeGeo.attributes.aAlpha.needsUpdate = true;
      projectAll();

      const sel = propsRef.current.selectedId;
      const selIdx = sel ? scene.indexOf.get(sel) ?? -1 : -1;
      // 选中优先；没选中时环画在键盘游标上（键盘用户看得见自己走到哪了）
      const kbIdx = kbCursor.currentIndex();
      const ringIdx = selIdx >= 0 ? selIdx : kbIdx;
      if (ringIdx >= 0) {
        ring.visible = true;
        ring.position.set(pos[ringIdx * 3], pos[ringIdx * 3 + 1], pos[ringIdx * 3 + 2]);
        ring.lookAt(camera.position);
        const s = scene.nodes[ringIdx].radius * 2.4;
        ring.scale.setScalar(s);
      } else {
        ring.visible = false;
      }

      // 铭牌：压透明度隐藏，不是 visible=false（否则永远退出摆位）
      for (let i = 0; i < N; i++) {
        const pl = plaques[i];
        if (!pl.want) continue;
        pl.el.style.opacity = pl.cull ? "0.12" : "1";
      }

      declutterPlaques({
        plaques,
        order,
        screen,
        obstacles,
        width,
        height,
        obstacleRects: () => propsRef.current.obstacleRects(),
      });
      clouds.follow(pos);
      if (cloudsDirty) {
        clouds.sample(pos, baseColor);
        cloudsDirty = false;
      }
      clouds.update(reducedMotion ? 0 : t);
      composer.render();
      labelRenderer.render(world, camera);
    };

    pushGeometry();
    projectAll();
    refreshAppearance();
    raf = requestAnimationFrame(tick);

    // 「重新布局」：暖机重跑一轮
    const onRelayout = () => restLayout();
    window.addEventListener("graph:relayout", onRelayout);
    const onAppearance = () => refreshAppearance();
    window.addEventListener("graph:appearance", onAppearance);

    return () => {
      // 先存构图与机位：重建时（改依赖、换过滤器…）紧接着就要接着它走
      setLayoutCache({
        ids: scene.nodes.map((n) => n.id),
        radius: R,
        pos: new Float32Array(pos),
        camera: [camera.position.x, camera.position.y, camera.position.z],
        target: [controls.target.x, controls.target.y, controls.target.z],
      });
      window.removeEventListener("graph:relayout", onRelayout);
      window.removeEventListener("graph:appearance", onAppearance);
      cancelAnimationFrame(raf);
      computing.remove();
      kbCursor.live.remove();
      kbApi.current = null;
      ro.disconnect();
      el.removeEventListener("pointermove", onPointerMove);
      el.removeEventListener("pointerdown", onPointerDown);
      window.removeEventListener("pointerup", onPointerUp);
      el.removeEventListener("click", onClick);
      el.removeEventListener("pointerleave", onLeave);
      controls.dispose();
      nodeGeo.dispose();
      nodeMat.dispose();
      edgeGeo.dispose();
      edgeMat.dispose();
      ring.geometry.dispose();
      ringMat.dispose();
      for (const pl of plaques) pl.obj.removeFromParent();
      stars.dispose();
      clouds.dispose();
      bloom.dispose();
      composer.dispose();
      renderer.dispose();
      // 主动交还 GPU 上下文：只 dispose 不还上下文，浏览器要等整个页面卸载
      // 才回收，图谱页反复进出时显存一路涨
      renderer.forceContextLoss();
      el.remove();
      labelHost.remove();
    };
}
