use super::*;

fn mem_conn() -> rusqlite::Connection {
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    conn.execute_batch(SCHEDULED_JOBS_DDL).unwrap();
    conn.execute_batch(SCHEDULED_JOB_RUNS_DDL).unwrap();
    conn
}

/// 自动消费（delete_scheduled_job_row）只删作业行、runs 留档；手动删除
/// （delete_scheduled_job）级联删 runs。留档的回收分三种情形各自可区分——
/// 只测「孤儿且超期」会让 AND / OR 两种写法都通过，抓不住「孤儿即刻被清」。
#[test]
fn auto_consume_keeps_runs_until_orphan_retention_expires() {
    let conn = mem_conn();
    let _g = crate::db::lock_db_write();
    let now = crate::db::now_ms();
    let day = 24 * 3600 * 1000;
    for (id, schedule, fired_at) in [
        // j1 被自动消费，runs 仍在留档期内
        ("j1", "at:+1m", now - day),
        // j2 被自动消费，runs 超过留档期
        ("j2", "at:+1m", now - 40 * day),
        // j3 现存作业（周作业 20 条可跨数月），旧 runs 不受时间清扫影响
        ("j3", "weekly:1", now - 40 * day),
    ] {
        conn.execute(
            "INSERT INTO scheduled_jobs (id, content, schedule) VALUES (?1, '做 X', ?2)",
            [id, schedule],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO scheduled_job_runs (job_id, fired_at, status) VALUES (?1, ?2, 'ok')",
            rusqlite::params![id, fired_at],
        )
        .unwrap();
    }
    let mut conn = conn;
    assert!(delete_scheduled_job_row(&mut conn, "j1").unwrap());
    assert!(delete_scheduled_job_row(&mut conn, "j2").unwrap());
    let runs_of = |id: &str| -> i64 {
        conn.query_row(
            "SELECT COUNT(*) FROM scheduled_job_runs WHERE job_id = ?1",
            [id],
            |r| r.get(0),
        )
        .unwrap()
    };
    // 自动消费后、清扫前：留档都在
    assert_eq!(runs_of("j1"), 1, "自动消费必须留 runs");
    assert_eq!(runs_of("j2"), 1);
    let swept = sweep_orphan_runs(&conn, 30).unwrap();
    assert_eq!(swept, 1, "只收「孤儿且超期」的那一行");
    assert_eq!(
        runs_of("j1"),
        1,
        "留档期内的孤儿不得被清（否则留档形同虚设）"
    );
    assert_eq!(runs_of("j2"), 0, "超过留档期的孤儿回收");
    assert_eq!(
        runs_of("j3"),
        1,
        "现存作业的历史按条数裁剪，不受时间清扫影响"
    );
}

#[test]
fn manual_delete_still_cascades_runs() {
    let conn = mem_conn();
    let _g = crate::db::lock_db_write();
    conn.execute(
        "INSERT INTO scheduled_jobs (id, content, schedule) VALUES ('j2', '做 Y', 'daily:09:00')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO scheduled_job_runs (job_id, fired_at, status) VALUES ('j2', 1000, 'ok')",
        [],
    )
    .unwrap();
    let mut conn = conn;
    assert!(delete_scheduled_job(&mut conn, "j2").unwrap());
    let jobs: i64 = conn
        .query_row("SELECT COUNT(*) FROM scheduled_jobs", [], |r| r.get(0))
        .unwrap();
    let runs: i64 = conn
        .query_row("SELECT COUNT(*) FROM scheduled_job_runs", [], |r| r.get(0))
        .unwrap();
    assert_eq!(jobs, 0);
    assert_eq!(runs, 0, "手动删除必须级联删 runs");
}

/// 执行记录带作业快照（内容/规则）：一次性作业被消费后作业行会消失，
/// 留档行得自己认得出是哪个作业。
#[test]
fn job_run_records_job_snapshot() {
    let conn = mem_conn();
    let _g = crate::db::lock_db_write();
    record_job_run_in_tx(
        &conn,
        "j-snap",
        1_000,
        "ok",
        Some(12),
        Some("跑完了"),
        Some("card-1"),
        Some(("站起来活动一下", "at:2026-11-20T09:00")),
    )
    .unwrap();
    let (content, schedule): (Option<String>, Option<String>) = conn
        .query_row(
            "SELECT job_content, job_schedule FROM scheduled_job_runs WHERE job_id = 'j-snap'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(content.as_deref(), Some("站起来活动一下"));
    assert_eq!(schedule.as_deref(), Some("at:2026-11-20T09:00"));
}

/// 已结束的一次性作业：按作业聚合（同一作业的多次重试合成一条），
/// 只收作业行已不存在的记录；现存作业不进这个列表。
#[test]
fn finished_jobs_group_orphan_runs_and_skip_live_jobs() {
    let conn = mem_conn();
    let _g = crate::db::lock_db_write();
    // 现存作业（还在跑/还在配置）→ 不该出现在已结束列表
    conn.execute(
        "INSERT INTO scheduled_jobs (id, content, schedule) VALUES ('live', '每天跑', 'daily:09:00')",
        [],
    )
    .unwrap();
    record_job_run_in_tx(&conn, "live", 5_000, "ok", Some(1), Some("好"), None, None).unwrap();
    // 已被消费的一次性作业：两条记录（失败 + 重试成功）→ 聚合成一条
    conn.execute(
        "INSERT INTO scheduled_jobs (id, content, schedule) VALUES ('done', '一次性', 'at:2026-11-20T09:00')",
        [],
    )
    .unwrap();
    record_job_run_in_tx(
        &conn,
        "done",
        1_000,
        "fail",
        None,
        Some("炸了"),
        None,
        Some(("一次性", "at:2026-11-20T09:00")),
    )
    .unwrap();
    record_job_run_in_tx(
        &conn,
        "done",
        2_000,
        "ok",
        Some(50),
        Some("成了"),
        None,
        Some(("一次性", "at:2026-11-20T09:00")),
    )
    .unwrap();
    // 消费：作业行没了，记录留档
    let mut conn = conn;
    assert!(delete_scheduled_job_row(&mut conn, "done").unwrap());
    let finished = load_finished_jobs(&conn, 20).unwrap();
    assert_eq!(finished.len(), 1, "只收已结束的作业");
    let f = &finished[0];
    assert_eq!(f.job_id, "done");
    assert_eq!(f.content, "一次性", "内容取消费时刻的快照");
    assert_eq!(f.schedule.as_deref(), Some("at:2026-11-20T09:00"));
    assert_eq!(f.last_fired_at, 2_000, "最近一次执行时间");
    assert_eq!(f.last_status, "ok", "最近一次结果");
    assert_eq!(f.runs.len(), 2, "同一作业的多次尝试都在这一条里");
}

/// 老记录没有快照列（迁移前落的历史）：内容退回可辨识的兜底文案，
/// 不能是空白——空白行等于「这段历史不知道是什么」。
#[test]
fn finished_jobs_fall_back_when_snapshot_missing() {
    let conn = mem_conn();
    let _g = crate::db::lock_db_write();
    conn.execute(
        "INSERT INTO scheduled_job_runs (job_id, fired_at, status) VALUES ('old-job', 1_000, 'ok')",
        [],
    )
    .unwrap();
    let finished = load_finished_jobs(&conn, 20).unwrap();
    assert_eq!(finished.len(), 1);
    assert!(
        finished[0].content.contains("old-job"),
        "无快照时退回含 id 的可辨识文案：{}",
        finished[0].content
    );
}

#[test]
fn job_runs_trimmed_to_keep_limit() {
    let conn = mem_conn();
    let _g = crate::db::lock_db_write();
    for i in 0..(JOB_RUNS_KEEP + 5) as i64 {
        record_job_run_in_tx(
            &conn,
            "j1",
            1_000 + i,
            "ok",
            Some(i),
            Some("ok"),
            Some("c"),
            None,
        )
        .unwrap();
    }
    let runs = load_job_runs(&conn, "j1", JOB_RUNS_KEEP).unwrap();
    assert_eq!(runs.len(), JOB_RUNS_KEEP, "只保留最近 N 条");
    assert_eq!(
        runs[0].fired_at,
        1_000 + JOB_RUNS_KEEP as i64 + 4,
        "倒序最新在前"
    );
    // 其他作业的历史互不干扰
    record_job_run_in_tx(&conn, "j2", 9_999, "fail", None, Some("boom"), None, None).unwrap();
    assert_eq!(load_job_runs(&conn, "j2", 10).unwrap().len(), 1);
}

/// 程序型作业的执行记录：不建任务卡（card_id=NULL），耗时与摘要照常留档，
/// 定时页历史据此展示结果且不显示「痕迹」入口。
#[test]
fn app_job_run_record_keeps_duration_summary_with_null_card_id() {
    let conn = mem_conn();
    let _g = crate::db::lock_db_write();
    record_job_run_in_tx(
        &conn,
        "j-app",
        10_000,
        "ok",
        Some(1234),
        Some("共 3 条"),
        None,
        Some(("运行程序「日报」", "daily:09:00")),
    )
    .unwrap();
    let runs = load_job_runs(&conn, "j-app", 10).unwrap();
    assert_eq!(runs.len(), 1);
    let r = &runs[0];
    assert_eq!(r.status, "ok");
    assert_eq!(r.duration_ms, Some(1234));
    assert_eq!(r.summary.as_deref(), Some("共 3 条"));
    assert!(r.card_id.is_none(), "程序型作业不建任务卡，card_id 为 NULL");
}

/// 收尾两笔写必须同事务：状态写失败时历史行也不能留——否则留下
/// 「有 fail 行但 retry_at 为空」的中间态，失败不重试、徽标停在旧值。
#[test]
fn finalize_writes_rollback_together() {
    let conn = mem_conn();
    // 状态写的目标表不存在 → 第二笔必败，第一笔必须被回滚
    conn.execute_batch("DROP TABLE scheduled_jobs;").unwrap();
    let _g = crate::db::lock_db_write();
    let tx = conn.unchecked_transaction().unwrap();
    let outcome = record_job_run_in_tx(&tx, "j1", 1_000, "fail", None, Some("boom"), None, None)
        .and_then(|_| {
            update_job_run_state(
                &tx,
                "j1",
                Some("fail"),
                Some("boom"),
                Some(2_000),
                Some(1),
                false,
                1_500,
            )
        });
    assert!(outcome.is_err(), "scheduled_jobs 已删，状态写应失败");
    drop(tx); // Err 路径不 commit → 回滚
    let n: i64 = conn
        .query_row("SELECT count(*) FROM scheduled_job_runs", [], |r| r.get(0))
        .unwrap();
    assert_eq!(n, 0, "历史行必须随状态写一起回滚，不留单边");
}

#[test]
fn upsert_rmw_rejects_stale_write() {
    let conn = mem_conn();
    let _g = crate::db::lock_db_write();
    let mut job = ScheduledJob {
        id: "j1".into(),
        content: "内容".into(),
        schedule: "daily:09:00".into(),
        sched_last: None,
        enabled: None,
        created_at: Some(1),
        updated_at: Some(1),
        last_status: None,
        last_error: None,
        pause_on_failure: None,
        retry_max: None,
        retry_at: None,
        retry_count: None,
        mode: None,
        kind: None,
        app_id: None,
        app_params: None,
        expected_updated_at: None,
    };
    upsert_scheduled_job(&conn, &job).unwrap();
    // 模拟并发修改：updated_at 已推进
    conn.execute(
        "UPDATE scheduled_jobs SET updated_at = 999 WHERE id = 'j1'",
        [],
    )
    .unwrap();
    job.expected_updated_at = Some(1); // 基线 = 旧快照
    job.content = "并发编辑".into();
    assert!(upsert_scheduled_job(&conn, &job).is_err(), "过期基线应被拒");
}

/// 失败重试/自动暂停策略必须随 upsert 落库——INSERT 与 ON CONFLICT 任一处
/// 漏写这两列，UI 保存的策略就写库即丢（失败后不重试、不自动暂停）。
/// retry_at / retry_count 同列：scheduled_job_update 在内存清空后写回，
/// UPSERT 漏写会让旧重试状态留在库里（编辑后读到旧 retry_at/retry_count）。
#[test]
fn upsert_persists_retry_policy_columns() {
    let conn = mem_conn();
    let _g = crate::db::lock_db_write();
    let job = ScheduledJob {
        id: "j1".into(),
        content: "内容".into(),
        schedule: "daily:09:00".into(),
        sched_last: None,
        enabled: None,
        created_at: Some(1),
        updated_at: Some(1),
        last_status: None,
        last_error: None,
        pause_on_failure: Some(true),
        retry_max: Some(2),
        retry_at: Some(1_234),
        retry_count: Some(3),
        mode: None,
        kind: None,
        app_id: None,
        app_params: None,
        expected_updated_at: None,
    };
    upsert_scheduled_job(&conn, &job).unwrap();
    let loaded = load_scheduled_job(&conn, "j1").unwrap().unwrap();
    assert_eq!(loaded.retry_max, Some(2));
    assert_eq!(loaded.pause_on_failure, Some(true));
    assert_eq!(loaded.retry_at, Some(1_234));
    assert_eq!(loaded.retry_count, Some(3));

    // 编辑路径（ON CONFLICT 更新分支）：改策略并清空重试状态后原样写回
    let mut j2 = loaded;
    j2.retry_max = Some(0);
    j2.pause_on_failure = Some(false);
    j2.retry_at = None;
    j2.retry_count = None;
    j2.expected_updated_at = j2.updated_at;
    j2.updated_at = Some(999);
    upsert_scheduled_job(&conn, &j2).unwrap();
    let loaded2 = load_scheduled_job(&conn, "j1").unwrap().unwrap();
    assert_eq!(loaded2.retry_max, Some(0));
    assert_eq!(loaded2.pause_on_failure, Some(false));
    assert_eq!(loaded2.retry_at, None, "编辑后重试时间必须落库清空");
    assert_eq!(loaded2.retry_count, None, "编辑后重试计数必须落库清空");

    // NULL 语义：未配置（None）→ 列保持 NULL
    let mut j3 = loaded2;
    j3.retry_max = None;
    j3.pause_on_failure = None;
    j3.expected_updated_at = j3.updated_at;
    upsert_scheduled_job(&conn, &j3).unwrap();
    let loaded3 = load_scheduled_job(&conn, "j1").unwrap().unwrap();
    assert_eq!(loaded3.retry_max, None);
    assert_eq!(loaded3.pause_on_failure, None);
}

/// 老库（无 kind/app_id/app_params 列）补列：存量行缺省 content，幂等。
#[test]
fn legacy_table_gets_kind_columns_with_content_default() {
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    conn.execute_batch(
        "CREATE TABLE scheduled_jobs (
               id TEXT PRIMARY KEY, content TEXT NOT NULL, schedule TEXT NOT NULL,
               sched_last INTEGER, enabled INTEGER, created_at INTEGER, updated_at INTEGER,
               last_status TEXT, last_error TEXT, pause_on_failure INTEGER,
               retry_max INTEGER, retry_at INTEGER, retry_count INTEGER, mode TEXT
             );
             INSERT INTO scheduled_jobs (id, content, schedule)
             VALUES ('old', '每天整理', 'daily:09:00');",
    )
    .unwrap();
    ensure_scheduled_jobs_columns(&conn).unwrap();
    // 幂等：open_db 每次都会跑一遍
    ensure_scheduled_jobs_columns(&conn).unwrap();
    let job = load_scheduled_job(&conn, "old").unwrap().unwrap();
    assert_eq!(job.kind.as_deref(), Some(JOB_KIND_CONTENT));
    assert_eq!(job.app_id, None);
    assert_eq!(job.app_params, None);
    assert!(!job.is_app_job());
}

/// kind / app_id / app_params 随 upsert 落库（INSERT 与 ON CONFLICT 都写），
/// 缺省 kind 归一为 content。
#[test]
fn upsert_persists_job_kind_and_app_fields() {
    let conn = mem_conn();
    let _g = crate::db::lock_db_write();
    let mut job = ScheduledJob {
        id: "j-app".into(),
        content: "运行程序「日报」".into(),
        schedule: "daily:09:00".into(),
        sched_last: None,
        enabled: None,
        created_at: Some(1),
        updated_at: Some(1),
        last_status: None,
        last_error: None,
        pause_on_failure: None,
        retry_max: None,
        retry_at: None,
        retry_count: None,
        mode: None,
        kind: Some(JOB_KIND_APP.into()),
        app_id: Some("daily".into()),
        app_params: Some(r#"{"date":"2026-12-15"}"#.into()),
        expected_updated_at: None,
    };
    upsert_scheduled_job(&conn, &job).unwrap();
    let loaded = load_scheduled_job(&conn, "j-app").unwrap().unwrap();
    assert!(loaded.is_app_job());
    assert_eq!(loaded.app_id.as_deref(), Some("daily"));
    assert_eq!(
        loaded.app_params.as_deref(),
        Some(r#"{"date":"2026-12-15"}"#)
    );

    // ON CONFLICT 更新分支同样写三列
    job.app_id = Some("weekly".into());
    job.app_params = None;
    job.expected_updated_at = loaded.updated_at;
    job.updated_at = Some(2);
    upsert_scheduled_job(&conn, &job).unwrap();
    let loaded2 = load_scheduled_job(&conn, "j-app").unwrap().unwrap();
    assert_eq!(loaded2.app_id.as_deref(), Some("weekly"));
    assert_eq!(loaded2.app_params, None);

    // kind=None 入库归一为 content（不写 NULL）
    let mut content_job = loaded2;
    content_job.id = "j-content".into();
    content_job.kind = None;
    content_job.app_id = None;
    content_job.app_params = None;
    content_job.expected_updated_at = None;
    upsert_scheduled_job(&conn, &content_job).unwrap();
    let loaded3 = load_scheduled_job(&conn, "j-content").unwrap().unwrap();
    assert_eq!(loaded3.kind.as_deref(), Some(JOB_KIND_CONTENT));
    assert!(!loaded3.is_app_job());
}

#[test]
fn normalize_app_params_rules() {
    assert_eq!(normalize_app_params(None).unwrap(), None);
    assert_eq!(normalize_app_params(Some("  ")).unwrap(), None);
    assert_eq!(
        normalize_app_params(Some(r#" { "b": 2, "a": 1 } "#)).unwrap(),
        Some(r#"{"a":1,"b":2}"#.into())
    );
    assert!(normalize_app_params(Some("[1,2]")).is_err());
    assert!(normalize_app_params(Some("42")).is_err());
    assert!(normalize_app_params(Some("{bad")).is_err());
    let huge = format!(r#"{{"x":"{}"}}"#, "a".repeat(MAX_APP_PARAMS_BYTES));
    assert!(normalize_app_params(Some(&huge)).is_err());
}

#[test]
fn normalize_job_kind_rules() {
    assert_eq!(normalize_job_kind(None).unwrap(), JOB_KIND_CONTENT);
    assert_eq!(normalize_job_kind(Some("")).unwrap(), JOB_KIND_CONTENT);
    assert_eq!(normalize_job_kind(Some("app")).unwrap(), JOB_KIND_APP);
    assert!(normalize_job_kind(Some("cron")).is_err());
}
