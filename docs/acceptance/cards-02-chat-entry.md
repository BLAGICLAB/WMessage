# ACC-C · 机器人聊天入口（L2 实机卡）

> 覆盖 `SPEC.md`「2. 机器人聊天入口（挂件已退役）」11 条功能（2-22 ~ 2-32），对应矩阵 `docs/acceptance/matrix.csv` 的 D2 域。
> 判据写法与证据规范见 `docs/ACCEPTANCE-PLAN-2026-10-30.md`；审计事件名取自 `docs/acceptance/event-names.md` 白名单。
> 数据目录（macOS）：`~/Library/Application Support/com.renshi.wmessage/`（便携模式随 exe 走，见 `docs/acceptance/cards-08-platform.md` ACC-P-03）。下文的 `<data_dir>` 指该目录。
> 日志检索统一写法：`grep -F "<事件名>" "<data_dir>/bot.log" | tail -20`。

### ACC-C-01 · 侧边磁吸挂件窗口整体退役

- **SPEC**：2-22
- **层级**：L2 实机
- **历史卡**：—（无：全库无实机卡）
- **前置**：应用已启动；左导航渲染完成；鼠标可自由移到屏幕左右边缘
- **步骤**：
  1. 启动应用，确认左导航渲染完成（首页可见）。
  2. 鼠标移到屏幕最左边缘中部静止 5 秒；再移到最右边缘中部静止 5 秒；然后沿边缘缓慢拖动一遍。
  3. 打开左导航，从上到下读完所有分组标题与条目名。
  4. 点左导航「聊天」，看聊天是主内容区整页还是独立浮窗；再看系统窗口列表（macOS：窗口菜单 / 台前调度）里本应用的窗口数。
- **判据**：
  1. 【可观测】步骤 2 全程屏幕上没有出现磁吸挂件窗口：无收起态商标方块、无边缘吸附动画、无浮层遮住主窗口边缘。
  2. 【可观测】左导航只有两个分组标题——「任务卡」与「Agent能力」；「Agent能力」组下依次是「聊天 / 定时 / 程序 / 活动 / 通知」，全导航无「挂件」「侧边」「磁吸」条目。
  3. 【可观测】点「聊天」后聊天占满主内容区；系统窗口列表里本应用只有 1 个窗口（主窗口），聊天不是第二个独立窗口。
  4. 【可核对】`grep -rn "WebviewWindowBuilder" src-tauri/src/` 只命中 `src-tauri/src/lib.rs:573` 一处应用源码（主窗口构造），源码里没有第二处窗口构造；本地忽略目录 `.mimosa` 的 harness 快照若含同名副本不计入（git 未跟踪、非构建输入）。
  5. 【可核对】`grep -rni "widget\|magnet\|磁吸" src-tauri/src/ src/` 无命中——挂件机制的事件名、组件名、窗口标识均已从代码里删净。
- **证据**：截图（屏幕左右边缘各 1 张，证明无浮窗）+ 左导航全貌截图 + 两条 grep 的终端输出
- **失败处置**：本卡无审计事件，改用源码检索分家——`grep -rn "WebviewWindowBuilder" src-tauri/src/` 多出第二处 = 挂件复活（判失败）；仍只有一处但机器上看到了浮窗 = 应用侧回归，开缺陷单
- **缺口补验**：2026-12-20 实机回填（macOS arm64；本地 MockGW；夹具在 backup-b11 保护下测后还原，keyring.rs 临时补丁已回退）：窗口铺到屏幕左右缘后真实指针驻留右缘 (1917,548) 与左缘 (3,548) 各 5 秒、左缘另做窗口级拖拽，桌面截图前后一致无磁吸挂件窗口/商标方块/吸附动画/浮层，窗口列表仅主窗口 w10（临时 AXHelpTag tooltip w11 离屏非应用窗，判据 1 过）；左导航仅「任务卡」「Agent能力」两组，Agent能力下依次 聊天/定时/程序/活动/通知，无挂件/侧边/磁吸条目（判据 2 过）；点聊天后聊天占满主内容区且只有 1 个应用主窗口（判据 3 过）；grep WebviewWindowBuilder 应用源码仅 lib.rs:573（另 .mimosa 忽略快照 1 行），widget/magnet/磁吸 全库 0 命中（判据 4/5 过）。证据：`~/smokedata-c11-1219/artifacts/c01-c09-greps.txt`、`artifacts/b11-shots/c01-01…10` 与 `docs/realmachine-c11-batch11-2026-12-20.md`。

### ACC-C-02 · 聊天导航项在「Agent 能力」组下且占满主内容区

- **SPEC**：2-23
- **层级**：L1+L2（L1 自动化 + L2 实机）
- **历史卡**：—（无：全库无实机卡）
- **前置**：应用已启动；左导航渲染完成
- **步骤**：
  1. 在左导航从上往下读分组标题与条目名，定位「聊天」项。
  2. 点「聊天」，截图并标注会话栏左缘、主内容区右缘、窗口右缘三处位置。
  3. 依次点「定时」「程序」「活动」「通知」，再点回「聊天」，每次看页面顶部残留。
  4. 拖窗口右缘到最窄，再看聊天区是否仍占满主内容区。
- **判据**：
  1. 【可观测】左导航第二组分组标题渲染为「Agent能力」，该组第一项是「聊天」（消息气泡方块图标），与「定时 / 程序 / 活动 / 通知」同级。
  2. 【可观测】点「聊天」后聊天面板占满主内容区：会话栏右缘到主内容区右缘之间没有第二个页面内容，主内容区外只剩左导航一条。
  3. 【可观测】切走再切回「聊天」，聊天区仍在同一位置，页面顶部不残留「定时」「程序」「活动」「通知」任一页的标题或工具条。
  4. 【可观测】窗口拖到最窄时聊天区仍占满主内容区：会话栏保持 224px，聊天主体随之收窄，不换行堆叠、不另起一栏。
  5. 【可核对】`grep -n "AGENT_ITEMS" -A 12 src/App.tsx` 显示「聊天」条目在 `AGENT_ITEMS` 首位；`grep -n "RailSection label=\"Agent能力\"" src/App.tsx` 命中分组标题。
- **证据**：截图（导航全貌 + 聊天页 + 最窄窗口态）
- **失败处置**：先分清「应用坏了」还是「卡片过期」——用 `grep -F "<事件名>" src-tauri/src` 确认事件名还在源码里（本卡无审计事件，改查 `grep -n "AGENT_ITEMS" src/App.tsx`：条目顺序与卡上写的对不上 = 卡片过期）
- **缺口补验**：聊天导航项位置与占满主内容区未实机验。**2026-12-21 第二十批实机 PASS**：左导航仅两组「任务卡」「Agent能力」，Agent能力下依次 聊天/定时/程序/活动/通知、聊天为首项（`b20-shots/c02-01-chat-annotated.png`）；点聊天后左导航右缘 x=184、主内边距 24 后会话栏 x=208..432、右侧上下文栏至主内容右缘 x=1176、窗口右缘 x=1200（`b20-c02-measure.txt`）；依次切 定时/程序/活动/通知 再回聊天，顶部无残留、聊天区同几何（`b20-shots/c02-step3-1…5`）；拖到最窄 950×800 三栏同行 184+24+224+16+222+16+240+24=950、会话栏仍 224.0（`b20-shots/c02-02-narrow-annotated.png`）；grep App.tsx:86-93 AGENT_ITEMS 首项 chat、:407 RailSection label="Agent能力" 命中（`artifacts/b20-greps-final.txt`）；L1 `src/App.chat.test.tsx` 3 例（导航分组/占满与切走无残留/最窄不堆叠）。

### ACC-C-03 · 聊天常挂载：切视图只切可见性不卸载

- **SPEC**：2-24
- **层级**：L1+L2（L1 自动化 + L2 实机）
- **历史卡**：M91、M92（`docs/realmachine-smoke-test-2026-10-25.md`）
- **前置**：应用已启动；机器人总开关已打开；模型可用；至少有一个会话
- **步骤**：
  1. 进「聊天」，发一条需要较长生成的消息（如「列出当前目录下的文件」）。
  2. 确认流式已经开始后，立刻点左导航「任务」。
  3. 等机器人这一轮回复结束（此时看不到聊天区，通过任务卡 🤖 按钮与右侧栏确认任务已收尾）。
  4. 点回「聊天」。
  5. 再来一轮：发消息 → 切到「任务」→ 在任务页触发一次子 agent 或定时任务 → 切回「聊天」。
- **判据**：
  1. 【可观测】步骤 4 切回聊天后，刚才那条助手回复的正文完整在原会话里（不消失、不只剩用户消息、不回到空态）。
  2. 【可观测】切回后消息顺序与发送顺序一致，没有出现「回复在别处完成、这边还是旧内容」的错位。
  3. 【可观测】步骤 5 切走期间触发的子 agent / 定时任务，切回聊天后在右侧栏「子 Agent」工作面能看到终态行（不空、不永远转圈）。
  4. 【可核对】`grep -rn "chat-focus-session\|chat-open-session\|execute-task\|subagent-finished" src/components/ChatPanel/` 四个监听器均在 ChatPanel 内部注册。
  5. 【可核对】`grep -n "view === \"chat\" ? \"h-full\" : \"hidden\"" src/App.tsx` 命中——ChatPanel 用可见性切换而非条件渲染卸载。
- **证据**：截图（切走前 / 切回后同一会话的同一屏）+ 录屏（流式中切页再切回）
- **失败处置**：先分清「应用坏了」还是「卡片过期」——用 `grep -F "<事件名>" src-tauri/src` 确认事件名还在源码里（本卡无审计事件，改查 `grep -rn "chat-focus-session" src/components/ChatPanel/`：监听器不在 = 卡片过期）
- **缺口补验**：**L1 已验（2026-11-25）**：用户行与终稿落库后前端按 bot-msg-upserted 投影、四监听器接线与 chat-open-session 三态、切走期间的在途回灌（ChatPanel.inflight.test.tsx「在途回灌：后端说还在跑 → 这一轮的事件补进气泡」「在途回灌：后端说已收尾 → 不补任何东西」）、子 agent 终态重拉（session/usage/send/stream/inflight 五份 ChatPanel 测试 + bot_chat/user_turn_tests.rs）；**仍缺**：切走期间触发的定时任务那一支无用例；**判据 5 的常挂载断言实际在「机器人总开关关闭」用例里（session.test.tsx），不在 busy 用例**——本卡只有 hidden 切换的 grep 命中，没有专门断言「切走时 ChatPanel 不卸载」的用例；实机切走再切回的界面观感未跑。**2026-12-21 第二十批实机 PASS**：会话 6e69bb82…（B20C03慢流A）发 `B20C03慢流A`（trace 895，ms=18074，12 片慢流）流式中切「任务」再切回，12 片【01】..【12】完整留在原会话气泡（`b20-shots/c03-07-chat-back.png`）；第二轮聊天内派发 `B20C03派发`/`B20C03派发二`（trace 896/899 spawn_subagent sa_fd570428…/sa_2c11dc2d…，`subagent_done` 分别于 20:16:25.936/20:17:29.658 elapsed 10547/10549 落于切走期间，digest absorbed=1），切回右侧栏「子 Agent」工作面见终态行「B20C03 周报整理」「B20C03 周报整理二」（10s、非转圈，`b20-shots/c03-11-back-agents-terminal.png`）；四条监听 grep（useChatSessionActions.ts:159 / ChatPanel.tsx:608,535,294）与 App.tsx:482 hidden 切换命中；L1 `src/App.chat.test.tsx` 补「聊天常挂载」「切走期间子 agent 收尾见终态行」2 例。口径注记：判据 3 的「在任务页触发子 agent」以聊天内派发→切任务页待收尾→切回见终态行验证，任务卡 🤖 触发入口归 ACC-C-07（第十三批已验）。

### ACC-C-04 · 聊天窗滚动语义：贴底才跟随

- **SPEC**：2-25
- **层级**：L1+L2（L1 自动化 + L2 实机）
- **历史卡**：—（无：全库无实机卡）
- **前置**：应用已启动；机器人总开关已打开；当前会话里已有 ≥3 屏历史（用于能往上翻）
- **步骤**：
  1. 滚到消息区最底部，发一条长回复，等流式开始。
  2. 流式进行中把消息区向上拖到离底明显超过 32px（截图记录视口位置），此后不再碰滚轮。
  3. 等这一轮回复结束，观察末条消息是否仍停在视口下方。
  4. 把消息区拖回底部，等下一条增量到达。
  5. 切到左导航「任务」再点回「聊天」。
  6. 另开一轮，让机器人中途报错或用 /stop 中断。
- **判据**：
  1. 【可观测】步骤 2 之后：后续流式增量不把视口拽回底部，视口停在原处，读到的首行内容不随增量变化。
  2. 【可观测】步骤 4 把视口拖到底（离底 ≤32px）后，下一条增量到达时视口重新跟随到底部（末条消息底部始终可见）。
  3. 【可观测】发新消息或切换到另一个会话后，视口立即复位到底部（末条消息完整可见，不用手动下滑）。
  4. 【可观测】步骤 5 切走再切回后，视口在底部，不是上次停留的位置。
  5. 【可观测】步骤 6 报错/中断时，已流出的正文整段保留在消息流里，错误提示接在正文后面（正文没有整段凭空消失）。
  6. 【可核对】`grep -n "STICK_BOTTOM_PX" src/components/ChatPanel/constants.ts` 值为 32。
- **证据**：截图（离底状态 / 贴底状态各一张，带滚动条位置）+ 录屏
- **失败处置**：先分清「应用坏了」还是「卡片过期」——用 `grep -F "<事件名>" src-tauri/src` 确认事件名还在源码里（本卡无审计事件，改查 `grep -n "STICK_BOTTOM_PX" src/components/ChatPanel/constants.ts`：常量被改 = 卡片过期）
- **缺口补验**：**L1 已验（2026-11-25）**：往上翻不被拽回底（用例把视口设到离底 500px）、翻历史后发消息复位、切走切回回到底部、报错时已流出正文不吞（ChatPanel.scroll.test.tsx）+ 32px 常量 grep 命中；判据 2 的 32px 带宽（「离底在 32px 带内（gap=20）→ 增量重新跟随到底部」「离底刚出带（gap=50）→ 增量不把视口拽回底部」——2026-11-25 补，变异 2/2 KILLED）；**仍缺**：判据 3 的「切换到另一个会话后视口立即复位」无用例；实机贴底观感与录屏未跑（全库无实机卡）。**2026-12-21 第十九批实机 PASS（发现并修复判据 4 缺陷 `8e7443f1`）**：长会话 720025fc6b9f458493a5dc960ff4f33e（sh=6756/ch=563 约 12 屏）trace 905 离底后 gap 320→949、scrollTop 恒 7344、无 scrollTo；trace 906 拖回 gap=8 后逐增量跟随 gap=0、lastB 628≤viewB 632；切会话 gap=500→28（≤32 带）、发新消息 gap=322→0；报错 trace 907 保留已流出正文并接 529 错误提示；`STICK_BOTTOM_PX = 32` grep 命中。**判据 4**：修复前「任务→聊天」返回时 gap=400 恢复旧位置；复现用例「上翻历史后切走再切回聊天页：视口也回到底部（不恢复旧位置）」改前红 → 修复 `ChatPanel.tsx` becameVisible 一律 `scrollTo({top: scrollHeight})` 并删 `lastScrollTopRef` → 改后绿，实机修复后及最终二进制复核 gap=400/668→0（截图 `c04-06/07/08`）。判据 3 的切会话 L1 缺口已由 `eb79a25f` 补齐（scroll.test.tsx「切换到另一个会话后视口立即复位到底部」）；录屏以关键帧截图 + 0.5 秒量测 JSON 代替（披露）；首轮 trace 904 离底约 14 秒后一次回底跳变与并发截图观测同时段、干净轮未复现，如实记录不据此改码。证据：`docs/realmachine-c11-batch19-2026-12-21.md` / `batch19/c04-*.json` / `b19-shots/c04-01…08`

### ACC-C-05 · 在途回合不丢：回合开始即落库

- **SPEC**：2-26
- **层级**：L1+L2（L1 自动化 + L2 实机）
- **历史卡**：M18、M19（`docs/realmachine-mutation-test-2026-10-23.md`）、S33（`docs/realmachine-regression-test.md`）
- **前置**：应用已启动；机器人总开关已打开；模型可用；已有一个会话
- **步骤**：
  1. 在会话里发一条消息，盯着消息流看用户气泡何时出现。
  2. 机器人还在回复时切到左导航「任务」，等回复结束。
  3. 点回「聊天」，看该会话。
  4. 在回复进行中刷新窗口（macOS：⌘R，或开发者工具 Reload），回到同一会话。
- **判据**：
  1. 【可观测】步骤 1：用户消息气泡在机器人整轮回复结束之前就出现在消息流里（不等到收尾才落库）。
  2. 【可观测】步骤 3：该会话里用户消息与助手回复都在，顺序不变；助手侧不是空占位气泡。
  3. 【可观测】步骤 4 刷新后：同一轮的助手回复正文仍在（不是只剩用户消息那一半），且与刷新前逐字一致。
  4. 【可观测】刷新后没有出现同一段正文重复两遍（残缺视图被整段写回库的老问题不复现）。
  5. 【可核对】`grep -rn "bot_history_save" src-tauri/src/startup/commands.rs` **无命中**——该命令已随真源化（2026-11-06 批）断代删除，库里只剩 `bot_history_save_inner` / `bot_history_save_audited` 两个内部函数，不对外暴露（2026-11-25 更正：原判据写「grep 命中 src-tauri/src/」，那个命令早已不在，照原文查命令注册会判错）；现行落库口径三处 grep 命中：`grep -n "bot-msg-upserted" src-tauri/src/bot_chat.rs`（用户行与回合终稿经行内核 upsert 后广播，库里始终是这一轮的真源）、`grep -n "fn build_final_row" src-tauri/src/bot_chat.rs`（终稿行构造）、`grep -n "bot_history_replace_summary" src-tauri/src/bot_chat.rs`（摘要行投影）。
- **证据**：截图（切走前 / 切回后 / 刷新后同一会话）+ `<data_dir>/bot.log` 片段
- **失败处置**：先分清「应用坏了」还是「卡片过期」——用 `grep -F "<事件名>" src-tauri/src` 确认事件名还在源码里（`chat.history_truncated` / `chat.history_save_truncated` 是历史截断事件，只在历史超限时出现；它不出现不等于本卡失败）
- **缺口补验**：**L1 已验（2026-11-25）**：用户行与终稿落库真源、上下文从库重建、按 client_msg_id 幂等 upsert（bot_chat/user_turn_tests.rs）+ 现行落库口径三处 grep 命中（bot_history_save 命令已随真源化断代删除，库里只剩同名内部函数）+ 不重复（ChatPanel.inflight.test.tsx「在途回灌：同号事件再从实时通道来一次 → 不重复叠加」「二次回灌窗口与本地游标不连续 → 清残迹整轮重建，旧文不混入」+ ChatPanel.stream.test.tsx「bot-think-delta 走序号去重闸：回灌重放与实时重叠的同一条增量只累加一次」）；**仍缺**：判据 3/4 的「刷新窗口后逐字一致、同一段正文不重复两遍」无用例（jsdom 侧覆盖的是事件投影与在途回灌，不覆盖 webview 重载后的整轮还原）；实机切页与刷新结果未跑。**2026-12-21 第二十批实机 PASS（发现并修复判据 3/4 刷新重复正文缺陷 `54ed7959`）**：判据 1/2 由 `B20C05完成`（trace 901，ms=18071）验证——流式中用户气泡已在（`b20-shots/c05-01-user-bubble-streaming.png`），切任务再切回用户与助手 12 片正文都在、顺序不变（`c05-03-back-chat.png`）；判据 3/4 初测在刷新轮 r5（`B20C05刷新5`）复现同一段正文叠两遍（`b20-shots/c05-44-return-6.png`【01】..【06】后重接【01】..【12】；`c05-r5-samples.json` max count=2），诊断 `c05-dbg-r7b.json` 证 reload 后 init resumeInflight 已回灌当前会话（seq 4..17 local 0→17），resumeAllInflight 又含当前会话（runs=1）触发二次回灌，旧判据 `!truncated && first<=local+1` 因 afterSeq=0 的 truncated（首事件 seq=4>1）判不连续→重置游标重放 13 条 delta→同帧合并 flush add=676（2×338）；修复 `useChatHistory.ts` 连续性改 `local===0 || (first<=local+1 && lastSeq>=local)` 且 resumeAllInflight 跳过当前会话，先红后绿 2 例（ChatPanel.inflight.test.tsx「重挂载接回在途：回放窗口序号不从 1 起（truncated）→ 同轮正文只补一遍」「二次回灌：窗口 truncated 但本地游标落在窗口内 → 不整轮重建，已流出正文不丢」）；修复后复验 `B20C05刷新9`（trace 911，20:45:06.131→20:45:34.746 ms=28600，bot.log 20:45:12.541 bot_chat_rejected 证 reload 在在途期内）：`b20-shots/c05-62-fixed-back-chat-mid.png` 见【01】..【11】各一次、`c05-63-fixed-final.png` 见【01】..【16】各一次，`c05-fix2-samples.json` 73 样本 max count=1、含 2 样本 0，DB assistant 416 字 completed（trace 911）；判据 5 grep bot_history_save 在 startup/commands.rs 无命中、bot_chat.rs:424/335/459 三处现行落库口径命中（`artifacts/b20-greps-final.txt`）。步骤 4 刷新以 Web Inspector 控制台 location.reload() 执行（本环境 ⌘R 不触发重载）。

### ACC-C-06 · 在途流式可恢复：序号 + 回放缓冲 + 在途登记

- **SPEC**：2-27
- **层级**：L1+L2（L1 自动化 + L2 实机）
- **历史卡**：M19、M34（`docs/realmachine-mutation-test-2026-10-23.md`；M34 实为「MCP 面板资源行按 5s 轮询」，与本条只算间接相关，主体覆盖靠 M19）
- **前置**：应用已启动；机器人总开关已打开；模型可用；已有一个会话
- **步骤**：
  1. 发一条长回复的消息，等流式开始。
  2. 趁流式进行中刷新 webview（macOS：⌘R / 开发者工具 Reload），**不退出应用**。
  3. 回到该会话，等这一轮结束。
  4. 另起一轮：发消息 → 等流式开始 → ⌘Q 退出应用 → 重新启动 → 进同一会话。
- **判据**：
  1. 【可观测】步骤 2 刷新后回到会话：这轮的流式过程被补齐（能看到刷新前已流出的那部分正文，不是只剩最终态正文）。
  2. 【可观测】补齐出来的正文与刷新前流式出来的正文逐字一致，没有同一段重复出现两遍（实时与回放走同一批处理函数，不各说各话）。
  3. 【可观测】步骤 4（应用整体退出）后重启：该轮接不回，只看到最终态的半截正文——这是 SPEC 明写的边界，本卡判「边界成立」为通过，不按缺陷记。
  4. 【可核对】`grep -n "fn emit_recorded\|fn replay\|truncated" src-tauri/src/bot/stream_log.rs` 命中——统一盖章处、回放缓冲、游标过老如实报 `truncated` 三件都在。
  5. 【可核对】`grep -n "next_seq" src-tauri/src/bot/stream_log.rs` 命中——会话级 `seq` 单调递增、进程内跨轮次连续（客户端据此去重）。
- **证据**：截图（刷新前 / 刷新后同一段正文对比）+ 录屏
- **失败处置**：先分清「应用坏了」还是「卡片过期」——用 `grep -F "<事件名>" src-tauri/src` 确认事件名还在源码里（本卡无专属审计事件，改查 `grep -n "fn replay" src-tauri/src/bot/stream_log.rs`：回放入口不在 = 卡片过期）
- **缺口补验**：**2026-12-20 第十六批实机失败（判据 1 不成立，开总账 B-20；判据 2/3/4/5 通过；夹具在 backup-b16 保护下测后还原）**：① 判据 1 失败（r5，session `76d738e08b5649a5aefe2120fb6a3ab6`，trace 905）：发 12 片慢流消息，21:10:23 正在思考 11s、已出【01】..【05】（`c06-r5-before-reload.png`）→ 21:10:32 刷新 webview（落回首页）→ 21:10:40 点导航「聊天」回会话并每秒采样 DOM：21:10:41.89 采样 `on=111111111111`、`th=正在思考·第1轮29s`，证明回放缓冲曾把当时已出的 12 片全部补齐（`artifacts/c06-r5-timeline.txt`）；但 21:10:48 截图 `c06-r5-after-reload-A.png` 只见用户气泡 + 「回复中…（点右侧停止键或输入 /stop 可停止）」+ 红色停止键，助手气泡整块消失（无任何【01】..【12】）；21:11:27.77 终态采样 `on=111111111111 final=true len=5213` 才恢复。r4（session `d8d1c17477514492bb94dee71bf165ac`，trace 904，21:06:12 reload）同根因复现：21:06:24.97 DOM 仅【10】一次 +「正在思考 0s」（`c06-r4-dom-after-reload.txt`），终态 21:06:49.7 补齐 01..12（`c06-r4-dom-final.txt`）。根因：`src/components/ChatPanel/useChatHistory.ts:27` `FINAL_TEXT_WAIT_MS=10_000`；`:95-117` `loadFinalTextImpl` 在尾行 role=user 且等待超 10s 时直接 `setMessages(msgs)`（仅含 user 行），把 `:195-212` `resumeInflight` 挂上的流式回放气泡冲掉；`:300-304` 挂载时并发调用 `loadFinalText` 与 `resumeInflight`，reload 后约 10s（21:10:42.5 前后）触发清空。② 判据 2 通过：回放补齐期间逐字一致，终态 12/12 每片仅一次、无重复（`c06-r5-timeline.txt`）。③ 判据 3 边界成立（通过，r6，session `9f990d5a0bdd41929bb5aa927596ea23`，trace 906）：21:11:54 发慢流消息，21:12:06 仍在流式（`c06-r6-before-quit.png`）→ ⌘Q → `trace.complete trace_id=906 status=stopped ms=20050`、`app_exit_cleanup api_stopped=true … exec_stopped=1 exec_drained=true`；DB `bot_messages` assistant 存半截【01】..【09】+`⏹ 已停止`（105 字）；重启（PID 13118）后进同会话显示半截+已停止、无「回复中」/停止键、输入框非在途态，不可续（`c06-r6-after-restart.png`、`artifacts/c06-r6-step4.txt`）。④ 判据 4/5 通过：`src-tauri/src/bot/stream_log.rs` 命中 `emit_recorded`（:237）、`replay`（:290）、`truncated`（:83/:303）、`next_seq`（:91/:197）。⑤ 附注：刷新后落回首页、旧 invoke 重发被 ChatGuard 拒并记 `bot_chat_rejected`（无重复消息）与 Tauri callback id 提示属边界提示，不另开账；r5 采样器 `copy` 报 `frontend.js_error` 属取证脚本产物。证据：`docs/realmachine-c11-batch16-2026-12-20.md`、`~/smokedata-c11-1219/artifacts/c06-*`、`b16-shots/c06-*`。**2026-12-21 第十七批复验通过（B-20 已修 `a8ea4521`）**：B-20 根因 `useChatHistory.ts` 的 `FINAL_TEXT_WAIT_MS=10_000` 超时分支改为函数式更新——`prev` 尾条仍 streaming 则保留 `[...msgs, tail]`，不再用仅 user 行冲掉回放气泡，`ChatPanel.inflight.test.tsx` 补回归用例。判据 1/2 通过（r8，session `384ce09443d24b1198c38cf3681eb4d2`，trace 897）：流式中 `location.reload()` 后回到会话，挂载后约 21s（已越过 10s 超时点）仍见「正在思考 36s」+ 12 片全在，DOM 500ms 采样全程无空助手气泡，终态 12/12 逐片计数全 1、顺序正确无重复；判据 3 边界成立（r11，session `90f5bc72e2ab491f9e15e6b7c134e158`，trace 900，夹具披露：slow_text chunk_delay 临时改 1200ms 以在 2s drain 宽限内收尾）：系统菜单 Quit 后 `trace.complete status=stopped ms=7239`、`app_exit_cleanup exec_stopped=1 exec_drained=true`，DB 存半截【01】..【07】+「⏹ 已停止」，重启进同会话不可续；判据 4/5 通过（`stream_log.rs` 命中 `emit_recorded`:237、`replay`:290、`truncated`:83/303、`next_seq`:91/197）；观察项：r9/r10（2500ms 分片）退出恰落分片间隙时 2s drain 超时，exec_drained=false、trace 停 running，重启后系统置 stopped 并提示进程中断（仍属「应用整体退出接不回」边界，不按缺陷记）。证据：`docs/realmachine-c11-batch17-2026-12-21.md`、`~/smokedata-c11-1219/artifacts/c06-r8-samples.json`、`c06-r8-final.txt`、`c06-r11-quit.txt`、`b17-restore-verify.txt`、`b17-shots/c06-r8-*`、`c06-r11-after-restart.png`。

### ACC-C-07 · 跨入口跳聊天统一走 chat-focus-session

- **SPEC**：2-28
- **层级**：L2 实机
- **历史卡**：—（无：全库无实机卡）
- **前置**：应用已启动；机器人总开关已打开；至少有一个历史会话；有一张未完成的任务卡
- **步骤**：
  1. 点某个历史会话停留（让会话栏有「当前会话」高亮），记住它的标题。
  2. 回「任务」页，点一张任务卡上的 🤖 按钮。
  3. 切回「聊天」，看当前会话是谁。
  4. 按 ⌘K，在命令面板里搜一条历史会话的名字，回车。
  5. 托盘图标右键 → 「打开聊天」。
- **判据**：
  1. 【可观测】步骤 2：任务卡 🤖 之后主窗口切到聊天页，当前会话是这次执行新建的会话（会话栏高亮行是新的），不是步骤 1 停留的那个。
  2. 【可观测】步骤 4：⌘K 回车后切到聊天页，会话栏高亮落到被选中的那条会话上（该行带 `aria-current="page"` 与品牌色竖条）。
  3. 【可观测】步骤 5：托盘「打开聊天」后主窗口置顶并切到聊天页，但当前会话不变（空载荷只切视图，不动会话）。
  4. 【可核对】三个入口发的是同一事件名：`grep -rn "chat-focus-session" src/` 命中 `src/lib/botRun.ts`（空载荷 emit）、`src/components/SchedulePage/SchedulePage.tsx`（带 `sessionId` 的 emit）、`src/App.tsx`（监听 setView；另有 `jumpToSession` 带 `sessionId` 的 emit，命令面板入口现经它统一转发——`CommandPalette.tsx` 只在注释提到事件名，不再直接 emit；带 `sessionId` 的会话切换由 `useChatSessionActions.ts` 监听消费，见判据 5）。
  5. 【可核对】`grep -n "chat-focus-session" src/components/ChatPanel/useChatSessionActions.ts` 命中——带 `sessionId` 时由 ChatPanel 切会话。
  6. 【可审计】步骤 2 的 `<data_dir>/bot.log` 中出现 `execute_task`（origin: manual，含任务 id/title）与 `trace.start`（带 session_id 与 task_id）（检索命令：`grep -F "execute_task" "<data_dir>/bot.log" | tail -5`、`grep -F "trace.start" "<data_dir>/bot.log" | tail -5`）。注：原判据写的 `chat_execute.routed` 只在聊天消息经 intent 路由到批量执行时发出（`src-tauri/src/bot_chat/flow.rs:523`），任务卡 🤖 走 `bot_execute_task` → `exec.rs:413` 的 `execute_task` 审计，不经过它。
- **证据**：截图（每步切到的会话栏高亮行）+ `<data_dir>/bot.log` 片段
- **失败处置**：先分清「应用坏了」还是「卡片过期」——用 `grep -F "execute_task |" src-tauri/src/bot_chat/exec.rs` 确认审计行还在源码里（原 `chat_execute.routed` 属聊天批量执行路由，不适用于任务卡 🤖 路径）；命中但 bot.log 无 `execute_task`/`trace.start` = 应用侧回归，开缺陷单
- **缺口补验**：2026-12-20 第十三批实机回填（macOS arm64；本地 MockGW；夹具在 backup-b13 保护下测后还原，keyring.rs 临时补丁已回退）：步骤 1 停在历史会话「请严格按顺序调用工具并把每次返回文本原样」（last=88f98962…，aria=page）；步骤 2 任务页双击「冒烟作业：写一个空文件 m236-ok.txt 即可」打开浮层点「交给机器人」→ 新会话 3cb3d859b2aa452e81e5f0ac81803635「📋 任务：…」成为当前（last=3cb3d859…，非步骤 1 会话），DB bot_sessions 238→239 且新会话含 user「[任务卡执行]…」与 assistant「B13 C-07 任务执行完成：mock 已收到任务并返回结果。」；步骤 3 前台 Esc 关浮层后聊天页仍高亮新会话；步骤 4 ⌘K 搜 m261 verify7 过滤出唯一会话行，Return 后 last=80f72790d7c742b6b9fea51e4671ec98、该行 aria-current=page、品牌色竖条 2×28 rgb(95,111,148)、标题「当前会话：m261 verify7」；步骤 5 托盘「打开聊天」后视图由任务页切回聊天、当前会话保持 m261 verify7（详见 ACC-C-08）；bot.log 出现 execute_task origin=manual（id=33b3afd3…）+ trace.start（session_id=3cb3d859…、task_id=33b3afd3…、origin=manual）+ trace.complete，chat_execute.routed 全程 0 命中；判据 4 已按现码改写（命令面板经 App.jumpToSession 转发，CommandPalette.tsx 仅注释命中），判据 6 已按现码改写（execute_task + trace.start）。证据：`~/smokedata-c11-1219/artifacts/c07-*.json/txt`、`b13-c07-c08-greps.txt`、`c07-c08-results.txt`、`b13-shots/b13-06…11/14…17` 与 `docs/realmachine-c11-batch13-2026-12-20.md`。

### ACC-C-08 · 托盘菜单「打开主窗口 / 打开聊天 / 退出」

- **SPEC**：2-29
- **层级**：L2 实机
- **历史卡**：S20（`docs/realmachine-regression-test.md`；该卡实为「停止回显『已停 N 条』+ 本地提示不落库」，与本条只算间接相关）
- **前置**：应用已启动且主窗口可见；另开一个别的应用窗口盖在 wmessage 主窗口上（用来验「推到最顶层」）
- **步骤**：
  1. 点主窗口关闭键（应隐藏而非退出），确认主窗口消失但托盘图标还在、进程未退。
  2. 托盘图标右键 → 读菜单项。
  3. 点「打开聊天」。
  4. 再点一次「打开聊天」。
  5. 托盘右键 → 「退出」。
- **判据**：
  1. 【可观测】步骤 1：主窗口关闭后应用仍在运行（托盘图标在、进程未退），符合「关闭=隐藏、托盘常驻」。
  2. 【可观测】步骤 2：托盘右键菜单恰好三项——「打开主窗口」「打开聊天」「退出」，顺序一致，没有第四项。
  3. 【可观测】步骤 3：主窗口被推到最前（可见且盖在别的应用窗口之上），同时切到聊天页。
  4. 【可观测】步骤 4：再点「打开聊天」不叠出第二个窗口，窗口数不变。
  5. 【可观测】步骤 4：点「打开聊天」不切走当前会话（空载荷只切视图）。
  6. 【可核对】`grep -n "tray_open\|tray_chat" src-tauri/src/startup/services.rs` 三项菜单 id 齐全；`grep -n "bring_main_to_front" src-tauri/src/startup/services.rs` 在 `tray_chat` 分支被调用。
- **证据**：截图（托盘菜单展开态）+ 录屏（主窗口置顶瞬间）
- **失败处置**：先分清「应用坏了」还是「卡片过期」——用 `grep -F "<事件名>" src-tauri/src` 确认事件名还在源码里（本卡无专属审计事件，改查 `grep -n "tray_chat" src-tauri/src/startup/services.rs`：菜单项不在 = 卡片过期）
- **缺口补验**：2026-12-20 第十三批实机回填（macOS arm64；backup-b13 保护下测后还原；keyring.rs 临时补丁已回退）：前台点击主窗口红色关闭键后 w14 `is_on_screen=false`，进程 55148 存活、菜单栏托盘图标仍在（关闭=隐藏）；托盘右键菜单经 cliclick 真实右键打开（状态项 AX 帧 1499,3 36×24），System Events AX 读得恰好 3 项且顺序「打开主窗口 / 打开聊天 / 退出」全部 enabled=true，桌面截图留展开态；先点「打开主窗口」恢复窗口并切到任务页，另开文本编辑窗口（pid 56538，frame 500,120,1000,700）盖在 wmessage 上，托盘右键点「打开聊天」后前台进程=wmessage、窗口盖回文本编辑、视图由任务页切回聊天页、当前会话保持 m261 verify7（last=80f72790d7c742b6b9fea51e4671ec98；置顶以置顶前后桌面截图 + 前台进程=wmessage 取证，未录屏）；再次点「打开聊天」窗口列表仍只有 w14（window_id 6746）且当前会话不变；托盘右键点「退出」后 pgrep 无 wmessage、bot.log 11:10:54 app_exit_cleanup api_stopped=true、菜单栏托盘 W 图标消失（原图标区域非背景像素 0）；grep services.rs:151-153 tray_open/tray_chat/tray_quit 齐、:177 bring_main_to_front 在 tray_chat 分支。证据：`~/smokedata-c11-1219/artifacts/c08-tray-menu.txt`、`c08-step-log.txt`、`c07-c08-results.txt`、`b13-c07-c08-greps.txt`、`b13-shots/b13-12…19` 与 `docs/realmachine-c11-batch13-2026-12-20.md`。

### ACC-C-09 · 聊天区不再有「选任务模式」与任务引用块

- **SPEC**：2-30
- **层级**：L2 实机
- **历史卡**：—（无：全库无实机卡）
- **前置**：应用已启动；机器人总开关已打开；左导航可进聊天页
- **步骤**：
  1. 进「聊天」，逐个看三处：会话栏、消息区、输入卡（输入框 + 底部工具栏）。
  2. 在消息区单击一张被引用过的任务卡，看是否出现整卡选中态（🎯 徽标）。
  3. 在输入框上方与输入框内找有没有「选任务」开关 / 📌 引用标记 / 「当前选中任务」状态条。
  4. 打开右侧上下文栏（聊天头部右侧折叠钮）→ 「任务」工作面 → 点一条任务标题（这一步用来分清两侧口径，见判据 4）。
- **判据**：
  1. 【可观测】聊天页的会话栏、消息区、输入卡三处都没有任何「选任务模式」开关 / 「选任务」文案 / 🎯 整卡选中徽标。
  2. 【可观测】消息区里单击任务卡不出现选中态，也不出现 📌 引用标记（引用按钮自带的静态 Pin 图标属既有引用呈现，点击不新增）；没有「当前选中任务」这类状态条。
  3. 【可观测】输入卡（输入框及其上方）默认不出现任务引用芯片——只有用户在右侧上下文栏「任务」工作面显式点任务标题时才出现（见判据 4）。
  4. 【可观测】判据 3 的例外是有意保留的现行行为（SPEC §3「右侧上下文栏」）：点右侧栏「任务」工作面的任务标题，输入卡上方会出现一枚可移除的引用芯片。它不属于「选任务模式」——那要求用户先切模式再整卡选中；本卡只判负于「模式开关 + 整卡选中」这一形态。
  5. 【可核对】`grep -rn "选任务模式\|taskSelectMode" src/ src-tauri/src/` 无命中——该模式的前端入口与后端字段都已删净。
  6. 【可核对】`grep -rn "挂件" src/ src-tauri/src/` 只命中历史说明注释（源码 5 行：App.tsx:92/480、bot_artifacts.rs:5、notifications.rs:6、bot_chat/exec.rs:527，均说明挂件退役/弹窗下线；另有本地忽略快照 .mimosa 3 行），不命中任何 UI 文案、状态、组件或接口——挂件时代的选任务模式未复活。
- **证据**：截图（聊天页三处 + 右侧栏「任务」工作面）
- **失败处置**：先分清「应用坏了」还是「卡片过期」——用 `grep -F "<事件名>" src-tauri/src` 确认事件名还在源码里（本卡无审计事件，改查 `grep -rn "选任务模式" src/`：命中 = 卡片过期；无命中但机器上出现了 = 复活，判失败）
- **缺口补验**：2026-12-20 实机回填（macOS arm64；本地 MockGW；夹具在 backup-b11 保护下测后还原，keyring.rs 临时补丁已回退）：目标会话 5731840625924be49399ad1570450ca1（10 条消息、3 条助手消息带任务引用按钮）三处——会话栏/消息区/输入卡无「选任务模式」开关/「选任务」文案/🎯 整卡选中徽标/「当前选中任务」状态条，AX 查询「选任务」0 命中；单击消息区任务引用按钮前后截图字节一致（未新增选中态/引用标记，静态 Pin 图标不属新增）；输入卡默认无引用芯片，右侧「任务」工作面点「引用任务：M270 排期实验」后出现可移除芯片（aria-label 移除引用 M270 排期实验），点移除后消失；grep 选任务模式/taskSelectMode 0 命中，grep 挂件仅 5 行历史说明注释（+ .mimosa 快照 3 行，判据 6 已按现码口径改写）。证据：`~/smokedata-c11-1219/artifacts/c01-c09-greps.txt`、`artifacts/b11-shots/c09-01…04` 与 `docs/realmachine-c11-batch11-2026-12-20.md`。

### ACC-C-10 · 机器人总开关关闭时聊天页不给可用界面

- **SPEC**：2-31
- **层级**：L1+L2（L1 自动化 + L2 实机）
- **历史卡**：M32（`docs/realmachine-mutation-test-2026-10-23.md`；该卡实为「机器人总开关关闭时到点作业不再每 30s 空转一轮」，与本条只算间接相关）
- **前置**：应用已启动；机器人总开关当前是打开的（设置页 → 「机器人」能确认开关处于启用态）
- **步骤**：
  1. 设置页 → 「机器人」分区 → 关掉机器人总开关，回到主窗口。
  2. 点左导航「聊天」。
  3. 观察聊天页：会话栏有没有会话条目、消息区能不能发消息、模型回不回。
  4. 设置页 → 「机器人」分区 → 重新打开总开关，回到主窗口再点「聊天」。
- **判据**：
  1. 【可观测】开关关闭后进聊天页：**不出现可用的对外交互**——会话栏里没有任何会话条目（历史会话不加载）；输入框仍在但**禁用**（打不了字），发送与附件入口不可点，并有「机器人已关闭」类说明文案可见（草稿按会话落盘，应仍可辨认）。
  2. 【可观测】开关关闭期间不产生新的模型回复，也不新写历史：该会话在库里的条数不增（刷新后仍是原样）。
  3. 【可观测】步骤 4 重新打开开关后回到聊天页：历史会话与发送能力立刻恢复，无需重启应用（靠 `bot-changed` 广播驱动）。
  4. 【可核对】`grep -n "if (!enabled) return" src/components/ChatPanel/useChatHistory.ts` 命中——会话加载与历史恢复被 `enabled` 闸跳过。
  5. 【可核对】`grep -n "bot_get_enabled\|bot-changed" src/components/App/useAppStartup.ts` 命中——开关状态由 `bot_get_enabled` 读入、`bot-changed` 广播驱动。
  6. 【可核对】`grep -rn "require_bot_enabled" src-tauri/src/bot_chat/` 命中——后端对机器人入口有独立的启用闸，前端漏掉也不会真跑起一轮。
  7. 【可核对】`grep -n "botDisabled" src/components/ChatPanel/InputArea.tsx` 命中——输入卡禁用面（textarea disabled + 发送/附件键禁用 + 说明文案）由该 prop 驱动。
- **证据**：截图（开关关闭时的聊天页 + 打开后的聊天页）
- **失败处置**：先分清「应用坏了」还是「卡片过期」——用 `grep -F "<事件名>" src-tauri/src` 确认事件名还在源码里（本卡无专属审计事件；`config.active_switched` 是模型/厂商切换落盘事件，与机器人总开关不是同一条，不要用它的有无判本卡）
- **缺口补验**：**L1 已验（2026-11-25）**：开关关时会话不加载、输入卡禁用 + 占位与说明文案、发送与附件键禁用、会话列表容器仍在（ChatPanel.session.test.tsx 1 例）+ 后端 require_bot_enabled 与四处接线 grep 命中；**仍缺**：关闭期间库里条数不增、重新打开后立刻恢复无用例；实机开关关闭→打开整段未跑；「完全不渲染」判据已按 2026-11-22 拍板退役为「禁用+提示」口径（草稿可见性与「先打字后开开关」的流优先）。**2026-12-21 第二十批实机 PASS（发现并修复运行中关开关会话仍列出/可加载的缺陷 `54ed7959`）**：修复后冷态（启动时开关关）会话栏空「新建对话/还没有对话」（buttons=1、textLen=9）、输入禁用+占位「机器人已关闭，到设置页开启后才能对话」+说明文案「机器人已关闭：输入与发送不可用，到设置页「机器人设置」开启后恢复」、发送/附件 disabled，敲字/回车/发送无效且 DB 839/req 24/log 25033 不变（`c10-cold-disabled-dom.json`、`b20-shots/c10-01-fixed-cold-disabled.png`）；重开开关无需重启（PID 95462 未变）即恢复 130 会话与发送，`B20C10恢复` trace 912 ms=16 回复「B20C10 开关重开回复成功。」、DB 839→841（`c10-03-fixed-restored-reply.png`）；运行中关开关——旧构建 rail 仍列 130 条且可点开加载历史（`b20-shots/c10-00-old-defect-click-rail.png`）判应用缺陷（设置页叠层使主树不卸载），修复 useChatHistory.ts 在 enabled=false 时清空 sessions/messages（保留 sessionId 保草稿），先红后绿 1 例（ChatPanel.session.test.tsx「运行中关掉开关：已加载的会话条目与消息清空，草稿仍可辨认，重开即恢复」）；修复后运行中关开关 rail 空、消息清空、输入禁用但草稿 `B20C10草稿` 仍在、banner 可见、发送/附件禁用（`c10-live-off-fixed-dom.json`、`c10-05-fixed-live-off.png`），尝试输入/发送与 location.reload() 后 DB 841/req 25/log 25040 不变（`c10-06-fixed-reload-off-chat.png`）；再重开开关即时恢复（`c10-reenabled2-dom.json`：textarea enabled value=B20C10草稿、rail textLen 3401 buttons 261、send/attach enabled，`c10-08-fixed-reenabled2-chat.png`）。判据 4-7 grep 命中：useChatHistory.ts:136,269 `if (!enabled) return`、useAppStartup.ts:32,37 bot_get_enabled/bot-changed、bot_chat/flow.rs:7,293 require_bot_enabled、InputArea.tsx:47,49,81,136,151,301,312,363 botDisabled（`artifacts/b20-greps-final.txt`）；L1 另补「关闭期间不发会话/历史/发送/写库命令（库条数不增的 L1 侧证）」「重新打开开关：会话与历史立刻恢复加载，输入可用并能发送」2 例。口径注记：开关运行路径为 runtime/flags/bot-enabled.flag（开="1"、关=删文件），flags/bot-enabled.flag 为夹具遗留非运行路径已随 S0 还原清除；会话数 130 = is_subagent=0 用户会话（DB 246=130+116）。

### ACC-C-11 · 聊天页两栏布局：常驻会话栏 224px + 两行式条目

- **SPEC**：2-32
- **层级**：L1+L2（L1 自动化 + L2 实机）
- **历史卡**：M88、W11（`docs/realmachine-smoke-test-2026-10-25.md`；M88 实为「机器人气泡与用户气泡同一条限宽」，与本条只算间接相关）
- **前置**：应用已启动；机器人总开关已打开；会话里至少有 2 个会话（含一个 `updatedAt` 较早的）
- **步骤**：
  1. 进「聊天」，看左侧会话栏是否常驻。
  2. 截图量会话栏宽度（像素）与主内容区宽度。
  3. 看会话条目的行结构：第一行、第二行各有什么。
  4. 选中一个会话，看该行的底色 / 竖条 / 图标三重标记。
  5. 看会话栏底部。
  6. 点聊天头部的折叠钮收起会话栏，再展开；然后重开应用看状态是否保持。
- **判据**：
  1. 【可观测】会话栏常驻可见（默认展开），不是折叠成顶部药丸按钮或点击展开的下拉。
  2. 【可观测】会话栏宽度实测 224px（截图量取，允许 ±1px）。
  3. 【可观测】会话条目是两行式：第一行图标 + 会话标题，第二行相对时间；相对时间取值形如「刚刚 / N 分钟前 / N 小时前 / N 天前 / 超 7 天落日期」。
  4. 【可观测】当前会话条目同时带三重标记：nm-inset 底色、品牌色竖条、实心图标；该行 `aria-current="page"`。
  5. 【可观测】会话栏底部有会话计数（一个数字），不是空白。
  6. 【可观测】折叠钮只在聊天头部左侧一个（会话栏内没有第二个折叠入口）；收起后栏内控件消失、展开后恢复，状态存 localStorage `chat-rail-open`（重开应用仍是收起态）。
  7. 【可核对】`grep -n "SESSION_RAIL_W = 224" src/components/ChatPanel/chatLayout.ts` 命中（2026-11-25 更正：栏宽已收进 chatLayout 的常量 `SESSION_RAIL_W`，SessionRail 里不再有 `w-[224px]` 类名，照原文 grep 命中 0）；`grep -n "relativeTime" src/components/ChatPanel/SessionRail.tsx` 命中（相对时间落在第二行）。
- **证据**：截图（聊天页全貌 + 标尺标注会话栏宽度 + 当前会话行特写 + 收起态）
- **失败处置**：先分清「应用坏了」还是「卡片过期」——用 `grep -F "<事件名>" src-tauri/src` 确认事件名还在源码里（本卡无审计事件，改查 `grep -n "SESSION_RAIL_W = 224" src/components/ChatPanel/chatLayout.ts`：宽度被改 = 卡片过期）
- **缺口补验**：**L1 已验（2026-11-25）**：会话栏常驻与当前会话 aria-current、两侧栏宽度同源、栏宽与相对时间的两条 grep 命中；**仍缺**：实测 224px、两行式条目与相对时间形态、三重标记、栏底会话计数、chat-rail-open 跨进程保持均无用例；实机截图量宽与当前会话行特写未跑；2026-11-25 更正：栏宽已收进 chatLayout 的 SESSION_RAIL_W 常量，照旧命令 grep 命中 0。**2026-12-21 第二十批实机 PASS**：干净截图 2400×1600（2x）像素量测——会话栏左缘 2x x=416（logical 208）、border-r 2x x=862..863（logical 431..432）→ 224.0 logical px，主内容区 968px（x 208..1176 = 224+16+中栏 466.67+16+上下文栏 245.33；`b20-shots/c11-02-width-annotated.png`、`b20-c11-measure.txt`、`c11-layout-measure.json`）；两行式条目同屏五档 刚刚/5 分钟前/3 小时前/2 天前/2026-12-13（`c11-01-expanded.png`）；当前行 `B20C11 刚刚` aria-current=page + nm-inset 底色 rgb 219,223,230 + 品牌色竖条 rgb(95,111,148) + 实心图标 fill-current，其余行无（`c11-dom-1.json`、`b20-shots/c11-03-current-row.png` 特写）；栏底「共 130 个会话」（DB 246=130 is_subagent=0 + 116 subagent）；折叠钮仅聊天头部 1 个（展开态 rect 448,24,28×28，rail 内 0 个），收起后 railExists=false/ls="0"/无计数（`c11-04-collapsed.png`），展开恢复 ls="1"（`c11-dom-expanded-again.json`），以收起态退出重开点左导航聊天仍收起（`c11-dom-after-restart.json`、`c11-05-collapsed-after-restart.png`）；grep chatLayout.ts:41 SESSION_RAIL_W = 224、SessionRail.tsx:7,98 relativeTime 命中（`artifacts/b20-greps-final.txt`）；L1 ChatPanel.test.tsx 新增 3 例（两行式五档+栏底计数、三重标记+aria-current、常驻 224px+折叠钮仅头部一个+chat-rail-open 跨重挂载保持）。
