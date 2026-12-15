use super::*;
use crate::db::ensure_columns;

const SCRIPT: &str = "import sys\nprint('##RESULT## {\"summary\":\"hi\"}')\n";

fn temp_db() -> (tempfile::TempDir, Connection) {
    let tmp = tempfile::tempdir().unwrap();
    let conn = Connection::open(tmp.path().join("test.db")).unwrap();
    conn.execute(db_apps::APPS_DDL, []).unwrap();
    conn.execute(db_apps::APP_VERSIONS_DDL, []).unwrap();
    conn.execute(db_apps::APP_RUNS_DDL, []).unwrap();
    (tmp, conn)
}

/// 旧版三张表（没有 apps.runtime / app_runs.kind / app_versions.runtime）
fn legacy_db() -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(
        "CREATE TABLE apps (
            id TEXT PRIMARY KEY, name TEXT NOT NULL, description TEXT NOT NULL, icon TEXT NOT NULL,
            input_schema TEXT NOT NULL, script_path TEXT NOT NULL, manual TEXT NOT NULL,
            status TEXT NOT NULL, enabled_at INTEGER, created_at INTEGER NOT NULL,
            updated_at INTEGER NOT NULL, timeout_secs INTEGER);
         CREATE TABLE app_runs (
            id INTEGER PRIMARY KEY AUTOINCREMENT, app_id TEXT NOT NULL, started_at INTEGER NOT NULL,
            finished_at INTEGER, duration_ms INTEGER, status TEXT NOT NULL, summary TEXT,
            owner_boot_id TEXT);
         CREATE TABLE app_versions (
            id INTEGER PRIMARY KEY AUTOINCREMENT, app_id TEXT NOT NULL, version INTEGER NOT NULL,
            name TEXT NOT NULL, description TEXT NOT NULL, icon TEXT NOT NULL,
            input_schema TEXT NOT NULL, script TEXT NOT NULL, manual TEXT NOT NULL,
            source TEXT NOT NULL, created_at INTEGER NOT NULL, UNIQUE(app_id, version));",
    )
    .unwrap();
    conn
}

fn migrate(conn: &Connection) {
    ensure_columns(
        conn,
        "apps",
        &[("runtime", "TEXT NOT NULL DEFAULT 'batch'")],
    )
    .unwrap();
    ensure_columns(
        conn,
        "app_runs",
        &[("kind", "TEXT NOT NULL DEFAULT 'batch'")],
    )
    .unwrap();
    ensure_columns(
        conn,
        "app_versions",
        &[("runtime", "TEXT NOT NULL DEFAULT 'batch'")],
    )
    .unwrap();
}

#[test]
fn legacy_rows_default_to_batch_after_schema_migration() {
    let conn = legacy_db();
    conn.execute(
        "INSERT INTO apps (id, name, description, icon, input_schema, script_path, manual,
                           status, enabled_at, created_at, updated_at, timeout_secs)
         VALUES ('old', '旧程序', '', '📦', '{\"kind\":\"folder\"}', 'app.py', '', 'enabled', 1, 1, 1, 300)",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO app_runs (app_id, started_at, finished_at, duration_ms, status, summary)
         VALUES ('old', 10, 20, 10, 'ok', '旧记录')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO app_versions (app_id, version, name, description, icon, input_schema,
                                   script, manual, source, created_at)
         VALUES ('old', 1, '旧程序', '', '📦', '{\"kind\":\"folder\"}', 'print(1)', '', 'create', 1)",
        [],
    )
    .unwrap();

    migrate(&conn);
    // 幂等：再跑一次不报错
    migrate(&conn);

    let app = db_apps::get_app(&conn, "old")
        .unwrap()
        .expect("旧程序应能读回");
    assert_eq!(app.runtime, "batch", "老程序缺省按 batch 读");
    assert_eq!(app.timeout_secs, Some(300));
    let runs = db_apps::list_app_runs(&conn, "old", 10).unwrap();
    assert_eq!(runs[0].kind, "batch", "老运行行缺省按 batch 读");
    let ver = db_apps::get_app_version(&conn, "old", 1)
        .unwrap()
        .expect("旧版本快照应能读回");
    assert_eq!(ver.runtime, "batch", "老版本快照缺省按 batch 读");
}

#[test]
fn invalid_runtime_is_rejected_on_create_update_and_tool_args() {
    let (tmp, conn) = temp_db();
    let dir = tmp.path().join("bad");
    let err = create_app_core_with_runtime(
        &dir,
        &conn,
        "bad",
        "坏运行方式",
        "",
        "📦",
        r#"{"kind":"folder"}"#,
        SCRIPT,
        &[],
        "",
        None,
        "stream",
        1,
    )
    .expect_err("非法 runtime 必须拒绝");
    assert!(
        matches!(err, CommandError::InvalidArgument { ref field, .. } if field == "runtime"),
        "错误应点名 runtime 字段：{err}"
    );
    assert!(db_apps::get_app(&conn, "bad").unwrap().is_none());
    assert!(!dir.exists(), "非法 runtime 不得落盘任何文件");

    let app = create_app_core_with_runtime(
        &dir,
        &conn,
        "ok",
        "正常",
        "",
        "📦",
        r#"{"kind":"folder"}"#,
        SCRIPT,
        &[],
        "",
        None,
        "session",
        1,
    )
    .unwrap();
    assert_eq!(app.runtime, "session");

    let err = update_app_core_with_runtime(
        &dir,
        &conn,
        "ok",
        None,
        &[],
        None,
        None,
        None,
        None,
        None,
        None,
        None,
        Some("stream"),
        2,
    )
    .expect_err("更新非法 runtime 必须拒绝");
    assert!(
        matches!(err, CommandError::InvalidArgument { ref field, .. } if field == "runtime"),
        "{err}"
    );
    let stored = db_apps::get_app(&conn, "ok").unwrap().unwrap();
    assert_eq!(stored.runtime, "session", "被拒的更新不得改动现有 runtime");

    assert_eq!(normalize_runtime(None).unwrap(), "batch");
    assert_eq!(normalize_runtime(Some("session")).unwrap(), "session");
    assert!(normalize_runtime(Some("stream")).is_err());
    assert_eq!(runtime_field(&serde_json::json!({})).unwrap(), None);
    assert_eq!(
        runtime_field(&serde_json::json!({"runtime": null})).unwrap(),
        None
    );
    assert_eq!(
        runtime_field(&serde_json::json!({"runtime": " session "})).unwrap(),
        Some("session".into())
    );
    assert!(runtime_field(&serde_json::json!({"runtime": "stream"})).is_err());
    assert!(runtime_field(&serde_json::json!({"runtime": 1})).is_err());
}

#[test]
fn create_core_defaults_to_batch_and_persists_runtime() {
    let (tmp, conn) = temp_db();
    let dir = tmp.path().join("wage");
    let app = create_app_core(
        &dir,
        &conn,
        "wage",
        "工资单匹配",
        "",
        "📦",
        r#"{"kind":"folder"}"#,
        SCRIPT,
        &[],
        "",
        None,
        1,
    )
    .unwrap();
    assert_eq!(app.runtime, "batch");
    let stored = db_apps::get_app(&conn, "wage").unwrap().unwrap();
    assert_eq!(stored.runtime, "batch");
    let v1 = db_apps::get_app_version(&conn, "wage", 1).unwrap().unwrap();
    assert_eq!(v1.runtime, "batch");
}

#[test]
fn runtime_enters_version_snapshot_and_restores_while_timeout_keeps_current() {
    let (tmp, conn) = temp_db();
    let dir = tmp.path().join("quiz");
    let created = create_app_core_with_runtime(
        &dir,
        &conn,
        "quiz",
        "知识问答",
        "",
        "🧠",
        r#"{"kind":"folder"}"#,
        SCRIPT,
        &[],
        "",
        Some(600),
        "session",
        1,
    )
    .unwrap();
    assert_eq!(created.runtime, "session");
    let v1 = db_apps::get_app_version(&conn, "quiz", 1).unwrap().unwrap();
    assert_eq!(v1.runtime, "session", "runtime 属内容契约，入版本快照");

    // 只改名称、不传 runtime = 保持不变
    let renamed = update_app_core(
        &dir,
        &conn,
        "quiz",
        None,
        &[],
        Some("知识问答 v2"),
        None,
        None,
        None,
        None,
        None,
        None,
        2,
    )
    .unwrap();
    assert_eq!(renamed.runtime, "session", "更新不传 runtime 保持原值");

    // 显式改 runtime → batch，并改声明时长 900（版本号 3）
    let changed = update_app_core_with_runtime(
        &dir,
        &conn,
        "quiz",
        None,
        &[],
        None,
        None,
        None,
        None,
        None,
        None,
        Some(900),
        Some("batch"),
        3,
    )
    .unwrap();
    assert_eq!(changed.runtime, "batch");
    assert_eq!(changed.timeout_secs, Some(900));
    let v3 = db_apps::get_app_version(&conn, "quiz", 3).unwrap().unwrap();
    assert_eq!(v3.runtime, "batch");

    // 回滚到 v1：内容与 runtime 回旧版（session），运行时长保持当前值（不进快照）
    let restored = restore_version_core(&dir, &conn, "quiz", 1, 4).unwrap();
    assert_eq!(restored.runtime, "session", "回滚恢复快照里的 runtime");
    assert_eq!(
        restored.timeout_secs,
        Some(900),
        "运行时长不进快照，保持当前"
    );
    assert_eq!(restored.name, "知识问答");
}
