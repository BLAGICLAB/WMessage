//! 电脑辅助 Tier1 工具：reveal_path / open_url / open_app / clipboard_write /
//! copy_file_to_clipboard / screenshot。
//!
//! 定位：只「看」与「打开」+ 把东西递到用户手上——**不做鼠标键盘注入**。
//! 鼠标键盘 / UI 树读取是另一套能力，放在 `bot_ui.rs` + `ui/`（独立总开关，
//! 默认关闭，见 ui::ui_enabled）；本模块只保留无副作用的看/开/递。
//!
//! 安全边界（对齐官方 best practice）：
//! - reveal_path 走 `bot_fs::resolve_with_perm`，与读文件同一白名单闸；
//! - open_url 复用 `bot_web::check_public_url` 公网闸（拒绝本机/内网/保留地址，
//!   仅 http/https）；截图落 AI_Gen_Files（产物目录纪律，模型可见可 ocr）；
//! - clipboard_write 限长（防把整份文档灌进剪贴板被别的应用粘贴出去）；
//! - copy_file_to_clipboard 同样走读闸（剪贴板内容的敏感度不高于读文件本身），
//!   平台实现复用 `platform::copy_file`（前端「复制文件 + 任务标题」同一套代码）；
//! - 截图依赖系统屏幕录制权限（macOS 未授权时出壁纸/黑图，工具描述与 README 明示）；
//! - 同步平台调用全部 spawn_blocking，不占 async worker。

use tauri::AppHandle;

use crate::bot::registry::ToolResult;

/// clipboard_write 文本长度上限（字符）
const CLIPBOARD_MAX_CHARS: usize = 100_000;

// reveal_path

/// 在访达/资源管理器中定位文件（不打开文件本身）。白名单闸与读文件一致。
pub async fn tool_reveal_path(
    app: &AppHandle,
    args: &str,
    interactive: bool,
    session_id: Option<&str>,
) -> ToolResult {
    let v = crate::bot::parse_args(args);
    let Some(path) = v["path"].as_str().map(|s| s.trim().to_string()) else {
        return ToolResult::denied("reveal_path 缺少 path 参数");
    };
    if path.is_empty() {
        return ToolResult::denied("reveal_path 的 path 不能为空");
    }
    let canonical =
        match crate::bot_fs::resolve_with_perm(app, "reveal_path", &path, interactive, session_id)
            .await
        {
            Ok(p) => p,
            Err(e) => return ToolResult::denied(e),
        };
    use tauri_plugin_opener::OpenerExt;
    let shown = canonical.display().to_string();
    match app.opener().reveal_item_in_dir(&canonical) {
        Ok(()) => {
            crate::bot::audit_log(
                app,
                &format!(
                    "desktop.reveal | {}",
                    crate::bot::truncate_for_log(&shown, 200)
                ),
            );
            ToolResult::ok(format!("已在系统文件管理器中定位：{shown}"), Vec::new())
        }
        Err(e) => ToolResult::error(format!("定位失败：{e}"), Vec::new()),
    }
}

// open_url

/// open_url 准入门失败怎么落地成工具结果（纯函数，供测试钉住）。
///
/// 策略拒绝 = 换个地址也没用（Denied → 审计 WARN，预期内控制流）；
/// DNS 解析失败 = 网络故障（Error → 审计 ERROR）。两者混成一个 denied 会把
/// 真实故障降级成「换个 url 重试」，模型会在同一条死路上反复试。
fn open_url_gate_result(err: &crate::bot_web::UrlGateError) -> ToolResult {
    match err {
        crate::bot_web::UrlGateError::Denied { reason } => ToolResult::denied(reason.clone()),
        crate::bot_web::UrlGateError::Unresolved { reason } => {
            ToolResult::error(format!("打开失败：{reason}"), Vec::new())
        }
    }
}

/// 用系统默认浏览器打开网页。URL 准入门与 fetch_text 同一公网闸
/// （仅 http/https；DNS 解析后拒绝本机/内网/保留地址）。
/// 后台执行（无人值守）一律拒：窗口弹出来没人看，链接查询串还可能把数据
/// 带出去且不可见——「给用户看」的动作没有用户在场就没有意义。
pub async fn tool_open_url(app: &AppHandle, args: &str, interactive: bool) -> ToolResult {
    if !interactive {
        return ToolResult::denied(
            "后台执行不打开浏览器（无人值守时窗口没人看，链接查询串也可能带出数据）；请在用户在场时使用",
        );
    }
    let v = crate::bot::parse_args(args);
    let Some(u) = v["url"].as_str().map(|s| s.trim().to_string()) else {
        return ToolResult::denied("open_url 缺少 url 参数");
    };
    if u.is_empty() {
        return ToolResult::denied("open_url 的 url 不能为空");
    }
    if let Err(e) = crate::bot::check_len(&u, crate::bot::MAX_KEYWORD, "网址") {
        return ToolResult::denied(e);
    }
    let url = match crate::bot_web::ensure_public_http_url(&u).await {
        Ok(url) => url,
        Err(e) => return open_url_gate_result(&e),
    };
    use tauri_plugin_opener::OpenerExt;
    let shown = url.as_str().to_string();
    match app.opener().open_url(&shown, None::<&str>) {
        Ok(()) => {
            crate::bot::audit_log(
                app,
                &format!(
                    "desktop.open_url | {}",
                    crate::bot::escape_for_log(&shown, 200)
                ),
            );
            ToolResult::ok(format!("已在默认浏览器打开：{shown}"), Vec::new())
        }
        Err(e) => ToolResult::error(format!("打开失败：{e}"), Vec::new()),
    }
}

// open_app

/// open_app 应用名长度上限（字符）
const APP_NAME_MAX_CHARS: usize = 80;

/// 校验并归一化应用名（纯函数，可测）：只接受应用显示名，不接受路径、通配符
/// 或命令行选项式输入——应用名要交给平台目录扫描 / Spotlight 查询。
fn normalize_app_name(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("应用名不能为空".into());
    }
    if trimmed.chars().count() > APP_NAME_MAX_CHARS {
        return Err(format!("应用名过长（上限 {APP_NAME_MAX_CHARS} 字符）"));
    }
    if trimmed.starts_with('-') {
        return Err("应用名不能以 - 开头".into());
    }
    if trimmed.contains('/') || trimmed.contains('\\') || trimmed.contains("..") {
        return Err("open_app 只接受应用显示名，不接受文件路径".into());
    }
    if trimmed
        .chars()
        .any(|c| c.is_control() || matches!(c, '"' | '*' | '?' | '|' | '<' | '>' | ';' | '$' | '`'))
    {
        return Err("应用名包含非法字符".into());
    }
    let lower = trimmed.to_ascii_lowercase();
    let stripped = [".app", ".exe", ".lnk"]
        .iter()
        .find(|suf| lower.ends_with(**suf) && lower.len() > suf.len())
        .map(|suf| &trimmed[..trimmed.len() - suf.len()])
        .unwrap_or(trimmed);
    Ok(stripped.trim().to_string())
}

/// 标准应用目录里按文件名主干（大小写不敏感）找 `<name><suffix>`（纯函数，可测）
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn find_app_in_dirs(
    name: &str,
    dirs: &[std::path::PathBuf],
    suffix: &str,
) -> Option<std::path::PathBuf> {
    let want = name.to_lowercase();
    for dir in dirs {
        let Ok(entries) = std::fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(file_name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            let lower = file_name.to_lowercase();
            if !lower.ends_with(suffix) || lower.len() <= suffix.len() {
                continue;
            }
            let stem = &file_name[..file_name.len() - suffix.len()];
            if stem.to_lowercase() == want {
                return Some(path);
            }
        }
    }
    None
}

/// 按应用显示名解析出可启动的应用路径
#[cfg(target_os = "macos")]
fn resolve_app_path(name: &str) -> Result<std::path::PathBuf, String> {
    let mut dirs = vec![
        std::path::PathBuf::from("/Applications"),
        std::path::PathBuf::from("/System/Applications"),
        std::path::PathBuf::from("/System/Applications/Utilities"),
        std::path::PathBuf::from("/Applications/Utilities"),
    ];
    if let Some(home) = std::env::var_os("HOME") {
        dirs.push(std::path::PathBuf::from(home).join("Applications"));
    }
    if let Some(p) = find_app_in_dirs(name, &dirs, ".app") {
        return Ok(p);
    }
    // 中文 macOS 的本地化显示名（日历 / 备忘录 / Safari浏览器）与 bundle 文件名
    // 不同，交给 Spotlight 索引按 DisplayName / FSName 查（不触发 Automation 授权）
    let escaped = name.replace('\\', "\\\\").replace('"', "\\\"");
    let query = format!(
        r#"kMDItemContentType == "com.apple.application-bundle" && (kMDItemDisplayName == "{escaped}" || kMDItemFSName == "{escaped}.app"c)"#
    );
    if let Ok(out) = std::process::Command::new("/usr/bin/mdfind")
        .arg(&query)
        .output()
    {
        if out.status.success() {
            let text = String::from_utf8_lossy(&out.stdout);
            for line in text.lines() {
                let path = std::path::PathBuf::from(line.trim());
                if path
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("app"))
                    && path.is_dir()
                {
                    return Ok(path);
                }
            }
        } else {
            log::debug!(
                target: "bot_desktop",
                "mdfind 查询应用失败：{}",
                String::from_utf8_lossy(&out.stderr).trim()
            );
        }
    }
    Err(format!(
        "未找到应用「{name}」。请确认应用已安装，且名称是系统显示的应用名（如 日历、备忘录、Safari、Google Chrome）；已打开的窗口可用 list_windows 查找并 activate_window 切换"
    ))
}

/// 在开始菜单目录树里按快捷方式名（大小写不敏感）找应用快捷方式（Windows）
#[cfg(windows)]
fn find_windows_shortcut(name: &str, dirs: &[std::path::PathBuf]) -> Option<std::path::PathBuf> {
    let want = name.to_lowercase();
    let mut stack: Vec<(std::path::PathBuf, usize)> =
        dirs.iter().map(|d| (d.clone(), 0usize)).collect();
    let mut visited = 0usize;
    while let Some((dir, depth)) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            visited += 1;
            if visited > 4000 {
                return None;
            }
            let path = entry.path();
            if path.is_dir() {
                if depth < 4 {
                    stack.push((path, depth + 1));
                }
                continue;
            }
            let Some(file_name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            let lower = file_name.to_lowercase();
            let stem = lower
                .strip_suffix(".lnk")
                .or_else(|| lower.strip_suffix(".url"));
            if stem == Some(want.as_str()) {
                return Some(path);
            }
        }
    }
    None
}

/// 按应用显示名解析出可启动的应用路径（Windows：开始菜单快捷方式 → PATH → 常见安装根）
#[cfg(windows)]
fn resolve_app_path(name: &str) -> Result<std::path::PathBuf, String> {
    let mut dirs = Vec::new();
    if let Some(appdata) = std::env::var_os("APPDATA") {
        dirs.push(
            std::path::PathBuf::from(appdata).join("Microsoft\\Windows\\Start Menu\\Programs"),
        );
    }
    if let Some(programdata) = std::env::var_os("ProgramData") {
        dirs.push(
            std::path::PathBuf::from(programdata).join("Microsoft\\Windows\\Start Menu\\Programs"),
        );
    }
    if let Some(p) = find_windows_shortcut(name, &dirs) {
        return Ok(p);
    }
    if let Some(paths) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&paths) {
            let cand = dir.join(format!("{name}.exe"));
            if cand.is_file() {
                return Ok(cand);
            }
        }
    }
    for var in ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"] {
        if let Some(root) = std::env::var_os(var) {
            let cand = std::path::PathBuf::from(root).join(format!("{name}.exe"));
            if cand.is_file() {
                return Ok(cand);
            }
        }
    }
    Err(format!(
        "未找到应用「{name}」。请确认应用已安装，且名称是开始菜单里显示的应用名；已打开的窗口可用 list_windows 查找并 activate_window 切换"
    ))
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn resolve_app_path(_name: &str) -> Result<std::path::PathBuf, String> {
    Err("当前平台不支持 open_app".into())
}

/// 打开桌面应用：按系统显示的应用名解析安装位置后交给系统启动。
///
/// 与 open_url 同口径：后台执行（无人值守）不打开——窗口弹出来没人看。
/// 语音会话里额外过遮蔽名单（名单内应用不代为打开，解析出的实际应用名再查一次）。
pub async fn tool_open_app(
    app: &AppHandle,
    args: &str,
    interactive: bool,
    session_id: Option<&str>,
) -> ToolResult {
    if !interactive {
        return ToolResult::denied(
            "后台执行不打开应用（无人值守时窗口没人看）；请在用户在场时使用",
        );
    }
    let v = crate::bot::parse_args(args);
    let Some(raw) = v["app"].as_str() else {
        return ToolResult::denied("open_app 缺少 app 参数（应用显示名）");
    };
    let name = match normalize_app_name(raw) {
        Ok(n) => n,
        Err(e) => return ToolResult::denied(format!("open_app 的 app 不合法：{e}")),
    };
    let is_vc = crate::vc::is_vc_session(session_id);
    if is_vc {
        if let Err(msg) = crate::vc::blocklist::gate_app_with(app, &name) {
            return ToolResult::denied(msg);
        }
    }
    let resolve_name = name.clone();
    let resolved =
        tauri::async_runtime::spawn_blocking(move || resolve_app_path(&resolve_name)).await;
    let path = match resolved {
        Ok(Ok(p)) => p,
        Ok(Err(e)) => return ToolResult::denied(e),
        Err(e) => return ToolResult::error(format!("查找应用线程异常：{e}"), Vec::new()),
    };
    let real_name = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(name.as_str())
        .to_string();
    if is_vc && real_name != name {
        if let Err(msg) = crate::vc::blocklist::gate_app_with(app, &real_name) {
            return ToolResult::denied(msg);
        }
    }
    use tauri_plugin_opener::OpenerExt;
    let shown = path.display().to_string();
    match app.opener().open_path(shown.clone(), None::<&str>) {
        Ok(()) => {
            crate::bot::audit_log(
                app,
                &format!(
                    "desktop.open_app | {} | {}",
                    crate::bot::escape_for_log(&name, 80),
                    crate::bot::escape_for_log(&shown, 200)
                ),
            );
            ToolResult::ok(
                format!(
                    "已打开应用「{name}」。需要操作窗口时先 list_windows 找到它的窗口，再 activate_window / ui_inspect。"
                ),
                Vec::new(),
            )
        }
        Err(e) => ToolResult::error(format!("打开应用失败：{e}"), Vec::new()),
    }
}

// clipboard_write

/// 剪贴板文本校验（纯函数，可测）：空串拒绝、超限拒绝（截断会静默丢内容，
/// 不如让模型自己分段复制）
fn validate_clip_text(text: &str) -> Result<String, String> {
    let t = text.trim_end_matches('\n');
    if t.trim().is_empty() {
        return Err("剪贴板内容不能为空".into());
    }
    let n = t.chars().count();
    if n > CLIPBOARD_MAX_CHARS {
        return Err(format!(
            "内容 {n} 字符超过剪贴板上限 {CLIPBOARD_MAX_CHARS}，请分段复制"
        ));
    }
    Ok(t.to_string())
}

/// 把文本写入系统剪贴板（官方 clipboard-manager 插件；写入会覆盖剪贴板原内容）
pub async fn tool_clipboard_write(app: &AppHandle, args: &str) -> ToolResult {
    let v = crate::bot::parse_args(args);
    let Some(text) = v["text"].as_str() else {
        return ToolResult::denied("clipboard_write 缺少 text 参数");
    };
    let text = match validate_clip_text(text) {
        Ok(t) => t,
        Err(e) => return ToolResult::denied(e),
    };
    let n = text.chars().count();
    // 模块约定「同步平台调用全部 spawn_blocking」：剪贴板写入触系统 pasteboard
    // （macOS 走 IPC），粘贴板慢/卡时不占 async worker——与截图路径同策略
    let app2 = app.clone();
    let written = tauri::async_runtime::spawn_blocking(move || {
        use tauri_plugin_clipboard_manager::ClipboardExt;
        app2.clipboard().write_text(text)
    })
    .await;
    match written {
        Ok(Ok(())) => {
            crate::bot::audit_log(app, &format!("desktop.clipboard_write | {} chars", n));
            ToolResult::ok(
                format!("已复制到剪贴板（{n} 字符），可直接粘贴"),
                Vec::new(),
            )
        }
        Ok(Err(e)) => ToolResult::error(format!("写入剪贴板失败：{e}"), Vec::new()),
        Err(e) => ToolResult::error(format!("失败：剪贴板线程异常：{e}"), Vec::new()),
    }
}

// copy_file_to_clipboard

/// 一次放进剪贴板的文件数上限：再多用户自己都点不清
const MAX_CLIP_FILES: usize = 20;

/// 从工具参数里取出待复制的路径（`path` 单个 / `paths` 多个，二者可只给其一）。
///
/// 纯函数，可测：去重保序、剔空串。返回空 Vec 表示参数没给路径。
fn collect_clip_paths(v: &serde_json::Value) -> Vec<String> {
    let mut raw: Vec<String> = Vec::new();
    if let Some(arr) = v["paths"].as_array() {
        for it in arr {
            if let Some(s) = it.as_str() {
                let t = s.trim().to_string();
                if !t.is_empty() {
                    raw.push(t);
                }
            }
        }
    }
    if let Some(s) = v["path"].as_str() {
        let t = s.trim().to_string();
        if !t.is_empty() {
            raw.push(t);
        }
    }
    // 去重保序：同一文件列两次只放一份（剪贴板里出现两份同一个文件没意义）
    let mut uniq: Vec<String> = Vec::new();
    for p in raw {
        if !uniq.contains(&p) {
            uniq.push(p);
        }
    }
    uniq
}

/// 成功审计行（纯函数，单测锚点）：路径拼进 free-form 审计行前过 escape_for_log
/// ——路径来自文件系统，换行/管道符不得伪造或撕裂审计行（与 open_url /
/// reveal_path 的成功审计行同惯例）
fn clip_audit_line(n: usize, shown: &str) -> String {
    format!(
        "desktop.copy_file_to_clipboard | {n} 个文件 | {}",
        crate::bot::escape_for_log(shown, 200)
    )
}

/// 把本地文件放进系统剪贴板：用户在任意应用里按 Cmd/Ctrl+V 就能把这个文件粘出去
/// （发微信 / 飞书附件的最短路径——机器人放好，用户自己粘）。
///
/// 路径走读闸（`bot_fs::resolve_with_perm`）：剪贴板内容的敏感度不高于读文件本身，
/// 故与读文件同一白名单；白名单外弹授权窗。平台实现复用 `platform::copy_file`
/// （前端「复制文件 + 任务标题」同一套 NSPasteboard / CF_HDROP 代码）。
pub async fn tool_copy_file_to_clipboard(
    app: &AppHandle,
    args: &str,
    interactive: bool,
    session_id: Option<&str>,
) -> ToolResult {
    let v = crate::bot::parse_args(args);
    let raw = collect_clip_paths(&v);
    if raw.is_empty() {
        return ToolResult::denied(
            "copy_file_to_clipboard 缺少 path 参数（要复制多个文件用 paths 数组）",
        );
    }
    if raw.len() > MAX_CLIP_FILES {
        return ToolResult::denied(format!(
            "一次最多复制 {MAX_CLIP_FILES} 个文件（收到 {} 个），请分批复制",
            raw.len()
        ));
    }
    // 逐个过读闸：读白名单 = Desktop / Downloads / Documents + AI_Gen_Files +
    // 任务卡绑定目录 + 用户配置的 allowedDirs；白名单外按权限模式处理
    let mut resolved: Vec<String> = Vec::new();
    for p in &raw {
        match crate::bot_fs::resolve_with_perm(
            app,
            "copy_file_to_clipboard",
            p,
            interactive,
            session_id,
        )
        .await
        {
            Ok(c) => resolved.push(c.display().to_string()),
            Err(e) => return ToolResult::denied(e),
        }
    }
    // 文本类粘贴的载荷：文件名（多个用、分隔）
    let title = resolved
        .iter()
        .map(|p| {
            std::path::Path::new(p)
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| p.clone())
        })
        .collect::<Vec<_>>()
        .join("、");
    let shown = resolved.join("、");
    let n = resolved.len();
    // 模块约定「同步平台调用全部 spawn_blocking」：剪贴板写入走系统 IPC
    // （macOS pasteboard / Windows 全局内存），慢时不占 async worker
    let moved = resolved;
    let r = tauri::async_runtime::spawn_blocking(move || {
        let refs: Vec<&str> = moved.iter().map(|s| s.as_str()).collect();
        platform_copy_files(&refs, &title)
    })
    .await;
    match r {
        Ok(Ok(())) => {
            crate::bot::audit_log(app, &clip_audit_line(n, &shown));
            ToolResult::ok(
                format!(
                    "已放入系统剪贴板（{n} 个文件）：{shown}。可在微信 / 飞书等应用里直接粘贴出这些文件。"
                ),
                Vec::new(),
            )
        }
        Ok(Err(e)) => ToolResult::error(format!("放入剪贴板失败：{e}"), Vec::new()),
        Err(e) => ToolResult::error(format!("失败：剪贴板线程异常：{e}"), Vec::new()),
    }
}

/// 平台分发：把文件列表 + 文本载荷写进系统剪贴板。
#[cfg(target_os = "macos")]
fn platform_copy_files(paths: &[&str], title: &str) -> Result<(), String> {
    crate::platform::copy_file::copy_files_macos(paths, title)
}

#[cfg(target_os = "windows")]
fn platform_copy_files(paths: &[&str], title: &str) -> Result<(), String> {
    crate::platform::copy_file::copy_files_windows(paths, title).map_err(|e| e.to_string())
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn platform_copy_files(_paths: &[&str], _title: &str) -> Result<(), String> {
    Err("当前平台不支持把文件放进剪贴板".into())
}

// screenshot

/// 截图文件名（纯函数，可测）：wm-screen-YYYYMMDD-HHMMSS-mmm-nnnnnn.png。
/// 毫秒后缀防并行 tool_call 同秒互相覆盖；毫秒内纳秒偏置防同毫秒内撞名
fn screenshot_filename(ts_ms: i64, sub_ms_ns: u32) -> String {
    use chrono::TimeZone;
    let dt = chrono::Local
        .timestamp_millis_opt(ts_ms)
        .single()
        .unwrap_or_else(chrono::Local::now);
    format!(
        "wm-screen-{}-{:03}-{:06}.png",
        dt.format("%Y%m%d-%H%M%S"),
        ts_ms.rem_euclid(1000),
        sub_ms_ns.rem_euclid(1_000_000)
    )
}

#[cfg(target_os = "macos")]
// 屏幕录制授权预检（CoreGraphics，macOS 10.15+）：未授权时 screencapture 仍
// 成功退出但产物是壁纸/黑图——模型会把壁纸当屏幕内容用。预检不过直接给
// permission_gap_notice，不再产那张假截图。
#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGPreflightScreenCaptureAccess() -> bool;
}

/// 屏幕录制授权预检（ui 的窗口截图复用同一口径，不产第二份预检实现）。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn screen_capture_permitted() -> bool {
    #[cfg(target_os = "macos")]
    {
        // SAFETY: 无参数纯查询 C 函数，只读授权状态，无内存与句柄副作用
        unsafe { CGPreflightScreenCaptureAccess() }
    }
    #[cfg(not(target_os = "macos"))]
    {
        true
    }
}

#[cfg(target_os = "macos")]
fn platform_capture(out: &std::path::Path) -> Result<(), String> {
    // 官方 CLI：-x 静音、-m 只截主显示器（与整屏坐标基准 CGMainDisplayID 同口径）。
    // 先预检屏幕录制授权：未授权时 screencapture 进程仍成功但产物是壁纸/黑图，
    // 只校验文件非零挡不住——模型会拿壁纸当屏幕内容。
    // SAFETY: 无参数纯查询 C 函数，只读授权状态，无内存与句柄副作用
    let granted = unsafe { CGPreflightScreenCaptureAccess() };
    if !granted {
        return Err(permission_gap_notice("「屏幕录制」"));
    }
    let status = std::process::Command::new("screencapture")
        .args(["-x", "-m"])
        .arg(out)
        .status()
        .map_err(|e| format!("启动 screencapture 失败：{e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("screencapture 退出码 {status}"))
    }
}

#[cfg(target_os = "windows")]
fn platform_capture(out: &std::path::Path) -> Result<(), String> {
    // .NET 内置（零依赖）：VirtualScreen 全虚拟屏 → CopyFromScreen → PNG。
    // 路径插进单引号字符串：PowerShell 转义单引号靠双写（''），不能靠删除——
    // 删除会破坏含引号的合法路径，其他元字符也依旧裸奔。
    let out_s = out.display().to_string().replace('\'', "''");
    let script = format!(
        "Add-Type -AssemblyName System.Windows.Forms,System.Drawing; \
         $b=[System.Windows.Forms.SystemInformation]::VirtualScreen; \
         $bmp=New-Object System.Drawing.Bitmap $b.Width,$b.Height; \
         $g=[System.Drawing.Graphics]::FromImage($bmp); \
         $g.CopyFromScreen($b.Left,$b.Top,0,0,$bmp.Size); \
         $bmp.Save('{}',[System.Drawing.Imaging.ImageFormat]::Png)",
        out_s
    );
    // 静默拉起：GUI 宿主拉控制台程序默认会给它**新建一个控制台窗口**——
    // 用户桌面就会闪一个黑框。截屏在 UI 自动化里是「每个动作前后各一张」，
    // 不抑制窗口就是每次操作闪两次，还抢焦点。
    let status = crate::bot::procs::silent_cmd("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .status()
        .map_err(|e| format!("启动 PowerShell 失败：{e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("PowerShell 截屏退出码 {status}"))
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn platform_capture(_out: &std::path::Path) -> Result<(), String> {
    Err("当前平台不支持 screenshot".into())
}

/// 截屏到指定路径（供 UI 动作留痕复用）。返回产物是否非空。
///
/// 与 tool_screenshot 的区别：不写「模型可见」的文案，只落盘——UI 动作留痕要的是
/// 「动作前后各一张」，路径由调用方写进工具结果。
pub(crate) fn capture_to(out: &std::path::Path) -> bool {
    match platform_capture(out) {
        Ok(()) => std::fs::metadata(out).map(|m| m.len() > 0).unwrap_or(false),
        Err(_) => false,
    }
}

/// 截图成功的工具结果：文本 + 图片 + 落盘凭证。
///
/// 凭证（`file_changes`）不能少：PNG 是真落在 AI_Gen_Files 的文件产物，模型
/// 如实说「已生成截图 /path/x.png」时，落盘凭证闸要认得这个路径是工具产物——
/// 认不出就把真截出来的图判成凭空声称，反过来要求模型重截。
/// PNG 是二进制，只记路径与内容哈希（无行级 diff），与文档生成器同档。
fn screenshot_ok_result(out: &std::path::Path, size: u64) -> ToolResult {
    let path = out.display().to_string();
    ToolResult::ok_with_images(
        format!(
            "已截屏：{path}\n主显示器全屏 PNG（{size} 字节）。截图已作为图片附在本消息之后，请直接用视觉能力读取内容。"
        ),
        Vec::new(),
        vec![path.clone()],
    )
    .with_file_change(crate::bot_fs::build_binary_file_receipt(&path))
}

/// 桌面自动化的权限缺口披露（一次性说清两项）：缺哪项就把哪项写在句首，
/// 但两项权限、授权路径与「授权前别重试」的口径一起给全。权限缺失只报
/// 单项时，模型会换参数、换工具接着撞（实测从 turn=0 烧到 turn=21 才停）。
pub(crate) fn permission_gap_notice(missing: &str) -> String {
    format!(
        "桌面自动化缺 macOS 权限：{missing}未授予。桌面与截图工具要两项权限都齐——\
         「辅助功能」与「屏幕录制」都在 系统设置 → 隐私与安全性 里勾选本应用；\
         授权前 list_windows / ui_inspect / ui_click / ui_type / screenshot 会持续失败，\
         不要换参数或换工具重试，先告知用户去授权、等确认后再继续。"
    )
}

/// 首启检查卡探针（设置页引导卡用）：辅助功能 / 屏幕录制 / 模型目录三项的
/// 后端状态。通知授权由前端插件自查、API Key 在 bot_get_config 的
/// hasApiKey——都不在此。非 macOS：两项权限恒 true（无对应授权体系）。
#[tauri::command]
pub fn onboarding_probe() -> serde_json::Value {
    #[cfg(target_os = "macos")]
    {
        // SAFETY: CGPreflightScreenCaptureAccess 是无参数纯查询 C 函数，只读授权状态；
        // accessibility 经 ui::accessibility_trusted 的安全封装，unsafe 在那一层
        let screen_recording = unsafe { CGPreflightScreenCaptureAccess() };
        serde_json::json!({
            "accessibility": crate::ui::accessibility_trusted(),
            "screenRecording": screen_recording,
            "modelDir": crate::memory::embed::model_dir_available(),
        })
    }
    #[cfg(not(target_os = "macos"))]
    {
        serde_json::json!({
            "accessibility": true,
            "screenRecording": true,
            "modelDir": crate::memory::embed::model_dir_available(),
        })
    }
}

/// 截取主显示器画面 → AI_Gen_Files/wm-screen-<时间戳>.png，返回路径。
/// 模型拿到路径后可接着 ocr_image 读屏上文字（读屏上内容不需要视觉模型）。
pub async fn tool_screenshot(app: &AppHandle, _args: &str, session_id: Option<&str>) -> ToolResult {
    // 遮蔽名单：整屏会拍到后台窗口，名单内应用任意窗口可见就拒绝；
    // 名单读不出来同样拒绝（fail-closed）
    match crate::vc::blocklist::blocked_visible_app(app) {
        Ok(Some(name)) => {
            crate::audit::write_event(
                app,
                crate::audit::AuditLevel::Info,
                "vc.blocked_app_skip",
                &[("app", name.clone()), ("via", "screenshot".to_string())],
            );
            return ToolResult::denied(format!(
                "「{name}」在你设置的遮蔽名单里：不截图。可在 设置 › 语音操控 调整遮蔽名单。"
            ));
        }
        Ok(None) => {}
        Err(e) => {
            return ToolResult::denied(format!("读取遮蔽名单失败，为保护隐私不截图：{e}"));
        }
    }
    // 语音会话视觉降级：模型已判定不能看图时直接拒绝截图，避免产生无助的
    // 落盘产物与 text-only 模型收到图片后报错
    if crate::vc::is_vc_session(session_id) {
        let (decision, _) = crate::vc::model::ensure_voice_shot_decision(app, session_id).await;
        if !decision.attach {
            crate::audit::write_event(
                app,
                crate::audit::AuditLevel::Info,
                "vc.capture_skipped",
                &[
                    ("session", session_id.unwrap_or("").to_string()),
                    ("reason", "vision_fallback".to_string()),
                ],
            );
            return ToolResult::denied(
                "当前模型不支持看图，语音会话已降级为只用控件树文本：不截图。请继续用 ui_inspect 等控件树工具定位与操作。",
            );
        }
    }
    // 纳秒时间戳防同毫秒并发同名覆盖（多核/线程池瞬间可撞同毫秒）
    let ts_ns = chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0);
    let ts_ms = if ts_ns != 0 {
        ts_ns / 1_000_000
    } else {
        crate::db::now_ms()
    };
    // 毫秒内纳秒偏置（0–999999）后缀在文件名尾，并发同名 = 唯一
    let sub_ms = if ts_ns != 0 {
        (ts_ns.rem_euclid(1_000_000)) as u32
    } else {
        0
    };
    let name = screenshot_filename(ts_ms, sub_ms);
    let out = match crate::db::gen_dir(app) {
        Ok(d) => d.join(&name),
        Err(e) => {
            return ToolResult::error(format!("产物目录不可用：{e}"), Vec::new());
        }
    };
    let out_for_task = out.clone();
    let r = tauri::async_runtime::spawn_blocking(move || platform_capture(&out_for_task)).await;
    match r {
        Ok(Ok(())) => {
            let size = std::fs::metadata(&out).map(|m| m.len()).unwrap_or(0);
            if size == 0 {
                return ToolResult::error(permission_gap_notice("「屏幕录制」"), Vec::new());
            }
            crate::bot::audit_log(
                app,
                &format!("desktop.screenshot | {} | {size} bytes", name),
            );
            // 图随 ToolResult 直接进对话（模型视觉读取），不再引导。
            screenshot_ok_result(&out, size)
        }
        Ok(Err(e)) => ToolResult::error(format!("截图失败：{e}"), Vec::new()),
        Err(e) => ToolResult::error(format!("失败：截图线程异常：{e}"), Vec::new()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 本文件生产代码切片（测试模块之前）——源码文本守卫用。
    fn desktop_src_before_tests() -> &'static str {
        include_str!("bot_desktop.rs")
            .split_once("#[cfg(test)]")
            .expect("bot_desktop.rs 应有测试模块")
            .0
    }

    /// 权限缺口披露一次性说清两项：单项提示会让模型换工具接着撞（烧轮次实测）。
    #[test]
    fn permission_gap_notice_names_both_permissions_and_stops_retry() {
        for missing in ["「辅助功能」", "「屏幕录制」"] {
            let m = permission_gap_notice(missing);
            assert!(m.contains(missing), "缺哪项要写在句首：{m}");
            assert!(
                m.contains("辅助功能") && m.contains("屏幕录制"),
                "两项权限都要点名：{m}"
            );
            assert!(m.contains("系统设置"), "要给授权路径：{m}");
            assert!(m.contains("不要换参数或换工具重试"), "要拦住重试循环：{m}");
        }
    }

    /// 两处 macOS AX 闸与截图空产物失败面都必须走披露函数——
    /// 散落的单项文案是权限缺失烧轮次的根因。
    #[test]
    fn permission_failures_route_through_the_disclosure() {
        let macos = include_str!("ui/macos.rs");
        let hits = macos
            .matches("permission_gap_notice(\"「辅助功能」\")")
            .count();
        assert!(
            hits >= 2,
            "macOS 两处 AX 闸（list_windows / inspect）都要接披露函数，现 {hits} 处"
        );
        assert!(
            desktop_src_before_tests().contains("permission_gap_notice(\"「屏幕录制」\")"),
            "截图空产物失败要接披露函数"
        );
    }

    /// 无标题窗口两平台同口径过滤——schema 承诺「只列有标题的窗口」。
    #[test]
    fn list_windows_filters_untitled_on_both_platforms() {
        let macos = include_str!("ui/macos.rs");
        let windows = include_str!("ui/windows.rs");
        assert!(
            macos.contains("title.trim().is_empty()"),
            "macOS 端要跳过无标题窗口（面板/托盘窗列出即噪音）"
        );
        assert!(
            windows.contains("title.trim().is_empty()"),
            "Windows 端已过滤，别退化"
        );
    }

    /// Windows 截屏不许直接 `Command::new` 拉 powershell。
    ///
    /// GUI 宿主拉起控制台程序，Windows 默认给它**新建一个控制台窗口**——用户桌面
    /// 闪一个黑框，还抢焦点。截屏在 UI 自动化里是「每个动作前后各一张」，
    /// 不抑制窗口就是**一次操作闪两次**（真实漏过一次，见附录 D-8）。
    #[test]
    fn windows_capture_must_not_spawn_a_visible_console() {
        let src = desktop_src_before_tests();
        assert!(
            !src.contains(r#"Command::new("powershell")"#),
            "截屏不许直接 Command::new(\"powershell\")：会弹控制台窗口（改走 bot::procs::silent_cmd）"
        );
        assert!(
            src.contains("silent_cmd("),
            "Windows 截屏应通过 bot::procs::silent_cmd 拉起（带 CREATE_NO_WINDOW）"
        );
    }

    /// open_url 的准入门失败分两级：**策略拒绝**（WARN）与 **DNS 解析失败**（ERROR）。
    ///
    /// 混成一个 denied 会把真实网络故障降级成「换个 url 重试」——模型看不到
    /// 「这是故障」，只会换个地址再来一轮。
    #[test]
    fn open_url_gate_failures_are_not_all_denied() {
        use crate::audit::AuditLevel;
        use crate::bot::registry::ToolStatus;
        use crate::bot_web::UrlGateError;

        let denied = open_url_gate_result(&UrlGateError::Denied {
            reason: "[web] 已拒绝访问本机/内网地址".to_string(),
        });
        assert_eq!(
            denied.status,
            ToolStatus::Denied,
            "策略拒绝是「工具没执行」，必须是 Denied"
        );
        assert_eq!(
            AuditLevel::from_tool_status(denied.status),
            AuditLevel::Warn,
            "策略拒绝是预期内控制流，审计记 WARN"
        );

        let unresolved = open_url_gate_result(&UrlGateError::Unresolved {
            reason: "[web] 域名解析失败：os error 11001".to_string(),
        });
        assert_eq!(
            unresolved.status,
            ToolStatus::Error,
            "DNS 解析失败是执行故障，必须是 Error（不能降级成 Denied）"
        );
        assert_eq!(
            AuditLevel::from_tool_status(unresolved.status),
            AuditLevel::Error,
            "DNS 解析失败必须记 ERROR——与同因的 fetch_url 同级"
        );
        assert!(
            unresolved.text.contains("域名解析失败"),
            "模型要看到真实原因：{}",
            unresolved.text
        );
    }

    #[test]
    fn clip_text_rejects_blank_and_over_limit() {
        assert!(validate_clip_text("   \n ").is_err(), "纯空白拒绝");
        assert_eq!(
            validate_clip_text("你好\n").unwrap(),
            "你好",
            "只去结尾换行"
        );
        let big = "A".repeat(CLIPBOARD_MAX_CHARS + 1);
        let err = validate_clip_text(&big).unwrap_err();
        assert!(err.contains("超过剪贴板上限"), "{err}");
        // 恰好等于上限放行
        let ok = "B".repeat(CLIPBOARD_MAX_CHARS);
        assert!(validate_clip_text(&ok).is_ok());
    }

    #[test]
    fn screenshot_filename_has_timestamp_shape() {
        // 固定时间戳 → wm-screen-YYYYMMDD-HHMMSS-mmm-nnnnnn.png
        let name = screenshot_filename(1_759_000_000_000, 0);
        let re = regex::Regex::new(r"^wm-screen-\d{8}-\d{6}-\d{3}-\d{6}\.png$").unwrap();
        assert!(re.is_match(&name), "{name}");
        // 同毫秒两截屏文件名必须不同（毫秒内纳秒偏置防并行覆盖）
        let next = screenshot_filename(1_759_000_000_000, 1);
        assert_ne!(name, next, "{name}");
    }

    /// 真实截屏冒烟（macOS，需屏幕录制授权；Windows 手动跑 PowerShell 分支）。
    /// 手动跑：cargo test --lib desktop:: -- --ignored
    #[cfg(target_os = "macos")]
    #[test]
    #[ignore = "真实截屏冒烟（依赖屏幕录制授权，手动跑）"]
    fn macos_capture_smoke() {
        let out = std::env::temp_dir().join("wm-screen-smoke.png");
        platform_capture(&out).expect("screencapture 应成功");
        let size = std::fs::metadata(&out).expect("产物应存在").len();
        assert!(size > 0, "产物非空");
        std::fs::remove_file(&out).ok();
    }

    /// 路径收集：path 单个 / paths 多个，二者都给时合并；去重保序、剔空串。
    #[test]
    fn collect_clip_paths_merges_dedupes_and_trims() {
        let v = serde_json::json!({"path": " /a/b.txt ", "paths": ["/c/d.txt", "/a/b.txt", "  "]});
        assert_eq!(
            collect_clip_paths(&v),
            vec!["/c/d.txt".to_string(), "/a/b.txt".to_string()],
            "paths 在前、path 在后；重复项只留一份；空白项剔除"
        );
        // 只有 paths
        let only = serde_json::json!({"paths": ["/x", "/y"]});
        assert_eq!(collect_clip_paths(&only).len(), 2);
        // 一个都没给
        assert!(collect_clip_paths(&serde_json::json!({})).is_empty());
        // 全是空白
        assert!(collect_clip_paths(&serde_json::json!({"path": "  "})).is_empty());
    }

    /// 成功审计行：路径过 escape_for_log——路径里的换行/管道符不得撕裂审计行，
    /// 超长路径按 200 字符截断（与 open_url / reveal_path 同惯例）。
    #[test]
    fn clip_audit_line_escapes_and_truncates_path() {
        let line = clip_audit_line(2, "/tmp/a\nb | c.txt");
        assert!(!line.contains('\n'), "路径换行必须被转义: {line:?}");
        assert!(line.contains("\\nb"), "换行落成 \\n 短形式: {line:?}");
        assert!(!line.contains(" | c.txt"), "管道符必须被倍增转义: {line:?}");
        assert!(
            line.starts_with("desktop.copy_file_to_clipboard | 2 个文件 | "),
            "{line:?}"
        );
        // 超长路径：转义后按 200 字符截断加省略号，不整条塞进日志
        let long = "/x".repeat(300);
        let truncated = clip_audit_line(1, &long);
        let prefix = "desktop.copy_file_to_clipboard | 1 个文件 | ";
        assert!(
            truncated.chars().count() <= prefix.chars().count() + 201,
            "超长路径必须截断: {}",
            truncated.chars().count()
        );
        assert!(truncated.ends_with('…'), "截断带省略号: {truncated:?}");
    }

    /// 截图落盘凭证：成功结果必须带一条 file_changes（路径 + 内容哈希）。
    /// 缺了它，模型如实说「已生成截图 /path/x.png」会被落盘凭证闸判成凭空声称，
    /// 反过来要求模型重截——真截出来的图被当成编造。
    #[test]
    fn screenshot_result_carries_a_file_change_receipt() {
        let dir = std::env::temp_dir().join(format!("wm-shot-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let out = dir.join("wm-screen-test.png");
        std::fs::write(&out, b"\x89PNG\r\n\x1a\nfake").unwrap();
        let r = screenshot_ok_result(&out, 8);
        assert_eq!(r.status, crate::bot::registry::ToolStatus::Ok);
        assert_eq!(r.images.len(), 1, "截图要作为图片附在结果后");
        assert_eq!(r.file_changes.len(), 1, "截图是文件产物，必须带落盘凭证");
        let fc = &r.file_changes[0];
        assert_eq!(fc.path, out.display().to_string());
        assert_eq!(fc.kind, "create");
        assert!(fc.after_sha.is_some(), "凭证要带内容哈希");
        std::fs::remove_dir_all(&dir).ok();
    }

    /// 接线守卫：copy_file_to_clipboard 必须真的接进工具表（改了工具名/接线而
    /// 忘了登记，这里会红）。
    #[test]
    fn copy_file_to_clipboard_is_wired_into_registry() {
        let src = include_str!("bot/registry/schemas.rs");
        assert!(
            src.contains("name: \"copy_file_to_clipboard\""),
            "copy_file_to_clipboard 必须登记进 TOOLS_TABLE"
        );
        assert!(
            src.contains("SCHEMA_COPY_FILE_TO_CLIPBOARD"),
            "copy_file_to_clipboard 必须有 schema 常量"
        );
    }

    /// 真实剪贴板冒烟（macOS）：两个临时文件写进系统剪贴板，再读回校验——
    /// 文本载荷是标题，板上含 public.file-url（Finder / 微信认这个类型）。
    /// 会覆盖用户剪贴板，故默认忽略；手动跑：
    /// cargo test --lib desktop::macos_clipboard_file_smoke -- --ignored
    #[cfg(target_os = "macos")]
    #[test]
    #[ignore = "真实剪贴板冒烟（会覆盖用户剪贴板，手动跑）"]
    fn macos_clipboard_file_smoke() {
        use objc2_app_kit::{NSPasteboard, NSPasteboardTypeString};

        let dir =
            std::env::temp_dir().join(format!("wm-clip-smoke-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let a = dir.join("a.txt");
        let b = dir.join("b.txt");
        std::fs::write(&a, "A").unwrap();
        std::fs::write(&b, "B").unwrap();

        let paths = [
            a.to_str().unwrap().to_string(),
            b.to_str().unwrap().to_string(),
        ];
        let refs: Vec<&str> = paths.iter().map(|s| s.as_str()).collect();
        platform_copy_files(&refs, "a.txt、b.txt").expect("写入剪贴板应成功");

        let pb = NSPasteboard::generalPasteboard();
        // SAFETY: NSPasteboardTypeString 是 Foundation 公开常量，值稳定不释放、全局唯一无别名风险。
        let text = pb
            .stringForType(unsafe { NSPasteboardTypeString })
            .expect("板上应有文本载荷");
        assert_eq!(text.to_string(), "a.txt、b.txt");
        let types = pb.types().expect("板上应有类型列表");
        assert!(
            types.iter().any(|t| t.to_string() == "public.file-url"),
            "板上应含 public.file-url 类型（Finder / 微信靠它认出这是文件）"
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    /// 首启检查卡探针：恰好返回三项后端状态且均为布尔值——多带/少带键
    /// 或类型漂移都会让前端检查卡把该项误判为未就绪。
    #[test]
    fn onboarding_probe_returns_exactly_three_boolean_flags() {
        let probe = onboarding_probe();
        let obj = probe.as_object().expect("探针应返回 JSON 对象");
        let mut keys: Vec<&str> = obj.keys().map(|k| k.as_str()).collect();
        keys.sort_unstable();
        assert_eq!(keys, ["accessibility", "modelDir", "screenRecording"]);
        for key in keys {
            assert!(
                obj.get(key).is_some_and(|v| v.is_boolean()),
                "{key} 应为布尔值"
            );
        }
    }

    /// 遮蔽名单与视觉降级：整屏截图前必须查任意可见窗口遮蔽名单，命中/读取
    /// 失败都拒绝；语音会话已判定不能看图时不截屏；两者都在真正采集之前
    #[test]
    fn screenshot_respects_blocklist_and_vision_fallback() {
        let src = desktop_src_before_tests();
        let shot = src
            .split("pub async fn tool_screenshot(")
            .nth(1)
            .expect("tool_screenshot 必须存在");
        let check_at = shot
            .find("blocked_visible_app(app)")
            .expect("截图前必须查可见窗口遮蔽名单");
        let vision_at = shot
            .find("ensure_voice_shot_decision")
            .expect("语音会话截图前必须看视觉决策");
        let capture_at = shot.find("platform_capture").expect("截图实现");
        assert!(check_at < capture_at, "查遮蔽名单必须在真正截屏之前");
        assert!(vision_at < capture_at, "视觉降级闸必须在真正截屏之前");
        assert!(shot.contains("vc.blocked_app_skip"), "命中必须留审计");
        assert!(
            shot.contains("读取遮蔽名单失败"),
            "读取失败必须 fail-closed"
        );
        assert!(
            shot.contains("vision_fallback"),
            "视觉降级跳过截图必须留审计"
        );
        let capture = src
            .split("#[cfg(target_os = \"macos\")]\nfn platform_capture(")
            .nth(1)
            .and_then(|s| s.split("#[cfg(target_os = \"windows\")]").next())
            .expect("macOS 全屏截图实现必须存在");
        assert!(
            capture.contains("\"-m\""),
            "全屏截图必须带 -m 只截主显示器，与整屏坐标基准同口径"
        );
    }

    /// 应用名归一化：只接受显示名；路径 / 选项式 / 通配符 / 控制字符一律拒；
    /// `.app` / `.exe` / `.lnk` 后缀剥掉（模型可能照文件名给）。
    #[test]
    fn normalize_app_name_accepts_display_names_and_rejects_paths() {
        assert_eq!(normalize_app_name(" 日历 ").unwrap(), "日历");
        assert_eq!(
            normalize_app_name("Google Chrome").unwrap(),
            "Google Chrome"
        );
        assert_eq!(normalize_app_name("Calendar.app").unwrap(), "Calendar");
        assert_eq!(normalize_app_name("notepad.exe").unwrap(), "notepad");
        assert_eq!(normalize_app_name("微信.lnk").unwrap(), "微信");
        for bad in [
            "",
            "   ",
            "-e",
            "/Applications/Calendar.app",
            "../Calendar",
            "Applications\\Calendar",
            "Calc*",
            "a;b",
            "a\nb",
            "a\"b",
        ] {
            assert!(
                normalize_app_name(bad).is_err(),
                "不合法应用名必须拒：{bad:?}"
            );
        }
        let too_long = "a".repeat(APP_NAME_MAX_CHARS + 1);
        assert!(normalize_app_name(&too_long).is_err(), "超长必须拒");
        assert!(normalize_app_name(&"a".repeat(APP_NAME_MAX_CHARS)).is_ok());
    }

    /// 标准目录扫描：按文件名主干大小写不敏感精确匹配，不误配前缀相近的应用。
    #[test]
    fn find_app_in_dirs_matches_exact_stem_case_insensitively() {
        let dir = std::env::temp_dir().join(format!("wm-apps-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(dir.join("Calendar.app")).unwrap();
        std::fs::create_dir_all(dir.join("Calendar Pro.app")).unwrap();
        std::fs::create_dir_all(dir.join("Notes.app")).unwrap();
        let dirs = vec![dir.clone()];
        assert_eq!(
            find_app_in_dirs("calendar", &dirs, ".app"),
            Some(dir.join("Calendar.app")),
            "大小写不敏感精确匹配主干"
        );
        assert_eq!(find_app_in_dirs("日历", &dirs, ".app"), None);
        assert_eq!(
            find_app_in_dirs("Notes", &dirs, ".app"),
            Some(dir.join("Notes.app"))
        );
        // 不存在的目录不得报错，继续找下一个
        let dirs = vec![dir.join("missing"), dir.clone()];
        assert_eq!(
            find_app_in_dirs("Calendar", &dirs, ".app"),
            Some(dir.join("Calendar.app"))
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    /// 接线守卫：open_app 必须登记进工具表、desktop 组与语音范围。
    #[test]
    fn open_app_is_wired_into_registry_and_voice_scope() {
        let src = include_str!("bot/registry/schemas.rs");
        assert!(
            src.contains("name: \"open_app\"") && src.contains("SCHEMA_OPEN_APP"),
            "open_app 必须有 schema 常量并登记进 TOOLS_TABLE"
        );
        assert!(
            include_str!("bot/registry/groups.rs").contains("\"open_app\""),
            "open_app 必须进 desktop 组（语音范围按 desktop 组放行）"
        );
    }
}
