//! UI 自动化信任应用的匹配与候选清单。
//!
//! 信任名单条目可写应用显示名（`UiWindow.app`）或应用稳定标识
//! （`UiWindow.app_id`，macOS 为 CFBundleIdentifier）。显示名会随系统语言与
//! 品牌形态变化（`Chrome` / `Google Chrome`、`Safari` / `Safari浏览器`），
//! 设置页用当前窗口候选清单让用户选系统实际上报的名称，不再手抄。

use serde::Serialize;
use tauri::AppHandle;

use crate::ui::UiWindow;

/// 信任名单匹配（纯函数）：应用名或应用标识任一命中即可；空名不命中。
pub(crate) fn app_is_trusted_in(trusted: &[String], app_name: &str, app_id: Option<&str>) -> bool {
    let target = app_name.trim();
    let id = app_id.map(str::trim).filter(|s| !s.is_empty());
    if target.is_empty() && id.is_none() {
        return false;
    }
    trusted.iter().any(|entry| {
        let entry = entry.trim();
        !entry.is_empty() && (entry == target || id.is_some_and(|i| entry == i))
    })
}

/// 按配置名单判定窗口所属应用是否可信
pub(crate) fn window_is_trusted(trusted: &[String], window: &UiWindow) -> bool {
    app_is_trusted_in(trusted, &window.app, window.app_id.as_deref())
}

/// 按当前加载配置判定窗口所属应用是否在信任名单
pub(crate) fn app_is_trusted<R: tauri::Runtime>(app: &AppHandle<R>, window: &UiWindow) -> bool {
    let cfg = crate::bot::load_config(app);
    window_is_trusted(&cfg.ui_trusted_apps, window)
}

/// 按当前加载配置判定应用显示名是否在信任名单（整屏命中只有应用名、无 bundle id）
pub(crate) fn app_name_is_trusted<R: tauri::Runtime>(app: &AppHandle<R>, app_name: &str) -> bool {
    let cfg = crate::bot::load_config(app);
    app_is_trusted_in(&cfg.ui_trusted_apps, app_name, None)
}

/// 设置页候选：当前可接管窗口里去重后的应用
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrustedAppCandidate {
    pub app: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub app_id: Option<String>,
}

/// 候选清单内核（纯函数）：去空、去重、按显示名稳定排序
pub(crate) fn trusted_app_candidates_from_windows(
    windows: &[UiWindow],
) -> Vec<TrustedAppCandidate> {
    let mut out: Vec<TrustedAppCandidate> = windows
        .iter()
        .filter_map(|w| {
            let app = w.app.trim();
            if app.is_empty() {
                return None;
            }
            let app_id = w
                .app_id
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            Some(TrustedAppCandidate {
                app: app.to_string(),
                app_id,
            })
        })
        .collect();
    out.sort_by(|a, b| {
        a.app
            .to_lowercase()
            .cmp(&b.app.to_lowercase())
            .then_with(|| a.app.cmp(&b.app))
            .then_with(|| a.app_id.cmp(&b.app_id))
    });
    out.dedup();
    out
}

/// 列出当前窗口所属应用（设置页信任应用候选；仅需辅助功能权限，不依赖
/// UI 自动化总开关已打开——配置信任名单本身就是总开关打开前的事）
#[tauri::command]
pub fn ui_trusted_app_candidates() -> Result<Vec<TrustedAppCandidate>, String> {
    crate::ui::list_windows().map(|ws| trusted_app_candidates_from_windows(&ws))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn win(app: &str, app_id: Option<&str>) -> UiWindow {
        UiWindow {
            id: format!("{app}:{app_id:?}"),
            app: app.into(),
            app_id: app_id.map(str::to_string),
            pid: 1,
            title: "窗口".into(),
            focused: false,
        }
    }

    #[test]
    fn trust_matches_app_name_or_identifier_exactly() {
        let trusted = vec![
            "微信".to_string(),
            "com.google.Chrome".to_string(),
            "  Finder  ".to_string(),
        ];
        assert!(app_is_trusted_in(
            &trusted,
            "Google Chrome",
            Some("com.google.Chrome")
        ));
        assert!(
            !app_is_trusted_in(&trusted, "Google Chrome", Some("com.brave.Browser")),
            "仅有名字片段（Chrome）不得命中"
        );
        assert!(app_is_trusted_in(&trusted, "微信", None));
        assert!(app_is_trusted_in(&trusted, "Finder", None));
        assert!(!app_is_trusted_in(&trusted, "finder", None));
        assert!(!app_is_trusted_in(&trusted, "Google Chrome", None));
        assert!(!app_is_trusted_in(&[], "微信", None));
        assert!(!app_is_trusted_in(&["".to_string()], "微信", None));
        // 整屏命中只带应用名：显示名精确匹配即可命中，不做大小写/子串放宽
        assert!(app_is_trusted_in(&trusted, "Finder", None));
        assert!(!app_is_trusted_in(&trusted, "find", None));
    }

    #[test]
    fn candidates_dedupe_and_keep_identifier() {
        let windows = vec![
            win("Google Chrome", Some("com.google.Chrome")),
            win("Google Chrome", Some("com.google.Chrome")),
            win("Finder", None),
            win("  ", None),
        ];
        let got = trusted_app_candidates_from_windows(&windows);
        assert_eq!(
            got,
            vec![
                TrustedAppCandidate {
                    app: "Finder".into(),
                    app_id: None
                },
                TrustedAppCandidate {
                    app: "Google Chrome".into(),
                    app_id: Some("com.google.Chrome".into())
                },
            ],
            "候选去重、按显示名排序并带上 bundle id"
        );
    }
}
