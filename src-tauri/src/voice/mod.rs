//! 语音内核的管理者：按住说话（PTT）的采集 → VAD 裁剪 → 识别缝 → 转录事件。
//!
//! 状态机（与设计 §4.3 对应；切片 1 的可落地子集）：
//! `idle → recording → finalizing → idle`，任意态可 error / cancelled 回 idle。
//! 事件统一走 `vc-state`（前端胶囊六态的依据）；转录完成后发
//! `vc-transcript-ready`（`{ turnId, text }`，浮窗据此绑定本轮与过滤迟到事件）
//!——前端把它当作一条待发送的指令文本（走聊天发送链，runner 的语音口径闸
//! 与差分反馈全部生效）。
//!
//! **切片边界**：`asr::transcribe` 在 DSP 落地前恒 Err（见 asr.rs）——按下 /
//! 采集 / VAD / 事件链路全部真实可用，识别未就绪时胶囊转错误态并给出
//! 「去设置下载」的行动指引，不静默、不假装成功。
//!
//! 单活：同一时刻至多一个录音会话（`Active` 占位）；`vc_press` 重复按下
//! 幂等保持录音中。60 秒上限自动收口（voice-input 方案同口径）。

use std::sync::atomic::Ordering;
use std::sync::mpsc;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use tauri::{AppHandle, Emitter};

use crate::error::{CommandError, CommandResult};
mod asr;
mod audio;
pub(crate) mod hotkey;
pub(crate) mod models;
pub(crate) mod permission;
pub(crate) mod pill;
mod pill_native;
mod vad;

/// 单段录音上限（秒）：到点自动收口（voice-input 方案同口径）
const MAX_RECORD_SECS: u64 = 60;
/// 电平广播间隔（毫秒）：约 20Hz，波形跟手又不刷事件
const LEVEL_EMIT_INTERVAL_MS: u64 = 50;
/// 转录已发出但会话尚未绑定的等待上限：超时视为握手失败，允许重新录音
const TURN_BIND_TIMEOUT_SECS: u64 = 10;

/// 胶囊可见的内核状态
#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "snake_case", tag = "phase")]
pub enum VcPhase {
    Idle,
    Recording,
    Finalizing,
    Error { code: String, message: String },
    Cancelled,
}

/// 识别完成事件载荷：turnId 标识本轮语音指令，浮窗按它过滤迟到事件
#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct VcTranscriptReady {
    pub(crate) turn_id: String,
    pub(crate) text: String,
}

/// 录音电平事件载荷：level ∈ [0,1]
#[derive(Clone, serde::Serialize)]
pub(crate) struct VcLevel {
    pub(crate) level: f32,
}

/// 一次语音回合的在途登记：识别完成即建立，模型循环终态 / 前端回执清理
#[derive(Clone, Debug)]
struct TrackedTurn {
    turn_id: String,
    session_id: Option<String>,
    created_at: Instant,
}

/// 按下热键时的裁决：停止在途回合 / 等会话绑定 / 开始新录音
#[derive(Clone, Debug, PartialEq, Eq)]
enum PressDecision {
    Stop(String),
    IgnorePendingTurn,
    Record,
}

#[derive(Default)]
struct TurnTracker {
    current: Option<TrackedTurn>,
}

impl TurnTracker {
    fn track(&mut self, turn_id: &str, now: Instant) {
        self.current = Some(TrackedTurn {
            turn_id: turn_id.to_string(),
            session_id: None,
            created_at: now,
        });
    }

    fn bind(&mut self, turn_id: &str, session_id: &str) {
        if session_id.trim().is_empty() {
            return;
        }
        if let Some(turn) = self.current.as_mut() {
            if turn.turn_id == turn_id {
                turn.session_id = Some(session_id.to_string());
            }
        }
    }

    fn end(&mut self, turn_id: &str) {
        if self
            .current
            .as_ref()
            .is_some_and(|turn| turn.turn_id == turn_id)
        {
            self.current = None;
        }
    }

    fn terminal_status(&mut self, session_id: Option<&str>, status: &str) {
        if status == "running" || status == "settling" {
            return;
        }
        let Some(sid) = session_id else {
            return;
        };
        if self
            .current
            .as_ref()
            .is_some_and(|turn| turn.session_id.as_deref() == Some(sid))
        {
            self.current = None;
        }
    }

    fn decide_press(&mut self, now: Instant) -> PressDecision {
        let Some(turn) = self.current.as_ref() else {
            return PressDecision::Record;
        };
        if let Some(sid) = &turn.session_id {
            return PressDecision::Stop(sid.clone());
        }
        if now.saturating_duration_since(turn.created_at)
            >= Duration::from_secs(TURN_BIND_TIMEOUT_SECS)
        {
            self.current = None;
            return PressDecision::Record;
        }
        PressDecision::IgnorePendingTurn
    }

    fn clear(&mut self) {
        self.current = None;
    }
}

static TURN: Mutex<TurnTracker> = Mutex::new(TurnTracker { current: None });

fn turn_tracker() -> std::sync::MutexGuard<'static, TurnTracker> {
    TURN.lock().unwrap_or_else(|e| e.into_inner())
}

struct Active {
    /// 采集帧接收端（流本体在专属线程里，kill 发送端 drop 即停）
    rx: Option<mpsc::Receiver<Vec<i16>>>,
    /// 停止信号发送端：drop = 常驻线程收尾 = 流停
    kill: Option<mpsc::Sender<()>>,
    /// 电平广播线程停止信号：drop = 线程收尾并补发 0 电平
    level_stop: Option<mpsc::Sender<()>>,
    started_at: Instant,
}

/// 进程级单活录音（全局唯一：一次只允许一个麦克风会话）
static ACTIVE: Mutex<Option<Active>> = Mutex::new(None);

fn emit_state<R: tauri::Runtime>(app: &AppHandle<R>, phase: &VcPhase) {
    let _ = app.emit("vc-state", phase);
}

/// PTT 热键事件队列：按下/松开按到达顺序串行处理。
///
/// 每次热键事件各自 `spawn` 时，按下侧的前置检查/建流可能慢于松开侧到达，
/// 松开先执行会报「没有进行中的语音会话」，紧接着按下又成功建流留下悬空
/// 录音会话（下一次按下报「已有语音会话进行中」）。单队列单线程保证顺序。
static PTT_TX: OnceLock<mpsc::Sender<bool>> = OnceLock::new();

/// 全局热键入口：按到达顺序把「按下/松开」投进串行队列。
pub(crate) fn ptt_hotkey(app: &tauri::AppHandle, pressed: bool) {
    let tx = PTT_TX.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<bool>();
        let worker_app = app.clone();
        std::thread::spawn(move || {
            for pressed in rx {
                let r = if pressed {
                    press_sync(&worker_app)
                } else {
                    release_sync(&worker_app)
                };
                if let Err(e) = r {
                    log::warn!(target: "voice", "PTT 热键处理失败：{e}");
                }
            }
        });
        tx
    });
    if let Err(e) = tx.send(pressed) {
        log::warn!(target: "voice", "PTT 事件入队失败：{e}");
    }
}

/// 按下热键（开始录音）。前置检查按序快速失败：
/// 功能开关 → UI 自动化总开关 → 模型就绪 → 麦克风权限 → 无并发会话 → 采集打开。
#[tauri::command]
pub async fn vc_press<R: tauri::Runtime>(app: AppHandle<R>) -> CommandResult<VcPhase> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || press_sync(&app2))
        .await
        .map_err(|e| CommandError::IoError(format!("语音按下任务失败：{e}")))?
}

fn press_sync<R: tauri::Runtime>(app: &AppHandle<R>) -> CommandResult<VcPhase> {
    // 前置失败统一「发错误态 + 上抛」：胶囊即时转错误并给行动指引，
    // 命令层同时拿到 Err（两条通道一个真相）
    fn precondition_fail<R: tauri::Runtime>(
        app: &AppHandle<R>,
        code: &str,
        message: &str,
    ) -> CommandError {
        let phase = VcPhase::Error {
            code: code.into(),
            message: message.to_string(),
        };
        emit_state(app, &phase);
        CommandError::Internal(message.to_string())
    }
    // 每次按下把浮窗锚定到鼠标所在显示器（录音与回复期间不再随鼠标跳屏；
    // 前置检查失败转错误态时卡片也出现在当前屏）
    crate::voice::pill::anchor_to_cursor(app);
    // 上一轮语音回合还在途：同热键按下 = 停止它，而不是开新录音
    match turn_tracker().decide_press(Instant::now()) {
        PressDecision::Record => {}
        PressDecision::IgnorePendingTurn => return Ok(VcPhase::Idle),
        PressDecision::Stop(session_id) => {
            let _ = app.emit_to("vc-pill", "vc-stop-requested", ());
            crate::bot::bot_stop(app.clone(), Some(session_id))
                .map_err(|e| CommandError::Internal(format!("停止语音回合失败：{e}")))?;
            return Ok(VcPhase::Idle);
        }
    }
    if !crate::vc::config::vc_enabled_with(app) {
        return Err(precondition_fail(
            app,
            "precondition",
            "语音操控未开启：请到 设置 › 语音操控 打开开关",
        ));
    }
    if !crate::ui::ui_enabled_with(app, &crate::ui::SystemUiTokenStore) {
        return Err(precondition_fail(
            app,
            "precondition",
            "语音操控以「允许机器人操作桌面界面」为前置：请先在 设置 › 机器人 开启",
        ));
    }
    if !models::models_ready(app) {
        return Err(precondition_fail(
            app,
            "precondition",
            "语音模型未下载：请到 设置 › 语音操控 下载语音模型",
        ));
    }
    let mic = permission::current();
    if mic != permission::MicPermission::Granted {
        return Err(precondition_fail(
            app,
            "mic_permission",
            &permission::hint_for(mic, permission::is_bundled()),
        ));
    }
    {
        let guard = ACTIVE.lock().expect("语音会话锁");
        if guard.is_some() {
            // 重复按下（热键连发/重复）：幂等保持录音中，不覆盖状态也不重开流
            let phase = VcPhase::Recording;
            emit_state(app, &phase);
            return Ok(phase);
        }
    }
    let job = audio::start_capture()
        .map_err(|e| CommandError::Internal(format!("打开麦克风失败：{e}")))?;
    let rx = job.rx;
    let kill = job.kill;
    let level = job.level;
    let level_app = app.clone();
    let (level_stop_tx, level_stop_rx) = mpsc::channel::<()>();
    std::thread::spawn(move || loop {
        let stop = match level_stop_rx.recv_timeout(Duration::from_millis(LEVEL_EMIT_INTERVAL_MS)) {
            Ok(()) | Err(mpsc::RecvTimeoutError::Disconnected) => true,
            Err(mpsc::RecvTimeoutError::Timeout) => false,
        };
        let polled = f32::from_bits(level.swap(0, Ordering::Relaxed));
        let payload = VcLevel {
            level: if stop { 0.0 } else { polled },
        };
        let _ = level_app.emit_to("vc-pill", "vc-level", payload);
        if stop {
            break;
        }
    });
    {
        let mut guard = ACTIVE.lock().expect("语音会话锁");
        *guard = Some(Active {
            rx: Some(rx),
            kill,
            level_stop: Some(level_stop_tx),
            started_at: Instant::now(),
        });
    }
    let phase = VcPhase::Recording;
    emit_state(app, &phase);
    Ok(phase)
}

/// 松开热键（结束录音并收口：停流 → VAD 裁剪 → 识别 → 发转录事件）。
/// 空语音 / 识别未就绪 / 推理失败都走 vc-error（文案给行动指引）。
#[tauri::command]
pub async fn vc_release<R: tauri::Runtime>(app: AppHandle<R>) -> CommandResult<VcPhase> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || release_sync(&app2))
        .await
        .map_err(|e| CommandError::IoError(format!("语音松开任务失败：{e}")))?
}

fn release_sync<R: tauri::Runtime>(app: &AppHandle<R>) -> CommandResult<VcPhase> {
    let active = {
        let mut guard = ACTIVE.lock().expect("语音会话锁");
        guard.take()
    };
    let Some(mut active) = active else {
        // 无进行中会话（如按下前置失败后的松开）：静默忽略，不覆盖已有的错误态
        return Ok(VcPhase::Idle);
    };
    let phase = VcPhase::Finalizing;
    emit_state(app, &phase);
    // 停采集：drop kill 发送端 → 常驻线程收尾 → 流停；rx 留着收尾帧。
    // 电平线程同时停掉，避免识别阶段继续广播 0 电平。
    active.kill = None;
    active.level_stop = None;
    let pcm: Vec<i16> = active.rx.take().map(drain_frames).unwrap_or_default();
    if active.started_at.elapsed().as_secs() >= MAX_RECORD_SECS {
        log::warn!(target: "voice", "录音达到 {MAX_RECORD_SECS}s 上限，自动收口");
    }
    let finish = |app: &AppHandle<R>, phase: VcPhase| -> VcPhase {
        emit_state(app, &phase);
        phase
    };
    // VAD 裁剪（模型缺失时裁剪降级为不裁——trim_silence 的错误路径）
    let trimmed = match vad::VadSession::load(app) {
        Ok(mut session) => vad::trim_silence(&pcm, &mut session),
        Err(e) => {
            let phase = VcPhase::Error {
                code: "vad_unavailable".into(),
                message: e,
            };
            return Ok(finish(app, phase));
        }
    };
    if trimmed.is_empty() {
        let phase = VcPhase::Error {
            code: "no_speech".into(),
            message: "没有识别到语音".into(),
        };
        return Ok(finish(app, phase));
    }
    match asr::transcribe(app, &trimmed) {
        Ok(transcript) if transcript.trim().is_empty() => {
            let phase = VcPhase::Error {
                code: "no_speech".into(),
                message: "没有识别到语音".into(),
            };
            Ok(finish(app, phase))
        }
        Ok(transcript) => {
            let turn_id = uuid::Uuid::new_v4().to_string();
            // 先登记再发事件：主窗口/热键可能在事件到达后立刻动作，不能有窗口期
            turn_tracker().track(&turn_id, Instant::now());
            let payload = VcTranscriptReady {
                turn_id,
                text: transcript,
            };
            let _ = app.emit("vc-transcript-ready", payload);
            let phase = VcPhase::Idle;
            Ok(finish(app, phase))
        }
        Err(message) => {
            let phase = VcPhase::Error {
                code: "asr_unavailable".into(),
                message,
            };
            Ok(finish(app, phase))
        }
    }
}

/// 取消（Esc / 逻辑取消）：丢弃缓冲回 idle，不产转录
#[tauri::command]
pub async fn vc_cancel<R: tauri::Runtime>(app: AppHandle<R>) -> CommandResult<VcPhase> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || cancel_sync(&app2))
        .await
        .map_err(|e| CommandError::IoError(format!("语音取消任务失败：{e}")))?
}

fn cancel_sync<R: tauri::Runtime>(app: &AppHandle<R>) -> CommandResult<VcPhase> {
    let active = {
        let mut guard = ACTIVE.lock().expect("语音会话锁");
        guard.take()
    };
    if let Some(mut active) = active {
        active.kill = None; // 常驻线程收尾，流停
        active.level_stop = None;
        // 排空残留帧（发送端已关，try_recv 很快 Err，循环自然结束）
        while active_rx_drain(&mut active).is_some() {}
    }
    let phase = VcPhase::Cancelled;
    emit_state(app, &phase);
    Ok(phase)
}

fn active_rx_drain(active: &mut Active) -> Option<Vec<i16>> {
    active.rx.as_ref().and_then(|rx| rx.try_recv().ok())
}

/// 排空采集帧通道（release 收尾用；电平走独立原子槽，不消费这里的 PCM）
fn drain_frames(rx: mpsc::Receiver<Vec<i16>>) -> Vec<i16> {
    let mut pcm = Vec::new();
    while let Ok(frame) = rx.recv_timeout(Duration::from_millis(200)) {
        pcm.extend_from_slice(&frame);
    }
    pcm
}

/// 把在一途语音回合绑定到聊天会话（只认当前在途的同一 turnId）
pub(crate) fn bind_tracked_turn(turn_id: &str, session_id: &str) {
    turn_tracker().bind(turn_id, session_id);
}

/// 主窗口把语音回合交给聊天发送链后绑定会话（只认当前在途的同一 turnId）
#[tauri::command]
pub fn vc_turn_bind(turn_id: String, session_id: String) -> CommandResult<()> {
    bind_tracked_turn(&turn_id, &session_id);
    Ok(())
}

/// 主窗口通知语音回合已结束（拒绝 / 发送失败 / 握手兜底）
#[tauri::command]
pub fn vc_turn_end(turn_id: String) -> CommandResult<()> {
    turn_tracker().end(&turn_id);
    Ok(())
}

/// 模型循环出口的终态上报：绑定的语音回合结束时清掉在途登记
pub(crate) fn note_bot_turn_status(session_id: Option<&str>, status: &str) {
    turn_tracker().terminal_status(session_id, status);
}

/// 关闭语音操控时清掉在途登记，避免重新开启后热键被旧状态占住
pub(crate) fn clear_tracked_turn() {
    turn_tracker().clear();
}

/// 当前内核状态（胶囊挂载时对齐用；事件是主通道，命令是兜底）
#[tauri::command]
pub async fn vc_state<R: tauri::Runtime>(app: AppHandle<R>) -> CommandResult<VcPhase> {
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let phase = if ACTIVE.lock().expect("语音会话锁").is_some() {
            VcPhase::Recording
        } else {
            VcPhase::Idle
        };
        emit_state(&app, &phase);
        Ok(phase)
    })
    .await
    .map_err(|e| CommandError::IoError(format!("语音状态任务失败：{e}")))?
}

#[cfg(test)]
mod tests {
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
        tracker.bind("other", "s-x");
        assert_eq!(
            tracker.decide_press(t0 + Duration::from_millis(200)),
            PressDecision::IgnorePendingTurn,
            "错 turnId 的绑定不生效"
        );
        tracker.bind("t1", "s1");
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
        tracker.bind("t2", "s2");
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
        // 未绑定超时：视为握手失败，恢复可录音，避免热键永久失效
        tracker.track("t3", t0);
        assert_eq!(
            tracker.decide_press(t0 + Duration::from_secs(TURN_BIND_TIMEOUT_SECS - 1)),
            PressDecision::IgnorePendingTurn
        );
        assert_eq!(
            tracker.decide_press(t0 + Duration::from_secs(TURN_BIND_TIMEOUT_SECS)),
            PressDecision::Record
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
        let release = src
            .split("fn release_sync")
            .nth(1)
            .and_then(|s| s.split("fn cancel_sync").next())
            .expect("release_sync 必须存在");
        let track = release
            .find("turn_tracker().track")
            .expect("识别完成必须登记在途回合");
        let emit = release.find("vc-transcript-ready").expect("必须发转录事件");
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
            "crate::voice::vc_turn_bind",
            "crate::voice::vc_turn_end",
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
        let vc_pos = body.find("vc_enabled_with").expect("必须检查功能开关");
        let ui_pos = body.find("ui_enabled").expect("必须检查 UI 自动化前置");
        let model_pos = body.find("models_ready").expect("必须检查模型就绪");
        let mic_pos = body
            .find("permission::current")
            .expect("必须检查麦克风权限");
        let active_pos = body.find("ACTIVE.lock").expect("必须检查并发会话");
        assert!(
            vc_pos < ui_pos && ui_pos < model_pos && model_pos < mic_pos && mic_pos < active_pos,
            "前置检查顺序：开关 → ui → 模型 → 麦克风权限 → 并发"
        );
    }
}
