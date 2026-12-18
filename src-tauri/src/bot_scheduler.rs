//! 定时任务调度器：
//!
//! 负责 ⏰ 到点自动执行内容型定时作业（每日/每周/每月/一次性 at:），与 bot_chat.rs 的
//! 用户交互流解耦：
//! - 解析 schedule 字符串（parse_hm / occurrence_after / at_expired / sched_last_dt）
//! - 防重入守卫（SchedGuard，Drop 自动清理，防止 panic 后任务卡死锁）
//! - 30s 扫描循环（start_scheduler），到点新建任务卡并交 run_task_in_chat
//!  （任务执行聊天化：每次执行新建会话、流式可见、可按会话 /stop、完成/失败发
//!   系统通知）；绕开 exec_steps 逐步确认（无人在场，直接整体执行）

mod app_job;
mod commands;
mod job_run;
mod schedule_time;

pub use commands::{
    __cmd__schedule_overview, __cmd__schedule_set_enabled, __cmd__scheduled_job_fire,
    __tauri_command_name_schedule_overview, __tauri_command_name_schedule_set_enabled,
    __tauri_command_name_scheduled_job_fire, schedule_overview, schedule_set_enabled,
    scheduled_job_fire, start_scheduler,
};
#[cfg(test)]
pub use commands::{JobEntry, ReminderEntry, ScheduleEntry};
pub use schedule_time::SCHED_TICK_SECS;

pub(crate) use schedule_time::{next_fire_at, occurrence_after, resolve_local, validate_schedule};

use job_run::{finalize_job_run, truncate_enq_err};

#[cfg(test)]
use commands::{preview_gate_hits, scheduled_plan_window};
#[cfg(test)]
use job_run::{classify_job, job_card_title_note, JobAction, JOB_TITLE_MAX};
#[cfg(test)]
use schedule_time::{
    at_expired, classify_due, next_occurrence, DueVerdict, SchedGuard, AT_FIRST_RUN_GRACE,
    CATCHUP_WINDOW,
};

// 测试：定时解析纯函数（occurrence_after / at_expired）

#[cfg(test)]
mod sched_tests;

/// `SchedGuard`（迁入 `AppState` 后）的守卫语义与实例隔离。
/// 这张表此前没有测试；本模块锁住「acquire 取注入实例 + Drop 清同一实例」这条设计，
/// 因为 Drop 里拿不到 `app`，全靠 acquire 时克隆的 Arc 句柄（写错就是守卫泄漏或误删）。
#[cfg(test)]
mod sched_guard_tests;

#[cfg(test)]
mod plan_window_tests;

#[cfg(test)]
mod preview_gate_tests;
