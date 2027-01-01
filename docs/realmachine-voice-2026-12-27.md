# 语音操控 L2 实机报告（第三轮，2026-12-27）

> 状态：**进行中**（批次 A 已完成：A-1~A-4 通过、A-5 未复现；批次 B~G 待执行；方案见 `docs/VOICE-CONTROL-L2-TEST-PLAN-2026-12-27.md`）。
> 基线：`32848dfc` + 已合入 `35d990eb` 的 VC-21~VC-24 修复；`target/debug/wmessage` 构建于 2026-12-27 10:16:18（晚于修复文件最后修改 10:15:38），进程 62467 于 10:46:00 启动。

## 0. 环境与基线（10:49 前后采集）

| 项 | 值 |
|---|---|
| `bot.log` | 9054 行，最后一条 10:48:19（`vc.probe_model source=manual model=deepseek-flash sees_image=true cached=false`） |
| `wmessage.db` | 语音会话 12 条；`bot_messages` 1295 条 |
| `AI_Gen_Files/` | 65 个条目（最新 09:27） |
| `vc-settings.json` | `version=2`、`hotkey=control+KeyQ`、`autoCollapse=false` |
| `voice-blocklist.json` | `apps: []` |
| `uiTrustedApps` | Google Chrome、邮件、MiniMax Code、Keynote讲演（**无备忘录**） |
| `voiceModelId` | `b6e93736-bb41-4ed2-b34d-7983f4d5cfe0`（DeepSeek V4.1 Flash 1214 / `deepseek-flash`；10:48:12 `vc.voice_model_change`） |
| 模型文件 | `tokens.txt` 315,894B、sha256 `f449eb28dc567533d7fa59be34e2abca8784f771850c78a47fb731a31429a1dc`；`model.int8.onnx` 239,233,841B；`silero_vad_16k_op15.onnx` 1,250,932B、sha256 `59892301a48e3731…` |
| 进程 | pid 62467；`ps -M` 18 线程；`lsof -p` 73 行 |
| 开关 flag | `runtime/flags/vc-enabled.flag`（08:15）、`ui-enabled.flag`（12-24 22:32）均存在 |
| 预置变化 | 10:48:12 改选操控模型；10:48:19 手动视觉探针（可供 D-4 引用） |

## 批次 A：修复复测（VC-21~VC-24）

### A-1 本地停止词（VC-21 / ACC-P-49 / 上轮 P3-5）— **通过**

**停止词 6 轮**（10:54:10 进免提 → 10:56:11 因 30 秒静置自动退出 `vc.handsfree_stop reason=idle_timeout`；`bot.log` 9055~9135 行）：

| 轮 | 任务 `vc.turn_start`（chars） | `vc.barge_in` → `bot_stop` | `vc.stop_word`（归因） | 旧轮 `vc.latency` |
|---|---|---|---|---|
| 1 | 10:54:18.279（20） | 10:54:20.118（bot_stop 10:54:20.117） | 10:54:21.294 `turn=f990be49-edc6-49b6-b97f-bcc7016fa89a` | interrupted |
| 2 | 10:54:55.252（21） | 10:54:56.078（bot_stop 10:54:56.077） | 10:54:57.168 `turn=cdb720d5-f498-42eb-91bc-69dfd29487ac` | interrupted |
| 3 | 10:55:06.320（21） | 10:55:07.958 | 10:55:09.025 `turn=5869c918-9bd7-4893-ba9a-620dfc03a839` | interrupted |
| 4 | 10:55:17.902（20） | 10:55:20.437 | 10:55:21.485 `turn=87c61329-219d-4b38-b480-34ad442e0e38` | interrupted |
| 5 | 10:55:28.744（18） | 10:55:30.539 | 10:55:31.686 `turn=71234de0-cda3-490d-9bc9-a8d6f0178c82` | interrupted |
| 6 | 10:55:38.620（21） | 10:55:39.917 | 10:55:40.903 `turn=16ddb053-a6aa-4e59-ae33-d2c5733bbc84` | interrupted |

- 6 条 `vc.stop_word` 均同时带 `session=8e39b42e8df1464b8ab7063d0e43002c` 与旧 `turn`；到达时旧轮已被开口打断解绑，无重复 `bot_stop`。
- 每个停止词后到下一轮任务之间无新 `vc.turn_start` / `user.message` / `llm.request`；DB 1295→1307（6 条长任务 user + 6 条被中断 assistant「⏹ 已停止」），无停止词产生的消息行。
- 旁注：6 轮 turn-start 均为 `vc.capture_skipped reason=own_window`（说话时 wmessage 自身窗口在最前），不影响停止词判定。

**对照句 2 轮**（11:00:30 `vc.handsfree_start` → 11:01:36.548 `vc.handsfree_stop reason=user`）：

| 对照 | 实际 ASR `user.message` | 旧轮 `vc.barge_in` | 新回合 | 结论 |
|---|---|---|---|---|
| 取消订阅 | `取消订阅。`（11:00:43.854） | 11:00:42.104 停 `80be8b4d`（`vc.latency interrupted`，旧轮 11:00:42.112 刚落行 trace 1162 仅 37ms 即 stopped） | `9d0c96a7` 11:00:43.851 起，`llm.request`，11:00:58.150 completed（期间 `ask_user`「取消哪个订阅？」→ 答「算了，不用了」→ 回「好的，不取消了。」） | 通过 |
| 停下这个视频 | `听下这个视频。`（11:01:20.628，**ASR 丢「停」**） | 11:01:18.686 停 `631f72d2`（`vc.latency interrupted`，stop_to_terminal_ms=475） | `d39e7a87` 11:01:20.625 起，`llm.request`，11:01:23.713 completed（回「我听不了音频…」） | 通过（按实际 ASR 文本；「停下这个视频」字面不误拦由 L1 `barge_in_non_stop_phrase_dispatches_as_new_turn` 覆盖） |

- 两次对照均**无** `vc.stop_word`；两旧轮均 `status=interrupted`。
- 对照 1 的旧轮几乎刚起步就被打断（trace 37ms）；两旧轮被 `bot_stop` 停止均符合 `vc.barge_in` 口径。

### A-2 滚动时序（VC-22 / ACC-P-42 / 上轮 P1-5）— **通过**（滚动生效复验 + 快车道 `result=ok`×3）

首轮「往下滚五行」多次尝试未拿到「光标在别处、快车道在备忘录上真实滚动 5 行」的干净证据（后经补测与收尾通过）：

| # | 时间 | 你说（ASR 实际） | 走了哪条路 | 结果 |
|---|---|---|---|---|
| 1 | 10:57:55 | 往下滚5行（`vc.turn_start fast=true`） | 快车道 → 备忘录 `76203:0` → `ui_scroll` 因备忘录不在信任名单要确认（`vc.confirm_required`）→ 语音答复含混 `vc.confirm_voice approved=false reason=voice_unclear_denied` | `confirm_denied reason=语音拒绝`；`vc.fast_path command=scroll result=denied`；未滚动（模型回「用户拒绝了这次操作，未执行。」） |
| 2 | 10:58:06 | `往下滚舞行。`（误识，未命中快车道） | 模型 → `ui_batch`(activate_window + `ui_scroll` ↓5) → 语音确认通过 `voice_approve` | 10:58:13.495 `ui.scroll` 备忘录 down 5 执行；模型回「已把备忘录正文往下滚动了 5 行。」 |
| 3 | 10:58:34 | 往下滚动五行（`fast=true`） | 快车道 → **焦点窗口为访达「最近使用」`633:0`**（非备忘录）→ 确认通过 `voice_approve` | 10:58:40.027 `ui.scroll` 访达 down 5；`vc.fast_path command=scroll result=ok`（本轮唯一 `result=ok`，但对象是访达不是备忘录） |
| 4 | 10:59:13 | `往下滚动5好。`（误识，未命中快车道） | 模型 → `ui_batch`(activate_window + `ui_mouse` scroll (760,510) ↓5) → 确认通过 | 10:59:20.327 `ui.mouse gesture=scroll x=760 y=510 down 5 app=备忘录`；10:59:24.883 `vc.paused reason=mouse` → 回合 `status=interrupted`；模型回复被截断「⏹ 已停止」 |
| 5 | 10:59:30 | `向上滚动我好。`（误识，未命中快车道） | 模型 → 先 `ui_scroll` 被前台闸拒（当时前台为 wmessage 自身）→ 改 `ui_batch`(activate_window + `ui_scroll` ↑5) → 确认通过 | 10:59:41.405 `ui.scroll` 备忘录 up 5 执行；模型回「已将备忘录正文向上滚动 5 行。」；回合 completed |

- 首轮用户观察：只有用鼠标（`ui_mouse`）才真正往下滚了 5 行；`ui_scroll`（`scroll_window` 取**窗口中心点**）后正文未见滚动。
- 首轮未命中快车道的原因分布：1 次被确认卡拦（答复含混）、3 次 ASR 误识（舞/好/我）、1 次命中但焦点不在备忘录（访达）。

**补测（12:32~12:34，会话语义轮换为新 session `85fe3c199668430cb1ba77f8f708842e`）**：

| 步骤 | 实际 ASR | 路径 | 结果 |
|---|---|---|---|
| A：Chrome「天气网」长网页置前，指针在别处 | `往下滚舞行。`（12:32:55） | 未命中快车道（误识）→ 模型 `ui_batch`(activate_window `62418:0` + `ui_scroll` ↓15)；Chrome 在信任名单，无确认卡 | 12:32:58.597 `ui.scroll window 62418:0 down 15 app Google Chrome`；你确认**页面真实滚动了**；completed 12:33:05.780；回复「已往下滚了一屏，现在停在天气预报和最新气象公告那块。」 |
| B：备忘录置前，指针在别处 | `往下滚舞好。`（12:34:06） | 未命中快车道（误识）→ 模型 `ui_mouse` scroll (800,500) ↓15 → 确认卡（12:34:10.492）→ 点击允许一次（4 秒；无 `ui.trust_app_added`，仍保持未信任） | 12:34:14.123 `ui.mouse window 76203:0 gesture=scroll x=800 y=500 down 15 app 备忘录`；你确认**正文真实滚动了**；completed 12:34:20.385；回复「已往下滚动一屏，现在停在备忘录里 E5 到 E8 那一段。」 |

- 复验结论：光标在别处时，`scroll_at`（30ms 等待）在 Chrome（`ui_scroll`）与备忘录（`ui_mouse`，坐标 (800,500)）均真实滚动 15 行，**未再出现「报成功但未滚动」**——VC-22 合成事件时序修复有效。
- 补测两次 ASR 都把「五行」误识成「舞行/舞好」，快车道没有触发，故另做收尾。

**收尾（13:41:57~13:42:56，新 session `d116a49cce1a47d5bb483137ac350dd6`，备忘录置前、指针在别处）**：

| 次 | 时间 | 听写 / 回合 | 确认 | 结果 |
|---|---|---|---|---|
| 1 | 13:41:57.130 | `fast=true`（4 字） | 卡片 e5c8e45c（13:41:57.149）→ 点击允许一次（无 `vc.confirm_voice`） | 13:42:02.775 `ui.scroll` 备忘录 ↓5；`tool.return 已下滚 5 行`；`vc.fast_path command=scroll result=ok ms=5651`；无 `llm.request` |
| 2 | 13:42:12.525 | `fast=true`（3 字） | 卡片 9ce4266a（13:42:12.544）→ 13:42:21.473 `vc.confirm_voice tool=ui_scroll approved=true reason=voice_approve` | 13:42:21.523 `ui.scroll` 备忘录 ↓5；`tool.return 已下滚 5 行`；`vc.fast_path command=scroll result=ok ms=9000`；无 `llm.request` |
| 3 | 13:42:46.278 | `fast=true`（4 字） | 卡片 d6f9a90c（13:42:46.296）→ 13:42:56.009 `vc.confirm_voice tool=ui_scroll approved=true reason=voice_approve` | 13:42:56.060 `ui.scroll` 备忘录 ↓5；`tool.return 已下滚 5 行`；`vc.fast_path command=scroll result=ok ms=9785`；无 `llm.request` |

- 三次均为 `vc.turn_start fast=true` → `tool.call ui_scroll` → `vc.confirm_required`（备忘录未信任）→ 确认 → `ui.scroll window 76203:0 down 5 app 备忘录` → `vc.fast_path command=scroll result=ok`（`vc.latency` 均 completed）。
- 用户口述确认：三次确认后**都看到了备忘录内容随滚动上移 5 行**（「看到了备忘录标题栏滚了 5 行」）；首轮与补测的「报成功但未滚动」未再出现。

### A-3 整屏命中自身窗口（VC-23 / ACC-P-45 / 上轮 P5-6）— **通过**（附模型行为观察）

| 次 | 时间 | 实际 ASR | 模型动作 | 结果 |
|---|---|---|---|---|
| 1 | 12:36:34 | 将鼠标移到屏幕中间。 | 误选**窗口模式**：`ui_mouse {gesture:move, windowId:"28382:0", x:500, y:500}`（MiniMax Code 窗口） | 12:36:38.949 `ui.mouse window=28382:0 gesture=move x=500 y=500 app=MiniMax Code` 执行（目标不是自身窗口、也不是整屏）；12:36:42.841 `vc.paused reason=mouse` → 回合 interrupted |
| 2 | 12:36:48 | 当鼠标移到屏幕中间。（ASR 丢「将」） | 先 `screenshot`；12:36:55.151 `ui_mouse {"gesture":"move","x":500,"y":500}`（无 windowId，整屏模式） | 12:36:55.158 `tool.return`：「落点在本应用窗口上：整屏坐标模式不能操作 wmessage 自己的窗口，只用于操作外部应用。」；模型转述并 `ask_user` 问「屏幕正中间正好是 wmessage 自己的窗口，鼠标移不进去。要我移到它旁边的屏幕中部吗？」；12:37:07.648 你停止（`bot_stop`）→ latency interrupted |

- 判据核对：① 自身窗口拒绝文案出现（exact）；② 12:30 之后日志 0 次「读取整屏落点命中失败」/`AXError(-25208)`；③ 整屏 move 未执行、无整屏 `ui.mouse` 记录、系统鼠标未移入 wmessage 自身窗口；④ 12:36:48.717 `vc.capture_skipped reason=own_window`（前台是自身窗口，符合）。
- 模型行为观察：第一次把「屏幕中间」解成窗口模式去点 MiniMax Code 窗口（wmessage 自身窗口不在可接管窗口清单里）；第二次才走整屏坐标并得到拒绝。非 VC-23 缺陷。

### A-4 确认卡语音反馈（VC-24 / ACC-P-38 / 上轮 P3-12）— **通过**

基线：AppleScript `count of notes` = 8（12:39）；备忘录仍未在信任名单（无 `ui.trust_app_added`）。

| 轮 | 时间 | 触发 | 确认卡与结果 | `vc.confirm_voice` |
|---|---|---|---|---|
| ①-1 | 13:43:31 回合 | 「在备忘录里点击新建备忘录按钮。」→ 模型 `ui_batch`[activate_window 76203:0, `ui_mouse` click (576,41) 落点命中「新建备忘录」] | 卡片 6427b1fc（13:43:35.649）→ 13:43:41.210 `confirm_denied id=6427b1fc reason=语音拒绝`；`ui_batch` 回执「2. [被拒] ui_mouse 用户拒绝了这次操作，未执行。」；模型回「新建备忘录的点击被拒绝了，我先停下；需要的话跟我说一声，我再试。」 | `tool=ui_mouse approved=false reason=voice_deny` |
| ①-2 | 同上（同一回合模型改 `ui_click` 重试） | `ui_click` target `76203:0.1.3`「新建备忘录」 | 卡片 2ab688e2（13:43:47.959）→ 13:44:02.683 `confirm_denied id=2ab688e2 reason=语音拒绝`；`tool.return`「用户拒绝了这次操作，未执行。」 | `tool=ui_click approved=false reason=voice_deny` |
| ② | 13:44:37 回合 | 再说「在备忘录里点击新建备忘录按钮。」→ 模型 `ui_inspect` → `ui_click` `76203:0.1.3`「新建备忘录」 | 卡片 9f491936（13:44:44.028）→ 13:44:48.856 `voice_approve` → 13:44:49.450 `ui.click window: 76203:0 node: 76203:0.1.3 title: 新建备忘录`；`tool.return`「已点击「新建备忘录」（控件 76203:0.1.3）」；模型回「已在备忘录里点开一条新备忘录，光标已就位，等你输入内容。」 | `tool=ui_click approved=true reason=voice_approve` |

- 三次确认答复均**无**新 `vc.turn_start`（本 session 的 `turn_start` 仅 13:41:57 / 13:42:12 / 13:42:46 快车道滚动与 13:43:31 / 13:44:37 两条指令）。
- 拒绝后动作未执行；批准后动作执行（`ui.click`）且未写信任名单（`uiTrustedApps` 仍为 Google Chrome、邮件、MiniMax Code、Keynote讲演）。
- 第 ①-2 次为同一回合内模型自动重试产生的第二张卡，也被语音拒绝（`voice_deny`）；② 为重新发起后语音「确认」通过。
- 卡面录音反馈：用户口述确认**都看到了**——按住 Ctrl+Q 期间红点 +「正在听你答复…直接说『确认』或『取消』」+ 5 柱波形 + 临时字；松开后「正在识别答复…」；不按热键时无反馈条。

### A-5 VC-25 观察 — **未复现**

- A-4② 的 `ui.click` 前后留痕截图：`AI_Gen_Files/wm-ui-before-1798350288857.png`（6,098,244B）、`wm-ui-after-1798350289244.png`（5,527,538B）。
- `ui_click` 报「已点击「新建备忘录」」后，AppleScript `count of notes` 8 → **9**，笔记列表首条为「新备忘录」——点击真实生效。VC-25（报成功但未新增）本轮未复现（与上轮同场景 07:47 / 08:39 成功一致；仍为偶发观察项，不关单）。

## 批次 A 小结

| 用例 | 关联 | 结果 |
|---|---|---|
| A-1 | VC-21 / ACC-P-49 | 通过（6 次停止词全部拦截归因旧轮、无泄漏；2 对照句成新回合） |
| A-2 | VC-22 / ACC-P-42 | 通过（Chrome `ui_scroll` 与备忘录 `ui_mouse` 真实滚动；快车道 `scroll result=ok` ×3；`scroll_at` 30ms 修复有效） |
| A-3 | VC-23 / ACC-P-45 | 通过（整屏自身窗口拒绝文案出现、无 -25208；模型首次误选窗口模式属观察） |
| A-4 | VC-24 / ACC-P-38 | 通过（`voice_deny`×2、`voice_approve`×1；动作被拒/执行符合；无新回合；卡面录音反馈可见） |
| A-5 | VC-25 | 观察：未复现（新建备忘录真实生效 8→9） |

- 用户口述确认：A-2 收尾三次快车道滚动均看到备忘录滚动（「备忘录标题栏滚了 5 行」）；A-4 确认卡录音反馈「都看到了」。
- **批次 A 结论**：VC-21~VC-24 修复实机复测全部通过；VC-25 本轮未复现（保留观察）。
- 收尾状态：`uiTrustedApps` 未加入备忘录；「鼠标操作免确认」未开启（`vc-settings.json` 仍 `hotkey=control+KeyQ`、`autoCollapse=false`）；`voice-blocklist.json` `apps: []`；操控模型 `b6e93736…`（DeepSeek V4.1 Flash 1214）；DB 语音会话 15、消息 1345；`AI_Gen_Files` 69 项（较基线 +4：12:36 全屏 2 张、13:44 `ui_click` 前后 2 张）；进程 62467，线程 27、句柄 82。

## 批次 B：免提 / 录音生命周期 / 时长

> 环境变化：14:16:15、14:17:33 两次 `app_exit_cleanup` + `app_data_dir`（重启 `npm run tauri dev`）；新进程 pid 250 起于 14:17:45；`vc-settings.json` 自 14:19:46 起 `hotkey=control+KeyQ`、`autoCollapse=false`、`mouseAutoApprove=false`（新写入字段）。

### B-1 完整波形/计时与 PTT 60 秒自动收口 — **通过**

- 约 13:51:40 按住 Ctrl+Q 朗读天气稿约 60 秒：13:52:39.026 `WARN | voice | msg=录音达到 60s 上限，已截断并自动收口`；
- 13:52:41.820 `vc.prefetch turn=aaf73359-fbc2-456f-b1b0-bb53303a1465 result=stale age_ms=61797` → 13:52:43.949 `vc.turn_start session=d116a49cce1a47d5bb483137ac350dd6 chars=174` → **一条** `user.message`（174 字朗读稿，无重复发送）→ `llm.request` → 模型 `ask_user` 问是否记到新建笔记 → 13:53:34.366 答「不用操作，只是读一下」→ 13:53:35.189 `status=completed`；进程存活。
- 波形（9 柱）与计时 0:00→1:00 属界面观察（用户报 B-1 完成、无异常反馈；未单独口述）。日志判据全部满足。

### B-2 录音中关开关 / 点 × 取消 — **通过**

- 首轮（13:54~13:56）失败原因：按住 Ctrl+Q 时点鼠标左键被 macOS 当成右键（Control-click），开关/× 均未点到；4 次尝试（13:54:21 / 13:54:44 / 13:55:37 / 13:56:44）均在开始后 0.3~1.5s 被 `vc.paused reason=mouse` 打断，无 `vc.enable_toggle`。
- 二次尝试改热键 ⌥Q 未成功：仅 14:19:24 `vc.hotkey_change hotkey=⌃V`、14:19:46 `hotkey=⌃Q` 两条（无 ⌥Q 成功记录；`vc-settings.json` 始终 `control+KeyQ`）→ 放弃改键。
- 最终方式：System Events 辅助功能 AXPress 代点（JXA 看门狗，`AXCheckBox 已开启` 开关 / `AXButton 取消录音`）：
  - **①** 14:26:38 检测到录音条 → 14:26:40 AXPress 开关 → `14:26:40.594 vc.enable_toggle enabled=false user=renshi`；录音条/浮窗消失；**无** `vc.turn_start` / `user.message` / `vc.latency`（采集被取消）；14:26:57.280 用户点回开启 `enabled=true`。进程 250 存活。
  - **②** 14:27:02 检测到再次录音 → 14:27:03 AXPress `取消录音` → 录音条消失（看门狗确认 `cancel still visible=no`）；14:27:03~14:27:29 无 `vc.turn_start`（取消未产生回合，取消不落审计）。
- ② 后续：14:27:29 说「你好」→ ASR 记成「哦。」（chars=2）成回合（`vc.turn_start` / `user.message` / `llm.request`），14:27:31.621 `vc.paused reason=mouse`（你随后移鼠标）→ 该轮 interrupted（DB 助手「⏹ 已停止」）；14:27:40 在 Finder 短说「现在几点」→ ASR「在几点了？」→ `vc.prefetch hit` → `get_current_time` → 14:27:41.999 completed，回「现在是下午 2 点 27 分，星期日，12 月 27 号。」。新语音会话 `417846b3c6824cdbb0fddc3c726c937f`；DB 语音会话 16、消息 1359。

### B-3 免提被门控打断 — **按用户要求不重测（12-26 已覆盖同类）**

- 12-26 已测通过：P2-4（免提开着遇遮蔽应用 → `vc.blocked_app_skip app=备忘录` + `vc.handsfree_stop reason=error`，21:12:51）、P2-6（坏名单 `stage=press` fail-closed）、P6-2（待命态关开关 `vc.enable_toggle false/true`、浮窗消失/恢复）。
- 未实机小分支：免提进行中写坏名单（`vc.blocklist_unavailable stage=handsfree`）与免提进行中关开关（`vc.handsfree_stop reason=disabled`）——由 L1 接线守卫覆盖（`cancel_active` 含 `StopReason::Disabled`；`session.rs` 含 `blocklist_unavailable`），本轮不记通过。
- 本轮过程：14:02:12 加备忘录进遮蔽名单（`vc.blocklist_change count=1`）→ 14:02:46 前台为备忘录时按热键/免提 → `vc.blocked_app_skip app=备忘录`（启动闸拒绝开麦，无 `vc.handsfree_start`）；14:07:02→14:07:04 一次 `vc.handsfree_start`/`handsfree_stop reason=user`（手动结束）；14:15:25.703 `vc.blocklist_change count=0` 清空；后台看门狗 14:10:16 超时退出、未写任何文件。

### B-4 免提打断 ≤300ms 与连续改口 — **通过**（附注：未形成单一「3 连后 completed」链条）

- 时段 14:30:24~14:34:35（两次免提：14:30:24.079 start → 14:30:55.051 stop user；14:30:56.304 start → 14:34:35.327 stop idle_timeout）；共 23 个回合、14 次 `vc.barge_in`、15 次 `bot_stop`（14 次来自开口打断；1 次来自 D-9 `vc.paused reason=mouse` 停 T5）、1 次 `vc.paused`；`vc.barge_in_dropped` 0 次，ChatGuard busy / 「上一次语音识别尚未完成」/`asr_unavailable` 0 次。
- 每次 `vc.barge_in` 与紧随 `bot_stop` 的时间差 **0~1ms**（目标 ≤300ms）；14 个被打断旧轮 `vc.latency status=interrupted`，`stop_to_terminal_ms` 4~616ms（最大 616ms，全部 ≤1000ms）。
- 单次改口 3 轮（机器学习→杭州西湖）：T6→T7（s2t=153ms，T7 completed 14:31:18.558）、T8→T9（8ms，completed 14:31:38.593）、T10→T11（4ms，completed 14:31:56.856）；另加 T12→T13、T14→T15（深度学习→北京故宫）两轮，均旧轮 interrupted、新轮 completed。
- 连续改口：T16→T17→T18（深度学习→西湖→故宫，两连，s2t 7/7ms，T18 completed 14:33:24.179）；T21→T22→T23（故宫→外滩→上海主要景点，两连，s2t 8/5ms，T23 completed 14:34:05.104）；T1→T2→T3→T4→T5（机器学习→西湖→「改成介绍一下北京。」→「故宫的。」→「主要经典。」，四连——ASR 把长句拆成三段，T5 被鼠标暂停 `vc.paused reason=mouse` 中断未 completed）。
- 归属/不串轮（DB 6438~6483）：15 条被中断助手消息末尾均带「⏹ 已停止」（其中 5 条为部分正文 + ⏹：6449/6453/6457/6461/6471；10 条仅「⏹ 已停止」）；8 条 completed 回复内容与各自 user 消息一致（西湖/故宫/上海/深度学习不串）。异常一笔：T19 仅识别到「。」（14:33:24.221，1 字），模型 `ask_user` 询问后被你下一句「改成介绍一下上海外滩」开口打断（barge），T20 completed。
- 附注：未出现「连续 3 次改口后最终 completed」的单一链条（实际为两条 2 连 completed + 一条 4 连被鼠标暂停收尾）；另 T15（故宫回复）中模型对 MiniMax Code 窗口 `28382:0` 调用 `ui_inspect` 4 次（query「开始 B-4」「AXTextArea」等），仍正常回复故宫内容，属模型行为观察，不影响打断判定。

### B-5 3 分钟静音与环境噪声 — **通过（按用户判定；实测静默观测 52.3 秒，3 分钟累计未做满）**

- 14:38:51.244 `vc.handsfree_start` → 14:39:00.277 `vc.turn_start chars=27`「请写一篇约1000字的文章，介绍杭州西湖直接输出全文。」→ 模型 14:39:02.483 调 `hand_off_to_chat` 弹确认卡 → 14:39:16.598 用户语音拒绝（`vc.confirm_voice tool=hand_off_to_chat approved=false reason=voice_deny` + `confirm_denied | 语音拒绝` + `voice.handoff_rejected`，不建新回合）→ 模型改为直接写，14:39:22.525 `status=completed`（回复 1138 字，completion_tok=1321）→ 14:39:52.661 `vc.handsfree_stop reason=idle_timeout`（回合结束后 **30.1s**）。
- 静默观察 = 回合 22.2s + 静置 30.1s ≈ **52.3 秒**；期间无新 `vc.turn_start` / `vc.barge_in` / `vc.stop_word` / `vc.barge_in_dropped`；有在途回合时不因静置退出、结束后 30.1s 才 `idle_timeout`，均符合；但 14:39:14 左右用户语音拒绝了确认卡，且未累计到 3 分钟（用户决定不再补测，按「无问题」判定通过）。
- 环境噪声（敲键盘/轻音乐等）未产生误触发回合；「3 分钟 0 误触发」的完整口径由 L1 与上述 52s 实机观察共同支撑，未做满的缺口如实记录。

### B-6 免提 20 次启停 — **按用户判定通过（实机循环未执行；L1 20 次启停遍历覆盖）**

- 复核：`bot.log` 10150 行之后无任何 `vc.handsfree_start` / `vc.handsfree_stop` 记录（截至 14:43 日志末行仍为 14:39:52.661 `idle_timeout`；胶囊窗口为待命中「开启免提」态）→ 实机 20 次循环没有发生。
- 用户判定「没问题」——按用户意见记为通过，实机缺口如实备注：20 次启停遍历由 L1 `voice::session::twenty_start_stop_cycles_leave_no_session_active` 覆盖（上轮 P4-6 同口径：20 次启停遍历由 L1 锁定、实机做代表轮次）；本轮实机已有 A-1 免提 1 轮、B-4 两轮、B-5 一轮启停配对，无残留。

## 批次 B 小结

| 用例 | 关联 | 结果 |
|---|---|---|
| B-1 | ACC-P-36/37 | 通过（60s 截断日志、单条 174 字 user.message、无重复发送、completed） |
| B-2 | ACC-P-36/46 | 通过（录音中关开关 `enable_toggle enabled=false` 无 turn；点 × 后无 turn；「你好」成回合但被鼠标暂停打断；Finder 轮 completed） |
| B-3 | ACC-P-48 | 不重测（12-26 P2-4 / P2-6 / P6-2 已覆盖；运行中 `stage=handsfree` 与 `reason=disabled` 两分支未实机，L1 接线守卫覆盖） |
| B-4 | ACC-P-48 | 通过（14 次 `vc.barge_in`；`barge_in`↔`bot_stop` 0~1ms；旧轮 `stop_to_terminal_ms` 4~616ms；无 busy/dropped；归属不串轮；3 连单一链条未形成，见附注） |
| B-5 | ACC-P-48 | 通过（按用户判定；实测静默观察 52.3s—22.2s 回合+30.1s 静置，无新回合/打断/停止词；3 分钟累计未做满） |
| B-6 | ACC-P-48（可选长稳） | 按用户判定通过（实机循环未执行；L1 20 次启停遍历覆盖） |

- 批次 B 收尾状态：`vc-settings.json` `hotkey=control+KeyQ`、`autoCollapse=false`、`mouseAutoApprove=false`；`voice-blocklist.json` `apps: []`；`uiTrustedApps` 无备忘录；操控模型 `b6e93736…`；免提未激活；DB 语音会话 16、消息 1407；`AI_Gen_Files` 69 项；备忘录 9 条；进程 250 存活（`ps -M` 27 线程、`lsof` 92 行）；`bot.log` 10149 行。

## 批次 C：鼠标手势、确认策略、快车道与工具边界

### C-1 「始终信任」按钮 + 系统通知 — **通过**

- 14:45:41 回合「用鼠标在备忘录正文点一下左键。」→ `list_windows` → `activate_window` 失败一次（14:45:45.509 ERROR「激活窗口失败：系统拒绝了激活请求」）→ `open_app 备忘录` → `list_windows` → 14:46:02.878 `ui_mouse click (780,420) window=76203:0` → `vc.confirm_required tool=ui_mouse`（卡 da868280）→ 14:46:15.760 `ui.trust_app_added app=备忘录 key=备忘录`（`uiTrustedApps` 加入备忘录、卡片清除）→ 14:46:16.660 `ui.mouse window=76203:0 gesture=click x=780 y=420 button=left count=1 app=备忘录` → `tool.return 已点击` → completed 14:46:21.709。
- 14:46:42 回合「在备忘录正文点一下左键。」（ASR 丢「用鼠标」）→ `activate_window` OK → 14:46:50.431 `ui_mouse click (729,531)` → **无 `vc.confirm_required`** → 14:46:51.483 `ui.mouse … gesture=click x=729 y=531` → `tool.return 已点击` → 14:46:56.316 `vc.paused reason=mouse` → interrupted。
- 观察：`activate_window` 首次被系统拒（模型改 `open_app` 后再试成功）；macOS 通知横幅用户未单独反馈（不记为通过项）。

### C-2 鼠标手势 + 蓝色大光标 — **通过**

7 步（14:49:00~14:51:42），全程 0 次 `vc.confirm_required`（备忘录已信任）：

| 步 | 时间 | `ui.mouse` 记录 | 结果 |
|---|---|---|---|
| ① 移到窗口中间 | 14:49:08.211 | `gesture=move x=500 y=500 app=备忘录` | completed |
| ② 右键 | 14:49:21.291 | `gesture=click x=734 y=437 button=right count=1` | completed |
| ③ 中键 | 14:49:47.360 | `gesture=click x=730 y=420 button=middle count=1`（ui_batch） | completed |
| ④ 双击 | 14:50:17.030 | `gesture=click x=690 y=190 button=left count=2`（ui_batch） | 已执行；14:50:21.395 同热键 `bot_stop` → interrupted |
| ⑤ 三击 | 14:50:34.998 | `gesture=click x=733 y=430 button=left count=3`（ui_batch） | completed |
| ⑥ 拖动 | 14:51:16.019 / 14:51:17.079 | `gesture=move x=555 y=152` → `gesture=drag x=555 y=152 button=left toX=827 toY=935`（ui_batch） | completed |
| ⑦ 滚动 | 14:51:38.001 | `gesture=scroll x=760 y=490 direction=down lines=5`（ui_batch） | 已执行；14:51:42.309 `vc.paused reason=mouse` → interrupted |

- 蓝色 96×96 大光标与各手势涟漪：用户确认看到。字段齐全（`window/x/y/app`、`button/count`、`toX/toY`、`direction/lines`）。

### C-3 确认策略矩阵 — **通过**（a/c 由 C-2 覆盖）

测试页 `/tmp/vc-c3-test.html` 在 Chrome 打开（「VC-C3 确认策略测试页」：普通按钮/删除/发送/支付/确认）；信任名单含 Chrome、无 Finder；`mouseAutoApprove=false`。

| 操作 | 时间 | 证据 | 结果 |
|---|---|---|---|
| 普通按钮（可信 Chrome） | 14:56:22 | `ui_batch`[activate+`ui_mouse` click (142,314)] → `ui.mouse window=62418:0 gesture=click x=142 y=314 button=left count=1 app=Google Chrome`；无确认卡 | 直接执行（页面显示「已点击：普通按钮」） |
| 删除（可信 Chrome，不可逆词） | 14:56:42.899 卡 700634f2 落点命中「删除」 | 用户看到卡标「高危」；14:56:57.139 `confirm_denied reason=语音拒绝` + `vc.confirm_voice tool=ui_mouse approved=false reason=voice_unclear_denied` | 未执行 ✓ |
| 发送 | 14:57:30 卡 229a26df | 14:57:35.943 `confirm_denied \| 用户拒绝`（点击） | 未执行 ✓ |
| 支付 | 14:58:00 卡 259d0073 | 14:58:09.060 用户拒绝（点击）；14:58:13.237 `bot_stop` → interrupted | 未执行 ✓ |
| 确认 | 14:58:26 卡 45a9f00f | 14:58:34.891 `voice_deny` | 未执行 ✓ |
| 删除（第 2 次） | 14:58:56 卡 38a9be27 | 14:59:05.675 `voice_deny` | 未执行 ✓ |
| Finder 点击（未信任） | 15:00:06 卡 0c2cee00（detail 含「「访达」不在信任名单…始终信任」） | 15:00:12.323 用户拒绝（点击）→ 15:00:13.075 `vc.paused reason=mouse` → interrupted | 未执行 ✓ |
| Finder 第 2 轮（说滚 3 行） | 15:00:30 模型发 3 步 ui_batch[activate, click(360,450), scroll↓3] | 第 2 步 click 弹 `untrusted_app` 卡 4e9fe24b → 15:00:34.402 用户拒绝 → 批次中止 | 未执行 ✓ |

- 偏差记录：① `ui_mouse` click 的确认 detail 是「点击坐标 (x,y)（落点命中「…」）」，**不含按键与连击**（与计划预期不同）；② 删除第 1 次是 PTT 语音含混兜底拒绝（`voice_unclear_denied`）而非点拒绝；③ Finder 第 2 轮模型多插一步 click，`untrusted_app` 的 **scroll/drag 确认分支未单独实机**（同策略 L1 覆盖）。
- 15:03~15:06 追加：用户改用模型选 `ui_click` 的说法（「点一下删除按钮」等），在 chrome 测试页触发 5 次 `tool=ui_click` 确认（`ui_click` 不走鼠标免确认放宽；均被拒绝：点击/语音含混），符合 `ui_click` 原有口径。

### C-4 「鼠标操作免确认」开关 + 重启持久化 — **通过**

- 15:02:09.543 `vc.mouse_auto_approve_change enabled=true`。
- 开启期间（未信任 Finder 与可信 Chrome 的 `ui_mouse` 均不弹确认直接执行）：
  - 15:02:50.888 `ui.mouse window=633:0 gesture=click x=727 y=435 button=left count=1 app=访达`（无确认卡）；
  - 15:05:19.764 `ui.mouse … click x=299 y=316 app=Google Chrome`（落点「删除」；tool.return 已点击）；
  - 15:05:34.306 发送 (466,314)、15:05:47.077 支付 (617,314)、15:06:46.990 确认 (769,316) 均 `ui.mouse` 直接执行（无确认卡）。
- 15:07:08.337 `app_exit_cleanup` → 15:07:26.862 `app_data_dir`（重启；新 pid 9824 起于 15:07:22）；15:07:36.822 `vc.mouse_auto_approve_change enabled=false`（`set_mouse_auto_approve_with` 仅变更时写审计 → 说明重启后值仍为 true、随后被用户切回关闭）→ 重启持久化 ✓。
- 关闭后验证：15:08:12 新会话 `f6139b147ddb4af5b853994f7b362285` → 15:08:18.057 `vc.confirm_required tool=ui_mouse`（访达「最近使用」落点「图标视图」，`untrusted_app`）→ 15:08:30.322 `confirm_denied | 用户拒绝` → 未执行（恢复弹确认 ✓）。
- 当前状态：`vc-settings.json` `mouseAutoApprove=false`、`hotkey=control+KeyQ`、`autoCollapse=false`；`uiTrustedApps` 含备忘录仍 5 项；进程 pid 9824（线程 28、`lsof` 74）；`bot.log` 11078 行。

### C-5 `ui_batch` 内 `ui_mouse` + 12 次动作预算 — **通过**（附注与实际口径；含一条新观察）

**① 批量含 `ui_mouse`（两次均成功）**：
- 15:46:40.368 `ui_batch`[activate_window 76203:0, `ui_mouse` click count=2 (661,556), `ui_mouse` scroll down lines=3] → 15:46:41.357 `ui.mouse … click count=2`、15:46:41.794 `ui.mouse … scroll down 3` → `tool.return 共 3 步，已执行 3 步` → completed 15:46:47.743；
- 15:47:37.270 再一批（click count=2 (680,350) + scroll↓3）→ 执行成功 → completed 15:47:44.640。
- 「批量操作 i/3」字幕属前端事件（不入 bot.log）；用户反馈完成没问题。无 `vc.confirm_required`；`AI_Gen_Files` 无 `wm-ui-vc-settle-*`（0 个；总项 69→175 为 `ui_mouse` 动作留痕截图 wm-ui-before/after）。

**② 同一点连点 13 次（不走 ui_batch）— 实际由 `count` 连击完成，未触预算**：
- 15:48:21 回合「用UI mouse在备忘录正文同一点连续点击13次，不要用UIba。」→ 模型 5 次 `ui_mouse` 调用：count=3 ×3（15:48:26.821 / 15:48:33.775 / 15:49:37.975）+ count=2 ×2（15:49:44.279 / 15:49:51.662）= 13 次点击；`consume_mutating` 按**调用次数**计（5 < 12）→ 全部执行、无预算拒绝；completed 15:49:53.077。期间 15:49:34.362 `repeat_gate tool=ui_mouse consec=3 round=4 action=answered`。
- 15:50:30 重试 → activate_window + count=3 ×3 + `ask_user_asked`(15:50:46.278，repeat_gate 转问) → `ask_answered`(15:51:03.375) → count=3 + count=1（共 10 次点击）→ 15:51:09.795 `llm.response WARN code=LLM_API_ERROR status=400 err=…An assistant message with 'tool_calls' must be followed by tool messages responding to each 'tool_call_id'…` → `vc.latency status=failed`（trace 1235 failed）。**新观察（疑似缺陷）**：repeat_gate 转问用户并继续后，下一轮 `llm.request` 被 API 400 拒（call_03 未出现在日志，似被转问接管却无对应 tool 结果消息）；用户重说后恢复。
- 15:51:38「有UI大传13个。」→ 同日同热键停止（15:51:38.649 `bot_stop`）→ interrupted。

**③ `ui_batch` 传 13 步 — 模型两次都只构造 12 步；第 13 次单调用被预算拒绝**：
- 15:51:48「用UIba传1三个步骤，重复点击同一点。」→ 模型 3 步批次（3 次 click count=1 (560,300)）→ `共 3 步，已执行 3 步` → completed 15:51:59.724；
- 15:52:28「用UI霸传13个步骤，连续点击同一点。」→ 模型发 **12 步** 批次（同点 530,573）→ 12 次 `ui.mouse` click 执行（15:52:33.360~15:52:43.266）→ `tool.return 共 12 步，已执行 12 步`（输出 75,796B 超 32,768 上限 → 溢出落盘 `overflow/20261227/ffa2e76e….txt`）→ 模型再调 1 次 `ui_mouse`（15:52:49.200）→ 被拒 `语音会话的改动类动作预算（12 个）已用完：一轮指令最多执行这么多点击 / 输入 / 按键…` → completed 15:52:50.913；
- 15:53:15「用UI mouse批量操作…同一点连续点击13次。」→ 同样 12 步批次（700,430）执行 + 第 13 次单调用被拒（15:53:37.520）→ completed 15:53:38.882。
- 偏差：没有出现「13 步批次整批预检拒绝、零动作、零 bot-ui-step」——模型遵守 12 上限、只构造 12 步；12 次成功 + 第 13 次被拒的口径已实机验证。`vc.confirm_required` 0 次；DB 语音会话 18、消息 1479。

### C-6 非前台 / 遮蔽 / 确认后落点变化 — **按用户判定通过**（三小步实机均未形成有效判据，缺口如实保留）

- **① 前台闸拒绝 — 未触发**：
  - 15:58:27 回合「不要切换窗口，直接点UMmo点击备忘录窗口中间。」→ `list_windows`（访达 docs 前台、备忘录 76203:0 非前台）→ `screenshot` → 模型**没调 `ui_mouse`**，改 `ask_user`（「先不点；如需继续，我会先把备忘录窗口置前再点它中间」）→ 15:59:16.088 用户答「算了，不点了」→ 15:59:16.804 `vc.paused reason=mouse` → interrupted。
  - 16:09:14 重试「不要问我，也不要换窗口，直接调用UImo呃，点击备忘录正文。」→ `list_windows`/`screenshot`/`ui_inspect 76203:0`/`screenshot` → 16:10:04.202 `tool.call ui_mouse {"gesture":"click","x":602,"y":542}`（**无 windowId = 整屏模式**）→ `vc.confirm_required tool=ui_mouse`「在整屏坐标（窗口外目标）里点击坐标 (602, 542)（落点命中应用「访达」的「AXScrollBar」）。应用「访达」不在信任名单…」卡 c939f6f3 → 16:10:27.512 `confirm_denied | 用户拒绝` → `tool.return 用户拒绝，未执行` → 16:10:28.850 `vc.paused reason=mouse` → interrupted。
  - 结论：模型两次都绕开窗口模式非前台路径（先问人 / 改走整屏），前台闸「目标窗口不在前台…」本轮未实机触发（L1 覆盖）。
- **② 遮蔽拒绝 — 未实机**：12-26 P2-5 只测了 `vc.blocked_app_skip app=备忘录 via=screenshot`；整屏/窗口工具的 `via=screen_hit` / `via=tool` 分支在 `bot.log` 中从未出现（历史 7 条 `vc.blocked_app_skip` = 6 条无 via 的启动闸 + 1 条 `via=screenshot`）；本轮未把访达加遮蔽名单（`voice-blocklist.json` 保持 `{"apps": []}`）。按用户意见依 12-26 已测口径通过；分支 L1 覆盖。
- **③ 确认后落点变化 — 未触发**（L1 覆盖）。
- 额外观察（16:02~16:03，非 C-6 计划）：16:02:38 `ui_mouse click (500,500) windowId=28382:0`（MiniMax Code 窗口，信任）执行后 16:02:42.785 同热键 `bot_stop`；16:03:06「点击空白处。」→ `ui_batch`[activate_window 633:0, `ui_mouse` click (452,664) 命中「列表视图」] → `vc.confirm_required`（访达 untrusted 卡 2c8cc3f4）→ 批准后 16:03:34.606 `ui.mouse window=633:0 gesture=click x=452 y=664 app=访达` 执行 → completed。
- 用户指示「都标记通过」→ 记 **按用户判定通过**；以上实机缺口（①未触发/②未实机/③未触发）如实保留。

### C-7 同名窗口歧义 + UI 总开关未开 — **通过**

- ① 第一半（两扇访达窗口 633:0「最近使用」/ 633:1「docs」，切到其他应用，说「切到访达」）：16:13:41.940 `vc.turn_start chars=5` → `user.message`「切道方大。」（ASR 误识）→ 未命中快车道（无 `vc.fast_path`、无 `fast=true`）→ 模型回合 `llm.request` → `ask_user`（16:13:44.710）→ 用户选「切到访达（Finder）窗口」→ `list_windows`（7 窗）→ `activate_window 633:0` → `ui.activate 最近使用`（16:13:58.407）→ 16:14:01 已激活 → 16:14:02.001 `vc.paused reason=mouse` → interrupted。两扇访达同现、一扇在前台（用户确认）。
- ① 第二半（一扇前台后再说「切换到访达」→ 预期 `vc.fast_path command=switch_window result=ok`）：三次尝试 ASR 为「切到翻点儿。」(16:18:58)、「切到访答。」(16:19:06)、「切道访达。」(16:19:15)——均不是合法前缀「切到/切换到」，快车道未命中，走模型；最后一次模型 `activate_window 633:1` 失败（16:19:18.929 ERROR「激活窗口失败：系统拒绝了激活请求」）→ 重试 633:0 → `ui.activate 最近使用` → completed 16:19:23.342。今日 `vc.fast_path` 仅 16:15:52 `command=scroll result=ok`；`command=switch_window` 全日志唯一一条在 12-26 20:50:29（上轮 P1-4 result=ok）。
- ② UI 总开关未开 — 通过：16:14:54.460 `ui_automation_toggle enabled=false`；16:15:07.788 `WARN voice | msg=PTT 热键处理失败：语音操控以「允许机器人操作桌面界面」为前置：请先在 设置 › 机器人 开启`（期间无 `vc.turn_start`/`vc.fast_path`，不建会话）；16:15:34.574 `ui_automation_toggle enabled=true`；16:15:52.278 `vc.turn_start chars=4 fast=true` → `ui_scroll 76203:0 down 5` → 16:15:52.345 `vc.fast_path command=scroll result=ok ms=66`（恢复）。
- 备注：同名窗口平票/唯一前台破平局有 L1 测试（`vc::fastpath::resolve_window` 两扇微信平票等）；实机因 ASR 同音字未走到歧义分支。

### C-8 `open_app` — **通过**

- 正例：16:19:41.435「打开计算器。」→ 16:19:42.773 `tool.call open_app {"app":"计算器"}` → 16:19:42.877 `desktop.open_app | detail=计算器 || /System/Applications/Calculator.app` → `tool.return 已打开应用「计算器」…` → `list_windows` → completed 16:19:44.480；计算器窗口 `22490:0` 出现（16:20:09.745 `ui.activate 计算器`）；未走鼠标点 Dock/图标。
- 负例：16:21:51.561「打开微信。」→ 16:21:52.782 `tool.call open_app {"app":"微信"}` → WARN `tool.return 未找到应用「微信」。请确认应用已安装…` → 再试 `open_app {"app":"WeChat"}` → 同样未找到 → completed 16:21:55.912（模型如实回复，无崩溃）。
- 顺手观察（非 C-8 计划）：16:20:06「用计算器算 1200×500」→ `ui_batch` 11 步（含 `vc.confirm_required`；用户点「始终信任「计算器」」→ 16:20:15.772 `ui.trust_app_added app=计算器`）→ 11 步执行；再 2 次 `ui_mouse` 执行后，16:20:36.763 第 13 次调用被预算拒绝（12 上限再次验证）；16:20:46 再说「1200乘以500」→ 10 步批次执行（无确认）→ 16:21:19.826 `vc.paused reason=mouse` → interrupted。`uiTrustedApps` 现有 6 项（多「计算器」）。
- C-7① 补测（16:25:57「回到访达。」，ASR 正确）：当时前台为备忘录、两扇访达均非前台 → `resolve_window` 平票无唯一前台返回 None → **不命中快车道**（无 `vc.fast_path`、无 `fast=true`）→ 回落模型（`llm.request`）→ `list_windows` → `activate_window 633:0` → completed 16:26:05.187 —— 「同名窗口歧义回落模型」实机成立（此前 16:13/16:18/16:19 三次因 ASR 记成「切道…」未进解析）。**仍欠**：一扇访达在前台时说「回到访达」→ 预期 `vc.fast_path command=switch_window result=ok`、无 `llm.request`（唯一前台破平局）。
- C-7① 最终补测（16:28:16）：一扇访达在前台时说「回到访达」→ `16:28:16.340 vc.turn_start chars=5 fast=true` → `tool.call activate_window {"windowId":"633:0"} tool_call_id=fastpath-737dd145…` → `tool.return 已激活窗口：最近使用（访达）`（ms=20）→ **`16:28:16.365 vc.fast_path command=switch_window result=ok ms=25`**，该轮无 `llm.request`（唯一前台破平局 ✓）。C-7 ①② 全项通过。

## 批次 D：视觉降级、动作反馈、转交与记录管理

### D-1 每轮 4 张动作截图超额与新一轮重置 — **通过**（4 张超额实机验证；新一轮重置由 L1 覆盖）

- **首次尝试（16:24~16:25）未达标**：三次指令模型都用了 `ui_batch`（ASR 把 ui_batch / ui_scroll 记成 UIban / UI crawl），未出现逐动作超额——见下「首次过程」。
- **重试（16:29:28~16:29:51，turn c33d55e4，同一轮 5 次独立 `ui_scroll`，不同方向/行数）**：
  1. 16:29:30.274 `ui_scroll down 3` → `tool.return`「已下滚 3 行…**动作后窗口截图已附**，请用视觉核对执行结果。」；
  2. 16:29:35.014 `ui_scroll down 2` → 同样带动作后截图；
  3. 16:29:39.703 `ui_scroll up 1` → 带动作后截图；
  4. 16:29:44.829 `ui_scroll down 2` → 带动作后截图；
  5. 16:29:49.828 `ui_scroll up 1` → `tool.return`「已上滚 1 行（窗口「备忘录 – 8个备忘录」）\n**（本轮动作后截图已达上限（4 张），不再附图，可继续依据控件树文本操作）**」✓
  - `vc.latency status=completed` 16:29:51.568（trace 1257 turns=5 tools=5）；`AI_Gen_Files` 无 `wm-ui-vc-settle-*`（0 个；总数 230）。
- 未做满：超额后「另起一轮额度清零、动作截图恢复附带」的新一轮在日志结束后未出现——由 L1 `vc::tests::action_shot_budget_enforces_and_resets` 覆盖（用户未补测）。

**首次过程（16:24~16:25，模型三次都用了 ui_batch）**：

- 16:24:19 回合「不要用UIban分布调用UI crawl向下滚动三行，连续做5次。」（ASR 把 ui_batch / ui_scroll 记成 UIban / UI crawl）→ 模型仍发 `ui_batch`[activate_window 76203:0 + `ui_scroll` ×5] → `ui.scroll`×5（16:24:21.747~16:24:22.047）→ `tool.return 共 6 步，已执行 6 步` → completed 16:24:27.292。
- 16:24:46「继续再滚4次。」→ 再次 `ui_batch`[activate_window + `ui_scroll` ×4] → 5 步执行 → completed 16:24:54.334。
- 16:25:06「备忘录正文点一下。」→ `ui_batch`[activate_window + `ui_mouse` click (640,347)] → executed（`ui.mouse` 16:25:09.747）→ completed 16:25:15.306。
- 结果：三次都包在 ui_batch 内，没有「同一轮多个独立改动动作」→「本轮动作后截图已达上限（4 张）」逐动作场景未在实机出现（该文案在 bot.log 全量 0 次；notes 文本可能被日志截断，以 L1 `vc::tests::action_shot_budget_enforces_and_resets` 与 `vc_action_feedback` 代码为据）。`AI_Gen_Files` 无 `wm-ui-vc-settle-*`（0 个；总数 230，为 `ui_mouse` 留痕截图）。待用能促使模型分步的口述重试。

### D-2 批量只附终帧与「批量操作 i/n」字幕 — **通过（由 C-5① 覆盖）**

- C-5① 的两次 3 步 `ui_batch`（15:46:40 / 15:47:37：activate_window + `ui_mouse` click count=2 + `ui_mouse` scroll down 3）已覆盖：批量 3 步按序成功、整批只附最后状态窗口一次动作反馈/终帧、`AI_Gen_Files` 无 `wm-ui-vc-settle-*`；用户反馈字幕正常。非法参数整批拒绝由 L1 覆盖（C-5③ 模型未构造 13 步批次）。

### D-3 不能看图模型探针与自动降级 — **未执行（无可用的「不能看图」模型条目；L1 覆盖）**

- 用户反馈「现在没有不能看图的模型」。本轮试过的条目：`deepseek-flash`（b6e93736）16:32:57 manual `sees_image=true cached=false`；`deepseek-v4-flash`（dcfeb084）16:34:52 manual `sees_image=true cached=false`；`MiniMax-M2`（bd430f09）16:36:01 `vc.probe_model source=manual model=MiniMax-M2 result=error err=上游返回 HTTP 404…"MiniMax-M2" is no longer available…`；`Ling-1T`（93681640）切过但未探针。无可用不能看图条目 → `vc.vision_fallback`/降级说明/〔视觉降级〕说明未实机（L1 覆盖）。

### D-4 探针轻量复验 — **通过**

- 手动探针：16:32:57 `vc.probe_model source=manual model=deepseek-flash sees_image=true cached=false`（10:48:19 另有一次 manual `sees_image=true cached=false`）。
- 自动探针缓存命中：多轮语音回合 `vc.probe_model source=auto model=deepseek-flash sees_image=true cached=true`（如 16:19:41.440 等）。
- 默认思考模型（deepseek-flash，`reasoning=none`）在 C-5/C-8 等回合正常返回文本，未见「响应里没有文本内容」。
- 注：用户为找不能看图模型在 16:33~16:36 切换过操控模型（Ling-1T → DeepSeek V4 Flash → MiniMax-M2），**当时 voiceModelId 停在 bd430f09（MiniMax-M2，探测 404 不可用）**——已提醒切回 DeepSeek V4.1 Flash 1214（b6e93736）。

### D-5 `voiceModelId` 解析失败回退与保存不丢 — **跳过（按用户判定；L1 覆盖）**

- 需要退出应用、备份并手改 `bot-config.json` 的 `voiceModelId` 两次（不存在 id / 厂商未验证条目），再验证设置保存不丢；用户明确回复「跳过 D-5（L1 覆盖）」，未执行。
- 缺口如实保留：`voice.model_resolve_failed`、`voice.model_vendor_not_verified` 的实机日志与设置保存后磁盘 `voiceModelId` 不丢未实机验证；由 L1 覆盖解析失败回退、厂商未验证回退与保存路径。`voiceModelId` 当前保持正常值 `b6e93736-…`（DeepSeek V4.1 Flash 1214）。

### D-6 整屏大图 >3MiB 缩宽附图 + 动作反馈 — **通过**

- 前置：16:38:42.969 `vc.voice_model_change model=b6e93736-bb41-4ed2-b34d-7983f4d5cfe0`（切回 DeepSeek V4.1 Flash 1214）。
- **截屏（16:39:15~16:39:22，turn a6ce059d）**：user.message「截一下屏，然后告诉我屏幕上主要有什么窗口。」→ 16:39:16.981 `tool.call screenshot` → 16:39:17.203 `desktop.screenshot | detail=wm-screen-20261227-163916-982-488000.png || 4931988 bytes`（磁盘文件 4,931,988 字节 = 4.7 MiB，**> 3 MiB 单图上限**）→ `tool.return`「主显示器全屏 PNG（4931988 字节）。截图已作为图片附在本消息之后，请直接用视觉能力读取内容。」→ 16:39:19.493 `loop.msgs.over_budget chars=2109363` → `llm.request msgs_count=14`（200）→ `msgs_count=16`（200）→ 16:39:22.971 `vc.latency status=completed`（turn_total_ms=8534，prefetch=stale）。
  - **无 `tool_image.skip`**：本回合（及本轮全部日志）无 skip 记录；日志中 7 条 skip 全在 12-24/12-25 旧行。实现上 `tool_image_part_from_file` 对超 3 MiB 的工具图先走 `scale_png_within_budget(bytes, TOOL_IMAGE_MAX_WIDTH=1280, MAX_IMAGE_BYTES=3*1024*1024)` 缩到宽 ≤1280、≤3 MiB 再附图（`bot_chat/media.rs:167-195`）；`loop.msgs.over_budget chars` 从会话常规 ~85 万涨到 ~211 万，对应缩放后的 base64 附图入请求。
  - 模型回复（DB 消息 6599）：「左上是一个文档窗口，标题是『梳理语音模块未测项并编写测试方案』…右侧是备忘录，当前选中『Wmessage项目测试』那篇；中间偏下是浏览器，打开的是天气预报页面；右下角还有 WMessage 的小浮窗…」——**能描述屏幕内容** ✓。
- **语音动作反馈（16:40:14~16:40:48，turn 5add1524）**：user.message「在备忘录正文点一下。」→ `list_windows` → `activate_window 76203:0`（16:40:20.016 回执「已激活窗口：备忘录 – 8个备忘录（备忘录）\n动作后窗口截图已附，请用视觉核对执行结果。」）→ `ui_inspect query=AXTextArea` 得 `76203:0.0.5.0` → `tool.call ui_click {"target":"76203:0.0.5.0","windowId":"76203:0"}`（16:40:22.525）→ **16:40:22.670 `vc.confirm_required tool=ui_click`**（`confirm id: 048a73fe`；detail「在『备忘录 – 8个备忘录』（应用 备忘录）里点击『Wmessage项目测试\ncd /Users/renshi…』」）。
  - 为何「备忘录」在信任名单仍弹卡：语音会话 `ui_click` 走 `vc::policy::node_needs_confirm`（`policy.rs:79-83`）——信任应用叠加底线「无标题控件或命中不可逆词表」；该 AXTextArea 的取值是长文正文，全文含词表词「发送」→ `action_is_irreversible` 命中 → 弹确认（非无标题路径）。属设计内底线行为，也说明长文本正文控件容易被词表误伤（观察项，不属缺陷）。
  - 确认后点击失败：16:40:41.111 ERROR `tool.return ui_click`「点击失败：控件中心（1614, 867）不在目标窗口范围内（可能被滚动遮挡或隐藏），已放弃坐标兜底点击」（ms=18586，含等用户确认耗时）——长正文控件的中心点落在窗口外，按设计放弃坐标兜底。模型自动降级 `ui_mouse {"gesture":"click","windowId":"76203:0","x":700,"y":420}`（16:40:42.552）→ 16:40:43.527 `ui.mouse | window=76203:0 | gesture=click | x=700 | y=420 | button=left | count=1 | app=备忘录`（信任应用普通点击免确认）→ `tool.return`「已点击坐标 (700, 420)（窗口『备忘录 – 8个备忘录』），落点位于『Wmessage项目测试…』」。
  - 该 `ui_mouse` 回执经 `vc_action_feedback` 附树差分 + 内存动作截图（`bot_ui.rs:470-500` 的 `VcActionFeedback::apply` 追加「动作后窗口截图已附…」；日志 tool 行尾部按既有上限截断，看不到差分文本）。`AI_Gen_Files` **无 `wm-ui-vc-settle-*`（0 个，总数 234）**；16:40 新增的 3 张 `wm-ui-before/after-1798360840771/42611/43290.png` 是鼠标动作的留痕截图（`trace_shot`，落盘审计用），不是 settle 终帧。
  - 回合随后 16:40:48.753 `vc.paused reason=mouse`（用户动鼠标）→ 16:40:48.940 `vc.latency status=interrupted`；属用户主动打断，不影响本项判据。
- 结论：整屏大图 >3MiB 缩宽后仍附图、无 skip、模型能描述屏幕；动作反馈带树差分与内存截图且无 settle 落盘 —— **D-6 通过**。
- 附注：本轮 `activate_window` 正常成功；`ui_click` 失败文案准确点名控件中心和窗口范围，模型能读懂并改用 `ui_mouse` 完成点击。

### D-7 转交上限 / 进行中删除 `VC_BUSY` / 清空全部 — **通过**（①②③ 全部实机命中）

**① 同轮第二次转交被拒 `turn_limit`（两次实机，均命中）**

- 第一次（16:48:19~16:48:28，turn 9721e8fe）：user.message「把查明天北京天气和建一个明天开会的任务卡，两件事分别交给聊天助手，每件事单独转交一次。」→ `tool.call hand_off_to_chat`（任务：查明天北京天气）→ 16:48:22.479 `vc.confirm_required tool=hand_off_to_chat`（卡 `349c7d54`，detail「转交任务给聊天助手（新建聊天会话并在后台执行）…」）→ 16:48:27.371 用户点允许 → `voice.handoff_to_chat | session=221b6d9ce04d44ff896fa55f08b91898 | target_session=2b8e96ab703f4c5c9a808f1d16623cc2 | chars=61`（新建聊天会话并起后台回合）→ 同轮第二次 `tool.call hand_off_to_chat`（16:48:27.373）→ **16:48:27.374 WARN `voice.handoff_denied | tool=hand_off_to_chat | reason=turn_limit`**，**未再弹确认卡**；`tool.return`「⚠️ 本轮语音指令最多转交聊天助手 1 次，已达上限：请让用户重新下一条指令。」（该回合 16:48:28.042 被鼠标抢占 `vc.paused reason=mouse` 打断，status=interrupted；拒绝判定已在其前完成）。
- 第二次（16:48:51~16:48:57，turn d88789f2）：同一句话重说 → `hand_off_to_chat`（查天气）→ 16:48:52.951 `vc.confirm_required`（卡 `4fc2fff8`）→ **16:48:57.227 `vc.confirm_voice | tool=hand_off_to_chat | approved=true | reason=voice_approve`**（语音确认通过，顺带覆盖语音允许路径在转交卡上的实际使用）→ `voice.handoff_to_chat | target_session=c7e285d0b7fe4bbb878d772700eed159 | chars=47` → 同轮第二次 `hand_off_to_chat`（16:48:57.230）→ **16:48:57.230 WARN `voice.handoff_denied | reason=turn_limit`**，无第二次确认卡；`tool.return` 同为上限文案 → 16:48:57.972 `vc.latency status=completed`。
- 两次均只成功转交第一件（查天气）；「建明天开会的任务卡」被 `turn_limit` 拒绝，未创建任务卡（符合预期）。两个转交新建的聊天会话 `2b8e96ab…` / `c7e285d0…` 后台回合正常收尾（普通 chat 会话；c7e285d0 收尾时有一条 `final_selfcheck.fail` WARN，属聊天侧自查告警，不影响语音判据）。

**② 进行中删除被拒 `VC_BUSY`（16:45:12~16:46:48）**

- 前置：16:45:12 首次「在放大里点一下文件列表。」ASR 把「访达」记成「放大」，16:45:17 `bot_stop` 中断（status=interrupted），未形成确认卡；16:45:29 重说「访达里点一下文件列表。」ASR 正确 → `list_windows` → `ui_inspect`（633:0/633:1）→ `activate_window 633:0` → 16:45:46.108 `tool.call ui_mouse {"gesture":"click","windowId":"633:0","x":294,"y":262}` → **16:45:46.145 `vc.confirm_required tool=ui_mouse`**（卡 `2c868dcd`：「在『最近使用』（应用 访达）里点击坐标 (294, 262)（落点命中『00-after-deny』）。应用『访达』不在信任名单…」）→ 语音回合停住等待确认。
- 等待期间用户切主窗口「语音」页，选最新会话点「删除这条」并确定 → 界面显示报错「**语音回合进行中，结束后再删除这条记录**」（用户现场确认）；记录仍在（该语音会话 `221b6d9ce04d44ff896fa55f08b91898` 在 16:45:46 之后仍存活，16:48 继续正常产出新回合；清空前总数仍为 18 条）。
- 用户忙于切换未在 60 秒内回浮窗点拒绝 → 16:46:46.390 `confirm_timeout | ui_mouse | … | 60s 无响应，默认拒绝` → `tool.return`「用户拒绝了这次操作，未执行。」→ `hallucination_guard` 告警（模型称已停下）→ 16:46:48.958 `vc.latency status=completed`（回合正常收尾）。
- 证据说明：`vc_voice_record_delete` 的 `VC_BUSY` 错误路径按实现直接 `Err` 返回、不写 `bot.log`/审计（`bot_sessions.rs:378-387`），本项以**用户现场确认的报错文案** + 日志侧证据（会话在确认等待期间存活并在之后继续新回合、清空前仍 18 条、等待以超时拒绝收尾）为判据。附注：确认卡最终以 60s 超时默认拒绝收尾而非手动点拒绝，两者同走拒绝路径（`tool.return 用户拒绝了这次操作，未执行。`）。

**③ 清空全部（16:49:32）**

- 16:49:32.788 `vc.voice_records_delete | scope=all | removed=18 | user=renshi`。
- 清空前计数（16:44 记录）：语音会话 18 / 语音消息 668；其他会话 250 / 其他消息 855。
- 清空后 DB（16:50 核对）：**voice_sessions 0、voice_msgs 0、孤儿消息 0**；other_sessions 252（原 250 + D-7① 新建的 2 个聊天转交会话）、other_msgs 859（原 855 + 4）——**聊天会话与聊天消息保留**（含两个转交会话），仅语音会话与消息清空 ✓。
- F-3 同 D-7③，一并闭环。

### D-8 确认卡系统通知横幅与卡片清除 — **通过**（`vc-confirm-resolved` 直接观测未做，间接证据覆盖）

- 系统通知横幅：用户现场确认「确认卡出现时 macOS 弹出过『语音操控需要确认』系统通知横幅」（实现：`bot_slash.rs:574-578` 对所有语音会话确认 `notify_voice_confirm(app, tool, &safe)`，通知正文脱敏；对应日志无发送失败告警）。
- 卡片清除：用户现场确认「确认/拒绝/超时后卡片都清除了，无残留」——覆盖四次确认收尾：16:40:41（D-6 点击允许后 `ui_click` 执行）、16:46:46（D-7② 超时默认拒绝）、16:48:27（D-7① 点击允许）、16:48:57（D-7① 语音允许 `vc.confirm_voice`）；无重复弹卡/残留旧卡。
- `vc-confirm-resolved` 前端事件未开 DevTools 直接观测；以卡片清除 + 后端 `bot_slash.rs:612-618` 在确认收尾后向 `vc-pill` emit `vc-confirm-resolved` 的实现为间接证据（L1 已有断言）。

### D-9 范围闸 `vc.scope_denied`（尝试） — **未触发（L1 覆盖；同 P1-7 口径）**

- 清空全部后新建语音会话 `00c6cd5a7df843c9bdc4d4c1e4e5b5eb`（语音会话计数 1，消息 4 条）。
- 第一次（16:52:10.513，turn 8902b2bf）：ASR「先调用act truth，激活互联网搜索工具组，然后调用web search搜索今天的天气。」→ 模型**未尝试** `activate_tools` / `web_search`，改为调 `hand_off_to_chat`（16:52:13.295 `vc.confirm_required tool=hand_off_to_chat`，卡 `b2bf7c0c`，任务「联网搜索今天的天气…」，带 78 字上下文）→ 16:52:22.251 用户拒绝（`confirm_denied | id: b2bf7c0c | 用户拒绝` → `16:52:22.252 voice.handoff_rejected | session=00c6cd5a… | chars=40 | with_context=true` → `tool.return`「用户拒绝了转交：任务没有交给聊天助手。请如实告知用户已取消。」）→ 16:52:22.932 鼠标抢占 `vc.paused reason=mouse`（status=interrupted）。
- 第二次（16:52:47.748，turn 178a1849）：ASR「先调用activity choose，激活互联网工具组，然后调用web search，搜索今天天气。」→ 模型不调用任何工具，直接回复（DB 消息 6617）：「语音操控里没有能激活的联网搜索工具组，也没法直接调用 web_search，这一步做不了。如果你只是想查今天的天气，我可以把这件事转给聊天助手去联网查询。」→ 16:52:51.927 `vc.latency status=completed`（turn_total_ms=5841）。
- 全量 `bot.log` 的 `vc.scope_denied` 仍只有 12-25 06:57:31 那 1 条旧记录，本轮无新增——模型始终未尝试 `web_search`（语音档不含该工具/工具组）→ 按方案记「未触发（L1 覆盖）」。
- 附注：本次拒绝转交完整走了 `confirm_denied`（点击拒绝）→ `voice.handoff_rejected` 审计路径，顺带覆盖了转交拒绝分支；模型对语音工具范围边界能如实说明并给替代路径。

## 批次 E：量化与长稳

**采样时段**：18:15:56~18:27:37（应用 pid 9824 自 15:07 未重启；语音会话 `af4f1fc131f641c3ba892f0a50c0fc28`，DB 消息 6618~6691）。共 **36 个语音回合**（`vc.latency` 36 条，全部 12 字段齐全、无转录文本/窗口标题/截图路径）。E-1~E-3 的用户口述并非逐字台本，报告按实际回合归类。

### E-1 预取命中率与延迟量化 — **通过**（10 轮，hit 8/10 = 80%；含 2 轮被窗口切换导致的 stale）

- 观测 18:15:56~18:20:37 共 10 个语音回合（前 3 轮按建议话术，后 7 轮用户顺势聊到 2017/2027 元旦日期与备忘录写入——期间模型调用过 `activate_window 76203:0`、`get_current_time`、`hand_off_to_chat`、`ui_batch`/`ui_type`，**并非 10 轮全程同一窗口**，如实记录）。
  - `vc.prefetch result=hit`：**8/10 = 80%**（第 4、7 轮 stale：age 6354 / 10132 ms，回落重装配均 completed）→ 达标（≥80%）。
  - `context_ms`：[17, 7, 8, 1422, 52, 11, 1400, 18, 10, 9]，**中位数 14 ms**（≤500ms ✓；两轮 stale 回落值 1422/1400 未拉高中位）。
  - `partial_first_ms`：[1242, 1223, 1224, 1244, 1224, 1243, 2575, 2030, 1246, 1223]，**中位数 1242.5 ms**（≤1.5s ✓）；`partial_count ≥1` **10/10**（1~11 条）→ 临时字流式输出每轮都有。
  - 用户确认全部完成、未反馈临时字卡顿（550ms 刷新间隔由 L1 锁定，日志无逐条时间）。
- 逐轮：1 现在几点 hit/ctx17/pfirst1242/pcnt5；2 西湖景点 hit/7/1223/5；3 今天星期几 hit/8/1224/2；4 2017元旦 stale/1422/1244/8；5 答案不准确 hit/52/1224/1；6 为什么不能上网查 hit/11/1243/2；7 备忘录写一下 stale/1400/2575/11；8 你怎么核对 hit/18/2030/3；9 2027年1月1号 hit/10/1246/1；10 2027放假 hit/9/1223/4（status 全部 completed）。

### E-2 预取失效矩阵与静音零预取 — **通过**（stale / mismatch / own_window / 静音均命中）

- ① **stale**：18:22:30.059 `vc.prefetch turn=637c7413… result=stale age_ms=7976`（>5s）→ 18:22:31.461 turn_start「12345678910。」→ `context_ms=1420`（回落重装配）→ `status=completed`，模型回「好，这条备忘录就不改动了。」（DB 6641）；另 18:23:30.723 `stale age_ms=9187` 同为 `context_ms=208`、completed（「好，忽略。」）——回落正常，无旧内容残留。
- ② **mismatch**：18:23:03.643 `vc.prefetch turn=c74691cf… result=mismatch age_ms=11538` → 18:23:04.814 turn_start「12345678910。」→ 回落 `context_ms=1188` → 模型 18:23:07.693 调 `ask_user` 询问意图；18:23:15.726 `vc.paused reason=mouse` 用户动鼠标 → status=interrupted。另 18:24:00.138 `mismatch age_ms=9090`、18:24:16.342 `mismatch age_ms=10172` 两轮见下。
- ③ **own_window**：18:24:00.145 与 18:24:16.357 两次 `vc.capture_skipped | session=af4f1fc1… | reason=own_window`（预取因窗口切到自身而回落，重装配跳过自身界面）；对应 `context_ms` = **25 / 32 ms**（很小，未读自身界面）；18:24:16.357 轮 `status=completed`，模型回复「这串数字我没听出要做什么，你是想让我做什么事吗？」（DB 6649，未误用旧窗口内容）；18:24:00 轮被鼠标抢占 interrupted（status 记录在案）。
- ④ **静音**：18:24:18~18:25:33 日志 **完全 0 行**（无 `vc.prefetch` / `vc.turn_start` / `llm.request` / `user.message`）；18:20:38~18:22:30 空窗除两边界事件外同样无空语音回合 → 与「静音零预取、不产生回合、无模型请求」一致（按键动作不写日志，按用户确认已执行）。

### E-3 连续 20 轮 PTT — **通过**（21 个快速连按回合，0 异常关键字，线程 +2）

- 18:25:35~18:27:35 用户以「测试1」~「测试20」快速连按 PTT（约 2 分钟），产生 **21 个语音回合**（回合 16~36）：末轮 18:27:35「那是20。」`status=completed`（模型正常回应），其余 20 轮 `status=interrupted`。
- 机制：用户未等上一轮完成就按下一轮，按下 Ctrl+Q 时上一轮仍在途 → 走 `PressDecision::Stop` 同热键停止（每轮前有 `bot_stop | detail=session: af4f1fc1…`，`stop_to_terminal_ms` 1~1371 ms），随后再按才录制下一句；因此 E 窗内 `vc.barge_in` 为 0 条，中断全部走同热键停止。ASR 对 1~2 秒超短句有听偏（如「测试2」→「い。」/「是啊。」/「34。」，最后一句识别为「那是20。」）；超短句 `partial_first_ms=0`、`partial_count=0`（无 partial 阶段）。
- 异常检查（18:15:56~18:27:38 窗）：`asr_unavailable` / 「上一次语音识别尚未完成」/ `vc.barge_in_dropped` / busy **0 命中**；`vc.paused` 2 次（E-2 的鼠标抢占）、`vc.handsfree_*` 0 次。
- 资源：基线（16:53，pid 9824）线程 **28**、`lsof` **88** → 测试后（18:28）线程 **30**（+2，≤2 ✓）、`lsof` **90**（+2，无显著增长 ✓）；进程未重启。
- 抽查 5 轮 latency 字段齐全：18:25:35「测试1」pf=error age=1248 ctx=1789 tt=1825 stt=1371；18:26:28「测试6」pf=hit age=1500 ctx=390 tt=1574 stt=6；18:26:33「测试7」hit age=1512 ctx=147 tt=1423 stt=8；18:27:02「测试13」hit age=1512 ctx=276 tt=1743 stt=3；18:27:35「那是20。」hit age=1572 ctx=17 tt=1758 stt=0。
- 附注：快速连按时 18 个回合 `vc.prefetch result=error`——终稿先到而预取仍在途，`resolve_prefetch` 最多等 `PREFETCH_WAIT=400ms` 后按 error 回落（`vc/context.rs:768-776`），回落重装配 `context_ms≈1.8s`（1789/1778/…/1844），回合照常完成；属快速连按下的正常降级，不是缺陷。

### E-4 诊断行 — **通过**（用户现场读数与实现/日志一致）

- 用户读数：`语音开关 已开 · 界面自动化 已开 · 语音模型 就绪 · 麦克风 已授权 · 热键 已注册 · 免提 未开启 · 最近延迟 10 条` ——与 `formatDiagnostics` 的 7 字段逐字一致（`src/components/VoiceControl/voiceControlModel.ts:228-241`）。
- 逐项对账：语音开关 已开（16:15:34 `vc.enable_toggle enabled=true` 后无关闭）；界面自动化 已开（16:15:34 `ui_automation_toggle enabled=true`）；语音模型 就绪（voiceModelId `b6e93736-…` 工作正常）；麦克风 已授权（本轮 36 回合正常收音）；热键 已注册（`vc-settings.json` `hotkey=control+KeyQ`，本轮 Ctrl+Q 每轮触发）；免提 未开启（最后一次 `vc.handsfree_stop reason=idle_timeout` 在 14:39:52，之后无 start）；最近延迟 10 条 = `RECENT_LATENCY_CAP=10` 满环（实际已累积 36 条 `vc.latency`，只展示最近 10 条上限 ✓）。
- 重启后清空未在本轮重验（上轮已验）；读取失败错误态按方案由 L1/组件测试覆盖。

