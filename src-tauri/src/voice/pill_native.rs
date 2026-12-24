//! 语音浮窗的原生窗口增强：非激活面板、全屏覆盖与不抢焦点。
//!
//! 各平台改造失败只回退为普通置顶浮窗（错误交给调用方记日志），不阻断浮窗创建。

use tauri::WebviewWindow;

/// 把已创建的浮窗改造成原生非激活 / 全屏覆盖小窗（幂等；失败由调用方回退普通浮窗）
pub(crate) fn apply<R: tauri::Runtime>(window: &WebviewWindow<R>) -> Result<(), String> {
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

/// 销毁浮窗之前还原被替换的原生窗口类（幂等）。
///
/// macOS 上 WKWebView 会在宿主窗口注册 KVO 观察者（窗口 isa 变成 KVO 动态类）；
/// 若带着替换后的面板类直接销毁，移除观察者会抛 `NSRangeException`，ObjC 异常跨
/// FFI 无法被 Rust 捕获，进程直接 abort。销毁前把 isa 还原回替换前记录的原类。
pub(crate) fn restore<R: tauri::Runtime>(window: &WebviewWindow<R>) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        macos::restore(window)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = window;
        Ok(())
    }
}

#[cfg(target_os = "macos")]
mod macos {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::OnceLock;

    use tauri::WebviewWindow;

    use objc2::runtime::{AnyClass, AnyObject, Bool, ClassBuilder, Sel};
    use objc2::{sel, ClassType};
    use objc2_app_kit::{
        NSPanel, NSStatusWindowLevel, NSWindow, NSWindowCollectionBehavior, NSWindowStyleMask,
    };

    extern "C" fn never_become_key(_this: *mut AnyObject, _cmd: Sel) -> Bool {
        Bool::NO
    }

    extern "C" fn never_become_main(_this: *mut AnyObject, _cmd: Sel) -> Bool {
        Bool::NO
    }

    extern "C" fn is_nonactivating_panel(_this: *mut AnyObject, _cmd: Sel) -> Bool {
        Bool::YES
    }

    /// NSPanel 子类：固定返回不可成为 key / main 窗口（never-key 面板仍可点击按钮，
    /// 但不抢键盘焦点）。不新增 ivar —— 实例大小必须与被替换的窗口类一致。
    pub(super) fn panel_class() -> Result<&'static AnyClass, String> {
        static CLASS: OnceLock<Result<&'static AnyClass, String>> = OnceLock::new();
        CLASS
            .get_or_init(|| {
                let mut builder = ClassBuilder::new(c"WMessageVcPillPanel", NSPanel::class())
                    .ok_or_else(|| "创建语音浮窗面板类失败：同名类已存在".to_string())?;
                // SAFETY: 两个方法都是无参数、单 BOOL 返回的 NSWindow 覆写，ABI 与原有签名一致
                unsafe {
                    builder.add_method(
                        sel!(canBecomeKeyWindow),
                        never_become_key as extern "C" fn(*mut AnyObject, Sel) -> Bool,
                    );
                    builder.add_method(
                        sel!(canBecomeMainWindow),
                        never_become_main as extern "C" fn(*mut AnyObject, Sel) -> Bool,
                    );
                    // AppKit 在 NSPanel 初始化时读取该私有方法；类替换后靠它兜底非激活判定
                    builder.add_method(
                        sel!(_isNonactivatingPanel),
                        is_nonactivating_panel as extern "C" fn(*mut AnyObject, Sel) -> Bool,
                    );
                }
                Ok(builder.register())
            })
            .clone()
    }

    /// 类替换前的原类指针（KVO 动态类）；0 = 未替换 / 已还原
    static ORIGINAL_CLASS: AtomicUsize = AtomicUsize::new(0);

    pub(super) fn apply<R: tauri::Runtime>(window: &WebviewWindow<R>) -> Result<(), String> {
        let raw = window
            .ns_window()
            .map_err(|e| format!("读取浮窗原生窗口失败：{e}"))?;
        if raw.is_null() {
            return Err("浮窗原生窗口句柄为空".into());
        }
        let new_cls = panel_class()?;
        // SAFETY: 指针来自 Tauri 的 ns_window，生命周期覆盖本次同步改造
        let obj: &AnyObject = unsafe { &*raw.cast::<AnyObject>() };
        let old_cls = obj.class();
        if old_cls == new_cls {
            return Ok(());
        }
        let old_size = old_cls.instance_size();
        let new_size = new_cls.instance_size();
        if old_size != new_size {
            return Err(format!(
                "浮窗窗口类实例大小不一致（{old_size} vs {new_size}），保持普通浮窗"
            ));
        }
        ORIGINAL_CLASS.store(old_cls as *const AnyClass as usize, Ordering::Release);
        // SAFETY: 新类是 NSPanel 子类且实例大小与旧类逐字节一致（上一步已核对）
        unsafe {
            let _ = AnyObject::set_class(obj, new_cls);
        }
        // SAFETY: 同一指针的类刚换成 NSPanel 子类，仍是 NSWindow 实例
        let ns_window: &NSWindow = unsafe { &*raw.cast::<NSWindow>() };
        // 只叠加 NonactivatingPanel，不替换原有 styleMask（整体替换会让 AppKit 重建视图层次）
        let mask = ns_window.styleMask();
        ns_window.setStyleMask(mask | NSWindowStyleMask::NonactivatingPanel);
        ns_window.setHidesOnDeactivate(false);
        let behavior = ns_window.collectionBehavior()
            | NSWindowCollectionBehavior::CanJoinAllSpaces
            | NSWindowCollectionBehavior::Stationary
            | NSWindowCollectionBehavior::FullScreenAuxiliary
            | NSWindowCollectionBehavior::IgnoresCycle;
        ns_window.setCollectionBehavior(behavior);
        // SAFETY: 同上，类已是 NSPanel 子类
        let panel: &NSPanel = unsafe { &*raw.cast::<NSPanel>() };
        panel.setFloatingPanel(true);
        panel.setBecomesKeyOnlyIfNeeded(false);
        // setFloatingPanel 会把窗口层级重置回 floating，层级必须放在面板设置之后
        ns_window.setLevel(NSStatusWindowLevel);
        // AppKit 只在 NSPanel 初始化时给 WindowServer 打「点击不激活应用」标记；
        // 类替换后改 styleMask 不会补打，必须显式同步一次
        if NSWindow::class()
            .instance_method(sel!(_setPreventsActivation:))
            .is_some()
        {
            use objc2::msg_send;
            // SAFETY: 上面已确认方法存在；参数为 BOOL，仅用于同步窗口激活标记
            let _: () = unsafe { msg_send![ns_window, _setPreventsActivation: Bool::YES] };
        }
        Ok(())
    }

    /// 销毁前还原原类；从未替换过 / 已还原时为空操作
    pub(super) fn restore<R: tauri::Runtime>(window: &WebviewWindow<R>) -> Result<(), String> {
        let original = ORIGINAL_CLASS.swap(0, Ordering::AcqRel);
        if original == 0 {
            return Ok(());
        }
        let raw = window
            .ns_window()
            .map_err(|e| format!("读取浮窗原生窗口失败：{e}"))?;
        if raw.is_null() {
            return Err("浮窗原生窗口句柄为空".into());
        }
        let new_cls = panel_class()?;
        // SAFETY: 指针来自 Tauri 的 ns_window，生命周期覆盖本次同步还原
        let obj: &AnyObject = unsafe { &*raw.cast::<AnyObject>() };
        if obj.class() != new_cls {
            return Ok(());
        }
        // SAFETY: 记录的原类是替换前同一窗口的真实类（同一进程同一实例）；
        // 实例大小在 apply 时已核对一致
        let original_cls: &AnyClass = unsafe { &*(original as *const AnyClass) };
        unsafe {
            let _ = AnyObject::set_class(obj, original_cls);
        }
        Ok(())
    }
}

#[cfg(windows)]
mod win {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{
        GetWindowLongPtrW, SetWindowLongPtrW, SetWindowPos, GWL_EXSTYLE, HWND_TOPMOST,
        SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, WS_EX_NOACTIVATE,
        WS_EX_TOOLWINDOW,
    };

    pub(super) fn apply<R: tauri::Runtime>(window: &tauri::WebviewWindow<R>) -> Result<(), String> {
        let raw = window
            .hwnd()
            .map_err(|e| format!("读取浮窗窗口句柄失败：{e}"))?;
        let hwnd = HWND(raw.0);
        // SAFETY: hwnd 来自存活窗口；样式读取/写入与置顶位置标志都是 Win32 约定用法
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
            .map_err(|e| format!("设置浮窗置顶层级失败：{e}"))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    /// 接线守卫：浮窗构建带非激活/首次点击接收属性，构建成功后应用原生增强，
    /// 失败仅记警告并保留普通浮窗
    #[test]
    fn pill_window_applies_native_enhancement_with_warn_fallback() {
        let src = include_str!("pill.rs");
        assert!(
            src.contains(".focusable(false)") && src.contains(".accept_first_mouse(true)"),
            "浮窗构建必须声明不可聚焦并接收首次点击"
        );
        let show = src
            .split("fn show_window")
            .nth(1)
            .and_then(|s| s.split("fn close_window").next())
            .expect("show_window 必须存在");
        assert!(
            show.contains("pill_native::apply"),
            "浮窗创建成功后必须应用原生增强"
        );
        assert!(
            show.contains("回退普通浮窗"),
            "原生增强失败必须记日志并保留普通浮窗"
        );
        let apply_at = show.find("pill_native::apply").expect("必须应用原生增强");
        let show_at = show.find("window.show()").expect("必须先隐藏再显示");
        assert!(
            apply_at < show_at,
            "原生改造必须在首次显示之前完成，否则非激活标记不会生效"
        );
    }

    #[test]
    fn macos_nonactivating_mark_is_synced_to_window_server() {
        let src = include_str!("pill_native.rs");
        let mask_at = src
            .find("setStyleMask(mask | NSWindowStyleMask::NonactivatingPanel)")
            .expect("必须叠加 NonactivatingPanel 样式");
        let mark_at = src
            .find("_setPreventsActivation: Bool::YES")
            .expect("类替换后必须同步 WindowServer 非激活标记");
        assert!(mark_at > mask_at, "非激活标记必须在设置 styleMask 之后同步");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_panel_class_is_nspanel_subclass_with_same_size() {
        use objc2::{sel, ClassType};
        use objc2_app_kit::{NSPanel, NSWindow};

        let cls = super::macos::panel_class().expect("面板类应可创建");
        let superclass = cls.superclass().expect("面板类必须有父类");
        assert!(
            std::ptr::eq(superclass, NSPanel::class()),
            "面板类必须继承 NSPanel（NonactivatingPanel 只对 NSPanel 及其子类有效）"
        );
        assert_eq!(
            cls.instance_size(),
            NSPanel::class().instance_size(),
            "不得新增 ivar 改变实例大小"
        );
        assert_eq!(
            NSPanel::class().instance_size(),
            NSWindow::class().instance_size(),
            "NSWindow 与 NSPanel 实例大小必须一致，类替换才安全"
        );
        assert!(cls.instance_method(sel!(canBecomeKeyWindow)).is_some());
        assert!(cls.instance_method(sel!(canBecomeMainWindow)).is_some());
        assert!(
            cls.instance_method(sel!(_isNonactivatingPanel)).is_some(),
            "必须覆写 _isNonactivatingPanel 兜底非激活判定"
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_level_is_set_after_floating_panel_switch() {
        let src = include_str!("pill_native.rs");
        let floating = src
            .find("panel.setFloatingPanel(true)")
            .expect("必须切浮动面板");
        let level = src
            .find("ns_window.setLevel(NSStatusWindowLevel)")
            .expect("必须设状态栏层级");
        assert!(
            level > floating,
            "setFloatingPanel 会把层级重置回 floating，setLevel 必须在其后"
        );
    }
}
