//! 语音操控转交聊天助手：语音档只放行桌面工具，遇到联网 / 写文件 / 建任务等
//! 复杂任务时由语音模型调用本工具，新建一条聊天会话并在后台以聊天档执行。
//!
//! 边界：
//! - 只在语音会话可用（schema 不挂进聊天档，这里再按在册判定拒非语音调用）；
//! - 只负责建会话 + 起后台回合，不等结果：语音回合立刻收尾回一句「已交给聊天助手」；
//! - 转交内容写进新会话的第一条用户消息，聊天助手带自己的完整提示与工具面执行。

use tauri::Emitter;

use crate::audit::AuditLevel;
use crate::bot::registry::ToolResult;

/// 转交任务正文上限（字符）：模型会把用户原话复述进去，截断防超长撑爆聊天首轮
const MAX_REQUEST_CHARS: usize = 4000;
/// 补充背景上限（字符）
const MAX_CONTEXT_CHARS: usize = 2000;
/// 新会话标题前缀与正文长度（字符，含省略号）
const TITLE_PREFIX: &str = "语音转交：";
const TITLE_BODY_CHARS: usize = 20;

/// 按字符裁剪（不切在多字节字符中间）：超长时末尾补省略号，总长不超过 `max`
fn clip_chars(s: &str, max: usize) -> String {
    if max == 0 {
        return String::new();
    }
    let mut chars = s.chars();
    let head: String = chars.by_ref().take(max).collect();
    if chars.next().is_none() {
        return head;
    }
    let mut out: String = head.chars().take(max - 1).collect();
    out.push('…');
    out
}

/// 解析工具参数：request 必填非空，context 可选；超长按上限裁剪
pub(crate) fn parse_handoff_args(args: &str) -> Result<(String, Option<String>), String> {
    let v = crate::bot::parse_args(args);
    let request = v
        .get("request")
        .and_then(|r| r.as_str())
        .map(str::trim)
        .unwrap_or("");
    if request.is_empty() {
        return Err("request 缺失：把用户要做的事写清楚再转交".into());
    }
    let context = v
        .get("context")
        .and_then(|c| c.as_str())
        .map(str::trim)
        .filter(|c| !c.is_empty())
        .map(|c| clip_chars(c, MAX_CONTEXT_CHARS));
    Ok((clip_chars(request, MAX_REQUEST_CHARS), context))
}

/// 新会话标题：取 request 首个非空行前 20 字，加「语音转交：」前缀
pub(crate) fn handoff_title(request: &str) -> String {
    let first_line = request
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("");
    let body = clip_chars(first_line, TITLE_BODY_CHARS);
    if body.is_empty() {
        TITLE_PREFIX.trim_end_matches('：').to_string()
    } else {
        format!("{TITLE_PREFIX}{body}")
    }
}

/// 聊天助手看到的用户消息：任务正文 + 可选补充背景
pub(crate) fn handoff_prompt(request: &str, context: Option<&str>) -> String {
    match context.map(str::trim).filter(|c| !c.is_empty()) {
        Some(ctx) => format!("{request}\n\n补充背景（语音操控转交时的屏幕/对话）：\n{ctx}"),
        None => request.to_string(),
    }
}

/// 建一条聊天会话行（标题按任务生成）：独立于语音会话，聊天列表可见
pub(crate) async fn create_handoff_session<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    request: &str,
) -> Result<crate::db::BotSession, String> {
    let title = handoff_title(request);
    crate::db::lock::with_write_conn(app, move |conn| {
        crate::db::bot_session_create_inner(conn, Some(title))
    })
    .await
}

/// 后台运行新会话的聊天回合：成功静默，失败（含 busy）记 `voice.handoff_failed`
fn spawn_handoff_run(app: tauri::AppHandle, chat_sid: String, content: String) {
    tauri::async_runtime::spawn(async move {
        let msg_id = crate::db::bot_history::new_bot_msg_id();
        let outcome = crate::bot_chat::bot_chat_entry(
            &app,
            Some(chat_sid.clone()),
            content,
            msg_id,
            None,
            None,
            None,
        )
        .await;
        let failure = match outcome {
            Ok(r) if !r.busy => None,
            Ok(_) => Some("会话正忙（busy）".to_string()),
            Err(e) => Some(e.message()),
        };
        if let Some(err) = failure {
            crate::audit::write_event(
                &app,
                AuditLevel::Warn,
                "voice.handoff_failed",
                &[
                    ("target_session", chat_sid.clone()),
                    ("error", crate::bot::truncate_for_log(&err, 160)),
                ],
            );
        }
    });
}

/// 语音会话守卫：只有本轮在册的语音会话可转交（聊天 / 子 agent / 无会话拒）
pub(crate) fn handoff_guard(session_id: Option<&str>) -> Result<&str, String> {
    match session_id.filter(|s| !s.is_empty()) {
        Some(sid) if crate::vc::is_vc_session(Some(sid)) => Ok(sid),
        _ => Err("⚠️ hand_off_to_chat 只能在语音操控会话里使用。".into()),
    }
}

pub(crate) async fn tool_hand_off_to_chat(
    app: &tauri::AppHandle,
    args: &str,
    session_id: Option<&str>,
) -> ToolResult {
    let sid = match handoff_guard(session_id) {
        Ok(sid) => sid,
        Err(msg) => {
            // 聊天侧 schema 不挂本工具，强猜名字调过来才走到这里：留痕便于排障
            if session_id.is_some_and(|s| !s.is_empty()) && !crate::vc::is_vc_session(session_id) {
                crate::audit::write_event(
                    app,
                    AuditLevel::Warn,
                    "voice.handoff_denied",
                    &[("tool", "hand_off_to_chat".to_string())],
                );
            }
            return ToolResult::denied(msg);
        }
    };
    let (request, context) = match parse_handoff_args(args) {
        Ok(v) => v,
        Err(e) => return ToolResult::error(e, Vec::new()),
    };
    let session = match create_handoff_session(app, &request).await {
        Ok(s) => s,
        Err(e) => {
            crate::audit::write_event(
                app,
                AuditLevel::Warn,
                "voice.handoff_failed",
                &[("error", crate::bot::truncate_for_log(&e, 160))],
            );
            return ToolResult::error(format!("转交失败：{e}"), Vec::new());
        }
    };
    let content = handoff_prompt(&request, context.as_deref());
    let title = session.title.clone();
    crate::audit::write_event(
        app,
        AuditLevel::Info,
        "voice.handoff_to_chat",
        &[
            ("session", sid.to_string()),
            ("target_session", session.id.clone()),
            ("chars", request.chars().count().to_string()),
        ],
    );
    if let Err(e) = app.emit_to(
        "main",
        "chat-session-added",
        serde_json::json!({
            "sessionId": session.id,
            "title": title,
            "createdAt": session.created_at,
            "updatedAt": session.updated_at,
        }),
    ) {
        log::warn!(target: "bot::tools::handoff", "广播 chat-session-added 失败：{e}");
    }
    spawn_handoff_run(app.clone(), session.id, content);
    ToolResult::ok(
        format!(
            "已转交给聊天助手（会话「{title}」）。请只用一句话回复用户：已交给聊天助手，完成后可在聊天里查看。"
        ),
        Vec::new(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 参数解析：request 必填，空/缺/非字符串拒；context 可选且去空白
    #[test]
    fn parse_args_requires_request_and_keeps_optional_context() {
        let (req, ctx) =
            parse_handoff_args(r#"{"request":"  查一下明天的天气  ","context":" 当前在浏览器 "}"#)
                .unwrap();
        assert_eq!(req, "查一下明天的天气");
        assert_eq!(ctx.as_deref(), Some("当前在浏览器"));

        let (req, ctx) = parse_handoff_args(r#"{"request":"写个周报"}"#).unwrap();
        assert_eq!(req, "写个周报");
        assert_eq!(ctx, None);

        let (_, ctx) = parse_handoff_args(r#"{"request":"写个周报","context":"   "}"#).unwrap();
        assert_eq!(ctx, None, "空白 context 视作未提供");

        for bad in ["", "{}", r#"{"request":"   "}"#, r#"{"request":123}"#] {
            let err = parse_handoff_args(bad).unwrap_err();
            assert!(err.contains("request"), "缺 request 要给出自查提示：{err}");
        }
    }

    /// 超长正文按字符裁剪且不切坏多字节
    #[test]
    fn long_request_and_context_are_clipped_by_chars() {
        let long = "查".repeat(MAX_REQUEST_CHARS + 10);
        let (req, _) = parse_handoff_args(&format!(r#"{{"request":"{long}"}}"#)).unwrap();
        assert_eq!(req.chars().count(), MAX_REQUEST_CHARS);
        assert!(req.ends_with('…'));
        assert!(req.chars().count() <= MAX_REQUEST_CHARS);

        let long_ctx = "背".repeat(MAX_CONTEXT_CHARS + 5);
        let (_, ctx) =
            parse_handoff_args(&format!(r#"{{"request":"做","context":"{long_ctx}"}}"#)).unwrap();
        let ctx = ctx.unwrap();
        assert_eq!(ctx.chars().count(), MAX_CONTEXT_CHARS);
        assert!(ctx.ends_with('…'));
    }

    /// 标题只取首行、限长，带「语音转交：」前缀；空白兜底
    #[test]
    fn title_uses_first_line_with_prefix() {
        assert_eq!(
            handoff_title("帮我查一下明天北京到上海的机票价格\n还有高铁"),
            "语音转交：帮我查一下明天北京到上海的机票价格"
        );
        assert_eq!(handoff_title("  第一行  \n第二行"), "语音转交：第一行");
        assert_eq!(handoff_title("   \n  "), "语音转交");
        let t = handoff_title(&"长".repeat(50));
        assert_eq!(
            t,
            format!("语音转交：{}…", "长".repeat(TITLE_BODY_CHARS - 1))
        );
    }

    /// 转交消息正文：无背景只含任务；有背景追加说明段
    #[test]
    fn prompt_includes_task_and_optional_context() {
        assert_eq!(handoff_prompt("整理桌面文件", None), "整理桌面文件");
        assert_eq!(handoff_prompt("整理桌面文件", Some("  ")), "整理桌面文件");
        let p = handoff_prompt("整理桌面文件", Some("当前在访达 Downloads"));
        assert!(p.starts_with("整理桌面文件"), "{p}");
        assert!(p.contains("当前在访达 Downloads"), "{p}");
    }

    /// 只有本轮在册的语音会话可转交：普通聊天 / 无会话 / 空 id 一律拒
    #[test]
    fn guard_rejects_non_voice_sessions() {
        assert!(handoff_guard(None).is_err());
        assert!(handoff_guard(Some("")).is_err());
        assert!(handoff_guard(Some("chat-x")).is_err());
        let sid = format!("vc-handoff-{}", std::process::id());
        crate::vc::register_vc_session(&sid);
        assert_eq!(handoff_guard(Some(&sid)).as_deref(), Ok(sid.as_str()));
        crate::vc::unregister_vc_session(&sid);
        assert!(handoff_guard(Some(&sid)).is_err(), "注销后必须回到拒绝");
    }

    /// 建会话：落 chat 档会话行（不是 voice / 不是子 agent），标题按任务生成
    #[tokio::test]
    async fn create_handoff_session_inserts_a_chat_session() {
        let app = tauri::test::mock_app();
        let handle = app.handle().clone();
        // 共享测试库首开 DDL 可能在并行测试里撞锁：与既有 DB 测试同款先预热
        {
            let _g = crate::db::lock_db_write();
            let _ = crate::db::open_db(&handle).expect("预热开库");
        }
        let s = create_handoff_session(&handle, "帮我写一份周报\n包含本周进展")
            .await
            .expect("建会话成功");
        assert!(s.title.starts_with("语音转交："), "{}", s.title);
        assert!(s.title.contains("帮我写一份周报"), "{}", s.title);
        let conn = crate::db::open_db(&handle).expect("开库");
        let kind: String = conn
            .query_row(
                "SELECT session_kind FROM bot_sessions WHERE id = ?1",
                [&s.id],
                |r| r.get(0),
            )
            .expect("会话行应存在");
        assert_eq!(kind, "chat", "转交目标是普通聊天会话");
    }

    /// 接线守卫：工具表、处理器、范围、语音提示、事件名都在位
    #[test]
    fn handoff_is_wired_end_to_end() {
        let schemas = include_str!("../registry/schemas.rs");
        for needle in [
            "SCHEMA_HAND_OFF_TO_CHAT",
            "name: \"hand_off_to_chat\"",
            "call_hand_off_to_chat",
            "VOICE_ONLY_TOOLS",
        ] {
            assert!(schemas.contains(needle), "schemas.rs 缺 {needle}");
        }
        let handlers = include_str!("../registry/handlers.rs");
        assert!(handlers.contains("tool_hand_off_to_chat"));
        let prompt = crate::prompts::VOICE_SYSTEM_PROMPT;
        assert!(prompt.contains("hand_off_to_chat"));
        let src = include_str!("handoff.rs");
        for event in [
            "voice.handoff_to_chat",
            "voice.handoff_failed",
            "voice.handoff_denied",
            "chat-session-added",
        ] {
            assert!(src.contains(event), "handoff.rs 缺事件 {event}");
        }
    }
}
