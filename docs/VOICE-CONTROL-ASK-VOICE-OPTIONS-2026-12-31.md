# 语音作答提问卡（a/b/c 选项分类 + 语音选择）方案（2026-12-31）

> 状态：**已实施（批 1 ~ 批 4，2026-12-31，已合入 `8bc7b722`）**——§8 口径按全部默认值确认并落地；L1 已过、L2 实机待验（见 §9 与 ACC-P-50）。
> 依据：用户 2026-12-31 提出「语音模块中遇到弹窗 ask_user 选择时，可以用语音选择吗？选项加 a/b/c 分类，帮我先写个方案」。现状盘点与代码事实见 §1。代码基线 `2faef58b`（2026-12-29；实施与本文一并于 `8bc7b722` 提交）。
> 一句话：**给提问卡选项按顺序加 A/B/C/D 字母徽标（由下标派生，不改协议），让语音回合里的在途 `ask_user` 提问可以直接用整句语音选字母 / 说序号 / 说选项原文 / 说「按假设继续」；「取消/停止」仍是停轮出口，听不清不乱提交**——点选、自由输入、普通聊天会话与所有安全闸一律不动。
> 关联：同日 `docs/VOICE-CONTROL-ROUNDTRIP-OPT-2026-12-31.md`（模型往返优化）；`docs/VOICE-CONTROL-DESIGN-2026-12-23.md` §4.8（浮窗提问卡）；`docs/VOICE-CONTROL-DEVPLAN-2026-12-24.md` §8；`docs/VOICE-CONTROL-A-PLUS-PHASE1-2026-12-26.md` §8 口径 15（现行「提问卡显示时开口 = 取消提问」将由本文修订）。

## 0. 新任务开工须知

1. 开工先 `git status --short`；工作区若有未提交改动，不要回退/覆盖。先读 `AGENTS.md`、本文、`docs/VOICE-CONTROL-DESIGN-2026-12-23.md` §4.8、`docs/VOICE-CONTROL-A-PLUS-PHASE1-2026-12-26.md` §8 口径 15/19。遵守硬性禁令：注释不带工单号/日期/拍板字样、不留死代码、不吞错、不用 `unwrap()`/`expect()` 绕错、不用 `as any`、文件 ≤1500 行。
2. **行数红线先看**：`voice/mod.rs` 已 **1480 行**、`bot_slash.rs` 1472 行、`VcPill.tsx` 1261 行、`voice/session.rs` 1098 行。新逻辑全部放进新子模块 `src-tauri/src/voice/ask.rs`；`voice/mod.rs` 只加 `mod ask;` 与几行接线（净增 ≤15 行），`bot_slash.rs` **不动**。
3. 按批 1 → 批 2 → 批 3 → 批 4 顺序；批 1（纯前端字母与提示）不改行为，可独立提交；批 2/3 必须 `voice/ask.rs` 单测全绿再接 PTT / 免提；批 4 是否做由 §8 确认。
4. 不新增 Cargo / npm 依赖；不改 `ask_user` schema、不改 `bot-ask` / `bot-ask-resolved` 载荷字段、不改 `ask_respond` / `elicit_respond` 对外命令签名；不放宽确认底线 / 范围闸 / 预算 / 遮蔽名单；不写信任名单；答案原文不进审计、日志、延迟记录。
5. 一个逻辑变更一个 commit；行为变更先写失败测试再改实现；每批完成跑 §6.1 门禁并同步 §6.7 文档。
6. **实施记录（2026-12-31）**：批 1 ~ 批 4 已完成；实测行数 `voice/mod.rs` 1491、`voice/ask.rs` 526、`voice/ask_tests.rs` 732、`voice/session.rs` 1125、`voice/session_tests.rs` 817、`voice/tests.rs` 1092；`VcPill.test.tsx` 拆出 `VcPillAskVoice.test.tsx`（1473 + 144 行）保持 1500 行上限内。

## 1. 现状基线（2026-12-31 工作区核对）

| 事项 | 事实 | 位置 |
|---|---|---|
| ask_user 协议 | 选项 `options` ≤4 个、每个 ≤40 字（服务端 `parse_ask_args` 过滤空项并 `take(4)` / 截断 40 字），可点选也可自由回答；`assumption` 必填；`question` ≤200 字 | `src-tauri/src/bot/registry/schemas.rs:329-334`；`src-tauri/src/ask_engine.rs:307-319` |
| `bot-ask` 载荷 | `{questionId, question, why, options, assumption}`；MCP 输入请求额外带 `source:"mcp_elicit"` | `src-tauri/src/ask_engine.rs:174-182`；`src-tauri/src/bot/mcp/elicit.rs:181-193` |
| `bot-ask-resolved` 载荷 | `{questionId, action ∈ answer/assume/dismiss/expired, answer?}`（answer 仅 answer 动作带） | `src-tauri/src/ask_engine.rs:186-192, 564-582` |
| ask 应答内核 | `ask_respond` 命令校验 action/qid → `spawn_blocking` → `lock_db_write` + `respond_core`（resolve 通知、answer 非空校验、assume/dismiss 回假设文案；通知不存在幂等 `Ok(None)`）→ 唤醒 `question_waiters` oneshot → 审计 `ask_answered` → `emit_changed` | `src-tauri/src/ask_engine.rs:38-146` |
| ask 等待 | `wait_ask_reply` 500ms 薄片轮询，`WaitOutcome::Answered/Expired`；本轮起 `user_wait_started()` 暂停鼠标抢占 | `src-tauri/src/ask_engine.rs:348-383`（守卫 `:365`）；`src-tauri/src/vc/override.rs:53` |
| ask 发射与终态 | `engine_ask_user` 先注册 waiter、落通知队列、`emit_recorded("bot-ask")`（:553-558）→ 等待 → 摘 waiter → 发 `bot-ask-resolved`（Answered :564-575 / Expired :576-582）；超时 24h（`:151`）；预算 `ASK_BUDGET_DEFAULT=3`（`bot/constants.rs:243`） | `src-tauri/src/ask_engine.rs:390-592` |
| MCP elicitation | 单字段 form（string/number/integer/boolean/enum 单选）；枚举/布尔选项 ≤4（`ELICIT_OPTIONS_MAX=29`）；boolean 固定 `["允许","不允许"]`；emit `bot-ask`（带 `source:"mcp_elicit"`）→ 60s 等待环（每 500ms 查 `is_session_stopped`）→ `elicit_respond(qid, text)`，空文本 = 拒绝（`dismiss`）；应答值不进审计/日志（`[MCP 应答，值不落日志]`） | `src-tauri/src/bot/mcp/elicit.rs:29, 84-89, 145-149, 164-170, 181-293, 398-416` |
| 浮窗提问卡 | `AskPanel` 展示题干/why/假设 + 选项按钮（`ChevronRight` + 文本，**无字母**，点击即 `onRespond(ask,"answer",opt)`）；无选项提示去主窗口；`stopping` 时禁用；`VcPillWindow` 路由：`mcp_elicit` → `elicit_respond`，普通 → `respondTaskQuestion` | `src/components/VoiceControl/VcPill.tsx:354-530`；`src/components/VoiceControl/VcPillWindow.tsx:64-78` |
| 主窗/通知页提问卡 | `AskAnswerFields` 单选行（`RadioDot` + 文本，**无字母**）+ 「自定义回答」输入；被聊天 `AskCard` 与通知中心共用 | `src/components/AskAnswerFields.tsx:48-110`；`src/components/ChatPanel/AskCard.tsx:138`；`src/components/NotificationsPage/NotificationsPage.tsx:254` |
| 浮窗提问投影 | `VcPillAsk` 类型（含 `source`、`resolved`）；`ask_asked` 仅 `phase==="working"` 且同 session 记录（同 qid 幂等、新问替换旧卡）；`ask_resolved` 按 qid 并入；`fresh()` 清空 `ask` | `src/components/VoiceControl/vcPillReducer.ts:37-46, 309-315, 856-891` |
| 确认卡语音先例（VC-24） | `confirmVoicePhase` 字段 + `clearConfirmVoice`；`vc_phase` 在 `working+confirm` 时 recording/finalizing 不冲卡只置阶段、idle/cancelled/error 只清提示；`partial` 在 `confirmVoicePhase==="recording"` 时接收；`ConfirmPanel` 显示「正在听你答复…」/「正在识别答复…」+ 5 柱电平 + 临时字；卡底常驻提示「也可语音说『确认』或『取消』直接答复」 | `src/components/VoiceControl/vcPillReducer.ts:92, 317-333, 431-487, 567-593`；`src/components/VoiceControl/VcPill.tsx:563-745`（提示 `:680-685`，语音状态 `:686-735`）；传参 `:1074-1090` |
| 语音确认后端先例 | PTT 按下若在途回合挂语音待确认卡 → 转 `Record`（不停轮）；PTT 终稿先 `resolve_voice_confirm(app, &transcript, true)`（不明确按拒绝兜底并消费本句）→ 再停止词 → 派发；免提终稿 `resolve_voice_confirm(..., false)`：`Answered` 消费、`Unclear` 先按拒绝兜底再 `on_barge_in` 打断旧轮、继续停止词/派发；`on_barge_in` 遇待确认卡早退不打断；解析 `parse_voice_confirm_reply` 经 `normalize_transcript` 后整句白名单精确匹配 | `src-tauri/src/voice/mod.rs:688-695, 966-979`；`src-tauri/src/voice/session.rs:430-450, 700-832, 829-843` |
| 本地停止词 | 归一后整句精确匹配 `停/停下/停止/取消/算了/别动了`；有已绑定在途回合（或开口打断语境）才拦截 → 停轮并审计 `vc.stop_word` | `src-tauri/src/vc/fastpath.rs:82-121`；`src-tauri/src/voice/session.rs:470-...` |
| 转录归一 | `normalize_transcript`：小写、去首尾标点空白、循环剥客套前后缀（请/帮我/给我/麻烦/谢谢/好吗/麻烦你了/吧/一下…）、折空白 | `src-tauri/src/vc/fastpath.rs:70-112` |
| 语音回合围栏 | `VoiceTurnFence` 在语音回合执行期间把 `session_id → turn_id` 写 `VOICE_TURNS`，`active_voice_turn(session_id)` 查询、Drop 清；`tracked_turn_session()` 取在途登记绑定的会话 | `src-tauri/src/voice/mod.rs:1195-1237, 1250-1257` |
| 停止判定 | `bot_slash::is_session_stopped(app, session_id)` 查停止登记表（免提/ask/elicit 等待环都用它） | `src-tauri/src/bot_slash.rs:664-676` |
| **现行口径（将被本文修订）** | 「确认卡 / 提问卡显示时：鼠标仍可点选；开口说话 = 打断旧轮（确认按拒绝、提问取消）」；ACC-P-48 步骤 5 写「提问卡显示时开口说话：确认提问被取消（`bot-ask-resolved expired`）且不被当作已回答」 | `docs/VOICE-CONTROL-A-PLUS-PHASE1-2026-12-26.md:188, 199, 347, 395`；`docs/acceptance/cards-09-voice.md:282`；`SPEC.md` 6-154 同口径 |
| 验收对拍 | `audit_acceptance_matrix.py` 要求 SPEC 功能条目 ↔ `matrix.csv` ↔ `cards-*.md` 三方逐条一致；`audit_module_map.py` 要求每个 `.rs` 出现在 `docs/rust-bot-architecture.md`；`audit_doc_claims.py` 要求卡里写的事件名在源码存在；当前 SPEC 末条 6-155、卡末号 ACC-P-49 | `tests-audit/audit_acceptance_matrix.py`、`audit_module_map.py`、`audit_doc_claims.py`；`docs/acceptance/matrix.csv:156`；`docs/acceptance/event-names.md:287-314` |
| 现有语音守卫测试 | 源码字符串守卫钉住 PTT 按下确认特判、PTT 终稿确认解析、免提确认解析、`vc.confirm_voice`、`on_barge_in` 的确认早退（切分锚点 `pub(crate) fn on_barge_in` 与 `/// 免提取消当前句`） | `src-tauri/src/voice/tests.rs:663-698` |
| 关键文件行数 | `voice/mod.rs` 1480、`voice/session.rs` 1098、`ask_engine.rs` 930、`elicit.rs` 631、`vc/fastpath.rs` 977、`vcPillReducer.ts` 982、`VcPill.tsx` 1261、`AskAnswerFields.tsx` 111、`bot_slash.rs` 1472 | `wc -l`（2026-12-31） |

## 2. 目标、范围与红线

**目标**

- **G1（批 1）**：提问卡选项字母分类——浮窗 `AskPanel`、主窗 `AskCard`、通知页问题卡（共用 `AskAnswerFields`）的选项按顺序显示 `A/B/C/D` 徽标（最多 4 个），并在浮窗卡面给出语音作答提示；不改任何后端协议与行为。
- **G2（批 2）**：按住说话（PTT）语音作答 `ask_user`——待答提问期间按住热键 = 语音作答（不再立刻停轮）；整句解析为「选项（字母 / 序号 / 选项原文）」「按假设继续」「不明确」；提交走与点选同一后端内核（同一 `bot-ask-resolved`、同一 `ask_answered` 审计、同一工具回执）。
- **G3（批 3）**：免提语音作答 `ask_user`——待答提问期间开口先不打断；终稿命中选项/假设则作答且旧轮继续；听不清或说新指令才回到原「打断旧轮 → 提问过期 → 新指令」路径。
- **G4（批 4，条件）**：MCP 输入请求（`source:"mcp_elicit"`）复用同一语音作答链路（选项字母/序号/原文；“忽略” = 空串拒绝）。
- **G5**：可观测与守卫：新增审计 `vc.ask_voice`（只记结构字段，无答案/问题/转录原文），更新既有源码守卫与 L1 用例，同步规格与验收卡。

**非目标**

- 不改 `ask_user` 的选项数与字数上限、`assumption` 语义、24h 超时、预算 3 次；不改 `bot-ask` / `bot-ask-resolved` 载荷字段（字母由前端按 index 派生，旧会话回放同样生效）；不改 `ask_respond` / `elicit_respond` 对外命令签名与权限。
- **不做语音自由文本作答**（默认口径，§8 第 3 条）：无选项提问与自定义回答仍走主窗口，或语音说「按假设继续 / 忽略」；未来要语音自由作答另开条目。
- 不改点选、键盘输入、通知中心、主窗交互、免提热键/停止/静置/截断语义、本地停止词白名单、鼠标抢占门控、确认底线、范围闸、预算、遮蔽名单；不改普通聊天会话的提问行为。
- 不新增 Tauri 命令或广播事件（仅新增审计事件 `vc.ask_voice`）；不改确认卡语音白名单。

**红线**

1. **只认本语音回合的提问**：提问发起时必须存在在途语音回合（`voice::active_voice_turn(session_id)` 有值）才登记为「可语音作答」；作答时三重校验「`tracked_turn_session()` = 登记会话」「`active_voice_turn` 仍等于登记 turn_id」「会话未停止（`!is_session_stopped`）」。任一不符不提交（`None` / `Stale`）；普通聊天、任务卡、子 agent 的提问行为零变化。
2. **迟答不落地、不误派发**：提问终态后（已答/超时/停止/换轮）到达的语音终稿不得再提交；若本句是「因待答提问才开录/开口」的作答句（§3.4 作答意图标记），提问在识别期间失效时也**丢弃本句**（`Stale`），不得把「A」当成新指令派发；登记按 qid 幂等注销。
3. **不泄漏答案**：`vc.ask_voice` 只记 qid 前缀、source、action、matched、index（0-based ≤3）与 reason；不写选项原文、假设原文、问题原文、转录；`elicit` 应答值仍只在内存中转、不进审计/日志（沿用 SPEC 6-124 口径与回声脱敏）。
4. **停止优先、不误提交**：终端顺序固定 `确认卡 → 本地停止词 → 提问解析 → 新回合`；停止词（停/停下/停止/取消/算了/别动了）仍然停轮并让提问过期（不是「忽略/按假设」）；不明确（含越界字母/序号）绝不按文本提交。
5. **不把无关话当回答**：PTT「不明确」保留提问不提交（卡面提示可重说）；免提「不明确」按现行口径强制打断 + 旧轮停止 + 提问过期 + 本句作新指令派发（原行为不回退）。
6. 不改确认卡语音白名单与确认底线、不写信任名单、不新增依赖、不放宽任何闸。

## 3. 交互与匹配设计

### 3.0 改前 / 改后行为对照

| 场景 | 现在 | 本文实施后 |
|---|---|---|
| PTT 按下（在途回合，无卡） | `Stop` 停轮 | 不变 |
| PTT 按下（在途回合挂待确认卡） | `Record` 语音确认 | 不变 |
| PTT 按下（在途回合挂待答提问卡） | `Stop` 停轮，提问随后 `expired` | 改为 `Record` 语音作答；说「停/取消/…」仍先停轮 |
| PTT 作答终稿不明确 | （原流程本不会进入录音） | 丢弃本句、**保留提问**不提交；卡面可重说/点选 |
| 免提开口（挂待答提问卡） | 立即打断旧轮、提问 `expired`、本句派发为新指令 | 先不打断；终稿命中选项/假设 → 作答（旧轮继续、不建新回合）；不明确 → 强制打断 + 提问 `expired` + 本句作新指令 |
| 免提说停止词（挂待答提问卡） | 停轮 + 提问过期 | 不变（停止词在提问解析之前） |
| 点选 / 主窗 / 通知页 / 确认卡语音 | 现有行为 | 不变（仅选项前多一个字母徽标） |
| 普通聊天 `ask_user` | 现有行为 | 不变（仅选项前多一个字母徽标） |

### 3.1 选项字母分类（显示层，批 1）

- 规则：`label = "ABCD"[index]`（0-based，仅 `options.length > 0`，最多 4 个；`ask_user` schema 与 `elicit` 已各限 4，前端多余索引不加徽标）。**字母不改协议**：`bot-ask` / 通知 payload 原样，回放旧会话同渲染。
- 浮窗 `VcPill.tsx::AskPanel`（`:461-490`）：选项按钮左侧由单个 `ChevronRight` 改为「字母徽标 + 文本」或「徽标替换箭头」（徽标约 18×18、圆角、`nm-inset` 或描边风格、`aria-hidden` 图标位 + 可见字母）；按钮可见文本含字母 → 读屏自然读「A 选项文本」。已答 `ResolvedAskRow` 不变。
- 主窗 `AskCard` 与通知页问题卡共用 `AskAnswerFields`（`AskAnswerFields.tsx:65-81`）：单选行 `RadioDot` 后加同样的字母徽标，`aria-label={`选项 ${label}：${opt}`}`；「其他回答」输入行不变。改动一处三处生效。
- 语音提示行（对齐 `ConfirmPanel` 的 10px 提示行 `VcPill.tsx:680-685`）：浮窗 `AskPanel` 有选项时显示「可直接说：A / B / C / D，也可说选项内容；说「按假设继续」跳过；说「取消」停止」；无选项时显示「可说「按假设继续」或「忽略」；自由回答请点「在主窗口查看」」；`source === "mcp_elicit"` 时把「按假设继续」替换为「忽略」。提示放在题目滚动区末尾或选项区下方，**不撑破 420×420 窗口**（验收按 DEVPLAN §8 同法测高度，见 §6.2）。
- 通知中心列表、系统通知、`ui_type` 等其它表面不在本方案内。

### 3.2 可语音作答的提问与登记（后端，新模块 `voice/ask.rs`）

新文件 `src-tauri/src/voice/ask.rs`（`voice/mod.rs` 加 `mod ask;`），沿用 `elicit::waiters()` 的进程级 `OnceLock<Mutex<HashMap<…>>>` 模式：

```rust
pub(crate) enum VoiceAskSource { User, Elicit }

struct PendingVoiceAsk {
    question_id: String,
    session_id: String,
    voice_turn_id: String,     // 登记时的 active_voice_turn 值（活体校验用）
    source: VoiceAskSource,
    options: Vec<String>,      // 原始选项文本（不含字母；字母由索引派生）
}

/// 登记回答用的守卫：Drop 时按 qid 幂等注销（覆盖正常结束/早退/取消/panic 展开）
pub(crate) struct PendingAskGuard(Option<String>);

/// 仅当 session 存在在途语音回合（active_voice_turn 有值）才登记；否则 no-op 守卫
pub(crate) fn register<R: Runtime>(
    session_id: &str, qid: &str, source: VoiceAskSource, options: &[String],
) -> PendingAskGuard;

/// 该会话当前是否有待答语音提问（免登录/无 AppHandle；PTT 按下与 on_barge_in 用）
pub(crate) fn has_pending_for_session(session_id: &str) -> bool;

/// 作答意图标记（见 §3.4「Stale 与作答意图」）：按 session 记 90s TTL
pub(crate) fn arm_answer_intent(session_id: &str);
```

- 登记点 1（`ask_engine.rs::engine_ask_user`）：在 `emit_recorded(app, session_id, "bot-ask", …)`（`:553-558`）**之前**（waiter 与通知写入均已成功、预算已扣、无可早退路径之后）：
  `let _ask_guard = crate::voice::ask::register(sid, &qid, VoiceAskSource::User, &parsed.options);`
  守卫活到函数结束（等待完成/取消均 Drop 清表）。`parsed.options` 为本次原始选项（已由 `parse_ask_args` 校验）。
- 登记点 2（批 4，`bot/mcp/elicit.rs::handle_elicitation`）：在 emit `bot-ask`（`:181`）前
  `let _ask_guard = crate::voice::ask::register(&session_id, &qid, VoiceAskSource::Elicit, &options);`（`session_id` 由 `active_calls` 在 `:84-89` 取得）。
- **不在 `bot_stop_for_voice` 里直接清表**：停止后引擎等待环 ≤500ms 自行退出并由守卫清表；停止窗口内若先清表，语音终稿会回落成「派发新回合」。窗口内查询由 `is_session_stopped` 判为 `Stale` 丢弃（红线 2）。`bot_slash.rs`（1472 行）不动。
- 不新增 `bot/constants.rs` 常量（阈值/白名单放 `voice/ask.rs` 模块私有 `const`，避免 SOP 常量表联动；如后续放进 constants.rs 再按门禁同步 SOP）。

### 3.3 语音解析（纯函数，`voice/ask.rs`）

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum VoiceAskMatchKind { Label, Ordinal, Text, Assume }

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum VoiceAskMatch {
    Option { index: usize, kind: VoiceAskMatchKind },
    Assume,
    Unclear { reason: &'static str }, // "empty" | "no_match" | "out_of_range"
}

pub(crate) fn parse_voice_ask_reply(input: &str, options: &[String]) -> VoiceAskMatch
```

归一与匹配顺序（确定性，单测锚点）：

1. `let base = crate::vc::fastpath::normalize_transcript(input);`（小写、去首尾标点、剥客套前后缀、折空白，`vc/fastpath.rs:82-112`）；`base.is_empty()` → `Unclear{empty}`。
2. **假设短语**（对 `base` 整句精确匹配，`|` 白名单）：
   `按假设继续|按假设|按你的假设继续|按你的假设|按你假设|跳过|跳过这题|跳过吧|不回答|不答|忽略|忽略这题|你决定|你来定|你看着办|随便|默认|按默认|用默认|assume|skip|ignore`
   → `Assume`。注：`不用了/算了/取消` **不列入**（`取消/算了` 已被调用方的本地停止词先处理；`不用了` 与确认拒绝语义混淆）。
3. **剥离作答专用前后缀**（循环，长的在前）：前缀 `我选|我要|就选|那就|选择|选项|回答|答案|选|就|要|用`；后缀 `这一项|选项|那个|这个|项`（仅在剥后非空且剩余部分能匹配后续规则时生效，防把选项原文本身吃掉）。得 `s`。
4. **字母**：`s` 恰为单字符 `a|b|c|d`（小写化后）→ `idx = c - 'a'`；`idx < options.len()` → `Option{idx, Label}`，否则 `Unclear{out_of_range}`（如 3 个选项说 D）。
5. **序号**：精确匹配（`s` 或剥前缀后的串）：
   - 0：`第一个|第1个|第一个选项|第一项|第1项|第一|第1|1|一|选项一`
   - 1：`第二个|第2个|第二个选项|第二项|第2项|第二|第2|2|二|选项二`
   - 2：`第三个|第3个|第三个选项|第三项|第3项|第三|第3|3|三|选项三`
   - 3：`第四个|第4个|第四个选项|第四项|第4项|第四|第4|4|四|选项四`
   命中序号 `idx < options.len()` → `Option{idx, Ordinal}`，越界 → `Unclear{out_of_range}`。
6. **选项原文**：逐个 `normalize_transcript(option)` 先与 `base`、再与剥前后缀后的 `stripped` 精确相等 → `Option{idx, Text}`（重复文本取第一个；不做子串/前缀匹配）。
7. 其余 → `Unclear{no_match}`。

优先级 `Assume → Label → Ordinal → Text → Unclear`。样例表（全部进单测）：

| 输入 | 选项 | 结果 |
|---|---|---|
| 「A」「a」「选 a」「选A吧」「A 选项」 | 任意 ≥1 | `Option{0, Label}` |
| 「第二个」「第2个」「二」「选第二个」「第二项」 | 任意 ≥2 | `Option{1, Ordinal}` |
| 「允许」「选允许」 | `["允许","不允许"]` | `Option{0, Text}` |
| 「按假设继续」「跳过」「忽略」「你决定」「默认」 | 任意 | `Assume` |
| 「D」 | 3 个选项 | `Unclear{out_of_range}` |
| 「第五个」 | 4 个选项 | `Unclear{out_of_range}` |
| 「打开备忘录」「现在几点」 | 任意 | `Unclear{no_match}` |
| 空串 / 纯标点 | 任意 | `Unclear{empty}` |
| 「取消」「停」「算了」 | 任意 | 不会到达解析器（本地停止词先命中，停轮） |
| 「请选第一个，谢谢」 | 2 个选项 | `Option{0, Ordinal}`（`normalize_transcript` 剥「请」「谢谢」） |

已知边界（写进注释与测试）：选项原文恰为 `A/一/第一个` 等时字母/序号优先（可能选中另一项）；ASR 把英文 A 识别成同音字（诶/欸/啊）不在首批白名单——等实机真实样本再决定是否补别名，不猜。

### 3.4 应答应用、结果枚举与作答意图标记

```rust
pub(crate) enum VoiceAskOutcome {
    /// 无待答语音提问（或资格校验不过）→ 调用方按原路径继续
    None,
    /// 已提交（选项原文 / 按假设继续 / elicitation 忽略）
    Answered,
    /// 有待答提问但本句不明确（PTT 保留提问；免提按原口径打断 + 新指令）
    Unclear,
    /// 提问已失效（会话已停止 / 回合已换 / 提问在识别期间被点选或超时）→ 丢弃本句，不提交也不派发
    Stale,
}

pub(crate) fn resolve_voice_ask<R: Runtime>(
    app: &AppHandle<R>, transcript: &str,
) -> VoiceAskOutcome;
```

流程：

1. `let Some(sid) = super::tracked_turn_session() else { return None }`；`let intent = take_answer_intent(&sid);`（取走本句的作答意图标记，见下）。
2. `find_pending(&sid)`（同会话按 `created_at` 最早一条；理论同时至多 1 条）：
   - `None` → 若 `intent` 为真（本句确实是来作答的，但提问在识别期间失效）→ 审计 `vc.ask_voice action=ignored reason=stale` 并返回 `Stale`；否则返回 `None`（原路径零变化）。
3. 活体校验（有登记时）：
   - `super::active_voice_turn(&sid).as_deref() != Some(entry.voice_turn_id.as_str())` → 返回 `Stale`（旧回合的提问，审计 `ignored reason=stale`）；
   - `crate::bot_slash::is_session_stopped(app, &sid)` → 返回 `Stale`（停止窗口，不提交、不派发；审计 `ignored reason=stopping`）。
4. `match parse_voice_ask_reply(transcript, &entry.options)`：
   - `Option{index, kind}` → 提交「选项原文」（`entry.options[index]`）：
     - `User`：`ask_engine::reply_task_question(app, &qid, ACTION_ANSWER, Some(&text))`（同步内核，见下）；
     - `Elicit`：`elicit_respond(qid.clone(), text)`（`InvalidArgument` 等待方已不在 → 视为幂等落空）。
     `Ok(true)` → `Answered`（审计 `action=answer`）；`Ok(false)`（通知已不存在 / 等待方已不在）→ 审计 `action=ignored reason=stale` 并返回 `Stale`（不重复派发）；真实失败（DB 锁超时等）→ 审计 `action=error matched=… reason=submit_failed` 并返回 `Stale`（**不**回落派发，避免把选项词当新指令）。
   - `Assume` → `User` 走 `reply_task_question(app, &qid, ACTION_ASSUME, None)`（审计 `action=assume matched=assume`）；`Elicit` 走 `elicit_respond(qid, String::new())`（空串 = 拒绝，`elicit.rs:234-242`，审计 `action=ignore matched=assume`）→ `Ok(true)` 时 `Answered`，`Ok(false)`/失败口径同 Option。
   - `Unclear{reason}` → 审计 `vc.ask_voice action=unclear reason=…` → 返回 `Unclear`。
5. 审计 `vc.ask_voice`（`AuditLevel::Info`，kv 固定白名单）：
   `qid`（取 `:` 后随机段前 8 字符，如 `elicit:uuid` 记 uuid 前 8 位；无 `:` 时取前 8 字符）、`source`（`ask` / `elicit`）、`action`（`answer` / `assume` / `ignore` / `unclear` / `ignored` / `error`）、`matched`（`label` / `ordinal` / `text` / `assume` / `-`）、`index`（`0`..`3` 或 `-`）、`reason`（`no_match` / `out_of_range` / `empty` / `stale` / `stopping` / `submit_failed` / `-`）。**不得写入选项原文、假设原文、问题原文或转录**（L1 用审计串反查断言）。

**提交内核（`ask_engine.rs` 抽出同步段，命令与语音共用）**

- 新增 `pub(crate) fn reply_task_question<R: tauri::Runtime>(app: &AppHandle<R>, question_id: &str, action: &str, answer: Option<&str>) -> Result<bool, String>`：执行现 `ask_respond`（`:112-145`）里的同步逻辑——`lock_db_write` → `open_db` → `respond_core` → `Some(text)` 时摘 waiter 发送 `AskReply`（`action` 原样）→ `audit ask_answered` → `emit_changed`；`respond_core` 返回 `None`（通知已消失）时返回 `Ok(false)`（幂等，不唤醒、不审计 `ask_answered`）。`ask_respond` 命令保留入参校验与 `spawn_blocking` 包装，内部只调该函数（错误映射不变）。
- 调用线程：PTT `finalize_capture` 与免提 `complete_final` 都在独立 `std::thread`（`voice/mod.rs:838`、`voice/session.rs:373-375`），不在 UI/主线程，同步 DB 内核不会卡界面；与点选路径共用 `lock_db_write` 纪律。
- `elicit_respond` 已是同步函数（`elicit.rs:401-416`），直接调用；对 `Elicit` 的 `Assumed` 不适用（无假设，语义=拒绝）。

**Stale 与作答意图标记（arm）**

- `voice/ask.rs` 维护 `ANSWER_INTENT: Mutex<HashMap<String, Instant>>`（会话 → 最近一次「因待答提问才开录/开口」的时刻，TTL 90s，读写时惰性清过期）：
  - 写入点：PTT `press_sync` 判定 `has_pending_voice_ask && !has_pending_voice_confirm` 转 `Record` 时 `ask::arm_answer_intent(sid)`；免提 `on_barge_in` 因待答提问早退（不打断）时同样 `ask::arm_answer_intent(sid)`。
  - 消费点：`resolve_voice_ask` 开头 `take_answer_intent(&sid)`（一次性）。若提问在录音/识别期间被点选或超时消失，`find_pending` 为空但 intent 为真 → 返回 `Stale`，本句被丢弃，不会把「A」当新指令派发。
  - 若解析为 `Unclear`，intent 已在开头消费 → 调用方照原路径处理（PTT 保留提问、免提打断 + 派发）。
  - 未命中解析就被 confirm/停止词早退时不消费 → 靠 90s TTL 过期（仅内存小表，无泄漏）。
- 与现有确认卡竞态的关系：确认卡在录音期间消失导致回落到派发是既有行为，本文不改；新逻辑只给「待答提问」加 arm，不扩到确认卡。

### 3.5 PTT 接线（批 2，`voice/mod.rs`）

- 按下（`press_sync`，`voice/mod.rs:681-695`）：现有特判 `PressDecision::Stop(sid) if session::has_pending_voice_confirm(app, &sid) => Record` 扩展为：
  - 先判 `session::has_pending_voice_confirm(app, &sid)` → `Record`（不变）；
  - 否则若 `crate::voice::ask::has_pending_for_session(&sid)` → `crate::voice::ask::arm_answer_intent(&sid)` 并 `Record`；
  - 其余按原裁决（无卡时按热键仍 = 停轮；`IgnorePendingTurn` 不变）。
  - 免提中按热键的早退分支（`press_sync:670-676`，停轮并退出免提）在更前，语义不变。
  - 守卫测试 `voice/tests.rs:666` 的字符串断言同步更新（保留确认卡断言 + 新增待答提问断言）。
- 终稿（`finalize_capture`，`voice/mod.rs:966-979`）：在 `resolve_voice_confirm(...)` 与 `try_local_stop_word(...)` 之后、`st.cancel_finalize` 裁决/建 turnId（`:980-995`）之前插入：
  ```rust
  match crate::voice::ask::resolve_voice_ask(app, &transcript) {
      VoiceAskOutcome::None => {}
      _ => {
          crate::vc::latency::discard_utterance(&utterance_id);
          finish_phase(app, &mut guard, VcPhase::Idle);
          return;
      }
  }
  ```
  即：`None` 继续原流程（无提问时零变化）；`Answered` / `Unclear` / `Stale` 都消费本句、丢弃延迟计时段、回 Idle、不建 turnId、不发 `vc-transcript-ready`、不调模型。`Unclear` 时提问仍挂着（不提交、不停轮），卡面静态提示可重说，或用户改点选/在主窗口回答。净增约 8 行，`voice/mod.rs` 1480 → ≈1488（<1500）。
- 取消 / Esc / 关闭开关：既有路径丢句，不动提问（提问仍可点选、下次语音再答）；arm 靠 TTL 兜底。
- PTT 作答期间点浮窗「停止」：既有 `stop_requested` → 后端 `bot_stop_for_voice` 置停止 → 终稿 `resolve_voice_ask` 命中 `is_session_stopped` 返回 `Stale` 丢弃，不提交。

### 3.6 免提接线（批 3，`voice/session.rs`）

- 开口打断（`on_barge_in`，`voice/session.rs:829-867`）：现有早退（`:839-843`）
  `if has_pending_voice_confirm(&app, &sid) { return; }` 扩展为确认卡 **或** 待答提问：
  - 有待答提问时 `crate::voice::ask::arm_answer_intent(&sid);` 并 early return（不打断、不写 `barge_stops`、不发 `vc.barge_in`）。
  - 实现方式：拆内部 `fn barge_in_inner<R: Runtime>(app: &AppHandle<R>, utterance_id: &str, force: bool)`（或给入口加内部参数）；`pub(crate) fn on_barge_in(app, utterance_id)` 保持原签名调 `barge_in_inner(app, utterance_id, false)`；`force=true` 时跳过「待答提问」早退（确认卡守卫始终保留）。保持 `pub(crate) fn on_barge_in` 与下方 `/// 免提取消当前句` 两个守卫切分锚点不变（`voice/tests.rs:690-698`）。
- 终稿（`complete_final`，`voice/session.rs:430-450`）：在 `resolve_voice_confirm` 与 `try_local_stop_word` 之后、`dispatch_transcript` 之前：
  ```rust
  match crate::voice::ask::resolve_voice_ask(app, &text) {
      VoiceAskOutcome::None => {}
      VoiceAskOutcome::Answered | VoiceAskOutcome::Stale => {
          lock_state().barge_stops.remove(&utterance_id);
          crate::vc::latency::discard_utterance(&utterance_id);
          crate::vc::context::cancel_utterance_prefetch(&utterance_id);
          return;
      }
      VoiceAskOutcome::Unclear => {
          barge_in_inner(app.clone(), &utterance_id, true); // 强制打断旧轮（提问随后 expired）
          lock_state().barge_stops.remove(&utterance_id); // 本句照旧派发，不保留打断归因
      }
  }
  ```
  之后沿用既有 `dispatch_transcript(...)`（与确认卡 Unclear 分支 `:438-443` 结构同构）。`Unclear` 路径保持原行为：旧轮停止、提问 `expired`、本句作新指令；`Answered`/`Stale` 保持免提聆听、旧轮继续、不建新回合；强制打断跳过「待答提问早退」但始终保留确认卡早退。
- 免提停止/退出/静置/截断/关闭开关：既有路径停轮 → 提问等待环 ≤500ms 退出 `expired`，守卫清表；语义不变。
- 守卫测试 `voice/tests.rs:690-698` 同步：`barge` 面包屑内仍含 `has_pending_voice_confirm(&app, &sid)`，并新增 `has_pending_for_session` / `arm_answer_intent` 断言；`session_tests.rs` 新增免提作答用例（见 §6.4）。

### 3.7 前端浮窗反馈与状态机（批 2 起，`vcPillReducer.ts` / `VcPill.tsx`）

- `VcPillState` 增 `askVoicePhase: "recording" | "finalizing" | null`（对齐 `confirmVoicePhase`，`vcPillReducer.ts:92`，初值 null）；新增 `clearAskVoice(state)` 对齐 `clearConfirmVoice`（`:317-333`）：仅清 `askVoicePhase` 与 partial 三件套，不动 `ask` 卡。
- `vc_phase` 分支（`vcPillReducer.ts:431-487`）：
  - `recording`：`state.phase === "working" && state.ask && !state.ask.resolved` → 保持卡不冲掉，`askVoicePhase:"recording"`，清 partial/partialUtteranceId/partialSeq（同 confirm 分支 `:453-460`）。
  - `finalizing`：同条件 → `askVoicePhase:"finalizing"`（同 `:464-467`）。
  - `idle`：`working && state.ask` → `clearAskVoice(state)`（不 `fresh`，同 confirm `:434-436`）；`ask` 已 resolved 也清 phase；`recording/finalizing` 阶段的普通 idle 仍 `fresh` 不变。
  - `cancelled`：`working && state.ask` → `clearAskVoice`（保留卡）；其余分支不变（注意现有 `:447` 对 working 直接 return state，会留下 phase，需在此前清）。
  - `error`：`working && state.ask && !state.handsFree` → `clearAskVoice`（对齐 confirm `:470-473`）；免提错误仍 `fresh` 盖错误卡（提问由后续事件收口）。
- `partial`（`:567-593`）：接收条件增加 `answeringAsk = state.phase === "working" && state.ask !== null && !state.ask.resolved && state.askVoicePhase === "recording"`；免提分支照旧。
- `ask_asked`（`:856-874`）：新提问写入时 `askVoicePhase: null`（防旧作答阶段串到新卡）；其余校验/幂等不变。
- `ask_resolved`（`:875-891`）：并入终态时 `askVoicePhase: null`（卡切 `ResolvedAskRow` 后不再显示录音条；先到/后到 `vc-state idle` 都幂等）。
- 其它现有清理路径（`turn_rejected` `:674`、`turn_failed` `:709`、`bot_turn_status` 终态 `:931` 的 `ask: null`）无需额外字段（`fresh`/重新赋值时 `askVoicePhase` 归 null，注意 `turn_rejected`/`turn_failed` 是 spread 保留字段 —— 这两处需同时 `askVoicePhase: null`，列为检查点）。
- `VcPill.tsx::AskPanel`（`:356-530`）：新增 props `voiceAnswerPhase`、`level`、`partial`（`useVcPillState()` 的 `level` 已在 `:878`，参考 ConfirmPanel 传参 `:1074-1090`）；`recording` 时显示状态条（红点 + 「正在听你回答…说 A / B / C 或选项内容」+ 5 柱电平，复用 `ConfirmPanel:686-714` 样式）与临时字块（同 `:726-735`，`aria-live="polite"`），`finalizing` 时显示 `Loader2` +「正在识别回答…」。`working` 分支把 `state.ask` 渲染 `AskPanel` 处（`:1058-1073`）补传三个 props。`stopping` 时禁用选项不变（`:381, 469`）。
- `useVcPillState.ts` 不新增订阅（沿用 `vc-state` / `vc-partial` / `bot-ask*`）；`VcPillWindow.tsx` 不改。
- 文件行数：`VcPill.tsx` 1261 行（余 239 行）；新增状态块 + 徽标预计 +60~90 行，安全；若逼近上限把语音状态块/选项行抽成同目录小组件（不改无关代码）。`vcPillReducer.ts` 982 行，预计 +60 行。

### 3.8 数据流时序

PTT 作答（`ask_user` 选项）：

```
[working + ask 卡]
按热键 → press_sync: pending ask 且无 confirm → arm_answer_intent + Record（不停轮）
        → vc-state recording → reducer: askVoicePhase="recording"（卡保留；电平/临时字）
松手   → vc-state finalizing → askVoicePhase="finalizing"
终稿   → resolve_voice_confirm=None → try_local_stop_word=false → resolve_voice_ask
  ├─ Option(idx)：reply_task_question(qid,"answer",options[idx]) → waiter 唤醒
  │     → engine emit bot-ask-resolved{action:"answer",answer:选项原文} → 卡收成结论行
  │     → tool.return 回模型 → 旧轮继续（不建新回合）
  ├─ Assume：reply_task_question(qid,"assume",None) → bot-ask-resolved{action:"assume"}
  ├─ Unclear：不提交；审计 vc.ask_voice action=unclear → 提问保留，卡回到提示态
  ├─ Stale：提问已失效 → 丢弃本句，不提交不派发
  └─ 停止词先命中：停轮 → 提问 bot-ask-resolved{action:"expired"}
终态 → finish_phase(Idle) → reducer 清 askVoicePhase；卡由 bot-ask-resolved 更新
```

免提作答：

```
[working + ask 卡 + 免提聆听中]
开口（BargeIn）→ on_barge_in：pending ask → arm_answer_intent + 早退（不打断、无 vc.barge_in）
终稿 → resolve_voice_confirm=None → try_local_stop_word=false → resolve_voice_ask
  ├─ Answered / Stale：清 barge_stops、discard 句、取消该句预取、return（保持免提，旧轮继续）
  ├─ Unclear：on_barge_in(force=true) 停旧轮（提问 expired）→ stop word / dispatch 新指令
  └─ 停止词先命中：停轮 + 提问 expired
```

## 4. 分批改动方案

### 4.1 批 1：字母徽标 + 语音提示（纯前端，行为零变化）

- `src/components/AskAnswerFields.tsx`：新增并导出 `askOptionLabel(index)`（或常量 `ASK_OPTION_LABELS = "ABCD"`）；单选行 `:65-81` 在 `RadioDot` 后渲染字母徽标，`aria-label` 补「选项 A：…」。
- `src/components/VoiceControl/VcPill.tsx`：`AskPanel` 选项按钮加字母徽标（`:461-490`）；新增静态语音提示行（有选项 / 无选项 / `mcp_elicit` 三套文案）；`AskPanel` 高度控制见 §6.2。
- 测试：`VcPill.test.tsx`（4 选项依次 A/B/C/D、单选项 A、无选项提示、MCP 忽略文案、`onAskRespond` 入参仍为选项原文）；`AskAnswerFields` 相关测试（经 `AskCard.test` / `NotificationsPage.test` 断言「选项 A：…」aria 与徽标）；`VcPillWindow.test.tsx` 不回归。
- 不改后端、不改事件、不改 SPEC 功能条目。

### 4.2 批 2：`voice/ask.rs` + 登记 + 解析 + PTT（`ask_user`）

- 新增 `src-tauri/src/voice/ask.rs`（预计 350–450 行，单测另开 `src-tauri/src/voice/ask_tests.rs` 或内联 `#[cfg(test)]` 保持主文件 ≤1500；建议独立 `ask_tests.rs`，`voice/mod.rs` 在 `#[cfg(test)] mod` 区声明，若该区不便扩则内联）：`VoiceAskSource`、`PendingVoiceAsk`、`PENDING`、`PendingAskGuard`、`register`、`has_pending_for_session`、`find_pending`、arm intent 表与 `arm_answer_intent`/`take_answer_intent`、`VoiceAskMatchKind/Match`、`parse_voice_ask_reply`、`resolve_voice_ask`、`VoiceAskOutcome`、`vc.ask_voice` 审计。
- `src-tauri/src/voice/mod.rs`：`mod ask;`；`press_sync` 条件扩展（`:690-695`）；`finalize_capture` 插入 ask 分支（`:973` 之后、`:980` 取消裁决之前）；净增 ≤15 行（提交前 `wc -l` 核 ≤1500）。守卫锚点文本需让 `voice/tests.rs` 可切分（见 §6.3）。
- `src-tauri/src/ask_engine.rs`：抽 `pub(crate) fn reply_task_question<R: Runtime>(...) -> Result<bool, String>`（`ask_respond` 命令改为校验后 `spawn_blocking` 调它）；`engine_ask_user` 在 emit `bot-ask` 前 `register(...)` 并持有守卫。
- 前端：`vcPillReducer.ts`（`askVoicePhase`/`clearAskVoice`/vc_phase/partial/ask_asked/ask_resolved/turn_rejected/turn_failed）；`VcPill.tsx` AskPanel 录音状态条 + 临时字 + 传参。
- 实现微调（2026-12-31）：`parse_voice_ask_reply` 文本匹配先 `base` 再 `stripped`（防「用微信」剥前缀错配到「微信」），并支持「第五个」等越界序号判 `out_of_range`；`audit_ask_voice` 的 `qid` 取冒号后前 8 字符；`reply_task_question` 幂等落空（`Ok(false)`）与 Elicit `InvalidArgument` 归 `Stale` + `ignored/stale`；`handle_elicitation` 因超 200 行加 `#[allow(clippy::too_many_lines)]` 并为登记守卫新增 `insert_waiter_for_test`；`VcPill.test.tsx` 1467 行扩展后超限，新增的两条用例拆到 `VcPillAskVoice.test.tsx`（1473 + 144 行）。
- 测试重点：
  - `voice::ask` 解析全表（§3.3 每行 + 边界 + 越界 + 客套/标点 + 大小写 + `选A吧`）；`parse_voice_ask_reply` 纯函数无状态。
  - 登记资格：用 mock/tracker 测试夹具设 `tracked_turn_session`/`active_voice_turn`（参考 `voice/tests.rs` 现有 `track_turn_for_test` / `tracker_test_lock`，`voice/mod.rs` 测试 helper 已存在）；无语音回合时 `register` 不登记；Drop 清表幂等；`has_pending_for_session` 只命中登记会话。
  - `resolve_voice_ask` 四态：`None`（无登记）/`Answered`（option/assume，验证 `reply_task_question` 调用参数与 `vc.ask_voice` 字段）/`Unclear`（不调用提交）/`Stale`（停止窗口 `is_session_stopped`、旧 turn、arm 命中但登记消失）；审计无敏感原文（审计串反查选项/问题/转录音符串不存在）。
  - `reply_task_question` 与 `ask_respond` 等价：`respond_core` 行为不变、通知不存在幂等 `Ok(false)`、waiter 唤醒、`ask_answered` 审计、`emit_changed`。
  - 守卫：`finalize_capture` 中 `resolve_voice_ask` 位于 `try_local_stop_word` 之后、`track_id`/`track(` 之前；`press_sync` 含 `has_pending_for_session` 且先判 `has_pending_voice_confirm`；`resolve_voice_ask` 含 `is_session_stopped` 与 `vc.ask_voice`。
  - 前端：reducer（recording/finalizing 保留 ask 且置 phase；idle/cancelled/error 清 phase 保卡；partial 接受；ask_resolved 清 phase；新 ask 清 phase；turn_rejected/turn_failed 清 phase）；`VcPill`（录音条/电平/临时字/识别中文案；`aria-label`；无选项卡也可显示录音条）。

### 4.3 批 3：免提接线（`ask_user`）

- `src-tauri/src/voice/session.rs`：`on_barge_in` 拆 `barge_in_inner(force)`（入口签名不变）；BargeIn 事件（`force=false`）遇待答提问 `arm_answer_intent` 并早退；`complete_final` 在停止词后接 `resolve_voice_ask` 四态（Answered/Stale 消费 return；Unclear 调 `barge_in_inner(..., true)` 后照旧 stop word/dispatch）。行数 1098 → 约 1130。
- `voice/tests.rs` 守卫更新（切分锚点不变）；`voice/session_tests.rs` / `voice/tests.rs` 新增用例：待答提问下 BargeIn 不触发停轮；终稿 Answered 不建新回合且旧轮不停止；Unclear 走强制打断 + 派发；停止词仍停轮。
- 前端无需再改（批 2 已带 partial/phase；免提 `handsFree` 分支沿用现有 partial 放行）。确认 AskPanel 在 `handsFree` 下不显示卡内「停止」按钮但保留录音状态条。

### 4.4 批 4（条件：§8 确认纳入 MCP）：`mcp_elicit` 纳入

- `src-tauri/src/bot/mcp/elicit.rs`：emit `bot-ask`（`:181`）前 `register(&session_id, &qid, VoiceAskSource::Elicit, &options)` 并持有守卫；`resolve_voice_ask` 的 `Elicit` 分支调 `elicit_respond`（Option → 选项文本；Assume → 空串拒绝）。
- 注意：`elicit` 的回答值不进日志/审计与回声脱敏（`note_answer_echo` / `redact_answer_echoes`）沿用；语音路径只喂进 `elicit_respond`，与点选同一内存通道；`vc.ask_voice` 对 elicit 只记 `index` / `matched` / `action`（`ignore`），不记文本。
- 无选项的 elicitation（string/number/integer）：解析器只能命中 `Assume`（→ 拒绝）或 `Unclear`；不把语音文本当字段值（维持默认「不做语音自由文本」）。
- 测试：`voice::ask` 的 Elicit 分支（Assume → 空串、Option → 文本）；`bot::mcp::elicit` 登记/清理单测；`VcPill` MCP 提示文案；实机见 §6.5。

## 5. 改动文件与接口清单

| 文件 | 批次 | 改动 | 职责 |
|---|---|---|---|
| `src/components/AskAnswerFields.tsx` | 1 | 改 | `askOptionLabel` + 字母徽标 + aria（主窗/通知页共用） |
| `src/components/VoiceControl/VcPill.tsx` | 1、2 | 改 | AskPanel 字母徽标、语音提示行；录音状态条/电平/临时字 props |
| `src/components/VoiceControl/vcPillReducer.ts` | 2 | 改 | `askVoicePhase` / `clearAskVoice` / vc_phase / partial / ask_asked / ask_resolved / 终态清理 |
| `src/components/VoiceControl/useVcPillState.ts` | — | 不改 | 沿用现有事件订阅与 `level` |
| `src/components/VoiceControl/VcPillWindow.tsx` | — | 不改 | 点选命令路由不变 |
| `src-tauri/src/voice/ask.rs`（新） | 2、3、4 | 新增 | 登记表、arm、解析、resolve、审计、单测（或 `ask_tests.rs`） |
| `src-tauri/src/voice/mod.rs` | 2 | 改 | `mod ask;`；`press_sync` 条件；`finalize_capture` ask 分支（净增 ≤15 行） |
| `src-tauri/src/voice/session.rs` | 3 | 改 | `on_barge_in` 拆分与早退；`complete_final` ask 分支 |
| `src-tauri/src/ask_engine.rs` | 2 | 改 | `reply_task_question` 同步内核；`engine_ask_user` 登记 |
| `src-tauri/src/bot/mcp/elicit.rs` | 4 | 改 | `handle_elicitation` 登记 |
| `src-tauri/src/voice/tests.rs`、`session_tests.rs` | 2、3 | 改 | 守卫断言更新 + 新增用例 |
| `docs/rust-bot-architecture.md` | 2 | 改 | 模块树加 `voice/ask.rs` 与行数（`audit_module_map`） |
| 文档（见 §6.7） | 2~4 | 改 | SPEC / matrix / 卡 / event-names / DESIGN / A+ / DEVLOG / 台账 |

**接口约定**

- 不改 `bot-ask` / `bot-ask-resolved` 载荷；字母前端由 `index` 派生（`"ABCD"[i]`）。
- 新增审计事件 `vc.ask_voice`（字段见 §3.4；`docs/acceptance/event-names.md` 字母序插在 `vc.auto_collapse_change` 之前）。
- 新增模块 `voice/ask.rs` 的 `pub(crate)` 项：`VoiceAskSource`、`PendingAskGuard`、`register`、`has_pending_for_session`、`arm_answer_intent`、`parse_voice_ask_reply`、`VoiceAskMatch`/`VoiceAskMatchKind`、`resolve_voice_ask`、`VoiceAskOutcome`。
- `ask_engine::reply_task_question`：`pub(crate)` 同步内核；`ask_respond` 命令签名、错误类型、`ask_answered` 审计、`emit_changed` 顺序不变。
- 不新增 Tauri 命令 / 不新增广播事件 / 不改前端 invoke 权限。

## 6. 验收标准

### 6.1 自动化门禁

- `cargo fmt --manifest-path src-tauri/Cargo.toml --check`、`cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings`。
- `cargo test --lib voice::`、`cargo test --lib ask_engine::`、`cargo test --lib 'bot::mcp::elicit'`、`cargo test --lib 'vc::fastpath'`（定向）；合并前 `bash scripts/test-fast.sh`；出包前 `bash scripts/test-all.sh`。
- `npx tsc --noEmit`、`npx oxlint src`、`npx vitest run src/components/VoiceControl src/components/ChatPanel src/components/NotificationsPage`。
- `python3 -m pytest tests-audit -q`（重点：`audit_file_size.py`、`audit_module_map.py`、`audit_acceptance_matrix.py`、`audit_doc_claims.py`、`audit_sop_baseline.py`）。

### 6.2 批 1 验收（L1）

1. 4 个选项依次渲染徽标 A/B/C/D；1 个选项为 A；无选项不渲染字母；主窗 `AskCard`、通知页问题卡、浮窗 `AskPanel` 三处一致。
2. 点选的 `ask_respond` 入参仍为选项原文（无字母前缀）；`bot-ask` 载荷字段不变（源码断言）；`VcPill.test.tsx`/`VcPillWindow.test.tsx` 既有断言不回归。
3. 高度：按 DEVPLAN §8 同法（无头预览 / ResizeObserver）测典型（4 选项常见长度）、最坏（200 字问题 + 4×40 字选项）、最坏 + 两行错误、以及录音状态条出现时——**均 ≤420 高**；超限则把静态提示并入题目滚动区而非固定行。
4. 对照截图（浮窗提问卡带 A/B/C/D；主窗 AskCard/通知页带 A/B/C/D）。

### 6.3 批 2 验收（L1，PTT）

1. 解析表全绿（§3.3 所有样例 + 越界 + 空 + 客套/标点 + 大小写 + `选A吧`）。
2. 登记资格：普通聊天（无 `active_voice_turn`）不登记；语音回合登记后守卫 Drop 清表；`has_pending_for_session` 只命中登记会话。
3. 三重校验：`None`（无登记时 PTT 原路径不变，按热键仍停轮）/ `Stale`（停止窗口、旧 turn、arm 命中但登记消失——丢弃不派发）/ `Unclear`（不提交、保留提问）/ `Answered`。
4. 提交等价：语音说 A（或「第二个」/选项原文）与点选选项产生同一 `bot-ask-resolved {action:"answer", answer:选项原文}`、同一 `ask_answered` 审计、同一模型工具回执；「按假设继续/跳过/忽略/你决定」等价于点「按假设继续」（`bot-ask-resolved {action:"assume"}`、`ask_answered action=assume`）。
5. 顺序守卫：`resolve_voice_confirm` → `try_local_stop_word` → `resolve_voice_ask` → 建 turnId（源码守卫）；说「取消/算了/停止」走 `vc.stop_word` 停轮并使提问 `expired`，不会被当 `assume`/`dismiss`。
6. 审计白名单：`vc.ask_voice` 仅含 `qid/source/action/matched/index/reason`，审计串不含选项原文 / 问题原文 / 假设原文 / 转录（反查断言）；`vc.confirm_voice` 行为不变。
7. `voice/tests.rs` 更新后的守卫全绿；`ask_respond` 命令既有测试不回归；`reply_task_question` 等价用例通过。
8. 前端 reducer/VcPill 新用例全绿（见 §4.2 列表）。

### 6.4 批 3 验收（L1，免提）

1. BargeIn 早退：待答提问下开口不触发 `bot_stop_for_voice`/`vc.barge_in`，并置 arm；终稿命中选项 → 提交、旧轮继续、不建新回合（无 `vc-transcript-ready`）。
2. Unclear/新指令：开口说「现在几点了」等非选项句 → 强制打断旧轮（`vc.barge_in`）、提问 `bot-ask-resolved expired`、新指令正常派发（与现行行为一致）。
3. 停止词：「取消/算了/停」→ `vc.stop_word` 停轮 + 提问 `expired`（不是 assume/dismiss）。
4. Answered 后再开口、停止窗口内终稿、提问被点选后终稿（arm → Stale）均不误提交、不误派发。
5. 免提 30 秒静置退出、单句 30 秒截断、热键退出、关闭开关路径不回归。

### 6.5 批 4 验收（可选 MCP elicitation，L1）

1. boolean/enum elicitation：说 A / 选项原文 → `elicit_respond` 收到对应文本；`bot-ask-resolved action=answer`；审计 `vc.ask_voice source=elicit action=answer matched=... index=...`，不含应答值。
2. 说「忽略/跳过/按假设继续」→ `elicit_respond(qid, "")` → `bot-ask-resolved action=dismiss`、「按拒绝处理」；无选项字符串请求说任意文本 → 不提交（`Unclear` 或 `Assume` 拒绝）。
3. 60s 超时/会话停止仍 `expired`，守卫清表；应答值回声脱敏测试不回归。

### 6.6 实机验收（macOS，批 2 + 批 3 一起跑一轮，约 20 分钟）

- 前置：设置 → 语音操控开关已开、界面自动化已开、三模型就绪、麦克风权限已授；`voiceModelId` 可触发 `ask_user`（可让模型先问再做，如「先问我用哪个方案再动手」；或 MockGW 夹具返回带 3–4 选项的 `ask_user` 调用）。
- 步骤（PTT）：
  1. 触发带 4 选项的 ask_user，浮窗显示 A/B/C/D 徽标；按住热键说「A」→ 选项 0 生效、旧轮继续、`bot-ask-resolved action=answer`、`vc.ask_voice source=ask action=answer matched=label index=0`，无新 `vc.turn_start`。
  2. 再触发一题：分别说「第二个」「<选项原文>」「按假设继续」→ 各自生效（`matched=ordinal/text/assume`）。
  3. 再触发一题：说一句无关话（如「打开备忘录」）→ 提问卡仍在、无 `bot-ask-resolved`、`vc.ask_voice action=unclear`；随后点选选项仍能正常提交（提问未坏）。
  4. 再触发一题：说「取消」→ `vc.stop_word` 停轮 + 提问 `expired`。
- 步骤（免提）：
  5. 触发带选项提问，直接说「A」→ 提交成功、旧轮继续并完成回复、无新轮；再触发一题说「B」或原文同上。
  6. 触发带选项提问，直接说新指令「现在几点了」→ `vc.barge_in`、提问 `expired`、新指令正常回复（原行为保留）。
  7. 触发带选项提问，说「取消/停」→ 停轮 + 提问 `expired`。
- 记录：`bot.log` 的 `bot-ask` / `bot-ask-resolved` / `vc.ask_voice` / `vc.stop_word` / `vc.barge_in` / `vc.turn_start` 行与浮窗截图；逐项结果写进实机报告（新报告或并入 `docs/realmachine-voice-2026-12-31.md`，按当日实机文档命名与 `audit_doc_claims` 收录规则办）。**不预承诺全部通过**；Windows 实机未验证如实声明。
- 备选实机手法：若模型不易触发 `ask_user`，用 `ask_respond`/通知页测试夹具或临时 MockGW 脚本让工具调用返回 `ask_user` 提问（测后还原，不改生产源码）。

### 6.7 文档同步（真正改代码的批次内完成）

- `SPEC.md`：新增功能条目（落地时按 `spec_feature_ids` 顺序推导编号，当前末条 6-155，预计 **6-156**）写明：字母由下标派生不改载荷；语音作答仅限语音回合在途待答提问（三重校验）；解析优先级与白名单；PTT 不明确保留提问、免提不明确按原口径打断+新指令；停止词优先；不做语音自由文本；审计 `vc.ask_voice` 字段与脱敏。同时把 6-154 里「提问卡显示时开口 = 取消」改为「语音作答优先，听不清或新指令才打断」。
- `docs/acceptance/matrix.csv`：同步 6-154 行；新增 6-156 行（D6，ACC-P-50，L1+L2，未验）。
- `docs/acceptance/cards-09-voice.md`：ACC-P-48 步骤 5 改口径（提问卡语音作答优先）；新增 **ACC-P-50** 卡（SPEC 6-156，步骤/判据/证据/失败处置，含 L1 判据命令与 L2 步骤）。
- `docs/acceptance/event-names.md`：增 `- \`vc.ask_voice\``（`:287` 前，字母序）。
- `docs/agent-audit-sop-zcode.md`：若后续把阈值放进 `bot/constants.rs` 则同步常量表；若新增/改动文件列入 §3.1 行数表须更新行数（`audit_sop_baseline`）。
- `docs/rust-bot-architecture.md`：模块树加 `voice/ask.rs`（行数）并更新 `voice/mod.rs`、`voice/session.rs`、`ask_engine.rs`、`bot/mcp/elicit.rs` 等行数标注（`audit_module_map` 任一 `.rs` 漏登记/行数过期即失败）。
- `docs/VOICE-CONTROL-DESIGN-2026-12-23.md` §4.2/§4.8/§6.2：补「浮窗提问卡字母与语音作答」口径、`vc.ask_voice`、与确认卡语音的同构关系。
- `docs/VOICE-CONTROL-A-PLUS-PHASE1-2026-12-26.md` §8 口径 15/19（及 §3 流程 `:87`、§4 行为表 `:188` 如保留现行表述）：改为「待答提问下开口/按热键先按语音作答解析，不明确才按原路径打断」；§9 或本文 §9 回填批次进度。
- `docs/VOICE-CONTROL-DEVPLAN-2026-12-24.md` §8：补字母徽标与语音作答的后续口径（如仍维护）。
- `DEVLOG.md`：只写「为什么换方向/为什么这样定」（为什么字母派生不改协议、为什么不做语音自由文本、为什么停止词优先于「取消=忽略」）。台账 `docs/OUTSTANDING-LEDGER-2026-11-21.md` 记新发现未闭环项（§二）与带证据闭环（§三）。
- `AGENTS.md` 语音地图行登记本文件（与同日模型往返方案一并）。

## 7. 风险与对策

| 风险 | 对策 |
|---|---|
| ASR 对英文字母识别不稳（A 变「诶/啊」或中文数字） | 同时支持序号（第一个/第1个/一/1）与选项原文整句匹配；实机后按真实样本决定是否补别名表；不明确不提交、不猜同音字 |
| 待答提问下 PTT 按下不再停轮，用户想停却变成录音 | 停止仍可说「停/停下/停止/取消/算了/别动了」（停止词先于解析）；卡面提示写明「说『取消』停止」；浮窗停止按钮照旧；免提按热键仍停轮退出免提 |
| 免提把无关话当回答 | 只有解析命中选项/假设才提交；否则强制打断旧轮、提问过期、本句作新指令（原行为）；停止词优先 |
| 选项词被误当新指令派发（提问识别期间被点选/超时） | 作答意图标记 arm（按下/开口时置，resolve 一次性消费）；登记消失但 arm 命中返回 `Stale` 丢弃本句；90s TTL 防泄漏 |
| 迟答 / 重复答 / 停止窗口提交 | 三重校验（tracked 会话、turn_id 一致、`!is_session_stopped`）+ 守卫按 qid 幂等注销 + `respond_core` 通知不存在幂等 |
| MCP elicitation 应答值泄漏 | 不下发语音自由文本（无选项 elicit 只能拒绝/不明确）；Option 只取服务端已有选项原文；审计只记 index/action/matched；沿用 elicit 不落日志与回声脱敏 |
| `voice/mod.rs` 1480 行爆 1500 上限 | 新逻辑全放 `voice/ask.rs`；`voice/mod.rs` 只加 `mod ask;` + 条件扩展 + 8 行 match；提交前 `audit_file_size`；若再紧就把 `finalize` 的 ask 处理包成 `voice::ask::finish_ptt_answer(app, &transcript) -> bool`（调用 3 行） |
| 与确认卡同时挂 / 优先级混 | 终端顺序 confirm → stop word → ask；同时存在（理论不可达）confirm 先赢；确认路径不变 |
| 420×420 窗口被提示/状态条撑破 | 提示行固定 10px 单行或并入题目滚动区；状态条对齐 ConfirmPanel 单行；按 DEVPLAN §8 同法测最坏高度 ≤420 |
| 现行口径/验收断言冲突（ACC-P-48 步骤 5、SPEC 6-154、A+ 口径 15） | §6.7 同批同步改造 SPEC/matrix/卡与设计文档，不留给后续；`audit_acceptance_matrix` / `audit_doc_claims` 跑过再提交 |
| 语音提交阻塞线程（DB 写锁等待） | 提交仅做同步 `respond_core`（与点选同一 `lock_db_write` 纪律）；调用点在 PTT 收口线程/免提终稿线程（非 UI 线程）；失败记审计 `error` 并返回 Stale 不派发 |
| 批 2 后模型仍不会出带选项提问 | 实机用指令引导模型用 `ask_user` 带 options；必要时 MockGW 夹具；不影响点选/打字路径 |

## 8. 已确认口径与默认选择（待用户确认）

1. **字母规则**：按选项顺序 `A/B/C/D`（最多 4 个），由数组下标派生；不改 `ask_user` schema、不改 `bot-ask` 载荷；浮窗、主窗 AskCard、通知页三处统一显示徽标；语音可说字母 / 序号 / 选项原文。
2. **可作答来源**：`ask_user` 必做（批 2/3）；`mcp_elicit` **默认纳入**（批 4，确认后做；不想纳入删批 4 即可，批 2/3 不受影响）。
3. **语音能说什么**：选项字母（A–D）、序号（第一个…第四个 / 第1个…第4个 / 一…四 / 1…4）、选项原文（归一后完全相等）、假设短语（按假设继续、按假设、跳过、不回答、忽略、你决定、默认 等）。**不做语音自由文本**：无选项提问与自定义回答仍点「在主窗口查看」受限——Pill 无选项时保留提示去主窗口；要语音自由作答请明说，另开条目。
4. **停止出口**：说「停/停下/停止/取消/算了/别动了」= 停轮 + 提问过期（**不是**「忽略/按假设」）；「忽略/跳过」对 `ask_user` = 按假设继续（assume），对 `mcp_elicit` = 拒绝（空串）。
5. **听不清（Unclear）**：PTT 保留提问、不提交、可重说/点选；免提强制打断旧轮 + 提问过期 + 本句作新指令（维持现行口径）。若希望 PTT 听不清也直接按新指令派发（先停轮），请说明。
6. **谁可以说**：仅当前在途语音回合的待答语音提问（`active_voice_turn` 登记 + 三重校验）；普通聊天、任务卡、子 agent 提问不参与（键盘/鼠标照旧）。
7. **字母识别容错**：首批只认 a–d（大小写/标点/「选」「选项」前后缀）与 1–4 / 一–四 / 第 N 个 / 选项原文；不猜同音字（诶/欸），实机后再按真实样本决定是否补别名。
8. **免提按热键**：仍 = 停轮并退出免提（不进入作答录音）；PTT 作答期间点卡上选项、在热键外停止仍照旧。
9. **审计**：新增 `vc.ask_voice`（只含 `qid` 前缀 / `source` / `action` / `matched` / `index` / `reason`，无选项/假设/问题/转录原文）；`vc.confirm_voice` 不变。
10. **批次**：批 1 纯 UI → 批 2 PTT（ask_user）→ 批 3 免提（ask_user）→ 批 4 MCP elicitation（条件）。

## 9. 批次进度

| 批次 | 状态 | 证据/说明 |
|---|---|---|
| 批 1 字母徽标 + 语音提示（UI） | 已实施（L1 通过；高度未重测） | `AskAnswerFields.tsx::askOptionLabel` + `VcPill.tsx::AskPanel` 字母徽标与三套提示；`AskCard.test.tsx` / `NotificationsPage.test.tsx` / `VcPillWindow.test.tsx` 回归；`VcPillAskVoice.test.tsx` 2 例（5 文件 79 例通过）；状态条与临时字并入题干滚动区不增固定高度；未重新跑无头高度实测（如实声明） |
| 批 2 `voice/ask.rs` + PTT（ask_user） | 已实施（L1 通过；L2 实机待验） | `voice/ask.rs` 526 行 + `voice/ask_tests.rs` 732 行（12 例）、`ask_engine::` 12 passed、`voice/mod.rs` 1491 行（净增 11 行）；`voice::` 161 passed / 2 ignored；前端 `useVcPillState`/`vcPillReducer`/`VcPill` 3 文件 75 例 |
| 批 3 免提（ask_user） | 已实施（L1 通过；L2 实机待验） | `voice/session.rs` 1125 行（`barge_in_inner` + `complete_final` 四态）、`voice/session_tests.rs` 817 行新增 4 例；`voice/tests.rs` 1092 行守卫更新 |
| 批 4 MCP elicitation 纳入 | 已实施（L1 通过；L2 实机待验） | `bot/mcp/elicit.rs::handle_elicitation` 登记 + `insert_waiter_for_test` + 登记守卫测试（`bot::mcp::elicit` 9 passed） |

> 2026-12-31：L1 已过；L2 实机（§6.6）未执行，Windows 实机未验证；登记台账 §二 E（VC-26）与 §三。
