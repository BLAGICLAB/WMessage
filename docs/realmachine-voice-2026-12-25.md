# 语音操控真实数据目录实机测试（2026-12-25）

> 对应验收卡：`docs/acceptance/cards-09-voice.md` ACC-P-36 ~ ACC-P-39；审计报告：`docs/VOICE-AUDIT-2026-12-25.md` §7.6 / §7.7。
> 环境：macOS 26.7.3；真实数据目录 `~/Library/Application Support/com.renshi.wmessage/`；第二轮复核修复 + §7.6 自身窗口修复构建的 wmessage；「允许机器人操作桌面界面」与语音操控已开启；真实麦克风、本地 ASR、真实 LLM。
> 时段：录屏 06:45:50–07:07:02（42 段，总时长 1257.36s，约 3.6 GB）；语音会话 06:57:14–07:01:49（trace 909/910/911）；07:02:42 起为普通打字会话（trace 912，无 `vc.*` 事件）。

## 一、结果总览

| 验收卡 | 本轮实机结论 | 主要证据 |
|---|---|---|
| ACC-P-36 语音操控开关、浮窗与隐私遮蔽 | **部分实机**：真实录音态浮窗出现；开关/遮蔽名单/留痕清除未复测 | `verify-frames/04-recording-pill.png`；`bot.log` 无 `vc.blocklist_*` / `vc.trace_shots_*` 事件、`voice-blocklist.json` 不存在 |
| ACC-P-37 语音模型、音频采集与本地识别 | **部分实机**：真实麦克风 3 轮语音均识别成文，字符数与日志 `vc.turn_start chars=` 一致 | `bot.log` 1375–1784 行；`wmessage.db` 5872–5879；`verify-frames/04-recording-pill.png` |
| ACC-P-38 语音会话执行口径与确认底线 | **步骤 1/2 实机通过；步骤 3 部分；步骤 4 部分；步骤 5 未测** | 见 §二、§三；确认窗/置前/浮窗待确认帧 `verify-frames/02`、`05`、`06` |
| ACC-P-39 桌面动作批次 ui_batch | **部分实机**：语音轮触发 2 批（2/2 完成、首步被拒余步 skipped）；浮窗批量字幕帧观测到 | `bot.log` 1453–1481；`verify-frames/01-batch-step1of2.png` |

**录屏校验**：`~/smokedata-voice-audit-1225/live-test-20261225-0650/part-001.mov` ~ `part-042.mov` 逐段 `ffprobe` 解析全部成功（ok=42 / bad=0），h264 3840×2160 60fps，总时长 1257.36s；分段起止时间已逐段换算，关键帧归档在 `.../live-test-20261225-0650/verify-frames/`。
**日志校验**：`bot.log` 共 1784 行（本轮 06:29–07:05 共 410 行）；`error.log` 同时段 8 条 WARN、0 条 ERROR；`DiagnosticReports` 无新增 `wmessage-*.ips`（最新仍是 04:44 的历史报告）。
**负向证据**：本轮未触发 `vc.turn_timeout` / `vc.blocked_app_skip` / `vc.blocklist_change` / `vc.blocklist_unavailable` / `vc.trace_shots_clear`；`voice-blocklist.json` 不存在。

## 二、逐轮记录

### 1. 06:57:14「你好，打开浏览器。」（trace 909）

- `vc.capture_skipped | session=3ba895cd… | reason=own_window` → `vc.turn_start | chars=9`。
- `tool.call open_url {"url":"https://www.bing.com"}` → `desktop.open_url https://www.bing.com/` → 回复「已用默认浏览器打开必应首页…」。
- `trace.complete | trace_id=909 | status=done | turns=1 | tools=1 | ms=2818`。
- **意义**：§7.6 自身窗口修复实机复验通过，不再出现「看不到前台窗口」内部错误。

### 2. 06:57:29「我想看看今天的新闻，帮我搜一下今天的新闻。」（trace 910）

- `vc.capture_skipped | reason=screenshot_unavailable`（外部 Chrome 窗口在前台，控件树已读到但窗口截图未取到）→ `vc.turn_start | chars=21`。
- `get_current_time` → `web_search` 被语音范围闸拒绝：`pre_execute.deny | tool=web_search`、`tool.return reason=vc_scope`、`vc.scope_denied | tool=web_search`，模型收到「只可用桌面工具与提问工具」提示后改用 `list_windows` → `open_url https://top.baidu.com/board?tab=realtime` → `ui_inspect` → `screenshot`（`wm-screen-20261225-065738-455-485000.png`，2840536 B）。
- **ui_batch 第 1 批**（2 步）：`activate_window 62418:0` + `ui_scroll down 12`。
  - 06:57:48.077 `ui.activate`；06:57:48.097 `vc.confirm_required | tool=ui_scroll`（id `859ebc90`）；06:58:02.862 用户批准后执行 `ui.scroll | window 62418:0 | down | 12`，批次结果「共 2 步，已执行 2 步」。
- **ui_batch 第 2 批**（2 步）：首步 `ui_click` 目标「不用了」在窗口 62418:0 找不到控件被拒，结果「共 2 步，已执行 1 步。1. [被拒] ui_click … 2. [已跳过] ui_scroll：前一步未成功，未执行」，验证首错即停与余步 `skipped`。
- 06:58:31 回复百度热搜内容；`trace.complete | trace_id=910 | status=done | turns=9 | tools=11 | files=2 | ms=62374`。

### 3. 06:58:56「关闭网页。」（trace 911，未达成用户意图）

- `vc.capture_skipped | reason=own_window` → `vc.turn_start | chars=5`。
- `list_windows` → `activate_window 62418:0`（百度热搜 - Google Chrome）→ `ui_inspect` → `ui_click 62418:0.2`（AXButton 无标题），06:59:09 `vc.confirm_required | tool=ui_click`（id `ae8779c8`）→ 06:59:17 批准后 `ui.click` 成功。
- 随后 `ui_inspect 62418:4` 报「窗口不存在」；再次 `ui_click` 标题「关闭」（06:59:40 `vc.confirm_required`，id `71b6943f`，06:59:58 批准）→ `tool.return WARN 窗口 62418:3 已经不是刚才那扇窗了（标题从「百度热搜 - Google Chrome」变成「（窗口已关闭）」）` 拒绝执行。
- 再次 `ui_click` 标题「关闭」（07:00:29 `vc.confirm_required`，id `a001c1bb`，07:00:51 批准）→ 同样窗口身份变化 WARN 拒绝。最终 07:01:49 回复「未能关掉…三次点击都落到了 chrome://settings 的左侧菜单上，依次翻到「性能」「隐私与安全」「无障碍」「安全」，因此还多出了一个我误开的「设置」标签页。…「百度热搜」标签页还开着」。
- `trace.complete | trace_id=911 | status=done | turns=26 | tools=24 | files=5 | ms=173379`。
- **判定**：任务未达成属于模型对 Chrome 控件定位/点击目标错误（点击落到设置页侧栏并误开设置标签页）；安全闸（确认窗、窗口身份复核）均正常触发并拒绝了窗口身份变化后的点击。记为 **VC-19**（未修，仅记录）。

### 4. 07:02:42 普通打字「如何在chrome里设置信用应用」（trace 912）

- 无 `vc.*` 事件；`ask_user` 提问后用户回答「能让ai应用操作chrome」，07:03:48 回复需在 WMessage 设置页信任名单配置；`trace.complete | trace_id=912 | status=done | turns=1 | tools=1 | ms=65583`。
- 07:05:14 `config.saved | models_openai=2 models_anthropic=11 active=93681640-60c0-4a77-9e9f-f7a6391874c3`（与语音无关）。

## 三、录屏帧与判据对应

| 帧文件（`verify-frames/`） | 来源 | 观察到的界面证据 |
|---|---|---|
| `01-batch-step1of2.png` | part-024 20.9s（06:57:47–48） | 浮窗字幕「批量操作 1/2：切换窗口…」与「自检通过」 |
| `02-confirm-ui_scroll.png` | part-024 24s（06:57:51） | 主窗口置前，确认窗 `ui_scroll 高危`「在「提高 Chrome 的运行速度…」（应用 Google Chrome）里下滚 12 行」；浮窗「待确认：ui_scroll（请到主窗口确认）…」 |
| `03-after-approve.png` | part-025 8s（06:58:05） | 批准并执行后浮窗回到「正在思考 · 第 7 轮…」，待确认清除 |
| `04-recording-pill.png` | part-026 26s（06:58:54） | 浮窗录音态「录音中 0:00 松开发送」与录波动画 |
| `05-confirm-ui_click.png` | part-027 14s（06:59:12） | 主窗口置前，确认窗 `ui_click 高危`（百度热搜 AXButton 无标题）；浮窗「待确认：ui_click（请到主窗口确认）…」与「等待回复…」 |
| `06-pending-on-chrome-settings.png` | part-030 4s（07:00:33） | Chrome 设置/无障碍页在前后，浮窗仍显示「待确认：ui_click（请到主窗口确认）…」 |

- **确认底线观察**：4 次 `vc.confirm_required`（`ui_scroll` 1 次、`ui_click` 3 次）均先弹主窗口确认窗并置前，浮窗切待确认；批准后对应动作执行、浮窗待确认清除。未在抽查帧/日志中观察到 macOS 系统通知横幅（不作为失败，记为未验证）；本轮无 `ui_type` 调用，脱敏与拒绝路径未实机验证；`vc-confirm-resolved` 属前端事件，未从日志直接观测，仅从录屏帧确认浮窗待确认清除。
- **未覆盖**：同热键停止、浮窗停止按钮 `vc_stop`、180 秒超时、遮蔽名单按下热键/工具层拦截、留痕截图清除、录音中关闭开关取消采集、60 秒自动收口、设置页模型下载与坏文件恢复、非法批次整批预检拒绝、仅保留最后执行步骤截图、系统通知横幅、Windows `play()`、多屏/混合 DPI。
- 外部 Chrome 前台时出现 `vc.capture_skipped | reason=screenshot_unavailable`（控件树可用、turn-start 窗口截图缺失，模型改用 `screenshot` 工具成功整屏截图）；根因未排查，记为 **VC-20**（观察项，未修）。

## 四、发现与挂账

- **VC-19（P2）**：语音「关闭网页」任务失败——模型三次点击落到 chrome://settings 侧栏并误开设置标签页；确认窗与窗口身份复核均正常拒绝/拦截，无安全绕过。待改进控件定位/关闭标签页策略，登记台账 §二 E。
- **VC-20（P2）**：外部 Chrome 前台时 `vc.capture_skipped | reason=screenshot_unavailable`，需排查 `capture_window_png`/缩放在该窗口失败原因；本轮模型用 `screenshot` 工具恢复，不阻断回合。
- 未闭环项统一留在台账 C-15 与验收卡 ACC-P-36~39 缺口补验，不将未实测判据标记通过。

## 五、证据索引

- 录屏：`~/smokedata-voice-audit-1225/live-test-20261225-0650/part-001.mov` ~ `part-042.mov`（42 段，3.6 GB，1257.36s）、recorder.pid、`STOP`、`verify-frames/`。
- 日志/数据：`~/Library/Application Support/com.renshi.wmessage/bot.log`（1375–1784 行为本轮时段）、`error.log`、`wmessage.db`（`bot_messages` 5872–5879）、`AI_Gen_Files/wm-screen-*.png`。
- 崩溃报告：`~/Library/Logs/DiagnosticReports/` 最新仍为 `wmessage-2026-12-25-044417.ips`（无新增）。
