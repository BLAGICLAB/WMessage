# 聊天输入框中文语音输入实施方案（2026-12-17）

> 状态：**方案，未实施**。代码现状按 2026-12-17 工作区（v0.6.5）核对；结论依据见调研文档 [VOICE-INPUT-RESEARCH-2026-12-17.md](./VOICE-INPUT-RESEARCH-2026-12-17.md)。
> 一句话：输入框底栏加麦克风 → 默认用本地 SenseVoice-Small ONNX（复用仓库 `ort`，VAD + 周期重识别模拟流式）→ 光标处插入可编辑文本、绝不自动发送；云 ASR 仅作为用户显式开启的可选档；音频不落盘、审计不记文本、密钥只进 keyring。

## 1. 目标与非目标

### 1.1 目标

- 在聊天模块输入框内提供**中文优先的语音听写**：普通话、中英混说为主，支持英语/粤语/日语/韩语可选；输出标点与数字规整（ITN）尽量可用；可编辑、可取消、可撤销式不覆盖既有文本。
- **默认本地离线**：首次使用按需获取约 230MB 模型，识别过程零网络请求；与 `src-tauri/src/ocr.rs`「绝不上传外网」的隐私红线同一基线。
- **桌面交互对齐主流**：输入框可见麦克风按钮（点击开始/停止）、状态反馈（正在听/临时文字/音量脉冲）、Esc 取消、Enter 结束不误发送；Phase 3 提供可配置的全局按住说话热键。
- macOS 10.15+ 与 Windows 10/11 双平台；不破坏现有 `x86_64-pc-windows-gnu` 交叉构建、现有输入框布局推导链与 IME 行为。

### 1.2 非目标（本期不做）

- 语音对话 / 实时通话 / 语音控制 Agent（ChatGPT Voice 模式那一类）。
- 系统级输入法（往其他 App 注入文字）、跨应用听写；我们只写入本应用聊天输入框（全局热键只是唤起本应用并把文字写进输入框）。
- 长会议录音、说话人分离、翻译、歌声识别、听写命令词。
- 默认走云端；自动把本地失败静默切到云端；自动上传上下文/屏幕/聊天历史。
- 引入 Python 侧车 / vLLM / PyTorch / `sherpa-onnx` C++ 预编译库；为 macOS 26 SpeechAnalyzer 抬高最低系统版本。
- 默认开启「AI 润色」改写用户原话（只做显式可选、仅文本）。

---

## 2. 现状约束（代码事实，设计必须遵守）

| 约束 | 位置/事实 | 对方案的影响 |
|---|---|---|
| 底栏布局推导链锁定 | `src/components/ChatPanel/chatLayout.ts`：`COMPOSER_PLUS_W=28`、`COMPOSER_CHIP_ICON_W=40`×3、`COMPOSER_SEND_W=32`、`COMPOSER_GAP=4`、5 个间距 → `COMPOSER_ICON_ROW_W=200`、`COMPOSER_MIN_W=222`、`CHAT_FULL_LAYOUT_MIN_W=950`；`chatLayout.test.ts` 快照断言这三值且断言 `tauri.conf.json` `minWidth` 相等；`ChatPanel.tsx` 中栏 `style={{ minWidth: COMPOSER_MIN_W }}` | 底栏加麦克风必须同步改常量、`chatLayout.test.ts` 快照与 `tauri.conf.json` 的 `minWidth`（见 §6.1，新值 232 / 254 / 982） |
| 禁用语义 | `InputArea.tsx:149` `controlsDisabled`（`viewedBusy` 或 `botDisabled`）；textarea `disabled={controlsDisabled}`；底栏下拉仍可点（本地 UI） | 麦克风归入「对外交互」：`controlsDisabled` 时禁用；录制中发送键禁用、textarea `readOnly`（不 `disabled`，保焦点/选区） |
| IME 组合态 | `InputArea.tsx:334/355` 已对 `isComposing` 放过 Enter | 麦克风点击不抢焦点（`onMouseDown` 阻止默认）；若正在组合输入先让浏览器提交组合再开始；录制中 `readOnly` 防 IME 与临时文本打架 |
| 发送清空 | `useChatSend.ts` 多处 `setInput("")`；`ChatPanel.tsx` `useAutoGrow(taRef, input)`；`ChatPanel.tsx:962 onPickStarter={setInput}` | 语音钩子持有 `before` / `tail` 快照，临时文本只在两者之间替换；发送/停止/切会话/卸载时先取消录制；录制中外部路径改写 `input` 时钩子检测到并取消、保留外部值（见 §6.3 外部改写守卫） |
| 事件/命令模式 | `app.emit("事件名", payload)` + 前端 `listen`；命令集中在 `lib.rs` `generate_handler!` | 新增 `voice-event` 单事件通道（带 `dictationId` 与 `kind`）+ 少量命令；按 `dictationId` 过滤迟到事件 |
| 全局快捷键现状 | `lib.rs:379-409` 的 handler 在 `event.state() != Pressed` 时直接返回；已注册 W/N/T | Phase 3 要支持按住说话需在 handler 里对语音快捷键分支处理 `Pressed` 与 `Released`，且不改变现有三键行为 |
| ort 与模型模式 | `ort 2.0.0-rc.13`（`ort-sys` API_VERSION=17，即最低 ORT 1.17）；Windows 铺装 ORT 1.28.0 DLL（`scripts/stage-windows-bundle.sh`）；`ort_env.rs` 预检 + `mark_env_failed`；`ocr.rs`/`embed.rs` 都是 `OnceLock<Result<Engine,String>>` + `spawn_blocking` + `with_intra_threads(2)` | 直接复用 `ort` 加载 SenseVoice ONNX；模型懒加载、失败降级不影响聊天；复用 `ort_env::preflight`/`catch_unwind`；不新增原生运行时 DLL |
| Windows 交叉构建 | `x86_64-pc-windows-gnu` 目标检查；`ort` 在 Windows 用 `load-dynamic`；sherpa-onnx 官方文档明确不支持 MinGW、预编译库按 VS 2022 构建（见调研 §2.2） | 新增依赖须纯 Rust 或能 gnu 交叉编译（`cpal` 需 Phase 0 用该命令验证）；不引 `sherpa-onnx` C++ 库 |
| 配置/密钥模式 | `BotConfig` + `BotConfigView`；窄命令持 `CONFIG_WRITE_LOCK` 读改写（如 `bot_set_perm_mode`）；`bot_set_config` 用 `preserve_non_ui_fields` 保住设置页无入口字段；`KeySlot` 枚举 + keyring + Linux 明文降级（0600） | `BotConfig.voice` 作为新块；**加入 `preserve_non_ui_fields`**，只由 `voice_config_set` 窄命令改；云 key 新增 `KeySlot`，不落 JSON、不进日志/view |
| 打包与权限 | `tauri.conf.json`：`minimumSystemVersion:"10.15"`、`hardenedRuntime:false`、`signingIdentity:"-"`、`entitlements:null`，仓库无 Info.plist；CSP 严格；capabilities 无媒体权限；`tauri.conf.json` 支持 `bundle.macOS.infoPlist`（也可在配置同目录放 Info.plist） | macOS 新增 `NSMicrophoneUsageDescription`（`src-tauri/Info.plist` + 配置指向）；Rust 侧 `cpal` 采集，不动 CSP、不给 WebView `getUserMedia`；未来若开 hardened runtime 再加 `com.apple.security.device.audio-input` |
| 文档/门禁约定 | 功能变更须同步 `SPEC.md`；验收矩阵/卡片有 `audit_acceptance_matrix.py` 门禁；快检/全量 `bash scripts/test-fast.sh` / `bash scripts/test-all.sh` | 落地提交须带 SPEC 条目 + 验收矩阵/卡 + 测试；本轮只出方案，不改代码与 SPEC |

---

## 3. 总体架构

```
┌────────────────────────── 前端（React） ──────────────────────────┐
│ InputArea.tsx：麦克风按钮 / 录音状态 / readOnly / Enter·Esc 拦截    │
│ useVoiceInput.ts：dictationId 生成、事件过滤、before/局部/tail 拼装  │
│ VoiceSection.tsx（设置页）：引擎/语言/麦克风/模型/词典/云 key/热键   │
└───────────────┬───────────────────────────────▲───────────────────┘
      invoke 命令 │ voice_start/stop/cancel/...   │ listen("voice-event")
                ▼                               │
┌────────────────────────── 后端（Rust） ──────────────────────────┐
│ voice/mod.rs  VoiceManager（单活会话 + 状态机 + 事件发射 + 审计）    │
│   ├─ voice/audio.rs   cpal 采集 → 单声道 f32 → 16k 重采样 → 限长环缓   │
│   ├─ voice/vad.rs     Silero VAD ONNX（ort）→ 语音起止/去首尾静音      │
│   ├─ voice/sensevoice.rs  ort 推理：Fbank→LFR→CMVN→CTC 解码          │
│   ├─ voice/text.rs    替换词典 / 自动整理规则 / 分段拼接 / 可选 LLM     │
│   ├─ voice/models.rs  模型目录解析 / 校验 /（可选）下载               │
│   └─ voice/cloud/     Phase 2：火山 WS / OpenAI 兼容（流式/整段）     │
│ 配置：BotConfig.voice ←→ voice_config_set；KeySlot::Voice* ←→ keyring │
└──────────────────────────────────────────────────────────────────┘
```

### 3.1 数据流（本地档）

1. 点击麦克风 → 前端生成 `dictationId`（uuid v4）→ `invoke("voice_start", { dictationId, sessionId })`。
2. 后端校验：无其它活动会话、配置已启用、本地模型就绪（或云端已配置且已确认上传）。先发 `state: starting`；懒加载模型与打开麦克风完成后发 `state: listening`。
3. cpal 回调线程只做采集 → 发送原始帧；处理线程转单声道、重采样到 16k、做 VAD（Silero ONNX，512 样本/帧）。丢弃开头静音，保留有效语音缓冲；同时以 10Hz 发 `level`（RMS）。
4. **模拟流式**：说话期间每 ~450ms（且上一次推理已完成）把当前有效语音送 SenseVoice 推理一次 → 得到整段临时文本 → 发 `partial`（全量文本，前端在锚点处整体替换临时区）。先到达的结果先发；用 `seq`/会话代次丢弃过期结果。
5. 停止（再点麦克风 / Enter / 热键松开）→ 发 `state: finalizing` → 在阻塞线程做最后一次完整推理（截掉尾部静音）→ 发 `final { text }`（空语音也发 `final { text: "" }`，由前端提示「没有识别到语音」并恢复原文）。随后状态回 idle（不再发额外事件）。
6. 取消（Esc / 取消按钮 / 切会话 / 组件卸载 / bot 进入 busy 或关闭）→ `invoke("voice_cancel")`：停 cpal、丢弃缓冲（内存清零）、不产生 `final`；发 `cancelled`（多来源触发的取消靠它通知前端）。前端立刻恢复 `before + tail`。
7. 任何错误 → 发 `error { code, message }`，停采集、释放会话、恢复输入框原文；错误文案不含任何音频/密钥内容。

**模型只加载一次**：`OnceLock<Result<Arc<Engine>, String>>`，首启在 `spawn_blocking` 里加载（含 `ort_env::preflight` + `catch_unwind`）；加载失败缓存原因，仅语音功能降级、不影响聊天。是否在空闲后释放模型：先不做，按 Phase 0 的常驻内存实测决定（若 >1.2GB 再加入「空闲 3 分钟释放」）。

### 3.2 会话与状态机

前后端共享状态：`idle → starting → listening → finalizing → idle`；`starting/listening/finalizing` 任一步可 `error` 或 `cancelled` 回 `idle`（以前端收到终态事件为准，后端不等前端）。

| 当前态 | 触发 | 下一态 | 后端动作 | 发射事件 |
|---|---|---|---|---|
| idle | `voice_start(id)` | starting | 占位活动会话（拒绝并发）；校验配置/模型；启动任务 | `state: starting` |
| starting | 模型加载 + 采集就绪 | listening | 启动 cpal、VAD、处理任务 | `state: listening` |
| starting | 加载/权限/设备失败 | idle | 清理占位 | `error` |
| starting | `voice_cancel(id)` | idle | 取消加载/停止采集 | `cancelled` |
| listening | 周期推理 | listening | 临时文本（去重后才发） | `partial { seq, text }` |
| listening | 音频电平（~10Hz） | listening | RMS | `level { rms }` |
| listening | `voice_stop(id)` | finalizing | 停采集、要求处理任务收尾 | `state: finalizing` |
| listening | `voice_cancel(id)` | idle | 停采集、清缓冲 | `cancelled` |
| listening | 达到 60s 上限 | finalizing | 自动停止（随后正常 final） | `state: finalizing` |
| listening | 采集/推理不可恢复错误 | idle | 清理 | `error` |
| finalizing | 最终推理完成 | idle | 释放会话 | `final { text }` |
| finalizing | 最终推理失败 | idle | 清理 | `error` |
| finalizing | `voice_cancel(id)` | idle | 丢弃结果，即使推理在跑也不再发 final | `cancelled`（与 final 竞争时由代次锁保证只发一个终态） |

- 单活：`VoiceManager.active: Mutex<Option<Active>>`；同时只允许一个会话，重复 `voice_start` 返回 `already_active`。
- `dictationId` 由**前端生成**并在事件里回显——避免「后端先发事件、`invoke` 才返回 id」的竞态；前端丢弃 `dictationId` 不匹配的事件。
- 终态互斥：会话对象带 `AtomicU8`（0=active, 1=finished, 2=cancelled）和 `seq`；发 `final`/`error`/`cancelled` 前 CAS，保证恰好一个终态事件。
- 并发边界：`id` 变更后旧任务的结果全部丢弃；`voice_stop`/`voice_cancel` 对未知 id 幂等返回 `Ok(())`。

---

## 4. 模块与文件清单

### 4.1 后端（Rust）

| 文件 | 新增/修改 | 职责 |
|---|---|---|
| `src-tauri/src/voice/mod.rs` | 新增 | `VoiceManager` 状态机、会话生命周期、命令（`voice_status`/`voice_start`/`voice_stop`/`voice_cancel`/`voice_config_set`/`voice_set_cloud_key`/`voice_clear_cloud_key`）、事件发射、审计、纯文本拼接入口 |
| `src-tauri/src/voice/audio.rs` | 新增 | cpal 设备枚举/打开、采集回调、立体声→单声道、`f32` 归一、重采样到 16k（48k/44.1k/32k 等，纯函数可测）、限长缓冲、RMS；独立线程持有 `cpal::Stream`（规避 `!Send`）；错误映射（权限/无设备/设备断开） |
| `src-tauri/src/voice/vad.rs` | 新增 | Silero VAD ONNX（`ort`，16k/512 帧，`state_in/state_out` 递推）、语音开始/结束门限与 hangover、去首尾静音；纯状态机部分可脱离模型单测 |
| `src-tauri/src/voice/sensevoice.rs` | 新增 | SenseVoice ONNX 引擎：Fbank/LFR/CMVN（读 ONNX metadata 的 `neg_mean`/`inv_stddev`）、输入张量构造、CTC 贪心解码、特殊 token 过滤、ITN 开关；模型目录/哈希校验；推理串行（`Mutex<Session>` 或专用推理线程） |
| `src-tauri/src/voice/text.rs` | 新增 | 替换词典清洗与应用（最长优先、限条数/长度）、保守「自动整理」规则、分段拼接/重叠去重、可选 LLM 整理（只发文本；超时/失败回落原文）、错误码到用户文案映射 |
| `src-tauri/src/voice/models.rs` | 新增 | 模型目录解析（env → exe 同目录 → mac bundle Resources → 数据目录 → 仓库根）、文件齐全/大小/SHA-256 校验、`.verified` 标记；Phase 1 下载器（若 D-2 选定） |
| `src-tauri/src/voice/cloud/mod.rs` 等 | 新增（Phase 2） | `AsrSession` 抽象、火山 2.0 WebSocket 适配（首选）、OpenAI 兼容 `/v1/audio/transcriptions` 整段适配；连接/鉴权/帧编解码/超时/取消；无任何自动回退到云 |
| `src-tauri/src/bot/config/types.rs` | 修改 | 新增 `VoiceConfig`（`#[serde(default)]`）、`BotConfig.voice: Option<VoiceConfig>`、`BotConfigView.voice`、`KeySlot` 增加语音云槽位（`VoiceVolcengine`/`VoiceAliyun`/`VoiceOpenai`，按需增） |
| `src-tauri/src/bot/config/commands.rs` | 修改 | `preserve_non_ui_fields` 保留盘上 `voice`；`bot_get_config` 映射 voice 视图（含 `cloud_key_present`）；新增窄命令 `voice_config_set`、`voice_set_cloud_key`、`voice_clear_cloud_key`（持锁、审计、不记密钥） |
| `src-tauri/src/bot/config/keyring.rs` | 修改 | 新 `KeySlot` 的 `keyring_user` / 明文降级文件名 / 迁移映射 / 测试 |
| `src-tauri/src/lib.rs` | 修改 | `app.manage(VoiceManager::default())`；`generate_handler!` 注册命令；Phase 3 在全局快捷键 handler 里给语音快捷键分支处理 `Pressed`/`Released` |
| `scripts/fetch_asr_models.sh` | 新增 | 仿 `fetch_ocr_models.sh`：ModelScope 主源、HF 回退、`.partial` 写入、大小/HTML 检查、SHA-256 失败即拒；Phase 0 固定上游真实指纹 |
| `src-tauri/Info.plist` | 新增 | `NSMicrophoneUsageDescription`（文案见 §9）；`tauri.conf.json` 里 `bundle.macOS.infoPlist = "Info.plist"` |
| `src-tauri/tauri.conf.json` | 修改 | `minWidth` 950 → 982（§6.1）；`bundle.macOS.infoPlist`；仅当 D-2 选择随包才把模型目录加进 `bundle.resources`（Windows 同步 `tauri.windows.conf.json`） |

### 4.2 前端（TypeScript/React）

| 文件 | 新增/修改 | 职责 |
|---|---|---|
| `src/components/ChatPanel/chatLayout.ts` | 修改 | 新增 `COMPOSER_MIC_W = 28`；`COMPOSER_ROW_GAPS` 5→6；新推导值 232 / 254 / 982；注释同步 |
| `src/components/ChatPanel/chatLayout.test.ts` | 修改 | 快照改 232 / 254 / 982；保留 `minWidth` 对拍测试 |
| `src/components/ChatPanel/useVoiceInput.ts` | 新增 | `voice_status` 读取、开始/停止/取消、`listen("voice-event")` 订阅与过滤、`before/tail/partial` 状态、选区恢复、会话切换/卸载取消、IME/焦点守卫、错误与提示状态 |
| `src/components/ChatPanel/InputArea.tsx` | 修改 | 底栏麦克风按钮（`Mic`/`AudioLines` 或 `Square` 状态，`aria-pressed`）；录音中状态条；textarea `readOnly` + 占位文案；Enter 结束而非发送、Esc 取消（`window` 级按下监听）；发送/附件禁用；斜杠 picker 抑制；接收 `sessionId`（或从 props 透传）供切会话取消 |
| `src/components/ChatPanel/InputArea.test.tsx` | 修改 | 新增语音状态与交互用例（见 §11.2）；现有基线 props 助手补默认 voice mock/最小 props |
| `src/components/ChatPanel/types.ts` | 修改 | `VoicePhase`、`VoiceEvent`、`VoiceConfigView`、`VoiceStatus` 等前端类型 |
| `src/components/ChatPanel/ChatPanel.tsx` | 修改 | 向 `InputArea` 传 `sessionId`（若采用 props 透传方案）；`viewedBusy`/`enabled` 变化时由 `InputArea`/hook 取消录制 |
| `src/components/SettingsPage/types.ts` | 修改 | `SectionKey` 增加 `"voice"`；`VoiceConfig`/`VoiceStatus` 类型（voice 不进 `SettingsConfig` 表单，见 §5.4） |
| `src/components/SettingsPage/SettingsPage.tsx` | 修改 | SECTIONS 增加 `{ key: "voice", label: "语音输入", icon: Mic }`（放在「基础设置」之后）；惰性挂载 `<VoiceSection />` |
| `src/components/SettingsPage/VoiceSection.tsx` | 新增 | 语音设置面板（引擎、模型、语言、麦克风、替换词典、自动整理、云端、Phase 3 热键） |
| `src/components/SettingsPage/VoiceSection.test.tsx` | 新增 | 状态/切换确认/密钥不回显/保存命令参数（用既有 `invoke` mock 模式） |

### 4.3 依赖新增说明（实施时写进 `Cargo.toml` 注释）

- `cpal`（跨平台音频采集）：std 无音频设备采集，自写 CoreAudio/WASAPI FFI 成本与风险远高于该库；纯 Rust FFI 绑定，无 C++ 构建。**Phase 0 验证 `x86_64-pc-windows-gnu` 可编译**。
- `tokio-tungstenite`（仅 Phase 2 云档）：现有 `reqwest` 未启用 WebSocket 客户端，std 无 WS；若云档只做 OpenAI 兼容 REST 则不需要它（火山流式需要）。
- 不新增：`rubato`（先用仓内纯函数重采样：48k/32k 等整数倍取平均、44.1k 线性插值/窗化 sinc；Phase 0 测 CER 是否受重采样影响再决定）；`hound`（OpenAI 兼容上传来要音频时手写 44 字节 WAV 头即可）；`sherpa-onnx`（官方明确不支持 MinGW、预编译库按 VS 2022 构建，与 Windows 交叉构建冲突，见调研 §2.2）。

---

## 5. 接口契约

### 5.1 Tauri 命令

```rust
// voice/mod.rs
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalModelStatus {
    pub ready: bool,
    pub dir: Option<String>,
    pub missing: Vec<String>,     // ["model.int8.onnx", "tokens.txt", "silero_vad_16k.onnx"]
    pub reason: Option<String>,   // 如 "哈希不匹配" / "onnxruntime 不可用"
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceStatusView {
    pub config: VoiceConfigView,  // VoiceConfig + cloudKeyPresent: bool
    pub local_model: LocalModelStatus,
}

#[tauri::command] async fn voice_status(app: AppHandle) -> CommandResult<VoiceStatusView>;
#[tauri::command] async fn voice_config_set(app: AppHandle, config: VoiceConfig) -> CommandResult<VoiceConfigView>;
#[tauri::command] async fn voice_set_cloud_key(app: AppHandle, provider: String, key: String) -> CommandResult<()>;
#[tauri::command] async fn voice_clear_cloud_key(app: AppHandle, provider: String) -> CommandResult<()>;
#[tauri::command] fn voice_start(app: AppHandle, dictation_id: String, session_id: String) -> CommandResult<()>;
#[tauri::command] fn voice_stop(app: AppHandle, dictation_id: String) -> CommandResult<()>;
#[tauri::command] fn voice_cancel(app: AppHandle, dictation_id: String) -> CommandResult<()>;
```

- 命令均为同步薄入口（内部 `tauri::async_runtime::spawn` / `spawn_blocking`），不在 async worker 上跑 ONNX。
- `voice_status` 只做文件存在/大小/SHA 标记检查，**不加载模型**（不阻塞设置页打开）。
- `voice_start` 的同步错误（`already_active`、`model_missing`、`cloud_consent_required` 等）直接以 `CommandError` 返回；异步错误（权限弹窗被拒、模型加载失败、设备断开、云鉴权）以 `voice-event: error` 返回。前端两条路径都处理。
- `voice_config_set`：全程持 `CONFIG_WRITE_LOCK`，只替换 `cfg.voice`（清洗/钳制后写盘），不碰其它字段；audit `voice.config_set`（只记 `engine`、`language`、`provider`、`replacements_count`，不记词典内容也可，记个数即可）。
- `voice_set_cloud_key`：`key.trim()` 非空；异步 off-main 调 keyring（沿用现有 `write_*_off_main` 模式）；audit 只记 `provider`；返回值/日志/错误串都不得回显 key。`voice_clear_cloud_key` 删除对应槽位并清 `verified` 态（如有）。
- 所有命令结果用 `CommandResult`（现有 `error.rs` 的 `CommandError` 体系），错误 message 面向用户可读中文。

### 5.2 事件：单一通道 `voice-event`

```rust
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum VoiceEvent {
    State { dictation_id: String, phase: VoicePhase }, // "starting" | "listening" | "finalizing"
    Partial { dictation_id: String, seq: u64, text: String },
    Final { dictation_id: String, text: String },
    Error { dictation_id: String, code: String, message: String },
    Cancelled { dictation_id: String },
    Level { dictation_id: String, rms: f32 },           // 0.0..=1.0，约 10Hz
}
```

JSON 示例：`{"kind":"partial","dictationId":"…","seq":7,"text":"帮我把明天的会议改到下午"}`。
- 只用 `app.emit("voice-event", &ev)` 一个事件名（单窗口；顺序由通道保证）。
- `partial.text` 是**本次听写到目前为止的全量文本**（不是增量），前端在锚点处整体替换临时区，天然幂等；`seq` 单调递增，前端再按 `dictationId` 过滤，双保险。
- 前端**只依赖** `dictationId` 匹配；非当前 id 的事件全部丢弃（含上一会话的 `level`/`partial`）。

### 5.3 错误码与用户文案（错误映射集中在 `voice/text.rs`）

| code | 触发 | 前端文案/动作 |
|---|---|---|
| `already_active` | 已有录制 | 「正在听写中，请先结束或取消」 |
| `model_missing` / `model_invalid` | 模型文件缺/大小或哈希不符 | 「本地语音模型未就绪：去 设置 → 语音输入 下载/校验」+ 打开设置按钮 |
| `ort_unavailable` | `ort_env::preflight` 失败 | 「本地语音引擎不可用（onnxruntime 加载失败），可改用云端语音识别或修复运行库后重试」 |
| `mic_permission_denied` | macOS TCC 拒绝 / Windows 隐私开关阻断 | 「未获得麦克风权限」+ 「打开系统设置」按钮（macOS 打开 Privacy_Microphone；Windows 打开隐私麦克风页） |
| `no_input_device` / `mic_busy` | 无设备/被占用/断开 | 「没有可用的麦克风」/「麦克风被占用或已断开，请检查设备后重试」 |
| `engine_load_failed` / `inference_failed` | ONNX/推理异常 | 「语音识别失败，请重试」；审计记原因；保留输入原文 |
| `cloud_consent_required` | 选了云但未确认上传 | 「请先在 设置 → 语音输入 确认允许上传音频」 |
| `cloud_not_configured` | 无 key/配置缺 | 「云端语音识别尚未配置 API Key」+ 打开设置 |
| `cloud_auth` / `cloud_quota` / `cloud_network` / `cloud_protocol` | Phase 2 | 分别提示检查 Key、额度/计费、网络、服务异常；**不自动降级到本地或其它厂商** |
| `too_long` | 超过 60s（正常自动停止，不出现） | 防御性兜底 |
| `internal` | 其它 | 「语音输入出错，请重试」 |

任何 `message` 不得包含音频数据、识别文本、API Key、请求头。

### 5.4 配置模型（`BotConfig.voice`）

```rust
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct VoiceConfig {
    pub enabled: bool,                 // 默认 true（本地功能；点按钮才加载模型）
    pub engine: String,                // "local" | "cloud"，默认 "local"
    pub language: String,              // "auto"|"zh"|"en"|"yue"|"ja"|"ko"，默认 "auto"
    pub input_device: Option<String>,  // None = 系统默认；Some(设备名/id)
    pub auto_clean: String,            // "off" | "rules" | "llm"，默认 "off"
    pub replacements: Vec<VoiceReplacement>, // {from, to}；最多 200 条
    pub hotkey: Option<String>,        // Phase 3；规范化字符串，如 "CmdOrCtrl+Shift+Space"
    pub cloud: VoiceCloudConfig,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct VoiceCloudConfig {
    pub provider: String,              // "volcengine" | "aliyun" | "openai_compat"，默认 "volcengine"
    pub endpoint: Option<String>,      // 仅 openai_compat 用；必须是 https://（或 localhost http）
    pub model: Option<String>,         // 默认火山 "bigmodel_async" / openai "gpt-transcribe"
    pub resource_id: Option<String>,   // 火山 2.0 小时版默认 "volc.seedasr.sauc.duration"
    pub region: Option<String>,        // 阿里默认 "cn-beijing"
    pub send_hotwords: bool,           // 云请求带关键词（来自用户词典 to 值），默认 false
    pub acknowledged_upload: bool,     // 显式上传确认，默认 false；engine=cloud 时必须为 true
}
```

- `VoiceConfigView = VoiceConfig + cloud_key_present: bool`（当前 provider 是否有 key；key 本体永不出后端）。
- `bot_set_config`（设置页整份保存）**不携带 voice**：在 `preserve_non_ui_fields` 里把 `incoming.voice = disk.voice.clone()`（与 `mcp_servers` 同款），否则保存其它设置会把语音配置抹回默认。`preserve_non_ui_fields` 的单测补一条「整份保存不丢 voice」。
- 清洗（`voice_config_set` 入口）：`engine`/`language`/`auto_clean`/`provider` 非法值拒绝或回退默认（与 `perm_mode` 风格一致：返回校验错误更清晰）；`replacements` trim、去空 `from`、去重（同 from 取后者）、`from.len()≤32`、`to.len()≤64`、最多 200 条；`endpoint` 非空时必须 `https://` 或 `http://localhost`/`127.0.0.1`（防明文外发 key）；`hotkey` 格式校验并检查冲突；`engine=="cloud"` 而 `acknowledged_upload==false` 时拒绝保存或强制把 `acknowledged_upload` 置 false 并让前端弹确认（推荐后者：UI 弹窗确认后带 true 再保存）。**切换云服务商或修改自定义 endpoint 时强制重新确认**：后端对比盘上旧值，`provider`/`endpoint` 变化且新提交仍为 `true` 时置回 `false`（前端需对「切换服务商/端点」再弹一次确认），防止确认一次后再把音频导向另一个地址。
- 密钥槽位：`KeySlot::VoiceVolcengine`（`keyring_user="voice_volcengine_api_key"`、降级文件名 `bot-voice-volc-key.txt`）；`VoiceAliyun`、`VoiceOpenai` 同规则。`KeySlot` 是穷尽 match，新增时同步 `keyring.rs` 的迁移/测试（现有测试枚举四槽位处补齐）。

---

## 6. 前端交互与界面

### 6.1 布局改动（必须与测试/窗口配置同步）

底栏从「＋ / 空隙 / 🛡 / 🧠 / ⚡ / 发送」变为「＋ / 🎤 / 空隙 / 🛡 / 🧠 / ⚡ / 发送」；麦克风放左侧＋旁边（与附件同组，视觉高频入口；也可放发送左边，宽度影响相同）：

```
COMPOSER_MIC_W = 28
COMPOSER_ICON_ROW_W = 28(＋) + 28(🎤) + 3×40(🛡🧠⚡) + 32(发送) + 6×4(间距)
                    = 232            （原 200 → +32）
COMPOSER_MIN_W      = 232 + 22 = 254 （原 222）
CHAT_FULL_LAYOUT_MIN_W = 184(NAV_W) + 48(MAIN_PAD_X) + 224(SESSION_RAIL_W)
                       + 32(2×CHAT_COL_GAP) + 254 + 240(CONTEXT_RAIL_MIN_W) = 982
```

- 改 `chatLayout.ts`、`chatLayout.test.ts`（常量快照 200/222/950 → 232/254/982）、`tauri.conf.json` `app.windows[0].minWidth: 982`；`ChatPanel.tsx` 的中栏 `minWidth: COMPOSER_MIN_W` 自动跟随，无需手改。
- `useComposerIconLevel` 的三档让位顺序（推理强度 → 授权 → 模型）不变；麦克风与＋、发送一样是固定图标宽，不参与测字。
- 备选（不推荐，但若不想动窗口下限）：把麦克风放在 textarea 行右侧（textarea 变窄 28px，不改底栏 6 项）。缺点是与底栏控件体系分裂，且 touch target 夹在文本区边缘；选底栏方案。

### 6.2 按钮状态与视觉状态

| 状态 | 麦克风按钮 | textarea | 其他 |
|---|---|---|---|
| `idle` | `Mic` 图标，可点，`aria-label="语音输入"`，title「语音输入（点击开始）」，`aria-pressed=false` | 正常 | 发送/附件正常 |
| `starting` | 禁用态/旋转指示，`aria-busy=true`，title「正在准备语音识别…」 | `readOnly`，保持焦点 | 发送/附件禁用 |
| `listening` | 激活态（品牌色描边/脉动点，`aria-pressed=true`），title「结束并插入（Enter）；取消（Esc）」 | `readOnly`，placeholder「正在听… 说完点麦克风或按 Enter 结束（Esc 取消）」；临时文字实时写入锚点 | 发送禁用；上方显示一行状态：`● 正在听 0:03` + 4 格电平条（`level` RMS）+「取消」文字按钮；`aria-live="polite"` 只播报开始/结束/错误 |
| `finalizing` | 禁用态，title「正在生成文字…」 | `readOnly` | 发送/附件禁用 |
| `error` | 恢复可点 | 恢复正常 | 输入卡上方一行 `role="status"` 错误文案（可带「去设置/打开系统设置」按钮）；3–5s 可关或下次操作清除，但权限/模型缺失类错误保持到用户处理 |
| 空结果 | 恢复可点 | 恢复原文 | 一行 transient 提示「没有识别到语音，请再说一次」 |

- 成功插入后聚焦 textarea，光标落在插入文本末尾（若 `tail` 非空则仍在临时区与 `tail` 之间）。
- `controlsDisabled = viewedBusy || botDisabled` 时按钮禁用；`viewedBusy`/`botDisabled`/`sessionId` 变化或组件卸载时自动 `voice_cancel` 并恢复原文（不在后台继续录）。
- 斜杠命令 picker：录制中强制不显示（`!voiceActive && ...` 条件）；取消后按恢复的 input 重新判定。

### 6.3 插入算法（不覆盖已有文本）

在开始听写时记录锚点（`taRef.current.selectionStart`，无焦点/无选区取 `input.length`；若有选区，插在选区起点并在定稿后保留 suffix；**不删除选中文本**，避免误删）：

```text
before  = input.slice(0, anchor)      // 固定，整个听写期间不变
tail    = input.slice(anchor)         // 固定
display = before + spacing(before, partial) + partial + spacingRight(partial, tail) + tail
```

- `spacing(left, right)`：仅当 `left` 末字符是 ASCII 字母/数字且 `right` 首字符是 ASCII 字母/数字时补一个空格；中文/标点/换行两侧不自动加空格。`trimResult(text)` 去掉首尾空白（内部换行/标点保留）。
- 临时区（`partial`）由 `voice-partial` 整体替换；`voice-final` 用最终 `trimResult(text)` 替换临时区并结束录制状态；`cancelled`/`error` 直接恢复 `before + tail`（即原 `input`），**零残留**。
- **外部改写输入守卫**：hook 用 `lastWrittenRef` 记住自己上一次写入 `input` 的值（开始时为 `null`，表示尚未写入临时文本）。每次 `voice-partial`/`voice-final` 写回前检查当前 `input`：若它既不是 `lastWrittenRef.current`（外部改过）也不是 `before + tail`（尚未写入或已还原），说明录制期间有别的路径改了输入——典型触发是点 `ChatPanel.tsx:962 onPickStarter={setInput}` 的 starter、`useChatSend.ts` 的发送清空、会话切换/重置、外部回填——此时**立即 `voice_cancel` 并保留当前外部值**，丢弃本次及后续迟到的 `partial`/`final`，**不恢复 `before + tail`**。`cancelled` 回调同样先比对，只在 `input === lastWrittenRef.current`（或尚未写过临时文本且 `input === before + tail`）时恢复原文，否则不动。`input` 变化的 `useEffect` 里也做同样判定，使外部改写后、下一事件到来前界面不会残留临时文本。
- 空结果（`final.text.trim()==""`）不修改 `input`，仅提示。
- 单次听写文本上限 10,000 字符（超出后截断并提示，同时后端会话按 60s 硬停）；插入后若 `input` 超过 100k 字符拒绝并提示（沿用现有输入量的隐性边界，测试用）。
- 定稿后把 `taRef.current.setSelectionRange(newCaret, newCaret)` 放到 `useLayoutEffect`（避免 React 重渲染把选区弹到末尾）；`useAutoGrow` 继续随 `input` 更新高度。
- 不自动发送、不自动回车、不触发斜杠命令自动补全。

### 6.4 键盘与焦点

- 麦克风按钮 `onMouseDown={e => e.preventDefault()}`（保持 textarea 焦点；若当前处于 IME 组合态则不阻止，让点击先提交组合再在 `onClick` 里启动，hook 里用 `composingRef` 守卫）。
- 录制中（`starting/listening/finalizing`）：
  - 在 `window` 上监听 `keydown`（capture）：`Escape` → 取消；`Enter`（无 Shift 且非 composing）→ `e.preventDefault(); voiceStop()`，**不触发发送**；`Shift+Enter` 照常被 readOnly 忽略。
  - textarea 的 `onKeyDown` 发送分支前置 `if (voiceActive) return;` 双保险。
  - 发送按钮 `disabled={controlsDisabled || voiceActive}`；附件按钮同样禁用（避免录制中改附件/选文件把焦点带走）。
  - 下拉（授权/模型/推理强度）仍可点（本地 UI）；点击它们会把焦点移出 textarea，但不终止录制，定稿插入仍按快照 `before/tail` 写回。
- 光标/选区在 `readOnly` textarea 中仍可选中复制，但不可修改；防止用户在临时文字上打字造成锚点错位。

### 6.5 设置页「语音输入」分区（`VoiceSection.tsx`）

左侧导航新增「语音输入」分区（位于「基础设置」后；`SectionKey` 增 `"voice"`；惰性挂载同现有分区）。面板内容：

1. **总开关**：启用语音输入（写 `voice_config_set`）；说明「默认本机识别，音频不出设备」。
2. **识别引擎**：单选 本地（推荐·离线）/ 云端（上传音频·按量计费）。切到云端弹确认框（必须列出：上传音频范围、服务商、可能费用、隐私政策链接链接到厂商页/本地方案文档），确认后才把 `acknowledged_upload=true` 保存；切回本地不删 key。
3. **本地模型**：状态（就绪/缺失文件/校验失败/下载进度）；按钮「下载模型（约 230MB）」或「重新校验」；失败显示原因与手动放置路径（`WMESSAGE_ASR_MODEL_DIR`）；附模型名与许可署名（Alibaba Group / FunAudioLLM，FunASR Model License v1.1，Silero VAD MIT）。
4. **语言**：自动（中英混合）/ 普通话 / 英语 / 粤语 / 日语 / 韩语；下方小字「四川话等更多方言请切云端引擎」。
5. **麦克风**：设备下拉（系统默认 + cpal 枚举），刷新按钮；权限状态与系统设置入口（首次开始后由错误回填）；Phase 3 增加输入电平测试（复用 `level` 事件做 3 秒预览）。
6. **中文增强**：替换词典表格（from/to 两列、增删行、最多 200 条、保存）；自动整理下拉：关 / 规则整理 / 用当前模型整理（仅发送文本，说明会发给当前模型厂商；选择时提示）。
7. **云端**（仅引擎=云端时显示）：服务商选择（火山引擎/阿里百炼/OpenAI 兼容）；API Key 密码框 + 保存/清除（显示「已保存」，永不回显）；仅 OpenAI 兼容显示 endpoint/model（校验 https）；发热词开关；费用与隐私提示；可选「测试连接」。
8. **全局快捷键**（Phase 3）：快捷键输入框/录制按钮，清空按钮；模式说明「按住说话」；冲突提示。

---

## 7. 中文专项设计

### 7.1 语种与中英混说

- 配置 `language`: `auto`（默认）/ `zh` / `en` / `yue` / `ja` / `ko`。映射到 SenseVoice ONNX `language` 输入：内部常量表（zh=3, en=4, yue=7, ja=11, ko=12 已由模型卡给出；auto 的取值在 Phase 0 读模型卡/实测确认，若模型不支持 true auto，则 `auto` 策略映射为 `zh` —— 中文语境下中英混说以 zh 为主，并在 spike 对比 auto/zh 的混说 CER 后定稿）。
- Phase 0 评测必须包含中英混说样句（例如「把 wmessage 的 PR review 一下」「打开 Tauri 的 dev server」），不能只测纯中文。
- 输出不做中英之间硬加空格（模型自带空格/标点则保留）；插入边界仅在 ASCII 字母数字相接时补一个空格。

### 7.2 标点与 ITN

- SenseVoice 输入 `text_norm`：默认 `with_itn`（开启数字、日期、百分比、单位规整与标点）；设置项不暴露内部枚举，只在 spike 后决定默认值；若 T3 证明 `with_itn` 不产出标点或质量不可用：
  - 方案 A（优先）：接受「标点弱」作为默认原文，配合可选「规则整理/LLM 整理」补标点分段，说明可见；
  - 方案 B：引入轻量标点 ONNX 模型（数十 MB 级，另选型另 pin，不引 290M 的 `ct-punc`）；不把它塞进 Phase 1。
- 不在本模块自写正则去「纠正」数字（容易把年份、型号、英文缩写改坏）；ITN 交给模型，再加用户替换词典。

### 7.3 热词与替换词典（本地）

- `replacements: [{from, to}]`，确定性字面替换（非正则）：按 `from` 长度降序依次替换；`from`/`to` trim；同一位置不重复替换（一次扫描，不回环）；对 `partial` 与 `final` 同样应用（显示一致）。
- 测试用例：`wmessage→WMessage`、`飞书→飞书`（无操作）、空 `to`（删除口头禅用语）、最长优先（`A→X` 与 `AB→Y` 输入 `AB` 得 `Y`）、不产生无限循环、超长/超量拒绝。
- 云端版本由厂商原生热词承担：配置 `send_hotwords=true` 时把词典 `to` 值作为请求级 `keywords`（火山）发送；默认 false，不自动上传词典。

### 7.4 口语冗余与自动整理

- 默认 `auto_clean = "off"`：只输出模型原文（经 ITN/标点）+ 替换词典。保证「我口述什么就是什么」，用户可编辑。
- `"rules"`：保守纯函数规则（可单测）：只处理句首/独立语气词（嗯、呃、额、唔、哎、emmm 等固定列表）、紧邻重复词/短语合并（「这个这个」→「这个」）、去掉多余连续空白；**不删「那个」「就是」等可能是实词的词**，不改数字、不删英文词。
- `"llm"`：在规则结果基础上调用**当前对话模型配置**（复用现有 LLM 客户端与模型库，不走工具调用、不带聊天历史），system prompt 约束：只做去口头禅/相邻重复、补标点与合理分段、不增删事实、不翻译、不解释、只输出整理后的文本；输入仅转写文本；超时 8s、失败或空输出回落规则结果并在 UI 提示；状态条/设置页明示「仅发送文本，不发送音频；会发送给当前模型厂商」。发送消息期间不自动整理（避免与主对话模型并发抢额度），或由用户点使用。

### 7.5 方言

- 本地 SenseVoice：普通话、粤语、英语、日语、韩语；其他方言（四川/闽南/上海/客家等）不在本地引擎能力内，UI 必须直说并指向云端引擎（上传音频），不虚假宣传「支持所有方言」。
- 未来评估 Qwen3-ASR（22 方言、Apache-2.0）在 Apple Silicon MLX/GGUF 上的桌面可行性（放 Phase 3 观察项，不进本期承诺）。

---

## 8. 模型、运行时与资源

### 8.1 模型文件与目录解析

模型目录 `sensevoice/`，必需文件：

| 文件 | 大小（候选） | 指纹（候选，Phase 0 对照上游 release 复核后写死） | 许可 |
|---|---|---|---|
| `model.int8.onnx` | 239,233,841 B | `c71f0ce00bec95b07744e116345e33d8cbbe08cef896382cf907bf4b51a2cd51` | 权重：FunASR Model License v1.1（© Alibaba Group；需保留 LICENSE 与署名） |
| `tokens.txt` | 315,894 B | `f449eb28dc567533d7fa59be34e2abca8784f771850c78a47fb731a31429a1dc` | 随模型 |
| `silero_vad_16k.onnx` | 1,250,207 B | `165af836d0a0442bfe5d5d91c3e715a995d55ac21ecc1179a96301fe140e7e2c` | MIT（Silero Team） |

> 指纹来自第三方镜像/模型卡的公开清单（见调研 [30][31]），**不是**本项目从上游直接下载后的实测值；Phase 0 必须从上游/固定镜像重新下载校验并在 `fetch_asr_models.sh`、`models.rs` 双处写死。

解析顺序（返回第一个「三件齐全且通过校验」的目录）：
1. `WMESSAGE_ASR_MODEL_DIR` 环境变量（显式指定失败不回退，与 `embed.rs`/`ocr.rs` 语义一致）；
2. exe 同目录 `sensevoice/`；
3. macOS bundle `Contents/Resources/sensevoice/`；
4. 应用数据目录 `models/sensevoice/`（应用内下载落点，可写）；
5. 开发仓库根 `sensevoice/`（`CARGO_MANIFEST_DIR/..`）。

校验：下载完成后校验长度 + SHA-256，通过后写 `sensevoice/.verified`（内容为三文件 sha 列表）；运行期启动/开始前只比较大小与 `.verified` 记录（避免每次加载都哈希 239MB）；校验不符 → `model_invalid` + 文案说明。`scripts/fetch_asr_models.sh` 沿用 `fetch_ocr_models.sh` 的 `.partial`、体积下限、HTML 首字节检测、SHA fail-closed，主源 ModelScope / 备源 HuggingFace（Phase 0 实测可达 URL 后固定）。

### 8.2 本地推理（SenseVoice ONNX + ort）

- 加载：`ort_env::preflight()` → `catch_unwind` 包裹加载；`Session::builder().with_intra_threads(2)`（与 `embed.rs`/`ocr.rs` 一致；Phase 0 可调 2/4 实测）；模型元数据读取 `neg_mean`/`inv_stddev`（560 floats each）与输入名（不硬编码名字时按 positional inputs 绑定）。
- 特征：**纯 Rust** 实现 Kaldi 兼容 Fbank：16k、25ms 窗（400 点）、10ms 移（160 点）、Hamming 窗、0.97 预加重、80 mel bins、去直流；LFR（window 7, stride 6）→ `[T,560]`；`(x + neg_mean) * inv_stddev`（公式方向需以 sherpa-onnx 参考实现/黄金向量对拍确认）。**Phase 0 必须用参考实现生成 10 条黄金 fbank 向量做单测**，不能凭文档猜参数。
- 解码：`logits [1,T,25055]` 取 argmax → 去连续重复 → 去 blank（0）→ 查 `tokens.txt` → 过滤语言/情感/事件/ITN 控制 token（如 `<|zh|>`、`<|NEUTRAL|>`、`<|Speech|>`、`<|withitn|>` 等，具体清单从 tokens 实测整理）→ 拼接文本。
- 输入参数：`language` 按配置映射；`text_norm` 默认 `14`（with_itn），Phase 0 对比 14/15 输出定默认；输入长度上限 20s/段（`x_length` 截断，见 §8.4）。
- 推理串行：引擎内部 `Mutex<Session>` + 一个专用推理调度（同一时刻最多一个模型调用；partial 推理在飞时跳过一次节拍，final 优先等待/取代 partial）。所有调用在 `spawn_blocking` 或专用线程，绝不占 async worker。
- 预热：首次加载后可跑 0.5s 静音 dummy 推理预热（可在配置加载时做一次，不阻塞 UI），减少第一次真实 partial 的抖动（Phase 0 测是否有必要）。

### 8.3 音频采集与 VAD

- `cpal`：`host.default_input_device()` 或配置 `input_device`（按名称匹配，找不到回退默认并提示）；配置首选输入格式（优先 F32，16k–48k，单声道/多声道），回调里取声道平均成 mono；按输入采样率重采样到 16k。48k→16k 用 3 点平均抽抽（低通效果足够）；44.1k→16k 用线性/窗化 sinc（先做纯函数实现并测试频响/长度；若 CER 受影响的证据出现再引 `rubato`）。
- 采集启动失败分类：无设备、设备忙、权限拒绝（macOS CoreAudio/CoreAudio 错误码与 Windows 错误映射到 §5.3 错误码；Phase 0 在两平台实测错误码，不靠猜）。
- 缓冲：`Vec<f32>` 上限 60s（3.84MB）；实际用于识别的有效语音段再按 20s 切段；取消/结束时 `fill(0.0)` 清零后释放；不写任何临时音频文件。
- VAD（Silero ONNX）：每 512 样本（32ms@16k）推理得到 `prob` 与新的 `state`；语音开始：`prob ≥ 0.5` 连续 3 帧；结束：`prob < 0.35` 连续 15 帧（约 480ms）且有 200ms 尾音保底；语音前静音不进入缓冲；全程无语音则 final 为空。VAD 模型加载失败时降级为能量阈值 VAD（RMS + 自适应噪声底），并在审计记 `voice.vad_degraded`，不阻断功能。
- 电平：每 100ms 计算有效语音 RMS 归一成 0..1 发 `level`（前端 4 格条）。

### 8.4 分段、模拟流式与上限

- `MAX_SESSION_SECS = 60`（到点自动转 `finalizing`）；`MAX_SEGMENT_SECS = 20`；`PARTIAL_INTERVAL_MS = 450`；`PARTIAL_MIN_AUDIO_MS = 300`（首字至少积累 300ms 再辨认，避免空/噪声抖动）。
- 正常 20s 以内：一个 segment；每次 partial 对整个有效语音（≤20s）重识别，因此 `partial.text` 就是最终候选；停时再跑一次 final（尾部静音已裁）。
- 连续说话超过 20s：在 20s 处切段并对下一段保留 0.4s 重叠（避免切掉字）；当前段在说话过程中转为「已提交段」——用 final 推理定稿一次并进入 `committed_text`；之后 `partial.text = committed_text + 新段临时文本`；段间拼接在 `text.rs`：若前段末尾已是标点（`。！？!?，,；;`）直接拼；否则中英混合边界按语言决定补 `，` 或空格；重叠部分按最长后缀/前缀去重（≥2 字命中才删，否则不删防误伤）。切段规则与拼接均有纯函数单测。
- 尾静音/空语音：VAD 判定无有效语音时不做推理直接 `final{text:""}`；有语音但模型输出为空 → 同样提示「没有识别到语音」。
- 模型输入安全：`x` 形状上限按 20s 截断；`x_length` 与张量长度一致（越界直接 Err，不 panic）；输出长度取 `shape[1]` 与 logits 长度共同钳制。

### 8.5 内存、CPU 与降级

- 目标（Phase 0 实测后写死验收值）：模型常驻增量 ≤1.0GB（第三方实测 720–990MB）；单次 10s 语音 partial 推理 P95 ≤400ms（M 系/近五年 Windows x64）；`intra_threads=2`，不抢占聊天 SSE/主线程。
- 若常驻 >1.2GB：增加空闲 180s 释放 `Session`（下次重新加载约 0.5–1s，UI `starting` 展示），或评估更小量化（仅调查，不在 Phase 1 承诺）。
- 模型缺失/加载失败不影响聊天、不阻塞启动：不做启动期模型加载与启动告警（与记忆/OCR 的「启用才依赖」区分；首次点麦克风时在输入框报错并可跳设置）。
- `ort_env::preflight` 失败（Windows 缺 VC++ 运行库等）→ `ort_unavailable`，文案引导修复；不重复尝试。

---

## 9. 隐私、安全与合规

1. **默认本地**：`engine` 默认 `"local"`；本地档的 `voice/` 模块（除云端子模块）不调用 `reqwest`/网络 API，不做 DNS；验收含「本地录制全程无出站连接」（`lsof`/代理日志/静态审计三选二）。
2. **不落盘**：音频仅存在于进程内存（`Vec<f32>`/重采样缓冲），取消/结束清零；不写临时 WAV，不写日志；测试与审计检查 `voice/` 无音频文件写入调用。
3. **审计只记元数据**：`voice.start`（engine、language）、`voice.done`（engine、duration_bucket、chars、partial_count、via=final/cancel/error）、`voice.config_set`（枚举值/数量）；**不记识别文本、不记音频、不记词典内容、不记 key**。错误审计只记错误码与内部原因（脱敏）。
4. **云端显式开启**：
   - `engine="cloud"` 必须 `acknowledged_upload=true`（设置页确认弹窗写入）；`voice_start` 再校验一次（防手改配置文件绕过？配置本身就是用户手改，校验是防止误用；不能防用户主动改）。
   - 首页/设置明确标出「云端」；录制中状态条带「☁ 云端」标识。
   - 不自动回退：本地失败不传云，云失败不换厂商、不自动传本地；用户可手动重试或切回本地。
   - 端点限制：内置厂商用固定官方域名；OpenAI 兼容自定义 endpoint 必须 `https://`（`localhost`/`127.0.0.1` 允许 http），解析后拒绝把 `X-Api-Key`/`Authorization` 发往非配置主机（重定向也要校验/禁用跟随）；不复用任意用户 URL 作为音频上传目的地（避免 SSRF/密钥外泄）。
   - 云请求不带聊天历史、不带屏幕、不默认带输入框现有文本；仅音频 + 必要参数（+ 用户 opener 的 `send_hotwords` 词典）。
5. **密钥**：只进 keyring（沿用 `KeySlot` + off-main 异步写 + Linux 明文降级 0600 既有机制）；`BotConfig`/`BotConfigView`/日志/审计/错误串均不含 key；`voice_set_cloud_key` 失败不留半截状态（先写 keyring 再更新 verified 标志）。
6. **macOS 权限与打包**：
   - `src-tauri/Info.plist`：
     ```xml
     <key>NSMicrophoneUsageDescription</key>
     <string>wmessage 需要使用麦克风将您的语音转换为输入框文字。默认在本地识别，音频不会上传；仅当您在设置中主动启用云端语音识别时，音频才会发送到所选服务商。</string>
     ```
     `tauri.conf.json` → `"bundle": { "macOS": { "infoPlist": "Info.plist", ... } }`。
   - 当前 `hardenedRuntime:false`、`signingIdentity:"-"`：只需 TCC + 文案；若未来打开 hardened runtime，补 `src-tauri/entitlements.plist`（`com.apple.security.device.audio-input`）并加 `bundle.macOS.entitlements`。
   - 被拒绝后提供「打开系统设置」：`open`（opener 插件或 `std::process::Command("open", ["x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone"])`）；仅在用户点击时执行。
   - Windows：错误文案引导「设置 → 隐私和安全性 → 麦克风 → 允许桌面应用访问麦克风」并可打开 `ms-settings:privacy-microphone`（用户点击时）。
7. **WebView 面不变**：不调用 `getUserMedia`，不改 CSP、不加 media 权限；音频数据只在 Rust↔前端之间传输文本事件（不传原始 PCM），前端拿不到音频缓冲。
8. **许可与署名**：随模型分发/下载页展示 SenseVoiceSmall（Alibaba Group / FunAudioLLM，FunASR Model License v1.1）与 Silero VAD（MIT）署名及 LICENSE 文本；云档在确认弹窗展示服务商名称与隐私政策链接。上线前由人读一遍 FunASR Model License v1.1 原文确认商用署名要求（第三方解读允许商用但必须署名，不能只信解读）。
9. **威胁清单**：恶意/错误模型文件（SHA-256 fail-closed）、下载劫持（HTTPS + 固定源 + pin）、部分写入（`.partial` + 原子 rename）、取消后残留音频（清零 + 缓冲 drop）、迟到事件覆盖新输入（dictationId + seq + 前端只认当前）、会话切换串写（开始快照 + 切换即取消）、超长输入/内存膨胀（60s/20s/10k 字上限 + 3.84MB 缓冲上限）、日志注入（错误文案不拼接未净化服务端返回）。

---

## 10. 分发与打包

- **模型分发（D-2 待拍板，推荐按需下载）**：
  - 开发/CI：`scripts/fetch_asr_models.sh` 拉到仓库根 `sensevoice/`（与 `pp-ocr-v6/` 同模式；**不把 230MB 提交进 git**）。
  - 正式版：首次点麦克风或设置页点「下载模型」→ 应用内下载（ModelScope 主源、HF 备源）到 `<data_dir>/models/sensevoice/`，进度事件 `voice-model-progress`（Phase 1 可实现为同步命令+前端轮询状态，或独立事件通道，接口在实施时定），校验通过后写 `.verified`；手动放置 `WMESSAGE_ASR_MODEL_DIR` 永远可用。
  - 备选：随安装包分发（macOS `bundle.resources` + Windows `tauri.windows.conf.json.resources` 加 `sensevoice` 目录；`stage-windows-bundle.sh` 校验文件齐全）。代价：安装包/更新包 +230MB；更新 `latest.json` 与用户下载体验变差。默认不选。
- **macOS**：`Info.plist` 合并；`minimumSystemVersion` 维持 10.15；ad-hoc 签名不变；`npm run tauri build` 后 `plutil -p .../Contents/Info.plist | grep Microphone` 验收。
- **Windows**：不新增 DLL（`onnxruntime.dll` 既有；cpal 走系统 API）；`scripts/stage-windows-bundle.sh` 的 `cargo check --target x86_64-pc-windows-gnu` 必须过（若 cpal 在该目标编译失败，触发风险 R-2 的备选实现，不绕过门禁）；NSIS 安装包体积基本不变（按需下载模型时）。
- **更新**：本地引擎/模型不自动热更；模型升级走新的固定 SHA 清单与脚本，由版本发布带入。
- **配置迁移**：`BotConfig.voice: Option<VoiceConfig>` + `#[serde(default)]`，老 `bot-config.json` 无字段即默认（local/enabled/off）；`BotConfigView.voice` 恒有值；`preserve_non_ui_fields` 保证整份保存不丢。
- **文档同步（落地时）**：`SPEC.md` 功能规格新增一条；`docs/acceptance/matrix.csv` + 对应卡片（含 Windows 专章）同步并通过 `audit_doc_claims.py` / `audit_acceptance_matrix.py` 门禁；`AGENTS.md` 地图如新增长期文档再补一行。

---

## 11. 测试与验收

### 11.1 Rust 单测/集成（默认不带模型可跑）

- `fbank`/`lfr`/`cmvn`：黄金向量对拍（Phase 0 生成小型 fixture：10 条 16k 单声道合成音频 + 参考特征；仅存特征/期望，不在仓库存放大音频）；空输入、不足一帧、时域长度与 `[T,560]` 对齐、CMVN 方向。
- `CTC 解码`：mock logits 测 blank 折叠、连续重复合并、特殊 token 过滤、全 blank 输出空串、长度截断。
- `vad`：概率序列状态机（起止门限、hangover、最短语音、无语音、纯噪声）；Silero 模型跑通可用 `#[ignore]`/环境变量门控（模型不在默认 CI）。
- `audio` 纯函数：多声道混单、48k/44.1k→16k 长度与 1kHz 正弦幅度误差、缓冲上限、RMS。
- `text`：替换词典（最长优先、边界、数量/长度清洗、空 to）、规则整理、分段拼接/重叠去重、`trimResult`。
- `models`：目录优先级（env→exe→Resources→data→repo）、缺件/大小不符/哈希不符、`.verified` 失效。
- 状态机：mock `AsrEngine`/采集源，异步单测覆盖 starting→listening→partial→final；cancel 不发 final；stop 前已 cancel；并发 start 拒；未知 id 幂等；终态 CAS 互斥；60s 自动停；20s 切段；空语音 final 空串；错误清理会话。
- 安全/隐私：本地路径静态断言或依赖隔离（`voice` 本地子模块不引用 HTTP 客户端）；`voice.done` 审计不含文本（日志截图断言）；`voice_config_set` 不碰其它配置字段（对照 CRUD 往返）。
- 云（Phase 2）：mock WebSocket/HTTP 服务（`tokio-tungstenite` accept / `tiny_http` 已有）测请求头/JSON、partial→final 映射、取消关闭连接、401/429/超时映射、key 不出现在错误/日志；无 key 不发起连接。
- `cargo clippy` 0 warning 目标与既有门禁保持；`bash scripts/test-fast.sh`、`bash scripts/test-all.sh` 全绿。

### 11.2 前端单测（vitest + Testing Library）

- `chatLayout.test.ts`：快照 232/254/982 + `minWidth` 对拍。
- `InputArea.test.tsx`：
  - idle 点击麦克风 → `invoke("voice_start", { dictationId, sessionId })`；返回/事件 `starting/listening` 显示录音态；再次点击或 Enter → `voice_stop` 而非 `send`；Esc → `voice_cancel`；取消后 input 完全恢复。
  - 事件流：`partial` 整体替换临时区；`partial` 的 `dictationId` 不匹配被忽略；`final` 在光标中间插入并保留前后缀（含 ASCII 边界补空格用例）；空 `final` 不改输入并显示提示。
  - 禁用：`viewedBusy`/`botDisabled` 下按钮禁用、`controlsDisabled` 时不发 `voice_start`；录制中发送按钮禁用、`textarea.readOnly`。
  - 外部改写守卫：已写入 partial 后，外部把 `input` 改成其它值（模拟点 starter 或发送清空）→ 调用 `voice_cancel`、随后迟到的 `partial`/`final` 不再覆盖外部值、`cancelled` 回调也不恢复 `before + tail`；外部把 `input` 直接改回原值（`before + tail`）时按正常取消恢复。
  - 切换 `sessionId` 或卸载 → 调用 `voice_cancel`。
  - 斜杠 picker 在录音中不出现；录制结束恢复原 input 后 picker 按原逻辑恢复（若原 input 以 `/` 开头）。
  - 错误事件：错误文案显示；`model_missing` 带设置入口；`mic_permission_denied` 带系统设置按钮。
  - IME：`onCompositionStart` 期间开始点击走「先提交组合再启动」分支（mock 校验）；录制中 `onKeyDown` 不触发发送。
- `useVoiceInput.test.ts`：事件监听注册/卸载；`seq` 乱序不倒退；终态后晚到 `partial` 被忽略；选择锚点在开始时固定；`before/tail` 计算纯函数表驱动；`lastWritten` 判定表驱动（未写入 / 等于 lastWritten / 等于 before+tail / 两者都不等即外部改写 → 取消且不回写）。
- `VoiceSection.test.tsx`：加载 `voice_status`；切换云引擎弹确认、确认参数 `acknowledgedUpload: true`；保存调用 `voice_config_set` 且不携带 key；key 显示「已保存」不回显；清除 key 调 `voice_clear_cloud_key`；模型缺失显示下载/手动指引；替换词典上限校验。

### 11.3 实机验收卡（方案；落地后写入 `docs/acceptance/` 与实机冒烟文档）

| 编号 | 场景 | 判据 |
|---|---|---|
| V-1 | 首次使用本地语音（macOS 全新数据目录） | 点麦克风弹系统权限（含文案）；允许后开始听；模型未就绪时引导下载/校验；下载后校验通过即可用；拒绝权限显示错误+系统设置入口，授权后重试可用 |
| V-2 | 基础中文听写 | 输入框为空，点麦克风说一句中文带数字（如「明天下午三点开评审会，记得带 2 份文档」），≤2.5s 出临时文字，结束 ≤1s 定稿进输入框；不自动发送；可继续编辑/发送；标点/数字见 Phase 0 结论 |
| V-3 | 光标插入与不覆盖 | 输入 `前缀前缀【光标】后缀后缀`，在光标处语音输入；定稿插在两段之间，前后缀不变；中英边界空格正确；撤销/手动删除正常 |
| V-4 | 取消与空结果 | 录制中按 Esc/取消：input 字节级恢复原样；静音 5s 结束：不改输入并提示「没有识别到语音」；二次开始不残留上次文本 |
| V-5 | 输入法安全 | 中文输入法组合态点麦克风不丢候选/不串字；结束后可正常用输入法打字；Enter 在录制中只结束不发送，Shift+Enter 不换行；斜杠 picker 不在录制中弹出 |
| V-6 | 状态交互 | 回复中（busy）/机器人关闭：麦克风禁用；录制中切会话/切页面/窗口隐藏/退出：麦克风指示消失、无残留 final、无后台采集；录制中收到回复变 busy 同样取消 |
| V-7 | 布局 | 窗口拉到 `minWidth=982`：底栏全图标一行不换行不重叠；逐档图标化（推理强度→授权→模型）正常；mac 与 Windows 截图各一张 |
| V-8 | 中英混说/语种 | 「帮我 review 下 wmessage 的代码」可识别中英；切换 English/粤语（有基础）按预期输出；替换词典 `wmessage→WMessage` 生效 |
| V-9 | 长语音/连续说话 | 连续说 25–40s：期间持续出字不卡死，超 20s 切段后文本连贯、无重复字；60s 自动停止并定稿；内存峰值记录（活动监视器/任务管理器） |
| V-10 | 隐私与零外联（本地档） | 本地录制全程无出站连接（`lsof -i` / 资源监视器）；不产生临时音频文件；审计日志只有 `voice.start`/`voice.done` 元数据，无识别文本/音频 |
| V-11 | Windows 专章 | `x86_64-pc-windows-gnu` 编译通过、NSIS 安装版启动可用；关闭系统麦克风隐私开关时给出可读错误与设置指引；Windows 11 实机完成 V-1/V-2/V-3/V-4/V-6 |
| V-12 | macOS 权限持久化 | 退出重开不重复弹权限；系统设置撤销权限后再次点麦克风报权限错误；重签/更新后按 TCC 行为提示（必要时引导重新授权）；Info.plist 文案正确 |
| V-13 | 云档（Phase 2） | 默认关闭；开启弹确认（含服务商/费用/上传范围）；仅确认后录音才发网络；取消立即断连；Key 错误/429/断网文案正确；不回退本地上传；日志/审计无 key/文本 |
| V-14 | 全局热键（Phase 3） | 配置组合键后任意窗口按下开始、松开结束；主窗口被唤起并聚焦输入框；与 W/N/T 快捷键、系统快捷键不冲突；被占用时注册失败可读提示且不崩溃 |

### 11.4 变异注入锚点（后续实机方案使用，至少必杀）

- M-1：取消不恢复输入 / 仍写入 final（把 cancel 分支改成发 final）→ V-4/单测必杀。
- M-2：事件过滤去掉 `dictationId` 校验 → 迟到 partial 串入新输入 → 单测必杀。
- M-3：录制中发送键不禁用 / Enter 仍走 send → V-5 必杀。
- M-4：本地档偷偷调用云端（或模型缺失时静默上传）→ V-10/V-13 必杀。
- M-5：审计记录识别文本或 key → 单测/日志审计闸必杀。
- M-6：布局快照不同步（改 `COMPOSER_ICON_ROW_W` 不改 `minWidth`）→ `chatLayout.test.ts` 必杀。
- M-7：模型 SHA 校验去掉（损坏/替换模型仍加载）→ `models` 单测必杀。
- M-8：`preserve_non_ui_fields` 漏掉 voice → 保存设置抹掉语音配置 → 单测必杀。
- M-9：去掉外部改写输入守卫（不比对 `lastWritten`，录到一半的 partial 覆盖外部清空/starter 写入）→ 前端单测必杀。

### 11.5 中文评测脚本（Phase 0 建立，Phase 1 进仓）

- `scripts/voice-eval.sh`（或 Rust example）：读 `sensevoice/` 模型 + `tests/voice-fixtures/` 清单（wav + 参考文本 + 分类标签；合成音频用系统 TTS 生成并随仓提交或在脚本内生成，**不含真人隐私录音**），输出 CER/ITN/混说/延迟 P50/P95/峰值内存表；Phase 0 先用 30–50 条快速集，上线前扩到 200–300 条。对拍参考：同夹具喂 sherpa-onnx（Python venv，仅开发机验证用，不进产品）输出用于校验自研前后处理一致性。

---

## 12. 分期计划（建议提交切分）

| 阶段 | 范围 | 交付物 | 出口判据 | 粗估 |
|---|---|---|---|---|
| **Phase 0 技术验证（spike）** | T1 ort 加载 SenseVoice + 前后处理/解码对拍；T2 cpal 采集 + 权限 + Silero VAD；T3 中文质量/标点/ITN/混说；T4 延迟/内存/CPU；T5 Windows 交叉编译 + Info.plist 最小验证 | spike 代码（可 `#[ignore]`/分支丢弃）+ `plans/voice-spike.md` 数据报告 + 固定后的指纹/URL | 与参考实现 CER 差 ≤1 个百分点且输出一致（同一夹具）；macOS 采集/权限可用；Windows `cargo check --target x86_64-pc-windows-gnu` 过；首字 P50 ≤1.5s（本机）；明确 with_itn 是否可出标点/ITN | 1–2 天 |
| **Phase 1 本地默认可用（MVP）** | `voice/` 本地全链 + 配置/密钥命令 + `useVoiceInput` + InputArea/麦克风/状态 + 布局链更新 + 设置页语音分区（模型下载/校验，或按 D-2 随包）+ `Info.plist` + `fetch_asr_models.sh` + 单测/实机卡 | 合入主干的可用本地听写；`SPEC.md`/验收矩阵/卡同步 | §11.1/11.2 全绿；V-1~V-10、V-11、V-12 实机通过（macOS + Windows）；`test-fast`/`test-all` 绿 | 5–8 天 |
| **Phase 2 中文增强与云档** | 替换词典 UI/规则整理/可选 LLM 整理；火山 2.0 流式适配（首选）；阿里/OpenAI 兼容按需；云确认弹窗/费用与隐私披露/密钥；mock + 实机验收 | 云可选档上线；V-13 通过；审计/日志隐私用例 | 本地档仍零外联；云端取消/错误/鉴权/限流路径覆盖；无自动回退 | 4–6 天 |
| **Phase 3 体验与平台增强** | 全局按住说话热键（Pressed/Released、唤起主窗口聚焦输入框、冲突处理）；设置页麦克风电平测试；空闲释放/性能调优；macOS 26 SpeechAnalyzer 与 Qwen3-ASR 仅评估记录 | 热键 + 设置完善；性能数据；后续观察项 | V-14 通过；现有 W/N/T 快捷键回归通过；无新平台最低版本要求 | 2–3 天 |

> 工作量按单人熟悉本仓库的粗估；Phase 0 若 T1 不达标会改变 Phase 1 估算（见 §13 R-1）。每阶段结束同步更新本文「实施进度」或另起计划，不预写实现细节。

---

## 13. 风险与对策

| 编号 | 风险 | 影响 | 概率 | 对策 / 触发条件与退路 |
|---|---|---|---|---|
| R-1 | 自研 Fbank/LFR/CMVN/CTC 与参考实现不一致，CER 变差 | 本地档不可用 | 中 | Phase 0 先做黄金向量对拍（10 条）与 30–50 条 CER 对齐；不达标退路：(a) 换 Paraformer-zh-streaming ONNX（原生流式，同 `ort` 路线）；(b) 仅在跨编译验证通过时评估 `sherpa-onnx` 预编译库；(c) 暂用 macOS 26 SpeechAnalyzer + 云档，Windows 本地延后（不静默降级） |
| R-2 | `cpal` 在 `x86_64-pc-windows-gnu` 交叉编译或运行有问题 | Windows 无法出包/采集失败 | 低–中 | Phase 0 首要跑 `cargo check --target x86_64-pc-windows-gnu` 与 Windows 实机采集；退路：Windows 用现有 `windows` crate 的 WASAPI（CoreAudio 继续 cpal），把 `audio.rs` 封装在平台 trait 后 |
| R-3 | SenseVoice 不出标点 / ITN 不及预期 | 中文可读性差 | 中 | Phase 0 T3 定论；可接受则默认原文+可选整理；需补则 Phase 2 加轻量标点 ONNX（不引 290M ct-punc）或云档；不在文档里虚假承诺「自动标点」 |
| R-4 | 常驻内存 700–990MB 偏高 | 低配机卡顿/OOM | 中 | 懒加载 + `intra_threads=2` + 定时释放策略阈值（>1.2GB 时空闲释放）；Windows 上 `ort_env` 失败优雅降级；评测记录峰值 |
| R-5 | macOS 权限/签名/Info.plist 在 dev 与打包版行为不一致 | 用户点麦克风无反应/闪退 | 中 | Phase 0 同时验证 `tauri dev` 与 `.app` 打包版；Info.plist 文案与 `plutil` 检查进验收；拒绝路径提供系统设置入口；未来 hardened runtime 前补 entitlement |
| R-6 | 模型下载失败/被劫持/半截文件 | 功能不可用或加载坏模型 | 中 | HTTPS + ModelScope/HF 双源 + `.partial` + 尺寸/HTML 检查 + SHA-256 fail-closed + `.verified`；手动 env 目录兜底；错误给出重试/手动放置指引 |
| R-7 | 事件竞态/切会话/卸载导致串写或残留 | 覆盖用户输入 | 中 | `dictationId` + `seq` + 终态 CAS；开始快照 `before/tail`；切会话/卸载/busy 即 cancel；单测覆盖全部竞态（M-1/M-2） |
| R-8 | 云端隐私/密钥泄露或误上传 | 红线事故 | 低但严重 | 默认本地；上传确认 + UI 标识；云端点白名单/https 校验；key 仅 keyring、日志/错误脱敏；独立云端子模块便于审计；实机抓包验收 V-10/V-13 |
| R-9 | 许可合规（FunASR Model License v1.1 非 Apache/MIT） | 分发/商用风险 | 低–中 | 上线前读 LICENSE 原文；随模型/关于页附许可与署名；不把第三方「允许商用」解读当法律意见；保留 `MODEL_LICENSE` 文件 |
| R-10 | 云 ASR 官方价目/模型迭代（OpenAI 旧模型停用、火山资源包变动） | 实现过时/文案过期 | 中 | 云档默认只实现火山 + 通用 OpenAI 兼容；模型/端点/价格写成配置而非硬编码；文档注明检索日期；OpenAI 官方页复核后再启 OpenAI 兼容实现 |
| R-11 | 布局改动引起现有测试/最小窗口回归 | 门禁红/窄窗挤压 | 低 | 同步 `chatLayout.ts` / `chatLayout.test.ts` / `tauri.conf.json`；`InputArea.test.tsx` 补底栏宽度与图标化回归；实机 V-7 截图 |
| R-12 | 长语音/连续说话 partial 变慢或切段重复 | 体验差 | 中 | 20s 切段 + 0.4s 重叠 + 拼接去重纯函数测试；60s 硬停；`partial` 在飞时跳拍；Phase 0 实测 30–60s 场景 |
| R-13 | 模型加载/首次权限耗时让用户以为没反应 | 误以为坏了 | 中 | `starting` 状态 + 文案「正在准备…」（首次约 0.5–2s）；不在启动时预加载；按钮保持高亮反馈 |
| R-14 | 中文自动整理（LLM）改写原意/误发隐私 | 信任问题 | 低–中 | 默认关；只发文本；严格 prompt + 失败回落；无工具/无历史；设置页明示接收方；用户可完全不用 |

---

## 14. 待拍板（含推荐默认值）

| 编号 | 决策 | 选项 | 推荐 | 理由 |
|---|---|---|---|---|
| **D-1** | 隐私与引擎档位 | A 本地默认 + 云可选（显式开启）；B 仅本地永不上云；C 云默认 | **A** | 满足中文方言/热词增强需求，同时守住本地隐私基线；B 更省工作量但方言与热词上限低；C 违反 OCR 红线 |
| **D-2** | 本地模型分发 | A 首次按需下载（约 230MB，SHA 固定，ModelScope 主源）+ 手动目录兜底；B 随安装包/更新包（+230MB）；C 仅脚本手动（不进应用） | **A** | 不膨胀安装包与更新包；国内下载源更稳；应用内体验完整；C 对普通用户门槛过高 |
| **D-3** | 输入框入口与手势 | A 底栏麦克风按钮点击开始/停止（Esc 取消），Phase 3 加全局按住说话热键；B 按钮默认按住说话；C 仅全局热键不放入口 | **A** | 对齐主流；避免长按疲劳；热键需要全局监听/唤起窗口，放后续阶段不阻塞 MVP |
| **D-4** | 自动整理默认与实现 | A 默认关；可选「规则」与「用当前模型整理（仅文本）」；B 默认规则去口头禅；C 默认 LLM 整理 | **A** | 不擅自改写用户原话；隐私边界清晰；LLM 只作为显式增强 |
| **D-5** | 云档首个实现 | A 火山引擎 2.0 流式（方言+热词+上下文，¥0.8–1.0/h）；B 阿里 `fun-asr-realtime`；C OpenAI 兼容整段 | **A** | 中文能力最完整、资料最全；B 作为备选；C 价格/隐私/时延不占优且官方页待复核 |
| **D-6** | 最低 macOS 版本 | A 维持 10.15，走 `ort` 本地模型；B 抬到 26 用系统 SpeechAnalyzer | **A** | 不给用户强门槛，不引 Swift 工具链；系统引擎作为观察项记录 |

> 其余实现细节（重采样方式、题面 20s/60s 上限、`with_itn` 默认值、线程数）按 Phase 0 实测数据在实施时定，不回问；若实测偏离本文阈值，在实施提交/文档中登记偏离。

---

## 15. 不做清单

- 不做语音对话/语音回复/TTS；不做语音控制电脑（UI 自动化那一类）。
- 不做系统级输入法或往其它应用注入文字；全局热键只服务本应用输入框。
- 不做长会议转写、说话人分离、翻译、歌声识别、方言自动检测。
- 不默认上云、不静默上传、不做「本地失败自动切云端」、不把聊天上下文/屏幕/剪贴板送给 ASR。
- 不引入 Python sidecar、vLLM、PyTorch、`sherpa-onnx` 预编译链、macOS 26 SDK 依赖。
- 不把 230MB 模型提交进 git（若 D-2 改随包，走构建/发布脚本下载，不进源码树）。
- 不做模型自动热更新；不把 OpenAI 旧 `whisper-1`/`gpt-4o-*` 作为新实现的默认目标。
- 不做未经验证的「支持所有方言/准确率 xx%」宣传；以自有验收集数据为准。

---

## 16. 关联文档

- 调研与来源：[VOICE-INPUT-RESEARCH-2026-12-17.md](./VOICE-INPUT-RESEARCH-2026-12-17.md)
- 现有隐私基线：`src-tauri/src/ocr.rs` 模块头注释
- 现有本地模型/推理模式：`src-tauri/src/memory/embed.rs`、`src-tauri/src/ort_env.rs`
- 现有模型下载/pin 模式：`scripts/fetch_ocr_models.sh`
- 布局推导链：`src/components/ChatPanel/chatLayout.ts`、`chatLayout.test.ts`、`src-tauri/tauri.conf.json`
- 设置/配置/密钥模式：`src-tauri/src/bot/config/{types,commands,io,keyring}.rs`、`src/components/SettingsPage/SettingsPage.tsx`
- 全局快捷键：`src-tauri/src/lib.rs`（`hotkey_mods` 与 `tauri_plugin_global_shortcut` handler）
- 验收门禁：`docs/ACCEPTANCE-PLAN-2026-10-30.md`、`docs/acceptance/`、`tests-audit/audit_acceptance_matrix.py`
