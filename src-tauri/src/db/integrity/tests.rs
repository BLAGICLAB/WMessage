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

#[test]
fn problems_summary_caps_display_at_three() {
    let problems: Vec<String> = ["p1", "p2", "p3", "p4"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    assert_eq!(problems_summary(&problems), "4 处异常：p1; p2; p3");
}
