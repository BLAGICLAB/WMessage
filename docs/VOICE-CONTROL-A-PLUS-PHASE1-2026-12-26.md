# 语音操控路线 A+ 第一阶段实施方案（2026-12-26）

> 状态：**执行中**（批 1~4 已实施，L1 通过；2026-12-26/27 L2 实机已运行：49 项 46 通过、P3-5 未通过 → 台账 VC-21，报告 `docs/realmachine-voice-2026-12-26.md`）。
>
> 已确认口径：
> - **路线 B 暂不做**：不接公司算力中心的 DeepSeek flash 1214，不做 B0 探针/B1/B2；后续触发条件仍是「实机证据表明截图/模型往返是主要体验瓶颈」。
> - **第一阶段包含批 4 的 D-9 鼠标抢占**。
> - 其余按本文件推荐值执行（免提热键语义、停止词、TTL、参数等见 §8）。
>
> 依据：`docs/VOICE-CONTROL-DESIGN-2026-12-23.md`（§4.1/§4.2/§4.9/§12/§13）、`docs/VOICE-CONTROL-DEVPLAN-2026-12-24.md`、`docs/VOICE-CONTROL-SCREENCAST-RESEARCH-2026-12-24.md`（S-1/S-2），以及 2026-12-26 工作区代码核对。

## 0. 新任务开工须知

1. 开工先 `git status --short`；若工作区有上一轮/并行任务的未提交修改与未跟踪文件，**不要回退/覆盖**，先确认要改的文件状态。
2. 先读 `AGENTS.md`、本文档、设计文档 §4.1/§4.2/§4.9/§12/§13 与 DEVPLAN；遵守 `AGENTS.md` 硬性禁令：注释不带工单号/日期/拍板字样、不留死代码、不吞错、不用 `unwrap()`/`expect()` 绕错、不用 `as any`、文件 ≤1500 行、密钥不进源码。
3. 按批 1 → 批 4 顺序推进；每批可独立交付并单独提交（一个逻辑变更一个 commit）。每批完成后跑门禁并同步文档/验收卡/矩阵/事件名/架构行数（§6.4）。
4. 不新增 Cargo/npm 依赖；若必须新增，先写明「stdlib / 现有依赖为何不行」的一行理由。
5. 本阶段不做路线 B；验收只基于现有模型链路。
6. 每批完成后回填本文件或 DEVPLAN 的批次进度；实机结果写 `docs/realmachine-voice-<日期>.md`，未覆盖项如实声明。

## 1. 现状基线（2026-12-26 工作区核对）

| 环节 | 现状（代码事实） | 第一阶段缺口 |
|---|---|---|
| 采集 | `src-tauri/src/voice/audio.rs:50 start_capture` 的 cpal 回调只把 512 样本（32ms）帧投 `mpsc`；`voice/mod.rs:546 release_sync` → `finalize_capture:576` 松手后才 `drain_frames` | 录音期间无实时 VAD；无法做起点预取、临时字、免提断句 |
| VAD | `voice/vad.rs:118 trim_silence` 仅松手后整段裁剪；`speech_probability` 为私有、逐块（512 样本）可算；模型 ~1.2MB，会话状态跨块保持 | 需要流式起止点状态机（预录、起点确认、静音断句） |
| 识别 | `voice/asr.rs:464 transcribe` SenseVoice-Small 整段非流式；全局 `ENGINE` 的 `Session` 在 `Mutex` 中，`transcribe` 用 `try_lock`，占用时报「上一次语音识别尚未完成」 | 分块临时字 + 终稿优先的串行 ASR 调度，不能因 partial 把终稿报错 |
| 回合链 | `voice/mod.rs` 识别后 `turn_tracker().track` → `vc-transcript-ready { turnId, text }` → 前端 `useVcVoiceSend.ts` inflight 检查 → `bot_chat(voiceTurnId)` → `ChatGuard::acquire`（并发返回 `busy`）→ `StopGuard::new` → 快车道 `try_voice_fast_path` → `vc/runner.rs:36 begin_vc_turn`（此时才 `context::assemble`） | 上下文装配在转录之后；打断时新旧轮需要串行，避免单槽 `TurnTracker` 被覆盖、`ChatGuard` 判 busy |
| `TurnTracker` | `voice/mod.rs` 单槽 `current: Option<TrackedTurn>`；`track` 直接覆盖；`end(turn_id)` 只清匹配的 current；`decide_press`：已绑定→`Stop`，未绑定且在 10s 内→`IgnorePendingTurn`，超时→`Record` | 打断必须保持单槽不变量：旧轮未清空前不能 `track` 新轮 |
| 停止/确认 | `bot_slash.rs:200 bot_stop_for_voice` → `bot_stop_impl` 置 `StopGuard` / 暂存 pending stop、移除本会话 pending confirms（等待方按拒绝收尾）；语音确认卡可在浮窗点击操作（`vc-confirm`），2026-12-26 起也可用整句语音说确认/取消应答（逐次批准、不写信任名单，不明确按拒绝） | 免提热键/按钮语义；开口打断；确认卡期间开口按拒绝、提问卡期间先语音作答（6-156）不明确才取消；语音确认逐次批准 |
| 上下文 | `vc/context.rs:75 assemble`：先读遮蔽名单（失败阻断）→ `list_windows` → focused 检查（自身/无前台跳过）→ 遮蔽名单命中报错 → `inspect_tree`（150 行/6000 字符）→ 窗口 PNG + `scale_png_within_budget`（最宽 1280、≤`VC_SHOT_MAX_BYTES`）；内存槽 `stage/take/discard_pending_shot` | 起点预取、消费前复核、TTL/换窗/取消丢弃、不发盘 |
| 快车道 | `vc/fastpath.rs:556 try_voice_fast_path` 仅整句命中「切换窗口 / 滚动」，经 dispatch 调 `activate_window` / `ui_scroll`，不调模型不读屏 | 保留；批 4 增加仅活跃回合的本地停止词（不走工具） |
| 前端 | `useVcPillState.ts` 1208 行（纯 reducer 与 hook 同文件，无 `partial`/免提字段）；`VcPill.tsx` 932 行；`VcPillWindow.tsx` 76 行；`useVcVoiceSend.ts` 98 行；`VcPill` 待命圆钮点击进设置 | 需要拆 reducer、加临时字/免提/打断/暂停卡；注意 1500 行上限 |
| 其他 | `bot_slash.rs` 1467 行（接近上限，勿再增长）；`ui::mouse::cursor_position()` 已存在（macOS/Windows），可直接给 D-9 复用；`vc/model.rs` 视觉探针与降级已有 | D-9、最小诊断命令/展示 |

文件行数快照（改动前，`cargo fmt` 后会变化，实施后以 `wc -l` 为准并同步 `docs/rust-bot-architecture.md`）：

`voice/mod.rs 951`、`voice/audio.rs 651`、`voice/vad.rs 220`、`voice/asr.rs 1013`、`vc/context.rs 792`、`vc/runner.rs 562`、`vc/fastpath.rs 931`、`bot_chat.rs 910`、`bot_slash.rs 1467`、`useVcPillState.ts 1208`、`VcPill.tsx 932`、`useVcVoiceSend.ts 98`、`VcPillWindow.tsx 76`。

## 2. 目标、范围与红线

**目标**：在不做整屏视频流、不接实时音视频接口、不放宽确认/隐私边界的前提下，把现有「按住说话 → 松手 → 识别 → 装配上下文 → 模型单轮」增强为：**边说边出临时文字；说话时提前备好屏幕上下文；免提连续多轮；开口即打断当前轮并改口；动手/说停都能立即停；全过程可测、可诊断**。

**第一阶段范围**

| 批次 | 内容 | 依赖 | 交付形态 |
|---|---|---|---|
| 批 1 | 实时聆听内核 + 流式临时字（PTT 语义不变） | 无 | 按住说话即可看到边说边出字，终稿不被 partial 拖累 |
| 批 2 | 语音起点触发屏幕上下文预取与安全消费 | 批 1 起点事件 | 说完时上下文已备好，预取失效可安全回落 |
| 批 3 | 免提会话（自动断句、连续多轮）+ 插话打断（barge-in） | 批 1、批 2 | 一次开启免提可连说多轮；开口改口立即停旧轮并执行新指令 |
| 批 4 | D-9 鼠标抢占、本地停止词、延迟埋点与最小诊断 | 批 1–3 | 动手/说停即停；可量化验收并定位瓶颈 |

**明确不做（第一阶段外）**

- 路线 B、公司算力中心 DeepSeek flash 1214 接入、B0/B1/B2 探针与实时音视频接口。
- 常听待命、唤醒词、后台盯屏、语音播报。
- 录屏/持续视频流；新流式 ASR 依赖（sherpa-onnx 因 Windows MinGW 交叉编译门禁暂不引入，另立 PoC）。
- 新桌面动作面/新工具/坐标动作扩展；不做工具计数变化。
- 完整 R6 权限修复诊断卡（只做批 4 的最小诊断行/延迟记录，完整卡留第二阶段）。
- Windows 实机验收（只要求 `x86_64-pc-windows-gnu` 交叉编译通过并在报告如实声明未实机验证）。

**不可放宽的红线**

1. 语音只发起指令，**不能确认**任何确认卡；确认只由浮窗点击完成（D-6 不变）。
2. 遮蔽名单任一读取失败或命中即 fail-closed；前台是 wmessage 自身窗口不读自身界面；`ui_enabled` 未开不读屏。
3. 预取/上下文截图只在内存，读后即焚、不落盘、不进 DB；取消/停止/换前台/过期/回合结束即丢弃。
4. 临时文字只做视觉反馈，**不参与**快车道匹配、工具参数、确认判定、落库、审计文本。
5. 免提必须显式开启、浮窗常显「免提中」、可一键结束并关麦；不常听、不自动重启、不跨重启保留。
6. 不改 `vc/policy.rs` 不可逆确认、`vc/scope.rs` 工具范围、每轮 12 次改动/4 张动作后截图/1 次转交预算；不新增工具。

## 3. 目标数据流

```
PTT:
  press → ListeningWorker（消费 cpal 帧，实时 VAD + 400ms 预录）
    ├─ 确认语音起点 → 单飞预取 context::assemble（批 2）
    ├─ 说话累计 ≥1.2s → ASRLane partial（每 ~550ms，仅显示，批 1）
    └─ release（手动收口）→ 停 partial 排队、终稿优先 → turnId
          → 预取结果转入 turnId 槽 → vc-transcript-ready
          → 前端 useVcVoiceSend → bot_chat(voiceTurnId)
          → begin_vc_turn 复检预取（名单/窗口/TTL）→ 命中直接用，否则 assemble
          → 模型循环（现有范围闸/确认/预算/动作后截图全部不变）

免提:
  vc_handsfree_start（与 PTT 相同前置 + 遮蔽名单 fail-closed）
    → 同一 CaptureJob 持续运行、VAD 循环切句（700ms 静音 / 30s 单句上限）
    ├─ 旧回合在途 + 新语音起点 → bot_stop_for_voice（确认按拒绝；提问卡属在途语音回合待答提问时先不打断，终稿按语音作答解析，不明确才强制打断取消）
    ├─ 旧轮未清空前 → 新句终稿进单槽「待发转录」（latest-wins），不 track 新轮
    └─ 旧轮终态（Condvar 唤醒）→ 生成新 turnId、迁预取槽、发 vc-transcript-ready
          → 前端单槽 latest-wins 队列兜底 → bot_chat
  30s 无语音且无在途回合 / 点结束 / 按热键 → 停采集、关麦、丢弃未完成句
```

## 4. 分批改动方案

### 4.1 批 1：实时聆听内核 + 流式临时字

**新增文件**

- `src-tauri/src/voice/listen.rs`：`ListeningWorker` + 纯分段器（可用假评分源单测）。
- `src-tauri/src/voice/asr_lane.rs`：全局单线程 ASR 调度队列（partial/final）。

**4.1.1 `ListeningWorker`**

- 采集仍走 `audio::start_capture()`（cpal 回调只投帧，绝不阻塞）；`voice/mod.rs` 起采集后立刻启动 `ListeningWorker` 接管 `CaptureJob.rx` 消费，`finalize_capture` 不再直接 `drain_frames`。
- PTT：`press` 启动采集 + worker；`release_sync` 向 worker 发「手动收口」，worker 停止采集流、排空尾帧、产出最终语音段并经通道回给收口线程 → 现有 VAD 兜底/ASR/错误口径/60s 截断保持。`vc_cancel` 丢弃 worker 缓冲、不产转录、清 partial/预取。
- 免提（批 3 接入）：同一 worker 持续模式，不因单句收口而关流；每句一个 `utteranceId`（UUID）。
- VAD 逐块打分：在 `voice/vad.rs` 暴露 `pub(crate) fn score_chunk(&mut self, chunk: &[i16]) -> Result<f32, String>`（内部转 f32 调 `speech_probability`）；`trim_silence` 保留不回归。模型缺失仍报 `vad_unavailable`，不静默整段送识别。
- 分段参数（定义为 `voice/listen.rs` 常量，不放进 `bot/constants.rs` 以免牵动 SOP 常量表）：
  - `PRE_ROLL_MS = 400`：环形缓冲保留起点前约 13 帧（416ms），起点句从预录起始，避免截首字。
  - `ONSET_FRAMES = 2`：连续 2 帧（64ms）概率 ≥0.5 判起点（约 64–96ms 确认）；触发内部 `SpeechStart`（批 2 预取）；批 3 的打断触发用 `BARGE_IN_FRAMES = 3`（96ms 确认）以降低误打断。
  - `ENDPOINT_SILENCE_MS = 700`：免提模式下尾部连续 22 帧（704ms）低于阈值即自动断句；PTT 以手动 release 为准（release 立即收口，不等 700ms）。
  - `TAIL_PAD_MS = 300`：句尾保留 300ms（沿用现有 VAD 语义），句首从预录开始。
  - `HANDSFREE_MAX_UTTERANCE_MS = 30_000`：免提单句上限，到点强制收口；PTT 保持现有 `MAX_RECORD_SECS = 60`。
  - 每句结束/取消/新一轮开始时重置 VAD 状态与会话上下文（`VadSession::reset`）。
- 无语音静默不产生 utterance、不触发预取、不发起回合。

**4.1.2 `ASRLane`（临时字不拖累终稿）**

- 所有语音识别（partial 与 final）都提交给同一个全局 ASR worker 线程串行调用 `asr::transcribe`；这样全局 `ENGINE` 的 `Mutex` 不再出现并发 `try_lock` 竞争，终稿不会因 partial 报「上一次语音识别尚未完成」。
- 任务模型：
  - `Partial { utterance_id, seq, pcm, reply: 丢弃式 }`
  - `Final { utterance_id, pcm, reply: mpsc::Sender<Result<String, String>> }`
- 调度规则：
  - partial 在累计语音 ≥1200ms 后才开始；此后约每 550ms 生成一个任务；只对当前句最新累计语音解码，单次输入上限最近 12s（超长取尾部窗口，临时字仅示反馈）；同句同时刻最多一个在途 partial + 一个待跑最新任务（覆盖旧待跑），即单飞合并。
  - 自适应：记录上次 partial 解码耗时；>400ms 就把间隔翻倍（上限 2s）；连续 >1200ms 则本轮停用临时字（只保留终稿）。partial 错误/超时一律吞掉并忽略（不改变 UI 错误态），不影响终稿。
  - `Final` 入队后：立即丢弃所有排队 partial；不再启动新 partial；若已有在途 partial，等其完成（其输入 ≤12s、通常数百毫秒）后优先执行 `Final`；`Final` 仍使用现有 30s 超时（`ASR_TIMEOUT_SECS`）与 `asr_unavailable` 口径；partial 在途若极端卡死，`Final` 走已有超时报错路径而不是静默成功。
  - 若 `asr::transcribe` 自身返回「上一次语音识别尚未完成」类 busy 错误（例如遗留调用方），按 `Final` 失败给出 `asr_unavailable`，但正常语音链路不得触发此分支（测试锁定）。
- partial 结果仅当 `utteranceId` 仍为当前句且未被取消/已收口时，`emit_to("vc-pill", "vc-partial", VcPartial { utterance_id, seq, text })`；payload `#[serde(rename_all = "camelCase")]`。

**4.1.3 前端**

- 先抽纯 reducer：新建 `src/components/VoiceControl/vcPillReducer.ts`，把 `useVcPillState.ts`（当前 1208 行）里的类型/初始态/`reducer`/纯辅助迁出（尽量纯搬移方式，减少行为变化），`useVcPillState.ts` 只保留 hook、订阅与命令快照；现有 `useVcPillState.test.ts` 保持通过。
- `VcPillState` 增 `partial: string`、`partialUtteranceId: string | null`（或等价命名）；新增 action `{ type: "partial"; utteranceId; seq; text }`：
  - 只在 recording/listening 且 utteranceId 匹配时接收；同 utterance 的 seq 必须递增；不覆盖 `transcript` 终稿字段。
  - 收到 `transcript`（终稿）、`vc_phase` 离开录音/错误/取消、新句开始、`dismiss` 时清空 partial；迟到/错句 partial 丢弃。
- `VcPill.tsx` 录音条/聆听区展示临时文字（`aria-live="polite"`，最多固定行数内滚动），不纳入回复区；`VcPillWindow.tsx` 仍通过 `vc_pill_resize` 动态调整尺寸。
- 临时字不落库、不写审计；仅 `vc-pill` 窗口接收。

**4.1.4 测试与守卫**

- Rust：分段器假评分源单测（起点/预录保留首字/700ms 断句误差 ≤±64ms/30s 上限/无语音不出句/取消清空）；`ASRLane` 用可注入 mock 任务单测（partial 合并、终稿插队丢弃排队 partial、在途完成后终稿优先、连续超预算停用 partial、终稿不报 busy）；源码守卫锁定 `vc-partial` 不进 DB/不调快车道/不写审计。
- 前端：reducer 测试（临时字接收/清空/乱序/错句）；`VcPill.test.tsx` 临时字渲染；`useVcPillState.test.ts` 旧用例全绿。

### 4.2 批 2：语音起点即上下文预取

**触发与存储**

- `ListeningWorker` 的 `SpeechStart`（确认起点）通过通道通知 `/voice/mod.rs`，用 `tauri::async_runtime::spawn` 调 `vc::context::assemble(app)`；**每句单飞一次**（同句后续 VAD 抖动不重复触发）。静音期间不读屏。
- 预取前先检查 `ui_enabled`（未开则跳过，不读屏）；`assemble` 自身已先读遮蔽名单（失败即阻断）。
- 只缓存 `Ok(ContextOutcome::Ready(ScreenContext))`；`Skipped`/`Err` 不缓存（消费时按现有 `assemble` 重新走校验，确保 fail-closed 与跳过原因语义不变）。
- 存储结构（放 `vc/context.rs` 或 `vc/runner.rs` 同侧，命名实现自定）：
  - 句级槽：`utteranceId` → `PrefetchedReady { captured_at: Instant, window_key: (id, app, title), outcome: ScreenContext }`（单句单槽；新句覆盖并丢弃旧值）。
  - 终稿后迁入 `turnId` 槽：`PREFETCHED_BY_TURN: HashMap<turn_id, PrefetchedReady>`；TTL 30 秒未被消费即清理；`vc_turn_end`、`discard_tracked_turn`、`VoiceTurnGuard` Drop、取消、关闭语音开关、免提退出、下次插入时清理过期项。
- `begin_vc_turn` 增加 `turn_id: &str` 入参；`bot_chat.rs` 传 `voice_turn_id`（保持现有顺序：`ChatGuard` → `StopGuard` → `begin_vc_turn` → `bind_tracked_turn` → `VoiceTurnFence` → 用户行落库；不要改动 `user_turn_tests` 已锁定的顺序）。
- `begin_vc_turn` 消费流程：
  1. 若对应 `turnId` 有预取且预取仍在途：最多等待 400ms（oneshot/通知），拿到后继续；超时则走原 `assemble`。
  2. 重新读遮蔽名单（失败即 Err，不消费旧内容）；重新 `list_windows` 找 focused 窗口，比对 `id + app + title` 与 `window_key` 一致、`captured_at.elapsed() <= 5000ms`。
  3. 通过：直接 `stage_pending_shot`（若 `screenshot_png` 有）与 `stage_pending_context(format_screen_context)`；**不再调用 `assemble`/不重复截图**；`decide_voice_shot` 等后续逻辑不变（预取图已满足 ≤1280 宽/≤1.5MiB）。
  4. 不通过（过期/换窗/名单拒绝/无预取/无 focused/自身窗口）：丢弃槽并调用 `context::assemble` 重新装配（保留 `vc.capture_skipped` 原口径）。
  5. 审计 `vc.prefetch { turn, result: hit|miss|stale|mismatch|blocked|error, age_ms }`（不含界面内容/图片）；原 `vc.turn_start`、`vc.capture_skipped` 保留。
- 注意：`assemble` 返回 Err 表示阻断本轮（如遮蔽名单命中），消费侧复检失败也走同样错误路径，不偷偷使用旧缓存。

**测试**

- 单测：身份一致命中不调 `assemble`（以可注入桩/源码锚点）；窗口变化/TTL 过期/名单新增命中/预取后切到自身窗口/无预取 → 回落 `assemble` 或按原逻辑跳过；取消/`vc_turn_end`/守卫 Drop/关闭开关清理槽位；跨句隔离（旧句预取不被新 turn 使用）；在途等待超时回落；预取仅在起点后触发、静音期零调用；预取永不写盘、审计无敏感内容。

### 4.3 批 3：免提会话 + 自动断句 + 插话打断（barge-in）

**4.3.1 免提会话生命周期与接口**

- 新增命令（注册 `startup/commands.rs`，同步 `audit_tauri_bridge` 与前端）：
  - `vc_handsfree_start() -> CommandResult<VcPhase>`（或会话信息结构）：前置检查与 `press_sync` 一致：`vc_enabled_with`、`ui_enabled_with`、`models_ready`、麦克风权限、遮蔽名单前台检查（读名单失败 fail-closed，不开麦）；已有录音/收口/免提时返回 `VcBusy`（沿用现有错误码）。成功则打开采集、启动持续模式 `ListeningWorker`、设置免提会话状态、发 `vc-state`/`vc-session { active: true, handsFree: true }`（发给 `vc-pill`）。审计 `vc.handsfree_start`。
  - `vc_handsfree_stop() -> CommandResult<VcPhase>`：幂等；停采集关麦、丢弃当前句/partial/预取、通知等待中的打断线程退出；发 `vc-session { active: false, handsFree: false }` 与 `vc-state idle`；审计 `vc.handsfree_stop`（带 reason：`user`/`hotkey`/`idle_timeout`/`disabled`/`error`）。
  - `vc_session_state() -> CommandResult<{ phase: VcPhase, handsFree: bool }>`（或等价快照）：浮窗挂载时恢复免提状态；现有 `vc_state` 保持原语义不变。
- 新文件 `src-tauri/src/voice/session.rs`：免提会话状态、30s 静置定时器、 utterance 产出协调、待发转录槽、打断等待/唤醒。
- 静置退出：免提中 30s 无新语音且无在途回合 → 自动 `stop(reason=idle_timeout)` 关麦；期间若在途回合未结束不自动退出（等回合终态起算或继续计时，按实现固定并测试）。新语音随时重置静置计时。
- 单句上限 30s：到点强制收口并继续免提（若超长截断则审计/提示，不静默丢整句）。
- 热键与按钮语义（已确认）：

| 操作 | PTT 模式 | 免提模式 |
|---|---|---|
| 全局热键按下 | 按下开始录音；在途回合时停止（现状不变） | **停止当前轮（若有）并退出免提、立即关麦**；不产生新录音 |
| 浮窗「停止」 | — | 只停当前轮（`bot_stop_for_voice`），保持免提聆听 |
| 浮窗「结束免提」 | — | 停止当前轮并退出、关麦 |
| 浮窗取消 / `vc_cancel` | 取消当前录音回 idle（现状） | 丢弃当前句/在途识别，保持免提 |
| 静置 | 60s 录音上限 | 30s 无语音且无在途回合 → 自动退出并关麦 |
| 确认/提问卡显示时 | 浮窗点击确认/拒绝；提问卡可按住热键语音作答（6-156） | 浮窗点击；确认卡开口 = 打断旧轮（按拒绝）；提问卡开口先按语音作答解析（字母/序号/原文/假设），不明确或说新指令才打断旧轮（提问取消） |

- `press_sync` 入口需先检查免提会话：免提中按热键走「停当前轮+退出关麦」分支（返回 Idle），不进入开录音逻辑；无免提时保持现有 `TurnTracker::decide_press` 行为与测试。
- 浮窗 UI：待命态保留原设置入口，新增可点的「免提」入口（不新增全局热键）；免提中常显「免提中」标识 + 临时字/波形 + 「停止」「结束免提」；窗口 420×420 上限内布局，必要时加内部滚动。
- 隐私：免提仅显式开启；关闭语音操控开关、退出应用、出错/模型缺失/麦克风权限丢失均停会话并关麦；不跨重启保留；OS 麦克风指示保持可见。

**4.3.2 插话打断（barge-in）与新旧轮串行**

- 触发：免提会话中 `ListeningWorker` 持续运行；当 `TurnTracker` 有在途语音回合（已绑定会话）时，新语音累计到 `BARGE_IN_FRAMES`（约 96ms）即确认打断：
  - 对旧轮调用 `bot_stop_for_voice(app, Some(session_id))`（与热键停止同一路径，只触发一次/句）；
  - 向 `vc-pill` 发 `vc-barge-in { interruptedTurnId, utteranceId }`；
  - 旧轮停止使 pending confirm 被移除（等待侧按拒绝收尾）；若旧轮正在 `ask_user` 提问，需验证/补齐停止时取消该提问（`bot-ask-resolved` 终态，不能把提问当已答）；语音永远不能确认。2026-12-31 修订：在途语音回合挂出的待答提问（`ask_user` / MCP elicitation）在开口时先不打断，终稿命中选项/假设则作答且旧轮继续，不明确或说新指令才强制打断取消（见 `SPEC.md` 6-156）。
  - 继续录新句，新句语音起点同时触发批 2 预取。
- 旧轮若处于「转录已发出但尚未 `vc_turn_bind`」窗口（`TurnTracker` 已 track 未绑定）：收到打断发言时标 `stop_when_bound`，一旦 `bind_tracked_turn` 绑定即停止；或等待 10s `TURN_BIND_TIMEOUT_SECS` 自动释放。不得让 `IgnorePendingTurn` 把用户新指令吞掉。
- **后端单槽不变量**：仍保持 `TurnTracker` 每次只跟踪一个 turn。
  - 新句终稿产生时若旧轮仍未被 `TurnTracker` 清除（旧轮仍在停止收敛中）：不 `track` 新轮、不发 `vc-transcript-ready`，把新句存入单槽 `PendingTranscript { text, prefetched, utterance_id, ... }`（latest-wins；后到的新句替换前一条并审计 `vc.barge_in_dropped { reason: "superseded" }`）。等待 `TurnTracker` 清空（Condvar/通知，`end`/`terminal_status`/`clear` 时 notify）。
  - 旧轮清空后立刻 flush：创建新 `turnId`、`track`、迁预取槽（批 2）、发 `vc-transcript-ready`、`vc.partial` 清空。等待上限 10s；超时丢弃该待发句、清预取、经 `vc-state`/专用事件给浮窗错误卡（code 复用 `turn_pending` 或 `busy`，文案「上一轮还在停止中，请再说一次」），审计 `vc.barge_in_dropped { reason: "timeout" }`。
  - 普通 PTT / 无打断路径不进入等待分支（行为不变）。
- **前端 `useVcVoiceSend` 兜底队列**：
  - 增加单槽 `pendingRef`（latest-wins）：若 `vc-transcript-ready` 到达时 `inflightRef.current` 仍非空（旧 `bot_chat` promise 尚未 settle），不立刻 `emitVcTurnRejected(busy)`，而是存待发；旧 promise `finally` 清空 inflight 后，如 `pendingRef` 有值则自动发起发送（仍走 `vc_voice_session` → `vc_turn_bind` → accepted → `bot_chat`）；待发超过 10s 或会话失败再走 rejected/failed。
  - 普通 PTT 无打断场景保持原 busy 拒绝语义（只有来源为打断/待发槽非空时排队）；`vcBridge` 的 accepted/rejected/failed 回执语义不变。
  - 注意 `useVcVoiceSend` 只在主窗口 webview 挂载；沿用现有架构，不新增窗口。
- **前端浮窗状态**：
  - `VcPillState` 增 `handsFree`、`speechActive`、`interrupting`（或等价字段）；新 action：`session`、`barge_in`、`partial`。
  - 免提中 working 卡片显示「免提中 · 可直接开口打断」；收到 `vc-barge-in` 显示「正在听你改口…/正在停止上一轮」（保留旧卡片至新终稿或继续显示状态行）；新句 `vc-partial` 显示临时字；新终稿/新 `turnId` 时用现有 turn 栅栏重置 `reply/caption/ask/confirm`（旧轮迟到事件按 `voiceTurnId` 丢弃）；`stopping` 与 `vc-confirm` 保留逻辑不变。
  - 浮窗订阅 `vc-session`、`vc-barge-in`、`vc-partial`；挂载时调 `vc_session_state` 恢复免提状态（若快照 active 且非免提按现有 phase 恢复）。
- **与现有流程的关系**：转录仍走 `bot_chat(voiceTurnId)` → 快车道/`begin_vc_turn`；范围闸/预算/确认/动作后截图逻辑不变；无新增工具，`bot_slash.rs` 接近 1470 行，确认相关改动尽量放 `vc/`/`voice/` 或既有子模块，不直接扩 `bot_slash.rs`。

**测试与守卫**

- Rust：免提启动前置（复用/抽取与 `press_sync` 同源的检查 helper，防止两处漂移）；静置 30s 自动退出（可注入时钟或缩短测试常量，注意不把测试开关带进生产）；单句 30s 上限；连续多句同一会话；打断时 `bot_stop_for_voice` 调用与 `vc-barge-in`；确认表移除后等待方按拒绝收尾；提问取消；`TurnTracker` 等待/唤醒/超时丢弃；待发转录 latest-wins；`stop_when_bound`；开麦/关麦幂等与 20 次启停无泄漏；守卫测试锁定确认只能由语音浮窗/逐次语音应答（always=false、不写信任名单）/绕闸。
- 前端：`vcPillReducer` 新事件测试（免提切换、partial 清空、barge-in、旧轮事件过滤）；`VcPill` 免提入口/卡片/停止/结束按钮；`VcPillWindow` 新命令入参；`useVcVoiceSend` 新测试（inflight 时排队、latest-wins、旧 promise settle 后自动发送、超时 rejected、无打断时仍 busy）；原有 `VcPill`/`VcPillWindow`/`useVcPillState` 测试全绿。

### 4.4 批 4：D-9 鼠标抢占、本地停止词、延迟埋点与最小诊断

**4.4.1 D-9 鼠标抢占**

- 新增 `src-tauri/src/vc/override.rs`：纯位移检测（`last_pos`、`dx/dy` 欧氏距离 >24px）+ 运行时轮询协调。
- 复用已有 `ui::mouse::cursor_position()`（macOS/Windows 已有实现），每 250ms 采样一次；仅当同时满足以下条件才检测：
  1. 有在途语音回合（`TurnTracker` 已绑定会话）；
  2. **没有工具在执行**（由模型循环工具调用边界/现有工具运行状态置位）；
  3. **没有确认卡/提问卡等待**（`bot_slash` 等待确认期间、`ask_user` 等待期间置位；避免用户移动鼠标去点确认/选项时被抢占暂停）；
  4. 不在免提/PTT 的录音收口阶段（仅对在途回合）。
- 触发：连续两次采样（250ms）内位移 >24px（一次采样检测）→ 调 `bot_stop_for_voice(app, Some(session_id))`，向 `vc-pill` 发 `vc-paused { reason: "mouse", turnId? }`，审计 `vc.paused`；旧轮停止后显示「已暂停：检测到你在操作鼠标」卡，按钮「继续」（收起暂停卡：PTT 回待命；免提回聆听）与「收起」；30s 无操作回待命（免提中是否保持免提由 `continue` 语义决定：继续=保持/回到免提聆听）。浮窗事件带 turnId 时按现有栅栏过滤迟到。
- 自触发防护：工具执行期间不采样；工具结束（以及确认/提问结束）恢复采样时先重置 `last_pos` 为当前光标，并在工具结束时丢弃一次采样，确保机器人自己的 `ui_click` / `ui_scroll` / `ui_mouse` / `activate_window` 光标移动不会触发暂停（源码守卫 + 测试锁定）。
- 线程生命周期：随语音回合启动/停止（或常驻线程按条件启停），回合终态、关闭开关、免提退出必须结束轮询线程；测试启停无残留。

**4.4.2 本地停止词**

- 位置：在语音终稿产生后、创建/发送新回合前判定（`voice` 终稿收口或 `session.rs`；复用 `vc/fastpath.rs` 的归一化逻辑——将 `normalize_transcript` 提为 `pub(crate)` 或新增 `pub(crate) fn is_local_stop_phrase(&str) -> bool`，避免重复实现）。
- 条件：停止词语境 = `TurnTracker` 当前有已绑定在途语音回合，或本条 utterance 在开口打断时已记入 `voice/session.rs::barge_stops` 的被停旧回合（旧轮被 `vc.barge_in` 先停/解绑后终稿迟到仍按旧回合拦截）；归一化后整句精确匹配白名单：`停`、`停下`、`停止`、`取消`、`算了`、`别动了`（大小写/前后标点按现有 `normalize_transcript` 规则归一；不做子串或前缀匹配）。
- 行为：旧回合仍绑定时直接调 `bot_stop_for_voice` 停止当前轮并发 `vc-stop-requested`；已由开口打断停止时只按 `barge_stops` 归因旧回合；审计 `vc.stop_word`（无在途绑定只带 turn）；停 D-9 轮询；**不**创建新 `turnId`、不发 `vc-transcript-ready`、不落用户/助手行、不调模型、不走快车道。停止词句本身的 partial/录音正常丢弃。
- 非命中：无在途回合且无开口打断语境，或句子里含停止词但非整句（如「取消订阅」「停下这个视频」）→ 正常走后续发送流程（不拦截）。

**4.4.3 延迟埋点与最小诊断**

- 内存采集（不落语音文本/界面内容）：
  - 起点确认时间、首次 partial 产生时间、partial 次数、松手/断句到终稿时间、终稿到 `vc_turn_bind`、预取值命中/原因/年龄、`begin_vc_turn` 装配耗时（命中 vs 回落）、回合绑定到终态、停止请求到旧轮终态、免提打断次数等。
  - 每轮结束（完成/停止/失败/被丢弃）写一条 `vc.latency` 审计事件，字段用 snake_case 或跟随现有审计惯例，至少包含：`turn`、`session`、`endpoint_to_final_ms`（PTT 为 release→final）、`final_to_bind_ms`、`prefetch`（hit/miss/stale/mismatch/blocked/error/none）、`prefetch_age_ms`、`context_ms`（begin_vc_turn 装配耗时）、`turn_total_ms`、`stop_to_terminal_ms`（有停止时）、`partial_first_ms`/`partial_count`（有则记）。不写转录文本、截图路径/内容、窗口标题等敏感内容。
  - 浮窗/前端不需要额外渲染延迟明细；审计日志即可供验收脚本统计。
- 最小诊断：新增只读命令 `vc_diagnostics_get() -> { vcEnabled, uiAutomation, modelsReady, micPermission, hotkeyRegistered, handsFreeActive, recentLatencies: [...] }`（权限/模型/热键状态复用现有函数；最近 N≤10 条延迟来自内存环形缓冲，重启清空）；设置页「语音操控」加只读诊断行显示（`role="status"`，错误态可读），不包含任何密钥/路径敏感信息。完整 R6 权限修复卡不做。

**4.4.4 测试**

- D-9：纯位移检测（<24px 不触发、≥24px 触发、采样间隔/边界）；门控组合（工具执行中/确认等待/无回合不触发）；自触发防护（工具完成后基线重置）；`vc-paused` 渲染与继续/收起/30s 自动回待命；轮询线程启停清理。
- 停止词：白名单整句命中（含标点/空白归一）停止且无模型调用；无在途回合不拦截；含停止词的非整句不拦截；审计 `vc.stop_word`；源码守卫锁定不落用户行、不走模型。
- 诊断：`vc.latency` 字段完整且无敏感内容；`vc_diagnostics_get` 返回类型/前端展示；审计白名单/事件名同步。

## 5. 改动文件与接口清单

**后端（Rust）**

| 文件 | 改动 |
|---|---|
| `src-tauri/src/voice/listen.rs`（新） | `ListeningWorker`、流式 VAD 分段器、400ms 预录、手动/静音收口、起点/打断/句事件；纯分段器可测 |
| `src-tauri/src/voice/asr_lane.rs`（新） | 全局单线程 ASR 队列：partial 合并/降频/上限、final 优先与超时 |
| `src-tauri/src/voice/session.rs`（新） | 免提会话生命周期、30s 静置退出、barge-in 协调、待发转录槽、打断等待/唤醒 |
| `src-tauri/src/voice/vad.rs` | 暴露逐块打分接口（复用 `speech_probability`）；`trim_silence` 与既有测试不回归 |
| `src-tauri/src/voice/mod.rs` | 接入 `ListeningWorker`；`vc_handsfree_start/stop`、`vc_session_state`、`vc_state` 快照、`TurnTracker` 通知、结束清理；保持 ≤1500 行 |
| `src-tauri/src/voice/asr.rs` | 尽量不改；若需要只加转发/测试接缝，不改识别算法、超时与错误口径 |
| `src-tauri/src/vc/context.rs` | 预取槽、窗口身份快照辅助、清理接口、`begin_vc_turn` 消费辅助 |
| `src-tauri/src/vc/runner.rs` | `begin_vc_turn(app, session_id, turn_id, transcript)`；预取复检/回落；`vc.prefetch` 审计；`VcTurnGuard` Drop 清预取 |
| `src-tauri/src/vc/fastpath.rs` | 暴露归一化/停止词判定辅助（供终稿停止词复用，不改变现有切窗/滚动行为） |
| `src-tauri/src/bot_chat.rs` | 传 `voice_turn_id` 给 `begin_vc_turn`（不改变守卫/快车道顺序） |
| `src-tauri/src/vc/override.rs`（新，批 4） | D-9 鼠标抢占检测、门控与基线重置、`vc-paused` 事件 |
| `src-tauri/src/vc/mod.rs` | 新增延迟环形缓冲/读取接口（若放这里），免提会话登记无新工具预算变化 |
| `src-tauri/src/bot_model_loop/core.rs`（最小挂点） | 仅在需要时挂工具执行开始/结束的通知给 D-9 门控与延迟（尽量复用现有事件点，不改变主循环逻辑） |
| `src-tauri/src/bot_slash.rs` / `confirm_meta.rs` | 尽量不改 `bot_slash.rs`（1467 行）；若提问取消或确认等待门控需补，放既有 `confirm_meta.rs` 并保持 ≤1500 |
| `src-tauri/src/startup/commands.rs`、`lib.rs` | 注册新命令；更新 invoke 列表审计对拍 |
| `src-tauri/src/error.rs` | 优先复用现有错误码；如确需新增，同步 TS `errorHandler.ts` 与 `audit_error_codes` |

**前端（TypeScript/React）**

| 文件 | 改动 |
|---|---|
| `src/components/VoiceControl/vcPillReducer.ts`（新） | 从 `useVcPillState.ts` 抽出的纯 reducer/类型/初始态；新 action：`partial`、`session`、`barge_in`、`paused`（或等价） |
| `src/components/VoiceControl/useVcPillState.ts` | 订阅 `vc-partial`、`vc-session`、`vc-barge-in`、`vc-paused`，挂载同步 `vc_session_state`；保持旧栅栏与自动收起 |
| `src/components/VoiceControl/useVcVoiceSend.ts` | 单槽 latest-wins 待发队列与超时/失败处理 |
| `src/components/VoiceControl/VcPill.tsx` | 待命「免提」入口、临时字展示、免提中状态/停止/结束、打断提示、暂停卡；必要时抽子组件守 1500 行 |
| `src/components/VoiceControl/VcPillWindow.tsx` | 接线新命令 `vc_handsfree_start`/`vc_handsfree_stop`/`vc_session_state`（若需要） |
| `src/components/VoiceControl/voiceControlModel.ts` / `vcBridge.ts` | 新事件/命令类型同步（若涉及） |
| `src/components/SettingsPage/VoiceControlSection.tsx` | 批 4 最小诊断行（`vc_diagnostics_get`） |
| 测试 | 新增/更新对应 `*.test.ts(x)`；`useVcPillState.test.ts`、`VcPill.test.tsx`、`VcPillWindow.test.tsx`、`vcPillReducer.test.ts`、`useVcVoiceSend.test.ts` |

**命令 / 事件 / 审计（新增项需登记）**

- 命令：`vc_handsfree_start`、`vc_handsfree_stop`、`vc_session_state`、`vc_diagnostics_get`（批 4）。
- 前端事件：`vc-partial`（只发 `vc-pill`）、`vc-barge-in`（只发 `vc-pill`）、`vc-session`（`vc-pill`；如设置页需要可同步主窗口）、`vc-paused`（`vc-pill`）；复用 `vc-state`、`vc-stop-requested`、`vc-transcript-ready`、`vc-confirm` 等。
- 审计事件：`vc.prefetch`、`vc.handsfree_start`、`vc.handsfree_stop`、`vc.barge_in`、`vc.barge_in_dropped`、`vc.stop_word`、`vc.paused`、`vc.latency`。
- 错误码：优先复用 `VcBusy`/`VcDisabled`/`VcMicDenied`/`VcModelUnavailable`/`VcUiAutomationOff` 与浮窗 `turn_pending`；若新增，必须同步 `error.rs`、`errorHandler.ts` 与 `audit_error_codes`。

## 6. 验收标准

> 下列数值为**验收目标阈值**（不是已实测结果）；实机项需在 macOS 真实环境记录环境、样本量与实测分布，Windows 仅声明交叉编译与未实机验证。目标参考 `docs/VOICE-CONTROL-DESIGN-2026-12-23.md` §4.9。

### 6.1 自动化门禁

每批提交前全部通过：

```bash
bash scripts/test-fast.sh
bash scripts/test-all.sh
cargo fmt --manifest-path src-tauri/Cargo.toml --check
cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings
npx tsc --noEmit
npx oxlint src
npx knip --no-progress
python3 -m pytest tests-audit/audit_error_codes.py tests-audit/audit_module_map.py tests-audit/audit_tauri_bridge.py tests-audit/audit_doc_claims.py tests-audit/audit_bot_namespace.py tests-audit/audit_file_size.py tests-audit/audit_constants_single_source.py tests-audit/audit_acceptance_matrix.py tests-audit/audit_sop_baseline.py tests-audit/audit_config_write_migration.py tests-audit/audit_blanket_downgrade.py tests-audit/audit_csp_config.py -q
python3 tests-audit/audit_no_eval.py
python3 scripts/audit-card-greps.py
python3 scripts/gen-acceptance-queue.py --check
python3 scripts/tool-hotspots.py
cargo check --manifest-path src-tauri/Cargo.toml --target x86_64-pc-windows-gnu --lib
```

### 6.2 功能、延迟与安全验收（按批次）

**批 1：聆听内核 + 临时字**

1. PTT 全回归：按下→录音→松手→识别→`vc-transcript-ready` 原有行为不变；空语音/取消/60s 上限/模型缺失/ASR 超时错误口径不变；`voice/tests.rs` 与现有前端测试全绿。
2. 流式 VAD：假评分源单测覆盖 400ms 预录不截首字、起点 2 帧（64ms）确认、尾部静音 700ms 断句误差 ≤±64ms、免提单句 30s 上限、PTT 60s、模型缺失报 `vad_unavailable`；静音不产生 utterance。
3. 临时字：累计语音 ≥1.2s 后首条 `vc-partial` 中位 ≤1.5s 出现；刷新间隔 500–600ms；同句 seq 单调；终稿到达以终稿替换并清空 partial；取消/错误/新句后无迟到 partial 串入；乱序/错句丢弃。
4. 临时字隔离：partial 不写 DB、不写审计文本、不进 `bot_chat`、不触发快车道/工具/确认、不落盘；源码守卫锁定。
5. 终稿优先：partial 在途时松手/断句，终稿 30 次连测 0 次出现「上一次语音识别尚未完成」；松手/断句→终稿中位 ≤0.7s、p95 ≤1.5s（macOS 开发机实测）；partial 超预算自动降频/停用且不影响终稿。
6. 线程与音频：cpal 回调不做 VAD/ASR；慢 ASR 压测不丢终稿 PCM；连续录音 20 次无残留线程/句柄增长；取消清理缓冲并回 idle。

**批 2：上下文预取**

7. 触发时机：确认语音起点后 ≤150ms 发起预取（单句单飞、不重复）；静音期间零 `list_windows`/`inspect_tree`/截图调用；取消/停止/结束无预取残留。
8. 命中效果：预取窗口身份一致且 age ≤5s 时 `begin_vc_turn` 不再调用 `assemble`/截图；说话 ≥1.5s 的轮次命中率 ≥80%（macOS 实测）；语音起点→上下文可用 p50 ≤500ms。
9. 失效与隐私：窗口 id/app/title 变化、TTL 过期、遮蔽名单命中（含预取后加入名单）、自身窗口/无前台、UI 总开关关闭时 100% 不消费旧预取并按 fail-closed/现有跳过逻辑处理；换前台/取消/停止/回合结束丢弃旧截图；无预取截图落盘；审计/日志无界面内容、图片、转录文本。
10. 跨句隔离：上一句预取不被下一轮消费（turnId 槽唯一）；`vc_turn_end`/守卫 Drop/关闭开关/插入 TTL 清理槽位；乱序/并发测试通过。
11. 既有能力不回退：视觉探针缓存、`decide_voice_shot` 降级、动作后截图、`stage_pending_shot`、预算测试全绿；预取图仍满足 ≤1280 宽、≤1.5MiB。

**批 3：免提 + 打断**

12. 免提进入/退出：开关关闭、UI 总开关关闭、模型未就绪、麦克风拒绝、遮蔽名单前台（含名单读取失败）均拒绝进入并给错误卡、不打开麦克风；成功进入后浮窗常显「免提中」；点结束/按热键/30s 静置（30–31s 内）退出并关麦；连续启停 20 次无残留线程/句柄/事件。
13. 自动断句连续多轮：不说话不发起回合；说一句+静音 700ms 自动发起；连续 3 条不同指令无需按键，在 10 分钟语音会话窗口内正确落库与回复；超长句 30s 收口有提示且不丢已说内容；同一句不重复发送。
14. 开口打断：模型 thinking/working 时新语音起点（约 96ms 确认）≤300ms 发出停止请求；旧轮不再发起新工具（在途工具跑完即停，≤1s 收口，慢工具除外）；旧轮终态后新指令自动进入 `bot_chat`，20 次试验中 ≥95% 无需手动重试，0 次被 `ChatGuard` 判 busy 或丢失新指令；连续打断 3 次后新旧轮消息、`voiceTurnId` 栅栏、浮窗正文归属正确，旧轮迟到 delta/终稿不污染新轮；等待旧轮超 10s 有明确错误卡且不卡死。
15. 确认/提问：语音可整句说确认/取消逐次应答（2026-12-26 落地，always=false 不写信任名单，不明确按拒绝）；确认卡显示时无关开口 → 旧轮停止、确认按拒绝（`vc-confirm-resolved` 正常发出），卡片仍可鼠标完成；2026-12-31 修订（见 `SPEC.md` 6-156 与 ACC-P-50）：在途语音回合挂出的待答提问，PTT 按住/免提开口先按语音作答解析（字母/序号/选项原文/假设短语），「取消/停」仍停轮并让提问过期；不明确时 PTT 保留提问不提交、免提强制打断旧轮 + 提问过期 + 本句作新指令；确认/提问期间鼠标移动不触发暂停；60s 超时默认拒绝不变。
16. 热键与按钮语义：免提中热键 = 停轮+退出免提关麦（不产生新录音）；「停止」= 只停当前轮保持免提并清 pending confirm；「结束免提」= 停止并退出；取消 = 丢弃当前句保持免提；PTT 下现有同热键停止、待绑定 10s 窗口、60s 上限、关闭开关清理测试全部保持通过。
17. 安全不回退：语音工具范围闸、每轮 12 次改动/4 张截图/1 次转交预算、不可逆与整屏确认（`screen_target` 无始终信任）、遮蔽名单、自身窗口拒绝、无新工具注册（工具总数不变）全绿；`bot_chat::user_turn_tests` 守卫顺序断言保持。

**批 4：D-9、停止词、诊断**

18. 停止词：在途回合或本条 utterance 已触发开口打断后的停止语境 + 整句精确匹配白名单（`停/停下/停止/取消/算了/别动了`）时直接停止（无模型请求、无新消息、不建 turnId、审计 `vc.stop_word` 归因旧回合 turn/session）；含停止词的非整句（如「取消订阅」「停下这个视频」）与无在途回合且无打断语境时均不拦截；中英文/标点归一化与“打断先停旧轮、终稿迟到仍拦截”测试。
19. 鼠标抢占：模型思考且无工具/无确认/无提问时，用户移动 >24px/250ms 触发停轮并显示 `vc-paused` 卡；机器人自身 `ui_click`/`ui_scroll`/`ui_mouse`/`activate_window` 连续 50 次动作 0 次自触发；工具执行中、确认卡/提问卡显示期间移动鼠标不误暂停；点击继续/收起与 30s 无操作自动回待命；轮询线程无残留。
20. 延迟与诊断：每个完成/被打断/失败的语音回合均产出一条 `vc.latency`，字段齐全且不含转录/屏幕内容；`vc_diagnostics_get` 返回权限/模型/热键/免提状态与最近 ≤10 条延迟且设置页可读；脚本可按日志统计 §6.2 所有指标。

### 6.3 实机验收（macOS 必跑；Windows 如实声明）

1. **真实麦克风 PTT 全链**：≥10 条指令覆盖「切窗口、滚动、点击、输入、需要确认的不可逆动作、无外部前台窗口」；确认临时字、终稿、预取命中、模型首动作、动作后截图、浮窗字幕与最终回复；记录 `vc.latency` 实测分布（目标 vs 实测 vs 样本量）。
2. **免提全链**：进入免提→连续 3 轮→中途改口打断→「停止」→「结束免提」；静置 30 秒自动退出；外部应用（Safari/Chrome/文本编辑器）前台各至少 1 个任务；前台应用不被抢走（沿用现有 NSPanel 验证方式）。
3. **确认/提问与打断耦合**：制造危险动作确认卡，开口说话验证确认被拒绝且新指令继续；另测鼠标点击确认正常执行，且向确认卡移动鼠标不触发 D-9 暂停。
4. **D-9 实机**：模型思考时真实移动鼠标触发暂停；让机器人执行点击/滚动/切窗不误暂停；暂停卡按钮与 30s 自动收起。
5. **隐私与清理**：前台切到遮蔽名单应用 → 不预取、不送上下文、错误可解释；关闭语音开关/退出应用后无采集与轮询残留；无预取截图落盘、审计无转录文本/界面内容；麦克风指示随开关正确出现/消失。
6. **实机报告**：写入 `docs/realmachine-voice-<日期>.md`，含环境、样本量、目标 vs 实测、失败项复现与未覆盖项；Windows 仅记录交叉编译结果并声明实机未验。

### 6.4 文档同步（真正改代码的批次内完成）

- `SPEC.md` 功能条目 + `docs/acceptance/matrix.csv` + `docs/acceptance/cards-09-voice.md`（新增 ACC-P 编号与判据）
- `docs/acceptance/event-names.md`（新审计事件/广播事件）
- `docs/agent-audit-sop-zcode.md`（若新增 `bot/constants.rs` 常量、工具数或模块地图行数变化；`audit_sop_baseline` 对拍）
- `docs/rust-bot-architecture.md`（新 `.rs` 进 §6.4、总文件数/行数，`audit_module_map` 对拍；`cargo fmt` 后重测 `wc -l`）
- `docs/TOOL-EXECUTION-FACT-SHEET-2026-10-30.md`（工具无新增则记录「语音编排变化、工具/闸序不变」）
- `docs/VOICE-CONTROL-DESIGN-2026-12-23.md`、`docs/VOICE-CONTROL-DEVPLAN-2026-12-24.md` 状态更新；`docs/OUTSTANDING-LEDGER-2026-11-21.md` 闭环项挪 §三（带证据：vc-partial/D-9/相关项）
- 重新生成 `docs/acceptance/realmachine-queue.md`（`python3 scripts/gen-acceptance-queue.py`）；`scripts/audit-card-greps.py` 待查 0；`scripts/gen-acceptance-queue.py --check` 通过

## 7. 风险与对策

| 风险 | 对策 |
|---|---|
| partial 重识别占 CPU、拖慢终稿或触发 ASR `try_lock` busy | 单线程 `ASRLane` 串行、partial 合并/≤12s/超预算降频停用、Final 优先丢弃排队 partial；30 次压测验证 0 次 busy |
| `TurnTracker` 单槽被新轮覆盖、旧轮终态不触发或新轮被 `ChatGuard` busy | 后端保持单槽：旧轮清空前新句进单槽待发，Condvar 唤醒后创建新 turnId；前端 latest-wins 待发队列兜底事件乱序；10s 超时明确报错 |
| 打断时确认卡/提问未正确取消导致危险动作继续 | 打断走现有 `bot_stop_for_voice`（移除 pending confirm，等待方按拒绝）；补齐/测试 ask_user 取消路径；语音永不确认 |
| 免提误触发/环境人声打断 | 显式进入、浮窗常显「免提中」、起点 2–3 帧确认、700ms 断句、30s 静置自动退出；3 分钟静音/环境噪声实机 0 误触发 |
| 预取过期/换窗/遮蔽名单/跨句泄漏 | 消费前重读名单+重枚举窗口+age ≤5s+turnId 槽；失败回落或阻断；取消/结束/TTL 全清；只内存不落盘 |
| D-9 自触发（机器人自己移动鼠标） | 工具执行/确认/提问期间停采样；工具结束后重置基线并丢弃一次采样；50 次动作 0 自触发测试 + 实机验证 |
| 文件超 1500 行（尤其 `useVcPillState.ts` 1208、`bot_slash.rs` 1467） | 前端先拆 `vcPillReducer.ts`/必要时抽子组件；`bot_slash.rs` 不直接扩写，确认/提问逻辑放既有子模块或 `vc`/`voice`；每批跑 `audit_file_size` |
| 模型往返仍是端到端主要耗时 | 验收把语音管线指标与模型往返分开计时；只记录实测，不把未接的 B 路线算进结论 |
| Windows 行为未验 | 平台相关最小隔离（复用 `ui::mouse::cursor_position`、热键逻辑），交叉编译必过，实机项如实声明 |

## 8. 已确认口径与默认参数

- **路线 B**：暂不做；不接公司算力中心 DeepSeek flash 1214；不建 B0/B1/B2。后续只在出现「实机证据表明截图/模型往返是主要体验瓶颈」时另行评估。
- **批 4 / D-9**：包含在第一阶段；D-9 为必做验收项（不再允许以排期为由静默取消，如要顺延需用户明确同意）。
- **免提热键**：免提中按热键 = 停止当前回合并退出免提、立即关麦；浮窗「停止」= 只停当前轮并保持免提；「结束免提」= 停止并退出；取消 = 丢弃当前句保持免提；静置 30s 无语音且无在途回合自动退出。
- **确认/提问**：语音整句说确认/取消逐次应答（2026-12-26 落地，always=false 不写信任名单，不明确按拒绝）；确认卡显示时无关开口打断 = 旧轮停止、确认按拒绝；2026-12-31 修订：在途语音回合挂出的待答提问先按语音作答解析（字母/序号/选项原文/假设），不明确时 PTT 保留提问、免提强制打断 + 提问过期 + 本句作新指令；鼠标仍可点击；60s 超时默认拒绝不变。
- **停止词**：活跃语音回合或本条 utterance 已触发开口打断的停止语境 + 整句精确匹配 `停 / 停下 / 停止 / 取消 / 算了 / 别动了`；无回合且无打断语境或非整句不拦截。
- **预取**：起点确认后单飞触发；只缓存 `Ready`；消费前重读遮蔽名单+重枚举 focused 窗口+身份一致+age ≤5s；TTL 未消费 30s 清理；截图只内存。
- **参数默认值**：预录 400ms、起点 2 帧（64ms）、打断 3 帧（96ms）、尾静音 700ms、尾音 300ms、免提单句 30s、PTT 60s、partial 起始 1200ms/间隔 550ms/窗口 ≤12s、D-9 轮询 250ms/位移阈值 24px、免提静置 30s。
- **诊断**：`vc.latency` 审计 + `vc_diagnostics_get` 最小诊断行；完整 R6 权限修复卡留第二阶段。
- **平台**：macOS 实机必跑；Windows 只要求交叉编译通过并如实声明未实机验证。
- **其余交互细节**：按 `docs/VOICE-CONTROL-DESIGN-2026-12-23.md` §12 既有推荐与本文档执行；不新增工具、不新增依赖、不放宽确认/范围/预算/隐私闸。


## 9. 批次进度

| 批次 | 状态 | 证据/说明 |
|---|---|---|
| 批 1 实时聆听内核 + 流式临时字 | 已实施（L1 通过；2026-12-26/27 L2 实机部分通过，缺口见 ACC-P-46） | `SPEC.md` 6-152、ACC-P-46；`voice/listen.rs`、`voice/asr_lane.rs`、`vcPillReducer.ts`；`voice::` 120 passed/2 ignored、前端 4 文件 70 passed；实机：临时字 `partial_first_ms=1617/1368`、`partial_count=5/7`、多轮终稿正常（报告 `docs/realmachine-voice-2026-12-26.md` P1-1/P1-2） |
| 批 2 上下文预取 | 已实施（L1 通过；2026-12-26/27 L2 实机部分通过，缺口见 ACC-P-47） | `SPEC.md` 6-153、ACC-P-47；`vc/context.rs` 预取状态机、`vc/runner.rs` 消费与 `vc.prefetch` 审计、`voice/mod.rs` 起点/迁槽/清理钩子；`vc::` 85 passed、`voice::` 121 passed/2 ignored；实机：`vc.prefetch` hit/miss/stale/error 样本与自身窗口跳过（P1-1/P1-2/P1-8/P3-2） |
| 批 3 免提 + 打断 | 已实施（L1 通过；2026-12-26/27 L2 实机部分通过，缺口见 ACC-P-48） | `SPEC.md` 6-154、ACC-P-48；`voice/session.rs` 免提会话/看门狗/单槽待发/barge-in，`voice/mod.rs` 3 命令与热键语义，前端 reducer/`useVcVoiceSend` 待发槽/浮窗常驻条；`voice::` 132 passed/2 ignored、`vc::` 85 passed、前端 9 文件 134 passed；实机：三连句、开口打断两次、确认卡开口拒绝、30 秒静置、30 秒截断+notice、结束/热键退出（P3-1~P3-12） |
| 批 4 D-9 鼠标抢占 / 停止词 / 延迟诊断 | 已实施（L1 通过；2026-12-26/27 L2 实机部分通过，**P3-5 停止词泄漏未通过 → 台账 VC-21；2026-12-27 已按打断语境设计修复，L1 通过待实机复测**） | `SPEC.md` 6-155、ACC-P-49；`vc/override.rs`、`vc/latency.rs`、`vc_diagnostics_get`、浮窗暂停卡；`vc::` 101 passed、`voice::` 135 passed/2 ignored、前端 8 文件 133 passed；实机：D-9 暂停/继续/收起/30 秒自动收起、延迟 12 字段与重启清空、诊断行（P4-1~P4-6）；P3-5 未过见报告 §九与台账 VC-21 |

> 2026-12-27 实机发现修复（已合入 `35d990eb`，L1 通过、待实机复测）：VC-21 停止词打断语境与 `barge_stops` 归因、VC-22 `ui::macos::scroll_at` 移动指针后等待 30ms 再发滚轮、VC-23 整屏命中读取失败按自身窗口分类（`ui::mouse::point_in_own_window`）、VC-24 确认卡 PTT 语音答复期显示正在听/识别中、电平与临时字（`confirmVoicePhase`）。
>
> 2026-12-31 后续批次（已合入 `8bc7b722`，L1 通过、待实机复测）：语音提问卡选项字母分类与语音作答（`SPEC.md` 6-156、ACC-P-50）——批 1 前端徽标与提示、批 2 `voice/ask.rs` + PTT、批 3 免提接线、批 4 MCP elicitation 登记；审计 `vc.ask_voice`；`VcPill.test.tsx` 拆出 `VcPillAskVoice.test.tsx` 保持 1500 行内。
