//! 语音会话/免提/本地停止词的独立测试子模块。

use super::*;

fn mock_app() -> (
    tauri::App<tauri::test::MockRuntime>,
    AppHandle<tauri::test::MockRuntime>,
) {
    let app = tauri::test::mock_app();
    let handle = app.handle().clone();
    (app, handle)
}

fn read_bot_log(handle: &AppHandle<tauri::test::MockRuntime>) -> String {
    std::fs::read_to_string(crate::db::data_dir(handle).join("bot.log")).unwrap_or_default()
}

#[test]
fn constants_and_stop_reasons_match_the_contract() {
    assert_eq!(HANDSFREE_IDLE_TIMEOUT, Duration::from_secs(30));
    assert_eq!(PENDING_WAIT, Duration::from_secs(10));
    assert_eq!(StopReason::User.as_str(), "user");
    assert_eq!(StopReason::Hotkey.as_str(), "hotkey");
    assert_eq!(StopReason::IdleTimeout.as_str(), "idle_timeout");
    assert_eq!(StopReason::Disabled.as_str(), "disabled");
    assert_eq!(StopReason::Error.as_str(), "error");
    assert_eq!(StopReason::Exit.as_str(), "exit");
}

#[test]
fn event_payloads_serialize_camel_case() {
    let base = serde_json::to_string(&VcSessionEvent {
        active: true,
        hands_free: true,
        notice: None,
    })
    .expect("序列化");
    assert_eq!(base, r#"{"active":true,"handsFree":true}"#);
    let with_notice = serde_json::to_string(&VcSessionEvent {
        active: true,
        hands_free: true,
        notice: Some(TRUNCATE_NOTICE.into()),
    })
    .expect("序列化");
    assert!(with_notice.contains("单句已达 30 秒上限"));
    let barge = serde_json::to_string(&VcBargeIn {
        interrupted_turn_id: "t-1".into(),
        utterance_id: "u-1".into(),
    })
    .expect("序列化");
    assert_eq!(barge, r#"{"interruptedTurnId":"t-1","utteranceId":"u-1"}"#);
    let snap = VcSessionSnapshot::from_phase(&VcPhase::Idle, true);
    assert_eq!(
        serde_json::to_string(&snap).expect("序列化"),
        r#"{"phase":"idle","handsFree":true}"#
    );
    let err = VcSessionSnapshot::from_phase(
        &VcPhase::Error {
            code: "turn_pending".into(),
            message: "上一轮还在停止中".into(),
        },
        true,
    );
    let err_json = serde_json::to_string(&err).expect("序列化");
    assert!(err_json.contains(r#""phase":"error""#));
    assert!(err_json.contains(r#""code":"turn_pending""#));
    assert!(err_json.contains(r#""handsFree":true"#));
}

#[test]
fn idle_due_respects_timeout_and_busy_state() {
    let t0 = Instant::now();
    assert!(!idle_due(t0, t0, Duration::from_secs(30), false));
    assert!(!idle_due(
        t0 + Duration::from_millis(29_999),
        t0,
        Duration::from_secs(30),
        false
    ));
    assert!(idle_due(
        t0 + Duration::from_secs(30),
        t0,
        Duration::from_secs(30),
        false
    ));
    assert!(
        !idle_due(
            t0 + Duration::from_secs(60),
            t0,
            Duration::from_secs(30),
            true
        ),
        "有在途回合/识别/待发句时不得按静置退出"
    );
}

#[test]
fn activate_resets_state_and_stop_is_idempotent() {
    let _tracker = super::super::tracker_test_lock();
    let (_app, handle) = mock_app();
    let mut st = lock_state();
    let (gen, _rx) = st.activate(Instant::now());
    assert!(st.is_active());
    st.pending = Some(PendingTranscript {
        id: 99,
        text: "旧".into(),
        utterance_id: "u-old".into(),
    });
    drop(st);
    assert!(
        stop_with_phase(&handle, StopReason::User, VcPhase::Idle).expect("停止应成功"),
        "首次停止应生效"
    );
    assert!(!is_active());
    let before = read_bot_log(&handle).matches("vc.handsfree_stop").count();
    assert!(
        !stop_with_phase(&handle, StopReason::User, VcPhase::Idle).expect("幂等停止"),
        "重复停止不得再次生效"
    );
    assert_eq!(
        read_bot_log(&handle).matches("vc.handsfree_stop").count(),
        before,
        "幂等停止不得重复写审计"
    );
    let mut st = lock_state();
    let (gen2, _rx2) = st.activate(Instant::now());
    assert!(gen2 > gen);
    assert!(st.pending.is_none());
    drop(st);
    let _ = stop_with_phase(&handle, StopReason::User, VcPhase::Idle);
}

#[test]
fn watchdog_idle_timeout_stops_session_and_closes_mic() {
    let _tracker = super::super::tracker_test_lock();
    let (_app, handle) = mock_app();
    let (generation, rx) = {
        let mut st = lock_state();
        st.activate(Instant::now())
    };
    let app_for_wd = handle.clone();
    let wd = std::thread::spawn(move || {
        watchdog_loop_with(
            app_for_wd,
            generation,
            rx,
            Duration::from_millis(80),
            Duration::from_millis(10),
            None,
        );
    });
    let deadline = Instant::now() + Duration::from_secs(2);
    while is_active() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    wd.join().expect("看门狗应退出");
    assert!(!is_active(), "静置到期必须自动停止免提并关麦");
    let log = read_bot_log(&handle);
    assert!(
        log.contains("vc.handsfree_stop") && log.contains("idle_timeout"),
        "静置退出必须写审计 reason=idle_timeout：{log}"
    );
}

#[test]
fn pending_transcript_latest_wins_and_flushes_after_old_turn_clears() {
    let _tracker = super::super::tracker_test_lock();
    let (_app, handle) = mock_app();
    let (generation, epoch) = {
        let mut st = lock_state();
        let (generation, rx) = st.activate(Instant::now());
        drop(rx);
        let epoch = st.cancel_epoch;
        (generation, epoch)
    };
    super::super::track_turn_for_test("old-turn", Some("s-old"));
    dispatch_transcript_with_wait(
        &handle,
        generation,
        epoch,
        "u-a".into(),
        "第一条".into(),
        Duration::from_millis(200),
    );
    {
        let st = lock_state();
        assert_eq!(st.pending.as_ref().map(|p| p.text.as_str()), Some("第一条"));
    }
    dispatch_transcript_with_wait(
        &handle,
        generation,
        epoch,
        "u-b".into(),
        "第二条".into(),
        Duration::from_millis(500),
    );
    {
        let st = lock_state();
        assert_eq!(
            st.pending.as_ref().map(|p| p.text.as_str()),
            Some("第二条"),
            "待发槽 latest-wins：后到的新句替换旧句"
        );
    }
    let log = read_bot_log(&handle);
    assert!(
        log.contains("vc.barge_in_dropped") && log.contains("superseded"),
        "被新句替换的待发句必须审计 superseded：{log}"
    );
    super::super::discard_tracked_turn(&handle, "old-turn");
    let deadline = Instant::now() + Duration::from_secs(2);
    let mut flushed = false;
    while Instant::now() < deadline {
        let snapshot = super::super::turn_snapshot();
        if snapshot
            .as_ref()
            .is_some_and(|t| t.turn_id != "old-turn" && t.session_id.is_none())
        {
            flushed = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(
        flushed,
        "旧轮清空后待发句必须自动创建新 turn 并发 vc-transcript-ready"
    );
    let new_turn = super::super::turn_snapshot().map(|t| t.turn_id);
    if let Some(tid) = new_turn {
        super::super::discard_tracked_turn(&handle, &tid);
    }
    let _ = stop_with_phase(&handle, StopReason::User, VcPhase::Idle);
}

#[test]
fn pending_transcript_times_out_and_audits_dropped_timeout() {
    let _tracker = super::super::tracker_test_lock();
    let (_app, handle) = mock_app();
    let (generation, epoch) = {
        let mut st = lock_state();
        let (generation, rx) = st.activate(Instant::now());
        drop(rx);
        let epoch = st.cancel_epoch;
        (generation, epoch)
    };
    super::super::track_turn_for_test("stuck-old", Some("s-stuck"));
    let app2 = handle.clone();
    std::thread::spawn(move || {
        dispatch_transcript_with_wait(
            &app2,
            generation,
            epoch,
            "u-wait".into(),
            "等不到".into(),
            Duration::from_millis(120),
        );
    });
    let deadline = Instant::now() + Duration::from_secs(2);
    let mut timed_out = false;
    while Instant::now() < deadline {
        if read_bot_log(&handle).contains("timeout") {
            timed_out = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(
        timed_out,
        "等待旧轮超时必须审计 vc.barge_in_dropped reason=timeout"
    );
    let log = read_bot_log(&handle);
    assert!(log.contains("vc.barge_in_dropped"));
    {
        let st = lock_state();
        assert!(st.pending.is_none(), "超时后待发句必须丢弃");
    }
    super::super::discard_tracked_turn(&handle, "stuck-old");
    let _ = stop_with_phase(&handle, StopReason::User, VcPhase::Idle);
}

#[test]
fn barge_in_stops_bound_turn_and_marks_unbound_stop_when_bound() {
    use tauri::Manager;
    let _tracker = super::super::tracker_test_lock();
    let (_app, handle) = mock_app();
    handle.manage(crate::app_state::AppState::default());
    {
        let (_, rx) = lock_state().activate(Instant::now());
        drop(rx);
    }
    // 已绑定回合：开口打断立即走 bot_stop_for_voice 并留审计
    super::super::track_turn_for_test("bound-turn", Some("s-barge"));
    on_barge_in(handle.clone(), "u-barge");
    let log = read_bot_log(&handle);
    assert!(
        log.contains("vc.barge_in"),
        "开口打断必须审计 vc.barge_in：{log}"
    );
    {
        let map = crate::app_state::pending_stops(&handle);
        let m = map.lock().unwrap_or_else(|e| e.into_inner());
        assert!(
            m.contains_key("s-barge"),
            "已绑定回合被打断必须走语音停止路径（守卫未建时暂存待消费停止）"
        );
    }
    super::super::discard_tracked_turn(&handle, "bound-turn");
    // 未绑定回合：标记 stop_when_bound，绑定时即刻停止
    super::super::track_turn_for_test("unbound-turn", None);
    on_barge_in(handle.clone(), "u-barge-2");
    assert_eq!(
        super::super::turn_snapshot().and_then(|t| t.session_id),
        None,
        "未绑定回合被打断时保持未绑定并记录绑定即停"
    );
    super::super::bind_tracked_turn(&handle, "unbound-turn", "s-late");
    {
        let map = crate::app_state::pending_stops(&handle);
        let m = map.lock().unwrap_or_else(|e| e.into_inner());
        assert!(
            m.contains_key("s-late"),
            "stop_when_bound 回合一旦绑定必须立刻停止"
        );
    }
    super::super::discard_tracked_turn(&handle, "unbound-turn");
    let _ = stop_with_phase(&handle, StopReason::User, VcPhase::Idle);
}

#[test]
fn twenty_start_stop_cycles_leave_no_session_active() {
    let _tracker = super::super::tracker_test_lock();
    let (_app, handle) = mock_app();
    for _ in 0..20 {
        let (generation, rx) = {
            let mut st = lock_state();
            st.activate(Instant::now())
        };
        let app2 = handle.clone();
        let wd = std::thread::spawn(move || {
            watchdog_loop_with(
                app2,
                generation,
                rx,
                Duration::from_secs(30),
                Duration::from_millis(5),
                None,
            );
        });
        let mut st = lock_state();
        st.attach_watchdog(generation, wd);
        drop(st);
        assert!(
            stop_with_phase(&handle, StopReason::User, VcPhase::Idle).expect("停止"),
            "每轮都应停止生效"
        );
        assert!(!is_active());
    }
}

#[test]
fn stop_word_only_intercepts_bound_turn_with_exact_whitelist() {
    use tauri::Manager;
    let _tracker = super::super::tracker_test_lock();
    let (_app, handle) = mock_app();
    handle.manage(crate::app_state::AppState::default());
    let base = read_bot_log(&handle).matches("vc.stop_word").count();
    assert!(
        !try_local_stop_word(&handle, None, "停"),
        "没有在途已绑定回合时不得拦截停止词"
    );
    assert_eq!(
        read_bot_log(&handle).matches("vc.stop_word").count(),
        base,
        "未拦截不得写 vc.stop_word 审计"
    );
    super::super::track_turn_for_test("stop-turn", Some("s-stop"));
    assert!(
        !try_local_stop_word(&handle, None, "取消订阅"),
        "含停止词的非整句不得拦截"
    );
    assert!(
        !try_local_stop_word(&handle, None, "停下这个视频"),
        "含停止词的非整句不得拦截"
    );
    assert_eq!(
        read_bot_log(&handle).matches("vc.stop_word").count(),
        base,
        "非整句不得写 vc.stop_word 审计"
    );
    assert!(
        try_local_stop_word(&handle, None, "  停下！ "),
        "整句精确命中白名单且在途已绑定时必须拦截"
    );
    let log = read_bot_log(&handle);
    assert!(
        log.contains("vc.stop_word") && log.contains("s-stop") && log.contains("stop-turn"),
        "本地停止词必须审计 vc.stop_word（不含转录文本）：{log}"
    );
    {
        let map = crate::app_state::pending_stops(&handle);
        assert!(
            map.lock()
                .unwrap_or_else(|e| e.into_inner())
                .contains_key("s-stop"),
            "本地停止词必须走语音停止路径"
        );
    }
    assert_eq!(
        super::super::turn_snapshot().map(|t| t.turn_id),
        Some("stop-turn".into()),
        "本地停止词不得创建新 turnId 覆盖在途回合"
    );
    super::super::discard_tracked_turn(&handle, "stop-turn");
}

/// 回归（VC-21）：免提开口打断已先停旧轮并清空绑定，迟到的停止词终稿仍须按
/// 停止词语境拦截——审计归因旧回合，不新建回合、不派发给模型。
#[test]
fn barge_in_stop_word_is_intercepted_after_old_turn_clears() {
    use tauri::Manager;
    let _tracker = super::super::tracker_test_lock();
    let (_app, handle) = mock_app();
    handle.manage(crate::app_state::AppState::default());
    let (generation, cancel_epoch) = {
        let mut st = lock_state();
        let (generation, rx) = st.activate(Instant::now());
        drop(rx);
        (generation, st.cancel_epoch)
    };
    super::super::track_turn_for_test("old-turn", Some("s-old"));
    on_barge_in(handle.clone(), "u-barge-stop");
    // 实机时序：开口打断先停旧轮，ASR 终稿约 1s 后才到，此时旧轮已收口解绑
    super::super::discard_tracked_turn(&handle, "old-turn");
    assert!(
        super::super::turn_snapshot().is_none(),
        "旧轮收口后不应还占用在途回合"
    );
    let before = read_bot_log(&handle).matches("vc.stop_word").count();
    complete_final(
        &handle,
        generation,
        cancel_epoch,
        "u-barge-stop".into(),
        Ok("停".into()),
    );
    let log = read_bot_log(&handle);
    assert_eq!(
        log.matches("vc.stop_word").count(),
        before + 1,
        "停止词必须拦截并审计一次：{log}"
    );
    assert!(
        log.contains("vc.stop_word | session=s-old | turn=old-turn"),
        "迟到停止词须归因到被打断的旧回合：{log}"
    );
    assert!(
        super::super::turn_snapshot().is_none(),
        "停止词不得新建回合（不落行、不调模型）"
    );
    assert!(
        !try_local_stop_word(&handle, Some("u-other"), "停"),
        "停止词语境已消费且无在途回合时不再拦截"
    );
    let _ = stop_with_phase(&handle, StopReason::User, VcPhase::Idle);
}

/// 回归（VC-21 对照）：开口打断后说的不是停止词，仍按正常新指令派发新回合。
#[test]
fn barge_in_non_stop_phrase_dispatches_as_new_turn() {
    use tauri::Manager;
    let _tracker = super::super::tracker_test_lock();
    let (_app, handle) = mock_app();
    handle.manage(crate::app_state::AppState::default());
    let (generation, cancel_epoch) = {
        let mut st = lock_state();
        let (generation, rx) = st.activate(Instant::now());
        drop(rx);
        (generation, st.cancel_epoch)
    };
    super::super::track_turn_for_test("old-turn-new", Some("s-old-new"));
    on_barge_in(handle.clone(), "u-barge-new");
    super::super::discard_tracked_turn(&handle, "old-turn-new");
    let before = read_bot_log(&handle).matches("vc.stop_word").count();
    complete_final(
        &handle,
        generation,
        cancel_epoch,
        "u-barge-new".into(),
        Ok("现在几点了".into()),
    );
    let log = read_bot_log(&handle);
    assert_eq!(
        log.matches("vc.stop_word").count(),
        before,
        "非停止词句不得拦截：{log}"
    );
    assert!(
        super::super::turn_snapshot().is_some(),
        "非停止词句必须作为新回合派发"
    );
    if let Some(tid) = super::super::turn_snapshot().map(|t| t.turn_id) {
        super::super::discard_tracked_turn(&handle, &tid);
    }
    let _ = stop_with_phase(&handle, StopReason::User, VcPhase::Idle);
}

/// 待答提问下免提开口先不打断；终稿命中选项 → 提交且旧轮继续、不建新回合
#[test]
fn handsfree_barge_in_defers_to_pending_ask_and_answer_keeps_turn() {
    use tauri::Manager;
    let _tracker = super::super::tracker_test_lock();
    let (_app, handle) = mock_app();
    handle.manage(crate::app_state::AppState::default());
    let sid = "hf-ask-answer";
    let old_turn = "hf-ask-answer-turn";
    let (generation, cancel_epoch) = {
        let mut st = lock_state();
        let (generation, rx) = st.activate(Instant::now());
        drop(rx);
        (generation, st.cancel_epoch)
    };
    super::super::track_turn_for_test(old_turn, Some(sid));
    let fence = super::super::VoiceTurnFence::bind(old_turn, sid);
    let qid = format!("elicit:{}", uuid::Uuid::new_v4().simple());
    let prefix: String = qid
        .rsplit_once(':')
        .map(|(_, tail)| tail)
        .unwrap_or(&qid)
        .chars()
        .take(8)
        .collect();
    let guard = crate::voice::ask::register(
        sid,
        &qid,
        crate::voice::ask::VoiceAskSource::Elicit,
        &["允许".to_string(), "不允许".to_string()],
    );
    let (tx, mut rx) = tokio::sync::oneshot::channel::<String>();
    crate::bot::mcp::elicit::insert_waiter_for_test(&qid, tx);

    on_barge_in(handle.clone(), "u-ask-answer");
    assert!(
        !crate::app_state::pending_stops(&handle)
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains_key(sid),
        "待答提问挂着时免提开口不得触发停止"
    );
    assert!(
        !read_bot_log(&handle).contains("utterance=u-ask-answer"),
        "待答提问开口不得写 vc.barge_in 归因"
    );

    complete_final(
        &handle,
        generation,
        cancel_epoch,
        "u-ask-answer".into(),
        Ok("B".into()),
    );
    assert_eq!(
        rx.try_recv().expect("elicit 等待方应收到选项原文"),
        "不允许"
    );
    let log = read_bot_log(&handle);
    let ask_line = log
        .lines()
        .find(|line| line.contains("vc.ask_voice") && line.contains(&prefix))
        .unwrap_or_else(|| panic!("缺少 vc.ask_voice 审计：{log}"));
    for needle in ["source=elicit", "action=answer", "matched=label", "index=1"] {
        assert!(ask_line.contains(needle), "审计缺少 {needle}：{ask_line}");
    }
    assert_eq!(
        super::super::turn_snapshot().map(|t| t.turn_id),
        Some(old_turn.to_string()),
        "语音作答不得创建新回合"
    );
    assert!(
        !crate::app_state::pending_stops(&handle)
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains_key(sid),
        "Answered 路径不得停止旧轮"
    );
    drop(guard);
    drop(fence);
    super::super::discard_tracked_turn(&handle, old_turn);
    let _ = stop_with_phase(&handle, StopReason::User, VcPhase::Idle);
}

/// 待答提问下免提终稿不明确：强制打断旧轮（提问过期）+ 本句作新指令排队派发
#[test]
fn handsfree_ask_unclear_forces_barge_and_dispatches_new_instruction() {
    use tauri::Manager;
    let _tracker = super::super::tracker_test_lock();
    let (_app, handle) = mock_app();
    handle.manage(crate::app_state::AppState::default());
    let sid = "hf-ask-unclear";
    let old_turn = "hf-ask-unclear-turn";
    let (generation, cancel_epoch) = {
        let mut st = lock_state();
        let (generation, rx) = st.activate(Instant::now());
        drop(rx);
        (generation, st.cancel_epoch)
    };
    super::super::track_turn_for_test(old_turn, Some(sid));
    let fence = super::super::VoiceTurnFence::bind(old_turn, sid);
    let qid = format!("elicit:{}", uuid::Uuid::new_v4().simple());
    let guard = crate::voice::ask::register(
        sid,
        &qid,
        crate::voice::ask::VoiceAskSource::Elicit,
        &["允许".to_string(), "不允许".to_string()],
    );

    on_barge_in(handle.clone(), "u-ask-unclear");
    assert!(
        !crate::app_state::pending_stops(&handle)
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains_key(sid),
        "开口阶段先不打断"
    );
    complete_final(
        &handle,
        generation,
        cancel_epoch,
        "u-ask-unclear".into(),
        Ok("现在几点了".into()),
    );
    let log = read_bot_log(&handle);
    assert!(
        log.lines()
            .any(|line| line.contains("vc.barge_in") && line.contains("u-ask-unclear")),
        "听不清必须强制打断旧轮：{log}"
    );
    assert!(
        log.lines()
            .any(|line| line.contains("vc.ask_voice") && line.contains("action=unclear")),
        "不明确必须审计 vc.ask_voice unclear：{log}"
    );
    assert!(
        crate::app_state::pending_stops(&handle)
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains_key(sid),
        "强制打断必须走语音停止"
    );
    {
        let st = lock_state();
        assert_eq!(
            st.pending.as_ref().map(|p| p.text.as_str()),
            Some("现在几点了"),
            "本句必须作为新指令排队派发"
        );
        assert!(
            !st.barge_stops.contains_key("u-ask-unclear"),
            "新指令派发前不保留本句打断归因"
        );
    }
    super::super::discard_tracked_turn(&handle, old_turn);
    let deadline = Instant::now() + Duration::from_secs(2);
    let mut new_turn: Option<String> = None;
    while Instant::now() < deadline {
        if let Some(snap) = super::super::turn_snapshot() {
            if snap.turn_id != old_turn && snap.session_id.is_none() {
                new_turn = Some(snap.turn_id);
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(new_turn.is_some(), "旧轮清空后待发句必须自动建新回合派发");
    if let Some(tid) = new_turn {
        super::super::discard_tracked_turn(&handle, &tid);
    }
    drop(guard);
    drop(fence);
    let _ = stop_with_phase(&handle, StopReason::User, VcPhase::Idle);
}

/// 待答提问下说停止词仍走本地停止词：停轮 + 不提交选项（不是 assume/ignore）
#[test]
fn handsfree_stop_word_beats_pending_ask() {
    use tauri::Manager;
    let _tracker = super::super::tracker_test_lock();
    let (_app, handle) = mock_app();
    handle.manage(crate::app_state::AppState::default());
    let sid = "hf-ask-stop";
    let old_turn = "hf-ask-stop-turn";
    let (generation, cancel_epoch) = {
        let mut st = lock_state();
        let (generation, rx) = st.activate(Instant::now());
        drop(rx);
        (generation, st.cancel_epoch)
    };
    super::super::track_turn_for_test(old_turn, Some(sid));
    let fence = super::super::VoiceTurnFence::bind(old_turn, sid);
    let qid = format!("elicit:{}", uuid::Uuid::new_v4().simple());
    let prefix: String = qid
        .rsplit_once(':')
        .map(|(_, tail)| tail)
        .unwrap_or(&qid)
        .chars()
        .take(8)
        .collect();
    let guard = crate::voice::ask::register(
        sid,
        &qid,
        crate::voice::ask::VoiceAskSource::Elicit,
        &["允许".to_string(), "不允许".to_string()],
    );
    complete_final(
        &handle,
        generation,
        cancel_epoch,
        "u-ask-stop".into(),
        Ok("取消".into()),
    );
    let log = read_bot_log(&handle);
    assert!(
        log.contains(&format!("vc.stop_word | session={sid} | turn={old_turn}")),
        "停止词必须命中本地停止词：{log}"
    );
    assert!(
        crate::app_state::pending_stops(&handle)
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains_key(sid),
        "停止词必须走语音停止"
    );
    assert!(
        !log.lines()
            .any(|line| line.contains("vc.ask_voice") && line.contains(&prefix)),
        "停止词先于提问解析，不得提交作答：{log}"
    );
    assert_eq!(
        super::super::turn_snapshot().map(|t| t.turn_id),
        Some(old_turn.to_string()),
        "停止词不得新建回合"
    );
    drop(guard);
    drop(fence);
    super::super::discard_tracked_turn(&handle, old_turn);
    let _ = stop_with_phase(&handle, StopReason::User, VcPhase::Idle);
}

/// 提问在识别期间失效（被点选/超时注销）：作答意图命中但登记消失 → Stale 丢句
#[test]
fn handsfree_answer_after_question_gone_is_dropped_as_stale() {
    use tauri::Manager;
    let _tracker = super::super::tracker_test_lock();
    let (_app, handle) = mock_app();
    handle.manage(crate::app_state::AppState::default());
    let sid = "hf-ask-stale";
    let old_turn = "hf-ask-stale-turn";
    let (generation, cancel_epoch) = {
        let mut st = lock_state();
        let (generation, rx) = st.activate(Instant::now());
        drop(rx);
        (generation, st.cancel_epoch)
    };
    super::super::track_turn_for_test(old_turn, Some(sid));
    let fence = super::super::VoiceTurnFence::bind(old_turn, sid);
    let qid = format!("elicit:{}", uuid::Uuid::new_v4().simple());
    let guard = crate::voice::ask::register(
        sid,
        &qid,
        crate::voice::ask::VoiceAskSource::Elicit,
        &["允许".to_string(), "不允许".to_string()],
    );
    on_barge_in(handle.clone(), "u-ask-stale");
    drop(guard);
    complete_final(
        &handle,
        generation,
        cancel_epoch,
        "u-ask-stale".into(),
        Ok("A".into()),
    );
    let log = read_bot_log(&handle);
    let ask_line = log
        .lines()
        .rev()
        .find(|line| {
            line.contains("vc.ask_voice")
                && line.contains("action=ignored")
                && line.contains("reason=stale")
        })
        .unwrap_or_else(|| panic!("缺少 stale 审计：{log}"));
    assert!(ask_line.contains("qid=-"), "登记消失占位字段：{ask_line}");
    assert_eq!(
        super::super::turn_snapshot().map(|t| t.turn_id),
        Some(old_turn.to_string()),
        "Stale 不得把作答句派发为新指令"
    );
    assert!(lock_state().pending.is_none(), "Stale 不得排队派发");
    assert!(
        !crate::app_state::pending_stops(&handle)
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains_key(sid),
        "Stale 不得触发停止"
    );
    drop(fence);
    super::super::discard_tracked_turn(&handle, old_turn);
    let _ = stop_with_phase(&handle, StopReason::User, VcPhase::Idle);
}

#[test]
fn stop_records_stopped_latency_before_worker_clears_current_utterance() {
    let _tracker = super::super::tracker_test_lock();
    let (_app, handle) = mock_app();
    let events: crate::voice::listen::ListenEventSink = std::sync::Arc::new(|event| match event {
        crate::voice::listen::ListenEvent::SpeechStart { utterance_id } => {
            super::super::set_current_utterance(&utterance_id);
        }
        crate::voice::listen::ListenEvent::UtteranceEnded { utterance_id } => {
            super::super::clear_current_utterance(&utterance_id);
        }
        _ => {}
    });
    let partials: crate::voice::listen::PartialFn = std::sync::Arc::new(|_, _, _| {});
    let (worker, frame_tx) = crate::voice::listen::spawn_test_worker(
        crate::voice::listen::ListenMode::Handsfree,
        events,
        partials,
    );
    for _ in 0..3 {
        frame_tx.send(vec![1000_i16; 512]).expect("投帧");
    }
    let deadline = Instant::now() + Duration::from_secs(2);
    let uid = loop {
        if let Some(uid) = super::current_utterance_id() {
            break uid;
        }
        assert!(Instant::now() < deadline, "等待聆听线程起点超时");
        std::thread::sleep(Duration::from_millis(5));
    };
    crate::vc::latency::on_speech_start(&uid);
    for _ in 0..7 {
        crate::vc::latency::note_partial(&uid);
    }
    {
        let mut st = lock_state();
        let _ = st.activate(Instant::now());
    }
    {
        let mut cs = super::super::capture_state();
        cs.active = Some(super::super::Active {
            id: 1,
            mode: crate::voice::listen::ListenMode::Handsfree,
            worker: Some(worker),
            level_stop: None,
            timer_stop: None,
            started_at: Instant::now(),
        });
    }
    assert!(stop_with_phase(&handle, StopReason::User, VcPhase::Idle).expect("停止应成功"));
    assert!(
        super::current_utterance_id().is_none(),
        "worker 取消后当前句应清空"
    );
    let found = crate::vc::latency::recent()
        .into_iter()
        .find(|r| r.status == "stopped" && r.turn.is_empty() && r.partial_count == 7);
    assert!(
        found.is_some(),
        "停止前必须先取当前句补写 stopped 延迟账（不能等 worker Cancel 清句后再取）"
    );
    drop(frame_tx);
}
