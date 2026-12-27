//! ui_mouse：agent 专用的坐标级鼠标动作（move / click / drag / scroll；
//! click / drag 支持左/右/中键，click 支持 1-3 连击，scroll 定点按行滚动）。
//!
//! 两种坐标模式：
//! - 窗口模式（给 windowId）：坐标是窗口内归一化值（0-1000），执行前按窗口
//!   实时矩形换算屏幕坐标，注入段复核前台与窗口矩形；
//! - 整屏模式（不传 windowId 或传 `"screen"`）：坐标以整屏截图为基准换算，
//!   可操作桌面 / 菜单栏 / Dock 等窗口外目标；无前台窗口校验，按系统级命中
//!   判断归属应用，自身窗口与遮蔽名单照样拒绝；语音会话默认按命中应用是否
//!   受信任决定确认，未信任可「始终信任此应用」。
//!
//! 复用桌面工具四道闸（总开关 / 窗口授权 / 确认 / 敏感信息）与语音确认口径
//! （默认只留不可逆与未信任应用；设置里开启「鼠标操作免确认」后语音全免），
//! 并在屏幕上叠加独立的 agent 光标浮层（`voice::cursor`）。

use tauri::AppHandle;

use crate::bot::registry::ToolResult;
use crate::ui::{
    ease_path, hit_test, normalized_point_to_screen, parse_mouse_button, parse_mouse_gesture,
    primary_screen_frame, screen_hit_test, validate_normalized_point, window_frame, ScreenHit,
    UiMouseButton, UiMouseGesture, UiNode, UiScrollDirection, UiWindow, MOUSE_DRAG_STEPS,
    MOUSE_MOVE_STEPS, MOUSE_STEP_DELAY_MS,
};
use crate::vc::policy::{
    action_is_irreversible, node_action_text, CONFIRM_REASON_GENERIC_DANGER,
    CONFIRM_REASON_IRREVERSIBLE_ACTION, CONFIRM_REASON_SCREEN_TARGET, CONFIRM_REASON_UNTRUSTED_APP,
};

/// click 最多连击次数（1 单击 / 2 双击 / 3 三击）
const MAX_CLICK_COUNT: i64 = 3;
/// 单击按下到抬起的按住时长（毫秒）
const CLICK_PRESS_MS: u64 = 30;
/// 连击之间的间隔（毫秒）
const CLICK_REPEAT_DELAY_MS: u64 = 85;
/// 点击后留一点涟漪可见时间（毫秒）
const CLICK_SETTLE_MS: u64 = 120;
/// 整屏坐标命中自身窗口的统一拒绝文案
const OWN_WINDOW_SCREEN_DENIED: &str =
    "落点在本应用窗口上：整屏坐标模式不能操作 wmessage 自己的窗口，只用于操作外部应用。";
/// 滚轮默认行数与单次上限（与 ui_scroll 同口径）
const DEFAULT_SCROLL_LINES: i64 = 5;
const MAX_SCROLL_LINES: i64 = 30;
/// 滚轮滚动后留一点涟漪可见时间（毫秒）
const SCROLL_SETTLE_MS: u64 = 180;

struct MouseRequest {
    /// None = 整屏坐标模式（操作桌面 / 菜单栏 / Dock 等窗口外目标）
    window_id: Option<String>,
    gesture: UiMouseGesture,
    button: UiMouseButton,
    count: usize,
    direction: Option<UiScrollDirection>,
    lines: i64,
    x: f64,
    y: f64,
    to_x: Option<f64>,
    to_y: Option<f64>,
}

/// 交给阻塞线程执行的鼠标动作计划（Copy，闭包外仍可用 req 取文案）
#[derive(Clone, Copy)]
struct MousePlan {
    gesture: UiMouseGesture,
    button: UiMouseButton,
    count: usize,
    direction: Option<UiScrollDirection>,
    lines: i64,
}

impl MouseRequest {
    fn plan(&self) -> MousePlan {
        MousePlan {
            gesture: self.gesture,
            button: self.button,
            count: self.count,
            direction: self.direction,
            lines: self.lines,
        }
    }

    #[cfg(test)]
    fn is_screen(&self) -> bool {
        self.window_id.is_none()
    }

    fn audit_window(&self) -> &str {
        self.window_id.as_deref().unwrap_or("screen")
    }
}

/// 解析并校验参数（与 ui_batch 预检共用坐标口径）
fn parse_mouse_request(v: &serde_json::Value) -> Result<MouseRequest, String> {
    let window_id = match v.get("windowId") {
        None | Some(serde_json::Value::Null) => None,
        Some(raw) => {
            let s = raw.as_str().ok_or(
                "ui_mouse 的 windowId 必须是字符串（不传或传 \"screen\" 表示整屏坐标模式）",
            )?;
            let s = s.trim();
            if s.is_empty() || s.eq_ignore_ascii_case("screen") {
                None
            } else {
                Some(s.to_string())
            }
        }
    };
    let raw_gesture = v["gesture"].as_str().unwrap_or("").trim();
    let gesture = parse_mouse_gesture(raw_gesture).ok_or_else(|| {
        format!("ui_mouse 的 gesture「{raw_gesture}」不支持：只接受 move / click / drag / scroll")
    })?;
    let x = v["x"]
        .as_f64()
        .ok_or("ui_mouse 缺少 x 参数（归一化坐标，窗口内或整屏，0-1000）")?;
    let y = v["y"]
        .as_f64()
        .ok_or("ui_mouse 缺少 y 参数（归一化坐标，窗口内或整屏，0-1000）")?;
    validate_normalized_point(x, y)?;
    let button = match v.get("button") {
        None | Some(serde_json::Value::Null) => UiMouseButton::Left,
        Some(raw) => {
            let s = raw.as_str().unwrap_or("");
            parse_mouse_button(s).ok_or_else(|| {
                format!(
                    "ui_mouse 的 button「{}」不支持：只接受 left / right / middle",
                    s.trim()
                )
            })?
        }
    };
    let count = match v.get("count") {
        None | Some(serde_json::Value::Null) => 1usize,
        Some(raw) => {
            let n = raw
                .as_i64()
                .ok_or("ui_mouse 的 count 必须是 1-3 的整数（1 单击 / 2 双击 / 3 三击）")?;
            if !(1..=MAX_CLICK_COUNT).contains(&n) {
                return Err(format!(
                    "ui_mouse 的 count 超出范围（{n}）：只接受 1-3（1 单击 / 2 双击 / 3 三击）"
                ));
            }
            n as usize
        }
    };
    let (to_x, to_y) = if gesture == UiMouseGesture::Drag {
        let to_x = v["toX"]
            .as_f64()
            .ok_or("ui_mouse 的 drag 手势缺少 toX 参数（终点归一化坐标，窗口内或整屏，0-1000）")?;
        let to_y = v["toY"]
            .as_f64()
            .ok_or("ui_mouse 的 drag 手势缺少 toY 参数（终点归一化坐标，窗口内或整屏，0-1000）")?;
        validate_normalized_point(to_x, to_y)?;
        (Some(to_x), Some(to_y))
    } else {
        (None, None)
    };
    let (direction, lines) = if gesture == UiMouseGesture::Scroll {
        let raw_dir = v["direction"].as_str().unwrap_or("").trim().to_lowercase();
        let direction = match raw_dir.as_str() {
            "up" => UiScrollDirection::Up,
            "down" => UiScrollDirection::Down,
            "" => {
                return Err(
                    "ui_mouse 的 scroll 手势缺少 direction 参数（up 上滚 / down 下滚）".into(),
                )
            }
            other => {
                return Err(format!(
                    "ui_mouse 的 direction「{other}」不支持：只接受 up（上滚）或 down（下滚）"
                ))
            }
        };
        let lines = v["lines"]
            .as_i64()
            .unwrap_or(DEFAULT_SCROLL_LINES)
            .clamp(1, MAX_SCROLL_LINES);
        (Some(direction), lines)
    } else {
        (None, DEFAULT_SCROLL_LINES)
    };
    Ok(MouseRequest {
        window_id,
        gesture,
        button,
        count,
        direction,
        lines,
        x,
        y,
        to_x,
        to_y,
    })
}

/// 鼠标手势确认判定（纯函数）：
/// - 普通会话保持原有口径：仅应用级白名单决定是否确认；
/// - 语音会话默认「只留不可逆确认」：move 一律免确认；scroll / drag / click 只对
///   未信任应用与命中不可逆词表控件的 click 弹确认（无标题控件不再单独确认）；
/// - 语音设置开启「鼠标操作免确认」（auto_approve）后语音会话内全部手势免确认。
fn mouse_confirm_decision(
    trusted: bool,
    vc: bool,
    auto_approve: bool,
    gesture: UiMouseGesture,
    hit: Option<&UiNode>,
) -> (bool, &'static str) {
    if !vc {
        return if trusted {
            (false, CONFIRM_REASON_GENERIC_DANGER)
        } else {
            (true, CONFIRM_REASON_UNTRUSTED_APP)
        };
    }
    if auto_approve {
        return (false, CONFIRM_REASON_GENERIC_DANGER);
    }
    match gesture {
        UiMouseGesture::Move => (false, CONFIRM_REASON_GENERIC_DANGER),
        UiMouseGesture::Scroll | UiMouseGesture::Drag => {
            if trusted {
                (false, CONFIRM_REASON_GENERIC_DANGER)
            } else {
                (true, CONFIRM_REASON_UNTRUSTED_APP)
            }
        }
        UiMouseGesture::Click => {
            let irreversible = hit.is_some_and(|n| action_is_irreversible(&node_action_text(n)));
            if irreversible {
                (true, CONFIRM_REASON_IRREVERSIBLE_ACTION)
            } else if trusted {
                (false, CONFIRM_REASON_GENERIC_DANGER)
            } else {
                (true, CONFIRM_REASON_UNTRUSTED_APP)
            }
        }
    }
}

/// 整屏模式确认判定（纯函数）：
/// - 普通会话保持原口径：没有应用级信任依据，一律确认（`screen_target`）；
/// - 语音会话默认按命中应用是否可信判定（drag 起终点都须命中且可信）：move 免确认；
///   click 命中不可逆控件优先标 `irreversible_action`；命中未知 fail-closed；
/// - 语音设置开启「鼠标操作免确认」后语音会话内全部免确认。
fn screen_mouse_confirm_decision(
    vc: bool,
    auto_approve: bool,
    gesture: UiMouseGesture,
    hits: &ScreenHits,
    start_trusted: bool,
    end_trusted: bool,
) -> (bool, &'static str) {
    if !vc {
        return (true, CONFIRM_REASON_SCREEN_TARGET);
    }
    if auto_approve {
        return (false, CONFIRM_REASON_GENERIC_DANGER);
    }
    match gesture {
        UiMouseGesture::Move => (false, CONFIRM_REASON_GENERIC_DANGER),
        UiMouseGesture::Click => match hits.start.as_ref() {
            Some(h) if action_is_irreversible(&node_action_text(&h.node)) => {
                (true, CONFIRM_REASON_IRREVERSIBLE_ACTION)
            }
            Some(_) if start_trusted => (false, CONFIRM_REASON_GENERIC_DANGER),
            Some(_) => (true, CONFIRM_REASON_UNTRUSTED_APP),
            None => (true, CONFIRM_REASON_SCREEN_TARGET),
        },
        UiMouseGesture::Scroll => match hits.start.as_ref() {
            Some(_) if start_trusted => (false, CONFIRM_REASON_GENERIC_DANGER),
            Some(_) => (true, CONFIRM_REASON_UNTRUSTED_APP),
            None => (true, CONFIRM_REASON_SCREEN_TARGET),
        },
        UiMouseGesture::Drag => {
            if hits.start.is_some() && hits.end.is_some() {
                if start_trusted && end_trusted {
                    (false, CONFIRM_REASON_GENERIC_DANGER)
                } else {
                    (true, CONFIRM_REASON_UNTRUSTED_APP)
                }
            } else {
                (true, CONFIRM_REASON_SCREEN_TARGET)
            }
        }
    }
}

/// 点击动作的自然语言说法（确认详情与成功文案共用）
fn click_verb(button: UiMouseButton, count: usize) -> String {
    match (button, count) {
        (UiMouseButton::Left, 1) => "点击".into(),
        (UiMouseButton::Left, 2) => "双击".into(),
        (UiMouseButton::Left, n) => format!("{n} 连击"),
        (UiMouseButton::Right, 1) => "右键点击".into(),
        (UiMouseButton::Right, n) => format!("右键 {n} 连击"),
        (UiMouseButton::Middle, 1) => "中键点击".into(),
        (UiMouseButton::Middle, n) => format!("中键 {n} 连击"),
    }
}

/// 手势的自然语言说法（不含落点命中说明；窗口与整屏确认文案共用）
fn gesture_action_text(req: &MouseRequest) -> String {
    match req.gesture {
        UiMouseGesture::Move => format!("把 agent 鼠标移到坐标 ({:.0}, {:.0})", req.x, req.y),
        UiMouseGesture::Click => format!(
            "{}坐标 ({:.0}, {:.0})",
            click_verb(req.button, req.count),
            req.x,
            req.y
        ),
        UiMouseGesture::Drag => {
            let hold = match req.button {
                UiMouseButton::Left => "按住左键",
                UiMouseButton::Right => "按住右键",
                UiMouseButton::Middle => "按住中键",
            };
            format!(
                "把 agent 鼠标{hold}从坐标 ({:.0}, {:.0}) 拖到 ({:.0}, {:.0})",
                req.x,
                req.y,
                req.to_x.unwrap_or(0.0),
                req.to_y.unwrap_or(0.0)
            )
        }
        UiMouseGesture::Scroll => format!(
            "在坐标 ({:.0}, {:.0}) {}滚动 {} 行",
            req.x,
            req.y,
            if req.direction == Some(UiScrollDirection::Up) {
                "向上"
            } else {
                "向下"
            },
            req.lines
        ),
    }
}

/// 命中控件的可读名（标题 / 值 / 描述，兜底角色）
fn hit_node_label(node: &UiNode) -> &str {
    super::node_display_label(node)
        .or_else(|| (!node.role.is_empty()).then_some(node.role.as_str()))
        .unwrap_or("未命名控件")
}

/// 确认弹窗详情（点名窗口 / 应用 / 手势与命中控件）
fn mouse_confirm_detail(
    w: &UiWindow,
    req: &MouseRequest,
    hit: Option<&UiNode>,
    trusted: bool,
) -> String {
    let action = gesture_action_text(req);
    let mut detail = format!("在「{}」（应用 {}）里{action}", w.title, w.app);
    if req.gesture == UiMouseGesture::Click {
        if let Some(node) = hit {
            detail.push_str(&format!("（落点命中「{}」）", hit_node_label(node)));
        } else {
            detail.push_str("（落点控件未识别）");
        }
    }
    if !trusted {
        detail.push_str(&format!(
            "。应用「{}」不在信任名单，每次操作都要确认；把应用「{}」加入设置页「信任应用」名单，或点本次确认窗的「始终信任」后可免确认",
            w.app, w.app
        ));
    }
    detail
}

/// 整屏模式确认详情（点名整屏坐标 / 手势 / 命中应用与控件）。
/// `untrusted_app` 为本次命中的未信任应用名（drag 可能是终点应用）：给出加入信任名单 /
/// 本次始终信任的入口提示；命中未知或普通会话仍按整屏坐标保守确认。
fn screen_confirm_detail(
    req: &MouseRequest,
    hit: Option<&ScreenHit>,
    untrusted_app: Option<&str>,
) -> String {
    let action = gesture_action_text(req);
    let mut detail = format!("在整屏坐标（窗口外目标）里{action}");
    match hit {
        Some(h) => detail.push_str(&format!(
            "（落点命中应用「{}」的「{}」）",
            h.app,
            hit_node_label(&h.node)
        )),
        None => detail.push_str("（落点控件未识别，按整屏坐标保守处理）"),
    }
    if let Some(app) = untrusted_app {
        detail.push_str(&format!(
            "。应用「{}」不在信任名单，每次操作都要确认；把应用「{}」加入设置页「信任应用」名单，或点本次确认窗的「始终信任」后可免确认",
            app, app
        ));
        return detail;
    }
    detail.push_str("。整屏坐标操作每次都要确认");
    detail
}

/// 鼠标动作失败时的前台判定（fail-closed）
fn mouse_foreground_verdict(fg: Result<bool, String>) -> Result<(), String> {
    match fg {
        Ok(true) => Ok(()),
        Ok(false) => Err(
            "目标窗口不在前台：鼠标事件会落在当前前台窗口上（前台不是目标窗口）。先调 activate_window 把目标窗口置前，再操作。"
                .to_string(),
        ),
        Err(e) => Err(format!("没法确认目标窗口是否在前台，已放弃鼠标操作：{e}")),
    }
}

/// 将归一化起终点换算成屏幕坐标（读窗口实时矩形或整屏矩形）
async fn points_for(
    req: &MouseRequest,
    whole_screen: bool,
) -> Result<((f64, f64), (f64, f64)), ToolResult> {
    let wid = req.window_id.clone().unwrap_or_default();
    let rect = tauri::async_runtime::spawn_blocking(move || {
        if whole_screen {
            primary_screen_frame()
        } else {
            window_frame(&wid)
        }
    })
    .await
    .unwrap_or_else(|e| Err(format!("读取矩形线程失败：{e}")));
    let label = if whole_screen { "整屏" } else { "窗口" };
    let rect =
        rect.map_err(|e| ToolResult::error(format!("读取{label}矩形失败：{e}"), Vec::new()))?;
    let start = normalized_point_to_screen(req.x, req.y, rect).map_err(ToolResult::denied)?;
    let end = if req.gesture == UiMouseGesture::Drag {
        let to_x = req
            .to_x
            .ok_or_else(|| ToolResult::denied("缺少拖动终点 toX"))?;
        let to_y = req
            .to_y
            .ok_or_else(|| ToolResult::denied("缺少拖动终点 toY"))?;
        normalized_point_to_screen(to_x, to_y, rect).map_err(ToolResult::denied)?
    } else {
        start
    };
    Ok((start, end))
}

/// 命中节点是否是「无标签非可交互容器」：标题 / 描述 / 取值都空且不能直接触发。
/// 浏览器与不少原生应用在落点处只给出这类包装层（如无标题 AXGroup）——
/// 只看它只能按无标题控件弹确认，这是唯一走窗口树语义解析的情形。
fn is_unlabeled_container(node: &UiNode) -> bool {
    !node.actionable
        && node.title.trim().is_empty()
        && node.description.trim().is_empty()
        && node
            .value
            .as_deref()
            .map(|v| v.trim().is_empty())
            .unwrap_or(true)
}

/// 节点矩形是否包含屏幕点（缺位置 / 尺寸或零面积不算）
fn node_contains_point(node: &UiNode, point: (f64, f64)) -> bool {
    let (Some((x, y)), Some((w, h))) = (node.position, node.size) else {
        return false;
    };
    w > 0.0 && h > 0.0 && point.0 >= x && point.0 <= x + w && point.1 >= y && point.1 <= y + h
}

/// 落点语义解析（纯函数）：系统命中只给到无标签容器时，在窗口控件树里找
/// 真正承载文案的落点控件——包含落点且可读名（标题 / 值 / 描述）非空，
/// 优先可交互控件，同类取面积最小（最具体的那一层）。命中结果把可读名补进
/// title，供不可逆词表判定与成功文案识别控件名；其余字段保持树节点原样。
/// 找不到候选返回 None，调用方维持原命中（由外层决定确认与文案）。
fn resolve_hit_semantic(probe: &UiNode, point: (f64, f64), tree: &[UiNode]) -> Option<UiNode> {
    if !is_unlabeled_container(probe) {
        return None;
    }
    let mut best: Option<(&UiNode, f64)> = None;
    for node in tree {
        if !node_contains_point(node, point) || super::node_display_label(node).is_none() {
            continue;
        }
        let (w, h) = node.size.unwrap_or((0.0, 0.0));
        let area = w * h;
        let take = match best {
            None => true,
            Some((cur, cur_area)) => match (node.actionable, cur.actionable) {
                (true, false) => true,
                (false, true) => false,
                _ => area < cur_area,
            },
        };
        if take {
            best = Some((node, area));
        }
    }
    let (node, _) = best?;
    let mut resolved = node.clone();
    if resolved.title.trim().is_empty() {
        resolved.title = super::node_display_label(node)?.to_string();
    }
    Some(resolved)
}

/// 读落点命中的控件（失败按无命中处理，确认底线会保守要求确认）。
/// 命中只给到无标签非可交互容器时，读窗口控件树（深度 16 / 2000 节点）做
/// 语义解析；读树失败或没有带名候选就维持原命中（保守确认底线不放宽）。
async fn hit_node(window_id: &str, x: f64, y: f64) -> Option<UiNode> {
    let wid = window_id.to_string();
    let probe = tauri::async_runtime::spawn_blocking(move || match hit_test(&wid, x, y) {
        Ok(node) => node,
        Err(e) => {
            log::debug!(target: "bot_ui", "ui_mouse 落点命中读取失败，按无命中处理：{e}");
            None
        }
    })
    .await
    .unwrap_or_else(|e| {
        log::warn!(target: "bot_ui", "ui_mouse 落点命中线程失败，按无命中处理：{e}");
        None
    })?;
    if !is_unlabeled_container(&probe) {
        return Some(probe);
    }
    let wid = window_id.to_string();
    let tree =
        tauri::async_runtime::spawn_blocking(move || crate::ui::inspect_tree(&wid, 16, 2000)).await;
    let tree = match tree {
        Ok(Ok(tree)) => tree,
        Ok(Err(e)) => {
            log::debug!(target: "bot_ui", "ui_mouse 落点命中读树失败，按原命中处理：{e}");
            return Some(probe);
        }
        Err(e) => {
            log::warn!(target: "bot_ui", "ui_mouse 落点命中读树线程失败，按原命中处理：{e}");
            return Some(probe);
        }
    };
    match resolve_hit_semantic(&probe, (x, y), &tree) {
        Some(node) => Some(node),
        None => {
            log::debug!(
                target: "bot_ui",
                "ui_mouse 落点命中未解析到带名控件（role={}），按原命中确认",
                probe.role
            );
            Some(probe)
        }
    }
}

/// 整屏落点命中（起点 + drag 终点；读取失败 fail-closed 上抛）
struct ScreenHits {
    start: Option<ScreenHit>,
    end: Option<ScreenHit>,
}

/// 整屏命中读取失败分类：落点在本应用窗口时按自身窗口拒绝，其余保持读取失败错误
fn screen_hit_failure(error: &str, own_window: bool) -> ToolResult {
    if own_window {
        ToolResult::denied(OWN_WINDOW_SCREEN_DENIED)
    } else {
        ToolResult::error(format!("读取整屏落点命中失败：{error}"), Vec::new())
    }
}

fn screen_hit_failure_at(point: (f64, f64), error: &str) -> ToolResult {
    screen_hit_failure(error, crate::ui::point_in_own_window(point.0, point.1))
}

async fn screen_hits_for(
    req: &MouseRequest,
    start: (f64, f64),
    end: (f64, f64),
) -> Result<ScreenHits, ToolResult> {
    let is_drag = req.gesture == UiMouseGesture::Drag;
    tauri::async_runtime::spawn_blocking(move || {
        let start_hit =
            screen_hit_test(start.0, start.1).map_err(|e| screen_hit_failure_at(start, &e))?;
        let end_hit = if is_drag {
            screen_hit_test(end.0, end.1).map_err(|e| screen_hit_failure_at(end, &e))?
        } else {
            start_hit.clone()
        };
        Ok(ScreenHits {
            start: start_hit,
            end: end_hit,
        })
    })
    .await
    .unwrap_or_else(|e| {
        Err(ToolResult::error(
            format!("整屏坐标命中线程失败：{e}"),
            Vec::new(),
        ))
    })
}

/// 整屏命中校验：自身窗口拒绝，命中应用查遮蔽名单（读不到命中时按前台应用 fail-closed）
fn screen_gate_hit<R: tauri::Runtime>(
    app: &AppHandle<R>,
    hit: Option<&ScreenHit>,
) -> Result<(), ToolResult> {
    let Some(hit) = hit else {
        return match crate::vc::blocklist::blocked_focused_app(app) {
            Ok(Some(name)) => {
                crate::audit::write_event(
                    app,
                    crate::audit::AuditLevel::Info,
                    "vc.blocked_app_skip",
                    &[
                        ("app", name.clone()),
                        ("via", "screen_fallback".to_string()),
                    ],
                );
                Err(ToolResult::denied(format!(
                    "「{name}」在你设置的遮蔽名单里：不读取界面、不操作也不截图。可在 设置 › 语音操控 调整遮蔽名单。"
                )))
            }
            Ok(None) => Ok(()),
            Err(e) => Err(ToolResult::denied(format!(
                "读取遮蔽名单失败，为保护隐私已拒绝整屏坐标操作：{e}"
            ))),
        };
    };
    if hit.pid == std::process::id() as i32 {
        return Err(ToolResult::denied(OWN_WINDOW_SCREEN_DENIED));
    }
    if let Err(msg) = crate::vc::blocklist::gate_app_with(app, &hit.app) {
        crate::audit::write_event(
            app,
            crate::audit::AuditLevel::Info,
            "vc.blocked_app_skip",
            &[("app", hit.app.clone()), ("via", "screen_hit".to_string())],
        );
        return Err(ToolResult::denied(msg));
    }
    Ok(())
}

fn screen_gate_hits<R: tauri::Runtime>(
    app: &AppHandle<R>,
    hits: &ScreenHits,
    is_drag: bool,
) -> Result<(), ToolResult> {
    screen_gate_hit(app, hits.start.as_ref())?;
    if is_drag {
        screen_gate_hit(app, hits.end.as_ref())?;
    }
    Ok(())
}

/// 整屏落点签名：确认前与注入前比对，控件 / 应用变了就放弃
type ScreenHitKey = Option<(i32, String, String, String)>;

fn screen_hit_key(hit: Option<&ScreenHit>) -> ScreenHitKey {
    hit.map(|h| {
        (
            h.pid,
            h.node.role.clone(),
            h.node.title.clone(),
            h.node.description.clone(),
        )
    })
}

/// 注入锁内复核整屏落点：自身窗口 / 遮蔽名单 / 与确认前是同一目标
fn verify_screen_point<R: tauri::Runtime>(
    app: &AppHandle<R>,
    point: (f64, f64),
    expected: &ScreenHitKey,
) -> Result<(), String> {
    let hit =
        screen_hit_test(point.0, point.1).map_err(|e| screen_hit_failure_at(point, &e).text)?;
    if let Some(h) = hit.as_ref() {
        if h.pid == std::process::id() as i32 {
            return Err("落点在本应用窗口上，已放弃整屏坐标操作".to_string());
        }
        crate::vc::blocklist::gate_app_with(app, &h.app)?;
    }
    if &screen_hit_key(hit.as_ref()) != expected {
        return Err(
            "确认后落点对应的控件或应用已变化（可能窗口被切走 / 界面变了），已放弃操作，请重新确认后再试"
                .to_string(),
        );
    }
    Ok(())
}

/// 点击的手势视觉状态（按按键区分左右中键；连击重复发同一状态触发多次涟漪）
fn click_state(button: UiMouseButton) -> &'static str {
    match button {
        UiMouseButton::Left => "click",
        UiMouseButton::Right => "right-click",
        UiMouseButton::Middle => "middle-click",
    }
}

/// 滚轮的手势视觉状态（按方向区分）
fn scroll_state(direction: UiScrollDirection) -> &'static str {
    match direction {
        UiScrollDirection::Up => "scroll-up",
        UiScrollDirection::Down => "scroll-down",
    }
}

/// 实际执行鼠标手势（必须在注入锁内、阻塞线程执行）
fn perform_mouse_gesture<R: tauri::Runtime>(
    app: &AppHandle<R>,
    plan: MousePlan,
    start: (f64, f64),
    end: (f64, f64),
) -> Result<(), String> {
    let from = crate::ui::cursor_position().unwrap_or(start);
    crate::voice::cursor::begin(app, from.0, from.1);
    let result = run_mouse_gesture(app, plan, from, start, end);
    crate::voice::cursor::finish(app);
    result
}

fn run_mouse_gesture<R: tauri::Runtime>(
    app: &AppHandle<R>,
    plan: MousePlan,
    from: (f64, f64),
    start: (f64, f64),
    end: (f64, f64),
) -> Result<(), String> {
    for (x, y) in ease_path(from, start, MOUSE_MOVE_STEPS) {
        crate::ui::move_cursor_to(x, y)?;
        crate::voice::cursor::move_to(app, x, y);
        std::thread::sleep(std::time::Duration::from_millis(MOUSE_STEP_DELAY_MS));
    }
    match plan.gesture {
        UiMouseGesture::Move => Ok(()),
        UiMouseGesture::Click => {
            let state = click_state(plan.button);
            for i in 0..plan.count {
                crate::voice::cursor::set_state(app, state);
                crate::ui::press_button_at(plan.button, start.0, start.1)?;
                std::thread::sleep(std::time::Duration::from_millis(CLICK_PRESS_MS));
                crate::ui::release_button_at(plan.button, start.0, start.1)?;
                if i + 1 < plan.count {
                    std::thread::sleep(std::time::Duration::from_millis(CLICK_REPEAT_DELAY_MS));
                }
            }
            // 给点击涟漪留一点可见时间
            std::thread::sleep(std::time::Duration::from_millis(CLICK_SETTLE_MS));
            Ok(())
        }
        UiMouseGesture::Drag => {
            crate::voice::cursor::set_state(app, "drag-start");
            crate::ui::press_button_at(plan.button, start.0, start.1)?;
            let mut last = start;
            let mut path_error: Option<String> = None;
            for (x, y) in ease_path(start, end, MOUSE_DRAG_STEPS) {
                if let Err(e) = crate::ui::drag_button_to(plan.button, x, y) {
                    path_error = Some(e);
                    break;
                }
                last = (x, y);
                crate::voice::cursor::move_to(app, x, y);
                crate::voice::cursor::set_state(app, "drag");
                std::thread::sleep(std::time::Duration::from_millis(MOUSE_STEP_DELAY_MS));
            }
            // 无论拖拽中途是否报错都要尝试抬起按键，避免按键卡住
            let released = crate::ui::release_button_at(plan.button, last.0, last.1);
            crate::voice::cursor::set_state(app, "drag-end");
            match path_error {
                Some(e) => Err(e),
                None => released,
            }
        }
        UiMouseGesture::Scroll => {
            let direction = plan
                .direction
                .ok_or_else(|| "缺少滚动方向 direction".to_string())?;
            crate::voice::cursor::set_state(app, scroll_state(direction));
            crate::ui::scroll_at(start.0, start.1, direction, plan.lines)?;
            std::thread::sleep(std::time::Duration::from_millis(SCROLL_SETTLE_MS));
            Ok(())
        }
    }
}

/// 动作成功文案（含前后截图路径；click 保留「已点击」前缀供 claims 匹配）
fn mouse_success_text(
    req: &MouseRequest,
    w: &UiWindow,
    hit: Option<&UiNode>,
    before: Option<&std::path::Path>,
    after: Option<&std::path::Path>,
) -> String {
    let mut text = match req.gesture {
        UiMouseGesture::Move => format!(
            "已移动 agent 鼠标到坐标 ({:.0}, {:.0})（窗口「{}」）",
            req.x, req.y, w.title
        ),
        UiMouseGesture::Click => {
            let verb = click_verb(req.button, req.count);
            let mut text = if req.button == UiMouseButton::Left && req.count == 1 {
                format!(
                    "已点击坐标 ({:.0}, {:.0})（窗口「{}」）",
                    req.x, req.y, w.title
                )
            } else {
                format!(
                    "已点击坐标 ({:.0}, {:.0})（{verb}，窗口「{}」）",
                    req.x, req.y, w.title
                )
            };
            if let Some(node) = hit {
                text.push_str(&format!("，落点位于「{}」", hit_node_label(node)));
            }
            text
        }
        UiMouseGesture::Drag => {
            let tx = req.to_x.unwrap_or(0.0);
            let ty = req.to_y.unwrap_or(0.0);
            let btn = match req.button {
                UiMouseButton::Left => "",
                UiMouseButton::Right => "，鼠标右键",
                UiMouseButton::Middle => "，鼠标中键",
            };
            format!(
                "已拖动 agent 鼠标从坐标 ({:.0}, {:.0}) 到 ({:.0}, {:.0})（窗口「{}」{btn}）",
                req.x, req.y, tx, ty, w.title
            )
        }
        UiMouseGesture::Scroll => format!(
            "已{}滚动 {} 行（窗口「{}」，坐标 ({:.0}, {:.0})）",
            if req.direction == Some(UiScrollDirection::Up) {
                "向上"
            } else {
                "向下"
            },
            req.lines,
            w.title,
            req.x,
            req.y
        ),
    };
    if let Some(b) = before {
        text.push_str(&format!("\n动作前截图：{}", b.display()));
    }
    if let Some(a) = after {
        text.push_str(&format!("\n动作后截图：{}", a.display()));
    }
    text
}

/// 整屏模式成功文案（含前后截图路径；click 保留「已点击」前缀供 claims 匹配）
fn screen_mouse_success_text(
    req: &MouseRequest,
    hit: Option<&ScreenHit>,
    before: Option<&std::path::Path>,
    after: Option<&std::path::Path>,
) -> String {
    let hit_suffix = hit
        .map(|h| format!("，落点位于「{}」的「{}」", h.app, hit_node_label(&h.node)))
        .unwrap_or_default();
    let mut text = match req.gesture {
        UiMouseGesture::Move => format!(
            "已移动 agent 鼠标到屏幕坐标 ({:.0}, {:.0}){hit_suffix}",
            req.x, req.y
        ),
        UiMouseGesture::Click => {
            let verb = click_verb(req.button, req.count);
            if req.button == UiMouseButton::Left && req.count == 1 {
                format!("已点击屏幕坐标 ({:.0}, {:.0}){hit_suffix}", req.x, req.y)
            } else {
                format!(
                    "已点击屏幕坐标 ({:.0}, {:.0})（{verb}）{hit_suffix}",
                    req.x, req.y
                )
            }
        }
        UiMouseGesture::Drag => {
            let btn = match req.button {
                UiMouseButton::Left => "",
                UiMouseButton::Right => "，鼠标右键",
                UiMouseButton::Middle => "，鼠标中键",
            };
            format!(
                "已拖动 agent 鼠标从屏幕坐标 ({:.0}, {:.0}) 到 ({:.0}, {:.0}){btn}{hit_suffix}",
                req.x,
                req.y,
                req.to_x.unwrap_or(0.0),
                req.to_y.unwrap_or(0.0)
            )
        }
        UiMouseGesture::Scroll => format!(
            "已{}滚动 {} 行（屏幕坐标 ({:.0}, {:.0})）{hit_suffix}",
            if req.direction == Some(UiScrollDirection::Up) {
                "向上"
            } else {
                "向下"
            },
            req.lines,
            req.x,
            req.y
        ),
    };
    if let Some(b) = before {
        text.push_str(&format!("\n动作前截图：{}", b.display()));
    }
    if let Some(a) = after {
        text.push_str(&format!("\n动作后截图：{}", a.display()));
    }
    text
}

/// 记一条 ui.mouse 审计（按手势带出各自参数）
fn audit_mouse_success<R: tauri::Runtime>(
    app: &AppHandle<R>,
    req: &MouseRequest,
    w: Option<&UiWindow>,
    hit: Option<&ScreenHit>,
) {
    let gesture_name = req.gesture.as_str();
    let window = req.audit_window();
    let app_name = match w {
        Some(w) => w.app.as_str(),
        None => hit.map(|h| h.app.as_str()).unwrap_or("屏幕"),
    };
    let (x_s, y_s) = (format!("{:.0}", req.x), format!("{:.0}", req.y));
    match req.gesture {
        UiMouseGesture::Drag => {
            crate::audit_event!(
                app,
                crate::audit::AuditLevel::Info,
                "ui.mouse",
                "window" => window,
                "gesture" => gesture_name,
                "x" => &x_s,
                "y" => &y_s,
                "button" => req.button.as_str(),
                "toX" => format!("{:.0}", req.to_x.unwrap_or(0.0)),
                "toY" => format!("{:.0}", req.to_y.unwrap_or(0.0)),
                "app" => app_name,
            );
        }
        UiMouseGesture::Click => {
            crate::audit_event!(
                app,
                crate::audit::AuditLevel::Info,
                "ui.mouse",
                "window" => window,
                "gesture" => gesture_name,
                "x" => &x_s,
                "y" => &y_s,
                "button" => req.button.as_str(),
                "count" => req.count,
                "app" => app_name,
            );
        }
        UiMouseGesture::Scroll => {
            crate::audit_event!(
                app,
                crate::audit::AuditLevel::Info,
                "ui.mouse",
                "window" => window,
                "gesture" => gesture_name,
                "x" => &x_s,
                "y" => &y_s,
                "direction" => if req.direction == Some(UiScrollDirection::Up) {
                    "up"
                } else {
                    "down"
                },
                "lines" => req.lines,
                "app" => app_name,
            );
        }
        UiMouseGesture::Move => {
            crate::audit_event!(
                app,
                crate::audit::AuditLevel::Info,
                "ui.mouse",
                "window" => window,
                "gesture" => gesture_name,
                "x" => &x_s,
                "y" => &y_s,
                "app" => app_name,
            );
        }
    }
}

/// ui_mouse：agent 专用鼠标（move / click / drag / scroll；支持左/右/中键与连击）
pub async fn tool_ui_mouse<R: tauri::Runtime>(
    app: &AppHandle<R>,
    args: &str,
    interactive: bool,
    session_id: Option<&str>,
    feedback: bool,
) -> ToolResult {
    if let Some(t) = super::gate_enabled(app).await {
        return t;
    }
    let v = crate::bot::parse_args(args);
    let req = match parse_mouse_request(&v) {
        Ok(r) => r,
        Err(msg) => return ToolResult::denied(msg),
    };
    let Some(wid) = req.window_id.clone() else {
        return tool_ui_mouse_screen(app, &req, interactive, session_id).await;
    };
    let w = match super::gate_window(app, &wid) {
        Ok(w) => w,
        Err(t) => return t,
    };
    let (start, _end) = match points_for(&req, false).await {
        Ok(points) => points,
        Err(t) => return t,
    };
    // 前台闸入口快查（fail-closed）；确认弹窗后与注入锁内还会再查一次
    if let Err(msg) = mouse_foreground_verdict(crate::ui::window_is_foreground(&wid)) {
        return ToolResult::denied(msg);
    }
    let hit = if req.gesture == UiMouseGesture::Click {
        hit_node(&wid, start.0, start.1).await
    } else {
        None
    };
    let trusted = super::app_is_trusted(app, &w);
    let vc = crate::vc::is_vc_session(session_id);
    let auto_approve = vc && crate::voice::hotkey::mouse_auto_approve_enabled(app);
    let (needs_confirm, reason) =
        mouse_confirm_decision(trusted, vc, auto_approve, req.gesture, hit.as_ref());
    let detail = mouse_confirm_detail(&w, &req, hit.as_ref(), trusted);
    if let Some(t) = super::gate_dangerous(
        app,
        "ui_mouse",
        &detail,
        needs_confirm,
        reason,
        super::trust_target_for(&w, trusted),
        interactive,
        session_id,
    )
    .await
    {
        return t;
    }
    // 变更类手势（click / drag）扣语音预算、留前后追踪截图；scroll 与 ui_scroll
    // 同口径不扣预算、不留前后追踪截图，但成功后同样接动作反馈；move 只移动光标。
    let side_effect = matches!(req.gesture, UiMouseGesture::Click | UiMouseGesture::Drag);
    let wants_feedback = side_effect || req.gesture == UiMouseGesture::Scroll;
    let before = if side_effect {
        super::trace_shot(app, "before").await
    } else {
        None
    };
    // 窗口复用闸：确认弹窗可能等了很久，期间窗口可能已经换了
    if let Err(t) = super::gate_window_unchanged(&wid, &w) {
        return t;
    }
    // 语音会话预算：确认过了才计——用户拒绝的动作不占预算；move / scroll 不计
    if side_effect {
        if let Err(msg) = crate::vc::consume_mutating(session_id) {
            return ToolResult::denied(msg);
        }
    }
    let pre_tree = if wants_feedback && vc && feedback {
        crate::vc::context::snapshot_tree(&wid).await
    } else {
        None
    };
    let app_for_blocking = app.clone();
    let wid_for_blocking = wid.clone();
    let plan = req.plan();
    let (norm_x, norm_y) = (req.x, req.y);
    let to_point = (req.to_x, req.to_y);
    let res = tauri::async_runtime::spawn_blocking(move || {
        super::with_inject_lock(|| {
            if needs_confirm {
                super::restore_foreground_after_confirm(&wid_for_blocking)?;
            }
            mouse_foreground_verdict(crate::ui::window_is_foreground(&wid_for_blocking))?;
            // 确认 / 等锁期间窗口可能移动：按锁内实时矩形重新换算起终点
            let rect = window_frame(&wid_for_blocking)?;
            let start = normalized_point_to_screen(norm_x, norm_y, rect)?;
            let end = match plan.gesture {
                UiMouseGesture::Drag => {
                    let to_x = to_point.0.ok_or_else(|| "缺少拖动终点 toX".to_string())?;
                    let to_y = to_point.1.ok_or_else(|| "缺少拖动终点 toY".to_string())?;
                    normalized_point_to_screen(to_x, to_y, rect)?
                }
                _ => start,
            };
            perform_mouse_gesture(&app_for_blocking, plan, start, end)
        })
    })
    .await
    .unwrap_or_else(|e| Err(format!("鼠标操作线程失败：{e}")));
    match res {
        Ok(()) => {
            let after = if side_effect {
                super::trace_shot(app, "after").await
            } else {
                None
            };
            let text =
                mouse_success_text(&req, &w, hit.as_ref(), before.as_deref(), after.as_deref());
            audit_mouse_success(app, &req, Some(&w), None);
            if wants_feedback {
                let fb = super::vc_action_feedback(
                    app,
                    vc && feedback,
                    session_id,
                    &wid,
                    &w.app,
                    &w.title,
                    pre_tree,
                )
                .await;
                fb.finish(text)
            } else {
                ToolResult::ok(text, Vec::new())
            }
        }
        Err(e) => ToolResult::error(format!("鼠标操作失败：{e}"), Vec::new()),
    }
}

/// 整屏坐标模式：操作桌面 / 菜单栏 / Dock 等窗口外目标
async fn tool_ui_mouse_screen<R: tauri::Runtime>(
    app: &AppHandle<R>,
    req: &MouseRequest,
    interactive: bool,
    session_id: Option<&str>,
) -> ToolResult {
    let (start, end) = match points_for(req, true).await {
        Ok(points) => points,
        Err(t) => return t,
    };
    let hits = match screen_hits_for(req, start, end).await {
        Ok(h) => h,
        Err(t) => return t,
    };
    let is_drag = req.gesture == UiMouseGesture::Drag;
    if let Err(t) = screen_gate_hits(app, &hits, is_drag) {
        return t;
    }
    let vc = crate::vc::is_vc_session(session_id);
    let hit = hits.start.as_ref();
    let auto_approve = vc && crate::voice::hotkey::mouse_auto_approve_enabled(app);
    let start_trusted = vc
        && !auto_approve
        && hits
            .start
            .as_ref()
            .is_some_and(|h| super::app_name_is_trusted(app, &h.app));
    let end_trusted = vc
        && !auto_approve
        && hits
            .end
            .as_ref()
            .is_some_and(|h| super::app_name_is_trusted(app, &h.app));
    let (needs_confirm, reason) = screen_mouse_confirm_decision(
        vc,
        auto_approve,
        req.gesture,
        &hits,
        start_trusted,
        end_trusted,
    );
    let untrusted_app = if vc && !auto_approve {
        if let Some(h) = hits.start.as_ref().filter(|_| !start_trusted) {
            Some(h.app.as_str())
        } else if is_drag {
            hits.end
                .as_ref()
                .filter(|_| !end_trusted)
                .map(|h| h.app.as_str())
        } else {
            None
        }
    } else {
        None
    };
    let detail = screen_confirm_detail(req, hit, untrusted_app);
    let trust_target = untrusted_app.map(|name| crate::bot_slash::TrustAppTarget::new(name, name));
    if let Some(t) = super::gate_dangerous(
        app,
        "ui_mouse",
        &detail,
        needs_confirm,
        reason,
        trust_target,
        interactive,
        session_id,
    )
    .await
    {
        return t;
    }
    let side_effect = matches!(req.gesture, UiMouseGesture::Click | UiMouseGesture::Drag);
    let before = if side_effect {
        super::trace_shot(app, "before").await
    } else {
        None
    };
    if side_effect {
        if let Err(msg) = crate::vc::consume_mutating(session_id) {
            return ToolResult::denied(msg);
        }
    }
    let app_for_blocking = app.clone();
    let plan = req.plan();
    let expected_start = screen_hit_key(hits.start.as_ref());
    let expected_end = screen_hit_key(hits.end.as_ref());
    let (norm_x, norm_y) = (req.x, req.y);
    let to_point = (req.to_x, req.to_y);
    let res = tauri::async_runtime::spawn_blocking(move || {
        super::with_inject_lock(|| {
            // 确认 / 等锁期间屏幕布局或窗口可能变化：按锁内整屏矩形重算并复核目标
            let rect = primary_screen_frame()?;
            let start = normalized_point_to_screen(norm_x, norm_y, rect)?;
            let end = match plan.gesture {
                UiMouseGesture::Drag => {
                    let to_x = to_point.0.ok_or_else(|| "缺少拖动终点 toX".to_string())?;
                    let to_y = to_point.1.ok_or_else(|| "缺少拖动终点 toY".to_string())?;
                    normalized_point_to_screen(to_x, to_y, rect)?
                }
                _ => start,
            };
            verify_screen_point(&app_for_blocking, start, &expected_start)?;
            if plan.gesture == UiMouseGesture::Drag {
                verify_screen_point(&app_for_blocking, end, &expected_end)?;
            }
            perform_mouse_gesture(&app_for_blocking, plan, start, end)
        })
    })
    .await
    .unwrap_or_else(|e| Err(format!("鼠标操作线程失败：{e}")));
    match res {
        Ok(()) => {
            let after = if side_effect {
                super::trace_shot(app, "after").await
            } else {
                None
            };
            let hit = hits.start.as_ref();
            let text = screen_mouse_success_text(req, hit, before.as_deref(), after.as_deref());
            audit_mouse_success(app, req, None, hit);
            ToolResult::ok(text, Vec::new())
        }
        Err(e) => ToolResult::error(format!("鼠标操作失败：{e}"), Vec::new()),
    }
}

#[cfg(test)]
#[path = "mouse_tests.rs"]
mod tests;
