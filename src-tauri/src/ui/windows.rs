//! Windows UI 自动化后端：UIAutomation 读控件树 + SendInput 注入。
//!
//! 读用 UIAutomation（与 macOS 的 AX 同位）：能拿到控件类型、名称、是否可用，
//! 优先用 Invoke 模式触发控件（比坐标点击稳）；Invoke 不支持时才退回坐标点击。
//!
//! COM 纪律：UIAutomation 是 COM 接口，调用线程必须先 `CoInitializeEx`；
//! 每个阻塞线程各初始化各释放（CoInitializeEx/CoUninitialize 必须成对同线程）。
//!
//! 前提：UIAutomation 读别的进程不需要额外权限，但**注入输入**受 UIPI 保护
//! ——高权限进程（如以管理员运行的程序）不会被注入，这是 Windows 的硬限制。

use windows::core::GUID;
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDIBits, GetWindowDC,
    ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
    COINIT_APARTMENTTHREADED,
};
use windows::Win32::UI::Accessibility::{
    IUIAutomation, IUIAutomationCondition, IUIAutomationElement, IUIAutomationInvokePattern,
    IUIAutomationValuePattern, TreeScope_Children, UIA_InvokePatternId, UIA_ValuePatternId,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, KEYEVENTF_KEYUP,
    KEYEVENTF_UNICODE, MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP,
    MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_MOVE, MOUSEEVENTF_RIGHTDOWN,
    MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_VIRTUALDESK, MOUSEEVENTF_WHEEL, MOUSEINPUT, MOUSE_EVENT_FLAGS,
    VIRTUAL_KEY, VK_BACK, VK_CONTROL, VK_DELETE, VK_DOWN, VK_END, VK_ESCAPE, VK_HOME, VK_LEFT,
    VK_NEXT, VK_PRIOR, VK_RETURN, VK_RIGHT, VK_TAB, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetSystemMetrics, GetWindowRect, SetCursorPos, SetForegroundWindow, ShowWindow,
    PW_RENDERFULLCONTENT, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN,
    SM_YVIRTUALSCREEN, SW_RESTORE,
};

use super::{NodeIdentity, ScreenHit, UiMouseButton, UiNode, UiRect, UiWindow};

/// UIAutomation 的 CLSID / IID（系统固定值）
const CLSID_UIAUTOMATION: GUID = GUID::from_u128(0xFF48DBA4_60EF_4201_AA87_54103EEF594E);

/// COM 生命周期守卫：同线程成对初始化 / 释放
struct ComGuard;

impl ComGuard {
    fn new() -> Result<Self, String> {
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        if hr.is_ok() {
            Ok(ComGuard)
        } else {
            Err(format!("COM 初始化失败：{hr:?}"))
        }
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        unsafe { CoUninitialize() };
    }
}

fn automation() -> Result<IUIAutomation, String> {
    // CoCreateInstance（windows 0.61）：接口 IID 由目标类型推导，不用手传
    let obj: IUIAutomation =
        unsafe { CoCreateInstance(&CLSID_UIAUTOMATION, None, CLSCTX_INPROC_SERVER) }
            .map_err(|e| format!("创建 UIAutomation 失败：{e}"))?;
    Ok(obj)
}

fn true_condition(auto: &IUIAutomation) -> Result<IUIAutomationCondition, String> {
    unsafe { auto.CreateTrueCondition() }.map_err(|e| format!("创建查询条件失败：{e}"))
}

/// 读 BSTR 文本（失败/空 → 空串）
fn bstr_text(b: windows::core::Result<windows::core::BSTR>) -> String {
    b.map(|s| s.to_string()).unwrap_or_default()
}

/// 列出可接管窗口（UIAutomation 根元素的直接子元素 = 桌面上的顶层窗口）
pub fn list_windows() -> Result<Vec<UiWindow>, String> {
    let _com = ComGuard::new()?;
    let auto = automation()?;
    let root = unsafe { auto.GetRootElement() }.map_err(|e| format!("取桌面根元素失败：{e}"))?;
    let cond = true_condition(&auto)?;
    let arr = unsafe { root.FindAll(TreeScope_Children, &cond) }
        .map_err(|e| format!("枚举顶层窗口失败：{e}"))?;
    let len = unsafe { arr.Length() }.unwrap_or(0);
    let mut out = Vec::new();
    for i in 0..len {
        let Ok(el) = (unsafe { arr.GetElement(i) }) else {
            continue;
        };
        let title = bstr_text(unsafe { el.CurrentName() });
        if title.trim().is_empty() {
            continue; // 无标题的（面板/托盘）不进清单，避免模型误选
        }
        let pid = unsafe { el.CurrentProcessId() }.unwrap_or(0);
        let hwnd = unsafe { el.CurrentNativeWindowHandle() }.unwrap_or(HWND::default());
        out.push(UiWindow {
            id: format!("{pid}:{}", hwnd.0 as isize),
            app: pid_to_app_name(pid),
            app_id: None,
            pid: pid as u32,
            title,
            focused: is_foreground(hwnd),
        });
    }
    Ok(out)
}

/// 进程名（取可执行文件名；拿不到就退回 pid）
fn pid_to_app_name(pid: i32) -> String {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_FORMAT,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };
    let Ok(h) = (unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid as u32) })
    else {
        return format!("pid {pid}");
    };
    let mut buf = [0u16; 260];
    let mut len = buf.len() as u32;
    let got = unsafe {
        QueryFullProcessImageNameW(
            h,
            PROCESS_NAME_FORMAT(0),
            windows::core::PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
    };
    let _ = unsafe { CloseHandle(h) };
    match got {
        Ok(()) => {
            let full = String::from_utf16_lossy(&buf[..len as usize]);
            full.rsplit(['\\', '/'])
                .next()
                .filter(|s| !s.is_empty())
                .unwrap_or(&full)
                .to_string()
        }
        Err(_) => format!("pid {pid}"),
    }
}

/// 窗口是否在前台
fn is_foreground(hwnd: HWND) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
    let fg = unsafe { GetForegroundWindow() };
    fg == hwnd
}

/// 前台窗口是不是本进程的窗口（wmessage 自己）
///
/// 与 macOS 同口径：`list_windows` 剔除本进程窗口后清单里没有 focused 项，
/// 调用方用它区分「用户在 wmessage 里说话」与「无前台窗口 / 锁屏」。
pub fn own_window_is_foreground() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
    let fg = unsafe { GetForegroundWindow() };
    if fg.is_invalid() {
        return false;
    }
    let mut pid = 0u32;
    let _ = unsafe { GetWindowThreadProcessId(fg, Some(&mut pid)) };
    pid == std::process::id()
}

/// 激活窗口（还原 + 置前）
pub fn activate_window(window_id: &str) -> Result<(), String> {
    let _com = ComGuard::new()?;
    let hwnd = parse_hwnd(window_id)?;
    unsafe {
        let _ = ShowWindow(hwnd, SW_RESTORE);
    }
    if unsafe { SetForegroundWindow(hwnd) }.as_bool() {
        Ok(())
    } else {
        // Windows 对前台切换有限制（SetForegroundWindow 可能被拒），
        // 如实报错让模型知道「窗口可能没被激活」，不假装成功
        Err("系统拒绝了置前请求（Windows 前台切换限制）".to_string())
    }
}

/// 从窗口 id 里取 HWND
fn parse_hwnd(window_id: &str) -> Result<HWND, String> {
    let (_pid, hwnd_str) = window_id
        .split_once(':')
        .ok_or("窗口 id 格式应为 <pid>:<hwnd>")?;
    let raw: isize = hwnd_str
        .parse()
        .map_err(|_| format!("窗口 id 的 hwnd 段无法解析：{window_id}"))?;
    Ok(HWND(raw as *mut std::ffi::c_void))
}

/// 节点 id 解析：`<pid>:<hwnd>` 或 `<pid>:<hwnd>.<子序号>…`
struct NodeRef {
    hwnd: HWND,
    path: Vec<usize>,
}

fn parse_node_id(id: &str) -> Result<NodeRef, String> {
    let (_pid, rest) = id
        .split_once(':')
        .ok_or("节点 id 格式应为 <pid>:<hwnd>[.<子路径>]")?;
    let mut parts = rest.split('.');
    let hwnd_raw: isize = parts
        .next()
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| format!("节点 id 的 hwnd 段无法解析：{id}"))?;
    let mut path = Vec::new();
    for p in parts {
        let idx: usize = p
            .parse()
            .map_err(|_| format!("节点 id 的路径段无法解析：{id}"))?;
        path.push(idx);
    }
    Ok(NodeRef {
        hwnd: HWND(hwnd_raw as *mut std::ffi::c_void),
        path,
    })
}

/// 按 id 解析出 UIA 元素（重新走树定位，不缓存 COM 句柄）
fn resolve(node_id: &str) -> Result<IUIAutomationElement, String> {
    let _com = ComGuard::new()?;
    let r = parse_node_id(node_id)?;
    let auto = automation()?;
    let mut cur = unsafe { auto.ElementFromHandle(r.hwnd) }
        .map_err(|e| format!("找不到该窗口（窗口已关闭？）：{e}"))?;
    let cond = true_condition(&auto)?;
    for idx in r.path {
        let arr = unsafe { cur.FindAll(TreeScope_Children, &cond) }
            .map_err(|e| format!("读取子控件失败：{e}"))?;
        let len = unsafe { arr.Length() }.unwrap_or(0);
        if idx as i32 >= len {
            return Err(format!("控件路径在第 {idx} 段不存在（界面已变？）"));
        }
        cur = unsafe { arr.GetElement(idx as i32) }
            .map_err(|e| format!("读取第 {idx} 个子控件失败：{e}"))?;
    }
    Ok(cur)
}

/// 读窗口的控件树
pub fn inspect_tree(
    window_id: &str,
    max_depth: usize,
    max_nodes: usize,
) -> Result<Vec<UiNode>, String> {
    let _com = ComGuard::new()?;
    let r = parse_node_id(window_id)?;
    let auto = automation()?;
    let root = unsafe { auto.ElementFromHandle(r.hwnd) }
        .map_err(|e| format!("找不到该窗口（窗口已关闭？）：{e}"))?;
    let cond = true_condition(&auto)?;
    let mut out = Vec::new();
    collect(
        &auto,
        &root,
        window_id.to_string(),
        0,
        max_depth,
        max_nodes,
        &cond,
        &mut out,
    );
    Ok(out)
}

#[allow(clippy::too_many_arguments)]
fn collect(
    auto: &IUIAutomation,
    el: &IUIAutomationElement,
    prefix: String,
    depth: usize,
    max_depth: usize,
    max_nodes: usize,
    cond: &IUIAutomationCondition,
    out: &mut Vec<UiNode>,
) {
    if out.len() >= max_nodes {
        return;
    }
    let Ok(arr) = (unsafe { el.FindAll(TreeScope_Children, cond) }) else {
        return;
    };
    let len = unsafe { arr.Length() }.unwrap_or(0);
    for i in 0..len {
        if out.len() >= max_nodes {
            return;
        }
        let Ok(child) = (unsafe { arr.GetElement(i) }) else {
            continue;
        };
        let id = format!("{prefix}.{i}");
        let rect = unsafe { child.CurrentBoundingRectangle() }.ok();
        // 密码框的 Name 常是空的或写成「密码」以外的东西，靠标题匹配会漏
        let is_password = unsafe { child.CurrentIsPassword() }
            .ok()
            .map(|b| b.as_bool())
            .unwrap_or(false);
        out.push(UiNode {
            id: id.clone(),
            role: bstr_text(unsafe { child.CurrentLocalizedControlType() }),
            title: bstr_text(unsafe { child.CurrentName() }),
            description: bstr_text(unsafe { child.CurrentHelpText() }),
            // 密码框不读值：UIA 的 ValuePattern 会把明文密码读出来，进了工具
            // 输出就是泄漏
            value: if is_password { None } else { value_of(&child) },
            identifier: Some(bstr_text(unsafe { child.CurrentAutomationId() }))
                .filter(|s| !s.is_empty()),
            enabled: unsafe { child.CurrentIsEnabled() }
                .ok()
                .map(|b| b.as_bool()),
            position: rect.map(|r| (r.left as f64, r.top as f64)),
            size: rect.map(|r| {
                (
                    r.right as f64 - r.left as f64,
                    r.bottom as f64 - r.top as f64,
                )
            }),
            depth,
            actionable: supports_invoke(&child),
            is_password,
        });
        if depth < max_depth {
            collect(auto, &child, id, depth + 1, max_depth, max_nodes, cond, out);
        }
    }
}

/// 元素是否支持 Invoke 模式（能直接触发）
fn supports_invoke(el: &IUIAutomationElement) -> bool {
    unsafe { el.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId) }.is_ok()
}

/// 读控件当前值（UIA ValuePattern 的 CurrentValue）
///
/// 读不到就是 None：绝大多数控件（按钮、标签）不支持 ValuePattern。
fn value_of(el: &IUIAutomationElement) -> Option<String> {
    let pattern =
        unsafe { el.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId) }.ok()?;
    let value = unsafe { pattern.CurrentValue() }.ok()?;
    Some(value.to_string())
}

/// 目标窗口是否在前台
pub fn window_is_foreground(window_id: &str) -> Result<bool, String> {
    let hwnd = parse_hwnd(window_id)?;
    Ok(is_foreground(hwnd))
}

/// 核对控件身份：解析出的元素必须还是闸门审过的那个控件
///
/// 闸门审的是控件树快照里的节点，这里解析出的是「现在」的元素——界面重排后
/// 同一个路径可能已经指向别的控件。对不上就放弃这次操作（闸门与动作必须
/// 落在同一个控件上）。
fn verify_identity(
    node_id: &str,
    el: &IUIAutomationElement,
    expect: &NodeIdentity,
) -> Result<(), String> {
    let actual = NodeIdentity {
        title: bstr_text(unsafe { el.CurrentName() }),
        role: bstr_text(unsafe { el.CurrentLocalizedControlType() }),
        position: unsafe { el.CurrentBoundingRectangle() }
            .ok()
            .map(|r| (r.left as f64, r.top as f64)),
    };
    if expect.same_as(&actual) {
        return Ok(());
    }
    Err(format!(
        "界面已变：控件 {node_id} 现在是「{}」（{}），与刚才审过的那个（{}，{}）不是同一个控件——放弃这次操作",
        actual.title, actual.role, expect.title, expect.role
    ))
}

/// 按控件本身触发（Invoke 模式；不支持则退回坐标点击）
pub fn press_node(node_id: &str, expect: &NodeIdentity) -> Result<(), String> {
    let _com = ComGuard::new()?;
    let el = resolve(node_id)?;
    verify_identity(node_id, &el, expect)?;
    let pattern =
        unsafe { el.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId) };
    if let Ok(p) = pattern {
        unsafe { p.Invoke() }.map_err(|e| format!("触发控件失败：{e}"))?;
        return Ok(());
    }
    // 没有 Invoke 模式（输入框之类）→ 坐标点击兜底
    // 兜底点击打在屏幕坐标上：窗口被别的窗口盖住时，点到的不是目标控件
    let hwnd = parse_node_id(node_id)?.hwnd;
    if !is_foreground(hwnd) {
        return Err(
            "目标窗口不在前台：坐标兜底点击会打在盖住它的那个窗口上，先激活目标窗口".to_string(),
        );
    }
    let rect: RECT = unsafe { el.CurrentBoundingRectangle() }
        .map_err(|e| format!("控件不支持触发且读不到位置：{e}"))?;
    click_at(
        (rect.left + rect.right) as f64 / 2.0,
        (rect.top + rect.bottom) as f64 / 2.0,
    )
}

/// 让控件获得焦点
pub fn focus_node(node_id: &str, expect: &NodeIdentity) -> Result<(), String> {
    let _com = ComGuard::new()?;
    let el = resolve(node_id)?;
    verify_identity(node_id, &el, expect)?;
    unsafe { el.SetFocus() }.map_err(|e| format!("聚焦控件失败：{e}"))
}

/// 坐标点击（像素坐标换算成 MOUSEEVENTF_ABSOLUTE 的 0-65535 归一化值）
fn click_at(x: f64, y: f64) -> Result<(), String> {
    // 绝对鼠标坐标的基准是整个虚拟桌面，不是主屏：多显示器时原点也不是 (0,0)
    let vx = unsafe { GetSystemMetrics(SM_XVIRTUALSCREEN) } as f64;
    let vy = unsafe { GetSystemMetrics(SM_YVIRTUALSCREEN) } as f64;
    let vw = unsafe { GetSystemMetrics(SM_CXVIRTUALSCREEN) } as f64;
    let vh = unsafe { GetSystemMetrics(SM_CYVIRTUALSCREEN) } as f64;
    let (sx, sy) = super::pixels_to_normalized_absolute(x, y, vx, vy, vw, vh).ok_or_else(|| {
        format!("控件位置（{x:.0}, {y:.0}）不在当前屏幕范围内，跳过这次坐标兜底点击")
    })?;
    let inputs = [
        INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dx: sx,
                    dy: sy,
                    mouseData: 0,
                    dwFlags: MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK | MOUSEEVENTF_LEFTDOWN,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        },
        INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dx: sx,
                    dy: sy,
                    mouseData: 0,
                    dwFlags: MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK | MOUSEEVENTF_LEFTUP,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        },
    ];
    let sent = unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) };
    if sent as usize != inputs.len() {
        return Err(format!(
            "注入点击失败（SendInput 只发出 {sent}/{} 条——多半是被 UIPI 拦了：目标程序权限更高）",
            inputs.len()
        ));
    }
    Ok(())
}

/// 往当前焦点控件输入文本（SendInput + KEYEVENTF_UNICODE，不改键盘布局）
pub fn type_text(text: &str) -> Result<(), String> {
    if text.is_empty() {
        return Ok(());
    }
    let units: Vec<u16> = text.encode_utf16().collect();
    let mut inputs: Vec<INPUT> = Vec::with_capacity(units.len() * 2);
    for ch in &units {
        for flags in [KEYEVENTF_UNICODE, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP] {
            inputs.push(INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VIRTUAL_KEY(0),
                        wScan: *ch,
                        dwFlags: flags,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            });
        }
    }
    let sent = unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) };
    if sent as usize != inputs.len() {
        return Err(format!(
            "注入文本失败（SendInput 只发出 {sent}/{} 条——多半是被 UIPI 拦了：目标程序权限更高）",
            inputs.len()
        ));
    }
    Ok(())
}

/// 白名单键 → 虚拟键码（VK_* 常量）+ 是否 Ctrl 组合键
///
/// F / A 没有 VK 常量，用 ASCII 码（'F' = 0x46、'A' = 0x41，键盘扫描与虚拟键
/// 对字母数字同值）。
fn key_to_vk(key: super::UiKey) -> (VIRTUAL_KEY, bool) {
    match key {
        super::UiKey::Enter => (VK_RETURN, false),
        super::UiKey::Tab => (VK_TAB, false),
        super::UiKey::Escape => (VK_ESCAPE, false),
        super::UiKey::Backspace => (VK_BACK, false),
        super::UiKey::Delete => (VK_DELETE, false),
        super::UiKey::Home => (VK_HOME, false),
        super::UiKey::End => (VK_END, false),
        super::UiKey::PageUp => (VK_PRIOR, false),
        super::UiKey::PageDown => (VK_NEXT, false),
        super::UiKey::Up => (VK_UP, false),
        super::UiKey::Down => (VK_DOWN, false),
        super::UiKey::Left => (VK_LEFT, false),
        super::UiKey::Right => (VK_RIGHT, false),
        super::UiKey::Find => (VIRTUAL_KEY(0x46), true), // Ctrl+F
        super::UiKey::SelectAll => (VIRTUAL_KEY(0x41), true), // Ctrl+A
    }
}

/// 往前台应用注入一个白名单键
///
/// 按下与抬起成对发出；Ctrl 组合键按「Ctrl 下 → 键下 → 键上 → Ctrl 上」的
/// 顺序，不读键盘当前状态（SendInput 不重置键盘状态，组合键两侧都自己发）。
pub fn send_key(key: super::UiKey) -> Result<(), String> {
    let (vk, ctrl) = key_to_vk(key);
    let key_event = |v: VIRTUAL_KEY, up: bool| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: v,
                wScan: 0,
                dwFlags: if up {
                    KEYEVENTF_KEYUP
                } else {
                    Default::default()
                },
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    let mut inputs: Vec<INPUT> = Vec::with_capacity(if ctrl { 4 } else { 2 });
    if ctrl {
        inputs.push(key_event(VK_CONTROL, false));
    }
    inputs.push(key_event(vk, false));
    inputs.push(key_event(vk, true));
    if ctrl {
        inputs.push(key_event(VK_CONTROL, true));
    }
    let sent = unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) };
    if sent as usize != inputs.len() {
        return Err(format!(
            "注入按键失败（SendInput 只发出 {sent}/{} 条——多半是被 UIPI 拦了：目标程序权限更高）",
            inputs.len()
        ));
    }
    Ok(())
}

/// 滚动窗口内容：先把光标移到窗口中心（滚轮事件路由给光标下的窗口），再发
/// MOUSEEVENTF_WHEEL。方向符号约定：正 mouseData = 向上滚（往回看）。
///
/// 窗口矩形用 GetWindowRect（含标题栏的外接矩形）——不用 UIA 的
/// BoundingRectangle，省一次 COM 初始化。
pub fn scroll_window(
    window_id: &str,
    direction: super::UiScrollDirection,
    lines: i64,
) -> Result<(), String> {
    let hwnd = parse_hwnd(window_id)?;
    let mut rect = RECT::default();
    unsafe { GetWindowRect(hwnd, &mut rect) }
        .map_err(|e| format!("读不到窗口位置（窗口已关闭？）：{e}"))?;
    let cx = (rect.left + rect.right) / 2;
    let cy = (rect.top + rect.bottom) / 2;
    if unsafe { SetCursorPos(cx, cy) }.is_err() {
        return Err("无法移动光标到窗口中心".to_string());
    }
    // WHEEL_DELTA = 120（滚轮一行 / 齿的标准增量）
    let amount: i32 = (lines.clamp(1, 30) * 120) as i32;
    let input = INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx: 0,
                dy: 0,
                mouseData: match direction {
                    // mouseData 字段是 DWORD（u32），滚轮增量按有符号解释——负值
                    // 经补码重解释，与 Win32 文档口径一致
                    super::UiScrollDirection::Up => amount as u32,
                    super::UiScrollDirection::Down => (-amount) as u32,
                },
                dwFlags: MOUSEEVENTF_WHEEL,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    let sent = unsafe { SendInput(&[input], std::mem::size_of::<INPUT>() as i32) };
    if sent != 1 {
        return Err(format!(
            "注入滚轮失败（SendInput 只发出 {sent}/1 条——多半是被 UIPI 拦了：目标程序权限更高）"
        ));
    }
    Ok(())
}

// agent 鼠标（窗口矩形 / 落点命中 / 坐标鼠标事件）

/// 目标窗口当前在屏幕上的矩形（GetWindowRect，物理像素）
pub fn window_frame(window_id: &str) -> Result<UiRect, String> {
    let hwnd = parse_hwnd(window_id)?;
    let mut rect = RECT::default();
    unsafe { GetWindowRect(hwnd, &mut rect) }
        .map_err(|e| format!("读不到窗口位置（窗口已关闭？）：{e}"))?;
    Ok(UiRect {
        x: rect.left as f64,
        y: rect.top as f64,
        width: (rect.right - rect.left) as f64,
        height: (rect.bottom - rect.top) as f64,
    })
}

/// UIA 元素 → UiNode（窗口落点命中与整屏坐标命中共用）
fn node_from_element(el: &IUIAutomationElement, id: String) -> UiNode {
    let rect = unsafe { el.CurrentBoundingRectangle() }.ok();
    let is_password = unsafe { el.CurrentIsPassword() }
        .ok()
        .map(|b| b.as_bool())
        .unwrap_or(false);
    UiNode {
        id,
        role: bstr_text(unsafe { el.CurrentLocalizedControlType() }),
        title: bstr_text(unsafe { el.CurrentName() }),
        description: bstr_text(unsafe { el.CurrentHelpText() }),
        value: if is_password { None } else { value_of(el) },
        identifier: Some(bstr_text(unsafe { el.CurrentAutomationId() })).filter(|s| !s.is_empty()),
        enabled: unsafe { el.CurrentIsEnabled() }.ok().map(|b| b.as_bool()),
        position: rect.map(|r| (r.left as f64, r.top as f64)),
        size: rect.map(|r| ((r.right - r.left) as f64, (r.bottom - r.top) as f64)),
        depth: 0,
        actionable: supports_invoke(el),
        is_password,
    }
}

/// 屏幕坐标点命中的控件（读不到返回 Ok(None)）
pub fn hit_test(window_id: &str, x: f64, y: f64) -> Result<Option<UiNode>, String> {
    let _hwnd = parse_hwnd(window_id)?;
    let _com = ComGuard::new()?;
    let auto = automation()?;
    let point = POINT {
        x: x.round() as i32,
        y: y.round() as i32,
    };
    let el = match unsafe { auto.ElementFromPoint(point) } {
        Ok(el) => el,
        Err(_) => return Ok(None),
    };
    Ok(Some(node_from_element(&el, format!("{window_id}.hit"))))
}

/// 整屏矩形（虚拟桌面，物理像素；与整屏截图的 VirtualScreen 同口径）
pub fn primary_screen_frame() -> Result<UiRect, String> {
    let x = unsafe { GetSystemMetrics(SM_XVIRTUALSCREEN) } as f64;
    let y = unsafe { GetSystemMetrics(SM_YVIRTUALSCREEN) } as f64;
    let width = unsafe { GetSystemMetrics(SM_CXVIRTUALSCREEN) } as f64;
    let height = unsafe { GetSystemMetrics(SM_CYVIRTUALSCREEN) } as f64;
    if width <= 0.0 || height <= 0.0 {
        return Err("读不到虚拟桌面尺寸".into());
    }
    Ok(UiRect {
        x,
        y,
        width,
        height,
    })
}

/// 整屏坐标点命中的控件与所属应用（系统级命中；读不到返回 Err 由调用方 fail-closed）
pub fn screen_hit_test(x: f64, y: f64) -> Result<Option<ScreenHit>, String> {
    let _com = ComGuard::new()?;
    let auto = automation()?;
    let point = POINT {
        x: x.round() as i32,
        y: y.round() as i32,
    };
    let el = unsafe { auto.ElementFromPoint(point) }
        .map_err(|e| format!("整屏坐标命中读取失败：{e}"))?;
    let pid = unsafe { el.CurrentProcessId() }.unwrap_or(0);
    if pid <= 0 {
        return Err("整屏坐标命中读不到所属进程".into());
    }
    let node = node_from_element(&el, format!("screen.{pid}.hit"));
    Ok(Some(ScreenHit {
        node,
        pid: pid as i32,
        app: pid_to_app_name(pid as i32),
    }))
}

/// 当前鼠标位置（屏幕物理像素）
pub fn cursor_position() -> Result<(f64, f64), String> {
    let mut pt = POINT::default();
    unsafe { GetCursorPos(&mut pt) }.map_err(|e| format!("读不到当前鼠标位置：{e}"))?;
    Ok((pt.x as f64, pt.y as f64))
}

/// 发一个带绝对坐标的鼠标事件（虚拟桌面坐标换算成 0-65535 归一化值）
fn send_mouse_flag_at(x: f64, y: f64, flag: MOUSE_EVENT_FLAGS, what: &str) -> Result<(), String> {
    let vx = unsafe { GetSystemMetrics(SM_XVIRTUALSCREEN) } as f64;
    let vy = unsafe { GetSystemMetrics(SM_YVIRTUALSCREEN) } as f64;
    let vw = unsafe { GetSystemMetrics(SM_CXVIRTUALSCREEN) } as f64;
    let vh = unsafe { GetSystemMetrics(SM_CYVIRTUALSCREEN) } as f64;
    let (sx, sy) = super::pixels_to_normalized_absolute(x, y, vx, vy, vw, vh)
        .ok_or_else(|| format!("鼠标落点（{x:.0}, {y:.0}）不在当前虚拟桌面范围内，已放弃{what}"))?;
    let input = INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx: sx,
                dy: sy,
                mouseData: 0,
                dwFlags: MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK | flag,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    let sent = unsafe { SendInput(&[input], std::mem::size_of::<INPUT>() as i32) };
    if sent != 1 {
        return Err(format!(
            "注入{what}失败（SendInput 只发出 {sent}/1 条——多半是被 UIPI 拦了：目标程序权限更高）"
        ));
    }
    Ok(())
}

/// 移动系统鼠标到屏幕坐标
pub fn move_cursor_to(x: f64, y: f64) -> Result<(), String> {
    send_mouse_flag_at(x, y, MOUSEEVENTF_MOVE, "鼠标移动")
}

/// 按键 → (按下, 抬起) 的 SendInput 鼠标事件标志
fn mouse_button_flags(button: UiMouseButton) -> (MOUSE_EVENT_FLAGS, MOUSE_EVENT_FLAGS) {
    match button {
        UiMouseButton::Left => (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP),
        UiMouseButton::Right => (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP),
        UiMouseButton::Middle => (MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP),
    }
}

/// 在屏幕坐标按下指定鼠标键
pub fn press_button_at(button: UiMouseButton, x: f64, y: f64) -> Result<(), String> {
    let (down, _) = mouse_button_flags(button);
    send_mouse_flag_at(x, y, down, "鼠标按下")
}

/// 在屏幕坐标抬起指定鼠标键
pub fn release_button_at(button: UiMouseButton, x: f64, y: f64) -> Result<(), String> {
    let (_, up) = mouse_button_flags(button);
    send_mouse_flag_at(x, y, up, "鼠标抬起")
}

/// 按住指定鼠标键拖到屏幕坐标（移动事件沿用当前按下的键位状态）
pub fn drag_button_to(_button: UiMouseButton, x: f64, y: f64) -> Result<(), String> {
    send_mouse_flag_at(x, y, MOUSEEVENTF_MOVE, "鼠标拖拽")
}

/// 在屏幕坐标处滚轮滚动：先把指针移到该点，再发滚轮输入
pub fn scroll_at(
    x: f64,
    y: f64,
    direction: super::UiScrollDirection,
    lines: i64,
) -> Result<(), String> {
    send_mouse_flag_at(x, y, MOUSEEVENTF_MOVE, "滚轮定位")?;
    // WHEEL_DELTA = 120（滚轮一行 / 齿的标准增量）
    let amount: i32 = (lines.clamp(1, 30) * 120) as i32;
    let input = INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx: 0,
                dy: 0,
                mouseData: match direction {
                    // mouseData 字段是 DWORD（u32），滚轮增量按有符号解释——负值
                    // 经补码重解释，与 Win32 文档口径一致
                    super::UiScrollDirection::Up => amount as u32,
                    super::UiScrollDirection::Down => (-amount) as u32,
                },
                dwFlags: MOUSEEVENTF_WHEEL,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    let sent = unsafe { SendInput(&[input], std::mem::size_of::<INPUT>() as i32) };
    if sent != 1 {
        return Err(format!(
            "注入滚轮失败（SendInput 只发出 {sent}/1 条——多半是被 UIPI 拦了：目标程序权限更高）"
        ));
    }
    Ok(())
}

// windows 0.61 未暴露 user32 的 PrintWindow（Storage::Xps 里只有同名的别的
// 函数）——按原生签名自行声明；user32.lib 随 WindowsAndMessaging 特性链接。
// flags 用 u32（PW_RENDERFULLCONTENT 的类型）
extern "system" {
    fn PrintWindow(
        hwnd: HWND,
        hdc: windows::Win32::Graphics::Gdi::HDC,
        flags: u32,
    ) -> windows::core::BOOL;
}

/// 截取一个窗口，返回 PNG 字节（内存直通，不落盘）。
///
/// PrintWindow + PW_RENDERFULLCONTENT（走 DWM 合成内容，窗口被部分遮挡也能
/// 截到内容区；个别老窗口不支持时产物为空，如实报错交调用方降级）。
/// GDI 拿到的是 32bpp BGRA、alpha 未定义——转 RGBA 时统一补成 255（不透明），
/// PNG 编码交给调用方统一的缩放与编码路径。
pub fn capture_window_png(window_id: &str) -> Result<Vec<u8>, String> {
    let hwnd = parse_hwnd(window_id)?;
    let mut rect = RECT::default();
    unsafe { GetWindowRect(hwnd, &mut rect) }
        .map_err(|e| format!("读不到窗口尺寸（窗口已关闭？）：{e}"))?;
    let w = (rect.right - rect.left).max(1);
    let h = (rect.bottom - rect.top).max(1);

    let hdc_win = unsafe { GetWindowDC(Some(hwnd)) };
    if hdc_win.is_invalid() {
        return Err("拿不到窗口设备上下文".to_string());
    }
    // 手动成对释放（GDI 句柄泄漏会拖垮整个进程的图形资源，ExitGuard 模式
    // 在这里套不进错误路径，全用显式清理 + map_err 前置）
    let result = (|| {
        let hdc_mem = unsafe { CreateCompatibleDC(Some(hdc_win)) };
        if hdc_mem.is_invalid() {
            return Err("创建内存设备上下文失败".to_string());
        }
        let hbmp = unsafe { CreateCompatibleBitmap(hdc_win, w, h) };
        if hbmp.is_invalid() {
            return Err("创建截图位图失败".to_string());
        }
        let old = unsafe { SelectObject(hdc_mem, hbmp.into()) };
        let printed = unsafe { PrintWindow(hwnd, hdc_mem, PW_RENDERFULLCONTENT) };
        let mut bmi = BITMAPINFO::default();
        bmi.bmiHeader = BITMAPINFOHEADER {
            biWidth: w,
            biHeight: -h, // 负高 = 自上而下的行序
            biPlanes: 1,
            biBitCount: 32,
            biCompression: 0u32, // BI_RGB
            biSizeImage: (w * h * 4) as u32,
            ..Default::default()
        };
        let mut buf = vec![0u8; (w * h * 4) as usize];
        let got = unsafe {
            GetDIBits(
                hdc_mem,
                hbmp,
                0,
                h as u32,
                Some(buf.as_mut_ptr().cast()),
                &mut bmi,
                DIB_RGB_COLORS,
            )
        };
        unsafe {
            SelectObject(hdc_mem, old);
            let _ = DeleteObject(hbmp.into());
            let _ = DeleteDC(hdc_mem);
        }
        if !printed.as_bool() || got == 0 {
            return Err("窗口截图失败（PrintWindow 不支持或读回为空）".to_string());
        }
        // BGRA → RGBA（alpha 未定义，统一补 255）
        for px in buf.chunks_exact_mut(4) {
            px.swap(0, 2);
            px[3] = 255;
        }
        let img = match image::RgbaImage::from_raw(w as u32, h as u32, buf) {
            Some(i) => i,
            None => return Err("窗口截图像素缓冲尺寸不符".to_string()),
        };
        let mut cur = std::io::Cursor::new(Vec::new());
        img.write_to(&mut cur, image::ImageFormat::Png)
            .map_err(|e| format!("PNG 编码失败：{e}"))?;
        Ok(cur.into_inner())
    })();
    unsafe {
        ReleaseDC(Some(hwnd), hdc_win);
    }
    result
}
