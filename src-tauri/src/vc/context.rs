//! 屏幕上下文装配：前台应用的无障碍树文本。
//!
//! 树是桌面工具全程使用的定位面（与 ui_inspect 同款行格式），模型拿它直接
//! 选 `ui_click` / `ui_type` / `ui_key` 的目标——六件套的工作流本就全程树驱动，
//! 零视觉依赖。窗口截图（方案 §4.4 的辅助定位面）按开发计划批 2 的后续切片
//! 落地：届时经内存直通并入消息，本切片的上下文只有树文本。

use crate::ui::UiNode;

/// 树文本行数上限（方案 §4.4）
pub(crate) const VC_CONTEXT_MAX_LINES: usize = 150;
/// 树文本字符上限
pub(crate) const VC_CONTEXT_MAX_CHARS: usize = 6000;

/// 前台窗口的屏幕上下文
pub(crate) struct ScreenContext {
    pub app: String,
    pub title: String,
    pub window_id: String,
    pub tree_text: String,
}

/// 装配前台窗口的屏幕上下文。失败给中文原因（权限 / 无前台窗口 / 读树失败），
/// 调用方原样上抛。
pub(crate) async fn assemble() -> Result<ScreenContext, String> {
    let wins = tauri::async_runtime::spawn_blocking(crate::ui::list_windows)
        .await
        .map_err(|e| format!("窗口枚举任务失败：{e}"))?
        .map_err(|e| format!("读不到可接管窗口：{e}"))?;
    let win = wins.into_iter().find(|w| w.focused).ok_or_else(|| {
        "看不到前台窗口（清单里没有标注「（前台）」的窗口）。确认桌面没有锁屏后重试。".to_string()
    })?;
    let wid = win.id.clone();
    let nodes = tauri::async_runtime::spawn_blocking(move || {
        crate::ui::inspect_tree(
            &wid,
            crate::bot_ui::MAX_DEPTH_LIMIT,
            crate::bot_ui::DEFAULT_MAX_NODES,
        )
    })
    .await
    .map_err(|e| format!("读窗口控件树任务失败：{e}"))?
    .map_err(|e| format!("读窗口控件树失败：{e}"))?;
    let tree_text = format_tree(&nodes);
    Ok(ScreenContext {
        app: win.app,
        title: win.title,
        window_id: win.id,
        tree_text,
    })
}

/// 控件树 → 行文本（纯函数可测）。行格式与 ui_inspect 同款，模型两种入口看到
/// 的控件形态一致。裁剪口径（方案 §4.4）：先去掉没有标题也不可触发的容器
/// 节点（对选控件没有贡献），再按行数 / 字符上限截断——宁少勿错，截断显式
/// 写明而不是悄悄丢。
pub(crate) fn format_tree(nodes: &[UiNode]) -> String {
    let mut out = String::new();
    let mut lines = 0usize;
    for n in nodes {
        let value_empty = n.value.as_deref().map(str::is_empty).unwrap_or(true);
        if n.title.is_empty() && !n.actionable && n.description.is_empty() && value_empty {
            continue;
        }
        if lines >= VC_CONTEXT_MAX_LINES {
            out.push_str("…（已截断）\n");
            break;
        }
        let mut s = format!(
            "- id: {} | 角色: {} | 标题: {}",
            n.id,
            if n.role.is_empty() { "?" } else { &n.role },
            if n.title.is_empty() { "-" } else { &n.title }
        );
        if let Some(v) = &n.value {
            if !v.is_empty() {
                // 值字段可能是输入框里的整段文字：截到 200 字符，防单行顶爆字符上限
                s.push_str(&format!(" | 值: {}", crate::bot::truncate_for_log(v, 200)));
            }
        }
        if n.enabled == Some(false) {
            s.push_str(" | 不可用");
        }
        if n.actionable {
            s.push_str(" | 可直接触发");
        }
        s.push('\n');
        if out.len() + s.len() > VC_CONTEXT_MAX_CHARS {
            out.push_str("…（已截断）");
            break;
        }
        out.push_str(&s);
        lines += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(id: &str, role: &str, title: &str, actionable: bool) -> UiNode {
        UiNode {
            id: id.into(),
            role: role.into(),
            title: title.into(),
            description: String::new(),
            value: None,
            identifier: None,
            enabled: Some(true),
            position: Some((0.0, 0.0)),
            size: Some((10.0, 10.0)),
            depth: 0,
            actionable,
            is_password: false,
        }
    }

    /// 容器裁剪：没有标题也不可触发的容器节点不进树文本；有标题 / 可触发的保留
    #[test]
    fn bare_container_nodes_are_dropped() {
        let nodes = vec![
            node("1:0.0", "AXGroup", "", false),
            node("1:0.1", "AXButton", "发送", true),
            node("1:0.2", "AXStaticText", "提示文案", false),
            node("1:0.3", "AXTextField", "", true),
        ];
        let t = format_tree(&nodes);
        assert!(t.contains("1:0.1"), "可触发的按钮必须保留");
        assert!(t.contains("提示文案"), "有标题的静态文本必须保留");
        assert!(t.contains("1:0.3"), "可触发的输入框必须保留");
        assert!(!t.contains("1:0.0"), "无标题且不可触发的容器必须裁掉");
        assert!(t.contains("可直接触发"), "可触发标记与 ui_inspect 同款");
    }

    /// 上限行为：节点超多时显式写「已截断」，尾部节点丢弃、头部节点保留
    /// （行数与字符两道上限谁先触发都一样——断言的是显式截断语义，不是具体哪道）
    #[test]
    fn tree_text_caps_explicitly() {
        let nodes: Vec<UiNode> = (0..VC_CONTEXT_MAX_LINES + 30)
            .map(|i| node(&format!("1:0.{i}"), "AXButton", &format!("按钮{i}"), true))
            .collect();
        let t = format_tree(&nodes);
        assert!(t.contains("已截断"), "超限必须显式标截断");
        assert!(t.contains("按钮0"), "头部节点保留");
        assert!(
            !t.contains("按钮175"),
            "尾部节点必须被丢弃（180 个节点装不进两道上限）"
        );
    }

    /// 字符上限：一批长值节点把总文本顶过 6000 字符时，显式标截断
    /// （单值字段本身先被截到 200 字符，所以要靠数量顶上去）
    #[test]
    fn tree_text_caps_chars() {
        let long_value = "字".repeat(500);
        let nodes: Vec<UiNode> = (0..40)
            .map(|i| {
                let mut n = node(&format!("1:0.{i}"), "AXTextField", &format!("框{i}"), true);
                n.value = Some(long_value.clone());
                n
            })
            .collect();
        let t = format_tree(&nodes);
        assert!(
            t.len() < VC_CONTEXT_MAX_CHARS + 300,
            "总文本必须接近字符上限内"
        );
        assert!(t.contains("已截断"), "被字符上限切掉时要显式标截断");
    }
}
