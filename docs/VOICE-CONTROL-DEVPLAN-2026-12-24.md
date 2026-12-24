# 语音操控开发计划（2026-12-24）

> 状态：**执行中**。按 [VOICE-CONTROL-DESIGN-2026-12-23.md](./VOICE-CONTROL-DESIGN-2026-12-23.md) §12 的推荐值执行（D-1 路线 A / D-2 按住说话 / D-4 只看前台 / D-5 本地识别 / D-6 语音会话不可逆一律确认 / D-7 工具范围桌面组 / D-8 `ui_key`+`ui_scroll` / D-9 鼠标抢占 / D-10 留痕+一键清除 / D-11 指定模型+视觉探针 / D-12 先落内核 / D-13 胶囊在桌面浮窗（2026-12-24 按用户要求由主窗口内调整）/ D-14 不播报）。
> 代码现状按 2026-12-24 工作区（v0.7.0，头部 `6fe54955`）核对。本文件只记「怎么分批、每批动哪些文件、过哪些门禁」；设计与依据看方案与调研文档。

## 0. 批次总览

> **进度（2026-12-24）**：批 1 ✅ / 批 2 ✅（含切片 1+2） / 批 3 ✅ / 批 4 ✅（采集 + VAD + 状态机 + 热键 + 模型下载 + 胶囊六态 + ASR DSP：fbank→LFR→CMVN→四输入 ONNX→CTC 解码；VAD 补 64 样本上下文、PTT 事件串行、模型就绪缓存、胶囊改桌面浮窗）。改造阶段 A ✅（两键热键配置 + 浮窗文字/回复投影 + 420×420 多屏锚定，见 §6）；阶段 B ✅ 核心 + 波形 + 自动收起（`vc-partial`、拖动/位置记忆未做，见 §7）。真机验证随真机批次。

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
**切片 2（待做）**：窗口截图（macOS CGWindowID 定位 / Windows PrintWindow +
`Win32_Graphics_Gdi` 特性）、截图内存直通进消息（`media.rs` 加 PNG 字节编码 +
发送链注入点）、桩转录集成测试（方案 §9.1）。
**看屏方式已裁决**：录屏 vs 截图的对比见
[VOICE-CONTROL-SCREENCAST-RESEARCH-2026-12-24.md](./VOICE-CONTROL-SCREENCAST-RESEARCH-2026-12-24.md)
（S-1 推荐采纳「变化触发 + 动作后 settle 终帧」两个思想进窗口截图；S-2 推荐不做录屏，
维持 D-1 A + 截图路线，realtime 视频流维持另立评估）。切片 2 实施前等这两项拍板。

- `src-tauri/src/vc/context.rs`：前台窗口树文本装配（150 行 / 6000 字符裁剪）+ 窗口内存截图（macOS `screencapture -l`、Windows 进程内截图）+ 缩放（复用 `image`）。
- `src-tauri/src/vc/runner.rs`：识别文本 → `VC_SESSIONS` 登记 → 组装内容部件 → 走 `bot_chat` 发送链；回合结束注销。
- `src-tauri/src/bot/dispatch.rs`：范围闸一步（VC 会话内非桌面组工具硬拒，位置在休眠组兜闸之后）；`docs/TOOL-EXECUTION-FACT-SHEET` 闸序同步。
- `src-tauri/src/bot/constants.rs`：`VC_MAX_MUTATING_ACTIONS=12` / `VC_TURN_TIMEOUT_SECS=180`（SOP 常量表同步）。
- `src-tauri/src/bot/config/types.rs` + `commands.rs`：`voiceControl` 块（开关、遮蔽名单、操控模型）+ `preserve_non_ui_fields`；`vc_settings_get/set` 命令注册。
- `src-tauri/src/error.rs`：`VcDisabled` 等错误码 + 前端 `errorHandler.ts` 同步（`audit_error_codes` 对拍）。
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

> 状态：**已实施**；方案与依据见 [VOICE-CONTROL-HOTKEY-OVERLAY-REDESIGN-2026-12-24.md](./VOICE-CONTROL-HOTKEY-OVERLAY-REDESIGN-2026-12-24.md) §3.6。阶段 B（macOS `NSPanel` 非激活/全屏覆盖、Windows noactivate、同热键停止、真实波形、自动收起）见 §7；`vc-partial`、拖动/位置记忆未做。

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

> 状态：**已实施（核心 + 波形 + 自动收起）**；方案与依据见 [VOICE-CONTROL-HOTKEY-OVERLAY-REDESIGN-2026-12-24.md](./VOICE-CONTROL-HOTKEY-OVERLAY-REDESIGN-2026-12-24.md) §3.6。未做：`vc-partial` 流式识别文字、浮窗拖动/位置记忆、`set_ignore_cursor_events(true)` 点击穿透。

**落地内容**：

- **原生非激活 / 全屏覆盖**：新增 `src-tauri/src/voice/pill_native.rs`（258 行）。
  - macOS：把 Tauri 创建的浮窗类替换为 `NSPanel` 子类 `WMessageVcPillPanel`（仅当新类实例大小与旧类逐字节一致才 `set_class`，否则返回错误走回退），覆写 `canBecomeKeyWindow` / `canBecomeMainWindow` 返回 `NO`、`_isNonactivatingPanel` 返回 `YES`；在保留原 styleMask 基础上叠加 `NonactivatingPanel`，`hidesOnDeactivate = false`，collectionBehavior 加 `CanJoinAllSpaces | Stationary | FullScreenAuxiliary | IgnoresCycle`，`setFloatingPanel(true)` / `setBecomesKeyOnlyIfNeeded(false)`；随后设 `level = NSStatusWindowLevel`（实机修正：`setFloatingPanel(true)` 会把层级重置回 floating=3，层级必须放在面板设置之后）；再在方法存在时经 SPI `_setPreventsActivation:YES` 同步 WindowServer 非激活标记（实机修正：AppKit 只在 NSPanel 初始化时打该标记，类替换后只改 styleMask 不会补打，点击透明边距仍会激活应用）。
  - Windows：窗口扩展样式叠加 `WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW`，`SetWindowPos(HWND_TOPMOST, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED)` 置顶；其它平台空操作。
  - `voice/pill.rs`：浮窗构建加 `.focusable(false)` / `.accept_first_mouse(true)` / `.visible(false)`，构建成功后先 `pill_native::apply` 再 `window.show()`（非激活标记要在首次进场前就位）；任何一步失败只 `log::warn` 并保留普通置顶浮窗，不阻断功能。
- **同热键停止**：`voice/mod.rs` 增加在途语音回合登记 `TurnTracker`（`track` / `bind` / `end` / `terminal_status` / `decide_press`）与 `vc_turn_bind` / `vc_turn_end` 命令。识别成功先在 `release_sync` 登记 turn 再发 `vc-transcript-ready`（先登记再发事件，避免热键抢跑）；按下 PTT 时 `decide_press`：已绑定会话 → 发 `vc-stop-requested` 给 `vc-pill` 并调 `bot_stop(Some(session_id))` 后返回 idle、不开新录音；识别已出但主窗口未回执 accepted → 忽略按下，10 秒超时释放（防热键永久失效）；无在途回合 → 正常走前置检查开录音。终态清理双保险：模型循环 `bot-turn-status` 终态与 panic 兜底调 `note_bot_turn_status`；前端 `vc-turn-rejected` / `vc-turn-failed` 回执调 `vc_turn_end`；关闭语音操控开关 `clear_tracked_turn`。`bot_slash::bot_stop` 与 `exec_steps::clear_for` 泛型化到 `R: tauri::Runtime`，`bot_stop` 经 `bot.rs` 门面 re-export 供 `voice` 族引用（`audit_bot_namespace` 要求）。前端 `VcPillWindow` 的 `vcBridge` 回执补 `vc_turn_bind` / `vc_turn_end`，`useVcPillState` 订阅 `vc-stop-requested` 把处理中卡片切到「正在停止…」。
- **真实音量波形**：`voice/audio.rs` 新增 `frame_level`（每帧 RMS × 4 夹到 0..1），cpal 回调把峰值写入 `Arc<AtomicU32>`（`fetch_max`，独立原子槽，不消费 PCM 帧通道）；`voice/mod.rs` 起独立线程每 50ms（约 20Hz）`swap(0)` 取峰值并广播 `vc-level { level }`，`release` / `cancel` 停掉该线程并补发 0。前端 `VcPill` 的 `RecordingBar` 在红点与计时之间显示 9 柱波形，每 80ms 采样最新电平滚动柱高（最低 15%），`vc-level` 非法载荷忽略；`.vc-pill-wave-bar` 高度过渡走 `--dur-chip` / `--ease-out` token，`prefers-reduced-motion` 下 `transition: none`。
- **完成后自动收起开关**：`voice/hotkey.rs` 的 `vc-settings.json` 升到版本 2，新增 `autoCollapse` 字段（默认 `false`，旧配置缺字段/损坏按关闭解析，且不影响热键字段读写）；新增 `auto_collapse_enabled`、`set_auto_collapse_with`、命令 `vc_auto_collapse_get` / `vc_auto_collapse_set`；改开关走 `op_lock`、保留当前热键、同值幂等不写审计，翻转落盘后审计 `vc.auto_collapse_change | enabled=... | user=...`，功能开启时向 `vc-pill` 广播 `vc-auto-collapse { enabled }`。设置页「语音操控」新增「完成后自动收起」卡片（`aria-label` / `aria-pressed` / 错误 `role="alert"`）；`useVcPillState` 挂载读设置并订阅广播，开启时 `phase === "done"` 停留 3 秒自动 `dismiss` 回待命（新状态/新回合取消旧定时器），错误卡片不自动收起。
- **文档与审计**：`docs/rust-bot-architecture.md` 登记 `voice/pill_native.rs` 与各改动文件行数（401 文件）；`docs/acceptance/event-names.md` 增 `vc.auto_collapse_change`、`vc-level`、`vc-stop-requested`、`vc-auto-collapse`（共 301 条）；设计文档与改造方案文档补阶段 B 落地状态。

**验收**：

- `cargo fmt --all -- --check` ✅；`cargo clippy --offline --all-targets -- -D warnings` ✅。
- `bash scripts/test-fast.sh` ✅。
- `bash scripts/test-all.sh` ✅：cargo nextest 3044 passed / 14 skipped；vitest 150 文件 1542 passed；tests-audit 12 个 pytest（71 passed）+ 4 个独立守卫脚本全过。
- Windows 交叉编译检查：`cargo check --offline --target x86_64-pc-windows-gnu` ✅（仅编译验证，Windows 实机行为无法在本机验证）。

**实机 macOS 验证记录（2026-12-24，debug 构建 + Vite dev，隔离 `HOME=/tmp/wm-verify-home`，未改 live 数据）**：

- 环境：隔离 HOME 只读复制真实语音模型（VAD / SenseVoice / 词表）；因隔离 HOME 空白无默认钥匙串，新建隔离 `login.keychain-db`（未触碰真实钥匙串，事后 `security default-keychain` 复核）；临时隔离 keyring service 名验证「允许机器人操作桌面界面」开关（测后已还原补丁并清理隔离条目）；热键设为 `⌃J` 以便用合成按键驱动。
- 原生面板：`CGWindowListCopyWindowInfo` 显示语音浮窗 `layer=25`（修复前为 3，层级被 `setFloatingPanel` 重置）；辅助功能子角色为 `AXSystemDialog`（主窗口为 `AXStandardWindow`）；`bot.log` 无「应用浮窗原生增强失败」告警。
- 全屏覆盖：Safari 全屏（1920×1080）时浮窗仍 `layer=25`，截图确认浮窗绘制在全屏 Safari 之上。
- 热键不抢焦点：Safari 全屏前台时用合成 Ctrl+J 长按触发全局热键，`lsappinfo front` 前后均为 Safari；`bot.log` 出现 PTT 警告确认热键已被处理。
- 非激活点击（对照实验）：修复前点击浮窗透明边距 (1850,932) 后前台从 Safari 变 wmessage；补上 SPI 同步后同点连续采样 t0.4 / t1.2 / t2.2s 前台均保持 Safari；点击按钮中心 (1874,955) 正常送达并触发 `vc_pill_open_settings` 把主窗口带到前台。
- 自动收起设置：设置页可见「完成后自动收起」卡片（默认「已关闭」）；点开启后 `vc-settings.json` 写入 `"autoCollapse": true`，`bot.log` 出现 `vc.auto_collapse_change | enabled=true | user=renshi`；重启应用后开关仍显示「已开启」（持久化）。
- 前置全链：`⌃J` 热键注册成功，按下后通过 vc 开关、UI 自动化开关、模型就绪、麦克风权限四道前置，走到 `audio::start_capture()`。
- **未实机覆盖（硬件限制，如实声明）**：本机 Mac mini 无任何音频输入设备（`AVCaptureDevice` 发现 0 个麦克风，`system_profiler SPAudioDataType` 仅列输出设备；cpal 报 `打开麦克风失败：读麦克风默认格式失败…coreaudio-rs`），因此「录音态波形随音量变化、录音中取消按钮点击、真实 ASR → 转录 → 同热键停止、`done` 3 秒自动收起」未能在本机实机走通；这些路径以 Rust 单测（电平归一/峰值槽不消费 PCM/回合状态机/接线守卫/自动收起配置）与前端 reducer/组件测试（`vc-level` 波形、`vc-stop-requested` 切停止、3 秒自动收起与默认关闭、设置页读取与失败提示）覆盖。多显示器/混合 DPI 仍仅单测（本机单屏）；Windows 全部实机行为未验证。
