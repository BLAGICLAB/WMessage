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

use tauri::AppHandle;

use crate::vc::context;

/// 一轮语音指令的在册守卫：活着 = 语音会话口径生效（范围闸 / 预算 /
/// 语音确认口径）；被 drop 即注销并清掉两处内存槽。
pub(crate) struct VcTurnGuard(String);

impl Drop for VcTurnGuard {
    fn drop(&mut self) {
        crate::vc::unregister_vc_session(&self.0);
        // 残留槽位兜底：正常路径由请求装配 take（读后即焚），错误路径在这里清
        context::discard_pending_shot(&self.0);
        context::discard_pending_context(&self.0);
    }
}

/// 前置检查 + 装配 + 登记 + 暂存。**检查全过了才登记**：Err 路径零副作用。
pub(crate) async fn begin_vc_turn<R: tauri::Runtime>(
    app: &AppHandle<R>,
    session_id: &str,
    transcript: &str,
) -> Result<VcTurnGuard, String> {
    let transcript = transcript.trim();
    if transcript.is_empty() {
        return Err("没有识别到语音内容".into());
    }
    if !crate::ui::ui_enabled(app).await {
        return Err("语音操控以「允许机器人操作桌面界面」开关为前置：请先到设置页打开它。".into());
    }
    let outcome = context::assemble(app).await?;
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
    Ok(VcTurnGuard(session_id.to_string()))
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
        let guard = src
            .split("impl Drop for VcTurnGuard")
            .nth(1)
            .and_then(|s| s.split('}').next())
            .expect("VcTurnGuard 必须实现 Drop");
        for needle in [
            "unregister_vc_session",
            "discard_pending_shot",
            "discard_pending_context",
        ] {
            assert!(guard.contains(needle), "guard 的 Drop 必须调用 {needle}");
        }
    }

    /// guard 的 Drop 真正清登记与两处槽位（不只写在源码里）
    #[test]
    fn guard_drop_unregisters_session_and_clears_staged_slots() {
        let sid = format!("vc-guard-{}", std::process::id());
        crate::vc::register_vc_session(&sid);
        crate::vc::reset_turn_budget(&sid);
        context::stage_pending_shot(&sid, vec![1, 2, 3]);
        context::stage_pending_context(&sid, "〔屏幕上下文〕测试".into());
        assert!(crate::vc::is_vc_session(Some(&sid)));
        {
            let _guard = VcTurnGuard(sid.clone());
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

    /// 空转录直接拒绝，且不留任何登记（Err 路径零副作用）
    #[tokio::test]
    async fn empty_transcript_is_rejected_without_registration() {
        let app = tauri::test::mock_app();
        let handle = app.handle().clone();
        let sid = format!("vc-empty-{}", std::process::id());
        let r = begin_vc_turn(&handle, &sid, "   ").await;
        assert!(r.is_err(), "空转录必须拒绝");
        assert!(
            !crate::vc::is_vc_session(Some(&sid)),
            "失败路径不许留下登记"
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
        let r = begin_vc_turn(&handle, &sid, "把这句话发出去").await;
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
