//! 程序型定时作业：到点直接运行已登记程序（不建任务卡、不调用大模型）。
//!
//! 与内容型作业共用扫描/防重入/并发闸与 `finalize_job_run` 收尾（历史留档、
//! 失败重试、自动暂停、一次性消费）；执行面与程序页 `apps_run` 同口径：
//! `ensure_py_enabled` 执行闸 + 无网沙箱 + 程序声明时长上限。

use tauri::{AppHandle, Emitter};

use crate::db::apps::App;
use crate::db::ScheduledJob;

use super::truncate_enq_err;

/// 结果归类（纯函数）：成功=退出码 0；失败原因优先摘要、其次 stderr 末个非空行，
/// 退出码兜底。返回 `(ok, 失败文案, 成功摘要)`——成功摘要为空时给「运行完成」
/// 留档，执行历史不留空行。
pub(crate) fn app_job_outcome(
    res: &Result<crate::apps::AppRunResult, String>,
) -> (bool, Option<String>, Option<String>) {
    match res {
        Ok(r) if r.exit_code == Some(0) => {
            let summary = r
                .summary
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| "运行完成".to_string());
            (true, None, Some(summary))
        }
        Ok(r) => {
            let reason = r
                .summary
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .or_else(|| {
                    r.stderr
                        .lines()
                        .rev()
                        .map(str::trim)
                        .find(|l| !l.is_empty())
                        .map(str::to_string)
                })
                .unwrap_or_else(|| match r.exit_code {
                    Some(code) => format!("程序退出码 {code}"),
                    None => "程序被中断".to_string(),
                });
            (false, Some(reason), None)
        }
        Err(e) => (false, Some(e.clone()), None),
    }
}

/// 运行前准入（纯函数）：归档与常驻会话程序拒绝；草稿可运行（与程序页同口径）
pub(crate) fn validate_runnable_app(app: &App) -> Result<(), String> {
    use crate::apps::commands::manifest_contract as mc;
    if app.status == mc::STATUS_ARCHIVED {
        return Err(format!("程序「{}」已归档，不可运行", app.name));
    }
    if app.runtime == mc::RUNTIME_SESSION {
        return Err(format!(
            "程序「{}」是常驻会话程序，定时作业只支持一次性程序；请到程序页工作台打开交互",
            app.name
        ));
    }
    Ok(())
}

async fn send_done_notify(
    app: &AppHandle,
    job_id: &str,
    job_content: &str,
    ok: bool,
    body_text: &str,
) {
    let title_short = crate::bot::truncate_for_log(job_content.trim(), 30);
    let title = if ok {
        format!("⏰ 定时程序完成：{title_short}")
    } else {
        format!("⏰ 定时程序失败：{title_short}")
    };
    let body = crate::bot::truncate_for_log(body_text.trim(), 120);
    let key = format!("sched_done:{job_id}");
    if let Err(e) = crate::bot::effects::enqueue_notify(app, &key, title, body).await {
        crate::audit_event!(
            app,
            crate::audit::AuditLevel::Warn,
            "notify_enqueue_failed",
            "key" => key.clone(),
            "err" => truncate_enq_err(&e),
        );
    }
}

/// 收尾 + 状态广播。广播必须在 finalize 之后：一次性作业的消费删行在 finalize
/// 末尾，广播早于删行 → 前端刷新到的快照里作业行还在。
async fn finish_app_job(
    app: &AppHandle,
    job: &ScheduledJob,
    ok: bool,
    err_text: Option<&str>,
    ok_summary: Option<&str>,
    fired_at: i64,
    duration_ms: i64,
) {
    super::finalize_job_run(
        app,
        job,
        ok,
        err_text,
        ok_summary,
        fired_at,
        duration_ms,
        None,
    )
    .await;
    let _ = app.emit(
        "sched-status",
        serde_json::json!({
            "jobId": job.id,
            "phase": if ok { "done" } else { "failed" },
        }),
    );
}

/// 运行前失败（程序缺失/归档/会话程序/Python 闸关闭/读库失败）：同样走
/// finalize，失败重试与自动暂停对程序型作业一视同仁。
async fn fail_before_run(app: &AppHandle, job: &ScheduledJob, fired_at: i64, reason: &str) {
    send_done_notify(app, &job.id, &job.content, false, reason).await;
    crate::audit_event!(
        app,
        crate::audit::AuditLevel::Warn,
        "sched_job_err",
        "id" => job.id.clone(),
        "app" => crate::bot::escape_for_log(job.app_id.as_deref().unwrap_or(""), 100),
        "reason" => crate::bot::escape_for_log(reason, 160),
    );
    finish_app_job(app, job, false, Some(reason), None, fired_at, 0).await;
}

/// 到点/手动执行一个程序型定时作业（调用方已完成 sched_last 推进与并发闸）。
pub(super) async fn run_app_job(app: &AppHandle, job: &ScheduledJob, fired_at: i64) {
    let Some(app_id) = job.app_id.as_deref().filter(|s| !s.trim().is_empty()) else {
        fail_before_run(app, job, fired_at, "程序型定时作业缺少程序 id").await;
        return;
    };
    let loaded = {
        let owned = app.clone();
        let id_for_load = app_id.to_string();
        tauri::async_runtime::spawn_blocking(move || -> Result<Option<App>, String> {
            let conn = crate::db::open_db(&owned).map_err(|e| e.to_string())?;
            crate::db::apps::get_app(&conn, &id_for_load).map_err(|e| e.to_string())
        })
        .await
    };
    let app_row = match loaded {
        Ok(Ok(Some(a))) => a,
        Ok(Ok(None)) => {
            fail_before_run(
                app,
                job,
                fired_at,
                &format!("未找到程序「{app_id}」（可能已删除）"),
            )
            .await;
            return;
        }
        Ok(Err(e)) => {
            fail_before_run(app, job, fired_at, &format!("读取程序失败：{e}")).await;
            return;
        }
        Err(e) => {
            fail_before_run(app, job, fired_at, &format!("读取程序线程异常：{e}")).await;
            return;
        }
    };
    if let Err(reason) = validate_runnable_app(&app_row) {
        fail_before_run(app, job, fired_at, &reason).await;
        return;
    }
    if let Err(reason) = crate::py::commands::ensure_py_enabled(app) {
        fail_before_run(app, job, fired_at, &format!("无法运行程序：{reason}")).await;
        return;
    }
    let _ = app.emit(
        "sched-status",
        serde_json::json!({ "jobId": job.id, "phase": "started" }),
    );
    let started = std::time::Instant::now();
    let timeout = crate::apps::commands::resolve_run_timeout(None, app_row.timeout_secs);
    let app_for_run = app_row.clone();
    let params = job.app_params.clone();
    let owned = app.clone();
    let join = tauri::async_runtime::spawn_blocking(move || {
        let guard = crate::bot::StopGuard::new(&owned, false, None);
        let token = guard.token();
        let res = crate::apps::run(
            &app_for_run,
            &app_for_run.script_path,
            params.as_deref(),
            Some(timeout),
            &owned,
            Some(&token),
        );
        drop(guard);
        res
    })
    .await;
    let res: Result<crate::apps::AppRunResult, String> = match join {
        Ok(r) => r,
        Err(e) => Err(format!("运行线程异常：{e}")),
    };
    let duration_ms = match &res {
        Ok(r) => r.duration_ms.min(i64::MAX as u128) as i64,
        Err(_) => started.elapsed().as_millis().min(i64::MAX as u128) as i64,
    };
    let (ok, err_text, ok_summary) = app_job_outcome(&res);
    let notify_text = if ok {
        ok_summary.as_deref().unwrap_or("运行完成")
    } else {
        err_text.as_deref().unwrap_or("未知错误")
    };
    send_done_notify(app, &job.id, &job.content, ok, notify_text).await;
    if ok {
        let run_id = res.as_ref().map(|r| r.run_id).unwrap_or(0);
        crate::audit_event!(
            app,
            crate::audit::AuditLevel::Info,
            "sched_job_done",
            "id" => job.id.clone(),
            "app" => crate::bot::escape_for_log(&app_row.id, 100),
            "run_id" => run_id.to_string(),
        );
    } else {
        crate::audit_event!(
            app,
            crate::audit::AuditLevel::Warn,
            "sched_job_err",
            "id" => job.id.clone(),
            "app" => crate::bot::escape_for_log(&app_row.id, 100),
            "reason" => crate::bot::escape_for_log(err_text.as_deref().unwrap_or(""), 160),
        );
    }
    finish_app_job(
        app,
        job,
        ok,
        err_text.as_deref(),
        ok_summary.as_deref(),
        fired_at,
        duration_ms,
    )
    .await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::apps::AppRunResult;

    fn app_fixture(runtime: &str, status: &str) -> App {
        App {
            id: "daily".into(),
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

    fn run_result(exit: Option<i32>, summary: Option<&str>, stderr: &str) -> AppRunResult {
        AppRunResult {
            run_id: 9,
            app_id: "daily".into(),
            output_dir: "/tmp/out".into(),
            result_json: None,
            summary: summary.map(str::to_string),
            stdout: String::new(),
            stderr: stderr.to_string(),
            exit_code: exit,
            truncated: false,
            duration_ms: 1234,
        }
    }

    #[test]
    fn outcome_ok_uses_summary_or_fallback() {
        let ok = app_job_outcome(&Ok(run_result(Some(0), Some(" 共 3 条 "), "")));
        assert!(ok.0);
        assert_eq!(ok.1, None);
        assert_eq!(ok.2.as_deref(), Some("共 3 条"));
        let empty = app_job_outcome(&Ok(run_result(Some(0), None, "")));
        assert!(empty.0);
        assert_eq!(empty.2.as_deref(), Some("运行完成"));
    }

    #[test]
    fn outcome_failure_prefers_summary_then_stderr_then_code() {
        let with_summary = app_job_outcome(&Ok(run_result(
            Some(1),
            Some("字段缺失"),
            "Traceback: boom",
        )));
        assert!(!with_summary.0);
        assert_eq!(with_summary.1.as_deref(), Some("字段缺失"));
        assert_eq!(with_summary.2, None);

        let with_stderr = app_job_outcome(&Ok(run_result(
            Some(2),
            Some("  "),
            "line1\n  \nlast line\n",
        )));
        assert!(!with_stderr.0);
        assert_eq!(with_stderr.1.as_deref(), Some("last line"));

        let only_code = app_job_outcome(&Ok(run_result(Some(137), None, "\n")));
        assert!(!only_code.0);
        assert_eq!(only_code.1.as_deref(), Some("程序退出码 137"));

        let interrupted = app_job_outcome(&Ok(run_result(None, None, "")));
        assert_eq!(interrupted.1.as_deref(), Some("程序被中断"));
    }

    #[test]
    fn outcome_runner_error_keeps_message() {
        let err = app_job_outcome(&Err("超时（60s）".to_string()));
        assert!(!err.0);
        assert_eq!(err.1.as_deref(), Some("超时（60s）"));
        assert_eq!(err.2, None);
    }

    #[test]
    fn validate_runnable_app_rejects_archived_and_session() {
        assert!(validate_runnable_app(&app_fixture("batch", "enabled")).is_ok());
        assert!(validate_runnable_app(&app_fixture("batch", "draft")).is_ok());
        let archived = validate_runnable_app(&app_fixture("batch", "archived")).unwrap_err();
        assert!(archived.contains("已归档"), "归档拒绝文案：{archived}");
        let session = validate_runnable_app(&app_fixture("session", "enabled")).unwrap_err();
        assert!(
            session.contains("常驻会话程序") && session.contains("工作台"),
            "会话程序拒绝须指引工作台：{session}"
        );
    }
}
