# 语音操控模型往返优化实施方案（2026-12-31）

> 状态：**实施中**——批 1 已实施（L1 通过，实机待跑）、批 2 已实施（L1 通过，实机待跑）、批 3 候选 1~2 已实施（用户授权越过门槛；L1 通过，实机待跑；候选 1 待 L2 可读性抽查确认 1024 下屏幕文字与整屏落点仍可读）、候选 3 因缺实机 L2 视觉核对未做、候选 4 按方案暂不动。
> 依据：2026-12-31 语音模块与 Skydive 差距分析的结论（一次空转语音回合 84–94% 的时间在模型循环里）；`docs/VOICE-CONTROL-A-PLUS-PHASE1-2026-12-26.md` §7 风险表「模型往返仍是端到端主要耗时」；实机数据 `docs/realmachine-voice-2026-12-26.md` P1-1/P1-2 与 `docs/realmachine-voice-2026-12-27.md` E-1/E-3。代码基线：`2faef58b`（2026-12-29，v0.8.3 出包记录；工作区干净）。
> 一句话：**先给「模型往返」单独计时（现在 `vc.latency` 12 个字段里没有这一段），再给语音档默认关思考、给输出设上限，最后只在实测支撑时压输入（截图体积 / 附图条数）**——全程不改聊天档、不改工具面、不放宽任何闸。
> 关联：`docs/VOICE-CONTROL-DESIGN-2026-12-23.md` §4.9（延迟预算与「不对标 Skydive 速度」口径）；同日另一方案 `docs/VOICE-CONTROL-ASK-VOICE-OPTIONS-2026-12-31.md`（提问卡语音作答）。

## 0. 新任务开工须知

1. 开工先 `git status --short`；工作区若有未提交改动，不要回退/覆盖。
2. 先读 `AGENTS.md`、本文、`docs/VOICE-CONTROL-A-PLUS-PHASE1-2026-12-26.md` §7~§8、`docs/VOICE-CONTROL-DESIGN-2026-12-23.md` §4.9。遵守 AGENTS 硬性禁令：注释不带工单号/日期/拍板字样、不留死代码、不吞错、不用 `unwrap()`/`expect()` 绕错、不用 `as any`、文件 ≤1500 行。
3. 按批 1 → 批 2 → 批 3 顺序推进；**批 1（只加计时，不改行为）必须先落地并拿到实机样本**；批 3 是否执行由批 1 数据决定（门槛见 §8）。
4. 不新增 Cargo/npm 依赖；不改聊天档行为；不放宽范围闸 / 确认闸 / 预算 / 隐私口径；不接实时音视频接口（路线 B 不在此文，触发条件见 §7）。
5. 一个逻辑变更一个 commit；每批完成跑 §6.1 门禁并同步 §6.4 的文档。

## 1. 现状基线（2026-12-31 工作区核对）

| 事项 | 事实 | 位置 |
|---|---|---|
| 语音档与聊天同一条循环 | 同一 `bot_model_loop`、同一套工具与闸；差异集中在 `AgentProfile::Voice`（提示、历史、上下文、工具面、模型、预算） | `src-tauri/src/bot/agent_profile.rs:27`、`src-tauri/src/bot_chat/flow.rs` |
| 语音发送不传推理档 | 前端 `reasoningEffort: null` → 后端落回默认 `medium` | `src/components/VoiceControl/useVcVoiceSend.ts:109`；`src-tauri/src/bot_model_loop/shell.rs:344-350`；`src-tauri/src/bot/reasoning.rs:36` |
| 推理档按模型族映射 | GLM-4.5/4.6/5.0/5.1 → `thinking:{type:"enabled"}`；GLM-5.2 → effort high（无 medium）；GLM-5.3+ → effort high；gpt-5 → `reasoning_effort:"medium"`；Claude → `thinking.budget_tokens=4096`；**未知族（deepseek / qwen / kimi / gpt-4o / 自建网关…）不发字段**（防严格网关 400） | `src-tauri/src/bot/reasoning.rs` 模块头表与 `resolve()` |
| 当前操控模型 | 实机 `voiceModelId` = DeepSeek V4.1 Flash 1214（`deepseek-flash`，Anthropic 协议条目）；12-27 日志 `reasoning=none` | `docs/realmachine-voice-2026-12-27.md` §C/§E |
| 输出上限 | `MAX_TOKENS_DEFAULT = 16_384`；条目级 `max_tokens` 可覆盖（`resolve_max_tokens`）；Anthropic 思考预算 = `min(4096, max_tokens - 1024)` | `src-tauri/src/bot/constants.rs:40`、`src-tauri/src/bot/config/schema.rs:236-244`、`src-tauri/src/bot/reasoning.rs::anthropic_budget` |
| 超限续跑 | `stop_reason=max_tokens` 有自动续跑配额，不会静默截断 | `src-tauri/src/bot_model_loop/finalize.rs:28,103` |
| 延迟字段 | `vc.latency` 12 字段：`turn/session/status/endpoint_to_final_ms/final_to_bind_ms/prefetch/prefetch_age_ms/context_ms/turn_total_ms/stop_to_terminal_ms/partial_first_ms/partial_count` | `src-tauri/src/vc/latency.rs`（`LatencyRecord`） |
| `turn_total_ms` 起点 | `total_start = bind_at.or(final_at)`；`bind_at` 在 `begin_vc_turn`（上下文装配）之后才写，所以 `turn_total_ms` **不含**识别与上下文，**含**模型循环 + 工具执行 + 确认等待 + 落库收尾 | `src-tauri/src/vc/latency.rs::build_record`；`src-tauri/src/bot_chat.rs:283-290` → `voice::bind_tracked_turn` → `note_bind` |
| 实测 A（12-26 P1-2） | 「现在几点 + 问候」：端点→终稿 292ms + 绑定 3ms + 上下文 18ms + `turn_total` 4671ms ≈ **4.98s**（模型循环占 94%） | `docs/realmachine-voice-2026-12-26.md` P1-2 |
| 实测 B（12-26 P1-1 重说） | 「今天大概几点了…」：298 + 3 + 10 + 1585 ≈ **1.90s**（占 84%） | 同上 P1-1 |
| 实测 C（12-27 E-1/E-3） | 预取命中 8/10、`context_ms` 中位 14ms、`partial_first_ms` 中位 1242.5ms；空转回合 `turn_total` 1.4–1.8s（样本 1423–1825ms） | `docs/realmachine-voice-2026-12-27.md` E-1/E-3 |
| 输入体积 | 整屏截图 4.7MiB（>3MiB 单图上限）缩宽后仍让请求 `loop.msgs.over_budget chars=2109363`；语音上下文截图上限 `VC_SHOT_MAX_BYTES=1.5MiB`、最宽 1280；工具附图保留最近 2 条；工具面 20 件（桌面 16 + 4 辅助） | 12-27 报告 §截屏回合；`src-tauri/src/bot/constants.rs:347`；`src-tauri/src/bot_chat.rs:61`、`src-tauri/src/bot_chat/media.rs:171-193`、`src-tauri/src/bot_model_loop/core.rs:29`；`src-tauri/src/vc/scope.rs:11` |
| 视觉降级 | 两图探针 + 不能看图的模型自动降级为只用控件树文本 | `src-tauri/src/vc/model.rs` |
| 现状判断 | 本地段（识别 250–430ms / 绑定 3–20ms / 预取命中上下文 10–18ms / 临时字中位 ~1.24s 与执行并行）都已压得很小；**模型循环是唯一的大头，且是黑盒** | 上列实测 |

## 2. 目标、范围与红线

**目标**

- **G1（批 1）**：`vc.latency` 增加模型段字段，使「说完 → 首个动作 / 答复」能拆账到「上下文 / 模型首输出 / 模型总耗时 / 首个工具调用」。
- **G2（批 2）**：语音档默认关闭思考、输出有界：`AgentProfile::Voice` 下推理档固定 `off`；`max_tokens` 只收紧到 `VOICE_MAX_TOKENS`；聊天档零变化。
- **G3（批 3，条件触发）**：按批 1 实测压输入（整屏图先缩、附图保留条数、语音档截图预算），以数据为门槛，不做无证据的改动。

**非目标**

- 不接实时音视频接口（路线 B）；不改 `bot_model_loop` 的协议/SSE 解析/工具循环结构；不改确认/范围/预算/隐私闸；不改 `MAX_ROUNDS` / 工具数；不改聊天档 `reasoningEffort` 语义；不改 `prompts/voice.rs` 的规则（除 L2 证据要求补一条）。
- 不再追「首字压到多少毫秒」的目标值——**本文只做减法与度量**，目标值留给批 1 的实测数据。

**红线**

1. **聊天档零变化**：新延迟字段只在语音回合写；推理 `off` 与输出上限只对 `AgentProfile::Voice` 生效，L1 双向守卫（语音档生效 + 聊天档原样）。
2. **不注入未经证实的 provider 字段**：未知族模型（deepseek 等）在 `off` 下仍解析为 `ReasoningWire::None`（`bot/reasoning.rs` 现有口径）。要关服务端默认思考，必须有官方文档依据并加独立 match 臂 + 单测，否则不做。
3. **延迟记录仍不含敏感内容**：只记数值与枚举，不写转录文本、窗口标题、截图路径、界面内容（`vc.latency` 现口径）。
4. 字段增删必须同步 SPEC、追踪矩阵、验收卡（「12 字段」口径）与 `event-names`（见 §6.4）。
5. 采集失败不影响回合：计时钩子任何失败只当 0，不得让模型循环报错或变慢。

## 3. 目标数据流与埋点口径

```
PTT / 免提
  → 识别终稿 → mark_final → 绑定（note_bind，bind_at）
  → begin_vc_turn 装配上下文（context_ms；预取命中时极小）
  → bot_chat 入模型循环（bind_tracked_turn 之后 voice::active_voice_turn(session_id) 有值）
      ├─ 请求发出（request_round）→ 响应头（llm.response）
      ├─ 首个流内容事件（正文 delta / 思考 delta / 工具调用起始）→ model_first_ms（取回合内首次）
      ├─ 本轮读流结束 → 累加 model_ms（各轮请求段合计，含重试；不含工具执行 / 确认等待）
      ├─ 首个 tool.call → first_tool_ms（回合内首次；无则 0）
      └─ 每次请求轮 → llm_calls += 1
  → 回合结束 finish_turn → 写 vc.latency（12 字段 + 新字段）
```

| 字段（snake_case / TS camelCase） | 定义 | 起点 | 终点 | 缺省 |
|---|---|---|---|---|
| `model_first_ms` / `modelFirstMs` | 首个模型输出的等待耗时 | `bind_at`（无则 `final_at`） | 首个非 usage 的流内容事件 | 0（未产出任何输出即被停） |
| `model_ms` / `modelMs` | 回合内模型请求段累计耗时 | 每轮请求发出 | 该轮流读结束（重试轮一并计入） | 0 |
| `first_tool_ms` / `firstToolMs` | 首个工具调用的等待耗时 | `bind_at` | 首个 `tool.call` 发出 | 0（无工具调用） |
| `llm_calls` / `llmCalls` | 回合内实际模型请求轮数 | — | — | 0 |

- 口径不含工具执行与确认等待（那是用户/工具时间，不是模型往返）；`turn_total_ms` 保持现口径不变。
- 多轮回合只记首次 `model_first_ms` 与首次 `first_tool_ms`；`model_ms` 为累计。
- 把「首个内容事件」定义为三类任一：正文 delta、思考 delta、工具调用起始（思考型模型先吐思考块时也能计到首输出）。

## 4. 分批改动方案

### 4.1 批 1：模型段计时（只观测，不改行为）

- `src-tauri/src/vc/latency.rs`：`TurnTiming` 与 `LatencyRecord` 加 4 字段；新增 `note_model_first(turn_id, ms)`、`note_model_round(turn_id, ms)`、`note_first_tool(turn_id)`、`note_llm_call(turn_id)`（幂等/只首次）；`build_record` 缺省 0；`vc.latency` 审计 kv 追加 4 个字段；环形缓冲与 `RECENT_LATENCY_CAP=10` 不变；脱敏测试仍成立。
- `src-tauri/src/bot_model_loop/types.rs`：`ModelLoopDeps` 增加一个可选回调（缺省 `None`；测试直驱 core 传 `None`，不影响既有用例），在每轮请求开始 / 首个内容事件 / 流结束 / 首个工具调用时上报耗时或计数。
- `src-tauri/src/bot_model_loop/core.rs`：在请求前、首个流内容、流结束、工具派发处取时间戳并调回调（只在 `stream_round` 的消费路径上取点；不改重试/续写逻辑）。
- `src-tauri/src/bot_model_loop/shell.rs`：装配回调——用 `voice::active_voice_turn(session_id)`（`src-tauri/src/voice/mod.rs:1232`）确认是语音回合，把数据写进 `vc::latency`（按 turn_id）；非语音回合直接不记。
- 前端 `src/components/VoiceControl/voiceControlModel.ts`：`VcLatencyRecord` 类型与 `isVcLatencyRecord` 校验补 4 个 camelCase 字段（后端多字段不会让旧校验失败，但类型要同步；如诊断行要展示模型段，另加一行，不改现有 7 字段口径）。
- 测试：`vc::latency` 新增字段/缺省/幂等/无敏感内容用例；`bot_model_loop` 用桩回调断言首次内容/轮次/工具时点；`voice::` 既有延迟字段断言同步；前端校验与 reducer 不回归。
- 文档同步：见 §6.4。

### 4.2 批 2：语音档默认关思考 + 输出上限

- `src-tauri/src/bot_model_loop/shell.rs`（生效点唯一，`profile` 在 `:180` 处已解析）：
  - 推理档：`profile.is_voice()` 时 `effort = "off"`（压过调用方传值；聊天档原样用 `reasoning_override` → 默认 medium）。效果由 `llm.request` 审计的 `reasoning` kv 验证：GLM-4.6 → `thinking=disabled`、GLM-5.3+ → `none`、gpt-5 → `reasoning_effort=minimal`、Claude → `none`、未知族 → `none`（不变）。
  - 输出上限：`profile.is_voice()` 时 `inference.max_tokens = inference.max_tokens.min(VOICE_MAX_TOKENS)`（只收紧；条目显式低于上限时保留条目值）。Anthropic 的 `anthropic_budget` 用收紧后的 `max_tokens` 计算，自动跟着变小；`finish_reason=max_tokens` 续跑路径照旧。
- `src-tauri/src/bot/constants.rs`：新增 `VOICE_MAX_TOKENS`（建议 `2048`，见 §8），按惯例同步 `docs/agent-audit-sop-zcode.md` 常量表（`tests-audit/audit_sop_baseline.py` 双向对拍）。
- 前端 `useVcVoiceSend.ts:109` **不改**（保持 `reasoningEffort: null`，单一真相在语音档后端；避免两处逻辑）。
- 测试（L1）：
  - 语音会话 + GLM-4.6 / GLM-5.3 / gpt-5 / claude / deepseek 五种 `(provider, model)` 的 `resolve` 结果与预期 wire 一致（含记账「未知族仍 None」）；聊天档同参数下推理档仍按入参/默认 medium。
  - `max_tokens` 夹取：条目 4096 → 2048；条目 1024 → 1024；无条目 → min(DEFAULT, 2048) = 2048；聊天档不受影响。
  - 源码守卫：语音档 off 与 clamp 必须写在 `shell.rs` 且受 `profile.is_voice()` 门控（防未来重构把聊天档带下水）。
- 不做：不加「语音推理档」设置开关；不改模型库条目 schema。

### 4.3 批 3（条件触发）：输入瘦身

**触发门槛**（默认，可由用户改口）：批 1 的 6 个以上实机语音回合样本里，`(model_first_ms + 后续轮 model_ms)` 占 `endpoint_to_final + final_to_bind + context_ms + turn_total_ms` 的中位 ≥ 60%，**且**存在单请求图像字符 > 50 万（或 token 用量显示图像占大头）。

候选杠杆（逐项独立评估，每项单独提交；没有数据支撑不做）：

1. **整屏 `screenshot` 工具在语音档先缩后附**：现在整屏图可到 4.7MiB（>3MiB 上限，`bot_chat/media.rs:171-193` 缩宽到 ≤1280 后仍 ~211 万字符 base64）。语音档改为缩到 `VC_SHOT_MAX_BYTES`（1.5MiB）并适度降宽（如 1024），复用 `vc::context::scale_png_within_budget`。
2. **语音档循环内工具附图保留条数**：现 `MAX_LOOP_TOOL_IMAGE_MESSAGES = 2`（`bot_model_loop/core.rs:29`），语音档改 1（按 profile 取常量；聊天档仍 2）。
3. **语音上下文截图预算**：`vc/context.rs` 的 1280 宽 / 1.5MiB 是否再降一档（例如 1024 / 1MiB）——先看探针与动作后看图是否还能看清；需 L2 视觉核对抽查。
4. 树文本 150 行 / 6000 字符（`vc/context.rs`）与 20 件工具 schema **暂不动**（量级小、改动风险高）。

## 5. 改动文件与接口清单

| 文件 | 批次 | 改动 | 职责 |
|---|---|---|---|
| `src-tauri/src/vc/latency.rs` | 1 | 改 | 4 新字段、`note_*`、审计 kv、单测 |
| `src-tauri/src/bot_model_loop/types.rs` | 1 | 改 | `ModelLoopDeps` 可选耗时回调（缺省 None） |
| `src-tauri/src/bot_model_loop/core.rs` | 1 | 改 | 请求/首内容/流结束/首个工具的时间点采集与上报 |
| `src-tauri/src/bot_model_loop/shell.rs` | 1、2 | 改 | 回调接线（仅语音回合）；语音档 `effort=off`；语音档 `max_tokens` 夹取 |
| `src-tauri/src/bot/constants.rs` | 2 | 改 | 新增 `VOICE_MAX_TOKENS` |
| `docs/agent-audit-sop-zcode.md` | 2 | 改 | 常量表增行（与 constants.rs 对拍） |
| `src/components/VoiceControl/voiceControlModel.ts` | 1 | 改 | `VcLatencyRecord` 类型 + 校验补字段 |
| `src-tauri/src/vc/context.rs`、`src-tauri/src/bot_chat/media.rs` | 3（条件） | 改 | 语音档图像预算（仅触发时） |

接口约定（批 1）：回调只上报 `round_ms` / `first_output_ms` / `has_tool_call` 之类的纯数值与布尔，不带任何消息内容；`ModelLoopDeps` 的默认构造与新字段必须让既有单测测试直驱路径编译通过（用 `Default` 或 `..` 不现实时逐个补 `None`）。

## 6. 验收标准

### 6.1 自动化门禁

- `cargo fmt --check`、`cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings`。
- `cargo test --lib vc::`、`cargo test --lib bot_model_loop::`、`cargo test --lib voice::`（定向）；合并前 `bash scripts/test-fast.sh`；出包前 `bash scripts/test-all.sh`。
- `npx tsc --noEmit`、`npx oxlint src`、`npx vitest run src/components/VoiceControl`。
- `python3 -m pytest tests-audit -q`（重点：`audit_sop_baseline.py`、`audit_constants_single_source.py`、`audit_file_size.py`、`audit_module_map.py`、`audit_acceptance_matrix.py`）。

### 6.2 批 1 验收（L1）

1. `vc.latency` 记录含 4 个新字段；无回合数据时为 0；同一回合重复 `note_*` 不累加错（`llm_calls` 按轮加）。
2. 新字段不含转录文本 / 窗口标题 / 截图路径 / 界面内容（脱敏测试 + 实机抽查行）。
3. 环形缓冲仍 ≤10 条、重启清空不变（既有用例不回归）。
4. 聊天回合不写 `vc.latency`（`active_voice_turn` 为 None 直接跳过，L1 断言）。
5. 诊断行 7 字段口径不变（最近延迟条数仍为 `RECENT_LATENCY_CAP`）。

### 6.3 批 2 验收（L1）

1. 语音回合 → `resolve` 结果为 `off` 对应 wire（按 §4.2 的五族矩阵），聊天回合同入参不变。
2. 语音回合 `max_tokens` ≤ `VOICE_MAX_TOKENS`；条目更小时保留条目值；聊天档不受影响。
3. 常量 `VOICE_MAX_TOKENS` 出现在 `bot/constants.rs` 与 SOP 常量表且一致。

### 6.4 实机验收（macOS，批 1 + 批 2 一起跑一轮，约 15 分钟）

- 前置：设置 → 语音操控：开关已开、界面自动化已开、三份模型就绪、热键已注册；记录当前 `voiceModelId` 与模型条目 `max_tokens`（无则默认）。
- 步骤：对同一窗口说 6 句以上短指令（3 句空转问答如「现在几点」「今天星期几」「你好」+ 3 句带工具动作如「往下滚五行」「切回备忘录」「在备忘录里新建一条」；不点确认时只记到确认卡前的数据也可）。
- 读取：每轮 `vc.latency` 的 4 个新字段 + `turn_total_ms` + `context_ms` + `endpoint_to_final_ms`；`llm.request` 行的 `reasoning=` 值；`llm.response`/`loop.msgs.over_budget` 是否有图。
- 记录：至少在报告里给出逐轮表与 `model_first_ms` / `model_ms` 的中位数；与 12-26/27 的基线（空转回合 `turn_total` 1.4–1.8s）对照，**不预承诺改进数值**；如实写明所用模型族是否受 `off` 影响（deepseek 族预期 `reasoning=none` 不变）。
- Windows：不要求实机，如实声明未验证。

### 6.5 文档同步（真正改代码的批次内完成）

- `SPEC.md`：6-155 条目（语音鼠标抢占、本地停止词与延迟诊断）里「延迟埋点 12 字段」的表述改为新字段数并列出新字段；若批 2 改动了语音档默认推理档，在同条或新条目写明（编号按落地时位置推导为准）。
- `docs/acceptance/matrix.csv`：6-155 行判据同步；`docs/acceptance/cards-09-voice.md` ACC-P-49 的「延迟埋点 12 字段齐全」判据与缺口补验同步。
- `docs/acceptance/event-names.md`：`vc.latency` 行字段说明更新（如该行含字段清单）。
- `docs/agent-audit-sop-zcode.md`：批 2 新常量入表（`audit_sop_baseline`）。
- `docs/rust-bot-architecture.md`：涉及的 `.rs` 行数与职责描述（`audit_module_map`）。
- `docs/TOOL-EXECUTION-FACT-SHEET-2026-10-30.md`：如批 3 动到截图/附图口径再同步；批 1/2 不动工具闸序。
- `DEVLOG.md`：只写「为什么换方向」（例：为什么语音档默认关思考）；`docs/VOICE-CONTROL-A-PLUS-PHASE1-2026-12-26.md` §9 批次进度或本文件 §9 回填状态。
- 台账 `docs/OUTSTANDING-LEDGER-2026-11-21.md`：实施中发现的新缺陷/未闭环项按规矩记 §二（带证据的闭环挪 §三）。

## 7. 风险与对策

| 风险 | 对策 |
|---|---|
| 关思考后动作选择变差（选错控件 / 多轮试错） | 批 2 后跑 3~6 个 L2 实操（ui_inspect → ui_click 或 ui_batch）；明显变差时把语音档 effort 改 `low` 并记录证据（一处改动）；聊天档不受影响 |
| 当前 `deepseek-flash` 是未知族，`off` 不产生字段变化，服务端默认思考关不掉 | 文档与实机报告如实写明「对未知族无效」；如需真正关闭，凭 DeepSeek 官方/网关文档确认其支持 `thinking:{type:"disabled"}` 或 `reasoning_effort` 后，在 `bot/reasoning.rs` 加一个**有文档依据的** match 臂 + 单测；不猜字段 |
| `max_tokens` 夹太紧把工具调用 JSON 或回答截断 | 上限 2048 只收紧；`finalize.rs` 已有 `max_tokens` 续跑；L1 测截断路径；如语音档出现多步 `ui_batch` 参数超限，上调常量并记证据 |
| 新回调在模型循环热路径引入开销或锁竞争 | 回调只做时间戳收集（`Instant`），写 `vc::latency` 走现有 per-turn 锁、无 IO；锁内不做别的事；失败静默 0 不影响循环 |
| 改 `vc.latency` 字段数牵动 SPEC/矩阵/验收卡「12 字段」口径被门禁拦 | §6.5 同批同步；先跑 `tests-audit` 再提交 |
| 批 3 用错药（模型慢其实是网络/网关/超时重试） | 批 1 数据先看 `llm_calls` 与 `model_ms`：`llm_calls` 明显 > 轮数说明是重试/超时；单轮 `model_ms` 高再看输入体积；两者都不高说明是前端/收尾 |
| 路线 B 被顺带启动（超出本文范围） | 只有批 1 实机证明模型往返占比 ≥60% 且 off/clamp 之后仍高，才另立评估接实时音视频接口（会改隐私口径，需单独决定） |

## 8. 已确认口径与默认参数

- 字段名：`model_first_ms` / `model_ms` / `first_tool_ms` / `llm_calls`（前端 `modelFirstMs` / `modelMs` / `firstToolMs` / `llmCalls`）。
- 语音档推理档：固定 `off`（`shell.rs` 单点，`profile.is_voice()` 门控），**不加设置开关**；若后续要可配，另开条目。
- `VOICE_MAX_TOKENS = 2048`（只收紧；同步 SOP 常量表）；聊天档不受影响。
- 批 3 触发门槛（默认）：≥6 个实机语音回合里模型段中位占比 ≥60%，且有单请求图像字符 > 50 万；未触发则批 3 不做。实施口径：用户明确指示直接实施批 3，候选 1~2 已按此落地，候选 1 同样待实机 L2 抽查确认 1024 下屏幕文字与整屏落点仍可读；候选 3 仍需实机截图 L2 视觉可读性抽查后才能决定，候选 4 暂不动。
- 批 1 只观测不改行为；批 1 完成前不启动批 2 的实机对比；批 2 完成前不做批 3。
- 不改聊天档、不加新依赖、不接实时音视频接口、不放宽任何闸。

## 9. 批次进度

| 批次 | 状态 | 证据/说明 |
|---|---|---|
| 批 1 模型段计时 | 已实施（L1 通过，实机待跑） | 2026-12-31：`vc.latency` 扩为 16 字段（新增 `model_first_ms` / `model_ms` / `first_tool_ms` / `llm_calls`），`ModelLoopDeps.model_timing` 增 `ModelTimingEvent` 回调并仅在活动语音回合接线（`shell.rs::voice_timing_for`）；实现口径：四个 `note_*` 只收 `turn_id`，在 latency 内以 `bind_at.or(final_at)` 为基准对 `Instant::now()` 计时、首输出/首工具取首次、`llm_calls` 按请求轮累加。L1 证据：`vc::latency` 7 例、`vc::` 107 passed、`bot_model_loop::` 201 passed、shell 语音回调守卫 3 例、`llm_integration` 模型段时序 2 例（工具轮+收尾轮 7 事件、空失败流重试配对）、`voice::` 196 passed / 2 ignored、前端 VoiceControl 14 文件 193 例与改动 4 文件 108 例、`cargo fmt --check`、`cargo clippy --all-targets -- -D warnings`、`npx tsc --noEmit`、`npx oxlint src`、`tests-audit`；实机待按 §6.4 跑（报告待写） |
| 批 2 语音档 off + 输出上限 | 已实施（L1 通过，实机待跑） | 2026-12-31：`bot/constants.rs` 新增 `VOICE_MAX_TOKENS = 2048` 并入审计 SOP 常量表（对拍通过）；`shell.rs` 语音档 `resolve_effort_level` 固定 `off`（压过调用方覆盖）、`resolve_profile_max_tokens` 只收紧（条目更小保留；Anthropic 请求体与思考预算按收紧值；OpenAI 协议沿用既有不发 max_tokens）；聊天档零变化。L1 证据：`bot_model_loop::` 207 passed（含 shell 语音档 5 例：五族 off wire、覆盖忽略与聊天缺省 medium、聊天档 wire 不变、max_tokens 只收紧、源码守卫；sse 空流不补报首输出 1 例）、`audit_sop_baseline` 通过、`vc::` 107 passed、`voice::` 196 passed / 2 ignored、`cargo fmt --check`、`cargo clippy --all-targets -- -D warnings`、`npx tsc --noEmit`、`npx oxlint src`、`tests-audit`；实机待按 §6.4 与批 1 一起跑（报告待写） |
| 批 3 输入瘦身 | 候选 1~2 已实施（L1 通过，实机待跑）；候选 3 未做；候选 4 暂不动 | 用户明确指示在缺 §6.4 实机数据下做批 3。候选 1：`bot_chat/media.rs` 新增 `voice_tool_image_part_from_file`（语音档 `screenshot` 工具落盘图无论原图大小统一经 `scale_png_within_budget` 缩到最宽 1024、PNG ≤`VC_SHOT_MAX_BYTES`=1.5MiB 再附，原图仍落盘；聊天档仍走 `tool_image_part_from_file` 原口径），`core.rs` 按 `AgentProfile::for_session(stop.session_id()).is_voice()` 且 `name == "screenshot"` 门控。候选 2：`core.rs` 新增 `VOICE_MAX_LOOP_TOOL_IMAGE_MESSAGES=1` 与 `tool_image_keep_for(profile)`（语音档保留最近 1 条、聊天档 2 条），裁剪调用点按 `AgentProfile::for_session(stop.session_id())` 取 profile。L1 证据：`bot_chat::image_attach_tests` 8 例（含 1400 宽两档对照与超 3MiB 图）、`bot_model_loop::` 211 passed（含 `tool_window` 15 例：编码分支、语音档附图保留 1 条与源码守卫）、`vc::` 107 passed、`voice::` 196 passed / 2 ignored、`cargo fmt --check`、`cargo clippy --all-targets -- -D warnings`、`npx tsc --noEmit`、`npx oxlint src`、`tests-audit`；实机待跑（按 ACC-P-49 步骤 8~9 复验；候选 1 同样待实机 L2 抽查确认 1024 下屏幕文字与整屏落点仍可读）。候选 3 未做（`vc/context.rs` 1280/1.5MiB 降档需实机截图 L2 视觉可读性核对，缺 §6.4 图像证据）；候选 4 按方案暂不动。 |
