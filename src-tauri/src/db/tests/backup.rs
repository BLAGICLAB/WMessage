//! 整库备份与恢复的锚点测试。
//!
//! 命令层依赖具体 Wry 句柄不可直调；这里打 pub(crate) 内核：backup_core
//! （mock runtime + 注入密钥桩，不碰真钥匙串）与 restore/apply 纯目录内核
//! （tempdir 隔离，零共享状态）。app 背书的用例共享每进程数据目录，
//! 用同一把测试锁串行——backup API 的源库快照不能并发互踩。

use crate::db::backup::{
    apply_pending_restore_in, backup_core, inspect_core, restore_stage_in, ApplyRestoreOutcome,
    BackupManifest, PackagedDb, SecretSlot,
};
use std::io::Write;
use std::sync::Mutex;

static BACKUP_TEST_LOCK: Mutex<()> = Mutex::new(());

fn stub_secrets() -> Vec<SecretSlot> {
    vec![SecretSlot {
        slot: "api-key".to_string(),
        label: "主模型 API Key".to_string(),
        configured: false,
    }]
}

#[test]
fn backup_and_inspect_roundtrip() {
    let _g = BACKUP_TEST_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    let app = tauri::test::mock_app();
    {
        let conn = crate::db::open_db(app.handle()).unwrap();
        conn.execute(
            "INSERT INTO tasks (id, title, col) VALUES ('t-bk','备份锚点','todo')",
            [],
        )
        .unwrap();
    }
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("out").join("wmessage-backup.zip");
    let report = backup_core(app.handle(), &target, stub_secrets()).unwrap();
    assert_eq!(report.entries, 2, "包 = manifest + db 两个条目");
    assert!(report.total_bytes > 0);
    assert!(report.table_kinds >= 10, "表清单动态枚举到库内全部表");
    let preview = inspect_core(&target).unwrap();
    assert!(preview.schema_version_matches, "同版本导出必须版本匹配");
    assert_eq!(preview.integrity, "quick_check:ok");
    let tasks_rows = preview
        .tables
        .iter()
        .find(|t| t.name == "tasks")
        .map(|t| t.rows)
        .unwrap_or(0);
    assert!(tasks_rows >= 1, "锚点行必须反映在行数清单里");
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
    let _g = BACKUP_TEST_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    let app = tauri::test::mock_app();
    crate::db::open_db(app.handle()).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("wmessage-backup.zip");
    backup_core(app.handle(), &target, stub_secrets()).unwrap();

    let flags = dir.path().join("flags");
    let staged = restore_stage_in(dir.path(), &flags, &target).unwrap();
    assert!(staged.staged && staged.restart_required);

    let pending = dir.path().join("wmessage.db.pending-restore");
    assert!(pending.exists(), "暂存件必须落地");
    let flag = std::fs::read_to_string(flags.join("db-restore-pending.flag")).unwrap();
    assert!(flag.contains("pending-restore"), "标记必须指向暂存件");
    assert!(flag.contains("sha256"), "标记必须带校验值");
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
