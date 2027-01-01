//! D-9 鼠标抢占：语音回合在途时检测用户移动鼠标并停止当前轮。
//!
//! 仅对已绑定在途语音回合生效；工具执行期间、确认/提问等待期间不采样，恢复
//! 采样时重置基线并丢弃一次采样，避免机器人自己的光标移动触发暂停。触发后
//! 调既有语音停止路径（`bot_stop_for_voice`），向浮窗发 `vc-paused` 并审计
//! `vc.paused`。

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Mutex, OnceLock};
use std::thread::JoinHandle;
use std::time::Duration;

use tauri::{AppHandle, Emitter, Runtime};

use crate::audit::AuditLevel;

/// 鼠标位移阈值（屏幕像素）：严格大于该距离才视为用户在操作鼠标
pub(crate) const MOUSE_PREEMPT_DISTANCE_PX: f64 = 24.0;
/// 光标采样间隔（毫秒）
pub(crate) const MOUSE_PREEMPT_POLL_MS: u64 = 250;

/// 正在执行的工具数（模型循环与快车道工具调用边界维护）
static TOOLS_IN_FLIGHT: AtomicUsize = AtomicUsize::new(0);
/// 正在等待用户应答的确认/提问数（等待方守卫维护）
static USER_WAITS: AtomicUsize = AtomicUsize::new(0);

/// 工具执行期门控守卫：Drop 递减，异常路径也不会泄漏计数
pub(crate) struct ToolActivityGuard;

impl Drop for ToolActivityGuard {
    fn drop(&mut self) {
        TOOLS_IN_FLIGHT.fetch_sub(1, Ordering::SeqCst);
    }
}

/// 标记一次工具执行开始（守卫 Drop 时结束）
pub(crate) fn tool_started() -> ToolActivityGuard {
    TOOLS_IN_FLIGHT.fetch_add(1, Ordering::SeqCst);
    ToolActivityGuard
}

/// 确认/提问等待期门控守卫：Drop 递减
pub(crate) struct UserWaitGuard;

impl Drop for UserWaitGuard {
    fn drop(&mut self) {
        USER_WAITS.fetch_sub(1, Ordering::SeqCst);
    }
}

/// 标记一次用户应答等待开始（守卫 Drop 时结束）
pub(crate) fn user_wait_started() -> UserWaitGuard {
    USER_WAITS.fetch_add(1, Ordering::SeqCst);
    UserWaitGuard
}

/// 当前没有工具在执行、没有确认/提问等待且不在录音/收口时门控才打开
fn preempt_gate_open() -> bool {
    TOOLS_IN_FLIGHT.load(Ordering::SeqCst) == 0
        && USER_WAITS.load(Ordering::SeqCst) == 0
        && !crate::voice::capture_in_progress()
}

/// 纯位移判定：欧氏距离严格大于阈值（平方比较避免浮点边界误差）
pub(crate) fn displacement_exceeded(prev: (f64, f64), cur: (f64, f64)) -> bool {
    let dx = cur.0 - prev.0;
    let dy = cur.1 - prev.1;
    dx * dx + dy * dy > MOUSE_PREEMPT_DISTANCE_PX * MOUSE_PREEMPT_DISTANCE_PX
}

/// 位移检测器：reset 后先以当前光标重置基线，再丢弃一次采样，之后才开始判定。
/// 这样工具执行/确认等待结束后的首两个采样不会因机器人自身光标移动误触发。
#[derive(Debug, Default)]
pub(crate) struct PreemptDetector {
    last: Option<(f64, f64)>,
    discard_next: bool,
}

impl PreemptDetector {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// 重置基线并在下一次采样时丢弃一次（工具/等待结束或读取失败时调用）
    pub(crate) fn reset(&mut self) {
        self.last = None;
        self.discard_next = true;
    }

    /// 喂入一次光标位置：返回是否应触发抢占
    pub(crate) fn observe(&mut self, pos: (f64, f64)) -> bool {
        let Some(prev) = self.last else {
            self.last = Some(pos);
            return false;
        };
        if self.discard_next {
            self.discard_next = false;
            self.last = Some(pos);
            return false;
        }
        let moved = displacement_exceeded(prev, pos);
        self.last = Some(pos);
        moved
    }
}

type CursorProvider = Box<dyn FnMut() -> Result<(f64, f64), String> + Send>;
type GateFn = Box<dyn Fn() -> bool + Send>;
type TriggerFn = Box<dyn FnOnce() + Send>;

/// 轮询主体：每 interval 采样一次；门控关闭时重置检测器，触发一次即退出
fn run_monitor_loop(
    stop_rx: mpsc::Receiver<()>,
    interval: Duration,
    mut cursor: CursorProvider,
    gate: GateFn,
    on_trigger: TriggerFn,
) {
    let mut detector = PreemptDetector::new();
    loop {
        match stop_rx.recv_timeout(interval) {
            Ok(()) | Err(RecvTimeoutError::Disconnected) => return,
            Err(RecvTimeoutError::Timeout) => {}
        }
        if !gate() {
            detector.reset();
            continue;
        }
        match cursor() {
            Ok(pos) => {
                if detector.observe(pos) {
                    on_trigger();
                    return;
                }
            }
            Err(e) => {
                log::debug!(target: "vc::override", "读取鼠标位置失败，重置抢占基线：{e}");
                detector.reset();
            }
        }
    }
}

/// 启动监控线程：返回停止信号发送端与线程句柄（drop 发送端即停）
fn spawn_monitor_thread(
    interval: Duration,
    cursor: CursorProvider,
    gate: GateFn,
    on_trigger: TriggerFn,
) -> (mpsc::Sender<()>, JoinHandle<()>) {
    let (stop_tx, stop_rx) = mpsc::channel::<()>();
    let join = std::thread::spawn(move || {
        run_monitor_loop(stop_rx, interval, cursor, gate, on_trigger);
    });
    (stop_tx, join)
}

struct MonitorHandle {
    turn_id: String,
    stop_tx: Option<mpsc::Sender<()>>,
    join: Option<JoinHandle<()>>,
}

impl MonitorHandle {
    fn stop(mut self) {
        drop(self.stop_tx.take());
        if let Some(join) = self.join.take() {
            if join.thread().id() != std::thread::current().id() {
                let _ = join.join();
            }
        }
    }
}

static MONITOR: OnceLock<Mutex<Option<MonitorHandle>>> = OnceLock::new();

fn monitor_slot() -> &'static Mutex<Option<MonitorHandle>> {
    MONITOR.get_or_init(|| Mutex::new(None))
}

/// 命中条件：未指定 turnId 时停任意；指定时只停同一回合
fn stop_matches(current: &str, target: Option<&str>) -> bool {
    match target {
        None => true,
        Some(tid) => current == tid,
    }
}

fn trigger_mouse_pause<R: Runtime>(app: &AppHandle<R>, turn_id: &str, session_id: &str) {
    if let Err(e) = crate::bot::bot_stop_for_voice(app, Some(session_id.to_string())) {
        log::warn!(target: "vc::override", "鼠标抢占停止语音回合失败：{e}");
    }
    let _ = app.emit_to(
        "vc-pill",
        "vc-paused",
        serde_json::json!({ "reason": "mouse", "turnId": turn_id }),
    );
    crate::audit::write_event(
        app,
        AuditLevel::Info,
        "vc.paused",
        &[
            ("turn", turn_id.to_string()),
            ("session", session_id.to_string()),
            ("reason", "mouse".to_string()),
        ],
    );
}

/// 为一条已绑定语音回合启动鼠标抢占轮询（新回合开始时先停掉旧轮询）
pub(crate) fn start<R: Runtime>(app: &AppHandle<R>, turn_id: &str, session_id: &str) {
    stop(None);
    let app2 = app.clone();
    let tid = turn_id.to_string();
    let sid = session_id.to_string();
    let gate_sid = sid.clone();
    let gate: GateFn =
        Box::new(move || preempt_gate_open() && crate::voice::tracked_session_matches(&gate_sid));
    let trigger_tid = tid.clone();
    let trigger_sid = sid.clone();
    let on_trigger: TriggerFn = Box::new(move || {
        trigger_mouse_pause(&app2, &trigger_tid, &trigger_sid);
    });
    let (stop_tx, join) = spawn_monitor_thread(
        Duration::from_millis(MOUSE_PREEMPT_POLL_MS),
        Box::new(crate::ui::cursor_position),
        gate,
        on_trigger,
    );
    let mut slot = monitor_slot().lock().unwrap_or_else(|p| p.into_inner());
    *slot = Some(MonitorHandle {
        turn_id: tid.clone(),
        stop_tx: Some(stop_tx),
        join: Some(join),
    });
    drop(slot);
    // 绑定与终态并发时可能已错过 stop：再核一次在途归属，避免线程残留
    if !crate::voice::tracked_session_matches(session_id) {
        stop(Some(&tid));
    }
}

/// 停止鼠标抢占轮询并等待线程退出；`turn_id` 指定时只在正监控该回合时生效
pub(crate) fn stop(turn_id: Option<&str>) {
    let handle = {
        let mut slot = monitor_slot().lock().unwrap_or_else(|p| p.into_inner());
        let matching = slot
            .as_ref()
            .is_some_and(|h| stop_matches(&h.turn_id, turn_id));
        if matching {
            slot.take()
        } else {
            None
        }
    };
    if let Some(handle) = handle {
        handle.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    use std::sync::atomic::AtomicBool;
    use std::sync::Arc;

    #[test]
    fn displacement_threshold_is_strictly_greater_than_24px() {
        assert!(!displacement_exceeded((0.0, 0.0), (24.0, 0.0)));
        assert!(displacement_exceeded((0.0, 0.0), (24.5, 0.0)));
        assert!(!displacement_exceeded((0.0, 0.0), (16.0, 16.0)));
        assert!(displacement_exceeded((0.0, 0.0), (17.0, 17.0)));
        assert!(displacement_exceeded((10.0, 10.0), (-15.0, 10.0)));
    }

    #[test]
    fn detector_resets_baseline_and_discards_one_sample() {
        let mut detector = PreemptDetector::new();
        assert!(!detector.observe((0.0, 0.0)));
        assert!(!detector.observe((10.0, 0.0)));
        assert!(detector.observe((40.0, 0.0)));
        detector.reset();
        assert!(!detector.observe((100.0, 100.0)), "重置后首采样只做基线");
        assert!(
            !detector.observe((200.0, 100.0)),
            "重置后第二次采样丢弃，不因机器人自身移位触发"
        );
        assert!(
            !detector.observe((220.0, 100.0)),
            "恢复判定后 20px 不超过阈值"
        );
        assert!(detector.observe((250.0, 100.0)), "超过 24px 必须触发");
    }

    #[test]
    fn stop_matches_filters_turn_id() {
        assert!(stop_matches("t1", None));
        assert!(stop_matches("t1", Some("t1")));
        assert!(!stop_matches("t1", Some("t2")));
    }

    fn wait_until(mut pred: impl FnMut() -> bool) -> bool {
        for _ in 0..100 {
            if pred() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        pred()
    }

    fn provider_from(points: Vec<(f64, f64)>) -> CursorProvider {
        let queue = Arc::new(Mutex::new(VecDeque::from(points)));
        let last = Arc::new(Mutex::new((0.0, 0.0)));
        Box::new(move || {
            let next = queue.lock().unwrap_or_else(|p| p.into_inner()).pop_front();
            if let Some(p) = next {
                *last.lock().unwrap_or_else(|p| p.into_inner()) = p;
                Ok(p)
            } else {
                Ok(*last.lock().unwrap_or_else(|p| p.into_inner()))
            }
        })
    }

    #[test]
    fn monitor_thread_ignores_moves_while_gate_closed_then_triggers_once() {
        let gate = Arc::new(AtomicBool::new(false));
        let gate_for_loop = gate.clone();
        let triggered = Arc::new(AtomicUsize::new(0));
        let triggered_for_loop = triggered.clone();
        let (stop_tx, join) = spawn_monitor_thread(
            Duration::from_millis(10),
            provider_from(vec![
                (0.0, 0.0),
                (50.0, 0.0),
                (100.0, 0.0),
                (100.0, 0.0),
                (100.0, 0.0),
                (100.0, 0.0),
                (150.0, 0.0),
                (200.0, 0.0),
            ]),
            Box::new(move || gate_for_loop.load(Ordering::SeqCst)),
            Box::new(move || {
                triggered_for_loop.fetch_add(1, Ordering::SeqCst);
            }),
        );
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(
            triggered.load(Ordering::SeqCst),
            0,
            "门控关闭时位移不得触发抢占"
        );
        gate.store(true, Ordering::SeqCst);
        assert!(
            wait_until(|| triggered.load(Ordering::SeqCst) == 1),
            "门控打开且位移超过阈值必须触发一次抢占"
        );
        drop(stop_tx);
        join.join().expect("监控线程必须可正常退出");
        std::thread::sleep(Duration::from_millis(30));
        assert_eq!(
            triggered.load(Ordering::SeqCst),
            1,
            "一次回合只触发一次抢占"
        );
    }

    #[test]
    fn monitor_thread_stops_promptly_while_gated() {
        let (stop_tx, join) = spawn_monitor_thread(
            Duration::from_millis(10),
            provider_from(vec![(0.0, 0.0)]),
            Box::new(|| false),
            Box::new(|| panic!("门控关闭时不应触发")),
        );
        drop(stop_tx);
        join.join().expect("停止信号必须立即唤醒并结束监控线程");
    }

    #[test]
    fn tool_and_wait_guards_keep_gate_closed_until_drop() {
        let tools_before = TOOLS_IN_FLIGHT.load(Ordering::SeqCst);
        let waits_before = USER_WAITS.load(Ordering::SeqCst);
        {
            let _tool = tool_started();
            assert!(
                TOOLS_IN_FLIGHT.load(Ordering::SeqCst) > tools_before,
                "工具守卫必须递增在途计数"
            );
            assert!(!preempt_gate_open(), "工具执行期间门控必须关闭");
            let _wait = user_wait_started();
            assert!(
                USER_WAITS.load(Ordering::SeqCst) > waits_before,
                "等待守卫必须递增在途计数"
            );
            assert!(!preempt_gate_open(), "确认/提问等待期间门控必须关闭");
        }
        {
            let _wait = user_wait_started();
            assert!(!preempt_gate_open(), "提问等待期间门控必须关闭");
        }
    }

    #[test]
    fn capture_in_progress_keeps_preempt_gate_closed() {
        let _tracker = crate::voice::tracker_test_lock();
        crate::voice::install_active_for_test();
        assert!(!preempt_gate_open(), "录音或收口期间鼠标抢占门控必须关闭");
        crate::voice::clear_capture_for_test();
        assert_eq!(
            preempt_gate_open(),
            TOOLS_IN_FLIGHT.load(Ordering::SeqCst) == 0 && USER_WAITS.load(Ordering::SeqCst) == 0,
            "录音结束后门控只受工具/等待计数约束"
        );
    }

    #[test]
    fn start_stop_cycles_leave_no_monitor_thread() {
        let _tracker = crate::voice::tracker_test_lock();
        let app = tauri::test::mock_app();
        let handle = app.handle().clone();
        for i in 0..20 {
            let turn = format!("turn-monitor-{i}");
            crate::voice::track_turn_for_test(&turn, Some("sess-monitor"));
            let _gate = tool_started();
            start(&handle, &turn, "sess-monitor");
            assert!(
                monitor_slot()
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .is_some(),
                "启动后必须有监控句柄"
            );
            stop(Some("other-turn"));
            assert!(
                monitor_slot()
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .is_some(),
                "指定回合不匹配时不得误停"
            );
            stop(Some(&turn));
            assert!(
                monitor_slot()
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .is_none(),
                "停止后监控句柄必须清空，无残留线程"
            );
            crate::voice::discard_tracked_turn(&handle, &turn);
        }
    }

    #[test]
    fn mouse_pause_stops_turn_emits_pill_event_and_audits() {
        use tauri::Manager;
        let _tracker = crate::voice::tracker_test_lock();
        let app = tauri::test::mock_app();
        app.manage(crate::app_state::AppState::default());
        let handle = app.handle().clone();
        crate::voice::track_turn_for_test("turn-mouse", Some("sess-mouse"));
        trigger_mouse_pause(&handle, "turn-mouse", "sess-mouse");
        let map = crate::app_state::pending_stops(&handle);
        assert!(
            map.lock()
                .unwrap_or_else(|e| e.into_inner())
                .contains_key("sess-mouse"),
            "鼠标抢占必须走语音停止路径"
        );
        let log = std::fs::read_to_string(crate::db::data_dir(&handle).join("bot.log"))
            .unwrap_or_default();
        assert!(
            log.contains("vc.paused") && log.contains("mouse") && log.contains("turn-mouse"),
            "鼠标抢占必须审计 vc.paused（reason/turn）：{log}"
        );
        crate::voice::discard_tracked_turn(&handle, "turn-mouse");
    }

    #[test]
    fn mouse_preempt_hooks_are_wired_into_loop_waits_and_turn_lifecycle() {
        let src = include_str!("override.rs");
        let trigger = src
            .split("fn trigger_mouse_pause")
            .nth(1)
            .and_then(|s| s.split("pub(crate) fn start").next())
            .expect("trigger_mouse_pause 必须存在");
        for needle in [
            "bot_stop_for_voice",
            "\"vc-paused\"",
            "vc.paused",
            "\"mouse\"",
        ] {
            assert!(trigger.contains(needle), "鼠标抢占触发必须包含 {needle}");
        }
        assert!(trigger.contains("\"vc-pill\""), "vc-paused 只发 vc-pill");

        let voice = include_str!("../voice/mod.rs");
        let bind = voice
            .split("pub(crate) fn bind_tracked_turn")
            .nth(1)
            .and_then(|s| s.split("static VOICE_TURNS").next())
            .expect("bind_tracked_turn 必须存在");
        assert!(
            bind.contains("r#override::start(app, turn_id, session_id)"),
            "语音回合绑定后必须启动鼠标抢占轮询"
        );
        assert!(
            bind.contains("!stop_now"),
            "绑定即停的回合不得启动鼠标抢占轮询"
        );
        let end = voice
            .split("fn end_tracked_turn")
            .nth(1)
            .and_then(|s| s.split("struct Active").next())
            .expect("end_tracked_turn 必须存在");
        assert!(
            end.contains("r#override::stop(Some(turn_id))"),
            "回合终态清理必须停止该回合轮询线程"
        );
        let note = voice
            .split("pub(crate) fn note_bot_turn_status")
            .nth(1)
            .and_then(|s| s.split("pub(crate) fn clear_tracked_turn").next())
            .expect("note_bot_turn_status 必须存在");
        assert!(
            note.contains("r#override::stop(Some(&turn_id))"),
            "模型循环终态必须停止鼠标抢占轮询线程"
        );
        let clear = voice
            .split("pub(crate) fn clear_tracked_turn")
            .nth(1)
            .and_then(|s| s.split("pub fn vc_state").next())
            .expect("clear_tracked_turn 必须存在");
        assert!(
            clear.contains("r#override::stop(None)"),
            "关闭语音操控必须停止所有鼠标抢占轮询"
        );

        let session = include_str!("../voice/session.rs");
        let stop_session = session
            .split("pub(crate) fn stop_with_phase")
            .nth(1)
            .and_then(|s| s.split("pub(crate) fn stop_for_exit").next())
            .expect("stop_with_phase 必须存在");
        assert!(
            stop_session.contains("r#override::stop(None)"),
            "免提退出必须停止鼠标抢占轮询"
        );

        let core = include_str!("../bot_model_loop/core.rs");
        let tool_pos = core
            .find("r#override::tool_started()")
            .expect("模型循环工具调用边界必须置工具执行门控");
        let exec_pos = core[tool_pos..]
            .find("execute_tool(")
            .map(|i| tool_pos + i)
            .expect("工具门控必须在 execute_tool 之前");
        let drop_pos = core[tool_pos..]
            .find("drop(tool_activity)")
            .map(|i| tool_pos + i)
            .expect("工具执行结束必须释放门控");
        assert!(
            tool_pos < exec_pos && exec_pos < drop_pos,
            "工具门控必须覆盖 execute_tool 调用区间"
        );

        for (name, src) in [
            (
                "confirm_meta.rs",
                include_str!("../bot_slash/confirm_meta.rs"),
            ),
            ("ask_engine.rs", include_str!("../ask_engine.rs")),
            ("elicit.rs", include_str!("../bot/mcp/elicit.rs")),
        ] {
            assert!(
                src.contains("user_wait_started()"),
                "{name} 的确认/提问等待必须置等待门控"
            );
        }

        let fastpath = include_str!("fastpath.rs");
        let body = fastpath
            .split("pub(crate) async fn try_voice_fast_path")
            .nth(1)
            .and_then(|s| s.split("#[cfg(test)]").next())
            .expect("try_voice_fast_path 必须存在");
        assert!(
            body.contains("tool_started()") && body.contains("drop(tool_activity)"),
            "快车道工具调用也必须置工具执行门控，避免自触发暂停"
        );
    }
}
