use futures_util::FutureExt;
use tauri::{AppHandle, Emitter};

use super::app_job;
use super::commands::{preview_gate_hits, record_preview_run, scheduled_plan_window};
use super::schedule_time::{at_expired, classify_due, DueVerdict, SchedGuard, CATCHUP_WINDOW};

/// 定时任务执行完成/失败的系统通知：
/// 通知只是提醒（点击拉起应用后按 ⏰ 前缀会话回看完整执行记录）；
/// 投递走 Effects 队列（notify kind）——发送失败重试、超限审计，不再静默。
async fn notify_scheduled_done(
    app: &AppHandle,
    job_id: &str,
    task_title: &str,
    result: &crate::error::CommandResult<crate::bot_chat::TaskChatRun>,
) {
    let title_short = crate::bot::truncate_for_log(task_title.trim(), 30);
    let (title, body) = match result {
        Ok(r) => (
            format!("⏰ 定时任务完成：{title_short}"),
            crate::bot::truncate_for_log(r.result.text.trim(), 120),
        ),
        Err(e) => (
            format!("⏰ 定时任务失败：{title_short}"),
            crate::bot::truncate_for_log(&e.message(), 120),
        ),
    };
    let key = format!("sched_done:{job_id}");
    if let Err(e) = crate::bot::effects::enqueue_notify(app, &key, title, body).await {
        crate::bot::audit_log(
            app,
            &format!(
                "notify_enqueue_failed | key: {key} | {}",
                truncate_enq_err(&e)
            ),
        );
    }
}

/// 定时错过补跑窗口的系统通知（cron 监控核心教训：静默失败最危险）。
/// Missed 分支每个 occurrence 只走一次，天然去重；投递失败由队列重试兜底。
async fn notify_schedule_missed(app: &AppHandle, job_id: &str, target_title: &str) {
    let title_short = crate::bot::truncate_for_log(target_title.trim(), 30);
    let key = format!("sched_missed:{job_id}");
    if let Err(e) = crate::bot::effects::enqueue_notify(
        app,
        &key,
        format!("⏰ 定时已错过：{title_short}"),
        "到点已超 2 小时补跑窗口，本次已跳过；下一周期照常执行".to_string(),
    )
    .await
    {
        crate::bot::audit_log(
            app,
            &format!(
                "notify_enqueue_failed | key: {key} | {}",
                truncate_enq_err(&e)
            ),
        );
    }
}

pub(super) fn truncate_enq_err(e: &str) -> String {
    crate::bot::truncate_for_log(e, 120)
}

/// 过期一次性作业被清理时的用户通知（与 Missed 同级）：删除是静默终局，
/// 不补通知就是作业凭空消失——用户必须被告知「为什么它没了」。
async fn notify_schedule_expired(app: &AppHandle, job_id: &str, target_title: &str) {
    let title_short = crate::bot::truncate_for_log(target_title.trim(), 30);
    let key = format!("sched_expired:{job_id}");
    if let Err(e) = crate::bot::effects::enqueue_notify(
        app,
        &key,
        format!("⏰ 定时未执行已清理：{title_short}"),
        "到点时机器人处于关闭状态，恢复后仍未在一次性宽限内执行，本次已删除该定时任务；需要的话请重新创建。"
            .to_string(),
    )
    .await
    {
        crate::bot::audit_log(
            app,
            &format!(
                "notify_enqueue_failed | key: {key} | {}",
                truncate_enq_err(&e)
            ),
        );
    }
}

// 内容型定时作业（scheduled_jobs）

/// 作业标题截断（卡标题取内容首行；超长全文进 note 不丢语义）
pub(super) const JOB_TITLE_MAX: usize = 80;

/// content → 新建任务卡的 (title, note)：首行为标题（截 JOB_TITLE_MAX），
/// 剩余行或多行全文进 note（标题截断时 note 存原文，不丢内容）
pub(super) fn job_card_title_note(content: &str) -> (String, Option<String>) {
    let content = content.trim();
    let first_line = content.lines().next().unwrap_or("").trim();
    let mut title: String = first_line.chars().take(JOB_TITLE_MAX).collect();
    if title.is_empty() {
        title = content.chars().take(JOB_TITLE_MAX).collect();
    }
    let note = if content == title {
        None
    } else {
        Some(content.to_string())
    };
    (title, note)
}

/// 读作业表：出错必须让调用方看见。吞成空表 = 整轮调度静默停摆，
/// 且恢复后错过窗口的作业会被当「错过消费」吃掉（永远不执行、只留一条 missed）
async fn load_jobs_for_sched(app: &AppHandle) -> Result<Vec<crate::db::ScheduledJob>, String> {
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        crate::db::open_db(&app).and_then(|conn| crate::db::load_scheduled_jobs(&conn))
    })
    .await
    .map_err(|e| format!("读作业表线程 join 失败：{e}"))?
}

/// scheduled_jobs 行定点更新（RMW：updated_at 匹配 `IS` 才写，防覆盖并发编辑）
async fn update_job_sched_fields(
    app: &AppHandle,
    id: &str,
    expected_updated_at: Option<i64>,
    sched_last: Option<i64>,
    now_ms: i64,
) -> bool {
    let id = id.to_string();
    let id_audit = id.clone();
    let outcome = crate::db::lock::with_write_conn(app, move |conn| {
        let n = conn
            .execute(
                "UPDATE scheduled_jobs SET sched_last = ?1, updated_at = ?2 \
                 WHERE id = ?3 AND updated_at IS ?4",
                rusqlite::params![sched_last, now_ms, id, expected_updated_at],
            )
            .map_err(|e| e.to_string())?;
        if n == 0 {
            return Err("updated_at 不匹配（期间被删除或修改），放弃写入".to_string());
        }
        Ok(())
    })
    .await;
    let ok = outcome.is_ok();
    if !ok {
        crate::bot::audit_log(
            app,
            &format!("sched_job_update_skip | id: {id_audit} | RMW 未写中，放弃本次触发"),
        );
    }
    ok
}

async fn delete_job_row(app: &AppHandle, id: &str) {
    let id = id.to_string();
    let id_audit = id.clone();
    let outcome = crate::db::lock::with_write_conn(app, move |conn| {
        // 自动消费（at: 到点 / 过期清理）只删作业行、runs 留档——「跑过什么」
        // 的账不随消费消失；孤儿 runs 由 sweep_orphan_runs 到期回收
        crate::db::delete_scheduled_job_row(conn, &id)
            .map(|_| ())
            .map_err(|e| e.to_string())
    })
    .await;
    // 删除失败只留痕不重试：at: 的删除是「成功或最终失败都算已触发」的有意消费
    //（sched_last 已推进，残留行不会被再判到期），有意不加 CAS
    if let Err(e) = outcome {
        crate::bot::audit_log(
            app,
            &format!(
                "sched_job_delete_skip | id: {id_audit} | {}",
                crate::bot::truncate_for_log(&e, 120)
            ),
        );
    }
}

pub(super) async fn run_scheduled_job(app: AppHandle, job: crate::db::ScheduledJob, manual: bool) {
    // 防重入守卫：与任务卡/工作流共用 SchedGuard 表（id 空间不相交）。
    // 拒绝也要留痕：ask_user 等待可达 24h，期间守卫不放，次日到点的同作业
    // 会被这里吞掉——没有审计行，用户只会以为定时坏了。
    let Some(_sched_guard) = SchedGuard::acquire(&app, &job.id) else {
        crate::bot::audit_log(
            &app,
            &format!(
                "sched_job_skip | id: {} | 上一次执行仍在进行，本次到点不触发",
                job.id
            ),
        );
        return;
    };
    // 机器人开关关闭时不触发（同任务卡/工作流：开关不能只管 UI）；
    // 程序型作业不调用大模型，不受机器人开关约束
    if !job.is_app_job() && !crate::bot_slash::bot_get_enabled(app.clone()) {
        crate::bot::audit_log(
            &app,
            &format!("sched_job_skip | id: {} | 机器人开关未开启", job.id),
        );
        return;
    }
    crate::bot::audit_log(
        &app,
        &format!(
            "sched_job_run | id: {} | schedule: {} | content: {}",
            job.id,
            job.schedule,
            crate::bot::truncate_for_log(&job.content, 60)
        ),
    );
    let now = chrono::Local::now();
    // 先记 sched_last（30s 扫描周期内不会重复触发；失败放弃本次，同任务卡）
    if !update_job_sched_fields(
        &app,
        &job.id,
        job.updated_at,
        Some(now.timestamp_millis()),
        now.timestamp_millis(),
    )
    .await
    {
        return;
    }
    // 程序型作业：到点直接运行程序（不建任务卡、不调用大模型）
    if job.is_app_job() {
        app_job::run_app_job(&app, &job, now.timestamp_millis()).await;
        return;
    }
    // 根据内容新建任务卡（标题 = 内容首行截断，全文进 note 不丢语义）
    let (title, note) = job_card_title_note(&job.content);
    // 排期 = 定时触发时刻（向下吸附 30 分钟）起 30 分钟块；窗口外不设排期
    let plan_window = scheduled_plan_window(now);
    let mut card = crate::db::Task {
        plan_start: plan_window.as_ref().map(|(s, _)| s.clone()),
        plan_end: plan_window.as_ref().map(|(_, e)| e.clone()),
        parent_id: None,
        id: uuid::Uuid::new_v4().simple().to_string(),
        title: title.clone(),
        due: None,
        note,
        tags: None,
        files: None,
        column: crate::db::TaskStatus::Todo,
        subtasks: None,
        completed_at: None,
        archived: Some(false),
        deleted_at: None,
        collapsed: None,
        order: None,
        updated_at: Some(now.timestamp_millis()),
        bot_assigned: None,
        assignee: None,
        result: None,
        depends_on: None,
        model: None,
        owner_id: None,
        created_at: Some(now.timestamp_millis()),
        expected_updated_at: None,
    };
    // 插到列表顶部（与 bot 建卡同规则：当前最小 order - 1）
    if let Ok(all) = crate::db::db_load(app.clone()).await {
        let min = all
            .iter()
            .filter_map(|t| t.order)
            .fold(f64::INFINITY, f64::min);
        card.order = Some(if min.is_finite() { min - 1.0 } else { 0.0 });
    }
    if let Err(e) = crate::db::db_upsert(app.clone(), vec![card.clone()]).await {
        // 建卡失败：回滚本次 sched_last 前推（RMW 基线 = 上一步写入的 updated_at）。
        // 不回滚的话 at: 一次性作业本次触发永久丢失（既不再到期也不算过期），
        // 周期作业也要白等一整个周期；回滚后下个扫描周期自动重试建卡。
        let reverted = update_job_sched_fields(
            &app,
            &job.id,
            Some(now.timestamp_millis()),
            job.sched_last,
            now.timestamp_millis(),
        )
        .await;
        crate::bot::audit_log(
            &app,
            &format!(
                "sched_job_err | id: {} | 建卡失败：{}；sched_last 回滚{}",
                job.id,
                crate::bot::truncate_for_log(&e.to_string(), 160),
                if reverted {
                    "成功，下个扫描周期重试"
                } else {
                    "失败，本次触发仍会丢弃"
                }
            ),
        );
        return;
    }
    crate::bot::broadcast_after_mutation(&app, vec![card.clone()], vec![]);

    // 预演档：卡即提案——建卡广播后只记历史与通知，不执行。
    // 「要做什么」显式化，用户确认（行内「立即执行」）后才真跑
    if preview_gate_hits(job.mode.as_deref(), manual) {
        record_preview_run(&app, &job, &card.id, now.timestamp_millis()).await;
        let key = format!("sched_preview:{}", job.id);
        if let Err(e) = crate::bot::effects::enqueue_notify(
            &app,
            &key,
            format!(
                "⏳ 定时任务预演：{}",
                crate::bot::truncate_for_log(&job.content, 30)
            ),
            "本轮未执行（预演档）。到点已建提案卡；确认无误后用「立即执行」真跑一次".to_string(),
        )
        .await
        {
            crate::bot::audit_log(
                &app,
                &format!(
                    "notify_enqueue_failed | key: {key} | {}",
                    crate::bot::truncate_for_log(&e, 120)
                ),
            );
        }
        crate::bot::audit_log(
            &app,
            &format!("sched_job_preview | id: {} | card: {}", job.id, card.id),
        );
        return;
    }

    // 交机器人执行（TaskExecOrigin::Scheduled：新会话 + ⏰ 前缀 + 结果写卡）
    // 执行状态实时广播（SchedulePage 行内「执行中」；补齐「执行中不可见」缺口）
    let _ = app.emit(
        "sched-status",
        serde_json::json!({ "taskId": card.id, "jobId": job.id, "phase": "started" }),
    );
    let fired_at = now.timestamp_millis();
    let started = std::time::Instant::now();
    let result = crate::bot_chat::run_task_in_chat(
        &app,
        &card.id,
        crate::bot_chat::TaskExecOrigin::Scheduled,
    )
    .await;
    // 收尾状态广播**延后到 finalize_job_run 之后**（见函数末尾的 emit 处）：
    // 一次性作业的「消费」删行在 finalize 末尾，广播早于删行 → 前端收到
    // 事件刷新时拉到的快照里作业行还在 → 定时页留着那张已不存在的作业卡片
    // （立即执行/取消定时都点不动）。
    notify_scheduled_done(&app, &job.id, &title, &result).await;
    // done 只在真跑成功时发，失败走 err——两条路径的收尾裁决（重试/自动暂停）
    // 不受此事件影响，仅审计语义对齐事件名表
    match &result {
        Ok(_) => crate::bot::audit_log(
            &app,
            &format!("sched_job_done | id: {} | card: {}", job.id, card.id),
        ),
        Err(e) => crate::bot::audit_log(
            &app,
            &format!(
                "sched_job_err | id: {} | card: {} | {}",
                job.id,
                card.id,
                crate::bot::truncate_for_log(&e.message(), 160)
            ),
        ),
    }

    // 收尾（借鉴 XXL-JOB 调度日志 + Temporal pauseOnFailure）：
    // 落历史 → 更新状态徽标 → 失败按 retry_max 排重试 → 重试用尽且开了自动暂停 → 暂停+通知
    let duration_ms = started.elapsed().as_millis() as i64;
    let err_text = result.as_ref().err().map(|e| e.message());
    let ok_summary = result
        .as_ref()
        .ok()
        .map(|r| r.result.text.trim().to_string())
        .filter(|s| !s.is_empty());
    finalize_job_run(
        &app,
        &job,
        result.is_ok(),
        err_text.as_deref(),
        ok_summary.as_deref(),
        fired_at,
        duration_ms,
        Some(&card.id),
    )
    .await;
    // 收尾状态广播（sessionId 供前端跳 ⏰ 执行会话）。
    // **必须在 finalize_job_run 之后**：一次性作业的「消费」删行在 finalize
    // 末尾（成功或重试用尽才删），广播早于删行 → 前端收到事件刷新时拉到的
    // 快照里作业行还在 → 定时页留着那张已不存在的作业卡片（立即执行/取消
    // 定时都点不动）。失败待重试时 finalize 不删行，事件照发——卡片保留
    // 是对的（作业还要重试）。
    let _ = app.emit(
        "sched-status",
        serde_json::json!({
            "taskId": card.id,
            "jobId": job.id,
            "phase": if result.is_ok() { "done" } else { "failed" },
            "sessionId": result.as_ref().ok().map(|r| r.session_id.clone()),
        }),
    );
}

/// 作业执行收尾：历史落库 + 状态徽标 + 重试排程 + 失败自动暂停。
/// 一次性 at: 延迟到**最终结果**（成功或重试用尽）才删，给瞬时故障留重试机会。
pub(super) async fn finalize_job_run(
    app: &AppHandle,
    job: &crate::db::ScheduledJob,
    ok: bool,
    err_text: Option<&str>,
    ok_summary: Option<&str>,
    fired_at: i64,
    duration_ms: i64,
    card_id: Option<&str>,
) {
    // 1)+2) 历史落库与状态/重试/自动暂停裁决合并为一个事务：原本两笔独立写，
    // 崩在中间会留下「有 fail 行但 retry_at 为空」——失败不重试、徽标停在旧值。
    let retry_max = job.retry_max_or_zero();
    let retry_no = job.retry_count.unwrap_or(0);
    let will_retry = !ok && retry_no < retry_max;
    let final_fail = !ok && !will_retry;
    let auto_pause = final_fail && job.pause_on_failure == Some(true);
    let now_ms = chrono::Local::now().timestamp_millis();
    let last_status = if ok { "ok" } else { "fail" };
    let history_summary = if ok {
        ok_summary.map(|s| s.chars().take(300).collect::<String>())
    } else {
        Some(
            err_text
                .unwrap_or("未知错误")
                .chars()
                .take(300)
                .collect::<String>(),
        )
    };
    let last_error = if ok {
        None
    } else {
        err_text.map(|s| s.chars().take(300).collect::<String>())
    };
    let (retry_at, retry_count) = if will_retry {
        (Some(now_ms + crate::db::RETRY_DELAY_MS), Some(retry_no + 1))
    } else {
        (None, None) // 成功或重试用尽：清零（下一周期从零计）
    };
    {
        let job_id = job.id.clone();
        let card_id = card_id.map(str::to_string);
        let status = last_status.to_string();
        // 作业内容/规则随记录一起留档：一次性作业被消费后作业行会消失，
        // 留档行得自己认得出是哪个作业
        let job_content = job.content.clone();
        let job_schedule = job.schedule.clone();
        let outcome = crate::db::tx::with_tx(app, move |tx| {
            crate::db::record_job_run_in_tx(
                tx,
                &job_id,
                fired_at,
                &status,
                Some(duration_ms),
                history_summary.as_deref(),
                card_id.as_deref(),
                Some((&job_content, &job_schedule)),
            )?;
            crate::db::update_job_run_state(
                tx,
                &job_id,
                Some(status.as_str()),
                last_error.as_deref(),
                retry_at,
                retry_count,
                auto_pause,
                now_ms,
            )
        })
        .await;
        // 收尾写库失败留痕：历史与状态都没落——重试不会触发、暂停不生效、
        // 执行记录缺失，必须可查
        if let Err(e) = outcome {
            crate::bot::audit_log(
                app,
                &format!(
                    "sched_job_finalize_skip | id: {} | {}",
                    job.id,
                    crate::bot::truncate_for_log(&e, 160)
                ),
            );
        }
    }
    // 3) 通知 / 审计
    if will_retry {
        crate::bot::audit_log(
            app,
            &format!(
                "sched_job_retry | id: {} | 第 {}/{} 次重试已排（{} 分钟后）",
                job.id,
                retry_no + 1,
                retry_max,
                crate::db::RETRY_DELAY_MS / 60_000
            ),
        );
        return; // at: 一次性暂不删，等最终结果
    }
    if auto_pause {
        let title_short = crate::bot::truncate_for_log(&job.content, 30);
        let key = format!("sched_pause:{}", job.id);
        if let Err(e) = crate::bot::effects::enqueue_notify(
            app,
            &key,
            format!("⏸ 定时任务已自动暂停：{title_short}"),
            "执行重试用尽仍失败；已暂停该定时任务，检查后在模块中恢复".to_string(),
        )
        .await
        {
            crate::bot::audit_log(
                app,
                &format!(
                    "notify_enqueue_failed | key: {key} | {}",
                    truncate_enq_err(&e)
                ),
            );
        }
        crate::bot::audit_log(app, &format!("sched_job_autopaused | id: {}", job.id));
    }
    // 4) 一次性 at: 消费（成功或最终失败都算已触发）
    if job.schedule.starts_with("at:") {
        delete_job_row(app, &job.id).await;
    }
}

/// 作业级并发闸：同时跑的作业（完整模型循环）数上限。到点集中时排队不失败
/// ——各作业先进信号量等待，拿到槽位才建卡执行；同作业防重入仍由 SchedGuard
/// 先行。初值与 py 沙箱并发闸（PY_RUN_MAX_CONCURRENT）同档。
const JOB_RUN_MAX_CONCURRENT: usize = 2;

pub(super) static JOB_RUN_SLOTS: std::sync::LazyLock<tokio::sync::Semaphore> =
    std::sync::LazyLock::new(|| tokio::sync::Semaphore::new(JOB_RUN_MAX_CONCURRENT));

/// 已派发未运行的去重集：作业在信号量上排队期间水位（sched_last / retry_at）
/// 未推进，30s tick 会对同一作业重复 spawn——集合挡住重复等待者，槽释放后
/// 只有一个在等。摘牌时机 = 拿到槽位之后（防重入自此由 SchedGuard 接管）。
pub(super) static DISPATCHED_JOBS: std::sync::LazyLock<
    std::sync::Mutex<std::collections::HashSet<String>>,
> = std::sync::LazyLock::new(|| std::sync::Mutex::new(std::collections::HashSet::new()));

/// spawn 一个作业执行（并发闸 + panic 隔离 + 审计，供到点分发与重试触发共用）
fn spawn_job_run(app: &AppHandle, job: crate::db::ScheduledJob) {
    {
        let mut set =
            crate::db::lock::lock_or_recover(&DISPATCHED_JOBS, "bot_scheduler::dispatched_jobs");
        if !set.insert(job.id.clone()) {
            return; // 已有等待者/执行者，tick 的重复派发到此为止
        }
    }
    let app2 = app.clone();
    let app_audit = app.clone();
    let job_id = job.id.clone();
    let last_status = job.last_status.clone();
    let last_error = job.last_error.clone();
    tauri::async_runtime::spawn(async move {
        // 并发闸：信号量进程内不 close，acquire 不会 Err；真发生（编程错误）
        // 就放弃本次执行并留痕，不放行不限流
        let Ok(_slot) = JOB_RUN_SLOTS.acquire().await else {
            crate::db::lock::lock_or_recover(&DISPATCHED_JOBS, "bot_scheduler::dispatched_jobs")
                .remove(&job_id);
            crate::bot::audit_log(
                &app_audit,
                &format!("sched_job_slot_error | id: {job_id} | 并发闸已关闭（不该发生）"),
            );
            return;
        };
        // 槽位到手即摘牌：防重入自此由 SchedGuard 接管（run_scheduled_job 内）
        crate::db::lock::lock_or_recover(&DISPATCHED_JOBS, "bot_scheduler::dispatched_jobs")
            .remove(&job_id);
        // per-task panic 可见性（同任务卡/工作流路径）
        let body = std::panic::AssertUnwindSafe(run_scheduled_job(app2, job, false));
        if let Err(panic) = body.catch_unwind().await {
            let msg = crate::audit::panic_message(panic);
            crate::bot::audit_log(
                &app_audit,
                &format!(
                    "sched_job_panic | id: {job_id} | {} | 作业 panic 已隔离",
                    crate::bot::truncate_for_log(&msg, 200)
                ),
            );
            // panic 发生在收尾之前 → 待触发的重试还挂在行上：
            // 不清的话下一轮扫描它又到点、又跑一次、又 panic（每 30s 一轮的无限环）。
            // 取舍：若 panic 恰好落在「已写 retry_at 之后、audit/通知之前」的窄窗，
            // 这里会把刚承诺的重试一并清零、last_status 回滚——与 job_runs 已落库
            // 的 fail 行不一致。宁可少跑一次重试也不进无限环，按此取舍。
            clear_pending_retry_after_panic(&app_audit, &job_id, last_status, last_error).await;
        }
    });
}

/// panic 兜底：清掉待触发的重试（retry_at / retry_count 归零）。
/// 状态与错误保持原样——panic 时这次跑成什么样无从得知，不猜。
async fn clear_pending_retry_after_panic(
    app: &AppHandle,
    job_id: &str,
    last_status: Option<String>,
    last_error: Option<String>,
) {
    let id = job_id.to_string();
    let outcome = crate::db::lock::with_write_conn(app, move |conn| {
        crate::db::update_job_run_state(
            conn,
            &id,
            last_status.as_deref(),
            last_error.as_deref(),
            None,  // retry_at 清零：不再被扫描轮直接触发
            None,  // retry_count 清零：下一周期从零计
            false, // panic 不算「最终失败」，不自动暂停
            chrono::Local::now().timestamp_millis(),
        )
        .map_err(|e| e.to_string())
    })
    .await;
    if let Err(e) = outcome {
        crate::bot::audit_log(
            app,
            &format!(
                "sched_job_retry_clear_failed | id: {job_id} | {}",
                crate::bot::truncate_for_log(&e, 120)
            ),
        );
    }
}

/// 本轮对单个作业的处置（纯函数，便于单测）。
#[derive(Debug, PartialEq, Eq)]
pub(super) enum JobAction {
    /// 到点且开关开启 → 派发执行
    Dispatch,
    /// 到点但机器人开关关闭 → 不派发，水位也不推进
    /// （恢复后 2h 窗口内补跑、超窗判 missed——与开关关闭前的语义一致）
    Held,
    /// 重试到点且开关开启 → 派发执行
    RetryDispatch,
    /// 重试未到点 → 本轮跳过（防与 occurrence 判定叠加重复触发）
    RetryPending,
    /// 重试到点但已拖过保鲜窗口（作业被暂停数日后恢复的典型形态）→
    /// 消费掉重试回到正常排期，不恢复瞬间立刻跑一次
    RetryStale,
    /// 过期的一次性作业 → 删除
    Delete,
    /// 错过补跑窗口 → 消费该 occurrence
    Missed,
    /// 未到点 → 本轮无事
    Idle,
}

/// 单个作业本轮怎么处置（纯函数）：判定顺序 = 重试 → 过期一次性 → 到点判定。
/// 机器人开关关闭时到点的作业判 Held（不派发、水位不推进）——
/// 派发了也会在 run_scheduled_job 里被拒，每 30s 一次 spawn + 一条跳过审计
/// 就是一天几千条噪声；而水位不推进才保住「恢复后补跑」的语义。
pub(super) fn classify_job(
    job: &crate::db::ScheduledJob,
    now: chrono::DateTime<chrono::Local>,
    bot_on: bool,
) -> JobAction {
    // 程序型作业不调用大模型，不受机器人总开关影响；判定顺序与内容型一致
    let bot_on = bot_on || job.is_app_job();
    if let Some(retry_at) = job.retry_at {
        if retry_at > now.timestamp_millis() {
            return JobAction::RetryPending;
        }
        // 重试保鲜窗口：与正常到点的补跑窗口同宽。重试本该几分钟内发生，
        // 拖过窗口（作业暂停期间数日、进程长期关闭）后再跑已无意义——
        // 恢复瞬间立刻执行一次只会让用户莫名其妙。
        if now.timestamp_millis() - retry_at > CATCHUP_WINDOW.num_milliseconds() {
            return JobAction::RetryStale;
        }
        return if bot_on {
            JobAction::RetryDispatch
        } else {
            JobAction::Held
        };
    }
    if at_expired(&job.schedule, job.sched_last, now) {
        // 开关关闭期间不清理：删除是终局动作（作业凭空消失且无通知），与 Held
        // 的「恢复后按原语义补跑或判 missed」承诺对齐——开关开着才执行清理，
        // 用户在场能收到通知。
        return if bot_on {
            JobAction::Delete
        } else {
            JobAction::Held
        };
    }
    match classify_due(&job.schedule, job.sched_last, now) {
        DueVerdict::Run => {
            if bot_on {
                JobAction::Dispatch
            } else {
                JobAction::Held
            }
        }
        DueVerdict::Missed => JobAction::Missed,
        DueVerdict::NotDue => JobAction::Idle,
    }
}

/// 内容型作业单轮：过期 at: 清理 + 重试触发 + 错过消费 + 到点分发（语义与任务卡/工作流一致）
pub(super) async fn jobs_tick(app: &AppHandle) {
    let now = chrono::Local::now();
    let jobs = match load_jobs_for_sched(app).await {
        Ok(j) => j,
        Err(e) => {
            crate::bot::audit_log(app, &format!("sched_jobs_scan_failed | {e}"));
            return;
        }
    };
    // 机器人开关关闭时本轮不派发任何作业（见 classify_job 的 Held）
    let bot_on = crate::bot_slash::bot_get_enabled(app.clone());
    for job in jobs {
        if !job.sched_enabled() {
            continue; // 暂停（保留配置）
        }
        match classify_job(&job, now, bot_on) {
            JobAction::Dispatch | JobAction::RetryDispatch => spawn_job_run(app, job),
            // 开关关闭：不派发，水位不推进（恢复后按原语义补跑或判 missed）
            JobAction::Held | JobAction::RetryPending | JobAction::Idle => {}
            // 过期重试：清 retry_at 回到正常排期（sched_last 是 occurrence
            // 水位，不动）；不清的话下一轮又判 RetryStale，天天一条审计噪声
            JobAction::RetryStale => {
                crate::bot::audit_log(
                    app,
                    &format!(
                        "sched_job_retry_expired | id: {} | 重试到点已超 {}h 保鲜窗口，丢弃重试回到正常排期",
                        job.id,
                        CATCHUP_WINDOW.num_hours()
                    ),
                );
                let job_id = job.id.clone();
                let now_ms = now.timestamp_millis();
                let _ = crate::db::lock::with_write_conn(app, move |conn| {
                    crate::db::update_job_run_state(
                        conn,
                        &job_id,
                        Some("retry_expired"),
                        None,
                        None, // retry_at 清零
                        None, // retry_count 清零：下一周期从零计
                        false,
                        now_ms,
                    )
                    .map_err(|e| e.to_string())
                })
                .await;
            }
            // 过期一次性（从未执行且仅开关开启时到达这里）→ 删除作业
            //（防重启后补跑过期任务）。删除是静默终局，必须补一条用户可见
            // 通知（与 Missed 同级），否则用户的作业从定时页凭空消失。
            JobAction::Delete => {
                crate::bot::audit_log(
                    app,
                    &format!("sched_job_stale | id: {} | 过期一次性作业，删除", job.id),
                );
                notify_schedule_expired(app, &job.id, &job.content).await;
                delete_job_row(app, &job.id).await;
            }
            JobAction::Missed => {
                crate::bot::audit_log(
                    app,
                    &format!(
                        "sched_job_missed | id: {} | schedule: {} | 到点已超 {}h 补跑窗口，跳过不补跑",
                        job.id,
                        crate::bot::truncate_for_log(&job.schedule, 40),
                        CATCHUP_WINDOW.num_hours()
                    ),
                );
                // 与 started/done/failed 同一事件面：错过也要让定时页的徽标
                // 即时翻「已错过」，等下次 reload 才出现就是静默
                let _ = app.emit(
                    "sched-status",
                    serde_json::json!({ "jobId": job.id, "phase": "skipped" }),
                );
                notify_schedule_missed(app, &job.id, &job.content).await;
                let _ = update_job_sched_fields(
                    app,
                    &job.id,
                    job.updated_at,
                    Some(now.timestamp_millis()),
                    now.timestamp_millis(),
                )
                .await;
            }
        }
    }
}
