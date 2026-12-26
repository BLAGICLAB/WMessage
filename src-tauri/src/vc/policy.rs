//! 语音会话的确认策略（纯函数内核）。
//!
//! 背景：2026-12-11 起桌面点击的确认判定 = **应用级白名单**——用户显式信任过
//! 的应用里点击免确认（`bot_ui::click_needs_confirm`）。对键盘打字场景这成立；
//! 语音场景多一层误差（识别错一个词、模型理解偏一点都可能落到「发送」「删除」
//! 上，而用户的双手不在键盘上）。所以在白名单之下加一道**底线**：语音会话里
//! 命中不可逆词表的控件一律确认。词表覆盖不到的变体依然存在，这是底线不是
//! 保险箱——设置页文案如实说明（方案 §7.3）。
//!
//! 词表是「底线」不是主闸：名单外应用照旧逐次确认（主闸仍是白名单）；这条
//! 只对语音会话生效，普通聊天行为零变化。

use crate::ui::{UiKey, UiNode};

/// 中文不可逆词（子串匹配：中文没有词边界可依）
const IRREVERSIBLE_WORDS_CJK: &[&str] = &[
    "发送", "送出", "提交", "确认", "支付", "付款", "转账", "购买", "下单", "删除", "移除", "注销",
    "授权", "同意", "发布",
];

/// 英文不可逆词 / 短语（整词或连续词窗口匹配，大小写不敏感——"send" 不误伤
/// "sendto"，"place order" 覆盖两词短语）
const IRREVERSIBLE_WORDS_EN: &[&str] = &[
    "send",
    "submit",
    "confirm",
    "pay",
    "purchase",
    "buy",
    "delete",
    "remove",
    "transfer",
    "authorize",
    "sign",
    "publish",
    "place order",
];

/// 整词 / 整短语匹配：按非词字符切词，再检查连续词窗口（不做正则，
/// 避开 Unicode 词边界的坑）
fn contains_word(hay: &str, needle: &str) -> bool {
    // 下划线也是词边界（send_now / send_message 的 send 必须命中断词表）
    let words: Vec<&str> = hay
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    let target: Vec<&str> = needle.split_whitespace().collect();
    if target.is_empty() {
        return false;
    }
    words.windows(target.len()).any(|w| w == target.as_slice())
}

/// 控件文案是否命中不可逆词表（判定材料：标题 + 描述 + 角色 + 取值；控件
/// 标题常省略主语，描述（AXDescription / UIA HelpText）与取值是第二证据）
pub fn action_is_irreversible(text: &str) -> bool {
    let lower = text.to_lowercase();
    if IRREVERSIBLE_WORDS_CJK.iter().any(|w| lower.contains(w)) {
        return true;
    }
    IRREVERSIBLE_WORDS_EN
        .iter()
        .any(|w| contains_word(&lower, w))
}

/// 拼接控件的判定材料（bot_ui 的点击 / 输入确认闸用它取材料）
pub fn node_action_text(node: &UiNode) -> String {
    format!(
        "{} {} {} {}",
        node.title,
        node.description,
        node.role,
        node.value.as_deref().unwrap_or("")
    )
}

/// 语音会话控件确认口径（bot_ui 点击 / 输入共用）：不在信任名单的应用一律
/// 确认；语音会话里再叠加底线——命中不可逆词表或无标题控件一律确认
pub fn node_needs_confirm(trusted: bool, vc_session: bool, node: &UiNode) -> bool {
    !trusted
        || (vc_session
            && (node.title.trim().is_empty() || action_is_irreversible(&node_action_text(node))))
}

/// 回车（enter）是确认 / 发送键：语音会话里一律要确认
pub fn key_is_irreversible(key: UiKey) -> bool {
    key == UiKey::Enter
}

/// 语音会话里注入按键是否需要确认
pub fn key_needs_confirm(trusted: bool, vc_session: bool, key: UiKey) -> bool {
    !trusted || (vc_session && key_is_irreversible(key))
}

/// 确认原因：应用不在信任名单（普通确认，非不可逆）
pub const CONFIRM_REASON_UNTRUSTED_APP: &str = "untrusted_app";
/// 确认原因：语音会话里的无标题控件
pub const CONFIRM_REASON_UNTITLED_CONTROL: &str = "untitled_control";
/// 确认原因：语音会话里的不可逆动作
pub const CONFIRM_REASON_IRREVERSIBLE_ACTION: &str = "irreversible_action";
/// 确认原因：语音会话里的回车键
pub const CONFIRM_REASON_ENTER_KEY: &str = "enter_key";
/// 确认原因：整屏坐标（桌面 / 菜单栏 / Dock 等窗口外目标）操作
pub const CONFIRM_REASON_SCREEN_TARGET: &str = "screen_target";
/// 确认原因：其它危险操作（删除任务 / 装技能 / 覆盖文件等）
pub const CONFIRM_REASON_GENERIC_DANGER: &str = "generic_danger";

/// 控件点击 / 输入确认的触发原因（与 `node_needs_confirm` 同口径）。
/// 不可逆动作优先于信任原因，确认窗据此决定是否标「高危」。
pub fn node_confirm_reason(trusted: bool, vc_session: bool, node: &UiNode) -> &'static str {
    if vc_session && action_is_irreversible(&node_action_text(node)) {
        CONFIRM_REASON_IRREVERSIBLE_ACTION
    } else if !trusted {
        CONFIRM_REASON_UNTRUSTED_APP
    } else if vc_session && node.title.trim().is_empty() {
        CONFIRM_REASON_UNTITLED_CONTROL
    } else {
        CONFIRM_REASON_GENERIC_DANGER
    }
}

/// 按键确认的触发原因（与 `key_needs_confirm` 同口径）
pub fn key_confirm_reason(trusted: bool, vc_session: bool, key: UiKey) -> &'static str {
    if vc_session && key_is_irreversible(key) {
        CONFIRM_REASON_ENTER_KEY
    } else if !trusted {
        CONFIRM_REASON_UNTRUSTED_APP
    } else {
        CONFIRM_REASON_GENERIC_DANGER
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 中文不可逆词：子串命中，且不受前后缀影响
    #[test]
    fn cjk_irreversible_words_hit_by_substring() {
        for t in [
            "发送",
            "发送给张三",
            "点击发送按钮",
            "提交表单",
            "确认付款",
            "立即购买",
            "删除文件",
            "同意并继续",
            "已选「支付」",
        ] {
            assert!(action_is_irreversible(t), "「{t}」必须命中");
        }
        assert!(!action_is_irreversible("草稿"), "普通词不命中");
        assert!(!action_is_irreversible("新建邮件"), "普通词不命中");
    }

    /// 下划线分隔的英文标识符也要命中（send_now / send_message）
    #[test]
    fn underscores_are_word_boundaries() {
        assert!(action_is_irreversible("send_now"));
        assert!(action_is_irreversible("send_message"));
        assert!(action_is_irreversible("btn_delete_all"));
        assert!(!action_is_irreversible("sendto"));
    }

    /// 英文不可逆词：整词命中、大小写不敏感、不误伤子串
    #[test]
    fn english_irreversible_words_match_whole_words_only() {
        for t in ["Send", "SEND", "Submit", "Pay Now", "Delete File", "Sign"] {
            assert!(action_is_irreversible(t), "「{t}」必须命中");
        }
        // sendto / sending 不是整词 send，不命中
        assert!(!action_is_irreversible("sendto"));
        assert!(!action_is_irreversible("Sending…"));
        // "ok" 不误伤 "Outlook" 的同款口径
        assert!(!action_is_irreversible("Outlook"));
        assert!(!action_is_irreversible("Sand"));
    }

    /// 控件判定材料：标题与描述都参与
    #[test]
    fn node_judgement_reads_title_and_description() {
        let mk = |title: &str, description: &str| UiNode {
            id: "1:0.0".into(),
            role: "AXButton".into(),
            title: title.into(),
            description: description.into(),
            value: None,
            identifier: None,
            enabled: Some(true),
            position: Some((0.0, 0.0)),
            size: Some((10.0, 10.0)),
            depth: 0,
            actionable: true,
            is_password: false,
        };
        assert!(action_is_irreversible(&node_action_text(&mk(
            "",
            "send message"
        ))));
        assert!(action_is_irreversible(&node_action_text(&mk("发送", ""))));
        assert!(
            !action_is_irreversible(&node_action_text(&mk("草稿", ""))),
            "普通控件不命中"
        );
    }

    /// 英文短语命中（Place order）与判定材料含角色 / 取值
    #[test]
    fn english_phrases_and_extra_node_fields_are_checked() {
        for t in [
            "Place Order",
            "place order",
            "Click to place order now",
            "PLACE  ORDER",
        ] {
            assert!(action_is_irreversible(t), "「{t}」必须命中短语");
        }
        assert!(!action_is_irreversible("order history"), "缺 place 不命中");
        let mk = |title: &str, description: &str, role: &str, value: Option<&str>| UiNode {
            id: "1:0.0".into(),
            role: role.into(),
            title: title.into(),
            description: description.into(),
            value: value.map(str::to_string),
            identifier: None,
            enabled: Some(true),
            position: Some((0.0, 0.0)),
            size: Some((10.0, 10.0)),
            depth: 0,
            actionable: true,
            is_password: false,
        };
        assert!(
            action_is_irreversible(&node_action_text(&mk(
                "",
                "",
                "AXButton",
                Some("Place order")
            ))),
            "取值里的不可逆短语必须参与判定"
        );
        assert!(
            action_is_irreversible(&node_action_text(&mk("草稿", "", "submit", None))),
            "角色必须参与判定"
        );
    }

    /// 语音会话确认底线：无标题控件一律确认，不可逆短语 / 可信应用细则
    #[test]
    fn vc_confirm_requires_untitled_and_irreversible_controls() {
        let mk = |title: &str, description: &str, value: Option<&str>| UiNode {
            id: "1:0.0".into(),
            role: "AXButton".into(),
            title: title.into(),
            description: description.into(),
            value: value.map(str::to_string),
            identifier: None,
            enabled: Some(true),
            position: Some((0.0, 0.0)),
            size: Some((10.0, 10.0)),
            depth: 0,
            actionable: true,
            is_password: false,
        };
        assert!(
            node_needs_confirm(false, false, &mk("草稿", "", None)),
            "名单外应用始终确认"
        );
        assert!(
            !node_needs_confirm(true, false, &mk("", "", None)),
            "普通聊天在可信应用里不受语音底线约束"
        );
        assert!(
            node_needs_confirm(true, true, &mk("", "", None)),
            "语音会话无标题控件一律确认"
        );
        assert!(
            node_needs_confirm(true, true, &mk("   ", "", None)),
            "空白标题同样按无标题一律确认"
        );
        assert!(
            node_needs_confirm(true, true, &mk("Place Order", "", None)),
            "可信应用里的 Place Order 仍须确认"
        );
        assert!(
            node_needs_confirm(true, true, &mk("普通按钮", "", Some("place order"))),
            "取值里的不可逆短语仍须确认"
        );
        assert!(
            !node_needs_confirm(true, true, &mk("草稿", "", Some("draft"))),
            "可信应用 + 有标题 + 可逆控件免确认"
        );
    }

    /// 确认口径的组合形态（bot_ui 的接线形态）：白名单外一律确认；语音会话里
    /// 可信应用的不可逆动作仍确认、普通动作免确认
    #[test]
    fn confirm_overlay_only_tightens_vc_sessions() {
        let needs = |trusted: bool, vc: bool, title: &str| {
            !trusted || (vc && action_is_irreversible(title))
        };
        // 名单外：无论语音与否都确认
        assert!(needs(false, false, "草稿"));
        assert!(needs(false, true, "草稿"));
        // 可信应用 + 普通聊天：免确认（现状不变）
        assert!(!needs(true, false, "发送"));
        // 可信应用 + 语音会话：不可逆仍确认，普通控件免确认
        assert!(
            needs(true, true, "发送"),
            "语音会话里可信应用的「发送」仍要确认"
        );
        assert!(!needs(true, true, "草稿"));
    }

    /// 确认原因：不可逆动作优先于信任原因，无标题控件只在可信的语音会话里
    /// 成为原因；按键同口径
    #[test]
    fn confirm_reasons_follow_confirm_policy() {
        let mk = |title: &str| UiNode {
            id: "1:0.0".into(),
            role: "AXButton".into(),
            title: title.into(),
            description: String::new(),
            value: None,
            identifier: None,
            enabled: Some(true),
            position: Some((0.0, 0.0)),
            size: Some((10.0, 10.0)),
            depth: 0,
            actionable: true,
            is_password: false,
        };
        assert_eq!(
            node_confirm_reason(false, false, &mk("发送")),
            CONFIRM_REASON_UNTRUSTED_APP
        );
        assert_eq!(
            node_confirm_reason(false, true, &mk("发送")),
            CONFIRM_REASON_IRREVERSIBLE_ACTION,
            "不可逆动作优先于名单外提示"
        );
        assert_eq!(
            node_confirm_reason(true, true, &mk("")),
            CONFIRM_REASON_UNTITLED_CONTROL
        );
        assert_eq!(
            node_confirm_reason(true, true, &mk("发送")),
            CONFIRM_REASON_IRREVERSIBLE_ACTION
        );
        assert_eq!(
            node_confirm_reason(true, false, &mk("草稿")),
            CONFIRM_REASON_GENERIC_DANGER
        );
        assert_eq!(
            key_confirm_reason(true, true, UiKey::Enter),
            CONFIRM_REASON_ENTER_KEY
        );
        assert_eq!(
            key_confirm_reason(true, true, UiKey::Tab),
            CONFIRM_REASON_GENERIC_DANGER
        );
        assert_eq!(
            key_confirm_reason(false, false, UiKey::Tab),
            CONFIRM_REASON_UNTRUSTED_APP
        );
    }

    /// 回车是确认键：语音会话里一律确认；其它键随白名单口径
    #[test]
    fn enter_key_is_irreversible_in_vc_sessions() {
        assert!(key_is_irreversible(UiKey::Enter));
        assert!(!key_is_irreversible(UiKey::Tab));
        assert!(!key_is_irreversible(UiKey::Escape));
        // 可信应用 + 普通聊天：回车随白名单口径（免确认）
        assert!(!key_needs_confirm(true, false, UiKey::Enter));
        // 可信应用 + 语音会话：回车仍确认
        assert!(key_needs_confirm(true, true, UiKey::Enter));
        // 名单外：一律确认
        assert!(key_needs_confirm(false, false, UiKey::Tab));
        // 可信应用 + 语音会话：方向键免确认
        assert!(!key_needs_confirm(true, true, UiKey::Down));
    }
}
