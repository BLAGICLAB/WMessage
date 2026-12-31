//! 语音内核的管理者：按住说话（PTT）的采集 → VAD 裁剪 → 识别缝 → 转录事件。
//!
//! 状态机（与设计 §4.3 对应）：
//! `idle → recording → finalizing → idle`，任意态可 error / cancelled 回 idle。
//! 事件统一走 `vc-state`（前端胶囊六态的依据）；转录完成后发
//! `vc-transcript-ready`（`{ turnId, text }`，浮窗据此绑定本轮与过滤迟到事件）
//!——前端把它当作一条待发送的指令文本（走聊天发送链，runner 的语音口径闸
//! 与差分反馈全部生效）。
//!
//! 采集 → VAD 裁剪 → SenseVoice ONNX 识别整条链路均已接线；模型缺失或推理
//! 失败时胶囊转错误态并给出「去设置下载」的行动指引，不静默、不假装成功。
//!
//! 单活：同一时刻至多一个录音会话与一次收口（`CAPTURE` 状态锁内检查与
//! 转移同一把锁原子完成）；收口（VAD/识别）期间 `finalizing` 挡住重入录音，
//! `vc_state` 如实报 finalizing。60 秒上限由看门狗自动收口并截断 PCM
//! （voice-input 方案同口径）。松开只做同步状态转移，收口与识别在后台
//! 线程执行，PTT 队列不被识别阻塞。

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use tauri::{AppHandle, Emitter};

use crate::error::{CommandError, CommandResult};
use session::CaptureGate;
pub(crate) mod ask;
mod asr;
mod asr_lane;
mod audio;
pub(crate) mod cursor;
pub(crate) mod hotkey;
pub(crate) mod listen;
pub(crate) mod models;
pub(crate) mod permission;
pub(crate) mod pill;
mod pill_native;
pub(crate) mod session;
mod vad;

/// 单段录音上限（秒）：到点自动收口（voice-input 方案同口径）
const MAX_RECORD_SECS: u64 = 60;
/// 采集 PCM 统一采样率（Hz）：上限截断按此时长换算
const TARGET_SAMPLE_RATE: usize = 16_000;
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

/// 临时识别文字事件载荷：仅发 vc-pill 做视觉反馈
#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct VcPartial {
    pub(crate) utterance_id: String,
    pub(crate) seq: u64,
    pub(crate) text: String,
}

/// 当前正在聆听的句子 id：临时字结果只在该句仍是当前句且未收口时送达浮窗
static CURRENT_UTTERANCE: Mutex<Option<String>> = Mutex::new(None);

fn set_current_utterance(utterance_id: &str) {
    *CURRENT_UTTERANCE.lock().unwrap_or_else(|e| e.into_inner()) = Some(utterance_id.to_string());
}

fn clear_current_utterance(utterance_id: &str) {
    let mut cur = CURRENT_UTTERANCE.lock().unwrap_or_else(|e| e.into_inner());
    if cur.as_deref() == Some(utterance_id) {
        *cur = None;
    }
}

fn is_current_utterance(utterance_id: &str) -> bool {
    CURRENT_UTTERANCE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_deref()
        == Some(utterance_id)
}

fn take_current_utterance() -> Option<String> {
    CURRENT_UTTERANCE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take()
}

/// 全局串行识别队列：partial 与 final 共用，避免两路同时 try_lock 撞 ENGINE
fn asr_lane<R: tauri::Runtime>(app: &AppHandle<R>) -> &'static asr_lane::AsrLane {
    static LANE: OnceLock<asr_lane::AsrLane> = OnceLock::new();
    LANE.get_or_init(|| {
        let worker_app = app.clone();
        let transcribe: asr_lane::TranscribeFn =
            Arc::new(move |pcm: &[i16]| asr::transcribe(&worker_app, pcm));
        let partial_app = app.clone();
        let on_partial: asr_lane::PartialSink =
            Arc::new(move |utterance_id: &str, seq: u64, text: &str| {
                emit_partial(&partial_app, utterance_id, seq, text);
            });
        asr_lane::AsrLane::spawn(transcribe, on_partial)
    })
}

/// 临时字唯一出口：只发 vc-pill 做视觉反馈；不落库、不写审计、不进快车道/模型
fn emit_partial<R: tauri::Runtime>(app: &AppHandle<R>, utterance_id: &str, seq: u64, text: &str) {
    if !is_current_utterance(utterance_id) || text.trim().is_empty() {
        return;
    }
    crate::vc::latency::note_partial(utterance_id);
    let _ = app.emit_to(
        "vc-pill",
        "vc-partial",
        VcPartial {
            utterance_id: utterance_id.to_string(),
            seq,
            text: text.to_string(),
        },
    );
}

/// 一次语音回合的在途登记：识别完成即建立，模型循环终态 / 命令层收尾清理
#[derive(Clone, Debug)]
struct TrackedTurn {
    turn_id: String,
    session_id: Option<String>,
    created_at: Instant,
    /// 未绑定被打断：一旦绑定立即要求停止（开口打断旧轮）
    stop_when_bound: bool,
}

/// 按下热键时的裁决：停止在途回合 / 等会话绑定 / 开始新录音
#[derive(Clone, Debug, PartialEq, Eq)]
enum PressDecision {
    Stop(String),
    IgnorePendingTurn,
    Record,
}

/// 打断目标：已绑定直接停；未绑定先记绑定即停
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum StopTarget {
    Bound { turn_id: String, session_id: String },
    Unbound { turn_id: String },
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
            stop_when_bound: false,
        });
    }

    fn try_track(&mut self, turn_id: &str, now: Instant) -> bool {
        if self.current.is_some() {
            return false;
        }
        self.track(turn_id, now);
        true
    }

    /// 绑定会话；返回 (是否命中当前回合, 该回合是否在未绑定期间已被打断)
    fn bind_with_match(&mut self, turn_id: &str, session_id: &str) -> (bool, bool) {
        if session_id.trim().is_empty() {
            return (false, false);
        }
        if let Some(turn) = self.current.as_mut() {
            if turn.turn_id == turn_id {
                turn.session_id = Some(session_id.to_string());
                return (true, std::mem::take(&mut turn.stop_when_bound));
            }
        }
        (false, false)
    }

    fn end(&mut self, turn_id: &str) -> Option<TrackedTurn> {
        if self
            .current
            .as_ref()
            .is_some_and(|turn| turn.turn_id == turn_id)
        {
            self.current.take()
        } else {
            None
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

    fn bound_session(&self) -> Option<String> {
        self.current
            .as_ref()
            .and_then(|turn| turn.session_id.clone())
    }

    fn is_bound_to(&self, session_id: &str) -> bool {
        self.current
            .as_ref()
            .and_then(|turn| turn.session_id.as_deref())
            == Some(session_id)
    }

    fn mark_stop_target(&mut self) -> Option<StopTarget> {
        let turn = self.current.as_mut()?;
        match &turn.session_id {
            Some(sid) => Some(StopTarget::Bound {
                turn_id: turn.turn_id.clone(),
                session_id: sid.clone(),
            }),
            None => {
                turn.stop_when_bound = true;
                Some(StopTarget::Unbound {
                    turn_id: turn.turn_id.clone(),
                })
            }
        }
    }

    fn reap_stale_unbound(&mut self, now: Instant) -> Option<String> {
        let stale = self.current.as_ref().is_some_and(|turn| {
            turn.session_id.is_none()
                && now.saturating_duration_since(turn.created_at)
                    >= Duration::from_secs(TURN_BIND_TIMEOUT_SECS)
        });
        if stale {
            self.current.take().map(|turn| turn.turn_id)
        } else {
            None
        }
    }
}

static TURN: Mutex<TurnTracker> = Mutex::new(TurnTracker { current: None });
static TURN_CHANGE: std::sync::Condvar = std::sync::Condvar::new();

fn turn_tracker() -> std::sync::MutexGuard<'static, TurnTracker> {
    TURN.lock().unwrap_or_else(|e| e.into_inner())
}

fn wake_turn_waiters() {
    TURN_CHANGE.notify_all();
}

/// 等回合表变化或超时（待发转录线程等待旧轮清空）
fn wait_turn_change(timeout: Duration) {
    let guard = turn_tracker();
    let _ = TURN_CHANGE.wait_timeout(guard, timeout);
}

fn tracker_has_current() -> bool {
    turn_tracker().current.is_some()
}

/// 仅在回合表空闲时登记新回合（免提单槽不变量）
fn try_track_turn_if_idle(turn_id: &str) -> bool {
    let tracked = turn_tracker().try_track(turn_id, Instant::now());
    if tracked {
        wake_turn_waiters();
    }
    tracked
}

fn mark_stop_target() -> Option<StopTarget> {
    turn_tracker().mark_stop_target()
}

/// 回收超过绑定等待上限的未绑定回合；返回被回收的 turnId
fn reap_stale_unbound_turn(now: Instant) -> Option<String> {
    let reaped = turn_tracker().reap_stale_unbound(now);
    if let Some(turn_id) = reaped.as_deref() {
        crate::vc::context::clear_turn_prefetch(turn_id);
        wake_turn_waiters();
    }
    reaped
}

fn end_tracked_turn(turn_id: &str) -> Option<TrackedTurn> {
    let removed = turn_tracker().end(turn_id);
    if removed.is_some() {
        crate::vc::r#override::stop(Some(turn_id));
        wake_turn_waiters();
    }
    removed
}

struct Active {
    /// 录音会话序号：60 秒看门狗只收口自己那一段
    id: u64,
    /// 聆听模式：PTT 手动收口 / 免提自动断句
    mode: listen::ListenMode,
    /// 聆听线程（消费采集帧，实时 VAD/分段/临时字；收口与取消都经它）
    worker: Option<listen::ListeningHandle>,
    /// 电平广播线程停止信号：drop = 线程收尾并补发 0 电平
    level_stop: Option<mpsc::Sender<()>>,
    /// 60 秒看门狗停止信号：drop = 线程立即退出
    timer_stop: Option<mpsc::Sender<()>>,
    started_at: Instant,
}

/// 录音会话与收口闸的统一状态：检查与转移必须在同一把锁内完成，否则
/// 「检查空闲 → 建流期间松开被忽略 → 留下悬空录音」「取消与转录提交竞态」
/// 都无法靠分散的原子量堵住。
struct CaptureState {
    active: Option<Active>,
    /// 收口（停流 → VAD → 识别）进行中：拒绝重入录音，状态查询如实报 finalizing
    finalizing: bool,
    /// 收口被取消（关闭开关 / 取消命令）：收口线程在产出转录前放弃结果
    cancel_finalize: bool,
    /// 收口代际：守卫只清自己那一代，乐观看不出界
    finalize_seq: u64,
}

/// 进程级单活录音 + 收口闸（全局唯一：一次只允许一个麦克风会话）
static CAPTURE: Mutex<CaptureState> = Mutex::new(CaptureState {
    active: None,
    finalizing: false,
    cancel_finalize: false,
    finalize_seq: 0,
});

fn capture_state() -> std::sync::MutexGuard<'static, CaptureState> {
    CAPTURE.lock().unwrap_or_else(|e| e.into_inner())
}

/// 录音会话序号发号器
static RECORD_SEQ: AtomicU64 = AtomicU64::new(0);

/// 收口守卫：离开作用域即放开重入闸与取消标记（只清自己那一代收口）
struct FinalizeGuard {
    seq: u64,
    armed: bool,
}

impl FinalizeGuard {
    fn new(seq: u64) -> Self {
        Self { seq, armed: true }
    }

    fn clear_locked(st: &mut CaptureState, seq: u64) {
        if st.finalize_seq == seq {
            st.finalizing = false;
            st.cancel_finalize = false;
        }
    }

    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for FinalizeGuard {
    fn drop(&mut self) {
        if self.armed {
            let mut st = capture_state();
            Self::clear_locked(&mut st, self.seq);
        }
    }
}

/// 当前真实阶段（状态查询与事件口径共用）
fn current_phase(finalizing: bool, active: bool) -> VcPhase {
    if finalizing {
        VcPhase::Finalizing
    } else if active {
        VcPhase::Recording
    } else {
        VcPhase::Idle
    }
}

/// `vc_state` / `vc_session_state` 共用的当前阶段：免提会话不占用 PTT 录音态
fn current_vc_phase() -> VcPhase {
    let st = capture_state();
    let recording = st
        .active
        .as_ref()
        .is_some_and(|active| active.mode == listen::ListenMode::Ptt);
    current_phase(st.finalizing, recording)
}

/// `vc_session_state` 快照：扁平 phase + 可选错误字段 + handsFree
#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VcSessionSnapshot {
    phase: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    message: Option<String>,
    hands_free: bool,
}

/// 超过录音上限时把 PCM 截断到上限长度；返回是否触达上限
fn truncate_to_record_limit(elapsed: Duration, pcm: &mut Vec<i16>) -> bool {
    if elapsed < Duration::from_secs(MAX_RECORD_SECS) {
        return false;
    }
    let cap = (MAX_RECORD_SECS as usize) * TARGET_SAMPLE_RATE;
    if pcm.len() > cap {
        pcm.truncate(cap);
    }
    true
}

/// 收口是否已被取消（取消标记由收口收尾时随代际一并清除）
fn finalize_cancelled() -> bool {
    capture_state().cancel_finalize
}

/// 语音识别等待上限（秒）：识别线程异常卡死时不让收口永远挂着
const ASR_TIMEOUT_SECS: u64 = 30;

/// 在独立线程里跑一段可能阻塞的工作并限时等待结果
fn run_with_timeout<T, F>(budget: Duration, work: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce() -> T + Send + 'static,
{
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(work());
    });
    match rx.recv_timeout(budget) {
        Ok(v) => Ok(v),
        Err(mpsc::RecvTimeoutError::Timeout) => Err("语音识别超时，请重试".into()),
        Err(mpsc::RecvTimeoutError::Disconnected) => Err("语音识别线程异常退出".into()),
    }
}

/// 限时终稿识别：经全局串行 ASR 队列（partial 在途不会撞锁），仍按既有超时口径
fn transcribe_with_timeout<R: tauri::Runtime>(
    app: &AppHandle<R>,
    utterance_id: &str,
    pcm: Vec<i16>,
) -> Result<String, String> {
    let rx = asr_lane(app).submit_final(utterance_id, pcm);
    let budget = Duration::from_secs(ASR_TIMEOUT_SECS);
    match run_with_timeout(budget, move || {
        rx.recv()
            .unwrap_or_else(|_| Err("语音识别线程异常退出".into()))
    }) {
        Ok(result) => result,
        Err(message) => Err(message),
    }
}

fn emit_state<R: tauri::Runtime>(app: &AppHandle<R>, phase: &VcPhase) {
    let _ = app.emit("vc-state", phase);
}

/// 聆听线程事件出口：维护当前句 id（临时字栅栏）并清理收口后的排队 partial
fn listen_event_sink<R: tauri::Runtime>(app: AppHandle<R>) -> listen::ListenEventSink {
    Arc::new(move |event| match event {
        listen::ListenEvent::SpeechStart { utterance_id } => {
            set_current_utterance(&utterance_id);
            crate::vc::latency::on_speech_start(&utterance_id);
            session::on_speech_start();
            crate::vc::context::start_prefetch(app.clone(), &utterance_id);
        }
        listen::ListenEvent::BargeIn { utterance_id } => {
            log::debug!(target: "voice", "检测到打断候选 utterance={utterance_id}");
            session::on_barge_in(app.clone(), &utterance_id);
        }
        listen::ListenEvent::UtteranceEnded { utterance_id } => {
            clear_current_utterance(&utterance_id);
            crate::vc::latency::mark_endpoint(&utterance_id);
            asr_lane(&app).cancel_partials(&utterance_id);
            session::on_speech_ended();
        }
        listen::ListenEvent::Utterance {
            utterance_id,
            pcm,
            reason,
        } => {
            let max_duration = reason == listen::SegmentEndReason::MaxDuration;
            log::debug!(
                target: "voice",
                "聆听线程产出语音段 utterance={utterance_id} samples={} reason={reason:?}",
                pcm.len()
            );
            session::on_utterance(app.clone(), utterance_id, pcm, max_duration);
        }
        listen::ListenEvent::VadError { message } => {
            log::warn!(target: "voice", "流式 VAD 打分失败：{message}");
            session::on_vad_error(app.clone(), message);
        }
    })
}

/// 临时字提交出口：只对当前句提交（结束/取消后的迟到提交直接丢弃）
fn listen_partial_sink<R: tauri::Runtime>(app: AppHandle<R>) -> listen::PartialFn {
    Arc::new(move |utterance_id, seq, pcm| {
        if !is_current_utterance(utterance_id) {
            return;
        }
        asr_lane(&app).submit_partial(utterance_id, seq, pcm);
    })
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

/// 前置失败统一「发错误态 + 上抛」：胶囊即时转错误并给行动指引，
/// 命令层同时拿到带稳定错误码的 Err（两条通道一个真相）
fn precondition_fail<R: tauri::Runtime>(app: &AppHandle<R>, err: CommandError) -> CommandError {
    let phase = VcPhase::Error {
        code: err.code().as_str().into(),
        message: err.message(),
    };
    emit_state(app, &phase);
    err
}

/// 采集前置门统一出口：命令类失败发错误态并上抛；遮蔽名单类失败发错误态并原地返回
fn apply_capture_gate<R: tauri::Runtime>(
    app: &AppHandle<R>,
    stage: &str,
) -> CommandResult<Option<VcPhase>> {
    let Err(gate) = session::capture_gate(app, stage) else {
        return Ok(None);
    };
    match gate {
        CaptureGate::Disabled => Err(precondition_fail(app, CommandError::VcDisabled)),
        CaptureGate::UiAutomationOff => {
            Err(precondition_fail(app, CommandError::VcUiAutomationOff))
        }
        CaptureGate::ModelUnavailable(detail) => Err(precondition_fail(
            app,
            CommandError::VcModelUnavailable(detail),
        )),
        CaptureGate::MicDenied(detail) => {
            Err(precondition_fail(app, CommandError::VcMicDenied(detail)))
        }
        blocked => {
            let phase = blocked.error_phase();
            emit_state(app, &phase);
            Ok(Some(phase))
        }
    }
}

/// 电平广播线程：约 20Hz 发 vc-level，停止信号到达时补发 0 电平
fn spawn_level_thread<R: tauri::Runtime>(
    app: AppHandle<R>,
    level: Arc<std::sync::atomic::AtomicU32>,
    level_stop_rx: mpsc::Receiver<()>,
) {
    std::thread::spawn(move || loop {
        let stop = match level_stop_rx.recv_timeout(Duration::from_millis(LEVEL_EMIT_INTERVAL_MS)) {
            Ok(()) | Err(mpsc::RecvTimeoutError::Disconnected) => true,
            Err(mpsc::RecvTimeoutError::Timeout) => false,
        };
        let polled = f32::from_bits(level.swap(0, Ordering::Relaxed));
        let payload = VcLevel {
            level: if stop { 0.0 } else { polled },
        };
        let _ = app.emit_to("vc-pill", "vc-level", payload);
        if stop {
            break;
        }
    });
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
    // 每次按下把浮窗锚定到鼠标所在显示器（录音与回复期间不再随鼠标跳屏；
    // 前置检查失败转错误态时卡片也出现在当前屏）
    crate::voice::pill::anchor_to_cursor(app);
    // 免提会话中按热键 = 停止当前轮并退出免提、立即关麦；不进入开录音逻辑
    if session::is_active() {
        match session::stop_with_phase(app, session::StopReason::Hotkey, VcPhase::Idle) {
            Ok(true) => return Ok(VcPhase::Idle),
            Ok(false) => {}
            Err(e) => return Err(CommandError::Internal(format!("停止免提会话失败：{e}"))),
        }
    }
    // 上一轮语音回合还在途：同热键按下 = 停止它，而不是开新录音。
    // 裁决结果先存局部再 match：守卫若跨 arm 存活，停止路径里再取
    // 回合表会自锁。
    session::reap_stale_turn(app);
    let decision = {
        let decision = turn_tracker().decide_press(Instant::now());
        if decision == PressDecision::Record {
            wake_turn_waiters();
        }
        decision
    };
    // 在途回合挂着语音待确认卡：本次按下是来语音答复的（确认 / 取消），
    // 不停止回合，转为开录音；收口识别后按确认短语落答复（不明确按拒绝兜底）
    let decision = match decision {
        PressDecision::Stop(sid) if session::has_pending_voice_confirm(app, &sid) => {
            PressDecision::Record
        }
        PressDecision::Stop(sid) if ask::has_pending_for_session(&sid) => {
            ask::arm_answer_intent(&sid);
            PressDecision::Record
        }
        other => other,
    };
    match decision {
        PressDecision::Record => {}
        PressDecision::IgnorePendingTurn => {
            // 上一轮转录已发出但会话尚未绑定：给浮窗轻提示，不静默无反应
            let phase = VcPhase::Error {
                code: "turn_pending".into(),
                message: "上一轮语音指令正在处理中，请稍候".into(),
            };
            emit_state(app, &phase);
            return Ok(phase);
        }
        PressDecision::Stop(session_id) => {
            let stopped = crate::bot::bot_stop_for_voice(app, Some(session_id))
                .map_err(|e| CommandError::Internal(format!("停止语音回合失败：{e}")))?;
            if stopped > 0 {
                let _ = app.emit_to("vc-pill", "vc-stop-requested", ());
            } else {
                log::warn!(target: "voice", "同热键停止未找到可停的语音回合");
            }
            return Ok(VcPhase::Idle);
        }
    }
    if let Some(phase) = apply_capture_gate(app, "press")? {
        return Ok(phase);
    }
    // 状态检查、建流与登记在同一把锁内完成：收口中保持 finalizing；已有
    // 会话幂等保持 recording；否则持锁建流并登记，杜绝「检查空闲 → 松锁 →
    // 建流」漏进第二路采集的窗口
    let mut st = capture_state();
    if st.finalizing {
        // 收口中（VAD/识别）不接受新录音：保持 finalizing，避免旧转录覆盖新会话
        let phase = VcPhase::Finalizing;
        emit_state(app, &phase);
        return Ok(phase);
    }
    if st.active.is_some() {
        // 重复按下（热键连发/重复）：幂等保持录音中，不覆盖状态也不重开流
        let phase = VcPhase::Recording;
        emit_state(app, &phase);
        return Ok(phase);
    }
    let job = match audio::start_capture() {
        Ok(job) => job,
        Err(e) => {
            drop(st);
            return Err(precondition_fail(
                app,
                CommandError::VcMicDenied(format!("麦克风不可用：打开采集设备失败（{e}）")),
            ));
        }
    };
    let level = Arc::clone(&job.level);
    let record_id = RECORD_SEQ.fetch_add(1, Ordering::Relaxed) + 1;
    let (level_stop_tx, level_stop_rx) = mpsc::channel::<()>();
    // 60 秒看门狗：到点仍停在同一段录音上就自动收口；提前结束/取消时
    // timer_stop 发送端被 drop，线程立即醒来退出
    let (timer_stop_tx, timer_stop_rx) = mpsc::channel::<()>();
    // 采集帧交给独立聆听线程消费（流式 VAD / 预录 / 临时字），cpal 回调只投帧
    let worker = listen::spawn(
        app,
        job,
        listen::ListenMode::Ptt,
        listen_event_sink(app.clone()),
        listen_partial_sink(app.clone()),
    );
    st.active = Some(Active {
        id: record_id,
        mode: listen::ListenMode::Ptt,
        worker: Some(worker),
        level_stop: Some(level_stop_tx),
        timer_stop: Some(timer_stop_tx),
        started_at: Instant::now(),
    });
    // 终态广播在持锁时先发：与松开侧的 Finalizing 严格按发生顺序到达
    let phase = VcPhase::Recording;
    emit_state(app, &phase);
    spawn_level_thread(app.clone(), level, level_stop_rx);
    let timer_app = app.clone();
    std::thread::spawn(move || {
        match timer_stop_rx.recv_timeout(Duration::from_secs(MAX_RECORD_SECS)) {
            Ok(()) | Err(mpsc::RecvTimeoutError::Disconnected) => {}
            Err(mpsc::RecvTimeoutError::Timeout) => {
                let still_active = capture_state()
                    .active
                    .as_ref()
                    .is_some_and(|active| active.id == record_id);
                if still_active {
                    if let Err(e) = release_sync(&timer_app) {
                        log::warn!(target: "voice", "录音达到 {MAX_RECORD_SECS}s 上限自动收口失败：{e}");
                    }
                }
            }
        }
    });
    Ok(phase)
}

/// 松开热键（结束录音并收口：停流 → VAD 裁剪 → 识别 → 发转录事件）。
/// 空语音 / 识别未就绪 / 推理失败都走 vc-error（文案给行动指引）。
/// 状态转移同步完成，收口与识别交给后台线程，PTT 队列不被阻塞。
#[tauri::command]
pub async fn vc_release<R: tauri::Runtime>(app: AppHandle<R>) -> CommandResult<VcPhase> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || release_sync(&app2))
        .await
        .map_err(|e| CommandError::IoError(format!("语音松开任务失败：{e}")))?
}

fn release_sync<R: tauri::Runtime>(app: &AppHandle<R>) -> CommandResult<VcPhase> {
    let (active, seq) = {
        let mut st = capture_state();
        if st
            .active
            .as_ref()
            .is_some_and(|active| active.mode == listen::ListenMode::Handsfree)
        {
            // 免提会话由自动断句收口，热键松开不碰它
            return Ok(VcPhase::Idle);
        }
        let Some(active) = st.active.take() else {
            // 收口进行中收到重复松开：如实返回 finalizing，不覆盖状态
            if st.finalizing {
                return Ok(VcPhase::Finalizing);
            }
            // 无进行中会话（如按下前置失败后的松开）：静默忽略，不覆盖已有的错误态
            return Ok(VcPhase::Idle);
        };
        // 取流与置位 finalizing 同锁完成：与按下侧的取锁检查互斥，
        // 收口期间不会漏进新录音
        let seq = st.finalize_seq.wrapping_add(1);
        st.finalize_seq = seq;
        st.finalizing = true;
        st.cancel_finalize = false;
        (active, seq)
    };
    let phase = VcPhase::Finalizing;
    emit_state(app, &phase);
    let guard = FinalizeGuard::new(seq);
    if let Some(uid) = session::current_utterance_id() {
        crate::vc::latency::mark_endpoint(&uid);
    }
    let worker_app = app.clone();
    std::thread::spawn(move || finalize_capture(&worker_app, active, guard));
    Ok(phase)
}

/// 收口线程主体：向聆听线程要最终语音段（停流→排空尾帧→流式 VAD 分段）→
/// 限时识别 → 提交/报错。终态广播与放开收口闸在同一把状态锁内完成：按下侧
/// 看到闸放开时终态已经发出，不会出现 Idle 晚于新录音 Recording 的乱序。
fn finalize_capture<R: tauri::Runtime>(
    app: &AppHandle<R>,
    mut active: Active,
    mut guard: FinalizeGuard,
) {
    let seq = guard.seq;
    let active_utterance = session::current_utterance_id();
    // 电平线程与 60 秒看门狗同时停掉，避免识别阶段继续广播或再次触发收口。
    active.level_stop = None;
    active.timer_stop = None;
    let finish_phase = |app: &AppHandle<R>, guard: &mut FinalizeGuard, phase: VcPhase| {
        // 空语音 / 识别失败 / 取消：当前句预取不再有用，立即作废
        crate::vc::context::cancel_active_prefetch();
        let mut st = capture_state();
        FinalizeGuard::clear_locked(&mut st, seq);
        emit_state(app, &phase);
        guard.disarm();
    };
    let outcome = match active.worker.as_mut() {
        Some(worker) => match worker.request_finalize() {
            Some(rx) => match rx.recv_timeout(Duration::from_secs(5)) {
                Ok(outcome) => outcome,
                Err(_) => listen::ListenOutcome::Error {
                    code: "vad_unavailable",
                    message: "语音收口超时，请重试".into(),
                },
            },
            None => listen::ListenOutcome::Error {
                code: "vad_unavailable",
                message: "语音聆听线程已退出".into(),
            },
        },
        None => listen::ListenOutcome::NoSpeech,
    };
    if let Some(worker) = active.worker.as_mut() {
        worker.join_worker();
    }
    let (utterance_id, mut pcm) = match outcome {
        listen::ListenOutcome::Error { code, message } => {
            crate::vc::latency::discard_utterance_opt(active_utterance.as_deref());
            finish_phase(
                app,
                &mut guard,
                VcPhase::Error {
                    code: code.into(),
                    message,
                },
            );
            return;
        }
        listen::ListenOutcome::NoSpeech => {
            crate::vc::latency::discard_utterance_opt(active_utterance.as_deref());
            let phase = if finalize_cancelled() {
                VcPhase::Cancelled
            } else {
                VcPhase::Error {
                    code: "no_speech".into(),
                    message: "没有识别到语音".into(),
                }
            };
            finish_phase(app, &mut guard, phase);
            return;
        }
        listen::ListenOutcome::Utterance {
            utterance_id,
            pcm,
            reason,
        } => {
            log::debug!(target: "voice", "PTT 收口语音段 samples={} reason={reason:?}", pcm.len());
            (utterance_id, pcm)
        }
    };
    if truncate_to_record_limit(active.started_at.elapsed(), &mut pcm) {
        log::warn!(target: "voice", "录音达到 {MAX_RECORD_SECS}s 上限，已截断并自动收口");
    }
    if finalize_cancelled() {
        crate::vc::latency::discard_utterance(&utterance_id);
        finish_phase(app, &mut guard, VcPhase::Cancelled);
        return;
    }
    if pcm.is_empty() {
        crate::vc::latency::discard_utterance(&utterance_id);
        finish_phase(
            app,
            &mut guard,
            VcPhase::Error {
                code: "no_speech".into(),
                message: "没有识别到语音".into(),
            },
        );
        return;
    }
    let transcript = match transcribe_with_timeout(app, &utterance_id, pcm) {
        Ok(transcript) if transcript.trim().is_empty() => {
            crate::vc::latency::discard_utterance(&utterance_id);
            finish_phase(
                app,
                &mut guard,
                VcPhase::Error {
                    code: "no_speech".into(),
                    message: "没有识别到语音".into(),
                },
            );
            return;
        }
        Ok(transcript) => transcript,
        Err(message) => {
            crate::vc::latency::discard_utterance(&utterance_id);
            let phase = if finalize_cancelled() {
                VcPhase::Cancelled
            } else {
                VcPhase::Error {
                    code: "asr_unavailable".into(),
                    message,
                }
            };
            finish_phase(app, &mut guard, phase);
            return;
        }
    };
    crate::vc::latency::mark_final(&utterance_id);
    // 在途回合挂着语音待确认卡：这次录音是语音答复，明确确认 / 拒绝照落，
    // 不明确按拒绝兜底；答复消费掉本句，不建新回合也不走本地停止词
    if session::resolve_voice_confirm(app, &transcript, true) != session::VoiceConfirmOutcome::None
    {
        crate::vc::latency::discard_utterance(&utterance_id);
        finish_phase(app, &mut guard, VcPhase::Idle);
        return;
    }
    // 本地停止词：仅在途已绑定回合整句命中白名单时直接停止，不建新回合
    if session::try_local_stop_word(app, Some(&utterance_id), &transcript) {
        crate::vc::latency::discard_utterance(&utterance_id);
        finish_phase(app, &mut guard, VcPhase::Idle);
        return;
    }
    // 在途待答提问：命中选项/假设则提交，不明确或已失效都消费本句（不建新回合）
    if ask::resolve_voice_ask(app, &transcript) != ask::VoiceAskOutcome::None {
        crate::vc::latency::discard_utterance(&utterance_id);
        finish_phase(app, &mut guard, VcPhase::Idle);
        return;
    }
    // 提交与取消在同一把锁内裁决：取消后不登记在途回合，也不再发转录
    let mut st = capture_state();
    if st.cancel_finalize {
        // 识别期间被取消（如关闭语音操控开关）：丢弃结果，不建在途回合
        crate::vc::latency::discard_utterance(&utterance_id);
        FinalizeGuard::clear_locked(&mut st, seq);
        emit_state(app, &VcPhase::Cancelled);
        guard.disarm();
        return;
    }
    let turn_id = uuid::Uuid::new_v4().to_string();
    crate::vc::latency::begin_turn(&turn_id, &utterance_id);
    // 终稿已定：把当前句预取迁到回合槽，供 begin_vc_turn 消费（未命中则回落）
    crate::vc::context::migrate_prefetch_to_turn(&utterance_id, &turn_id);
    // 先登记再发事件：主窗口/热键可能在事件到达后立刻动作，不能有窗口期
    turn_tracker().track(&turn_id, Instant::now());
    wake_turn_waiters();
    FinalizeGuard::clear_locked(&mut st, seq);
    let payload = VcTranscriptReady {
        turn_id,
        text: transcript,
    };
    let _ = app.emit("vc-transcript-ready", payload);
    emit_state(app, &VcPhase::Idle);
    guard.disarm();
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
    // 免提中取消 = 丢弃当前句/在途识别与待发句，保持免提聆听
    if session::is_active() {
        session::discard_current(app);
        return Ok(VcPhase::Idle);
    }
    let active = {
        let mut st = capture_state();
        // 收口（VAD/识别）进行中：置取消标记，收口线程在产出转录前放弃结果
        if st.finalizing {
            st.cancel_finalize = true;
        }
        st.active.take()
    };
    if let Some(uid) = session::current_utterance_id() {
        crate::vc::latency::discard_utterance(&uid);
    }
    if let Some(mut active) = active {
        // 取消聆听线程（停流、丢缓冲、清当前句与临时字栅栏），等它退出
        if let Some(mut worker) = active.worker.take() {
            worker.cancel();
        }
        active.level_stop = None;
        active.timer_stop = None;
    }
    crate::vc::context::cancel_active_prefetch();
    let phase = VcPhase::Cancelled;
    emit_state(app, &phase);
    Ok(phase)
}

/// 供开关关闭 / 退出等路径调用：取消进行中的录音/收口；免提则停止会话并关麦
pub(crate) fn cancel_active<R: tauri::Runtime>(app: &AppHandle<R>) {
    if session::is_active() {
        if let Err(e) =
            session::stop_with_phase(app, session::StopReason::Disabled, VcPhase::Cancelled)
        {
            log::warn!(target: "voice", "关闭开关时停止免提会话失败：{e}");
        }
        return;
    }
    if let Err(e) = cancel_sync(app) {
        log::warn!(target: "voice", "取消进行中的语音会话失败：{e}");
    }
}

/// 应用退出清理：停止免提会话并关麦
pub(crate) fn stop_handsfree_for_exit<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    session::stop_for_exit(app);
}

/// 开启免提会话：与 PTT 按下相同的前置门 → 打开采集 → 持续聆听（自动断句）
#[tauri::command]
pub async fn vc_handsfree_start<R: tauri::Runtime>(app: AppHandle<R>) -> CommandResult<VcPhase> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || handsfree_start_sync(&app2))
        .await
        .map_err(|e| CommandError::IoError(format!("免提启动任务失败：{e}")))?
}

fn handsfree_start_sync<R: tauri::Runtime>(app: &AppHandle<R>) -> CommandResult<VcPhase> {
    crate::voice::pill::anchor_to_cursor(app);
    if let Some(phase) = apply_capture_gate(app, "handsfree")? {
        return Ok(phase);
    }
    let mut sess = session::lock_state();
    if sess.is_active() {
        return Err(precondition_fail(
            app,
            CommandError::VcBusy("免提会话已在进行中".into()),
        ));
    }
    let mut st = capture_state();
    if st.finalizing {
        return Err(precondition_fail(
            app,
            CommandError::VcBusy("正在收口上一段语音".into()),
        ));
    }
    if st.active.is_some() {
        return Err(precondition_fail(
            app,
            CommandError::VcBusy("当前已有录音会话".into()),
        ));
    }
    let job = match audio::start_capture() {
        Ok(job) => job,
        Err(e) => {
            drop(st);
            drop(sess);
            return Err(precondition_fail(
                app,
                CommandError::VcMicDenied(format!("麦克风不可用：打开采集设备失败（{e}）")),
            ));
        }
    };
    let level = Arc::clone(&job.level);
    let record_id = RECORD_SEQ.fetch_add(1, Ordering::Relaxed) + 1;
    let (level_stop_tx, level_stop_rx) = mpsc::channel::<()>();
    let worker = listen::spawn(
        app,
        job,
        listen::ListenMode::Handsfree,
        listen_event_sink(app.clone()),
        listen_partial_sink(app.clone()),
    );
    let (generation, watchdog_rx) = sess.activate(Instant::now());
    st.active = Some(Active {
        id: record_id,
        mode: listen::ListenMode::Handsfree,
        worker: Some(worker),
        level_stop: Some(level_stop_tx),
        timer_stop: None,
        started_at: Instant::now(),
    });
    session::emit_session_event(app, true, true, None);
    emit_state(app, &VcPhase::Idle);
    spawn_level_thread(app.clone(), level, level_stop_rx);
    drop(st);
    drop(sess);
    session::spawn_watchdog(app.clone(), generation, watchdog_rx);
    crate::audit::write_event(
        app,
        crate::audit::AuditLevel::Info,
        "vc.handsfree_start",
        &[],
    );
    Ok(VcPhase::Idle)
}

/// 结束免提会话：幂等；关闭采集、丢弃当前句与预取、停止当前轮并广播会话结束
#[tauri::command]
pub async fn vc_handsfree_stop<R: tauri::Runtime>(app: AppHandle<R>) -> CommandResult<VcPhase> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || handsfree_stop_sync(&app2))
        .await
        .map_err(|e| CommandError::IoError(format!("免提停止任务失败：{e}")))?
}

fn handsfree_stop_sync<R: tauri::Runtime>(app: &AppHandle<R>) -> CommandResult<VcPhase> {
    if session::stop_with_phase(app, session::StopReason::User, VcPhase::Idle)
        .map_err(CommandError::Internal)?
    {
        return Ok(VcPhase::Idle);
    }
    Ok(current_vc_phase())
}

/// 排空采集帧通道（测试锁定电平读取不消费 PCM；生产消费在聆听线程）
#[cfg(test)]
fn drain_frames(rx: mpsc::Receiver<Vec<i16>>) -> Vec<i16> {
    let mut pcm = Vec::new();
    while let Ok(frame) = rx.recv_timeout(Duration::from_millis(200)) {
        pcm.extend_from_slice(&frame);
    }
    pcm
}

/// 把在一途语音回合绑定到聊天会话（只认当前在途的同一 turnId）；
/// 未绑定期间被开口打断的回合在绑定成功这一刻立刻走语音停止路径
pub(crate) fn bind_tracked_turn<R: tauri::Runtime>(
    app: &AppHandle<R>,
    turn_id: &str,
    session_id: &str,
) {
    let (matched, stop_now) = turn_tracker().bind_with_match(turn_id, session_id);
    if matched {
        crate::vc::latency::note_bind(turn_id, session_id);
        if !stop_now {
            crate::vc::r#override::start(app, turn_id, session_id);
        }
    }
    if stop_now {
        if let Err(e) = crate::bot::bot_stop_for_voice(app, Some(session_id.to_string())) {
            log::warn!(target: "voice", "绑定即停的语音回合停止失败：{e}");
        }
    }
}

/// 正在执行的语音回合映射（sessionId → turnId）：流式事件出口据此盖
/// `voiceTurnId` 信封，浮窗按 turn 级围栏丢弃上一轮的迟到 delta / 终稿行。
static VOICE_TURNS: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();

fn voice_turns() -> &'static Mutex<HashMap<String, String>> {
    VOICE_TURNS.get_or_init(|| Mutex::new(HashMap::new()))
}

/// 语音回合执行期间的映射守卫：Drop 时清掉（只清仍指向自己的那条）
pub(crate) struct VoiceTurnFence {
    session_id: String,
    turn_id: String,
}

impl VoiceTurnFence {
    pub(crate) fn bind(turn_id: &str, session_id: &str) -> Self {
        voice_turns()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(session_id.to_string(), turn_id.to_string());
        Self {
            session_id: session_id.to_string(),
            turn_id: turn_id.to_string(),
        }
    }
}

impl Drop for VoiceTurnFence {
    fn drop(&mut self) {
        let mut map = voice_turns().lock().unwrap_or_else(|e| e.into_inner());
        if map.get(&self.session_id).map(String::as_str) == Some(self.turn_id.as_str()) {
            map.remove(&self.session_id);
        }
    }
}

/// 当前会话正在执行的语音回合标识（非语音回合为 None）
pub(crate) fn active_voice_turn(session_id: &str) -> Option<String> {
    voice_turns()
        .lock()
        .ok()
        .and_then(|map| map.get(session_id).cloned())
}

/// 正在跑语音回合的会话列表（关闭语音操控开关时逐个停回合）
pub(crate) fn active_voice_sessions() -> Vec<String> {
    voice_turns()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .keys()
        .cloned()
        .collect()
}

/// 在途登记是否正绑定在该会话上（同热键停止要暂存待消费请求时用）
pub(crate) fn tracked_session_matches(session_id: &str) -> bool {
    turn_tracker().is_bound_to(session_id)
}

/// 在途登记当前绑定的会话（关闭开关时清它的待消费停止请求）
pub(crate) fn tracked_turn_session() -> Option<String> {
    turn_tracker().bound_session()
}

/// 丢弃某条在途登记（命令层前置失败时不让它占住热键）
pub(crate) fn discard_tracked_turn<R: tauri::Runtime>(app: &tauri::AppHandle<R>, turn_id: &str) {
    let _ = end_tracked_turn(turn_id);
    crate::vc::context::clear_turn_prefetch(turn_id);
    crate::vc::latency::finish_turn(app, turn_id, "dropped");
}

/// 语音回合命令层守卫：正常收尾与早退路径都收掉在途登记并补发终态行。
/// 模型循环正常终态已清过登记时不重复发事件；异常返回未收尾时 Drop 补
/// 失败终态。收尾时一并清掉该会话的待消费停止请求（回合已结束，旧请求
/// 不得误伤下一轮）。
pub(crate) struct VoiceTurnGuard<R: tauri::Runtime> {
    app: AppHandle<R>,
    turn_id: String,
    session_id: String,
    finished: bool,
}

impl<R: tauri::Runtime> VoiceTurnGuard<R> {
    pub(crate) fn new(app: AppHandle<R>, turn_id: &str, session_id: &str) -> Self {
        Self {
            app,
            turn_id: turn_id.to_string(),
            session_id: session_id.to_string(),
            finished: false,
        }
    }

    pub(crate) fn finish_completed(&mut self) {
        self.finish("completed", None);
    }

    /// 无模型循环终态出口的语音回合（本地命令快车道）：无条件广播一次 completed
    pub(crate) fn finish_completed_unconditional(&mut self) {
        if self.finished {
            return;
        }
        self.finished = true;
        let _ = end_tracked_turn(&self.turn_id);
        crate::bot::clear_pending_stop(&self.app, &self.session_id);
        crate::vc::latency::finish_turn(&self.app, &self.turn_id, "completed");
        self.emit_terminal("completed", None);
    }

    fn emit_terminal(&self, status: &str, detail: Option<&str>) {
        crate::bot::stream_log::emit_recorded(
            &self.app,
            Some(&self.session_id),
            "bot-turn-status",
            serde_json::json!({
                "status": status,
                "detail": detail,
                "startedAt": crate::bot::stream_log::run_started_at(&self.session_id),
            }),
        );
    }

    fn finish(&mut self, status: &str, detail: Option<&str>) {
        if self.finished {
            return;
        }
        self.finished = true;
        let removed = end_tracked_turn(&self.turn_id);
        crate::bot::clear_pending_stop(&self.app, &self.session_id);
        crate::vc::latency::finish_turn(&self.app, &self.turn_id, status);
        if removed.is_some() {
            self.emit_terminal(status, detail);
        }
    }
}

impl<R: tauri::Runtime> Drop for VoiceTurnGuard<R> {
    fn drop(&mut self) {
        self.finish("failed", Some("语音回合未完成"));
        crate::vc::context::clear_turn_prefetch(&self.turn_id);
    }
}

/// 主窗口把语音回合交给聊天发送链后绑定会话（只认当前在途的同一 turnId）
#[tauri::command]
pub fn vc_turn_bind<R: tauri::Runtime>(
    app: AppHandle<R>,
    turn_id: String,
    session_id: String,
) -> CommandResult<()> {
    bind_tracked_turn(&app, &turn_id, &session_id);
    Ok(())
}

/// 主窗口通知语音回合已结束（拒绝 / 发送失败 / 握手兜底）
#[tauri::command]
pub fn vc_turn_end<R: tauri::Runtime>(app: AppHandle<R>, turn_id: String) -> CommandResult<()> {
    crate::vc::context::clear_turn_prefetch(&turn_id);
    if let Some(turn) = end_tracked_turn(&turn_id) {
        if let Some(sid) = turn.session_id.as_deref() {
            crate::bot::clear_pending_stop(&app, sid);
        }
    }
    crate::vc::latency::finish_turn(&app, &turn_id, "ended");
    Ok(())
}

/// 浮窗 / 主窗口停止当前语音回合：只认语音口径的待消费停止请求，
/// 返回置位数量（0 = 当前没有可停的语音回合）
#[tauri::command]
pub fn vc_stop<R: tauri::Runtime>(app: AppHandle<R>, session_id: String) -> Result<usize, String> {
    crate::bot::bot_stop_for_voice(&app, Some(session_id))
}

/// 模型循环出口的终态上报：绑定的语音回合结束时清掉在途登记
pub(crate) fn note_bot_turn_status<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    session_id: Option<&str>,
    status: &str,
) {
    let mut tracker = turn_tracker();
    let terminal = status != "running" && status != "settling";
    let removed_turn = if terminal {
        tracker
            .current
            .as_ref()
            .filter(|turn| session_id.is_some() && turn.session_id.as_deref() == session_id)
            .map(|turn| turn.turn_id.clone())
    } else {
        None
    };
    let had_current = tracker.current.is_some();
    tracker.terminal_status(session_id, status);
    let cleared = had_current && tracker.current.is_none();
    drop(tracker);
    if let Some(turn_id) = removed_turn {
        crate::vc::r#override::stop(Some(&turn_id));
        crate::vc::latency::finish_turn(app, &turn_id, status);
    }
    if cleared {
        wake_turn_waiters();
    }
}

/// 关闭语音操控时清掉在途登记，避免重新开启后热键被旧状态占住
pub(crate) fn clear_tracked_turn<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    let removed = { turn_tracker().current.take() };
    wake_turn_waiters();
    crate::vc::r#override::stop(None);
    crate::vc::context::clear_all_prefetch();
    if let Some(turn) = removed {
        crate::vc::latency::finish_turn(app, &turn.turn_id, "disabled");
    }
    crate::vc::latency::finish_open_turns(app, "disabled");
}

/// 当前内核状态（胶囊挂载时对齐用；事件是主通道，命令是兜底）。
/// 只读不发事件：挂载查询不得用快照冲掉事件流里刚到的录音/工作态。
#[tauri::command]
pub fn vc_state() -> CommandResult<VcPhase> {
    Ok(current_vc_phase())
}

/// 浮窗挂载快照：当前阶段 + 免提会话是否在聆听
#[tauri::command]
pub fn vc_session_state() -> CommandResult<VcSessionSnapshot> {
    Ok(VcSessionSnapshot::from_phase(
        &current_vc_phase(),
        session::is_active(),
    ))
}

/// 测试钩子：装一段假录音会话（无真实采集设备也能验关闭开关取消录音）
#[cfg(test)]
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
#[cfg(test)]
pub(crate) fn active_for_test() -> bool {
    capture_state().active.is_some()
}

/// 当前在途回合快照（测试用）
#[cfg(test)]
#[derive(Clone, Debug)]
pub(crate) struct TurnSnapshot {
    pub(crate) turn_id: String,
    pub(crate) session_id: Option<String>,
}

#[cfg(test)]
pub(crate) fn turn_snapshot() -> Option<TurnSnapshot> {
    turn_tracker().current.as_ref().map(|turn| TurnSnapshot {
        turn_id: turn.turn_id.clone(),
        session_id: turn.session_id.clone(),
    })
}

/// 测试串行锁：全局在途回合表是进程单例，跨模块测试改它时共用此锁
#[cfg(test)]
pub(crate) fn tracker_test_lock() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

/// 测试钩子：装上一条在途回合（可选直接绑定会话），返回 turnId 供后续清理
#[cfg(test)]
pub(crate) fn track_turn_for_test(turn_id: &str, session_id: Option<&str>) {
    let mut tracker = turn_tracker();
    tracker.track(turn_id, Instant::now());
    if let Some(sid) = session_id {
        tracker.bind_with_match(turn_id, sid);
    }
}

#[cfg(test)]
mod tests;
