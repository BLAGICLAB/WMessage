//! 会话删除原子性与在途子 agent 的连带取消。

use super::*;

/// bot_session_delete 原子性：消息与会话同一事务，任一失败不留下半删状态。
/// 直调生产 bot_session_delete_inner（内联复刻命令体裸 SQL 会让生产改动测试不红）。
#[test]
fn bot_session_delete_is_atomic() {
    let (dir, conn) = setup_bhs_db();
    conn.execute(
        "INSERT INTO bot_sessions VALUES ('s1', 'T', 1000, 1000, 0)",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO bot_messages (session_id, role, content, created_at) VALUES ('s1', 'user', 'm1', 1000)",
        [],
    )
    .unwrap();

    let mut conn = conn;
    bot_session_delete_inner(&mut conn, "s1").unwrap();

    let sess_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM bot_sessions WHERE id = 's1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let msg_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM bot_messages WHERE session_id = 's1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(sess_count, 0, "提交后会话应被删除");
    assert_eq!(msg_count, 0, "提交后消息应被删除");

    // 子 agent 行级联：终态随会话走，在途行留着（runner 还要靠它收尾）
    conn.execute(
        "INSERT INTO subagents (id, status, profile, parent_session_id, objective, trace_id, created_at)
         VALUES ('sa_done', 'succeeded', 'research', 's1', 'o1', 't1', 1000)",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO subagents (id, status, profile, parent_session_id, objective, trace_id, created_at)
         VALUES ('sa_live', 'running', 'research', 's1', 'o2', 't2', 1000)",
        [],
    )
    .unwrap();
    bot_session_delete_inner(&mut conn, "s1").unwrap();
    let done_left: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM subagents WHERE id = 'sa_done'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let live_left: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM subagents WHERE id = 'sa_live'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(done_left, 0, "会话删除后终态子 agent 行不应残留");
    assert_eq!(live_left, 1, "在途子 agent 行不能删——runner 还要靠它收尾");
    let live_status: String = conn
        .query_row(
            "SELECT status FROM subagents WHERE id = 'sa_live'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        live_status, "cancelled",
        "在途子 agent 必须随父会话一起取消——父会话没了，它的产物没人收、\
         它的行没人看得见，再跑下去纯烧预算"
    );

    // 原子性反向验证：第二条 DELETE（会话）注入失败 → 第一条（消息）也必须回滚
    conn.execute(
        "INSERT INTO bot_sessions VALUES ('s2', 'T', 1000, 1000, 0)",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO bot_messages (session_id, role, content, created_at) VALUES ('s2', 'user', 'm2', 1000)",
        [],
    )
    .unwrap();
    conn.execute_batch(
        "CREATE TRIGGER fail_sess_del BEFORE DELETE ON bot_sessions
         WHEN OLD.id = 's2' BEGIN SELECT RAISE(ABORT, 'injected failure'); END;",
    )
    .unwrap();
    assert!(
        bot_session_delete_inner(&mut conn, "s2").is_err(),
        "trigger 注入失败必须返回 Err"
    );
    let sess_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM bot_sessions WHERE id = 's2'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let msg_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM bot_messages WHERE session_id = 's2'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(sess_count, 1, "回滚后会话必须还在");
    assert_eq!(msg_count, 1, "回滚后消息必须还在（不留半删状态）");

    fs::remove_dir_all(&dir).ok();
}

/// 删会话时在途子 agent 一并取消：排队中与执行中各一条，外加一条以
/// `session_id` 挂在这个会话下的行——三个入口都得收干净。
///
/// 父会话没了 → 产物没人收、行没人看得见、还照烧完整份预算。
#[test]
fn deleting_a_session_cancels_its_live_subagents() {
    let (dir, conn) = setup_bhs_db();
    conn.execute(
        "INSERT INTO bot_sessions VALUES ('s1', 'T', 1000, 1000, 0)",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO subagents (id, status, profile, parent_session_id, objective, trace_id, created_at)
         VALUES ('sa_q', 'queued', 'research', 's1', 'o1', 't1', 1000)",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO subagents (id, status, profile, parent_session_id, objective, trace_id, created_at)
         VALUES ('sa_r', 'running', 'research', 's1', 'o2', 't2', 1000)",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO subagents (id, status, profile, session_id, objective, trace_id, created_at)
         VALUES ('sa_own', 'running', 'research', 's1', 'o3', 't3', 1000)",
        [],
    )
    .unwrap();

    let mut conn = conn;
    bot_session_delete_inner(&mut conn, "s1").unwrap();

    for id in ["sa_q", "sa_r", "sa_own"] {
        let status: String = conn
            .query_row(
                &format!("SELECT status FROM subagents WHERE id = '{id}'"),
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(status, "cancelled", "{id} 应随父会话一起取消");
        let error: String = conn
            .query_row(
                &format!("SELECT error FROM subagents WHERE id = '{id}'"),
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!(
            error.contains("父会话已删除"),
            "{id} 应记明取消原因：{error}"
        );
    }

    fs::remove_dir_all(&dir).ok();
}

/// work_items 随会话级联删除：work_items 全仓无删除路径、无解除命令，
/// 不级联则 failed 行在「需要人处理」聚合面永久报警且用户无从消除——
/// subagents 已按「随删即 ack」处理，work_items 是同一聚合面里唯一没有
/// ack 的一源，删除会话就是用户的终止动作。
#[test]
fn deleting_a_session_cascades_work_items() {
    let (dir, conn) = setup_bhs_db();
    conn.execute(
        "INSERT INTO bot_sessions VALUES ('s1', 'T', 1000, 1000, 0)",
        [],
    )
    .unwrap();
    let _g = crate::db::lock_db_write();
    crate::db::work_items::upsert_for_session(&conn, "s1", "chat", Some("做 X"), None).unwrap();
    let mut conn = conn;
    bot_session_delete_inner(&mut conn, "s1").unwrap();
    let left: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM work_items WHERE session_id = 's1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(left, 0, "work_items 必须随会话删除（否则聚合面永久报警）");
    fs::remove_dir_all(&dir).ok();
}

/// 语音记录单条删除与清空：只动 session_kind='voice' 的会话及其消息，
/// 删聊天 id 必须被拒，清空后聊天会话与消息原样保留
#[test]
fn voice_records_delete_and_clear_only_touch_voice_sessions() {
    let (dir, conn) = setup_bhs_db();
    let mut conn = conn;
    conn.execute(
        "ALTER TABLE bot_sessions ADD COLUMN session_kind TEXT NOT NULL DEFAULT 'chat'",
        [],
    )
    .unwrap();
    conn.execute_batch(
        "INSERT INTO bot_sessions (id, title, created_at, updated_at, is_subagent, session_kind)
         VALUES ('v1', '语音操控', 1000, 1000, 0, 'voice'),
                ('v2', '语音操控', 1000, 1000, 0, 'voice'),
                ('c1', '聊天', 1000, 1000, 0, 'chat');
         INSERT INTO bot_messages (session_id, role, content, created_at)
         VALUES ('v1', 'user', 'v1 识别', 1000),
                ('v2', 'user', 'v2 识别', 1000),
                ('c1', 'user', '聊天', 1000);",
    )
    .unwrap();

    assert!(
        matches!(
            voice_record_delete_inner(&mut conn, "c1"),
            Err(crate::error::CommandError::InvalidArgument { .. })
        ),
        "非语音会话不得走语音记录删除"
    );
    voice_record_delete_inner(&mut conn, "v1").unwrap();
    let count = |conn: &rusqlite::Connection, table: &str, where_sql: &str| -> i64 {
        conn.query_row(
            &format!("SELECT COUNT(*) FROM {table} WHERE {where_sql}"),
            [],
            |r| r.get(0),
        )
        .unwrap()
    };
    assert_eq!(count(&conn, "bot_sessions", "id = 'v1'"), 0);
    assert_eq!(count(&conn, "bot_messages", "session_id = 'v1'"), 0);
    assert_eq!(
        count(&conn, "bot_sessions", "id = 'c1'"),
        1,
        "聊天会话不受影响"
    );

    assert_eq!(voice_records_clear_inner(&mut conn).unwrap(), 1);
    assert_eq!(count(&conn, "bot_sessions", "session_kind = 'voice'"), 0);
    assert_eq!(count(&conn, "bot_messages", "session_id IN ('v1','v2')"), 0);
    assert_eq!(
        count(&conn, "bot_sessions", "id = 'c1'"),
        1,
        "聊天会话仍保留"
    );
    assert_eq!(
        count(&conn, "bot_messages", "session_id = 'c1'"),
        1,
        "聊天消息仍保留"
    );
    assert_eq!(voice_records_clear_inner(&mut conn).unwrap(), 0);
    fs::remove_dir_all(&dir).ok();
}
