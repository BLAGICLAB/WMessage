//! schema 单事务与版本戳的回归锁。

use super::*;
use crate::db::migrations::SCHEMA_VERSION;

/// fresh 库经 open_db 落版本戳：user_version == SCHEMA_VERSION（备份清单/恢复
/// 预览按它提示跨版本恢复风险，戳丢了等于恢复提示失效）。
#[test]
fn open_db_stamps_schema_user_version() {
    let app = tauri::test::mock_app();
    let conn = crate::db::open_db(app.handle()).unwrap();
    let v: i32 = conn
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(v, SCHEMA_VERSION, "open_db 必须落版本戳");
}

/// schema 序列中途失败 → 已执行的 DDL 随事务整体回滚，不留半迁移态。
/// 失败点用「subagents 表缺 task_id 列」构造——ensure_task_id_nullable 的
/// pragma 探测在该列上查不到行，序列在此中断；tasks 表建在失败点之前。
#[test]
fn apply_schema_failure_rolls_back_entire_ddl_sequence() {
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    apply_conn_pragmas(&conn).unwrap();
    conn.execute_batch(
        "CREATE TABLE subagents (
           id         TEXT PRIMARY KEY,
           status     TEXT NOT NULL,
           profile    TEXT NOT NULL,
           objective  TEXT NOT NULL,
           trace_id   TEXT NOT NULL,
           created_at INTEGER NOT NULL
         );",
    )
    .unwrap();

    let tx = conn.unchecked_transaction().unwrap();
    let result = apply_schema(&tx);
    assert!(
        result.is_err(),
        "缺 task_id 列的 subagents 表必须让序列失败"
    );
    drop(tx); // 未提交即回滚

    let tasks: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='tasks'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(tasks, 0, "失败点之前已建的表必须随事务回滚");
    let sub_cols: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM pragma_table_info('subagents') WHERE name='context_summary'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(sub_cols, 0, "失败点之前的补列也必须回滚");
}

/// 表重建迁移在外层事务内运行：不再自带 BEGIN（否则嵌套事务直接报错），
/// 重建结果与老行数据随外层事务提交持久。
#[test]
fn ensure_task_id_nullable_rebuilds_inside_outer_transaction() {
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    apply_conn_pragmas(&conn).unwrap();
    // 老库形态：task_id NOT NULL UNIQUE（重建搬运 17 列，逐列对齐）
    conn.execute_batch(
        "CREATE TABLE subagents (
           id TEXT PRIMARY KEY, status TEXT NOT NULL, profile TEXT NOT NULL, model TEXT,
           parent_session_id TEXT, session_id TEXT, task_id TEXT NOT NULL UNIQUE,
           objective TEXT NOT NULL, trace_id TEXT NOT NULL, acceptance_json TEXT,
           budget_json TEXT, result_json TEXT, error TEXT,
           created_at INTEGER NOT NULL, started_at INTEGER, finished_at INTEGER);
         ALTER TABLE subagents ADD COLUMN context_summary TEXT;
         INSERT INTO subagents (id, status, profile, task_id, objective, trace_id, created_at)
           VALUES ('sa_tx', 'queued', 'research', 'card-tx', '目标', 'trc', 1);",
    )
    .unwrap();

    let tx = conn.unchecked_transaction().unwrap();
    crate::db::subagents::ensure_task_id_nullable(&tx).unwrap();
    tx.commit().unwrap();

    let notnull: i64 = conn
        .query_row(
            "SELECT \"notnull\" FROM pragma_table_info('subagents') WHERE name = 'task_id'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(notnull, 0, "重建后 task_id 必须可空");
    let kept: Option<String> = conn
        .query_row(
            "SELECT task_id FROM subagents WHERE id = 'sa_tx'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(kept.as_deref(), Some("card-tx"), "老行 task_id 原样保留");
}
