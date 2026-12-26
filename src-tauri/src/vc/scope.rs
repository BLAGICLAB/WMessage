//! 语音会话的工具范围（方案 D-7：最小能力集）。
//!
//! 语音会话里模型只放行**桌面组**加四件辅助工具；联网、执行代码、写文件等
//! 一律不在语音会话出现——语音多一层识别误差，能力面必须比普通聊天窄。
//! 这是 dispatch 层范围闸的判定内核；范围外工具被拒时模型会看到
//! 「语音会话只可用桌面工具」的指引，普通聊天零影响（未登记 = 不触发）。

/// 范围内非桌面组的辅助工具：提问（确认卡要它）、时间（日期判断要它）、
/// 组挂载元工具（按需激活其它休眠组时模型的自愈口——激活后其余组仍被本闸拒）、
/// 转交聊天助手（语音做不了的复杂任务交给聊天档在后台完成——只开在语音档）
const VC_EXTRA_TOOLS: &[&str] = &[
    "ask_user",
    "get_current_time",
    "activate_tools",
    "hand_off_to_chat",
];

/// 该工具是否允许在语音会话里调用（纯函数可测）
pub(crate) fn tool_allowed_in_vc(name: &str) -> bool {
    crate::bot::registry::groups::TOOL_GROUPS
        .iter()
        .any(|(group, names)| *group == "desktop" && names.contains(&name))
        || VC_EXTRA_TOOLS.contains(&name)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 桌面组十六件 + 四件辅助工具（含转交聊天助手）放行
    #[test]
    fn desktop_group_and_helpers_are_allowed() {
        for name in [
            "list_windows",
            "activate_window",
            "ui_inspect",
            "ui_click",
            "ui_type",
            "ui_key",
            "ui_scroll",
            "ui_batch",
            "ui_mouse",
            "wait_for_element",
            "screenshot",
            "reveal_path",
            "open_url",
            "open_app",
            "clipboard_write",
            "copy_file_to_clipboard",
            "ask_user",
            "get_current_time",
            "activate_tools",
            "hand_off_to_chat",
        ] {
            assert!(tool_allowed_in_vc(name), "{name} 必须在语音会话放行");
        }
    }

    /// 范围外一律拒：联网 / 执行代码 / 写文件 / 任务写 / 子 agent
    #[test]
    fn out_of_scope_tools_are_denied() {
        for name in [
            "web_search",
            "fetch_url",
            "http_request",
            "run_python",
            "edit_file",
            "write_file",
            "read_text_file",
            "create_task",
            "edit_task",
            "delete_task",
            "spawn_subagent",
            "manage_file",
            "start_service",
            "apps_invoke",
        ] {
            assert!(!tool_allowed_in_vc(name), "{name} 必须在语音会话被拒");
        }
    }

    /// activate_tools 只解决「看见」，不豁免范围闸：激活 services 组后
    /// start_service 仍要被拒（组激活与范围闸是两层）
    #[test]
    fn activating_a_group_does_not_widen_the_scope() {
        assert!(!tool_allowed_in_vc("start_service"));
        assert!(!tool_allowed_in_vc("read_text_file"));
    }
}
