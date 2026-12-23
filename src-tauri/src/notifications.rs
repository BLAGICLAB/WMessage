//! Agent 通知中心（持久化消息）。
//!
//! 「需要用户决策」的 Agent 事件统一落 `notifications` 表，以消息形式
//! 在主窗口通知页呈现——每条消息独立成行、持久化、互不覆盖：
//! - `memory_proposal`：记忆待确认提案（`memory::extract` confirm 档入队）
//! - `artifact_bind`：任务卡执行产物待绑定（原挂件 ArtifactBatchDialog 弹窗迁移）
//!
//! 另一类 `service_alert` 是**只告知不决策**：受管服务的资源告警与端口违规。
//! 它不需要用户做选择，但必须让用户看见——系统通知依赖通知插件，插件没装
//! 就静默跳过，那时它是唯一的去处。
//!
//! 幂等：id 由各来源生成（`memory:{session}:{ts}` / `artifact:{task_id}:{sid}`），
//! `INSERT OR IGNORE` 保证同 id 不重复。
//! 操作面：通知页按钮 + 设置页记忆面板双入口，
//! 既有命令尾部挂 resolution 回写，保证任一处操作后消息状态一致；
//! 每次变更广播 `notifications-changed`，前端刷新列表与导航角标。
//! 注意：广播由各落库/回写调用方在成功后自行触发（见 emit_changed 调用点），
//! 本模块的 notif_insert / notif_resolve 等纯 DB 内核不发事件。

use crate::db::now_ms;
use crate::error::{CommandError, CommandResult};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tauri::{AppHandle, Emitter};

pub const EVENT_CHANGED: &str = "notifications-changed";

/// 待处理状态（通知页默认页签）
pub const STATUS_PENDING: &str = "pending";
pub const STATUS_DONE: &str = "done";
pub const STATUS_DISMISSED: &str = "dismissed";

pub const KIND_MEMORY: &str = "memory_proposal";
pub const KIND_ARTIFACT: &str = "artifact_bind";
/// 任务执行提问（ask_user）：ask 端落队列、应答端 `ask_respond` 处理。
/// payload = {questionId, taskId, nodeTitle, question, why, options, assumption, createdAt}
/// （画布时代旧 kind=workflow_question 的历史行由 open_db 退役清扫一次性删除）
pub const KIND_TASK_QUESTION: &str = "task_question";
/// 受管服务告警（资源超阈值 / 端口违规）：只告知，不要求决策——
/// 用户点「知道了」即算处理。payload 带 (serviceId, alertType, warning) 三元组，
/// 供告警条件消失时精确撤收。
pub const KIND_SERVICE_ALERT: &str = "service_alert";
/// 提醒已投递的留档行：提醒通知只走系统通知层（effects），插件层 show()
/// 恒 Ok 不可检测真实投递——留档行是「已尝试投递」的账，丢了不再是静默。
pub const KIND_REMINDER: &str = "reminder";

/// 提醒留档行的 id：`reminder-fired-<提醒 id>-<触发时刻毫秒>`。带触发时刻是
/// 因为插入是幂等的（同 id 跳过）——周期提醒每次触发、以及 at-least-once 下的
/// 重复投递，都得各记一行，固定 id 会被吞成「只记第一次」。
pub(crate) fn reminder_archive_id(reminder_id: &str, fired_at_ms: i64) -> String {
    format!("reminder-fired-{reminder_id}-{fired_at_ms}")
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct NotificationView {
    pub id: String,
    pub kind: String,
    pub title: String,
    pub body: String,
    pub payload: Value,
    pub status: String,
    pub created_at: i64,
    pub resolved_at: Option<i64>,
}

fn ensure_table(conn: &rusqlite::Connection) -> Result<(), String> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS notifications(
           id          TEXT PRIMARY KEY,
           kind        TEXT NOT NULL,
           title       TEXT NOT NULL,
           body        TEXT NOT NULL DEFAULT '',
           payload     TEXT NOT NULL,
           status      TEXT NOT NULL DEFAULT 'pending',
           created_at  TEXT NOT NULL,
           resolved_at TEXT
         );",
    )
    .map_err(|e| e.to_string())
}

/// 幂等插入：同 id 已存在则跳过（含已处理的——操作过的消息不被同源事件复活）
pub fn notif_insert(
    conn: &rusqlite::Connection,
    id: &str,
    kind: &str,
    title: &str,
    body: &str,
    payload: &Value,
) -> Result<bool, String> {
    insert_with_status(conn, id, kind, title, body, payload, STATUS_PENDING)
}

/// 带初始状态的插入内核：提醒留档行（KIND_REMINDER）出生即 done——它记的是
/// 「已尝试投递」，不是待处理项。
pub fn insert_with_status(
    conn: &rusqlite::Connection,
    id: &str,
    kind: &str,
    title: &str,
    body: &str,
    payload: &Value,
    status: &str,
) -> Result<bool, String> {
    ensure_table(conn)?;
    let n = conn
        .execute(
            "INSERT OR IGNORE INTO notifications (id, kind, title, body, payload, status, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            rusqlite::params![
                id,
                kind,
                title,
                body,
                payload.to_string(),
                status,
                now_ms().to_string()
            ],
        )
        .map_err(|e| e.to_string())?;
    Ok(n > 0)
}

fn row_to_view(r: &rusqlite::Row) -> rusqlite::Result<NotificationView> {
    let payload_raw: String = r.get(4)?;
    // 单行损坏降级不炸整个列表，但 stderr 留痕——schema/数据损坏要可诊断，
    // 不能让前端把 1970 时间戳/空 payload 当成正常数据
    let id: String = r.get(0)?;
    let payload = serde_json::from_str(&payload_raw).unwrap_or_else(|e| {
        eprintln!("[notifications] payload JSON 损坏（id={id}）：{e}");
        Value::Null
    });
    let created_at_raw: String = r.get(6)?;
    let created_at = created_at_raw.parse::<i64>().unwrap_or_else(|e| {
        eprintln!("[notifications] created_at 非时间戳（id={id}，原值={created_at_raw}）：{e}");
        0
    });
    Ok(NotificationView {
        id,
        kind: r.get(1)?,
        title: r.get(2)?,
        body: r.get(3)?,
        payload,
        status: r.get(5)?,
        created_at,
        resolved_at: r
            .get::<_, Option<String>>(7)?
            .and_then(|s| s.parse::<i64>().ok()),
    })
}

/// 按 id 取单条应答端读问题 payload；不存在 → None）
pub fn notif_get(
    conn: &rusqlite::Connection,
    id: &str,
) -> Result<Option<NotificationView>, String> {
    ensure_table(conn)?;
    let mut stmt = conn
        .prepare(
            "SELECT id, kind, title, body, payload, status, created_at, resolved_at
             FROM notifications WHERE id = ?1",
        )
        .map_err(|e| e.to_string())?;
    let mut rows = stmt
        .query_map([id], row_to_view)
        .map_err(|e| e.to_string())?;
    rows.next().transpose().map_err(|e| e.to_string())
}

/// 列表（新→旧）；status=None 全量
/// 通知列表的默认上限：通知表只增不减（服务告警/留档行/提问卡都落这里），
/// 全量拉取在长使用期会线性变慢——界面按新→旧展示，最新的 500 条足够一屏
/// 之外的回看走分页。
const NOTIF_LIST_LIMIT: i64 = 500;

fn notif_list(
    conn: &rusqlite::Connection,
    status: Option<&str>,
    limit: i64,
) -> Result<Vec<NotificationView>, String> {
    ensure_table(conn)?;
    // created_at 存的是 TEXT 时间戳，排序按数值 CAST 后比较——
    // 纯字典序在位数不一致（时钟回拨到 2001 前等）时会排错
    let (sql, param): (&str, Vec<Box<dyn rusqlite::types::ToSql>>) = match status {
        Some(s) => (
            "SELECT id, kind, title, body, payload, status, created_at, resolved_at
             FROM notifications WHERE status = ?1 ORDER BY CAST(created_at AS INTEGER) DESC, rowid DESC
             LIMIT ?2",
            vec![Box::new(s.to_string()), Box::new(limit)],
        ),
        None => (
            "SELECT id, kind, title, body, payload, status, created_at, resolved_at
             FROM notifications ORDER BY CAST(created_at AS INTEGER) DESC, rowid DESC
             LIMIT ?1",
            vec![Box::new(limit)],
        ),
    };
    let mut stmt = conn.prepare(sql).map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(rusqlite::params_from_iter(param), row_to_view)
        .map_err(|e| e.to_string())?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())
}

/// 解决一条通知（done / dismissed）；不存在时静默成功（幂等）。
/// pub(crate)：记忆面板命令的操作回写也走这里。
pub(crate) fn notif_resolve(
    conn: &rusqlite::Connection,
    id: &str,
    status: &str,
) -> Result<(), String> {
    ensure_table(conn)?;
    conn.execute(
        "UPDATE notifications SET status = ?2, resolved_at = ?3
         WHERE id = ?1 AND status = 'pending'",
        rusqlite::params![id, status, now_ms().to_string()],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// 按 taskId 解决 pending 的 artifact_bind 通知（confirm_artifact_batch 成功后调用）
pub fn notif_resolve_artifact(conn: &rusqlite::Connection, task_id: &str) -> Result<(), String> {
    ensure_table(conn)?;
    let ids: Vec<String> = {
        let mut stmt = conn
            .prepare(
                "SELECT id, payload FROM notifications
                 WHERE kind = ?1 AND status = 'pending'",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([KIND_ARTIFACT], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?
            .into_iter()
            .filter(|(_, p)| {
                serde_json::from_str::<Value>(p)
                    .ok()
                    .and_then(|v| v.get("taskId").and_then(Value::as_str).map(String::from))
                    .as_deref()
                    == Some(task_id)
            })
            .map(|(id, _)| id)
            .collect()
    };
    for id in ids {
        notif_resolve(conn, &id, STATUS_DONE)?;
    }
    Ok(())
}

/// 记忆提案通知同步（`mem_pending_approve` / `mem_pending_reject` 尾部调用）：
/// 遍历 pending 的 memory_proposal 通知，把 payload.ids 中已不在 mem_pending 表的
/// id 剔除；剔完为空则整条按 `resolved_status`（approve→done / reject→dismissed）
/// 解决。局部收下/忽略同样正确。
pub fn notif_sync_memory(conn: &rusqlite::Connection, resolved_status: &str) -> Result<(), String> {
    ensure_table(conn)?;
    let entries: Vec<(String, Value)> = {
        let mut stmt = conn
            .prepare(
                "SELECT id, payload FROM notifications
                 WHERE kind = ?1 AND status = 'pending'",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([KIND_MEMORY], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?
            .into_iter()
            .map(|(id, p)| (id, serde_json::from_str::<Value>(&p).unwrap_or(Value::Null)))
            .collect()
    };
    for (id, payload) in entries {
        let Some(ids) = payload.get("ids").and_then(Value::as_array) else {
            continue;
        };
        let mut remaining: Vec<i64> = Vec::new();
        for v in ids {
            let Some(pid) = v.as_i64() else { continue };
            let exists: bool = conn
                .query_row(
                    "SELECT COUNT(*) FROM mem_pending WHERE id = ?1",
                    [pid],
                    |r| r.get::<_, i64>(0),
                )
                .map(|c| c > 0)
                .unwrap_or(false);
            if exists {
                remaining.push(pid);
            }
        }
        if remaining.is_empty() {
            notif_resolve(conn, &id, resolved_status)?;
        } else if remaining.len() != ids.len() {
            let new_payload = serde_json::json!({ "ids": remaining });
            conn.execute(
                "UPDATE notifications SET payload = ?2 WHERE id = ?1",
                rusqlite::params![id, new_payload.to_string()],
            )
            .map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

/// 变更广播（插入/解决后调用；无 AppHandle 场景静默跳过——测试环境）
pub fn emit_changed<R: tauri::Runtime>(app: &AppHandle<R>) {
    let _ = app.emit(EVENT_CHANGED, serde_json::json!({}));
}

/// 解决某服务某类告警的待处理通知（告警条件消失时调用）。
///
/// 按 payload 的 (serviceId, alertType, warning) 三元组匹配。同一类告警再次
/// 出现是新一集（通知 id 带时间戳），但**条件持续期间**不该让通知角标一直涨
/// ——条件消失就把上一集收掉（done），历史仍能在「全部」页签看到。
///
/// 返回解决了几条。
pub fn notif_resolve_service_alert(
    conn: &rusqlite::Connection,
    service_id: &str,
    alert_type: &str,
    warning: Option<&str>,
) -> Result<usize, String> {
    ensure_table(conn)?;
    let ids: Vec<String> = {
        let mut stmt = conn
            .prepare(
                "SELECT id, payload FROM notifications
                 WHERE kind = ?1 AND status = 'pending'",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([KIND_SERVICE_ALERT], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })
            .map_err(|e| e.to_string())?;
        let rows = rows
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        rows.into_iter()
            .filter(|(_, p)| {
                let v: Value = serde_json::from_str(p).unwrap_or(Value::Null);
                let s = |k: &str| v.get(k).and_then(Value::as_str);
                s("serviceId") == Some(service_id)
                    && s("alertType") == Some(alert_type)
                    && match warning {
                        Some(w) => s("warning") == Some(w),
                        None => v.get("warning").is_none(),
                    }
            })
            .map(|(id, _)| id)
            .collect()
    };
    for id in &ids {
        notif_resolve(conn, id, STATUS_DONE)?;
    }
    Ok(ids.len())
}

/// 往通知中心投递一条服务告警（服务层调用）。
///
/// 幂等：同 id 已存在则不重复插入（`INSERT OR IGNORE`）。
pub fn insert_service_alert<R: tauri::Runtime>(
    app: &AppHandle<R>,
    id: &str,
    title: &str,
    body: &str,
    payload: &Value,
) -> Result<bool, String> {
    let conn = crate::db::open_db(app)?;
    let inserted = notif_insert(&conn, id, KIND_SERVICE_ALERT, title, body, payload)?;
    if inserted {
        emit_changed(app);
    }
    Ok(inserted)
}

/// 收掉某服务某类告警的待处理通知（告警条件消失时调用）。
pub fn resolve_service_alert<R: tauri::Runtime>(
    app: &AppHandle<R>,
    service_id: &str,
    alert_type: &str,
    warning: Option<&str>,
) -> Result<usize, String> {
    let conn = crate::db::open_db(app)?;
    let n = notif_resolve_service_alert(&conn, service_id, alert_type, warning)?;
    if n > 0 {
        emit_changed(app);
    }
    Ok(n)
}

/// 前端面静默失败转服务告警（macOS 通知授权被拒等——前端没有通知中心的
/// 直接写入口）。同条件反复上报按 (serviceId, alertType) 先收上一集再插，
/// 角标不涨（服务告警口径）。
#[tauri::command]
pub async fn frontend_service_alert(
    app: AppHandle,
    title: String,
    body: String,
) -> CommandResult<bool> {
    let app2 = app.clone();
    let inserted = tauri::async_runtime::spawn_blocking(move || {
        const SERVICE_ID: &str = "frontend";
        const ALERT_TYPE: &str = "permission";
        let _ = resolve_service_alert(&app2, SERVICE_ID, ALERT_TYPE, None);
        let id = format!(
            "frontend-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis())
                .unwrap_or(0)
        );
        let payload = serde_json::json!({
            "serviceId": SERVICE_ID,
            "alertType": ALERT_TYPE,
        });
        insert_service_alert(&app2, &id, &title, &body, &payload)
    })
    .await
    .map_err(|e| CommandError::Internal(format!("告警线程 join 失败：{e}")))?;
    match inserted {
        Ok(v) => Ok(v),
        Err(e) => Err(CommandError::Internal(format!("服务告警写入失败：{e}"))),
    }
}

// tauri 命令

/// 读库失败时的旁路告警回退（纯函数可测）：数据库打不开时通知表不可读，
/// 但启动自检的「数据库打开失败」告警可能落在独立旁路文件里——列表仍要
/// 能看见它，否则恰好在最需要告警时整页报错。无旁路告警则原错误上抛。
fn notif_list_with_fallback(
    status: Option<&str>,
    limit: i64,
    sidecar: Option<NotificationView>,
    db_err: String,
) -> Result<Vec<NotificationView>, String> {
    let Some(alert) = sidecar else {
        return Err(db_err);
    };
    let status_ok = match status {
        None => true,
        Some(s) => s == alert.status,
    };
    Ok(if status_ok && limit > 0 {
        vec![alert]
    } else {
        Vec::new()
    })
}

fn notif_pending_count_with_fallback(
    sidecar: Option<NotificationView>,
    db_err: String,
) -> Result<usize, String> {
    match sidecar {
        Some(alert) => Ok(usize::from(alert.status == STATUS_PENDING)),
        None => Err(db_err),
    }
}

/// 通知列表（新→旧）；status 传 "pending"/"done"/"dismissed"，缺省全量。
/// limit 缺省取 NOTIF_LIST_LIMIT（表只增不减，全量拉取线性变慢；分页留待
/// 前端接入时按 offset 扩展）。
#[tauri::command]
pub async fn notifications_list(
    app: AppHandle,
    status: Option<String>,
    limit: Option<i64>,
) -> CommandResult<Vec<NotificationView>> {
    let r =
        tauri::async_runtime::spawn_blocking(move || -> Result<Vec<NotificationView>, String> {
            let lim = limit.unwrap_or(NOTIF_LIST_LIMIT);
            match crate::db::open_db(&app) {
                Ok(conn) => notif_list(&conn, status.as_deref(), lim),
                Err(e) => {
                    let sidecar = crate::db::integrity::sidecar_open_failed_alert(&app);
                    notif_list_with_fallback(status.as_deref(), lim, sidecar, e)
                }
            }
        })
        .await;
    r.map_err(|e| CommandError::from(format!("通知列表线程 join 失败：{e}")))?
        .map_err(CommandError::DbError)
}

/// 待处理通知数（导航栏角标）
#[tauri::command]
pub async fn notifications_pending_count(app: AppHandle) -> CommandResult<usize> {
    let r = tauri::async_runtime::spawn_blocking(move || -> Result<usize, String> {
        let conn = match crate::db::open_db(&app) {
            Ok(conn) => conn,
            Err(e) => {
                let sidecar = crate::db::integrity::sidecar_open_failed_alert(&app);
                return notif_pending_count_with_fallback(sidecar, e);
            }
        };
        ensure_table(&conn)?;
        let n: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM notifications WHERE status = 'pending'",
                [],
                |r| r.get(0),
            )
            .map_err(|e| e.to_string())?;
        Ok(n as usize)
    })
    .await;
    r.map_err(|e| CommandError::from(format!("通知计数线程 join 失败：{e}")))?
        .map_err(CommandError::DbError)
}

/// 解决状态取值校验（纯函数）：仅允许 done / dismissed。
///
/// 参数非法是「用户可修正后重试」，报 `InvalidArgument`（recoverable=true）；
/// 降级成 Internal（recoverable=false）会让前端只提示「反馈日志」，
/// 而这条错误用户改个状态就能重试。
fn validate_resolve_status(status: &str) -> CommandResult<()> {
    if status != STATUS_DONE && status != STATUS_DISMISSED {
        return Err(CommandError::InvalidArgument {
            field: "status".into(),
            value: status.to_string(),
            reason: format!("仅允许 {STATUS_DONE}/{STATUS_DISMISSED}"),
        });
    }
    Ok(())
}

/// 解决一条通知：status 仅允许 done / dismissed（通知页「忽略/跳过」走这里）
#[tauri::command]
pub async fn notifications_resolve(
    app: AppHandle,
    id: String,
    status: String,
) -> CommandResult<()> {
    validate_resolve_status(&status)?;
    let app2 = app.clone();
    let r = tauri::async_runtime::spawn_blocking(move || -> Result<(), String> {
        match crate::db::open_db(&app2) {
            Ok(conn) => notif_resolve(&conn, &id, &status),
            Err(db_err) => {
                let handled =
                    crate::db::integrity::resolve_sidecar_open_failed_alert(&app2, &id, &status)?;
                if handled {
                    Ok(())
                } else {
                    Err(db_err)
                }
            }
        }
    })
    .await;
    r.map_err(|e| CommandError::from(format!("通知解决线程 join 失败：{e}")))?
        .map_err(CommandError::DbError)?;
    emit_changed(&app);
    Ok(())
}

/// pending 超时回收：超过 keep_hours 仍未处理的提示行转 dismissed（通知页
/// 可见，不是静默消失）。task_question（待答）豁免——提问等待可达 24h 属
/// 合法长挂，聚合面/应答入口都读它。启动 + 每日各跑一次。
pub fn sweep_stale_pending(conn: &rusqlite::Connection, keep_hours: i64) -> Result<usize, String> {
    ensure_table(conn)?;
    let cutoff = (now_ms() - keep_hours * 3600 * 1000).to_string();
    conn.execute(
        "UPDATE notifications SET status = ?2, resolved_at = ?3 \
           WHERE status = ?1 AND created_at < ?4 AND kind != ?5",
        rusqlite::params![
            STATUS_PENDING,
            STATUS_DISMISSED,
            now_ms().to_string(),
            cutoff,
            KIND_TASK_QUESTION,
        ],
    )
    .map_err(|e| e.to_string())
}

/// pending 行的保留时长：3 天没处理的提示自动归档——通知页翻旧账够了，
/// 更久的就是该清的噪音
const STALE_PENDING_KEEP_HOURS: i64 = 72;
const STALE_PENDING_SWEEP_INTERVAL_SECS: u64 = 24 * 60 * 60;

/// 每日循环（与 trace 保留期清扫同节奏）：启动即扫一次 + 每 24h 一轮。
pub fn spawn_pending_sweep(app: &tauri::AppHandle) {
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            let h = handle.clone();
            let swept = tauri::async_runtime::spawn_blocking(move || {
                let _g = crate::db::lock_db_write();
                let conn = crate::db::open_db(&h).map_err(|e| e.to_string())?;
                sweep_stale_pending(&conn, STALE_PENDING_KEEP_HOURS)
            })
            .await;
            match swept {
                Ok(Ok(0)) => {}
                Ok(Ok(n)) => crate::audit::write_event(
                    &handle,
                    crate::audit::AuditLevel::Info,
                    "notifications.pending_swept",
                    &[("count", n.to_string())],
                ),
                Ok(Err(e)) => crate::audit::write_event(
                    &handle,
                    crate::audit::AuditLevel::Warn,
                    "notifications.pending_sweep_fail",
                    &[("err", e)],
                ),
                Err(e) => crate::audit::write_event(
                    &handle,
                    crate::audit::AuditLevel::Warn,
                    "notifications.pending_sweep_fail",
                    &[("err", e.to_string())],
                ),
            }
            tokio::time::sleep(std::time::Duration::from_secs(
                STALE_PENDING_SWEEP_INTERVAL_SECS,
            ))
            .await;
        }
    });
}

/// 清空已处理消息（done + dismissed）
#[tauri::command]
pub async fn notifications_clear_done(app: AppHandle) -> CommandResult<usize> {
    let app2 = app.clone();
    let r = tauri::async_runtime::spawn_blocking(move || -> Result<usize, String> {
        match crate::db::open_db(&app2) {
            Ok(conn) => {
                ensure_table(&conn)?;
                conn.execute(
                    "DELETE FROM notifications WHERE status IN ('done','dismissed')",
                    [],
                )
                .map_err(|e| e.to_string())
            }
            Err(db_err) => {
                let removed =
                    crate::db::integrity::clear_resolved_sidecar_open_failed_alert(&app2)?;
                if removed > 0 {
                    Ok(removed)
                } else {
                    Err(db_err)
                }
            }
        }
    })
    .await;
    let n = r
        .map_err(|e| CommandError::from(format!("清空通知线程 join 失败：{e}")))?
        .map_err(CommandError::DbError)?;
    emit_changed(&app);
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;
    /// 数据库打不开时通知列表/待处理计数回退读旁路告警（而不是整页报错）。
    #[test]
    fn list_and_count_fall_back_to_sidecar_when_db_unavailable() {
        let alert = NotificationView {
            id: "db-open-failed-1".into(),
            kind: KIND_SERVICE_ALERT.into(),
            title: "数据库打开失败".into(),
            body: "数据目录：/tmp/x".into(),
            payload: serde_json::json!({"serviceId":"db_integrity","alertType":"open_failed"}),
            status: STATUS_PENDING.into(),
            created_at: 1,
            resolved_at: None,
        };
        let got =
            notif_list_with_fallback(None, 500, Some(alert.clone()), "db down".into()).unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].id, "db-open-failed-1");
        let got = notif_list_with_fallback(
            Some(STATUS_PENDING),
            500,
            Some(alert.clone()),
            "db down".into(),
        )
        .unwrap();
        assert_eq!(got.len(), 1, "待处理页签也要可见");
        let got = notif_list_with_fallback(
            Some(STATUS_DONE),
            500,
            Some(alert.clone()),
            "db down".into(),
        )
        .unwrap();
        assert!(got.is_empty(), "状态筛选不符不展示");
        assert_eq!(
            notif_pending_count_with_fallback(Some(alert.clone()), "db down".into()).unwrap(),
            1
        );
        let mut done = alert;
        done.status = STATUS_DONE.into();
        assert_eq!(
            notif_pending_count_with_fallback(Some(done), "db down".into()).unwrap(),
            0
        );
        assert!(
            notif_list_with_fallback(None, 500, None, "db down".into()).is_err(),
            "没有旁路告警时仍把数据库错误上抛"
        );
        assert!(notif_pending_count_with_fallback(None, "db down".into()).is_err());
    }

    fn mem_conn() -> rusqlite::Connection {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        // mem_pending 表供 sync 用例使用（同 memory::extract 建表语句）
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS mem_pending(
               id INTEGER PRIMARY KEY AUTOINCREMENT,
               content TEXT NOT NULL, kind TEXT NOT NULL,
               importance INTEGER NOT NULL DEFAULT 2,
               session_id TEXT NOT NULL, created_at TEXT NOT NULL);",
        )
        .unwrap();
        conn
    }

    /// 非法状态是「用户可修正后重试」的参数错误——必须报可恢复的
    /// `InvalidArgument`；降级成 `Internal`（不可恢复）会让前端只让用户
    /// 「反馈日志」，而这条错误改个状态就能重试。
    #[test]
    fn resolve_illegal_status_is_recoverable_invalid_argument() {
        let err = validate_resolve_status("nope").expect_err("非法状态必须被拒");
        match &err {
            CommandError::InvalidArgument {
                field,
                value,
                reason,
            } => {
                assert_eq!(field, "status");
                assert_eq!(value, "nope");
                assert!(
                    reason.contains(STATUS_DONE) && reason.contains(STATUS_DISMISSED),
                    "要说清允许哪些值：{reason}"
                );
            }
            other => panic!("非法状态应报 InvalidArgument，got {other:?}"),
        }
        assert!(
            err.is_recoverable(),
            "参数非法是用户可修正后重试的错误，必须 recoverable=true"
        );
        // 合法值放行
        assert!(validate_resolve_status(STATUS_DONE).is_ok());
        assert!(validate_resolve_status(STATUS_DISMISSED).is_ok());
    }

    #[test]
    fn insert_idempotent_same_id() {
        let conn = mem_conn();
        let payload = serde_json::json!({ "ids": [1, 2] });
        assert!(notif_insert(&conn, "memory:s1:1", KIND_MEMORY, "t", "b", &payload).unwrap());
        // 同 id 二次插入被 IGNORE，且已处理状态也不复活
        assert!(!notif_insert(&conn, "memory:s1:1", KIND_MEMORY, "t", "b", &payload).unwrap());
        notif_resolve(&conn, "memory:s1:1", STATUS_DONE).unwrap();
        assert!(!notif_insert(&conn, "memory:s1:1", KIND_MEMORY, "t", "b", &payload).unwrap());
        assert_eq!(notif_list(&conn, None, 100).unwrap().len(), 1);
        assert_eq!(notif_list(&conn, None, 100).unwrap()[0].status, STATUS_DONE);
    }

    #[test]
    fn resolve_only_pending() {
        let conn = mem_conn();
        notif_insert(&conn, "memory:s9:1", KIND_MEMORY, "t", "", &Value::Null).unwrap();
        notif_resolve(&conn, "memory:s9:1", STATUS_DISMISSED).unwrap();
        // 已解决后再 resolve（幂等保护：只改 pending 行）不覆盖 resolved_at 语义
        notif_resolve(&conn, "memory:s9:1", STATUS_DONE).unwrap();
        let v = notif_list(&conn, None, 100).unwrap();
        assert_eq!(v[0].status, STATUS_DISMISSED);
    }

    #[test]
    fn sync_memory_resolves_when_all_processed() {
        let conn = mem_conn();
        conn.execute(
            "INSERT INTO mem_pending (content, kind, session_id, created_at) VALUES ('a','fact','s','1')",
            [],
        )
        .unwrap();
        let pid: i64 = conn.last_insert_rowid();
        notif_insert(
            &conn,
            "memory:s1:1",
            KIND_MEMORY,
            "t",
            "",
            &serde_json::json!({ "ids": [pid] }),
        )
        .unwrap();
        // 队列行被收下删除 → 通知整条 done
        conn.execute("DELETE FROM mem_pending WHERE id = ?1", [pid])
            .unwrap();
        notif_sync_memory(&conn, STATUS_DONE).unwrap();
        assert_eq!(notif_list(&conn, None, 100).unwrap()[0].status, STATUS_DONE);
    }

    #[test]
    fn sync_memory_trims_partial_and_keeps_pending() {
        let conn = mem_conn();
        for c in ["a", "b"] {
            conn.execute(
                "INSERT INTO mem_pending (content, kind, session_id, created_at) VALUES (?1,'fact','s','1')",
                [c],
            )
            .unwrap();
        }
        let (p1, p2) = {
            let mut stmt = conn
                .prepare("SELECT id FROM mem_pending ORDER BY id")
                .unwrap();
            let rows: Vec<i64> = stmt
                .query_map([], |r| r.get(0))
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap();
            (rows[0], rows[1])
        };
        notif_insert(
            &conn,
            "memory:s1:1",
            KIND_MEMORY,
            "t",
            "",
            &serde_json::json!({ "ids": [p1, p2] }),
        )
        .unwrap();
        // 只收下 p1：通知保留 pending，payload 收缩为 [p2]
        conn.execute("DELETE FROM mem_pending WHERE id = ?1", [p1])
            .unwrap();
        notif_sync_memory(&conn, STATUS_DONE).unwrap();
        let v = notif_list(&conn, Some(STATUS_PENDING), 100).unwrap();
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].payload["ids"], serde_json::json!([p2]));
    }

    #[test]
    fn resolve_artifact_by_task_id() {
        let conn = mem_conn();
        notif_insert(
            &conn,
            "artifact:t1:s1",
            KIND_ARTIFACT,
            "t",
            "",
            &serde_json::json!({ "taskId": "t1", "paths": ["/a"] }),
        )
        .unwrap();
        notif_insert(
            &conn,
            "artifact:t2:s2",
            KIND_ARTIFACT,
            "t",
            "",
            &serde_json::json!({ "taskId": "t2", "paths": ["/b"] }),
        )
        .unwrap();
        notif_resolve_artifact(&conn, "t1").unwrap();
        let pending = notif_list(&conn, Some(STATUS_PENDING), 100).unwrap();
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].id, "artifact:t2:s2");
        let done = notif_list(&conn, Some(STATUS_DONE), 100).unwrap();
        assert_eq!(done.len(), 1);
        assert_eq!(done[0].id, "artifact:t1:s1");
    }

    /// 服务告警按 (serviceId, alertType, warning) 三元组撤收：
    /// 同服务的不同告警项、别的服务，都不能被误收。
    #[test]
    fn resolve_service_alert_only_touches_the_matching_key() {
        let conn = mem_conn();
        let mk = |id: &str, sid: &str, atype: &str, warn: Option<&str>| {
            let mut payload = serde_json::json!({
                "serviceId": sid,
                "alertType": atype,
            });
            if let Some(w) = warn {
                payload["warning"] = serde_json::json!(w);
            }
            notif_insert(&conn, id, KIND_SERVICE_ALERT, "t", "", &payload).unwrap();
        };
        mk("s1:rss", "s1", "resource_warning", Some("rss_over_limit"));
        mk(
            "s1:cpu",
            "s1",
            "resource_warning",
            Some("cpu_sustained_high"),
        );
        mk("s2:rss", "s2", "resource_warning", Some("rss_over_limit"));
        mk("s1:vio", "s1", "port_violation", None);

        // 只收 s1 的 rss 那条
        let n =
            notif_resolve_service_alert(&conn, "s1", "resource_warning", Some("rss_over_limit"))
                .unwrap();
        assert_eq!(n, 1);
        let pending = notif_list(&conn, Some(STATUS_PENDING), 100).unwrap();
        let mut ids: Vec<&str> = pending.iter().map(|v| v.id.as_str()).collect();
        ids.sort();
        assert_eq!(ids, vec!["s1:cpu", "s1:vio", "s2:rss"]);
        // 收掉的那条转 done，不丢
        let done = notif_list(&conn, Some(STATUS_DONE), 100).unwrap();
        assert_eq!(done.len(), 1);
        assert_eq!(done[0].id, "s1:rss");
    }

    /// 没有 warning 字段的告警（端口违规）与带 warning 的告警不能互相误收。
    #[test]
    fn resolve_service_alert_without_warning_ignores_the_others() {
        let conn = mem_conn();
        notif_insert(
            &conn,
            "s1:vio",
            KIND_SERVICE_ALERT,
            "t",
            "",
            &serde_json::json!({ "serviceId": "s1", "alertType": "port_violation" }),
        )
        .unwrap();
        notif_insert(
            &conn,
            "s1:rss",
            KIND_SERVICE_ALERT,
            "t",
            "",
            &serde_json::json!({
                "serviceId": "s1",
                "alertType": "port_violation",
                "warning": "rss_over_limit",
            }),
        )
        .unwrap();
        let n = notif_resolve_service_alert(&conn, "s1", "port_violation", None).unwrap();
        assert_eq!(n, 1);
        let pending = notif_list(&conn, Some(STATUS_PENDING), 100).unwrap();
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].id, "s1:rss");
    }

    /// pending 超时回收：过窗 pending 转 dismissed（通知页可见）、待答豁免、
    /// done/dismissed 不动。
    #[test]
    fn stale_pending_sweep_respects_window_and_question_exemption() {
        let conn = mem_conn();
        ensure_table(&conn).unwrap();
        let old_ms = (now_ms() - 100 * 3600 * 1000).to_string();
        let fresh_ms = now_ms().to_string();
        for (id, kind, created) in [
            ("n-old", KIND_ARTIFACT, old_ms.clone()),
            ("n-fresh", KIND_ARTIFACT, fresh_ms.clone()),
            ("q-old", KIND_TASK_QUESTION, old_ms.clone()),
            ("d-old", KIND_SERVICE_ALERT, old_ms.clone()),
        ] {
            let status = if id == "d-old" {
                STATUS_DONE
            } else {
                STATUS_PENDING
            };
            conn.execute(
                "INSERT INTO notifications (id, kind, title, body, payload, status, created_at) VALUES (?1, ?2, '', '', '{}', ?3, ?4)",
                rusqlite::params![id, kind, status, created],
            )
            .unwrap();
        }
        let swept = sweep_stale_pending(&conn, 72).unwrap();
        assert_eq!(swept, 1, "只收过窗的普通 pending");
        let status_of = |id: &str| -> String {
            conn.query_row(
                "SELECT status FROM notifications WHERE id = ?1",
                [id],
                |r| r.get(0),
            )
            .unwrap()
        };
        assert_eq!(status_of("n-old"), STATUS_DISMISSED, "过窗 pending 归档");
        assert_eq!(status_of("n-fresh"), STATUS_PENDING, "窗内不动");
        assert_eq!(status_of("q-old"), STATUS_PENDING, "待答豁免");
        assert_eq!(status_of("d-old"), STATUS_DONE, "已处理行不动");
    }

    /// 提醒留档行：出生即 done、kind=reminder；同一提醒每次触发各记一行
    /// （周期提醒 / 重复投递都如实入账），只有完全同 id 才幂等跳过。
    #[test]
    fn reminder_archive_row_records_every_firing() {
        let conn = mem_conn();
        ensure_table(&conn).unwrap();
        let archive = |fired_at: i64| {
            let payload = serde_json::json!({ "reminderId": "r1", "firedAt": fired_at });
            insert_with_status(
                &conn,
                &reminder_archive_id("r1", fired_at),
                KIND_REMINDER,
                "提醒",
                "内容",
                &payload,
                STATUS_DONE,
            )
            .unwrap()
        };
        assert!(archive(1_000), "首次触发入账");
        assert!(archive(2_000), "周期提醒再次触发必须再入一行");
        assert!(!archive(2_000), "完全相同的 id 才幂等跳过");
        let rows = notif_list(&conn, Some(STATUS_DONE), 100).unwrap();
        let reminder_rows: Vec<_> = rows.iter().filter(|r| r.kind == KIND_REMINDER).collect();
        assert_eq!(reminder_rows.len(), 2, "两次触发 = 两行留档");
        assert!(
            reminder_rows.iter().all(|r| r.status == STATUS_DONE),
            "留档行不是待处理项，出生即 done"
        );
    }
}
