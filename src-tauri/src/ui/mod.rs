//! UI 自动化（跨平台）：窗口枚举 / 控件树读取 / 点击 / 输入 / 按键 / 滚动。
//!
//! 分层：
//! - 本模块：跨平台数据模型 + 总开关（flag 文件）+ 平台分发；
//! - `ui/macos.rs`：AX（Accessibility）读 UI 树 + CGEvent 注入；
//! - `ui/windows.rs`：UIAutomation 读控件树 + SendInput 注入；
//! - `ui/mouse.rs`：agent 鼠标的坐标换算 / 缓动路径 / 整屏命中 / 平台鼠标手势分发；
//! - `bot_ui.rs`：机器人工具层 + 安全闸。
//!
//! **默认关闭**：设置页开关打开前，所有工具直接拒绝执行。开关 = flag 文件
//! `ui-enabled.flag` + 系统凭据存储里的随机令牌，**两者内容对得上才算开启**
//! （只看文件存在与否时，别的进程建一个同名文件就把闸顶开了）。UI 自动化
//! 会代替用户操作别的应用——这是本仓里权限面最大的一档能力，必须由用户显式
//! 打开，开关变更留审计。
//!
//! **定位**（与 Playwright 的分工）：Playwright 在 DOM 层更强，本模块管
//! **页面之外**——原生应用（微信 / 飞书 / Excel）、系统弹窗（下载框 / 支付确认 /
//! 验证码）、以及接管已登录的窗口。为网站做 UI 自动化是降级（坐标点击不如
//! 元素定位），不做。

use std::path::PathBuf;

use serde::Serialize;
use tauri::AppHandle;

use crate::error::{CommandError, CommandResult};

#[cfg(target_os = "macos")]
mod macos;
mod mouse;
#[cfg(windows)]
mod windows;

pub use mouse::{
    cursor_position, drag_button_to, ease_path, hit_test, move_cursor_to,
    normalized_point_to_screen, parse_mouse_button, parse_mouse_gesture, point_in_own_window,
    press_button_at, primary_screen_frame, release_button_at, screen_hit_test, scroll_at,
    validate_normalized_point, window_frame, ScreenHit, UiMouseButton, UiMouseGesture, UiRect,
    MOUSE_DRAG_STEPS, MOUSE_MOVE_STEPS, MOUSE_STEP_DELAY_MS,
};

/// 本进程是否已获辅助功能权限（首启检查卡用；非 macOS 恒 true——无对应授权体系）
#[cfg(target_os = "macos")]
pub fn accessibility_trusted() -> bool {
    macos::accessibility_trusted()
}
#[cfg(not(target_os = "macos"))]
pub fn accessibility_trusted() -> bool {
    true
}

/// 可接管的窗口
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UiWindow {
    /// 稳定 id：`<pid>:<窗口序号>`（窗口序号是该应用 AXWindows / 顶层控件数组下标）
    pub id: String,
    /// 应用名（微信 / 飞书 / Excel…）
    pub app: String,
    /// 应用稳定标识（macOS 为 CFBundleIdentifier，如 `com.google.Chrome`）：
    /// 显示名会随系统语言/品牌变化，信任名单优先按它匹配
    #[serde(skip_serializing_if = "Option::is_none")]
    pub app_id: Option<String>,
    pub pid: u32,
    pub title: String,
    /// 该窗口当前是否在前台
    ///
    /// macOS 按「前台应用的 pid + 该应用聚焦窗口的标题」判定，Windows 按
    /// GetForegroundWindow 实测——两边口径一致，标注与注入闸的结论相符。
    pub focused: bool,
}

/// 控件节点（窗口里的一层 UI 元素）
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UiNode {
    /// 稳定 id：`<pid>:<窗口序号>.<子序号>.<子序号>…`（树上路径）
    pub id: String,
    /// 角色（AXRole / UIA ControlType）：AXButton / AXTextField / AXStaticText…
    pub role: String,
    /// 标题（AXTitle / UIA Name）
    pub title: String,
    /// 描述（AXDescription）
    pub description: String,
    /// 当前值（输入框里的文字 / 选中项）
    pub value: Option<String>,
    /// 控件标识（AXIdentifier）
    pub identifier: Option<String>,
    /// 是否可用（AXEnabled / UIA IsEnabled）
    pub enabled: Option<bool>,
    /// 全局坐标（屏幕左上角为原点）
    pub position: Option<(f64, f64)>,
    /// 尺寸（宽 × 高）
    pub size: Option<(f64, f64)>,
    /// 深度（窗口直属控件 = 0）
    pub depth: usize,
    /// 是否支持「按控件本身触发」（AXPress / UIA Invoke）——比坐标点击稳，优先用
    pub actionable: bool,
    /// 是否是密码框（Windows UIA 的 IsPassword；macOS 用 AXSecureTextField 角色判定）
    pub is_password: bool,
}

/// 控件身份快照：闸门审过的那个控件的样子
///
/// 闸门审的是快照里的节点，动作却按 id 重新解析了一遍树——界面重排后同一个
/// id 已经指向别的控件，于是闸门审的是旧控件、动的是新控件。动作前拿重新
/// 解析出的控件跟这份快照对一次，对不上就放弃这次操作。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NodeIdentity {
    /// 标题（AXTitle / UIA Name）
    pub title: String,
    /// 角色（AXRole / UIA ControlType）
    pub role: String,
    /// 屏幕坐标（控件左上角）
    pub position: Option<(f64, f64)>,
}

/// 位置比对的容差（像素）：同一控件两次读取允许有亚像素抖动
const POSITION_EPSILON: f64 = 1.0;

impl NodeIdentity {
    /// 从控件快照取身份
    pub fn of(node: &UiNode) -> Self {
        Self {
            title: node.title.clone(),
            role: node.role.clone(),
            position: node.position,
        }
    }

    /// 同一性判定：标题 / 角色 / 位置都对得上才算同一个控件
    ///
    /// 有一边读不到位置时没有可比信号，不据此拒动作（标题与角色仍要比）。
    pub fn same_as(&self, other: &NodeIdentity) -> bool {
        self.title == other.title
            && self.role == other.role
            && match (self.position, other.position) {
                (Some((ax, ay)), Some((bx, by))) => {
                    (ax - bx).abs() <= POSITION_EPSILON && (ay - by).abs() <= POSITION_EPSILON
                }
                _ => true,
            }
    }
}

// ── 总开关（flag 文件 + 系统凭据存储里的随机令牌）──────────────────────────

/// 令牌在系统凭据存储里的条目名（与四个 KeySlot 的条目名不重）。
const UI_TOKEN_ENTRY: &str = "ui-automation-token";

fn ui_flag_path<R: tauri::Runtime>(app: &AppHandle<R>) -> PathBuf {
    crate::paths::flags_dir(app).join("ui-enabled.flag")
}

/// 读 flag 文件内容；不存在返回 `Ok(None)`，其它 IO 故障上抛。
fn read_flag(path: &std::path::Path) -> std::io::Result<Option<String>> {
    match std::fs::read_to_string(path) {
        Ok(s) => Ok(Some(s)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// 令牌的读写入口。生产走系统凭据存储；单测注入内存桩——真钥匙串不该被
/// 测试写（每次跑测试往用户钥匙串落条目，还可能弹授权框）。
pub(crate) trait UiTokenStore {
    /// 读令牌：没存过返回空串；真实故障（钥匙串锁定 / 权限拒绝）返回 Err。
    fn read_token(&self) -> Result<String, String>;
    fn write_token(&self, token: &str) -> Result<(), String>;
    /// 删令牌：本来就没有算成功。
    fn delete_token(&self) -> Result<(), String>;
}

/// 生产实现：系统凭据存储（macOS 钥匙串 / Windows 凭据管理器 / Linux secret-service）。
pub(crate) struct SystemUiTokenStore;

impl SystemUiTokenStore {
    fn entry() -> Result<keyring::Entry, String> {
        keyring::Entry::new(crate::bot::config::KEYRING_SERVICE, UI_TOKEN_ENTRY)
            .map_err(|e| format!("系统凭据存储不可用：{e}"))
    }
}

impl UiTokenStore for SystemUiTokenStore {
    fn read_token(&self) -> Result<String, String> {
        match Self::entry()?.get_password() {
            Ok(t) => Ok(t),
            Err(keyring::Error::NoEntry) => Ok(String::new()),
            Err(e) => Err(format!("读取 UI 自动化令牌失败（系统凭据存储）：{e}")),
        }
    }

    fn write_token(&self, token: &str) -> Result<(), String> {
        Self::entry()?
            .set_password(token)
            .map_err(|e| format!("保存 UI 自动化令牌失败（系统凭据存储）：{e}"))
    }

    fn delete_token(&self) -> Result<(), String> {
        match Self::entry()?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(format!("删除 UI 自动化令牌失败（系统凭据存储）：{e}")),
        }
    }
}

/// 可测内核：flag 内容必须与凭据存储里的令牌一致才算开启。
///
/// 令牌为空（凭据存储里没有条目）一律 false——老版本写的 flag 内容是 `1`，
/// 升级后因此判为「未开启」，要到设置页重开一次（fail-closed，不自动迁移）。
pub(crate) fn token_matches(flag: &str, stored: &str) -> bool {
    let stored = stored.trim();
    !stored.is_empty() && flag.trim() == stored
}

/// 同步内核：开关是否开启。读不到 flag / 读不到令牌一律按未开启处理。
pub(crate) fn ui_enabled_with<R: tauri::Runtime>(
    app: &AppHandle<R>,
    store: &dyn UiTokenStore,
) -> bool {
    let flag = match read_flag(&ui_flag_path(app)) {
        // 没开过就不碰凭据存储——绝大多数用户从不开启，不该为此付钥匙串调用
        Ok(None) => return false,
        Ok(Some(f)) => f,
        Err(e) => {
            log::warn!(target: "ui::flag", "读 UI 自动化开关失败，按未开启处理：{e}");
            return false;
        }
    };
    match store.read_token() {
        Ok(stored) => token_matches(&flag, &stored),
        Err(e) => {
            log::warn!(target: "ui::flag", "读 UI 自动化令牌失败，按未开启处理：{e}");
            false
        }
    }
}

/// UI 自动化是否已开启（工具层统一走这里）
///
/// 读凭据存储可能弹授权框：放在 blocking 线程上，主线程 / async worker 等弹窗
/// 就是整个界面冻住。
pub async fn ui_enabled<R: tauri::Runtime>(app: &AppHandle<R>) -> bool {
    let app = app.clone();
    match tauri::async_runtime::spawn_blocking(move || ui_enabled_with(&app, &SystemUiTokenStore))
        .await
    {
        Ok(v) => v,
        Err(e) => {
            log::warn!(target: "ui::flag", "UI 自动化开关校验任务失败，按未开启处理：{e}");
            false
        }
    }
}

/// 当前 OS 用户名（拿不到就是空串）
pub(crate) fn os_user() -> String {
    std::env::var("USER")
        .or_else(|_| std::env::var("USERNAME"))
        .unwrap_or_default()
}

/// 写 flag 文件（unix 下创建即 0600）
///
/// flag 文件存在只是开启的必要条件——内容还得与凭据存储里的令牌对得上
/// （见 `token_matches`）。0644 时同机的其它进程照样能创建这个文件，
/// 把闸门顶开——0600 之后只有当前用户能写。创建时就带 0600（不是先建后 chmod
/// 的竞态）：盘上若已有宽权限的旧 flag，创建时的 mode 不生效，写完再补一刀。
///
/// Windows 没有 unix 权限位：这层收紧在 Windows 上不生效，flag 只受用户目录
/// 的 ACL 保护（同用户的其它进程仍能创建它）——那里真正的边界是窗口级授权与
/// 危险动作确认两道闸，不是这个文件。
pub(crate) fn write_flag_file(path: &std::path::Path, contents: &[u8]) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(path)?;
        f.write_all(contents)?;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
        Ok(())
    }
    #[cfg(not(unix))]
    {
        std::fs::write(path, contents)
    }
}

/// 同步内核：开 / 关总开关。
///
/// 开启：先写令牌再写 flag——令牌写不成就没有 flag，开关不会停在「有 flag 无
/// 令牌」这种开不成的半截状态；flag 写失败则把刚写的令牌撤掉。关闭：先删 flag
/// 再删令牌——flag 没了判据第一条就不成立，令牌删不掉也仍是「已关」。
pub(crate) fn ui_set_enabled_with<R: tauri::Runtime>(
    app: &AppHandle<R>,
    enabled: bool,
    store: &dyn UiTokenStore,
) -> CommandResult<bool> {
    let dir = crate::paths::flags_dir(app);
    std::fs::create_dir_all(&dir).map_err(|e| CommandError::IoError(e.to_string()))?;
    let path = ui_flag_path(app);
    let before = ui_enabled_with(app, store);
    if enabled {
        // 每次开启换新令牌：旧 flag 内容当场作废
        let token = uuid::Uuid::new_v4().simple().to_string();
        store
            .write_token(&token)
            .map_err(CommandError::KeyringError)?;
        if let Err(e) = write_flag_file(&path, token.as_bytes()) {
            if let Err(revoke) = store.delete_token() {
                log::warn!(target: "ui::flag", "写开关失败后撤销令牌失败：{revoke}");
            }
            return Err(CommandError::IoError(e.to_string()));
        }
    } else {
        // 只吞 NotFound；权限/占用等失败必须上抛——否则盘上残留 flag，
        // ui_get_enabled 仍返回 true，与刚返回给调用方的「已禁用」自相矛盾
        match std::fs::remove_file(&path) {
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => {
                return Err(CommandError::IoError(format!(
                    "删除 UI 自动化启用标志文件失败：{e}"
                )))
            }
        }
        if let Err(e) = store.delete_token() {
            log::warn!(target: "ui::flag", "删除 UI 自动化令牌失败（开关已关闭）：{e}");
        }
    }
    let after = ui_enabled_with(app, store);
    // 开关变更是本仓权限面最大的一次开口，必须留痕：事后要查得到
    // 「UI 自动化是什么时候被谁打开的」
    if before != after {
        crate::audit::write_event(
            app,
            crate::audit::AuditLevel::Info,
            "ui_automation_toggle",
            &[("enabled", after.to_string()), ("user", os_user())],
        );
    }
    Ok(after)
}

#[tauri::command]
pub async fn ui_get_enabled<R: tauri::Runtime>(app: AppHandle<R>) -> bool {
    ui_enabled(&app).await
}

#[tauri::command]
pub async fn ui_set_enabled<R: tauri::Runtime>(
    app: AppHandle<R>,
    enabled: bool,
) -> CommandResult<bool> {
    tauri::async_runtime::spawn_blocking(move || {
        ui_set_enabled_with(&app, enabled, &SystemUiTokenStore)
    })
    .await
    .map_err(|e| CommandError::IoError(format!("UI 自动化开关执行失败：{e}")))?
}

/// 启动自检：盘上有 flag 但令牌对不上 → 留一行审计，别让它无声地当「没开」。
///
/// 两个来源：老版本写的内容 `1`（升级后要到设置页重开一次）；别的进程自己建的
/// flag（权限面最大的一档能力被顶开过，事后必须查得到）。只报告不删文件——
/// 留着它是排查的证据，判据本身已经把它挡在门外。
pub fn audit_flag_state_at_startup<R: tauri::Runtime>(app: &AppHandle<R>) {
    audit_flag_state_at_startup_with(app, &SystemUiTokenStore)
}

/// 启动自检的可测内核（凭据存储注入）。
pub(crate) fn audit_flag_state_at_startup_with<R: tauri::Runtime>(
    app: &AppHandle<R>,
    store: &dyn UiTokenStore,
) {
    let flag = match read_flag(&ui_flag_path(app)) {
        Ok(Some(f)) => f,
        Ok(None) => return,
        Err(e) => {
            log::warn!(target: "ui::flag", "读 UI 自动化开关失败，跳过启动自检：{e}");
            return;
        }
    };
    let reason = match store.read_token() {
        Ok(stored) if token_matches(&flag, &stored) => return,
        Ok(_) => "token_mismatch",
        Err(_) => "keychain_unreadable",
    };
    crate::audit::write_event(
        app,
        crate::audit::AuditLevel::Warn,
        "ui_automation_flag_rejected",
        &[("reason", reason.to_string()), ("user", os_user())],
    );
}

// ── 自操作拦截 ─────────────────────────────────────────────────────────────

/// 本进程 pid
fn own_pid() -> i32 {
    std::process::id() as i32
}

/// 从 id 里取 pid 段（两平台 id 格式统一为 `<pid>:<…>`）
fn pid_of(id: &str) -> Option<i32> {
    id.split_once(':')?.0.trim().parse().ok()
}

/// 拒绝操作本进程自己的窗口
///
/// 自己的窗口里嵌着**本进程的** webview（macOS 的 WKWebView / Windows 的
/// WebView2）。读它的辅助功能树会走进 webview 的无障碍实现——那是本进程内的
/// 代码，而控件树是在后台线程读的：webview 那边会断言「这条 API 只能在主线程
/// 调」（macOS 上是 WebKit 的 SIGTRAP 断言，整个应用当场退出；Rust 的
/// catch_unwind 拦不住信号，拦不住整个进程的没）。
///
/// 2026-10-23 实机跑 UI 自动化卡片时，模型 inspect 了 wmessage 自己的窗口，
/// 应用就崩在这条路上（崩溃报告见
/// `docs/realmachine-mutation-test-2026-10-23.md` 附录 D-1）。
///
/// 拦下来不只是为了不崩：机器人操作自己的界面没有意义——这条能力是替用户
/// 操作**外部**应用。
fn reject_own_window(id: &str) -> Result<(), String> {
    if pid_of(id) == Some(own_pid()) {
        return Err("不能操作 wmessage 自己的窗口——UI 自动化只用于接管外部应用".to_string());
    }
    Ok(())
}

/// 清单里剔除本进程自己的窗口
///
/// 自己的窗口不给模型看：模型看不见就不会去 inspect 它，也不会拿它的 id 去
/// 点击或输入。`reject_own_window` 是第二道——id 可以是模型自己编的，也可以是
/// 上一轮留下的旧值，两道都要有。
fn without_own_windows(wins: Vec<UiWindow>) -> Vec<UiWindow> {
    let me = own_pid() as u32;
    wins.into_iter().filter(|w| w.pid != me).collect()
}

// ── 平台分发 ───────────────────────────────────────────────────────────────

/// 当前前台窗口是否属于本进程（wmessage 自己）
///
/// `list_windows` 按安全约定剔除本进程自己的窗口，焦点在 wmessage 自身窗口
/// 时清单里不会有 focused 项。调用方据此区分「用户正在本应用里说话」与
/// 「锁屏 / 没有外部窗口」，而不是把它当成故障。
pub fn own_window_is_foreground() -> bool {
    #[cfg(target_os = "macos")]
    {
        macos::own_window_is_foreground()
    }
    #[cfg(windows)]
    {
        windows::own_window_is_foreground()
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        false
    }
}

/// 枚举可接管窗口
pub fn list_windows() -> Result<Vec<UiWindow>, String> {
    let wins = {
        #[cfg(target_os = "macos")]
        {
            macos::list_windows()
        }
        #[cfg(windows)]
        {
            windows::list_windows()
        }
        #[cfg(not(any(target_os = "macos", windows)))]
        {
            Err("当前平台不支持 UI 自动化".into())
        }
    }?;
    Ok(without_own_windows(wins))
}

/// 激活窗口（置前）
pub fn activate_window(window_id: &str) -> Result<(), String> {
    reject_own_window(window_id)?;
    #[cfg(target_os = "macos")]
    {
        macos::activate_window(window_id)
    }
    #[cfg(windows)]
    {
        windows::activate_window(window_id)
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let _ = window_id;
        Err("当前平台不支持 UI 自动化".into())
    }
}

/// 读窗口的控件树
///
/// max_depth：最大深度（0 = 只看窗口直属控件）；max_nodes：最多返回多少节点。
pub fn inspect_tree(
    window_id: &str,
    max_depth: usize,
    max_nodes: usize,
) -> Result<Vec<UiNode>, String> {
    reject_own_window(window_id)?;
    #[cfg(target_os = "macos")]
    {
        macos::inspect_tree(window_id, max_depth, max_nodes)
    }
    #[cfg(windows)]
    {
        windows::inspect_tree(window_id, max_depth, max_nodes)
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let _ = (window_id, max_depth, max_nodes);
        Err("当前平台不支持 UI 自动化".into())
    }
}

/// 目标窗口当前是否在前台（键盘 / 坐标注入的前提）
///
/// 键盘事件路由给前台应用：目标窗口不在前台时，注入的字符会打进用户正在用的
/// 另一个应用（另一扇聊天窗、终端、地址栏）。所以注入前必须问一句。
pub fn window_is_foreground(window_id: &str) -> Result<bool, String> {
    reject_own_window(window_id)?;
    #[cfg(target_os = "macos")]
    {
        macos::window_is_foreground(window_id)
    }
    #[cfg(windows)]
    {
        windows::window_is_foreground(window_id)
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let _ = window_id;
        Err("当前平台不支持 UI 自动化".into())
    }
}

/// 按控件本身触发（AXPress / UIA Invoke）
///
/// expect 是闸门审过的那个控件的身份：解析出的控件对不上就放弃（界面重排后
/// 同一个 id 可能已经指向别的控件）。
pub fn press_node(node_id: &str, expect: &NodeIdentity) -> Result<(), String> {
    reject_own_window(node_id)?;
    #[cfg(target_os = "macos")]
    {
        macos::press_node(node_id, expect)
    }
    #[cfg(windows)]
    {
        windows::press_node(node_id, expect)
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let _ = (node_id, expect);
        Err("当前平台不支持 UI 自动化".into())
    }
}

/// 让控件获得焦点（输入前的准备）
///
/// expect 同 [`press_node`]：动作前核对控件身份。
pub fn focus_node(node_id: &str, expect: &NodeIdentity) -> Result<(), String> {
    reject_own_window(node_id)?;
    #[cfg(target_os = "macos")]
    {
        macos::focus_node(node_id, expect)
    }
    #[cfg(windows)]
    {
        windows::focus_node(node_id, expect)
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let _ = (node_id, expect);
        Err("当前平台不支持 UI 自动化".into())
    }
}

/// 往当前焦点控件输入文本（CGEvent / SendInput）
pub fn type_text(text: &str) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        macos::type_text(text)
    }
    #[cfg(windows)]
    {
        windows::type_text(text)
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let _ = text;
        Err("当前平台不支持 UI 自动化".into())
    }
}

// ── 按键与滚动（ui_key / ui_scroll）────────────────────────────────────────

/// 允许注入的键（白名单：不接受任意组合键——组合键空间太大且不可审）
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiKey {
    Enter,
    Tab,
    Escape,
    Backspace,
    Delete,
    Home,
    End,
    PageUp,
    PageDown,
    Up,
    Down,
    Left,
    Right,
    /// 查找（Cmd/Ctrl + F）
    Find,
    /// 全选（Cmd/Ctrl + A）
    SelectAll,
}

impl UiKey {
    /// 给模型看的键名（工具回执与错误提示用）
    pub fn display_name(self) -> &'static str {
        match self {
            UiKey::Enter => "enter（回车）",
            UiKey::Tab => "tab",
            UiKey::Escape => "escape",
            UiKey::Backspace => "backspace",
            UiKey::Delete => "delete",
            UiKey::Home => "home",
            UiKey::End => "end",
            UiKey::PageUp => "pageup",
            UiKey::PageDown => "pagedown",
            UiKey::Up => "up（↑）",
            UiKey::Down => "down（↓）",
            UiKey::Left => "left（←）",
            UiKey::Right => "right（→）",
            UiKey::Find => "find（查找）",
            UiKey::SelectAll => "selectAll（全选）",
        }
    }
}

/// 键名 → 键。只认白名单内的名字（大小写不敏感）；其余一律 None。
pub fn parse_ui_key(name: &str) -> Option<UiKey> {
    match name.trim().to_ascii_lowercase().as_str() {
        "enter" | "return" => Some(UiKey::Enter),
        "tab" => Some(UiKey::Tab),
        "escape" | "esc" => Some(UiKey::Escape),
        "backspace" => Some(UiKey::Backspace),
        "delete" | "del" => Some(UiKey::Delete),
        "home" => Some(UiKey::Home),
        "end" => Some(UiKey::End),
        "pageup" => Some(UiKey::PageUp),
        "pagedown" => Some(UiKey::PageDown),
        "up" | "arrowup" => Some(UiKey::Up),
        "down" | "arrowdown" => Some(UiKey::Down),
        "left" | "arrowleft" => Some(UiKey::Left),
        "right" | "arrowright" => Some(UiKey::Right),
        "find" => Some(UiKey::Find),
        "selectall" => Some(UiKey::SelectAll),
        _ => None,
    }
}

/// 滚动方向（首版只做纵向；横向滚动有真实需求再加）
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiScrollDirection {
    Up,
    Down,
}

/// 往前台应用注入一个白名单键（键盘事件路由给前台应用的焦点控件；
/// 前台判定在工具层做，这层只管把键发出去）
pub fn send_key(key: UiKey) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        macos::send_key(key)
    }
    #[cfg(windows)]
    {
        windows::send_key(key)
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let _ = key;
        Err("当前平台不支持 UI 自动化".into())
    }
}

/// 滚动窗口内容
///
/// 滚轮事件路由给**光标下的窗口**：先把光标移到目标窗口中心再滚（用户会看见
/// 光标动一下）。目标窗口被别的窗口盖住时，光标落点在最上层窗口上、滚的就
/// 是那个窗口——与坐标兜底点击同款风险，由工具层的前台闸挡住大多数情况。
pub fn scroll_window(
    window_id: &str,
    direction: UiScrollDirection,
    lines: i64,
) -> Result<(), String> {
    reject_own_window(window_id)?;
    #[cfg(target_os = "macos")]
    {
        macos::scroll_window(window_id, direction, lines)
    }
    #[cfg(windows)]
    {
        windows::scroll_window(window_id, direction, lines)
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let _ = (window_id, direction, lines);
        Err("当前平台不支持 UI 自动化".into())
    }
}

/// 截取一个窗口，返回 PNG 字节（语音操控的屏幕上下文；内存直通不落盘）
///
/// macOS 走系统窗口号 + `screencapture -l`（需屏幕录制授权预检）；Windows 走
/// PrintWindow（无需授权，受目标窗口自身保护机制限制）。
pub fn capture_window_png(window_id: &str, title: &str) -> Result<Vec<u8>, String> {
    reject_own_window(window_id)?;
    #[cfg(target_os = "macos")]
    {
        macos::capture_window_png(window_id, title)
    }
    #[cfg(windows)]
    {
        let _ = title;
        windows::capture_window_png(window_id)
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let _ = (window_id, title);
        Err("当前平台不支持 UI 自动化".into())
    }
}

/// 屏幕像素坐标 → MOUSEEVENTF_ABSOLUTE 用的 0-65535 归一化值
///
/// SendInput 的绝对鼠标坐标不是像素，是「虚拟桌面宽高的 65536 分之一」。把像素
/// 直接塞进去，落点会缩到屏幕左上角附近（1920 宽屏上 x=500 落在约 15px 处），
/// 一次点击就打到完全无关的控件上。
///
/// 基准是整个虚拟桌面（配 MOUSEEVENTF_VIRTUALDESK 用），原点是虚拟桌面的左上角
/// ——多显示器时那个原点不是 (0, 0)。点落在虚拟桌面外返回 None（宁可不出手）。
#[cfg(any(windows, test))]
pub(crate) fn pixels_to_normalized_absolute(
    x: f64,
    y: f64,
    origin_x: f64,
    origin_y: f64,
    width: f64,
    height: f64,
) -> Option<(i32, i32)> {
    if width <= 0.0 || height <= 0.0 {
        return None;
    }
    let nx = ((x - origin_x) / width * 65535.0).round();
    let ny = ((y - origin_y) / height * 65535.0).round();
    if !(0.0..=65535.0).contains(&nx) || !(0.0..=65535.0).contains(&ny) {
        return None;
    }
    Some((nx as i32, ny as i32))
}

/// flag 路径在 mock app 的数据目录里（进程内共享）——动 flag 的测试必须串着跑。
/// 放模块级：ui::tests 之外，动同一 flag 的测试（如 vc::runner 的前置检查用例）
/// 也要拿同一把锁，否则并行删 flag 会打断别的用例的 enable→检查→disable 序列。
#[cfg(test)]
pub(crate) static UI_FLAG_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
mod tests {
    use super::*;

    /// 内存凭据桩：真钥匙串不该被单测写（会往用户钥匙串落条目，还可能弹授权框）
    struct MemTokenStore(std::sync::Mutex<Option<String>>);

    impl MemTokenStore {
        fn new() -> Self {
            Self(std::sync::Mutex::new(None))
        }
        fn peek(&self) -> Option<String> {
            self.0.lock().expect("测试凭据桩锁").clone()
        }
    }

    impl UiTokenStore for MemTokenStore {
        fn read_token(&self) -> Result<String, String> {
            Ok(self.peek().unwrap_or_default())
        }
        fn write_token(&self, token: &str) -> Result<(), String> {
            *self.0.lock().expect("测试凭据桩锁") = Some(token.to_string());
            Ok(())
        }
        fn delete_token(&self) -> Result<(), String> {
            *self.0.lock().expect("测试凭据桩锁") = None;
            Ok(())
        }
    }

    /// 令牌写不成的凭据桩（模拟钥匙串锁定 / 权限拒绝）
    struct FailingTokenStore;

    impl UiTokenStore for FailingTokenStore {
        fn read_token(&self) -> Result<String, String> {
            Ok(String::new())
        }
        fn write_token(&self, _token: &str) -> Result<(), String> {
            Err("钥匙串锁定".to_string())
        }
        fn delete_token(&self) -> Result<(), String> {
            Ok(())
        }
    }

    /// 建 mock app 并留下它的句柄（App 得留在调用方作用域里，别提前析构）
    fn mock_app_with_handle() -> (
        tauri::App<tauri::test::MockRuntime>,
        tauri::AppHandle<tauri::test::MockRuntime>,
    ) {
        let app = tauri::test::mock_app();
        let handle = app.handle().clone();
        (app, handle)
    }

    /// 接线守卫：八件套必须真的接进工具表（改了工具名而忘了登记，这里会红）
    #[test]
    fn ui_tools_are_wired_into_registry() {
        let src = include_str!("../bot/registry/schemas.rs");
        for name in [
            "list_windows",
            "activate_window",
            "ui_inspect",
            "ui_click",
            "ui_type",
            "wait_for_element",
            "ui_key",
            "ui_scroll",
            "ui_mouse",
        ] {
            assert!(
                src.contains(&format!("name: \"{name}\"")),
                "{name} 必须登记进 TOOLS_TABLE"
            );
        }
    }

    /// 接线守卫：开关命令必须注册进 invoke_handler
    #[test]
    fn ui_flag_commands_are_registered() {
        let src = include_str!("../startup/commands.rs");
        assert!(
            src.contains("crate::ui::ui_get_enabled"),
            "ui_get_enabled 必须注册进 invoke_handler"
        );
        assert!(
            src.contains("crate::ui::ui_set_enabled"),
            "ui_set_enabled 必须注册进 invoke_handler"
        );
    }

    /// 控件身份比对：界面重排后同一个 id 指向别的控件时必须判定为「不是同一个」
    ///
    /// 闸门审的是控件树快照里的节点，动作按 id 重新解析——两者对不上时，
    /// 动的就不是闸门审过的那个控件（标题 / 角色 / 位置任一不同即视为换了）。
    #[test]
    fn node_identity_detects_a_replaced_control() {
        let node = UiNode {
            id: "1:0.2".into(),
            role: "AXButton".into(),
            title: "发送".into(),
            description: String::new(),
            value: None,
            identifier: None,
            enabled: Some(true),
            position: Some((100.0, 200.0)),
            size: Some((30.0, 20.0)),
            depth: 0,
            actionable: true,
            is_password: false,
        };
        let identity = NodeIdentity::of(&node);
        assert!(
            identity.same_as(&identity.clone()),
            "同一个控件必须认得出来"
        );
        let renamed = NodeIdentity {
            title: "删除".into(),
            ..identity.clone()
        };
        assert!(
            !identity.same_as(&renamed),
            "标题变了就不是同一个控件（闸门审的是旧控件）"
        );
        let other_role = NodeIdentity {
            role: "AXTextField".into(),
            ..identity.clone()
        };
        assert!(!identity.same_as(&other_role), "角色变了就不是同一个控件");
        let moved = NodeIdentity {
            position: Some((100.0, 260.0)),
            ..identity.clone()
        };
        assert!(
            !identity.same_as(&moved),
            "位置变了就不是同一个控件（无标题的图标按钮靠位置认人）"
        );
        let jitter = NodeIdentity {
            position: Some((100.4, 200.4)),
            ..identity.clone()
        };
        assert!(identity.same_as(&jitter), "亚像素抖动不算换了控件");
    }

    /// 接线守卫：两个平台后端都必须在动作前核对控件身份
    ///
    /// Windows 后端在本机（macOS）编不出来，这道守卫保证它不会漏掉核对。
    #[test]
    fn platform_backends_must_verify_node_identity_before_acting() {
        for (name, src) in [
            ("macos.rs", include_str!("macos.rs")),
            ("windows.rs", include_str!("windows.rs")),
        ] {
            assert!(
                src.contains("fn verify_identity("),
                "{name} 必须实现控件身份核对"
            );
            assert!(
                src.contains("verify_identity(node_id, &el, expect)?"),
                "{name} 必须在动作前调用身份核对"
            );
        }
    }

    /// 自操作拦截：不能对本进程自己的窗口动手
    ///
    /// 自己的窗口里嵌着本进程的 webview，读它的辅助功能树会走进 webview 的
    /// 无障碍实现——那是本进程内的代码，而控件树在后台线程读，webview 那边会
    /// 断言「只能主线程调」（macOS 上是 WebKit 的 SIGTRAP，整个应用当场退出，
    /// Rust 的 catch_unwind 拦不住信号）。2026-10-23 实机跑卡片时崩在这里。
    #[test]
    fn own_window_must_not_be_automated() {
        let me = own_pid();
        // 自己的窗口：两平台 id 都是 `<pid>:<…>`，节点 id 后面还带路径段
        assert!(
            reject_own_window(&format!("{me}:0")).is_err(),
            "不能操作自己的窗口"
        );
        assert!(
            reject_own_window(&format!("{me}:0.1.2")).is_err(),
            "节点 id 带路径段时同样要拦住"
        );
        // 别人的窗口：放行
        assert!(
            reject_own_window(&format!("{}:0", me + 1)).is_ok(),
            "别人的窗口必须放行"
        );
        assert!(
            reject_own_window(&format!("{}:0.3", me + 7)).is_ok(),
            "别人的节点 id 必须放行"
        );
        // id 形态不对：不由这里判（平台层各自报错），不得误伤别的窗口
        assert!(
            reject_own_window("not-an-id").is_ok(),
            "形态不对的 id 交给平台层报错，这里不误伤"
        );
    }

    /// 窗口清单里不许有本进程自己的窗口
    ///
    /// 模型看不见就不会去 inspect 它——第一道闸。「id 是模型自己编的」那条路
    /// 由 `reject_own_window` 兜底，两道都要在。
    #[test]
    fn list_windows_must_not_include_our_own_windows() {
        let me = own_pid() as u32;
        let mk = |pid: u32, title: &str| UiWindow {
            id: format!("{pid}:0"),
            app: "测试应用".into(),
            app_id: None,
            pid,
            title: title.into(),
            focused: false,
        };
        let kept = without_own_windows(vec![
            mk(me, "wmessage 自己的窗口"),
            mk(me + 1, "别人的窗口"),
        ]);
        assert_eq!(kept.len(), 1, "自己的窗口必须从清单里剔掉");
        assert_eq!(kept[0].title, "别人的窗口");
    }

    /// 本进程是否在前台：平台实现必须真的查系统前台，不能恒真 / 恒假
    #[test]
    fn own_window_foreground_checks_platform_frontmost() {
        let mac = include_str!("macos.rs");
        let body = mac
            .split("pub fn own_window_is_foreground")
            .nth(1)
            .and_then(|s| s.split("/// 前台应用的 pid").next())
            .expect("macos 必须实现 own_window_is_foreground");
        assert!(
            body.contains("frontmost_app_pid") && body.contains("std::process::id"),
            "macOS 必须比对前台应用 pid 与本进程 pid"
        );
        let win = include_str!("windows.rs");
        let body = win
            .split("pub fn own_window_is_foreground")
            .nth(1)
            .and_then(|s| s.split("/// 激活窗口").next())
            .expect("windows 必须实现 own_window_is_foreground");
        assert!(
            body.contains("GetForegroundWindow")
                && body.contains("GetWindowThreadProcessId")
                && body.contains("std::process::id"),
            "Windows 必须比对前台窗口 pid 与本进程 pid"
        );
    }

    /// 接线守卫：入口都必须真的调自操作拦截
    ///
    /// 上面两条证明的是「拦截本身拦得住」；这条证明的是「真接上了」——
    /// 函数定义了却没人调等于没有（踩过的坑：`ensure_onion_config_columns`
    /// 定义了但没接线，老库照样缺列）。
    #[test]
    fn entry_points_must_reject_our_own_window() {
        /// 取某个函数的函数体（花括号配平；字符串里的花括号不算）
        fn fn_body(src: &str, marker: &str) -> String {
            let start = src
                .find(marker)
                .unwrap_or_else(|| panic!("源码里找不到 {marker}"));
            let open = start + src[start..].find('{').expect("函数签名后应有 {");
            let mut depth = 0i32;
            let mut in_str = false;
            let mut escaped = false;
            for (i, ch) in src[open..].char_indices() {
                if in_str {
                    if escaped {
                        escaped = false;
                    } else if ch == '\\' {
                        escaped = true;
                    } else if ch == '"' {
                        in_str = false;
                    }
                    continue;
                }
                match ch {
                    '"' => in_str = true,
                    '{' => depth += 1,
                    '}' => {
                        depth -= 1;
                        if depth == 0 {
                            return src[open..open + i + 1].to_string();
                        }
                    }
                    _ => {}
                }
            }
            panic!("{marker} 的函数体没闭合");
        }
        let src = include_str!("mod.rs");
        for (name, marker) in [
            ("activate_window", "pub fn activate_window("),
            ("inspect_tree", "pub fn inspect_tree("),
            ("window_is_foreground", "pub fn window_is_foreground("),
            ("press_node", "pub fn press_node("),
            ("focus_node", "pub fn focus_node("),
            ("scroll_window", "pub fn scroll_window("),
            ("capture_window_png", "pub fn capture_window_png("),
        ] {
            assert!(
                fn_body(src, marker).contains("reject_own_window("),
                "{name} 必须调 reject_own_window——定义了没人调等于没有"
            );
        }
        assert!(
            fn_body(src, "pub fn list_windows(").contains("without_own_windows("),
            "list_windows 必须把本进程自己的窗口剔掉"
        );
        let mouse_src = include_str!("mouse.rs");
        for (name, marker) in [
            ("window_frame", "pub fn window_frame("),
            ("hit_test", "pub fn hit_test("),
        ] {
            assert!(
                fn_body(mouse_src, marker).contains("reject_own_window("),
                "{name} 必须调 reject_own_window"
            );
        }
    }

    /// 开关变更必须留审计事件：事后要查得到「UI 自动化是什么时候被谁打开的」
    #[test]
    fn ui_toggle_change_must_leave_an_audit_event() {
        fn bot_log(app: &tauri::AppHandle<tauri::test::MockRuntime>) -> String {
            let p = crate::db::data_dir(app).join("bot.log");
            std::fs::read_to_string(p).unwrap_or_default()
        }
        let _g =
            crate::db::lock::lock_or_recover(&UI_FLAG_TEST_LOCK, "ui::tests::UI_FLAG_TEST_LOCK");
        let (_app, handle) = mock_app_with_handle();
        let store = MemTokenStore::new();
        // 先回到「关」：盘上可能残留着别的测试留下的 flag
        let _ = ui_set_enabled_with(&handle, false, &store);
        let before = bot_log(&handle).matches("ui_automation_toggle").count();
        ui_set_enabled_with(&handle, true, &store).expect("开启 UI 自动化");
        let after = bot_log(&handle).matches("ui_automation_toggle").count();
        assert_eq!(
            after,
            before + 1,
            "开关变更必须写一条审计事件（原来只写 / 删文件，事后无从查起）"
        );
        // 复原：关掉并清掉 flag，别影响别的测试
        ui_set_enabled_with(&handle, false, &store).expect("关闭 UI 自动化");
    }

    /// 判据内核：两边内容必须一致；凭据存储里没有令牌时一律判未开启
    #[test]
    fn token_match_needs_both_sides_to_agree() {
        assert!(token_matches("abc123", "abc123"), "内容一致才算开启");
        assert!(
            token_matches("abc123\n", " abc123 "),
            "首尾空白不算数（flag 被编辑器动过）"
        );
        assert!(
            !token_matches("1", ""),
            "凭据存储里没有令牌：老版本写的 flag 判为未开启"
        );
        assert!(!token_matches("1", "abc123"), "内容对不上判为未开启");
        assert!(!token_matches("", "abc123"), "空 flag 判为未开启");
    }

    /// 别的进程自己建一个 flag 文件顶不开闸：内容对不上凭据存储里的令牌
    #[test]
    fn a_forged_flag_file_must_not_open_the_gate() {
        let _g =
            crate::db::lock::lock_or_recover(&UI_FLAG_TEST_LOCK, "ui::tests::UI_FLAG_TEST_LOCK");
        let (_app, handle) = mock_app_with_handle();
        let store = MemTokenStore::new();
        store.write_token("real-token").expect("写测试令牌");
        std::fs::create_dir_all(crate::paths::flags_dir(&handle)).expect("建 flags 目录");
        let path = ui_flag_path(&handle);

        // 老版本残留 / 别的进程伪造：内容不是令牌
        std::fs::write(&path, b"1").expect("写伪造 flag");
        assert!(
            !ui_enabled_with(&handle, &store),
            "flag 存在但内容对不上令牌 → 必须判未开启"
        );
        // 令牌原样落进 flag 才放行
        std::fs::write(&path, b"real-token").expect("写真 flag");
        assert!(ui_enabled_with(&handle, &store), "两边一致才放行");

        let _ = std::fs::remove_file(&path);
    }

    /// 开启必须同时落下令牌与 flag（flag 内容就是令牌）；关闭两者一起撤
    #[test]
    fn enabling_writes_a_token_and_the_flag_must_carry_it() {
        let _g =
            crate::db::lock::lock_or_recover(&UI_FLAG_TEST_LOCK, "ui::tests::UI_FLAG_TEST_LOCK");
        let (_app, handle) = mock_app_with_handle();
        let store = MemTokenStore::new();
        let _ = ui_set_enabled_with(&handle, false, &store);

        ui_set_enabled_with(&handle, true, &store).expect("开启 UI 自动化");
        let token = store.peek().expect("开启必须写令牌");
        assert!(!token.is_empty(), "令牌不能是空串（空串一律判未开启）");
        let flag = std::fs::read_to_string(ui_flag_path(&handle)).expect("flag 必须落盘");
        assert_eq!(flag, token, "flag 内容必须就是令牌");
        assert!(ui_enabled_with(&handle, &store), "开启后判据必须成立");

        ui_set_enabled_with(&handle, false, &store).expect("关闭 UI 自动化");
        assert!(!ui_flag_path(&handle).exists(), "关闭必须删掉 flag");
        assert!(store.peek().is_none(), "关闭必须撤掉令牌");
        assert!(!ui_enabled_with(&handle, &store), "关闭后判据必须不成立");
    }

    /// 每次开启换新令牌：上一轮的 flag 内容当场作废
    #[test]
    fn each_enable_rotates_the_token() {
        let _g =
            crate::db::lock::lock_or_recover(&UI_FLAG_TEST_LOCK, "ui::tests::UI_FLAG_TEST_LOCK");
        let (_app, handle) = mock_app_with_handle();
        let store = MemTokenStore::new();
        let _ = ui_set_enabled_with(&handle, false, &store);

        ui_set_enabled_with(&handle, true, &store).expect("第一次开启");
        let first = store.peek().expect("第一次开启必须写令牌");
        ui_set_enabled_with(&handle, true, &store).expect("第二次开启");
        let second = store.peek().expect("第二次开启必须写令牌");
        assert_ne!(first, second, "重复开启必须换新令牌");

        std::fs::write(ui_flag_path(&handle), first.as_bytes()).expect("写回旧内容");
        assert!(
            !ui_enabled_with(&handle, &store),
            "上一轮的令牌内容已作废，顶不开闸"
        );
        let _ = ui_set_enabled_with(&handle, false, &store);
    }

    /// 令牌写不成就不许留 flag：开关不能停在「有 flag 无令牌」的半截状态
    #[test]
    fn a_failed_token_write_must_not_leave_a_flag() {
        let _g =
            crate::db::lock::lock_or_recover(&UI_FLAG_TEST_LOCK, "ui::tests::UI_FLAG_TEST_LOCK");
        let (_app, handle) = mock_app_with_handle();
        let _ = std::fs::remove_file(ui_flag_path(&handle));

        let r = ui_set_enabled_with(&handle, true, &FailingTokenStore);
        assert!(r.is_err(), "令牌写不成必须报错");
        assert!(
            !ui_flag_path(&handle).exists(),
            "令牌没写成就不许留 flag（否则判据只剩「文件存在」）"
        );
    }

    /// flag 写失败必须把刚写的令牌撤掉（不留一条无 flag 的活令牌）
    #[test]
    fn a_failed_flag_write_must_revoke_the_token() {
        let _g =
            crate::db::lock::lock_or_recover(&UI_FLAG_TEST_LOCK, "ui::tests::UI_FLAG_TEST_LOCK");
        let (_app, handle) = mock_app_with_handle();
        let store = MemTokenStore::new();
        let _ = std::fs::remove_file(ui_flag_path(&handle));
        // 把 flag 路径占成目录：写 flag 必然失败
        std::fs::create_dir_all(ui_flag_path(&handle)).expect("占位成目录");

        let r = ui_set_enabled_with(&handle, true, &store);
        assert!(r.is_err(), "flag 写不成必须报错");
        assert!(store.peek().is_none(), "flag 没写成，刚写的令牌必须撤掉");

        let _ = std::fs::remove_dir_all(ui_flag_path(&handle));
    }

    /// 启动自检：flag 与令牌对不上必须留一行审计（升级后的老 flag / 被伪造的 flag）
    #[test]
    fn startup_audit_reports_a_rejected_flag() {
        fn rejected_count(app: &tauri::AppHandle<tauri::test::MockRuntime>) -> usize {
            let p = crate::db::data_dir(app).join("bot.log");
            std::fs::read_to_string(p)
                .unwrap_or_default()
                .matches("ui_automation_flag_rejected")
                .count()
        }
        let _g =
            crate::db::lock::lock_or_recover(&UI_FLAG_TEST_LOCK, "ui::tests::UI_FLAG_TEST_LOCK");
        let (_app, handle) = mock_app_with_handle();
        let store = MemTokenStore::new();
        store.write_token("real-token").expect("写测试令牌");
        std::fs::create_dir_all(crate::paths::flags_dir(&handle)).expect("建 flags 目录");
        let path = ui_flag_path(&handle);

        // 没开过：自检不该留痕
        let _ = std::fs::remove_file(&path);
        let quiet = rejected_count(&handle);
        audit_flag_state_at_startup_with(&handle, &store);
        assert_eq!(rejected_count(&handle), quiet, "没开过不该报警");

        // 老版本 / 伪造的 flag：必须留痕并写明原因
        std::fs::write(&path, b"1").expect("写伪造 flag");
        audit_flag_state_at_startup_with(&handle, &store);
        assert_eq!(
            rejected_count(&handle),
            quiet + 1,
            "对不上的 flag 必须留一条审计（否则升级后静默变成「没开」）"
        );
        let log = std::fs::read_to_string(crate::db::data_dir(&handle).join("bot.log"))
            .unwrap_or_default();
        assert!(log.contains("token_mismatch"), "审计必须写明原因");

        // 两边一致：不留痕
        std::fs::write(&path, b"real-token").expect("写真 flag");
        let settled = rejected_count(&handle);
        audit_flag_state_at_startup_with(&handle, &store);
        assert_eq!(rejected_count(&handle), settled, "一致的 flag 不该报警");

        let _ = std::fs::remove_file(&path);
    }

    /// flag 文件权限必须收紧：同机任意进程都能创建它把闸门顶开
    ///
    /// flag 文件是开启的必要条件。0644 时同机的其它进程照样能创建这个
    /// 文件，把闸门顶开——收紧到只有当前用户可读写。
    #[cfg(unix)]
    #[test]
    fn ui_flag_file_must_not_be_world_accessible() {
        use std::os::unix::fs::PermissionsExt;
        let _g =
            crate::db::lock::lock_or_recover(&UI_FLAG_TEST_LOCK, "ui::tests::UI_FLAG_TEST_LOCK");
        let (_app, handle) = mock_app_with_handle();
        let store = MemTokenStore::new();
        ui_set_enabled_with(&handle, true, &store).expect("开启 UI 自动化");
        let path = ui_flag_path(&handle);
        let mode = std::fs::metadata(&path)
            .expect("读 flag 元数据")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(
            mode & 0o077,
            0,
            "flag 文件不能给同机其它用户读写（现在 {mode:o}）"
        );
        assert_eq!(
            mode & 0o600,
            0o600,
            "当前用户必须仍能读写 flag 文件（现在 {mode:o}）"
        );
        // 复原：关掉并清掉 flag，别影响别的测试
        ui_set_enabled_with(&handle, false, &store).expect("关闭 UI 自动化");
    }

    /// 盘上已有的宽权限 flag 也要被收紧（创建时的 mode 只在新建时生效）
    #[cfg(unix)]
    #[test]
    fn pre_existing_wide_permission_flag_gets_tightened() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("wm-ui-flag-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("建测试目录");
        let path = dir.join("ui-enabled.flag");
        // 模拟旧版本留下的 0644 flag
        std::fs::write(&path, b"1").expect("写旧 flag");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).expect("设旧权限");
        write_flag_file(&path, b"1").expect("重写 flag");
        let mode = std::fs::metadata(&path)
            .expect("读 flag 元数据")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600, "旧的宽权限 flag 也要被收紧（现在 {mode:o}）");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 键名白名单：白名单内的名字（含别名、大小写）都认，白名单外一律不认
    #[test]
    fn ui_key_names_are_whitelisted() {
        assert_eq!(parse_ui_key("enter"), Some(UiKey::Enter));
        assert_eq!(
            parse_ui_key(" Enter "),
            Some(UiKey::Enter),
            "首尾空白是输入噪声"
        );
        assert_eq!(parse_ui_key("return"), Some(UiKey::Enter));
        assert_eq!(parse_ui_key("ESC"), Some(UiKey::Escape));
        assert_eq!(parse_ui_key("ArrowUp"), Some(UiKey::Up));
        assert_eq!(parse_ui_key("pagedown"), Some(UiKey::PageDown));
        assert_eq!(parse_ui_key("selectAll"), Some(UiKey::SelectAll));
        for bad in ["", "cmd+c", "ctrl+a", "f5", "space", "a", "enter key"] {
            assert_eq!(parse_ui_key(bad), None, "「{bad}」不在白名单内，必须拒绝");
        }
    }

    /// 接线守卫：Windows 后端必须真读 UIA ValuePattern
    ///
    /// Windows 后端在本机（macOS）编不出来，这道守卫保证它不会把 value 又写成
    /// 恒 None（控件值恒空，「按输入框内容找控件」整体失效）。
    #[test]
    fn windows_backend_must_read_the_value_pattern() {
        let src = include_str!("windows.rs");
        assert!(
            src.contains("IUIAutomationValuePattern"),
            "Windows 侧必须读 UIA ValuePattern"
        );
        assert!(
            src.contains("CurrentValue"),
            "Windows 侧必须读 ValuePattern 的 CurrentValue"
        );
        assert!(src.contains("value_of(&child)"), "读到的值必须填进控件节点");
        assert!(
            src.contains("if is_password"),
            "密码框不能读值（明文会漏进工具输出）"
        );
    }

    /// 像素 → 归一化：落点必须跟像素对得上，不能缩到屏幕左上角
    #[test]
    fn pixel_coordinates_must_not_be_used_as_normalized_values() {
        // 单屏 1920×1080：屏幕正中就该落在归一化坐标的中点附近
        let (nx, ny) = pixels_to_normalized_absolute(960.0, 540.0, 0.0, 0.0, 1920.0, 1080.0)
            .expect("屏幕内的点必须能换算");
        assert_eq!((nx, ny), (32768, 32768));
        // 左上角附近：几乎不动
        let (nx, ny) = pixels_to_normalized_absolute(10.0, 10.0, 0.0, 0.0, 1920.0, 1080.0)
            .expect("屏幕内的点必须能换算");
        assert!(nx < 400 && ny < 700, "左上角的点不该被放大到屏幕中央");
    }

    /// 虚拟桌面有偏移时（多显示器），原点在左下屏时也要算得对
    #[test]
    fn normalized_coordinates_follow_the_virtual_desktop_origin() {
        // 虚拟桌面从 x=-1920 起（左侧一块屏），宽 3840
        let (nx, ny) = pixels_to_normalized_absolute(0.0, 0.0, -1920.0, 0.0, 3840.0, 1080.0)
            .expect("虚拟桌面内的点必须能换算");
        assert_eq!((nx, ny), (32768, 0), "虚拟桌面左缘应落在归一化中点");
        // 桌面外的点不给出坐标（宁可不出手，也别点到别处）
        assert!(
            pixels_to_normalized_absolute(-3000.0, 0.0, -1920.0, 0.0, 3840.0, 1080.0).is_none(),
            "桌面外的点必须拒绝换算"
        );
        assert!(
            pixels_to_normalized_absolute(10.0, 10.0, 0.0, 0.0, 0.0, 1080.0).is_none(),
            "屏幕尺寸读不到时必须拒绝换算"
        );
    }
}
