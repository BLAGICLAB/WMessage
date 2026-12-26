//! 语音操控遮蔽名单：名单内的应用在前台时不开麦克风、不读控件树、不截图。
//!
//! 名单落在 `{data_dir}/voice-blocklist.json`（`{"apps":["微信","Finder"]}`）。
//! 应用名整名匹配、大小写不敏感；文件缺失按空名单（未配置），读取或解析
//! 失败按 fail-closed 处理（Err 上抛，调用方拒绝录音/读界面/截图），保存
//! 名单时会把损坏文件重写成合法内容。热键按下时查一次（命中直接提示、
//! 不启动采集），上下文装配与每个桌面工具/截图入口再查（按住说话期间切到
//! 名单内应用、或工作过程中切到名单内应用都会被拦下）。

use std::path::PathBuf;

use tauri::AppHandle;

use crate::error::{CommandError, CommandResult};

const BLOCKLIST_FILE: &str = "voice-blocklist.json";

#[derive(serde::Serialize, serde::Deserialize, Default)]
struct BlocklistDoc {
    #[serde(default)]
    apps: Vec<String>,
}

fn blocklist_path<R: tauri::Runtime>(app: &AppHandle<R>) -> PathBuf {
    crate::db::data_dir(app).join(BLOCKLIST_FILE)
}

/// 归一化名单：去首尾空白、去空项、忽略大小写去重（保留首次出现的写法）
pub(crate) fn normalize_apps(input: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for raw in input {
        let name = raw.trim();
        if name.is_empty() {
            continue;
        }
        let lower = name.to_lowercase();
        if out.iter().any(|existing| existing.to_lowercase() == lower) {
            continue;
        }
        out.push(name.to_string());
    }
    out
}

/// 应用名是否命中遮蔽名单（整名匹配、大小写不敏感）
pub(crate) fn app_is_blocked(app_name: &str, blocked: &[String]) -> bool {
    let target = app_name.trim().to_lowercase();
    !target.is_empty() && blocked.iter().any(|b| b.trim().to_lowercase() == target)
}

/// 从窗口清单里找命中遮蔽名单的前台窗口应用名
pub(crate) fn focused_blocked_in(
    wins: &[crate::ui::UiWindow],
    blocked: &[String],
) -> Option<String> {
    wins.iter()
        .find(|w| w.focused && app_is_blocked(&w.app, blocked))
        .map(|w| w.app.clone())
}

/// 从窗口清单里找命中遮蔽名单的任意可见窗口应用名（不要求在前台）：
/// 整屏截图会连带拍到后台窗口，名单内应用只要还开着窗口就拒绝整屏截图
pub(crate) fn visible_blocked_in(
    wins: &[crate::ui::UiWindow],
    blocked: &[String],
) -> Option<String> {
    wins.iter()
        .find(|w| app_is_blocked(&w.app, blocked))
        .map(|w| w.app.clone())
}

/// 读取遮蔽名单：文件缺失按空名单；读盘 / 解析失败返回 Err（调用方
/// fail-closed，隐私开关坏了不能静默当成「没配名单」）
pub(crate) fn blocked_apps_with<R: tauri::Runtime>(
    app: &AppHandle<R>,
) -> Result<Vec<String>, String> {
    let path = blocklist_path(app);
    let raw = match std::fs::read_to_string(&path) {
        Ok(s) => s,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(format!("读取遮蔽名单失败：{e}")),
    };
    serde_json::from_str::<BlocklistDoc>(&raw)
        .map(|doc| normalize_apps(&doc.apps))
        .map_err(|e| format!("解析遮蔽名单失败：{e}"))
}

/// 前台窗口是否命中遮蔽名单；名单为空时跳过窗口枚举（零额外开销）；
/// 名单读不出来上抛 Err（调用方按 fail-closed 拒绝）
pub(crate) fn blocked_focused_app<R: tauri::Runtime>(
    app: &AppHandle<R>,
) -> Result<Option<String>, String> {
    let blocked = blocked_apps_with(app)?;
    if blocked.is_empty() {
        return Ok(None);
    }
    let wins = crate::ui::list_windows()?;
    Ok(focused_blocked_in(&wins, &blocked))
}

/// 任意窗口应用命中遮蔽名单（名单为空跳过枚举；名单读取失败上抛 fail-closed）
pub(crate) fn blocked_visible_app<R: tauri::Runtime>(
    app: &AppHandle<R>,
) -> Result<Option<String>, String> {
    let blocked = blocked_apps_with(app)?;
    if blocked.is_empty() {
        return Ok(None);
    }
    let wins = crate::ui::list_windows()?;
    Ok(visible_blocked_in(&wins, &blocked))
}

/// 工具层遮蔽闸：按应用名核对遮蔽名单，命中或名单读不出来都返回拒绝文案
pub(crate) fn gate_app_with<R: tauri::Runtime>(
    app: &AppHandle<R>,
    app_name: &str,
) -> Result<(), String> {
    let blocked = blocked_apps_with(app)
        .map_err(|e| format!("读取遮蔽名单失败，为保护隐私不读取界面也不操作：{e}"))?;
    if app_is_blocked(app_name, &blocked) {
        return Err(format!(
            "「{app_name}」在你设置的遮蔽名单里：不读取界面、不操作也不截图。可在 设置 › 语音操控 调整遮蔽名单。"
        ));
    }
    Ok(())
}

/// 保存遮蔽名单（归一化后原子落盘；变更留审计，同值幂等）
pub(crate) fn set_blocked_apps_with<R: tauri::Runtime>(
    app: &AppHandle<R>,
    apps: &[String],
) -> CommandResult<Vec<String>> {
    // 损坏文件读出来是 None：任何一次保存都把文件重写成合法名单
    let before = blocked_apps_with(app).ok();
    let after = normalize_apps(apps);
    if before.as_deref() != Some(after.as_slice()) {
        let path = blocklist_path(app);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| CommandError::IoError(format!("创建遮蔽名单目录失败：{e}")))?;
        }
        let body = serde_json::to_string_pretty(&BlocklistDoc {
            apps: after.clone(),
        })
        .map_err(|e| CommandError::IoError(format!("序列化遮蔽名单失败：{e}")))?;
        crate::db::atomic_write(&path, &body)
            .map_err(|e| CommandError::IoError(format!("写入遮蔽名单失败：{e}")))?;
        crate::audit::write_event(
            app,
            crate::audit::AuditLevel::Info,
            "vc.blocklist_change",
            &[
                ("count", after.len().to_string()),
                ("user", crate::ui::os_user()),
            ],
        );
    }
    Ok(after)
}

#[tauri::command]
pub async fn vc_blocklist_get<R: tauri::Runtime>(app: AppHandle<R>) -> CommandResult<Vec<String>> {
    tauri::async_runtime::spawn_blocking(move || {
        blocked_apps_with(&app).map_err(CommandError::IoError)
    })
    .await
    .map_err(|e| CommandError::IoError(format!("读取遮蔽名单任务失败：{e}")))?
}

#[tauri::command]
pub async fn vc_blocklist_set<R: tauri::Runtime>(
    app: AppHandle<R>,
    apps: Vec<String>,
) -> CommandResult<Vec<String>> {
    tauri::async_runtime::spawn_blocking(move || set_blocked_apps_with(&app, &apps))
        .await
        .map_err(|e| CommandError::IoError(format!("保存遮蔽名单任务失败：{e}")))?
}

#[cfg(test)]
mod tests {
    use super::*;

    static BLOCKLIST_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn win(app: &str, focused: bool) -> crate::ui::UiWindow {
        crate::ui::UiWindow {
            id: format!("{app}-{focused}"),
            app: app.to_string(),
            app_id: None,
            pid: 1,
            title: "窗口".into(),
            focused,
        }
    }

    #[test]
    fn normalize_apps_trims_dedupes_and_drops_empty() {
        let got = normalize_apps(&[
            "  微信 ".into(),
            "".into(),
            "finder".into(),
            "Finder".into(),
            "  ".into(),
            "访达".into(),
        ]);
        assert_eq!(got, vec!["微信", "finder", "访达"]);
    }

    #[test]
    fn app_match_is_exact_and_case_insensitive() {
        let blocked = vec!["Finder".into(), "微信".into()];
        assert!(app_is_blocked("finder", &blocked));
        assert!(app_is_blocked(" FINDER ", &blocked));
        assert!(app_is_blocked("微信", &blocked));
        assert!(!app_is_blocked("Finder Pro", &blocked));
        assert!(!app_is_blocked("", &blocked));
        assert!(!app_is_blocked("Safari", &blocked));
    }

    #[test]
    fn focused_blocked_in_only_matches_focused_window() {
        let wins = vec![
            win("Finder", false),
            win("微信", true),
            win("Safari", false),
        ];
        let blocked = vec!["微信".into()];
        assert_eq!(focused_blocked_in(&wins, &blocked).as_deref(), Some("微信"));
        assert_eq!(focused_blocked_in(&wins, &["Finder".into()]), None);
        assert_eq!(focused_blocked_in(&wins, &[]), None);
    }

    /// 整屏截图用可见窗口判定：名单内应用不在前台但只要窗口可见也命中
    #[test]
    fn visible_blocked_in_matches_any_window_not_just_focused() {
        let wins = vec![
            win("Finder", false),
            win("微信", false),
            win("Safari", true),
        ];
        let blocked = vec!["微信".into()];
        assert_eq!(visible_blocked_in(&wins, &blocked).as_deref(), Some("微信"));
        assert_eq!(visible_blocked_in(&wins, &["笔记".into()]), None);
        assert_eq!(visible_blocked_in(&wins, &[]), None);
    }

    #[test]
    fn blocklist_round_trips_and_audits_only_on_change() {
        let _g = BLOCKLIST_TEST_LOCK
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        let app = tauri::test::mock_app();
        let handle = app.handle().clone();
        let path = blocklist_path(&handle);
        let _ = std::fs::remove_file(&path);
        assert_eq!(blocked_apps_with(&handle), Ok(Vec::new()), "缺失按空名单");

        let log_path = crate::db::data_dir(&handle).join("bot.log");
        let audit_count = || {
            std::fs::read_to_string(&log_path)
                .unwrap_or_default()
                .matches("vc.blocklist_change")
                .count()
        };
        let before = audit_count();
        let saved = set_blocked_apps_with(
            &handle,
            &[" 微信 ".into(), "Finder".into(), "finder".into()],
        )
        .expect("保存遮蔽名单");
        assert_eq!(saved, vec!["微信", "Finder"]);
        assert_eq!(blocked_apps_with(&handle), Ok(saved.clone()));
        assert_eq!(audit_count(), before + 1, "变更必须留一条审计");

        let same = set_blocked_apps_with(&handle, &saved).expect("同值幂等");
        assert_eq!(same, saved);
        assert_eq!(audit_count(), before + 1, "同值不重复审计");

        std::fs::write(&path, "{broken").expect("写坏配置");
        assert!(
            blocked_apps_with(&handle).is_err(),
            "损坏必须 fail-closed，不得按空名单放行"
        );
        // 保存任意名单把损坏文件修回合法内容
        let repaired = set_blocked_apps_with(&handle, &saved).expect("保存修复损坏名单");
        assert_eq!(repaired, saved);
        assert_eq!(blocked_apps_with(&handle), Ok(saved));
        assert_eq!(audit_count(), before + 2, "修复损坏文件同样留一条审计");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn blocklist_is_checked_on_press_and_context_assembly() {
        let voice = include_str!("../voice/mod.rs");
        let press = voice
            .split("fn press_sync")
            .nth(1)
            .and_then(|s| s.split("let job = match audio::start_capture").next())
            .expect("press_sync 前置区段必须存在");
        assert!(
            press.contains("apply_capture_gate(app, \"press\")"),
            "热键按下时必须走共享前置门（含遮蔽名单检查）"
        );
        let session = include_str!("../voice/session.rs");
        let gate = session
            .split("pub(crate) fn capture_gate")
            .nth(1)
            .and_then(|s| s.split("\n}\n").next())
            .expect("capture_gate 必须存在");
        assert!(
            gate.contains("blocked_focused_app"),
            "热键按下/免提启动必须先查遮蔽名单（命中不开麦克风）"
        );
        let context = include_str!("context.rs");
        let assemble = context
            .split("pub(crate) async fn assemble")
            .nth(1)
            .and_then(|s| s.split("// ──").next())
            .expect("assemble 必须存在");
        assert!(
            assemble.contains("app_is_blocked") || assemble.contains("focused_blocked_in"),
            "上下文装配必须再查遮蔽名单（不读树不截图）"
        );
        let commands = include_str!("../startup/commands.rs");
        assert!(commands.contains("crate::vc::blocklist::vc_blocklist_get"));
        assert!(commands.contains("crate::vc::blocklist::vc_blocklist_set"));
        let ui = include_str!("../bot_ui.rs");
        assert!(
            ui.contains("gate_app_with(app, &w.app)"),
            "窗口级工具闸门必须查遮蔽名单"
        );
        assert!(
            ui.contains("blocked_apps_with(app)"),
            "窗口列表必须读取遮蔽名单并过滤"
        );
        let desktop = include_str!("../bot_desktop.rs");
        assert!(
            desktop.contains("blocked_visible_app(app)"),
            "整屏截图前必须查可见窗口遮蔽名单"
        );
    }
}
