//! 语音操控遮蔽名单：名单内的应用在前台时不开麦克风、不读控件树、不截图。
//!
//! 名单落在 `{data_dir}/voice-blocklist.json`（`{"apps":["微信","Finder"]}`）。
//! 应用名整名匹配、大小写不敏感；文件缺失或损坏按空名单处理，不卡死语音入口。
//! 热键按下时先查一次（命中直接提示、不启动采集），上下文装配时再查一次
//! （按住说话期间切到名单内应用也会被拦下）。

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

/// 读取遮蔽名单（文件缺失/损坏按空名单处理）
pub(crate) fn blocked_apps_with<R: tauri::Runtime>(app: &AppHandle<R>) -> Vec<String> {
    let path = blocklist_path(app);
    let raw = match std::fs::read_to_string(&path) {
        Ok(s) => s,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Vec::new(),
        Err(e) => {
            log::warn!(target: "vc::blocklist", "读取遮蔽名单失败，按空名单处理：{e}");
            return Vec::new();
        }
    };
    match serde_json::from_str::<BlocklistDoc>(&raw) {
        Ok(doc) => normalize_apps(&doc.apps),
        Err(e) => {
            log::warn!(target: "vc::blocklist", "遮蔽名单解析失败，按空名单处理：{e}");
            Vec::new()
        }
    }
}

/// 前台窗口是否命中遮蔽名单；名单为空时跳过窗口枚举（零额外开销）
pub(crate) fn blocked_focused_app<R: tauri::Runtime>(
    app: &AppHandle<R>,
) -> Result<Option<String>, String> {
    let blocked = blocked_apps_with(app);
    if blocked.is_empty() {
        return Ok(None);
    }
    let wins = crate::ui::list_windows()?;
    Ok(focused_blocked_in(&wins, &blocked))
}

/// 保存遮蔽名单（归一化后原子落盘；变更留审计，同值幂等）
pub(crate) fn set_blocked_apps_with<R: tauri::Runtime>(
    app: &AppHandle<R>,
    apps: &[String],
) -> CommandResult<Vec<String>> {
    let before = blocked_apps_with(app);
    let after = normalize_apps(apps);
    if before != after {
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
    tauri::async_runtime::spawn_blocking(move || Ok(blocked_apps_with(&app)))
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

    #[test]
    fn blocklist_round_trips_and_audits_only_on_change() {
        let _g = BLOCKLIST_TEST_LOCK
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        let app = tauri::test::mock_app();
        let handle = app.handle().clone();
        let path = blocklist_path(&handle);
        let _ = std::fs::remove_file(&path);
        assert!(blocked_apps_with(&handle).is_empty(), "缺失按空名单");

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
        assert_eq!(blocked_apps_with(&handle), saved);
        assert_eq!(audit_count(), before + 1, "变更必须留一条审计");

        let same = set_blocked_apps_with(&handle, &saved).expect("同值幂等");
        assert_eq!(same, saved);
        assert_eq!(audit_count(), before + 1, "同值不重复审计");

        std::fs::write(&path, "{broken").expect("写坏配置");
        assert!(blocked_apps_with(&handle).is_empty(), "损坏按空名单");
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
            press.contains("blocked_focused_app"),
            "热键按下时必须先查遮蔽名单（命中不开麦克风）"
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
    }
}
