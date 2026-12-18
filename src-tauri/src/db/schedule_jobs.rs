//! 定时任务（定时任务模块，N-SCHED）：**内容型定时作业**存储。
//!
//! 与任务卡定时的本质区别：作业在到点前**没有**对应的任务卡——用户只写
//! 「要做什么」的内容，调度器到点才根据内容新建任务卡并交给机器人执行
//! （设计取舍见 docs 侧方案：「新建任务卡」而非「给现有卡设定时」）。

use serde::{Deserialize, Serialize};
use tauri::AppHandle;

// queries 子模块沿用原 `super::holding_db_write` / `super::tasks` 路径。
use crate::db::{holding_db_write, tasks};
use crate::error::{CommandError, CommandResult};

mod queries;
mod validate;

pub use queries::*;
pub(crate) use validate::validate_app_job_target;
use validate::validate_content;
pub use validate::{normalize_app_params, normalize_job_kind};

/// 单源 DDL：open_db 与测试建表共用
pub const SCHEDULED_JOBS_DDL: &str = "CREATE TABLE IF NOT EXISTS scheduled_jobs (
   id         TEXT PRIMARY KEY,
   content    TEXT NOT NULL,
   schedule   TEXT NOT NULL,
   sched_last INTEGER,
   enabled    INTEGER,
   created_at INTEGER,
   updated_at INTEGER,
   last_status TEXT,
   last_error TEXT,
   pause_on_failure INTEGER,
   retry_max  INTEGER,
   retry_at   INTEGER,
   retry_count INTEGER,
   mode       TEXT,
   kind       TEXT NOT NULL DEFAULT 'content',
   app_id     TEXT,
   app_params TEXT
 );";

/// 每作业保留的执行历史条数（借鉴 XXL-JOB 调度日志：查得到前几次跑得怎样即可，
/// 本地单机不做全量审计——审计走 audit 事件）
pub const JOB_RUNS_KEEP: usize = 20;

/// 单次执行历史 DDL：借鉴 XXL-JOB/Temporal 的 recent activity
///
/// job_content / job_schedule 是**消费时刻的快照**：一次性作业到点执行完，
/// 作业行会被删掉（作业即配置，不需要再留着）——但「它跑过什么」的账要留，
/// 留档行得自己认得出是哪个作业，否则只剩一串 uuid。快照随执行记录一起写，
/// 作业还在时以作业行为准（快照只是消费后的归属凭据）。
pub const SCHEDULED_JOB_RUNS_DDL: &str = "CREATE TABLE IF NOT EXISTS scheduled_job_runs (
   id         INTEGER PRIMARY KEY AUTOINCREMENT,
   job_id     TEXT NOT NULL,
   fired_at   INTEGER NOT NULL,
   status     TEXT NOT NULL,
   duration_ms INTEGER,
   summary    TEXT,
   card_id    TEXT,
   job_content TEXT,
   job_schedule TEXT
 );
 CREATE INDEX IF NOT EXISTS idx_job_runs_job ON scheduled_job_runs(job_id, id DESC);";

/// 幂等补列（老库缺快照列）：与 ensure_scheduled_jobs_columns 同模式
pub fn ensure_scheduled_job_runs_columns(conn: &rusqlite::Connection) -> Result<(), String> {
    super::ensure_columns(
        conn,
        "scheduled_job_runs",
        &[("job_content", "TEXT"), ("job_schedule", "TEXT")],
    )
}

/// 幂等补列：v1 已建表（无状态/重试列）的老库补齐，与 open_db 的 tasks 补列同模式
pub fn ensure_scheduled_jobs_columns(conn: &rusqlite::Connection) -> Result<(), String> {
    super::ensure_columns(
        conn,
        "scheduled_jobs",
        &[
            ("last_status", "TEXT"),
            ("last_error", "TEXT"),
            ("pause_on_failure", "INTEGER"),
            ("retry_max", "INTEGER"),
            ("retry_at", "INTEGER"),
            ("retry_count", "INTEGER"),
            ("mode", "TEXT"),
            ("kind", "TEXT NOT NULL DEFAULT 'content'"),
            ("app_id", "TEXT"),
            ("app_params", "TEXT"),
        ],
    )
}

/// 内容长度硬顶（一段「要做什么」的描述）
pub const MAX_JOB_CONTENT: usize = 500;

/// 失败重试上限（借鉴 XXL-JOB 失败重试次数；写入口硬顶，防配置成死循环重烧 LLM）
pub const MAX_RETRY: i64 = 5;

/// 失败重试延迟（固定 5 分钟退避：不做指数退避——本地单机场景固定间隔足够可预期）
pub const RETRY_DELAY_MS: i64 = 5 * 60 * 1000;

/// 执行档（mode 列）：auto = 到点直接执行（默认/存量）；preview = 预演
pub const JOB_MODE_AUTO: &str = "auto";
pub const JOB_MODE_PREVIEW: &str = "preview";

/// 作业类型（kind 列）：content = 内容型（到点新建任务卡交机器人执行，缺省）；
/// app = 程序型（到点直接运行程序，不调用大模型）
pub const JOB_KIND_CONTENT: &str = "content";
pub const JOB_KIND_APP: &str = "app";

/// 程序型作业参数 JSON 的字节上限
pub const MAX_APP_PARAMS_BYTES: usize = 64 * 1024;

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ScheduledJob {
    pub id: String,
    /// 要做什么（到点据此新建任务卡）
    pub content: String,
    /// 定时规则：daily:HH:MM / weekly:D:HH:MM / monthly:DD:HH:MM / at:YYYY-MM-DDTHH:MM
    pub schedule: String,
    /// 上次触发时间（epoch ms）
    pub sched_last: Option<i64>,
    /// 定时启用开关：None/Some(true) = 启用，Some(false) = 暂停（保留配置）
    #[serde(default)]
    pub enabled: Option<bool>,
    pub created_at: Option<i64>,
    pub updated_at: Option<i64>,
    /// 最近一次最终执行结果：None=从未跑，Some("ok")/Some("fail")（借鉴 K8s status）
    #[serde(default)]
    pub last_status: Option<String>,
    /// 最近一次失败的错误摘要（成功时清空）
    #[serde(default)]
    pub last_error: Option<String>,
    /// 失败后自动暂停（Temporal pauseOnFailure 借鉴）：最终失败 → enabled=0 + 通知
    #[serde(default)]
    pub pause_on_failure: Option<bool>,
    /// 失败重试次数上限（XXL-JOB 失败重试借鉴）：0 = 不重试
    #[serde(default)]
    pub retry_max: Option<i64>,
    /// 待重试触发时间（epoch ms）；非空且到点 → jobs_tick 直接触发（不等下一周期）
    #[serde(default)]
    pub retry_at: Option<i64>,
    /// 已重试次数（成功清零）
    #[serde(default)]
    pub retry_count: Option<i64>,
    /// 执行档：None/Some("auto") = 到点直接执行；Some("preview") = 预演（只建提案卡+通知，不执行）
    #[serde(default)]
    pub mode: Option<String>,
    /// 作业类型：None/Some("content") = 内容型；Some("app") = 程序型（用 app_id/app_params）
    #[serde(default)]
    pub kind: Option<String>,
    /// 程序型作业要运行的 app id
    #[serde(default)]
    pub app_id: Option<String>,
    /// 程序型作业的表单参数（JSON 对象串；None = 文件夹模式/无参数）
    #[serde(default)]
    pub app_params: Option<String>,
    #[serde(default, skip_serializing)]
    pub expected_updated_at: Option<i64>,
}

impl ScheduledJob {
    pub fn sched_enabled(&self) -> bool {
        self.enabled != Some(false)
    }
    pub fn retry_max_or_zero(&self) -> i64 {
        self.retry_max.unwrap_or(0).clamp(0, MAX_RETRY)
    }
    pub fn is_app_job(&self) -> bool {
        self.kind.as_deref() == Some(JOB_KIND_APP)
    }
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ScheduledJobRun {
    pub id: i64,
    pub job_id: String,
    pub fired_at: i64,
    /// "ok" | "fail" | "retrying"
    pub status: String,
    pub duration_ms: Option<i64>,
    /// 执行摘要（成功=结果文本截断，失败=错误信息截断）
    pub summary: Option<String>,
    /// 本次触发新建的任务卡 id（前端「查看执行」跳转用）
    pub card_id: Option<String>,
}

// Tauri commands

/// 新建定时作业（内容型缺省；kind="app" + appId/appParams 为程序型）
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn scheduled_job_create(
    app: AppHandle,
    content: String,
    schedule: String,
    retry_max: Option<i64>,
    pause_on_failure: Option<bool>,
    kind: Option<String>,
    app_id: Option<String>,
    app_params: Option<String>,
) -> CommandResult<ScheduledJob> {
    let kind =
        normalize_job_kind(kind.as_deref()).map_err(|reason| CommandError::InvalidArgument {
            field: "kind".into(),
            value: kind.clone().unwrap_or_default(),
            reason,
        })?;
    let is_app = kind == JOB_KIND_APP;
    // 内容型：content 必填（≤500）；程序型：可留空，入库时按程序名自动生成标题
    let content_given = if is_app {
        let t = content.trim();
        if t.is_empty() {
            None
        } else {
            Some(validate_content(&content)?)
        }
    } else {
        Some(validate_content(&content)?)
    };
    crate::bot::validate_schedule(schedule.trim()).map_err(|reason| {
        CommandError::InvalidArgument {
            field: "schedule".into(),
            value: schedule.clone(),
            reason,
        }
    })?;
    let app_id_in = app_id
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    if is_app && app_id_in.is_none() {
        return Err(CommandError::InvalidArgument {
            field: "appId".into(),
            value: String::new(),
            reason: "程序型定时作业必须指定程序".into(),
        });
    }
    let app_params_norm = if is_app {
        normalize_app_params(app_params.as_deref()).map_err(|reason| {
            CommandError::InvalidArgument {
                field: "appParams".into(),
                value: app_params.clone().unwrap_or_default(),
                reason,
            }
        })?
    } else {
        None
    };
    let retry_max = retry_max.map(|n| n.clamp(0, MAX_RETRY));
    let app_emit = app.clone();
    let row = tauri::async_runtime::spawn_blocking(move || -> CommandResult<ScheduledJob> {
        let _g = super::lock_db_write();
        let conn = super::open_db(&app)?;
        let now = crate::db::now_ms();
        let (stored_app_id, final_content) = if is_app {
            let aid = app_id_in.as_deref().unwrap_or_default();
            let target = validate_app_job_target(&conn, aid)?;
            let title = match content_given {
                Some(c) => c,
                None => format!("运行程序「{}」", target.name),
            };
            (Some(target.id), title)
        } else {
            (None, content_given.unwrap_or_default())
        };
        let job = ScheduledJob {
            id: uuid::Uuid::new_v4().simple().to_string(),
            content: final_content,
            schedule: schedule.trim().to_string(),
            sched_last: None,
            enabled: None,
            created_at: Some(now),
            updated_at: Some(now),
            last_status: None,
            last_error: None,
            pause_on_failure,
            retry_max,
            retry_at: None,
            retry_count: None,
            mode: None,
            kind: Some(kind.clone()),
            app_id: stored_app_id,
            app_params: app_params_norm,
            expected_updated_at: None,
        };
        upsert_scheduled_job(&conn, &job).map_err(CommandError::from)?;
        Ok(job)
    })
    .await
    .map_err(|e| CommandError::from(format!("定时作业创建线程 join 失败：{e}")))??;
    crate::audit::write_event(
        &app_emit,
        crate::audit::AuditLevel::Info,
        "scheduled_job_create",
        &[
            ("jobId", row.id.clone()),
            ("schedule", row.schedule.clone()),
            ("kind", row.kind.clone().unwrap_or_default()),
        ],
    );
    Ok(row)
}

/// 编辑定时作业（内容型/程序型；None 参数 = 不改该字段）
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn scheduled_job_update(
    app: AppHandle,
    id: String,
    content: Option<String>,
    schedule: Option<String>,
    retry_max: Option<i64>,
    pause_on_failure: Option<bool>,
    mode: Option<String>,
    kind: Option<String>,
    app_id: Option<String>,
    app_params: Option<String>,
) -> CommandResult<ScheduledJob> {
    let kind_patch =
        match &kind {
            Some(raw) => Some(normalize_job_kind(Some(raw)).map_err(|reason| {
                CommandError::InvalidArgument {
                    field: "kind".into(),
                    value: raw.clone(),
                    reason,
                }
            })?),
            None => None,
        };
    if let Some(m) = &mode {
        if m != JOB_MODE_AUTO && m != JOB_MODE_PREVIEW {
            return Err(CommandError::InvalidArgument {
                field: "mode".into(),
                value: m.clone(),
                reason: format!("mode 只接受 {JOB_MODE_AUTO} / {JOB_MODE_PREVIEW}"),
            });
        }
    }
    if let Some(s) = &schedule {
        crate::bot::validate_schedule(s.trim()).map_err(|reason| {
            CommandError::InvalidArgument {
                field: "schedule".into(),
                value: s.clone(),
                reason,
            }
        })?;
    }
    // app_id 补丁：None=不改，Some("")=清空，Some(x)=设置
    let app_id_patch: Option<Option<String>> = app_id.map(|s| {
        let t = s.trim().to_string();
        if t.is_empty() {
            None
        } else {
            Some(t)
        }
    });
    // app_params 补丁：None=不改，Some(raw)=规范化（空串清空）
    let app_params_patch: Option<Option<String>> = match &app_params {
        None => None,
        Some(raw) => Some(normalize_app_params(Some(raw)).map_err(|reason| {
            CommandError::InvalidArgument {
                field: "appParams".into(),
                value: raw.clone(),
                reason,
            }
        })?),
    };
    let retry_max = retry_max.map(|n| n.clamp(0, MAX_RETRY));
    let app_emit = app.clone();
    let row = tauri::async_runtime::spawn_blocking(move || -> CommandResult<ScheduledJob> {
        let _g = super::lock_db_write();
        let conn = super::open_db(&app)?;
        let mut job =
            load_scheduled_job(&conn, &id)?.ok_or(CommandError::TaskNotFound(id.clone()))?;
        let eff_kind = kind_patch.unwrap_or_else(|| {
            if job.is_app_job() {
                JOB_KIND_APP.to_string()
            } else {
                JOB_KIND_CONTENT.to_string()
            }
        });
        if let Some(m) = &mode {
            if eff_kind == JOB_KIND_APP && m == JOB_MODE_PREVIEW {
                return Err(CommandError::InvalidArgument {
                    field: "mode".into(),
                    value: m.clone(),
                    reason: "程序型定时作业不支持预演档".into(),
                });
            }
        }
        if eff_kind == JOB_KIND_APP {
            let eff_app_id = match app_id_patch {
                Some(v) => v,
                None => job.app_id.clone().filter(|s| !s.trim().is_empty()),
            };
            let aid = eff_app_id.ok_or_else(|| CommandError::InvalidArgument {
                field: "appId".into(),
                value: String::new(),
                reason: "程序型定时作业必须指定程序".into(),
            })?;
            let target = validate_app_job_target(&conn, &aid)?;
            job.content = match &content {
                Some(c) => {
                    let t = c.trim();
                    if t.is_empty() {
                        format!("运行程序「{}」", target.name)
                    } else {
                        validate_content(c)?
                    }
                }
                None => {
                    if job.content.trim().is_empty() {
                        format!("运行程序「{}」", target.name)
                    } else {
                        job.content.clone()
                    }
                }
            };
            job.kind = Some(JOB_KIND_APP.into());
            job.app_id = Some(target.id);
            if let Some(p) = app_params_patch {
                job.app_params = p;
            }
            if let Some(m) = mode {
                job.mode = Some(m);
            } else if job.mode.as_deref() == Some(JOB_MODE_PREVIEW) {
                // 从内容型（预演档）切到程序型：预演档对程序作业无意义，回落自动
                job.mode = None;
            }
        } else {
            if let Some(c) = &content {
                job.content = validate_content(c)?;
            }
            job.kind = Some(JOB_KIND_CONTENT.into());
            job.app_id = None;
            job.app_params = None;
            if let Some(m) = mode {
                job.mode = Some(m);
            }
        }
        if let Some(s) = schedule {
            job.schedule = s.trim().to_string();
        }
        if let Some(n) = retry_max {
            job.retry_max = Some(n);
        }
        if let Some(p) = pause_on_failure {
            job.pause_on_failure = Some(p);
        }
        // 配置变更 → 重试状态失效（下一周期从零计）
        job.retry_at = None;
        job.retry_count = None;
        job.expected_updated_at = job.updated_at; // RMW 基线 = 快照 updated_at
        job.updated_at = Some(crate::db::now_ms());
        upsert_scheduled_job(&conn, &job).map_err(CommandError::from)?;
        Ok(job)
    })
    .await
    .map_err(|e| CommandError::from(format!("定时作业更新线程 join 失败：{e}")))??;
    crate::audit::write_event(
        &app_emit,
        crate::audit::AuditLevel::Info,
        "scheduled_job_update",
        &[
            ("jobId", row.id.clone()),
            ("schedule", row.schedule.clone()),
            ("kind", row.kind.clone().unwrap_or_default()),
        ],
    );
    Ok(row)
}

/// 删除内容型定时作业（取消定时；二次确认在 UI 侧）
#[tauri::command]
pub async fn scheduled_job_delete(app: AppHandle, id: String) -> CommandResult<bool> {
    let app_emit = app.clone();
    let id_for_audit = id.clone();
    let ok = tauri::async_runtime::spawn_blocking(move || -> CommandResult<bool> {
        let _g = super::lock_db_write();
        let mut conn = super::open_db(&app)?;
        delete_scheduled_job(&mut conn, &id).map_err(CommandError::from)
    })
    .await
    .map_err(|e| CommandError::from(format!("定时作业删除线程 join 失败：{e}")))??;
    crate::audit::write_event(
        &app_emit,
        crate::audit::AuditLevel::Info,
        "scheduled_job_delete",
        &[("jobId", id_for_audit)],
    );
    Ok(ok)
}

/// 作业执行历史（最近 limit 条，倒序；借鉴 XXL-JOB 调度日志）
#[tauri::command]
pub async fn scheduled_job_history(
    app: AppHandle,
    id: String,
    limit: Option<usize>,
) -> CommandResult<Vec<ScheduledJobRun>> {
    tauri::async_runtime::spawn_blocking(move || {
        let conn = super::open_db(&app)?;
        load_job_runs(
            &conn,
            &id,
            limit.unwrap_or(JOB_RUNS_KEEP).min(JOB_RUNS_KEEP),
        )
        .map_err(CommandError::from)
    })
    .await
    .map_err(|e| CommandError::from(format!("作业历史线程 join 失败：{e}")))?
}

/// 已结束的一次性作业（作业行已被消费掉、执行记录留档的）：按作业聚合，
/// 倒序（最近执行的在前）。给定时页「已结束」区展示。
#[tauri::command]
pub async fn scheduled_job_finished(
    app: AppHandle,
    limit: Option<usize>,
) -> CommandResult<Vec<FinishedJob>> {
    tauri::async_runtime::spawn_blocking(move || {
        let conn = super::open_db(&app).map_err(CommandError::DbError)?;
        load_finished_jobs(&conn, limit.unwrap_or(20)).map_err(CommandError::DbError)
    })
    .await
    .map_err(|e| CommandError::Internal(format!("已结束作业线程 join 失败：{e}")))?
}

#[cfg(test)]
mod tests;
