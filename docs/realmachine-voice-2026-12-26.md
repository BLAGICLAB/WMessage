# 语音操控模块实机测试（2026-12-26）

> 对应验收卡：`docs/acceptance/cards-09-voice.md` ACC-P-36 ~ ACC-P-49（14 张）；矩阵 `docs/acceptance/matrix.csv` 6-142 ~ 6-155。
> 代码基线：`bf966dff`（路线 A+ 批 1~4 已提交）；环境：macOS 26.7.3；真实数据目录 `~/Library/Application Support/com.renshi.wmessage/`。
> 配合方式：用户真实麦克风口述/界面操作；代理读取 `bot.log`、`wmessage.db`、`AI_Gen_Files/`、截屏和进程状态，逐项判定并记录证据。
> 状态：**进行中**（开始时记录，结束后回填全部结果与未覆盖项）。

## 一、口径与记录规则

- 每条用例记录：口述句子 / 用户操作 / 预期判据 / 实际日志与界面证据 / 结果（通过 / 观察 / 未过 / 未触发 / 依赖 L1）。
- 只做可逆或拒绝路径的系统操作；「清空全部语音」「改坏模型文件」「退出重启」等放在收尾并先确认。
- 不把 L1 已覆盖但本轮未触发的分支记为实机通过；未触发项如实写入缺口。
- 统一日志检索：`grep -F "<事件名>" "<data_dir>/bot.log" | tail -20`。
- 测试开始前记录 `bot.log` 起点行号/时间与 `AI_Gen_Files/` 快照，测试中按时间窗过滤。

## 二、P0 预检（无口述）

| 编号 | 操作 | 判定/证据 | 结果 |
|---|---|---|---|
| P0-1 | 启动应用；处理钥匙串弹窗（`wmessage.bot.v1`） | 进程存活、`bot.log` 出现启动与 `app_data_dir`、无崩溃报告；用户自行输入密码，不记录密码 | 通过：wmessage pid 29396 存活；`bot.log` 20:32:28 `app_data_dir` 启动记录；`DiagnosticReports` 无 12-26 新增 wmessage-*.ips（最近 12-25 04:44）；钥匙串弹窗已由用户允许（不记录密码） |
| P0-2 | 打开 设置 → 语音操控 | 开关已开；三份模型（Silero VAD / SenseVoice-Small / tokens）就绪；麦克风权限已授权；热键 `control+KeyQ` 已注册；免提未开启；只读诊断行 `role=status` 显示各状态与最近延迟条数 | 通过：设置→语音操控页显示 开启语音操控「已开启」、麦克风权限「已授权」、热键 ^Q「已注册」；诊断行「语音开关 已开 · 界面自动化 已开 · 语音模型 就绪 · 麦克风 已授权 · 热键 已注册 · 免提 未开启 · 最近延迟 0 条」；模型文件就绪（silero 1,250,932B / model.int8.onnx 239,233,841B / tokens.txt 315,894B） |
| P0-3 | 检查「允许机器人操作桌面界面」总开关 | 已开（`runtime/flags/ui-enabled.flag` 与令牌一致）；诊断行 `界面自动化 已开` | 通过：页面显示「允许机器人操作桌面界面 已开启」、诊断行「界面自动化 已开」；`ui-enabled.flag` 存在（32B 令牌）；`vc_diagnostics_get` 的 `ui_enabled` 经令牌校验返回已开（重启后无 `ui_automation_flag_rejected` 新记录） |
| P0-4 | 准备外部窗口 | 打开 备忘录（有可滚动内容）、Safari/Chrome、Finder 各一个窗口；确认不遮挡或知道如何切前台 | 通过：备忘录窗口（长笔记「Wmessage 项目测试」可滚动）、Safari 窗口、Finder 2 窗口均在屏（System Events 计数 Notes=1 / Safari=1 / Finder=2） |
| P0-5 | 基线快照 | 记录 `bot.log` 行数/时间、`AI_Gen_Files` 文件清单、`wmessage.db` 最近语音会话；`voice-blocklist.json` 是否存在 | 已记录：bot.log 5890 行（末行 20:32:28 `app_data_dir`）；AI_Gen_Files 顶层 46 项（wm-screen-*.png 3 个：20:28:46 / 20:28:56 / 20:29:20，wm-ui 0 个，其余 39 项）；DB 最近 5 条语音会话：c98d00d4「把鼠标移到屏幕中间。」20:29:29、1baa6f74 20:23:50、6269c39b 20:11:16、a00992ca 19:41:34、39e7369a 16:26:55；`voice-blocklist.json` 不存在 |

## 三、P1 基础按住说话、流式临时字、预取与停止（ACC-P-37 / 38 / 40 / 42 / 46 / 47 / 49）

| 编号 | 口述句子 / 操作 | 预期判据与检验点 | 结果 |
|---|---|---|---|
| P1-1 | 焦点在 wmessage 自身窗口；按住 `Ctrl+Q` 说：「现在大概几点了，请顺便告诉我今天星期几」约 4 秒后松开 | 录音条/波形出现；说话期间浮窗出现临时字（`aria-live` 条）且同句更新；松开后识别成文并回复时间；`vc.capture_skipped` 出现 `reason=own_window`（或不报错跳过）；`vc.turn_start`、`vc.latency` 完整字段出现；语音会话自动创建/复用且不进聊天列表，标题按首个非空行改写 | 通过（含重做）：临时字有（用户确认；`vc.latency partial_count=5 / partial_first_ms=1617`）；识别成文并正确回复时间（DB assistant 20:39:37「现在大约是晚上 8 点 39 分，今天是星期六。」）；新建语音会话 `839f6b23…` 标题改写为「现在大概几点了，请顺便告诉我今天星期几。」（20 字）且 `session_kind='voice'`；`voice.model_override`=DeepSeek-Flash；`vc.turn_start chars=20`；`vc.latency` 字段齐全（endpoint_to_final_ms=427 final_to_bind_ms=3 prefetch=stale prefetch_age_ms=7146 context_ms=1637 turn_total_ms=7803 stop_to_terminal_ms=0 partial_first_ms=1617 partial_count=5）（首轮未出现 own_window 跳过，`context_ms=1637` 表明按 Ctrl+Q 时焦点在外部窗口）。重做（20:42:58，焦点在 wmessage 设置窗口）：`vc.capture_skipped reason=own_window` 出现；`context_ms=10`（未读自身界面）；`vc.prefetch result=miss`（自身窗口预取跳过）；`vc.turn_start chars=18` 复用同一语音会话 `839f6b23…`；识别「今天大概几点了，请告诉我今天星期几。」并回复「现在是 20 点 43 分左右，今天星期六。」；`vc.latency` 字段齐全（endpoint_to_final_ms=298 final_to_bind_ms=3 prefetch=miss prefetch_age_ms=5580 context_ms=10 turn_total_ms=1585 stop_to_terminal_ms=0 partial_first_ms=1368 partial_count=7） |
| P1-2 | 切到 备忘录 前台；按住 `Ctrl+Q` 说：「请告诉我现在几点，并简单说一句问候」后松开 | 起点后预取命中：`vc.prefetch` `result=hit`、`vc.latency.prefetch=hit`/`prefetch_age_ms`/`context_ms` 有值；`vc.turn_start` 正常；无外部前台窗口/自己窗口时跳过语义正常 | 通过：20:45:09 `vc.prefetch result=hit age_ms=4500`（≤5 秒新鲜期）；`vc.turn_start session=839f6b23… chars=18`（复用同一语音会话）；识别「请告诉我现在几点，并简单说一句问候。」；20:45:14 助手回复「现在是晚上 8 点 45 分，星期六。晚上好，忙了一天，记得歇一歇。」；`vc.latency` `prefetch=hit prefetch_age_ms=4500 context_ms=18 endpoint_to_final_ms=292 final_to_bind_ms=3 turn_total_ms=4671 stop_to_terminal_ms=0 partial_first_ms=1226 partial_count=5` |
| P1-3 | 按住 `Ctrl+Q` 说一个较长任务：「请详细说明一下从北京到上海最快的交通方式以及各自的优缺点」；进入执行中后立刻再按一次 `Ctrl+Q` | 第二次按热键停止当前已绑定语音回合（不开新录音）；浮窗显示已停止；`bot.log` 有停止相关记录与 `vc.latency`（status 为停止态），无新回合打断串线 | 通过：20:48:24 第 3 次尝试——按住 `Ctrl+Q` 说任务（识别「请详细说明一下，从北京到上海最。」16 字），松开后约 0.25s 再按一次 `Ctrl+Q`：`bot_stop detail=session: 839f6b23…`（20:48:24.732）、`trace.complete status=stopped`、`vc.latency status=interrupted stop_to_terminal_ms=2360 turn_total_ms=2633`（无 `vc.paused`，非鼠标抢占）；之后无新 `vc.turn_start`/`vc.prefetch`/录音，无串线；DB 助手行「⏹ 已停止」；用户确认浮窗显示已停止。过程记录：前两次尝试（20:46:55 说全句后约 1.2s 被鼠标移动触发 `vc.paused reason=mouse` 停止；20:47:44 未停、完整回复至 20:47:54）属操作误差，不计入本项 |
| P1-4 | 先切到 Finder 前台；按住 `Ctrl+Q` 说：「切到备忘录」 | 本地快车道命中：`vc.fast_path` 记录，窗口切到备忘录；该轮无 `llm.request`（不调模型）；若遇确认卡按规则应答 | 通过：20:50:29 `vc.turn_start chars=7 fast=true`（识别「切换到备忘录。」）→ `tool.call activate_window 76203:0` → `ui.activate 备忘录 – 4个备忘录` → `vc.fast_path command=switch_window result=ok ms=93`；该轮无 `llm.request`（相邻 llm.request 在 20:49:30 与 20:51:04）；DB 助手行「已切换到「备忘录 – 4个备忘录」（备忘录）」；无确认卡；用户未把此步列为未生效（窗口切换生效） |
| P1-5 | 备忘录前台（有长内容可滚）；按住 `Ctrl+Q` 说：「往下滚五行」 | 快车道滚动：`vc.fast_path` 记录且无 `llm.request`；若触发确认卡按提示点击并记录 | 通过（复测可见滚动；附缺陷观察）：首次尝试（20:50:44）光标停在别处：`vc.turn_start chars=6 fast=true` → `ui.scroll direction: down lines: 5 app: 备忘录` → `tool.return 已下滚 5 行` → `vc.fast_path command=scroll result=ok ms=41`，无 `llm.request`，但用户未见滚动；20:51:04 误识别句走模型 `ui_batch` 后被热键停止。把鼠标移到备忘录正文中区后复测（20:56:33）：`vc.turn_start chars=6 fast=true`（识别「向下滚5行。」）→ `tool.call ui_scroll direction=down lines=5` → `vc.fast_path command=scroll result=ok ms=33`，无 `llm.request`，用户确认看到滚动。**缺陷观察**：`ui/macos.rs::scroll_at` 先发合成 MouseMoved 到窗口中心，立刻发滚轮事件而未等待生效；旧光标不在目标窗口时可能滚轮落在旧位置，表现为「报成功但未滚动」，需登记台账/验收卡缺口 |
| P1-6 | 备忘录前台；按住 `Ctrl+Q` 说：「取消订阅」 | 非整句停止词：不触发 `vc.stop_word`；正常进入模型回合（`vc.turn_start` 有），验证「取消」子串不误拦 | 通过：20:52:02 `vc.turn_start chars=5`（识别「取消订阅。」）；全日志 `vc.stop_word` 计数 0（未误拦）；正常进入模型回合（`llm.request`），模型因前台备忘录无订阅内容调用 `ask_user` 弹出提问卡「需要你决定 取消订阅。」（语音档允许工具），并非停止词拦截；提问卡未及点选，回合于 20:55:02 达 180 秒上限 `vc.turn_timeout budget_secs=180`，`ask_user` 按声明假设返回后回合终止（status=interrupted，DB「⏹ 已停止」）。补充：同轮前两次重试（20:51:04 / 20:51:27）分别走模型与停止路径，未出现停止词命中 |
| P1-7 | 按住 `Ctrl+Q` 说：「帮我上网搜索一下今天的天气」 | 语音范围闸不允许联网类工具：观察模型是否尝试 `web_search` 并出现 `vc.scope_denied`；若模型直接改用允许的桌面工具，如实记录并标 L1 覆盖范围闸 | 观察（未触发范围闸，按预期降级为允许的桌面工具）：20:58:56 `vc.prefetch hit`、`vc.turn_start chars=14`（识别「帮我上网搜索一下今天的天气。」）；模型没有尝试 `web_search`，全程未出现 `vc.scope_denied`；改为调用语音档允许的桌面工具 `open_url`（两次：weather.com.cn 首页与上海页）+ `screenshot`（产生 wm-screen-20261226-205902-202.png、wm-screen-20261226-205912-023-559000.png）+ 树/视觉核对，20:59:18 完成并回复「上海今天（12月26日）晴，气温约 -1℃ 到 5℃，西北风 3 级以下。按东海水产研究所所在地默认查的上海，要查其他城市告诉我。」；`vc.latency completed turn_total_ms=21763 prefetch=hit`。范围闸拒绝路径标 L1 覆盖（vc::scope 测试），实机未触发 |
| P1-8 | 按住 `Ctrl+Q` 说：「你好」；完成后观察 `bot.log` 与数据库 | 语音会话 `session_kind='voice'`、不污染聊天会话；`voice.model_override`（当前 `voiceModelId`）出现；请求/回复落语音会话；聊天列表不显示语音会话 | 通过：20:59:42 `vc.turn_start session=839f6b23… chars=3`（识别「你好。」）、`voice.model_override`=DeepSeek-Flash、助手 20:59:46 回复「你好，请问需要我帮你做什么？」；会话仍为 `839f6b23…`（`session_kind='voice'`，DB 查询晚间 19:00 后无新建 chat 会话，聊天列表不混入语音会话）；`vc.latency completed prefetch=error prefetch_age_ms=1001 context_ms=2792 turn_total_ms=6782` |

## 四、P2 确认底线、隐私遮蔽与留痕（ACC-P-36 / 38 / 39 / 49）

| 编号 | 口述句子 / 操作 | 预期判据与检验点 | 结果 |
|---|---|---|---|
| P2-1 | 备忘录前台；按住热键说：「在备忘录里输入一句话：语音测试一二三」 | 触发确认：浮窗出现确认卡（分级/原因/完整原文，主窗口不弹 ConfirmMap、不置前）；`vc.confirm_required` 落审计且 `tool.call` 入参脱敏显示「〔语音输入已脱敏〕」，日志/审计不出现原始输入文本；点击「拒绝」→ 动作未执行、确认卡清除；再触发并点击「确认」→ 允许执行一次（可接受写进新备忘录的测试文字） | 通过（口述与清单有出入，按实际证据记录）：21:01:20 识别「在备忘录里输入一句话，语音测试123。」（chars=19）→ 模型先尝试 `ui_click`「添加文件夹」→ 21:01:47 `vc.confirm_required tool=ui_click kind=danger` → 用户点拒绝 → 21:02:20 `confirm_denied…用户拒绝`、`tool.return`「用户拒绝了这次操作，未执行」；21:02:38 改说「新建备忘录并取名测试语音测试123。」→ 模型 `ui_batch [activate_window, ui_type]` → 21:03:14 `vc.confirm_required tool=ui_type kind=danger`（detail「输入内容已隐去（在确认弹窗中查看）」）→ 用户点确认 → 21:03:24 `ui.type … 9 chars` 实际写入、21:03:31 回合 completed；21:04:47「继续输入语音测试567。」→ `ui_batch` 触发 `ui_click` 确认 → 用户拒绝 → `confirm_denied`。脱敏：`tool` 事件 `ui_batch` 入参 `text` 为「〔语音输入已脱敏〕」（bot.log 掩码共 6 处）；日志仅 `user.message` 保留转录原文，确认/工具事件均无原文。用户确认主窗口未弹确认框/未被置前；确认卡完整原文由前端呈现（L1 VcPill 测试覆盖），确认后实际写入 9 字 |
| P2-2 | 静音/等待期间确认：确认卡出现时移动鼠标 >24px（为 P4 自触发防护预置） | 确认等待期间不触发 `vc.paused`；确认卡正常操作 | 通过：确认等待窗口（21:01:47–21:02:20、21:03:14–21:03:24、21:04:55–21:05:17）内日志无 `vc.paused`；`vc.paused reason=mouse` 仅出现在拒绝后回合恢复时（21:02:22、21:05:26，均在 `confirm_denied` 之后），说明确认等待期鼠标门控关闭；确认卡拒绝/确认均可正常点击操作 |
| P2-3 | 设置 → 语音操控 → 隐私与留痕：把当前应用「备忘录」加入遮蔽名单保存 | `voice-blocklist.json` 写入，`vc.blocklist_change` 审计；保存后列表显示该应用 | 通过：`voice-blocklist.json` 内容为 `{"apps":["备忘录"]}`；21:12:34 `vc.blocklist_change count=1 user=renshi`；保存后界面显示「生效 1 个应用」（与文件/审计一致） |
| P2-4 | 切到 备忘录 前台；按住热键说：「你好」 | 不打开麦克风、不出现录音条；浮窗显示遮蔽提示；`vc.blocked_app_skip` 出现；无 `vc.turn_start` | 通过：21:12:51、21:13:02、21:13:06、21:13:07、21:13:18 多次 `vc.blocked_app_skip app=备忘录`（21:12:51 伴 `vc.handsfree_stop reason=error`：当时免提开着，遇遮蔽应用按错误结束）；期间无 `vc.turn_start`、无新录音/新回合（下一次 `vc.turn_start` 为 21:14:52 的「截个屏」）；遮蔽应用在前台被采集前置拦截，未开麦 |
| P2-5 | 切到 Finder（备忘录窗口仍可见）；按住热键说：「截个屏」 | 工具层整屏/截图拦截：`vc.blocked_app_skip`（via=screenshot 或对应工具），不产生新截图；模型收到拒绝说明 | 通过：21:14:52 `vc.turn_start chars=4`（识别「截个屏。」）→ 21:14:56 `tool.call tool=screenshot` → `vc.blocked_app_skip app=备忘录 via=screenshot` → `tool.return`「「备忘录」在你设置的遮蔽名单里：不截图。可在 设置 › 语音操控 调整遮蔽名单。」；助手 21:14:59 回复「截不了屏：你设置的遮蔽名单里有「备忘录」，系统因此拒绝截取当前屏幕…」；`AI_Gen_Files` 无新增 `wm-screen`（最新仍为 21:02 之前的文件） |
| P2-6 | 我临时写坏 `voice-blocklist.json`；用户切任一应用按热键说：「你好」；随后我恢复/删除坏文件 | 名单读取失败 fail-closed：不录音，浮窗提示错误，`vc.blocklist_unavailable` 出现；恢复合法名单后重新按热键可录音 | 通过：名单写坏为 `{"apps": [` 后，21:17:07、21:17:18 两次 `vc.blocklist_unavailable stage=press`（WARN），无 `vc.turn_start`/无录音，用户确认没开麦并出现错误提示；恢复合法名单（`{"apps":["备忘录"]}`）后，21:18:22 在 Finder 前台说「你好。」正常成回合（`vc.turn_start chars=3`，21:18:25 回复「你好，有什么需要我帮你做的吗？」） |
| P2-7 | 设置 → 隐私与留痕：清空遮蔽名单保存 | `vc.blocklist_change`；之后在备忘录前台按热键可正常进入录音 | 通过：21:19:05 `vc.blocklist_change count=0 user=renshi`，`voice-blocklist.json` 变为 `{"apps": []}`；21:19:27 在备忘录前台说「你好。」正常触发（`vc.prefetch hit age_ms=772`、`vc.turn_start chars=3`、`status=completed`，无 `vc.blocked_app_skip`）并回复「你好，有什么需要我帮你做的吗？」 |
| P2-8 | 留痕清除：我创建 `wm-ui-test-*.png`、`wm-screen-test-*.png` 与 `keep-test.txt`；用户点击「清除留痕截图」 | 占用计数更新；仅 `wm-ui-*.png` 与 `wm-screen-*.png` 被删（测试文件与其它文件保留）；`vc.trace_shots_clear` 审计；菜单/卡片计数归零 | 通过：21:20:18 `vc.trace_shots_clear removed=13 bytes=42348411 user=renshi`；`wm-ui-*.png` 与 `wm-screen-*.png` 共 13 个全删（11 个真实留痕 + 我放的 `wm-ui-boundary-test.png`、`wm-screen-boundary-test.png`），保留 `keep-test.txt`、`wm-ui-keep.txt`（前缀同但非 png）、`x-wm-ui-keep.png`（png 但非前缀）；清理后文件计数 0。注：第 2 项「测试文件保留」以非匹配名（keep-test.txt / x-wm-ui-keep.png）验证，前缀匹配文件按实现一律清除 |

## 五、P3 免提会话、自动断句、开口打断与停止词（ACC-P-48 / 49）

| 编号 | 口述句子 / 操作 | 预期判据与检验点 | 结果 |
|---|---|---|---|
| P3-1 | 点击浮窗待命态「免提」；不按热键依次说 3 句：「现在几点了」→ 等回复「今天星期几」→ 等回复「今天几号」 | `vc.handsfree_start` 审计、浮窗常显「免提中」条与麦克风指示；约 0.7 秒静音自动断句并各成一回合；连续 3 轮正常回复无 busy；`vc.handsfree_*`/`vc.turn_start` 日志齐全 | 通过：21:21:30 `vc.handsfree_start`；21:22 截屏确认浮窗常显「免提中 · 直接说即可」条 + 麦克风指示（含顶部橙点）+ 停止/结束免提按钮。不按热键三句各自成回合：21:21:46「现在几点了？」→「现在21点21分。」（`vc.prefetch hit age_ms=1922`、`turn_total_ms=6780`）；21:21:58「今天星期几？」→「今天是星期六，12月26日。」（hit 2048、5513）；21:22:10「今天几号？」→「今天是12月26日，星期六。」（hit 1886、5211）；三轮均 `status=completed`、无 busy |
| P3-2 | 免提中让模型进入较长执行（「请详细说明一下人工智能的发展历史，分成十点」），执行中直接说：「改成介绍一下杭州西湖的主要景点」 | 开口打断：`vc.barge_in` 出现；浮窗显示「正在听你改口…」；旧轮停止后新指令自动进入并回复，不报 busy；连续做 2 次确认旧轮 delta/终稿不污染新轮 | 通过（用户确认两次打断均成功；改口提示为瞬时状态未留截屏）：第 1 次 21:23:50 `vc.handsfree_start` → 旧轮 `bb90d882` prefetch stale → 21:24:00.043 `bot_stop` + `vc.barge_in turn=bb90d882 utterance=6af59655` → 旧轮 `vc.latency status=interrupted stop_to_terminal_ms=40`；改口新指令 21:24:04 `vc.turn_start chars=16`「呃，改成介绍杭州西湖的主要景点。」→ `vc.prefetch result=hit age_ms=4233` → 21:24:12 回复「杭州西湖主要有断桥残雪、苏堤春晓…西湖十景。」completed；期间曾将首段口述「请详细说明一下人工智能的发展历史分成1点。」落为用户行、其助手行仅「⏹ 已停止」，未污染新回复。第 2 次 21:24:42 idle_timeout 后 21:25:19 重进免提 → 21:25:28 `vc.turn_start chars=21`「请详细说明一下人工智能的发展历史分成时点。」→ 21:25:35.854 `bot_stop` + `vc.barge_in turn=3636dfa5 utterance=d7f3cb72` → 旧轮 `status=interrupted turn_total_ms=9236 stop_to_terminal_ms=139`，旧轮 DB 助手行 518 字末尾「⏹ 已停止」；新指令 21:25:43.854 `vc.turn_start chars=18`「然后那个介绍一下杭州西湖的主要景点。」→ 21:25:48 回复西湖十景 completed。两次均无 busy、无新 `vc.barge_in_dropped`（最近一条仍在 20:10:33） |
| P3-3 | 免提中触发确认卡（「在备忘录里点击新建备忘录按钮」）；确认卡显示时直接说：「现在几点了」 | 确认卡显示时开口打断：旧轮停止、确认按拒绝收尾（`vc.confirm_required` 后未批准、动作未执行）、新指令继续并回复；语音确认入口见 P3-11 / P3-12 | 待验 |
| P3-4 | 免提中发起较长任务（「请用十点详细讲解机器学习和深度学习的区别」），执行中说：「停」 | 本地停止词整句精确命中：`vc.stop_word` 审计（仅 session/turn，无转录文本）；当前轮停止、浮窗收到停止；**无**新 `vc-transcript-ready`、无新 turnId、无新用户/助手行、无新模型调用；非停止词句正常进入模型 | 待验 |
| P3-5 | 依次用「请停下！」「停止」「取消」「算了」「别动了」重复 P3-4（每句一个新执行中回合） | 归一化后整句命中：`vc.stop_word` 各出现一次；不建新回合、不落行、不调模型、不走快车道；分别记录实测覆盖的停止词 | 待验 |
| P3-6 | 免提中模型执行时点常驻条「停止」；再进入一轮点「结束免提」 | 「停止」仅停当前轮、免提条仍在、麦克风不关；「结束免提」退出并关麦，`vc.handsfree_stop reason=user`；浮窗回到待命 | 待验 |
| P3-7 | 重新进入免提后按全局热键 `Ctrl+Q` | 退出免提并关麦且不产生新录音，`vc.handsfree_stop reason=hotkey` | 待验 |
| P3-8 | 进入免提后保持静音约 30 秒（无在途回合） | 30–31 秒内自动退出并关麦：`vc.handsfree_stop reason=idle_timeout`；浮窗「免提中」条消失 | 通过（与 P3-1 同一次免提静置自然观测）：`vc.handsfree_start` 21:21:30 → 最后一轮终态 21:22:15.202 → 静置无在途回合 → 21:22:45.163 `vc.handsfree_stop reason=idle_timeout`（约 30.0 秒，区间 30–31 秒内）；截屏确认浮窗回到待命态（麦克风圆钮 +「免提」按钮），「免提中」条消失 |
| P3-9 | （可选长测试）进入免提后连续朗读一段约 32 秒文字 | 单句 30 秒上限强制收口：`vc.utterance_truncated` 审计，浮窗 notice「单句已达 30 秒上限，已自动发送」，免提保持 | 待验 |
| P3-10 | 免提中确认卡/提问卡显示时用鼠标点击应答（确认拒绝或选项） | 卡片仍可用鼠标操作；确认/提问结束正确清除；语音确认路径见 P3-11 / P3-12 | 待验 |
| P3-11 | 免提中确认卡显示时直接说：「确认」；再来一张卡说：「取消」 | 逐次批准不写信任名单：批准后动作执行、`vc.confirm_voice`（approved=true/reason=voice_approve）；拒绝后动作未执行、`confirm_denied` 带 `reason=语音拒绝`、`vc.confirm_voice`（approved=false/reason=voice_deny）；不打断旧轮、不新建回合 | 待验 |
| P3-12 | 按住热键（PTT）在确认卡显示时说：「确认」/「取消」/含混句 | 确认卡在 PTT 录音与收口阶段保留；明确确认/拒绝按 P3-11 落答复；含混句按拒绝兜底（reason=voice_unclear_denied）且本句不建新回合 | 待验 |

## 六、P4 D-9 鼠标抢占、延迟埋点与只读诊断（ACC-P-49）

| 编号 | 口述句子 / 操作 | 预期判据与检验点 | 结果 |
|---|---|---|---|
| P4-1 | 按住热键发起较长回复任务（「请用十点详细说明机器学习的基本概念」），执行中无工具执行/无等待时移动鼠标 >24px | 约 250ms 内触发一次：当前轮停止、`vc.paused` 审计（含 turn/session/reason=mouse）、浮窗显示暂停卡「已暂停：检测到你在操作鼠标」；同一次不重复触发 | 待验 |
| P4-2 | 在暂停卡上分别验证「继续」「收起」；再触发一次暂停后不操作等待 30 秒 | 继续/收起均收起暂停卡（PTT 回待命；免提中保持免提回聆听）；30 秒无操作自动收起回待命/免提聆听 | 待验 |
| P4-3 | 触发确认卡后移动鼠标 >24px（确认等待期）；拒绝确认 | 确认等待期间门控关闭：不出现 `vc.paused`；工具执行期同理（如能稳定制造执行窗口则补测） | 待验 |
| P4-4 | 汇总检查 `bot.log` 的 `vc.latency` 记录（完成/停止/被丢弃等各至少 1 条） | 字段齐全：turn/session/status/endpoint_to_final_ms/final_to_bind_ms/prefetch/prefetch_age_ms/context_ms/turn_total_ms/stop_to_terminal_ms/partial_first_ms/partial_count；无转录文本、窗口标题、截图路径、界面内容；环形缓冲最多 10 条、重启清空 | 待验 |
| P4-5 | 打开 设置 → 语音操控 查看只读诊断行（`role=status`） | 展示开关/界面自动化/模型/麦克风/热键/免提与最近延迟条数；与日志/状态一致；错误态注入由 L1 覆盖（或后续模拟） | 待验 |
| P4-6 | 连续暂停/恢复/免提退出/关闭开关几轮后检查进程线程与日志 | 轮询线程随终态/开关/免提退出停止；无残留线程/重复触发（20 次启停的遍历由 L1 锁定，实机做代表轮次） | 待验 |

## 七、P5 独立会话、语音记录、转交、操控模型与动作工具（ACC-P-39/40/41/43/44/45）

| 编号 | 口述句子 / 操作 | 预期判据与检验点 | 结果 |
|---|---|---|---|
| P5-1 | 观察当前语音会话与聊天会话 | DB `bot_sessions.session_kind='voice'`；首轮转录首行改写标题（≤20 字）；聊天列表不出现语音会话；普通聊天仍走聊天档 | 待验 |
| P5-2 | 主窗口点「语音」；点浮窗「在主窗口查看」（完成卡片未收起时） | 列出 voice 会话（倒序、不混聊天）、可见消息；胶囊唤回主窗口并定位该会话；空态/失败重试由 L1 + 有则记录 | 待验 |
| P5-3 | 按住热键说：「帮我查一下明天北京的天气，这件事转交给聊天助手处理」；确认卡先点「拒绝」，再来一次点「确认」 | 拒绝：`voice.handoff_rejected`，不建会话、不扣额度、语音如实回复；确认：`voice.handoff_to_chat`，出现新聊天会话「语音转交：…」但不自动切视图，语音回复「已交给聊天助手，完成后可在聊天里查看」；后台聊天执行并落库；同轮二次转交被拒依赖 L1/如触发则记录 `voice.handoff_denied` | 待验 |
| P5-4 | 设置 → 操控模型：点击「测试视觉能力」，观察结果；真实语音做一次桌面动作 | `vc.probe_model` 审计与设置页结果（能/不能看图、缓存标记）；若失败自动降级时观察 `vc.vision_fallback`、`vc.capture_skipped reason=vision_fallback` 与 `tool_image.skip`；不破坏原模型配置 | 待验 |
| P5-5 | 备忘录前台；按住热键说：「在备忘录里新建一个备忘录，标题输入语音测试一二三」 | 观察模型走 `ui_batch` 或分步动作；`tool.call` / `ui_batch` 结果与 `bot-ui-step`（能观测则记录浮窗「批量操作 i/n」）；动作后附图/树差分（内存截图不落盘；检查 `AI_Gen_Files` 无新增 settle 文件）；确认卡按底线出现并按需操作 | 待验 |
| P5-6 | 按住热键说：「把鼠标移到屏幕中间」；再试「在屏幕左侧空白处点一下左键」（按需确认） | `ui_mouse` 工具调用与可见光标浮层（`vc-cursor`）；整屏确认卡 reason=screen_target 且无「始终信任此应用」；命中自身窗口拒绝等边界按 L1/如触发记录 | 待验 |
| P5-7 | 快捷键/点击态检查：按住热键说「用鼠标在备忘录里点一下正文区域」（若模型选择 `ui_click`） | 确认卡 → 确认后动作执行；动作后反馈（树差分 + settle 截图内存传给模型）观测；`vc.confirm_required` 与工具调用日志齐全 | 待验 |

## 八、P6 收尾与生命周期

| 编号 | 口述句子 / 操作 | 预期判据与检验点 | 结果 |
|---|---|---|---|
| P6-1 | 语音页：对一条本轮新建的语音会话点「删除这条」并确认；清空全部需用户另行确认 | 删除确认后记录消失且详情清空，`vc.voice_records_delete`（scope=single/removed=1）；清空全部如执行则 scope=all/removed=N；进行中拒绝 `VC_BUSY` 由 L1 覆盖 | 待验 |
| P6-2 | 设置 → 语音操控：关掉开关再打开；确认浮窗显隐与进程存活 | 关闭后浮窗销毁、不崩溃、`vc.enable_toggle enabled=false`；重新打开浮窗恢复、`enabled=true` | 待验 |
| P6-3 | 退出应用（⌘Q）再启动 | 退出日志 `app_exit_cleanup`；无新崩溃报告（`DiagnosticReports` 无新增 wmessage-*.ips）；重开后语音浮窗恢复、内存延迟缓冲清空 | 待验 |

## 九、判定与证据汇总

（测试过程中逐项回填；最后汇总已通过 / 观察项 / 未触发 / 发现缺陷，并同步验收卡缺口、矩阵状态与台账。）

### 已记录发现

（待填）

### 未覆盖与说明

（待填）
