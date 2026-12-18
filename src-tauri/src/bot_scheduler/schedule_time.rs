use chrono::Datelike;

// 定时任务卡（阶段二：⏰ 到点自动执行）

/// 正在执行的定时任务 id（防同一任务并发重复跑）
// SCHED_RUNNING 的定义与 sched_running() 访问器已集中到 `crate::app_state`
// （SchedGuard 本体与 Drop 清理语义未动）。
use crate::app_state::sched_running;

/// 调度防重入 RAII 守卫：Drop（含 panic 展开）时自动清理，保证任务 id 不残留
/// （清理不能只放在执行收尾处：panic 时该 id 会永久失效）
///
/// 表已迁入 `AppState`。Drop 里拿不到 `app`，所以在 acquire 时把表句柄
/// （`Arc<Mutex<HashSet<String>>>` 克隆）带进守卫，Drop 用手里这份清理——
/// 同一个 `Mutex` 实例，清理时机与语义与迁移前一致。
pub(super) struct SchedGuard {
    task_id: String,
    running: std::sync::Arc<std::sync::Mutex<std::collections::HashSet<String>>>,
}

impl SchedGuard {
    pub(super) fn acquire<R: tauri::Runtime>(
        app: &tauri::AppHandle<R>,
        task_id: &str,
    ) -> Option<Self> {
        let running = sched_running(app);
        {
            let mut set = crate::db::lock::lock_or_recover(&running, "app_state::sched_running");
            if set.contains(task_id) {
                return None;
            }
            set.insert(task_id.to_string());
        }
        Some(Self {
            task_id: task_id.to_string(),
            running,
        })
    }
}

impl Drop for SchedGuard {
    fn drop(&mut self) {
        crate::db::lock::lock_or_recover(&self.running, "bot_scheduler::SchedGuard::running")
            .remove(&self.task_id);
    }
}

/// 解析 "HH:MM"
fn parse_hm(s: &str) -> Option<(u32, u32)> {
    let (h, m) = s.split_once(':')?;
    let h = h.parse::<u32>().ok()?;
    let m = m.parse::<u32>().ok()?;
    if h < 24 && m < 60 {
        Some((h, m))
    } else {
        None
    }
}

/// 本地时刻解析：DST 切换日目标时刻可能不存在（春拨）
/// 或歧义（秋拨）。一律 `.single()` 的话，返回 None 时 occurrence_after 整体 None，
/// 而基准 sched_last 不变 → daily/weekly 任务永久静默失效且零日志。
/// 因此：歧义取较早者；不存在则顺延到下一个合法时刻（最多 +3h，仍无 → None 按无效处理）。
/// pub(crate)：due_notify.rs 的截止时间解析复用同一 DST 处理规则。
pub(crate) fn resolve_local(dt: chrono::NaiveDateTime) -> Option<chrono::DateTime<chrono::Local>> {
    use chrono::offset::LocalResult;
    match dt.and_local_timezone(chrono::Local) {
        LocalResult::Single(t) => Some(t),
        LocalResult::Ambiguous(a, _) => Some(a),
        LocalResult::None => (1..=3i64).find_map(|h| {
            match (dt + chrono::Duration::hours(h)).and_local_timezone(chrono::Local) {
                LocalResult::Single(t) => Some(t),
                LocalResult::Ambiguous(a, _) => Some(a),
                LocalResult::None => None,
            }
        }),
    }
}

/// daily/weekly 的公共步进内核：在 `first_date` 上用 `resolve` 解析 HH:MM；
/// 若已不晚于 `after`，把日期轴向后推 `step_days` 再**重新解析**。
///
/// 关键：跨天推进发生在 `NaiveDate` 上，不在 `DateTime<Local>` 上做
/// `+ Duration::days`——chrono 的 DateTime 加法是 UTC 绝对时间相加，跨 DST
/// 切换日本地墙钟会偏移 1 小时。`resolve` 注入便于单测用模拟
/// 时区锁住跨 DST 行为（本机时区无 DST 时同一路径测不到）。
pub(super) fn next_occurrence<Tz, F>(
    after: &chrono::DateTime<Tz>,
    first_date: chrono::NaiveDate,
    step_days: i64,
    h: u32,
    m: u32,
    resolve: F,
) -> Option<chrono::DateTime<Tz>>
where
    Tz: chrono::TimeZone,
    F: Fn(chrono::NaiveDateTime) -> Option<chrono::DateTime<Tz>>,
{
    let mut date = first_date;
    let mut occ = resolve(date.and_hms_opt(h, m, 0)?)?;
    if occ <= *after {
        date = date.checked_add_signed(chrono::Duration::days(step_days))?;
        occ = resolve(date.and_hms_opt(h, m, 0)?)?;
    }
    Some(occ)
}

/// 定时格式：
/// - "daily:HH:MM" 每天
/// - "weekly:D:HH:MM" 每周（D=1..7，周一起）
/// - "at:YYYY-MM-DDTHH:MM" 一次性
/// 返回在 after 之后最近的触发时间；一次性已过或格式无效返回 None。
/// pub(crate)：提醒模块（bot_reminders）复用同一套触发点计算。
pub(crate) fn occurrence_after(
    schedule: &str,
    after: chrono::DateTime<chrono::Local>,
) -> Option<chrono::DateTime<chrono::Local>> {
    if let Some(t) = schedule.strip_prefix("daily:") {
        let (h, m) = parse_hm(t)?;
        return next_occurrence(&after, after.date_naive(), 1, h, m, resolve_local);
    }
    if let Some(t) = schedule.strip_prefix("weekly:") {
        let (d, rest) = t.split_once(':')?;
        let dow = d.parse::<u32>().ok()?;
        if !(1..=7).contains(&dow) {
            return None;
        }
        let (h, m) = parse_hm(rest)?;
        let weekday = after.weekday().num_days_from_monday() + 1; // 1=周一
        let diff = (dow + 7 - weekday) % 7;
        let first_date = after.date_naive() + chrono::Duration::days(diff as i64);
        return next_occurrence(&after, first_date, 7, h, m, resolve_local);
    }
    if let Some(t) = schedule.strip_prefix("monthly:") {
        // monthly:DD:HH:MM —— 每月 DD 日 HH:MM（该月无 DD 日如 2 月 31 日则顺延）
        let (dd, rest) = t.split_once(':')?;
        let day = dd.parse::<u32>().ok()?;
        if !(1..=31).contains(&day) {
            return None;
        }
        let (h, m) = parse_hm(rest)?;
        let mut y = after.year();
        let mut mo = after.month();
        for _ in 0..12 {
            if let Some(d) = chrono::NaiveDate::from_ymd_opt(y, mo, day) {
                if let Some(occ) = d.and_hms_opt(h, m, 0).and_then(resolve_local) {
                    if occ > after {
                        return Some(occ);
                    }
                }
            }
            mo += 1;
            if mo > 12 {
                mo = 1;
                y += 1;
            }
        }
        return None;
    }
    if let Some(t) = schedule.strip_prefix("at:") {
        let occ = resolve_local(chrono::NaiveDateTime::parse_from_str(t, "%Y-%m-%dT%H:%M").ok()?)?;
        return if occ > after { Some(occ) } else { None };
    }
    None
}

/// 规范定时串 → 下次触发时刻（epoch ms）。
///
/// 一次性已过或格式无效返回 None（写入口据此拒绝：过期提醒写进去也永远不会响）。
pub(crate) fn next_fire_at(schedule: &str, now: chrono::DateTime<chrono::Local>) -> Option<i64> {
    occurrence_after(schedule, now).map(|t| t.timestamp_millis())
}

/// 定时串格式校验（写入口单源）：只验格式合法性，不判过去/未来——
/// 过期的 at: 由调度器 at_expired 清理语义消费。作业写路径共用，防格式规则漂移。
pub(crate) fn validate_schedule(s: &str) -> Result<(), String> {
    if let Some(t) = s.strip_prefix("daily:") {
        return parse_hm(t)
            .map(|_| ())
            .ok_or_else(|| "daily 格式应为 daily:HH:MM（如 daily:09:30）".to_string());
    }
    if let Some(t) = s.strip_prefix("weekly:") {
        let bad = || "weekly 格式应为 weekly:D:HH:MM（D=1..7，周一起）".to_string();
        let Some((d, rest)) = t.split_once(':') else {
            return Err(bad());
        };
        let dow_ok = d
            .parse::<u32>()
            .map(|dow| (1..=7).contains(&dow))
            .unwrap_or(false);
        if !(dow_ok && parse_hm(rest).is_some()) {
            return Err(bad());
        }
        return Ok(());
    }
    if let Some(t) = s.strip_prefix("monthly:") {
        let bad = || "monthly 格式应为 monthly:DD:HH:MM（DD=1..31）".to_string();
        let Some((dd, rest)) = t.split_once(':') else {
            return Err(bad());
        };
        let day_ok = dd
            .parse::<u32>()
            .map(|day| (1..=31).contains(&day))
            .unwrap_or(false);
        if !(day_ok && parse_hm(rest).is_some()) {
            return Err(bad());
        }
        return Ok(());
    }
    if let Some(t) = s.strip_prefix("at:") {
        return chrono::NaiveDateTime::parse_from_str(t, "%Y-%m-%dT%H:%M")
            .map(|_| ())
            .map_err(|_| "at 格式应为 at:YYYY-MM-DDTHH:MM（如 at:2026-10-08T14:00）".to_string());
    }
    Err("无法识别的定时格式（支持 daily:/weekly:/monthly:/at:）".to_string())
}

/// at: 一次性任务是否已错过且从未执行（应放弃补执行，防重启后补跑过期任务）。
/// 首跑宽限（2×tick）内不算过期：运行中的调度器至多一个 tick 后扫到，此时
/// 仍是「刚到点」，照常首跑；超宽限仍未跑过（应用关闭期间到点，或开关关闭
/// 期间到点且后来恢复了开关）→ 清理。开关关闭期间判 Held 不清理——
/// classify_job 对 Delete 分支以 bot_on 为前提，恢复开关后才执行清理并通知。
pub(super) fn at_expired(
    sched: &str,
    sched_last: Option<i64>,
    now: chrono::DateTime<chrono::Local>,
) -> bool {
    let Some(at) = sched.strip_prefix("at:") else {
        return false;
    };
    if sched_last.is_some() {
        return false; // 执行过的不在此判断（由 occurrence_after 的 after 基准处理）
    }
    match chrono::NaiveDateTime::parse_from_str(at, "%Y-%m-%dT%H:%M")
        .ok()
        .and_then(resolve_local)
    {
        Some(occ) => now - occ > AT_FIRST_RUN_GRACE,
        None => true, // 解析失败按过期处理（放弃）
    }
}

/// sched_last（epoch ms）→ DateTime；None 视为远古（下一次触发立即生效）
pub(super) fn sched_last_dt(ms: Option<i64>) -> chrono::DateTime<chrono::Local> {
    match ms.and_then(chrono::DateTime::from_timestamp_millis) {
        Some(u) => u.with_timezone(&chrono::Local),
        // epoch 0 必然可解析，但防御风格下不用裸 unwrap
        None => chrono::DateTime::from_timestamp_millis(0)
            .unwrap_or(chrono::DateTime::UNIX_EPOCH)
            .with_timezone(&chrono::Local),
    }
}

/// recurring 补跑时效窗口：2h。
/// 关机/休眠/机器人开关关闭期间错过的到点，恢复时距到点超过 2h 一律不补跑。
pub(super) const CATCHUP_WINDOW: chrono::Duration = chrono::Duration::hours(2);

/// 调度扫描周期（秒），start_scheduler 的 interval 与 at: 首跑宽限共用同一常量防漂移
pub const SCHED_TICK_SECS: u64 = 30;

/// at: 一次性首跑宽限：2×tick。从未执行的 at: 到点超窗才判过期清理（at_expired）；
/// 窗口内视为「刚到点」，保留既有首跑语义——运行中的调度器至多一个 tick 后
/// 必扫到，宽限取 2 倍留余量。
/// 与提醒侧的一次性宽限（ONE_SHOT_GRACE 24h）**有意不同**：作业错过是「没跑成
/// 的事」（超窗补跑会与后续排期打架），提醒错过是「没听到那句话」（24h 内补上
/// 仍有价值）；SPEC 两处各自明文，不共用常量。
pub(super) const AT_FIRST_RUN_GRACE: chrono::Duration =
    chrono::Duration::seconds((SCHED_TICK_SECS * 2) as i64);

/// 到点判定（纯函数，可测）：
/// - Run：触发点已到且未超补跑窗口（或新任务首跑），正常执行；
/// - Missed：recurring 触发点已超 2h 窗口——不补跑，调用方消费掉该 occurrence
///   （sched_last 记为现在），防关机一周/开关关闭期间的到点在恢复瞬间全补跑；
/// - NotDue：未到点 / 无下次触发。
/// 边界：仅对跑过的任务（sched_last 有值）判 Missed——新任务（None）保持
/// 「下一次触发立即生效」的既有首跑语义；at: 一次性任务由 at_expired 放弃逻辑
/// 处理，不在此判 Missed。
#[derive(Debug, PartialEq, Eq)]
pub(super) enum DueVerdict {
    Run,
    Missed,
    NotDue,
}

pub(super) fn classify_due(
    sched: &str,
    sched_last: Option<i64>,
    now: chrono::DateTime<chrono::Local>,
) -> DueVerdict {
    match occurrence_after(sched, sched_last_dt(sched_last)) {
        Some(occ) if occ <= now => {
            if sched_last.is_some() && !sched.starts_with("at:") && now - occ > CATCHUP_WINDOW {
                DueVerdict::Missed
            } else {
                DueVerdict::Run
            }
        }
        _ => DueVerdict::NotDue,
    }
}

// 内容型定时作业（scheduled_jobs）
