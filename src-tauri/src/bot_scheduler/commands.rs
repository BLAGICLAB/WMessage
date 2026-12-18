use futures_util::FutureExt;
use tauri::AppHandle;

use crate::app_state::sched_running;
use crate::error::{CommandError, CommandResult};

use super::job_run::{jobs_tick, run_scheduled_job, DISPATCHED_JOBS, JOB_RUN_SLOTS};
use super::schedule_time::{at_expired, classify_due, next_fire_at, DueVerdict, SCHED_TICK_SECS};

/// 预演闸只认到点触发：手动「立即执行」是用户看过预演卡后的显式确认，直接真跑
/// （预演档的语义是「到点先看后跑」，不是「拦下一切执行」）。纯函数便于单测锁口径。
pub(super) fn preview_gate_hits(job_mode: Option<&str>, manual: bool) -> bool {
    !manual && job_mode == Some(crate::db::JOB_MODE_PREVIEW)
}

/// 到点/手动执行一个内容型定时作业：新建任务卡 → 交机器人执行（run_task_in_chat
/// 既有链路：新会话流式可见、结果写卡、完成/失败系统通知全继承）。
/// `manual`：用户在作业页点「立即执行」（true）或到点/重试自动触发（false）——
/// 只有后者受预演闸拦截。
/// 预演档的执行记录（建了提案卡、未执行）：单独一个函数——
/// run_scheduled_job 已贴着行数上限（clippy 200 行闸），执行记录这段单长
/// 只会继续顶它。作业内容/规则随记录留档：一次性作业被消费后作业行会消失，
/// 留档行得自己认得出是哪个作业。
pub(super) async fn record_preview_run(
    app: &AppHandle,
    job: &crate::db::ScheduledJob,
    card_id: &str,
    fired_at: i64,
) {
    let job_id = job.id.clone();
    let card_id = card_id.to_string();
    let content = job.content.clone();
    let schedule = job.schedule.clone();
    let _ = crate::db::lock::with_write_conn(app, move |conn| {
        crate::db::record_job_run_in_tx(
            conn,
            &job_id,
            fired_at,
            "preview",
            None,
            Some("预演：已建提案卡，未执行；确认后用「立即执行」真跑"),
            Some(&card_id),
            Some((&content, &schedule)),
        )
    })
    .await;
}

/// 定时作业建卡的排期窗口常量——与前端 `TaskTimeline/week.ts` 的
/// DAY_START_MIN / DAY_END_MIN / SNAP_MIN 三常量镜像（改一处必须同步
/// 另一处，否则网格裁剪/吸附口径漂移）：日窗口 8:00–18:00、吸附 30 分钟、
/// 定时卡默认时长 30 分钟。
const SCHED_PLAN_DAY_START_MIN: i64 = 8 * 60;
const SCHED_PLAN_DAY_END_MIN: i64 = 18 * 60;
const SCHED_PLAN_SNAP_MIN: i64 = 30;
const SCHED_PLAN_DUR_MIN: i64 = 30;

/// 定时作业生成卡的排期窗口：触发时刻向下吸附 30 分钟为块起点，
/// +30 分钟为块终点；起点或终点越出日窗口（8:00–18:00）→ None——
/// 窗口外不设排期，照旧建卡+执行（网格只画窗口内，越界块会被裁剪不可见，
/// 设了反而产生「看不见的排期」）。返回格式 "YYYY-MM-DDTHH:mm"
///（与 due / 前端 buildPlanDT 同构）。
pub(super) fn scheduled_plan_window(
    now: chrono::DateTime<chrono::Local>,
) -> Option<(String, String)> {
    use chrono::Timelike;
    let minute_of_day = (now.hour() as i64) * 60 + (now.minute() as i64);
    let start_min = (minute_of_day / SCHED_PLAN_SNAP_MIN) * SCHED_PLAN_SNAP_MIN;
    let end_min = start_min + SCHED_PLAN_DUR_MIN;
    if start_min < SCHED_PLAN_DAY_START_MIN || end_min > SCHED_PLAN_DAY_END_MIN {
        return None;
    }
    let date = now.format("%Y-%m-%d").to_string();
    let hm = |m: i64| format!("{:02}:{:02}", m / 60, m % 60);
    Some((
        format!("{date}T{}", hm(start_min)),
        format!("{date}T{}", hm(end_min)),
    ))
}

/// 立即执行一个定时作业（定时任务模块「立即执行」入口，内容型/程序型通用）：
/// 不等到点，走与到点触发完全相同的 `run_scheduled_job` 分发链路（内容型建卡 +
/// 执行，程序型直接运行程序）；at: 一次性同样消费（已触发即删）
#[tauri::command]
pub async fn scheduled_job_fire(app: AppHandle, id: String) -> CommandResult<()> {
    let (app_read, id_read) = (app.clone(), id.clone());
    let job =
        tauri::async_runtime::spawn_blocking(move || -> CommandResult<crate::db::ScheduledJob> {
            let conn = crate::db::open_db(&app_read)?;
            crate::db::load_scheduled_job(&conn, &id_read)
                .map_err(CommandError::from)?
                .ok_or(CommandError::TaskNotFound(id_read.clone()))
        })
        .await
        .map_err(|e| CommandError::Internal(format!("定时作业读取线程 join 失败：{e}")))??;
    // 有 guard 在跑（到点触发进行中）→ 静默跳过（与扫描分发同语义）
    if sched_running(&app)
        .lock()
        .map(|s| s.contains(&id))
        .unwrap_or(true)
    {
        return Ok(());
    }
    // 已派发待执行（到点触发排着队等槽）→ 同样跳过：手动插队跑一遍，排队
    // 的那次随后再跑一遍，同一次 occurrence 就算了两回（两张卡、两份 token）
    let already_dispatched =
        crate::db::lock::lock_or_recover(&DISPATCHED_JOBS, "bot_scheduler::dispatched_jobs")
            .contains(&id);
    if already_dispatched {
        crate::bot::audit_log(
            &app,
            &format!("sched_job_manual_skipped | id: {id} | 已到点排队中，跳过手动触发"),
        );
        return Ok(());
    }
    // 手动触发与到点触发同一并发闸：信号量不 close，acquire 不会 Err
    let Ok(_slot) = JOB_RUN_SLOTS.acquire().await else {
        return Err(CommandError::Internal(
            "作业并发闸已关闭（不该发生），本次未执行".into(),
        ));
    };
    // 手动触发不受预演闸拦：用户看到预演提案卡后点「立即执行」就是确认真跑
    run_scheduled_job(app, job, true).await;
    Ok(())
}

/// 启动定时调度器：每 30s 扫一次到点作业并执行（App 启动时调用）
pub fn start_scheduler(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        let mut ticker = tokio::time::interval(std::time::Duration::from_secs(SCHED_TICK_SECS));
        ticker.tick().await; // 消耗首个立即触发的 tick
        loop {
            ticker.tick().await;
            // panic recovery：单轮 panic 不杀调度器，审计后续跑。
            // AssertUnwindSafe 安全依据：scheduler_tick 只读 db + spawn 任务，
            // 不持任何「跨 await 必须保持」的不变量，panic 后无可破坏状态。
            // 关闭信号不加：生命周期 = App，退出时 runtime 整体回收。
            let tick = std::panic::AssertUnwindSafe(scheduler_tick(&app));
            if let Err(panic) = tick.catch_unwind().await {
                let msg = crate::audit::panic_message(panic);
                crate::bot::audit_log(
                    &app,
                    &format!(
                        "sched_tick_panic | {} | 单轮 panic 已兜底，调度器继续",
                        crate::bot::truncate_for_log(&msg, 200)
                    ),
                );
            }
        }
    });
}

/// 单轮扫描 + 分发（从 start_scheduler 抽出以便 catch_unwind 兜底整轮）。
async fn scheduler_tick(app: &AppHandle) {
    // 内容型定时作业扫描（到点新建任务卡并执行）
    jobs_tick(app).await;
    // 提醒扫描（到点发系统通知，不建卡不执行）
    crate::bot_reminders::reminders_tick(app).await;
    // 工作单元阶段重估：working 行超时无更新（轮死残留）按中断收尾。
    // awaiting_answer 不参与——提问等待可达 24h，属合法长挂。
    // 执行历史留档一并收：自动消费留下的孤儿 runs 到 30 天才回收
    let _ = crate::db::lock::with_write_conn(app, |conn| {
        crate::db::work_items::sweep_stale_working(conn, 2 * 60 * 60 * 1000)?;
        crate::db::sweep_orphan_runs(conn, 30)
    })
    .await
    .map_err(|e| {
        crate::bot::audit_log(app, &format!("work_items_sweep_failed | {e}"));
    });
}

// 定时任务模块命令

/// 定时任务模块列表条目（schedule_overview 返回）。
///
/// 两类条目字段集不同（作业有执行结果/重试/执行档，提醒有触发次数/一次性标记），
/// 合成一个平铺结构会让前端在提醒行上读到作业专属字段——判别联合把这件事交给
/// 编译器（前端 `e.kind` 一判即收窄）。
///
/// nextRunAt 由 Rust 端单源计算（前端不重写解析器——weekly:NaN 双端解析漂移
/// 事故的教训，见 src/format.ts 注释）。
#[derive(serde::Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ScheduleEntry {
    /// 内容型作业：到点新建任务卡并执行
    Job(JobEntry),
    /// 提醒：到点发系统通知，不执行任何内容
    Reminder(ReminderEntry),
}

/// 作业条目（kind="job"）
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JobEntry {
    pub target_id: String,
    pub title: String,
    /// 任务卡 note 截断
    pub detail: Option<String>,
    pub schedule: String,
    pub sched_last: Option<i64>,
    /// 下次触发时间（epoch ms）；None = 无未来触发点（如已过期的 at:，将在下轮被清理）
    pub next_run_at: Option<i64>,
    /// 有 occurrence 已错过补跑窗口未执行（前端显示「已错过」徽标）
    pub missed: bool,
    /// false = 暂停（配置保留）
    pub enabled: bool,
    /// 最近一次最终执行结果：None=从未跑，Some("ok"/"fail")
    pub last_status: Option<String>,
    /// 最近一次失败的错误摘要
    pub last_error: Option<String>,
    /// 失败重试次数上限
    pub retry_max: i64,
    /// 失败后自动暂停
    pub pause_on_failure: bool,
    /// 执行档：None/"auto" = 到点直接执行；"preview" = 预演（只建提案卡+通知）
    pub mode: Option<String>,
    /// 作业类型：content（内容型）/ app（程序型，跑程序不调用大模型）
    pub job_kind: String,
    /// 程序型作业要运行的程序 id
    pub app_id: Option<String>,
    /// 程序型作业的表单参数 JSON（编辑回填用）
    pub app_params: Option<String>,
}

/// 提醒条目（kind="reminder"）
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReminderEntry {
    pub target_id: String,
    /// 提醒内容（到点原样通知用户）
    pub title: String,
    pub schedule: String,
    /// 最近一次触发时间（作业那边是「上次执行」，语义同位）
    pub sched_last: Option<i64>,
    /// 下次触发时间（epoch ms）：取持久化的 remind_at，不现算——调度器推进时
    /// 写的就是这一列，现算会与「暂停后保留旧值」打架
    pub next_run_at: Option<i64>,
    /// false = 暂停（配置保留）
    pub enabled: bool,
    /// 已触发次数
    pub fired_count: Option<i64>,
    /// 一次性提醒（触发即删，没有下次可暂停——前端据此不给「暂停」钮）
    pub one_shot: bool,
}

fn build_job_entry(
    target_id: String,
    title: String,
    detail: Option<String>,
    sched: &str,
    sched_last: Option<i64>,
    enabled: bool,
    now: chrono::DateTime<chrono::Local>,
) -> JobEntry {
    // 从未执行的作业（sched_last=None）首跑立即生效（occurrence_after 以 epoch0
    // 为基准算出「已到点」）——列表侧也按同一基准展示「现在」，否则同一响应里
    // 列表写「明天 09:00」实际 ≤30s 后就真跑，自相矛盾
    let next_run_at = if sched_last.is_none() {
        Some(now.timestamp_millis())
    } else {
        next_fire_at(sched, now)
    };
    JobEntry {
        target_id,
        title,
        detail,
        schedule: sched.to_string(),
        sched_last,
        next_run_at,
        missed: matches!(classify_due(sched, sched_last, now), DueVerdict::Missed)
            || at_expired(sched, sched_last, now),
        enabled,
        last_status: None,
        last_error: None,
        retry_max: 0,
        pause_on_failure: false,
        mode: None,
        job_kind: crate::db::JOB_KIND_CONTENT.to_string(),
        app_id: None,
        app_params: None,
    }
}

/// 定时任务模块列表（内容型作业 + 提醒）。
#[tauri::command]
pub async fn schedule_overview(app: AppHandle) -> CommandResult<Vec<ScheduleEntry>> {
    tauri::async_runtime::spawn_blocking(move || {
        let conn = crate::db::open_db(&app)?;
        let now = chrono::Local::now();
        let mut out = Vec::new();
        // 内容型作业（到点新建任务卡并执行）
        for j in crate::db::load_scheduled_jobs(&conn).map_err(CommandError::from)? {
            let sched = j.schedule.trim();
            if sched.is_empty() {
                continue;
            }
            let mut e = build_job_entry(
                j.id.clone(),
                j.content.clone(),
                None,
                sched,
                j.sched_last,
                j.sched_enabled(),
                now,
            );
            e.last_status = j.last_status.clone();
            e.last_error = j.last_error.clone();
            e.retry_max = j.retry_max_or_zero();
            e.pause_on_failure = j.pause_on_failure == Some(true);
            e.mode = j.mode.clone();
            if j.is_app_job() {
                e.job_kind = crate::db::JOB_KIND_APP.to_string();
                e.app_id = j.app_id.clone();
                e.app_params = j.app_params.clone();
                let app_name = j
                    .app_id
                    .as_deref()
                    .and_then(|id| crate::db::apps::get_app(&conn, id).ok().flatten())
                    .map(|a| a.name)
                    .or_else(|| j.app_id.clone())
                    .unwrap_or_else(|| "未知程序".to_string());
                e.detail = Some(format!("程序：{app_name}"));
            }
            out.push(ScheduleEntry::Job(e));
        }
        // 提醒（到点发系统通知，不建卡不执行）
        for r in crate::db::load_reminders(&conn).map_err(CommandError::from)? {
            out.push(ScheduleEntry::Reminder(ReminderEntry {
                target_id: r.id.clone(),
                title: r.text.clone(),
                schedule: r.schedule.trim().to_string(),
                sched_last: r.fired_at,
                next_run_at: r.remind_at,
                enabled: r.enabled(),
                fired_count: r.fired_count,
                one_shot: r.one_shot(),
            }));
        }
        Ok(out)
    })
    .await
    .map_err(|e| CommandError::Internal(format!("定时列表线程 join 失败：{e}")))?
}

/// 暂停/恢复定时（定时任务模块）：只翻 enabled 位，schedule 配置原样保留。
/// 暂停期间调度器跳过；恢复后下个 tick 照常判定（错过的 occurrence 走补跑窗口语义）。
#[tauri::command]
pub async fn schedule_set_enabled(
    app: AppHandle,
    kind: String,
    id: String,
    enabled: bool,
) -> CommandResult<()> {
    match kind.as_str() {
        "job" => {
            let app_emit = app.clone();
            let row = tauri::async_runtime::spawn_blocking(
                move || -> CommandResult<crate::db::ScheduledJob> {
                    let _g = crate::db::lock_db_write();
                    let conn = crate::db::open_db(&app)?;
                    let mut j = crate::db::load_scheduled_job(&conn, &id)?
                        .ok_or(CommandError::TaskNotFound(id.clone()))?;
                    j.enabled = Some(enabled);
                    j.expected_updated_at = j.updated_at; // RMW 基线 = 快照 updated_at
                    j.updated_at = Some(crate::db::now_ms());
                    crate::db::upsert_scheduled_job(&conn, &j).map_err(CommandError::from)?;
                    Ok(j)
                },
            )
            .await
            .map_err(|e| CommandError::Internal(format!("定时开关线程 join 失败：{e}")))??;
            crate::audit::write_event(
                &app_emit,
                crate::audit::AuditLevel::Info,
                "sched_enabled",
                &[("jobId", row.id.clone()), ("enabled", enabled.to_string())],
            );
            Ok(())
        }
        other => Err(CommandError::InvalidArgument {
            field: "kind".into(),
            value: other.to_string(),
            reason: "kind 只能是 job".into(),
        }),
    }
}
