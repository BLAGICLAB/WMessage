//! 「按住说话」热键：平台默认两键、校验与冲突预检、配置持久化、注册生命周期
//! 与事务式切换。
//!
//! 底层 `global-hotkey` 只支持「修饰键 + 一个主键」，因此自定义只接受「1 个非
//! Shift 修饰键 + 1 个主键」的两键组合，另按平台放行旧三键作为兼容预设。默认
//! 键位避开 Apple / Microsoft 官方系统快捷键清单：macOS `⌃V`，Windows `Ctrl+Q`，
//! 其它平台沿用旧三键 `Ctrl+Alt+V`。
//!
//! 注册生命周期跟功能开关绑定：启动时仅当 `vc-enabled.flag` 存在才注册；开启
//! 开关时先注册成功再写 flag；改键采用「注册新键 → 原子写配置 → 注销旧键」，
//! 任一步失败回滚并保留旧键。配置落 `{data_dir}/vc-settings.json`。

use std::path::PathBuf;
use std::str::FromStr;
use std::sync::Mutex;

use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_global_shortcut::{Code, GlobalShortcut, Modifiers, Shortcut};

use crate::error::{CommandError, CommandResult};

/// 配置文件对拍版本号（结构变化时递增并在读取处迁移/回落默认）
const SETTINGS_VERSION: u32 = 2;
const SETTINGS_FILE: &str = "vc-settings.json";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Platform {
    Macos,
    Windows,
    Other,
}

impl Platform {
    fn current() -> Self {
        if cfg!(target_os = "macos") {
            Self::Macos
        } else if cfg!(target_os = "windows") {
            Self::Windows
        } else {
            Self::Other
        }
    }
}

/// 平台默认两键（其它平台保持旧三键）
fn default_for(platform: Platform) -> Shortcut {
    match platform {
        Platform::Macos => Shortcut::new(Some(Modifiers::CONTROL), Code::KeyV),
        Platform::Windows => Shortcut::new(Some(Modifiers::CONTROL), Code::KeyQ),
        Platform::Other => legacy_for(platform),
    }
}

/// 旧版硬编码三键（兼容预设，仅该平台精确同值才放行）
fn legacy_for(platform: Platform) -> Shortcut {
    match platform {
        Platform::Macos => Shortcut::new(Some(Modifiers::CONTROL | Modifiers::SUPER), Code::KeyV),
        Platform::Windows | Platform::Other => {
            Shortcut::new(Some(Modifiers::CONTROL | Modifiers::ALT), Code::KeyV)
        }
    }
}

/// 允许作为按住说话主键的按键：字母、数字、F1–F12、常用标点与空格。
/// Tab / Escape / Enter / Backspace / 方向键等控制键与数字小键盘默认拒绝。
fn allowed_main_key(key: Code) -> bool {
    use Code::*;
    matches!(
        key,
        KeyA | KeyB
            | KeyC
            | KeyD
            | KeyE
            | KeyF
            | KeyG
            | KeyH
            | KeyI
            | KeyJ
            | KeyK
            | KeyL
            | KeyM
            | KeyN
            | KeyO
            | KeyP
            | KeyQ
            | KeyR
            | KeyS
            | KeyT
            | KeyU
            | KeyV
            | KeyW
            | KeyX
            | KeyY
            | KeyZ
            | Digit0
            | Digit1
            | Digit2
            | Digit3
            | Digit4
            | Digit5
            | Digit6
            | Digit7
            | Digit8
            | Digit9
            | F1
            | F2
            | F3
            | F4
            | F5
            | F6
            | F7
            | F8
            | F9
            | F10
            | F11
            | F12
            | Backquote
            | Minus
            | Equal
            | BracketLeft
            | BracketRight
            | Backslash
            | Semicolon
            | Quote
            | Comma
            | Period
            | Slash
            | Space
    )
}

fn is_letter(key: Code) -> bool {
    use Code::*;
    matches!(
        key,
        KeyA | KeyB
            | KeyC
            | KeyD
            | KeyE
            | KeyF
            | KeyG
            | KeyH
            | KeyI
            | KeyJ
            | KeyK
            | KeyL
            | KeyM
            | KeyN
            | KeyO
            | KeyP
            | KeyQ
            | KeyR
            | KeyS
            | KeyT
            | KeyU
            | KeyV
            | KeyW
            | KeyX
            | KeyY
            | KeyZ
    )
}

/// macOS 系统文本编辑（Emacs 风格）Control 绑定
fn is_mac_text_editing_key(key: Code) -> bool {
    use Code::*;
    matches!(
        key,
        KeyA | KeyE | KeyF | KeyB | KeyL | KeyP | KeyN | KeyO | KeyT | KeyK | KeyD | KeyH | KeyY
    )
}

/// Windows / 通用文本编辑与剪贴板 Control 绑定
fn is_windows_text_editing_key(key: Code) -> bool {
    use Code::*;
    matches!(
        key,
        KeyA | KeyB | KeyC | KeyF | KeyH | KeyI | KeyU | KeyV | KeyX | KeyY | KeyZ
    )
}

fn key_label(key: Code) -> String {
    use Code::*;
    let name = format!("{key:?}");
    if let Some(rest) = name.strip_prefix("Key") {
        return rest.to_string();
    }
    if let Some(rest) = name.strip_prefix("Digit") {
        return rest.to_string();
    }
    match key {
        Backquote => "`".into(),
        Minus => "-".into(),
        Equal => "=".into(),
        BracketLeft => "[".into(),
        BracketRight => "]".into(),
        Backslash => "\\".into(),
        Semicolon => ";".into(),
        Quote => "'".into(),
        Comma => ",".into(),
        Period => ".".into(),
        Slash => "/".into(),
        Space => "Space".into(),
        _ => name,
    }
}

/// 界面展示用的键位文案（macOS 用 Apple 修饰符符号，其它平台用 Ctrl/Alt/Win 文案）
fn display_for(platform: Platform, sc: &Shortcut) -> String {
    if platform == Platform::Macos {
        let mut out = String::new();
        if sc.mods.contains(Modifiers::CONTROL) {
            out.push('⌃');
        }
        if sc.mods.contains(Modifiers::ALT) {
            out.push('⌥');
        }
        if sc.mods.contains(Modifiers::SHIFT) {
            out.push('⇧');
        }
        if sc.mods.contains(Modifiers::SUPER) {
            out.push('⌘');
        }
        out.push_str(&key_label(sc.key));
        return out;
    }
    let mut parts: Vec<String> = Vec::new();
    if sc.mods.contains(Modifiers::CONTROL) {
        parts.push("Ctrl".into());
    }
    if sc.mods.contains(Modifiers::ALT) {
        parts.push("Alt".into());
    }
    if sc.mods.contains(Modifiers::SHIFT) {
        parts.push("Shift".into());
    }
    if sc.mods.contains(Modifiers::SUPER) {
        parts.push(if platform == Platform::Windows {
            "Win".into()
        } else {
            "Super".into()
        });
    }
    parts.push(key_label(sc.key));
    parts.join("+")
}

/// 与主窗口固定 W/N/T 热键冲突（单源来自 startup/services.rs）
fn conflicts_with_app_hotkeys(sc: &Shortcut) -> bool {
    crate::startup::is_reserved_app_shortcut(sc)
}

/// 系统保留 / 应用通用快捷键黑名单（应用级冲突另外给警告不硬拦）
fn validate_system_reserved(platform: Platform, sc: &Shortcut) -> Result<(), String> {
    let shown = display_for(platform, sc);
    // legacy 三键在进入本函数前已放行；自定义只可能是单修饰键，因此任何 SUPER
    // 都是「⌘/Win + 单键」——macOS 通用应用快捷键或 Windows 系统保留组合
    if sc.mods.contains(Modifiers::SUPER) {
        return Err(match platform {
            Platform::Macos => {
                format!("{shown} 使用 ⌘，macOS 的 ⌘ 组合（应用切换 / 窗口 / 退出等）已被系统占用")
            }
            Platform::Windows | Platform::Other => {
                format!("{shown} 含 Win/Super 键，属于系统保留快捷键")
            }
        });
    }
    let ctrl_only = sc.mods == Modifiers::CONTROL;
    let alt_only = sc.mods == Modifiers::ALT;
    if ctrl_only && sc.key == Code::Space {
        return Err(format!("{shown} 是系统输入法切换快捷键"));
    }
    match platform {
        Platform::Macos => {
            if ctrl_only && is_mac_text_editing_key(sc.key) {
                return Err(format!("{shown} 是 macOS 文本编辑快捷键"));
            }
        }
        Platform::Windows | Platform::Other => {
            if alt_only && (sc.key == Code::Space || sc.key == Code::F4) {
                return Err(format!("{shown} 是系统保留快捷键"));
            }
            if alt_only && is_letter(sc.key) {
                return Err(format!(
                    "{shown} 是菜单助记键（Alt+字母），会与系统或应用菜单冲突"
                ));
            }
            if ctrl_only && is_windows_text_editing_key(sc.key) {
                return Err(format!(
                    "{shown} 是通用文本编辑 / 剪贴板快捷键（复制、粘贴、撤销等）"
                ));
            }
        }
    }
    Ok(())
}

/// 组合校验：非法返回可直接给用户看的原因。
/// 只允许「1 个非 Shift 修饰键 + 1 个允许主键」；旧三键仅平台精确同值放行。
fn validate_for(platform: Platform, sc: &Shortcut) -> Result<(), String> {
    if conflicts_with_app_hotkeys(sc) {
        return Err("与全局快捷键（唤起主窗口 / 快速新建 / 切换主题）冲突".into());
    }
    if !allowed_main_key(sc.key) {
        return Err(format!(
            "主键 {} 不能用作按住说话热键（请选字母、数字、F1–F12、常用标点或空格）",
            key_label(sc.key)
        ));
    }
    if *sc == legacy_for(platform) {
        return Ok(());
    }
    if sc.mods.contains(Modifiers::SHIFT) {
        return Err("不支持 Shift 组合（会抢占大写字母与符号输入）".into());
    }
    let base = [Modifiers::CONTROL, Modifiers::ALT, Modifiers::SUPER];
    let mod_count = base.iter().filter(|m| sc.mods.contains(**m)).count();
    if mod_count == 0 {
        return Err("必须带一个修饰键（Ctrl / ⌃ / ⌘ 等）：单键会抢占正常输入".into());
    }
    if mod_count > 1 {
        return Err("只支持两键组合：一个修饰键 + 一个主键".into());
    }
    validate_system_reserved(platform, sc)
}

/// 应用级已知冲突的黄色警告（不硬拦）
fn warnings_for(platform: Platform, sc: &Shortcut) -> Vec<String> {
    let mut out = Vec::new();
    let ctrl_only = sc.mods == Modifiers::CONTROL;
    let alt_only = sc.mods == Modifiers::ALT;
    match platform {
        Platform::Macos => {
            if alt_only && is_letter(sc.key) {
                out.push("⌥+字母 在 macOS 会输入特殊字符，且可能与其它应用冲突".into());
            }
            if alt_only && sc.key == Code::Space {
                out.push("⌥Space 常被 ChatGPT / Raycast 等应用占用".into());
            }
            if ctrl_only && sc.key == Code::KeyV {
                out.push("⌃V 在终端里是 quoted-insert（列出控制字符），个别应用可能占用".into());
            }
            if ctrl_only && sc.key == Code::KeyQ {
                out.push("⌃Q 在终端里是流控恢复键（XON），个别应用可能占用".into());
            }
        }
        Platform::Windows => {
            if ctrl_only && sc.key == Code::KeyQ {
                out.push("Ctrl+Q 在个别应用里是退出快捷键，可能与该应用冲突".into());
            }
        }
        Platform::Other => {}
    }
    out
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VcHotkeyPreset {
    pub shortcut: String,
    pub display: String,
    pub label: String,
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VcHotkeyInfo {
    /// 后端规范字符串（`Shortcut::into_string()`）
    pub shortcut: String,
    pub display: String,
    pub default_shortcut: String,
    pub default_display: String,
    pub legacy_shortcut: String,
    pub legacy_display: String,
    pub presets: Vec<VcHotkeyPreset>,
    pub is_default: bool,
    /// 当前是否真的在系统注册了该热键（仅功能开启时可能为 true）
    pub registered: bool,
    /// 最近一次注册失败原因（启动占用 / 改键失败 / 开关开启失败）
    pub error: Option<String>,
    pub warnings: Vec<String>,
}

fn presets_for(platform: Platform) -> Vec<VcHotkeyPreset> {
    let default = default_for(platform);
    let legacy = legacy_for(platform);
    let mut items: Vec<(Shortcut, &str)> = vec![(default, "推荐（默认）")];
    if platform == Platform::Macos {
        let alt = Shortcut::new(Some(Modifiers::CONTROL), Code::KeyQ);
        if alt != default {
            items.push((alt, "备选"));
        }
    }
    if legacy != default {
        items.push((legacy, "兼容旧三键"));
    }
    items
        .into_iter()
        .map(|(sc, label)| VcHotkeyPreset {
            shortcut: sc.into_string(),
            display: display_for(platform, &sc),
            label: label.to_string(),
        })
        .collect()
}

#[derive(serde::Serialize, serde::Deserialize)]
struct SettingsFile {
    version: u32,
    hotkey: String,
    /// 完成后自动收起浮窗（默认关；旧版配置缺该字段时按 false 解析）
    #[serde(rename = "autoCollapse", default)]
    auto_collapse: bool,
}

/// 只读自动收起开关的宽松视图：热键字段缺失/非法不影响该开关的读取
#[derive(serde::Deserialize)]
struct AutoCollapseDoc {
    #[serde(rename = "autoCollapse", default)]
    auto_collapse: bool,
}

/// 完成后自动收起（默认关）：配置文件缺失或损坏都按关闭处理
pub(crate) fn auto_collapse_enabled<R: tauri::Runtime>(app: &AppHandle<R>) -> bool {
    let path = settings_path(app);
    let raw = match std::fs::read_to_string(&path) {
        Ok(s) => s,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return false,
        Err(e) => {
            log::warn!(target: "voice::hotkey", "读取自动收起配置失败，按关闭处理：{e}");
            return false;
        }
    };
    match serde_json::from_str::<AutoCollapseDoc>(&raw) {
        Ok(doc) => doc.auto_collapse,
        Err(e) => {
            log::warn!(target: "voice::hotkey", "自动收起配置解析失败，按关闭处理：{e}");
            false
        }
    }
}

fn settings_path<R: tauri::Runtime>(app: &AppHandle<R>) -> PathBuf {
    crate::db::data_dir(app).join(SETTINGS_FILE)
}

/// 解析落盘内容：字段缺失 / 非法 JSON / 未知键 / 校验不通过一律回落 `None`
///（调用方再回落平台默认，不因坏配置卡死热键）
fn parse_stored(raw: &str, platform: Platform) -> Option<Shortcut> {
    let parsed: SettingsFile = match serde_json::from_str(raw) {
        Ok(v) => v,
        Err(e) => {
            log::warn!(target: "voice::hotkey", "热键配置解析失败，回落默认键位：{e}");
            return None;
        }
    };
    let sc = match Shortcut::from_str(parsed.hotkey.trim()) {
        Ok(sc) => sc,
        Err(e) => {
            log::warn!(target: "voice::hotkey", "热键配置无法识别，回落默认键位：{e}");
            return None;
        }
    };
    if let Err(reason) = validate_for(platform, &sc) {
        log::warn!(target: "voice::hotkey", "热键配置不再合法（{reason}），回落默认键位");
        return None;
    }
    Some(sc)
}

fn read_stored_shortcut<R: tauri::Runtime>(
    app: &AppHandle<R>,
    platform: Platform,
) -> Option<Shortcut> {
    let path = settings_path(app);
    let raw = match std::fs::read_to_string(&path) {
        Ok(s) => s,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
        Err(e) => {
            log::warn!(target: "voice::hotkey", "读取热键配置失败，回落默认键位：{e}");
            return None;
        }
    };
    parse_stored(&raw, platform)
}

fn configured_shortcut<R: tauri::Runtime>(app: &AppHandle<R>, platform: Platform) -> Shortcut {
    read_stored_shortcut(app, platform).unwrap_or_else(|| default_for(platform))
}

fn write_settings<R: tauri::Runtime>(
    app: &AppHandle<R>,
    sc: Shortcut,
    auto_collapse: bool,
) -> CommandResult<()> {
    write_settings_raw(app, &sc.into_string(), auto_collapse)
}

fn write_settings_raw<R: tauri::Runtime>(
    app: &AppHandle<R>,
    hotkey: &str,
    auto_collapse: bool,
) -> CommandResult<()> {
    let path = settings_path(app);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| CommandError::IoError(format!("创建热键配置目录失败：{e}")))?;
    }
    let body = serde_json::to_string_pretty(&SettingsFile {
        version: SETTINGS_VERSION,
        hotkey: hotkey.to_string(),
        auto_collapse,
    })
    .map_err(|e| CommandError::IoError(format!("序列化热键配置失败：{e}")))?;
    crate::db::atomic_write(&path, &body)
        .map_err(|e| CommandError::IoError(format!("写入热键配置失败：{e}")))
}

/// 读取配置里原始热键字符串（JSON 可解析且字段非空即原样返回，即使键位已无法识别）：
/// 仅切换自动收起时据此保留原字段，不静默覆写为默认键位
fn stored_hotkey_raw<R: tauri::Runtime>(app: &AppHandle<R>) -> Option<String> {
    let raw = std::fs::read_to_string(settings_path(app)).ok()?;
    let parsed: SettingsFile = serde_json::from_str(&raw).ok()?;
    (!parsed.hotkey.trim().is_empty()).then_some(parsed.hotkey)
}

#[derive(Default)]
struct RuntimeState {
    registered: Option<Shortcut>,
    error: Option<String>,
}

static RUNTIME: Mutex<RuntimeState> = Mutex::new(RuntimeState {
    registered: None,
    error: None,
});
/// 注册 / 切换 / 注销的串行闸：避免设置页与开关同时改热键交错
static OP_LOCK: Mutex<()> = Mutex::new(());

fn runtime() -> std::sync::MutexGuard<'static, RuntimeState> {
    RUNTIME.lock().unwrap_or_else(|p| p.into_inner())
}

pub(crate) fn op_lock() -> std::sync::MutexGuard<'static, ()> {
    OP_LOCK.lock().unwrap_or_else(|p| p.into_inner())
}

/// 在系统层注册热键。返回 `Ok(false)` 表示当前运行时没有 global-shortcut
/// 插件状态（测试 mock 运行时），跳过实际注册但不视为失败。
fn register_with<R: tauri::Runtime>(app: &AppHandle<R>, sc: Shortcut) -> Result<bool, String> {
    let Some(state) = app.try_state::<GlobalShortcut<R>>() else {
        return Ok(false);
    };
    state.register(sc).map(|()| true).map_err(|e| e.to_string())
}

fn unregister_with<R: tauri::Runtime>(app: &AppHandle<R>, sc: Shortcut) -> Result<bool, String> {
    let Some(state) = app.try_state::<GlobalShortcut<R>>() else {
        return Ok(false);
    };
    state
        .unregister(sc)
        .map(|()| true)
        .map_err(|e| e.to_string())
}

fn hotkey_taken_error(platform: Platform, sc: Shortcut, detail: String) -> CommandError {
    CommandError::VcHotkeyTaken {
        shortcut: display_for(platform, &sc),
        detail,
    }
}

/// 确保配置中的热键已注册（幂等）。失败时记录 `error` 并返回 `VcHotkeyTaken`。
fn ensure_registered_inner<R: tauri::Runtime>(
    app: &AppHandle<R>,
    platform: Platform,
) -> CommandResult<()> {
    let sc = configured_shortcut(app, platform);
    if runtime().registered == Some(sc) {
        return Ok(());
    }
    let stale = runtime().registered;
    if let Some(old) = stale {
        if old != sc {
            if let Err(e) = unregister_with(app, old) {
                log::warn!(target: "voice::hotkey", "注销旧热键失败：{e}");
            }
        }
    }
    match register_with(app, sc) {
        Ok(true) => {
            let mut rt = runtime();
            rt.registered = Some(sc);
            rt.error = None;
            Ok(())
        }
        Ok(false) => {
            let mut rt = runtime();
            rt.registered = None;
            rt.error = None;
            Ok(())
        }
        Err(detail) => {
            let mut rt = runtime();
            rt.registered = None;
            rt.error = Some(detail.clone());
            Err(hotkey_taken_error(platform, sc, detail))
        }
    }
}

/// 已持 op_lock 的调用方（如语音开关）内确保热键注册，避免重入锁死
pub(crate) fn ensure_registered_locked<R: tauri::Runtime>(app: &AppHandle<R>) -> CommandResult<()> {
    ensure_registered_inner(app, Platform::current())
}

fn unregister_current_inner<R: tauri::Runtime>(app: &AppHandle<R>) {
    let reg = {
        let mut rt = runtime();
        rt.error = None;
        rt.registered.take()
    };
    if let Some(sc) = reg {
        if let Err(e) = unregister_with(app, sc) {
            log::warn!(target: "voice::hotkey", "注销按住说话热键失败：{e}");
        }
    }
}

/// 已持 op_lock 的调用方内注销当前热键
pub(crate) fn unregister_current_locked<R: tauri::Runtime>(app: &AppHandle<R>) {
    unregister_current_inner(app);
}

/// 启动时按功能开关注册按住说话热键：未开启完全不注册；注册失败只记日志，
/// 不阻塞启动（设置页与胶囊会显示被占用状态）
pub(crate) fn init<R: tauri::Runtime>(app: &AppHandle<R>) {
    if !crate::vc::config::vc_enabled_with(app) {
        return;
    }
    let _guard = op_lock();
    if let Err(e) = ensure_registered_inner(app, Platform::current()) {
        log::warn!(
            target: "voice::hotkey",
            "启动注册按住说话热键失败（不阻塞启动）：{}",
            e.message()
        );
    }
}

fn info_for<R: tauri::Runtime>(app: &AppHandle<R>, platform: Platform) -> VcHotkeyInfo {
    let sc = configured_shortcut(app, platform);
    let default = default_for(platform);
    let legacy = legacy_for(platform);
    let enabled = crate::vc::config::vc_enabled_with(app);
    let (registered, error) = {
        let rt = runtime();
        let reg = enabled && rt.registered == Some(sc);
        (reg, rt.error.clone())
    };
    VcHotkeyInfo {
        shortcut: sc.into_string(),
        display: display_for(platform, &sc),
        default_shortcut: default.into_string(),
        default_display: display_for(platform, &default),
        legacy_shortcut: legacy.into_string(),
        legacy_display: display_for(platform, &legacy),
        presets: presets_for(platform),
        is_default: sc == default,
        registered,
        error,
        warnings: warnings_for(platform, &sc),
    }
}

/// 当前热键配置与注册状态（设置页卡片）
pub(crate) fn info<R: tauri::Runtime>(app: &AppHandle<R>) -> VcHotkeyInfo {
    info_for(app, Platform::current())
}

pub(crate) fn is_ptt_shortcut(shortcut: &Shortcut) -> bool {
    runtime().registered.as_ref() == Some(shortcut)
}

fn invalid_arg(value: &str, reason: &str) -> CommandError {
    CommandError::InvalidArgument {
        field: "shortcut".into(),
        value: value.into(),
        reason: reason.into(),
    }
}

fn parse_user_input(platform: Platform, raw: &str) -> CommandResult<Shortcut> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(invalid_arg(raw, "热键不能为空"));
    }
    let sc = Shortcut::from_str(trimmed)
        .map_err(|e| invalid_arg(raw, &format!("无法识别的按键组合：{e}")))?;
    validate_for(platform, &sc).map_err(|reason| invalid_arg(raw, &reason))?;
    Ok(sc)
}

fn set_hotkey_locked<R: tauri::Runtime>(
    app: &AppHandle<R>,
    platform: Platform,
    raw: &str,
) -> CommandResult<VcHotkeyInfo> {
    let sc = parse_user_input(platform, raw)?;
    let current = configured_shortcut(app, platform);
    let auto_collapse = auto_collapse_enabled(app);
    if sc == current {
        if crate::vc::config::vc_enabled_with(app) {
            ensure_registered_inner(app, platform)?;
        }
        return Ok(info_for(app, platform));
    }
    let enabled = crate::vc::config::vc_enabled_with(app);
    let old_registered = runtime().registered;
    let mut registered_now = false;
    if enabled && old_registered != Some(sc) {
        match register_with(app, sc) {
            Ok(true) => registered_now = true,
            Ok(false) => {}
            // 新键注册失败：旧键与配置都不动，错误经命令返回值给设置页内联展示
            Err(detail) => return Err(hotkey_taken_error(platform, sc, detail)),
        }
    }
    if let Err(e) = write_settings(app, sc, auto_collapse) {
        if registered_now {
            if let Err(ue) = unregister_with(app, sc) {
                log::warn!(target: "voice::hotkey", "回滚注销新热键失败：{ue}");
            }
        }
        return Err(e);
    }
    if enabled {
        if let Some(old) = old_registered {
            if old != sc {
                if let Err(detail) = unregister_with(app, old) {
                    if registered_now {
                        if let Err(ue) = unregister_with(app, sc) {
                            log::warn!(target: "voice::hotkey", "回滚注销新热键失败：{ue}");
                        }
                    }
                    if let Err(we) = write_settings(app, old, auto_collapse) {
                        log::warn!(
                            target: "voice::hotkey",
                            "回滚热键配置失败：{}",
                            we.message()
                        );
                    }
                    return Err(CommandError::Internal(format!(
                        "注销原热键失败，已恢复原键位：{detail}"
                    )));
                }
            }
        }
        let mut rt = runtime();
        rt.registered = if registered_now || old_registered == Some(sc) {
            Some(sc)
        } else {
            None
        };
        rt.error = None;
    } else {
        let mut rt = runtime();
        rt.error = None;
        rt.registered.take();
    }
    crate::audit::write_event(
        app,
        crate::audit::AuditLevel::Info,
        "vc.hotkey_change",
        &[
            ("hotkey", display_for(platform, &sc)),
            ("user", crate::ui::os_user()),
        ],
    );
    Ok(info_for(app, platform))
}

/// 修改按住说话热键（事务式）：校验 → 开启态先注册新键（失败保留旧键）→
/// 原子写配置 → 注销旧键（失败回滚配置与新键）。同值幂等且不写审计。
pub(crate) fn set_hotkey_with<R: tauri::Runtime>(
    app: &AppHandle<R>,
    raw: &str,
) -> CommandResult<VcHotkeyInfo> {
    let platform = Platform::current();
    let _guard = op_lock();
    set_hotkey_locked(app, platform, raw)
}

#[tauri::command]
pub async fn vc_hotkey_get<R: tauri::Runtime>(app: AppHandle<R>) -> CommandResult<VcHotkeyInfo> {
    tauri::async_runtime::spawn_blocking(move || Ok(info(&app)))
        .await
        .map_err(|e| CommandError::IoError(format!("读取热键设置任务失败：{e}")))?
}

#[tauri::command]
pub async fn vc_hotkey_set<R: tauri::Runtime>(
    app: AppHandle<R>,
    shortcut: String,
) -> CommandResult<VcHotkeyInfo> {
    tauri::async_runtime::spawn_blocking(move || set_hotkey_with(&app, &shortcut))
        .await
        .map_err(|e| CommandError::IoError(format!("修改热键任务失败：{e}")))?
}

/// 设置「完成后自动收起」：落盘后留审计，功能开启时广播给浮窗；同值幂等不写审计
pub(crate) fn set_auto_collapse_with<R: tauri::Runtime>(
    app: &AppHandle<R>,
    enabled: bool,
) -> CommandResult<bool> {
    let _guard = op_lock();
    let before = auto_collapse_enabled(app);
    if before == enabled {
        return Ok(enabled);
    }
    let raw =
        stored_hotkey_raw(app).unwrap_or_else(|| default_for(Platform::current()).into_string());
    write_settings_raw(app, &raw, enabled)?;
    crate::audit::write_event(
        app,
        crate::audit::AuditLevel::Info,
        "vc.auto_collapse_change",
        &[
            ("enabled", enabled.to_string()),
            ("user", crate::ui::os_user()),
        ],
    );
    if crate::vc::config::vc_enabled_with(app) {
        if let Err(e) = app.emit_to(
            "vc-pill",
            "vc-auto-collapse",
            serde_json::json!({ "enabled": enabled }),
        ) {
            log::warn!(target: "voice::hotkey", "广播自动收起设置失败：{e}");
        }
    }
    Ok(enabled)
}

#[tauri::command]
pub async fn vc_auto_collapse_get<R: tauri::Runtime>(app: AppHandle<R>) -> CommandResult<bool> {
    tauri::async_runtime::spawn_blocking(move || Ok(auto_collapse_enabled(&app)))
        .await
        .map_err(|e| CommandError::IoError(format!("读取自动收起设置任务失败：{e}")))?
}

#[tauri::command]
pub async fn vc_auto_collapse_set<R: tauri::Runtime>(
    app: AppHandle<R>,
    enabled: bool,
) -> CommandResult<bool> {
    tauri::async_runtime::spawn_blocking(move || set_auto_collapse_with(&app, enabled))
        .await
        .map_err(|e| CommandError::IoError(format!("修改自动收起设置任务失败：{e}")))?
}

#[cfg(test)]
mod tests {
    use super::*;

    static TEST_LOCK: Mutex<()> = Mutex::new(());

    fn sc(mods: Modifiers, key: Code) -> Shortcut {
        Shortcut::new(Some(mods), key)
    }

    /// 平台默认与旧三键的规范字符串、展示文案、预设列表
    #[test]
    fn platform_defaults_and_presets_match_design() {
        let mac_default = default_for(Platform::Macos);
        assert_eq!(mac_default.into_string(), "control+KeyV");
        assert_eq!(display_for(Platform::Macos, &mac_default), "⌃V");
        let mac_legacy = legacy_for(Platform::Macos);
        assert_eq!(mac_legacy.into_string(), "control+super+KeyV");
        assert_eq!(display_for(Platform::Macos, &mac_legacy), "⌃⌘V");
        let mac_presets = presets_for(Platform::Macos);
        assert_eq!(
            mac_presets
                .iter()
                .map(|p| p.shortcut.as_str())
                .collect::<Vec<_>>(),
            vec!["control+KeyV", "control+KeyQ", "control+super+KeyV"]
        );
        assert_eq!(mac_presets[1].display, "⌃Q");

        let win_default = default_for(Platform::Windows);
        assert_eq!(win_default.into_string(), "control+KeyQ");
        assert_eq!(display_for(Platform::Windows, &win_default), "Ctrl+Q");
        let win_legacy = legacy_for(Platform::Windows);
        assert_eq!(win_legacy.into_string(), "control+alt+KeyV");
        assert_eq!(display_for(Platform::Windows, &win_legacy), "Ctrl+Alt+V");
        let win_presets = presets_for(Platform::Windows);
        assert_eq!(
            win_presets
                .iter()
                .map(|p| p.shortcut.as_str())
                .collect::<Vec<_>>(),
            vec!["control+KeyQ", "control+alt+KeyV"]
        );

        let other_default = default_for(Platform::Other);
        assert_eq!(other_default.into_string(), "control+alt+KeyV");
        assert_eq!(
            presets_for(Platform::Other)
                .iter()
                .map(|p| p.shortcut.as_str())
                .collect::<Vec<_>>(),
            vec!["control+alt+KeyV"]
        );
    }

    /// 配置字符串往返：into_string → from_str 保持 modifiers / key / id 一致
    #[test]
    fn shortcut_string_round_trips() {
        for platform in [Platform::Macos, Platform::Windows, Platform::Other] {
            for shortcut in [
                default_for(platform),
                legacy_for(platform),
                sc(Modifiers::CONTROL, Code::KeyQ),
                sc(Modifiers::CONTROL, Code::Backquote),
                sc(Modifiers::ALT, Code::F5),
                sc(Modifiers::CONTROL, Code::Digit7),
                sc(Modifiers::ALT, Code::Space),
            ] {
                let text = shortcut.into_string();
                let parsed = Shortcut::from_str(&text).expect("规范字符串必须可解析");
                assert_eq!(parsed, shortcut, "{text} 往返不一致");
            }
        }
    }

    /// 展示文案覆盖字母、数字、F 键、标点与空格
    #[test]
    fn display_labels_cover_keys_and_modifiers() {
        assert_eq!(
            display_for(Platform::Macos, &sc(Modifiers::CONTROL, Code::KeyQ)),
            "⌃Q"
        );
        assert_eq!(
            display_for(Platform::Macos, &sc(Modifiers::ALT, Code::Quote)),
            "⌥'"
        );
        assert_eq!(
            display_for(Platform::Windows, &sc(Modifiers::CONTROL, Code::F12)),
            "Ctrl+F12"
        );
        assert_eq!(
            display_for(Platform::Windows, &sc(Modifiers::CONTROL, Code::Digit0)),
            "Ctrl+0"
        );
        assert_eq!(
            display_for(
                Platform::Windows,
                &sc(Modifiers::CONTROL, Code::BracketLeft)
            ),
            "Ctrl+["
        );
        assert_eq!(
            display_for(Platform::Windows, &sc(Modifiers::CONTROL, Code::Space)),
            "Ctrl+Space"
        );
    }

    #[test]
    fn valid_two_key_combinations_pass() {
        assert!(validate_for(Platform::Macos, &sc(Modifiers::CONTROL, Code::KeyV)).is_ok());
        assert!(validate_for(Platform::Macos, &sc(Modifiers::CONTROL, Code::KeyQ)).is_ok());
        assert!(validate_for(Platform::Windows, &sc(Modifiers::CONTROL, Code::KeyQ)).is_ok());
        assert!(validate_for(Platform::Windows, &sc(Modifiers::CONTROL, Code::KeyD)).is_ok());
        assert!(validate_for(Platform::Windows, &sc(Modifiers::CONTROL, Code::Digit1)).is_ok());
        assert!(validate_for(Platform::Windows, &sc(Modifiers::CONTROL, Code::Slash)).is_ok());
        // 各平台旧三键作为兼容预设放行
        assert!(validate_for(Platform::Macos, &legacy_for(Platform::Macos)).is_ok());
        assert!(validate_for(Platform::Windows, &legacy_for(Platform::Windows)).is_ok());
        assert!(validate_for(Platform::Other, &legacy_for(Platform::Other)).is_ok());
    }

    #[test]
    fn invalid_shapes_are_rejected() {
        // 无修饰单键
        assert!(validate_for(Platform::Macos, &Shortcut::new(None, Code::KeyQ)).is_err());
        // 仅 Shift（抄大写字母 / 符号输入）
        assert!(validate_for(Platform::Macos, &sc(Modifiers::SHIFT, Code::KeyQ)).is_err());
        assert!(validate_for(
            Platform::Windows,
            &sc(Modifiers::SHIFT | Modifiers::CONTROL, Code::KeyQ)
        )
        .is_err());
        // 两个非 Shift 修饰键（除旧三键外）
        assert!(validate_for(
            Platform::Windows,
            &sc(Modifiers::CONTROL | Modifiers::ALT, Code::KeyQ)
        )
        .is_err());
        assert!(validate_for(
            Platform::Macos,
            &sc(Modifiers::CONTROL | Modifiers::SUPER, Code::KeyQ)
        )
        .is_err());
        // 跨平台旧三键不放行
        assert!(validate_for(Platform::Macos, &legacy_for(Platform::Windows)).is_err());
        assert!(validate_for(Platform::Windows, &legacy_for(Platform::Macos)).is_err());
        // 控制键不做主键
        for key in [
            Code::Tab,
            Code::Escape,
            Code::Enter,
            Code::Backspace,
            Code::ArrowUp,
        ] {
            assert!(
                validate_for(Platform::Windows, &sc(Modifiers::CONTROL, key)).is_err(),
                "{key:?} 不应被接受"
            );
        }
        // 与 W/N/T 固定热键冲突
        for code in [Code::KeyW, Code::KeyN, Code::KeyT] {
            let app_sc = crate::startup::app_shortcut(code);
            assert!(conflicts_with_app_hotkeys(&app_sc));
            assert!(validate_for(Platform::current(), &app_sc).is_err());
        }
        assert!(!conflicts_with_app_hotkeys(&sc(
            Modifiers::CONTROL,
            Code::KeyQ
        )));
    }

    #[test]
    fn system_reserved_shortcuts_are_rejected() {
        // macOS：任何 ⌘ 单键组合与 Control 文本编辑键
        assert!(validate_for(Platform::Macos, &sc(Modifiers::SUPER, Code::KeyV)).is_err());
        assert!(validate_for(Platform::Macos, &sc(Modifiers::SUPER, Code::Space)).is_err());
        for key in [Code::KeyA, Code::KeyE, Code::KeyK, Code::KeyY] {
            assert!(
                validate_for(Platform::Macos, &sc(Modifiers::CONTROL, key)).is_err(),
                "⌃{key:?} 是 macOS 文本编辑键"
            );
        }
        // 通用：Ctrl+Space 切换输入法 / 输入源
        assert!(validate_for(Platform::Macos, &sc(Modifiers::CONTROL, Code::Space)).is_err());
        assert!(validate_for(Platform::Windows, &sc(Modifiers::CONTROL, Code::Space)).is_err());
        // Windows：Win / Alt 助记键 / 粘贴与文本编辑
        assert!(validate_for(Platform::Windows, &sc(Modifiers::SUPER, Code::KeyQ)).is_err());
        assert!(validate_for(Platform::Windows, &sc(Modifiers::ALT, Code::KeyF)).is_err());
        assert!(validate_for(Platform::Windows, &sc(Modifiers::ALT, Code::Space)).is_err());
        for key in [
            Code::KeyV,
            Code::KeyC,
            Code::KeyX,
            Code::KeyA,
            Code::KeyZ,
            Code::KeyY,
        ] {
            assert!(
                validate_for(Platform::Windows, &sc(Modifiers::CONTROL, key)).is_err(),
                "Ctrl+{key:?} 是通用文本编辑 / 剪贴板键"
            );
        }
    }

    #[test]
    fn application_shortcut_warnings_are_soft() {
        let mac_v = warnings_for(Platform::Macos, &sc(Modifiers::CONTROL, Code::KeyV));
        assert!(mac_v.iter().any(|w| w.contains("终端")));
        let mac_alt_letter = warnings_for(Platform::Macos, &sc(Modifiers::ALT, Code::KeyF));
        assert!(mac_alt_letter.iter().any(|w| w.contains("特殊字符")));
        let win_q = warnings_for(Platform::Windows, &sc(Modifiers::CONTROL, Code::KeyQ));
        assert!(win_q.iter().any(|w| w.contains("退出")));
        let win_d = warnings_for(Platform::Windows, &sc(Modifiers::CONTROL, Code::KeyD));
        assert!(win_d.is_empty());
    }

    #[test]
    fn stored_config_parses_and_falls_back_on_bad_input() {
        let ok = r#"{"version":1,"hotkey":"control+KeyQ"}"#;
        assert_eq!(
            parse_stored(ok, Platform::Macos),
            Some(sc(Modifiers::CONTROL, Code::KeyQ))
        );
        // 非法 JSON / 未知键 / 不合法组合 / 缺字段都回落 None
        assert!(parse_stored("{oops", Platform::Macos).is_none());
        assert!(parse_stored(
            r#"{"version":1,"hotkey":"control+NotAKey"}"#,
            Platform::Macos
        )
        .is_none());
        assert!(
            parse_stored(r#"{"version":1,"hotkey":"control+KeyV"}"#, Platform::Macos).is_some()
        );
        assert!(
            parse_stored(r#"{"version":1,"hotkey":"super+KeyQ"}"#, Platform::Macos).is_none(),
            "被系统保留的组合应按非法配置回落默认"
        );
        assert!(parse_stored(r#"{"hotkey":"control+KeyQ"}"#, Platform::Macos).is_none());
    }

    #[test]
    fn settings_file_round_trips_on_mock_app() {
        let _g = TEST_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        let app = tauri::test::mock_app();
        let handle = app.handle().clone();
        let path = settings_path(&handle);
        let _ = std::fs::remove_file(&path);
        let flag = crate::paths::flags_dir(&handle).join("vc-enabled.flag");
        let _ = std::fs::remove_file(&flag);

        let platform = Platform::current();
        let before = info_for(&handle, platform);
        assert_eq!(before.shortcut, default_for(platform).into_string());
        assert!(before.is_default);
        assert!(!before.registered, "功能关闭时不注册");
        assert!(!before.presets.is_empty());

        // 功能关闭时改键只落配置，不发审计
        let log_path = crate::db::data_dir(&handle).join("bot.log");
        let before_audit = std::fs::read_to_string(&log_path)
            .unwrap_or_default()
            .matches("vc.hotkey_change")
            .count();
        let alt = if platform == Platform::Macos {
            "control+KeyQ"
        } else {
            "control+KeyD"
        };
        let updated = set_hotkey_with(&handle, alt).expect("关闭态改键应成功");
        assert!(!updated.is_default);
        assert_eq!(updated.shortcut, alt);
        let saved = std::fs::read_to_string(&path).expect("必须写配置文件");
        assert!(saved.contains("control+KeyQ") || saved.contains("control+KeyD"));
        assert_eq!(
            std::fs::read_to_string(&log_path)
                .unwrap_or_default()
                .matches("vc.hotkey_change")
                .count(),
            before_audit + 1,
            "改键必须写一条审计"
        );

        // 同值幂等：不重复写审计
        let again = set_hotkey_with(&handle, alt).expect("同值幂等成功");
        assert_eq!(again.shortcut, alt);
        assert_eq!(
            std::fs::read_to_string(&log_path)
                .unwrap_or_default()
                .matches("vc.hotkey_change")
                .count(),
            before_audit + 1
        );

        // 非法组合：InvalidArgument 且配置不变
        let err = set_hotkey_with(&handle, "shift+KeyQ").expect_err("Shift 组合必须被拒");
        assert_eq!(err.code(), crate::error::CommandErrorCode::InvalidArgument);
        assert_eq!(
            configured_shortcut(&handle, platform).into_string(),
            alt,
            "被拒后配置保持不变"
        );

        // 恢复默认
        let restored =
            set_hotkey_with(&handle, &default_for(platform).into_string()).expect("恢复默认应成功");
        assert!(restored.is_default);

        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(&flag);
    }

    #[test]
    fn vc_hotkey_commands_are_registered() {
        let src = include_str!("../startup/commands.rs");
        assert!(src.contains("crate::voice::hotkey::vc_hotkey_get"));
        assert!(src.contains("crate::voice::hotkey::vc_hotkey_set"));
        assert!(src.contains("crate::voice::hotkey::vc_auto_collapse_get"));
        assert!(src.contains("crate::voice::hotkey::vc_auto_collapse_set"));
    }

    /// 自动收起开关：默认关、旧配置兼容、落盘保留热键、同值幂等、改键不丢、翻转留审计
    #[test]
    fn auto_collapse_defaults_off_persists_and_keeps_hotkey() {
        let _g = TEST_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        let app = tauri::test::mock_app();
        let handle = app.handle().clone();
        let path = settings_path(&handle);
        std::fs::create_dir_all(path.parent().expect("配置目录")).expect("创建配置目录");
        let _ = std::fs::remove_file(&path);
        let flag = crate::paths::flags_dir(&handle).join("vc-enabled.flag");
        let _ = std::fs::remove_file(&flag);

        assert!(!auto_collapse_enabled(&handle), "默认关闭");
        // 旧版配置（无 autoCollapse 字段）按关闭解析；损坏配置也按关闭
        std::fs::write(&path, r#"{"version":1,"hotkey":"control+KeyQ"}"#).expect("写旧配置");
        assert!(!auto_collapse_enabled(&handle), "旧配置缺字段按关闭");
        std::fs::write(&path, "{oops").expect("写坏配置");
        assert!(!auto_collapse_enabled(&handle), "损坏配置按关闭");
        // 恢复一份合法旧配置，验证开启自动收起不会改写原热键
        std::fs::write(&path, r#"{"version":1,"hotkey":"control+KeyQ"}"#).expect("写旧配置");

        let log_path = crate::db::data_dir(&handle).join("bot.log");
        let audit_count = || {
            std::fs::read_to_string(&log_path)
                .unwrap_or_default()
                .matches("vc.auto_collapse_change")
                .count()
        };
        let before = audit_count();

        // 从旧配置开启：保留原热键并落盘 autoCollapse=true
        assert!(set_auto_collapse_with(&handle, true).expect("开启自动收起"));
        assert!(auto_collapse_enabled(&handle));
        let saved = std::fs::read_to_string(&path).expect("配置必须落盘");
        let parsed: serde_json::Value = serde_json::from_str(&saved).expect("合法 JSON");
        assert_eq!(parsed["autoCollapse"], true);
        assert_eq!(parsed["hotkey"], "control+KeyQ", "不得丢失热键配置");
        assert_eq!(audit_count(), before + 1, "翻转必须留一条审计");

        // 同值幂等：不重复写审计
        assert!(set_auto_collapse_with(&handle, true).expect("同值幂等"));
        assert_eq!(audit_count(), before + 1, "同值重复写不算变更");

        // 改热键保留自动收起开关
        let alt = if Platform::current() == Platform::Macos {
            "control+KeyJ"
        } else {
            "control+KeyD"
        };
        set_hotkey_with(&handle, alt).expect("改键应成功");
        assert!(auto_collapse_enabled(&handle), "改热键不得重置自动收起");
        let saved = std::fs::read_to_string(&path).expect("配置必须落盘");
        assert!(saved.contains("\"autoCollapse\": true"));

        // 关闭再留一条审计
        assert!(!set_auto_collapse_with(&handle, false).expect("关闭自动收起"));
        assert!(!auto_collapse_enabled(&handle));
        assert_eq!(audit_count(), before + 2, "关闭必须留一条审计");

        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(&flag);
    }

    /// 配置损坏（热键字符串无法识别）时切换自动收起不得静默重置热键为默认
    #[test]
    fn auto_collapse_toggle_preserves_unparseable_hotkey() {
        let _g = TEST_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        let app = tauri::test::mock_app();
        let handle = app.handle().clone();
        let path = settings_path(&handle);
        std::fs::create_dir_all(path.parent().expect("配置目录")).expect("创建配置目录");
        let _ = std::fs::remove_file(&path);
        let flag = crate::paths::flags_dir(&handle).join("vc-enabled.flag");
        let _ = std::fs::remove_file(&flag);

        let broken = r#"{"version":1,"hotkey":"no-such-modifier+KeyZ","autoCollapse":false}"#;
        std::fs::write(&path, broken).expect("写损坏热键配置");
        assert!(
            parse_stored(broken, Platform::current()).is_none(),
            "用例热键必须确实无法识别"
        );

        assert!(set_auto_collapse_with(&handle, true).expect("开启自动收起"));
        let saved = std::fs::read_to_string(&path).expect("配置必须落盘");
        let parsed: serde_json::Value = serde_json::from_str(&saved).expect("合法 JSON");
        assert_eq!(
            parsed["hotkey"], "no-such-modifier+KeyZ",
            "损坏热键字符串必须原样保留，不得被默认键位覆写"
        );
        assert_eq!(parsed["autoCollapse"], true);
        assert_eq!(
            configured_shortcut(&handle, Platform::current()),
            default_for(Platform::current()),
            "运行期仍按默认键位回落，不因坏配置卡死"
        );

        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(&flag);
    }

    /// 开关路径顺序：开启先注册热键再写 flag；关闭删 flag 后注销热键
    #[test]
    fn enable_path_registers_before_flag_and_disable_unregisters() {
        let src = include_str!("../vc/config.rs");
        let body = src
            .split("pub(crate) fn vc_set_enabled_with")
            .nth(1)
            .and_then(|s| s.split("\n}\n").next())
            .expect("vc_set_enabled_with 必须存在");
        let reg = body
            .find("hotkey::ensure_registered_locked")
            .expect("开启前必须注册热键");
        let write = body.find("write_flag_file").expect("必须写开关 flag");
        assert!(reg < write, "必须先注册热键成功再写 flag");
        assert!(
            body.contains("hotkey::unregister_current_locked"),
            "关闭必须注销热键"
        );
        assert!(
            body.contains("hotkey::op_lock()"),
            "开关与设置页改热键共用 op_lock，不得并发交错"
        );
    }

    /// 事件分发改按当前注册的 PTT 快捷键判断，不再硬编码 KeyV
    #[test]
    fn lib_dispatches_ptt_by_registered_shortcut() {
        let src = include_str!("../lib.rs");
        assert!(
            src.contains("is_ptt_shortcut"),
            "lib.rs 必须按当前 PTT 快捷键分发"
        );
        assert!(
            !src.contains("shortcut.key == Code::KeyV"),
            "lib.rs 不得再硬编码 KeyV"
        );
    }
}
