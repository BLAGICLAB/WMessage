//! 数据库完整性启动自检：打开失败与 quick_check 异常照 `ort_env::startup_selfcheck`
//! 同一口径走服务告警。
//!
//! 此前打开失败只在前端弹一次「重试」对话框，quick_check 全仓没人跑——
//! 断电撕裂/页缓存丢页这类损坏用户无从得知，等「任务卡凭空消失」才暴露。
//! 这里在启动后台跑入口：打开失败 = 迁移/打开失败 → 一次性服务告警（正文
//! 含数据目录，用户知道去哪找现场）；quick_check 异常 → 告警 + 审计，建议
//! 用整库备份恢复；干净 → 收掉历史告警（修复后旧告警不该继续挂着）。

use std::sync::atomic::{AtomicBool, Ordering};

use tauri::Runtime;

use crate::db::{data_dir, open_db};

/// 服务告警身份（通知中心按 (serviceId, alertType) 撤收/挂角标）
const SERVICE_ID: &str = "db_integrity";
const ALERT_TYPE_OPEN: &str = "open_failed";
const ALERT_TYPE_CHECK: &str = "quick_check";

/// 新一集先收上一集再插入（服务告警口径：条件持续期间角标不涨）。
/// 插入/撤收失败只放弃告警不 panic——自检是旁观者，不能反噬启动。
fn raise_alert(
    app: &tauri::AppHandle<impl Runtime>,
    alert_type: &str,
    prefix: &str,
    title: &str,
    body: &str,
) {
    let _ = crate::notifications::resolve_service_alert(app, SERVICE_ID, alert_type, None);
    let (id, payload) = alert_identity(prefix, alert_type);
    let _ = crate::notifications::insert_service_alert(app, &id, title, body, &payload);
}

/// 告警 id + payload：插入按 id 幂等（INSERT OR IGNORE），时间戳缀让同一
/// 条件的下一集不被上一集吞掉
fn alert_identity(prefix: &str, alert_type: &str) -> (String, serde_json::Value) {
    let ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    (
        format!("{prefix}-{ms}"),
        serde_json::json!({
            "serviceId": SERVICE_ID,
            "alertType": alert_type,
        }),
    )
}

/// 告警正文里最多展示 3 条问题，总数如实报
fn problems_summary(problems: &[String]) -> String {
    let shown = problems
        .iter()
        .take(3)
        .cloned()
        .collect::<Vec<_>>()
        .join("; ");
    format!("{total} 处异常：{shown}", total = problems.len())
}

/// quick_check 结果三态：干净 / 有问题行 / 自检本身执行失败。
#[derive(Debug)]
pub(crate) enum CheckOutcome {
    Clean,
    Problems(Vec<String>),
    Errored(String),
}

/// 问题行分类（纯函数可测）：干净时 SQLite 返回单行 "ok"；异常时每行一条
/// 问题。空结果视为干净（pragma 不产空集，防御性兜底）。判定与执行分离——
/// 损坏形态决定 quick_check 走问题行还是执行硬错，判定规则本身要能单测。
fn classify_check_rows(out: Vec<String>) -> CheckOutcome {
    if out.is_empty() || out.as_slice() == ["ok"] {
        CheckOutcome::Clean
    } else {
        CheckOutcome::Problems(out)
    }
}

/// quick_check 解析内核（可测）。
pub(crate) fn quick_check_result(conn: &rusqlite::Connection) -> CheckOutcome {
    let mut stmt = match conn.prepare("PRAGMA quick_check") {
        Ok(s) => s,
        Err(e) => return CheckOutcome::Errored(e.to_string()),
    };
    let rows = match stmt.query_map([], |r| r.get::<_, String>(0)) {
        Ok(rows) => rows,
        Err(e) => return CheckOutcome::Errored(e.to_string()),
    };
    let mut out: Vec<String> = Vec::new();
    for r in rows {
        match r {
            Ok(line) => out.push(line),
            Err(e) => return CheckOutcome::Errored(e.to_string()),
        }
    }
    classify_check_rows(out)
}

/// 启动自检（幂等）：在后台线程调用（不占启动时）。两段：
/// 1) open_db：失败 = 迁移/打开失败 → 一次性服务告警（正文含数据目录）+ Error 审计；
/// 2) quick_check：异常 → 告警 + 审计（建议备份恢复）；干净 → 收掉历史告警。
pub fn startup_selfcheck<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    static STARTED: AtomicBool = AtomicBool::new(false);
    if STARTED.swap(true, Ordering::SeqCst) {
        return;
    }
    let dir = data_dir(app).to_string_lossy().into_owned();
    match open_db(app) {
        Ok(conn) => {
            // 打开成功 = 迁移完成：收掉历史打开失败告警
            let _ =
                crate::notifications::resolve_service_alert(app, SERVICE_ID, ALERT_TYPE_OPEN, None);
            match quick_check_result(&conn) {
                CheckOutcome::Clean => {
                    let _ = crate::notifications::resolve_service_alert(
                        app,
                        SERVICE_ID,
                        ALERT_TYPE_CHECK,
                        None,
                    );
                }
                CheckOutcome::Problems(problems) => {
                    let summary = problems_summary(&problems);
                    raise_alert(
                        app,
                        ALERT_TYPE_CHECK,
                        "db-quick-check",
                        "数据库完整性自检未通过",
                        &format!(
                            "quick_check 报告 {summary}。建议立即用设置页「整库备份与恢复」恢复备份；继续使用可能加剧损坏。"
                        ),
                    );
                    crate::audit_event!(
                        app,
                        crate::audit::AuditLevel::Warn,
                        "db.quick_check_failed",
                        "problems" => summary,
                        "total" => problems.len().to_string(),
                    );
                }
                CheckOutcome::Errored(e) => {
                    // 连 quick_check 都跑不了：按异常同治——自检失败本身就是库面异常
                    raise_alert(
                        app,
                        ALERT_TYPE_CHECK,
                        "db-quick-check",
                        "数据库完整性自检未通过",
                        &format!(
                            "quick_check 执行失败：{e}。建议用设置页「整库备份与恢复」恢复备份。"
                        ),
                    );
                    crate::audit_event!(
                        app,
                        crate::audit::AuditLevel::Warn,
                        "db.quick_check_failed",
                        "err" => e,
                    );
                }
            }
        }
        Err(e) => {
            raise_alert(
                app,
                ALERT_TYPE_OPEN,
                "db-open-failed",
                "数据库打开失败",
                &format!(
                    "数据库迁移/打开失败，本次启动不可用。数据目录：{dir}。请把该目录整个保留后反馈排障；不要手动删改库文件。错误：{e}"
                ),
            );
            crate::audit_event!(
                app,
                crate::audit::AuditLevel::Error,
                "db.open_failed",
                "dir" => dir,
                "reason" => e,
            );
        }
    }
}

#[cfg(test)]
mod tests;
