//! Agent 风控工程常量（开发者维护，设置页不暴露、不参与用户配置）。
//!
//! 与 `params.rs` 的分工：
//! - `params.rs` = 参数注册表（三行只读展示，供设置页文案取数）；
//! - 本文件 = **开发者维护**的风控常量（硬编码只读），改这里 = 改风控策略。
//!
//! 收拢本文件的理由：这些常量原先散落在 `bot_model_loop/`、`bot_skills/`、
//! `bot_fs.rs`、`bot_archive.rs` 等多处，每处都带一句「这是安全上限」的注释，
//! 但没有任何一处能一眼看全「当前的风控策略是什么」。风控参数是要被整体审阅
//! 的（改一个上限前得知道另外几个上限是多少），散着放审不动。
//!
//! 分三段：上下文/IO 闸、熔断阶梯、流程风控。段内注释只写「为什么是这个数」，
//! 不写决策日期与工单号——那些属于 DEVLOG。

// ── 安全网（主会话与子 agent 共用；业界口径：轮数上限是安全网不是产品功能）──
//
// 交互式产品（Claude Code / Cursor / Gemini CLI）默认都不限轮数，只把上限留给
// 无人值守链路；本产品没有无人值守场景，这里的数是「跑飞了要能停」的保险，
// 取在 AutoGen 100 与 LangGraph 1000 之间，用户基本感知不到。两轴各管各的：
// 并行调用多的会话先撞工具闸、串行长链的先撞轮数闸，不由「每轮几个工具」派生。

/// 轮数安全网（主会话与子 agent 同一个数）。
pub const MAX_ROUNDS: u32 = 200;
/// 工具调用安全网（主会话与子 agent 同一个数）。
pub const MAX_FUNCTION_CALLS: u32 = 400;

/// 会话历史字符预算：超预算丢最旧 + 摘要，裁至 70%。
///
/// 滞回目标比例（下一个常量）：一次裁到预算的这个比例而不是贴边裁——
/// 贴边裁每轮都可能只丢一两条，把缓存前缀断成每轮一次；留出余量能稳住好几轮。
///
/// 与 `CONTEXT_CHARS_HARD_CAP` 是两层：这里管持久化对话历史裁到多大，硬顶管
/// 一次请求连同轮内工具结果最多多大。
pub const HISTORY_BUDGET_CHARS: u32 = 128_000;

/// 历史截断滞回目标比例（百分比）。
pub const HISTORY_TRUNCATE_TARGET_PCT: u32 = 70;

/// 单轮输出 max_tokens 默认（仅 Anthropic 协议发送；模型条目级可覆盖）。
pub const MAX_TOKENS_DEFAULT: u32 = 16_384;

/// 单轮输出 max_tokens 硬顶（仅钳模型条目级输入）。
pub const MAX_TOKENS_CAP: u32 = 32_768;

/// 单条工具回填 payload 上限（字节）：超限转存文件 + 节选 + 指针。
///
/// 业界按字符截断（Claude Bash 30,000 / Gemini 40,000 字符）；本产品按字节且
/// 以中文为主，UTF-8 每字 3 字节，128KB ≈ 4.3 万字，正落在同一量级。
pub const TOOL_OUTPUT_BYTES: usize = 128 * 1024;

// ── 上下文与 IO 闸 ──

/// 单次请求 msgs 总字符上限：请求体压缩阶梯（软压 70% / 硬压 85% / Fuse 100%）
/// 的基数。
///
/// **语义注记：这是告警线，不是硬顶**——超顶后唯一动作是记一条审计
///（`loop.msgs.over_budget`），请求原样发出；真正的兜底是上游返回 400/413 后的
/// 砍史（`shed_oldest_history`，至多 2 次、保 system 头与末条）。压缩阶梯的
/// 软压/硬压与滑动窗都只裁 `role=tool` 的字符串 content，够不着
/// assistant(tool_calls) 的 arguments——膨胀若来自最近的 tool_calls 参数，
/// 三道主动防线全部够不着，砍史是最后手段。
///
/// 与会话历史预算是两层：历史预算管持久化的对话历史裁到多大，这里管一次请求
/// 连同轮内工具结果一起最多多大。中文 ≈ 1 token/字符，这个量级贴着多数模型的
/// 可用输入量。
pub const CONTEXT_CHARS_HARD_CAP: usize = 200_000;

/// 轮内工具结果滑动窗：累计超这个字符数开始裁，只保留最近若干条。
///
/// 实测单次提问的工具结果 p90 落在两万字出头，这个值取在 p90 与 p95 之间。
pub const TOOL_WINDOW_TRIGGER_CHARS: usize = 24_000;

/// 滑动窗保留的最近工具结果条数。
///
/// 少一条模型就可能忘了上一轮做过什么（重跑工具 = 重跑副作用）。
pub const TOOL_WINDOW_KEEP_RECENT: usize = 6;

/// 证据（Receipt 凭证）单条输出上限（字符）。
///
/// 凭证单条撑爆上下文比截断一条工具结果更难排查——它出现在「结论」位置，
/// 丢了就等于结论缺了一块。
pub const EVIDENCE_OUTPUT_CHARS: usize = 96 * 1024;

/// LLM 首包超时（秒）。
///
/// 首包拿不到就等于这次请求没成；再长的生成都是首包之后的流式增量，
/// 由流式空闲超时兜底。
pub const LLM_HEADER_TIMEOUT_SECS: u64 = 60;

/// LLM 请求总尝试数（首次 + 重试）：429/5xx/网络错误重试到这个次数为止。
///
/// 与 OpenAI / Anthropic 官方 SDK 的默认口径一致（max_retries=2 即 3 次尝试）。
pub const LLM_MAX_ATTEMPTS: u32 = 3;

/// 流读取失败后的本轮重发上限（本轮重发，不是重发整个回合）。
///
/// 只在「还没向前端吐过答复内容（正文/工具行）」时用得上——只吐过思考的
/// 也允许重发（重发前有清场事件撤走已出的思考）。1 次够：死连接多半在
/// 响应头之后立刻断，重发一次仍断就是上游/网络真有问题，再重发只是白烧
/// 一次计费请求（重发是真实计费的，官方 SDK 对流消费默认零自动重试）。
pub const MAX_STREAM_RETRIES: u32 = 1;

/// 流式重试间隔（毫秒）。
///
/// 间隔太短会撞上游 500（重试本身成了压测源）。
pub const LLM_RETRY_DELAY_MS: u64 = 1500;

/// http_request 单次请求超时上限（秒）：交互式 API 调用不需要更长；
/// 下载走 saveAs 时由工具层放宽到 `HTTP_SAVE_TIMEOUT_SECS`。
pub const HTTP_REQUEST_TIMEOUT_SECS: u64 = 120;

/// http_request saveAs（下载落产物目录）的超时上限（秒）。
pub const HTTP_SAVE_TIMEOUT_SECS: u64 = 300;

/// Python 沙箱单次执行超时默认（秒）。Claude Code Bash 同值（2 分钟）。
pub const PYTHON_TIMEOUT_SECS: u64 = 120;

/// run_python 工具路径的单次执行天花板（秒，Claude Code Bash 同值）。
///
/// 与 `SUBAGENT_STALL_TIMEOUT_SECS`（600s）零余量耦合：长工具执行期靠
/// tool_in_flight 标记挂起停滞判定——两个数必须一起动，故同住本文件。
pub const PY_MAX_TIMEOUT_SECS: u64 = 600;

/// apps（程序）单次运行的天花板（秒）：用户直跑的批量活比 run_python 长，
/// 与 run_python 的钳制路径分开（resolve_timeout_with_cap 按 cap 区分）。
pub const APPS_MAX_TIMEOUT_SECS: u64 = 1800;

/// MCP stdio 单次工具调用超时天花板（秒）：与 run_python 同值——
/// 子 agent 停滞判定对两者一视同仁（600s 零余量，靠 tool_in_flight 挂起）。
pub const MCP_TIMEOUT_MAX_SECS: u64 = 600;

/// 文件读取单次上限（字节）。
pub const READ_MAX_BYTES: usize = 100 * 1024;
/// read_text_file 单行渲染上限（字符）：超长行（minified 产物、单行 JSON）会
/// 原样穿过磁盘闸与行数闸，渲染时截断并标注。业界口径：Claude Code / Cline /
/// Gemini CLI 同为 2000 字符。
pub const READ_MAX_LINE_CHARS: usize = 2000;
/// read_text_file 默认页的字节预算。与回灌漏斗同单位（per-tool 回灌 64KB 的
/// 7/8，余量给行号与提示语）——页与漏斗同单位，一页永不撞 64KB 转存；中文页
/// 自动窄、英文页自动宽，固定行数做不到两全。行数硬顶 READ_MAX_LINES 仍在
/// （防全空行文件把页耗穿）。
pub const READ_PAGE_TARGET_BYTES: usize = 56 * 1024;
/// 文件读取最大行数。
pub const READ_MAX_LINES: usize = 2000;
/// grep 最大命中条数。
pub const GREP_MAX_HITS: usize = 50;
/// grep 参与扫描的单文件上限（字节）。
pub const GREP_MAX_FILE_BYTES: u64 = 2 * 1024 * 1024;
/// 目录列举最大条目数。
pub const LIST_MAX_ENTRIES: usize = 200;
/// 目录递归深度上限。
pub const WALK_MAX_DEPTH: usize = 5;
/// 可编辑文件体积上限。
pub const EDIT_MAX_FILE_BYTES: usize = 1024 * 1024;
/// 写入文件内容上限。
pub const WRITE_MAX_BYTES: usize = 2 * 1024 * 1024;

/// 归档解压：单个文件解压后上限。
pub const UNPACK_MAX_ENTRY_BYTES: u64 = 64 * 1024 * 1024;
/// 归档解压：整包解压总量上限。
pub const UNPACK_MAX_TOTAL_BYTES: u64 = 256 * 1024 * 1024;
/// 归档解压：条目数上限。
pub const UNPACK_MAX_ENTRIES: usize = 5000;
/// 归档解压：放大比上限。
pub const MAX_EXPANSION_RATIO: u64 = 200;
/// 放大比判定的地板：解压总量超过它才查比值。
pub const RATIO_FLOOR_BYTES: u64 = 64 * 1024 * 1024;
/// 归档打包：单个文件上限。
pub const PACK_MAX_ENTRY_BYTES: u64 = 512 * 1024 * 1024;
/// 归档打包：整包总量上限。
pub const PACK_MAX_TOTAL_BYTES: u64 = 2 * 1024 * 1024 * 1024;
/// 归档打包：条目数上限。
pub const PACK_MAX_ENTRIES: usize = 20_000;
// ── 熔断阶梯 ──
//
// 三段式：软告警 → 收尾窗 → 硬熔断。分段的意义是给模型「自己停下来」的
// 机会——硬熔断一刀切时，正在跑的工具、已经说出口的正文、已落盘的产物一起
// 悬空，产出归零。
//
// 阶梯按**占比**而不是绝对次数定义：安全网调整时阶梯位置自动跟着走。

/// 软告警阈值（预算占比，百分比）：达到即提醒模型停止展开新步骤。
pub const FUSE_SOFT_WARN_PCT: u32 = 90;

/// 收尾窗阈值（预算占比，百分比）：达到即进入收尾窗，只放行写产物类工具。
pub const FUSE_WRAP_UP_PCT: u32 = 95;

/// 收尾窗轮数：从进入收尾窗那一轮算起，之后最多再跑这么多轮工具调用。
///
/// 收尾窗内放行的写产物类调用不计配额，光靠计数永远到不了硬熔断——
/// 轮数是窗口唯一的出口。三轮够模型「读回自己的卡 → 写产物 → 补一次」，
/// 再多就是在窗口里继续干活而不是收尾。
pub const WRAP_UP_ROUNDS: usize = 3;

/// 收尾窗放行的工具白名单：写产物 + 读自己的任务卡。
///
/// 触顶后唯一该做的事就是「把已有发现写成产物文件」——继续探索没有意义，
/// 而读回自己的卡才知道产物写到哪了。
pub const WRAP_UP_TOOLS: [&str; 5] = [
    "write_artifact_file",
    "write_file",
    "edit_file",
    "read_own_card",
    // 终局提交：收尾窗里也必须放行——被拒等于焊死唯一的交卷出口
    "submit_result",
];

// ── 流程风控（自研 Plan+Receipt 体系专属）──

/// RePlan 全盘重规划次数上限。
///
/// 防重规划死循环：每一轮重规划都重跑一遍计划校验，次数不限就是死循环。
pub const MAX_REPLANS: usize = 2;

/// 单份计划的步数上限。
///
/// 避免生成过度庞大、不可执行的计划——步数越多单步越粗，验收标准越糊。
pub const MAX_PLAN_STEPS: usize = 8;

/// 终稿自检的轮次间隔（轮）。
///
/// 每隔这么多轮自动触发一次终稿校验；模型提交交付时强制自检，不受间隔限制。
pub const FINAL_SELFCHECK_ROUND_GAP_DEFAULT: u32 = 8;

/// 终稿自检轮次间隔上限。
pub const FINAL_SELFCHECK_ROUND_GAP_CAP: u32 = 100;

/// Verifier 审计失败后的修复重试预算上限。
///
/// 超过这个次数还失败的任务属硬阻塞，如实汇报比继续烧 token 更省。
pub const VERIFIER_RETRY_MAX_CAP: u32 = 2;
/// verifier 拒绝后的修复重试预算默认（bot-config 未配置 `verifier_retry_max` 时）。
pub const VERIFIER_RETRY_MAX_DEFAULT: u32 = 1;

/// 联网搜索单次返回条数上限（硬顶）。
pub const SEARCH_MAX_RESULTS_CAP: u32 = 10;
/// 联网搜索单次返回条数下限。
pub const SEARCH_MAX_RESULTS_MIN: u32 = 1;
/// 联网搜索未声明条数时的默认值（Tavily 主流推荐 6 条）。
pub const SEARCH_MAX_RESULTS_DEFAULT: u32 = 6;

/// ask_user 单次执行可问次数默认值（预算随运行传入，无独立的上下限闸）。
pub const ASK_BUDGET_DEFAULT: u8 = 3;

/// 工具重复调用闸：同一工具以**完全相同参数**连续调用达上限即拦截。
///
/// 3 是业界 doom-loop detection 的收敛值（Kilocode / hermes-agent 同数）：
/// 1 次是正常调用，2 次可能是参数没改对的重试，第 3 次同参已无信息量——
/// 再跑下去只是烧预算，出路要么换方法要么问用户。
pub const REPEAT_GATE_MAX_IDENTICAL: usize = 3;

/// 重复闸转问用户的等待秒数。
///
/// 刻意短于 ask_user 的 24h：闸场景是「模型卡死」而非「征询需求」，无人
/// 应答时按假设（就此打住收尾）让回合快速落地，比挂住整个循环更对。
pub const REPEAT_GATE_ASK_TIMEOUT_SECS: u64 = 300;

/// 重复闸豁免表：表内工具连续相同调用不计数。
///
/// 豁免原则 = 纯读 / 轮询 / 状态探测——这类调用重查是合法语义（等子 agent
/// 出结果、等 UI 变化、跨时间重取）。未列出的工具默认受闸，含 MCP 动态名
/// 工具（MCP 重复调用是典型死循环形态）；实机误报往表里加名字即可。
pub const REPEAT_GATE_EXEMPT_TOOLS: &[&str] = &[
    // 提问走 ask_engine 自己的预算，不归本闸管
    "ask_user",
    // 轮询 / 等待型
    "check_subagent",
    "wait_for_element",
    "screenshot",
    // 状态探测
    "lookup_receipt",
    "list_windows",
    "ui_inspect",
    "get_current_time",
    "list_services",
    // 纯读文件 / 清单
    "read_text_file",
    "grep_files",
    "list_files",
    "ast_inspect",
    "read_own_card",
    "query_tasks",
    "query_single_task",
    "apps_list",
    "list_reminders",
    "recall_facts",
    "search_skills",
];

// ── 技能配额 ──

/// 技能步数闸默认值：**只用于 auto（DSL 调度器）模式的死循环防护**——
/// DSL 靠「run 变 Failed」感知步骤失败，无限循环就是死循环。interactive
/// 模式不设步数闸（连续失败判死兜着）。
pub const SKILL_DEFAULT_MAX_STEPS: usize = 100;

/// 技能步数声明上限（frontmatter `max_steps` 能声明到的最大值）。
pub const SKILL_MAX_STEPS_LIMIT: usize = 200;

/// 技能绝对寿命上限（秒）：启动到此刻的硬顶，**含 Paused 等确认的时间**。
///
/// 不是性能预算（技能没有墙钟），是 Paused 槽位的泄漏保护：等确认的技能
/// 不判过期就永久占着同名技能的槽，那个会话不再回来就挡死别的会话。
pub const SKILL_MAX_LIFETIME_SECS: u64 = 3600;

/// 技能预算软警告：步数余量阈值（剩余步数 ≤ 总步数的这个比例即提醒）。
pub const SKILL_BUDGET_WARN_STEPS_DIVISOR: usize = 10;
/// 技能预算软警告：步数余量阈值钳制区间。
pub const SKILL_BUDGET_WARN_STEPS_CLAMP: (usize, usize) = (1, 5);

// ── 子 agent 编排 ──

/// 子 agent 全局并发上限。
pub const SUBAGENT_MAX_GLOBAL_RUNNING: usize = 3;
/// 同一主会话同时运行的子 agent 上限。
pub const SUBAGENT_MAX_PER_SESSION_RUNNING: usize = 2;

/// `check_subagent` 单次等待上限（毫秒）。
pub const SUBAGENT_CHECK_WAIT_MS_CAP: u64 = 600_000;

/// 子 agent 停滞超时（秒）：这么久没有任何 LLM 流增量、工具开始或返回，判为假死停掉。
///
/// 子 agent 没有墙钟，这是它唯一的时间维度。工具执行期看门狗挂起判定
/// （tool_in_flight 标记，见 `tool_guard::set_subagent_tool_in_flight`）：
/// run_python 单调用上限同为 600s（`PY_MAX_TIMEOUT_SECS`，与阈值零余量，
/// 两个数必须一起动），靠标记兜住误杀窗——工具各有自己的超时上限，
/// 标记不会永久占住。
pub const SUBAGENT_STALL_TIMEOUT_SECS: u64 = 600;

// ── 语音操控 ──

/// 语音回合单轮输出 max_tokens 上限：语音指令短、答复宜短，只收紧不放大
/// （条目级更小值保留）；聊天档不受影响。上限过小可能截断工具调用 JSON，
/// 由 `finalize` 的 max_tokens 续跑兜底；调大需有实测证据。
pub const VOICE_MAX_TOKENS: u32 = 2048;

/// 语音会话改动类动作预算：一轮语音指令里最多执行多少个 mutating 桌面动作
/// （ui_click / ui_type / ui_key）。语音多一层识别误差，预算比普通轮的工具
/// 调用安全网紧两个量级——跑飞了要能停。
pub const VC_MAX_MUTATING_ACTIONS: u32 = 12;

/// 语音会话一轮语音指令最多转交聊天助手的次数：转交会启动拥有完整聊天
/// 工具面的后台会话，每轮只放行一次，防止语音回合连续转交绕过语音档
/// 收窄的能力面。
pub const VC_MAX_HANDOFFS_PER_TURN: u32 = 1;

/// 语音会话一轮里动作后反馈截图最多附几张（含批量结束后的终帧）。
/// 与单张字节上限一起把每轮视觉上下文的内存与 token 开销框住。
pub const VC_MAX_ACTION_SHOTS_PER_TURN: u32 = 4;

/// 语音会话单张截图的 PNG 字节上限：超过就逐级缩宽重编码，仍超则放弃附图。
pub const VC_SHOT_MAX_BYTES: usize = 1536 * 1024;

/// 语音回合最长运行时间（秒）：一轮语音指令从发起到强制停止的墙钟预算
/// （设计口径：一轮最多 12 个改动类动作、最长 3 分钟）。
pub const VC_TURN_TIMEOUT_SECS: u32 = 180;
