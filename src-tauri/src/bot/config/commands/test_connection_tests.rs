use super::ConnectionTestResult;

#[test]
fn result_serializes_camel_case_and_skips_none() {
    let ok = ConnectionTestResult {
        ok: true,
        status: Some(200),
        error: None,
    };
    let json = serde_json::to_string(&ok).unwrap();
    assert_eq!(json, r#"{"ok":true,"status":200}"#);

    let err = ConnectionTestResult {
        ok: false,
        status: None,
        error: Some("boom".into()),
    };
    let json = serde_json::to_string(&err).unwrap();
    assert_eq!(json, r#"{"ok":false,"error":"boom"}"#);
}
