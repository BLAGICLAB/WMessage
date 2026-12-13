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
