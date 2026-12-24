//! 语音操控状态胶囊的桌面浮窗：独立于主窗口的透明置顶小窗（右下角）。
//!
//! 生命周期跟 `vc-enabled.flag` 绑定：开启时创建，关闭时销毁；主窗口隐藏到
//! 托盘或其他应用盖住主窗口时，胶囊仍贴在桌面最上层。外观由前端
//! `VcPill` 渲染（`index.html?window=vc-pill` 入口），尺寸变化由前端量出后
//! 经 `vc_pill_resize` 回传，这里负责改窗口大小并按右下角锚定重新定位。
//! 点按胶囊由前端调 `vc_pill_open_settings`：唤回主窗口并深链到设置页。

use std::sync::atomic::{AtomicU64, Ordering};

use tauri::{
    AppHandle, Emitter, LogicalPosition, LogicalSize, Manager, WebviewUrl, WebviewWindowBuilder,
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
const MAX_W: f64 = 360.0;
const MIN_H: f64 = 28.0;
const MAX_H: f64 = 120.0;
/// 距屏幕工作区右下边缘的留白（逻辑像素）
const EDGE_MARGIN: f64 = 20.0;

/// 最近一次设置的窗口尺寸（逻辑像素整数化）：前端 ResizeObserver 可能连续
/// 触发多次相同尺寸，重复 set_size/set_position 会造成抖动
static LAST_SIZE: AtomicU64 = AtomicU64::new(0);

fn pack_size(w: f64, h: f64) -> u64 {
    ((w as u64) << 32) | (h as u64)
}

fn clamp_size(width: f64, height: f64) -> (f64, f64) {
    (
        width.clamp(MIN_W, MAX_W).round(),
        height.clamp(MIN_H, MAX_H).round(),
    )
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
    let (x, y) = bottom_right_position(app, DEFAULT_W, DEFAULT_H);
    // 每次重建都从初始尺寸开始（上次记录的尺寸属于旧窗口）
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
        .visible_on_all_workspaces(true)
        .build();
    if let Err(e) = built {
        log::warn!(target: "voice::pill", "创建语音胶囊浮窗失败：{e}");
    }
}

fn close_window<R: tauri::Runtime>(app: &AppHandle<R>) {
    if let Some(window) = app.get_webview_window(PILL_LABEL) {
        if let Err(e) = window.destroy() {
            log::warn!(target: "voice::pill", "销毁语音胶囊浮窗失败：{e}");
        }
    }
    LAST_SIZE.store(0, Ordering::Relaxed);
}

/// 主显示器工作区右下角定位（逻辑像素，按屏幕缩放换算）
fn bottom_right_position<R: tauri::Runtime>(
    app: &AppHandle<R>,
    width: f64,
    height: f64,
) -> (f64, f64) {
    let Ok(Some(monitor)) = app.primary_monitor() else {
        return (EDGE_MARGIN, EDGE_MARGIN);
    };
    let scale = monitor.scale_factor();
    let area = monitor.work_area();
    let right = area.position.x as f64 / scale + area.size.width as f64 / scale;
    let bottom = area.position.y as f64 / scale + area.size.height as f64 / scale;
    (
        (right - width - EDGE_MARGIN).max(0.0),
        (bottom - height - EDGE_MARGIN).max(0.0),
    )
}

/// 浮窗内容尺寸变化时由前端上报（逻辑像素）：调整窗口大小并保持右下角锚定。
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
    let (x, y) = bottom_right_position(&app, w, h);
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

#[cfg(test)]
mod tests {
    use super::*;

    /// 接线守卫：浮窗命令必须注册进 invoke_handler
    #[test]
    fn pill_commands_are_registered() {
        let src = include_str!("../startup/commands.rs");
        for name in [
            "crate::voice::pill::vc_pill_resize",
            "crate::voice::pill::vc_pill_open_settings",
        ] {
            assert!(src.contains(name), "{name} 必须注册进 invoke_handler");
        }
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
    }
}
