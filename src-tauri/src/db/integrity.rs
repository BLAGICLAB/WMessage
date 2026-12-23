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
use crate::notifications::{NotificationView, KIND_SERVICE_ALERT, STATUS_DONE, STATUS_PENDING};

/// 服务告警身份（通知中心按 (serviceId, alertType) 撤收/挂角标）
const SERVICE_ID: &str = "db_integrity";
const ALERT_TYPE_OPEN: &str = "open_failed";
const ALERT_TYPE_CHECK: &str = "quick_check";
/// 库打不开时通知表写不进去，告警改落这个旁路文件（runtime 目录下）；
/// 通知中心读库失败时回退展示它，下次打开成功再回灌历史行并清理。
const OPEN_FAILED_SIDECAR_FILE: &str = "db-open-failed-alert.json";

/// 新一集先收上一集再插入（服务告警口径：条件持续期间角标不涨）。
/// 插入/撤收失败只放弃告警不 panic——自检是旁观者，不能反噬启动。
fn raise_alert(
    app: &tauri::AppHandle<impl Runtime>,
    alert_type: &str,
    prefix: &str,
    title: &str,
    body: &str,
) -> Result<(), String> {
    let _ = crate::notifications::resolve_service_alert(app, SERVICE_ID, alert_type, None);
    let (id, payload) = alert_identity(prefix, alert_type);
    crate::notifications::insert_service_alert(app, &id, title, body, &payload).map(|_| ())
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

fn sidecar_path<R: tauri::Runtime>(app: &tauri::AppHandle<R>) -> std::path::PathBuf {
    crate::paths::runtime_dir(app).join(OPEN_FAILED_SIDECAR_FILE)
}

fn write_sidecar_at(path: &std::path::Path, alert: &NotificationView) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("创建告警旁路目录失败：{e}"))?;
    }
    let raw = serde_json::to_string(alert).map_err(|e| format!("序列化旁路告警失败：{e}"))?;
    crate::db::paths::atomic_write(path, &raw)
}

fn read_sidecar_alert(path: &std::path::Path) -> Option<NotificationView> {
    let raw = std::fs::read_to_string(path).ok()?;
    match serde_json::from_str::<NotificationView>(&raw) {
        Ok(alert) => Some(alert),
        Err(e) => {
            eprintln!("[db] 旁路告警文件损坏（{}）：{e}", path.display());
            None
        }
    }
}

fn resolve_sidecar_alert_at(
    path: &std::path::Path,
    id: &str,
    status: &str,
) -> Result<bool, String> {
    let Some(mut alert) = read_sidecar_alert(path) else {
        return Ok(false);
    };
    if alert.id != id {
        return Ok(false);
    }
    if alert.status == STATUS_PENDING {
        alert.status = status.to_string();
        alert.resolved_at = Some(crate::db::now_ms());
        write_sidecar_at(path, &alert)?;
    }
    Ok(true)
}

/// 旁路告警（读库失败时通知中心回退展示）：仅当启动自检写下了打开失败
/// 的旁路文件时返回它。
pub(crate) fn sidecar_open_failed_alert<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
) -> Option<NotificationView> {
    read_sidecar_alert(&sidecar_path(app))
}

pub(crate) fn resolve_sidecar_open_failed_alert<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    id: &str,
    status: &str,
) -> Result<bool, String> {
    resolve_sidecar_alert_at(&sidecar_path(app), id, status)
}

pub(crate) fn clear_resolved_sidecar_open_failed_alert<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
) -> Result<usize, String> {
    let path = sidecar_path(app);
    match read_sidecar_alert(&path) {
        Some(alert) if alert.status != STATUS_PENDING => {
            std::fs::remove_file(&path).map_err(|e| format!("删除已处理旁路告警失败：{e}"))?;
            Ok(1)
        }
        _ => Ok(0),
    }
}

fn write_open_failure_sidecar<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    title: &str,
    body: &str,
) -> Result<(), String> {
    let (id, payload) = alert_identity("db-open-failed", ALERT_TYPE_OPEN);
    let alert = NotificationView {
        id,
        kind: KIND_SERVICE_ALERT.to_string(),
        title: title.to_string(),
        body: body.to_string(),
        payload,
        status: STATUS_PENDING.to_string(),
        created_at: crate::db::now_ms(),
        resolved_at: None,
    };
    write_sidecar_at(&sidecar_path(app), &alert)
}

/// 打开已恢复：把上次打开失败时落在旁路文件里的告警回灌进通知表（历史可回看，
/// 恢复后转 done/保留 dismissed），然后清掉旁路文件。
fn reconcile_sidecar_open_failure_alert<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    let path = sidecar_path(app);
    let Some(alert) = read_sidecar_alert(&path) else {
        return;
    };
    match open_db(app) {
        Ok(conn) => {
            if let Err(e) = ingest_sidecar_alert(&conn, &alert) {
                eprintln!("[db] 回灌旁路告警失败（保留文件下次再试）：{e}");
                return;
            }
            if let Err(e) = std::fs::remove_file(&path) {
                eprintln!("[db] 清理旁路告警文件失败（{}）：{e}", path.display());
            }
            crate::notifications::emit_changed(app);
        }
        Err(e) => eprintln!("[db] 回灌旁路告警时打开数据库失败（保留文件下次再试）：{e}"),
    }
}

fn ingest_sidecar_alert(
    conn: &rusqlite::Connection,
    alert: &NotificationView,
) -> Result<(), String> {
    crate::notifications::notif_insert(
        conn,
        &alert.id,
        &alert.kind,
        &alert.title,
        &alert.body,
        &alert.payload,
    )?;
    let target = if alert.status == STATUS_PENDING {
        STATUS_DONE
    } else {
        alert.status.as_str()
    };
    crate::notifications::notif_resolve(conn, &alert.id, target)
}

/// 打开成功的收尾：迁移完成 → 回灌/收掉历史打开失败告警
fn clear_open_alert<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    reconcile_sidecar_open_failure_alert(app);
    let _ = crate::notifications::resolve_service_alert(app, SERVICE_ID, ALERT_TYPE_OPEN, None);
}

/// 打开失败：一次性服务告警（正文含数据目录）+ Error 审计
fn report_open_failure<R: tauri::Runtime>(app: &tauri::AppHandle<R>, dir: &str, err: &str) {
    let title = "数据库打开失败";
    let body = format!(
        "数据库迁移/打开失败，本次启动不可用。数据目录：{dir}。请把该目录整个保留后反馈排障；不要手动删改库文件。错误：{err}"
    );
    if let Err(db_err) = raise_alert(app, ALERT_TYPE_OPEN, "db-open-failed", title, &body) {
        // 库打不开时通知表本身不可写：告警改落旁路文件，通知中心读库失败时
        // 回退展示；下次打开成功再回灌成历史行并清掉旁路文件。
        if let Err(sidecar_err) = write_open_failure_sidecar(app, title, &body) {
            eprintln!("[db] 打开失败告警落库失败（{db_err}），旁路文件也写失败（{sidecar_err}）");
        }
    }
    crate::audit_event!(
        app,
        crate::audit::AuditLevel::Error,
        "db.open_failed",
        "dir" => dir.to_string(),
        "reason" => err.to_string(),
    );
}

/// quick_check 结论落地：异常 → 告警 + 审计（建议备份恢复）；干净 → 收掉历史告警
fn apply_quick_check_outcome<R: tauri::Runtime>(app: &tauri::AppHandle<R>, outcome: CheckOutcome) {
    match outcome {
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
            if let Err(e) = raise_alert(
                app,
                ALERT_TYPE_CHECK,
                "db-quick-check",
                "数据库完整性自检未通过",
                &format!(
                    "quick_check 报告 {summary}。建议立即用设置页「整库备份与恢复」恢复备份；继续使用可能加剧损坏。"
                ),
            ) {
                eprintln!("[db] quick_check 告警写入失败：{e}");
            }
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
            if let Err(write_err) = raise_alert(
                app,
                ALERT_TYPE_CHECK,
                "db-quick-check",
                "数据库完整性自检未通过",
                &format!("quick_check 执行失败：{e}。建议用设置页「整库备份与恢复」恢复备份。"),
            ) {
                eprintln!("[db] quick_check 告警写入失败：{write_err}");
            }
            crate::audit_event!(
                app,
                crate::audit::AuditLevel::Warn,
                "db.quick_check_failed",
                "err" => e,
            );
        }
    }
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
            clear_open_alert(app);
            let outcome = quick_check_result(&conn);
            apply_quick_check_outcome(app, outcome);
        }
        Err(e) => report_open_failure(app, &dir, &e),
    }
}

#[cfg(test)]
mod tests;
