//! 整库备份与恢复的锚点测试。
//!
//! 全部打 pub(crate) 内核且零共享状态：backup_core_in 对测试自建的库文件做
//! 快照（不碰每进程共享测试库，不跟并行写者互踩）；restore/apply 是纯目录
//! 内核。命令层依赖具体 Wry 句柄，不可直调。

use crate::db::backup::{
    apply_pending_restore_in, backup_core_in, inspect_core, restore_stage_in, ApplyRestoreOutcome,
    BackupManifest, PackagedDb, SecretSlot,
};
use rusqlite::Connection;
use std::io::Write;

fn stub_secrets() -> Vec<SecretSlot> {
    vec![SecretSlot {
        slot: "api-key".to_string(),
        label: "主模型 API Key".to_string(),
        configured: false,
    }]
}

/// 测试自建源库：文件库 + 一张 tasks 表 + 一行锚点数据
fn own_db(dir: &std::path::Path) -> Connection {
    let conn = Connection::open(dir.join("src.db")).unwrap();
    conn.execute_batch(
        "CREATE TABLE tasks (id TEXT PRIMARY KEY, title TEXT NOT NULL, col TEXT NOT NULL);
         INSERT INTO tasks (id, title, col) VALUES ('t-bk','备份锚点','todo');",
    )
    .unwrap();
    conn
}

#[test]
fn backup_and_inspect_roundtrip() {
    let dir = tempfile::tempdir().unwrap();
    let conn = own_db(dir.path());
    let target = dir.path().join("out").join("wmessage-backup.zip");
    let report = backup_core_in(&conn, dir.path(), &target, stub_secrets()).unwrap();
    assert_eq!(report.entries, 2, "包 = manifest + db 两个条目");
    assert!(report.total_bytes > 0);
    assert_eq!(report.table_kinds, 1, "自建库只有 tasks 一张表");
    assert_eq!(report.tables_total_rows, 1);
    let preview = inspect_core(&target).unwrap();
    // 自建库没落版本戳 → user_version 0 ≠ 当前 SCHEMA_VERSION：预览必须如实报
    assert!(
        !preview.schema_version_matches,
        "跨版本备份必须标 schema_version_matches=false"
    );
    assert_eq!(preview.integrity, "quick_check:ok");
    let tasks_rows = preview
        .tables
        .iter()
        .find(|t| t.name == "tasks")
        .map(|t| t.rows)
        .unwrap_or(0);
    assert_eq!(tasks_rows, 1, "锚点行必须反映在行数清单里");
    assert!(
        preview
            .coverage
            .iter()
            .any(|c| c.key == "secrets" && !c.included),
        "密钥未含必须如实标注"
    );
    assert_eq!(preview.secrets_reentry.len(), 1, "注入桩清单原样进包");
}

#[test]
fn tampered_package_is_rejected_by_inspect_and_restore() {
    // 手工造「manifest 声明 sha ≠ 实际 db 内容」的包：校验闸必须拒收。
    // （不翻真实包的字节——deflate/中央目录有冗余位，翻转未必可检）
    use sha2::Digest;
    let dir = tempfile::tempdir().unwrap();
    let bad = dir.path().join("bad.zip");
    let manifest = BackupManifest {
        format: crate::db::backup::BACKUP_FORMAT.to_string(),
        format_version: crate::db::backup::BACKUP_FORMAT_VERSION,
        exported_at: 1,
        exported_by: crate::db::backup::ExportedBy {
            app_version: "test".to_string(),
            platform: "test".to_string(),
        },
        schema_version: 1,
        db: PackagedDb {
            file_name: "wmessage.db".to_string(),
            bytes: 9,
            sha256: {
                let mut h = sha2::Sha256::new();
                h.update(b"good-content");
                format!("{:x}", h.finalize())
            },
            integrity: "quick_check:ok".to_string(),
        },
        tables: vec![],
        coverage: vec![],
        secrets_reentry: vec![],
    };
    let file = std::fs::File::create(&bad).unwrap();
    let mut zw = zip::ZipWriter::new(file);
    let opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    zw.start_file("manifest.json", opts).unwrap();
    zw.write_all(serde_json::to_string(&manifest).unwrap().as_bytes())
        .unwrap();
    zw.start_file("wmessage.db", opts).unwrap();
    zw.write_all(b"tampered!").unwrap();
    zw.finish().unwrap();

    assert!(inspect_core(&bad).is_err(), "sha 不符的包预览必须拒收");
    let flags = dir.path().join("flags");
    let staged = restore_stage_in(dir.path(), &flags, &bad);
    assert!(staged.is_err(), "sha 不符的包暂存必须拒收");
    assert!(
        !dir.path().join("wmessage.db.pending-restore").exists(),
        "拒收后不得残留 pending 暂存件"
    );
}

#[test]
fn restore_stage_writes_pending_and_flag() {
    let dir = tempfile::tempdir().unwrap();
    let conn = own_db(dir.path());
    let target = dir.path().join("wmessage-backup.zip");
    backup_core_in(&conn, dir.path(), &target, stub_secrets()).unwrap();

    let flags = dir.path().join("flags");
    let staged = restore_stage_in(dir.path(), &flags, &target).unwrap();
    assert!(staged.staged && staged.restart_required);

    let pending = dir.path().join("wmessage.db.pending-restore");
    assert!(pending.exists(), "暂存件必须落地");
    let flag = std::fs::read_to_string(flags.join("db-restore-pending.flag")).unwrap();
    assert!(flag.contains("pending-restore"), "标记必须指向暂存件");
    assert!(flag.contains("sha256"), "标记必须带校验值");
    // 暂存件就是备份时点的那份库：锚点行必须在
    let staged_conn = Connection::open(&pending).unwrap();
    let n: i64 = staged_conn
        .query_row("SELECT COUNT(*) FROM tasks WHERE id='t-bk'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(n, 1, "暂存件必须与备份内容一致");
}

// ── apply_pending_restore_in 纯内核：启动替换语义 ─────────────────────────

/// 造一个「旧库 + 边车 + 暂存件 + 标记」齐备的目录
fn setup_swap_fixture(dir: &std::path::Path, old_content: &[u8], new_content: &[u8]) {
    let flags = dir.join("flags");
    std::fs::write(dir.join("wmessage.db"), old_content).unwrap();
    std::fs::write(dir.join("wmessage.db-wal"), b"old-wal").unwrap();
    std::fs::write(dir.join("wmessage.db-shm"), b"old-shm").unwrap();
    std::fs::write(dir.join("wmessage.db.pending-restore"), new_content).unwrap();
    use sha2::Digest;
    let mut h = sha2::Sha256::new();
    h.update(new_content);
    let sha = format!("{:x}", h.finalize());
    std::fs::create_dir_all(&flags).unwrap();
    std::fs::write(
        flags.join("db-restore-pending.flag"),
        format!("{{\"file\":\"wmessage.db.pending-restore\",\"sha256\":\"{sha}\"}}"),
    )
    .unwrap();
}

#[test]
fn apply_restore_swaps_db_and_keeps_prerestore_backup() {
    let dir = tempfile::tempdir().unwrap();
    setup_swap_fixture(dir.path(), b"old-db", b"new-db");
    let flags = dir.path().join("flags");
    let outcome = apply_pending_restore_in(dir.path(), &flags);
    assert!(matches!(outcome, ApplyRestoreOutcome::Applied));
    assert_eq!(
        std::fs::read(dir.path().join("wmessage.db")).unwrap(),
        b"new-db".to_vec(),
        "新库必须落位"
    );
    assert!(
        !dir.path().join("wmessage.db-wal").exists(),
        "旧边车必须随旧库走"
    );
    assert!(
        !dir.path().join("wmessage.db-shm").exists(),
        "旧边车必须随旧库走"
    );
    assert_eq!(
        std::fs::read(dir.path().join("wmessage.db.pre-restore")).unwrap(),
        b"old-db".to_vec(),
        "旧库让位单代保底"
    );
    assert!(
        !flags.join("db-restore-pending.flag").exists(),
        "标记必须清掉"
    );
}

#[test]
fn apply_restore_without_old_db_still_applies() {
    let dir = tempfile::tempdir().unwrap();
    setup_swap_fixture(dir.path(), b"old-db", b"new-db");
    std::fs::remove_file(dir.path().join("wmessage.db")).unwrap();
    let flags = dir.path().join("flags");
    let outcome = apply_pending_restore_in(dir.path(), &flags);
    assert!(matches!(outcome, ApplyRestoreOutcome::Applied));
    assert_eq!(
        std::fs::read(dir.path().join("wmessage.db")).unwrap(),
        b"new-db".to_vec()
    );
}

#[test]
fn apply_restore_rejects_sha_mismatch_and_cleans_up() {
    let dir = tempfile::tempdir().unwrap();
    setup_swap_fixture(dir.path(), b"old-db", b"new-db");
    let flags = dir.path().join("flags");
    // 标记里的 sha 是 new-db 的；把暂存件改成别的 → sha 不符
    std::fs::write(dir.path().join("wmessage.db.pending-restore"), b"tampered").unwrap();
    let outcome = apply_pending_restore_in(dir.path(), &flags);
    assert!(matches!(outcome, ApplyRestoreOutcome::Rejected));
    assert_eq!(
        std::fs::read(dir.path().join("wmessage.db")).unwrap(),
        b"old-db".to_vec(),
        "生产库必须原样未动"
    );
    assert!(
        !dir.path().join("wmessage.db.pending-restore").exists(),
        "暂存件必须清掉"
    );
    assert!(
        !flags.join("db-restore-pending.flag").exists(),
        "标记必须清掉"
    );
}

#[test]
fn apply_restore_with_missing_staged_file_is_already_applied() {
    let dir = tempfile::tempdir().unwrap();
    setup_swap_fixture(dir.path(), b"old-db", b"new-db");
    std::fs::remove_file(dir.path().join("wmessage.db.pending-restore")).unwrap();
    let flags = dir.path().join("flags");
    let outcome = apply_pending_restore_in(dir.path(), &flags);
    assert!(matches!(outcome, ApplyRestoreOutcome::AlreadyApplied));
    assert_eq!(
        std::fs::read(dir.path().join("wmessage.db")).unwrap(),
        b"old-db".to_vec(),
        "旧库未被动过"
    );
    assert!(
        !flags.join("db-restore-pending.flag").exists(),
        "标记必须收尾清掉"
    );
}

#[test]
fn apply_restore_without_flag_is_idle() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("wmessage.db"), b"old-db").unwrap();
    let flags = dir.path().join("flags");
    std::fs::create_dir_all(&flags).unwrap();
    let outcome = apply_pending_restore_in(dir.path(), &flags);
    assert!(matches!(outcome, ApplyRestoreOutcome::Idle));
    assert_eq!(
        std::fs::read(dir.path().join("wmessage.db")).unwrap(),
        b"old-db".to_vec()
    );
}

#[test]
fn apply_restore_with_garbage_flag_is_rejected() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("wmessage.db"), b"old-db").unwrap();
    let flags = dir.path().join("flags");
    std::fs::create_dir_all(&flags).unwrap();
    std::fs::write(flags.join("db-restore-pending.flag"), "not-json").unwrap();
    let outcome = apply_pending_restore_in(dir.path(), &flags);
    assert!(matches!(outcome, ApplyRestoreOutcome::Rejected));
    assert!(
        !flags.join("db-restore-pending.flag").exists(),
        "损坏标记必须清掉"
    );
    assert_eq!(
        std::fs::read(dir.path().join("wmessage.db")).unwrap(),
        b"old-db".to_vec()
    );
}

// ── 数据导出内核 ──────────────────────────────────────────────────────────

use crate::db::backup::{export_chat_json, export_jobs_json};

#[test]
fn export_chat_json_covers_sessions_and_messages_in_order() {
    let conn = crate::db::test_conn(&[crate::db::bot_history::BOT_MESSAGES_DDL]);
    conn.execute_batch(
        "CREATE TABLE bot_sessions (
           id TEXT PRIMARY KEY, title TEXT NOT NULL, created_at INTEGER NOT NULL,
           updated_at INTEGER NOT NULL, is_subagent INTEGER NOT NULL DEFAULT 0,
           onion_config TEXT, onion_max_turn INTEGER);
         INSERT INTO bot_sessions (id, title, created_at, updated_at, is_subagent)
           VALUES ('s1','主会话', 10, 20, 0);
         INSERT INTO bot_messages (session_id, role, content, created_at, ord)
           VALUES ('s1','user','你好', 11, 1);
         INSERT INTO bot_messages (session_id, role, content, created_at, ord)
           VALUES ('s1','assistant','你好！', 12, 2);",
    )
    .unwrap();
    let (json, count) = export_chat_json(&conn).unwrap();
    assert_eq!(count, 3, "1 会话 + 2 消息");
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(v["version"], 1);
    assert_eq!(v["sessions"][0]["title"], "主会话");
    assert_eq!(v["messages"].as_array().unwrap().len(), 2);
    assert_eq!(v["messages"][0]["role"], "user");
    assert_eq!(v["messages"][1]["content"], "你好！");
}

#[test]
fn export_jobs_json_envelope_shape() {
    let conn = crate::db::test_conn(&[
        crate::db::schedule_jobs::SCHEDULED_JOBS_DDL,
        crate::db::reminders::REMINDERS_DDL,
    ]);
    let (json, count) = export_jobs_json(&conn).unwrap();
    assert_eq!(count, 0, "空表 = 零行导出");
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(v["version"], 1);
    assert_eq!(v["jobs"].as_array().unwrap().len(), 0);
    assert_eq!(v["reminders"].as_array().unwrap().len(), 0);
}

// ── 备份目标路径闸与原子写 ────────────────────────────────────────────────

use crate::db::backup::validate_backup_target;

#[test]
fn backup_target_gate_rejects_traversal_missing_parent_and_symlink() {
    let dir = tempfile::tempdir().unwrap();
    let ok = dir.path().join("backup.zip");
    assert!(validate_backup_target(&ok).is_ok());

    assert!(validate_backup_target(std::path::Path::new("")).is_err());
    assert!(
        validate_backup_target(&dir.path().join("..").join("escape.zip")).is_err(),
        ".. 组件必须拒绝"
    );
    assert!(
        validate_backup_target(&dir.path().join("missing-sub").join("backup.zip")).is_err(),
        "父目录不存在必须拒绝"
    );
    let as_dir = dir.path().join("is-dir");
    std::fs::create_dir_all(&as_dir).unwrap();
    assert!(
        validate_backup_target(&as_dir).is_err(),
        "目标是目录必须拒绝"
    );

    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        let real = dir.path().join("real.zip");
        std::fs::write(&real, b"keep").unwrap();
        let link = dir.path().join("link.zip");
        symlink(&real, &link).unwrap();
        assert!(validate_backup_target(&link).is_err(), "符号链目标必须拒绝");
    }
}

#[test]
fn backup_write_failure_keeps_existing_target_intact() {
    let dir = tempfile::tempdir().unwrap();
    let conn = own_db(dir.path());
    let work = dir.path().join("work");
    let out = dir.path().join("out");
    std::fs::create_dir_all(&work).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    let target = out.join("wmessage-backup.zip");
    std::fs::write(&target, b"old-complete-backup").unwrap();

    // 目标目录只读 → 临时文件创建失败 → 旧备份必须原样保留、不留 .tmp
    let mut perms = std::fs::metadata(&out).unwrap().permissions();
    perms.set_readonly(true);
    std::fs::set_permissions(&out, perms).unwrap();
    let r = backup_core_in(&conn, &work, &target, stub_secrets());
    let mut perms = std::fs::metadata(&out).unwrap().permissions();
    #[allow(clippy::permissions_set_readonly_false)]
    perms.set_readonly(false);
    std::fs::set_permissions(&out, perms).unwrap();

    assert!(r.is_err(), "只读目标目录下备份应失败");
    assert_eq!(
        std::fs::read(&target).unwrap(),
        b"old-complete-backup".to_vec(),
        "失败不得截断或覆盖已有同名备份"
    );
    let tmp_residue: Vec<_> = std::fs::read_dir(&out)
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
        .collect();
    assert!(tmp_residue.is_empty(), "临时文件不得残留：{tmp_residue:?}");
}
