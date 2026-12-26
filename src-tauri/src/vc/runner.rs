//! 一轮语音指令的发起与在册守卫。
//!
//! 生产入口是 `begin_vc_turn`：在聊天命令（`bot_chat_entry`）收到语音回合
//! 标识后、用户行落库前调用——前置检查（非空转录 / UI 自动化总开关）→
//! 装配屏幕上下文（前台窗口树 + 尽力截图；无外部前台窗口时跳过并给模型
//! 无上下文说明）→ 登记语音会话 → 清零动作预算 → 暂存屏幕上下文文本与截图。
//! **检查全过了才登记**：Err 路径零副作用。
//!
//! 返回的 guard 由聊命令持有到回合结束：Drop 注销语音会话，并清掉发送链
//! 没取走的截图 / 屏幕上下文槽（错误路径不遗漏）。
//!
//! 另一个入口是 `vc_voice_session`：给前端取一条独立语音会话（`session_kind =
//! 'voice'`，不进聊天会话列表），空闲窗口内复用、超时轮换；语音回合的会话 id
//! 来自这里，而不是当前聊天会话。

use std::sync::{Mutex, OnceLock};
use std::time::Instant;
use tauri::AppHandle;

use crate::error::{CommandError, CommandResult};
use crate::vc::context;

/// 一轮语音指令的在册守卫：活着 = 语音会话口径生效（范围闸 / 预算 /
/// 语音确认口径）；被 drop 即注销并清掉两处内存槽与该回合预取槽。
pub(crate) struct VcTurnGuard {
    session_id: String,
    turn_id: Option<String>,
}

impl VcTurnGuard {
    fn new(session_id: &str, turn_id: Option<&str>) -> Self {
        Self {
            session_id: session_id.to_string(),
            turn_id: turn_id.map(str::to_string),
        }
    }
}

impl Drop for VcTurnGuard {
    fn drop(&mut self) {
        crate::vc::unregister_vc_session(&self.session_id);
        // 残留槽位兜底：正常路径由请求装配 take（读后即焚），错误路径在这里清
        context::discard_pending_shot(&self.session_id);
        context::discard_pending_context(&self.session_id);
        if let Some(turn_id) = &self.turn_id {
            context::clear_turn_prefetch(turn_id);
        }
    }
}

/// 预取消费审计：只记回合、结论与预取年龄（不含界面内容 / 图片）
fn audit_prefetch<R: tauri::Runtime>(app: &AppHandle<R>, turn_id: &str, result: &str, age_ms: u64) {
    crate::audit::write_event(
        app,
        crate::audit::AuditLevel::Info,
        "vc.prefetch",
        &[
            ("turn", turn_id.to_string()),
            ("result", result.to_string()),
            ("age_ms", age_ms.to_string()),
        ],
    );
}

/// 前置检查 + 装配 + 登记 + 暂存。**检查全过了才登记**：Err 路径零副作用。
pub(crate) async fn begin_vc_turn<R: tauri::Runtime>(
    app: &AppHandle<R>,
    session_id: &str,
    turn_id: &str,
    transcript: &str,
) -> Result<VcTurnGuard, String> {
    let transcript = transcript.trim();
    if transcript.is_empty() {
        context::clear_turn_prefetch(turn_id);
        return Err("没有识别到语音内容".into());
    }
    if !crate::ui::ui_enabled(app).await {
        context::clear_turn_prefetch(turn_id);
        return Err("语音操控以「允许机器人操作桌面界面」开关为前置：请先到设置页打开它。".into());
    }
    if let Err(e) = retitle_voice_session(app, session_id, transcript).await {
        context::clear_turn_prefetch(turn_id);
        return Err(e);
    }
    let context_t0 = Instant::now();
    let outcome = match context::resolve_prefetch(app, turn_id).await {
        context::PrefetchOutcome::Hit { ctx, age_ms } => {
            audit_prefetch(app, turn_id, "hit", age_ms);
            let context_ms = context_t0.elapsed().as_millis() as u64;
            crate::vc::latency::note_context(turn_id, "hit", age_ms, context_ms);
            context::ContextOutcome::Ready(ctx)
        }
        context::PrefetchOutcome::Blocked { message, age_ms } => {
            audit_prefetch(app, turn_id, "blocked", age_ms);
            let context_ms = context_t0.elapsed().as_millis() as u64;
            crate::vc::latency::note_context(turn_id, "blocked", age_ms, context_ms);
            return Err(message);
        }
        context::PrefetchOutcome::Fallback { result, age_ms } => {
            audit_prefetch(app, turn_id, result, age_ms);
            let assembled = context::assemble(app).await.inspect_err(|_| {
                let context_ms = context_t0.elapsed().as_millis() as u64;
                crate::vc::latency::note_context(turn_id, result, age_ms, context_ms);
            })?;
            let context_ms = context_t0.elapsed().as_millis() as u64;
            crate::vc::latency::note_context(turn_id, result, age_ms, context_ms);
            assembled
        }
    };
    crate::vc::register_vc_session(session_id);
    crate::vc::reset_turn_budget(session_id);
    match outcome {
        context::ContextOutcome::Ready(ctx) => {
            if let Some(png) = &ctx.screenshot_png {
                context::stage_pending_shot(session_id, png.clone());
            } else {
                crate::audit::write_event(
                    app,
                    crate::audit::AuditLevel::Info,
                    "vc.capture_skipped",
                    &[
                        ("session", session_id.to_string()),
                        ("reason", "screenshot_unavailable".into()),
                    ],
                );
            }
            context::stage_pending_context(session_id, context::format_screen_context(&ctx));
        }
        context::ContextOutcome::Skipped(reason) => {
            // 焦点在 wmessage 自己窗口 / 桌面无外部窗口：不读任何界面，回合照常
            // 继续，给模型说明如何改用窗口清单定位目标
            crate::audit::write_event(
                app,
                crate::audit::AuditLevel::Info,
                "vc.capture_skipped",
                &[
                    ("session", session_id.to_string()),
                    ("reason", reason.as_str().to_string()),
                ],
            );
            context::stage_pending_context(session_id, context::format_skipped_context(reason));
        }
    }
    crate::audit::write_event(
        app,
        crate::audit::AuditLevel::Info,
        "vc.turn_start",
        &[
            ("session", session_id.to_string()),
            ("chars", transcript.chars().count().to_string()),
        ],
    );
    Ok(VcTurnGuard::new(session_id, Some(turn_id)))
}

/// 语音会话空闲轮换窗口：同一条语音会话闲置超过它，下一条指令开新会话
/// （语音是短交互，旧上下文不该一直带着；旧会话行仍留在库里）。
const VOICE_SESSION_IDLE_MS: i64 = 10 * 60 * 1000;

/// 新建语音会话的默认占位标题；首轮转录落库前按转录改写为摘要标题。
const VOICE_SESSION_DEFAULT_TITLE: &str = "语音操控";
/// 自动标题字符上限（超长第 20 位用省略号）
const VOICE_SESSION_TITLE_MAX_CHARS: usize = 20;

/// 进程级当前语音会话槽：会话 id + 最近一次取用时刻（epoch ms）
struct VoiceSessionSlot {
    id: String,
    last_used_ms: i64,
}

static VOICE_SESSION_SLOT: OnceLock<Mutex<Option<VoiceSessionSlot>>> = OnceLock::new();

fn voice_session_slot() -> &'static Mutex<Option<VoiceSessionSlot>> {
    VOICE_SESSION_SLOT.get_or_init(|| Mutex::new(None))
}

/// 语音会话自动标题：取转录首个非空行，压掉首尾空白并限长 20 字符
/// （超长取前 19 字符加省略号）；全空白返回 None（保留默认标题）。
fn voice_session_title(transcript: &str) -> Option<String> {
    let line = transcript.lines().map(str::trim).find(|l| !l.is_empty())?;
    let chars: Vec<char> = line.chars().collect();
    if chars.len() <= VOICE_SESSION_TITLE_MAX_CHARS {
        Some(line.to_string())
    } else {
        let mut out: String = chars[..VOICE_SESSION_TITLE_MAX_CHARS - 1].iter().collect();
        out.push('…');
        Some(out)
    }
}

/// 首轮语音转录落到会话标题：只改仍是默认占位标题的 voice 会话，失败上抛。
pub(crate) async fn retitle_voice_session<R: tauri::Runtime>(
    app: &AppHandle<R>,
    session_id: &str,
    transcript: &str,
) -> Result<(), String> {
    let Some(title) = voice_session_title(transcript) else {
        return Ok(());
    };
    let sid = session_id.to_string();
    crate::db::lock::with_write_conn(app, move |conn| {
        crate::db::bot_sessions::set_voice_session_default_title_inner(
            conn,
            &sid,
            VOICE_SESSION_DEFAULT_TITLE,
            &title,
        )
        .map(|_| ())
    })
    .await
}

/// 当前语音会话槽里若是被删的这条就清掉（下一条指令重新建会话）
pub(crate) fn forget_voice_session(id: &str) {
    let mut slot = voice_session_slot()
        .lock()
        .unwrap_or_else(|p| p.into_inner());
    if slot.as_ref().is_some_and(|s| s.id == id) {
        *slot = None;
    }
}

/// 清空全部语音记录时同时清掉进程级会话槽
pub(crate) fn forget_voice_session_slot() {
    *voice_session_slot()
        .lock()
        .unwrap_or_else(|p| p.into_inner()) = None;
}

/// 语音会话选择（纯逻辑 + 两个 I/O 闭包，单测锚点）：
/// 槽里有会话、未过空闲窗口、且库里行还在 → 复用；否则新建并占槽。
fn select_voice_session(
    slot: &mut Option<VoiceSessionSlot>,
    now_ms: i64,
    exists: impl Fn(&str) -> bool,
    create: impl FnOnce() -> Result<String, String>,
) -> Result<String, String> {
    if let Some(s) = slot.as_mut() {
        if now_ms.saturating_sub(s.last_used_ms) < VOICE_SESSION_IDLE_MS && exists(&s.id) {
            s.last_used_ms = now_ms;
            return Ok(s.id.clone());
        }
    }
    let id = create()?;
    *slot = Some(VoiceSessionSlot {
        id: id.clone(),
        last_used_ms: now_ms,
    });
    Ok(id)
}

/// 取当前语音会话（独立 `session_kind='voice'` 会话行）：空闲窗口内复用，
/// 否则新建。前端每条语音转录先调它拿会话 id，再以该会话发起 `bot_chat`。
#[tauri::command]
pub async fn vc_voice_session(app: AppHandle) -> CommandResult<String> {
    let now = crate::db::now_ms();
    tauri::async_runtime::spawn_blocking(move || {
        let conn = crate::db::open_db(&app).map_err(CommandError::from)?;
        let _g =
            crate::db::lock::lock_or_recover(&crate::db::DB_WRITE_LOCK, "vc::runner DB_WRITE_LOCK");
        let id = {
            let mut slot = voice_session_slot()
                .lock()
                .unwrap_or_else(|p| p.into_inner());
            select_voice_session(
                &mut slot,
                now,
                |sid| {
                    conn.query_row(
                        "SELECT 1 FROM bot_sessions WHERE id = ?1 AND session_kind = 'voice'",
                        [sid],
                        |_| Ok(()),
                    )
                    .is_ok()
                },
                || {
                    crate::db::bot_session_create_voice_inner(
                        &conn,
                        Some(VOICE_SESSION_DEFAULT_TITLE.into()),
                    )
                    .map(|s| s.id)
                },
            )
            .map_err(CommandError::DbError)?
        };
        conn.execute(
            "UPDATE bot_sessions SET updated_at = ?1 WHERE id = ?2",
            rusqlite::params![now, id],
        )
        .map_err(|e| CommandError::DbError(e.to_string()))?;
        Ok(id)
    })
    .await
    .map_err(|e| CommandError::Internal(format!("语音会话线程 join 失败：{e}")))?
}

/// 本地命令快车道的会话登记（不装配屏幕上下文）：调用方已通过 UI 总开关
/// 闸并解析出唯一可执行动作——这里只登记语音会话、清零动作预算并记
/// `vc.turn_start`（带 fast 标记），返回的 guard Drop 时注销会话。
pub(crate) fn begin_vc_fast_turn<R: tauri::Runtime>(
    app: &AppHandle<R>,
    session_id: &str,
    transcript: &str,
) -> VcTurnGuard {
    crate::vc::register_vc_session(session_id);
    crate::vc::reset_turn_budget(session_id);
    crate::audit::write_event(
        app,
        crate::audit::AuditLevel::Info,
        "vc.turn_start",
        &[
            ("session", session_id.to_string()),
            ("chars", transcript.chars().count().to_string()),
            ("fast", "true".to_string()),
        ],
    );
    VcTurnGuard::new(session_id, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 接线守卫：begin 必须真的登记会话、清零预算并暂存两处内存槽；
    /// guard 的 Drop 必须注销会话并清掉残槽。定义了没人调等于没有。
    #[test]
    fn begin_registers_and_guard_carries_cleanup() {
        let src = include_str!("runner.rs");
        let body = src
            .split("pub(crate) async fn begin_vc_turn")
            .nth(1)
            .and_then(|s| s.split("#[cfg(test)]").next())
            .expect("begin_vc_turn 必须存在");
        assert!(
            body.contains("register_vc_session"),
            "begin 必须登记语音会话（范围闸 / 预算 / 确认口径全靠它在册）"
        );
        assert!(
            body.contains("reset_turn_budget"),
            "begin 必须清零一轮的改动类动作预算"
        );
        assert!(
            body.contains("stage_pending_shot") && body.contains("stage_pending_context"),
            "begin 必须暂存本轮截图与屏幕上下文文本"
        );
        assert!(
            body.contains("ContextOutcome::Ready(ctx)")
                && body.contains("ContextOutcome::Skipped(reason)"),
            "begin 必须分别处理有上下文与跳过两种情况"
        );
        assert!(
            body.contains("retitle_voice_session(app, session_id, transcript)"),
            "begin 必须按首轮转录改写默认会话标题"
        );
        assert!(
            body.contains("context::resolve_prefetch(app, turn_id)"),
            "begin 必须按 turnId 消费预取上下文"
        );
        let hit = body
            .find("PrefetchOutcome::Hit")
            .expect("begin 必须处理预取命中");
        let fallback = body
            .find("PrefetchOutcome::Fallback")
            .expect("begin 必须处理预取回落");
        assert!(hit < fallback, "分支顺序：命中在前、回落兜底");
        let hit_arm = &body[hit..fallback];
        assert!(
            !hit_arm.contains("assemble(") && !hit_arm.contains("capture_window_png"),
            "预取命中不得再调 assemble 或重复截图"
        );
        assert!(
            body[fallback..].contains("context::assemble(app).await"),
            "预取未命中 / 过期 / 换窗 / 名单拒绝必须回落 assemble"
        );
        assert!(
            body[fallback..].contains("latency::note_context"),
            "回落装配必须记录 context_ms 延迟埋点（含失败路径）"
        );
        let guard = src
            .split("impl Drop for VcTurnGuard")
            .nth(1)
            .and_then(|s| s.split("\n}\n").next())
            .expect("VcTurnGuard 必须实现 Drop");
        for needle in [
            "unregister_vc_session",
            "discard_pending_shot",
            "discard_pending_context",
            "clear_turn_prefetch",
        ] {
            assert!(guard.contains(needle), "guard 的 Drop 必须调用 {needle}");
        }
    }

    /// 预取审计只带 turn / result / age_ms，不含界面内容或图片
    #[test]
    fn prefetch_audit_carries_only_turn_result_and_age() {
        let src = include_str!("runner.rs");
        let body = src
            .split("fn audit_prefetch")
            .nth(1)
            .and_then(|s| s.split("\n}\n").next())
            .expect("audit_prefetch 必须存在");
        assert!(body.contains("\"vc.prefetch\""), "预取审计事件名必须存在");
        for field in ["\"turn\"", "\"result\"", "\"age_ms\""] {
            assert!(body.contains(field), "预取审计缺字段 {field}");
        }
        for forbidden in ["tree_text", "screenshot", "transcript", "window"] {
            assert!(
                !body.contains(forbidden),
                "预取审计不得带界面内容或图片（{forbidden}）"
            );
        }
    }

    /// guard 的 Drop 真正清登记、两处槽位与回合预取槽（不只写在源码里）
    #[tokio::test]
    async fn guard_drop_unregisters_session_and_clears_staged_slots() {
        let _g = context::PREFETCH_TEST_LOCK.lock().await;
        let sid = format!("vc-guard-{}", std::process::id());
        let turn = format!("vc-guard-turn-{}", std::process::id());
        crate::vc::register_vc_session(&sid);
        crate::vc::reset_turn_budget(&sid);
        context::stage_pending_shot(&sid, vec![1, 2, 3]);
        context::stage_pending_context(&sid, "〔屏幕上下文〕测试".into());
        context::install_turn_prefetch_for_test(&turn);
        assert!(crate::vc::is_vc_session(Some(&sid)));
        assert!(context::turn_prefetch_present_for_test(&turn));
        {
            let _guard = VcTurnGuard::new(&sid, Some(&turn));
        }
        assert!(
            !crate::vc::is_vc_session(Some(&sid)),
            "guard drop 后语音会话必须注销"
        );
        assert!(
            context::take_pending_shot(&sid).is_none(),
            "guard drop 必须清掉残留截图"
        );
        assert!(
            context::take_pending_context(&sid).is_none(),
            "guard drop 必须清掉残留屏幕上下文"
        );
        assert!(
            !context::turn_prefetch_present_for_test(&turn),
            "guard drop 必须清掉该回合预取槽"
        );
    }

    /// 生产接线守卫：语音回合登记在会话守卫之后、用户行落库之前；
    /// 屏幕上下文在请求装配时取走（注入前）、只限用户回合
    #[test]
    fn production_chat_entry_begins_vc_turn_between_guard_and_user_row() {
        let chat = include_str!("../bot_chat.rs");
        assert!(
            chat.contains("voice_turn_id: Option<String>"),
            "bot_chat 命令必须接收语音回合标识"
        );
        let start = chat.find("async fn bot_chat_entry(").expect("入口函数起点");
        let body = &chat[start..];
        let end = body.find("\n}\n").map(|i| i + 3).unwrap_or(body.len());
        let entry = &body[..end];
        let guard = entry.find("ChatGuard::acquire").expect("会话守卫");
        let begin = entry.find("begin_vc_turn").expect("语音回合登记");
        let bind = entry.find("bind_tracked_turn").expect("语音回合绑定会话");
        let fence = entry
            .find("VoiceTurnFence::bind")
            .expect("语音回合必须登记事件信封映射");
        assert!(
            entry.contains("begin_vc_turn(app, sid, turn_id, &content)"),
            "bot_chat 必须把 voiceTurnId 传给 begin_vc_turn 以消费该回合预取"
        );
        let write = entry.find("user_turn_context").expect("用户行落库");
        assert!(
            guard < begin && begin < bind && bind < fence && fence < write,
            "顺序必须是 会话守卫 → begin_vc_turn → bind_tracked_turn → VoiceTurnFence → 用户行落库：\
             guard={guard} begin={begin} bind={bind} fence={fence} write={write}"
        );
        let stream = include_str!("../bot/stream_log.rs");
        assert!(
            stream.contains("active_voice_turn(sid)") && stream.contains("voiceTurnId"),
            "流式事件出口必须给语音回合盖 voiceTurnId 信封"
        );

        let flow = include_str!("../bot_chat/flow.rs");
        let ctx_take = flow
            .find("take_pending_context")
            .expect("请求装配必须取屏幕上下文");
        let inject = flow.find("build_injection(").expect("注入块装配");
        let shot = flow.find("take_pending_shot").expect("截图合并");
        assert!(
            ctx_take < inject && inject < shot,
            "屏幕上下文必须在注入前取走、截图文末合并：ctx={ctx_take} inject={inject} shot={shot}"
        );
        let before = &flow[ctx_take.saturating_sub(160)..ctx_take];
        assert!(
            before.contains("origin == TurnOrigin::User"),
            "屏幕上下文只在用户回合取走（汇报轮不消费）"
        );
        let inject_call = &flow[inject..inject + 240.min(flow.len() - inject)];
        assert!(
            inject_call.contains("vc_screen.as_deref()"),
            "build_injection 必须接收屏幕上下文"
        );
    }

    /// 自动标题：取首个非空行，空白返回 None，超长压到 20 字符（末尾省略号）
    #[test]
    fn voice_session_title_uses_first_nonempty_line_and_truncates() {
        assert_eq!(
            voice_session_title("  打开计算器  ").as_deref(),
            Some("打开计算器")
        );
        assert_eq!(
            voice_session_title("\n  \n 第一行\n第二行").as_deref(),
            Some("第一行")
        );
        assert_eq!(voice_session_title("   \n\t "), None);
        let long = "长".repeat(30);
        let title = voice_session_title(&long).expect("非空转录要有标题");
        assert_eq!(title.chars().count(), VOICE_SESSION_TITLE_MAX_CHARS);
        assert!(title.ends_with('…'));
        assert_eq!(
            title
                .chars()
                .take(VOICE_SESSION_TITLE_MAX_CHARS - 1)
                .collect::<String>(),
            "长".repeat(VOICE_SESSION_TITLE_MAX_CHARS - 1)
        );
    }

    /// 删除语音记录时清掉进程会话槽（匹配才清；清空全部无条件清）
    #[test]
    fn forget_voice_session_clears_only_matching_slot() {
        let slot = voice_session_slot();
        *slot.lock().unwrap_or_else(|p| p.into_inner()) = Some(VoiceSessionSlot {
            id: "v1".into(),
            last_used_ms: 1,
        });
        forget_voice_session("v2");
        assert_eq!(
            slot.lock()
                .unwrap_or_else(|p| p.into_inner())
                .as_ref()
                .map(|s| s.id.as_str()),
            Some("v1"),
            "删别的会话不得清当前槽"
        );
        forget_voice_session("v1");
        assert!(slot.lock().unwrap_or_else(|p| p.into_inner()).is_none());
        *slot.lock().unwrap_or_else(|p| p.into_inner()) = Some(VoiceSessionSlot {
            id: "v2".into(),
            last_used_ms: 2,
        });
        forget_voice_session_slot();
        assert!(slot.lock().unwrap_or_else(|p| p.into_inner()).is_none());
    }

    /// 快车道登记：只登记会话 / 清零预算 / 记 turn_start，不读屏不起截图；
    /// guard Drop 必须注销会话
    #[test]
    fn begin_vc_fast_turn_registers_without_screen_context() {
        let app = tauri::test::mock_app();
        let handle = app.handle().clone();
        let sid = format!("vc-fast-begin-{}", std::process::id());
        {
            let _guard = begin_vc_fast_turn(&handle, &sid, "往下滚");
            assert!(crate::vc::is_vc_session(Some(&sid)));
            assert!(
                crate::vc::consume_mutating(Some(&sid)).is_ok(),
                "预算清零后第一个动作应放行"
            );
        }
        assert!(!crate::vc::is_vc_session(Some(&sid)));

        let prod = include_str!("runner.rs")
            .split("#[cfg(test)]")
            .next()
            .expect("生产段");
        let body = prod
            .split("pub(crate) fn begin_vc_fast_turn")
            .nth(1)
            .expect("begin_vc_fast_turn 必须存在");
        for needle in ["register_vc_session", "reset_turn_budget", "vc.turn_start"] {
            assert!(body.contains(needle), "快车道登记必须调用 {needle}");
        }
        assert!(
            !body.contains("context::assemble") && !body.contains("stage_pending_shot"),
            "快车道不得读屏或截屏"
        );
    }

    /// 语音会话选择：窗口内且行在 → 复用；行被删 / 超空闲窗口 → 新建；
    /// 恰好到窗口边界算超时（严格小于才复用）
    #[test]
    fn select_voice_session_reuses_then_rotates_on_idle_or_missing_row() {
        let mut slot: Option<VoiceSessionSlot> = None;
        let created = std::cell::Cell::new(0usize);
        let create = || {
            let n = created.get() + 1;
            created.set(n);
            Ok::<String, String>(format!("v{n}"))
        };
        let t0 = 1_000_000i64;
        let first = select_voice_session(&mut slot, t0, |_| true, create).unwrap();
        assert_eq!(first, "v1");
        assert_eq!(created.get(), 1);

        // 空闲窗口内 + 行还在 → 复用，不新建
        let t1 = t0 + VOICE_SESSION_IDLE_MS - 1;
        let again = select_voice_session(&mut slot, t1, |sid| sid == "v1", create).unwrap();
        assert_eq!(again, "v1");
        assert_eq!(created.get(), 1, "窗口内复用不得新建会话");

        // 行不见了（库被清/删除）→ 立刻新建
        let second = select_voice_session(&mut slot, t1 + 1, |_| false, create).unwrap();
        assert_eq!(second, "v2");
        assert_eq!(created.get(), 2);

        // 恰好到空闲窗口边界 → 新建（严格小于才复用）
        let t2 = t1 + 1 + VOICE_SESSION_IDLE_MS;
        let third = select_voice_session(&mut slot, t2, |_| true, create).unwrap();
        assert_eq!(third, "v3");
        assert_eq!(created.get(), 3);

        // 新建失败返回 Err，不把半成品写进槽；下一次成功调用再建新会话
        let t3 = t2 + VOICE_SESSION_IDLE_MS + 1;
        let fail = || Err::<String, String>("db down".into());
        assert!(
            select_voice_session(&mut slot, t3, |_| true, fail).is_err(),
            "新建失败必须原样上抛"
        );
        let fourth = select_voice_session(&mut slot, t3 + 1, |_| true, create).unwrap();
        assert_eq!(fourth, "v4");
        assert_eq!(created.get(), 4);
    }

    /// 空转录直接拒绝，不留任何登记，且清掉该回合预取槽（Err 路径零副作用）
    #[tokio::test]
    async fn empty_transcript_is_rejected_without_registration() {
        let _g = context::PREFETCH_TEST_LOCK.lock().await;
        let app = tauri::test::mock_app();
        let handle = app.handle().clone();
        let sid = format!("vc-empty-{}", std::process::id());
        let turn = format!("vc-empty-turn-{}", std::process::id());
        context::install_turn_prefetch_for_test(&turn);
        let r = begin_vc_turn(&handle, &sid, &turn, "   ").await;
        assert!(r.is_err(), "空转录必须拒绝");
        assert!(
            !crate::vc::is_vc_session(Some(&sid)),
            "失败路径不许留下登记"
        );
        assert!(
            !context::turn_prefetch_present_for_test(&turn),
            "拒绝路径不得留下该回合预取槽"
        );
    }

    /// UI 自动化总开关未开时拒绝，且不留登记——语音操控以它为前置
    #[tokio::test]
    #[allow(clippy::await_holding_lock)]
    // 持锁跨 await 是本用例的意图：begin 全程要挡住并行的 ui::tests 动同一
    // flag 文件（各 #[tokio::test] 是独立运行时，锁只在测试进程内互斥）
    async fn ui_automation_off_is_rejected_without_registration() {
        let app = tauri::test::mock_app();
        let handle = app.handle().clone();
        // 与 ui::tests 互斥：下面要动它们共用的 flag 文件（并行删 flag 会打断
        // ui 用例的 enable→检查→disable 序列）
        let _g = crate::ui::UI_FLAG_TEST_LOCK
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        // 回到「关」：盘上可能残留别的测试留下的 flag（mock 数据目录进程内共享）
        let dir = crate::paths::flags_dir(&handle);
        let _ = std::fs::remove_file(dir.join("ui-enabled.flag"));
        let sid = format!("vc-uioff-{}", std::process::id());
        let r = begin_vc_turn(&handle, &sid, "turn-uioff", "把这句话发出去").await;
        assert!(r.is_err(), "总开关未开必须拒绝");
        let msg = r.err().unwrap();
        assert!(
            msg.contains("允许机器人操作桌面界面"),
            "拒绝文案必须指向设置页开关，收到：{msg}"
        );
        assert!(
            !crate::vc::is_vc_session(Some(&sid)),
            "失败路径不许留下登记"
        );
    }
}
