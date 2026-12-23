//! 路径解析 + 日志轮转 + 原子写 + 数据目录命令面

use std::path::PathBuf;

use crate::error::{CommandError, CommandResult};

/// 数据目录：恒为 `app_data_dir()`（安装版落点）。便携模式已退役——
/// 数据目录与程序目录彻底分离，程序目录的卸载/升级不再牵连数据；
/// 解析细节（cargo target 分流 / temp 兜底）见 `crate::paths::probe_log_dir`
pub fn db_dir<R: tauri::Runtime>(app: &tauri::AppHandle<R>) -> std::path::PathBuf {
    crate::paths::probe_log_dir(app)
}

/// 数据目录（供本地 HTTP API 存 token 等附属文件）
pub fn data_dir<R: tauri::Runtime>(app: &tauri::AppHandle<R>) -> PathBuf {
    db_dir(app)
}

/// 程序模块根目录：data_dir/apps，apps 模块与 AI_Gen_Files 平级
/// （用户数据一部分；设计稿 `docs/APPS-DESIGN-2026-10-15.md` §2）
pub fn apps_root<R: tauri::Runtime>(app: &tauri::AppHandle<R>) -> PathBuf {
    data_dir(app).join("apps")
}

/// 程序模块单 app 目录：data_dir/apps/<app.id>/，与 `apps.rs::App` 字段
/// 一一对应（M1 起即定，AI 写代码据此契约）
pub fn app_dir_of<R: tauri::Runtime>(app: &tauri::AppHandle<R>, app_id: &str) -> PathBuf {
    apps_root(app).join(app_id)
}

/// AI 产物目录唯一入口：data_dir/AI_Gen_Files，解析即建
pub fn gen_dir<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
) -> std::io::Result<std::path::PathBuf> {
    let dir = data_dir(app).join("AI_Gen_Files");
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

/// 在系统文件管理器里打开数据目录（排障入口：核对是否打开了错误的库）；
/// 返回目录路径供前端提示
#[tauri::command]
pub fn db_open_data_dir<R: tauri::Runtime>(app: tauri::AppHandle<R>) -> CommandResult<String> {
    let path = data_dir(&app);
    use tauri_plugin_opener::OpenerExt;
    app.opener()
        .open_path(path.to_string_lossy().into_owned(), None::<&str>)
        .map_err(|e| CommandError::IoError(format!("打开数据目录失败：{e}")))?;
    Ok(path.to_string_lossy().into_owned())
}

/// 日志轮转阈值：bot.log 家族（audit / py / ratelimit / migration 旁路写入点）
/// 共用 5 MB，超过即让位。各写点不得自写字面量——阈值不一致时轮转行为会劈叉。
pub(crate) const LOG_ROTATE_BYTES: u64 = 5 * 1024 * 1024;

/// 日志轮转：超过 size_limit 字节就整体改名让位，保留两代历史
/// （`X.log.old` → 再超限时挪到 `X.log.old.1`，最老一代被覆盖挤出）。
/// bot/api/migration 日志与 py、bot-config 两个旁路写入点共用本函数，
/// 代数提升对它们同时生效。rename 失败静默：双写者并发轮转最坏 =
/// 当次不轮转下次调用补上，无数据破坏（与原单代版同容错契约）。
pub fn rotate_log_if_large(path: &std::path::Path, size_limit: u64) {
    if let Ok(md) = std::fs::metadata(path) {
        if md.len() > size_limit {
            let old = path.with_extension("log.old");
            if old.exists() {
                let older = path.with_extension("log.old.1");
                let _ = std::fs::rename(&old, &older);
            }
            let _ = std::fs::rename(path, &old);
        }
    }
}

/// 原子写内核：写 tmp → fsync → rename → 父目录 fsync（unix best-effort）。
///
/// tmp 路径由调用方给——命名策略各调用方不同（db 侧 `{name}.tmp`，配置侧带 pid+seq
/// 防并发撕裂），但落盘顺序与耐久保证只有这一份。**fsync 是实质**：rename 只保证
/// 名字切换原子，断电时数据可能还在页缓存里，rename 完就是「名字在、内容不在」。
/// 任一步失败都清掉 tmp，不留垃圾。
pub(crate) fn atomic_write_via_tmp(
    tmp: &std::path::Path,
    path: &std::path::Path,
    contents: &[u8],
) -> std::io::Result<()> {
    use std::io::Write;
    let write_result = (|| {
        let mut f = std::fs::File::create(tmp)?;
        f.write_all(contents)?;
        f.sync_all()
    })();
    if write_result.is_err() {
        let _ = std::fs::remove_file(tmp);
        return write_result;
    }
    if let Err(e) = std::fs::rename(tmp, path) {
        let _ = std::fs::remove_file(tmp);
        return Err(e);
    }
    // rename 原子但不耐久：fsync 父目录兜底（best-effort；Windows 目录句柄不支持，仅 unix）
    #[cfg(unix)]
    if let Some(dir) = path.parent() {
        if let Err(e) = std::fs::File::open(dir).and_then(|d| d.sync_all()) {
            eprintln!("[db] 目录 fsync 失败：{} path={}", e, dir.display());
        }
    }
    Ok(())
}

/// 原子写文件——先写同目录 tmp 再 rename 覆盖目标（内核带 fsync，见
/// `atomic_write_via_tmp`）
pub(crate) fn atomic_write(path: &std::path::Path, contents: &str) -> Result<(), String> {
    atomic_write_bytes(path, contents.as_bytes())
}

/// 字节版原子写（二进制产物/删除快照用——文本版委托本函数，语义完全一致）
pub(crate) fn atomic_write_bytes(path: &std::path::Path, contents: &[u8]) -> Result<(), String> {
    let file_name = path
        .file_name()
        .ok_or_else(|| format!("无效的目标路径：{}", path.display()))?;
    let tmp = path.with_file_name(format!("{}.tmp", file_name.to_string_lossy()));
    atomic_write_via_tmp(&tmp, path, contents)
        .map_err(|e| format!("原子写失败（{}）：{e}", path.display()))
}

#[cfg(test)]
mod atomic_write_tmp_tests {
    use super::*;

    /// rename 失败（dst 为目录）→ tmp 不残留（不留 .tmp 垃圾）
    #[test]
    fn atomic_write_rename_failure_cleans_tmp() {
        let dir = std::env::temp_dir().join(format!("wm-aw-tmp-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let dst = dir.join("target"); // 目录：rename 必败
        std::fs::create_dir_all(&dst).unwrap();

        let r = atomic_write(&dst, "content");

        assert!(r.is_err(), "rename 到目录必须失败");
        let residue: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().contains(".tmp"))
            .collect();
        assert!(residue.is_empty(), "tmp 不得残留：{residue:?}");
        std::fs::remove_dir_all(&dir).ok();
    }

    /// 内核直打（调用方自带 tmp 路径——配置侧用的就是 pid+seq 那种命名）：内容逐字节
    /// 落地、tmp 不残留；rename 失败时**调用方给的那个** tmp 也必须清掉。两个包装
    /// （db 侧 `{name}.tmp`、配置侧 pid+seq）共用这个内核，清场契约只此一份。
    #[test]
    fn atomic_write_via_tmp_honors_injected_tmp_path() {
        let dir = tempfile::tempdir().unwrap();
        let dst = dir.path().join("cfg.json");
        let tmp = dir.path().join("cfg.json.4242.0.tmp");

        atomic_write_via_tmp(&tmp, &dst, b"{\"v\":1}").unwrap();
        assert_eq!(std::fs::read(&dst).unwrap(), b"{\"v\":1}".to_vec());
        assert!(!tmp.exists(), "成功路径不得残留 tmp");

        // 目标占成目录 → rename 必败 → 调用方给的 tmp 必须清掉
        let blocked = dir.path().join("blocked");
        std::fs::create_dir_all(&blocked).unwrap();
        let tmp2 = dir.path().join("blocked.4242.1.tmp");
        assert!(
            atomic_write_via_tmp(&tmp2, &blocked, b"x").is_err(),
            "rename 到目录必须失败"
        );
        assert!(
            !tmp2.exists(),
            "rename 失败不得残留 tmp：{}",
            tmp2.display()
        );
    }
}

#[cfg(test)]
mod rotate_tests {
    use super::*;

    /// 未超限不轮转；超限后主文件让位 .old
    #[test]
    fn rotate_only_when_over_limit() {
        let tmp = tempfile::tempdir().unwrap();
        let log = tmp.path().join("bot.log");
        std::fs::write(&log, "small").unwrap();
        rotate_log_if_large(&log, 100);
        assert!(log.exists(), "未超限不得轮转");
        assert!(!tmp.path().join("bot.log.old").exists());

        std::fs::write(&log, "0123456789abcdef").unwrap(); // 16 > 10
        rotate_log_if_large(&log, 10);
        assert!(!log.exists(), "超限后主文件应让位");
        assert_eq!(
            std::fs::read_to_string(tmp.path().join("bot.log.old")).unwrap(),
            "0123456789abcdef"
        );
    }

    /// 连滚三次：.old 挪到 .old.1（第一代），.old 是上一代，最老一代被挤出
    #[test]
    fn rotate_keeps_two_history_generations() {
        let tmp = tempfile::tempdir().unwrap();
        let log = tmp.path().join("bot.log");
        for gen in ["gen0", "gen1", "gen2"] {
            std::fs::write(&log, format!("{gen}-0123456789")).unwrap();
            rotate_log_if_large(&log, 10);
        }
        assert!(!log.exists(), "轮转后主文件让位（下次写入重建）");
        assert_eq!(
            std::fs::read_to_string(tmp.path().join("bot.log.old")).unwrap(),
            "gen2-0123456789"
        );
        assert_eq!(
            std::fs::read_to_string(tmp.path().join("bot.log.old.1")).unwrap(),
            "gen1-0123456789"
        );
        assert!(
            !tmp.path().join("bot.log.old.2").exists(),
            "只保两代，更早历史应被挤出"
        );
    }
}

#[cfg(test)]
mod gen_dir_tests {
    use super::*;

    /// 产物目录唯一入口解析即建：调用方拿到路径时目录已在。
    #[test]
    fn gen_dir_creates_directory_on_resolve() {
        let app = tauri::test::mock_app();
        let dir = gen_dir(app.handle()).expect("产物目录解析应成功");
        assert_eq!(
            dir.file_name().and_then(|n| n.to_str()),
            Some("AI_Gen_Files")
        );
        assert!(dir.is_dir(), "产物目录解析即建");
    }
}
