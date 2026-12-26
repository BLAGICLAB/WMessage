//! 语音操控 agent 专用鼠标的桌面浮层：独立透明置顶小窗，显示 agent 光标与
//! 点击 / 拖拽涟漪，与系统指针区分（参考 OpenAI Skydive 的独立 agent 光标）。
//!
//! 窗口由后端按需创建（首次动作时创建，之后复用，空闲自动 hide 不销毁），
//! 点击穿透、不抢焦点；前端 `VcCursorWindow` 经 `vc-cursor-visual` 事件接收
//! 状态（active / click / right-click / middle-click / scroll-up / scroll-down /
//! drag-start / drag / drag-end / idle）。位置由后端按屏幕坐标更新：macOS 用
//! 逻辑点、Windows 用物理像素，左上角偏移让光标箭头热点落在屏幕坐标上。

use std::sync::atomic::{AtomicU64, Ordering};

use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindowBuilder};

/// 浮窗 label（与前端入口参数 `window=vc-cursor` 对应；capability 里也要登记）
const CURSOR_LABEL: &str = "vc-cursor";
/// 前端入口查询参数：`main.tsx` 据此分流渲染光标浮窗而不是主应用
const CURSOR_ENTRY: &str = "index.html?window=vc-cursor";
/// 光标浮窗尺寸（逻辑像素）
const CURSOR_SIZE: f64 = 96.0;
/// 光标箭头热点相对窗口左上角的偏移（与前端 96×96 SVG 箭头尖端对齐；
/// 四周留白同时容纳点击涟漪外扩与阴影，不被浮窗裁切）
const HOTSPOT_X: f64 = 30.0;
const HOTSPOT_Y: f64 = 28.0;
/// 动作结束后光标保持可见的停留时长（毫秒）：给用户看清蓝色箭头与完整涟漪，
/// 停留结束才广播 idle 并隐藏浮窗
const IDLE_HIDE_MS: u64 = 3000;
/// 代次：每次 begin 递增；finish 的延迟隐藏只在代次未变时执行，避免新动作的
/// 光标刚出现就被上一轮的空闲隐藏收掉。
static GENERATION: AtomicU64 = AtomicU64::new(0);

/// 动作开始：显示（必要时创建）agent 光标并移动到起点
pub(crate) fn begin<R: tauri::Runtime>(app: &AppHandle<R>, x: f64, y: f64) {
    // 主窗口不在（尚未起壳 / 正在退出）不创建浮窗，也避免测试运行时碰显示器 API
    if app.get_webview_window("main").is_none() {
        return;
    }
    GENERATION.fetch_add(1, Ordering::SeqCst);
    let app_for_main = app.clone();
    if let Err(e) = app.run_on_main_thread(move || show_or_create(&app_for_main, x, y)) {
        log::warn!(target: "voice::cursor", "调度 agent 光标显示失败：{e}");
    }
}

/// 光标跟随动作移动（每步调用；窗口不存在时静默）
pub(crate) fn move_to<R: tauri::Runtime>(app: &AppHandle<R>, x: f64, y: f64) {
    let app_for_main = app.clone();
    if let Err(e) = app.run_on_main_thread(move || {
        if let Some(window) = app_for_main.get_webview_window(CURSOR_LABEL) {
            place(&window, x, y);
        }
    }) {
        log::warn!(target: "voice::cursor", "调度 agent 光标移动失败：{e}");
    }
}

/// 更新光标视觉状态（active / click / right-click / middle-click / scroll-up /
/// scroll-down / drag-start / drag / drag-end / idle）
pub(crate) fn set_state<R: tauri::Runtime>(app: &AppHandle<R>, state: &str) {
    emit_state(app, state);
}

/// 动作结束：光标保持可见停留，期满后广播 idle 并隐藏浮窗（期间有新动作则取消隐藏）
pub(crate) fn finish<R: tauri::Runtime>(app: &AppHandle<R>) {
    let gen = GENERATION.load(Ordering::SeqCst);
    let app_handle = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(IDLE_HIDE_MS)).await;
        if GENERATION.load(Ordering::SeqCst) != gen {
            return;
        }
        let app_for_main = app_handle.clone();
        if let Err(e) = app_handle.run_on_main_thread(move || {
            if GENERATION.load(Ordering::SeqCst) != gen {
                return;
            }
            if let Some(window) = app_for_main.get_webview_window(CURSOR_LABEL) {
                emit_state(&app_for_main, "idle");
                if let Err(e) = window.hide() {
                    log::warn!(target: "voice::cursor", "隐藏 agent 光标浮窗失败：{e}");
                }
            }
        }) {
            log::warn!(target: "voice::cursor", "调度 agent 光标空闲隐藏失败：{e}");
        }
    });
}

/// 应用退出时收掉光标浮窗（未替换原生窗口类，直接销毁即可）
pub(crate) fn teardown_on_exit<R: tauri::Runtime>(app: &AppHandle<R>) {
    GENERATION.fetch_add(1, Ordering::SeqCst);
    if let Some(window) = app.get_webview_window(CURSOR_LABEL) {
        if let Err(e) = window.destroy() {
            log::warn!(target: "voice::cursor", "退出时销毁 agent 光标浮窗失败：{e}");
        }
    }
}

fn emit_state<R: tauri::Runtime>(app: &AppHandle<R>, state: &str) {
    if let Err(e) = app.emit_to(
        "vc-cursor",
        "vc-cursor-visual",
        serde_json::json!({ "state": state }),
    ) {
        log::debug!(target: "voice::cursor", "发送 agent 光标状态失败：{e}");
    }
}

fn show_or_create<R: tauri::Runtime>(app: &AppHandle<R>, x: f64, y: f64) {
    if let Some(window) = app.get_webview_window(CURSOR_LABEL) {
        place(&window, x, y);
        if let Err(e) = window.show() {
            log::warn!(target: "voice::cursor", "显示 agent 光标浮窗失败：{e}");
        }
        emit_state(app, "active");
        return;
    }
    let built = WebviewWindowBuilder::new(app, CURSOR_LABEL, WebviewUrl::App(CURSOR_ENTRY.into()))
        .title("语音鼠标")
        .inner_size(CURSOR_SIZE, CURSOR_SIZE)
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
            if let Err(e) = window.set_ignore_cursor_events(true) {
                log::warn!(target: "voice::cursor", "设置 agent 光标点击穿透失败：{e}");
            }
            // 原生增强失败只记日志保留普通浮窗（不阻断鼠标操作）
            if let Err(e) = apply_native(&window) {
                log::warn!(
                    target: "voice::cursor",
                    "应用 agent 光标原生增强失败，回退普通浮窗：{e}"
                );
            }
            place(&window, x, y);
            if let Err(e) = window.show() {
                log::warn!(target: "voice::cursor", "显示 agent 光标浮窗失败：{e}");
            }
            emit_state(app, "active");
        }
        Err(e) => {
            log::warn!(target: "voice::cursor", "创建 agent 光标浮窗失败：{e}");
        }
    }
}

#[cfg(windows)]
fn place<R: tauri::Runtime>(window: &tauri::WebviewWindow<R>, x: f64, y: f64) {
    // x / y 与窗口位置都是物理像素，热点偏移按窗口 DPI 缩放后再减
    let scale = window.scale_factor().unwrap_or(1.0);
    let px = (x - HOTSPOT_X * scale).round() as i32;
    let py = (y - HOTSPOT_Y * scale).round() as i32;
    if let Err(e) = window.set_position(tauri::PhysicalPosition::new(px, py)) {
        log::warn!(target: "voice::cursor", "移动 agent 光标浮窗失败：{e}");
    }
}

#[cfg(not(windows))]
fn place<R: tauri::Runtime>(window: &tauri::WebviewWindow<R>, x: f64, y: f64) {
    if let Err(e) = window.set_position(tauri::LogicalPosition::new(x - HOTSPOT_X, y - HOTSPOT_Y)) {
        log::warn!(target: "voice::cursor", "移动 agent 光标浮窗失败：{e}");
    }
}

fn apply_native<R: tauri::Runtime>(window: &tauri::WebviewWindow<R>) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        macos::apply(window)
    }
    #[cfg(windows)]
    {
        win::apply(window)
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let _ = window;
        Ok(())
    }
}

#[cfg(target_os = "macos")]
mod macos {
    use tauri::WebviewWindow;

    use objc2_app_kit::{NSStatusWindowLevel, NSWindow, NSWindowCollectionBehavior};

    /// 叠加更高层级与全屏覆盖行为；不替换窗口类，可直接销毁
    pub(super) fn apply<R: tauri::Runtime>(window: &WebviewWindow<R>) -> Result<(), String> {
        let raw = window
            .ns_window()
            .map_err(|e| format!("读取 agent 光标原生窗口失败：{e}"))?;
        if raw.is_null() {
            return Err("agent 光标原生窗口句柄为空".into());
        }
        // SAFETY: 指针来自 Tauri 的 ns_window，生命周期覆盖本次属性设置
        let ns_window: &NSWindow = unsafe { &*raw.cast::<NSWindow>() };
        ns_window.setHidesOnDeactivate(false);
        ns_window.setIgnoresMouseEvents(true);
        ns_window.setHasShadow(false);
        ns_window.setLevel(NSStatusWindowLevel);
        let behavior = ns_window.collectionBehavior()
            | NSWindowCollectionBehavior::CanJoinAllSpaces
            | NSWindowCollectionBehavior::Stationary
            | NSWindowCollectionBehavior::FullScreenAuxiliary
            | NSWindowCollectionBehavior::IgnoresCycle;
        ns_window.setCollectionBehavior(behavior);
        Ok(())
    }
}

#[cfg(windows)]
mod win {
    use tauri::WebviewWindow;
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{
        GetWindowLongPtrW, SetWindowLongPtrW, SetWindowPos, GWL_EXSTYLE, HWND_TOPMOST,
        SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, WS_EX_NOACTIVATE,
        WS_EX_TOOLWINDOW,
    };

    pub(super) fn apply<R: tauri::Runtime>(window: &WebviewWindow<R>) -> Result<(), String> {
        let raw = window
            .hwnd()
            .map_err(|e| format!("读取 agent 光标窗口句柄失败：{e}"))?;
        let hwnd = HWND(raw.0);
        // SAFETY: hwnd 来自存活窗口；样式读写与置顶标志都是 Win32 约定用法
        unsafe {
            let ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            let want = ex_style | WS_EX_NOACTIVATE.0 as isize | WS_EX_TOOLWINDOW.0 as isize;
            if want != ex_style {
                SetWindowLongPtrW(hwnd, GWL_EXSTYLE, want);
            }
            SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            )
            .map_err(|e| format!("设置 agent 光标置顶层级失败：{e}"))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::IDLE_HIDE_MS;

    /// 光标浮窗必须是透明置顶、点击穿透、不抢焦点的独立小窗
    #[test]
    fn cursor_window_is_transparent_click_through_overlay() {
        let src = include_str!("cursor.rs");
        for needle in [
            ".transparent(true)",
            ".always_on_top(true)",
            ".decorations(false)",
            ".resizable(false)",
            ".skip_taskbar(true)",
            ".focused(false)",
            ".focusable(false)",
            ".accept_first_mouse(true)",
            ".visible(false)",
            "window=vc-cursor",
            "set_ignore_cursor_events(true)",
            "vc-cursor-visual",
            "const CURSOR_SIZE: f64 = 96.0;",
            "const HOTSPOT_X: f64 = 30.0;",
            "const HOTSPOT_Y: f64 = 28.0;",
            "const IDLE_HIDE_MS: u64 = 3000;",
            "setIgnoresMouseEvents(true)",
            "NSStatusWindowLevel",
            "WS_EX_NOACTIVATE",
            "WS_EX_TOOLWINDOW",
        ] {
            assert!(src.contains(needle), "agent 光标浮窗缺少 {needle}");
        }
    }

    /// 接线守卫：退出清理、capability、前端入口与事件监听都必须接上
    #[test]
    fn cursor_window_is_wired_into_teardown_and_capability() {
        let lib = include_str!("../lib.rs");
        assert!(
            lib.matches("voice::cursor::teardown_on_exit(app)").count() >= 2,
            "两个退出事件都要收掉 agent 光标浮窗"
        );
        let cap = include_str!("../../capabilities/default.json");
        assert!(
            cap.contains("\"vc-cursor\""),
            "capability 必须登记 vc-cursor 窗口"
        );
        let voice_mod = include_str!("mod.rs");
        assert!(
            voice_mod.contains("pub(crate) mod cursor;"),
            "voice/mod.rs 必须声明 cursor 子模块"
        );
        let entry = include_str!("../../../src/main.tsx");
        assert!(
            entry.contains("vc-cursor-window") && entry.contains("VcCursorWindow"),
            "main.tsx 必须按 window=vc-cursor 分流渲染光标浮窗"
        );
        let component = include_str!("../../../src/components/VoiceControl/VcCursorWindow.tsx");
        assert!(
            component.contains("vc-cursor-visual"),
            "前端必须监听 vc-cursor-visual 事件"
        );
        assert!(
            component.contains("viewBox=\"0 0 96 96\"") && component.contains("width=\"96\""),
            "前端光标必须与 96×96 浮窗同尺寸"
        );
        let css = include_str!("../../../src/ui/main.css");
        assert!(
            css.contains(".vc-agent-cursor-arrow") && css.contains("fill: #2563eb"),
            "agent 光标必须是蓝色大号箭头样式"
        );
        assert!(
            css.contains("width: 96px;") && css.contains("stroke: #ffffff"),
            "agent 光标浮窗尺寸与白色描边样式必须和热点常量对齐"
        );
    }

    /// 动作结束后光标必须保持可见，等涟漪播完再由延迟隐藏收口：
    /// 空闲态 CSS 不能把箭头淡没，idle 只能在停留结束隐藏浮窗时广播
    #[test]
    fn cursor_stays_visible_after_action_until_idle_hide() {
        const {
            assert!(
                IDLE_HIDE_MS >= 2_500,
                "动作结束后光标停留太短，用户来不及看到"
            );
        }
        let css = include_str!("../../../src/ui/main.css");
        assert!(
            !css.contains(".vc-agent-cursor--idle"),
            "空闲态不能单独把箭头淡成透明，隐藏交给浮窗延迟隐藏"
        );
        let src = include_str!("cursor.rs");
        let finish = src
            .split("pub(crate) fn finish")
            .nth(1)
            .and_then(|s| s.split("\n}\n").next())
            .expect("finish 必须存在");
        let sleep = finish
            .find("tokio::time::sleep")
            .expect("finish 必须先延迟再隐藏");
        let idle = finish
            .find("emit_state(&app_for_main, \"idle\")")
            .expect("finish 必须在隐藏前广播 idle");
        let hide = finish.find(".hide()").expect("finish 必须隐藏浮窗");
        assert!(
            sleep < idle && idle < hide,
            "finish 不能立刻广播 idle（会截断涟漪并淡没箭头），必须先停留再广播 idle 后隐藏"
        );
    }
}
