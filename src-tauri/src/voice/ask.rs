//! 语音作答提问卡：登记在途语音回合里的待答提问、解析一句语音为选项或假设并提交。
//!
//! 只服务于在途语音回合（`active_voice_turn` 有值）期间挂出的提问：登记入口在
//! ask_user 与 MCP elicitation 发出 `bot-ask` 之前；收口线程的终稿经
//! `resolve_voice_ask` 一次性提交或丢弃。解析优先级：假设短语 → 字母 → 序号 →
//! 选项原文 → 不明确；不明确绝不提交。审计 `vc.ask_voice` 只记结构字段，不记
//! 选项原文、问题原文、假设原文或转录。

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use tauri::{AppHandle, Runtime};

/// 作答意图标记的存活上限：按下/开口到终稿识别的窗口，超时惰性清理。
const ANSWER_INTENT_TTL: Duration = Duration::from_secs(90);

/// 假设短语白名单：归一后整句精确匹配。`忽略/跳过` 对 ask_user 语义是
/// 「按假设继续」，对 elicitation 语义是空串拒绝（由来源决定动作）。
const ASSUME_PHRASES: &[&str] = &[
    "按假设继续",
    "按假设",
    "按你的假设继续",
    "按你的假设",
    "按你假设",
    "跳过",
    "跳过这题",
    "跳过吧",
    "不回答",
    "不答",
    "忽略",
    "忽略这题",
    "你决定",
    "你来定",
    "你看着办",
    "随便",
    "默认",
    "按默认",
    "用默认",
    "assume",
    "skip",
    "ignore",
];

/// 作答口语前缀（长的在前；剥后为空不生效）
const ANSWER_PREFIXES: &[&str] = &[
    "我选", "我要", "就选", "那就", "选择", "选项", "回答", "答案", "选", "就", "要", "用",
];

/// 作答口语后缀（长的在前；剥后为空不生效）
const ANSWER_SUFFIXES: &[&str] = &["这一项", "选项", "那个", "这个", "项"];

/// 提问来源：决定提交走哪条通道，以及「按假设继续」的落点。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum VoiceAskSource {
    /// ask_user 提问（通知表 + `ask_respond` 内核）
    User,
    /// MCP elicitation（`elicit_respond`，空串 = 拒绝）
    Elicit,
}

impl VoiceAskSource {
    fn as_str(self) -> &'static str {
        match self {
            VoiceAskSource::User => "ask",
            VoiceAskSource::Elicit => "elicit",
        }
    }
}

/// 一条可语音作答的在途提问快照
#[derive(Debug, Clone)]
struct PendingVoiceAsk {
    question_id: String,
    session_id: String,
    /// 登记时的在途语音回合标识（作答时校验回合未更换）
    voice_turn_id: String,
    source: VoiceAskSource,
    /// 原始选项文本（字母由下标派生，不存储）
    options: Vec<String>,
    created_at: Instant,
}

/// 登记守卫：Drop 时按 qid 幂等注销（覆盖正常结束、早退、取消与展开）
pub(crate) struct PendingAskGuard(Option<String>);

impl Drop for PendingAskGuard {
    fn drop(&mut self) {
        if let Some(qid) = self.0.take() {
            pending_asks()
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&qid);
        }
    }
}

fn pending_asks() -> &'static Mutex<HashMap<String, PendingVoiceAsk>> {
    static ASKS: OnceLock<Mutex<HashMap<String, PendingVoiceAsk>>> = OnceLock::new();
    ASKS.get_or_init(|| Mutex::new(HashMap::new()))
}

/// 登记一条可语音作答的提问：仅当该会话存在在途语音回合才登记，否则是
/// no-op 守卫（普通聊天、任务卡、子 agent 与无语音回合的提问零变化）。
pub(crate) fn register(
    session_id: &str,
    qid: &str,
    source: VoiceAskSource,
    options: &[String],
) -> PendingAskGuard {
    let Some(voice_turn_id) = super::active_voice_turn(session_id) else {
        return PendingAskGuard(None);
    };
    pending_asks()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(
            qid.to_string(),
            PendingVoiceAsk {
                question_id: qid.to_string(),
                session_id: session_id.to_string(),
                voice_turn_id,
                source,
                options: options.to_vec(),
                created_at: Instant::now(),
            },
        );
    PendingAskGuard(Some(qid.to_string()))
}

/// 该会话当前是否有待答语音提问（PTT 按下与免提开口早退判定用）
pub(crate) fn has_pending_for_session(session_id: &str) -> bool {
    pending_asks()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .values()
        .any(|entry| entry.session_id == session_id)
}

/// 取该会话最早登记的待答提问（同会话理论至多一条）
fn find_pending(session_id: &str) -> Option<PendingVoiceAsk> {
    pending_asks()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .values()
        .filter(|entry| entry.session_id == session_id)
        .min_by_key(|entry| entry.created_at)
        .cloned()
}

fn answer_intents() -> &'static Mutex<HashMap<String, Instant>> {
    static INTENTS: OnceLock<Mutex<HashMap<String, Instant>>> = OnceLock::new();
    INTENTS.get_or_init(|| Mutex::new(HashMap::new()))
}

/// 标记本句是因待答提问才开录/开口的（提问在识别期间被点选或超时时，
/// 终稿按 Stale 丢弃而不是当新指令派发）。
pub(crate) fn arm_answer_intent(session_id: &str) {
    let now = Instant::now();
    let mut map = answer_intents().lock().unwrap_or_else(|e| e.into_inner());
    map.retain(|_, ts| now.saturating_duration_since(*ts) < ANSWER_INTENT_TTL);
    map.insert(session_id.to_string(), now);
}

/// 一次性消费作答意图标记（过期视为未标记）
fn take_answer_intent(session_id: &str) -> bool {
    let now = Instant::now();
    let mut map = answer_intents().lock().unwrap_or_else(|e| e.into_inner());
    map.retain(|_, ts| now.saturating_duration_since(*ts) < ANSWER_INTENT_TTL);
    map.remove(session_id).is_some()
}

/// 在途会话已解绑时兜底消费未过期作答意图：置过意图的句子仍须按 Stale 丢弃
fn take_stale_answer_intent() -> bool {
    let now = Instant::now();
    let mut map = answer_intents().lock().unwrap_or_else(|e| e.into_inner());
    map.retain(|_, ts| now.saturating_duration_since(*ts) < ANSWER_INTENT_TTL);
    let had = !map.is_empty();
    map.clear();
    had
}

/// 作答命中方式（审计 matched 字段）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum VoiceAskMatchKind {
    Label,
    Ordinal,
    Text,
}

impl VoiceAskMatchKind {
    fn as_str(self) -> &'static str {
        match self {
            VoiceAskMatchKind::Label => "label",
            VoiceAskMatchKind::Ordinal => "ordinal",
            VoiceAskMatchKind::Text => "text",
        }
    }
}

/// 一句语音的解析结果
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum VoiceAskMatch {
    Option {
        index: usize,
        kind: VoiceAskMatchKind,
    },
    Assume,
    /// "empty" | "no_match" | "out_of_range"
    Unclear {
        reason: &'static str,
    },
}

/// 剥离作答口语前后缀（循环，长的在前；剥后为空不生效，避免吃掉空串）
fn strip_answer_affixes(base: &str) -> String {
    let mut s = base.to_string();
    loop {
        let before = s.clone();
        for prefix in ANSWER_PREFIXES {
            if let Some(rest) = s.strip_prefix(prefix) {
                let rest = rest.trim();
                if !rest.is_empty() {
                    s = rest.to_string();
                }
                break;
            }
        }
        for suffix in ANSWER_SUFFIXES {
            if let Some(rest) = s.strip_suffix(suffix) {
                let rest = rest.trim();
                if !rest.is_empty() {
                    s = rest.to_string();
                }
                break;
            }
        }
        if s == before {
            break;
        }
    }
    s
}

/// 单字符字母 a/b/c/d（归一后已是小写）→ 0..=3
fn parse_label(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    if bytes.len() == 1 && (b'a'..=b'd').contains(&bytes[0]) {
        Some(usize::from(bytes[0] - b'a'))
    } else {
        None
    }
}

/// 阿拉伯数字或一~十
fn parse_number(s: &str) -> Option<usize> {
    let s = s.trim();
    if let Ok(n) = s.parse::<usize>() {
        return Some(n);
    }
    match s {
        "一" => Some(1),
        "二" => Some(2),
        "三" => Some(3),
        "四" => Some(4),
        "五" => Some(5),
        "六" => Some(6),
        "七" => Some(7),
        "八" => Some(8),
        "九" => Some(9),
        "十" => Some(10),
        _ => None,
    }
}

/// 序号短语 → 0-based 下标（「第一个 / 第1个 / 第一个选项 / 第一项 / 第1项 /
/// 第一 / 第1 / 1 / 一 / 选项一」同族；「第五个」等越界序号交给调用方判越界）
fn parse_ordinal(s: &str) -> Option<usize> {
    let trimmed = s.trim();
    let candidate = trimmed
        .strip_prefix('第')
        .or_else(|| trimmed.strip_prefix("选项"))
        .unwrap_or(trimmed);
    let candidate = candidate
        .strip_suffix("个选项")
        .or_else(|| candidate.strip_suffix("选项"))
        .or_else(|| candidate.strip_suffix('个'))
        .or_else(|| candidate.strip_suffix('项'))
        .unwrap_or(candidate);
    let n = parse_number(candidate)?;
    (n > 0).then(|| n - 1)
}

/// 整句解析语音作答（纯函数）：经 `normalize_transcript` 归一后按
/// 假设 → 字母 → 序号 → 选项原文 → 不明确 的顺序判定。
///
/// 边界：选项原文本身恰为 `A / 一 / 第一个` 等时字母与序号优先（可能选中另一项）；
/// 英文 A 被识别成同音字（诶/欸/啊）不在白名单，不猜。
pub(crate) fn parse_voice_ask_reply(input: &str, options: &[String]) -> VoiceAskMatch {
    let base = crate::vc::fastpath::normalize_transcript(input);
    if base.is_empty() {
        return VoiceAskMatch::Unclear { reason: "empty" };
    }
    if ASSUME_PHRASES.contains(&base.as_str()) {
        return VoiceAskMatch::Assume;
    }
    let stripped = strip_answer_affixes(&base);
    if let Some(index) = parse_label(&stripped) {
        return if index < options.len() {
            VoiceAskMatch::Option {
                index,
                kind: VoiceAskMatchKind::Label,
            }
        } else {
            VoiceAskMatch::Unclear {
                reason: "out_of_range",
            }
        };
    }
    if let Some(index) = parse_ordinal(&stripped).or_else(|| parse_ordinal(&base)) {
        return if index < options.len() {
            VoiceAskMatch::Option {
                index,
                kind: VoiceAskMatchKind::Ordinal,
            }
        } else {
            VoiceAskMatch::Unclear {
                reason: "out_of_range",
            }
        };
    }
    let normalized_option = |opt: &String| crate::vc::fastpath::normalize_transcript(opt);
    let by_base = options.iter().position(|opt| {
        let normalized = normalized_option(opt);
        !normalized.is_empty() && normalized == base
    });
    let by_stripped = options.iter().position(|opt| {
        let normalized = normalized_option(opt);
        !normalized.is_empty() && normalized == stripped
    });
    if let Some(index) = by_base.or(by_stripped) {
        return VoiceAskMatch::Option {
            index,
            kind: VoiceAskMatchKind::Text,
        };
    }
    VoiceAskMatch::Unclear { reason: "no_match" }
}

/// 语音作答的处理结果
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum VoiceAskOutcome {
    /// 无待答语音提问（或未处于语音回合）→ 调用方按原路径继续
    None,
    /// 已提交（选项原文 / 按假设继续 / elicitation 忽略）
    Answered,
    /// 有待答提问但本句不明确（PTT 保留提问；免提按原口径打断并派发新指令）
    Unclear,
    /// 提问已失效（会话已停止 / 回合已换 / 登记已消失）→ 丢弃本句，不提交也不派发
    Stale,
}

/// 写 `vc.ask_voice` 审计：只含结构字段（qid 前缀 / 来源 / 动作 / 命中方式 /
/// 下标 / 原因），不写选项原文、问题原文、假设原文或转录。
fn audit_ask_voice<R: Runtime>(
    app: &AppHandle<R>,
    entry: Option<&PendingVoiceAsk>,
    action: &str,
    matched: &str,
    index: Option<usize>,
    reason: &str,
) {
    let qid = entry
        .map(|e| {
            // qid 前缀取冒号后的随机段（如 elicit:uuid → uuid 前 8 位），
            // ask_user 的 uuid 无冒号，原样取前 8 位
            e.question_id
                .rsplit_once(':')
                .map(|(_, tail)| tail)
                .unwrap_or(e.question_id.as_str())
                .chars()
                .take(8)
                .collect::<String>()
        })
        .unwrap_or_else(|| "-".to_string());
    let source = entry.map(|e| e.source.as_str()).unwrap_or("-");
    let index = index
        .map(|i| i.to_string())
        .unwrap_or_else(|| "-".to_string());
    crate::audit::write_event(
        app,
        crate::audit::AuditLevel::Info,
        "vc.ask_voice",
        &[
            ("qid", qid),
            ("source", source.to_string()),
            ("action", action.to_string()),
            ("matched", matched.to_string()),
            ("index", index),
            ("reason", reason.to_string()),
        ],
    );
}

/// MCP elicitation 提交：等待方已不在（超时/已答/停止）按幂等落空返回 Ok(false)
fn elicit_submit(question_id: &str, text: String) -> Result<bool, String> {
    match crate::bot::mcp::elicit::elicit_respond(question_id.to_string(), text) {
        Ok(()) => Ok(true),
        Err(crate::error::CommandError::InvalidArgument { .. }) => Ok(false),
        Err(e) => Err(e.to_string()),
    }
}

/// 提交选项原文：User 走同步问答内核，Elicit 走 `elicit_respond`。
/// 返回 Ok(false) 表示等待方已不在（幂等落空），Err 表示真实写库/提交失败。
fn submit_option<R: Runtime>(
    app: &AppHandle<R>,
    entry: &PendingVoiceAsk,
    text: &str,
) -> Result<bool, String> {
    match entry.source {
        VoiceAskSource::User => crate::ask_engine::reply_task_question(
            app,
            &entry.question_id,
            crate::ask_engine::ACTION_ANSWER,
            Some(text),
        ),
        VoiceAskSource::Elicit => elicit_submit(&entry.question_id, text.to_string()),
    }
}

/// 提交「按假设继续」：User 走 assume，Elicit 走空串拒绝（dismiss）。
fn submit_assume<R: Runtime>(app: &AppHandle<R>, entry: &PendingVoiceAsk) -> Result<bool, String> {
    match entry.source {
        VoiceAskSource::User => crate::ask_engine::reply_task_question(
            app,
            &entry.question_id,
            crate::ask_engine::ACTION_ASSUME,
            None,
        ),
        VoiceAskSource::Elicit => elicit_submit(&entry.question_id, String::new()),
    }
}

/// 把一句语音终稿提交到在途待答提问。
///
/// 三重校验：`tracked_turn_session()` 是登记会话、`active_voice_turn` 仍等于
/// 登记 turn_id、会话未停止（`!is_session_stopped`）。任一不符返回 Stale 并丢句；
/// 解析不明确返回 Unclear 不提交；只有命中选项或假设才提交。
pub(crate) fn resolve_voice_ask<R: Runtime>(
    app: &AppHandle<R>,
    transcript: &str,
) -> VoiceAskOutcome {
    let Some(sid) = super::tracked_turn_session() else {
        if take_stale_answer_intent() {
            audit_ask_voice(app, None, "ignored", "-", None, "stale");
            return VoiceAskOutcome::Stale;
        }
        return VoiceAskOutcome::None;
    };
    let intent = take_answer_intent(&sid);
    let Some(entry) = find_pending(&sid) else {
        if intent {
            audit_ask_voice(app, None, "ignored", "-", None, "stale");
            return VoiceAskOutcome::Stale;
        }
        return VoiceAskOutcome::None;
    };
    if super::active_voice_turn(&sid).as_deref() != Some(entry.voice_turn_id.as_str()) {
        audit_ask_voice(app, Some(&entry), "ignored", "-", None, "stale");
        return VoiceAskOutcome::Stale;
    }
    if crate::bot::is_session_stopped(app, &sid) {
        audit_ask_voice(app, Some(&entry), "ignored", "-", None, "stopping");
        return VoiceAskOutcome::Stale;
    }
    match parse_voice_ask_reply(transcript, &entry.options) {
        VoiceAskMatch::Option { index, kind } => {
            let text = entry.options[index].as_str();
            match submit_option(app, &entry, text) {
                Ok(true) => {
                    audit_ask_voice(app, Some(&entry), "answer", kind.as_str(), Some(index), "-");
                    VoiceAskOutcome::Answered
                }
                Ok(false) => {
                    audit_ask_voice(app, Some(&entry), "ignored", "-", None, "stale");
                    VoiceAskOutcome::Stale
                }
                Err(e) => {
                    log::warn!(target: "voice::ask", "语音提交提问回答失败：{e}");
                    audit_ask_voice(
                        app,
                        Some(&entry),
                        "error",
                        kind.as_str(),
                        Some(index),
                        "submit_failed",
                    );
                    VoiceAskOutcome::Stale
                }
            }
        }
        VoiceAskMatch::Assume => {
            let action = match entry.source {
                VoiceAskSource::User => "assume",
                VoiceAskSource::Elicit => "ignore",
            };
            match submit_assume(app, &entry) {
                Ok(true) => {
                    audit_ask_voice(app, Some(&entry), action, "assume", None, "-");
                    VoiceAskOutcome::Answered
                }
                Ok(false) => {
                    audit_ask_voice(app, Some(&entry), "ignored", "-", None, "stale");
                    VoiceAskOutcome::Stale
                }
                Err(e) => {
                    log::warn!(target: "voice::ask", "语音提交提问假设失败：{e}");
                    audit_ask_voice(app, Some(&entry), "error", "assume", None, "submit_failed");
                    VoiceAskOutcome::Stale
                }
            }
        }
        VoiceAskMatch::Unclear { reason } => {
            audit_ask_voice(app, Some(&entry), "unclear", "-", None, reason);
            VoiceAskOutcome::Unclear
        }
    }
}

#[cfg(test)]
#[path = "ask_tests.rs"]
mod tests;
