use super::*;

/// 测试钩子：装一段假录音会话（无真实采集设备也能验关闭开关取消录音）
pub(crate) fn install_active_for_test() {
    let (level_tx, _level_rx) = mpsc::channel::<()>();
    capture_state().active = Some(Active {
        id: 0,
        mode: listen::ListenMode::Ptt,
        worker: None,
        level_stop: Some(level_tx),
        timer_stop: None,
        started_at: Instant::now(),
    });
}

/// 测试钩子：当前是否存在占位录音会话
pub(crate) fn active_for_test() -> bool {
    capture_state().active.is_some()
}

/// 测试钩子：清理占位录音/收口状态，避免跨测试污染全局单活采集
pub(crate) fn clear_capture_for_test() {
    let mut st = capture_state();
    st.active = None;
    st.finalizing = false;
    st.cancel_finalize = false;
}

/// 当前在途回合快照（测试用）
#[derive(Clone, Debug)]
pub(crate) struct TurnSnapshot {
    pub(crate) turn_id: String,
    pub(crate) session_id: Option<String>,
}

pub(crate) fn turn_snapshot() -> Option<TurnSnapshot> {
    turn_tracker().current.as_ref().map(|turn| TurnSnapshot {
        turn_id: turn.turn_id.clone(),
        session_id: turn.session_id.clone(),
    })
}

/// 测试串行锁：全局在途回合表是进程单例，跨模块测试改它时共用此锁
pub(crate) fn tracker_test_lock() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

/// 测试钩子：装上一条在途回合（可选直接绑定会话），返回 turnId 供后续清理
pub(crate) fn track_turn_for_test(turn_id: &str, session_id: Option<&str>) {
    let mut tracker = turn_tracker();
    tracker.track(turn_id, Instant::now());
    if let Some(sid) = session_id {
        tracker.bind_with_match(turn_id, sid);
    }
}

static FINALIZE_WAIT_OVERRIDE_MS: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);

/// 测试覆写收口等待超时（毫秒）；0 表示沿用生产常量
pub(crate) fn finalize_wait_timeout() -> Duration {
    match FINALIZE_WAIT_OVERRIDE_MS.load(Ordering::SeqCst) {
        0 => super::FINALIZE_WAIT_TIMEOUT,
        ms => Duration::from_millis(ms),
    }
}

pub(crate) fn set_finalize_wait_override_ms_for_test(ms: u64) {
    FINALIZE_WAIT_OVERRIDE_MS.store(ms, Ordering::SeqCst);
}

static STOP_CAPTURE_PROBE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
static STOP_CAPTURE_PROBE_ARMED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// 测试探针：进入停止免提会话时记录采集锁是否已释放（try_lock 结果立即释放）
pub(crate) fn probe_stop_with_phase_capture_free() {
    if STOP_CAPTURE_PROBE_ARMED.swap(false, Ordering::SeqCst) {
        let value = if CAPTURE.try_lock().is_ok() { 1 } else { 2 };
        STOP_CAPTURE_PROBE.store(value, Ordering::SeqCst);
    }
}

pub(crate) fn reset_stop_probe_for_test() {
    STOP_CAPTURE_PROBE.store(0, Ordering::SeqCst);
    STOP_CAPTURE_PROBE_ARMED.store(true, Ordering::SeqCst);
}

pub(crate) fn take_stop_probe_for_test() -> Option<bool> {
    STOP_CAPTURE_PROBE_ARMED.store(false, Ordering::SeqCst);
    match STOP_CAPTURE_PROBE.swap(0, Ordering::SeqCst) {
        1 => Some(true),
        2 => Some(false),
        _ => None,
    }
}
