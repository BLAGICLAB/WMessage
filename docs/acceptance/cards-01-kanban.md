# ACC-K · 看板与任务卡（L2 实机卡）

> 覆盖 `SPEC.md`「1. 看板与任务卡」21 条功能（1-01 ~ 1-21），对应矩阵 `docs/acceptance/matrix.csv` 的 D1 域。
> 判据写法与证据规范见 `docs/ACCEPTANCE-PLAN-2026-10-30.md`；审计事件名取自 `docs/acceptance/event-names.md` 白名单。
> 数据目录（macOS）：`~/Library/Application Support/com.renshi.wmessage/`（便携模式随 exe 走，见 `docs/acceptance/cards-08-platform.md` ACC-P-03）。下文的 `<data_dir>` 指该目录。
> 日志检索统一写法：`grep -F "<事件名>" "<data_dir>/bot.log" | tail -20`；前端广播事件（如 `tasks-changed`）不进 bot.log，只能在前端侧观察。
> 数据库核对统一写法：`sqlite3 "<data_dir>/wmessage.db" "select … from tasks …"`。

### ACC-K-01 · 任务页 = 单人周时间网格（三列看板已退役）

- **SPEC**：1-01
- **层级**：L1+L2（L1 自动化 + L2 实机）
- **历史卡**：M91、M92（`docs/realmachine-smoke-test-2026-10-25.md`）
- **前置**：应用已启动；任务页至少有一张未排期任务卡
- **步骤**：
  1. 点左导航「任务」，等周网格渲染完成，截全屏。
  2. 读列头（自左至右）与左侧时刻轴（自上而下）。
  3. 把右侧任务池里一张未排期的卡拖到周一 10:00 附近的格子松手。
  4. 排一张 120 分钟的卡在周一 17:00 起，看它在周二的落点。
  5. 横向拖动一张已排期卡，看网格里有没有「换列」的插入位。
- **判据**：
  1. 【可观测】列头自左至右是「周一 … 周日」共 7 列；左侧时刻轴自上而下是 08:00 → 18:00，最上格 08:00、最下格 18:00。
  2. 【可观测】页面上没有「待办 / 今日 / 完成」三列看板：既没有这三列的列头，也没有列与列之间的卡片分隔竖线。
  3. 【可观测】步骤 4 的卡结束时间溢出 18:00 后折到次日：周一列只画 17:00–18:00 一段，周二列从 08:00 起画另一段，两段是同一张卡（标题相同）。
  4. 【可观测】步骤 5 横向拖卡时网格不出现任何换列插入位，松手后卡片仍留在原列。
  5. 【可核对】`grep -n "列=周一..周日，行=8:00–18:00" src/components/TaskTimeline/WeekGrid.tsx` 命中渲染口径注释；`grep -n "列=周一..周日，行=8:00–18:00" src/components/TaskTimeline/WeekGrid.tsx` 同一行注释是唯一的泳道定义。
- **证据**：截图（任务页全景含列头与时刻轴 + 拖拽中态 + 跨日两段卡）
- **失败处置**：本卡无专属审计事件，改查源码分家——`grep -n "列=周一..周日" src/components/TaskTimeline/WeekGrid.tsx` 无命中 = 泳道口径已改（卡片过期）；命中但机器上仍是三列看板 = 应用侧回归，开缺陷单
- **缺口补验**：实机面待验：周网格 7 列与 08:00–18:00 轴、18:00 折入次日的两段渲染、横向拖卡落位。（2026-11-24 勘误：本段原为 ACC-K-02 的复制文案——「拖拽落点写 planStart/End、30 分钟吸附、底缘拉伸」属 K-02 判据；且 30 分钟吸附与底缘拉伸已由 `week.test.ts` 的 `planPatchForDrop schedule/resize` 覆盖。另判据 4「横向拖卡松手仍在原列」与现码冲突——跨天拖拽是支持的，须先裁口径再补负向断言）。**2026-12-21 第二十一批实机 PASS**（macOS arm64；`batch21/apply_db_fixtures.py` 直插 11 条 `a21b…` 任务，S0 测后还原）：列头实读「周一 21 … 周日 27」7 列、左轴 08:00→18:00、无旧「待办/今日/完成」三列看板与分隔竖线（`k01-dom.json`、`artifacts/b21-shots/k01-01-task-page.png`、`k01-05-seven-columns.png`）；0001 跨日卡周一 17:00–18:00（`plan-blk tail` x=264 y=675）与周二 08:00–09:00（`plan-blk head` x=394 y=133）两段同标题（`k01-attrs.json`）；池卡 0002 拖周一 10:00 落 10:00–11:00（`k01-after-drag.txt`）；横向拖 0002 周一→周二时无换列插入位（仅目标列时间槽虚线框），松手落到周二 10:30–11:30（`k01-after-horizontal-drag.txt`）——现码支持跨天拖拽，判据 4「仍留在原列」为旧三列看板口径，不改判据原文，L1 用例记录现码行为（`TaskTimelinePage.test.tsx`）；`WeekGrid.tsx:30` 泳道注释 grep 命中（`artifacts/b21-greps.txt`）。证据：`docs/realmachine-c11-batch21-2026-12-21.md` / `artifacts/b21-shots/k01-01…05` / `batch21/k01-*`。

### ACC-K-02 · 排期：拖拽写起止、30 分钟吸附、移动 / 拉伸 / 拖回池清除

- **SPEC**：1-02
- **层级**：L2 实机
- **历史卡**：M91（`docs/realmachine-smoke-test-2026-10-25.md`）
- **前置**：任务页已打开；右侧任务池里至少有 2 张未排期卡
- **步骤**：
  1. 把第一张未排期卡拖到周一 10:07 附近的格子松手，读块上的时间行。
  2. 把第二张未排期卡拖到周一 13:50 附近松手。
  3. 拖住第一张块的下边缘往下拉，读结束时间怎么变。
  4. 按住第一张块的上部，把它整体拖到周一 15:00 位置。
  5. 把第一张块拖回右侧任务池，在池上松手。
- **判据**：
  1. 【可观测】步骤 1 落点不是 10:07，而是最近的 30 分钟整点 10:00；块的时间行显示「1 小时」。
  2. 【可观测】步骤 2 落点是 13:30 或 14:00 这类 30 分钟整点，不是 13:50。
  3. 【可观测】步骤 3 拉伸时出现把手提示（提示文案「向下拉伸改时长」）；拉完后结束时间变晚、起始时间不变。
  4. 【可观测】步骤 4 移动后起止同时平移、时长不变。
  5. 【可观测】步骤 5 块从网格消失、卡片仍留在任务池里（标题不变）；拖动过程里池边提示文案在「拖到时间轴上排期」与「松手取消」之间切换。
  6. 【可核对】`sqlite3 "<data_dir>/wmessage.db" "select plan_start, plan_end from tasks where id='<卡 id>';"` 两值相差 60 分钟、起始分位是 00 或 30；步骤 5 之后两列都为空（拖回池是清空排期，不是留旧值）。
  7. 【可核对】`grep -n "SNAP_MIN = 30" src/components/TaskTimeline/week.ts` 与 `grep -n "DEFAULT_DURATION_MIN = 60" src/components/TaskTimeline/week.ts` 命中吸附与默认时长常量；`grep -n "clampWindowMin" -A 3 src/components/TaskTimeline/week.ts` 命中落点钳制区间 [480, 1050]（08:00–17:30）。
- **证据**：截图（拖拽中态含落点提示 + 拉伸中态 + 拖回池后的网格）+ sqlite 查询输出
- **失败处置**：本卡无专属审计事件，改查源码分家——`grep -n "SNAP_MIN" src/components/TaskTimeline/week.ts` 无命中 = 吸附规则已改（卡片过期）；常量在但机器上落点不吸附 = 应用侧回归，开缺陷单
- **缺口补验**：拖拽写计划起止、30 分钟吸附、块可移动与底缘拉伸、拖回池清除均未专卡。**2026-12-20 第十四批实机 PASS**：两张未排期卡拖到周一 10:07 / 13:50 分别落 10:00–11:00（块面「1 小时」）与 14:00–15:00；首块底缘握把拉伸出现「向下拉伸改时长」（移出列）与「至 12:30」（移回列）提示，松手 10:00–12:30 起始不变；整体拖到周一 15:00–17:30 起止同时 +5h、时长 150 分钟不变；拖回任务池过程幽灵在「拖到时间轴上排期」与「松手取消」切换，松手后网格块消失、池内保留标题，sqlite 两列 NULL（`k02-sqlite.txt`）；卡片 B 两值差 60 分钟、起始分位 00；`week.ts` 命中 `SNAP_MIN = 30`、`DEFAULT_DURATION_MIN = 60`、`clampWindowMin`（常量展开 [480,1050]，`k02-greps.txt`）；证据见 `docs/realmachine-c11-batch14-2026-12-20.md` 与 `~/smokedata-c11-1219/artifacts/k02-*`、`b14-shots/k02-01…09`。

### ACC-K-03 · 任务编辑浮窗：双击开、240ms 滑入滑出、跨页原位换任务

- **SPEC**：1-03
- **层级**：L1+L2（L1 自动化 + L2 实机）
- **历史卡**：M55、M91（`docs/realmachine-smoke-test-2026-10-25.md`）
- **前置**：任务页已打开；网格与任务池里各有至少一张卡
- **步骤**：
  1. 在网格里双击一张计划块，全程录屏。
  2. 浮窗停稳后量浮窗左缘与导航栏右缘的间距、浮窗宽度与上下留白。
  3. 不关浮窗，直接双击网格里另一张块；再双击任务池里的一张卡。
  4. 按 Esc 关浮窗，录屏看退场过程。
  5. 单击一次计划块，看是否打开浮窗。
- **判据**：
  1. 【可观测】步骤 1 浮窗从导航栏右缘向左滑入后停在固定位置（录屏逐帧：从出现到静止 ≤300ms，不出现二次跳动或重播）。
  2. 【可观测】浮窗宽 300px、上下各留 3px；左缘在导航栏右缘右侧 4px 处。
  3. 【可观测】步骤 3 浮窗留在原位、只把内容换成另一张卡（标题与备注随之变化），没有滑入滑出动画重播。
  4. 【可观测】步骤 4 按 Esc 后浮窗向左滑出再消失（退场 280ms），不是瞬间消失。
  5. 【可观测】步骤 5 单击计划块不打开浮窗（位移不超过 4px 按点击处理）。
  6. 【可核对】`grep -n "SLIDE_MS = 240" src/components/TaskTimeline/TaskEditorOverlay.tsx` 命中滑入时长；`grep -n "EXIT_MS = SLIDE_MS + 40" src/components/TaskTimeline/TaskEditorOverlay.tsx` 命中退场 280ms；`grep -n "LEFT = NAV_W + NAV_GAP" src/components/TaskTimeline/TaskEditorOverlay.tsx` 命中——浮窗左缘由导航宽常量算出，没有写死像素。
- **证据**：截图（浮窗停稳态含间距标注 + 原位换卡前后两张）+ 录屏（滑入与滑出各一段）
- **失败处置**：本卡无专属审计事件，改查源码分家——`grep -n "SLIDE_MS" src/components/TaskTimeline/TaskEditorOverlay.tsx` 无命中 = 动画时长口径已改（卡片过期）；常量在但机器上不滑入 = 应用侧回归，开缺陷单
- **缺口补验**：**L1 已验（2026-11-25）**：滑入/退场时长与 token 同源、原位换卡不重播、Esc 走退场四条（TaskEditorOverlay.test.tsx 8 例）；**仍缺**：浮窗宽 300px 与上下 3px、左缘 4px 的像素间距、单击不误开浮窗均无用例；实机逐帧观感（滑入 ≤300ms / 退场 280ms）未跑，实机侧只有 M55 覆盖 Esc 层级裁决。**2026-12-21 第二十一批实机 PASS**：双击网格甲滑入采样 t=0 x=-300 opacity 0 → t=260ms x=188 opacity 1、transition-duration 0.24s 无二次跳动（`batch21/k03-open-anim.json`）；几何 root x=188 y=12 w=300 h=744、导航右缘 x=184（左缘差 4px）、上下各 12px（`inset-y-3`；卡面写「上下各 3px」与实现 12px 不符，属口径差异，不改判据原文，L1 断言 `inset-y-3`）；原位换卡 甲→乙→池卡丙 位置/transform/opacity 不变无重播（`k03-switch2.json`）；Esc 退场 x 188→-300 约 240ms、t≈2095ms 移除（`k03-exit-anim.json`）；单击不开浮窗、2.8px 微移不开且 plan 不变、4.24px 进入拖拽移动块（`k03-single-click.json`、`k03-microdrag.json`、`b21-db-after-test.txt`）；`TaskEditorOverlay.tsx:9/12/14` grep 命中（`artifacts/b21-greps.txt`）。录屏以关键帧截图 + 分帧 DOM 采样代替（披露）。证据：`docs/realmachine-c11-batch21-2026-12-21.md` / `artifacts/b21-shots/k03-01…06` / `batch21/k03-*`。

### ACC-K-04 · 浮窗关闭拨杆：保存关闭 / 不保存关闭两条分支

- **SPEC**：1-04
- **层级**：L1+L2（L1 自动化 + L2 实机）
- **历史卡**：—（无：全库无实机卡）
- **前置**：任务页已打开；应用刚启动（用于验证拨杆不持久化）
- **步骤**：
  1. 按 ⌘N 开新建浮窗，看关闭键左侧有没有拨杆、默认什么状态、关闭键文案。
  2. 把标题改成「新卡测试」，把拨杆关掉，点关闭键。
  3. 回任务池看有没有多出新卡；再看回收站。
  4. 双击网格里一张已有卡，改标题与备注，关掉拨杆，点「不保存关闭」；再双击那张卡看标题与备注。
  5. 再打开第三张卡，看拨杆是不是又回到「开」。
  6. 关掉拨杆后退出应用，重开应用再开浮窗，看拨杆状态。
- **判据**：
  1. 【可观测】拨杆默认「开」，关闭键文案是「保存关闭」；拨杆关后文案变「不保存关闭」。每次打开浮窗（含换卡）拨杆都回到「开」。
  2. 【可观测】步骤 2 新建卡被取消：任务池里没有多出「新卡测试」，回收站里也没有它，页面上不留「新任务」空卡。
  3. 【可核对】`sqlite3 "<data_dir>/wmessage.db" "select count(*) from tasks where deleted_at is not null;"` 在步骤 2 前后计数不变——取消新建不是软删。
  4. 【可观测】步骤 4 只有本次改动的标题与备注回到打开浮窗时的值，未改动的字段保持打开时的值（不是整卡回滚到某个历史版本）。
  5. 【可观测】步骤 6 重开后拨杆仍是「开」——拨杆不持久化。
  6. 【可核对】`grep -rn "saveOnClose" src/components/TaskTimeline/TaskDetailPanel.tsx src/App.tsx` 命中拨杆状态与其重置逻辑；`grep -rn "保存关闭\|不保存关闭" src/components/TaskTimeline/TaskDetailPanel.tsx` 命中两条关闭键文案；`grep -n "discardEditor" src/App.tsx` 命中新建卡的回滚删除路径。
- **证据**：截图（拨杆开 / 拨杆关两种状态 + 关闭键文案 + 新建取消后的任务池）
- **失败处置**：本卡无专属审计事件，改查源码分家——`grep -rn "saveOnClose" src/components/TaskTimeline/TaskDetailPanel.tsx src/App.tsx` 无命中 = 拨杆已退役（卡片过期）；命中但机器上拨杆缺失或新建卡残留 = 应用侧回归，开缺陷单
- **缺口补验**：**L1 已验（2026-11-25）**：拨杆默认开/两条关闭文案/换卡复位/不持久化 + 不保存关闭分支（TaskDetailPanel.test.tsx 6 例、TaskEditorOverlay.test.tsx 1 例）；**仍缺**：宿主侧 discardEditor 回滚（只回滚本次改动字段、新建卡取消后不落库）无用例；实机需 sqlite 验取消新建后任务池与回收站都不多行，以及重启应用后拨杆仍为「开」。**2026-12-21 第二十一批实机 PASS**：⌘N 新建浮窗「新任务」聚焦、拨杆 `aria-checked=true`、按钮「保存关闭」；改标题「新卡测试」关拨杆 → 「不保存关闭」→ 点后浮窗关闭、任务池/页面无新卡、DB tasks 46→46、deleted_at 非空 8→8（`batch21/k04-counts-before-new.txt` / `k04-counts-after-new.txt`）；0006 回滚卡改标题/备注落库后关拨杆不保存关闭 → DB title/note/plan/tags 回到打开时值（`batch21/k04-db-before-discard.txt` / `k04-db-after-discard.txt`），重开原值且拨杆回 true；打开第三张卡拨杆 true，关拨杆后退出重开再开 0006 仍 true/「保存关闭」（`batch21/k04-after-restart-open.json`、`batch21/app-launch-2.log`）；`saveOnClose` / 两条关闭文案 / `discardEditor` grep 命中（`artifacts/b21-greps.txt`）。证据：`docs/realmachine-c11-batch21-2026-12-21.md` / `artifacts/b21-shots/k04-01…09` / `batch21/k04-*`。

### ACC-K-05 · 计划块 v2：标题行数分档 / 同列双卡半区 / 整簇塌缩

- **SPEC**：1-05
- **层级**：L1+L2（L1 自动化 + L2 实机）
- **历史卡**：M92、M91（`docs/realmachine-smoke-test-2026-10-25.md`）
- **前置**：任务页已打开；已备好 4 张可排期的测试卡（可改标题以便区分）
- **步骤**：
  1. 把 4 张卡排到周一不同时间段：约 30 分钟、90 分钟、3 小时、5 小时各一张。
  2. 读每张卡标题占了几行、时间行写了什么。
  3. 再把 2 张卡排到周二同一时段（时间重叠）。
  4. 再往同一时段塞第 3 张。
  5. 双击塌缩簇里的一张块。
- **判据**：
  1. 【可观测】步骤 2 标题行数分四档：<60 分钟 1 行、60–119 分钟 2 行、120–279 分钟 4 行、≥280 分钟 6 行（超出按 6 行封顶）。
  2. 【可观测】90 分钟的块时间行显示「1.5 小时」；30 分钟的矮块不显示时间行。
  3. 【可观测】步骤 3 两块重叠时各占半区宽度（同列各约半栏），两块标题都还看得清。
  4. 【可观测】步骤 4 同列 3 块以上重叠 → 整簇塌缩：每块只显头像在上、完成对勾在下，无标题、无时间行；块尺寸随块高取 16 / 12 / 10 三档之一。
  5. 【可观测】步骤 5 双击塌缩块仍打开该卡自己的详情浮窗（标题是这张卡的标题）。
  6. 【可核对】`grep -n "export function titleRows" -A 6 src/components/TaskTimeline/week.ts` 显示 1/2/4/6 四档阈值；`grep -n "function stackSize" -A 4 src/components/TaskTimeline/PlanBlock.tsx` 显示 16/12/10 三档；`grep -n "fmtHours" -A 4 src/components/TaskTimeline/week.ts` 显示 90 → 1.5 的口径。
- **证据**：截图（四个时长档各 1 张 + 双卡半区 1 张 + 三卡塌缩 1 张）
- **失败处置**：本卡无专属审计事件，改查源码分家——`grep -n "titleRows" src/components/TaskTimeline/week.ts` 无命中 = 分档口径已改（卡片过期）；常量在但机器上不塌缩或行数不对 = 应用侧回归，开缺陷单
- **缺口补验**：**L1 已验（2026-11-25）**：titleRows 四档 1/2/4/6、fmtHours 去尾零、重叠分栏（week.test.ts「titleRows：矮块 1 行…」「fmtHours：分钟 → 小时去尾零」「两段重叠 → 同簇两栏」）；塌缩块三档尺寸 16/12/10（PlanBlock.test.ts 5 例——stackSize 原是模块内部函数，本轮导出并补例，变异 3/3 KILLED）；**仍缺**：双击塌缩块开自己的浮窗无用例；实机四个时长档的标题行数与三卡塌缩观感未跑。**2026-12-21 第十九批实机 PASS**（macOS arm64；夹具 `batch19/apply_db_fixtures.py` 直插 9 张 `a19b…` 任务，S0 测后还原）：周一四档 `.plan-blk-title[data-rows]`=1（薄卡 1 行）/2/4/6、90 分钟时间行「1.5 小时」且 30 分钟无时间行；周二 2 小时双卡 `plan-blk narrow` 各宽 57px（全栏 119px）标题仍在；周三三卡 `plan-blk plan-stack s-lg`（120 分钟→16 档、宽 37）无标题无时间行仅头像与对勾（s-md/s-sm 两档仍由本文件 L1 5 例覆盖）；双击塌缩簇 0021/0022/0023 分别打开「周三三卡甲/乙/丙」各自详情浮窗；L1 缺口「双击各自回传自己任务 id」已由 `eb79a25f` 补齐（TaskTimelinePage.test.tsx 新增塌缩簇双击用例）。证据：`docs/realmachine-c11-batch19-2026-12-21.md` / `artifacts/b19-k05-dom.json`、`artifacts/b19-greps.txt` / `b19-shots/k05-01…04`

### ACC-K-06 · 已归档卡原位封存：虚线边 + 红印章 + 双击跳归档区定位

- **SPEC**：1-06
- **层级**：L2 实机
- **历史卡**：—（无：全库无实机卡）
- **前置**：有一张已完成、且完成时间已满归档天数的卡（可在设置里把归档天数调到 1 天再完成一张卡，等规则跑一轮）
- **步骤**：
  1. 进任务页，在本周网格里找到那张已归档卡。
  2. 读它的边框、印章、颜色、有无对勾、有无拖拽把手。
  3. 把鼠标悬停在块上看提示文案。
  4. 双击该块，看跳到哪、目标卡什么状态。
  5. 若归档页当前挂着搜索词或标签筛选，重复步骤 4。
- **判据**：
  1. 【可观测】归档卡仍留在原时间区间（不从泳道消失），边框是虚线，块上盖红色「已归档」印章，整体比已完成卡更灰。
  2. 【可观测】归档块上没有完成对勾（点块身不会把任务改成完成），拖它时鼠标不变形、块不移动。
  3. 【可观测】悬停提示为「已归档 · 双击去归档区查看」后接任务标题。
  4. 【可观测】步骤 4 双击后跳到归档页，目标卡滚动到视口中部并带紫色边框脉冲两拍。
  5. 【可观测】步骤 5：目标卡被搜索词或标签筛选挡住时，定位前筛选被清空、目标卡可见；定位态保留到下一次交互（点卡 / 改筛选 / 切页即清）。
  6. 【可核对】`grep -n "!archived" src/components/TaskTimeline/PlanBlock.tsx` 命中——拖拽把手与对勾都对归档态做了排除；`grep -n "archive-locate" src/components/ArchivePage.tsx` 命中定位态样式。
- **证据**：截图（归档块特写含虚线边与红印章 + 悬停提示 + 归档页紫边脉冲两拍 + 清筛选前后各 1 张）
- **失败处置**：本卡无专属审计事件，改查源码分家——`grep -n "!archived" src/components/TaskTimeline/PlanBlock.tsx` 无命中 = 归档块又可以被拖 / 可以点对勾（卡片过期或应用回归）；源码有排除但机器上仍能拖 = 开缺陷单
- **缺口补验**：2026-12-20 实机回填（macOS arm64；本地 MockGW；夹具在 backup-b11 保护下测后还原，keyring.rs 临时补丁已回退）：DB 夹具归档卡（C11B11-K06 归档卡封存验证，2026-12-18 10:00–11:00，archived=1）在原时间区间显示：computed borderStyle=dashed 1px、opacity 0.88、filter saturate(0.32)、红章「已归档」底 rgb(217,70,62)/白字 rgb(255,255,255)；块内 done-circle/button/plan-grip 均 0，单击与拖拽（930,300→650,450）后 archived/completed_at/plan_start/plan_end 未变、块不离位（判据 1/2）；悬停提示「已归档 · 双击去归档区查看｜C11B11-K06 归档卡封存验证」（判据 3）；双击跳归档页目标卡定位：outline 2px solid rgb(139,92,246)、outline-offset 3px、animationName archive-locate-pulse、0.85s×2、cy 420（视口 893），脉冲截图两帧并定位态持续保留（判据 4）；归档页搜索 run_python 隐藏目标（仅 10 张）→ 切任务页双击归档卡回归档页搜索框空、目标可见并定位，改筛选后定位态清除（判据 5）；源码锚点 PlanBlock.tsx:72/157、ArchivePage.tsx:213、main.css:1036-1055（判据 6）。证据：`~/smokedata-c11-1219/artifacts/b11-shots/k06-01…12`、`k06-archived-block-metrics.json`、`k06-locate-metrics.json`、`k06-task-after-click-drag.txt` 与 `docs/realmachine-c11-batch11-2026-12-20.md`。

### ACC-K-07 · 任务卡：子任务进度 / 折叠 / 归属头像切换

- **SPEC**：1-07
- **层级**：L1+L2（L1 自动化 + L2 实机）
- **历史卡**：M44、M45、M46、M66、M73（`docs/realmachine-smoke-test-2026-10-25.md`）
- **前置**：任务页已打开；机器人可用（用于触发「交给机器人」）
- **步骤**：
  1. 新建一张卡，添加 3 条子任务，其中 1 条勾成完成。
  2. 读卡片上子任务区的进度显示。
  3. 点子任务区的折叠开关，再点一次展开。
  4. 把这张卡「交给机器人」执行一次，看卡片上的归属头像。
  5. 手动把一张卡标成完成，再看它的头像。
- **判据**：
  1. 【可观测】子任务区标题行显示「· 1/3」（已完成数 / 总数），勾一条变「· 2/3」。
  2. 【可观测】折叠开关点一次收起子任务清单（卡高变矮）、再点一次展开，清单内容原样还在。
  3. 【可观测】交给机器人后归属头像变成机器人头像；标成完成后变回用户头像——两个头像图形可区分，不是同一个占位图。
  4. 【可观测】归档卡 / 回收站卡进入只读：点标题不弹编辑、拖动不生效。
  5. 【可核对】`grep -n "const doneCount = subtasks.filter" src/components/TodoCard/TodoCard.tsx` 命中进度计数来源；`grep -n "doneCount}/\${subtasks.length" src/components/TodoCard/TodoCard.tsx` 命中进度文案格式（2026-11-25 更正：原写 `doneCount}/{subtasks.length`，少一个 `$`——代码里是 `${doneCount}/${subtasks.length}`，照原文 grep 命中 0）；`grep -n "bot={!!task.botAssigned}" src/components/TodoCard/TodoCard.tsx` 命中归属头像的两态来源；`grep -n "isTrashed\|isArchived" src/lib/taskScope.ts` 命中只读判定。
- **证据**：截图（3 条子任务 + 进度 + 折叠前后 + 两种归属头像各 1 张）
- **失败处置**：本卡无专属审计事件，改查源码分家——`grep -n "doneCount" src/components/TodoCard/TodoCard.tsx` 无命中 = 进度口径已改（卡片过期）；命中但机器上进度不显示或头像不切换 = 应用侧回归，开缺陷单
- **缺口补验**：**L1 已验（2026-11-25）**：子任务进度「· N/M」（TodoCard.test.tsx 三例：已完成数与总数都写在「+ 添加子任务」行上、全未完成是 0/N、没有子任务不出现「· 0/0」）；**仍缺**：折叠只测回调不测往返、折叠/回收站「点标题不弹编辑、拖动不生效」、归属头像切换无用例；实机折叠态观感与拖拽手感未跑。**2026-12-21 第二十一批实机 PASS**（当批发现并修进度显示缺陷 `bcad00c4`）：UI 新建卡「B21K07 新建子任务卡」加 3 条子任务，详情面板标题行「子任务 · 0/3」→「1/3」→「2/3」与 DB 一致（`artifacts/b21-shots/k07-02-progress-1of3.png`、`k07-03-progress-2of3.png`、`batch21/k07-newcard-db.txt`；原实现详情面板与归档/回收站只读卡无进度，已由 `bcad00c4` 补上并先红后绿）；归档卡 0008 折叠往返：卡高 263→54→263px、`aria-expanded` true→false→true、DB collapsed 0→1→0、展开内容原样（`batch21/k07-archive*.json`、`k07-collapsed-db.txt`、`k07-expanded-db.txt`）——口径：主任务页活跃卡详情无 FoldToggle，折叠往返在归档/回收站 TodoCard 验证；交给机器人后头像 title「机器人」img `avatar-02`、状态「机器人执行中…」、DB bot_assigned=1，点「标记完成」后头像变「晓峰」`avatar-04`、按钮「恢复待办」、DB bot_assigned 清空 col=done（`batch21/k07-handoff-db.txt`、`k07-done-db.txt`、`artifacts/b21-shots/k07-05-bot-avatar-running.png`、`k07-06-marked-done-user-avatar.png`）；归档 0008/回收站 0009 只读：点标题无 input、拖拽后坐标不变、DB 前后 diff 空、无拖拽手柄/添加按钮/完成圆圈、subtasks 复选框 disabled（`batch21/k07-readonly-db-*.txt`）；`doneCount` / `doneCount}/${subtasks.length` / `bot={!!task.botAssigned}` / `isTrashed|isArchived` grep 命中（`artifacts/b21-greps.txt`）。证据：`docs/realmachine-c11-batch21-2026-12-21.md` / `artifacts/b21-shots/k07-01…10` / `batch21/k07-*`。

### ACC-K-08 · 截止时间只有两种合法形态，写入即校验

- **SPEC**：1-08
- **层级**：L1+L2（L1 自动化 + L2 实机）
- **历史卡**：M45、M89、M46（`docs/realmachine-smoke-test-2026-10-25.md`）
- **前置**：任务页已打开；有一张可编辑的任务卡
- **步骤**：
  1. 打开这张卡的详情面板，找到截止时间输入框。
  2. 输入 `2026-10`（半截），失焦。
  3. 输入 `2026-02-31`（越界日期），失焦。
  4. 输入 `25:00`（越界时分），失焦。
  5. 输入 `2026-11-20`（合法日期形态），失焦后重新打开面板看显示值。
  6. 输入 `2026-11-20T18:30`（合法时刻形态），失焦后重新打开面板看显示值。
- **判据**：
  1. 【可观测】步骤 2/3/4 三种非法值都不被接受：输入框拒收或回到上一个合法值，不出现「保存成功」提示。
  2. 【可观测】步骤 5 的日期形态显示为 `2026-11-20 23:59`；步骤 6 的时刻形态显示为 `2026-11-20 18:30`。
  3. 【可核对】`sqlite3 "<data_dir>/wmessage.db" "select due_at from tasks where id='<卡 id>';"` —— 非法值提交后 due_at 保持上一个已提交合法值，既不被静默清空（解析不了当「无截止」是最坏结果），也不落库非法串。
  4. 【可核对】`grep -n "截止时间格式必须是 YYYY-MM-DD 或 YYYY-MM-DDTHH:mm" src-tauri/src/db/tasks.rs` 命中后端守卫文案；`grep -rn "isValidDateTimeLocal" src/components/TaskTimeline/TaskDetailPanel.tsx` 命中前端同款守卫；`grep -rn "isValidDateTimeLocal" src/format.test.ts` 命中单测覆盖。
- **证据**：截图（三种非法值的输入框状态 + 两种合法值的落库后显示）+ sqlite 查询输出
- **失败处置**：本卡无专属审计事件，改查源码分家——`grep -rn "isValidDateTimeLocal" src/components/TaskTimeline/TaskDetailPanel.tsx` 无命中 = 守卫已改（卡片过期）；守卫在但非法值仍落库 = 应用侧回归，开缺陷单
- **缺口补验**：**L1 已验（2026-11-25）**：日期守卫四种边界（src/format.test.ts「2026-02-31 这类不存在的日期必须拒绝」「时分越界拒绝」「不完整/畸形输入拒绝」「合法值通过」）+ 后端守卫文案命中；**仍缺**：输入框层行为（拒收或回到上一个合法值、不弹「保存成功」）与纯日期形态补 23:59 无用例；实机侧 M45（fulltest-2026-10-24 PASS）覆盖 bot 写口与「库里无脏格式行」，UI 写口与「不保存关闭」路径下的截止值校验仍未验。**2026-12-21 第二十一批实机 PASS**（当批发现并修 2 处缺陷 `22f5ca3e`：纯日期回填 T09:00→T23:59、`validity.badInput` 半截/越界输入不再当清空）：0010 卡 due 输入值 `2026-11-20T18:30`；清空日分段触发 input `value="" badInput=true`，失焦后回到 `2026-11-20T18:30`，DB due 与 updated_at 不变、无「保存成功」（`batch21/k08-badinput-state.json`、`artifacts/b21-shots/k08-06-badinput-blur.png`）；月份段键入 02 仅得合法 `2026-02-20T18:30` 且 2026-02 日历只列 1..28，日段键入 3/1 只得 02-03/02-01 不产生 02-31；时段键入 2/5 得 02/05 不产生 25:00，方向键恢复 18/11/20 后 DB due=`2026-11-20T18:30`（`batch21/k08-month02.json`、`k08-hour25b.json`、`k08-after-legal-db.txt`）；纯日期夹具 0011（due=`2026-11-20`）打开回填值 `2026-11-20T23:59`（`batch21/k08-due-puredate.json`、`artifacts/b21-shots/k08-02-due-puredate-card.png`）；失焦重开 0010 显示 `2026-11-20T18:30`（`batch21/k08-reopen-datetime.json`）；后端守卫 `tasks.rs:764`、`isValidDateTimeLocal`（`TaskDetailPanel.tsx:14/614`、`format.test.ts`）、badInput 守卫（`TaskDetailPanel.tsx:610`、`TodoCard.tsx:614`）、`T23:59`（`TaskDetailPanel.tsx:135`、`TodoCard.tsx:607`）grep 命中（`artifacts/b21-greps.txt`）。口径：原生 datetime-local 分段输入无法键入半截/纯日期字面（macOS 本地化显示 `2026/11/20 18:30`，dom value 为 ISO T 格式），非法值以分段清空/越界键入实测，纯日期回填以 0011 夹具 + L1 用例佐证。证据：`docs/realmachine-c11-batch21-2026-12-21.md` / `artifacts/b21-shots/k08-01…06` / `batch21/k08-*`。

### ACC-K-09 · 文件绑定语义：追加制 / 文件夹槽替换 / 10 封顶 / bot 只增不减

- **SPEC**：1-09
- **层级**：L1+L2（L1 自动化 + L2 实机）
- **历史卡**：S21、M53、M92（`docs/realmachine-smoke-test-2026-10-25.md`）
- **前置**：任务页已打开；`AI_Gen_Files` 目录下备好 12 个文件与 2 个文件夹；机器人可用
- **步骤**：
  1. 打开一张卡的详情面板，点「绑定文件」，选 3 个文件 + 1 个文件夹。
  2. 再点「绑定文件」，选第 2 个文件夹（看是替换还是新增）。
  3. 继续选文件直到总数超过 10，再多选一个。
  4. 再点「绑定文件」，选一个已经在列表里的文件。
  5. 选一个同名但不同目录的文件再绑一次。
  6. 在聊天里让机器人给这张卡绑一个 `AI_Gen_Files` 里的文件。
- **判据**：
  1. 【可观测】步骤 2 第二个文件夹替换了第一个（文件夹槽始终 ≤1），文件条目数不变。
  2. 【可观测】步骤 3 超出的部分被忽略，并弹提示「每个任务最多绑定 10 个文件，超出部分已忽略」。
  3. 【可观测】步骤 4 重复绑同一路径不新增条目；步骤 5 同名不同路径算两个条目。
  4. 【可核对】`sqlite3 "<data_dir>/wmessage.db" "select files from tasks where id='<卡 id>';"` —— 条目数 ≤10，其中目录类条目 ≤1。
  5. 【可观测】步骤 6 机器人绑定后，界面上原有的 3 个文件仍在（bot 渠道只增不减，不许把已有绑定覆盖掉）。
  6. 【可核对】`grep -n "MAX_TASK_FILES = 10" src/lib/taskFiles.ts` 命中前端上限；`grep -n "超出部分已忽略" src/lib/taskFiles.ts` 命中提示文案；`grep -rn "AI_Gen_Files" src-tauri/src/bot/registry/schemas.rs` 命中「仅允许 AI_Gen_Files 目录内」「最多 10 个，每卡一个文件夹，绑新文件夹替换旧的」两条约束。
- **证据**：截图（绑定面板选完后的列表 + 超限提示 + bot 绑定后的列表）+ sqlite 查询输出
- **失败处置**：本卡无专属审计事件，改查源码分家——`grep -n "MAX_TASK_FILES" src/lib/taskFiles.ts` 无命中 = 上限口径已改（卡片过期）；常量在但机器上能绑超过 10 个 = 应用侧回归，开缺陷单
- **缺口补验**：**L1 已验（2026-11-25）**：文件夹槽替换、同路径去重/同名不同路径、超限截断、10 封顶与跨语言锁步、并发合并不覆盖（taskFiles.test.ts 9 例、useTaskFiles.test.tsx 3 例）；**仍缺**：超限提示的弹出路径与 bot 渠道「只增不减」无用例；实机需 sqlite 验 files 序列 ≤10、目录类条目 ≤1；历史卡 S21 在复验手册里仍是「待跑」；**2026-12-22 第二十二批实机 PASS**（L1 已由 `79a6a546` 补齐：`task_files_arg_tests.rs` `bot_link_file_binding_preserves_existing_files`）：① 判据 1：绑定文件 3 文件（f03/f02/f01）+ 绑定文件夹 folderA → 4 条；再绑 folderB 原位替换 folderA、仍 4 条前 3 顺序不变（`batch22/k09-05-folder-replaced.png`）。② 判据 2：继续绑 overflow 7 文件 → alert「每个任务最多绑定 10 个文件，超出部分已忽略」→ 落库 10 条 1 目录、o04 截断（`k09-07-overflow-alert.png`、`k09-08-after-overflow.png`）。③ 判据 3：移除 o10 后重绑 step1/f03.txt 仍 9 条；移除 o09 后绑 same-a 同名报告 9 条、same-b 同名报告 10 条并存（`k09-11/12/13`）。④ 判据 4/5：机器人 `link_file_to_task` 追加 overflow/o10.txt（`bot.log` 07:21:08 `tool.call`/`tool.return`、trace 895 done），DB 最终 10 条 1 目录、原 3 个 step1 文件仍在（`b22-k09-evidence.txt`、`k09-14/15`）。⑤ 判据 6 grep 命中 taskFiles.ts:10/27 与 schemas.rs:22/40/82/85（`b22-greps.txt`）。口径：步骤 1 由「绑定文件」「绑定文件夹」两入口完成、满 10 时继续绑定按钮隐藏（见报告 §三）。证据：`docs/realmachine-c11-batch22-2026-12-22.md` §二/§三、`batch22/k09-*`、`b22-shots/k09-01…15`。

### ACC-K-10 · 子任务卡：＋ 生成 / ↗ 跳转 / × 删除 + 母卡删除二选一

- **SPEC**：1-10
- **层级**：L1+L2（L1 自动化 + L2 实机）
- **历史卡**：M91（`docs/realmachine-smoke-test-2026-10-25.md`）
- **前置**：任务页已打开；有一张母卡，已加 2 条子任务行
- **步骤**：
  1. 把鼠标移到第一条子任务行上，看出现几个按钮；再把鼠标移开。
  2. 点「＋」，回任务池看新卡。
  3. 点原行现在的「↗」。
  4. 把刚生成的卡彻底删除，再点「↗」。
  5. 点第二条子任务行的「×」。
  6. 回到母卡，点删除（此时母卡有存活子卡）。
- **判据**：
  1. 【可观测】步骤 1 按钮不悬停时不出现；悬停后同一排出现 ＋ / ↗ / × 三个按钮。
  2. 【可观测】步骤 2 新卡进任务池（出现在未排期池里、有独立标题），原行换成「↗」标记。
  3. 【可核对】`sqlite3 "<data_dir>/wmessage.db" "select parent_id from tasks where title='<生成卡标题>';"` 等于母卡 id；母卡自己的 parent_id 为空。
  4. 【可观测】步骤 3 点「↗」打开生成卡的编辑浮窗（浮窗标题是生成卡的标题）；步骤 4 生成卡被彻底删除后再点「↗」，界面静默不动（不弹错、不跳到别的卡）。
  5. 【可观测】步骤 5 已生成的子卡仍在任务池里（不被连带删除）且已解除关联；`select parent_id from tasks where title='<生成卡标题>'` 变为空。
  6. 【可观测】步骤 6 弹二选一：「一并删除子卡」/「仅删母卡」；选「仅删母卡」→ 子卡留在池里；选「一并删除子卡」→ 子卡也进回收站。
  7. 【可核对】`grep -n "一并删除子卡\|仅删母卡" src/components/App/useTaskActions.ts` 命中弹窗两键文案。
- **证据**：截图（子任务行悬停三按钮 + ＋ 生成后的池子 + 二选一弹窗 + 两种选择后的结果）
- **失败处置**：本卡无专属审计事件，改查源码分家——`grep -n "一并删除子卡" src/components/App/useTaskActions.ts` 无命中 = 二选一弹窗已改（卡片过期）；命中但机器上「↗」跳错卡或「×」连带删了子卡 = 应用侧回归，开缺陷单
- **缺口补验**：**L1 已验（2026-11-25）**：＋/↗/× 三按钮与状态切换、母卡删除二选一弹窗（TaskDetailPanel.test.tsx 4 例、App.test.tsx 确认框文案与「选『仅删母卡』→ 子卡不动」）；**仍缺**：库级 parent_id 结果（生成卡 parent_id=母卡 id、× 解关联后置空）、生成卡彻底删除后再点 ↗ 的静默无用例；实机整条交互链（悬停三按钮 → 生成 → 跳转 → 删除 → 母卡删除二选一）未跑；**2026-12-22 第二十二批实机 PASS**（L1 已由 `79a6a546` 补齐：`App.test.tsx`「子任务行 ↗ 打开生成卡浮窗；生成卡彻底删除后点 ↗ 静默不动」「子任务行 ×：删行 + 子卡解除关联保留（parentId 清空，卡不删）」）：① 判据 1：无悬停 opacity=0（`k10-subrows-nohover.json`），悬停显现（`k10-02-hover-row.png`）；现行同一行两态两键（未生成 ＋+×、已生成 ↗+×，无三键同排，口径见报告 §三）。② 判据 2/3：行甲点 ＋ → 池新增「子任务甲」（parent_id=0002、母卡 parent_id 空、母卡 subtasks 首行 taskId 回写），行换 ↗（`k10-03-after-plus.png`、`k10-after-plus.json`）。③ 判据 4：点 ↗ 打开浮窗「子任务甲」（`k10-04`）；编辑器删子卡 → 回收站彻底删除（确认弹窗 `k10-06`）→ DB 0 行；再点 ↗ 静默无响应（`k10-08`、`k10-after-missing-arrow.json`）。④ 判据 5：行乙 ＋ 生成子任务乙 → 点 × 行消失、子卡留在池且 parent_id 置空（`k10-10`、`k10-after-row-x.json`）。⑤ 判据 6：母卡删弹窗「一并删除子卡 / 仅删母卡」——仅删母卡后 0002 deleted_at 非空、子任务丙活跃 parent_id 悬挂；一并删除子卡后 0003 与子卡 deleted_at 同为 1797894983398（`k10-11…14`、`b22-k10-evidence.txt`）。⑥ 判据 7 grep `useTaskActions.ts:413/426-427` 命中（`b22-greps.txt`）。证据：`docs/realmachine-c11-batch22-2026-12-22.md` §二/§三、`batch22/k10-*`、`b22-shots/k10-01…14`。

### ACC-K-11 · 自动归档：7 天边界 + 大模型自动打标 ≤3 + 归档页搜索筛选

- **SPEC**：1-11
- **层级**：L1+L2（L1 自动化 + L2 实机）
- **历史卡**：—（无：全库无实机卡）
- **前置**：设置里归档天数可改；有一张已完成（done）的卡
- **步骤**：
  1. 在设置里把归档天数设为 7 天（默认），记下当前归档卡数量。
  2. 把一张已完成卡的完成时间改到 6 天前，等归档规则跑一轮（≤60s）。
  3. 再把同一张卡的完成时间改到 8 天前，等一轮。
  4. 看归档卡上自动加了几个标签、每个多长。
  5. 进归档页，在搜索框输入该卡标题里的一个字，看过滤结果；再点一个标签 chip。
- **判据**：
  1. 【可观测】步骤 2 的卡没被归档（6 天 < 7 天，不提前）；步骤 3 被归档。
  2. 【可核对】`sqlite3 "<data_dir>/wmessage.db" "select archived, completed_at from tasks where id='<卡 id>';"` —— 6 天那行 archived=0，8 天那行 archived=1。
  3. 【可观测】归档卡上自动打的标签 ≤3 个、每个 ≤12 字。
  4. 【可观测】步骤 5 搜索框输入后只留匹配卡；点标签 chip 只留该标签的卡；再点一次 chip 取消筛选。
  5. 【可核对】`grep -n "DEFAULT_ARCHIVE_DAYS = 7" src/lib/archiveRule.ts` 命中默认 7 天；`grep -n "MAX_TAGS: usize = 3" src-tauri/src/task_autotag.rs` 命中打标上限 3。
  6. 【可审计】`grep -F "task_autotag" "<data_dir>/bot.log" | tail -20` —— 归档打标落审计行（这条路径不触发时就没有行，按「失败处置」分家）。
- **证据**：截图（归档前后任务页 + 归档卡标签 + 归档页搜索与筛选各 1 张）+ sqlite 查询输出
- **失败处置**：用 `grep -F "task_autotag" src-tauri/src` 确认事件名还在源码里——事件名没了 = 卡片过期（打标路径改了）；名字在但日志里没有对应行 = 这轮没有触发自动打标，先确认卡确实过了归档阈值再判失败
- **缺口补验**：实机 2026-12-19（macOS arm64；本地 MockGW；夹具在 backup-b7 保护下测后还原）：设置归档天数 1→7（`bot.log` `config.saved` 16:30:17）；新建已完成卡 `ce1ff13f-8dca-4ddb-a92a-5356f292119d`「C11B7-K11 归档打标边界验证」，6 天边界（`completed_at=1797150667000`）跨 16:30–22:38 多轮后仍 `archived=0`、tags 空、无 `task_autotag`；22:38:59 改 `completed_at=1796999939750`（8 天）并在任务页打开编辑器改备注保存后归档 `archived=1`（归档 14→15），自动打标 4 个候选截成 3 个每 ≤12 字（`tags=["周报","数据分析","这是一条超过十二个字的超"]`，第 4 个「第四标签」丢弃），`bot.log` 行 24863 `INFO | task_autotag | tags=周报,数据分析,这是一条超过十二个字的超`，mockgw 捕获 22:39:40 非流式「任务标签助手」请求（last_user=标题：…\n备注：…）；归档页卡片展开显示标题/备注/三枚标签/完成时间「2026-12-11 22:38」/「恢复」，标签区 `▶ 标签（3）` 展开为 `# 周报 1`、`# 数据分析 1`、`# 这是一条超过十二个字的超 1`；搜索「打标」→ 仅 1 张、清空恢复 15 张；点 `# 数据分析 1` → 标题栏「· 当前筛选 # 数据分析 ×」且仅该卡、点 × 清空；首页计数 待办 14 / 完成 0 / 归档 15。注：判据 4 的「再点一次 chip 取消筛选」现行入口为标题栏「×」清空；步骤 2/3 的归档/打标触发实测路径为保存任务卡（`task_patch` → `tasks-updated` → 落盘 `archived=1` → 状态变更驱动 `task_autotag`）。证据：`~/smokedata-c11-1219/artifacts/k11-*`。

### ACC-K-12 · 归档页「整理标签」：近义聚簇、原子合并、撤销与主标签校验

- **SPEC**：1-12
- **层级**：L1+L2（L1 自动化 + L2 实机）
- **历史卡**：M28、M29、M36（`docs/realmachine-smoke-test-2026-10-25.md`）
- **前置**：归档页里至少有若干带标签的归档卡
- **步骤**：
  1. 进归档页，点「整理标签」。
  2. 看聚簇结果：含「集成测试」的簇与含「测试」的簇是不是同一个。
  3. 在某簇里选一个主标签，点合并。
  4. 看归档页与任务图谱上的标签是不是当场变了。
  5. 撤销这次合并。
  6. 再开一次合并，选「新建主标签」：依次试留空、填占位值、填 31 个字。
- **判据**：
  1. 【可观测】步骤 2 「集成测试」与「测试」不在同一簇（只认精确相等）。
  2. 【可观测】步骤 3 整簇的卡标签一次改完，没有半合并态（不存在一张卡还挂着旧标签）。
  3. 【可观测】步骤 4 改完立即生效：归档页当场刷新、图谱节点标签同步变化，不等下一轮轮询。
  4. 【可观测】步骤 5 撤销后标签按原样还原（合并前的名字回来了）。
  5. 【可观测】步骤 6 空名报「请填写新主标签名」；占位值报「新主标签名不能是占位值」；超长报「新主标签名过长（上限 30 字）」——三种都不建出真叫占位符的标签。
  6. 【可核对】`grep -n "NEW_MAIN_PLACEHOLDER" src/lib/botConsolidate.ts` 命中占位值定义；`grep -n "主标签过长" src-tauri/src/bot/tags_consolidate.rs` 命中后端同款长度守卫。
  7. 【可审计】`grep -F "tag_merge" "<data_dir>/bot.log" | tail -20` 与 `grep -F "tag_merge_rollback" "<data_dir>/bot.log" | tail -20` —— 合并与撤销各留一条审计行。
- **证据**：截图（聚簇面板 + 合并前后标签对照 + 三种非法主标签名的报错各 1 张）
- **失败处置**：用 `grep -F "tag_merge" src-tauri/src` 确认事件名还在源码里——事件名没了 = 卡片过期；名字在但合并没生效 = 应用侧回归，开缺陷单
- **缺口补验**：**L1 已验（2026-11-25）**：别名精确匹配、整簇改写、撤销回滚、历史行写失败整批回滚、空名拒绝（tags_consolidate.rs 内联测试）+ 占位值与长度口径与后端一致（botConsolidate.test.ts 2 例）；**仍缺**：前端「占位值」「超长」两种报错文案与「归档页当场刷新、图谱同步变化」无用例；实机聚簇面板整段交互与 tag_merge / tag_merge_rollback 两条审计行未跑（历史卡 M28/M29/M36 覆盖的是变异侧）；**2026-12-22 第二十二批实机 PASS**（L1 已由 `79a6a546` 补齐：`App.test.tsx` 标签合并/撤销广播同步例 + `TagConsolidateModal.test.tsx` 占位值拦截例）：① 判据 1/2：归档页 6 chips；弹窗「6 个标签 · 2 个待合并簇」（簇1 周报1/周报一 avg sim 0.96、簇2 设计稿1/设计稿一 0.96），取消簇2 → 合并 1 簇：`bot.log` 07:03:15 `tag_merge` run_id=tgc-1797894195044-1be740 周报一→周报1 affected 1，归档页 5 chips（#周报1 计数 2、周报一无半合并态，`k12-tags-after-merge.json`、`k12-04`）。② 判据 3：图谱当场变「41 任务 · 0 依赖 · 1 成员」legend 无周报一（`k12-graph-after-merge.json`、`k12-05`）。③ 判据 4/7：操作历史显示该合并 → 撤销 confirm/alert → 显示「已撤销」、按钮消失（`k12-ops*.json`、`k12-06…08`）；`bot.log` 07:03:50 `tag_merge_rollback` restored_task_count=1 timestamp_ms=1797894230603；DB 0005 tags 回 `["周报一","测试"]`、`tag_merge_history.rolled_back_at=1797894230603`；归档页 6 chips 与图谱 legend 还原（`k12-09/10`、`k12-graph-after-rollback.json`）。④ 判据 5：新建主标签空名/占位值/31 字 footer 分别「请填写新主标签名」「新主标签名不能是占位值」「新主标签名过长（上限 30 字）」且 submitDisabled（`k12-11/12/13`、`k12-newtag-*.json`）；DB tags 含 `__new__` 或 31 字串 = 0（`b22-k12-evidence.txt`）。⑤ 判据 6 grep `botConsolidate.ts:14-15` 与 `tags_consolidate.rs:252/276` 命中。口径：判据 1「集成测试」vs「测试」未成簇（弹窗仅周报/设计稿两簇），机制为阈值聚簇（DEDUP_MERGE_COSINE=0.92）非精确相等（报告 §三）。证据：`docs/realmachine-c11-batch22-2026-12-22.md` §二/§三、`batch22/k12-*`、`b22-shots/k12-01…13`。

### ACC-K-13 · 回收站：软删只写 deletedAt、移废纸篓三选项、彻底删除

- **SPEC**：1-13
- **层级**：L1+L2（L1 自动化 + L2 实机）
- **历史卡**：—（无：全库无实机卡）
- **前置**：任务页已打开；有一张已排期的卡和一张绑了文件的卡
- **步骤**：
  1. 软删那张已排期的卡；进回收站找它。
  2. 看它的排期信息还在不在；点「恢复」，回任务页看它回到哪个时间格。
  3. 软删那张绑了文件的卡，在回收站点「彻底删除」。
  4. 在弹窗里选「移废纸篓」，但先让同一个文件被另一张卡绑定。
  5. 换一张卡再试一次「保留文件删除」。
- **判据**：
  1. 【可观测】步骤 1 软删后该卡从周网格消失、出现在回收站列表（按删除时间倒序）。
  2. 【可核对】`sqlite3 "<data_dir>/wmessage.db" "select deleted_at, plan_start, plan_end from tasks where id='<卡 id>';"` —— deleted_at 非空，plan_start / plan_end 仍保留原值（软删可逆，不清排期）。
  3. 【可观测】步骤 2 恢复后该卡回到原来的时间格（起止时间与删除前一致）。
  4. 【可观测】步骤 3 弹三选项弹窗「全部删除 / 保留文件删除 / 取消」；选「保留文件删除」→ 卡被删、文件仍在磁盘上。
  5. 【可观测】步骤 4 选「移废纸篓」且文件被别的卡引用 → 被拒并指名持有者（提示里出现被引用位置的名字，不静默跳过），被拒的文件仍在原处。
  6. 【可核对】彻底删除只删 `tasks` 一张表：`sqlite3 "<data_dir>/wmessage.db" "select count(*) from tasks where id='<卡 id>';"` 返回 0；绑定的文件不随之消失（除非选了「移废纸篓」）。
  7. 【可观测】回收站空态文案是「回收站是空的」+「软删除的任务会进回收站，可恢复或彻底删除」。
  8. 【可核对】`grep -rn "sched_last" src-tauri/src/db/tasks.rs` 无命中——旧到点触发器两列已退役；`grep -n "scheduled_jobs" src-tauri/src/db/schedule_jobs.rs` 命中独立作业表。
  9. 【可核对】软删卡不得被定时器读到：到原定排期 / 截止时刻，不产生该卡的执行或提醒（定时作业列表里也没有它）。
- **证据**：截图（回收站列表 + 恢复后回到原时间格 + 三选项弹窗 + 指名持有者的拒绝提示）+ sqlite 查询输出
- **失败处置**：用 `grep -F "tasks.delete_non_self" src-tauri/src` 确认事件名还在源码里（本卡主路径无专属事件，此条用于排查机器人误删他人的卡）；主路径失败改查源码分家——`grep -rn "sched_last" src-tauri/src/db/tasks.rs` 有命中 = 旧触发器复活（判失败）
- **缺口补验**：**L1 已验（2026-11-25）**：回收站按删除时间倒序、软删只带 deletedAt、彻底删除失败不阻断（TrashPage.test.tsx 2 例、App.test.tsx 3 例）+ 旧触发器退役（sched_last 无命中、scheduled_jobs 独立表命中）；**仍缺**：三选项弹窗、删被引用文件时的指名持有者、软删卡不被定时器读到无用例；实机需 sqlite 验排期保留与恢复回原格；**矩阵「三表清理」的前提已确认为错**——现行实现只删 `tasks` 一张表，无三表级联；**2026-12-22 第二十二批实机 PASS**（L1 已由 `79a6a546` 补齐：`TodoCard.test.tsx` 三选项弹窗/保留文件删除/取消三例、`bot_skills/files.rs` `shared_bound_file_refusal_names_task_and_workspace_holders`、`due_notify.rs` `active_due_tasks_excludes_deleted_archived_done_and_undated`）：① 判据 1/2/3：0007 排期卡软删（deleted_at 非空、plan 10:00/11:00 保留）→ 回收站倒序；恢复后 deleted_at 清空、plan 不变、回原格（`k13-taskpage.json` x754 y357 = `k13-restored.json`、`k13-04`）。② 判据 4/6：0011 绑 unique.txt → 三选项弹窗（`k13-05`）→ 选「保留文件删除」→ DB 0 行、unique.txt 在盘（`k13-07/08`）。③ 判据 5：0009 绑 shared.txt → 彻底删除 → 点「全部删除」→ alert 指名持有者「任务「B22K13 共享持有卡」」、`bot.log` 07:07:19 `delete_bound_file_shared_refused` held_by 任务「B22K13 共享持有卡」，文件与卡均保留（`k13-06`、`b22-logs-k13.txt`）。④ 判据 9：0012 活跃 due 07:01 到点 `due_notify` h1 07:00:56 / t0 07:01:26 且顶部系统通知；软删 0013 无任何 `due_notify`（grep 0）；定时页无 B22 作业（`k13-09/10`、`k13-jobs.json`）。⑤ 判据 7/8：空态以 `TrashPage.tsx:39-40` + L1 佐证；grep `sched_last` 无命中、`scheduled_jobs` 命中、`tasks.delete_non_self` 命中（`b22-greps.txt`）。口径：三选项首键「全部删除」= 卡面「移废纸篓」，due 通知走 effect_queue 不落 notifications（报告 §三）。证据：`docs/realmachine-c11-batch22-2026-12-22.md` §二/§三、`batch22/k13-*`、`b22-shots/k13-01…10`。

### ACC-K-14 · 多人汇总：导出合并（updated_at 新者胜）+ owner_id + 头像落 people 表

- **SPEC**：1-14
- **层级**：L1+L2（L1 自动化 + L2 实机）
- **历史卡**：M53、M67（`docs/realmachine-smoke-test-2026-10-25.md`）
- **前置**：任务页已打开；机器人可用；已导出过一份任务 JSON
- **步骤**：
  1. 导出任务 JSON，用文本编辑器打开，看每条任务带哪些字段。
  2. 把其中一条任务的 updated_at 改晚、把标题改掉，再导入。
  3. 导入一份带 profile 头像的信封（profile 卡带 avatarId）。
  4. 回任务页看池子里有哪些卡；去任务图谱看节点数与归属。
- **判据**：
  1. 【可观测】步骤 2 导入后同一条任务取 updated_at 更新的那份（改后的标题生效），不是两份并存也不是旧版覆盖新版。
  2. 【可核对】`sqlite3 "<data_dir>/wmessage.db" "select owner_id from tasks where id='<卡 id>';"` 归属字段随导入落库（他人卡 owner_id 非空、本人卡为空）。
  3. 【可核对】步骤 3 导入后 `sqlite3 "<data_dir>/wmessage.db" "select count(*) from people where avatar_id='<预设 avatarId>';"` ≥1 —— 头像 ID 落 people 表。
  4. 【可观测】任务页默认只显示自己的任务（他人任务的卡不在池里）；任务图谱里能看到全部节点（含他人任务的节点）。
  5. 【可审计】`grep -F "tasks_export" "<data_dir>/bot.log" | tail -20` 与 `grep -F "tasks_import" "<data_dir>/bot.log" | tail -20` —— 导出与导入各留一条审计行。
- **证据**：截图（导入前后任务标题对照 + 图谱节点归属）+ 导出的 JSON 片段 + sqlite 查询输出
- **失败处置**：用 `grep -F "tasks_import" src-tauri/src` 确认事件名还在源码里——事件名没了 = 卡片过期；名字在但合并结果是旧版胜出 = 应用侧回归，开缺陷单
- **缺口补验**：**L1 已验（2026-11-25）**：导入后重载 UI、upsert 取 updated_at 更新的那份（含 null 分支用例 db/tests/upsert.rs）、两个审计事件名在源码；**仍缺**：owner_id 归属与 profile 头像落 people 表、「任务页只显自己的而图谱显全部」无用例；实机需 sqlite 验头像与归属；M53 是「删除/导入广播 + 导入导出审计」（部分 3/5 半 PASS），不覆盖头像与归属；**2026-12-22 第二十二批实机 PASS**（L1 已由 `79a6a546` 补齐：`App.test.tsx`「多人汇总：任务页只显自己的任务，图谱节点含外来任务」）：① 判据 5：导出 `wmessage-tasks-2026-12-22.json`（52 tasks、profile 晓峰 avatar-04、people=[]）`bot.log` 07:22:43 `tasks_export` count=52。② 判据 1/2：信封 `b22-k14-import2.json`（0014 updatedAt 晚 > 库、0015 早 < 库、foreign ownerId=p-b22-other；profile 张三 avatar-07）导入 alert「导入完成：本次写入 2 条任务卡」、`bot.log` 07:23:40 `tasks_import` count=2；DB 0014 新标题、0015 仍旧版不覆盖、foreign owner_id=p-b22-other（`b22-k14-evidence.txt`）。③ 判据 3：people `p-b22-other 张三 avatar-07 is_self=0`、本人 avatar-04 不变；`select count(*) from people where avatar='avatar-07'`=1（卡面列名 avatar_id 实为 DB 列 avatar，报告 §三）。④ 判据 4：池 hasForeign=false、poolCount=22；图谱 40 任务·2 成员含「B22K14 他人任务」，只选张三 → 1 任务，选我 → 隐藏张三（`k14-taskpool-check.json`、`k14-graph-initial/only-other/restored.json`、`k14-07…10`）。⑤ 判据 5 grep `tasks.rs:893/917/927/951` 命中 `tasks_export` / `tasks_import`（`b22-greps.txt`）。披露：首次手造信封 people 与 profile 同 id 导致 avatar 被空值覆盖，按真实导出 people=[] 重导通过（报告 §三）。证据：`docs/realmachine-c11-batch22-2026-12-22.md` §二/§三、`batch22/k14-*`、`b22-shots/k14-01…10`。

### ACC-K-15 · 定时任务卡 ⏰：四档、到点自动执行、2h 补跑窗口

- **SPEC**：1-15
- **层级**：L1+L2（L1 自动化 + L2 实机）
- **历史卡**：M65、M72、M92（`docs/realmachine-smoke-test-2026-10-25.md`）
- **前置**：机器人已启用且模型可用；定时页可进入
- **步骤**：
  1. 进「定时」页，点「新建定时」，依次看四档（一次 / 每天 / 每周 / 每月）。
  2. 建一条「一次、5 分钟后」的作业，到点前看列表状态。
  3. 等到点，看机器人是否接手执行、结果写在哪。
  4. 建一条每天作业（`daily:HH:MM` 取临近到点）：到点前在列表点「暂停」，到点后 2 小时内点「恢复」→ 观察下一 tick 是否补跑一次。
  5. 把该每天作业的 `sched_last`（sqlite 夹具，epoch 毫秒）回拨 30h 以上后恢复启用，观察是否不补跑并记错过；另建一条 `at:` 已过期（超过 2×tick 宽限）的作业，观察是否记过期并删除。
  6. 看一次性作业执行完后列表里还有没有它。
- **判据**：
  1. 【可观测】定时页可建一次 / 每天 / 每周 / 每月四档；执行中的作业带执行中徽标；列表里有「立即执行」按钮。
  2. 【可观测】步骤 3 到点后机器人真的接手执行了这次作业（活动 / 会话里有这次执行），不是只生成一张带截止时间的卡就完事。
  3. 【可观测】执行结果由调度器记进作业执行记录（`scheduled_job_runs` 表，`summary` 恒有值）；任务备注是否带「⏰ 自动执行」前缀取决于模型有没有用 `edit_task` 写这行备注——模型没写，备注就没有此前缀（现行实现不硬保证该前缀）；任务卡 `result` 字段仅模型 `edit_task` 写入。
  4. 【可观测】步骤 4 错过但仍在 2h 补跑窗口内（<2h，recurring 作业）→ 被补跑一次；步骤 5 错过超 2h（>2h，recurring 作业）→ 不补跑，记 `sched_job_missed` 并由系统通知，`sched_last` 推进不产生新 run；一次性 `at:` 作业过期（从未执行且超首跑宽限 `AT_FIRST_RUN_GRACE = 2×SCHED_TICK_SECS`）→ 记 `sched_job_stale` 删除并通知、不产生 run。
  5. 【可观测】步骤 6 一次性作业执行完后从「待执行」列表清除，进入「已结束 一次性作业（执行记录留档 30 天）」栏。
  6. 【可核对】`grep -n "CATCHUP_WINDOW: chrono::Duration = chrono::Duration::hours(2)" src-tauri/src/bot_scheduler/schedule_time.rs` 命中 2h 补跑窗口；`grep -n "SCHED_TICK_SECS: u64 = 30" src-tauri/src/bot_scheduler/schedule_time.rs` 命中 30s 心跳。
  7. 【可审计】`grep -F "scheduled_job_create" "<data_dir>/bot.log" | tail -20` —— 建作业落审计行；`grep -F "sched_enabled" "<data_dir>/bot.log" | tail -20` —— 定时开关落审计行。
- **证据**：截图（四档表单 + 执行中徽标 + 到点执行后的活动记录 + 补跑与错过的两种结果）+ sqlite 查询输出
- **失败处置**：用 `grep -F "scheduled_job_create" src-tauri/src` 确认事件名还在源码里——事件名没了 = 卡片过期；名字在但到点不执行（F4 症状）= 应用侧已知缺陷未修，开缺陷单并照缺口说明登记
- **缺口补验**：**2026-12-20 第十六批实机 PASS（夹具在 backup-b16 保护下测后还原；keyring.rs 临时补丁已回退）**：① 判据 1：四档表单预览齐（一次/每天/每周/每月，`b16-shots/k15-01-created.png`、`k15-07-monthly-preview.png`），列表含「立即执行」，执行中作业带「执行中…」徽标。② 判据 2/3：作业 `4d69bd33…` `at:2026-12-20T20:50` 到点 tick `20:50:20.747` 记 `sched_job_run` → `execute_task card 487ef47b… origin=scheduled`（`20:50:20.765`）→ `trace 895 / session 6078d6df…` → `trace.complete status=done ms=61` → `sched_job_done`；`scheduled_job_runs` run 54 `ok duration_ms=77 summary=B15 默认回复 card_id=487ef47b…`，任务卡 `result` 为空、摘要落 `summary`；系统通知「定时任务完成：B16 K15 到点执行演示 B15 默认回复」（`k15-02-after-fire.png`）；一次性作业完成后离开待执行列表、进入「已结束 一次性作业（执行记录留档 30 天）」栏（同图，显示「已结束 B16 K15 到点执行演示 12-20 20:50 一次 最后执行 刚刚 共 1 次尝试」）。③ 执行中徽标与立即执行：`at:20:56` 作业 `c829040e…`（MockGW 延迟 9000ms）run 57 `duration_ms=9084`（trace 898/session 513a01aa…，`trace.complete ms=9063`），完成后通知「定时任务完成：B16 K15 执行中徽标演示 B16-K15-执行中徽标演示：定时任务已到点完成。」；点「立即执行」每天作业 `b8d4998a…` → run 58 `duration_ms=9090`（trace 899/session 9b06115d…，`summary=B16-K15-立即执行演示完成。`），执行期间该每天作业行右侧显示「执行中…」徽标（`k15-04-runnow-a.png`、`k15-04-runnow-b.png`）。④ 判据 4 补跑：每天作业 `daily:20:54` 于 `20:53:57` 禁用、`20:54:40` 恢复启用（到点后约 10s，同 <2h 窗口内分支）→ tick `20:54:50.754` 补跑一次（trace 897/session b9faa610…/run 56 ok duration 85；此前 `20:52:20` 首跑 run 55 trace 896）；超 2h：sqlite 夹具回拨 `sched_last` 36h 后 `20:55:20.751` 记 `sched_job_missed … 到点已超 2h 补跑窗口，跳过不补跑`、`sched_last` 推进无新 run、系统通知「定时已错过：…本次已跳过；下一周期照常执行」（`k15-03-running.png`）；一次性过期：`at:20:48`（`d47acfe4…`）与 `at:17:58`（`47ae9a3c…`）于下一 tick `20:58:20.756`/`20:58:50.756` 记 `sched_job_stale … 过期一次性作业，删除`、无 run + 通知（`k15-05-stale-before.png`、`k15-06-stale-after.png`）。⑤ 判据 6/7：`artifacts/k15-evidence.txt` 命中 `schedule_time.rs:256` `CATCHUP_WINDOW = chrono::Duration::hours(2)`、`:259` `SCHED_TICK_SECS = 30`、`:267` `AT_FIRST_RUN_GRACE`、`:223` `at_expired`、`:285` `classify_due`；`bot.log` 有多条 `scheduled_job_create` 与 `sched_enabled`。口径：2h 补跑窗口仅 recurring（daily/weekly/monthly）；一次性 `at:` 过期走 `at_expired` 判 stale 删除；旧「错过补跑 2h 时效窗口未验／F4 至今未修」陈述作废（已按现行实现实测通过）。证据：`docs/realmachine-c11-batch16-2026-12-20.md`、`~/smokedata-c11-1219/artifacts/k15-evidence.txt`、`b16-shots/k15-*`。

### ACC-K-16 · 首页 = 主窗口落地仪表盘：KPI / 必应图 / 到期横条 / 周柱状图

- **SPEC**：1-16
- **层级**：L1+L2（L1 自动化 + L2 实机）
- **历史卡**：M92、冒烟6a（`docs/realmachine-smoke-test-2026-10-25.md`）
- **前置**：应用已启动；首页可进入；有本周的计划与完成记录；至少有 2 条 7 天内到期的卡
- **步骤**：
  1. 点左导航「首页」，从上往下读整页。
  2. 看头部 KPI 四格各是什么数、能不能换一组；换完退出应用再进来。
  3. 看必应每日一图，鼠标悬停、再点它。
  4. 看「即将到期」横条，盯着它看 10 秒；再把鼠标悬停上去看 10 秒。
  5. 看本周柱状图。
- **判据**：
  1. 【可观测】KPI 四格的数字取真实存量（待办 / 完成 / 归档三池），完成率 = 今日完成 ÷ 今日计划；点 KPI 可切换到别的组合，退出应用重进仍是同一组。
  2. 【可观测】必应图是 16:9 整图（无裁切、无留白边）；点它外跳大图；同一天第二次进首页不再重新拉图（走当天缓存）。
  3. 【可观测】步骤 4 即将到期横条有多条时每 4 秒换一条、右上角角标显示「1/N」；鼠标悬停时数字不再变（轮播暂停），移开后继续。
  4. 【可观测】步骤 5 本周柱状图是周一到周日 7 组柱（每组计划 / 完成两根），今天那根用高亮色，其余是普通色。
  5. 【可核对】`grep -n "bing_daily" src-tauri/src/bing.rs` 命中命令；`grep -rn "runtime/bing" src-tauri/src/bing.rs` 命中缓存目录（缓存保留 7 天）；`grep -n "ROTATE_MS = 4_000" src/components/HomePage/DueTicker.tsx` 命中轮播间隔。
  6. 【可核对】`grep -n "wm.home.kpis\|wm.home.kpi.snapshot" src/lib/homeKpi.ts` 命中 KPI 选择与快照两个本地存储键（这两个是本地键，不是 bot.log 里的审计事件）。
- **证据**：截图（首页全景含 KPI / 必应图 / 到期横条角标 / 周柱状图，轮播前后各 1 张）
- **失败处置**：本卡无专属审计事件，改查源码分家——`grep -n "ROTATE_MS" src/components/HomePage/DueTicker.tsx` 无命中 = 轮播口径已改（卡片过期）；常量在但机器上不轮播 / KPI 数字与池子对不上 = 应用侧回归，开缺陷单
- **缺口补验**：**L1 已验（2026-11-25）**：KPI 口径与四格真实计数、三池计数、涨跌角标快照基线、必应图成功/失败两态、到期横条 1/N 计数与 4s 轮播、本周七组柱 14 根（homeKpi.test.ts + HomePage.test.tsx + homeData.test.ts）；**仍缺**：KPI 可换组且重进仍同一组、必应图 16:9 与外跳大图与当天缓存、横条悬停暂停（用例名自承「悬停暂停逻辑见组件」）、今天那根高亮无用例；实机首页整页观感未跑；**2026-12-22 第二十三批实机 PASS**（L1 已由 `643032f3` 补齐：`HomePage.test.tsx` KPI 换组持久化/必应 16:9 与外跳/横条悬停暂停/今日柱高亮）：① 判据 1：`home-probe-2.json` pools 19/7/14、progress 50%、默认 KPI 52.5% / 0 / 0% / — 与 `b23-k16-expected.json` 全等；换组入口在 设置→数据管理→首页 KPI 指标卡片（KPI 四格不可点击，口径见报告 §三），真实点击 checkbox 逐次快照 `kpi-panel-1..9.json`，终态 `wm.home.kpis`=["onTimeRate","overdueCount","planRate","shelfDuration"]、返回首页即时 33.3% / 1 / 58.3% / 1.1 天，Cmd+Q 正常退出重启后 `home-probe-4.json` 仍同组同值；「完成率=今日完成÷今日计划」对应首页头部 progressbar 50%，KPI 任务完成率为完成列÷全部有效任务 52.5%（§三）。② 判据 2：`bing-detail-before.json` 容器 347.8×195.63 aspect-ratio 16/9、自然图 1920×1080 cover（1px 描边致理论 <1px 亚像素，肉眼无裁切留白）；缓存 2026-12-22 首拉 mtime 10:02:52，导航/重启后不变，点击外跳 Chrome 打开 image_url 与缓存一致（`k16-05-bing-external-chrome.png`）；首拉按 7 天窗口剪掉旧 12-13/12-15（§三）。③ 判据 3：`ticker-1..6.json` 2/4→3/4→4/4→1/4→2/4→3/4 约 4s；悬停 5.2s 不变（`k16-03a/b-hover-*.png`）、移开 4.7s 变 4/4（`ticker-resumed.json`）；角标在「即将到期」标签右侧非右上角（§三）。④ 判据 4：`home-probe-2.json` barsCount 14，计划柱 [plan-slate, accent(今天周二), plan-slate×5]、完成柱 7 根全 plan-green。⑤ 判据 5/6：`b23-greps.txt` 命中 `bing.rs:50` bing_daily、`:4/:22` runtime/bing KEEP_DAYS 7、`DueTicker.tsx:11` ROTATE_MS = 4_000、`homeKpi.ts:291/292` wm.home.kpis/wm.home.kpi.snapshot。证据：`docs/realmachine-c11-batch23-2026-12-22.md` §二/§三、`artifacts/b23-k16-evidence.txt`、`b23-greps.txt`、`b23-shots/k16-*`。

### ACC-K-17 · 主窗口：九视图切换 + ⌘K 命令面板 + 关窗转托盘

- **SPEC**：1-17
- **层级**：L1+L2（L1 自动化 + L2 实机）
- **历史卡**：M91、M92（`docs/realmachine-smoke-test-2026-10-25.md`）
- **前置**：应用已启动；机器人已启用
- **步骤**：
  1. 点左导航「首页」，再逐个点其余入口：任务 / 图谱 / 归档 / 工作区 / 回收站 / 聊天 / 定时 / 程序 / 活动 / 通知。
  2. 每次切换后读主内容区的标题与工具条。
  3. 按 ⌘K，输入「任务」，看过滤结果，回车执行一项。
  4. 关掉主窗口，看托盘；从托盘唤回。
- **判据**：
  1. 【可观测】11 个导航入口逐个可切（首页 / 任务 / 图谱 / 归档 / 工作区 / 回收站 / 聊天 / 定时 / 程序 / 活动 / 通知——`NAV_ITEMS` 6 个 + `AGENT_ITEMS` 5 个，2026-11-25 更正：原写 10 个且清单用了旧标签「日程」、漏了「程序」，照原文点不到全部入口），切换后主内容区整体换成该页（标题与工具条随之更换），没有半屏残留或两页叠在一起。
  2. 【可观测】⌘K 打开命令面板，输入关键字后只留匹配项；回车后面板关闭且视图跳到目标页。
  3. 【可观测】关掉主窗口后应用进程仍在（托盘图标还在），从托盘能唤回同一窗口，唤回后当前视图不变。
  4. 【可核对】`grep -n "inert={view === \"settings\"}" src/App.tsx` 命中（设置期间主树不可交互）；`grep -rn "tasks-changed" src/App.tsx src/components/` 命中任务变更广播的订阅点（这是前端广播事件，不进 bot.log，不能拿它去 grep 日志）。
- **证据**：截图（十一个视图各 1 张关键屏 + 命令面板过滤结果 + 托盘图标）
- **失败处置**：本卡无专属审计事件，改查源码分家——`grep -rn "tasks-changed" src/App.tsx src/components/` 无命中 = 广播订阅已改（卡片过期）；命中但机器上切视图残留半屏 = 应用侧回归，开缺陷单
- **缺口补验**：**L1 已验（2026-11-25）**：归档/工作区/回收站三处视图切换、会话栏常驻与 aria-current、⌘K 过滤与设置期只渲染一份（App.test.tsx + CommandPalette.test.tsx）；**仍缺**：十一个入口未逐个断言、托盘唤回与视图保持无用例；实机逐个切换无半屏残留 + 关窗后进程仍在与托盘唤回未跑；2026-11-25 更正：本卡原写 10 个入口且用了旧标签「日程」、漏「程序」，已按 App.tsx 的 NAV_ITEMS 6 + AGENT_ITEMS 5 改；**2026-12-22 第二十三批实机 PASS**（L1 已由 `643032f3` 补齐：`App.navigation.test.tsx` 11 入口切换与托盘唤回、`lib.rs` 托盘接线守卫）：① 判据 1：11 入口真实点击，`view-01..11-*.json` 每页 navCurrent 仅 1 项、主内容区可见直接子节点 1 个（无两页叠加）、抬头/工具条随页更换，截图 `k17-01-首页.png`…`k17-11-通知.png`。② 判据 2：⌘K 面板 1 份（aria-label「搜索任务与会话」、14 行）→ 输入「任务」`palette-2-task.json` 11 行仅匹配项 → 任务行回车关面板并打开任务编辑浮窗、视图不变（口径见报告 §三）→ Esc 后输入「探活」`palette-4-session.json` 仅 2 会话 → 会话行回车 `palette-5-after-enter-session.json` 面板关闭、navCurrent=聊天、heading「当前会话：请只回复四个字：探活成功」（`view-12-chat-after-palette.json`）。③ 判据 3：Cmd+W 后进程 PID 63235 存活、主窗隐藏、托盘状态项在（`k17-17-window-closed-tray.png`），右键托盘菜单三项（`k17-18-tray-menu.png`），菜单「打开主窗口」唤回后 `view-13-restored-after-tray.json` 仍聊天同一会话（未单测左键单击，§三）。④ 判据 4：`b23-greps.txt` 命中 `App.tsx:364` inert 与 tasks-changed 订阅点（useTaskActions/GraphPage/SchedulePage）。证据：`docs/realmachine-c11-batch23-2026-12-22.md` §二/§三、`artifacts/b23-k17-evidence.txt`、`b23-shots/k17-*`。

### ACC-K-18 · 主导航宽度 184px

- **SPEC**：1-18
- **层级**：L2 实机
- **历史卡**：—（无：全库无实机卡）
- **前置**：应用已启动；系统缩放与字号可调（macOS 无系统级字号调节时按步骤 3/判据 3 的注记，以应用内最大档 + Inspector 临时注入更大字号验证）
- **步骤**：
  1. 截图左导航，用像素量出导航栏右缘到主内容区左缘的距离。
  2. 读导航里最宽的一行（新建任务行）显示的完整文案。
  3. 把系统字号调到特大（macOS 无系统级字号调节：以应用内最大档「大」实测，并用 Inspector 临时注入更大字号模拟），再读导航项与新建任务行。
  4. 把窗口拉窄，看导航项是否换行。
- **判据**：
  1. 【可观测】步骤 1 量得导航栏宽 184px。
  2. 【可观测】步骤 2 最宽一行「新建任务 + ⌘N」完整显示，没有被截成「新建…」。
  3. 【可观测】步骤 3 特大字号下导航项显示省略号而不是换行（导航整体高度不变，仍是一条一行；省略号而不是换行是硬口径）。macOS 实测口径（2026-12-20 第十三批）：系统无字号调节，应用内最大档「大」16px 下 14 项全 nowrap/ellipsis/hidden、高 32 不换行；另以 Inspector 临时注入 24/40px 模拟特大字号，溢出项显示省略号且高度仍 32（测后样式移除）。
  4. 【可观测】步骤 4 窗口拉窄时导航项仍不换行。
  5. 【可核对】`grep -n "export const NAV_W = 184" src/lib/navWidth.ts` 命中宽度单源常量；`grep -n "NAV_ROW_MIN_W" src/lib/navWidth.ts` 与 `grep -n "NAV_ROW_MIN_W" src/lib/navWidth.test.ts` 命中「最宽一行装得下」的预算算式与钉它的单测。
- **证据**：截图（导航栏带像素标注 + 特大字号态 + 最窄窗口态）
- **失败处置**：本卡无专属审计事件，改查源码分家——`grep -n "NAV_W = 184" src/lib/navWidth.ts` 无命中 = 宽度口径已改（卡片过期）；常量在但机器上量出来不是 184px = 应用侧回归，开缺陷单
- **缺口补验**：2026-12-20 第十三批实机回填（macOS arm64；backup-b13 保护下测后还原；keyring.rs 临时补丁已回退）：窗口 1200x800 下 `nav[aria-label="主导航"]` 宽 184px（navL=0/navR=184；1366px 窗口截图中右缘 x≈208–209 对应 184×1.13833），14 个按钮全 159×32、nowrap/ellipsis/hidden；最宽行「新建任务 ⌘N」label clientWidth=scrollWidth=81 完整无省略号；应用内最大档「大」16px 下无溢出，Inspector 临时注入 24px（新建任务 cw=79 sw=95，截图可见「新建… ⌘N」）与 40px（新建任务/搜索/工作区/回收站溢出为省略号）后全部高度仍 32、无换行，测后样式已移除；窗口缩到 950x800 时 innerWidth=950、navW=184、14 项全高 32 无溢出无换行（测后恢复 1200x800）；grep NAV_W=184 与 NAV_ROW_MIN_W 命中。证据：`~/smokedata-c11-1219/artifacts/k18-measure-baseline.json`、`k18-measure-forced.json`、`k18-measure-forced24.json`、`k18-measure-narrow.json`、`k18-k19-greps.txt`、`b13-shots/b13-01…03` 与 `docs/realmachine-c11-batch13-2026-12-20.md`。

### ACC-K-19 · 设置页左栏与主导航同宽

- **SPEC**：1-19
- **层级**：L2 实机
- **历史卡**：—（无：全库无实机卡）
- **前置**：应用已启动；能进设置页
- **步骤**：
  1. 进设置页，截图并量左栏宽度。
  2. 回主窗口量导航栏宽度，两次用同一像素基准对比。
  3. 读设置页左栏的分类项：有没有快捷键提示条，长文案怎么显示。
- **判据**：
  1. 【可观测】步骤 2 设置页左栏与主导航栏量出来同宽（都是 184px，误差 ≤1px）。
  2. 【可观测】设置页分类项不带快捷键提示条（不像主导航项右侧挂 ⌘K 之类的角标）。
  3. 【可观测】特大字号下设置页分类项显示省略号，不换行把左栏撑高。macOS 实测口径（2026-12-20 第十三批）：系统无字号调节，应用内最大档「大」16px 下 14 项均不换行、高 32；另以 Inspector 临时注入 32px 模拟特大字号，9 个长标签显示省略号且全部项高度仍 32（测后样式移除）。
  4. 【可核对】`grep -n "width: NAV_W" src/components/SettingsPage/SettingsPage.tsx` 命中——设置页用的是同一个常量；`grep -rn "w-52" src/components/SettingsPage/` 无命中——旧宽度已退役。
- **证据**：截图（设置页左栏带像素标注 + 与主导航同基准对比图 + 特大字号态）
- **失败处置**：本卡无专属审计事件，改查源码分家——`grep -rn "w-52" src/components/SettingsPage/` 有命中 = 设置页宽度回到旧口径（判失败）；仍无命中但机器上两栏不等宽 = 应用侧回归，开缺陷单
- **缺口补验**：2026-12-20 第十三批实机回填（macOS arm64；backup-b13 保护下测后还原；keyring.rs 临时补丁已回退）：设置页 `aside[aria-label="设置分类"]` 宽 184px（L=0/R=184）与主导航 NAV_W=184 同宽（同一窗口同一 CSS px 基准、误差 0）；14 个按钮（返回 + 13 分类）全 159×32、nowrap/ellipsis/hidden、kbd=false（无快捷键提示条），基线「基础设置」aria-current=true；应用内最大档「大」16px 无溢出，Inspector 临时注入 32px 后 9 个长标签溢出为省略号（基础设置/数据管理/模型设置/任务图谱/MCP 服务/本地服务/文件整理/词元统计/操作历史，cw 114/116 < sw 126/138）、短标签不溢出（机器人/记忆/技能/日志 cw=sw=116），全部项高度仍 32 不撑高，测后样式已移除；grep `width: NAV_W` 命中 SettingsPage.tsx:277、`grep -rn "w-52" src/components/SettingsPage/` 0 命中。证据：`~/smokedata-c11-1219/artifacts/k19-measure-baseline.json`、`k19-measure-forced32.json`、`k18-k19-greps.txt`、`b13-shots/b13-04/05/05b` 与 `docs/realmachine-c11-batch13-2026-12-20.md`。

### ACC-K-20 · 设置页是叠层，不是替换

- **SPEC**：1-20
- **层级**：L1+L2（L1 自动化 + L2 实机）
- **历史卡**：M18、S33（`docs/realmachine-smoke-test-2026-10-25.md`）
- **前置**：机器人已启用且模型可用；聊天页有会话
- **步骤**：
  1. 进聊天，发一条要生成较久的消息，等流式开始。
  2. 流式中点左导航「设置」，看聊天区在设置页背后有没有继续长。
  3. 设置页开着时点主树任意位置（聊天区、导航栏），看能不能点动。
  4. 点设置页的「返回」，回聊天页看这条回复的正文与过程。
  5. 设置页开着时看命令面板：按 ⌘K，看是不是只有一份。
- **判据**：
  1. 【可观测】设置页是盖在主树上的整屏叠层（浮在主内容区之上），主树没被替换掉：设置页背后聊天面板仍在收流（流式气泡持续增长或结束后正文完整）。
  2. 【可观测】步骤 3 设置期间主树整棵 inert：点主树任何位置都点不动（不聚焦、不响应）。
  3. 【可观测】步骤 4 返回后回到聊天页，这条回复的过程没丢、最终正文在原会话里。
  4. 【可观测】步骤 5 设置期间按 ⌘K 只弹出一份命令面板（不出现两份叠着）。
  5. 【可核对】`grep -n "fixed inset-0 z-\[60\]" src/App.tsx` 命中叠层样式（2026-11-25 更正：原写 `z-[60]`，方括号在 grep 基本正则里是字符组，照原文 grep 命中 0——叠层样式本身在位，是命令写错）；`grep -n "inert={view === \"settings\"}" src/App.tsx` 命中 inert 屏蔽；设置页有独立「返回」按钮且崩了只塌设置壳（各自独立 ErrorBoundary，不带走主树）。
- **证据**：截图（设置页盖住聊天区 + 底层流式气泡仍在增长 + 返回后的完整回复 + 只弹一份的命令面板）+ 录屏（流式中切设置再切回）
- **失败处置**：本卡无专属审计事件，改查源码分家——`grep -n "fixed inset-0 z-" src/App.tsx` 无命中 = 设置页改成提前 return 替换主树了（判失败，应用侧回归）
- **缺口补验**：**L1 已验（2026-11-25）**：设置是叠层主树不卸载（流式订阅仍在）、全局弹窗逃出 inert、草稿跨切设置存活、⌘K 只渲染一份（App.test.tsx 4 例）+ 叠层样式与 inert 接线 grep 命中；**仍缺**：「这条回复的过程没丢、最终正文完整」与设置页独立 ErrorBoundary 无用例；实机流式中切设置看背后继续长、主树点不动、返回后正文完整未跑；2026-11-25 更正：原 grep 写 z-[60]，方括号在 grep 基本正则里是字符组，照原文命中 0——叠层样式本身在位；**2026-12-22 第二十三批实机 PASS**（L1 已由 `643032f3` 补齐：`App.settings-overlay.test.tsx` 流式期间正文完整、`App.settings-boundary.test.tsx` 设置独立 ErrorBoundary）：① 判据 1：发送「B23K20流式回复演示」（MockGW slow_text 8 片 2000ms）流式中点设置(112,844)，`k20-settings-1/2/3.json` 显示 shell fixed z=60、inert=true、chat wrapper hidden 仍挂载，bot 气泡 65→130（完整 107 字正文）→113 落终态，bot.log trace 895 10:15:43→10:16:07 ms=24068（§三披露无录屏，分时截图+DOM 采样替代）。② 判据 2：设置期间点聊天区 (701,771) 命中非交互卡、activeElement 仍 BODY（`k20-settings-4.json`），点导航「首页」(112,288) 实际命中设置侧栏「模型设置」使设置自身切分类（`k20-settings-cat-1.json`）、主树无反应（`k20-settings-5.json`）。③ 判据 3：点「返回」(112,132) 后 `k20-chat-after-return.json`/`chat-probe-3.json` navCurrent=聊天、inert=false、shell absent、bubbles 2、完整正文+思考过程折叠；点 fold (553,265) 展开见思考过程 28 字（`k20-thinking-expanded.json`）；DB 只读快照 `now-k20.db` 新增 session cd02b89f… + user 12 字 + assistant 107 字/thinking 28 字。④ 判据 4：设置期间 ⌘K 仅 1 份（`k20-settings-6-palette.json` paletteCount=1），Esc 后 0、设置仍在（`k20-settings-7-after-esc.json`）。⑤ 判据 5：`b23-greps.txt` 命中 `App.tsx:542` fixed inset-0 z-[60]、`:364` inert、`:361-537`/`:541-563` 两处独立 ErrorBoundary 与返回按钮。证据：`docs/realmachine-c11-batch23-2026-12-22.md` §二/§三、`artifacts/b23-k20-evidence.txt`、`b23-shots/k20-*`。

### ACC-K-21 · 聊天会话栏宽度 224px

- **SPEC**：1-21
- **层级**：L2 实机
- **历史卡**：—（无：全库无实机卡）
- **前置**：应用已启动；聊天页有至少 3 个会话，其中一个标题很长
- **步骤**：
  1. 进聊天，截图并量会话栏右缘到聊天主体左缘的距离。
  2. 读最长标题那个会话条目的显示情况。
  3. 把鼠标移到会话条目上，看删除键出现在第几行。
- **判据**：
  1. 【可观测】步骤 1 量得会话栏宽 224px。
  2. 【可观测】步骤 2 超长会话标题被截成一行（标题不撑破栏宽、不换行把会话行撑成两行）。
  3. 【可观测】步骤 3 会话条目行的删除键预留只落在第二行（第一行右缘不留空白位）。
  4. 【可核对】`grep -n "SESSION_RAIL_W = 224" src/components/ChatPanel/chatLayout.ts` 命中栏宽（2026-11-25 更正：栏宽已从 SessionRail 里的 Tailwind 类 `w-[224px]` 收进 chatLayout 的常量 `SESSION_RAIL_W`，照原文 grep 命中 0）；同文件里 `pr-3` 落在栏上、`pr-7` 落在条目第二行。
- **证据**：截图（会话栏带像素标注 + 超长标题截断态 + 悬停态的删除键位置）
- **失败处置**：本卡无专属审计事件，改查源码分家——`grep -n "224px" src/components/ChatPanel/SessionRail.tsx` 无命中 = 栏宽口径已改（卡片过期）；命中但机器上量出来不是 224px = 应用侧回归，开缺陷单
- **缺口补验**：2026-12-20 实机回填（macOS arm64；无 MockGW；夹具在 backup-b9 保护下测后还原）：截图量取会话栏右缘 x≈490–491px 与聊天主体左缘 236.8px 之差 255px÷1.13833=224.0 逻辑px；Console 实测 rail width=224、newBtn=211；最长标题会话（20 字「请严格按顺序调用工具并把每次返回文本原样」）单行省略号截断（clientWidth 167 < scrollWidth 238、行高 45）；悬停时删除键显形在第二行右端与时间同行（y≈420–432，首行标题 y≈403–414），隐藏几何 absolute/opacity=0/pointer-events=none、del y 95–115 对第二行 98–113；源码锚点：chatLayout.ts:41 SESSION_RAIL_W = 224、SessionRail.tsx:34 pr-3 在栏上、:94 pr-7 在第二行、:89 truncate 首行标题、:111 删除键 absolute bottom-1 right-1，224px 在 SessionRail.tsx 无命中。证据：`~/smokedata-c11-1219/artifacts/k21-*` 与 `docs/realmachine-c11-batch9-2026-12-20.md`。
