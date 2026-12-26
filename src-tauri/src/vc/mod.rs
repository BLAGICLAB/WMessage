//! 语音操控（voice control）：用户说话，机器人看屏幕、替用户点击输入。
//!
//! 设计与依据见 `docs/VOICE-CONTROL-DESIGN-2026-12-23.md`（两档交互：按住说话 /
//! 免提会话；不常听、不直播屏幕）。模块分四层：
//! - 本文件：语音会话的进程级登记 + 回合预算（改动类动作 / 动作截图 / 转交
//!   次数）——会话在册时，桌面工具按「语音会话口径」过闸（不可逆动作一律
//!   确认、范围收紧、预算收紧）；
//! - `policy.rs`：纯函数内核（不可逆动作词表、确认口径）；
//! - `scope.rs`：语音会话的工具范围（纯函数）；
//! - `context.rs` / `runner.rs`：屏幕上下文装配与一轮指令的发起。
//!
//! 音频内核（采集 / VAD / SenseVoice ONNX 识别，见 `voice/` 与
//! `docs/VOICE-INPUT-DESIGN-2026-12-17.md`）与生产入口（`bot_chat` 的
//! `voiceTurnId` 经 `runner::begin_vc_turn` 登记）均已接线：登记表在册即生效，
//! 谁登记谁负责注销；普通聊天不登记，语音会话口径自然不触发。
//!
//! 边界（复用，不放宽）：桌面动作仍走 `bot_ui` 工具及四道闸；语音会话只是在
//! 其上**加严**确认、范围与预算，不新增动作通道。

use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock};

pub mod blocklist;
pub mod config;
pub mod context;
pub mod fastpath;
pub mod latency;
pub mod model;
pub mod r#override;
pub mod policy;
pub mod runner;
pub mod scope;
pub mod trace_shots;

/// 在册语音会话（聊天会话 id）。runner 在发起一轮前登记、回合结束注销；进程
/// 退出不持久——语音会话本来就是瞬时态。
static VC_SESSIONS: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();

fn sessions() -> &'static Mutex<HashSet<String>> {
    VC_SESSIONS.get_or_init(|| Mutex::new(HashSet::new()))
}

/// 登记一个语音会话
pub fn register_vc_session(session_id: &str) {
    sessions()
        .lock()
        .expect("语音会话登记表锁")
        .insert(session_id.to_string());
}

/// 注销一个语音会话（不存在时静默——幂等），并清掉它的预算计数与视觉判定缓存
pub fn unregister_vc_session(session_id: &str) {
    sessions()
        .lock()
        .expect("语音会话登记表锁")
        .remove(session_id);
    mutating_counts()
        .lock()
        .expect("语音会话预算锁")
        .remove(session_id);
    action_shot_counts()
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .remove(session_id);
    handoff_counts()
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .remove(session_id);
    crate::vc::model::clear_session_shot_decision(session_id);
}

/// 该工具调用是否发生在语音会话里
///
/// `session_id` 为 None（无会话上下文的调用）一律按普通调用处理。
pub fn is_vc_session(session_id: Option<&str>) -> bool {
    session_id
        .map(|sid| sessions().lock().expect("语音会话登记表锁").contains(sid))
        .unwrap_or(false)
}

// ── 改动类动作预算（方案 §3.2）──────────────────────────────────────────────

/// 语音会话内已执行的改动类动作数（按会话记账；预算常量在 bot::constants）
static VC_MUTATING_COUNTS: OnceLock<Mutex<HashMap<String, u32>>> = OnceLock::new();

fn mutating_counts() -> &'static Mutex<HashMap<String, u32>> {
    VC_MUTATING_COUNTS.get_or_init(|| Mutex::new(HashMap::new()))
}

/// 一轮语音指令开始时清零预算（一轮一个窗口；会话内多轮各自计）
pub fn reset_turn_budget(session_id: &str) {
    mutating_counts()
        .lock()
        .expect("语音会话预算锁")
        .insert(session_id.to_string(), 0);
    action_shot_counts()
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .insert(session_id.to_string(), 0);
    handoff_counts()
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .insert(session_id.to_string(), 0);
}

// ── 动作后反馈截图预算（每轮张数上限）─────────────────────────────────────

/// 各语音会话本轮已附的动作后截图张数（按会话记账；上限在 bot::constants）
static VC_ACTION_SHOT_COUNTS: OnceLock<Mutex<HashMap<String, u32>>> = OnceLock::new();

fn action_shot_counts() -> &'static Mutex<HashMap<String, u32>> {
    VC_ACTION_SHOT_COUNTS.get_or_init(|| Mutex::new(HashMap::new()))
}

/// 本轮动作后反馈截图是否还有额度（只查询不消费；非语音会话恒 true）
pub fn action_shot_available(session_id: Option<&str>) -> bool {
    let Some(sid) = session_id else {
        return true;
    };
    if !is_vc_session(Some(sid)) {
        return true;
    }
    let m = action_shot_counts()
        .lock()
        .unwrap_or_else(|p| p.into_inner());
    m.get(sid).copied().unwrap_or(0) < crate::bot::constants::VC_MAX_ACTION_SHOTS_PER_TURN
}

/// 记一张动作后反馈截图；超每轮上限返回 Err（调用方跳过附图并给模型说明）。
/// 非语音会话（None / 未登记）不计数、恒放行。
pub fn consume_action_shot(session_id: Option<&str>) -> Result<(), String> {
    let Some(sid) = session_id else {
        return Ok(());
    };
    if !is_vc_session(Some(sid)) {
        return Ok(());
    }
    let mut m = action_shot_counts()
        .lock()
        .unwrap_or_else(|p| p.into_inner());
    let used = m.entry(sid.to_string()).or_insert(0);
    if *used >= crate::bot::constants::VC_MAX_ACTION_SHOTS_PER_TURN {
        return Err(format!(
            "本轮动作后截图已达上限（{} 张），不再附图，可继续依据控件树文本操作",
            crate::bot::constants::VC_MAX_ACTION_SHOTS_PER_TURN
        ));
    }
    *used += 1;
    Ok(())
}

/// 记一笔改动类动作（ui_click / ui_type / ui_key）；超预算返回 Err，工具层
/// 以 denied 收口。非语音会话（None / 未登记）不计数、恒放行。
pub fn consume_mutating(session_id: Option<&str>) -> Result<(), String> {
    let Some(sid) = session_id else {
        return Ok(());
    };
    if !is_vc_session(Some(sid)) {
        return Ok(());
    }
    let mut m = mutating_counts().lock().expect("语音会话预算锁");
    let used = m.entry(sid.to_string()).or_insert(0);
    if *used >= crate::bot::constants::VC_MAX_MUTATING_ACTIONS {
        return Err(format!(
            "语音会话的改动类动作预算（{} 个）已用完：一轮指令最多执行这么多点击 / 输入 / 按键。\
             如确有需要，请让用户重新下一条指令。",
            crate::bot::constants::VC_MAX_MUTATING_ACTIONS
        ));
    }
    *used += 1;
    Ok(())
}

// ── 转交聊天助手预算（每轮次数上限）───────────────────────────────────────

/// 各语音会话本轮已转交聊天助手的次数（按会话记账；上限在 bot::constants）
static VC_HANDOFF_COUNTS: OnceLock<Mutex<HashMap<String, u32>>> = OnceLock::new();

fn handoff_counts() -> &'static Mutex<HashMap<String, u32>> {
    VC_HANDOFF_COUNTS.get_or_init(|| Mutex::new(HashMap::new()))
}

/// 本轮转交聊天助手是否还有额度（只查询不消费；非语音会话恒 true）
pub fn handoff_available(session_id: Option<&str>) -> bool {
    let Some(sid) = session_id else {
        return true;
    };
    if !is_vc_session(Some(sid)) {
        return true;
    }
    let m = handoff_counts().lock().unwrap_or_else(|p| p.into_inner());
    m.get(sid).copied().unwrap_or(0) < crate::bot::constants::VC_MAX_HANDOFFS_PER_TURN
}

/// 记一次转交聊天助手；超每轮上限返回 Err。非语音会话（None / 未登记）
/// 不计数、恒放行。
pub fn consume_handoff(session_id: Option<&str>) -> Result<(), String> {
    let Some(sid) = session_id else {
        return Ok(());
    };
    if !is_vc_session(Some(sid)) {
        return Ok(());
    }
    let mut m = handoff_counts().lock().unwrap_or_else(|p| p.into_inner());
    let used = m.entry(sid.to_string()).or_insert(0);
    if *used >= crate::bot::constants::VC_MAX_HANDOFFS_PER_TURN {
        return Err(format!(
            "本轮语音指令最多转交聊天助手 {} 次，已达上限：请让用户重新下一条指令。",
            crate::bot::constants::VC_MAX_HANDOFFS_PER_TURN
        ));
    }
    *used += 1;
    Ok(())
}

/// 最小只读诊断快照：开关/权限/模型/热键/免提状态 + 最近延迟（不含密钥/路径/内容）
#[derive(Clone, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VcDiagnostics {
    pub(crate) vc_enabled: bool,
    pub(crate) ui_automation: bool,
    pub(crate) models_ready: bool,
    pub(crate) mic_permission: crate::voice::permission::MicPermission,
    pub(crate) hotkey_registered: bool,
    pub(crate) hands_free_active: bool,
    pub(crate) recent_latencies: Vec<latency::LatencyRecord>,
}

/// 设置页只读诊断行：只查状态与内存环形缓冲，不读屏、不写库
#[tauri::command]
pub async fn vc_diagnostics_get<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
) -> crate::error::CommandResult<VcDiagnostics> {
    let vc_enabled = config::vc_enabled(&app).await;
    let ui_automation = crate::ui::ui_enabled(&app).await;
    Ok(VcDiagnostics {
        vc_enabled,
        ui_automation,
        models_ready: crate::voice::models::models_ready(&app),
        mic_permission: crate::voice::permission::current(),
        hotkey_registered: crate::voice::hotkey::info(&app).registered,
        hands_free_active: crate::voice::session::is_active(),
        recent_latencies: latency::recent(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 登记后在册、注销后不在册；注销不存在的会话是幂等的
    #[test]
    fn session_registration_round_trips() {
        let sid = format!("vc-test-{}", std::process::id());
        register_vc_session(&sid);
        assert!(is_vc_session(Some(&sid)), "登记后必须在册");
        unregister_vc_session(&sid);
        assert!(!is_vc_session(Some(&sid)), "注销后必须不在册");
        unregister_vc_session(&sid);
        assert!(!is_vc_session(Some(&sid)), "重复注销必须幂等");
    }

    /// 无会话 id / 未登记会话 / 其它会话都不算语音会话
    #[test]
    fn unrelated_sessions_are_not_vc() {
        let sid = format!("vc-other-{}", std::process::id());
        register_vc_session(&sid);
        assert!(!is_vc_session(None), "无会话上下文不算语音会话");
        assert!(
            !is_vc_session(Some("vc-never-registered")),
            "未登记的会话不算语音会话"
        );
        unregister_vc_session(&sid);
    }

    /// 改动类动作预算：预算内放行并计数，超预算拒绝；注销清账；非语音会话
    /// 恒放行不计数
    #[test]
    fn mutating_budget_enforces_and_resets() {
        let sid = format!("vc-budget-{}", std::process::id());
        register_vc_session(&sid);
        reset_turn_budget(&sid);
        for i in 0..crate::bot::constants::VC_MAX_MUTATING_ACTIONS {
            assert!(
                consume_mutating(Some(&sid)).is_ok(),
                "第 {} 个动作在预算内必须放行",
                i + 1
            );
        }
        assert!(consume_mutating(Some(&sid)).is_err(), "超出预算必须拒绝");
        // 注销清账：重新登记后预算从零起
        unregister_vc_session(&sid);
        register_vc_session(&sid);
        assert!(consume_mutating(Some(&sid)).is_ok(), "注销必须清掉预算计数");
        unregister_vc_session(&sid);

        // 非语音会话：不计数、恒放行
        assert!(consume_mutating(Some("vc-never-registered")).is_ok());
        assert!(consume_mutating(None).is_ok());
    }

    /// 动作后反馈截图预算：每轮上限内放行并计数，超限拒绝；重置清零；注销清账；
    /// 非语音会话恒放行不计数
    #[test]
    fn action_shot_budget_enforces_and_resets() {
        let sid = format!("vc-shots-{}", std::process::id());
        register_vc_session(&sid);
        reset_turn_budget(&sid);
        let max = crate::bot::constants::VC_MAX_ACTION_SHOTS_PER_TURN;
        for i in 0..max {
            assert!(
                action_shot_available(Some(&sid)),
                "第 {} 张之前必须还有额度",
                i + 1
            );
            assert!(
                consume_action_shot(Some(&sid)).is_ok(),
                "第 {} 张在上限内必须放行",
                i + 1
            );
        }
        assert!(!action_shot_available(Some(&sid)), "用满后不得再附");
        assert!(
            consume_action_shot(Some(&sid)).is_err(),
            "超出每轮张数上限必须拒绝"
        );
        reset_turn_budget(&sid);
        assert!(action_shot_available(Some(&sid)), "新一轮清零后恢复额度");
        assert!(consume_action_shot(Some(&sid)).is_ok());
        unregister_vc_session(&sid);
        register_vc_session(&sid);
        assert!(action_shot_available(Some(&sid)), "注销必须清掉截图计数");
        unregister_vc_session(&sid);

        assert!(action_shot_available(None));
        assert!(consume_action_shot(None).is_ok());
        assert!(action_shot_available(Some("vc-never-registered")));
        assert!(consume_action_shot(Some("vc-never-registered")).is_ok());
    }

    /// 转交聊天助手预算：每轮上限内放行并计数，超限拒绝；重置清零；注销清账；
    /// 非语音会话恒放行不计数
    #[test]
    fn handoff_budget_enforces_and_resets() {
        let sid = format!("vc-handoff-budget-{}", std::process::id());
        register_vc_session(&sid);
        reset_turn_budget(&sid);
        let max = crate::bot::constants::VC_MAX_HANDOFFS_PER_TURN;
        for i in 0..max {
            assert!(
                handoff_available(Some(&sid)),
                "第 {} 次转交之前必须还有额度",
                i + 1
            );
            assert!(
                consume_handoff(Some(&sid)).is_ok(),
                "第 {} 次转交在上限内必须放行",
                i + 1
            );
        }
        assert!(!handoff_available(Some(&sid)), "用满后不得再转交");
        assert!(consume_handoff(Some(&sid)).is_err(), "超出每轮上限必须拒绝");
        reset_turn_budget(&sid);
        assert!(handoff_available(Some(&sid)), "新一轮清零后恢复额度");
        assert!(consume_handoff(Some(&sid)).is_ok());
        unregister_vc_session(&sid);
        register_vc_session(&sid);
        assert!(handoff_available(Some(&sid)), "注销必须清掉转交计数");
        unregister_vc_session(&sid);

        assert!(handoff_available(None));
        assert!(consume_handoff(None).is_ok());
        assert!(handoff_available(Some("vc-never-registered")));
        assert!(consume_handoff(Some("vc-never-registered")).is_ok());
    }

    /// 接线守卫：三个改动类工具必须真的消费预算（确认过了才计）。定义了没人调
    /// 等于没有——预算只写在 vc 里不接进工具层就是摆设。
    #[test]
    fn mutating_tools_must_consume_the_budget() {
        let src = include_str!("../bot_ui.rs");
        // 函数体 = 本工具 doc 行与下一个工具 doc 行之间（doc 行可能有续行，
        // 不能按 "\n/// " 切）
        for (marker, end_marker) in [
            (
                "/// ui_click：点击窗口里的控件",
                "/// wait_for_element：等某个控件出现",
            ),
            (
                "/// ui_type：往窗口里的输入框输入文本",
                "/// wait_for_element：等某个控件出现",
            ),
            (
                "/// ui_key：往前台窗口的焦点控件注入一个白名单键",
                "/// ui_scroll：滚动窗口内容",
            ),
        ] {
            let body = src
                .split(marker)
                .nth(1)
                .and_then(|s| s.split(end_marker).next())
                .unwrap_or_else(|| panic!("{marker} 必须存在"));
            assert!(
                body.contains("consume_mutating(session_id)"),
                "{marker} 的函数体必须消费语音会话改动类动作预算"
            );
        }
        // 坐标级鼠标在 click / drag 也有真实副作用，同样必须计入改动预算
        let mouse = include_str!("../bot_ui/mouse.rs");
        let mouse_prod = crate::bot::test_files::prod_slice(mouse);
        assert!(
            mouse_prod.contains("consume_mutating(session_id)"),
            "ui_mouse 的 click / drag 必须消费语音会话改动类动作预算"
        );
    }

    /// 最小诊断命令：只读快照字段齐全（camelCase），不含密钥/路径/转录内容
    #[test]
    fn diagnostics_command_exposes_required_fields_without_sensitive_keys() {
        let app = tauri::test::mock_app();
        let handle = app.handle().clone();
        let diag = tauri::async_runtime::block_on(super::vc_diagnostics_get(handle))
            .expect("诊断命令必须返回快照");
        let json = serde_json::to_value(&diag).expect("快照必须可序列化");
        for key in [
            "vcEnabled",
            "uiAutomation",
            "modelsReady",
            "micPermission",
            "hotkeyRegistered",
            "handsFreeActive",
            "recentLatencies",
        ] {
            assert!(json.get(key).is_some(), "诊断快照缺字段 {key}");
        }
        assert!(json["recentLatencies"].is_array());
        let text = json.to_string();
        for forbidden in [
            "apiKey",
            "token",
            "password",
            "transcript",
            "screenshot",
            "path",
        ] {
            assert!(
                !text.contains(forbidden),
                "诊断快照不得包含敏感字段 {forbidden}"
            );
        }
    }
}
