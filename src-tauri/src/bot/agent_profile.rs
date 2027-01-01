//! Agent 执行档（profile）：语音操控与聊天两个身份，一套后端。
//!
//! 两个 agent 共用同一条 `bot_model_loop`、同一套工具注册/调度、同一套
//! 总开关/窗口/确认闸与审计；差异集中在这里的一张小表：
//! - 系统提示：聊天用 `SYSTEM_PROMPT`，语音用 `VOICE_SYSTEM_PROMPT`；
//! - 历史窗口：语音只带最近 N 条（短上下文），聊天走字符预算截断 + 摘要；
//! - 上下文装配：语音不注入长期记忆 / 摘要 / 技能清单 / 计划 / 子 agent 回报，
//!   也不走技能路由、批量任务执行、纠正学习与记忆抽取；
//! - 工具面：语音只放行 `vc::scope` 的范围（桌面组 + 四件辅助工具 + 内置
//!   Playwright 浏览器工具白名单），并且在 schema 层就收窄，不让模型看见它用不了的工具；
//! - 模型：语音可选独立的操控模型（`voiceModelId`），未配置时跟随主模型。
//!
//! 判定口径与范围闸 / 预算 / 确认口径同源：进程级语音会话登记表在册即
//! `Voice`。语音会话的记录落在独立会话行（`bot_sessions.session_kind =
//! 'voice'`），聊天列表不显示，模型上下文互不污染。

use crate::bot_chat::ChatMsg;
use crate::prompts::{SYSTEM_PROMPT, VOICE_SYSTEM_PROMPT};

/// 语音回合带的历史消息上限（用户 + 助手各算一条：最近 5 轮）。
/// 语音是短交互（「再往下翻」「改成 10:00」），带太多历史只会拖慢首字、
/// 把前一轮的无关任务带进来；语音会话本身另按空闲时间轮换。
pub(crate) const VOICE_HISTORY_MAX_MESSAGES: usize = 10;

/// 两个内置执行档。新增档位要同时给全提示、工具面、上下文策略与测试。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AgentProfile {
    Chat,
    Voice,
}

impl AgentProfile {
    /// 当前会话的执行档：只有本轮在语音登记表里（`begin_vc_turn` 登记、
    /// `VcTurnGuard` 注销）才是 Voice，其余一律 Chat（普通聊天、任务卡、
    /// 定时、子 agent 等既有链路行为零变化）。
    pub(crate) fn for_session(session_id: Option<&str>) -> Self {
        if crate::vc::is_vc_session(session_id) {
            Self::Voice
        } else {
            Self::Chat
        }
    }

    pub(crate) fn is_voice(self) -> bool {
        matches!(self, Self::Voice)
    }

    /// 本档的系统提示词（语音不拼接聊天规则，也不追加聊天专属段）
    pub(crate) fn system_prompt(self) -> &'static str {
        match self {
            Self::Chat => SYSTEM_PROMPT,
            Self::Voice => VOICE_SYSTEM_PROMPT,
        }
    }

    /// 是否走聊天主链的上下文装配：摘要 / 记忆 / 技能清单 / 计划 /
    /// 技能路由 / 批量任务执行 / 纠正学习 / 子 agent 回报 / 工作项。
    pub(crate) fn chat_context(self) -> bool {
        !self.is_voice()
    }

    /// 历史窗口上限：`None` = 按字符预算截断（聊天）；`Some(n)` = 只留最近 n 条。
    pub(crate) fn history_window(self) -> Option<usize> {
        match self {
            Self::Chat => None,
            Self::Voice => Some(VOICE_HISTORY_MAX_MESSAGES),
        }
    }

    /// 工具范围（与 dispatch 层的范围闸同源；schema 过滤与执行闸都调它）
    pub(crate) fn allows_tool(self, name: &str) -> bool {
        match self {
            // 聊天档放行除语音专属之外的全部内置工具（子 agent 白名单另算）
            Self::Chat => !crate::bot::registry::VOICE_ONLY_TOOLS.contains(&name),
            Self::Voice => crate::vc::scope::tool_allowed_in_vc(name),
        }
    }

    /// 按档裁剪历史：语音只留最近窗口内、且以用户消息开头的一段
    /// （避免切在助手行上丢失「这一句在回什么」）；返回 (保留段, 丢弃条数)。
    pub(crate) fn clip_history(self, messages: Vec<ChatMsg>) -> (Vec<ChatMsg>, usize) {
        let Some(max) = self.history_window() else {
            return (messages, 0);
        };
        let total = messages.len();
        let mut kept: Vec<ChatMsg> = messages
            .into_iter()
            .skip(total.saturating_sub(max))
            .collect();
        // 窗口起点落在助手行时继续丢到下一个用户行（保不住问答配对就整段不要）
        let lead = kept
            .iter()
            .position(|m| m.role == "user")
            .unwrap_or(kept.len());
        kept.drain(..lead);
        let dropped = total.saturating_sub(kept.len());
        (kept, dropped)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msg(role: &str, content: &str) -> ChatMsg {
        ChatMsg {
            role: role.into(),
            content: content.into(),
        }
    }

    /// 登记表在册 = 语音档；注销 / 未登记 / None 一律聊天档（既有链路零变化）
    #[test]
    fn profile_follows_voice_registry() {
        let sid = format!("vc-profile-{}", std::process::id());
        assert_eq!(AgentProfile::for_session(Some(&sid)), AgentProfile::Chat);
        assert_eq!(AgentProfile::for_session(None), AgentProfile::Chat);
        crate::vc::register_vc_session(&sid);
        assert_eq!(AgentProfile::for_session(Some(&sid)), AgentProfile::Voice);
        crate::vc::unregister_vc_session(&sid);
        assert_eq!(AgentProfile::for_session(Some(&sid)), AgentProfile::Chat);
    }

    /// 两档提示词互不混用：语音档拿语音提示（无聊天任务卡锚点），聊天档拿主提示
    #[test]
    fn prompts_are_selected_per_profile() {
        let voice = AgentProfile::Voice.system_prompt();
        let chat = AgentProfile::Chat.system_prompt();
        assert_eq!(voice, VOICE_SYSTEM_PROMPT);
        assert_eq!(chat, SYSTEM_PROMPT);
        assert!(voice.contains("语音操控助手"));
        assert!(!voice.contains("create_task"));
        assert!(chat.contains("create_task"));
        assert_ne!(voice, chat);
    }

    /// 语音档只放行桌面组 + 四件辅助（含转交聊天助手）+ 内置浏览器白名单；
    /// 聊天档放行其余全部
    /// （范围由既有 dispatch 闸管），语音专属工具不进聊天档
    #[test]
    fn tool_scope_is_profile_scoped() {
        for name in [
            "ui_click",
            "ui_batch",
            "ui_mouse",
            "ui_key",
            "ask_user",
            "activate_tools",
            "hand_off_to_chat",
        ] {
            assert!(
                AgentProfile::Voice.allows_tool(name),
                "{name} 应在语音档放行"
            );
        }
        for name in ["web_search", "run_python", "create_task", "spawn_subagent"] {
            assert!(
                !AgentProfile::Voice.allows_tool(name),
                "{name} 应在语音档被拒"
            );
            assert!(AgentProfile::Chat.allows_tool(name), "{name} 在聊天档照旧");
        }
        assert!(
            !AgentProfile::Chat.allows_tool("hand_off_to_chat"),
            "语音专属工具不得进聊天档"
        );
    }

    /// 语音历史窗口：超窗口裁到最近 10 条，且保留段必须以用户消息开头
    #[test]
    fn voice_history_clip_keeps_recent_user_aligned_window() {
        // 12 条交替（user/assistant）：第 7..12 条是 user 开头，保留 10 条丢 2 条
        let mut rows = Vec::new();
        for i in 0..6 {
            rows.push(msg("user", &format!("u{i}")));
            rows.push(msg("assistant", &format!("a{i}")));
        }
        let (kept, dropped) = AgentProfile::Voice.clip_history(rows);
        assert_eq!(dropped, 2);
        assert_eq!(kept.len(), VOICE_HISTORY_MAX_MESSAGES);
        assert_eq!(kept.first().unwrap().role, "user");
        assert_eq!(kept.first().unwrap().content, "u1");
        assert_eq!(kept.last().unwrap().content, "a5");

        // 窗口起点落在 assistant 上（多半是异常残留）：继续丢到下一个用户消息开头。
        // 13 条、窗口 10：跳过前 3 条后起点是 assistant（a0c），再丢 1 条才到 u1。
        let rows = vec![
            msg("user", "u0"),
            msg("assistant", "a0"),
            msg("assistant", "a0b"),
            msg("assistant", "a0c"),
            msg("user", "u1"),
            msg("assistant", "a1"),
            msg("user", "u2"),
            msg("assistant", "a2"),
            msg("user", "u3"),
            msg("assistant", "a3"),
            msg("user", "u4"),
            msg("assistant", "a4"),
            msg("user", "u5"),
        ];
        let (kept, dropped) = AgentProfile::Voice.clip_history(rows);
        assert_eq!(kept.len(), 9, "对齐到用户行后留 9 条");
        assert_eq!(kept.first().unwrap().content, "u1");
        assert_eq!(dropped, 4);
    }

    /// 聊天档不做语音窗口裁剪（保留原样，走字符预算 + 摘要）
    #[test]
    fn chat_profile_does_not_clip_by_window() {
        let rows: Vec<ChatMsg> = (0..30).map(|i| msg("user", &i.to_string())).collect();
        let (kept, dropped) = AgentProfile::Chat.clip_history(rows);
        assert_eq!(kept.len(), 30);
        assert_eq!(dropped, 0);
        assert!(AgentProfile::Chat.history_window().is_none());
        assert!(!AgentProfile::Voice.chat_context());
        assert!(AgentProfile::Chat.chat_context());
    }
}
