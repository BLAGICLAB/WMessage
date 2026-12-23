//! 语音操控（voice control）：用户说话，机器人看屏幕、替用户点击输入。
//!
//! 设计与依据见 `docs/VOICE-CONTROL-DESIGN-2026-12-23.md`（两档交互：按住说话 /
//! 免提会话；不常听、不直播屏幕）。模块分两层：
//! - 本文件：语音会话的进程级登记——会话在册时，桌面工具按「语音会话口径」
//!   过闸（不可逆动作一律确认、范围收紧）；
//! - `policy.rs`：纯函数内核（不可逆动作词表、确认口径）。
//!
//! **音频内核未实施**：采集 / VAD / 识别按
//! `docs/VOICE-INPUT-DESIGN-2026-12-17.md`（cpal + SenseVoice ONNX）单独落地，
//! 目前没有任何入口能开启语音会话——登记表在册即生效，谁登记谁负责注销；
//! 没有音频内核时登记表恒为空，语音会话口径自然不触发，普通聊天零影响。
//!
//! 边界（复用，不放宽）：桌面动作仍走 `bot_ui` 六件套及四道闸；语音会话只是
//! 在其上**加严**确认与范围，不新增动作通道。

use std::collections::HashSet;
use std::sync::{Mutex, OnceLock};

pub mod policy;

/// 在册语音会话（聊天会话 id）。批 2 的 runner 在发起一轮前登记、回合结束
/// 注销；进程退出不持久——语音会话本来就是瞬时态。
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

/// 注销一个语音会话（不存在时静默——幂等）
pub fn unregister_vc_session(session_id: &str) {
    sessions()
        .lock()
        .expect("语音会话登记表锁")
        .remove(session_id);
}

/// 该工具调用是否发生在语音会话里
///
/// `session_id` 为 None（无会话上下文的调用）一律按普通调用处理。
pub fn is_vc_session(session_id: Option<&str>) -> bool {
    session_id
        .map(|sid| sessions().lock().expect("语音会话登记表锁").contains(sid))
        .unwrap_or(false)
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
}
