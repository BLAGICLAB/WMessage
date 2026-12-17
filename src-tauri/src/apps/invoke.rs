//! apps_invoke：聊天内运行已登记的确定性程序（一次性 batch），结果随卡片回传。
//!
//! 与程序页 `apps_run` 同一执行内核（同一套无网沙箱与 `ensure_py_enabled` 执行闸）：
//! - 只受理 batch 程序；`session`（常驻会话）需在程序页工作台交互，聊天不代管
//! - 归档程序拒绝（同 `apps_run` 口径）
//! - 结果除给模型的文本外，附结构化卡片（`ToolResult.card`）——随回合落库，
//!   聊天里按数据渲染成内嵌结果卡（不解析 HTML、不放绝对路径）

use std::time::Instant;

use serde_json::{json, Value};
use tauri::AppHandle;

use crate::bot::log_sanitize::truncate_chars;
use crate::bot::registry::ToolResult;
use crate::bot::StopToken;
use crate::db;
use crate::db::apps as db_apps;
use crate::db::apps::App;
use crate::py::document::spawn_blocking_map;

use super::AppRunResult;
use crate::apps::commands::manifest_contract as mc;

/// 卡片 kind 标识（前端按它识别内嵌结果卡）
pub const CARD_KIND_APP_RESULT: &str = "app-result";

/// 卡片内嵌 result 对象的序列化上限（字节）：超了只标 resultTruncated，
/// 不把大对象塞进 tools_json 持久化面
const CARD_RESULT_MAX_BYTES: usize = 4000;

/// 回给模型的 result JSON 文本上限（字符，含省略号）
const MODEL_RESULT_MAX_CHARS: usize = 1200;

/// 卡片摘要上限（字符，含省略号）
const CARD_SUMMARY_MAX_CHARS: usize = 300;

/// 失败原因 / 错误文案上限（字符，含省略号）
const FAILURE_REASON_MAX_CHARS: usize = 600;

/// 必填 `id`：空/缺/非字符串一律拒绝
pub(crate) fn invoke_app_id(v: &Value) -> Result<String, String> {
    match v.get("id").and_then(|x| x.as_str()).map(str::trim) {
        Some(s) if !s.is_empty() => Ok(s.to_string()),
        _ => Err("缺少 id（先用 apps_list 查可用程序）".into()),
    }
}

/// `params` 规范化：接受对象或对象 JSON 字符串；空/缺为 None（文件夹模式）。
/// 非对象（数组/数字/字符串内部非对象）拒绝——表单字段必须键值对象。
pub(crate) fn normalize_invoke_params(v: &Value) -> Result<Option<String>, String> {
    match v.get("params") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(raw)) => {
            let t = raw.trim();
            if t.is_empty() {
                return Ok(None);
            }
            let parsed: Value =
                serde_json::from_str(t).map_err(|e| format!("params 不是合法 JSON 对象：{e}"))?;
            if !parsed.is_object() {
                return Err("params 必须是 JSON 对象（表单字段键值）".into());
            }
            serde_json::to_string(&parsed)
                .map(Some)
                .map_err(|e| format!("params 序列化失败：{e}"))
        }
        Some(val @ Value::Object(_)) => serde_json::to_string(val)
            .map(Some)
            .map_err(|e| format!("params 序列化失败：{e}")),
        Some(_) => Err("params 必须是 JSON 对象（表单字段键值）或对象 JSON 字符串".into()),
    }
}

/// 准入校验（纯函数，单测直打）：归档 / 常驻会话程序拒绝，其余放行
pub(crate) fn validate_invocable_app(app: &App) -> Result<(), String> {
    if app.status == mc::STATUS_ARCHIVED {
        return Err(format!("程序「{}」已归档，不可运行", app.name));
    }
    if app.runtime == mc::RUNTIME_SESSION {
        return Err(format!(
            "程序「{}」是常驻会话程序，聊天内暂只支持一次性程序；请到程序页工作台打开交互",
            app.name
        ));
    }
    Ok(())
}

/// 结果卡片（camelCase，持久化进 tools_json 并在聊天内嵌渲染）。
/// `result` 只收对象且序列化不超限；超限标 `resultTruncated`，不塞大对象。
pub(crate) fn build_result_card(
    app: &App,
    ok: bool,
    run_id: Option<i64>,
    summary: Option<&str>,
    result_json: Option<&Value>,
    duration_ms: u128,
    truncated: bool,
) -> Value {
    let (result, result_truncated) = match result_json {
        Some(obj @ Value::Object(_)) => {
            let serialized = serde_json::to_string(obj).unwrap_or_default();
            if serialized.len() > CARD_RESULT_MAX_BYTES {
                (None, true)
            } else {
                (Some(obj.clone()), false)
            }
        }
        Some(_) => (None, true),
        None => (None, false),
    };
    let summary = summary
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| truncate_chars(s, CARD_SUMMARY_MAX_CHARS.saturating_sub(1), true));
    json!({
        "kind": CARD_KIND_APP_RESULT,
        "appId": app.id,
        "name": app.name,
        "icon": app.icon,
        "runId": run_id,
        "status": if ok { "ok" } else { "failed" },
        "summary": summary,
        "result": result,
        "resultTruncated": result_truncated,
        "durationMs": duration_ms.min(i64::MAX as u128) as i64,
        "truncated": truncated,
    })
}

fn result_json_text(v: &Value) -> String {
    let s = serde_json::to_string(v).unwrap_or_else(|_| v.to_string());
    truncate_chars(&s, MODEL_RESULT_MAX_CHARS.saturating_sub(1), true)
}

fn failure_reason(r: &AppRunResult) -> String {
    if let Some(s) = r
        .summary
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return s.to_string();
    }
    r.stderr
        .lines()
        .rev()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("未知错误")
        .to_string()
}

fn success_model_text(app: &App, r: &AppRunResult) -> String {
    let mut text = format!(
        "程序「{}」运行完成（runId #{}，耗时 {:.1}s）。",
        app.name,
        r.run_id,
        r.duration_ms as f64 / 1000.0
    );
    if let Some(s) = r
        .summary
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        text.push_str(&format!(
            "\n摘要：{}",
            truncate_chars(s, CARD_SUMMARY_MAX_CHARS.saturating_sub(1), true)
        ));
    }
    if let Some(v) = r.result_json.as_ref() {
        text.push_str(&format!("\n结果：{}", result_json_text(v)));
    }
    text.push_str(&format!(
        "\n产物目录：output/{}/（用户可在聊天卡片点「打开产物目录」查看）",
        r.run_id
    ));
    text
}

/// 聊天里运行一个已登记的确定性程序（只支持一次性 batch）。
/// 入参 `stop` 来自模型循环的停止守卫：/stop 可中断在途程序。
pub async fn tool_apps_invoke(app: &AppHandle, args: &str, stop: Option<StopToken>) -> ToolResult {
    let v = crate::bot::parse_args(args);
    let id = match invoke_app_id(&v) {
        Ok(id) => id,
        Err(e) => return ToolResult::denied(format!("apps_invoke：{e}")),
    };
    let params = match normalize_invoke_params(&v) {
        Ok(p) => p,
        Err(e) => return ToolResult::denied(format!("apps_invoke：{e}")),
    };
    crate::audit_event!(
        app,
        crate::audit::AuditLevel::Info,
        "apps.invoke",
        "app" => crate::bot::escape_for_log(&id, 100),
        "paramsBytes" => params.as_deref().map(|s| s.len()).unwrap_or(0).to_string(),
    );
    let app_row = {
        let owned = app.clone();
        let id_for_load = id.clone();
        match spawn_blocking_map(move || {
            let conn = db::open_db(&owned).map_err(|e| e.to_string())?;
            db_apps::get_app(&conn, &id_for_load).map_err(|e| e.to_string())
        })
        .await
        {
            Ok(Some(a)) => a,
            Ok(None) => {
                return ToolResult::denied(format!(
                    "apps_invoke：未找到程序「{id}」（先用 apps_list 查可用程序）"
                ))
            }
            Err(e) => return ToolResult::error(format!("读取程序失败：{e}"), Vec::new()),
        }
    };
    if let Err(e) = validate_invocable_app(&app_row) {
        return ToolResult::denied(format!("apps_invoke：{e}"));
    }
    if let Err(reason) = crate::py::commands::ensure_py_enabled(app) {
        return ToolResult::denied(format!("无法运行程序：{reason}"));
    }
    let timeout = super::commands::resolve_run_timeout(None, app_row.timeout_secs);
    let started = Instant::now();
    let run_result = {
        let owned = app.clone();
        let app_for_run = app_row.clone();
        let params_for_run = params;
        let stop_for_run = stop;
        tauri::async_runtime::spawn_blocking(move || {
            super::run(
                &app_for_run,
                &app_for_run.script_path,
                params_for_run.as_deref(),
                Some(timeout),
                &owned,
                stop_for_run.as_ref(),
            )
        })
        .await
    };
    match run_result {
        Ok(Ok(r)) => {
            let ok = r.exit_code == Some(0);
            let card = build_result_card(
                &app_row,
                ok,
                Some(r.run_id),
                r.summary.as_deref(),
                r.result_json.as_ref(),
                r.duration_ms,
                r.truncated,
            );
            if ok {
                ToolResult::ok(success_model_text(&app_row, &r), Vec::new()).with_card(card)
            } else {
                let code = r
                    .exit_code
                    .map(|c| c.to_string())
                    .unwrap_or_else(|| "未知".into());
                let reason = failure_reason(&r);
                crate::audit_event!(
                    app,
                    crate::audit::AuditLevel::Warn,
                    "apps.invoke_failed",
                    "app" => crate::bot::escape_for_log(&id, 100),
                    "run_id" => r.run_id.to_string(),
                    "exit" => code.clone(),
                );
                ToolResult::error(
                    format!(
                        "程序「{}」运行失败（退出码 {}，runId #{}，耗时 {:.1}s）：{}",
                        app_row.name,
                        code,
                        r.run_id,
                        r.duration_ms as f64 / 1000.0,
                        truncate_chars(&reason, FAILURE_REASON_MAX_CHARS.saturating_sub(1), true)
                    ),
                    Vec::new(),
                )
                .with_card(card)
            }
        }
        Ok(Err(e)) => {
            let duration_ms = started.elapsed().as_millis();
            let reason = truncate_chars(&e, CARD_SUMMARY_MAX_CHARS.saturating_sub(1), true);
            let card = build_result_card(
                &app_row,
                false,
                None,
                Some(&reason),
                None,
                duration_ms,
                false,
            );
            crate::audit_event!(
                app,
                crate::audit::AuditLevel::Warn,
                "apps.invoke_failed",
                "app" => crate::bot::escape_for_log(&id, 100),
                "reason" => crate::bot::escape_for_log(&e, 200),
            );
            ToolResult::error(
                format!(
                    "程序「{}」运行未完成：{}",
                    app_row.name,
                    truncate_chars(&e, FAILURE_REASON_MAX_CHARS.saturating_sub(1), true)
                ),
                Vec::new(),
            )
            .with_card(card)
        }
        Err(join_err) => {
            let duration_ms = started.elapsed().as_millis();
            let reason = format!("运行线程异常：{join_err}");
            let card = build_result_card(
                &app_row,
                false,
                None,
                Some(&reason),
                None,
                duration_ms,
                false,
            );
            ToolResult::error(
                format!("程序「{}」运行未完成：{reason}", app_row.name),
                Vec::new(),
            )
            .with_card(card)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app_fixture(id: &str, runtime: &str, status: &str) -> App {
        App {
            id: id.into(),
            name: "日报生成".into(),
            description: "生成日报".into(),
            icon: "📊".into(),
            input_schema: r#"{"kind":"form"}"#.into(),
            script_path: "app.py".into(),
            manual: String::new(),
            status: status.into(),
            enabled_at: None,
            created_at: 1,
            updated_at: 1,
            timeout_secs: Some(60),
            runtime: runtime.into(),
        }
    }

    #[test]
    fn invoke_app_id_requires_non_empty_string() {
        assert_eq!(
            invoke_app_id(&json!({ "id": "  daily-report  " })).unwrap(),
            "daily-report"
        );
        assert!(invoke_app_id(&json!({})).is_err());
        assert!(invoke_app_id(&json!({ "id": "  " })).is_err());
        assert!(invoke_app_id(&json!({ "id": 42 })).is_err());
    }

    #[test]
    fn normalize_invoke_params_accepts_object_and_json_string() {
        assert_eq!(normalize_invoke_params(&json!({})).unwrap(), None);
        assert_eq!(
            normalize_invoke_params(&json!({ "params": null })).unwrap(),
            None
        );
        assert_eq!(
            normalize_invoke_params(&json!({ "params": "  " })).unwrap(),
            None
        );
        let from_obj =
            normalize_invoke_params(&json!({ "params": { "date": "2026-12-15", "n": 3 } }))
                .unwrap();
        let from_str =
            normalize_invoke_params(&json!({ "params": r#" {"n":3,"date":"2026-12-15"} "# }))
                .unwrap();
        assert_eq!(from_obj.as_deref(), Some(r#"{"date":"2026-12-15","n":3}"#));
        assert_eq!(from_str, from_obj);
    }

    #[test]
    fn normalize_invoke_params_rejects_non_object_and_bad_json() {
        assert!(normalize_invoke_params(&json!({ "params": [1, 2] })).is_err());
        assert!(normalize_invoke_params(&json!({ "params": 3 })).is_err());
        assert!(normalize_invoke_params(&json!({ "params": "{bad json" })).is_err());
        assert!(normalize_invoke_params(&json!({ "params": "[]" })).is_err());
        assert!(normalize_invoke_params(&json!({ "params": "\"text\"" })).is_err());
    }

    #[test]
    fn validate_invocable_app_rejects_archived_and_session() {
        let ok = app_fixture("a1", "batch", "enabled");
        assert!(validate_invocable_app(&ok).is_ok());
        // 草稿允许试跑（与 apps_run 同口径）
        let draft = app_fixture("a2", "batch", "draft");
        assert!(validate_invocable_app(&draft).is_ok());
        let archived = app_fixture("a3", "batch", "archived");
        let err = validate_invocable_app(&archived).unwrap_err();
        assert!(err.contains("已归档"), "归档拒绝文案：{err}");
        let session = app_fixture("a4", "session", "enabled");
        let err = validate_invocable_app(&session).unwrap_err();
        assert!(
            err.contains("常驻会话程序") && err.contains("工作台"),
            "session 拒绝须指引工作台：{err}"
        );
    }

    #[test]
    fn result_card_ok_shape_carries_fields_and_no_paths() {
        let app = app_fixture("daily", "batch", "enabled");
        let result = json!({ "summary": "共 3 条", "rows": [1, 2, 3] });
        let card = build_result_card(
            &app,
            true,
            Some(7),
            Some("共 3 条"),
            Some(&result),
            1234,
            false,
        );
        assert_eq!(card["kind"], "app-result");
        assert_eq!(card["appId"], "daily");
        assert_eq!(card["name"], "日报生成");
        assert_eq!(card["icon"], "📊");
        assert_eq!(card["runId"], 7);
        assert_eq!(card["status"], "ok");
        assert_eq!(card["summary"], "共 3 条");
        assert_eq!(card["result"]["rows"][2], 3);
        assert_eq!(card["resultTruncated"], false);
        assert_eq!(card["durationMs"], 1234);
        assert_eq!(card["truncated"], false);
        let text = card.to_string();
        assert!(!text.contains("/Users/"), "卡片不得塞绝对路径：{text}");
    }

    #[test]
    fn result_card_failed_runner_error_has_null_run_id() {
        let app = app_fixture("daily", "batch", "enabled");
        let card = build_result_card(&app, false, None, Some("超时"), None, 60000, false);
        assert_eq!(card["status"], "failed");
        assert!(card["runId"].is_null());
        assert!(card["result"].is_null());
        assert_eq!(card["summary"], "超时");
        // 空摘要折 null，不写空串
        let card2 = build_result_card(&app, true, Some(1), Some("   "), None, 0, false);
        assert!(card2["summary"].is_null());
    }

    #[test]
    fn result_card_truncates_oversize_or_non_object_result() {
        let app = app_fixture("daily", "batch", "enabled");
        let big = json!({ "blob": "x".repeat(CARD_RESULT_MAX_BYTES + 100) });
        let card = build_result_card(&app, true, Some(1), None, Some(&big), 10, true);
        assert!(card["result"].is_null(), "超限 result 不进卡片");
        assert_eq!(card["resultTruncated"], true);
        assert_eq!(card["truncated"], true);

        let arr = json!([1, 2, 3]);
        let card2 = build_result_card(&app, true, Some(2), None, Some(&arr), 10, false);
        assert!(card2["result"].is_null(), "非对象 result 不收");
        assert_eq!(card2["resultTruncated"], true);
    }

    #[test]
    fn truncation_respects_total_char_budget() {
        let app = app_fixture("daily", "batch", "enabled");
        let exact = "资".repeat(CARD_SUMMARY_MAX_CHARS);
        let card = build_result_card(&app, true, Some(1), Some(&exact), None, 0, false);
        let summary = card["summary"].as_str().unwrap();
        assert_eq!(summary.chars().count(), CARD_SUMMARY_MAX_CHARS);
        assert!(
            summary.ends_with('…'),
            "恰好到上限时末位换省略号：{summary}"
        );

        let big = json!({ "text": "字".repeat(MODEL_RESULT_MAX_CHARS) });
        let text = result_json_text(&big);
        assert!(
            text.chars().count() <= MODEL_RESULT_MAX_CHARS,
            "结果文本总长须 ≤ 上限：{}",
            text.chars().count()
        );
        assert!(text.ends_with('…'));
    }
}
