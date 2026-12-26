//! 整库备份与恢复的锚点测试。
//!
//! 全部打 pub(crate) 内核且零共享状态：backup_core_in 对测试自建的库文件做
//! 快照（不碰每进程共享测试库，不跟并行写者互踩）；restore/apply 是纯目录
//! 内核。命令层依赖具体 Wry 句柄，不可直调。

use crate::db::backup::{
    apply_pending_restore_in, backup_core_in, db_backup_with_secrets, db_inspect_backup,
    db_restore, disk_usage_report_in, inspect_core, restore_stage_in, run_json_export,
    ApplyRestoreOutcome, BackupManifest, CoverageItem, PackagedDb, SecretSlot,
    EXTRACT_DB_MAX_BYTES, MANIFEST_MAX_BYTES,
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

/// 按给定清单与 db 条目的裸字节造一个包（绕开真实快照，专测读取闸）
fn write_zip(path: &std::path::Path, manifest: &BackupManifest, db_content: &[u8]) {
    let file = std::fs::File::create(path).unwrap();
    let mut zw = zip::ZipWriter::new(file);
    let opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    zw.start_file("manifest.json", opts).unwrap();
    zw.write_all(serde_json::to_string(manifest).unwrap().as_bytes())
        .unwrap();
    zw.start_file("wmessage.db", opts).unwrap();
    zw.write_all(db_content).unwrap();
    zw.finish().unwrap();
}

/// 与给定字节匹配的合法清单（sha/bytes 自洽）
fn manifest_for(db_content: &[u8]) -> BackupManifest {
    use sha2::Digest;
    let mut h = sha2::Sha256::new();
    h.update(db_content);
    BackupManifest {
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
            bytes: db_content.len() as u64,
            sha256: format!("{:x}", h.finalize()),
            integrity: "quick_check:ok".to_string(),
        },
        tables: vec![],
        coverage: vec![],
        secrets_reentry: vec![],
    }
}

/// 目录里残留的 .tmp 文件名清单
fn tmp_residue(dir: &std::path::Path) -> Vec<String> {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return vec![];
    };
    rd.filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".tmp"))
        .collect()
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
    assert!(
        tmp_residue(dir.path()).is_empty(),
        "失败后不得残留临时文件：{:?}",
        tmp_residue(dir.path())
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

#[test]
fn restore_stage_failure_keeps_previous_pending_and_flag() {
    let dir = tempfile::tempdir().unwrap();
    let conn = own_db(dir.path());
    let good = dir.path().join("good.zip");
    backup_core_in(&conn, dir.path(), &good, stub_secrets()).unwrap();
    drop(conn);
    let flags = dir.path().join("flags");
    restore_stage_in(dir.path(), &flags, &good).unwrap();

    let pending = dir.path().join("wmessage.db.pending-restore");
    let flag = flags.join("db-restore-pending.flag");
    let pending_before = std::fs::read(&pending).unwrap();
    let flag_before = std::fs::read(&flag).unwrap();

    // 包 B：sha 不符（解出校验阶段失败）
    let bad = dir.path().join("bad.zip");
    let mut manifest = manifest_for(b"good-content");
    manifest.db.sha256 = "0".repeat(64);
    write_zip(&bad, &manifest, b"tampered!");
    assert!(restore_stage_in(dir.path(), &flags, &bad).is_err());
    assert_eq!(
        std::fs::read(&pending).unwrap(),
        pending_before,
        "既有暂存件必须原样保留"
    );
    assert_eq!(
        std::fs::read(&flag).unwrap(),
        flag_before,
        "既有标记必须原样保留"
    );
    assert!(
        tmp_residue(dir.path()).is_empty(),
        "失败后不得残留临时文件：{:?}",
        tmp_residue(dir.path())
    );

    // 包 C：sha 对得上但 quick_check 失败（校验后半段失败）
    let garbage = b"not a sqlite database";
    let corrupt = dir.path().join("corrupt.zip");
    write_zip(&corrupt, &manifest_for(garbage), garbage);
    assert!(restore_stage_in(dir.path(), &flags, &corrupt).is_err());
    assert_eq!(std::fs::read(&pending).unwrap(), pending_before);
    assert_eq!(std::fs::read(&flag).unwrap(), flag_before);
    assert!(tmp_residue(dir.path()).is_empty());

    // 先前已确认暂存的 A 仍可生效
    let outcome = apply_pending_restore_in(dir.path(), &flags);
    assert!(matches!(outcome, ApplyRestoreOutcome::Applied));
    assert_eq!(
        std::fs::read(dir.path().join("wmessage.db")).unwrap(),
        pending_before
    );
    assert!(!pending.exists());
    assert!(!flag.exists());
}

#[test]
fn restore_stage_flag_failure_keeps_previous_staged_restore() {
    let dir = tempfile::tempdir().unwrap();
    let conn = own_db(dir.path());
    let good = dir.path().join("good.zip");
    backup_core_in(&conn, dir.path(), &good, stub_secrets()).unwrap();
    drop(conn);
    let flags = dir.path().join("flags");
    restore_stage_in(dir.path(), &flags, &good).unwrap();
    let pending = dir.path().join("wmessage.db.pending-restore");
    let flag = flags.join("db-restore-pending.flag");
    let pending_before = std::fs::read(&pending).unwrap();
    let flag_before = std::fs::read(&flag).unwrap();

    // 标记目录只读 → 写恢复标记失败，既有暂存件必须完好
    let mut perms = std::fs::metadata(&flags).unwrap().permissions();
    perms.set_readonly(true);
    std::fs::set_permissions(&flags, perms).unwrap();
    let r = restore_stage_in(dir.path(), &flags, &good);
    let mut perms = std::fs::metadata(&flags).unwrap().permissions();
    #[allow(clippy::permissions_set_readonly_false)]
    perms.set_readonly(false);
    std::fs::set_permissions(&flags, perms).unwrap();

    assert!(r.is_err(), "flags 目录只读时暂存应失败");
    assert_eq!(std::fs::read(&pending).unwrap(), pending_before);
    assert_eq!(std::fs::read(&flag).unwrap(), flag_before);
    assert!(
        tmp_residue(dir.path()).is_empty(),
        "数据目录不得残留临时文件：{:?}",
        tmp_residue(dir.path())
    );
    assert!(
        tmp_residue(&flags).is_empty(),
        "flags 目录不得残留临时文件：{:?}",
        tmp_residue(&flags)
    );
    assert!(matches!(
        apply_pending_restore_in(dir.path(), &flags),
        ApplyRestoreOutcome::Applied
    ));
}

#[test]
fn restore_stage_rejects_declared_oversized_or_mismatched_db() {
    let dir = tempfile::tempdir().unwrap();
    let flags = dir.path().join("flags");

    // 声明超过上限：无需真的造 1GiB 内容，闸在解包前先看清单
    let over_declared = dir.path().join("over-declared.zip");
    let mut manifest = manifest_for(b"small");
    manifest.db.bytes = EXTRACT_DB_MAX_BYTES + 1;
    write_zip(&over_declared, &manifest, b"small");
    assert!(
        inspect_core(&over_declared).is_err(),
        "声明超上限预览必须拒收"
    );
    assert!(
        restore_stage_in(dir.path(), &flags, &over_declared).is_err(),
        "声明超上限暂存必须拒收"
    );
    assert!(!dir.path().join("wmessage.db.pending-restore").exists());
    assert!(tmp_residue(dir.path()).is_empty());

    // 声明字节数与实际内容不符（声明大、实际小）
    let mismatch = dir.path().join("size-mismatch.zip");
    let mut manifest = manifest_for(b"small");
    manifest.db.bytes += 1;
    write_zip(&mismatch, &manifest, b"small");
    assert!(
        inspect_core(&mismatch).is_err(),
        "体积与声明不符预览必须拒收"
    );
    assert!(
        restore_stage_in(dir.path(), &flags, &mismatch).is_err(),
        "体积与声明不符暂存必须拒收"
    );
    assert!(!dir.path().join("wmessage.db.pending-restore").exists());
    assert!(tmp_residue(dir.path()).is_empty());
}

#[test]
fn oversized_manifest_is_rejected_without_writing_pending() {
    let dir = tempfile::tempdir().unwrap();
    let flags = dir.path().join("flags");
    let zip_path = dir.path().join("huge-manifest.zip");
    let mut manifest = manifest_for(b"x");
    manifest.coverage.push(CoverageItem {
        key: "pad".to_string(),
        label: "pad".to_string(),
        included: false,
        note: "x".repeat(MANIFEST_MAX_BYTES as usize),
    });
    assert!(
        serde_json::to_vec(&manifest).unwrap().len() as u64 > MANIFEST_MAX_BYTES,
        "测试夹具清单必须超过上限"
    );
    write_zip(&zip_path, &manifest, b"x");

    assert!(inspect_core(&zip_path).is_err(), "超大清单预览必须拒收");
    assert!(
        restore_stage_in(dir.path(), &flags, &zip_path).is_err(),
        "超大清单暂存必须拒收"
    );
    assert!(!dir.path().join("wmessage.db.pending-restore").exists());
    assert!(tmp_residue(dir.path()).is_empty());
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

// ── 占用统计内核（disk_usage_report 命令体） ────────────────────────────────

#[test]
fn disk_usage_report_sums_db_three_and_recurses_four_dirs() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    // 库三件合计；同目录其他文件不参与
    std::fs::write(root.join("wmessage.db"), vec![0u8; 100]).unwrap();
    std::fs::write(root.join("wmessage.db-wal"), vec![0u8; 20]).unwrap();
    std::fs::write(root.join("wmessage.db-shm"), vec![0u8; 7]).unwrap();
    std::fs::write(root.join("bot.log"), vec![0u8; 55]).unwrap();
    // 目录递归：子目录文件要计入
    std::fs::create_dir_all(root.join("AI_Gen_Files/sub")).unwrap();
    std::fs::write(root.join("AI_Gen_Files/a.txt"), vec![0u8; 10]).unwrap();
    std::fs::write(root.join("AI_Gen_Files/sub/b.txt"), vec![0u8; 5]).unwrap();
    std::fs::create_dir_all(root.join("apps")).unwrap();
    std::fs::write(root.join("apps/c.bin"), vec![0u8; 3]).unwrap();
    // overflow / checkpoints 缺失按 0

    let report = disk_usage_report_in(root);
    let keys: Vec<&str> = report.iter().map(|e| e.key.as_str()).collect();
    assert_eq!(
        keys,
        vec!["db", "gen_files", "apps", "overflow", "checkpoints"],
        "固定五条且顺序稳定"
    );
    let bytes = |key: &str| report.iter().find(|e| e.key == key).unwrap().bytes;
    assert_eq!(bytes("db"), 127, "库三件合计，不把 bot.log 算进去");
    assert_eq!(bytes("gen_files"), 15, "递归子目录");
    assert_eq!(bytes("apps"), 3);
    assert_eq!(bytes("overflow"), 0, "目录不存在按 0");
    assert_eq!(bytes("checkpoints"), 0, "目录不存在按 0");
    assert!(
        report.iter().all(|e| !e.label.is_empty()),
        "每项都要有展示标签"
    );

    // 空目录全 0
    let empty = tempfile::tempdir().unwrap();
    assert!(
        disk_usage_report_in(empty.path())
            .iter()
            .all(|e| e.bytes == 0),
        "空目录各项均 0"
    );
}

// ── 导出命令壳（run_json_export）与备份/恢复命令壳（P-25 / P-26） ──────────

/// 导出壳路径闸：坏路径在落盘前拒绝，不产生文件也不写审计
#[test]
fn run_json_export_rejects_bad_path_before_writing() {
    let app = tauri::test::mock_app();
    let dir = tempfile::tempdir().unwrap();
    let bad = dir.path().join("export.txt");
    let res = tauri::async_runtime::block_on(run_json_export(
        app.handle().clone(),
        bad.to_string_lossy().into_owned(),
        "bot_history_export",
        "聊天记录导出",
        |_| Ok(("{\"ok\":true}".to_string(), 1)),
    ));
    assert!(res.is_err(), "非 .json 后缀必须被路径闸拒绝");
    assert!(!bad.exists(), "被拒路径不得产生任何文件");
    assert!(
        !dir.path().join("export.txt.tmp").exists(),
        "不得留下临时文件"
    );
}

/// 导出壳 happy path：经 open_db 取连接、原子写落盘、返计数、写审计事件
#[test]
fn run_json_export_writes_json_and_audits_success() {
    let _serial = crate::db::lock::lock_or_recover(
        &crate::audit::BOT_LOG_TEST_LOCK,
        "db::tests::backup::run_json_export",
    );
    let app = tauri::test::mock_app();
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("history.json");
    let res = tauri::async_runtime::block_on(run_json_export(
        app.handle().clone(),
        target.to_string_lossy().into_owned(),
        "bot_history_export",
        "聊天记录导出",
        |conn| {
            // 闭包确实拿到可用连接（能执行查询）；共享测试库会被同进程并行
            // 用例写入会话行，不能拿 bot_messages 行数当「空库」读数——
            // 本用例验证的是导出壳的计数透传、原子落盘与审计。
            let tables: i64 = conn
                .query_row("SELECT COUNT(*) FROM sqlite_master", [], |r| r.get(0))
                .map_err(|e| e.to_string())?;
            assert!(tables > 0, "测试库 schema 应已建好");
            Ok(("{\"messages\":0}".to_string(), 0))
        },
    ))
    .unwrap();
    assert_eq!(res, 0, "闭包计数 0 必须原样透传");
    assert_eq!(
        std::fs::read_to_string(&target).unwrap(),
        "{\"messages\":0}",
        "JSON 必须完整落盘"
    );
    let log = std::fs::read_to_string(crate::db::data_dir(app.handle()).join("bot.log"))
        .unwrap_or_default();
    let hit = log
        .lines()
        .filter(|l| l.contains("bot_history_export") && l.contains("count=0"))
        .count();
    assert!(hit >= 1, "导出成功必须写审计事件（含 count）：{log}");
}

/// 备份/预览/恢复命令壳整链（MockRuntime + 注入密钥清单，不碰真实钥匙串）：
/// 备份落 zip → 预览 → 暂存恢复写 pending 标记 → 审计各留一行
#[test]
fn backup_inspect_restore_command_shell_roundtrip_and_audit() {
    let _serial = crate::db::lock::lock_or_recover(
        &crate::audit::BOT_LOG_TEST_LOCK,
        "db::tests::backup::command_shell",
    );
    let app = tauri::test::mock_app();
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("wmessage-backup.zip");
    let target_str = target.to_string_lossy().into_owned();

    let report = tauri::async_runtime::block_on(db_backup_with_secrets(
        app.handle().clone(),
        target_str.clone(),
        |_| stub_secrets(),
    ))
    .expect("备份命令壳应成功");
    assert_eq!(report.entries, 2, "zip 恰含 manifest + db 两个条目");
    assert!(target.is_file(), "备份包必须落盘");
    assert_eq!(report.secrets_total, 1, "注入的密钥清单原样进报告");
    assert_eq!(report.secrets_configured, 0);

    // 空路径在壳入口就被拒，不跑备份内核
    let empty = tauri::async_runtime::block_on(db_backup_with_secrets(
        app.handle().clone(),
        String::new(),
        |_| stub_secrets(),
    ));
    assert!(empty.is_err(), "空 targetPath 必须拒绝");

    let preview =
        tauri::async_runtime::block_on(db_inspect_backup(app.handle().clone(), target_str.clone()))
            .expect("预览命令壳应成功");
    assert!(preview.schema_version_matches, "同版本库预览应标版本匹配");
    assert_eq!(preview.integrity, "quick_check:ok");
    assert!(
        preview.tables.iter().any(|t| t.name == "tasks"),
        "预览表清单应含 tasks"
    );

    let staged =
        tauri::async_runtime::block_on(db_restore(app.handle().clone(), target_str.clone()))
            .expect("恢复暂存命令壳应成功");
    assert!(staged.staged && staged.restart_required);
    assert!(staged.db_bytes > 0);
    let data_dir = crate::db::data_dir(app.handle());
    let pending = data_dir.join("wmessage.db.pending-restore");
    let flag = crate::paths::flags_dir(app.handle()).join("db-restore-pending.flag");
    assert!(pending.is_file(), "暂存恢复落 pending 库");
    assert!(flag.is_file(), "暂存恢复落 flags 标记");

    // 清理本用例在共享测试数据目录留下的恢复暂存（避免污染其他用例）
    let _ = std::fs::remove_file(&pending);
    let _ = std::fs::remove_file(&flag);

    // 失败路径：恢复不存在的包 → Err 且审计 restore_staged_failed
    let missing = dir.path().join("missing.zip");
    let failed = tauri::async_runtime::block_on(db_restore(
        app.handle().clone(),
        missing.to_string_lossy().into_owned(),
    ));
    assert!(failed.is_err(), "坏路径恢复必须失败");

    let log = std::fs::read_to_string(crate::db::data_dir(app.handle()).join("bot.log"))
        .unwrap_or_default();
    for needle in [
        "db.backup",
        "db.backup_inspected",
        "db.restore_staged",
        "db.restore_staged_failed",
    ] {
        assert!(log.contains(needle), "应记审计 {needle}：{log}");
    }
}
