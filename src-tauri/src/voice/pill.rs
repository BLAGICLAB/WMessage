//! 语音操控状态胶囊的桌面浮窗：独立于主窗口的透明置顶小窗（屏幕右侧居中）。
//!
//! 生命周期跟 `vc-enabled.flag` 绑定：开启时创建，关闭时销毁；主窗口隐藏到
//! 托盘或其他应用盖住主窗口时，胶囊仍贴在桌面最上层。外观由前端
//! `VcPill` 渲染（`index.html?window=vc-pill` 入口），尺寸变化由前端量出后
//! 经 `vc_pill_resize` 回传，这里负责改窗口大小并按锚定屏右侧居中重新定位。
//! 锚定屏在按下热键开始录音时按鼠标所在显示器确定，录音/回复期间不再随
//! 鼠标移动跳屏。点按胶囊由前端调 `vc_pill_open_settings`：唤回主窗口并
//! 深链到设置页。

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

use tauri::{
    AppHandle, Emitter, LogicalPosition, LogicalSize, Manager, PhysicalRect, WebviewUrl,
    WebviewWindowBuilder,
};

use crate::error::{CommandError, CommandResult};

/// 浮窗 label（与前端入口参数 `window=vc-pill` 对应；capability 里也要登记）
pub(crate) const PILL_LABEL: &str = "vc-pill";
/// 前端入口查询参数：`main.tsx` 据此分流渲染胶囊窗口而不是主应用
const PILL_ENTRY: &str = "index.html?window=vc-pill";

/// 初始窗口尺寸（逻辑像素）；实际尺寸由前端挂载后按内容上报
const DEFAULT_W: f64 = 52.0;
const DEFAULT_H: f64 = 52.0;
/// 窗口尺寸允许范围（前端上报值的夹取边界）
const MIN_W: f64 = 36.0;
const MAX_W: f64 = 420.0;
const MIN_H: f64 = 28.0;
const MAX_H: f64 = 420.0;
/// 距屏幕工作区右边缘的留白（逻辑像素）
const EDGE_MARGIN: f64 = 20.0;

/// 最近一次设置的窗口尺寸（逻辑像素整数化）：前端 ResizeObserver 可能连续
/// 触发多次相同尺寸，重复 set_size/set_position 会造成抖动
static LAST_SIZE: AtomicU64 = AtomicU64::new(0);

/// 当前锚定显示器：录音开始时锁定的光标所在屏（物理像素工作区 + 缩放）。
/// 整个录音/回复期间窗口都相对它定位，鼠标移走不跳屏。
static ANCHOR: Mutex<Option<MonitorAnchor>> = Mutex::new(None);

#[derive(Clone, Copy, Debug)]
struct MonitorAnchor {
    work_area: PhysicalRect<i32, u32>,
    scale_factor: f64,
}

impl MonitorAnchor {
    fn from_monitor(monitor: &tauri::Monitor) -> Self {
        Self {
            work_area: *monitor.work_area(),
            scale_factor: monitor.scale_factor(),
        }
    }

    /// 同一块屏幕（位置、分辨率、缩放都一致）：换分辨率/换缩放也算换屏
    fn same_screen(&self, other: &Self) -> bool {
        self.work_area.position.x == other.work_area.position.x
            && self.work_area.position.y == other.work_area.position.y
            && self.work_area.size.width == other.work_area.size.width
            && self.work_area.size.height == other.work_area.size.height
            && (self.scale_factor - other.scale_factor).abs() < f64::EPSILON
    }
}

fn pack_size(w: f64, h: f64) -> u64 {
    ((w as u64) << 32) | (h as u64)
}

fn unpack_size(packed: u64) -> Option<(f64, f64)> {
    if packed == 0 {
        return None;
    }
    Some((
        (packed >> 32) as u32 as f64,
        (packed & 0xffff_ffff) as u32 as f64,
    ))
}

fn clamp_size(width: f64, height: f64) -> (f64, f64) {
    (
        width.clamp(MIN_W, MAX_W).round(),
        height.clamp(MIN_H, MAX_H).round(),
    )
}

/// 按工作区物理坐标与缩放算右侧垂直居中锚定的逻辑坐标（向左展开，高度变化
/// 时保持屏幕中线不动）。物理坐标 ÷ scale_factor = 逻辑坐标；负原点的副屏
/// 照常落在其工作区左侧。
fn anchor_right_center(
    work_area: PhysicalRect<i32, u32>,
    scale_factor: f64,
    width: f64,
    height: f64,
    margin: f64,
) -> (f64, f64) {
    let scale = if scale_factor.is_finite() && scale_factor > 0.0 {
        scale_factor
    } else {
        1.0
    };
    let left = work_area.position.x as f64 / scale;
    let top = work_area.position.y as f64 / scale;
    let right = left + work_area.size.width as f64 / scale;
    let bottom = top + work_area.size.height as f64 / scale;
    let x = (right - width - margin).max(left);
    let y = (top + (bottom - top - height) / 2.0).max(top);
    (x, y.min((bottom - height).max(top)))
}

/// 换屏时是否需要强制重定位：同尺寸换屏也必须给出新坐标
fn move_target_on_anchor_change(
    previous: Option<&MonitorAnchor>,
    next: &MonitorAnchor,
    width: f64,
    height: f64,
) -> Option<(f64, f64)> {
    if previous.is_some_and(|p| p.same_screen(next)) {
        return None;
    }
    Some(anchor_right_center(
        next.work_area,
        next.scale_factor,
        width,
        height,
        EDGE_MARGIN,
    ))
}

/// 给定锚定屏的工作区与缩放算右侧居中位置；无显示器信息时回落左上角留白
fn position_for_anchor(anchor: Option<MonitorAnchor>, width: f64, height: f64) -> (f64, f64) {
    anchor.map_or((EDGE_MARGIN, EDGE_MARGIN), |a| {
        anchor_right_center(a.work_area, a.scale_factor, width, height, EDGE_MARGIN)
    })
}

fn primary_anchor<R: tauri::Runtime>(app: &AppHandle<R>) -> Option<MonitorAnchor> {
    app.primary_monitor()
        .ok()
        .flatten()
        .map(|m| MonitorAnchor::from_monitor(&m))
}

fn cursor_anchor<R: tauri::Runtime>(app: &AppHandle<R>) -> Option<MonitorAnchor> {
    if let Ok(pos) = app.cursor_position() {
        if let Ok(Some(monitor)) = app.monitor_from_point(pos.x, pos.y) {
            return Some(MonitorAnchor::from_monitor(&monitor));
        }
    }
    primary_anchor(app)
}

fn current_anchor<R: tauri::Runtime>(app: &AppHandle<R>) -> Option<MonitorAnchor> {
    let stored = *ANCHOR.lock().expect("锚定屏锁");
    stored.or_else(|| primary_anchor(app))
}

/// 按开关同步浮窗存在性：开则确保已创建，关则销毁。可跨线程调用，
/// 窗口创建/销毁统一调度到主线程（macOS 要求）。
pub(crate) fn sync<R: tauri::Runtime>(app: &AppHandle<R>) {
    // 主窗口不在（尚未起壳 / 正在退出）不同步：浮窗依附主程序存在，
    // 也避免对无窗口的测试运行时调用显示器 API
    if app.get_webview_window("main").is_none() {
        return;
    }
    let enabled = crate::vc::config::vc_enabled_with(app);
    let app_for_main = app.clone();
    if let Err(e) = app.run_on_main_thread(move || {
        if enabled {
            show_window(&app_for_main);
        } else {
            close_window(&app_for_main);
        }
    }) {
        log::warn!(target: "voice::pill", "调度语音胶囊浮窗同步失败：{e}");
    }
}

fn show_window<R: tauri::Runtime>(app: &AppHandle<R>) {
    if app.get_webview_window(PILL_LABEL).is_some() {
        return;
    }
    // 首次创建优先落在锚定屏（若有）否则主显示器；每次重建都从初始尺寸开始
    let anchor = {
        let mut guard = ANCHOR.lock().expect("锚定屏锁");
        if guard.is_none() {
            *guard = primary_anchor(app);
        }
        *guard
    };
    let (x, y) = position_for_anchor(anchor, DEFAULT_W, DEFAULT_H);
    LAST_SIZE.store(pack_size(DEFAULT_W, DEFAULT_H), Ordering::Relaxed);
    let built = WebviewWindowBuilder::new(app, PILL_LABEL, WebviewUrl::App(PILL_ENTRY.into()))
        .title("语音操控")
        .inner_size(DEFAULT_W, DEFAULT_H)
        .position(x, y)
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .always_on_top(true)
        .resizable(false)
        .maximizable(false)
        .minimizable(false)
        .skip_taskbar(true)
        .focused(false)
        .focusable(false)
        .accept_first_mouse(true)
        .visible_on_all_workspaces(true)
        .visible(false)
        .build();
    match built {
        Ok(window) => {
            // 原生非激活/全屏覆盖改造失败时只记警告，保留普通置顶浮窗（不阻断功能）
            if let Err(e) = crate::voice::pill_native::apply(&window) {
                log::warn!(
                    target: "voice::pill",
                    "应用浮窗原生增强失败，回退普通浮窗：{e}"
                );
            }
            // 先隐藏完成改造再显示：NSPanel 的非激活标记必须在首次进场前就位
            if let Err(e) = window.show() {
                log::warn!(target: "voice::pill", "显示语音胶囊浮窗失败：{e}");
            }
        }
        Err(e) => {
            log::warn!(target: "voice::pill", "创建语音胶囊浮窗失败：{e}");
        }
    }
}

fn close_window<R: tauri::Runtime>(app: &AppHandle<R>) {
    if let Some(window) = app.get_webview_window(PILL_LABEL) {
        if let Err(e) = crate::voice::pill_native::restore(&window) {
            log::warn!(target: "voice::pill", "还原语音胶囊原生窗口类失败：{e}");
        }
        if let Err(e) = window.destroy() {
            log::warn!(target: "voice::pill", "销毁语音胶囊浮窗失败：{e}");
        }
    }
    LAST_SIZE.store(0, Ordering::Relaxed);
    *ANCHOR.lock().expect("锚定屏锁") = None;
}

/// 应用退出时收掉浮窗：先还原原生窗口类再销毁，避免 WKWebView 移除
/// KVO 观察者时抛 ObjC 异常导致退出崩溃
pub(crate) fn teardown_on_exit<R: tauri::Runtime>(app: &AppHandle<R>) {
    if let Some(window) = app.get_webview_window(PILL_LABEL) {
        if let Err(e) = crate::voice::pill_native::restore(&window) {
            log::warn!(target: "voice::pill", "还原语音胶囊原生窗口类失败：{e}");
        }
        if let Err(e) = window.destroy() {
            log::warn!(target: "voice::pill", "退出时销毁语音胶囊浮窗失败：{e}");
        }
    }
    LAST_SIZE.store(0, Ordering::Relaxed);
    *ANCHOR.lock().expect("锚定屏锁") = None;
}

/// 按下热键开始录音时调用：把锚定屏切到鼠标所在显示器；换屏则立刻把浮窗
/// 移过去并重置尺寸去重状态，保证同尺寸换屏也会重定位。拿不到显示器时
/// （无显示器的测试运行时）保持原锚定，不 panic。
pub(crate) fn anchor_to_cursor<R: tauri::Runtime>(app: &AppHandle<R>) {
    // 没有胶囊窗口（功能未开 / 尚未创建 / 测试运行时）不查显示器
    let Some(window) = app.get_webview_window(PILL_LABEL) else {
        return;
    };
    let Some(next) = cursor_anchor(app) else {
        return;
    };
    let previous = *ANCHOR.lock().expect("锚定屏锁");
    let (w, h) = unpack_size(LAST_SIZE.load(Ordering::Relaxed)).unwrap_or((DEFAULT_W, DEFAULT_H));
    {
        let mut guard = ANCHOR.lock().expect("锚定屏锁");
        *guard = Some(next);
    }
    let Some((x, y)) = move_target_on_anchor_change(previous.as_ref(), &next, w, h) else {
        return;
    };
    if let Err(e) = window.set_position(LogicalPosition::new(x, y)) {
        log::warn!(target: "voice::pill", "移动语音胶囊浮窗到当前屏幕失败：{e}");
    }
    // 同尺寸的下一次 resize 也必须重走 set_size/set_position：重置去重标记
    LAST_SIZE.store(0, Ordering::Relaxed);
}

/// 锚定工作区右侧居中定位（逻辑像素，按屏幕缩放换算）
fn right_center_position<R: tauri::Runtime>(
    app: &AppHandle<R>,
    width: f64,
    height: f64,
) -> (f64, f64) {
    position_for_anchor(current_anchor(app), width, height)
}

/// 浮窗内容尺寸变化时由前端上报（逻辑像素）：调整窗口大小并保持右侧居中锚定。
/// 无胶囊窗口（如已被关闭）时静默返回。
#[tauri::command]
pub async fn vc_pill_resize<R: tauri::Runtime>(
    app: AppHandle<R>,
    width: f64,
    height: f64,
) -> CommandResult<()> {
    if !width.is_finite() || !height.is_finite() {
        return Ok(());
    }
    let (w, h) = clamp_size(width, height);
    let packed = pack_size(w, h);
    if LAST_SIZE.load(Ordering::Relaxed) == packed {
        return Ok(());
    }
    let Some(window) = app.get_webview_window(PILL_LABEL) else {
        return Ok(());
    };
    let (x, y) = right_center_position(&app, w, h);
    window
        .set_size(LogicalSize::new(w, h))
        .map_err(|e| CommandError::IoError(format!("调整语音胶囊尺寸失败：{e}")))?;
    window
        .set_position(LogicalPosition::new(x, y))
        .map_err(|e| CommandError::IoError(format!("调整语音胶囊位置失败：{e}")))?;
    LAST_SIZE.store(packed, Ordering::Relaxed);
    Ok(())
}

/// 点按胶囊：把主窗口带到前台并通知它打开「设置 › 语音操控」。
#[tauri::command]
pub async fn vc_pill_open_settings<R: tauri::Runtime>(app: AppHandle<R>) -> CommandResult<()> {
    if let Some(main) = app.get_webview_window("main") {
        crate::bring_main_to_front(&main);
    }
    app.emit_to("main", "vc-open-settings", ())
        .map_err(|e| CommandError::Internal(format!("通知主窗口打开设置失败：{e}")))?;
    Ok(())
}

/// 点按浮窗「在主窗口查看」：把主窗口带到前台；带 sessionId 时同时通知主窗口
/// 打开语音页并定位该语音会话（语音会话是独立会话行，不进聊天列表，
/// 不能走聊天面板的切会话路径）。
#[tauri::command]
pub async fn vc_pill_open_main<R: tauri::Runtime>(
    app: AppHandle<R>,
    session_id: Option<String>,
) -> CommandResult<()> {
    if let Some(main) = app.get_webview_window("main") {
        crate::bring_main_to_front(&main);
    }
    if let Some(sid) = session_id.filter(|s| !s.trim().is_empty()) {
        app.emit_to(
            "main",
            "vc-open-record",
            serde_json::json!({ "sessionId": sid }),
        )
        .map_err(|e| CommandError::Internal(format!("通知主窗口打开语音失败：{e}")))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tauri::{PhysicalPosition, PhysicalSize};

    fn area(x: i32, y: i32, w: u32, h: u32) -> PhysicalRect<i32, u32> {
        PhysicalRect {
            position: PhysicalPosition::new(x, y),
            size: PhysicalSize::new(w, h),
        }
    }

    fn anchor(x: i32, y: i32, w: u32, h: u32, scale: f64) -> MonitorAnchor {
        MonitorAnchor {
            work_area: area(x, y, w, h),
            scale_factor: scale,
        }
    }

    /// 接线守卫：浮窗命令必须注册进 invoke_handler
    #[test]
    fn pill_commands_are_registered() {
        let src = include_str!("../startup/commands.rs");
        for name in [
            "crate::voice::pill::vc_pill_resize",
            "crate::voice::pill::vc_pill_open_settings",
            "crate::voice::pill::vc_pill_open_main",
        ] {
            assert!(src.contains(name), "{name} 必须注册进 invoke_handler");
        }
    }

    /// 「在主窗口查看」带会话号时发 vc-open-record（语音页按会话定位）：
    /// 语音会话是独立会话行、不进聊天列表，不能走 chat-focus-session
    #[test]
    fn open_main_routes_voice_session_to_records() {
        let src = include_str!("pill.rs");
        let body = src
            .split("pub async fn vc_pill_open_main")
            .nth(1)
            .and_then(|s| s.split("\n}\n").next())
            .expect("vc_pill_open_main 必须存在");
        assert!(
            body.contains("vc-open-record"),
            "主窗口查看必须发 vc-open-record"
        );
        assert!(
            !body.contains("chat-focus-session"),
            "语音会话不能发 chat-focus-session（聊天面板切不到隐藏会话）"
        );
    }

    /// 胶囊必须是独立透明置顶小窗（不装饰、不占任务栏、不抢焦点）
    #[test]
    fn pill_window_is_transparent_always_on_top() {
        let src = include_str!("pill.rs");
        for needle in [
            ".transparent(true)",
            ".always_on_top(true)",
            ".decorations(false)",
            ".skip_taskbar(true)",
            ".resizable(false)",
            ".focused(false)",
            ".focusable(false)",
            ".accept_first_mouse(true)",
            ".visible(false)",
            "window=vc-pill",
        ] {
            assert!(src.contains(needle), "胶囊浮窗必须包含 {needle}");
        }
    }

    /// 窗口生命周期跟功能开关绑定：开则建、关则销毁
    #[test]
    fn sync_follows_enabled_flag() {
        let src = include_str!("pill.rs");
        let body = src
            .split("pub(crate) fn sync")
            .nth(1)
            .and_then(|s| s.split("\n}\n").next())
            .expect("sync 必须存在");
        assert!(body.contains("vc_enabled_with"));
        assert!(body.contains("show_window"));
        assert!(body.contains("close_window"));
        assert!(
            body.contains("run_on_main_thread"),
            "窗口创建/销毁必须调度到主线程"
        );
    }

    /// 尺寸夹取与去重：越界值夹回边界，重复上报可判等
    #[test]
    fn size_clamp_and_dedupe() {
        assert_eq!(clamp_size(9999.0, 1.0), (MAX_W, MIN_H));
        assert_eq!(clamp_size(10.0, 9999.0), (MIN_W, MAX_H));
        assert_eq!(clamp_size(52.4, 36.6), (52.0, 37.0));
        assert_eq!(pack_size(52.0, 52.0), pack_size(52.0, 52.0));
        assert_ne!(pack_size(52.0, 52.0), pack_size(53.0, 52.0));
        assert_eq!(unpack_size(pack_size(360.0, 260.0)), Some((360.0, 260.0)));
        assert_eq!(unpack_size(0), None);
    }

    /// 尺寸上限放宽到 420×420（卡片形态），下限不变
    #[test]
    fn max_size_matches_card_design() {
        assert_eq!((MAX_W, MAX_H), (420.0, 420.0));
        assert_eq!((MIN_W, MIN_H), (36.0, 28.0));
    }

    /// 右侧居中锚定计算：物理 ÷ scale = 逻辑；负原点副屏不漂回主屏；小工作区贴左上角
    #[test]
    fn anchor_right_center_handles_scale_and_negative_origin() {
        let primary = area(0, 0, 3840, 2160);
        assert_eq!(
            anchor_right_center(primary, 2.0, 360.0, 260.0, EDGE_MARGIN),
            (1540.0, 410.0),
            "1080 高工作区垂直居中：y = (1080 - 260) / 2"
        );
        assert_eq!(
            anchor_right_center(primary, 0.0, 360.0, 260.0, EDGE_MARGIN),
            (3460.0, 950.0),
            "非法缩放因子回落 1.0"
        );
        let left = area(-1920, 0, 1920, 1080);
        assert_eq!(
            anchor_right_center(left, 1.0, 360.0, 260.0, EDGE_MARGIN),
            (-380.0, 410.0)
        );
        let tiny = area(100, 50, 200, 100);
        assert_eq!(
            anchor_right_center(tiny, 1.0, 360.0, 260.0, EDGE_MARGIN),
            (100.0, 50.0)
        );
        // 待命小胶囊：右侧中线位置与右下角明显不同
        assert_eq!(
            anchor_right_center(primary, 2.0, 52.0, 52.0, EDGE_MARGIN),
            (1848.0, 514.0)
        );
    }

    /// 同尺寸换屏仍须重定位；同屏同尺寸不重复定位
    #[test]
    fn same_size_screen_change_still_repositions() {
        let a = anchor(0, 0, 1920, 1080, 1.0);
        let b = anchor(1920, 0, 1920, 1080, 1.0);
        assert_eq!(
            move_target_on_anchor_change(Some(&a), &a, 360.0, 260.0),
            None
        );
        assert_eq!(
            move_target_on_anchor_change(Some(&a), &b, 360.0, 260.0),
            Some((3460.0, 410.0)),
            "换到同分辨率副屏：尺寸不变也要移到新屏右侧居中"
        );
        assert_eq!(
            move_target_on_anchor_change(None, &a, 360.0, 260.0),
            Some((1540.0, 410.0)),
            "首次锚定定位到当前屏右侧居中"
        );
        let scaled = anchor(0, 0, 3840, 2160, 2.0);
        assert_eq!(
            move_target_on_anchor_change(Some(&a), &scaled, 360.0, 260.0),
            Some((1540.0, 410.0)),
            "缩放不同视为换屏"
        );
    }

    /// 销毁/退出浮窗之前必须先还原被替换的原生窗口类：WKWebView 在窗口上注册的
    /// KVO 观察者与窗口 isa 绑定，直接销毁被换过类的窗口会让移除观察者抛 ObjC
    /// 异常跨 FFI 导致进程 abort
    #[test]
    fn close_restores_native_class_before_destroy() {
        let src = include_str!("pill.rs");
        let close = src
            .split("fn close_window")
            .nth(1)
            .and_then(|s| s.split("\n}\n").next())
            .expect("close_window 必须存在");
        let restore_at = close
            .find("pill_native::restore")
            .expect("销毁浮窗前必须还原原生窗口类");
        let destroy_at = close.find("window.destroy()").expect("必须销毁浮窗");
        assert!(
            restore_at < destroy_at,
            "还原原生窗口类必须发生在 destroy 之前"
        );
        let teardown = src
            .split("pub(crate) fn teardown_on_exit")
            .nth(1)
            .and_then(|s| s.split("\n}\n").next())
            .expect("退出兜底必须销毁浮窗并还原原生窗口类");
        let exit_restore = teardown
            .find("pill_native::restore")
            .expect("退出路径必须还原原生窗口类");
        let exit_destroy = teardown
            .find("window.destroy()")
            .expect("退出路径必须销毁浮窗");
        assert!(
            exit_restore < exit_destroy,
            "退出路径同样必须先还原原生窗口类再销毁"
        );
        let lib = include_str!("../lib.rs");
        let branch = lib
            .find("if let tauri::RunEvent::ExitRequested")
            .expect("ExitRequested 分支必须存在");
        let exit_block = lib[branch..]
            .split("RunEvent::Exit = event")
            .next()
            .expect("ExitRequested 分支必须存在");
        assert!(
            exit_block.contains("voice::pill::teardown_on_exit(app)"),
            "应用退出路径必须收掉浮窗并还原原生窗口类"
        );
    }

    /// 无显示器信息：定位回落 (20, 20)；无主窗口/无胶囊窗口的运行时守卫提前
    /// 返回，不调用显示器 API（mock 运行时未实现该接口）
    #[test]
    fn anchor_falls_back_without_monitors() {
        assert_eq!(
            position_for_anchor(None, 52.0, 52.0),
            (EDGE_MARGIN, EDGE_MARGIN)
        );
        let app = tauri::test::mock_app();
        *ANCHOR.lock().expect("锚定屏锁") = None;
        sync(app.handle());
        anchor_to_cursor(app.handle());
        assert!(ANCHOR.lock().expect("锚定屏锁").is_none());
    }
}
