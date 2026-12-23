//! integrity 模块的单元测试。

use super::*;

#[test]
fn quick_check_reports_ok_on_healthy_db() {
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    conn.execute_batch("CREATE TABLE t (a TEXT); INSERT INTO t VALUES ('x');")
        .unwrap();
    assert!(matches!(quick_check_result(&conn), CheckOutcome::Clean));
}

#[test]
fn quick_check_flags_corrupt_file() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("broken.db");
    std::fs::write(&p, b"this is not a sqlite database").unwrap();
    let conn = rusqlite::Connection::open(&p).unwrap();
    let got = quick_check_result(&conn);
    assert!(
        !matches!(got, CheckOutcome::Clean),
        "坏文件不能得出干净结论，实际 {got:?}"
    );
}

/// 判定规则（V281 锚点）：问题行（实机形态「*** in database main ***」/ btree
/// 报错行）必须走 Problems 臂触发启动告警；"ok"/空 = Clean。判定与执行分离后
/// 此处直接钉规则——损坏形态决定 quick_check 产问题行还是执行硬错（页头损坏
/// 在实机 14MB 库上产问题行、小库上可能执行硬错），两臂各有实机/单测覆盖：
/// Problems 臂由本测钉，Errored 臂由 quick_check_flags_corrupt_file 钉。
#[test]
fn classify_routes_problem_rows_to_alert_arm() {
    assert!(matches!(
        classify_check_rows(vec!["ok".to_string()]),
        CheckOutcome::Clean
    ));
    assert!(matches!(classify_check_rows(vec![]), CheckOutcome::Clean));
    let problems = vec![
        "*** in database main ***".to_string(),
        "Tree 6 page 6: btreeInitPage() returns error code 11".to_string(),
        "Page 24: never used".to_string(),
    ];
    match classify_check_rows(problems) {
        CheckOutcome::Problems(rows) => assert_eq!(rows.len(), 3, "问题行逐条保留"),
        other => panic!("问题行必须走 Problems 臂（启动告警主场景），实际 {other:?}"),
    }
}

#[test]
fn problems_summary_caps_display_at_three() {
    let problems: Vec<String> = ["p1", "p2", "p3", "p4"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    assert_eq!(problems_summary(&problems), "4 处异常：p1; p2; p3");
}

// ── 打开失败旁路告警（库打不开时通知表写不进去的兜底） ──

fn pending_open_failure_alert() -> NotificationView {
    NotificationView {
        id: "db-open-failed-1".into(),
        kind: KIND_SERVICE_ALERT.into(),
        title: "数据库打开失败".into(),
        body: "数据库迁移/打开失败，本次启动不可用。数据目录：/fake/data-dir。错误：file is not a database".into(),
        payload: serde_json::json!({
            "serviceId": "db_integrity",
            "alertType": "open_failed",
        }),
        status: STATUS_PENDING.into(),
        created_at: 1,
        resolved_at: None,
    }
}

/// 旁路告警文件：写入→读回→点掉（dismissed）落盘，id 不符不误改。
#[test]
fn sidecar_alert_roundtrip_and_resolve() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("runtime").join(OPEN_FAILED_SIDECAR_FILE);
    let alert = pending_open_failure_alert();
    assert!(read_sidecar_alert(&path).is_none(), "文件不存在 → None");
    write_sidecar_at(&path, &alert).unwrap();
    let got = read_sidecar_alert(&path).expect("应能读回旁路告警");
    assert_eq!(got.id, alert.id);
    assert_eq!(got.title, "数据库打开失败");
    assert!(got.body.contains("/fake/data-dir"));
    assert_eq!(got.status, STATUS_PENDING);
    assert!(
        !resolve_sidecar_alert_at(&path, "other-id", STATUS_DONE).unwrap(),
        "id 不符不得改动旁路告警"
    );
    assert!(
        resolve_sidecar_alert_at(&path, &alert.id, crate::notifications::STATUS_DISMISSED).unwrap()
    );
    let after = read_sidecar_alert(&path).unwrap();
    assert_eq!(after.status, crate::notifications::STATUS_DISMISSED);
    assert!(after.resolved_at.is_some());
}

/// 打开恢复后的回灌：pending 转 done 成历史行；用户已 dismissed 的保持 dismissed。
#[test]
fn ingest_sidecar_alert_writes_history_row_and_resolves_on_recovery() {
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    let mut alert = pending_open_failure_alert();
    ingest_sidecar_alert(&conn, &alert).unwrap();
    let n = crate::notifications::notif_get(&conn, &alert.id)
        .unwrap()
        .unwrap();
    assert_eq!(n.status, STATUS_DONE, "打开恢复后回灌的历史行应为 done");
    assert!(n.resolved_at.is_some());
    assert!(n.body.contains("/fake/data-dir"), "历史行正文带数据目录");

    alert.id = "db-open-failed-dismissed".into();
    alert.status = crate::notifications::STATUS_DISMISSED.into();
    ingest_sidecar_alert(&conn, &alert).unwrap();
    let n = crate::notifications::notif_get(&conn, &alert.id)
        .unwrap()
        .unwrap();
    assert_eq!(
        n.status,
        crate::notifications::STATUS_DISMISSED,
        "用户点掉的保持 dismissed"
    );
}

// ── 启动自检告警落地面（startup_selfcheck 的插入/撤收直测） ──────────────────

fn clear_service_alerts<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    if let Ok(conn) = crate::db::open_db(app) {
        let _ = conn.execute("DELETE FROM notifications WHERE kind = 'service_alert'", []);
    }
}

fn service_alert_rows<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
) -> Vec<(String, String, String, String, String)> {
    let conn = crate::db::open_db(app).unwrap();
    let mut stmt = conn
        .prepare(
            "SELECT id, status, title, body, payload FROM notifications
             WHERE kind = 'service_alert' ORDER BY id",
        )
        .unwrap();
    let rows = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
            ))
        })
        .unwrap();
    rows.collect::<Result<Vec<_>, _>>().unwrap()
}

#[test]
fn open_failure_raises_alert_then_open_success_clears_it() {
    let _serial =
        crate::db::lock::lock_or_recover(&crate::audit::BOT_LOG_TEST_LOCK, "db::integrity::alerts");
    let app = tauri::test::mock_app();
    clear_service_alerts(app.handle());

    report_open_failure(app.handle(), "/fake/data-dir", "disk full");
    let rows = service_alert_rows(app.handle());
    assert_eq!(rows.len(), 1, "打开失败必须落一条服务告警");
    let (_, status, title, body, payload) = &rows[0];
    assert_eq!(status, "pending");
    assert_eq!(title, "数据库打开失败");
    assert!(body.contains("/fake/data-dir"), "正文要带数据目录：{body}");
    assert!(body.contains("disk full"), "正文要带错误原因：{body}");
    let v: serde_json::Value = serde_json::from_str(payload).unwrap();
    assert_eq!(v["serviceId"], "db_integrity");
    assert_eq!(v["alertType"], "open_failed");

    // 打开恢复成功：历史打开失败告警被收掉（转 done，不删除）
    clear_open_alert(app.handle());
    let rows = service_alert_rows(app.handle());
    assert!(
        rows.iter().all(|(_, status, _, _, _)| status == "done"),
        "打开恢复后 open_failed 告警必须转 done：{rows:?}"
    );

    let log = std::fs::read_to_string(crate::db::data_dir(app.handle()).join("bot.log"))
        .unwrap_or_default();
    assert!(
        log.lines().any(|l| l.contains("db.open_failed")
            && l.contains("dir=/fake/data-dir")
            && l.contains("disk full")),
        "打开失败要记 Error 审计：{log}"
    );

    // 再次失败会再插一条新一集（幂等 id 带毫秒），条件恢复后旧集仍保留 done
    report_open_failure(app.handle(), "/fake/data-dir", "still broken");
    let pending = service_alert_rows(app.handle())
        .into_iter()
        .filter(|(_, s, _, _, _)| s == "pending")
        .count();
    assert_eq!(pending, 1, "失败再报只保留一条 pending");
    clear_service_alerts(app.handle());
}

#[test]
fn quick_check_outcomes_raise_and_clear_alerts_with_audit() {
    let _serial =
        crate::db::lock::lock_or_recover(&crate::audit::BOT_LOG_TEST_LOCK, "db::integrity::alerts");
    let app = tauri::test::mock_app();
    clear_service_alerts(app.handle());

    // 问题行 → 告警 + 审计（摘要最多列 3 条）
    apply_quick_check_outcome(
        app.handle(),
        CheckOutcome::Problems(vec!["p1".into(), "p2".into()]),
    );
    let rows = service_alert_rows(app.handle());
    assert_eq!(rows.len(), 1);
    let (_, status, title, body, payload) = &rows[0];
    assert_eq!(status, "pending");
    assert_eq!(title, "数据库完整性自检未通过");
    assert!(body.contains("2 处异常：p1; p2"), "正文带问题摘要：{body}");
    let v: serde_json::Value = serde_json::from_str(payload).unwrap();
    assert_eq!(v["serviceId"], "db_integrity");
    assert_eq!(v["alertType"], "quick_check");

    // 干净 → 收掉告警
    apply_quick_check_outcome(app.handle(), CheckOutcome::Clean);
    assert!(
        service_alert_rows(app.handle())
            .iter()
            .all(|(_, s, _, _, _)| s == "done"),
        "自检干净必须收掉 quick_check 告警"
    );

    // quick_check 执行失败 → 同样告警 + 审计带 err
    apply_quick_check_outcome(
        app.handle(),
        CheckOutcome::Errored("database disk image is malformed".into()),
    );
    let rows = service_alert_rows(app.handle());
    let pending: Vec<_> = rows
        .iter()
        .filter(|(_, s, _, _, _)| s == "pending")
        .collect();
    assert_eq!(pending.len(), 1);
    assert!(
        pending[0]
            .3
            .contains("quick_check 执行失败：database disk image is malformed"),
        "正文要点名执行失败原因：{}",
        pending[0].3
    );

    let log = std::fs::read_to_string(crate::db::data_dir(app.handle()).join("bot.log"))
        .unwrap_or_default();
    assert!(
        log.lines().any(|l| l.contains("db.quick_check_failed")
            && l.contains("problems=2 处异常：p1; p2")),
        "问题行结论要记审计：{log}"
    );
    assert!(
        log.lines().any(|l| l.contains("db.quick_check_failed")
            && l.contains("err=database disk image is malformed")),
        "执行失败结论要记审计：{log}"
    );
    clear_service_alerts(app.handle());
}
