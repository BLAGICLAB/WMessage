# 语音操控开发计划（2026-12-24）

> 状态：**执行中**。按 [VOICE-CONTROL-DESIGN-2026-12-23.md](./VOICE-CONTROL-DESIGN-2026-12-23.md) §12 的推荐值执行（D-1 路线 A / D-2 按住说话 / D-4 只看前台 / D-5 本地识别 / D-6 语音会话不可逆一律确认 / D-7 工具范围桌面组 / D-8 `ui_key`+`ui_scroll` / D-9 鼠标抢占 / D-10 留痕+一键清除 / D-11 指定模型+视觉探针 / D-12 先落内核 / D-13 胶囊在桌面浮窗（2026-12-24 按用户要求由主窗口内调整）/ D-14 不播报）。
> **2026-12-26 后续计划**：路线 A+ 第一阶段（实时聆听内核 + 预取 + 免提/插话打断 + D-9/停止词/诊断）方案与验收见 [VOICE-CONTROL-A-PLUS-PHASE1-2026-12-26.md](./VOICE-CONTROL-A-PLUS-PHASE1-2026-12-26.md)（批 1~4 已实施；2026-12-26/27 L2 实机 49 项 46 通过、P3-5 未通过 → 台账 VC-21，报告 `docs/realmachine-voice-2026-12-26.md`；路线 B 暂不做）。
> 代码现状按 2026-12-24 工作区（v0.7.0，头部 `6fe54955`）核对。本文件只记「怎么分批、每批动哪些文件、过哪些门禁」；设计与依据看方案与调研文档。

## 0. 批次总览

> **进度（2026-12-24）**：批 1 ✅ / 批 2 ✅（含切片 1+2） / 批 3 ✅ / 批 4 ✅（采集 + VAD + 状态机 + 热键 + 模型下载 + 胶囊六态 + ASR DSP：fbank→LFR→CMVN→四输入 ONNX→CTC 解码；VAD 补 64 样本上下文、PTT 事件串行、模型就绪缓存、胶囊改桌面浮窗）。改造阶段 A ✅（两键热键配置 + 浮窗文字/回复投影 + 420×420 多屏锚定，见 §6）；阶段 B ✅ 核心 + 波形 + 自动收起（`vc-partial` 已于 2026-12-26 补上，见 §13；拖动/位置记忆未做，见 §7）；浮窗提问卡 ✅（`ask_user` / MCP 输入请求的问题与选项投影、选项直接作答，见 §8）；设置页语音操控分区打磨 ✅（见 §9）；`ui_batch` 确定性动作批次 + 生产语音回合接入 VC 会话 ✅（`bot_chat(voiceTurnId)` → `begin_vc_turn`、屏幕上下文读后即焚注入、guard 兜底；见 §10）。真机 macOS 验证已完成（真实 HOME + 麦克风，含录音/波形/同热键停止/自动收起，见 §7）；生产语音全链路与 `ui_batch` 真机仍欠（见 §8/§10「未实机覆盖」如实声明）；Windows 实机未验证。
>
> **2026-12-25 审计更正**：发现 F-01~F-18 的修复状态与未实现项挂账以 `docs/VOICE-AUDIT-2026-12-25.md` 与 `docs/OUTSTANDING-LEDGER-2026-11-21.md` §二 E 为准；本文件中批 2 明细的部分计划项未按原文落地（见 §2 注记）；D-9 鼠标抢占、R6 诊断卡与 `vc-caption` / `vc-error` 仍未实现（`vc-partial` 已于 2026-12-26 落地，见 §13）；D-11 操控模型+视觉探针已于 2026-12-25 落地（`vc/model.rs`，见 `SPEC.md` 6-149 与 ACC-P-43）；动作后截屏看图已于 2026-12-25 落地（见 `SPEC.md` 6-150、ACC-P-44 与 §11）；上轮只读审计 P1（N-01 转交确认与每轮 1 次上限）与 P2/P3（N-02~N-06、N-08、N-09）整改已合入 `7c929519`，见 §11.1 与台账 §三对应行。

| 批 | 内容 | 交付形态 |
|---|---|---|
| 批 1 | 桌面工具八件套：`ui_key` / `ui_scroll`（含语音会话的不可逆确认底线、`vc/` 会话登记与策略内核） | 可独立交付：普通聊天立即能用按键与滚动；语音会话的判定内核就位 |
| 批 2 | VC 会话内核（无音频）：runner（识别文本 → 装上下文 → 走聊天发送链）、工具范围闸、会话预算、动作后截图回图、`BotConfig.voiceControl` 配置块与命令 | 后端全链可测（识别与模型按方案 §9.1 用桩）；无音频入口，功能暂不可从界面发起 |
| 批 3 | 前端：状态胶囊、设置分区（开关/热键/遮蔽名单/操控模型）、`vc-*` 事件、错误码 TS 同步 | 界面可见（入口仍待批 4 的音频） |
| 批 4 | 语音内核（VOICE-INPUT-DESIGN 的 Phase 0/1）：cpal 采集、Silero VAD、SenseVoice ONNX、模型下载脚本、热键松开事件 | 依赖真机（麦克风权限）与模型下载，**不在本会话**；落地后 `vc_press` 即通 |

分批的理由：批 1 与音频无关、对现有用户就有价值（机器人从此能按回车和滚动）；批 2 是纯后端管线，方案 §9.1 明确了「识别与模型都用桩」的测法；批 4 的模型下载（约 230MB）与麦克风权限只能在真机做。

## 1. 批 1 明细

**新文件**（均 ≤1500 行，测试同级）：

| 文件 | 职责 |
|---|---|
| `src-tauri/src/vc/mod.rs` | 模块根：`VC_SESSIONS` 会话登记（register / unregister / is_vc_session）——批 1 只落登记与判定，runner 批 2 接入 |
| `src-tauri/src/vc/policy.rs` | 纯函数：不可逆动作词表判定（中英文、英文整词）、`ui_key` 的不可逆判定、语音会话确认口径（可信应用里不可逆仍确认） |

**改动文件**：

| 文件 | 改动 |
|---|---|
| `src-tauri/src/ui/mod.rs` | `UiKey` 枚举 + `parse_ui_key`（键名白名单，纯函数）+ `send_key` / `scroll_window` 分发；接线守卫测试加两件 |
| `src-tauri/src/ui/macos.rs` | 键码表（kVK_*）、Cmd 组合键（`set_flags`）、滚轮（先移光标到窗口中心再发滚轮事件）；AX 冒烟测试不动 |
| `src-tauri/src/ui/windows.rs` | VK 码表、Ctrl 组合键、`SetCursorPos` + `MOUSEEVENTF_WHEEL` |
| `src-tauri/src/bot_ui.rs` | `tool_ui_key` / `tool_ui_scroll`：总开关闸、窗口闸、前台闸（锁内复检）、确认闸（白名单 ∪ 语音会话不可逆）、留痕截图与审计；六件套点击/输入的确认判定接入 `vc::policy` |
| `src-tauri/src/lib.rs` | `mod vc;` |
| `src-tauri/src/bot/registry/schemas.rs` | `SCHEMA_UI_KEY` / `SCHEMA_UI_SCROLL` + 两行 `ToolDef`（追加表尾，`BUILTIN_TOOL_COUNT` 70 → 72） |
| `src-tauri/src/bot/registry/handlers.rs` | 两个转发器 |
| `src-tauri/src/bot/registry/groups.rs` | `desktop` 组 11 → 13 件 |
| `src-tauri/src/bot/registry/registry_tests.rs` | +39 → +41（主可见 67 → 69） |

**文档同步**（同批提交）：

| 文档 | 改动 |
|---|---|
| `docs/agent-audit-sop-zcode.md` | 工具总数 70 → 72 与注记（`audit_sop_baseline` 对拍） |
| `docs/rust-bot-architecture.md` | §1 树行更新（bot_ui / ui/* 行数与职责）、§6.4 加 `vc/mod.rs` / `vc/policy.rs`、文件总数（`audit_module_map` 对拍） |
| `SPEC.md` | :136 与附录 :322/:325 的六件 → 八件、按键与滚轮语义、Enter 确认口径 |
| `docs/TOOL-EXECUTION-FACT-SHEET-2026-10-30.md` | 工具表加两行（闸序不变：仍是「工具自己的闸」层） |
| `docs/acceptance/event-names.md` | `ui.key` / `ui.scroll` 审计事件 |
| `AGENTS.md` | 地图登记三份文档（方案标「已开始实施」） |

**门禁**：`cargo test --lib`（新策略/白名单纯函数测试 + 既有 2000+ 全绿）、`cargo clippy -- -D warnings`、`bash scripts/test-fast.sh`。

**不做**（批 1 内）：不改 dispatch 闸序（范围闸属批 2）；不动 `MAX_ROUNDS` 等常量（无 SOP 联动）。

## 2. 批 2 明细

**进度（2026-12-24）**：切片 1 已落地——范围闸（`vc/scope.rs` + dispatch 0.58 步）、
改动类动作预算（`VC_MAX_MUTATING_ACTIONS=12`，确认过了才计）、屏幕上下文装配
（`vc/context.rs`，界面树文本 + 显式截断）、runner（`vc/runner.rs`，prepare 内核
Err 零副作用 + guard Drop 注销 + run 薄壳）、`bot_chat_entry` 转 `pub(crate)`。
**切片 2（后已落地，见 §10）**：窗口截图（macOS CGWindowID 定位 / Windows PrintWindow +
`Win32_Graphics_Gdi` 特性）、截图内存直通进消息（`media.rs` 加 PNG 字节编码 +
发送链注入点）、桩转录集成测试（方案 §9.1）。
**看屏方式已裁决**：录屏 vs 截图的对比见
[VOICE-CONTROL-SCREENCAST-RESEARCH-2026-12-24.md](./VOICE-CONTROL-SCREENCAST-RESEARCH-2026-12-24.md)
（S-1 推荐采纳「变化触发 + 动作后 settle 终帧」两个思想进窗口截图；S-2 推荐不做录屏，
维持 D-1 A + 截图路线，realtime 视频流维持另立评估）。两项拍板后已按此实施（截图 / 树差分 / 内存槽注入与生产接入见 §10）。

- `src-tauri/src/vc/context.rs`：前台窗口树文本装配（150 行 / 6000 字符裁剪）+ 窗口内存截图（macOS `screencapture -l`、Windows 进程内截图）+ 缩放（复用 `image`）。
- `src-tauri/src/vc/runner.rs`：识别文本 → `VC_SESSIONS` 登记 → 组装内容部件 → 走 `bot_chat` 发送链；回合结束注销。
- `src-tauri/src/bot/dispatch.rs`：范围闸一步（VC 会话内非桌面组工具硬拒，位置在休眠组兜闸之后）；`docs/TOOL-EXECUTION-FACT-SHEET` 闸序同步。
- `src-tauri/src/bot/constants.rs`：`VC_MAX_MUTATING_ACTIONS=12`（已落地）/ `VC_TURN_TIMEOUT_SECS=180`（**当时未落地**：2026-12-25 审计核对全仓无此常量，修复轮已补 `VC_TURN_TIMEOUT_SECS` + 180s 回合超时看门狗并同步 SOP 常量表）。
- ~~`src-tauri/src/bot/config/types.rs` + `commands.rs`：`voiceControl` 块（开关、遮蔽名单、操控模型）+ `preserve_non_ui_fields`；`vc_settings_get/set` 命令注册。~~ **2026-12-25 审计更正：未按此落地**——实际语音开关走 `vc-enabled.flag`（`vc_get_enabled` / `vc_set_enabled`），热键与自动收起走 `voice/hotkey.rs` 的 `vc-settings.json`（`vc_hotkey_*` / `vc_auto_collapse_*`），遮蔽名单走 `voice-blocklist.json`（修复轮补 `vc_blocklist_get/set`），留痕截图走 `vc_trace_shots_info/clear`；无 `BotConfig.voiceControl` 块与 `vc_settings_get/set` 命令；操控模型与视觉探针后来独立落地（`vc/model.rs`：`vc_voice_model_get/set`、`vc_probe_model`、自动降级，见 ACC-P-43），不走该配置块。
- `src-tauri/src/error.rs`：`VcDisabled` 等错误码 + 前端 `errorHandler.ts` 同步（`audit_error_codes` 对拍）——**2026-12-25 审计更正：当时只有 `VcHotkeyTaken`**；修复轮补 `VcDisabled` / `VcUiAutomationOff` / `VcMicDenied` / `VcModelUnavailable` / `VcBusy` 并同步 TS。
- `bot_ui.rs`：VC 会话里动作后截图放进 `ToolResult.images`（模型看得见自己点完的效果）。
- 测试：policy/预算/范围闸单测 + 桩转录集成（方案 §9.1）。

## 3. 批 3 明细

**进度（2026-12-24）**：已落地——设置分区「语音操控」（紧跟在「机器人」下方：开关
二次确认、前置状态、口径说明）、桌面胶囊浮窗（独立透明置顶小窗常驻桌面右下角，
点按唤回主窗口并深链设置分区；开关关闭即销毁）、`vc/config.rs` 开关后端（flag +
命令 + 审计 + `pill::sync` 浮窗同步）、`initialSection` 深链。
**两处对设计的偏离**：①开关存储用标志文件（`vc-enabled.flag`，与 py / services / ui
三个默认关模块同款惯例），不用设计写的 BotConfig.voiceControl 块——布尔开关没有
设置表单字段要保，preserve_non_ui_fields 是死重；②VcContext.tsx 不做（主窗口不再
挂胶囊，浮窗入口只此一处，invoke+listen 各 20 行，Context 是无消费方的间接层）。
**待批 4**：胶囊会话六态（需要 `vc-state` 等事件，音频内核一起）、🎙 消息标记、
热键配置 / 遮蔽名单 / 操控模型 / 诊断行。

`src/components/VoiceControl/`（VcPill、VcContext、useVoiceControl）、`SettingsPage/VoiceControlSection.tsx`、`SECTIONS`/`SectionKey`、`useSettingsToggles.toggleVoiceControl`、ChatPanel 🎙 标记；事件 `vc-state`/`vc-partial`/`vc-caption`/`vc-confirm`/`vc-error`；`App.navigation.test`、`SettingsPage.test` 同步。

## 4. 批 4（不在本会话，依赖清单）

cpal（新依赖，需 `x86_64-pc-windows-gnu` 交叉编译验证）+ Silero VAD ONNX + SenseVoice ONNX（模型约 230MB，落数据目录不进仓库，下载与校验脚本随批）+ 识别解码（Fbank/LFR/CTC + token 表）+ 全局热键松开事件。按 [VOICE-INPUT-DESIGN-2026-12-17.md](./VOICE-INPUT-DESIGN-2026-12-17.md) Phase 0/1 执行；真机项（麦克风权限、延迟实测）完成后 `vc_press` 即通。

## 5. 风险与边界（本会话内如实声明）

- 批 2 之前，语音操控**没有可用的发起入口**：不产「看起来有开关但点了没反应」的半成品界面，前端（批 3）跟随批 2。
- `ui_key`/`ui_scroll` 的平台注入（键码、滚轮）本机只能编译验证 + AX 冒烟；实机按键/滚动行为按批 4 验收卡一起跑。
- 方案 §10 Phase 0 的实测项（截图耗时、树规模、模型一步延迟、抢占误报率）在批 4 真机阶段补。

## 6. 两键热键与浮窗改造（阶段 A，2026-12-24）

> 状态：**已实施**；方案与依据见 [VOICE-CONTROL-HOTKEY-OVERLAY-REDESIGN-2026-12-24.md](./VOICE-CONTROL-HOTKEY-OVERLAY-REDESIGN-2026-12-24.md) §3.6。阶段 B（macOS `NSPanel` 非激活/全屏覆盖、Windows noactivate、同热键停止、真实波形、自动收起）见 §7；`vc-partial` 已于 2026-12-26 落地（见 §13），拖动/位置记忆未做。

**落地内容**：

- **热键可配置**：新增 `src-tauri/src/voice/hotkey.rs`（平台默认两键：macOS `⌃V` / Windows `Ctrl+Q`；旧三键兼容预设 macOS `⌃⌘V` / Windows 与其它 `Ctrl+Alt+V`；单源 W/N/T 冲突校验 + 系统保留键拒绝 + 应用级警告；`vc-settings.json` 原子持久化；开启态事务注册/切换/回滚；`vc_hotkey_get` / `vc_hotkey_set`；审计 `vc.hotkey_change`）；`startup/services.rs` 抽出 W/N/T 单源供注册与校验共用；`lib.rs` 按当前 PTT 快捷键分发按下/松开；`vc/config.rs` 开关开启先注册热键再落 flag、关闭先删 flag 再注销；错误码 `VcHotkeyTaken`（Rust + TS `VC_HOTKEY_TAKEN`）；设置页新增热键卡片（当前键位、预设、录制改键、恢复默认、注册状态、警告/内联错误）。
- **浮窗投影**：`voice/mod.rs` 的 `vc-transcript-ready` 改带 `turnId`；ChatPanel 接入 `{turnId,text}` 并把 `vc-turn-accepted/rejected/failed` 回执发给浮窗（`sendText` 三个预检分支 + `runChat` 入口守卫 + `full.busy` + `catch`）；`useVcPillState` reducer 订阅既有 `bot-*` 广播，按 `turnId`/`sessionId`/`seq` 过滤去重，工具事件映射动作人话字幕，终态后只收一次 assistant 终稿，8 秒握手超时兜底；`VcPill` 七态卡片（识别文字、执行字幕、固定 112px 回复区滚动、停止/取消/在主窗口查看/收起）；新增 `vc_pill_open_main { sessionId? }`。
- **尺寸与多屏**：`voice/pill.rs` 上限 `420×420`；按下热键时按鼠标所在显示器锁定锚定屏，换屏强制重定位并重置 `LAST_SIZE`；固定回复区 + 前端仅阶段切换触发 `vc_pill_resize`；无显示器回落 `(20,20)`。

**验收**：`bash scripts/test-fast.sh` ✅；`bash scripts/test-all.sh` ✅（cargo nextest 3033 passed / 14 skipped；vitest 150 文件 1536 passed；tests-audit 12 个 pytest + 4 个独立守卫脚本全过）；实机 macOS 验证记录见下；Windows 实机本机无法验证（如实声明：默认 `Ctrl+Q`、`RegisterHotKey` 冲突/松手轮询与多屏 DPI 需在 Windows 机器复核）。

**实机 macOS 验证记录（2026-12-24，debug 构建 + Vite dev，隔离 `HOME=/tmp/wm-verify-home`，未改 live 数据）**：

- 浮窗：预置 `vc-enabled.flag` 启动后右下角出现待命圆形胶囊（落在工作区右下角、Dock 上方）；按下注册的默认 `⌃V` 触发前置检查失败，胶囊切成错误条（`语音操控以「允许机器人操作桌面界面」为前置…`）并自动调整尺寸且保持右下角锚定；点按胶囊后主窗口带到前台并深链「设置 › 语音操控」，热键卡片随即可见。测试期间系统钥匙串授权弹窗按约定未代点（未影响上述全局热键与 WebView 交互验证）。
- 热键：卡片默认显示当前 `⌃V·当前`、预设 `⌃Q` / `⌃⌘V`、恢复默认（`⌃V`），状态「已注册」，并显示应用级警告「`⌃V` 在终端里是 quoted-insert…」；点 `⌃Q` 后 `vc-settings.json` 落盘 `control+KeyQ`、日志 `vc.hotkey_change | hotkey=⌃Q`，旧键 `⌃V` 不再触发 PTT、新键 `⌃Q` 触发；重启应用后持久化 `⌃Q` 自动注册（`⌃V` 无反应、`⌃Q` 触发），卡片仍显示 `⌃Q·当前` 与流控警告；点「恢复默认（⌃V）」写回 `control+KeyV` 并切回 `⌃V` 生效。
- 录制改键校验：`Ctrl+Alt+K` 内联报「只支持两键组合：一个修饰键 + 一个主键」、`Ctrl+Shift+K` 报「不支持 Shift 组合…」、`Ctrl+K` 报「`⌃K` 是 macOS 文本编辑快捷键」，三次均保留旧键 `⌃V`；`Ctrl+J` 接受并落盘 `control+KeyJ` + 审计 `vc.hotkey_change | hotkey=⌃J`，卡片显示 `⌃J` 已注册。
- 关闭开关：「已开启」点按后 `vc-enabled.flag` 删除、审计 `vc.enable_toggle | enabled=false`、浮窗销毁、`⌃J` 不再触发 PTT。
- 未实机覆盖（如实声明）：多显示器/混合 DPI 定位（本机仅单屏；锚定与换屏数学走单测）；真实语音转录→浮窗流式回复全链（需麦克风权限 + UI 自动化总开关 + 模型/LLM 会话，本轮以组件/reducer 测试覆盖七态、握手与事件投影，真机只验证到前置失败错误卡）；Windows 平台所有项（无法在本机执行）。

## 7. 原生非激活/全屏覆盖、同热键停止、真实波形与自动收起（阶段 B，2026-12-24）

> 状态：**已实施（核心 + 波形 + 自动收起 + 录音条单行宽度修复）**；方案与依据见 [VOICE-CONTROL-HOTKEY-OVERLAY-REDESIGN-2026-12-24.md](./VOICE-CONTROL-HOTKEY-OVERLAY-REDESIGN-2026-12-24.md) §3.6。未做：浮窗拖动/位置记忆、`set_ignore_cursor_events(true)` 点击穿透（`vc-partial` 流式识别文字已于 2026-12-26 落地，见 §13）。另 2026-12-25 审计登记仍未实现并挂账：D-9 鼠标抢占、R6 诊断卡、`vc-caption` / `vc-error`（`vc-confirm` 已在修复轮补上后端通知与浮窗待确认态，并已落地语音浮窗确认卡：确认只由浮窗呈现并可直接操作，见 §12；D-11 操控模型+视觉探针已于同批落地，见 ACC-P-43）。

**落地内容**：

- **原生非激活 / 全屏覆盖**：新增 `src-tauri/src/voice/pill_native.rs`（258 行）。
  - macOS：把 Tauri 创建的浮窗类替换为 `NSPanel` 子类 `WMessageVcPillPanel`（仅当新类实例大小与旧类逐字节一致才 `set_class`，否则返回错误走回退），覆写 `canBecomeKeyWindow` / `canBecomeMainWindow` 返回 `NO`、`_isNonactivatingPanel` 返回 `YES`；在保留原 styleMask 基础上叠加 `NonactivatingPanel`，`hidesOnDeactivate = false`，collectionBehavior 加 `CanJoinAllSpaces | Stationary | FullScreenAuxiliary | IgnoresCycle`，`setFloatingPanel(true)` / `setBecomesKeyOnlyIfNeeded(false)`；随后设 `level = NSStatusWindowLevel`（实机修正：`setFloatingPanel(true)` 会把层级重置回 floating=3，层级必须放在面板设置之后）；再在方法存在时经 SPI `_setPreventsActivation:YES` 同步 WindowServer 非激活标记（实机修正：AppKit 只在 NSPanel 初始化时打该标记，类替换后只改 styleMask 不会补打，点击透明边距仍会激活应用）。
  - Windows：窗口扩展样式叠加 `WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW`，`SetWindowPos(HWND_TOPMOST, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED)` 置顶；其它平台空操作。
  - `voice/pill.rs`：浮窗构建加 `.focusable(false)` / `.accept_first_mouse(true)` / `.visible(false)`，构建成功后先 `pill_native::apply` 再 `window.show()`（非激活标记要在首次进场前就位）；任何一步失败只 `log::warn` 并保留普通置顶浮窗，不阻断功能。
- **同热键停止**：`voice/mod.rs` 增加在途语音回合登记 `TurnTracker`（`track` / `bind` / `end` / `terminal_status` / `decide_press`）与 `vc_turn_bind` / `vc_turn_end` 命令。识别成功先在 `release_sync` 登记 turn 再发 `vc-transcript-ready`（先登记再发事件，避免热键抢跑）；按下 PTT 时 `decide_press`：已绑定会话 → 发 `vc-stop-requested` 给 `vc-pill` 并调 `bot_stop(Some(session_id))` 后返回 idle、不开新录音；识别已出但主窗口未回执 accepted → 忽略按下，10 秒超时释放（防热键永久失效）；无在途回合 → 正常走前置检查开录音。终态清理双保险：模型循环 `bot-turn-status` 终态与 panic 兜底调 `note_bot_turn_status`；前端 `vc-turn-rejected` / `vc-turn-failed` 回执调 `vc_turn_end`；关闭语音操控开关 `clear_tracked_turn`。`bot_slash::bot_stop` 与 `exec_steps::clear_for` 泛型化到 `R: tauri::Runtime`，`bot_stop` 经 `bot.rs` 门面 re-export 供 `voice` 族引用（`audit_bot_namespace` 要求）。前端 `VcPillWindow` 的 `vcBridge` 回执补 `vc_turn_bind` / `vc_turn_end`，`useVcPillState` 订阅 `vc-stop-requested` 把处理中卡片切到「正在停止…」。
- **真实音量波形**：`voice/audio.rs` 新增 `frame_level`（每帧 RMS × 4 夹到 0..1），cpal 回调把峰值写入 `Arc<AtomicU32>`（`fetch_max`，独立原子槽，不消费 PCM 帧通道）；`voice/mod.rs` 起独立线程每 50ms（约 20Hz）`swap(0)` 取峰值并广播 `vc-level { level }`，`release` / `cancel` 停掉该线程并补发 0。前端 `VcPill` 的 `RecordingBar` 在红点与计时之间显示 9 柱波形，每 80ms 采样最新电平滚动柱高（最低 15%），`vc-level` 非法载荷忽略；`.vc-pill-wave-bar` 高度过渡走 `--dur-chip` / `--ease-out` token，`prefers-reduced-motion` 下 `transition: none`。
- **完成后自动收起开关**：`voice/hotkey.rs` 的 `vc-settings.json` 升到版本 2，新增 `autoCollapse` 字段（默认 `false`，旧配置缺字段/损坏按关闭解析，且不影响热键字段读写）；新增 `auto_collapse_enabled`、`set_auto_collapse_with`、命令 `vc_auto_collapse_get` / `vc_auto_collapse_set`；改开关走 `op_lock`、保留当前热键、同值幂等不写审计，翻转落盘后审计 `vc.auto_collapse_change | enabled=... | user=...`，功能开启时向 `vc-pill` 广播 `vc-auto-collapse { enabled }`。设置页「语音操控」新增「完成后自动收起」卡片（`aria-label` / `aria-pressed` / 错误 `role="alert"`）；`useVcPillState` 挂载读设置并订阅广播，开启时 `phase === "done"` 停留 3 秒自动 `dismiss` 回待命（新状态/新回合取消旧定时器），错误卡片不自动收起。
- **录音条宽度修复（真机发现）**：真机从待命 52×52 窄窗展开录音条时，根容器 `inline-flex` 的 shrink-to-fit 受当前窗口宽度约束，内容先按 min-content 折行（「录音中 mm:ss」换行、「松开发送」竖排被裁切），`ResizeObserver` 又只上报折行后宽度形成局部稳定。修复：`VcPillWindow.tsx` 根容器加 `w-max`（按 max-content 量尺寸，不受当前窄窗口限制），`VcPill.tsx` 的 `RecordingBar` 根加 `whitespace-nowrap` 双保险；`VcPill.test.tsx` / `VcPillWindow.test.tsx` 各补一条回归断言。
- **文档与审计**：`docs/rust-bot-architecture.md` 登记 `voice/pill_native.rs` 与各改动文件行数（401 文件）；`docs/acceptance/event-names.md` 增 `vc.auto_collapse_change`、`vc-level`、`vc-stop-requested`、`vc-auto-collapse`（共 301 条）；设计文档与改造方案文档补阶段 B 落地状态。

**验收**：

- `cargo fmt --all -- --check` ✅；`cargo clippy --offline --all-targets -- -D warnings` ✅。
- `bash scripts/test-fast.sh` ✅。
- `bash scripts/test-all.sh` ✅：cargo nextest 3044 passed / 14 skipped；vitest 150 文件 1544 passed（含录音条宽度 2 条新测试）；tests-audit 12 个 pytest（71 passed）+ 4 个独立守卫脚本全过。
- Windows 交叉编译检查：`cargo check --offline --target x86_64-pc-windows-gnu` ✅（仅编译验证，Windows 实机行为无法在本机验证）。

**实机 macOS 验证记录一（2026-12-24，debug 构建 + Vite dev，隔离 `HOME=/tmp/wm-verify-home`，未改 live 数据）**：

- 环境：隔离 HOME 只读复制真实语音模型（VAD / SenseVoice / 词表）；因隔离 HOME 空白无默认钥匙串，新建隔离 `login.keychain-db`（未触碰真实钥匙串，事后 `security default-keychain` 复核）；临时隔离 keyring service 名验证「允许机器人操作桌面界面」开关（测后已还原补丁并清理隔离条目）；热键设为 `⌃J` 以便用合成按键驱动。
- 原生面板：`CGWindowListCopyWindowInfo` 显示语音浮窗 `layer=25`（修复前为 3，层级被 `setFloatingPanel` 重置）；辅助功能子角色为 `AXSystemDialog`（主窗口为 `AXStandardWindow`）；`bot.log` 无「应用浮窗原生增强失败」告警。
- 全屏覆盖：Safari 全屏（1920×1080）时浮窗仍 `layer=25`，截图确认浮窗绘制在全屏 Safari 之上。
- 热键不抢焦点：Safari 全屏前台时用合成 Ctrl+J 长按触发全局热键，`lsappinfo front` 前后均为 Safari；`bot.log` 出现 PTT 警告确认热键已被处理。
- 非激活点击（对照实验）：修复前点击浮窗透明边距 (1850,932) 后前台从 Safari 变 wmessage；补上 SPI 同步后同点连续采样 t0.4 / t1.2 / t2.2s 前台均保持 Safari；点击按钮中心 (1874,955) 正常送达并触发 `vc_pill_open_settings` 把主窗口带到前台。
- 自动收起设置：设置页可见「完成后自动收起」卡片（默认「已关闭」）；点开启后 `vc-settings.json` 写入 `"autoCollapse": true`，`bot.log` 出现 `vc.auto_collapse_change | enabled=true | user=renshi`；重启应用后开关仍显示「已开启」（持久化）。
- 前置全链：`⌃J` 热键注册成功，按下后通过 vc 开关、UI 自动化开关、模型就绪、麦克风权限四道前置，走到 `audio::start_capture()`。
- 本轮隔离 HOME 验证时本机尚未接入音频输入设备（`AVCaptureDevice` 发现 0 个麦克风，cpal 报 `打开麦克风失败：读麦克风默认格式失败…coreaudio-rs`），因此录音态路径当时未走通；随后用户接入麦克风，在真实 HOME 实例完成验证，见「实机 macOS 验证记录二」。

**实机 macOS 验证记录二（2026-12-24 22:43–22:57，真实 HOME 当前 dev 实例，已接入麦克风；录屏 `/tmp/wm-watch/frames`（383 帧）与 `/tmp/wm-watch/video`（10 分钟滚动保留），热键 `⌃Q`、`autoCollapse=true`）**：

- 原生浮窗：`CGWindowListCopyWindowInfo` 显示「语音操控」`layer=25`（主窗口 layer 0）；待命 52×52（X=1848 Y=927），工作卡片 372×276；覆盖 Chrome/JD、Safari 与 wmessage 之上。
- 不抢前台：逐帧核对前台应用，22:44:29–22:45:29 为 MiniMax Code、22:52:10–22:52:30 为 Safari；热键触发、停止与自动收起期间前台不变，仅点「在主窗口查看」使主窗口到前台。
- 同热键停止：22:44:55.791 `bot_stop | detail=session: 0daf17368549441db51586208a94c3f7` → 22:44:55.895 `trace.complete status=stopped`；浮窗 22:44:56/58 显示「已停止」卡片，22:45:00 回待命。**发起方式无法从录像排他区分**（按 `⌃Q` 或点浮窗「停止」按钮；该时段视频段已被滚动清理，帧上无鼠标指针），同热键停止逻辑由 Rust 单测与本次动作链日志共同佐证。
- 真实语音与波形：三次真实录音（22:45:02–11、22:50:20–29、22:52:18–19）帧上均见红点 + 9 柱波形 + 计时 + 取消按钮，柱高随音量变化（22:50:27 与 22:50:29 对比）；三次转录均成功发出（`user.message` 22:45:12 / 22:50:32 / 22:52:20），无 PTT 错误。
- 自动收起：`vc-settings.json` 为 `{"version":2,"hotkey":"control+KeyQ","autoCollapse":true}`（`bot.log.old` 22:29:00 `vc.auto_collapse_change | enabled=true | user=renshi`）；录屏约 3 秒消失——停止卡片 22:44:56/58 → 22:45:00；trace 903 完成 22:50:08.4（视频 t=8.3 卡片出现，t=11.0 仍在，t=11.3 已回待命）；trace 904 完成 22:52:11.9（t=10.8 出现，t=14.0 消失，前台 Safari 不变）；trace 905 完成 22:53:53.1（22:53:53/55 可见，22:53:57 消失）。
- 真机发现缺陷：录音条从待命窄窗展开时宽度卡在约 150 逻辑像素，「录音中 mm:ss」折行、「松开发送」竖排被裁切（对应前文「录音条宽度修复」）。
- 非阶段 B 观察：22:52–22:53 `error.log` 有 `ui_type` 目标不在前台、`activate_window` 被系统拒绝、用户拒绝确认等告警（机器人操作桌面界面被前景闸拦下，属既有安全设计）；22:54–22:57 用户切系统设置开权限，23:00 重启 dev 实例，23:01/23:02 发起 trace 907/908（未录制，日志记录 907 完成于 23:01:47、908 完成于 23:05:39）。

**录音条折行修复与复验（2026-12-24 23:10–23:12，真实 HOME dev 实例 HMR 生效；录屏 `/tmp/wm-watch-fix/frames` 103 帧、`/tmp/wm-watch-fix/video` 6 段 20s mov；对比图 `/tmp/wm-watch-fix/before_after.png`）**：

- 三次合成 `⌃Q` 长按触发录音（23:11:00、23:11:40、23:12:12）：`CGWindowList` 录音窗 `W=246 H=48 X=1654 Y=931 layer=25`（待命 52×52 X=1848 Y=927），截图为单行「红点 + 9 柱波形 + 录音中 0:0x + 松开发送 + ×」，无折行/裁切。
- 后两次期间以 `say` 与 `afplay Glass.aiff` 播放系统声音，波形柱仍保持最小高度（系统外放未被麦克风拾取，合成音频未能驱动柱高变化）；柱高随音量变化由上述真实用户录音（22:50:27/29）与单测覆盖。
- 取消按钮实机：点 × 后立即回待命 52×52 X=1848 Y=927；两次均确认前台保持 MiniMax Code（`lsappinfo info -only name $(lsappinfo front)`），未产生 `user.message`、无新增 `error.log` PTT 告警——同时实机验证了非激活面板上的按钮点击与录音取消。
- 本轮复验后已停止录屏与抓帧进程（无残留 `screencapture`）；未提交用户真实会话消息。
- **仍未实机覆盖（如实声明）**：同热键停止的发起方式未能从录像排他区分（见上）；多显示器/混合 DPI 定位（本机单屏，走单测）；Windows 全部实机行为。

## 8. 浮窗提问卡（ask_user 选项投影，2026-12-24）

> 状态：**已实施**；用户反馈语音操控时机器人 `ask_user` 提问的选项不在浮窗显示、无法在浮窗里选择。设计与事件契约见 [VOICE-CONTROL-DESIGN-2026-12-23.md](./VOICE-CONTROL-DESIGN-2026-12-23.md) §4.8 / §6.2。

**根因**：`useVcPillState` 只订阅 `vc-*` 与 `bot-chat-delta` / `bot-tool*` / `bot-turn-status` / `bot-chat-report` / `bot-msg-upserted`，没有订阅 `bot-ask` / `bot-ask-resolved`；`VcPill` 的 working 卡片只显示「你说 + 动作字幕 + 回复区」；`VcPillWindow` 未接提问应答命令。后端 `bot-ask` / `bot-ask-resolved` 本来就经 `stream_log::emit_recorded` 全窗广播，浮窗只需消费。

**落地内容**：

- `src/components/VoiceControl/useVcPillState.ts`：`VcPillState.ask`（`questionId/question/why/options/assumption/source/resolved`）；reducer 新增 `ask_asked`（仅 `working` + 同会话；同 qid 幂等；选项 trim 去重；新提问替换旧卡）与 `ask_resolved`（按 qid 并入终态、已有终态不覆盖）；`turn_rejected` / `turn_failed` / `bot-turn-status` 终态清空 `ask`，`stop_requested` 保留到后端发 `expired`；订阅 `bot-ask` / `bot-ask-resolved` 并校验字段；`ask_user` 动作字幕改为「等待你回答」（原「需要你确认」与「正在…」连读不通）。
- `src/components/VoiceControl/VcPill.tsx`：`AskPanel` 提问卡（问题/原因/假设区 `max-h-[100px]` 内部滚动 + 选项区 `max-h-[132px]` 内部滚动，操作行固定在底部；选项即点即答；「按假设继续」/「忽略」+「在主窗口查看」+「停止」；点「停止」后卡面切「正在停止…」并禁用选项/假设按钮；提交中禁用并显示加载态、失败 `role="alert"` 两行内联提示并恢复可点）；`ResolvedAskRow` 结论行（与主窗口 AskCard 同口径，MCP 应答不回显应答值）；无选项提问提示到主窗口输入。
- `src/components/VoiceControl/VcPillWindow.tsx`：`onAskRespond` 统一调用命令——普通提问走 `respondTaskQuestion` → `ask_respond`（answer 带选项文本 / assume 传 `answer: null`），`source === "mcp_elicit"` 走 `elicit_respond`（选项文本 / 忽略传空串）。
- 后续已补齐（2026-12-25，见 §12）：语音会话的危险操作 / 文件访问 / 转交确认改为只在语音浮窗确认卡呈现并直接操作（拒绝 / 确认 / 始终信任 / 文件访问三选一）；主窗口 ConfirmMap 只承接普通会话，语音会话不置前主窗口、不广播 `bot-confirm`，浮窗不可见仍按默认拒绝兜底。
- 文档：`docs/VOICE-CONTROL-DESIGN-2026-12-23.md` §4.2 / §4.3 / §4.8 / §6.2 补浮窗提问卡落地口径。

**验收**：

- `npx tsc --noEmit` ✅；`npx oxlint src` ✅（仅仓库既有 warning，改动文件无新增）。
- `npm test` ✅：150 文件 1557 passed（新增 13 条：reducer 3、`VcPill` 7、`VcPillWindow` 3；覆盖点选项/按假设继续/MCP 忽略/错误恢复/无选项/expired/错会话与未知终态/停止禁用，以及 `ask_respond` 与 `elicit_respond` 的入参）。
- `python3 -m pytest` 12 个 tests-audit 用例 71 passed + 4 个独立守卫脚本全过（含 `audit_tauri_bridge` / `audit_file_size` / `audit_doc_claims`）。
- 视觉验证（临时 Vite 预览页 + 无头 Chrome，模拟 Tauri IPC 事件，测后已删除临时入口、进程与 profile）：420×420 窗口上限下，典型 4 选项提问 root 高 371、最坏长度（200 字问题 / 4×40 字选项）371、最坏 + 两行错误 411（≤ 420）、MCP 输入请求 245、已答结论行 + 回复区 332；题目区与选项区各自限高滚动，四选项在典型长度下全部可见。
- **未实机覆盖（如实声明）**：当前没有运行中的 Tauri dev 实例，未在真实浮窗窗口里点选项走 `ask_respond` / `elicit_respond` 端到端并观察主窗口 AskCard 同步收口与真实 Tauri 事件广播（`vc-pill` 窗口 invoke 权限与命令接线由单测锁定，主窗口 AskCard 事件消费为既有逻辑）；需重启 `npm run tauri dev` 后实测确认。Windows 未验证。

- **后续（2026-12-31）：提问卡字母徽标与语音作答**：提问选项按顺序加 A/B/C/D 字母徽标（`AskAnswerFields.tsx::askOptionLabel`，主窗 `AskCard`、通知页问题卡、浮窗 `AskPanel` 三处统一，不改 `bot-ask` 载荷），浮窗 `AskPanel` 加有选项/无选项/MCP 三套语音提示；作答录音期在题干滚动区顶部显示录音状态条/电平/临时字与「正在识别回答…」（`vcPillReducer.ts::askVoicePhase`），内容落在既有滚动区与状态行内，固定行高不变（未重新跑无头高度实测，如实声明）。在途语音回合挂出的待答提问支持语音作答（`voice/ask.rs`；PTT 按下转录音、免提开口先不打断，解析假设/字母/序号/选项原文，不明确 PTT 保留提问、免提强制打断 + 提问过期 + 本句作新指令；停止词优先；仅 `ask_user` 与 MCP elicitation 在途语音回合登记），审计 `vc.ask_voice`；方案 `docs/VOICE-CONTROL-ASK-VOICE-OPTIONS-2026-12-31.md`、`SPEC.md` 6-156、ACC-P-50。

## 9. 设置页语音操控分区打磨（2026-12-24）

> 状态：**已实施**；用户反馈设置页语音操控里模型状态「下载 / 就绪」字号不一致，且最后一个模型下载完成后没有变成「已就绪」；顺带打磨该分区。

**根因**：

- 字号不一致：模型行「下载」用 `.btn-sm-action`（`text-sm` 14px），「已就绪」用继承行 `text-xs`（12px）的 `.nm-tag`；状态切换时字号与盒尺寸一起跳。
- 第三行不就绪：`MODEL_ROWS` 的 `key` 写成后端下载 wire key `"sensevoice_tokens"`，状态读取 `status[key as keyof ModelStatus]` 取的是 `status["sensevoice_tokens"]`，而后端 `VoiceModelStatus` 序列化为 camelCase 的 `sensevoiceTokens` → 第三行永远 `undefined`（词表已在本机仍显示「下载」，`status.ready` 为真但行未就绪）。

**落地内容**（`src/components/VoiceControl/VoiceControlSection.tsx`）：

- `MODEL_ROWS` 拆 `key`（camelCase 状态字段，类型 `Exclude<keyof ModelStatus, "ready">`）与 `downloadKey`（后端 wire key，词表仍传 `sensevoice_tokens`）；第三行状态读到 `sensevoiceTokens`，下载完成后按响应/刷新切换为已就绪。
- 状态槽位统一为 `btn-sm-action nm-inset`（与下载/修改/授权等按钮同为 14px / 76×34），就绪用 `--success` 绿；「已开启 / 已授权 / 已就绪」共用同一槽位类，行标签统一 `text-sm`，尺寸注记 `text-xs`。下载中当前行保持不透明、其余行禁用变淡；进度条在首个进度事件前显示「正在连接下载源…」。
- 卡片对齐其他设置分区：各卡 `nm-card p-5` + `h2 text-lg font-semibold`；前置状态改用 Monitor 图标、未开启指引下沉为说明行；错误文案统一 `--danger`（原为弱化灰）并保留 `role="alert"` + 兜底文案；新增模型状态读取失败的「重试」入口与卡片汇总（`已就绪 n/3` / `全部就绪`、`模型就绪` 勾选行）；主开关/预设补 `aria-pressed`、按钮补 `type="button"`。
- 保留既有文案契约：`下载` / `下载中` / `已就绪` / `已授权` / `未授权` / `去系统设置` 等测试依赖文案不变。

**验收**：

- `VoiceControlSection.test.tsx` 19 passed（+3：三份就绪按 camelCase 渲染且就绪槽位带 `btn-sm-action`、下载词表 wire key 为 `sensevoice_tokens` 且完成后第三行就绪、状态读取失败重试恢复；下载中补连接中文案断言）。
- 临时 Vite 预览 + 无头 Chrome（mock Tauri IPC；测后已删临时文件/进程/profile）：五状态（partial / ready / downloading / off / errors）与深色逐张截图核对；采集计算样式：`下载`、`下载中`、`已就绪`、`已开启`、`已授权` 全部 `14px / 20px`、`76×34`，就绪/授权/已开启颜色为 `--success`（浅色 `rgb(22,163,74)`），`nm-tag`（未授权/已拒绝）为 12px 标签。
- `npx tsc --noEmit`、`npx oxlint src`、`npx knip`、`npm test`、`scripts/test-fast.sh` 与 tests-audit 对拍全部通过。
- **未实机覆盖（如实声明）**：截图来自带 mock IPC 的 Vite 预览而非 Tauri 实机设置页；本机已有三份模型文件，打开真实设置页应显示三行「已就绪」与「全部就绪」，待用户重启 `npm run tauri dev` 后目视确认。Windows 未验证。

## 10. 确定性动作批次（ui_batch）与生产语音回合接入（2026-12-24）

> 状态：**已实施**。用户要求语音操控模仿 Skydive「把确定性动作与推理分开」：主规划模型把已看清目标的连续确定性动作拆成步骤一次下发、直接执行。经用户确认落地口径为「动作批直执行」——执行器按顺序逐步直接执行、首错即停、每步状态可见；**不是并发执行**（同一时刻只有一个前台窗口，`INJECT_LOCK` 串行化注入；实质是「一次规划、按顺序逐步直跑」，省掉步骤间的模型往返，不承诺 Skydive 式实时录屏/并行操作）。

**根因**：

- 连续桌面动作此前每步一次模型往返（调一个工具 → 看结果 → 模型再决策）；`bot_chat` 未接入 `vc/runner.rs`，生产语音回合没有登记 `VC_SESSIONS`，屏幕上下文与截图也没有进入模型请求（阶段 A 只做了文字入口与浮窗投影）。
- 做法：新增 `ui_batch` 批次工具（把确定性动作组合进一次工具调用）+ 生产语音回合真正走 VC 会话（登记、屏幕上下文读后即焚注入、guard 兜底清理）。

**落地内容**：

- **批次执行器**（`src-tauri/src/bot_ui/batch.rs`，776 行；`bot_ui.rs` 单工具/批次函数泛型化到 `R: tauri::Runtime` 以便 `mock_app` 测试）：
  - `MAX_STEPS = 12`；六种动作 `activate_window` / `ui_click` / `ui_type` / `ui_key` / `ui_scroll` / `wait_for_element`，观察类动作拒绝；顶层 `windowId` 可被步骤覆盖。
  - 全量预检（缺 `steps` / 空 / 超 12 / 非对象 / 未知 action / 缺 windowId / 缺 target / 缺 text / `ui_type` 带换行 / `ui_key` 非白名单 / `ui_scroll` 方向非法 / `wait_for_element` 缺 query）任一失败整批 Err、零执行、零步骤事件。
  - 每步重新调用既有单工具并逐道过总开关 / 窗口闸 / 危险确认 / 前台闸 / 敏感控件闸 / 语音预算；首错或被拒即停、余步标 `skipped`；仅保留最后执行步骤的 `images`（2026-12-25 起动作反馈关闭逐步执行、整批结束只对最后成功窗口附一次树差分 + settle 终帧内存截图，见 §11）。
  - 每步先发 `running` 再发终态；`bot-ui-step` 载荷 `{ index, total, action, status, detail }`（`index` 从 1 起、`detail` 截 80 字，`sessionId` 由 `emit_recorded` 盖信封）；整批状态：零成功且仅被拒 → `Denied`、零成功有失败 → `Error`、零成功无失败 → `Denied`、有成功且有失败 → `Error`、含告警或跳过 → `Warn`、否则 `Ok`。结果文本头「批量操作（按顺序逐步直接执行，首错 / 被拒即停）：共 N 步，已执行 M 步[，已停止]。」。
- **注册簿与提示词**：`bot/registry/schemas.rs` 新增 `SCHEMA_UI_BATCH`（顶层 `windowId` 可选 + `steps` 1..12，`required: ["steps"]`、item required `["action"]`），`BUILTIN_TOOL_COUNT` 70 → 73，`TOOLS_TABLE` 尾追加 `ui_batch`（mutating，`claims_patterns` `已点击`/`已输入`/`已按下`，`max_output_bytes` 32768）；`handlers.rs` 增 `call_ui_batch`；`groups.rs` desktop 组 13 → 14；`registry_tests.rs` 主可见序 +1、基线 +39 → +42、mutating 基线加 `ui_batch`；`vc/scope.rs` 与 `bot_ui/tests.rs` 名单；`prompts/system.rs` 规则 25 增 `ui_batch` 使用口径；`bot.rs` 门面转出 `MAX_BATCH_STEPS` 供 `vc/context.rs` 引用（`audit_bot_namespace` 跨族路径约束）。
- **生产语音回合接线**：
  - `bot_chat` 命令与 `bot_chat_entry` 新增可选 `voice_turn_id: Option<String>`；在 `ChatGuard::acquire` 之后、`user_turn_context` 之前：非空 turnId 时调 `vc::runner::begin_vc_turn(app, sid, &content)` 并 `voice::bind_tracked_turn(turn_id, sid)`；无会话返回 Internal；Err 路径零落库。
  - `vc/runner.rs` 重写为 `begin_vc_turn` + `VcTurnGuard`：前置检查（非空转录、UI 自动化总开关）→ `context::assemble()` → 登记语音会话 → 重置动作预算 → 暂存截图（无截图时审计 `vc.capture_skipped`）→ 暂存 `format_screen_context` 文本 → 审计 `vc.turn_start`；检查全过才登记，Err 零副作用；guard Drop 注销会话并清掉发送链没取走的截图/上下文槽。
  - `vc/context.rs` 增会话级内存槽 `PENDING_CONTEXTS`（`stage / take / discard`）与纯函数 `format_screen_context`（前台应用 / 标题 / 窗口 / 截断树 + 安全提醒 + `ui_batch` 最多 12 步与观察类留批次外的指引）；`bot_chat/flow.rs` 仅在 `TurnOrigin::User` 回合取槽并传入三参 `build_injection(summary, memory, screen)`（顺序：摘要 → 记忆 → 屏幕上下文），截图仍由既有 `take_pending_shot` 合并为末条图片块；两者读后即焚、不落库；`inject.rs` 与 `inject_tests.rs` 同步三参并新增末尾追加断言；`vc/runner.rs` 测试断言生产入口顺序与 guard 清理。
  - `voice/mod.rs` 抽出 `bind_tracked_turn`，`vc_turn_bind` 命令与 `bot_chat` 共用。
- **前端**：`useChatSessionActions.ts` 的 `invoke("bot_chat")` 传 `voiceTurnId: voiceTurn?.turnId ?? null`；`useVcPillState.ts` 增 `ui_batch: "批量操作界面"`、`VcPillAction` 增 `bot_ui_step` 与 reducer（仅 `working` + 同会话 + 1 ≤ index ≤ total 生效；running / ok / warn / failed / denied / skipped 各状态字幕，未知状态回落；`bot-tool-done` 清空）；`useTauriListen("bot-ui-step", ...)` 校验字段；`ChatPanel.voice.test.tsx` 补 `voiceTurnId` 断言、`useVcPillState.test.ts` 补批量步骤字幕测试。
- **文档同步**：`docs/rust-bot-architecture.md`（403 文件 / 17.9 万行，补 `bot_ui/batch.rs` 与行数）、`docs/agent-audit-sop-zcode.md`（工具总数 73、schemas 1389 / 73 个工具）、`docs/TOOL-EXECUTION-FACT-SHEET-2026-10-30.md`（73 个工具与 `ui_batch` 行）、`docs/acceptance/event-names.md`（302 条，增 `bot-ui-step`）、`SPEC.md`（73 个工具、桌面九件与批次口径）、`docs/acceptance/cards-04-guard.md`（ACC-E-22 改为 73/70 并注明 L2 未重跑）、`docs/acceptance/matrix.csv`（3-78 说明）；设计文档 §4.2 / §4.4 / §4.5 / §4.6 / §4.8 / §6.2 / §6.3 / §7.1 / §9.1 / §12 / §14 与浮窗重设计 §3.1 / §3.4 补落地口径。

**验收**：

- `cargo fmt --all -- --check` ✅；`cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings` ✅。
- `bash scripts/test-fast.sh` ✅（22s；vitest --changed 27 文件 339 passed）。
- `bash scripts/test-all.sh` ✅（116s）；单独复跑 `cargo nextest run --manifest-path src-tauri/Cargo.toml`：3065 passed / 14 skipped（其中 `--lib` 2849 passed / 12 skipped）；vitest 150 文件 1561 passed；tests-audit 12 个 pytest 71 passed + 4 个独立守卫脚本全过。
- 说明：裸 `cargo test --lib` 并行时撞到既有共享测试库用例——`db::tests::backup::run_json_export_writes_json_and_audits_success` 读到同进程 `bot_chat::user_turn_tests` 写入共享测试库的 5 条 `bot_messages`（两处测试在 HEAD `ed41d3d2` 已存在；单独跑通过；nextest 每测试独立进程、数据目录按 pid 隔离，不受影响）；另一次并行运行 `api_handlers::tests::rotated_token_rejects_previous_token_immediately` 单独跑通过。正式全量门禁以 nextest / `test-all.sh` 为准。
- **未实机覆盖（如实声明）**：
  - `ui_batch` 真实桌面动作与连续直跑、真实 `bot-ui-step` 浮窗字幕未在运行中的 Tauri 实机验证（本轮只有 Rust 单测、前端 reducer/组件测试）；需重启 `npm run tauri dev` 后在真实窗口里用语音指令触发一批动作确认。
  - 生产语音全链路（真实麦克风识别 → `bot_chat(voiceTurnId)` → `begin_vc_turn` 屏幕上下文/截图注入 → 模型看到上下文并调用 `ui_batch` → 浮窗逐步字幕 → guard 清理）尚未实机走通；`begin_vc_turn` 的前置 / 装配 / 槽位由单测与源码锚点锁定。
  - `ui_batch` 是顺序批执行不是并发：同一时刻只有一个前台窗口，`INJECT_LOCK` 串行化注入。
  - Windows 未验证。

## 11. 语音动作后截屏看图（2026-12-25）

> 状态：**已实施**（L1 通过，实机未验）；对应 `SPEC.md` 6-150、矩阵 6-150 与验收卡 `ACC-P-44`。路线仍按 D-11 与 S-2：不录屏，用动作后单帧截图核对执行结果。

**根因**：语音会话动作后此前只给树文本/差分；S-1 一度定为「树有变化只给差分、无变化才补截图」。差分只说明结构变了，看不出布局 / 图片 / 弹层是否真按预期生效，模型容易把点错当成功或误判未生效。

**落地内容**：

- `ToolResult.inline_images`（`bot/registry.rs`）：结果可携带内存 PNG 字节（装箱保持结构体积）；`bot_model_loop/core.rs::encode_tool_images` 把路径图与内存 PNG 统一编码为 `image_url` data URL，与既有工具附图一样注入 tool 后的 user 消息（空/超限/缺失跳过并审计 `tool_image.skip`；普通聊天不变）；`bot_chat.rs` 转出 `image_part_from_png_bytes`。
- `vc/context.rs`：`action_feedback` 返回 `(树语义差分, settle 终帧 PNG)`，模型能看图且额度未用尽时即使树有变化也取终帧；`scale_png_within_budget` 先缩到最宽 1280，超 `VC_SHOT_MAX_BYTES`（`1536 * 1024` 字节）按 ×3/4 逐级缩宽到最低 480，仍超或非法返回 None；turn-start 截图同口径。
- `vc/mod.rs` + `bot/constants.rs`：每轮动作后截图额度 `VC_MAX_ACTION_SHOTS_PER_TURN = 4`（`action_shot_available` / `consume_action_shot`，仅实际取得 PNG 才消费；`reset_turn_budget` 与 `unregister_vc_session` 清账）；常数 `VC_SHOT_MAX_BYTES = 1536 * 1024`。
- `vc/model.rs`：`SESSION_SHOT_DECISIONS` 会话级判定缓存——`decide_voice_shot` 写入，`ensure_voice_shot_decision` 命中直接复用（不重复探针、审计与降级广播），注销会话清理；动作后反馈仍只对能看图的模型附图，降级说明首次提示一次。
- `bot_ui.rs`：`VcActionFeedback` + `vc_action_feedback` 统一产出「树差分 + 降级/超额说明 + 内存截图」，五个单工具（activate / click / type / key / scroll）成功后接入并 `with_inline_images`；不再写 `wm-ui-vc-settle-*.png`。`bot_ui/batch.rs` 批内步骤 `feedback=false`，整批结束对最后成功窗口附一次终帧；`vc/fastpath.rs` 两处调用 `feedback=false`（快车道不调模型，不触发探针/截图）。
- 提示词 `prompts/voice.rs` 规则 2 改为「一次只做下一个明确动作，看清结果再做下一步；动作后若附来界面截图，用视觉核对是否生效，与预期不符就如实说明；已经看清目标的连续动作合并成一次 ui_batch」。
- 文档与验收同步：`SPEC.md` 6-150、`docs/acceptance/matrix.csv`、`cards-09-voice.md`（ACC-P-44，头部 9 条）、队列重生成、设计 §4.4/§4.5/§4.9、事实表、架构行数、SOP 常量与模块地图、DEVLOG、台账。

**验收**：

- 定向：`vc::context` 14、`vc::model` 10、`vc::tests` 5、`bot_ui::tests` 23、`bot_ui::batch` 6、`bot_model_loop::tests::tool_window` 10、`bot_chat::image_attach` 6、`prompts::voice` 3 通过；`cargo fmt --check`、`cargo clippy --all-targets -- -D warnings` 通过；全量门禁结果见提交与交付说明。
- **未实机覆盖（如实声明）**：真实语音动作后附图视觉效果、每轮 4 张上限耗尽与批量终帧、真实窗口图片大小与逐级缩宽、模型视觉核对纠错场景尚未在运行中的 Tauri 实机验证；Windows 未验证。

### 11.1 上轮只读审计 P2/P3 整改（2026-12-25，已合入 `7c929519`）

> 状态：**已实施**（L1 通过，实机未验）；对应 `SPEC.md` 6-142/6-144/6-146~6-150，验收卡 ACC-P-36/38/40~44。

- 视觉探针：双图 7 与 3（新增 `vc/probe_image_alt.png`）、按序严格判定、1024 tokens/20 秒超时、Anthropic 显式关闭思考（被 400 拒绝时回退重试）；`vc_probe_model(app, model_id, force)` 与设置页手动 `force: true` 忽略缓存重测，成功覆写、失败保留旧缓存（`vc::model` 14 例、`VoiceControlSection.test.tsx` 25 例）。
- 快车道：`vc/fastpath.rs` 抽 `fast_path_preflight` 并改走 `bot/dispatch.rs::execute_tool_fast_path` 完整 dispatch（只关动作反馈 `feedback=false`）；`bot_chat.rs` 在快车道之前创建 `StopGuard` 与语音计时器，落行前停止输出「⏹ 已停止」并记 `result=stopped`，命中后自动改写会话标题（`vc::fastpath` 9 例、`bot::dispatch` 41 例、`bot_chat::user_turn_tests` 15 例）。
- 视觉降级：`bot_desktop::tool_screenshot` 对 `voice_vision_blocked` 语音会话采集前拒绝并审计 `vc.capture_skipped reason=vision_fallback`；`bot_model_loop/core.rs` 注入前统一兜底清空 `images` / `inline_images` 并追加〔视觉降级〕说明与 `tool_image.skip`（`bot_desktop` 13 例）。
- 循环裁剪与脱敏：循环内工具附图聊天档只保留最近 2 条、语音档只保留最近 1 条（`MAX_LOOP_TOOL_IMAGE_MESSAGES` / `VOICE_MAX_LOOP_TOOL_IMAGE_MESSAGES` / `prune_old_tool_images`，`tool_window` 15 例；2027-01-01 批 3 起，见 `SPEC.md` 6-155）；`bot/dispatch.rs::redact_voice_args` 脱敏 `ui_type` / `ui_batch` 步骤 / `hand_off_to_chat` 入参并贯穿事件、trace 与审计。
- 隐私与记录：`blocked_visible_app` 任一可见窗口命中整屏拒绝（`vc::blocklist` 6 例）；`trace_shots` 纳入 `wm-screen-*.png`（4 例）；`vc_voice_record_delete` / `vc_voice_records_clear` 单删/清空、仅 voice、`VcBusy` 在途拒绝、审计 `vc.voice_records_delete`（`db::bot_sessions` 8 例、`db::tests::session` 4 例）；语音会话默认标题自动改写（`vc::runner` 9 例）；`bot-msg-upserted` 带 `sessionKind`、记录页删除/清空/重试（`VoiceRecordsPage.test.tsx` 10 例）。
- 纯搬移拆分：`voice/tests.rs`、`voice/hotkey_tests.rs`、`src/components/VoiceControl/voiceControlModel.ts`（`verify_pure_move*.py` 通过）。

**未实机覆盖（如实声明）**：以上均为 L1 自动化与静态守卫通过；真实视觉探针能/不能看图、快车道经 dispatch 的实时 trace、screenshot 视觉降级、记录页单删/清空与自动标题尚未在运行中的 Tauri 实机复验，Windows 未验证。

## 12. 语音确认只显示在语音浮窗并可操作（2026-12-25）

> 状态：**已实施**（L1 通过，实机未验）；对应 `SPEC.md` 6-142 / 6-144 / 6-147，验收卡 ACC-P-36 / ACC-P-38 / ACC-P-41。用户要求：语音模块里的聊天弹窗只显示在语音浮窗里，用于语音可以操控弹窗。

**落地内容**：

- 后端确认内核（`src-tauri/src/bot_slash.rs`）：`PendingConfirmRequest` 增 `voice: bool`（`app_state.rs`）；语音会话确认不再 `bring_main_to_front`、不广播 `bot-confirm`，宿主可见性检查按会话类型分流（语音查 `vc-pill` 不可见则默认拒绝并留「语音浮窗不可见」，普通会话仍查 `main`）；语音分支 `emit_to("vc-pill", "vc-confirm", { id, tool, detail, kind, reason, severity, trustApp, sessionId, turnId })`（完整详情给确认卡），系统通知与审计/拒绝留痕仍用 `private_safe_detail` 脱敏（`ui_type` 文案「输入内容已隐去（在确认弹窗中查看）」）；确认结束仍发 `vc-confirm-resolved`。
- 在途确认分流（`bot_slash.rs` + `bot_slash/confirm_meta.rs`）：`bot_pending_confirms` 只返回 `voice == false`（主窗口 ConfirmMap），新增命令 `vc_pending_confirms` 只返回 `voice == true`（浮窗 working 时重查还原）；为守 1500 行上限把 `private_safe_detail`、`wait_confirm_reply`、`pending_confirms_for`、`PendingConfirmView` 移入已有子模块 `confirm_meta.rs`（不新增 `.rs` 文件，架构文件数仍 414）。
- 前端浮窗（`useVcPillState.ts` / `VcPill.tsx` / `VcPillWindow.tsx`）：`VcPillConfirm` 扩展分级元数据；`vc-confirm` 解析与同 id 幂等；`stop_requested` 保留确认卡并切「正在停止…」；working 时调 `vc_pending_confirms` 还原（跳过 `remainingSecs <= 0` 与错会话）；`ConfirmPanel`（`aria-label="语音操控：待确认"`）展示「待确认：<工具>」、分级徽标、原因行、可滚动详情与按钮（普通：拒绝 / 始终信任「X」（有 trustApp 时）/ 确认；文件访问：拒绝 / 始终允许该目录 / 允许一次），提交走 `bot_confirm_response { requestId, approved, always }`，失败内联展示并恢复可点；工作区中移除旧「请到主窗口确认」提示。
- 测试：`bot_slash::voice_confirm_tests` 3 例（宿主检查 / 接线守卫含无 `bring_main_to_front`、无 `bot-confirm`、通知脱敏 / ui_type 脱敏）、`bot_slash::confirm_skill_pause_tests::pending_confirms_split_voice_and_main_hosts`；前端 `useVcPillState.test.ts`（元数据/幂等/停止保留确认卡/还原）、`VcPill.test.tsx`（5 个确认卡用例）、`VcPillWindow.test.tsx`（2 个 `bot_confirm_response` 用例）。
- 文档：`SPEC.md` 4 处、`docs/acceptance/cards-09-voice.md`（ACC-P-36 判据 3、ACC-P-38 步骤 3 / 判据 2-3 / 失败处置 / 缺口补验、ACC-P-41 转交确认）、矩阵 6-142/6-144/6-147 与队列、设计 §4.2 / §4.8 / §6.1 / §6.2 / §7.1 / R8、架构行数与描述。

**验收**：定向 `cargo test --lib -- voice_confirm pending_confirms confirm_skill_pause` 9 passed；`npx vitest run` 4 文件 86 passed；`cargo check` 通过；全量门禁结果见交付说明。

**未实机覆盖（如实声明）**：尚未在运行中的 Tauri 实机验证浮窗确认卡呈现与按钮操作、主窗口不置前不弹窗、`vc_pending_confirms` 重查还原、系统通知与真实 `ui_type` 确认卡脱敏对照；Windows 未验证。


## 13. 路线 A+ 第一阶段批 1（2026-12-26）

> 状态：**批 1 已实施**（L1 通过，实机未验）；对应 `SPEC.md` 6-152、验收卡 ACC-P-46。方案与验收口径见 [VOICE-CONTROL-A-PLUS-PHASE1-2026-12-26.md](./VOICE-CONTROL-A-PLUS-PHASE1-2026-12-26.md)。

**落地内容**：

- 后端流式聆听内核：新增 `src-tauri/src/voice/listen.rs`（32ms 帧分段状态机：400ms 预录 13 帧不截首字、2 帧/64ms 起点、3 帧/96ms barge 一次、免提 22 帧/700ms 静音断句并裁尾音 300ms、单句 30s 上限、PTT 松手手动收口；`ListeningHandle` 独立采集线程 10ms 轮询收口/取消、Finalize 排空 200ms 尾帧、取消/丢弃即停并 join；`PartialScheduler` 1200ms 起始/550ms 节拍）与 `src-tauri/src/voice/asr_lane.rs`（全局单线程 ASR 队列：partial 单飞合并最新、输入最近 12s 尾窗、`PartialThrottle` 单次超 400ms 间隔翻倍上限 2s、连续 2 次超 1200ms 本轮停用、final 丢弃排队 partial 并在在途后优先执行、finals 串行不报 busy、partial 错误吞掉）。`voice/vad.rs` 暴露 `score_chunk` 流式评分（静音裁剪仅测试保留）；`voice/mod.rs` 接入 worker 与 `asr_lane`，`CURRENT_UTTERANCE` 当前句单槽与 `emit_partial` 唯一出口只发 `vc-pill` 的 `vc-partial { utteranceId, seq, text }`，终稿继续走 `submit_final` + 30s 超时与既有错误口径。
- 前端临时字：`src/components/VoiceControl/vcPillReducer.ts` 承接原 `useVcPillState.ts` 纯 reducer（增 `partial` 仅录音态接收、首条绑定句 id、同句 seq 严格递增、错句/乱序/空文本丢弃、不覆盖 transcript、离开录音/终稿/新录音/取消/错误/收起清空）；`useVcPillState.ts` 只留订阅与 hook（订阅 `vc-partial` 校验载荷后 dispatch）；`VcPill.tsx` 录音条下方显示 `aria-live="polite"` 临时字条（限高 4.5em 可滚动，不纳入回复区）。
- 测试：`voice::listen` 13 例、`voice::asr_lane` 9 例、`voice::tests` 2 例（临时字载荷驼峰序列化、生产仅 `asr::transcribe` 一处调用且临时字只发 `vc-pill`）、`voice::` 合计 120 passed/2 ignored；`vcPillReducer.test.ts` 4 例、`VcPill.test.tsx` 新增临时字展示/刷新/乱序错句丢弃/终稿清空，4 文件 70 例；`cargo fmt --check`、`cargo clippy --all-targets -- -D warnings`、`npx tsc --noEmit`、`npx oxlint src`、`npx knip --no-progress`、Windows 目标交叉检查通过。
- 文档：`SPEC.md` 6-152、矩阵 6-152、卡 ACC-P-46、`docs/acceptance/event-names.md` 328（新增广播事件 `vc-partial`）、架构 420 文件/19.4 万行与 voice 树/§6.4 条目、事实表、设计/台账同步、验收队列重生成。
- **未实机覆盖（如实声明）**：真实麦克风临时字首条时延与刷新间隔、慢 ASR 降频/停用、终稿并发 30 次无 busy、取消/错误无迟到临时字、连续录音 20 次无残留尚未在运行中的 Tauri 实机验证；Windows 实机未验证。


## 14. 路线 A+ 第一阶段批 2（2026-12-26）

> 状态：**批 2 已实施**（L1 通过，实机未验）；对应 `SPEC.md` 6-153、验收卡 ACC-P-47。

**落地内容**：

- 预取内核（`src-tauri/src/vc/context.rs`）：`SpeechStart` 经 `start_prefetch` 单飞预取（同句重复起点不触发；新句覆盖旧句并取消旧句在途结果；预取前检查 `ui_enabled`，未开不读屏；只缓存 `Ok(ContextOutcome::Ready)`，`Skipped`/`Failed` 不缓存）。句级单槽在终稿创建 `turnId` 后由 `migrate_prefetch_to_turn` 迁入回合槽（TTL 30 秒，插入/迁入时清理过期项；`cancel_active_prefetch` / `clear_turn_prefetch` / `clear_all_prefetch` 清理）。`resolve_prefetch(app, turn_id)`：在途最多等 400ms；消费前重读遮蔽名单（失败按同一文案阻断且不消费旧内容）、重枚举 focused 窗口复检 `id + app + title` 一致与 `captured_at` ≤5 秒；命中返回 ScreenContext，否则按 `stale/mismatch/blocked/miss/error` 回落。
- 消费接线（`src-tauri/src/vc/runner.rs` / `bot_chat.rs` / `vc/fastpath.rs`）：`begin_vc_turn(app, session_id, turn_id, transcript)` 消费预取，命中直接用预取结果暂存截图/上下文（不调 `assemble`、不重复截图），拒绝/阻断/回落路径保留既有 Err/跳过口径；每次消费审计 `vc.prefetch { turn, result, age_ms }`；`VcTurnGuard` Drop 清回合预取槽；`bot_chat` 仅向 `begin_vc_turn` 传入 `voiceTurnId`（既有顺序不变）；快车道命中立即清该回合预取。
- 生命周期（`src-tauri/src/voice/mod.rs`）：`SpeechStart` 触发 `start_prefetch`；终稿创建 turnId 后 `migrate_prefetch_to_turn`；收口失败/取消（`finish_phase`、`cancel_sync`）作废当前句预取；`discard_tracked_turn` / `vc_turn_end` / `VoiceTurnGuard` Drop 清回合槽；`clear_tracked_turn` 关闭时清空全部预取。
- 测试：`vc::context` 21 例（新增预取 7 例）、`vc::runner` 预取接线/审计字段/守卫清槽/拒绝清槽、`vc::fastpath` 清预取守卫、`voice::tests` 23 例（含生命周期守卫 1 例）、`bot_chat::user_turn_tests` 15 例；`cargo fmt --check`、`cargo clippy --all-targets -- -D warnings`、Windows 目标交叉检查通过。
- 文档：`SPEC.md` 6-153、矩阵 6-153、卡 ACC-P-47、`event-names.md` 329（新增 `vc.prefetch`）、架构行数与描述、事实表、设计/台账/验收队列同步。
- **未实机覆盖（如实声明）**：真实麦克风起点后预取触发时延与静音期零读屏、说话 ≥1.5 秒轮命中率与起点→上下文时延、换窗/过期/名单新增/自身窗口/UI 开关关闭回落、取消与回合结束无残留、审计与日志无界面内容、预取截图无落盘尚未在运行中的 Tauri 实机验证；Windows 实机未验证。


## 15. 路线 A+ 第一阶段批 3（2026-12-26）

> 状态：**批 3 已实施**（L1 通过，实机未验）；对应 `SPEC.md` 6-154、验收卡 ACC-P-48。方案与验收口径见 [VOICE-CONTROL-A-PLUS-PHASE1-2026-12-26.md](./VOICE-CONTROL-A-PLUS-PHASE1-2026-12-26.md) §4.3。

**落地内容**：

- 免提会话内核（新增 `src-tauri/src/voice/session.rs`）：`Active` 记 `ListenMode`，`vc_handsfree_start` / `vc_handsfree_stop`（幂等）/ `vc_session_state`（`VcSessionSnapshot { phase, code?, message?, handsFree }`）三个命令注册在 `startup/commands.rs`；开启门控 `capture_gate(app, stage)` 与 PTT 同源顺序（`vc_enabled_with` → `ui_enabled_with` → `models_ready` → 麦克风权限 → 前台遮蔽名单，读名单失败 fail-closed，失败审计 `vc.blocked_app_skip` / `vc.blocklist_unavailable`），成功装采集并设免提 Active、发 `vc-session { active, handsFree, notice? }` 与 `vc-state idle`、审计 `vc.handsfree_start`；停会话统一 `stop_with_phase(reason)`（清待发槽/当前句/预取、停当前轮、退出免提、关麦、发 `vc-session false` 与 `vc-state`），审计 `vc.handsfree_stop { reason }`，reason 为 `user / hotkey / idle_timeout / disabled / error / exit`；`cleanup_on_exit_with` 首步 `stop_handsfree_for_exit`。
- 自动断句与看门狗：持续聆听模式复用 `voice/listen.rs`（免提 700ms 静音断句裁尾音 300ms、单句 30s 上限，新增 `WorkerCmd::DiscardCurrent` / `discard_current()` 供取消丢弃当前句并保持免提），超长句收口时审计 `vc.utterance_truncated` 并给浮窗 notice「单句已达 30 秒上限，已自动发送」；`vc/context.rs` 新增 `cancel_utterance_prefetch(utterance_id)` 作废被替换/丢弃句的预取；`spawn_watchdog` 每 250ms tick，每 4 tick 复检 `capture_gate("handsfree")`（开关关闭/UI 总开关关闭/名单命中/权限或模型失效即停并关麦），有语音/终稿在途/待发槽/在途语音回合时刷新静置时间，免提静置 30s 无语音且无在途回合自动退出并关麦。
- 插话打断与新旧轮串行：`ListeningHandle` 在途回调触发新句起点时 `on_barge_in`（每句一次，仅免提 Active 且有目标回合）：已绑定旧轮走 `bot_stop_for_voice`，未绑定旧轮标 `stop_when_bound`（`bind_tracked_turn` 绑定成功即停止）；审计 `vc.barge_in { turn, utterance }` 并向 `vc-pill` 发 `vc-barge-in { interruptedTurnId, utteranceId }`。`TurnTracker` 保持单槽：新句终稿到但旧轮未清空时进单槽 `PendingTranscript`（latest-wins，替换旧句审计 `vc.barge_in_dropped { reason: "superseded" }` 并作废旧句预取），旧轮清空时经 `TURN_CHANGE` Condvar 唤醒立刻建新 `turnId`、track、迁预取槽、发 `vc-transcript-ready`；等待上限 10s 超时丢弃待发句、清预取、`vc-state error`（code=`turn_pending`，文案「上一轮还在停止中，请再说一次」）并审计 `vc.barge_in_dropped { reason: "timeout" }`；普通 PTT 不进入等待分支。
- 交互语义：免提中全局热键 / 关闭语音操控开关 = 停当前轮并退出免提关麦（不产生新录音）；`vc_cancel` = 丢弃当前句保持免提；确认等待在旧轮停止时按拒绝收尾（2026-12-26 起确认卡显示期间也可用语音整句说确认/取消逐次应答，不写信任名单），`bot/mcp/elicit.rs` 提问等待循环每 500ms 轮询 `is_session_stopped`，停止或超时发 `bot-ask-resolved expired`（提问不当已答）；`press_sync` / `release_sync` / `cancel_sync` / `cancel_active` 按免提模式分流。
- 前端：`vcPillReducer.ts` 增 `handsFree` / `speechActive` / `interrupting` / `notice` 与 `session` / `barge_in` 动作；免提 `vc_phase error` 可覆盖 `working`，`partial` 在免提任意阶段接收并允许新句重绑，`barge_in` 仅在免提 `working/sending` 且 turnId 匹配（空匹配）时切 `interrupting` + 状态行「正在听你改口…」，终稿/终态清 `interrupting`。`useVcPillState.ts` 挂载调 `vc_session_state` 恢复（先会话后 phase 快照），订阅 `vc-session` / `vc-barge-in`。`VcPill.tsx` 新增 `HandsfreeBar` / `HandsfreeFrame`（常驻「免提中」`role=status` + 波形 + notice `role=note` + 临时字 + 「停止」只停当前轮保持免提 + 「结束免提」）与待命态「免提」入口（`aria-label="开启免提"`）；`AskPanel` / `ConfirmPanel` 在免提下隐藏各自停止按钮；working 免提显示「免提中 · 可直接开口打断」。`VcPillWindow.tsx` 接 `vc_handsfree_start` / `vc_handsfree_stop`。`useVcVoiceSend.ts` 增单槽 `pendingRef`（latest-wins，旧回调未 settle 时排队，超时 10s rejected「上一轮还在停止中，请再说一次」，被新句替换旧句 rejected「已由新语音指令替换，请稍候」，session 结束清 pending 并 rejected「免提已结束，待发送的语音指令已取消」），普通 PTT 保持 busy 拒绝文案不变。
- 测试：`voice::session` 9 例（常量与 stop reason、事件载荷驼峰、静置期限、启停幂等、看门狗 30s 静置关麦、待发槽 latest-wins、超时审计、`barge_in` 已绑定停轮与未绑定 `stop_when_bound`、20 次启停无残留）、`voice::listen` 13 例、`voice::tests` 22 例（含 `handsfree_session_lifecycle_is_wired`、`voice_stop_rejects_pending_confirm_for_session` 与命令注册 3 命令）、`voice::` 合计 132 passed/2 ignored、`vc::` 85 passed（`vc::blocklist` 守卫改查 session gate）、`bot_chat::user_turn_tests` 15 passed；前端 `vcPillReducer.test.ts` 9 例、`VcPill.test.tsx`（新增免提入口/常驻条与停止语义/改口与临时字/免提下提问确认卡可应答 4 例）、`VcPillWindow.test.tsx`（新增命令接线与快照恢复 2 例）、新增 `useVcVoiceSend.test.ts` 5 例；`npx vitest run src/components/VoiceControl src/components/ChatPanel/ChatPanel.voice.test.tsx` 9 文件 134 passed。
- 文档：`SPEC.md` 6-154、矩阵 6-154（ACC-P-48）、`docs/acceptance/cards-09-voice.md` 头部 13 条（6-142~6-154）/ ACC-P-36~48、`docs/acceptance/event-names.md` 336（新增 dotted `vc.barge_in` / `vc.barge_in_dropped` / `vc.handsfree_start` / `vc.handsfree_stop` / `vc.utterance_truncated` 与广播 `vc-session` / `vc-barge-in`）、架构 421 文件/19.6 万行与树/§6.4 条目、事实表、设计/台账、验收队列重生成。
- **未实机覆盖（如实声明）**：真实麦克风免提进入/退出与 30s 静置、自动断句连续多轮、96ms 打断停止与新旧轮串行、确认/提问显示时开口打断、浮窗常驻条/波形/临时字与 `vc_session_state` 恢复、连续启停无残留尚未在运行中的 Tauri 实机验证；Windows 实机未验证。

## 16. 路线 A+ 第一阶段批 4（2026-12-26）

> 状态：**批 4 已实施**（L1 通过，实机未验）；对应 `SPEC.md` 6-155、验收卡 ACC-P-49。方案与验收口径见 [VOICE-CONTROL-A-PLUS-PHASE1-2026-12-26.md](./VOICE-CONTROL-A-PLUS-PHASE1-2026-12-26.md) §4.4。

**落地内容**：

- D-9 鼠标抢占（新增 `src-tauri/src/vc/override.rs`，581 行）：仅对已绑定在途语音回合生效，250ms 轮询 `ui::mouse::cursor_position()`；`ToolActivityGuard`（模型循环 `execute_tool` 前后 + 快车道调用边界）与 `UserWaitGuard`（`wait_confirm_reply` / `wait_ask_reply` / MCP elicitation 等待循环）门控，无工具执行且无确认/提问等待才采样；位移欧氏距离严格 >24px 触发一次：调 `bot_stop_for_voice`、向 `vc-pill` 发 `vc-paused { reason: "mouse", turnId }`、审计 `vc.paused { turn, session, reason }`；门控关闭时重置基线并在恢复后丢弃首帧；`bind_tracked_turn` 绑定成功后启动，回合终态 / `vc_turn_end` / 守卫 Drop / `discard_tracked_turn` / `clear_tracked_turn` / 免提退出 `stop_with_phase` 均停止并 join 轮询线程，启动前先停旧轮询，`start` 设槽后再核 `tracked_session_matches` 防并发残留。
- 本地停止词：`vc/fastpath.rs` 将 `normalize_transcript` 提为 `pub(crate)`，新增 `LOCAL_STOP_PHRASES`（停 / 停下 / 停止 / 取消 / 算了 / 别动了）与 `is_local_stop_phrase`（归一后整句精确匹配）；`voice/session.rs::try_local_stop_word(utterance_id?, transcript)` 在 `TurnTracker` 有已绑定在途回合或本条 utterance 有 `barge_stops` 开口打断语境时生效：旧回合仍绑定则调 `bot_stop_for_voice`、发 `vc-stop-requested`，否则只按旧回合归因，审计 `vc.stop_word { session?, turn }` 并停 D-9 轮询；PTT（`finalize_capture` 转录成功后、创建 turnId 前）与免提（`complete_final` 进 `dispatch_transcript` 前）拦截，不建 turnId、不发 `vc-transcript-ready`、不落用户/助手行、不调模型、不走快车道；无在途回合且无打断语境或非整句不拦截。
- 延迟埋点（新增 `src-tauri/src/vc/latency.rs`，581 行）：句级/回合级内存计时表 + 最近 10 条环形缓冲（重启清空）；`on_speech_start` / `mark_endpoint` / `note_partial` / `mark_final` / `discard_utterance` / `begin_turn` / `note_bind` / `note_context` / `note_stop_request` / `finish_turn` / `finish_open_turns` / `record_dropped_utterance` 钩子接入 `voice/mod.rs`、`voice/session.rs`、`vc/runner.rs`、`bot_slash.rs`；每轮结束（完成/停止/失败/被丢弃）写 `vc.latency` 审计（字段 `turn` / `session` / `status` / `endpoint_to_final_ms` / `final_to_bind_ms` / `prefetch` / `prefetch_age_ms` / `context_ms` / `turn_total_ms` / `stop_to_terminal_ms` / `partial_first_ms` / `partial_count`，不含转录文本、窗口标题、截图路径或界面内容）。
- 最小诊断：`vc/mod.rs` 新增 `pub struct VcDiagnostics` 与只读命令 `vc_diagnostics_get`（注册 `startup/commands.rs`），返回 `{ vcEnabled, uiAutomation, modelsReady, micPermission, hotkeyRegistered, handsFreeActive, recentLatencies }`；前端 `voiceControlModel.ts` 新增类型守卫与格式化，`VoiceControlSection.tsx` 卡底部只读诊断行 `role="status"`（挂载 / window focus / 开关变化刷新，失败显示「诊断不可用：…」）。完整 R6 诊断卡仍留后续批次。
- 前端暂停卡：`vcPillReducer.ts` 增 `paused` / `pausedTurnId` 与 `paused`（仅 mouse、按 turnId 栅栏）/ `paused_dismiss`；`useVcPillState.ts` 订阅 `vc-paused` 并 30 秒自动 `paused_dismiss`（`VC_PAUSED_AUTO_DISMISS_MS`）；`VcPill.tsx` 新增 `PausedCard`（「已暂停：检测到你在操作鼠标」，「继续」/「收起」，PTT 回待命、免提保持免提回聆听）。
- 测试：`vc::r#override` 9 例、`vc::latency` 5 例、`vc::tests` 诊断字段、`vc::fastpath` 白名单归一、`voice::session` 停止词仅绑定回合、`voice::tests` 源码守卫与接线、`vc::runner` 延迟记录守卫、`bot_model_loop` / `ask_engine` / `bot_slash/confirm_meta` / `bot/mcp/elicit` 门控；`vc::` 101 passed、`voice::` 135 passed / 2 ignored、`bot_slash::` 22 passed；前端 `vcPillReducer.test.ts` / `useVcPillState.test.ts` / `VcPill.test.tsx` / `VoiceControlSection.test.tsx` 4 文件 99 例、`src/components/VoiceControl` 8 文件 133 例。
- 文档：`SPEC.md` 6-155、矩阵 6-155（ACC-P-49）、`docs/acceptance/cards-09-voice.md` 头部 14 条（6-142~6-155）/ ACC-P-36~49、`docs/acceptance/event-names.md` 340（新增 dotted `vc.latency` / `vc.paused` / `vc.stop_word` 与广播 `vc-paused`）、架构 423 文件 / 19.8 万行与树 / §6.4 条目、事实表、设计 / 台账、A+ 状态与 §9、验收队列重生成。
- **未实机覆盖（如实声明）**：真实鼠标移动 >24px 触发暂停卡、工具执行/确认等待期间不误触发、继续/收起/30 秒自动回待命与免提保持免提回聆听、真实麦克风停止词整句停轮与非整句对照、`vc.latency` 真实耗时字段与无敏感内容、设置页诊断行真实状态与错误态、连续起停无残留线程尚未在运行中的 Tauri 实机验证；Windows 实机未验证。

## 17. 语音 L2 实机发现修复（2026-12-27，VC-21~VC-24）

> 状态：**已实施（已合入 `35d990eb`；L1 定向通过，待实机复测）**。依据 `docs/realmachine-voice-2026-12-26.md` §九发现与台账 VC-21~VC-24。

- **VC-21（P3-5 停止词泄漏）**：`voice/session.rs` 用 `barge_stops: utterance → {turn_id, session_id?}` 记录开口打断的被停旧回合（`activate`/`discard_current`/`stop_with_phase` 清空、终稿与错误/空句清理）；`try_local_stop_word(app, Option<&str> utterance_id, transcript)` 先消费该句 barge 语境再回退当前已绑定回合，旧回合仍绑定才 `bot_stop_for_voice`+`vc-stop-requested`，否则只归因审计 `vc.stop_word`（未绑定只带 turn）并 `override::stop(None)`；不建新 turnId、不派发；非停止词句正常派发。测试拆出 `voice/session_tests.rs`（514 行）并新增“旧轮解绑后迟到停止词仍拦截”和“开口打断后非停止词正常派发”复现用例；`voice::` 145 passed / 2 ignored。
- **VC-22（P1-5 滚动时序）**：`ui/macos.rs::scroll_at` 在 `CGEvent::post(MouseMoved)` 后等待 `SCROLL_MOVE_SETTLE_MS=30ms` 再发滚轮事件；`ui/mouse.rs` 新增源码顺序回归测试。
- **VC-23（P5-6 自身窗口误报）**：`ui/mouse.rs::point_in_own_window` 用 `CGWindowListCopyWindowInfo` 枚举本进程普通层级（layer=0）窗口矩形；`bot_ui/mouse.rs::screen_hit_failure_at` 在整屏命中读取失败时按落点是否自身窗口返回 `OWN_WINDOW_SCREEN_DENIED` 拒绝或原读取失败错误，`screen_hits_for` 与 `verify_screen_point` 均走同一分类；`bot_ui::mouse` 15 例通过。
- **VC-24（P3-12 确认卡语音反馈）**：`vcPillReducer.ts` 增 `confirmVoicePhase`（recording/finalizing/null）：working+confirm 收到 `vc_phase` recording/finalizing 时只记录阶段不清确认卡，idle/cancelled/PTT error 清提示，`confirm_resolved` 一并清；`partial` 在确认卡 recording 阶段接收；`VcPill.tsx::ConfirmPanel` 显示「正在听你答复…」/「正在识别答复…」、5 柱电平与临时字；新增 `VcPillConfirmVoice.test.tsx` 与 reducer 用例。
- **门禁**：`cargo fmt --check`、`clippy --all-targets -- -D warnings`、`voice::` 145 passed / 2 ignored、`bot_ui::mouse` 15 passed、`ui::mouse` 7 例（6 passed / 1 ignored）、`VoiceControl` 9 文件 137 passed、`npx tsc --noEmit`、`npx oxlint src`、架构模块地图对拍通过；实机复测仍待做（P3-5/P1-5/P5-6/P3-12）。
