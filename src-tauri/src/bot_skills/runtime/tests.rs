//! 技能运行时的纯函数与集成测试。

use super::*;
use crate::bot_skills::test_run;

// ── skill_finish 零迁移审计门 ──

#[test]
fn skill_finish_no_transition_audits_only_when_reason_non_empty() {
    // 读写共享 bot.log，必须持测试串行锁（与 audit / bot::config 同名用例互斥）
    let _serial = crate::db::lock::lock_or_recover(
        &crate::audit::BOT_LOG_TEST_LOCK,
        "bot_skills::runtime::skill_runs",
    );
    let app = tauri::test::mock_app();
    let bot_log = crate::db::data_dir(app.handle()).join("bot.log");
    let read = || std::fs::read_to_string(&bot_log).unwrap_or_default();
    // 空注册表 + ok=true + reason 非空 → 记 no_transition
    let _ = std::fs::remove_file(&bot_log);
    skill_finish(app.handle(), true, "done", Some("sess-bt01c"));
    let c1 = read();
    assert!(
        c1.contains("skill_finish_no_transition"),
        "reason 非空零迁移应留痕: {c1}"
    );
    // 空 reason（清理性调用）→ 不记
    let _ = std::fs::remove_file(&bot_log);
    skill_finish(app.handle(), true, "", Some("sess-bt01c"));
    let c2 = read();
    assert!(
        !c2.contains("skill_finish_no_transition"),
        "空 reason 不应留痕: {c2}"
    );
    // ok=false + reason 非空 → 不记（合法 no-op 路径）
    let _ = std::fs::remove_file(&bot_log);
    skill_finish(app.handle(), false, "boom", Some("sess-bt01c"));
    let c3 = read();
    assert!(
        !c3.contains("skill_finish_no_transition"),
        "ok=false 不应留痕: {c3}"
    );
}

// ── 切技能语义 ──

/// 切技能：同会话的旧活动技能必须从表里摘掉——
/// 留在表里就是一条同会话的终态 run，活动快照可能取到它，
/// 主循环会把新技能当「已完成」直接收尾（技能一用就断）。
#[test]
fn take_over_switched_runs_drops_previous_skill_of_same_session() {
    let mut runs: std::collections::HashMap<String, SkillRun> = std::collections::HashMap::new();
    let mut old = test_run(8);
    old.name = "old-skill".into();
    old.state = SkillState::Running;
    old.step = 4;
    old.session_id = Some("sess-a".into());
    runs.insert(old.name.clone(), old);

    let mut other = test_run(8);
    other.name = "other-session-skill".into();
    other.state = SkillState::Running;
    other.session_id = Some("sess-b".into());
    runs.insert(other.name.clone(), other);

    let mut paused = test_run(8);
    paused.name = "paused-skill".into();
    paused.state = SkillState::Paused;
    paused.session_id = Some("sess-a".into());
    runs.insert(paused.name.clone(), paused);

    let mut switched = take_over_switched_runs(&mut runs, "new-skill", Some("sess-a"));
    // 摘取顺序随 HashMap 迭代序走 → 比对前排序，别让断言依赖顺序
    switched.sort();

    assert_eq!(
        switched,
        vec![
            ("old-skill".to_string(), 4),
            ("paused-skill".to_string(), 0)
        ],
        "同会话的活动技能（Running/Paused）都要摘掉"
    );
    assert!(!runs.contains_key("old-skill"), "切走的技能必须出表");
    assert!(!runs.contains_key("paused-skill"), "切走的技能必须出表");
    assert!(
        runs.contains_key("other-session-skill"),
        "别的会话的技能不受影响"
    );
}

// ── 状态机推进 ──

#[test]
fn advance_loaded_returns_no_active() {
    let run = test_run(8);
    // test_run 初始状态就是 Loaded
    assert_eq!(run.state, SkillState::Loaded);
    assert_eq!(advance_skill(&run, 1000), AdvanceAction::NoActive);
}

#[test]
fn advance_running_no_timeout_continues() {
    let mut run = test_run(8);
    run.state = SkillState::Running;
    // started_at_ms=1000, now=10s 后 11000，寿命上限 3600s → 仍可继续
    assert_eq!(advance_skill(&run, 11000), AdvanceAction::Continue);
}

#[test]
fn advance_running_just_before_lifetime_expires_continues() {
    let mut run = test_run(8);
    run.state = SkillState::Running;
    // 恰好到寿命上限（3600s）未超（strict > 才 Fail）
    let cap = crate::bot::constants::SKILL_MAX_LIFETIME_SECS as i64;
    assert_eq!(
        advance_skill(&run, 1000 + cap * 1000),
        AdvanceAction::Continue
    );
}

#[test]
fn advance_running_lifetime_expired_returns_fail() {
    let mut run = test_run(8);
    run.state = SkillState::Running;
    // 超过寿命上限 1 秒 → Fail（Paused 占位保护同口径）
    let cap = crate::bot::constants::SKILL_MAX_LIFETIME_SECS as i64;
    let action = advance_skill(&run, 1000 + (cap + 1) * 1000);
    match action {
        AdvanceAction::Fail(reason) => {
            assert!(
                reason.contains("寿命上限"),
                "reason 应含「寿命上限」: {reason}"
            );
            assert!(reason.contains("3600"), "reason 应含阈值 3600s: {reason}");
        }
        other => panic!("expected Fail, got {other:?}"),
    }
}

#[test]
fn advance_paused_returns_await_confirm() {
    let mut run = test_run(8);
    run.state = SkillState::Paused;
    assert_eq!(advance_skill(&run, 1000), AdvanceAction::AwaitConfirm);
}

#[test]
fn advance_completed_returns_finish() {
    let mut run = test_run(8);
    run.state = SkillState::Completed;
    assert_eq!(advance_skill(&run, 1000), AdvanceAction::Finish);
}

#[test]
fn advance_failed_returns_fail_with_end_reason() {
    let mut run = test_run(8);
    run.state = SkillState::Failed;
    run.end_reason = "超过最大步数上限（8 步）".into();
    assert_eq!(
        advance_skill(&run, 1000),
        AdvanceAction::Fail("超过最大步数上限（8 步）".into())
    );
}

#[test]
fn advance_terminated_returns_terminate_with_end_reason() {
    let mut run = test_run(8);
    run.state = SkillState::Terminated;
    run.end_reason = "用户拒绝确认".into();
    assert_eq!(
        advance_skill(&run, 1000),
        AdvanceAction::Terminate("用户拒绝确认".into())
    );
}

// ── DSL 调度器决策 ──

#[test]
fn advance_dsl_continue_returns_run() {
    let mut run = test_run(8);
    run.state = SkillState::Running;
    // Running 11s（未超 180s 上限）→ 正常执行
    assert!(matches!(advance_dsl(&run, 11000), DslAdvanceAction::Run));
}

#[test]
fn advance_dsl_no_active_loaded_returns_run() {
    // 防御性分支：生产上 Loaded 只是 SkillRun::new 的瞬时初态（start_skill 直接置
    // Running，见 runtime.rs start_skill 注释），advance_dsl 永远收不到 Loaded。
    // 本测试锁定兜底语义——万一收到 Loaded 也不阻断 step 执行（按 Run 处理）。
    let run = test_run(8);
    assert_eq!(run.state, SkillState::Loaded);
    assert!(matches!(advance_dsl(&run, 1000), DslAdvanceAction::Run));
}

#[test]
fn advance_dsl_paused_returns_await_user() {
    let mut run = test_run(8);
    run.state = SkillState::Paused;
    assert!(matches!(
        advance_dsl(&run, 1000),
        DslAdvanceAction::AwaitUser
    ));
}

#[test]
fn advance_dsl_completed_returns_finish() {
    let mut run = test_run(8);
    run.state = SkillState::Completed;
    assert!(matches!(advance_dsl(&run, 1000), DslAdvanceAction::Finish));
}

#[test]
fn advance_dsl_failed_returns_fail_with_rollback() {
    let mut run = test_run(8);
    run.state = SkillState::Failed;
    run.end_reason = "超过最大步数上限（8 步）".into();
    match advance_dsl(&run, 1000) {
        DslAdvanceAction::FailWithRollback(reason) => {
            assert_eq!(reason, "超过最大步数上限（8 步）");
        }
        other => panic!("expected FailWithRollback, got {other:?}"),
    }
}

#[test]
fn advance_dsl_terminated_returns_terminate_no_rollback() {
    let mut run = test_run(8);
    run.state = SkillState::Terminated;
    run.end_reason = "用户 /stop".into();
    match advance_dsl(&run, 1000) {
        DslAdvanceAction::Terminate(reason) => assert_eq!(reason, "用户 /stop"),
        other => panic!("expected Terminate, got {other:?}"),
    }
}

#[test]
fn advance_dsl_timeout_returns_fail_with_rollback() {
    // 端到端：Running + 启动后 61s（60s 上限）→ advance_skill 内部超时检测 → Fail
    // → advance_dsl 映射成 FailWithRollback（含 reason）
    let mut run = test_run(8);
    run.state = SkillState::Running;
    let cap = crate::bot::constants::SKILL_MAX_LIFETIME_SECS as i64;
    let action = advance_dsl(&run, 1000 + (cap + 1) * 1000);
    match action {
        DslAdvanceAction::FailWithRollback(reason) => {
            assert!(
                reason.contains("寿命上限"),
                "reason 应含「寿命上限」: {reason}"
            );
        }
        other => panic!("expected FailWithRollback, got {other:?}"),
    }
}

// ── 前置预审 ──

#[test]
fn preflight_rejects_disabled() {
    let m = SkillMeta {
        name: "x".into(),
        enabled: false,
        ..Default::default()
    };
    assert_eq!(preflight(&m).unwrap_err(), "技能「x」已被禁用");
}

/// use_skill 启动链路的接线顺序：先加载元数据 → 过 preflight（禁用即拒）
/// → 才登记运行实例；工具口把拒绝原因原样交回 denied。
#[test]
fn start_skill_gates_before_run_and_use_skill_returns_denied() {
    let src = include_str!("../runtime.rs");
    let start = src
        .split_once("pub fn start_skill(")
        .expect("start_skill 应存在")
        .1
        .split("\n}\n")
        .next()
        .expect("start_skill 应以顶格 } 收尾");
    let load = start
        .find("load_skill_meta(app, name)?")
        .expect("先载入技能元数据");
    let gate = start
        .find("preflight(&meta)?")
        .expect("启动前必须过 preflight 预审");
    let register = start.find("skill_runs(app)").expect("预审后才登记运行实例");
    assert!(
        load < gate && gate < register,
        "顺序必须是 载入 → 预审 → 登记：load={load} gate={gate} register={register}"
    );
    let use_skill = src
        .split_once("pub fn tool_use_skill(")
        .expect("tool_use_skill 应存在")
        .1
        .split("\nfn ")
        .next()
        .expect("函数体应有边界");
    assert!(
        use_skill.contains("start_skill(app, &name, params, session_id)"),
        "工具口必须经 start_skill 启动"
    );
    assert!(
        use_skill.contains("Err(e) => ToolResult::denied(e)"),
        "预审拒绝必须回 denied 并带原因"
    );
}

#[test]
fn preflight_rejects_blacklist_intent() {
    let mut m = SkillMeta {
        name: "x".into(),
        description: "批量删除所有任务".into(),
        ..Default::default()
    };
    assert!(preflight(&m).unwrap_err().contains("黑名单"));

    m.description = "全盘遍历文件".into();
    assert!(preflight(&m).is_err());
}

#[test]
fn preflight_passes_normal() {
    let m = SkillMeta {
        name: "ok".into(),
        description: "汇总今日任务并归档".into(),
        ..Default::default()
    };
    assert!(preflight(&m).is_ok());
}

// ── 步骤循环 / 熔断 ──

#[test]
fn step_check_counts_and_records_actions() {
    let mut r = test_run(8);
    r.state = SkillState::Running;
    // query_tasks 在 READONLY 豁免清单（ 后），只读不记入回滚清单
    assert!(step_check(&mut r, "query_tasks", "{}", 2000).is_ok());
    assert_eq!(r.step, 1);
    assert!(r.actions.is_empty()); // 只读不记
    assert!(step_check(&mut r, "create_task", "{\"title\":\"x\"}", 2000).is_ok());
    assert_eq!(r.actions.len(), 1); // 有副作用记入
    assert!(r.actions[0].starts_with("create_task"));
}

#[test]
fn step_check_fuses_on_max_steps() {
    let mut r = test_run(2);
    r.state = SkillState::Running;
    r.mode = "auto".into(); // 步数熔断仅 auto（interactive 见下一条用例）
    assert!(step_check(&mut r, "create_task", "{}", 2000).is_ok());
    assert!(step_check(&mut r, "edit_task", "{}", 2000).is_ok());
    let e = step_check(&mut r, "complete_task", "{}", 2000).unwrap_err();
    assert!(e.to_string().contains("超过最大步数上限"));
    assert_eq!(r.state, SkillState::Failed);
}

/// interactive 无步数闸（与 frontmatter 解析口径一致）：超过 max_steps 继续
/// 跑，计数照走、状态不变——正常收尾中的长流程不再被硬掐。
#[test]
fn step_check_interactive_has_no_step_fuse() {
    let mut r = test_run(2); // test_run 默认即 interactive
    r.state = SkillState::Running;
    for _ in 0..5 {
        assert!(step_check(&mut r, "list_tasks", "{}", 2000).is_ok());
        assert_eq!(r.state, SkillState::Running);
    }
    assert_eq!(r.step, 5); // 计数照走（出口报「共 N 步」的来源）
}

#[test]
fn step_check_fuses_on_timeout() {
    let mut r = test_run(8);
    r.state = SkillState::Running;
    // 已过寿命上限
    let cap = crate::bot::constants::SKILL_MAX_LIFETIME_SECS as i64;
    let e = step_check(&mut r, "list_tasks", "{}", 1000 + (cap + 1) * 1000).unwrap_err();
    assert!(e.to_string().contains("寿命上限"));
    assert_eq!(r.state, SkillState::Failed);
}

#[test]
fn step_check_rejects_when_paused() {
    let mut r = test_run(8);
    r.state = SkillState::Paused;
    assert!(step_check(&mut r, "list_tasks", "{}", 2000).is_err());
    assert_eq!(r.step, 0); // 暂停态不计数
}

#[test]
fn pause_state_resumable_flows() {
    // resumable=true：暂停后可恢复
    let mut r = test_run(8);
    r.state = SkillState::Running;
    r.resumable = true;
    pause_state(&mut r);
    assert_eq!(r.state, SkillState::Paused);
    assert!(!r.terminal_after_confirm);
    let now = r.started_at_ms;
    confirm_state(&mut r, true, now);
    assert_eq!(r.state, SkillState::Running); // 确认通过恢复
                                              // 再次暂停后拒绝
    pause_state(&mut r);
    let now = r.started_at_ms;
    confirm_state(&mut r, false, now);
    assert_eq!(r.state, SkillState::Terminated);
    assert_eq!(r.end_reason, "用户拒绝确认");
}

#[test]
fn pause_state_non_resumable_terminates_after_confirm() {
    // resumable=false：暂停即终止——确认通过后技能终止
    let mut r = test_run(8);
    r.state = SkillState::Running;
    r.resumable = false;
    pause_state(&mut r);
    assert_eq!(r.state, SkillState::Paused);
    assert!(r.terminal_after_confirm);
    let now = r.started_at_ms;
    confirm_state(&mut r, true, now);
    assert_eq!(r.state, SkillState::Terminated);
    assert!(r.end_reason.contains("resumable=false"));
}

#[test]
fn rollback_section_extracted() {
    let body = "# 文档\n## 步骤\n1. 干活\n## 回滚\n1. 撤销 A\n2. 恢复 B\n## 其他\n尾巴";
    let rb = rollback_section(body);
    assert!(rb.contains("撤销 A"));
    assert!(rb.contains("恢复 B"));
    assert!(!rb.contains("尾巴")); // 到下一个 ## 为止

    assert_eq!(rollback_section("没有回滚章节"), "");
}

// ── 确认窗与暂停的绑定 ──

/// 确认结果只作用于「由同一个确认窗暂停」的技能。
///
/// 回归背景：确认结果原先按「本会话里任意一条 Paused」匹配，别的确认窗
/// （哪怕同一会话、哪怕是例行的文件访问授权）的答案会顺手恢复或终止这条暂停。
#[test]
fn confirm_result_only_applies_to_matching_confirm_window() {
    // 读写共享 bot.log，必须持测试串行锁（与 audit / bot::config 同名用例互斥）
    let _serial = crate::db::lock::lock_or_recover(
        &crate::audit::BOT_LOG_TEST_LOCK,
        "bot_skills::runtime::skill_runs",
    );
    let app = tauri::test::mock_app();
    let mut paused = test_run(8);
    paused.name = "confirm-binding-skill".into();
    paused.state = SkillState::Paused;
    paused.resumable = true;
    paused.session_id = Some("sess-binding".into());
    paused.pending_confirm_id = Some("confirm-window-1".into());
    // 确认超时的裁决看 started_at_ms：test_run 的初值是假 epoch，
    // 按真实 now 起算才会走「未超时」分支
    paused.started_at_ms = crate::db::now_ms();
    let runs = super::skill_runs(app.handle());
    crate::db::lock::lock_or_recover(&runs, "bot_skills::runtime::skill_runs")
        .insert(paused.name.clone(), paused);

    // 别的确认窗的答案：不得动这条暂停
    skill_confirm_result(app.handle(), true, Some("sess-binding"), "confirm-window-2");
    let runs = super::skill_runs(app.handle());
    let state = crate::db::lock::lock_or_recover(&runs, "bot_skills::runtime::skill_runs")
        .get("confirm-binding-skill")
        .map(|r| r.state.clone());
    assert_eq!(
        state,
        Some(SkillState::Paused),
        "对不上的确认窗不得恢复/终止这条暂停"
    );

    // 本次暂停自己的确认窗：正常恢复
    skill_confirm_result(app.handle(), true, Some("sess-binding"), "confirm-window-1");
    let runs = super::skill_runs(app.handle());
    let state = crate::db::lock::lock_or_recover(&runs, "bot_skills::runtime::skill_runs")
        .get("confirm-binding-skill")
        .map(|r| r.state.clone());
    assert_eq!(
        state,
        Some(SkillState::Running),
        "同一个确认窗的答案应恢复技能"
    );
}

// ── 同名技能跨会话顶号拦截 ──

/// test_run 的起点是 1000ms；NOW 取起点后 10s（未超时口径内）。
const NOW: i64 = 11_000;

#[test]
fn skill_conflict_other_session_running_is_blocked() {
    let mut r = test_run(8);
    r.state = SkillState::Running;
    r.session_id = Some("s-a".into());
    assert!(skill_conflict_with_existing(Some(&r), Some("s-b"), NOW));
}

#[test]
fn skill_conflict_other_session_paused_is_blocked() {
    let mut r = test_run(8);
    r.state = SkillState::Paused;
    r.session_id = Some("s-a".into());
    assert!(skill_conflict_with_existing(Some(&r), Some("s-b"), NOW));
    // 一方无会话（后台任务）也算不同会话
    assert!(skill_conflict_with_existing(Some(&r), None, NOW));
}

#[test]
fn skill_conflict_same_session_restart_allowed() {
    // 同会话同名重启：保留原有覆盖语义，不拦截
    let mut r = test_run(8);
    r.state = SkillState::Running;
    r.session_id = Some("s-a".into());
    assert!(!skill_conflict_with_existing(Some(&r), Some("s-a"), NOW));
}

#[test]
fn skill_conflict_terminal_state_allowed() {
    // 终态（Completed/Failed/Terminated）不拦截，可重启
    for state in [
        SkillState::Completed,
        SkillState::Failed,
        SkillState::Terminated,
    ] {
        let mut r = test_run(8);
        r.state = state.clone();
        r.session_id = Some("s-a".into());
        assert!(
            !skill_conflict_with_existing(Some(&r), Some("s-b"), NOW),
            "终态 {state:?} 不应拦截"
        );
    }
}

#[test]
fn skill_conflict_no_existing_allowed() {
    assert!(!skill_conflict_with_existing(None, Some("s-b"), NOW));
    assert!(!skill_conflict_with_existing(None, None, NOW));
}

// ── 暂停（Paused）超时 ──

/// Paused 不是终态：不判过期它就一直占着同名技能，
/// 别的会话再也起不来（那个会话不回来就永久挡路）。
#[test]
fn skill_conflict_expired_pause_no_longer_blocks() {
    let mut r = test_run(8);
    r.state = SkillState::Paused;
    r.session_id = Some("s-a".into());
    // 过了寿命上限后不再算活动
    let expired_at =
        r.started_at_ms + (crate::bot::constants::SKILL_MAX_LIFETIME_SECS as i64 + 1) * 1000;
    assert!(!skill_conflict_with_existing(
        Some(&r),
        Some("s-b"),
        expired_at
    ));
    assert!(!skill_conflict_with_existing(Some(&r), None, expired_at));
}

/// 状态机：暂停等确认超过技能超时 → 判失败（不再无限等确认）。
#[test]
fn advance_skill_paused_fails_after_timeout() {
    let mut r = test_run(8);
    r.state = SkillState::Paused;
    let expired_at =
        r.started_at_ms + (crate::bot::constants::SKILL_MAX_LIFETIME_SECS as i64 + 1) * 1000;
    match advance_skill(&r, expired_at) {
        AdvanceAction::Fail(reason) => assert!(reason.contains("寿命上限"), "{reason}"),
        other => panic!("过期的暂停应判失败，实得 {other:?}"),
    }
}

/// 未超时的暂停仍等确认（不得提前判失败）。
#[test]
fn advance_skill_paused_within_timeout_awaits_confirm() {
    let mut r = test_run(8);
    r.state = SkillState::Paused;
    assert_eq!(
        advance_skill(&r, r.started_at_ms + 1000),
        AdvanceAction::AwaitConfirm
    );
}

/// 过了超时的暂停不再恢复：确认通过也不能让过期计划继续动手。
#[test]
fn confirm_state_expired_pause_fails_instead_of_resuming() {
    let mut r = test_run(8);
    r.state = SkillState::Paused;
    r.resumable = true;
    let expired_at =
        r.started_at_ms + (crate::bot::constants::SKILL_MAX_LIFETIME_SECS as i64 + 1) * 1000;
    confirm_state(&mut r, true, expired_at);
    assert_eq!(r.state, SkillState::Failed);
    assert!(r.end_reason.contains("寿命上限"), "{}", r.end_reason);
}

/// 清扫：过期的暂停被标成 Failed（终态），占位随之释放。
#[test]
fn sweep_expired_pauses_marks_failed_and_frees_slot() {
    let mut runs: std::collections::HashMap<String, SkillRun> = std::collections::HashMap::new();
    let mut paused = test_run(8);
    paused.state = SkillState::Paused;
    paused.session_id = Some("s-a".into());
    let mut running = test_run(8);
    running.state = SkillState::Running;
    running.session_id = Some("s-b".into());
    runs.insert("paused-skill".into(), paused);
    runs.insert("running-skill".into(), running);
    let expired_at = 1000 + (crate::bot::constants::SKILL_MAX_LIFETIME_SECS as i64 + 1) * 1000;
    let expired = sweep_expired_pauses(&mut runs, expired_at);
    // 两个 run 同一 started_at：Paused 与 Running（死会话残留）都过超时线
    assert_eq!(expired.len(), 2);
    assert!(expired.contains(&"paused-skill".to_string()));
    assert!(expired.contains(&"running-skill".to_string()));
    let swept = runs.get("paused-skill").unwrap();
    assert_eq!(swept.state, SkillState::Failed);
    assert!(swept.end_reason.contains("超时"), "{}", swept.end_reason);
    // 同一时刻的 Running（死会话残留）同样被扫——只扫 Paused 一半时，
    // 模型循环带 Err 退出的会话会永久占着同名技能
    let swept_running = runs.get("running-skill").unwrap();
    assert_eq!(swept_running.state, SkillState::Failed);
    assert!(
        swept_running.end_reason.contains("超时"),
        "{}",
        swept_running.end_reason
    );
    // 未超时的 Running 不受影响
    let mut fresh = test_run(8);
    fresh.state = SkillState::Running;
    runs.insert("fresh-skill".into(), fresh);
    let not_expired = sweep_expired_pauses(&mut runs, 1000 + 200 * 1000);
    assert!(not_expired.is_empty());
    assert_eq!(runs.get("fresh-skill").unwrap().state, SkillState::Running);
}

/// 冲突闸：超时的 Running（死会话残留）不再拦截同名技能启动
#[test]
fn conflict_gate_lets_timed_out_running_pass() {
    let mut r = test_run(8);
    r.state = SkillState::Running;
    r.session_id = Some("s-dead".into());
    let expired_at = 1000 + (crate::bot::constants::SKILL_MAX_LIFETIME_SECS as i64 + 1) * 1000;
    assert!(!skill_conflict_with_existing(
        Some(&r),
        Some("s-new"),
        expired_at
    ));
    // 未超时的 Running 照旧拦截
    assert!(skill_conflict_with_existing(
        Some(&r),
        Some("s-new"),
        1000 + 10 * 1000
    ));
}

// ── 技能预算软警告 ──

/// 软警告：预算充裕时不提醒，临近硬闸时提醒一次。
#[test]
fn budget_warning_fires_only_when_budget_nears_exhaustion() {
    let mut r = test_run(50);
    r.state = SkillState::Running;
    r.mode = "auto".into(); // 步数预算仅 auto 存在
                            // 刚起步：步数与墙钟都充裕
    assert!(skill_budget_warning(&r, 1000 + 10 * 1000).is_none());
    // 步数余量 ≤ 5 → 提醒
    r.step = 46;
    let w = skill_budget_warning(&r, 1000 + 10 * 1000).expect("步数快用完应提醒");
    assert!(w.contains("还剩 4 步"), "文案要带步数余量: {w}");
    assert!(w.contains("整理成最终回复"), "文案要指示模型收尾: {w}");
    // 步数充裕 → 不提醒（技能无墙钟，软警告只剩步数一轴）
    let mut r2 = test_run(50);
    r2.state = SkillState::Running;
    r2.mode = "auto".into();
    assert!(skill_budget_warning(&r2, 1000 + 10 * 1000).is_none());
}

/// interactive 无步数预算：软警告跟着硬闸一起不发——模型会照「立刻停止
/// 展开新步骤」收尾，等于把已撤的硬闸换个形式回来。
#[test]
fn budget_warning_skips_interactive_mode() {
    let mut r = test_run(2); // test_run 默认即 interactive
    r.state = SkillState::Running;
    r.step = 2; // 已过任何预算阈值
    assert!(skill_budget_warning(&r, 1000 + 1000).is_none());
}

/// 软警告只对运行中的技能发：暂停/终态不在这里刷屏。
#[test]
fn budget_warning_skips_non_running_states() {
    let mut r = test_run(50);
    r.state = SkillState::Paused;
    r.step = 49;
    assert!(skill_budget_warning(&r, 1000 + 1790 * 1000).is_none());
    let mut done = test_run(50);
    done.state = SkillState::Completed;
    done.step = 50;
    assert!(skill_budget_warning(&done, 1000 + 1790 * 1000).is_none());
}

/// 小预算技能不该在第一轮就收到「快用完了」：阈值按预算规模取比例。
#[test]
fn budget_warning_stays_quiet_for_small_budget() {
    let mut r = test_run(6);
    r.state = SkillState::Running;
    r.mode = "auto".into();
    // 刚起步：6 步 / 30 秒都还充裕
    assert!(skill_budget_warning(&r, 1000 + 1000).is_none());
    // 走到只剩 1 步才提醒
    r.step = 5;
    assert!(skill_budget_warning(&r, 1000 + 1000).is_some());
}

// ── 技能文档头 ──

/// 「最多 N 步」只对 auto 印出（步数闸/软警告仅 auto）；interactive 不给
/// 模型教一个不存在的限制——否则它会在第 N 步前自掐（deepseek-web 实测）。
#[test]
fn skill_doc_hint_shows_step_budget_only_for_auto() {
    let interactive = SkillMeta {
        name: "doc-hint".into(),
        mode: "interactive".into(),
        max_steps: 12,
        ..Default::default()
    };
    let hint = skill_doc_hint(&interactive);
    assert!(
        !hint.contains("最多"),
        "interactive 文档头不得印步数预算: {hint}"
    );
    assert!(
        hint.contains("运行模式 interactive · 回滚"),
        "去掉步数段后格式仍是一段式: {hint}"
    );

    let auto = SkillMeta {
        mode: "auto".into(),
        ..interactive
    };
    let hint = skill_doc_hint(&auto);
    assert!(
        hint.contains("最多 12 步"),
        "auto 文档头要印步数预算: {hint}"
    );
}

// ── 技能出口兜底正文 ──

/// 模型说过话就用它，没说话才兜底。
#[test]
fn exit_body_keeps_streamed_text_when_present() {
    let out = skill_exit_body(
        "PPT 已生成",
        SkillExitKind::Completed,
        "ppt-generator",
        "",
        12,
        &[],
    );
    assert_eq!(out, "PPT 已生成");
}

/// 空回复兜底：说清楚发生了什么 + 已产出什么。
#[test]
fn exit_body_falls_back_when_model_spoke_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let ppt = dir.path().join("产品介绍.pptx");
    std::fs::write(&ppt, b"pptx").unwrap();
    let missing = dir.path().join("已删除.pptx");
    let out = skill_exit_body(
        "",
        SkillExitKind::Failed,
        "ppt-generator",
        "超时（超过 1800 秒）",
        21,
        &[
            ppt.to_string_lossy().into_owned(),
            missing.to_string_lossy().into_owned(),
        ],
    );
    assert!(out.contains("ppt-generator"), "要点名技能: {out}");
    assert!(
        out.contains("超时（超过 1800 秒）"),
        "要点明中断原因: {out}"
    );
    assert!(out.contains("产品介绍.pptx"), "要列出已产出文件: {out}");
    assert!(!out.contains("已删除.pptx"), "磁盘上没的文件不该列: {out}");
}

/// 技能正常完成但模型没说话：也要有一句可读正文。
#[test]
fn exit_body_fallback_for_completed_skill() {
    let out = skill_exit_body("", SkillExitKind::Completed, "ppt-generator", "", 30, &[]);
    assert!(out.contains("已完成"), "完成出口也要有正文: {out}");
    assert!(out.contains("30 步"), "要带步数: {out}");
}

/// 终止出口（用户叫停）与失败出口要分得开。
#[test]
fn exit_body_distinguishes_terminated_from_failed() {
    let failed = skill_exit_body("", SkillExitKind::Failed, "s", "超时", 3, &[]);
    let terminated = skill_exit_body("", SkillExitKind::Terminated, "s", "用户拒绝", 3, &[]);
    assert!(failed.contains("执行中断"), "失败出口文案: {failed}");
    assert!(terminated.contains("已终止"), "终止出口文案: {terminated}");
}

// ── 失败语义：interactive 不因一次工具失败判死 ──

/// 插入一个 Running 技能（测试用）：mode 决定失败语义（auto = 一步失败即判死）。
fn insert_running_skill<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    name: &str,
    session_id: &str,
    mode: &str,
) {
    let mut run = test_run(50);
    run.name = name.into();
    run.state = SkillState::Running;
    run.session_id = Some(session_id.into());
    run.mode = mode.into();
    let registry = crate::app_state::skill_runs(app);
    let mut g = crate::db::lock::lock_or_recover(&registry, "bot_skills::runtime::skill_runs");
    g.insert(name.into(), run);
}

/// 读技能当前状态（测试用）。
fn run_state<R: tauri::Runtime>(app: &tauri::AppHandle<R>, name: &str) -> SkillState {
    let registry = crate::app_state::skill_runs(app);
    let g = crate::db::lock::lock_or_recover(&registry, "bot_skills::runtime::skill_runs");
    g.get(name)
        .map(|r| r.state.clone())
        .expect("技能 run 应存在")
}

/// 判死决策（纯函数）：auto 一步失败即判死，interactive 连续到阈值才判死。
#[test]
fn fail_decision_splits_auto_and_interactive() {
    assert!(
        should_fail_skill_on_step_error("auto", 1),
        "auto 必须一步判死"
    );
    assert!(!should_fail_skill_on_step_error("interactive", 1));
    assert!(!should_fail_skill_on_step_error("interactive", 2));
    assert!(should_fail_skill_on_step_error("interactive", 3));
}

/// interactive 技能：一次工具失败不判死，模型还有机会换策略。
///
/// 回归锁：判死 → advance_skill 返回 Fail → 主循环 return 整个回合 →
/// 用户只看到「技能中断，不能继续」（实测：模型一次参数用错就搭上整轮）。
#[test]
fn interactive_skill_survives_single_tool_failure() {
    // 读/删共享 bot.log，与 audit / config 同锁互斥
    let _serial = crate::db::lock::lock_or_recover(
        &crate::audit::BOT_LOG_TEST_LOCK,
        "bot_skills::runtime::skill_runs",
    );
    let app = tauri::test::mock_app();
    let bot_log = crate::db::data_dir(app.handle()).join("bot.log");
    let _ = std::fs::remove_file(&bot_log);
    let read_log = || std::fs::read_to_string(&bot_log).unwrap_or_default();
    let sid = "sess-int-fail";
    let name = "test-interactive-fail";
    insert_running_skill(app.handle(), name, sid, "interactive");
    // 一次参数闸拒绝（模型把文件当目录传）→ 不判死
    skill_on_step_post(
        app.handle(),
        "grep_files",
        "…不是目录",
        1,
        crate::bot::registry::ToolStatus::Denied,
        Some(sid),
    );
    assert_eq!(
        run_state(app.handle(), name),
        SkillState::Running,
        "一次失败不该判死——模型还能换个工具继续"
    );
    let first_fail = read_log();
    assert!(
        first_fail.contains("skill_step_fail") && first_fail.contains("暂不判死"),
        "未到阈值时审计要写「暂不判死」措辞：{first_fail}"
    );
    // 成功一次 → 连续失败计数清零
    skill_on_step_post(
        app.handle(),
        "read_text_file",
        "ok",
        1,
        crate::bot::registry::ToolStatus::Ok,
        Some(sid),
    );
    assert_eq!(run_state(app.handle(), name), SkillState::Running);
    // 清零后再失败两次仍不判死
    for _ in 0..2 {
        skill_on_step_post(
            app.handle(),
            "grep_files",
            "…不是目录",
            1,
            crate::bot::registry::ToolStatus::Denied,
            Some(sid),
        );
    }
    assert_eq!(run_state(app.handle(), name), SkillState::Running);
    // 第三次连续失败 → 判死（兜底：模型一直不换策略就别耗着）
    skill_on_step_post(
        app.handle(),
        "grep_files",
        "…不是目录",
        1,
        crate::bot::registry::ToolStatus::Denied,
        Some(sid),
    );
    assert_eq!(
        run_state(app.handle(), name),
        SkillState::Failed,
        "连续失败到阈值必须判死"
    );
    let killed = read_log();
    assert!(
        killed.contains("连续失败 3 次，判死"),
        "判死时审计要写「判死」措辞：{killed}"
    );
}

/// skill.start 审计载荷的 max_steps 必须是生效值：auto 报钳后步数，
/// interactive 无步数闸报「不限」。
#[test]
fn skill_start_audit_max_steps_reports_effective_value() {
    let parse_meta = crate::bot_skills::parse::parse_meta;
    let clamped = parse_meta(
        "---\nname: a\ndescription: d\nmode: auto\nmax_steps: 9999\n---\n正文",
        "",
    );
    assert_eq!(
        clamped.max_steps,
        crate::bot::constants::SKILL_MAX_STEPS_LIMIT
    );
    assert_eq!(audit_max_steps_value(&clamped), "200");
    let small = parse_meta(
        "---\nname: b\ndescription: d\nmode: auto\nmax_steps: 3\n---\n正文",
        "",
    );
    assert_eq!(audit_max_steps_value(&small), "3");
    let interactive = parse_meta(
        "---\nname: c\ndescription: d\nmode: interactive\nmax_steps: 2\n---\n正文",
        "",
    );
    assert_eq!(audit_max_steps_value(&interactive), "不限");
    let src = include_str!("../runtime.rs");
    let start = src
        .split_once("pub fn start_skill(")
        .expect("start_skill 应存在")
        .1
        .split("\n}\n")
        .next()
        .expect("start_skill 应以顶格 } 收尾");
    assert!(
        start.contains("\"max_steps\" => audit_max_steps_value(&meta)"),
        "skill.start 审计的 max_steps 必须走生效值助手"
    );
}

/// auto（DSL 调度器）技能：一步失败即判死——调度器靠这个感知失败并跑回滚。
#[test]
fn auto_skill_dies_on_first_tool_failure() {
    let app = tauri::test::mock_app();
    let sid = "sess-auto-fail";
    let name = "test-auto-fail";
    insert_running_skill(app.handle(), name, sid, "auto");
    skill_on_step_post(
        app.handle(),
        "create_task",
        "失败：标题为空",
        1,
        crate::bot::registry::ToolStatus::Error,
        Some(sid),
    );
    assert_eq!(
        run_state(app.handle(), name),
        SkillState::Failed,
        "auto 模式必须一步判死，否则 DSL 回滚静默失效"
    );
}

/// 出口自钳：不超限原样返回；超限时输出（含披露行）不超 cap，且披露行在场。
/// use_skill 工具出口与 system 槽位（SkillBody）共用同一函数，两路径同值同形态。
#[test]
fn clip_document_body_respects_cap_and_disclosure() {
    let disclosure = "…（技能文档超过 131072 字节，中段已裁——用 references 按需读取）…";
    let short = "中".repeat(1000);
    assert!(
        clip_document_body(&short, disclosure).is_none(),
        "不超限不裁"
    );
    let long = "x".repeat(crate::bot::constants::TOOL_OUTPUT_BYTES + 1000);
    let out = clip_document_body(&long, disclosure).expect("超限必裁");
    assert!(
        out.len() <= crate::bot::constants::TOOL_OUTPUT_BYTES,
        "输出（含披露行）不得超 cap：实际 {}",
        out.len()
    );
    assert!(out.contains(disclosure), "披露行必须在场");
}

/// 步数软警告阈值（ACC-T-07 判据 9/10）：按总步数比例算，再钳到上下界。
/// 阈值算错会让模型收尾提醒早不来或永远不来，两头都坏。
#[test]
fn skill_budget_warn_limits_scale_and_clamp() {
    let (lo, hi) = crate::bot::constants::SKILL_BUDGET_WARN_STEPS_CLAMP;
    // 10 步 → 10/10 = 1（等于下界）
    assert_eq!(skill_budget_warn_limits(10), 1);
    // 50 步 → 5（等于上界）
    assert_eq!(skill_budget_warn_limits(50), hi);
    // 100 步 → 10 → 被上界钳回 5
    assert_eq!(skill_budget_warn_limits(100), hi);
    // 极小步数 → 0 → 被下界钳回 1（不能是 0：0 意味着永远不提醒）
    assert_eq!(skill_budget_warn_limits(1), lo);
    assert!(lo >= 1, "下界至少 1——0 意味着永远不提醒");
}

/// use_skill 出口必须做**字节口径自钳**（V255 的防线）：
/// MAX_SKILL_BODY 是字符口径（51200 字符），中文正文可达 ~150KB 字节，
/// per-tool 预算（全局 cap 128KB）兜不住——漏斗五五节选会丢中段
/// （「工作流程」整节丢，文档类例外要防的正是这个）。
///
/// 接线守卫要断言**顺序**：钳制必须在结果出门（ToolResult::ok）之前，
/// 否则等于没钳。
#[test]
fn use_skill_output_is_byte_clamped_before_returning() {
    let src = include_str!("../runtime.rs");
    let body = src
        .split_once("pub fn tool_use_skill(")
        .expect("tool_use_skill 应存在")
        .1
        .split_once(
            "
fn ",
        )
        .expect("函数体应有边界")
        .0;
    let clamp_at = body
        .find("clip_document_body(")
        .expect("use_skill 出口必须调 clip_document_body（字节口径自钳）");
    let ret_at = body
        .find("ToolResult::ok(")
        .expect("use_skill 应有成功返回");
    assert!(
        clamp_at < ret_at,
        "字节自钳必须在结果出门之前（否则等于没钳）：clamp={clamp_at} return={ret_at}"
    );
}
