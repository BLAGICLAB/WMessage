//! agent 鼠标：窗口矩形 / 归一化坐标换算 / 手势解析 / 缓动路径 + 平台鼠标事件分发。
//!
//! 坐标统一用归一化值（x/y 0–1000），避开截图缩放、多屏与 DPI 换算歧义；
//! 窗口模式基准是目标窗口实时矩形，整屏模式基准是整屏截图的同口径矩形
//! （macOS 主显示器，Windows 虚拟桌面）；平台鼠标事件用同一套屏幕坐标
//! （macOS 全局点坐标，Windows 物理像素）。

use super::{reject_own_window, UiNode, UiScrollDirection};

/// 整屏坐标命中结果（屏幕模式：落点控件 + 所属应用）
#[derive(Clone, Debug)]
pub struct ScreenHit {
    pub node: UiNode,
    pub pid: i32,
    pub app: String,
}

/// 窗口在屏幕坐标系中的矩形（左上角原点）
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UiRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl UiRect {
    /// 点是否落在矩形内（右/下边界开区间，与窗口像素区域一致）
    #[cfg(test)]
    pub fn contains(&self, x: f64, y: f64) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.width && y < self.y + self.height
    }
}

/// ui_mouse 支持的鼠标手势
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiMouseGesture {
    Move,
    Click,
    Drag,
    Scroll,
}

impl UiMouseGesture {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Move => "move",
            Self::Click => "click",
            Self::Drag => "drag",
            Self::Scroll => "scroll",
        }
    }
}

/// 手势名解析（大小写不敏感、忽略首尾空白）
pub fn parse_mouse_gesture(name: &str) -> Option<UiMouseGesture> {
    match name.trim().to_ascii_lowercase().as_str() {
        "move" => Some(UiMouseGesture::Move),
        "click" => Some(UiMouseGesture::Click),
        "drag" => Some(UiMouseGesture::Drag),
        "scroll" => Some(UiMouseGesture::Scroll),
        _ => None,
    }
}

/// 鼠标按键（click / drag 可指定；默认左键）
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiMouseButton {
    Left,
    Right,
    Middle,
}

impl UiMouseButton {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Right => "right",
            Self::Middle => "middle",
        }
    }
}

/// 按键名解析（大小写不敏感、忽略首尾空白）
pub fn parse_mouse_button(name: &str) -> Option<UiMouseButton> {
    match name.trim().to_ascii_lowercase().as_str() {
        "left" => Some(UiMouseButton::Left),
        "right" => Some(UiMouseButton::Right),
        "middle" => Some(UiMouseButton::Middle),
        _ => None,
    }
}

/// 归一化坐标上限（0 = 窗口左/上边，1000 = 右/下边）
pub const NORMALIZED_MAX: f64 = 1000.0;
/// 单次移动缓动步数（约 12 × 14ms ≈ 170ms，人眼可见又不拖沓）
pub const MOUSE_MOVE_STEPS: usize = 12;
/// 拖拽缓动步数
pub const MOUSE_DRAG_STEPS: usize = 20;
/// 每步之间的停顿（毫秒）
pub const MOUSE_STEP_DELAY_MS: u64 = 14;

/// 归一化坐标校验（工具层与 ui_batch 预检共用同一口径）
pub fn validate_normalized_point(x: f64, y: f64) -> Result<(), String> {
    if !x.is_finite() || !y.is_finite() {
        return Err("坐标必须是有限数值".to_string());
    }
    if !(0.0..=NORMALIZED_MAX).contains(&x) || !(0.0..=NORMALIZED_MAX).contains(&y) {
        return Err(format!(
            "坐标 ({x}, {y}) 超出归一化范围：x/y 应在 0-1000 之间（左上角 0,0，右下角 1000,1000）"
        ));
    }
    Ok(())
}

/// 窗口内归一化坐标 → 屏幕坐标
///
/// 1000 映射到窗口右/下边界时收回到最后一个像素（避免点到窗口外一格）；
/// 窗口尺寸无效（最小化 / 隐藏）或坐标越界一律拒绝。
pub fn normalized_point_to_screen(x: f64, y: f64, rect: UiRect) -> Result<(f64, f64), String> {
    validate_normalized_point(x, y)?;
    if !rect.x.is_finite() || !rect.y.is_finite() {
        return Err("窗口位置无效（坐标不是有限值），无法换算屏幕坐标".to_string());
    }
    if !rect.width.is_finite()
        || !rect.height.is_finite()
        || rect.width <= 0.0
        || rect.height <= 0.0
    {
        return Err("窗口尺寸无效（可能已最小化或隐藏），无法换算屏幕坐标".to_string());
    }
    let sx = rect.x + x / NORMALIZED_MAX * rect.width;
    let sy = rect.y + y / NORMALIZED_MAX * rect.height;
    let max_x = rect.x + (rect.width - 0.5).max(0.0);
    let max_y = rect.y + (rect.height - 0.5).max(0.0);
    Ok((sx.min(max_x), sy.min(max_y)))
}

/// 缓动路径采样（ease-in-out cubic）：返回从起点之后到终点（含）的 steps 个点
pub fn ease_path(from: (f64, f64), to: (f64, f64), steps: usize) -> Vec<(f64, f64)> {
    let n = steps.max(1);
    (1..=n)
        .map(|i| {
            let t = i as f64 / n as f64;
            let e = if t < 0.5 {
                4.0 * t * t * t
            } else {
                1.0 - (-2.0 * t + 2.0).powi(3) / 2.0
            };
            (from.0 + (to.0 - from.0) * e, from.1 + (to.1 - from.1) * e)
        })
        .collect()
}

// 平台分发

/// 目标窗口当前在屏幕上的矩形（阻塞调用，需在阻塞线程执行）
pub fn window_frame(window_id: &str) -> Result<UiRect, String> {
    reject_own_window(window_id)?;
    #[cfg(target_os = "macos")]
    {
        super::macos::window_frame(window_id)
    }
    #[cfg(windows)]
    {
        super::windows::window_frame(window_id)
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let _ = window_id;
        Err("当前平台不支持 UI 自动化".into())
    }
}

/// 屏幕坐标点命中的控件（用于语音会话的确认底线判定；读不到返回 Ok(None)）
pub fn hit_test(window_id: &str, x: f64, y: f64) -> Result<Option<UiNode>, String> {
    reject_own_window(window_id)?;
    #[cfg(target_os = "macos")]
    {
        super::macos::hit_test(window_id, x, y)
    }
    #[cfg(windows)]
    {
        super::windows::hit_test(window_id, x, y)
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let _ = (window_id, x, y);
        Err("当前平台不支持 UI 自动化".into())
    }
}

/// 整屏归一化坐标的基准矩形（与整屏截图同口径：macOS 主显示器 / Windows 虚拟桌面）
pub fn primary_screen_frame() -> Result<UiRect, String> {
    #[cfg(target_os = "macos")]
    {
        macos_primary_screen_frame()
    }
    #[cfg(windows)]
    {
        super::windows::primary_screen_frame()
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        Err("当前平台不支持 UI 自动化".into())
    }
}

/// 整屏坐标点命中的对象（系统级命中：桌面 / 菜单栏 / Dock / 任意窗口）
pub fn screen_hit_test(x: f64, y: f64) -> Result<Option<ScreenHit>, String> {
    #[cfg(target_os = "macos")]
    {
        macos_screen_hit_test(x, y)
    }
    #[cfg(windows)]
    {
        super::windows::screen_hit_test(x, y)
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let _ = (x, y);
        Err("当前平台不支持 UI 自动化".into())
    }
}

#[cfg(target_os = "macos")]
fn macos_primary_screen_frame() -> Result<UiRect, String> {
    use objc2_core_graphics::{CGDisplayBounds, CGMainDisplayID};
    let bounds = CGDisplayBounds(CGMainDisplayID());
    if bounds.size.width <= 0.0 || bounds.size.height <= 0.0 {
        return Err("主显示器尺寸无效（读不到屏幕范围）".into());
    }
    Ok(UiRect {
        x: bounds.origin.x,
        y: bounds.origin.y,
        width: bounds.size.width,
        height: bounds.size.height,
    })
}

/// 屏幕点是否落在本应用普通层级窗口内（整屏命中读取失败时区分自身窗口）
pub fn point_in_own_window(x: f64, y: f64) -> bool {
    #[cfg(target_os = "macos")]
    {
        macos_point_in_own_window(x, y)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (x, y);
        false
    }
}

#[cfg(target_os = "macos")]
extern "C" {
    fn CFArrayGetCount(array: *const objc2_core_foundation::CFArray) -> isize;
    fn CFArrayGetValueAtIndex(
        array: *const objc2_core_foundation::CFArray,
        idx: isize,
    ) -> *const objc2_core_foundation::CFType;
    fn CFDictionaryGetValue(
        dict: *const objc2_core_foundation::CFType,
        key: *const objc2_core_foundation::CFType,
    ) -> *const objc2_core_foundation::CFType;
    fn CFNumberGetValue(
        number: *const objc2_core_foundation::CFType,
        the_type: isize,
        value_ptr: *mut i64,
    ) -> bool;
}

#[cfg(target_os = "macos")]
const CF_NUMBER_SINT64: isize = 4;
#[cfg(target_os = "macos")]
const CF_NUMBER_FLOAT64: isize = 6;

#[cfg(target_os = "macos")]
fn macos_point_in_own_window(x: f64, y: f64) -> bool {
    use objc2_core_foundation::{CFArray, CFType};
    use objc2_core_graphics::{
        kCGNullWindowID, kCGWindowBounds, kCGWindowLayer, kCGWindowOwnerPID,
        CGWindowListCopyWindowInfo, CGWindowListOption,
    };
    unsafe {
        let Some(list) =
            CGWindowListCopyWindowInfo(CGWindowListOption::OptionOnScreenOnly, kCGNullWindowID)
        else {
            return false;
        };
        let list_ref: &CFArray = &list;
        let n = CFArrayGetCount(list_ref);
        let pid_key: &CFType = kCGWindowOwnerPID;
        let layer_key: &CFType = kCGWindowLayer;
        let bounds_key: &CFType = kCGWindowBounds;
        let own_pid = std::process::id() as i64;
        for i in 0..n {
            let dict = CFArrayGetValueAtIndex(list_ref, i);
            if dict.is_null() {
                continue;
            }
            let mut win_pid: i64 = 0;
            let pid_val = CFDictionaryGetValue(dict, pid_key);
            if pid_val.is_null()
                || !CFNumberGetValue(pid_val, CF_NUMBER_SINT64, &mut win_pid)
                || win_pid != own_pid
            {
                continue;
            }
            let mut layer: i64 = 0;
            let layer_val = CFDictionaryGetValue(dict, layer_key);
            if layer_val.is_null()
                || !CFNumberGetValue(layer_val, CF_NUMBER_SINT64, &mut layer)
                || layer != 0
            {
                continue;
            }
            let bounds_val = CFDictionaryGetValue(dict, bounds_key);
            if bounds_val.is_null() {
                continue;
            }
            let Some((wx, wy, ww, wh)) = cg_window_bounds(bounds_val) else {
                continue;
            };
            if ww > 0.0 && wh > 0.0 && x >= wx && y >= wy && x < wx + ww && y < wy + wh {
                return true;
            }
        }
        false
    }
}

#[cfg(target_os = "macos")]
fn cg_window_bounds(bounds: *const objc2_core_foundation::CFType) -> Option<(f64, f64, f64, f64)> {
    use objc2_core_foundation::{CFString, CFType};
    fn number(bounds: *const CFType, key: &str) -> Option<f64> {
        let key_string = CFString::from_str(key);
        let key_cf: &CFType = &key_string;
        let val = unsafe { CFDictionaryGetValue(bounds, key_cf) };
        if val.is_null() {
            return None;
        }
        let mut out: f64 = 0.0;
        let ok = unsafe {
            CFNumberGetValue(val, CF_NUMBER_FLOAT64, (&mut out as *mut f64).cast::<i64>())
        };
        ok.then_some(out)
    }
    Some((
        number(bounds, "X")?,
        number(bounds, "Y")?,
        number(bounds, "Width")?,
        number(bounds, "Height")?,
    ))
}

#[cfg(target_os = "macos")]
fn macos_screen_hit_test(x: f64, y: f64) -> Result<Option<ScreenHit>, String> {
    use objc2_app_kit::NSRunningApplication;
    use objc2_application_services::{AXError, AXUIElement};
    use objc2_core_foundation::CFRetained;
    use std::ptr::NonNull;
    if !super::macos::accessibility_trusted() {
        return Err(crate::bot::permission_gap_notice("「辅助功能」"));
    }
    let system = unsafe { AXUIElement::new_system_wide() };
    let mut raw: *const AXUIElement = std::ptr::null();
    let err =
        unsafe { system.copy_element_at_position(x as f32, y as f32, NonNull::from(&mut raw)) };
    if err == AXError::NoValue {
        return Ok(None);
    }
    if err != AXError::Success || raw.is_null() {
        return Err(format!("整屏坐标命中读取失败（AXError {err:?}）"));
    }
    let Some(ptr) = NonNull::new(raw.cast_mut()) else {
        return Ok(None);
    };
    let el = unsafe { CFRetained::from_raw(ptr) };
    let mut pid: libc::pid_t = 0;
    let pid_err = unsafe { el.pid(NonNull::from(&mut pid)) };
    if pid_err != AXError::Success || pid <= 0 {
        return Err(format!("整屏坐标命中读不到所属应用（AXError {pid_err:?}）"));
    }
    let app = NSRunningApplication::runningApplicationWithProcessIdentifier(pid)
        .and_then(|app| app.localizedName().map(|n| n.to_string()))
        .filter(|n| !n.trim().is_empty())
        .unwrap_or_else(|| format!("pid {pid}"));
    let node = super::macos::node_from_element(&el, format!("screen.{pid}.hit"));
    Ok(Some(ScreenHit { node, pid, app }))
}

/// 当前鼠标位置（屏幕坐标）
pub fn cursor_position() -> Result<(f64, f64), String> {
    #[cfg(target_os = "macos")]
    {
        super::macos::cursor_position()
    }
    #[cfg(windows)]
    {
        super::windows::cursor_position()
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        Err("当前平台不支持 UI 自动化".into())
    }
}

/// 发一个鼠标移动到屏幕坐标
pub fn move_cursor_to(x: f64, y: f64) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        super::macos::move_cursor_to(x, y)
    }
    #[cfg(windows)]
    {
        super::windows::move_cursor_to(x, y)
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let _ = (x, y);
        Err("当前平台不支持 UI 自动化".into())
    }
}

/// 在屏幕坐标按下指定鼠标键
pub fn press_button_at(button: UiMouseButton, x: f64, y: f64) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        super::macos::press_button_at(button, x, y)
    }
    #[cfg(windows)]
    {
        super::windows::press_button_at(button, x, y)
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let _ = (button, x, y);
        Err("当前平台不支持 UI 自动化".into())
    }
}

/// 在屏幕坐标抬起指定鼠标键
pub fn release_button_at(button: UiMouseButton, x: f64, y: f64) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        super::macos::release_button_at(button, x, y)
    }
    #[cfg(windows)]
    {
        super::windows::release_button_at(button, x, y)
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let _ = (button, x, y);
        Err("当前平台不支持 UI 自动化".into())
    }
}

/// 按住指定鼠标键拖到屏幕坐标（平台发对应拖拽/移动事件）
pub fn drag_button_to(button: UiMouseButton, x: f64, y: f64) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        super::macos::drag_button_to(button, x, y)
    }
    #[cfg(windows)]
    {
        super::windows::drag_button_to(button, x, y)
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let _ = (button, x, y);
        Err("当前平台不支持 UI 自动化".into())
    }
}

/// 把系统指针移到屏幕坐标并发送滚轮滚动事件
pub fn scroll_at(x: f64, y: f64, direction: UiScrollDirection, lines: i64) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        super::macos::scroll_at(x, y, direction, lines)
    }
    #[cfg(windows)]
    {
        super::windows::scroll_at(x, y, direction, lines)
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let _ = (x, y, direction, lines);
        Err("当前平台不支持 UI 自动化".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f64, y: f64, width: f64, height: f64) -> UiRect {
        UiRect {
            x,
            y,
            width,
            height,
        }
    }

    /// 手势名白名单：只认 move / click / drag / scroll（大小写与空白容错）
    #[test]
    fn mouse_gesture_names_are_whitelisted() {
        assert_eq!(parse_mouse_gesture("move"), Some(UiMouseGesture::Move));
        assert_eq!(parse_mouse_gesture(" Click "), Some(UiMouseGesture::Click));
        assert_eq!(parse_mouse_gesture("DRAG"), Some(UiMouseGesture::Drag));
        assert_eq!(
            parse_mouse_gesture(" Scroll "),
            Some(UiMouseGesture::Scroll)
        );
        for bad in [
            "",
            "right-click",
            "double-click",
            "wheel",
            "down",
            "move_to",
        ] {
            assert_eq!(parse_mouse_gesture(bad), None, "「{bad}」不得被接受");
        }
    }

    /// 按键名白名单：只认 left / right / middle（大小写与空白容错）
    #[test]
    fn mouse_button_names_are_whitelisted() {
        assert_eq!(parse_mouse_button("left"), Some(UiMouseButton::Left));
        assert_eq!(parse_mouse_button(" Right "), Some(UiMouseButton::Right));
        assert_eq!(parse_mouse_button("MIDDLE"), Some(UiMouseButton::Middle));
        for bad in ["", "center", "primary", "secondary", "1", "left-click"] {
            assert_eq!(parse_mouse_button(bad), None, "「{bad}」不得被接受");
        }
    }

    /// 归一化坐标换算：中心 / 四角 / 越界 / 无效窗口尺寸
    #[test]
    fn normalized_point_maps_to_window_rect() {
        let r = rect(100.0, 200.0, 400.0, 200.0);
        assert_eq!(
            normalized_point_to_screen(500.0, 500.0, r).expect("中心可换算"),
            (300.0, 300.0)
        );
        assert_eq!(
            normalized_point_to_screen(0.0, 0.0, r).expect("左上角可换算"),
            (100.0, 200.0)
        );
        // 1000 映射到边界但收回到最后一个像素内，不能落到窗口外
        let (rx, ry) = normalized_point_to_screen(1000.0, 1000.0, r).expect("右下角可换算");
        assert!(r.contains(rx, ry), "右下角落点必须在窗口内");
        assert_eq!((rx, ry), (499.5, 399.5));
        assert!(
            normalized_point_to_screen(1001.0, 0.0, r).is_err(),
            "超出 0-1000 必须拒绝"
        );
        assert!(
            normalized_point_to_screen(-1.0, 0.0, r).is_err(),
            "负数必须拒绝"
        );
        assert!(
            normalized_point_to_screen(f64::NAN, 0.0, r).is_err(),
            "非有限值必须拒绝"
        );
        assert!(
            normalized_point_to_screen(500.0, 500.0, rect(0.0, 0.0, 0.0, 100.0)).is_err(),
            "窗口宽为 0 必须拒绝"
        );
    }

    /// 缓动路径：终点准确、单调推进、首点后于起点
    #[test]
    fn ease_path_reaches_target_monotonically() {
        let path = ease_path((0.0, 0.0), (100.0, 50.0), 10);
        assert_eq!(path.len(), 10);
        assert_eq!(*path.last().unwrap(), (100.0, 50.0));
        for pair in path.windows(2) {
            assert!(pair[1].0 >= pair[0].0 && pair[1].1 >= pair[0].1);
        }
        assert!(path[0].0 < 100.0, "首点不能直接瞬移到终点");
        let half = ease_path((0.0, 0.0), (100.0, 0.0), 2);
        assert!((half[0].0 - 50.0).abs() < 1e-6, "中点应对称落在一半");
        assert_eq!(ease_path((1.0, 2.0), (3.0, 4.0), 0).len(), 1);
    }

    /// 回归（VC-22）：macOS 滚动先把指针移到目标点再发滚轮，两次合成事件之间
    /// 必须等待系统路由生效，不能背靠背连发（旧光标位置会吃掉滚轮）。
    #[test]
    fn macos_scroll_at_waits_after_cursor_move_before_wheel() {
        let mac = include_str!("macos.rs");
        let body = mac
            .split("pub fn scroll_at(")
            .nth(1)
            .and_then(|s| s.split("// ── 窗口截图").next())
            .expect("scroll_at 必须存在");
        let moved = body
            .find("CGEventType::MouseMoved")
            .expect("滚动前必须先移动指针");
        let posted = body.find("CGEvent::post").expect("移动事件必须发出");
        let waited = body
            .find("std::thread::sleep(")
            .expect("移动指针后必须等待系统路由生效");
        let wheel = body
            .find("new_scroll_wheel_event2")
            .expect("随后必须发滚轮事件");
        assert!(
            moved < posted && posted < waited && waited < wheel,
            "移动指针与滚轮事件之间必须等待，避免旧光标位置吃滚轮"
        );
    }

    /// 接线守卫：两个平台后端都必须提供窗口矩形 / 鼠标原语与落点命中
    #[test]
    fn platform_backends_implement_mouse_primitives() {
        for (name, src) in [
            ("macos.rs", include_str!("macos.rs")),
            ("windows.rs", include_str!("windows.rs")),
        ] {
            for anchor in [
                "pub fn window_frame(",
                "pub fn hit_test(",
                "pub fn cursor_position(",
                "pub fn move_cursor_to(",
                "pub fn press_button_at(",
                "pub fn release_button_at(",
                "pub fn drag_button_to(",
                "pub fn scroll_at(",
            ] {
                assert!(src.contains(anchor), "{name} 缺鼠标原语 {anchor}");
            }
        }
        let mac = include_str!("macos.rs");
        for anchor in [
            "LeftMouseDown",
            "LeftMouseUp",
            "LeftMouseDragged",
            "RightMouseDown",
            "RightMouseUp",
            "RightMouseDragged",
            "OtherMouseDown",
            "OtherMouseUp",
            "OtherMouseDragged",
            "CGMouseButton::Right",
            "CGMouseButton::Center",
            "new_scroll_wheel_event2",
        ] {
            assert!(mac.contains(anchor), "macOS 缺鼠标事件锚点 {anchor}");
        }
        for anchor in [
            "CGDisplayBounds",
            "CGMainDisplayID",
            "new_system_wide",
            "copy_element_at_position",
            "node_from_element",
        ] {
            assert!(
                include_str!("mouse.rs").contains(anchor),
                "macOS 整屏坐标缺锚点 {anchor}"
            );
        }
        let win = include_str!("windows.rs");
        for anchor in [
            "MOUSEEVENTF_LEFTDOWN",
            "MOUSEEVENTF_LEFTUP",
            "MOUSEEVENTF_RIGHTDOWN",
            "MOUSEEVENTF_RIGHTUP",
            "MOUSEEVENTF_MIDDLEDOWN",
            "MOUSEEVENTF_MIDDLEUP",
            "MOUSEEVENTF_MOVE",
            "MOUSEEVENTF_WHEEL",
            "GetCursorPos",
            "pub fn primary_screen_frame(",
            "pub fn screen_hit_test(",
        ] {
            assert!(win.contains(anchor), "Windows 缺鼠标事件锚点 {anchor}");
        }
    }

    /// 真实整屏命中冒烟（macOS）：主屏矩形可读、菜单栏 / Dock / 桌面采样点命中可读。
    /// 手动跑：cargo test --lib ui::mouse -- --ignored --nocapture
    #[cfg(target_os = "macos")]
    #[test]
    #[ignore = "真实整屏命中冒烟（依赖辅助功能授权，手动跑）"]
    fn macos_screen_hit_test_smoke() {
        let frame = primary_screen_frame().expect("主屏矩形应可读");
        assert!(frame.width > 0.0 && frame.height > 0.0);
        let samples = [
            ("顶部菜单栏", frame.x + frame.width / 2.0, frame.y + 10.0),
            (
                "底部 Dock 区域",
                frame.x + frame.width / 2.0,
                frame.y + frame.height - 8.0,
            ),
            ("桌面右上区域", frame.x + frame.width - 60.0, frame.y + 60.0),
            ("桌面左侧区域", frame.x + 60.0, frame.y + frame.height * 0.4),
        ];
        let mut menu_hit = false;
        for (label, x, y) in samples {
            let hit = screen_hit_test(x, y).expect("整屏命中应可读");
            println!(
                "屏幕 ({:.0}x{:.0}) {label} ({x:.0},{y:.0}) 命中：{:?}",
                frame.width,
                frame.height,
                hit.as_ref()
                    .map(|h| (&h.app, &h.node.role, &h.node.title, h.node.actionable))
            );
            if label == "顶部菜单栏" && hit.is_some() {
                menu_hit = true;
            }
        }
        assert!(menu_hit, "顶部菜单栏应命中元素");
    }
}
