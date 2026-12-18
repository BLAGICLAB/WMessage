use super::*;
use rusqlite::OptionalExtension;

const JOB_COLS: &str =
    "SELECT id, content, schedule, sched_last, enabled, created_at, updated_at, \
     last_status, last_error, pause_on_failure, retry_max, retry_at, retry_count, mode, \
     kind, app_id, app_params \
     FROM scheduled_jobs";

fn job_from_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<ScheduledJob> {
    Ok(ScheduledJob {
        id: r.get(0)?,
        content: r.get(1)?,
        schedule: r.get(2)?,
        sched_last: r.get(3)?,
        enabled: r.get::<_, Option<i64>>(4)?.map(|v| v != 0),
        created_at: r.get(5)?,
        updated_at: r.get(6)?,
        last_status: r.get(7)?,
        last_error: r.get(8)?,
        pause_on_failure: r.get::<_, Option<i64>>(9)?.map(|v| v != 0),
        retry_max: r.get(10)?,
        retry_at: r.get(11)?,
        retry_count: r.get(12)?,
        mode: r.get(13)?,
        kind: r.get(14)?,
        app_id: r.get(15)?,
        app_params: r.get(16)?,
        expected_updated_at: None,
    })
}

pub fn load_scheduled_jobs(conn: &rusqlite::Connection) -> Result<Vec<ScheduledJob>, String> {
    let mut stmt = conn
        .prepare(&format!("{JOB_COLS} ORDER BY created_at DESC, rowid"))
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], job_from_row)
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r.map_err(|e| e.to_string())?);
    }
    Ok(out)
}

pub fn load_scheduled_job(
    conn: &rusqlite::Connection,
    id: &str,
) -> Result<Option<ScheduledJob>, String> {
    conn.query_row(&format!("{JOB_COLS} WHERE id = ?1"), [id], job_from_row)
        .optional()
        .map_err(|e| e.to_string())
}

/// 新建/覆盖写（调用方持 lock_db_write；RMW 基线检查同 upsert_tasks）
pub fn upsert_scheduled_job(conn: &rusqlite::Connection, j: &ScheduledJob) -> Result<(), String> {
    debug_assert!(
        super::holding_db_write(),
        "upsert_scheduled_job 必须在持有 DB_WRITE_LOCK（lock_db_write()）时调用"
    );
    // RMW：基线不匹配（行已被改/删）拒绝写，防覆盖并发编辑
    if let Some(expected) = j.expected_updated_at {
        let cur: Option<Option<i64>> = conn
            .query_row(
                "SELECT updated_at FROM scheduled_jobs WHERE id = ?1",
                [&j.id],
                |r| r.get::<_, Option<i64>>(0),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        let conflict = super::tasks::rmw_conflict(expected, cur);
        if conflict {
            return Err(format!(
                "{}：定时作业 {} 读快照后已被其他写者修改，写回被拒",
                super::tasks::CONFLICT_ERR_PREFIX,
                j.id
            ));
        }
    }
    conn.execute(
        "INSERT INTO scheduled_jobs (id, content, schedule, sched_last, enabled, created_at, updated_at, pause_on_failure, retry_max, mode, kind, app_id, app_params, retry_at, retry_count)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15)
         ON CONFLICT(id) DO UPDATE SET
           content=excluded.content, schedule=excluded.schedule,
           sched_last=excluded.sched_last, enabled=excluded.enabled,
           pause_on_failure=excluded.pause_on_failure, retry_max=excluded.retry_max,
           retry_at=excluded.retry_at, retry_count=excluded.retry_count,
           mode=excluded.mode, kind=excluded.kind, app_id=excluded.app_id,
           app_params=excluded.app_params, updated_at=excluded.updated_at",
        rusqlite::params![
            j.id,
            j.content,
            j.schedule,
            j.sched_last,
            j.enabled.map(|b| b as i64),
            j.created_at,
            j.updated_at,
            j.pause_on_failure.map(|b| b as i64),
            j.retry_max,
            j.mode,
            j.kind.as_deref().unwrap_or(JOB_KIND_CONTENT),
            j.app_id,
            j.app_params,
            j.retry_at,
            j.retry_count,
        ],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// 执行收尾的状态/重试字段定点更新（调度器专用：只动状态列，不碰 content/schedule——
/// 用户在执行期间改配置不应被回滚）。不带 RMW：状态列最后写者胜。
pub fn update_job_run_state(
    conn: &rusqlite::Connection,
    id: &str,
    last_status: Option<&str>,
    last_error: Option<&str>,
    retry_at: Option<i64>,
    retry_count: Option<i64>,
    disable: bool,
    bump_updated_at: i64,
) -> Result<(), String> {
    conn.execute(
        "UPDATE scheduled_jobs SET \
           last_status = ?1, last_error = ?2, retry_at = ?3, retry_count = ?4, \
           enabled = CASE WHEN ?5 THEN 0 ELSE enabled END, \
           updated_at = ?6 \
         WHERE id = ?7",
        rusqlite::params![
            last_status,
            last_error,
            retry_at,
            retry_count,
            disable as i64,
            bump_updated_at,
            id
        ],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

// 执行历史（XXL-JOB 调度日志借鉴）

/// 落一条执行历史并裁剪到 JOB_RUNS_KEEP 条。本函数无自有事务——
/// 调用方持锁并负责事务边界（与作业状态写同事务收口，见 bot_scheduler 收尾路径）。
pub fn record_job_run_in_tx(
    conn: &rusqlite::Connection,
    job_id: &str,
    fired_at: i64,
    status: &str,
    duration_ms: Option<i64>,
    summary: Option<&str>,
    card_id: Option<&str>,
    job_snapshot: Option<(&str, &str)>,
) -> Result<(), String> {
    let (content, schedule) = job_snapshot
        .map(|(c, s)| (Some(c), Some(s)))
        .unwrap_or((None, None));
    conn.execute(
        "INSERT INTO scheduled_job_runs (job_id, fired_at, status, duration_ms, summary, card_id, job_content, job_schedule) \
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
        rusqlite::params![job_id, fired_at, status, duration_ms, summary, card_id, content, schedule],
    )
    .map_err(|e| e.to_string())?;
    conn.execute(
        "DELETE FROM scheduled_job_runs WHERE job_id = ?1 AND id NOT IN (\
           SELECT id FROM scheduled_job_runs WHERE job_id = ?1 ORDER BY id DESC LIMIT ?2)",
        rusqlite::params![job_id, JOB_RUNS_KEEP as i64],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

fn run_from_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<ScheduledJobRun> {
    Ok(ScheduledJobRun {
        id: r.get(0)?,
        job_id: r.get(1)?,
        fired_at: r.get(2)?,
        status: r.get(3)?,
        duration_ms: r.get(4)?,
        summary: r.get(5)?,
        card_id: r.get(6)?,
    })
}

pub fn load_job_runs(
    conn: &rusqlite::Connection,
    job_id: &str,
    limit: usize,
) -> Result<Vec<ScheduledJobRun>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT id, job_id, fired_at, status, duration_ms, summary, card_id \
             FROM scheduled_job_runs WHERE job_id = ?1 ORDER BY id DESC LIMIT ?2",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(rusqlite::params![job_id, limit as i64], run_from_row)
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r.map_err(|e| e.to_string())?);
    }
    Ok(out)
}

/// 已结束的一次性作业（作业行已被系统消费掉、只剩执行记录留档的）。
///
/// 按作业聚合：同一个一次性作业可能留下多条记录（失败重试每次一条），
/// 逐条列会散成「同一个作业出现 N 次」——聚合后一条作业一行，内含它的
/// 全部尝试。作业内容取消费时刻的快照（job_content），老记录没快照时
/// 退回作业 id 片段，不留空白。
#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct FinishedJob {
    /// 作业 id
    pub job_id: String,
    /// 作业内容快照（消费时留档）
    pub content: String,
    /// 当时的定时规则快照（at:…）
    pub schedule: Option<String>,
    /// 最近一次执行时间
    pub last_fired_at: i64,
    /// 最近一次结果（ok / fail / preview / retrying）
    pub last_status: String,
    /// 该作业的全部执行记录（倒序）
    pub runs: Vec<ScheduledJobRun>,
}

/// 读已结束的一次性作业（作业行已不存在的执行记录），按最近执行时间倒序。
pub fn load_finished_jobs(
    conn: &rusqlite::Connection,
    limit: usize,
) -> Result<Vec<FinishedJob>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT job_id, MAX(job_content), MAX(job_schedule), MAX(fired_at), \
                    (SELECT status FROM scheduled_job_runs r2 WHERE r2.job_id = r1.job_id \
                      ORDER BY r2.id DESC LIMIT 1) \
               FROM scheduled_job_runs r1 \
              WHERE job_id NOT IN (SELECT id FROM scheduled_jobs) \
              GROUP BY job_id \
              ORDER BY MAX(fired_at) DESC LIMIT ?1",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(rusqlite::params![limit as i64], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, Option<String>>(1)?,
                r.get::<_, Option<String>>(2)?,
                r.get::<_, i64>(3)?,
                r.get::<_, Option<String>>(4)?,
            ))
        })
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for row in rows {
        let (job_id, content, schedule, last_fired_at, last_status) =
            row.map_err(|e| e.to_string())?;
        let runs = load_job_runs(conn, &job_id, JOB_RUNS_KEEP)?;
        out.push(FinishedJob {
            content: content.unwrap_or_else(|| format!("已结束的定时任务（{job_id}）")),
            job_id,
            schedule,
            last_fired_at,
            last_status: last_status.unwrap_or_else(|| "ok".to_string()),
            runs,
        });
    }
    Ok(out)
}

/// 删作业连同执行历史（同一事务）：用户手动删除 = 明确要删干净，级联删 runs。
/// 与 `delete_scheduled_job_row`（自动消费路径只删父行留档）的区分见后者注释。
pub fn delete_scheduled_job(conn: &mut rusqlite::Connection, id: &str) -> Result<bool, String> {
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    tx.execute("DELETE FROM scheduled_job_runs WHERE job_id = ?1", [id])
        .map_err(|e| e.to_string())?;
    let n = tx
        .execute("DELETE FROM scheduled_jobs WHERE id = ?1", [id])
        .map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok(n > 0)
}

/// 只删作业行、执行历史留档（同一事务）：一次性作业到点消费 / 过期清理的
/// 自动路径——runs 是「它跑过什么」的账，作业被系统消费掉不等于用户要抹历史
///（与手动删除的级联口径区分）。留下的孤儿 runs 由 `sweep_orphan_runs` 到期
/// 回收，不会永久堆积。
pub fn delete_scheduled_job_row(conn: &mut rusqlite::Connection, id: &str) -> Result<bool, String> {
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    let n = tx
        .execute("DELETE FROM scheduled_jobs WHERE id = ?1", [id])
        .map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok(n > 0)
}

/// 孤儿 runs 的保留期清扫：作业行已不存在（自动消费留档）**且**超过保留期
/// 的 runs 才删——两个条件缺一不可：只看孤儿 = 留档下一个 tick 就没了；
/// 只看时间 = 会截短现存周/月作业的历史（它们按条数裁剪，20 条可跨数月）。
/// 挂调度器 tick（30s）随跑，量小无热点。
pub fn sweep_orphan_runs(conn: &rusqlite::Connection, keep_days: i64) -> Result<usize, String> {
    let cutoff = crate::db::now_ms() - keep_days * 24 * 3600 * 1000;
    let n = conn
        .execute(
            "DELETE FROM scheduled_job_runs \
               WHERE job_id NOT IN (SELECT id FROM scheduled_jobs) \
                 AND fired_at < ?1",
            [cutoff],
        )
        .map_err(|e| e.to_string())?;
    Ok(n)
}
