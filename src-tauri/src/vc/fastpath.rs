//! 语音操控本地命令快车道：高频、整句明确的指令在调模型之前直接执行。
//!
//! 识别出的转录先做整句匹配：命中「切换窗口 / 滚动」时不经模型循环、不读
//! 屏幕树与截图，经 dispatch 同一套钩子 / 规则闸 / 审计 / trace 调用既有桌面
//! 工具（只关闭动作反馈——快车道不调模型，无需回灌差分与截图），再按普通语音
//! 回合的顺序落行与广播事件——浮窗和语音记录页无需特判。整句匹配不中、目标
//! 窗口找不到或有歧义时一律回落模型：宁可慢一点让模型结合屏幕理解，也不猜着
//! 执行。
//!
//! 停止与超时覆盖快车道：入口在尝试快车道之前就创建 StopGuard 与语音回合
//! 超时看门狗；快车道在落行前检查停止标志（停止时不执行动作，回落模型循环
//! 走标准停止出口），落行后若收到停止请求则跳过动作直接收尾。

use tauri::AppHandle;

use crate::bot::registry::ToolStatus;
use crate::error::{CommandError, CommandResult};
use crate::ui::UiWindow;

/// 默认滚动行数（与 `ui_scroll` 工具默认值同口径）
const DEFAULT_SCROLL_LINES: u8 = 5;
/// 「一页」折算行数：`ui_scroll` 只认行数，快车道按常见列表页高度折算
const PAGE_SCROLL_LINES: u32 = 20;
/// 单次滚动上限（与 `ui_scroll` 工具 clamp 上限同口径）
const MAX_SCROLL_LINES: u32 = 30;

/// 滚动方向
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ScrollDirection {
    Up,
    Down,
}

/// 整句解析出的本地命令
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum FastCommand {
    SwitchWindow {
        query: String,
    },
    Scroll {
        direction: ScrollDirection,
        lines: u8,
    },
}

/// 解析出窗口目标后的可执行动作
#[derive(Clone, Debug)]
enum FastAction {
    SwitchWindow(UiWindow),
    Scroll {
        window: UiWindow,
        direction: ScrollDirection,
        lines: u8,
    },
}

const TRIM_CHARS: &[char] = &[
    '。', '！', '？', '，', '、', '；', '：', '…', ',', '!', '?', '.', ';', ':', '「', '」', '“',
    '”', '"', '\'', '‘', '’',
];

fn trim_punct_spaces(s: &str) -> &str {
    s.trim_matches(|c: char| c.is_whitespace() || TRIM_CHARS.contains(&c))
}

/// 口语客套前缀 / 语气后缀（整句匹配前剥掉，不碰实义词）
const POLITE_PREFIXES: &[&str] = &[
    "请帮我",
    "麻烦帮我",
    "请帮忙",
    "帮我一下",
    "帮我",
    "给我",
    "帮忙",
    "麻烦",
    "请",
];

const POLITE_SUFFIXES: &[&str] = &["谢谢", "好吗", "麻烦你了", "吧", "一下"];

/// 转录归一：小写、去首尾标点空白、剥客套前后缀、折叠空白。
pub(crate) fn normalize_transcript(input: &str) -> String {
    let mut s = trim_punct_spaces(&input.trim().to_lowercase()).to_string();
    loop {
        let before = s.clone();
        for prefix in POLITE_PREFIXES {
            if let Some(rest) = s.strip_prefix(prefix) {
                let rest =
                    rest.trim_start_matches(|c: char| c.is_whitespace() || c == '，' || c == ',');
                if !rest.is_empty() {
                    s = rest.to_string();
                }
                break;
            }
        }
        for suffix in POLITE_SUFFIXES {
            if let Some(rest) = s.strip_suffix(suffix) {
                let rest =
                    rest.trim_end_matches(|c: char| c.is_whitespace() || c == '，' || c == ',');
                if !rest.is_empty() {
                    s = rest.to_string();
                }
                break;
            }
        }
        s = trim_punct_spaces(&s).to_string();
        if s == before {
            break;
        }
    }
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// 本地停止词白名单：仅当有已绑定在途语音回合且整句精确匹配时生效
const LOCAL_STOP_PHRASES: &[&str] = &["停", "停下", "停止", "取消", "算了", "别动了"];

/// 整句是否为本地停止词（归一后精确匹配，不做子串/前缀匹配）
pub(crate) fn is_local_stop_phrase(input: &str) -> bool {
    let normalized = normalize_transcript(input);
    !normalized.is_empty() && LOCAL_STOP_PHRASES.contains(&normalized.as_str())
}

/// 切窗口前缀（长的在前：先剥「切换到窗口」再试「切换到」）
const SWITCH_PREFIXES: &[&str] = &[
    "切换到窗口",
    "切换到应用",
    "切换到",
    "切到窗口",
    "切到应用",
    "切到",
    "切回",
    "切至",
    "换到",
    "换回",
    "回到",
    "返回到",
    "激活窗口",
    "激活",
    "聚焦到",
    "聚焦",
    "switch to ",
    "focus on ",
    "focus ",
];

/// 窗口查询词归一：去引号标点，去掉末尾泛称（「窗口」「应用」「app」）
fn normalize_window_query(raw: &str) -> String {
    let q = trim_punct_spaces(raw.trim()).to_string();
    let q = q
        .strip_suffix("窗口")
        .or_else(|| q.strip_suffix("应用"))
        .or_else(|| q.strip_suffix(" app"))
        .unwrap_or(&q);
    trim_punct_spaces(q).to_string()
}

const SCROLL_DOWN_PREFIXES: &[&str] = &[
    "往下滚动",
    "向下滚动",
    "往下滚",
    "向下滚",
    "往下滑",
    "向下滑",
    "往下翻",
    "向下翻",
    "下滚",
    "下翻",
    "scroll down ",
    "page down ",
];

const SCROLL_UP_PREFIXES: &[&str] = &[
    "往上滚动",
    "向上滚动",
    "往上滚",
    "向上滚",
    "往上滑",
    "向上滑",
    "往上翻",
    "向上翻",
    "上滚",
    "上翻",
    "scroll up ",
    "page up ",
];

const SCROLL_TO_BOTTOM: &[&str] = &[
    "滚到底",
    "滚动到底",
    "滚到底部",
    "滚动到底部",
    "滚到最下面",
    "滚动到最下面",
    "滚到最底",
    "滚到最底下",
    "scroll to bottom",
    "scroll to the bottom",
];

const SCROLL_TO_TOP: &[&str] = &[
    "滚到顶",
    "滚动到顶",
    "滚到顶部",
    "滚动到顶部",
    "滚到最上面",
    "滚动到最上面",
    "滚到最顶",
    "滚到最顶上",
    "scroll to top",
    "scroll to the top",
];

/// 解析整句转录：只有整句就是一条明确指令时才命中，避免把长句误吞。
pub(crate) fn parse_fast_command(input: &str) -> Option<FastCommand> {
    let s = normalize_transcript(input);
    if s.is_empty() {
        return None;
    }
    if SCROLL_TO_BOTTOM.contains(&s.as_str()) {
        return Some(FastCommand::Scroll {
            direction: ScrollDirection::Down,
            lines: MAX_SCROLL_LINES as u8,
        });
    }
    if SCROLL_TO_TOP.contains(&s.as_str()) {
        return Some(FastCommand::Scroll {
            direction: ScrollDirection::Up,
            lines: MAX_SCROLL_LINES as u8,
        });
    }
    if matches!(s.as_str(), "下一页" | "下页") {
        return Some(FastCommand::Scroll {
            direction: ScrollDirection::Down,
            lines: PAGE_SCROLL_LINES as u8,
        });
    }
    if matches!(s.as_str(), "上一页" | "上页") {
        return Some(FastCommand::Scroll {
            direction: ScrollDirection::Up,
            lines: PAGE_SCROLL_LINES as u8,
        });
    }
    if matches!(s.as_str(), "switch to" | "focus on" | "switch" | "focus") {
        return None;
    }
    for prefix in SWITCH_PREFIXES {
        if let Some(rest) = s.strip_prefix(prefix) {
            if prefix.ends_with(' ') && rest.is_empty() {
                return None;
            }
            let query = normalize_window_query(rest);
            if !query.is_empty() {
                return Some(FastCommand::SwitchWindow { query });
            }
            return None;
        }
    }
    for (prefixes, direction) in [
        (SCROLL_DOWN_PREFIXES, ScrollDirection::Down),
        (SCROLL_UP_PREFIXES, ScrollDirection::Up),
    ] {
        for prefix in prefixes {
            if let Some(rest) = s.strip_prefix(prefix) {
                if prefix.ends_with(' ') && rest.is_empty() {
                    return Some(FastCommand::Scroll {
                        direction,
                        lines: DEFAULT_SCROLL_LINES,
                    });
                }
                let lines = parse_scroll_amount(rest, direction)?;
                return Some(FastCommand::Scroll { direction, lines });
            }
        }
    }
    // 不带方向词的英文裸指令
    if s == "scroll down" || s == "page down" || s == "down" {
        return Some(FastCommand::Scroll {
            direction: ScrollDirection::Down,
            lines: DEFAULT_SCROLL_LINES,
        });
    }
    if s == "scroll up" || s == "page up" || s == "up" {
        return Some(FastCommand::Scroll {
            direction: ScrollDirection::Up,
            lines: DEFAULT_SCROLL_LINES,
        });
    }
    None
}

fn parse_endpoint(rest: &str, direction: ScrollDirection) -> Option<u8> {
    match direction {
        ScrollDirection::Down => {
            if matches!(
                rest,
                "到底" | "到最下面" | "到最底" | "到最底下" | "到最底部" | "到下面"
            ) {
                Some(MAX_SCROLL_LINES as u8)
            } else {
                None
            }
        }
        ScrollDirection::Up => {
            if matches!(
                rest,
                "到顶" | "到最上面" | "到最顶上" | "到顶部" | "到最顶" | "到上面"
            ) {
                Some(MAX_SCROLL_LINES as u8)
            } else {
                None
            }
        }
    }
}

fn parse_count(raw: &str) -> Option<u32> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    if s.chars().all(|c| c.is_ascii_digit()) {
        return s.parse::<u32>().ok();
    }
    parse_cn_number(s)
}

/// 中文数字解析（够用到三十：一..九、十、十一..十九、二十..二十九、三十）
fn parse_cn_number(s: &str) -> Option<u32> {
    let mut total = 0u32;
    let mut current = 0u32;
    let mut saw = false;
    for ch in s.chars() {
        let digit = match ch {
            '零' | '〇' => {
                saw = true;
                continue;
            }
            '一' => 1,
            '二' | '两' => 2,
            '三' => 3,
            '四' => 4,
            '五' => 5,
            '六' => 6,
            '七' => 7,
            '八' => 8,
            '九' => 9,
            '十' => {
                let prev = if current == 0 { 1 } else { current };
                total += 10 * prev;
                current = 0;
                saw = true;
                continue;
            }
            _ => return None,
        };
        current = digit;
        saw = true;
    }
    if !saw {
        return None;
    }
    Some(total + current)
}

fn parse_scroll_amount(rest: &str, direction: ScrollDirection) -> Option<u8> {
    let s = rest.trim();
    if s.is_empty() {
        return Some(DEFAULT_SCROLL_LINES);
    }
    if let Some(lines) = parse_endpoint(s, direction) {
        return Some(lines);
    }
    if s == "页" {
        return Some(PAGE_SCROLL_LINES as u8);
    }
    for suffix in ["lines", "line", "rows", "row", "行", "下", "格", "页"] {
        if let Some(num_raw) = s.strip_suffix(suffix) {
            let n = parse_count(num_raw)?;
            if n == 0 {
                return None;
            }
            let lines = if suffix == "页" {
                n.saturating_mul(PAGE_SCROLL_LINES)
            } else {
                n
            };
            return Some(lines.clamp(1, MAX_SCROLL_LINES) as u8);
        }
    }
    None
}

/// 候选窗口里按查询词唯一确定一扇：应用/标题完全相等 > 应用包含 > 标题包含；
/// 同分并列时只有唯一前台窗口能打破平局，否则返回 None（交给模型判断）。
fn resolve_window(query: &str, windows: &[UiWindow]) -> Option<UiWindow> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return None;
    }
    let mut best_score = 0u8;
    let mut best: Vec<&UiWindow> = Vec::new();
    for w in windows {
        let app = w.app.trim().to_lowercase();
        let title = w.title.trim().to_lowercase();
        let score = if app == q || title == q {
            100
        } else if app.contains(&q) {
            80
        } else if title.contains(&q) {
            60
        } else {
            continue;
        };
        if score > best_score {
            best_score = score;
            best.clear();
            best.push(w);
        } else if score == best_score {
            best.push(w);
        }
    }
    match best.as_slice() {
        [only] => Some((*only).clone()),
        many if many.len() > 1 => {
            let focused: Vec<_> = many.iter().filter(|w| w.focused).collect();
            if focused.len() == 1 {
                Some((*focused[0]).clone())
            } else {
                None
            }
        }
        _ => None,
    }
}

fn resolve_action(cmd: FastCommand, windows: &[UiWindow]) -> Option<FastAction> {
    match cmd {
        FastCommand::SwitchWindow { query } => {
            resolve_window(&query, windows).map(FastAction::SwitchWindow)
        }
        FastCommand::Scroll { direction, lines } => windows
            .iter()
            .find(|w| w.focused)
            .cloned()
            .map(|window| FastAction::Scroll {
                window,
                direction,
                lines,
            }),
    }
}

/// 命令对应的具名工具（用于查 per-tool 授权规则）
fn fast_tool_name(cmd: &FastCommand) -> &'static str {
    match cmd {
        FastCommand::SwitchWindow { .. } => "activate_window",
        FastCommand::Scroll { .. } => "ui_scroll",
    }
}

/// per-tool 授权规则（设置页规则卡）放行才走快车道：deny / ask 一律回落正常
/// 模型回合，由 dispatch 规则闸拒绝或弹确认，快车道不替用户绕过显式规则。
pub(crate) fn rule_permits_fast_path(rule: Option<crate::bot::ToolRuleAction>) -> bool {
    matches!(rule, None | Some(crate::bot::ToolRuleAction::Allow))
}

fn status_label(status: ToolStatus) -> &'static str {
    match status {
        ToolStatus::Ok => "ok",
        ToolStatus::Warn => "warn",
        ToolStatus::Error => "error",
        ToolStatus::Denied => "denied",
    }
}

async fn write_row<R: tauri::Runtime>(
    app: &AppHandle<R>,
    session_id: &str,
    role: &str,
    content: &str,
    client_msg_id: Option<&str>,
    refs_json: Option<&str>,
) -> CommandResult<()> {
    let row = crate::db::BotMsgRow {
        msg_id: client_msg_id.map(str::to_string),
        role: role.to_string(),
        content: content.to_string(),
        refs_json: if role == "assistant" {
            Some("[]".to_string())
        } else {
            refs_json.map(str::to_string)
        },
        thinking: None,
        tools_json: None,
        turn_status: if role == "assistant" {
            Some("completed".to_string())
        } else {
            None
        },
        file_changes_json: None,
        trace_id: None,
    };
    let row_for_event = row.clone();
    let sid = session_id.to_string();
    crate::db::lock::with_write_conn(app, move |conn| {
        crate::db::bot_history::bot_history_upsert_row_inner(conn, &sid, &row)
    })
    .await
    .map_err(CommandError::DbError)?;
    crate::bot::emit_row_upserted(app, Some(session_id), &row_for_event);
    Ok(())
}

/// 快车道预检通过后的执行任务：动作与审计用的命令名。
struct FastPathJob {
    action: FastAction,
    command_name: &'static str,
}

/// 快车道预检（runtime 泛型，MockRuntime 可直测）：整句解析 → 停止标志 →
/// UI 总开关 → 规则闸 → 窗口枚举与目标解析 → 停止标志复查。
/// 任一前置不满足都零副作用回落/报错；返回 `Some` 才进入落行与执行。
async fn fast_path_preflight<R: tauri::Runtime>(
    app: &AppHandle<R>,
    content: &str,
    stop: &crate::bot::StopGuard,
) -> CommandResult<Option<FastPathJob>> {
    let Some(cmd) = parse_fast_command(content) else {
        return Ok(None);
    };
    // 已收到停止：不产生任何副作用，回落正常语音回合走标准停止出口
    if stop.stopped() {
        return Ok(None);
    }
    if !crate::ui::ui_enabled(app).await {
        return Err(CommandError::VcUiAutomationOff);
    }
    if !rule_permits_fast_path(crate::bot::tool_rule_for(app, fast_tool_name(&cmd))) {
        return Ok(None);
    }
    let windows = match tauri::async_runtime::spawn_blocking(crate::ui::list_windows).await {
        Ok(Ok(w)) => w,
        Ok(Err(_)) | Err(_) => return Ok(None),
    };
    let command_name = match &cmd {
        FastCommand::SwitchWindow { .. } => "switch_window",
        FastCommand::Scroll { .. } => "scroll",
    };
    let Some(action) = resolve_action(cmd, &windows) else {
        return Ok(None);
    };
    // 等窗口枚举回来期间可能已收到停止：仍在落行前，保持零副作用回落
    if stop.stopped() {
        return Ok(None);
    }
    Ok(Some(FastPathJob {
        action,
        command_name,
    }))
}

/// 语音回合入口的本地命令尝试：返回 `Some` 表示已完成（不调模型），
/// `None` 表示未命中可执行命令（回落正常语音模型回合，零副作用）。
/// dispatch 绑定 Wry AppHandle，故本入口与 bot_chat_entry 同为具体 runtime。
pub(crate) async fn try_voice_fast_path(
    app: &AppHandle,
    session_id: &str,
    turn_id: &str,
    content: &str,
    client_msg_id: &str,
    refs_json: Option<&str>,
    stop: &crate::bot::StopGuard,
) -> CommandResult<Option<crate::bot::BotChatResult>> {
    let Some(job) = fast_path_preflight(app, content, stop).await? else {
        return Ok(None);
    };
    let FastPathJob {
        action,
        command_name,
    } = job;
    // 快车道不读屏：命中后该回合预取不再可能被消费，立刻丢掉
    crate::vc::context::clear_turn_prefetch(turn_id);
    let started = std::time::Instant::now();
    let _vc_guard = crate::vc::runner::begin_vc_fast_turn(app, session_id, content);
    crate::vc::runner::retitle_voice_session(app, session_id, content)
        .await
        .map_err(CommandError::Internal)?;
    let tool_activity = crate::vc::r#override::tool_started();
    crate::voice::bind_tracked_turn(app, turn_id, session_id);
    let _fence = crate::voice::VoiceTurnFence::bind(turn_id, session_id);
    let mut voice_guard = crate::voice::VoiceTurnGuard::new(app.clone(), turn_id, session_id);
    write_row(
        app,
        session_id,
        "user",
        content,
        Some(client_msg_id),
        refs_json,
    )
    .await?;
    let trace = crate::bot::ToolCallTrace {
        turn: None,
        tool_call_id: Some(format!("fastpath-{turn_id}")),
    };
    let (reply, outcome) = if stop.stopped() {
        ("⏹ 已停止".to_string(), "stopped")
    } else {
        match action {
            FastAction::SwitchWindow(w) => {
                let args = serde_json::json!({ "windowId": w.id }).to_string();
                let res = crate::bot::execute_tool_fast_path(
                    app,
                    "activate_window",
                    &args,
                    Some(stop),
                    &trace,
                )
                .await;
                let outcome = status_label(res.status);
                let text = if res.status.is_success() {
                    format!("已切换到「{}」（{}）", w.title, w.app)
                } else {
                    res.text
                };
                (text, outcome)
            }
            FastAction::Scroll {
                window,
                direction,
                lines,
            } => {
                let dir = match direction {
                    ScrollDirection::Up => "up",
                    ScrollDirection::Down => "down",
                };
                let args = serde_json::json!({
                    "windowId": window.id,
                    "direction": dir,
                    "lines": lines,
                })
                .to_string();
                let res =
                    crate::bot::execute_tool_fast_path(app, "ui_scroll", &args, Some(stop), &trace)
                        .await;
                let outcome = status_label(res.status);
                let text = if res.status.is_success() {
                    format!(
                        "已{} {} 行（窗口「{}」）",
                        if dir == "up" { "上滚" } else { "下滚" },
                        lines,
                        window.title
                    )
                } else {
                    res.text
                };
                (text, outcome)
            }
        }
    };
    drop(tool_activity);
    // 与正常回合同序：终态先广播（浮窗进入 done 等终稿），助手行随后补齐正文
    voice_guard.finish_completed_unconditional();
    write_row(app, session_id, "assistant", &reply, None, None).await?;
    crate::audit::write_event(
        app,
        crate::audit::AuditLevel::Info,
        "vc.fast_path",
        &[
            ("session", session_id.to_string()),
            ("command", command_name.to_string()),
            ("result", outcome.to_string()),
            ("ms", started.elapsed().as_millis().to_string()),
        ],
    );
    Ok(Some(crate::bot::BotChatResult {
        text: reply,
        task_refs: Vec::new(),
        busy: false,
        trace_id: None,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn win(id: &str, app: &str, title: &str, focused: bool) -> UiWindow {
        UiWindow {
            id: id.into(),
            app: app.into(),
            app_id: None,
            pid: 1,
            title: title.into(),
            focused,
        }
    }

    #[test]
    fn parses_window_switch_phrases() {
        for (input, query) in [
            ("切到 Chrome", "chrome"),
            ("请帮我切换到微信窗口。", "微信"),
            ("切换到「终端」", "终端"),
            ("切回 Slack", "slack"),
            ("回到 Finder", "finder"),
            ("激活飞书", "飞书"),
            ("switch to Visual Studio Code", "visual studio code"),
            ("focus on Slack", "slack"),
        ] {
            assert_eq!(
                parse_fast_command(input),
                Some(FastCommand::SwitchWindow {
                    query: query.to_string()
                }),
                "「{input}」应解析为切窗口"
            );
        }
        assert_eq!(parse_fast_command("帮我打开计算器"), None);
        assert_eq!(parse_fast_command("切换到"), None);
        assert_eq!(parse_fast_command("switch to "), None);
    }

    #[test]
    fn parses_scroll_direction_and_amount() {
        let sc = |input: &str, direction: ScrollDirection, lines: u8| {
            assert_eq!(
                parse_fast_command(input),
                Some(FastCommand::Scroll { direction, lines }),
                "「{input}」"
            );
        };
        sc("往下滚", ScrollDirection::Down, 5);
        sc("请帮我向下滚动 10 行。", ScrollDirection::Down, 10);
        sc("往上滚三下", ScrollDirection::Up, 3);
        sc("上一页", ScrollDirection::Up, 20);
        sc("下一页", ScrollDirection::Down, 20);
        sc("往下滚一页", ScrollDirection::Down, 20);
        sc("滚到底", ScrollDirection::Down, 30);
        sc("滚到最上面", ScrollDirection::Up, 30);
        sc("往下滚 99 行", ScrollDirection::Down, 30);
        sc("scroll down 3 lines", ScrollDirection::Down, 3);
        sc("scroll up", ScrollDirection::Up, 5);
        assert_eq!(parse_fast_command("滚动"), None);
        assert_eq!(parse_fast_command("往下滚然后点击确定"), None);
        assert_eq!(parse_fast_command("往下滚 0 行"), None);
        assert_eq!(parse_fast_command("往上滚一点"), None);
    }

    #[test]
    fn per_tool_rules_deny_or_ask_fall_back_to_model() {
        use crate::bot::ToolRuleAction;
        assert!(rule_permits_fast_path(None));
        assert!(rule_permits_fast_path(Some(ToolRuleAction::Allow)));
        assert!(
            !rule_permits_fast_path(Some(ToolRuleAction::Deny)),
            "规则 deny 必须让快车道回落模型（由 dispatch 规则闸拒绝）"
        );
        assert!(
            !rule_permits_fast_path(Some(ToolRuleAction::Ask)),
            "规则 ask 必须让快车道回落模型（由 dispatch 弹确认）"
        );
        assert_eq!(
            fast_tool_name(&FastCommand::SwitchWindow {
                query: "chrome".into()
            }),
            "activate_window"
        );
        assert_eq!(
            fast_tool_name(&FastCommand::Scroll {
                direction: ScrollDirection::Down,
                lines: 5
            }),
            "ui_scroll"
        );
    }

    #[test]
    fn resolves_unique_window_or_falls_back() {
        let mut windows = vec![
            win("1:0", "Google Chrome", "Google – 搜索", true),
            win("2:0", "微信", "微信", false),
            win("3:0", "Finder", "下载", false),
            win("4:0", "微信", "文件传输助手", false),
        ];
        assert_eq!(
            resolve_window("chrome", &windows).map(|w| w.id),
            Some("1:0".into())
        );
        assert_eq!(
            resolve_window("文件传输助手", &windows).map(|w| w.id),
            Some("4:0".into())
        );
        assert!(
            resolve_window("微信", &windows).is_none(),
            "两扇微信窗平票且都不在前台"
        );
        // 平票里唯一在前台的那扇可以打破平局
        windows[3].focused = true;
        assert_eq!(
            resolve_window("微信", &windows).map(|w| w.id),
            Some("4:0".into())
        );
        assert!(resolve_window("不存在的窗口", &windows).is_none());
        assert!(resolve_window("   ", &windows).is_none());
    }

    #[test]
    fn resolves_scroll_target_from_focused_window() {
        let windows = vec![
            win("1:0", "Google Chrome", "Google", true),
            win("2:0", "微信", "微信", false),
        ];
        let action = resolve_action(
            FastCommand::Scroll {
                direction: ScrollDirection::Down,
                lines: 3,
            },
            &windows,
        )
        .expect("有前台窗口时应解析到滚动目标");
        match action {
            FastAction::Scroll {
                window,
                direction,
                lines,
            } => {
                assert_eq!(window.id, "1:0");
                assert_eq!(direction, ScrollDirection::Down);
                assert_eq!(lines, 3);
            }
            _ => panic!("应为滚动动作"),
        }
        let none_focused = vec![win("2:0", "微信", "微信", false)];
        assert!(
            resolve_action(
                FastCommand::Scroll {
                    direction: ScrollDirection::Down,
                    lines: 3,
                },
                &none_focused,
            )
            .is_none(),
            "没有前台外部窗口时回落模型"
        );
    }

    #[tokio::test]
    async fn unmatched_transcript_returns_none_without_side_effects() {
        let app = tauri::test::mock_app();
        let handle = app.handle().clone();
        let sid = format!("vc-fast-none-{}", std::process::id());
        let stop = crate::bot::StopGuard::new(&handle, true, Some(sid.clone()));
        let res = fast_path_preflight(&handle, "帮我整理桌面", &stop).await;
        assert!(res.is_ok(), "未命中必须安静回落");
        assert!(res.unwrap().is_none());
        assert!(!crate::vc::is_vc_session(Some(&sid)));
    }

    #[tokio::test]
    #[allow(clippy::await_holding_lock)]
    async fn matched_command_with_ui_off_is_rejected_without_registration() {
        let app = tauri::test::mock_app();
        let handle = app.handle().clone();
        let _g = crate::ui::UI_FLAG_TEST_LOCK
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        let dir = crate::paths::flags_dir(&handle);
        let _ = std::fs::remove_file(dir.join("ui-enabled.flag"));
        let sid = format!("vc-fast-uioff-{}", std::process::id());
        let stop = crate::bot::StopGuard::new(&handle, true, Some(sid.clone()));
        let res = fast_path_preflight(&handle, "往下滚", &stop).await;
        match res {
            Err(CommandError::VcUiAutomationOff) => {}
            Err(_) => panic!("UI 总开关未开必须按 VcUiAutomationOff 拒绝"),
            Ok(_) => panic!("UI 总开关未开返回了 Ok"),
        }
        assert!(!crate::vc::is_vc_session(Some(&sid)));
    }

    /// 停止标志已置位：快车道在落行前安静回落，不执行动作、不登记会话
    #[tokio::test]
    async fn stopped_turn_falls_back_without_side_effects() {
        let app = tauri::test::mock_app();
        let handle = app.handle().clone();
        let sid = format!("vc-fast-stopped-{}", std::process::id());
        let stop = crate::bot::StopGuard::new(&handle, true, Some(sid.clone()));
        stop.force_stop();
        let res = fast_path_preflight(&handle, "往下滚", &stop).await;
        assert!(res.is_ok());
        assert!(res.unwrap().is_none(), "停止后必须回落正常语音回合");
        assert!(!crate::vc::is_vc_session(Some(&sid)));
    }

    #[test]
    fn production_code_wires_fast_path_to_dispatch_gates_and_events() {
        let src = include_str!("fastpath.rs");
        let prod = src.split("#[cfg(test)]").next().expect("生产段");
        for needle in [
            "begin_vc_fast_turn",
            "retitle_voice_session",
            "bind_tracked_turn",
            "VoiceTurnFence::bind",
            "VoiceTurnGuard::new",
            "finish_completed_unconditional",
            "emit_row_upserted",
            "execute_tool_fast_path",
            "ToolCallTrace",
            "StopGuard",
            "vc.fast_path",
            "ui_enabled",
            "tool_rule_for",
            "rule_permits_fast_path",
            "clear_turn_prefetch",
        ] {
            assert!(prod.contains(needle), "快车道生产代码必须接线 {needle}");
        }
        assert!(
            !prod.contains("crate::bot::tool_activate_window(")
                && !prod.contains("crate::bot::tool_ui_scroll("),
            "快车道不得再直调桌面工具绕过 dispatch 钩子与审计"
        );
        let chat = include_str!("../bot_chat.rs");
        let entry = chat
            .split("pub(crate) async fn bot_chat_entry(")
            .nth(1)
            .expect("bot_chat_entry 必须存在");
        let fast = entry
            .find("try_voice_fast_path")
            .expect("bot_chat_entry 必须尝试本地命令快车道");
        let begin = entry.find("begin_vc_turn").expect("正常语音回合入口");
        assert!(
            fast < begin,
            "快车道必须排在正常语音回合装配之前（否则先读屏就失去快车道的意义）"
        );
        let guard = entry.find("ChatGuard::acquire").expect("会话守卫");
        assert!(guard < fast, "快车道必须在会话防重入守卫之后");
        let stop = entry
            .find("StopGuard::new")
            .expect("bot_chat_entry 必须创建停止守卫");
        assert!(
            stop < fast,
            "停止守卫与超时看门狗必须在快车道之前创建，快车道才受停止约束"
        );
    }

    #[test]
    fn local_stop_phrase_requires_exact_whitelist_after_normalization() {
        for hit in [
            "停",
            "停下",
            "停止",
            "取消",
            "算了",
            "别动了",
            "  停下！ ",
            "「停止」。",
            "取消，",
            "别动了!!",
            "请帮我停下",
        ] {
            assert!(is_local_stop_phrase(hit), "应命中白名单：{hit}");
        }
        for miss in [
            "",
            "   ",
            "取消订阅",
            "停下这个视频",
            "停止音乐",
            "算了算了",
            "别动",
            "停车",
            "停下 这个视频",
        ] {
            assert!(!is_local_stop_phrase(miss), "不得误拦非整句：{miss}");
        }
    }
}
