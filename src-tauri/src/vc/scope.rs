//! 语音会话的工具范围（方案 D-7：最小能力集）。
//!
//! 语音会话里模型只放行**桌面组**加四件辅助工具，以及内置 Playwright MCP
//! 服务器的浏览器工具白名单（只认内置服务器、只认动作链最小集）；联网工具、
//! 执行代码、写文件、其它 MCP 服务器一律不在语音会话出现——语音多一层识别
//! 误差，能力面必须比普通聊天窄。这是 dispatch 层范围闸的判定内核；范围外
//! 工具被拒时模型会看到「语音会话只可用桌面工具与内置浏览器工具」的指引，
//! 普通聊天零影响（未登记 = 不触发）。

/// 范围内非桌面组的辅助工具：提问（确认卡要它）、时间（日期判断要它）、
/// 组挂载元工具（保留在语音档只为如实回执「工具面固定、激活不生效」，
/// 需更多工具应转交聊天助手）、转交聊天助手（语音做不了的复杂任务交给聊天档
/// 在后台完成——只开在语音档）。内置 Playwright 浏览器工具另由
/// [`mcp_tool_allowed_in_vc`] 按挂载归属判定。
const VC_EXTRA_TOOLS: &[&str] = &[
    "ask_user",
    "get_current_time",
    "activate_tools",
    "hand_off_to_chat",
];

/// 语音会话允许的内置 Playwright MCP 工具（服务器侧原始工具名，动作链最小集）：
/// 读页面（snapshot / find / wait_for）、导航（navigate / navigate_back）与页面交互
/// （click / type / fill_form / press_key / select_option / hover / tabs）。
/// 刻意排除任意代码执行（evaluate / run_code_unsafe）、本地文件面（file_upload /
/// drop）与对话框自动处理（handle_dialog）——语音多一层识别误差，不能把任意
/// 代码或本地文件交给模型。
const VC_PLAYWRIGHT_TOOLS: &[&str] = &[
    "browser_snapshot",
    "browser_find",
    "browser_wait_for",
    "browser_navigate",
    "browser_navigate_back",
    "browser_click",
    "browser_type",
    "browser_fill_form",
    "browser_press_key",
    "browser_select_option",
    "browser_hover",
    "browser_tabs",
];

/// MCP 工具归属是否在语音白名单内（纯函数可测）：只认内置 Playwright 服务器的
/// 稳定 id（用户改名/换显示名不影响；用户自装的其它 MCP 服务器无论叫什么都不放）。
pub(crate) fn mcp_tool_allowed_in_vc(server_id: &str, tool_name: &str) -> bool {
    server_id == crate::bot::mcp::builtin::PLAYWRIGHT_ID && VC_PLAYWRIGHT_TOOLS.contains(&tool_name)
}

/// 该工具是否允许在语音会话里调用（纯函数可测；MCP 名按挂载登记簿反查归属后
/// 再走 [`mcp_tool_allowed_in_vc`]）
pub(crate) fn tool_allowed_in_vc(name: &str) -> bool {
    crate::bot::registry::groups::TOOL_GROUPS
        .iter()
        .any(|(group, names)| *group == "desktop" && names.contains(&name))
        || VC_EXTRA_TOOLS.contains(&name)
        || (name.starts_with("mcp_")
            && crate::bot::mcp::mount::find_mounted(name)
                .is_some_and(|r| mcp_tool_allowed_in_vc(&r.server_id, &r.tool_name)))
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

    /// 内置 Playwright 白名单：动作链工具放行；任意代码执行 / 本地文件 / 对话框
    /// 自动处理与其它未列工具不放；非内置服务器即使工具同名也不放
    #[test]
    fn playwright_voice_whitelist_is_narrow() {
        for tool in [
            "browser_snapshot",
            "browser_find",
            "browser_wait_for",
            "browser_navigate",
            "browser_navigate_back",
            "browser_click",
            "browser_type",
            "browser_fill_form",
            "browser_press_key",
            "browser_select_option",
            "browser_hover",
            "browser_tabs",
        ] {
            assert!(
                mcp_tool_allowed_in_vc(crate::bot::mcp::builtin::PLAYWRIGHT_ID, tool),
                "{tool} 应在语音浏览器白名单"
            );
        }
        for tool in [
            "browser_evaluate",
            "browser_run_code_unsafe",
            "browser_file_upload",
            "browser_drop",
            "browser_handle_dialog",
            "browser_take_screenshot",
            "browser_console_messages",
            "browser_network_requests",
            "browser_close",
        ] {
            assert!(
                !mcp_tool_allowed_in_vc(crate::bot::mcp::builtin::PLAYWRIGHT_ID, tool),
                "{tool} 不得在语音浏览器白名单"
            );
        }
        assert!(
            !mcp_tool_allowed_in_vc("user-added-playwright", "browser_snapshot"),
            "用户自装服务器即使工具同名也不得进语音白名单"
        );
    }

    /// activate_tools 只解决「看见」，不豁免范围闸：激活 services 组后
    /// start_service 仍要被拒（组激活与范围闸是两层）
    #[test]
    fn activating_a_group_does_not_widen_the_scope() {
        assert!(!tool_allowed_in_vc("start_service"));
        assert!(!tool_allowed_in_vc("read_text_file"));
    }
}
