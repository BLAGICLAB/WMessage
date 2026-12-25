//! 留痕截图（`AI_Gen_Files/wm-ui-*.png` 与 `wm-screen-*.png`）的占用统计与
//! 一键清除。
//!
//! 六件套每次动作前后落盘的留痕截图走 `wm-ui-` 前缀，`screenshot` 工具每次
//! 整屏截图落盘走 `wm-screen-` 前缀；本模块只碰这两类文件，不动产物目录里的
//! 其它文件。语音动作后反馈截图已改为内存直传、不落盘（旧版本遗留的
//! `wm-ui-vc-settle-*.png` 仍按 `wm-ui-*.png` 归入清理范围）。

use std::path::Path;

use tauri::AppHandle;

use crate::error::{CommandError, CommandResult};

/// 留痕截图占用（张数 + 字节）
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TraceShotsInfo {
    pub count: u64,
    pub bytes: u64,
}

fn is_trace_shot(name: &str) -> bool {
    (name.starts_with("wm-ui-") || name.starts_with("wm-screen-")) && name.ends_with(".png")
}

/// 统计目录里的留痕截图数量与体积（目录不存在返回 0）
pub(crate) fn trace_shots_info_in(dir: &Path) -> std::io::Result<TraceShotsInfo> {
    let mut info = TraceShotsInfo { count: 0, bytes: 0 };
    let entries = match std::fs::read_dir(dir) {
        Ok(it) => it,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(info),
        Err(e) => return Err(e),
    };
    for entry in entries {
        let entry = entry?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if !is_trace_shot(name) {
            continue;
        }
        // file_type 不跟随符号链接：坏链接 / 目录 / FIFO 直接跳过，不让整次统计报错
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if !file_type.is_file() {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        info.count += 1;
        info.bytes += meta.len();
    }
    Ok(info)
}

/// 删除目录里的留痕截图，返回删除张数（目录不存在返回 0）
pub(crate) fn clear_trace_shots_in(dir: &Path) -> std::io::Result<u64> {
    let mut removed = 0u64;
    let entries = match std::fs::read_dir(dir) {
        Ok(it) => it,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(e) => return Err(e),
    };
    for entry in entries {
        let entry = entry?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if !is_trace_shot(name) {
            continue;
        }
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if !file_type.is_file() {
            continue;
        }
        std::fs::remove_file(entry.path())?;
        removed += 1;
    }
    Ok(removed)
}

#[tauri::command]
pub async fn vc_trace_shots_info<R: tauri::Runtime>(
    app: AppHandle<R>,
) -> CommandResult<TraceShotsInfo> {
    tauri::async_runtime::spawn_blocking(move || {
        let dir = crate::db::gen_dir(&app)
            .map_err(|e| CommandError::IoError(format!("打开产物目录失败：{e}")))?;
        trace_shots_info_in(&dir)
            .map_err(|e| CommandError::IoError(format!("统计留痕截图失败：{e}")))
    })
    .await
    .map_err(|e| CommandError::IoError(format!("统计留痕截图任务失败：{e}")))?
}

#[tauri::command]
pub async fn vc_trace_shots_clear<R: tauri::Runtime>(app: AppHandle<R>) -> CommandResult<u64> {
    tauri::async_runtime::spawn_blocking(move || {
        let dir = crate::db::gen_dir(&app)
            .map_err(|e| CommandError::IoError(format!("打开产物目录失败：{e}")))?;
        let before = trace_shots_info_in(&dir)
            .map_err(|e| CommandError::IoError(format!("统计留痕截图失败：{e}")))?;
        let removed = clear_trace_shots_in(&dir)
            .map_err(|e| CommandError::IoError(format!("清除留痕截图失败：{e}")))?;
        if removed > 0 {
            crate::audit::write_event(
                &app,
                crate::audit::AuditLevel::Info,
                "vc.trace_shots_clear",
                &[
                    ("removed", removed.to_string()),
                    ("bytes", before.bytes.to_string()),
                    ("user", crate::ui::os_user()),
                ],
            );
        }
        Ok(removed)
    })
    .await
    .map_err(|e| CommandError::IoError(format!("清除留痕截图任务失败：{e}")))?
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("wm-trace-shots-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("建临时目录");
        dir
    }

    /// 只统计/清除 wm-ui-*.png 与 wm-screen-*.png，不动产物目录其它文件与子目录
    #[test]
    fn info_and_clear_only_touch_trace_shots() {
        let dir = temp_dir("scan");
        std::fs::write(dir.join("wm-ui-before-1.png"), b"12345").expect("写留痕");
        // 旧版遗留的 settle 终帧文件仍属 wm-ui-*.png 清理范围
        std::fs::write(dir.join("wm-ui-vc-settle-2.png"), b"678").expect("写旧 settle");
        std::fs::write(
            dir.join("wm-screen-20261225-010203-004-000001.png"),
            b"screen",
        )
        .expect("写整屏截图");
        std::fs::write(dir.join("wm-screen-note.txt"), b"not png").expect("写非 png 整屏");
        std::fs::write(dir.join("report.txt"), b"keep").expect("写无关文件");
        std::fs::write(dir.join("wm-ui-note.txt"), b"not png").expect("写非 png");
        std::fs::create_dir(dir.join("wm-ui-dir.png")).expect("建同名目录");
        std::fs::create_dir(dir.join("wm-screen-dir.png")).expect("建整屏同名目录");

        let info = trace_shots_info_in(&dir).expect("统计");
        assert_eq!(
            info,
            TraceShotsInfo {
                count: 3,
                bytes: 14
            }
        );

        assert_eq!(clear_trace_shots_in(&dir).expect("清除"), 3);
        assert!(!dir.join("wm-ui-before-1.png").exists());
        assert!(!dir.join("wm-ui-vc-settle-2.png").exists());
        assert!(!dir
            .join("wm-screen-20261225-010203-004-000001.png")
            .exists());
        assert!(dir.join("report.txt").exists(), "无关文件不得删除");
        assert!(dir.join("wm-ui-note.txt").exists(), "非 png 不得删除");
        assert!(dir.join("wm-screen-note.txt").exists(), "非 png 不得删除");
        assert!(dir.join("wm-ui-dir.png").is_dir(), "目录不得删除");
        assert!(dir.join("wm-screen-dir.png").is_dir(), "目录不得删除");
        assert_eq!(
            trace_shots_info_in(&dir).expect("复统计"),
            TraceShotsInfo { count: 0, bytes: 0 }
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 坏符号链接不能拖垮统计 / 清理（按链接本身跳过，不跟随目标）
    #[cfg(unix)]
    #[test]
    fn broken_symlink_is_ignored() {
        let dir = temp_dir("symlink");
        std::fs::write(dir.join("wm-ui-ok.png"), b"12").expect("写留痕");
        std::os::unix::fs::symlink(dir.join("missing-target.png"), dir.join("wm-ui-broken.png"))
            .expect("建坏链接");
        let info = trace_shots_info_in(&dir).expect("坏链接不得让统计报错");
        assert_eq!(info, TraceShotsInfo { count: 1, bytes: 2 });
        assert_eq!(clear_trace_shots_in(&dir).expect("清除"), 1);
        assert!(
            dir.join("wm-ui-broken.png").symlink_metadata().is_ok(),
            "符号链接本身不删"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 目录不存在时返回 0 而不是报错
    #[test]
    fn missing_dir_reports_empty() {
        let dir = std::env::temp_dir().join(format!("wm-trace-none-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(
            trace_shots_info_in(&dir).expect("missing info"),
            TraceShotsInfo { count: 0, bytes: 0 }
        );
        assert_eq!(clear_trace_shots_in(&dir).expect("missing clear"), 0);
    }

    /// 接线守卫：清痕相关命令必须注册进 invoke_handler
    #[test]
    fn trace_shot_commands_are_registered() {
        let src = include_str!("../startup/commands.rs");
        assert!(src.contains("crate::vc::trace_shots::vc_trace_shots_info"));
        assert!(src.contains("crate::vc::trace_shots::vc_trace_shots_clear"));
    }
}
