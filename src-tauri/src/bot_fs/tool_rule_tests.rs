use super::*;
use crate::bot::config::types::{PermMode, ToolRule};

fn rule(tool: &str, action: &str) -> ToolRule {
    ToolRule {
        tool: tool.into(),
        action: action.into(),
    }
}

/// 评估序：deny/ask/allow 各自命中；同工具多规则**首中即停**
#[test]
fn lookup_first_match_wins() {
    let rules = vec![rule("edit_file", "allow"), rule("edit_file", "deny")];
    assert_eq!(
        lookup_tool_rule(Some(&rules), "edit_file"),
        Some(ToolRuleAction::Allow),
        "首中即停：allow 在前按 allow"
    );
    let rules = vec![rule("run_python", "deny"), rule("run_python", "allow")];
    assert_eq!(
        lookup_tool_rule(Some(&rules), "run_python"),
        Some(ToolRuleAction::Deny)
    );
}

/// 无命中/无表/非法 action → None（走全局 perm_mode 兜底）
#[test]
fn lookup_miss_and_dirty_data() {
    assert_eq!(lookup_tool_rule(None, "edit_file"), None);
    assert_eq!(lookup_tool_rule(Some(&[]), "edit_file"), None);
    let rules = vec![rule("web_search", "ask")];
    assert_eq!(lookup_tool_rule(Some(&rules), "edit_file"), None);
    // 脏数据：同工具首条 action 非法 → 视为无命中（清洗层已防，双保险）
    let rules = vec![rule("edit_file", "bogus")];
    assert_eq!(lookup_tool_rule(Some(&rules), "edit_file"), None);
}

/// 退役档解析："strict"/"auto" 与非法/缺省一律回退 Ask（安全默认不变）
#[test]
fn perm_mode_retired_values_fall_back_to_ask() {
    assert_eq!(PermMode::from_cfg(Some("strict")), PermMode::Ask);
    assert_eq!(PermMode::from_cfg(Some("auto")), PermMode::Ask);
    assert_eq!(PermMode::from_cfg(Some(" auto ")), PermMode::Ask);
    assert_eq!(PermMode::from_cfg(Some("bogus")), PermMode::Ask);
    assert_eq!(PermMode::from_cfg(None), PermMode::Ask);
    assert_eq!(PermMode::Ask.as_str(), "ask");
}

/// 白名单外授权分流（ACC-G-02）：yolo 直接放行不弹窗；ask 落弹窗/分类器；
/// 单工具 allow 规则优先于全局档位（ask 档下也直接放行）。
#[test]
fn outside_allowlist_action_routes_rule_yolo_ask() {
    assert_eq!(
        outside_allowlist_action(None, PermMode::Yolo),
        OutsideAllowlistAction::YoloAllow,
        "yolo 档白名单外直接放行（不弹窗）"
    );
    assert_eq!(
        outside_allowlist_action(None, PermMode::Ask),
        OutsideAllowlistAction::AskConfirm,
        "ask 档白名单外走授权窗"
    );
    assert_eq!(
        outside_allowlist_action(Some(ToolRuleAction::Allow), PermMode::Ask),
        OutsideAllowlistAction::RuleAllow,
        "allow 规则优先于全局 ask 档"
    );
    assert_eq!(
        outside_allowlist_action(Some(ToolRuleAction::Allow), PermMode::Yolo),
        OutsideAllowlistAction::RuleAllow,
        "allow 规则与 yolo 同向放行"
    );
    // ask/deny 规则由 dispatch 的 tool_rule_gate 在前置拦截；分流核只看放行侧
    assert_eq!(
        outside_allowlist_action(Some(ToolRuleAction::Ask), PermMode::Yolo),
        OutsideAllowlistAction::YoloAllow,
        "规则 ask 不改变 resolve_with_perm 的分流（dispatch 已先拦）"
    );
}

/// 接线守卫：白名单内必须在授权分流之前直接放行（不弹窗、不进档位判定）。
#[test]
fn resolve_with_perm_whitelist_inside_short_circuits_before_perm_routing() {
    let src = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/src/bot_fs.rs"))
        .expect("应能读到自己");
    let body = src
        .split_once("pub async fn resolve_with_perm(")
        .expect("resolve_with_perm 命令")
        .1
        .split("\n}\n")
        .next()
        .expect("函数应按顶格 } 收尾");
    let whitelist = body
        .find("if is_within_allowlist(&canonical, &dirs)")
        .expect("白名单判定必须存在");
    let routing = body
        .find("outside_allowlist_action(")
        .expect("授权分流核必须存在");
    assert!(
        whitelist < routing,
        "白名单内必须排在授权分流之前直接放行（不弹窗）：{body}"
    );
    assert!(
        body.contains("OutsideAllowlistAction::AskConfirm"),
        "白名单外按全局档位落 ask 弹窗：{body}"
    );
}
