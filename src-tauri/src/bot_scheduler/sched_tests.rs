use super::*;

fn dt(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> chrono::DateTime<chrono::Local> {
    chrono::NaiveDate::from_ymd_opt(y, mo, d)
        .unwrap()
        .and_hms_opt(h, mi, 0)
        .unwrap()
        .and_local_timezone(chrono::Local)
        .single()
        .unwrap()
}

#[test]
fn validate_schedule_accepts_all_four_formats() {
    assert!(validate_schedule("daily:09:30").is_ok());
    assert!(validate_schedule("weekly:3:08:00").is_ok());
    assert!(validate_schedule("monthly:1:10:00").is_ok());
    assert!(validate_schedule("at:2026-10-08T14:00").is_ok());
    // 过期的 at: 也算格式合法（过期消费由 at_expired 语义负责）
    assert!(validate_schedule("at:2000-01-01T00:00").is_ok());
}

#[test]
fn validate_schedule_rejects_malformed() {
    assert!(validate_schedule("weird").is_err());
    assert!(validate_schedule("daily:25:00").is_err());
    assert!(validate_schedule("daily:09").is_err());
    assert!(validate_schedule("weekly:8:08:00").is_err());
    assert!(validate_schedule("weekly:3:08").is_err());
    assert!(validate_schedule("monthly:32:10:00").is_err());
    assert!(validate_schedule("at:2026-10-08 14:00").is_err());
    assert!(validate_schedule("at:not-a-date").is_err());
    assert!(validate_schedule("").is_err());
}

#[test]
fn job_card_title_note_extracts_first_line_and_truncates() {
    // 单行短内容 → 标题即全文，无 note
    let (t, n) = job_card_title_note("整理周报");
    assert_eq!(t, "整理周报");
    assert_eq!(n, None);
    // 多行 → 首行做标题，全文进 note 不丢语义
    let (t, n) = job_card_title_note("每日站会准备\n检查昨天的遗留\n整理今日议程");
    assert_eq!(t, "每日站会准备");
    assert_eq!(n, Some("每日站会准备\n检查昨天的遗留\n整理今日议程".into()));
    // 超长单行 → 标题截断 80 字，note 存原文
    let long = "长".repeat(120);
    let (t, n) = job_card_title_note(&long);
    assert_eq!(t.chars().count(), JOB_TITLE_MAX);
    assert_eq!(n, Some(long));
    // 空白容忍：trim 后入卡
    let (t, _) = job_card_title_note("  前后空白  ");
    assert_eq!(t, "前后空白");
}

#[test]
fn daily_occurrence() {
    let after = dt(2026, 8, 16, 9, 0);
    assert_eq!(
        occurrence_after("daily:10:00", after),
        Some(dt(2026, 8, 16, 10, 0))
    );
    assert_eq!(
        occurrence_after("daily:09:00", after),
        Some(dt(2026, 8, 17, 9, 0))
    ); // 已过 → 明天
}

#[test]
fn weekly_occurrence() {
    // 2026-08-16 是周日（weekday=7）
    let after = dt(2026, 8, 16, 9, 0);
    assert_eq!(
        occurrence_after("weekly:1:09:00", after),
        Some(dt(2026, 8, 17, 9, 0))
    ); // 本周一已过 → 下周一
    assert_eq!(
        occurrence_after("weekly:7:10:00", after),
        Some(dt(2026, 8, 16, 10, 0))
    ); // 今天周日 10 点未到
    assert_eq!(
        occurrence_after("weekly:7:08:00", after),
        Some(dt(2026, 8, 23, 8, 0))
    ); // 已过 → 下周日
}

#[test]
fn at_occurrence() {
    let after = dt(2026, 8, 16, 9, 0);
    assert_eq!(
        occurrence_after("at:2026-08-16T10:00", after),
        Some(dt(2026, 8, 16, 10, 0))
    );
    assert_eq!(occurrence_after("at:2026-08-16T08:00", after), None); // 已过，一次性不再触发
}

#[test]
fn monthly_occurrence() {
    let after = dt(2026, 8, 16, 9, 0);
    // 本月 16 日 10:00 未到 → 今天
    assert_eq!(
        occurrence_after("monthly:16:10:00", after),
        Some(dt(2026, 8, 16, 10, 0))
    );
    // 本月 15 日已过 → 下月 15 日
    assert_eq!(
        occurrence_after("monthly:15:10:00", after),
        Some(dt(2026, 9, 15, 10, 0))
    );
    // 2 月无 31 日 → 顺延到 3 月 31 日（after=2026-01-20）
    let jan = dt(2026, 1, 20, 9, 0);
    assert_eq!(
        occurrence_after("monthly:31:08:00", jan),
        Some(dt(2026, 1, 31, 8, 0))
    );
    let feb = dt(2026, 2, 1, 9, 0);
    assert_eq!(
        occurrence_after("monthly:31:08:00", feb),
        Some(dt(2026, 3, 31, 8, 0))
    );
}

#[test]
fn at_expired_detection() {
    let now = dt(2026, 8, 16, 10, 0);
    // 从未执行且已过期 → 放弃
    assert!(at_expired("at:2026-08-16T09:00", None, now));
    // 未来 → 不放弃
    assert!(!at_expired("at:2026-08-16T11:00", None, now));
    // 执行过（sched_last 有值）→ 交给 occurrence_after 判断，不在此放弃
    assert!(!at_expired("at:2026-08-16T09:00", Some(1), now));
    // 非 at: 格式 → 不适用
    assert!(!at_expired("daily:09:00", None, now));
    // 坏数据 → 放弃
    assert!(at_expired("at:junk", None, now));
}

#[test]
fn daily_weekly_step_reevaluates_local_time_across_dst() {
    use chrono::{FixedOffset, NaiveDate, NaiveTime, TimeZone};
    // 模拟有 DST 的时区（2026 年美国切换日）：3/8 前 UTC-5、之后 UTC-4；
    // 11/1 前 UTC-4、之后 UTC-5。resolve 把墙钟时刻按当日偏移落成 DateTime。
    let zone_offset = |d: NaiveDate, hm: NaiveTime| {
        let spring = NaiveDate::from_ymd_opt(2026, 3, 8).unwrap();
        let fall = NaiveDate::from_ymd_opt(2026, 11, 1).unwrap();
        let hours = if d >= spring && d < fall { -4 } else { -5 };
        FixedOffset::east_opt(hours * 3600)
            .unwrap()
            .from_local_datetime(&d.and_time(hm))
            .single()
    };
    let resolve = |naive: chrono::NaiveDateTime| zone_offset(naive.date(), naive.time());
    let local = |y, mo, d, h, mi| {
        zone_offset(
            NaiveDate::from_ymd_opt(y, mo, d).unwrap(),
            NaiveTime::from_hms_opt(h, mi, 0).unwrap(),
        )
        .unwrap()
    };

    // 春拨（3/7 09:00 EST → 次日）：目标应仍是本地 09:00（EDT），
    // 不是对绝对时间 +24h 得到的 10:00（旧实现按绝对时间相加的 bug）
    let after_spring = local(2026, 3, 7, 9, 0);
    let next = next_occurrence(&after_spring, after_spring.date_naive(), 1, 9, 0, resolve)
        .expect("次日触发应可解析");
    assert_eq!(
        next.date_naive(),
        NaiveDate::from_ymd_opt(2026, 3, 8).unwrap()
    );
    assert_eq!(next.time(), NaiveTime::from_hms_opt(9, 0, 0).unwrap());
    assert_eq!(next.offset().local_minus_utc(), -4 * 3600);

    // 秋拨（10/31 09:00 EDT → 11/1）：应落在本地 09:00（EST），
    // 不能变成 08:00 提前触发（随后还可能在 09:00 同一天二次触发）
    let after_fall = local(2026, 10, 31, 9, 0);
    let next = next_occurrence(&after_fall, after_fall.date_naive(), 1, 9, 0, resolve)
        .expect("次日触发应可解析");
    assert_eq!(
        next.date_naive(),
        NaiveDate::from_ymd_opt(2026, 11, 1).unwrap()
    );
    assert_eq!(next.time(), NaiveTime::from_hms_opt(9, 0, 0).unwrap());
    assert_eq!(next.offset().local_minus_utc(), -5 * 3600);

    // weekly（步长 7 天）：3/1 09:00 EST 的下一次 3/8 09:00 应落在 EDT 09:00
    let after_weekly = local(2026, 3, 1, 9, 0);
    let next = next_occurrence(&after_weekly, after_weekly.date_naive(), 7, 9, 0, resolve)
        .expect("下周触发应可解析");
    assert_eq!(
        next.date_naive(),
        NaiveDate::from_ymd_opt(2026, 3, 8).unwrap()
    );
    assert_eq!(next.time(), NaiveTime::from_hms_opt(9, 0, 0).unwrap());
}

#[test]
fn resolve_local_equals_single_for_normal_times() {
    // 非 DST 切换日的普通时刻：resolve_local 与 single 等价（DST 行为依赖系统
    // 时区，单测环境（国内无 DST）只能锁正常路径不回归）
    let naive = chrono::NaiveDate::from_ymd_opt(2026, 8, 16)
        .unwrap()
        .and_hms_opt(10, 0, 0)
        .unwrap();
    assert_eq!(
        resolve_local(naive),
        naive.and_local_timezone(chrono::Local).single()
    );
}

#[test]
fn invalid_schedule() {
    let after = dt(2026, 8, 16, 9, 0);
    assert_eq!(occurrence_after("daily:25:00", after), None);
    assert_eq!(occurrence_after("weekly:8:09:00", after), None);
    assert_eq!(occurrence_after("", after), None);
    assert_eq!(occurrence_after("junk", after), None);
    assert_eq!(occurrence_after("at:not-a-time", after), None);
    assert_eq!(occurrence_after("monthly:0:09:00", after), None);
    assert_eq!(occurrence_after("monthly:32:09:00", after), None);
    assert_eq!(occurrence_after("monthly:5:25:00", after), None);
}

// ── recurring 补跑 2h 时效窗口 ──

fn ms(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> i64 {
    dt(y, mo, d, h, mi).timestamp_millis()
}

#[test]
fn classify_due_fresh_within_window_runs() {
    // daily 10:00，昨天 10:00 跑过，现在 10:30——窗口内，正常执行
    let now = dt(2026, 8, 16, 10, 30);
    assert_eq!(
        classify_due("daily:10:00", Some(ms(2026, 8, 15, 10, 0)), now),
        DueVerdict::Run
    );
}

#[test]
fn classify_due_stale_beyond_window_missed() {
    // daily 10:00，上次跑是 3 天前——下一 occurrence 在 3 天前，超窗 → 跳过
    let now = dt(2026, 8, 16, 12, 0);
    assert_eq!(
        classify_due("daily:10:00", Some(ms(2026, 8, 13, 10, 0)), now),
        DueVerdict::Missed
    );
    // weekly / monthly 同理
    assert_eq!(
        classify_due("weekly:1:09:00", Some(ms(2026, 8, 3, 9, 0)), now),
        DueVerdict::Missed
    );
    assert_eq!(
        classify_due("monthly:1:08:00", Some(ms(2026, 7, 1, 8, 0)), now),
        DueVerdict::Missed
    );
}

#[test]
fn classify_due_window_boundary() {
    // 到点恰好 2h 前 → 仍执行；2h1s 前 → 跳过
    let last = ms(2026, 8, 15, 10, 0);
    assert_eq!(
        classify_due("daily:10:00", Some(last), dt(2026, 8, 16, 12, 0)),
        DueVerdict::Run
    );
    assert_eq!(
        classify_due("daily:10:00", Some(last), dt(2026, 8, 16, 12, 1)),
        DueVerdict::Missed
    );
}

#[test]
fn classify_due_new_task_first_run_preserved() {
    // sched_last=None（新任务）保持「下一次触发立即生效」首跑语义，
    // 不因 occurrence 落在 1970 被误判 Missed
    let now = dt(2026, 8, 16, 12, 0);
    assert_eq!(classify_due("daily:10:00", None, now), DueVerdict::Run);
}

// ── 开关关闭时的本轮处置 ──

fn job(schedule: &str) -> crate::db::ScheduledJob {
    crate::db::ScheduledJob {
        id: "j1".into(),
        content: "做事".into(),
        schedule: schedule.into(),
        sched_last: None,
        enabled: Some(true),
        created_at: None,
        updated_at: None,
        last_status: None,
        last_error: None,
        pause_on_failure: None,
        retry_max: None,
        retry_at: None,
        retry_count: None,
        mode: None,
        kind: None,
        app_id: None,
        app_params: None,
        expected_updated_at: None,
    }
}

/// 机器人开关关闭时到点的作业不派发——派发了也会被 run_scheduled_job 拒掉，
/// 每 30s 一轮 spawn + 一条跳过审计就是一天几千条噪声。
#[test]
fn classify_job_due_held_when_bot_off() {
    let now = dt(2026, 8, 16, 10, 30);
    let j = job("daily:10:00");
    assert_eq!(classify_job(&j, now, true), JobAction::Dispatch);
    assert_eq!(classify_job(&j, now, false), JobAction::Held);
}

/// 开关关闭判 Held 时水位不推进——恢复后仍在 2h 窗口内补跑（语义不变）。
#[test]
fn classify_job_held_keeps_catchup_semantics() {
    // 昨天 10:00 跑过、今天 10:00 到点，现在 10:30（窗口内）
    let now = dt(2026, 8, 16, 10, 30);
    let mut j = job("daily:10:00");
    j.sched_last = Some(ms(2026, 8, 15, 10, 0));
    assert_eq!(classify_job(&j, now, false), JobAction::Held);
    // 恢复后（开关开启）判派发 → 窗口内补跑
    assert_eq!(classify_job(&j, now, true), JobAction::Dispatch);
}

/// 程序型作业不调用大模型：机器人总开关关闭时仍照常到点派发，
/// 内容型同场景仍判 Held（开关不能放开内容型）。
#[test]
fn classify_job_app_kind_ignores_bot_switch() {
    let now = dt(2026, 8, 16, 10, 30);
    let mut app_job = job("daily:10:00");
    app_job.kind = Some(crate::db::JOB_KIND_APP.into());
    app_job.app_id = Some("daily".into());
    assert_eq!(classify_job(&app_job, now, false), JobAction::Dispatch);
    assert_eq!(classify_job(&app_job, now, true), JobAction::Dispatch);

    let content_job = job("daily:10:00");
    assert_eq!(classify_job(&content_job, now, false), JobAction::Held);
    assert_eq!(classify_job(&content_job, now, true), JobAction::Dispatch);
}

#[test]
fn classify_job_not_due_and_missed() {
    let now = dt(2026, 8, 16, 10, 30);
    // 今天 12:00 未到（跑过一次的作业才有「未到点」这回事：
    // sched_last=None 的新作业按首跑语义立即生效）
    let mut j = job("daily:12:00");
    j.sched_last = Some(ms(2026, 8, 15, 12, 0));
    assert_eq!(classify_job(&j, now, true), JobAction::Idle);
    // 超补跑窗口 → 消费（与开关无关）
    let mut j = job("daily:10:00");
    j.sched_last = Some(ms(2026, 8, 15, 10, 0));
    assert_eq!(
        classify_job(&j, dt(2026, 8, 16, 13, 0), true),
        JobAction::Missed
    );
    assert_eq!(
        classify_job(&j, dt(2026, 8, 16, 13, 0), false),
        JobAction::Missed
    );
}

/// 过期一次性：开关开启才清理（删除是终局动作，须有通知兜底）；开关关闭期间
/// 判 Held 不清理——删除不分场合会造成作业凭空消失且无通知。
#[test]
fn classify_job_expired_at_is_deleted_only_when_enabled() {
    let now = dt(2026, 8, 16, 12, 0);
    let j = job("at:2026-08-10T10:00");
    assert_eq!(classify_job(&j, now, true), JobAction::Delete);
    assert_eq!(
        classify_job(&j, now, false),
        JobAction::Held,
        "开关关闭期间不清理：Held 语义（恢复后清理+通知）"
    );
}

/// 从未执行的 at: 到点在首跑宽限（2×tick）内判「刚到点」，照常派发/Held——
/// 宽限层缺失时 Delete 分支与到点判定条件重叠且恒先命中，at: 一次性作业
/// 永远走不到 Dispatch。
#[test]
fn classify_job_at_first_run_within_grace_dispatches() {
    let due = dt(2026, 8, 16, 10, 0);
    // 到点后 20s（运行中的调度器至多一个 tick 后扫到）→ 刚到点，首跑
    let now = due + chrono::Duration::seconds(20);
    let j = job("at:2026-08-16T10:00");
    assert_eq!(classify_job(&j, now, true), JobAction::Dispatch);
    assert_eq!(classify_job(&j, now, false), JobAction::Held);
}

/// 首跑宽限边界：宽限内（含恰好 2×tick）不算过期，超宽限 1s 起判过期删除
/// （防重启后补跑过期任务）。
#[test]
fn at_expired_first_run_grace_boundary() {
    let due = dt(2026, 8, 16, 10, 0);
    let sched = "at:2026-08-16T10:00";
    assert!(!at_expired(
        sched,
        None,
        due + chrono::Duration::seconds(30)
    ));
    assert!(!at_expired(sched, None, due + AT_FIRST_RUN_GRACE));
    assert!(at_expired(
        sched,
        None,
        due + AT_FIRST_RUN_GRACE + chrono::Duration::seconds(1)
    ));
}

/// 待触发的重试：到点且开关开启才派发；开关关闭同样不派发（不产生跳过噪声）。
#[test]
fn classify_job_retry_paths() {
    let now = dt(2026, 8, 16, 10, 30);
    let mut j = job("daily:10:00");
    j.retry_at = Some(now.timestamp_millis() - 1000);
    assert_eq!(classify_job(&j, now, true), JobAction::RetryDispatch);
    assert_eq!(classify_job(&j, now, false), JobAction::Held);
    // 未到点 → 本轮跳过
    j.retry_at = Some(now.timestamp_millis() + 60_000);
    assert_eq!(classify_job(&j, now, true), JobAction::RetryPending);
}

/// 重试保鲜窗口：拖过 CATCHUP_WINDOW 的过期重试不再恢复瞬间立刻跑，
/// 丢弃重试回到正常排期（暂停数日恢复是典型形态——重试本该 5 分钟内
/// 发生，拖几天后跑一次只会让用户莫名其妙）。
#[test]
fn classify_job_stale_retry_is_dropped_not_dispatched() {
    let now = dt(2026, 8, 16, 10, 30);
    let mut j = job("daily:10:00");
    // 恰好在窗口边界内（< 2h）→ 照常派发
    j.retry_at = Some(now.timestamp_millis() - CATCHUP_WINDOW.num_milliseconds() + 60_000);
    assert_eq!(classify_job(&j, now, true), JobAction::RetryDispatch);
    // 拖过窗口 → 丢弃重试
    j.retry_at = Some(now.timestamp_millis() - CATCHUP_WINDOW.num_milliseconds() - 1);
    assert_eq!(classify_job(&j, now, true), JobAction::RetryStale);
    assert_eq!(classify_job(&j, now, false), JobAction::RetryStale);
    // 暂停数日恢复的典型形态：retry_at 远在过去
    j.retry_at = Some(ms(2026, 8, 10, 10, 00));
    assert_eq!(classify_job(&j, now, true), JobAction::RetryStale);
}

#[test]
fn classify_due_at_never_missed() {
    // at: 一次性任务不走补跑窗口（由 at_expired 放弃逻辑处理）：
    // 过去的一次性任务保持既有 Run 判定（jobs_tick 的 stale 清理负责清场）
    let now = dt(2026, 8, 16, 12, 0);
    assert_eq!(
        classify_due("at:2026-08-10T10:00", None, now),
        DueVerdict::Run
    );
}

#[test]
fn classify_due_not_due() {
    let now = dt(2026, 8, 16, 9, 0);
    // 今天 10:00 未到
    assert_eq!(
        classify_due("daily:10:00", Some(ms(2026, 8, 15, 10, 0)), now),
        DueVerdict::NotDue
    );
    // 已跑过的一次性任务不再触发
    assert_eq!(
        classify_due(
            "at:2026-08-16T10:00",
            Some(ms(2026, 8, 16, 10, 0)),
            dt(2026, 8, 16, 11, 0)
        ),
        DueVerdict::NotDue
    );
    // 坏格式
    assert_eq!(classify_due("junk", None, now), DueVerdict::NotDue);
}

/// next_fire_at：规范定时串 → 下次触发时刻。四档都要覆盖——
/// 提醒的写入口靠它算「下一次何时响」，漏一档就是一类提醒建不出下次时间。
#[test]
fn next_fire_at_covers_all_four_formats() {
    let now = dt(2026, 8, 16, 12, 0);
    let at = next_fire_at("at:2026-08-20T14:00", now).unwrap();
    assert_eq!(at, ms(2026, 8, 20, 14, 0));
    // 今天 10:00 已过 → 下一次是明天 10:00
    let daily = next_fire_at("daily:10:00", now).unwrap();
    assert_eq!(daily, ms(2026, 8, 17, 10, 0));
    // 2026-08-16 是周日（1=周一 → 7=周日）
    let weekly = next_fire_at("weekly:3:08:00", now).unwrap();
    assert_eq!(weekly, ms(2026, 8, 19, 8, 0));
    let monthly = next_fire_at("monthly:20:14:00", now).unwrap();
    assert_eq!(monthly, ms(2026, 8, 20, 14, 0));
}

#[test]
fn next_fire_at_rejects_expired_one_shot_and_bad_format() {
    let now = dt(2026, 8, 16, 12, 0);
    assert!(
        next_fire_at("at:2026-08-10T14:00", now).is_none(),
        "一次性已过 → None（写入口据此拒绝）"
    );
    assert!(next_fire_at("junk", now).is_none(), "格式非法 → None");
    assert!(next_fire_at("", now).is_none(), "空串 → None");
}

/// schedule_overview 的线协议契约：kind 标签 + camelCase 字段名。
/// 前端按 kind 分流并读各自专属字段，形状变了前端就该立刻崩——这里把它锁住。
#[test]
fn schedule_entry_serializes_kind_tagged_variants() {
    let job = ScheduleEntry::Job(JobEntry {
        target_id: "j1".into(),
        title: "整理昨日进展".into(),
        detail: None,
        schedule: "daily:09:00".into(),
        sched_last: None,
        next_run_at: Some(123),
        missed: false,
        enabled: true,
        last_status: Some("ok".into()),
        last_error: None,
        retry_max: 2,
        pause_on_failure: true,
        mode: Some("auto".into()),
        job_kind: "content".into(),
        app_id: None,
        app_params: None,
    });
    let v = serde_json::to_value(&job).unwrap();
    assert_eq!(v["kind"], "job");
    assert_eq!(v["targetId"], "j1");
    assert_eq!(v["nextRunAt"], 123);
    assert_eq!(v["lastStatus"], "ok");
    assert_eq!(v["retryMax"], 2);
    assert_eq!(v["jobKind"], "content");
    assert!(v["appId"].is_null());
    assert!(v["appParams"].is_null());

    let rem = ScheduleEntry::Reminder(ReminderEntry {
        target_id: "r1".into(),
        title: "喝水".into(),
        schedule: "daily:11:00".into(),
        sched_last: Some(456),
        next_run_at: Some(789),
        enabled: false,
        fired_count: Some(3),
        one_shot: false,
    });
    let v = serde_json::to_value(&rem).unwrap();
    assert_eq!(v["kind"], "reminder");
    assert_eq!(v["targetId"], "r1");
    assert_eq!(v["schedLast"], 456);
    assert_eq!(v["nextRunAt"], 789);
    assert_eq!(v["firedCount"], 3);
    assert_eq!(v["oneShot"], false);
    assert_eq!(v["enabled"], false);
    // 提醒条目不带作业专属字段（前端按 kind 收窄，不该在这里读到它们）
    assert!(v.get("retryMax").is_none());
    assert!(v.get("lastStatus").is_none());
    assert!(v.get("missed").is_none());
}

/// 收尾广播（sched-status done/failed）必须**晚于** finalize_job_run：
/// 一次性作业的「消费」删行在 finalize 末尾，广播早于删行 → 前端收到
/// 事件刷新时拉到的快照里作业行还在 → 定时页留着那张已不存在的作业卡片
/// （立即执行/取消定时都点不动）。顺序回退即复发，故钉源码顺序。
/// 程序型作业收尾广播同样必须晚于 finalize_job_run（同内容型口径）：
/// 一次性作业消费删行在 finalize 末尾，广播早于删行前端会刷到旧快照。
#[test]
fn app_job_done_broadcast_comes_after_finalize() {
    let src = include_str!("app_job.rs");
    let body = src
        .split_once("async fn finish_app_job(")
        .expect("finish_app_job 定义应存在")
        .1
        .split_once("async fn fail_before_run(")
        .expect("fail_before_run 定义应在 finish_app_job 之后")
        .0;
    let finalize_at = body
        .find("super::finalize_job_run(")
        .expect("finish_app_job 应调 finalize_job_run");
    let broadcast_at = body
        .find("\"sched-status\"")
        .expect("finish_app_job 应广播 sched-status 收尾事件");
    assert!(
        finalize_at < broadcast_at,
        "程序型作业收尾广播必须晚于 finalize：finalize={finalize_at} broadcast={broadcast_at}"
    );
}

#[test]
fn done_broadcast_comes_after_finalize_so_consumed_job_is_gone() {
    let src = include_str!("job_run.rs");
    let body = src
        .split_once("let result = crate::bot_chat::run_task_in_chat(")
        .expect("作业执行体应存在")
        .1
        .split_once("async fn finalize_job_run(")
        .expect("finalize_job_run 定义应在执行体之后")
        .0;
    let finalize_at = body
        .find("finalize_job_run(")
        .expect("执行体应调 finalize_job_run");
    let broadcast_at = body
        .find("\"sched-status\"")
        .expect("执行体应广播 sched-status 收尾事件");
    assert!(
        finalize_at < broadcast_at,
        "收尾广播必须晚于 finalize（否则前端刷新到的快照里作业行还在，\
         卡片撤不掉）：finalize={finalize_at} broadcast={broadcast_at}"
    );
}
