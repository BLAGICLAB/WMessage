use crate::bot::registry::ToolStatus;
use crate::bot::tools::doc::{run_failed, run_python_result, script_source, ScriptSource};

/// 退出码非 0 必须算失败。
///
/// 回归背景：run_python 曾经完全不看退出码，脚本崩了也报「成功」——模型
/// 于是以为跑通了，只把报错当普通输出，接着把整段脚本重写一遍。失败提示
/// （别整段重写、只改出错那几行）也因此一次都没触发。
#[test]
fn nonzero_exit_code_counts_as_failure() {
    assert!(!run_failed(Some(0)), "退出码 0 是成功");
    assert!(run_failed(Some(1)), "非零退出码必须算失败");
    assert!(run_failed(None), "没有退出码 = 异常终止，不能报成功");
}

/// 非 0 退出码 → 工具结果必须是 Error，且文案带留存脚本与 scriptPath 重跑提示。
#[test]
fn failure_result_reports_tool_error_with_retained_script_hint() {
    let res = run_python_result(
        Some(1),
        "Traceback (most recent call last):\nValueError: x".into(),
        Some("/private/tmp/wmessage-py-runs/run-1"),
    );
    assert_eq!(res.status, ToolStatus::Error);
    assert!(res.text.contains("脚本退出码 1（未跑成功）"));
    assert!(res
        .text
        .contains("脚本已保留在 /private/tmp/wmessage-py-runs/run-1/script.py"));
    assert!(res.text.contains("只改出错的那几行"));
    assert!(res.text.contains("scriptPath"));
}

/// 成功退出码 → Ok，不附留存提示（成功路径目录已清）。
#[test]
fn success_result_stays_ok_without_retained_hint() {
    let res = run_python_result(Some(0), "done".into(), None);
    assert_eq!(res.status, ToolStatus::Ok);
    assert_eq!(res.text, "done");
}

/// 无退出码（被信号杀死）同样算失败，文案说明异常终止。
#[test]
fn missing_exit_code_reports_tool_error() {
    let res = run_python_result(None, "partial".into(), Some("/tmp/run-2"));
    assert_eq!(res.status, ToolStatus::Error);
    assert!(res.text.contains("无退出码（异常终止）"));
}

/// scriptPath 优先于内联 code。
///
/// 回归背景：模型改了脚本却仍传旧 code 时，执行旧 code 会让「改了文件没生效」
/// 变成看不见的坑——文件是新的、跑的是旧的。
#[test]
fn script_source_prefers_script_path_over_inline_code() {
    let v = serde_json::json!({
        "scriptPath": "/tmp/a.py",
        "code": "print(1)",
    });
    assert_eq!(
        script_source(&v),
        ScriptSource::File("/tmp/a.py".to_string())
    );
}

/// 只有 code → 内联。
#[test]
fn script_source_falls_back_to_inline_code() {
    let v = serde_json::json!({ "code": "print(1)" });
    assert_eq!(
        script_source(&v),
        ScriptSource::Inline("print(1)".to_string())
    );
}

/// scriptPath 是空串 → 当没给（空串不是路径）。
#[test]
fn script_source_ignores_blank_script_path() {
    let v = serde_json::json!({ "scriptPath": "   ", "code": "print(1)" });
    assert_eq!(
        script_source(&v),
        ScriptSource::Inline("print(1)".to_string())
    );
}

/// 两个都没给 → Missing（工具层据此报错说明缺哪个）。
#[test]
fn script_source_reports_missing_when_neither_given() {
    assert_eq!(script_source(&serde_json::json!({})), ScriptSource::Missing);
}
