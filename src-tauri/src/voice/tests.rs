use super::*;

/// 状态机的 phase 序列标签：serde 序列化形态是胶囊渲染的契约
/// （tag = phase，snake_case：idle / recording / finalizing / error / cancelled）
#[test]
fn vc_phase_serializes_with_phase_tag() {
    let s = serde_json::to_string(&VcPhase::Recording).expect("序列化");
    assert_eq!(s, r#"{"phase":"recording"}"#);
    let e = serde_json::to_string(&VcPhase::Error {
        code: "no_speech".into(),
        message: "没有识别到语音".into(),
    })
    .expect("序列化");
    assert!(e.contains(r#""phase":"error""#), "错误态带 phase 标签：{e}");
    assert!(e.contains("no_speech") && e.contains("没有识别到语音"));
}

/// 上限口径与设计一致（60 秒自动收口）
#[test]
fn max_record_window_matches_the_design() {
    assert_eq!(MAX_RECORD_SECS, 60);
}

/// 到上限后 PCM 截断到 60s × 16kHz；未到上限不动
#[test]
fn record_limit_truncates_pcm_only_after_deadline() {
    let mut short = vec![1_i16; 1600];
    assert!(!truncate_to_record_limit(
        Duration::from_secs(MAX_RECORD_SECS - 1),
        &mut short
    ));
    assert_eq!(short.len(), 1600, "未到上限不得截断");
    let cap = (MAX_RECORD_SECS as usize) * audio::TARGET_RATE as usize;
    let mut over = vec![1_i16; cap + 5000];
    assert!(truncate_to_record_limit(
        Duration::from_secs(MAX_RECORD_SECS),
        &mut over
    ));
    assert_eq!(over.len(), cap, "超限 PCM 必须截断到上限长度");
    // 恰好等于上限也判触达但不越界
    let mut exact = vec![0_i16; cap];
    assert!(truncate_to_record_limit(
        Duration::from_secs(MAX_RECORD_SECS + 1),
        &mut exact
    ));
    assert_eq!(exact.len(), cap);
}

/// 状态查询按真实阶段返回：收口中报 finalizing，录音中报 recording
#[test]
fn current_phase_reports_finalizing_and_recording() {
    assert!(matches!(current_phase(false, false), VcPhase::Idle));
    assert!(matches!(current_phase(false, true), VcPhase::Recording));
    assert!(matches!(current_phase(true, false), VcPhase::Finalizing));
    assert!(
        matches!(current_phase(true, true), VcPhase::Finalizing),
        "收口优先级高于残留占位"
    );
}

/// vc_turn_end 收尾已绑定会话时必须清掉它的待消费停止请求，别家不受影响
#[test]
fn vc_turn_end_clears_pending_stop_for_bound_session() {
    use tauri::Manager;
    let _tracker = tracker_test_lock();
    let app = tauri::test::mock_app();
    app.manage(crate::app_state::AppState::default());
    let handle = app.handle().clone();

    track_turn_for_test("turn-end-clear", Some("vc-end-sess"));
    {
        let map = crate::app_state::pending_stops(&handle);
        let mut m = map.lock().unwrap_or_else(|e| e.into_inner());
        let now = crate::db::now_ms();
        m.insert("vc-end-sess".into(), now);
        m.insert("vc-end-other".into(), now);
    }

    vc_turn_end(handle.clone(), "turn-end-clear".into()).expect("vc_turn_end 应成功");

    let map = crate::app_state::pending_stops(&handle);
    let m = map.lock().unwrap_or_else(|e| e.into_inner());
    assert!(
        !m.contains_key("vc-end-sess"),
        "语音回合结束必须清掉该会话待消费的停止请求（旧请求不得误伤下一轮）"
    );
    assert!(
        m.contains_key("vc-end-other"),
        "别的会话的待消费请求不得被误清"
    );
    drop(m);
    assert!(
        !tracked_session_matches("vc-end-sess"),
        "在途登记必须被收掉"
    );
}

/// 接线守卫：60 秒看门狗自动收口、收口防重入、关闭开关取消录音
#[test]
fn watchdog_finalize_guard_and_disable_cancel_are_wired() {
    let src = include_str!("mod.rs");
    let press = src
        .split("fn press_sync")
        .nth(1)
        .and_then(|s| s.split("fn release_sync").next())
        .expect("press_sync 必须存在");
    assert!(
        press.contains("recv_timeout(Duration::from_secs(MAX_RECORD_SECS))"),
        "按下录音后必须启动 60 秒看门狗定时收口"
    );
    assert!(
        press.contains("capture_state()") && press.contains("st.finalizing"),
        "收口期间按下必须被挡住，避免旧转录覆盖新会话"
    );
    let session_src = include_str!("session.rs");
    assert!(
        session_src.contains("vc.blocklist_unavailable")
            && session_src.contains("Err(CaptureGate::BlocklistUnavailable"),
        "遮蔽名单读取失败必须 fail-closed，不得静默放行录音"
    );
    let release = src
        .split("fn release_sync")
        .nth(1)
        .and_then(|s| s.split("fn cancel_sync").next())
        .expect("release_sync 必须存在");
    assert!(
        release.contains("st.finalizing = true"),
        "release 入口必须立即置位 finalizing 占位"
    );
    assert!(
        release.contains("FinalizeGuard::new"),
        "release 必须移交收口守卫后台收口"
    );
    assert!(
        release.contains("truncate_to_record_limit"),
        "松开收口必须按上限截断 PCM"
    );
    let state = src
        .split("fn current_vc_phase")
        .nth(1)
        .and_then(|s| s.split("/// `vc_session_state`").next())
        .expect("current_vc_phase 必须存在");
    assert!(
        state.contains("current_phase") && state.contains("capture_state"),
        "vc_state 必须如实报告 finalizing 阶段"
    );
    let vc_state = src
        .split("pub fn vc_state")
        .nth(1)
        .and_then(|s| s.split("pub fn vc_session_state").next())
        .expect("vc_state 必须存在");
    assert!(
        !vc_state.contains("emit_state"),
        "vc_state 只读不发事件，避免挂载快照冲掉刚到的状态事件"
    );
    let config = include_str!("../vc/config.rs");
    assert!(
        config.contains("cancel_active(app)"),
        "关闭语音操控开关必须取消进行中的录音"
    );
    let gate_map = src
        .split("fn apply_capture_gate")
        .nth(1)
        .and_then(|s| s.split("\n}\n").next())
        .expect("apply_capture_gate 必须存在");
    for needle in [
        "CommandError::VcDisabled",
        "CommandError::VcUiAutomationOff",
        "CommandError::VcModelUnavailable",
        "CommandError::VcMicDenied",
    ] {
        assert!(
            gate_map.contains(needle),
            "前置失败必须映射到语音错误码：{needle}"
        );
    }
    assert!(
        !gate_map.contains("CommandError::Internal"),
        "前置失败不得再统一降级为 Internal"
    );
}

/// 转录事件载荷带 turnId 与 text（浮窗按 turnId 过滤迟到事件）
#[test]
fn transcript_event_payload_carries_turn_id_and_text() {
    let payload = VcTranscriptReady {
        turn_id: "turn-1".into(),
        text: "帮我打开计算器".into(),
    };
    let s = serde_json::to_string(&payload).expect("序列化");
    assert_eq!(s, r#"{"turnId":"turn-1","text":"帮我打开计算器"}"#);
}

/// 电平事件载荷：`{ "level": 0.5 }`
#[test]
fn level_event_payload_serializes_level() {
    let s = serde_json::to_string(&VcLevel { level: 0.5 }).expect("序列化");
    assert_eq!(s, r#"{"level":0.5}"#);
}

/// 语音回合适配围栏：绑定映射、旧守卫 drop 不清新映射、当前守卫 drop 清理
#[test]
fn voice_turn_fence_maps_and_clears_only_own_turn() {
    let sid = format!("vc-fence-{}", std::process::id());
    let first = VoiceTurnFence::bind("t1", &sid);
    assert_eq!(active_voice_turn(&sid).as_deref(), Some("t1"));
    let second = VoiceTurnFence::bind("t2", &sid);
    assert_eq!(active_voice_turn(&sid).as_deref(), Some("t2"));
    drop(first);
    assert_eq!(
        active_voice_turn(&sid).as_deref(),
        Some("t2"),
        "旧回合守卫不得清掉新回合的映射"
    );
    drop(second);
    assert_eq!(active_voice_turn(&sid), None);
}

/// 在途回合状态机：绑定 / 错 turnId 忽略 / 终端状态清理 / 同热键决策
#[test]
fn tracked_turn_state_machine_drives_same_hotkey_stop() {
    let t0 = Instant::now();
    let mut tracker = TurnTracker::default();
    assert_eq!(
        tracker.decide_press(t0),
        PressDecision::Record,
        "空闲时按下 = 开录音"
    );

    tracker.track("t1", t0);
    assert_eq!(
        tracker.decide_press(t0 + Duration::from_millis(100)),
        PressDecision::IgnorePendingTurn,
        "转录已出尚未绑定会话：忽略按下，避免抢跑开新录音"
    );
    tracker.bind_with_match("other", "s-x");
    assert_eq!(
        tracker.decide_press(t0 + Duration::from_millis(200)),
        PressDecision::IgnorePendingTurn,
        "错 turnId 的绑定不生效"
    );
    tracker.bind_with_match("t1", "s1");
    assert_eq!(
        tracker.decide_press(t0 + Duration::from_millis(300)),
        PressDecision::Stop("s1".into()),
        "已绑定会话：同热键 = 停止"
    );
    // 非终态 / 别的会话都不清
    tracker.terminal_status(Some("s1"), "running");
    tracker.terminal_status(Some("s1"), "settling");
    tracker.terminal_status(Some("s2"), "completed");
    assert_eq!(
        tracker.decide_press(t0 + Duration::from_millis(400)),
        PressDecision::Stop("s1".into())
    );
    // 终态清理
    tracker.terminal_status(Some("s1"), "completed");
    assert_eq!(
        tracker.decide_press(t0 + Duration::from_millis(500)),
        PressDecision::Record
    );
    // 幂等结束 / 错 turnId 不清当前
    tracker.track("t2", t0);
    tracker.bind_with_match("t2", "s2");
    tracker.end("other");
    assert_eq!(
        tracker.decide_press(t0 + Duration::from_millis(600)),
        PressDecision::Stop("s2".into())
    );
    tracker.end("t2");
    assert_eq!(
        tracker.decide_press(t0 + Duration::from_millis(700)),
        PressDecision::Record
    );
    // 未绑定超时：视为握手失败，交回 caller 清预取/延迟账并恢复可录音，避免热键永久失效
    tracker.track("t3", t0);
    assert_eq!(
        tracker.decide_press(t0 + Duration::from_secs(TURN_BIND_TIMEOUT_SECS - 1)),
        PressDecision::IgnorePendingTurn
    );
    assert_eq!(
        tracker.decide_press(t0 + Duration::from_secs(TURN_BIND_TIMEOUT_SECS)),
        PressDecision::DropStale("t3".into())
    );
    assert!(tracker.current.is_none());
}

/// 电平轮询不消费 PCM：帧通道在独立原子槽被读取后仍能完整排空
#[test]
fn level_polling_does_not_consume_pcm_frames() {
    use std::sync::atomic::AtomicU32;
    let (tx, rx) = mpsc::channel::<Vec<i16>>();
    let level = AtomicU32::new(0);
    tx.send(vec![1, 2, 3]).expect("发帧");
    level.fetch_max(0.6_f32.to_bits(), Ordering::Relaxed);
    let _ = level.swap(0, Ordering::Relaxed);
    tx.send(vec![4, 5]).expect("发帧");
    drop(tx);
    assert_eq!(
        drain_frames(rx),
        vec![1, 2, 3, 4, 5],
        "电平读取不得丢掉任何 PCM 帧"
    );
}

/// 接线守卫：释放路径先登记在途 turn 再发转录；按下路径先判在途再走录音前置
#[test]
fn press_and_release_wire_turn_tracking() {
    let src = include_str!("mod.rs");
    let press = src
        .split("fn press_sync")
        .nth(1)
        .and_then(|s| s.split("fn release_sync").next())
        .expect("press_sync 必须存在");
    assert!(
        press.contains("decide_press")
            && press.contains("bot_stop")
            && press.contains("vc-stop-requested"),
        "按下热键必须先判定在途语音回合并调用停止"
    );
    let stop_at = press.find("bot_stop_for_voice").expect("停止入口");
    let emit_stop_at = press.find("vc-stop-requested").expect("停止状态事件");
    assert!(
        stop_at < emit_stop_at,
        "停止状态事件必须在 bot_stop 返回后按结果广播，不能先于停止调用"
    );
    assert!(
        press.contains("turn_pending"),
        "待绑定窗口内按下必须给浮窗轻提示，不能静默返回"
    );
    let release = src
        .split("fn release_sync")
        .nth(1)
        .and_then(|s| s.split("fn cancel_sync").next())
        .expect("release_sync 必须存在");
    let track = release
        .find("turn_tracker().track")
        .expect("识别完成必须登记在途回合");
    let emit = release
        .find("emit_transcript_ready")
        .expect("必须发转录事件");
    assert!(track < emit, "先登记 turn 再发事件，避免热键抢跑");
    // 模型循环两个 bot-turn-status 出口（终态回调 + panic 兜底）都要上报清理
    let shell = include_str!("../bot_model_loop/shell.rs");
    assert!(
        shell.matches("note_bot_turn_status").count() >= 2,
        "模型循环终态与 panic 兜底出口都必须清理在途语音回合"
    );
}

/// 接线守卫：语音命令必须注册进 invoke_handler
#[test]
fn vc_commands_are_registered() {
    let src = include_str!("../startup/commands.rs");
    for name in [
        "crate::voice::vc_press",
        "crate::voice::vc_release",
        "crate::voice::vc_cancel",
        "crate::voice::vc_state",
        "crate::voice::vc_session_state",
        "crate::voice::vc_handsfree_start",
        "crate::voice::vc_handsfree_stop",
        "crate::voice::vc_turn_bind",
        "crate::voice::vc_turn_end",
        "crate::voice::vc_stop",
        "crate::vc::vc_diagnostics_get",
        "crate::voice::permission::vc_mic_permission",
        "crate::voice::permission::vc_request_mic_permission",
        "crate::voice::permission::vc_open_mic_settings",
    ] {
        assert!(src.contains(name), "{name} 必须注册进 invoke_handler");
    }
}

/// 接线守卫：press 的前置检查顺序（开关 → ui 总开关 → 模型 → 麦克风权限 → 并发）
/// 定义了没人调等于没有
#[test]
fn press_checks_run_in_order() {
    let src = include_str!("mod.rs");
    let body = src
        .split("fn press_sync")
        .nth(1)
        .and_then(|s| s.split("fn release_sync").next())
        .expect("press_sync 必须存在");
    let gate = include_str!("session.rs");
    let gate_body = gate
        .split("pub(crate) fn capture_gate")
        .nth(1)
        .and_then(|s| s.split("pub(crate) fn idle_due").next())
        .expect("capture_gate 必须存在");
    let vc_pos = gate_body.find("vc_enabled_with").expect("必须检查功能开关");
    let ui_pos = gate_body
        .find("ui_enabled")
        .expect("必须检查 UI 自动化前置");
    let model_pos = gate_body.find("models_ready").expect("必须检查模型就绪");
    let mic_pos = gate_body
        .find("permission::current")
        .expect("必须检查麦克风权限");
    let blocklist_pos = gate_body
        .find("blocked_focused_app")
        .expect("必须检查遮蔽名单");
    assert!(
        vc_pos < ui_pos && ui_pos < model_pos && model_pos < mic_pos && mic_pos < blocklist_pos,
        "前置检查顺序：开关 → ui → 模型 → 麦克风权限 → 遮蔽名单"
    );
    let gate_call = body
        .find("apply_capture_gate(app, \"press\")")
        .expect("按下必须走共享前置门");
    let active_pos = body.find("capture_state()").expect("必须检查并发会话");
    assert!(gate_call < active_pos, "前置门必须在并发/建流之前执行");
}

/// 接线守卫：采集锁内撞见免提会话必须走先松采集锁再停会话的 helper
#[test]
fn press_handsfree_race_drops_capture_before_stopping_session() {
    let src = include_str!("mod.rs");
    let body = src
        .split("fn press_sync")
        .nth(1)
        .and_then(|s| s.split("fn release_sync").next())
        .expect("press_sync 必须存在");
    let branch_start = body
        .find("ListenMode::Handsfree")
        .expect("采集锁内必须识别免提会话");
    let rest = &body[branch_start..];
    let branch_end = rest
        .find("stop_handsfree_from_press(app, st)")
        .expect("免提分支必须走先松锁再停会话的 helper");
    let branch = &rest[..branch_end];
    assert!(
        !branch.contains("session::stop_with_phase"),
        "免提分支不得直接调用 session::stop_with_phase（须经 helper 先松采集锁）"
    );
    let helper = src
        .split("fn stop_handsfree_from_press")
        .nth(1)
        .and_then(|s| s.split("\n}\n").next())
        .expect("stop_handsfree_from_press 必须存在");
    let drop_pos = helper.find("drop(st)").expect("必须先释放采集锁");
    let stop_pos = helper
        .find("session::stop_with_phase")
        .expect("必须停止免提会话");
    assert!(
        drop_pos < stop_pos,
        "不得持有采集锁调用 session::stop_with_phase（与免提启动锁序倒置）"
    );
}

/// 收口守卫只清自己那一代的闸与取消标记
#[test]
fn finalize_guard_clears_only_matching_generation() {
    let mut st = CaptureState {
        active: None,
        finalizing: true,
        cancel_finalize: true,
        finalize_seq: 2,
    };
    FinalizeGuard::clear_locked(&mut st, 1);
    assert!(
        st.finalizing && st.cancel_finalize,
        "旧代际守卫不得清掉新一次收口的闸"
    );
    FinalizeGuard::clear_locked(&mut st, 2);
    assert!(
        !st.finalizing && !st.cancel_finalize,
        "同代际守卫必须同时放开闸与取消标记"
    );
}

/// 接线守卫：命令层守卫收尾清在途登记并补发终态行，Drop 兜底失败终态
#[test]
fn voice_turn_guard_converges_terminal_status() {
    let src = include_str!("mod.rs");
    let body = src
        .split("pub(crate) struct VoiceTurnGuard<R: tauri::Runtime>")
        .nth(1)
        .and_then(|s| s.split("/// 主窗口通知语音回合已结束").next())
        .expect("VoiceTurnGuard 必须存在");
    for needle in [
        "end_tracked_turn(&self.turn_id)",
        "clear_pending_stop",
        "bot-turn-status",
        "emit_recorded",
        "impl<R: tauri::Runtime> Drop for VoiceTurnGuard<R>",
    ] {
        assert!(
            body.contains(needle),
            "语音回合守卫必须收尾在途登记与终态：缺 {needle}"
        );
    }
    let chat = include_str!("../bot_chat.rs");
    let entry_start = chat.find("async fn bot_chat_entry(").expect("入口");
    let entry = &chat[entry_start..];
    let guard_pos = entry
        .find("VoiceTurnGuard::new")
        .expect("入口必须挂命令层守卫");
    let begin_pos = entry.find("runner::begin_vc_turn").expect("语音回合登记");
    let finish_pos = entry
        .find("finish_completed")
        .expect("成功返回前必须收尾守卫");
    assert!(
        guard_pos < begin_pos && finish_pos > begin_pos,
        "命令层守卫必须覆盖整个语音回合（含 begin_vc_turn 早退）"
    );
    assert!(
        entry.contains("discard_tracked_turn"),
        "会话缺失的拒绝分支必须丢弃在途登记，避免占住热键"
    );
}

/// 临时字事件载荷：camelCase，只带 utteranceId / seq / text
#[test]
fn partial_event_payload_serializes_camel_case() {
    let s = serde_json::to_string(&VcPartial {
        utterance_id: "u-1".into(),
        seq: 3,
        text: "帮我打开".into(),
    })
    .expect("序列化");
    assert_eq!(s, r#"{"utteranceId":"u-1","seq":3,"text":"帮我打开"}"#);
}

/// 接线守卫：临时字只发 vc-pill，不落库 / 不写审计 / 不进快车道或模型；
/// 生产链路只有串行 ASR 队列一处直接调用识别（partial 与终稿不撞锁）
#[test]
fn partial_is_isolated_to_pill_and_asr_is_serialized() {
    let src = include_str!("mod.rs");
    let prod = src.split("#[cfg(test)]").next().expect("生产段");
    let emit = prod
        .split("fn emit_partial")
        .nth(1)
        .and_then(|s| s.split("\n}\n").next())
        .expect("emit_partial 必须存在");
    assert!(
        emit.contains("\"vc-pill\"") && emit.contains("\"vc-partial\""),
        "临时字只发 vc-pill 的 vc-partial 事件"
    );
    for forbidden in ["audit::", "fastpath", "bot_chat", "db::", "write_event"] {
        assert!(
            !emit.contains(forbidden),
            "临时字出口不得触达 {forbidden}（只做视觉反馈）"
        );
    }
    assert_eq!(
        prod.matches("asr::transcribe(").count(),
        1,
        "生产代码只允许 ASRLane 的识别闭包一处直接调用 asr::transcribe"
    );
    assert!(
        prod.contains("submit_final") && prod.contains("submit_partial"),
        "终稿与临时字都必须走全局串行 ASR 队列"
    );
    assert!(
        !prod.contains("transcribe_with_timeout(app, trimmed)"),
        "旧整段 VAD/识别路径不得残留"
    );
}

/// 预取生命周期接线守卫：终稿迁槽、失败/取消作废当前句、回合收尾清槽、关闭清空
#[test]
fn prefetch_lifecycle_hooks_present() {
    let prod = include_str!("mod.rs");
    assert!(
        prod.contains("migrate_prefetch_to_turn(&utterance_id, &turn_id)"),
        "终稿创建 turnId 后必须把当前句预取迁入回合槽"
    );
    assert!(
        prod.contains("context::cancel_active_prefetch()"),
        "收口失败/取消必须作废当前句预取"
    );
    assert!(
        prod.contains("context::clear_turn_prefetch(turn_id)"),
        "discard_tracked_turn 必须清回合预取槽"
    );
    assert!(
        prod.contains("context::clear_all_prefetch()"),
        "关闭语音操控等清空路径必须作废全部预取槽"
    );
    let vc_turn_end = prod
        .split("pub fn vc_turn_end")
        .nth(1)
        .and_then(|s| s.split("\n}\n").next())
        .expect("vc_turn_end 必须存在");
    assert!(
        vc_turn_end.contains("clear_turn_prefetch(&turn_id)"),
        "vc_turn_end 必须清理该回合预取槽"
    );
    let cancel_sync = prod
        .split("fn cancel_sync")
        .nth(1)
        .and_then(|s| s.split("\n}\n").next())
        .expect("cancel_sync 必须存在");
    assert!(
        cancel_sync.contains("cancel_active_prefetch()"),
        "取消录音必须作废当前句预取"
    );
}

/// 免提会话接线守卫：共享前置门、热键/取消/按钮语义、退出清理与语音确认接线
#[test]
fn handsfree_session_lifecycle_is_wired() {
    let src = include_str!("mod.rs");
    assert!(src.contains("mod session;"));
    assert!(
        src.contains("vc_handsfree_start")
            && src.contains("vc_handsfree_stop")
            && src.contains("vc_session_state")
    );
    let start = src
        .split("fn handsfree_start_sync")
        .nth(1)
        .and_then(|s| s.split("fn handsfree_stop_sync").next())
        .expect("handsfree_start_sync 必须存在");
    assert!(
        start.contains("apply_capture_gate(app, \"handsfree\")"),
        "免提启动必须复用与 PTT 同源的前置门"
    );
    assert!(
        start.contains("listen::ListenMode::Handsfree") && start.contains("sess.activate"),
        "免提启动必须进入持续聆听模式并激活会话"
    );
    assert!(
        start.contains("session::emit_session_event(app, true, true, None)"),
        "免提启动必须广播会话开始"
    );
    assert!(
        start.contains("vc.handsfree_start"),
        "免提启动必须审计 vc.handsfree_start"
    );
    let stop = src
        .split("fn handsfree_stop_sync")
        .nth(1)
        .and_then(|s| s.split("/// 收口线程主体").next())
        .expect("handsfree_stop_sync 必须存在");
    assert!(
        stop.contains("stop_with_phase(app, session::StopReason::User"),
        "点结束免提必须走停止会话路径"
    );
    let press = src
        .split("fn press_sync")
        .nth(1)
        .and_then(|s| s.split("fn release_sync").next())
        .expect("press_sync 必须存在");
    assert!(
        press.contains("session::is_active()") && press.contains("StopReason::Hotkey"),
        "免提中按热键必须停当前轮并退出关麦"
    );
    let cancel = src
        .split("fn cancel_sync")
        .nth(1)
        .and_then(|s| s.split("\n}\n").next())
        .expect("cancel_sync 必须存在");
    assert!(
        cancel.contains("session::discard_current(app)"),
        "免提中取消只能丢弃当前句，保持免提"
    );
    let cancel_active = src
        .split("pub(crate) fn cancel_active")
        .nth(1)
        .and_then(|s| s.split("pub(crate) fn stop_handsfree_for_exit").next())
        .expect("cancel_active 必须存在");
    assert!(
        cancel_active.contains("StopReason::Disabled"),
        "关闭语音开关必须停止免提会话并关麦"
    );
    assert!(
        include_str!("../lib.rs").contains("stop_handsfree_for_exit(app)"),
        "退出应用清理必须停止免提并关麦"
    );
    let session = include_str!("session.rs");
    for needle in [
        "HANDSFREE_IDLE_TIMEOUT",
        "StopReason::IdleTimeout",
        "vc.barge_in",
        "vc.barge_in_dropped",
        "StopTarget::Unbound",
        "barge_stops",
        "vc.handsfree_stop",
    ] {
        assert!(session.contains(needle), "免提会话实现缺少 {needle}");
    }
    assert!(
        include_str!("../bot/mcp/elicit.rs").contains("is_session_stopped"),
        "MCP elicitation 等待必须响应会话停止，避免打断后卡满 60s"
    );
    // 语音确认（逐次批准、不写信任名单）：有待确认卡时 PTT 按下转开录音而非停回合，
    // 免提开口不打断；终稿识别后按确认短语落答复（不明确按拒绝兜底）
    assert!(
        press.contains("PressDecision::Stop(sid) if session::has_pending_voice_confirm(app, &sid)"),
        "PTT 按下遇到在途待确认卡必须转开录音（语音答复）而不是停回合"
    );
    assert!(
        press.contains("ask::has_pending_for_session(&sid)"),
        "PTT 按下遇到在途待答提问必须转开录音（语音作答）而不是停回合"
    );
    assert!(
        src.contains("session::resolve_voice_confirm(app, &transcript, true)"),
        "PTT 收口识别后必须解析语音确认答复（不明确按拒绝兜底）"
    );
    assert!(
        session.contains("resolve_voice_confirm(app, &text, false)"),
        "免提终稿必须先解析语音确认答复（不明确走打断旧轮 + 派发新指令）"
    );
    let apply = session
        .split("fn apply_voice_confirm")
        .nth(1)
        .and_then(|s| s.split("pub(crate) fn resolve_voice_confirm").next())
        .expect("apply_voice_confirm 必须存在");
    for needle in [
        "always: false",
        "vc.confirm_voice",
        "语音拒绝",
        "skill_confirm_result",
    ] {
        assert!(apply.contains(needle), "语音确认落答复必须包含 {needle}");
    }
    let barge = session
        .split("pub(crate) fn on_barge_in")
        .nth(1)
        .and_then(|s| s.split("/// 免提取消当前句").next())
        .expect("on_barge_in 必须存在");
    assert!(
        barge.contains("has_pending_voice_confirm(&app, &sid)"),
        "待确认卡挂着时免提开口不得打断当前回合（留给终稿语音答复）"
    );
    assert!(
        barge.contains("crate::voice::ask::has_pending_for_session(&sid)"),
        "待答提问挂着时免提开口先不打断（留给终稿语音作答）"
    );
    assert!(
        barge.contains("crate::voice::ask::arm_answer_intent(&sid)"),
        "待答提问下免提开口必须置作答意图标记"
    );
    assert!(
        session.contains("crate::voice::ask::resolve_voice_ask(app, &text)"),
        "免提终稿必须解析语音作答"
    );
}

/// 语音停止路径移除本会话在途确认：等待侧按拒绝收尾（sender drop），别的会话不受影响
#[test]
fn voice_stop_rejects_pending_confirm_for_session() {
    use tauri::Manager;
    let _tracker = tracker_test_lock();
    let app = tauri::test::mock_app();
    app.manage(crate::app_state::AppState::default());
    let handle = app.handle().clone();
    let (tx, mut rx) = tokio::sync::oneshot::channel();
    {
        let map = crate::app_state::confirms(&handle);
        let mut m = map.lock().unwrap_or_else(|e| e.into_inner());
        m.insert(
            "vc-barge-confirm".into(),
            crate::app_state::PendingConfirmRequest {
                tx,
                session_id: Some("vc-barge-sess".into()),
                tool: "ui_click".into(),
                detail: "点击「发送」".into(),
                kind: "danger".into(),
                reason: crate::vc::policy::CONFIRM_REASON_GENERIC_DANGER.into(),
                severity: "high".into(),
                trust_app: None,
                voice: true,
                created_at_ms: crate::db::now_ms(),
            },
        );
    }
    track_turn_for_test("turn-barge-confirm", Some("vc-barge-sess"));
    let stopped =
        crate::bot::bot_stop_for_voice(&handle, Some("vc-barge-sess".into())).expect("停止应成功");
    assert!(stopped >= 1, "语音停止必须计入生效数");
    assert!(
        crate::app_state::confirms(&handle)
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_empty(),
        "停止后本会话在途确认必须被移除"
    );
    assert!(
        rx.try_recv().is_err(),
        "确认通道随条目 drop：等待侧按拒绝收尾，不得放行危险动作"
    );
    vc_turn_end(handle.clone(), "turn-barge-confirm".into()).expect("收尾成功");
}

/// 接线守卫：本地停止词在创建 turnId / 发转录前拦截，且不落行、不调模型、不走快车道
#[test]
fn local_stop_word_is_intercepted_before_turn_creation() {
    let src = include_str!("mod.rs");
    let finalize = src
        .split("fn finalize_capture")
        .nth(1)
        .and_then(|s| s.split("fn cancel_sync").next())
        .expect("finalize_capture 必须存在");
    let stop_pos = finalize
        .find("try_local_stop_word")
        .expect("PTT 终稿必须判定本地停止词");
    let turn_pos = finalize
        .find("let turn_id = uuid::Uuid::new_v4()")
        .expect("PTT 终稿必须创建 turnId");
    assert!(
        stop_pos < turn_pos,
        "PTT 停止词拦截必须在创建新 turnId 之前"
    );
    let session = include_str!("session.rs");
    let complete = session
        .split("fn complete_final")
        .nth(1)
        .and_then(|s| s.split("pub(crate) fn try_local_stop_word").next())
        .expect("complete_final 必须存在");
    let stop_pos = complete
        .find("try_local_stop_word")
        .expect("免提终稿必须判定本地停止词");
    let dispatch_pos = complete
        .find("dispatch_transcript(")
        .expect("免提终稿必须派发新回合");
    assert!(
        stop_pos < dispatch_pos,
        "免提停止词拦截必须在派发新回合之前"
    );
    let helper = session
        .split("pub(crate) fn try_local_stop_word")
        .nth(1)
        .and_then(|s| s.split("fn dispatch_transcript<").next())
        .expect("try_local_stop_word 必须存在");
    for needle in [
        "is_local_stop_phrase",
        "bot_stop_for_voice",
        "vc-stop-requested",
        "vc.stop_word",
    ] {
        assert!(helper.contains(needle), "本地停止词必须包含 {needle}");
    }
    for forbidden in [
        "vc-transcript-ready",
        "try_track_turn_if_idle",
        "write_row",
        "bot_chat",
        "try_voice_fast_path",
    ] {
        assert!(
            !helper.contains(forbidden),
            "本地停止词不得触达 {forbidden}（不建回合/不落行/不调模型/不走快车道）"
        );
    }
    let helper_audit = helper
        .split("vc.stop_word")
        .nth(1)
        .and_then(|s| s.split(");").next())
        .unwrap_or("");
    assert!(
        !helper_audit.contains("transcript") && !helper_audit.contains("text"),
        "vc.stop_word 审计不得带转录文本"
    );
}

/// 接线守卫：延迟埋点在句起点/端点/终稿/绑定/装配/终态各环节接线，且结束幂等
#[test]
fn latency_hooks_are_wired_along_the_turn_lifecycle() {
    let src = include_str!("mod.rs");
    for needle in [
        "latency::on_speech_start(&utterance_id)",
        "latency::mark_endpoint(&utterance_id)",
        "latency::mark_endpoint(&uid)",
        "latency::note_partial(utterance_id)",
        "latency::mark_final(&utterance_id)",
        "latency::begin_turn(&turn_id, &utterance_id)",
        "latency::note_bind(turn_id, session_id)",
        "latency::finish_turn(&self.app, &self.turn_id, status)",
        "latency::finish_turn(&app, &turn_id, \"ended\")",
        "latency::finish_open_turns(app, \"disabled\")",
    ] {
        assert!(src.contains(needle), "voice/mod.rs 延迟钩子缺 {needle}");
    }
    let session = include_str!("session.rs");
    assert!(
        session.contains("latency::begin_turn(&turn_id, utterance_id)"),
        "免提终稿发转录前必须建立回合延迟计时"
    );
    assert!(
        session.contains("record_dropped_utterance"),
        "待发句被替换/超时/会话停止必须写被丢弃的延迟记录"
    );
    let runner = include_str!("../vc/runner.rs");
    assert!(
        runner.contains("latency::note_context(turn_id,"),
        "begin_vc_turn 必须记录预取结论与 context_ms"
    );
    let slash = include_str!("../bot_slash.rs");
    assert!(
        slash.contains("latency::note_stop_request(session_id.as_deref())"),
        "语音停止入口必须记录停止请求时刻（stop_to_terminal_ms）"
    );
    let latency = include_str!("../vc/latency.rs");
    let finish = latency
        .split("pub(crate) fn finish_turn")
        .nth(1)
        .and_then(|s| s.split("pub(crate) fn finish_open_turns").next())
        .expect("finish_turn 必须存在");
    assert!(
        finish.contains("remove(turn_id)"),
        "finish_turn 必须从在途表移除记录（重复收尾幂等）"
    );
}

/// 语音确认短语白名单：整句精确匹配，含多余成分 / 子串一律 Unclear
#[test]
fn voice_confirm_phrase_whitelist_matches_whole_sentence_only() {
    use super::session::{parse_voice_confirm_reply, VoiceConfirmReply};
    for ok in [
        "确认",
        "请确认。",
        "确定",
        "允许一次",
        "好的",
        "可以",
        "OK",
        "yes",
        "confirm",
        "go ahead",
        "确认一下",
    ] {
        assert_eq!(
            parse_voice_confirm_reply(ok),
            VoiceConfirmReply::Approve,
            "应判批准：{ok}"
        );
    }
    for deny in [
        "拒绝",
        "取消",
        "取消吧",
        "不行",
        "不要",
        "不同意",
        "no",
        "cancel",
        "stop",
    ] {
        assert_eq!(
            parse_voice_confirm_reply(deny),
            VoiceConfirmReply::Deny,
            "应判拒绝：{deny}"
        );
    }
    for unclear in [
        "",
        "确认取消",
        "确认发送",
        "取消订单",
        "好的帮我打开日历",
        "打开微信",
        "嗯？",
    ] {
        assert_eq!(
            parse_voice_confirm_reply(unclear),
            VoiceConfirmReply::Unclear,
            "不明确不得判批准或拒绝：{unclear:?}"
        );
    }
}

/// 语音确认落答复：只认本会话 voice 条目、只批准本次（always=false）、
/// 不明确按拒绝兜底（PTT 口径）、条目取走后不重复提交、拒绝留痕
#[test]
fn voice_confirm_resolves_once_and_never_grants_always_trust() {
    use super::session::{resolve_voice_confirm, VoiceConfirmOutcome};
    use tauri::Manager;
    let _tracker = tracker_test_lock();
    let app = tauri::test::mock_app();
    app.manage(crate::app_state::AppState::default());
    let handle = app.handle().clone();
    let insert = |id: &str, sid: &str, voice: bool| {
        let (tx, rx) = tokio::sync::oneshot::channel();
        crate::app_state::confirms(&handle)
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(
                id.into(),
                crate::app_state::PendingConfirmRequest {
                    tx,
                    session_id: Some(sid.into()),
                    tool: "ui_mouse".into(),
                    detail: "整屏点击".into(),
                    kind: "danger".into(),
                    reason: crate::vc::policy::CONFIRM_REASON_SCREEN_TARGET.into(),
                    severity: "normal".into(),
                    trust_app: Some(crate::bot::TrustAppTarget::new(
                        "Google Chrome",
                        "Google Chrome",
                    )),
                    voice,
                    created_at_ms: crate::db::now_ms(),
                },
            );
        rx
    };
    track_turn_for_test("turn-vc-confirm", Some("vc-s-confirm"));
    // 别的会话 / 非语音条目不得被本会话语音答复消费
    let _other = insert("vc-other", "vc-s-other", true);
    let _non_voice = insert("vc-nv", "vc-s-confirm", false);
    // 1) 批准：always 恒 false（绝不写信任名单），条目取走
    let mut rx = insert("vc-c1", "vc-s-confirm", true);
    assert_eq!(
        resolve_voice_confirm(&handle, "确认", false),
        VoiceConfirmOutcome::Answered
    );
    let reply = rx.try_recv().expect("应收到答复");
    assert!(reply.approved, "确认应批准本次");
    assert!(!reply.always, "语音批准只本次：always 必须为 false");
    assert_eq!(
        resolve_voice_confirm(&handle, "确认", false),
        VoiceConfirmOutcome::None,
        "条目取走后再次答复不得重复提交"
    );
    assert_eq!(
        crate::app_state::confirms(&handle)
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .len(),
        2,
        "别的会话 / 非语音条目不得被消费"
    );
    // 2) 不明确：免提口径返回 Unclear 且保留条目；PTT 口径按拒绝兜底落答复
    let mut rx = insert("vc-c2", "vc-s-confirm", true);
    assert_eq!(
        resolve_voice_confirm(&handle, "打开微信", false),
        VoiceConfirmOutcome::Unclear
    );
    assert!(rx.try_recv().is_err(), "不明确不得落答复");
    assert!(
        crate::app_state::confirms(&handle)
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains_key("vc-c2"),
        "不明确不得取走条目"
    );
    assert_eq!(
        resolve_voice_confirm(&handle, "打开微信", true),
        VoiceConfirmOutcome::Answered
    );
    let reply = rx.try_recv().expect("兜底拒绝应落答复");
    assert!(!reply.approved && !reply.always, "不明确按拒绝兜底");
    // 3) 明确拒绝：留 confirm_denied 审计与 vc.confirm_voice 事件
    let mut rx = insert("vc-c3", "vc-s-confirm", true);
    assert_eq!(
        resolve_voice_confirm(&handle, "取消吧", false),
        VoiceConfirmOutcome::Answered
    );
    let reply = rx.try_recv().expect("拒绝应落答复");
    assert!(!reply.approved && !reply.always);
    let log =
        std::fs::read_to_string(crate::db::data_dir(&handle).join("bot.log")).unwrap_or_default();
    assert!(
        log.contains("confirm_denied") && log.contains("语音拒绝"),
        "语音拒绝必须留痕：{log}"
    );
    assert!(
        log.contains("vc.confirm_voice"),
        "语音确认必须审计 vc.confirm_voice：{log}"
    );
    discard_tracked_turn(&handle, "turn-vc-confirm");
}

/// 免提开口遇待确认卡：不打断当前回合（这句话可能是语音答复），确认条目保持
#[test]
fn handsfree_barge_in_defers_to_voice_confirm() {
    use tauri::Manager;
    let _tracker = tracker_test_lock();
    let app = tauri::test::mock_app();
    app.manage(crate::app_state::AppState::default());
    let handle = app.handle().clone();
    {
        let (_, rx) = super::session::lock_state().activate(Instant::now());
        drop(rx);
    }
    track_turn_for_test("turn-hold-confirm", Some("vc-hold"));
    let (tx, _rx) = tokio::sync::oneshot::channel();
    crate::app_state::confirms(&handle)
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(
            "vc-hold-c".into(),
            crate::app_state::PendingConfirmRequest {
                tx,
                session_id: Some("vc-hold".into()),
                tool: "ui_mouse".into(),
                detail: "点击".into(),
                kind: "danger".into(),
                reason: crate::vc::policy::CONFIRM_REASON_SCREEN_TARGET.into(),
                severity: "normal".into(),
                trust_app: None,
                voice: true,
                created_at_ms: crate::db::now_ms(),
            },
        );
    super::session::on_barge_in(handle.clone(), "u-hold");
    assert!(
        !crate::app_state::pending_stops(&handle)
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains_key("vc-hold"),
        "待确认卡挂着时开口不得触发语音停止（应留给终稿解析确认短语）"
    );
    assert!(
        crate::app_state::confirms(&handle)
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains_key("vc-hold-c"),
        "确认卡不得因开口被打断而移除"
    );
    discard_tracked_turn(&handle, "turn-hold-confirm");
    let _ =
        super::session::stop_with_phase(&handle, super::session::StopReason::User, VcPhase::Idle);
}

type Gate = Arc<(Mutex<bool>, std::sync::Condvar)>;

fn new_gate() -> Gate {
    Arc::new((Mutex::new(false), std::sync::Condvar::new()))
}

fn open_gate(gate: &Gate) {
    let (lock, cv) = &**gate;
    *lock.lock().unwrap_or_else(|e| e.into_inner()) = true;
    cv.notify_all();
}

fn wait_gate(gate: &Gate, what: &str) {
    let (lock, cv) = &**gate;
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut seen = lock.lock().unwrap_or_else(|e| e.into_inner());
    while !*seen {
        let left = deadline.saturating_duration_since(Instant::now());
        assert!(!left.is_zero(), "等待{what}超时");
        let (next, _) = cv
            .wait_timeout(seen, left)
            .unwrap_or_else(|e| e.into_inner());
        seen = next;
    }
}

struct GateScorer {
    entered: Gate,
    release: Gate,
    exited: Gate,
}

impl listen::ScoreSource for GateScorer {
    fn score(&mut self, _chunk: &[i16]) -> Result<f32, String> {
        open_gate(&self.entered);
        wait_gate(&self.release, "评分放行");
        Ok(0.9)
    }

    fn reset(&mut self) {}
}

impl Drop for GateScorer {
    fn drop(&mut self) {
        open_gate(&self.exited);
    }
}

fn capture_events(
    app: &tauri::App<tauri::test::MockRuntime>,
    name: &str,
) -> Arc<Mutex<Vec<serde_json::Value>>> {
    use tauri::Listener;
    let events = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&events);
    app.listen(name, move |event| {
        let value = serde_json::from_str::<serde_json::Value>(event.payload())
            .unwrap_or(serde_json::Value::Null);
        sink.lock().unwrap_or_else(|e| e.into_inner()).push(value);
    });
    events
}

fn state_phases(events: &Arc<Mutex<Vec<serde_json::Value>>>) -> Vec<String> {
    events
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .filter_map(|value| value["phase"].as_str().map(str::to_string))
        .collect()
}

fn wait_finalize_released() {
    let deadline = Instant::now() + Duration::from_secs(3);
    while capture_state().finalizing {
        assert!(Instant::now() < deadline, "等待收口线程放开收口闸超时");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// 锁序行为：进入停止免提会话时采集锁必须已释放（否则与免提启动锁序倒置）
#[test]
fn press_handsfree_stop_releases_capture_lock_before_entering_session_stop() {
    let _tracker = tracker_test_lock();
    let app = tauri::test::mock_app();
    let handle = app.handle().clone();
    clear_capture_for_test();
    let _ = session::stop_with_phase(&handle, session::StopReason::User, VcPhase::Idle);
    reset_stop_probe_for_test();
    let st = capture_state();
    let phase = stop_handsfree_from_press(&handle, st).expect("免提停机分支应返回");
    assert!(matches!(phase, VcPhase::Idle));
    assert_eq!(
        take_stop_probe_for_test(),
        Some(true),
        "进入 session::stop_with_phase 时不得仍持有采集锁（与免提启动锁序倒置）"
    );
    assert!(capture_state().active.is_none());
}

/// 空取消不广播终态，避免覆盖当前界面状态
#[test]
fn cancel_without_active_work_does_not_emit_terminal_state() {
    let _tracker = tracker_test_lock();
    let app = tauri::test::mock_app();
    let handle = app.handle().clone();
    clear_capture_for_test();
    let _ = session::stop_with_phase(&handle, session::StopReason::User, VcPhase::Idle);
    let states = capture_events(&app, "vc-state");
    let phase = cancel_sync(&handle).expect("空取消应返回 Cancelled");
    assert!(matches!(phase, VcPhase::Cancelled));
    assert!(
        state_phases(&states).is_empty(),
        "没有录音或收口时取消不得广播终态"
    );
}

/// 收口中取消：只广播一次 Cancelled，迟到的收口结果不再发终态或转录
#[test]
fn cancel_during_finalize_emits_once_and_drops_late_result() {
    let _tracker = tracker_test_lock();
    let app = tauri::test::mock_app();
    let handle = app.handle().clone();
    clear_capture_for_test();
    let _ = session::stop_with_phase(&handle, session::StopReason::User, VcPhase::Idle);
    let _ = take_current_utterance();
    turn_tracker().current.take();
    let states = capture_events(&app, "vc-state");
    let transcripts = capture_events(&app, "vc-transcript-ready");

    let entered = new_gate();
    let release = new_gate();
    let exited = new_gate();
    let (worker, frame_tx) = listen::spawn_test_worker_with_scorer(
        listen::ListenMode::Ptt,
        Arc::new(|_| {}),
        Arc::new(|_, _, _| {}),
        Box::new(GateScorer {
            entered: Arc::clone(&entered),
            release: Arc::clone(&release),
            exited: Arc::clone(&exited),
        }),
    );
    for _ in 0..3 {
        frame_tx.send(vec![1000_i16; 512]).expect("投帧");
    }
    wait_gate(&entered, "聆听线程进入评分");
    set_current_utterance("utt-cancel-finalize");
    {
        let mut st = capture_state();
        st.active = Some(Active {
            id: 91,
            mode: listen::ListenMode::Ptt,
            worker: Some(worker),
            level_stop: None,
            timer_stop: None,
            started_at: Instant::now(),
        });
    }
    let phase = release_sync(&handle).expect("松开应进入收口");
    assert!(matches!(phase, VcPhase::Finalizing));
    let cancelled = cancel_sync(&handle).expect("取消应成功");
    assert!(matches!(cancelled, VcPhase::Cancelled));
    drop(frame_tx);
    open_gate(&release);
    wait_gate(&exited, "收口 worker 退出");
    wait_finalize_released();
    assert_eq!(
        state_phases(&states),
        vec!["finalizing".to_string(), "cancelled".to_string()],
        "取消只广播一次 Cancelled，迟到收口不得再发终态"
    );
    assert!(
        transcripts
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_empty(),
        "取消后不得再发转录事件"
    );
    assert!(turn_snapshot().is_none(), "取消后不得登记在途回合");
    let st = capture_state();
    assert!(!st.finalizing && !st.cancel_finalize && st.active.is_none());
    drop(st);
    let _ = take_current_utterance();
}

/// 收口超时：不阻塞收口闸，报 vad_unavailable、清当前句并静默分离卡住的旧 worker
#[test]
fn finalize_timeout_detaches_stuck_worker_and_reports_vad_unavailable() {
    let _tracker = tracker_test_lock();
    let app = tauri::test::mock_app();
    let handle = app.handle().clone();
    clear_capture_for_test();
    let _ = session::stop_with_phase(&handle, session::StopReason::User, VcPhase::Idle);
    let _ = take_current_utterance();
    let states = capture_events(&app, "vc-state");

    let entered = new_gate();
    let release = new_gate();
    let exited = new_gate();
    let emitted = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let emitted_sink = Arc::clone(&emitted);
    let events: listen::ListenEventSink = Arc::new(move |_event| {
        emitted_sink.fetch_add(1, Ordering::SeqCst);
    });
    let partial_seen = Arc::new(Mutex::new(0usize));
    let partial_capture = Arc::clone(&partial_seen);
    let partials: listen::PartialFn = Arc::new(move |_, _, _| {
        *partial_capture.lock().unwrap_or_else(|e| e.into_inner()) += 1;
    });
    let (worker, frame_tx) = listen::spawn_test_worker_with_scorer(
        listen::ListenMode::Ptt,
        events,
        partials,
        Box::new(GateScorer {
            entered: Arc::clone(&entered),
            release: Arc::clone(&release),
            exited: Arc::clone(&exited),
        }),
    );
    frame_tx.send(vec![1000_i16; 512]).expect("投帧");
    wait_gate(&entered, "聆听线程进入评分");
    set_current_utterance("utt-finalize-timeout");
    {
        let mut st = capture_state();
        st.active = Some(Active {
            id: 92,
            mode: listen::ListenMode::Ptt,
            worker: Some(worker),
            level_stop: None,
            timer_stop: None,
            started_at: Instant::now(),
        });
    }
    set_finalize_wait_override_ms_for_test(500);
    let started = Instant::now();
    let phase = release_sync(&handle).expect("松开应进入收口");
    assert!(matches!(phase, VcPhase::Finalizing));
    wait_finalize_released();
    set_finalize_wait_override_ms_for_test(0);
    let waited = started.elapsed();
    assert!(
        waited >= Duration::from_millis(300),
        "应先等待聆听线程回传终段超时而非立即分离：{waited:?}"
    );
    assert!(
        waited < Duration::from_secs(3),
        "超时分离不得被卡死的聆听线程阻塞：{waited:?}"
    );
    {
        let seen = states.lock().unwrap_or_else(|e| e.into_inner());
        assert_eq!(
            seen.len(),
            2,
            "收口超时只应有 finalizing 与 error 两条状态：{seen:?}"
        );
        assert_eq!(seen[0]["phase"], "finalizing");
        assert_eq!(seen[1]["phase"], "error");
        assert_eq!(seen[1]["code"], "vad_unavailable");
        assert!(seen[1]["message"]
            .as_str()
            .is_some_and(|message| message.contains("收口超时")));
    }
    assert!(
        session::current_utterance_id().is_none(),
        "超时分离必须清掉当前句"
    );
    let st = capture_state();
    assert!(!st.finalizing && !st.cancel_finalize && st.active.is_none());
    drop(st);
    drop(frame_tx);
    open_gate(&release);
    wait_gate(&exited, "旧聆听线程退出");
    assert_eq!(
        emitted.load(Ordering::SeqCst),
        0,
        "detach 后旧线程事件必须静默"
    );
    assert_eq!(
        *partial_seen.lock().unwrap_or_else(|e| e.into_inner()),
        0,
        "detach 后旧线程临时字必须静默"
    );
}
