use super::super::types::ToolRule;
use super::sanitize_tool_rules;

fn rule(tool: &str, action: &str) -> ToolRule {
    ToolRule {
        tool: tool.into(),
        action: action.into(),
    }
}

/// 清洗：非法 action / 空 tool 剔除；同 tool 重复保留首条；tool 名 trim
#[test]
fn sanitize_filters_and_dedups() {
    let out = sanitize_tool_rules(Some(vec![
        rule(" edit_file ", "allow"),
        rule("edit_file", "deny"),   // 重复 → 丢（首条已收）
        rule("", "ask"),             // 空 tool → 丢
        rule("run_python", "bogus"), // 非法 action → 丢
        rule("web_search", "ask"),
    ]))
    .expect("有合法项不应归 None");
    assert_eq!(out.len(), 2);
    assert_eq!(out[0].tool, "edit_file");
    assert_eq!(out[0].action, "allow", "同 tool 首条保留");
    assert_eq!(out[1].tool, "web_search");
}

/// 全非法 / None / 空表 → None（文件不留空数组）
#[test]
fn sanitize_none_when_empty_or_dirty() {
    assert_eq!(sanitize_tool_rules(None), None);
    assert_eq!(sanitize_tool_rules(Some(vec![])), None);
    assert_eq!(sanitize_tool_rules(Some(vec![rule("x", "nope")])), None);
}
