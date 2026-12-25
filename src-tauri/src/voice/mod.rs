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

/// 一次语音回合的在途登记：识别完成即建立，模型循环终态 / 命令层收尾清理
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

    fn clear(&mut self) {
        self.current = None;
    }
}

static TURN: Mutex<TurnTracker> = Mutex::new(TurnTracker { current: None });

fn turn_tracker() -> std::sync::MutexGuard<'static, TurnTracker> {
    TURN.lock().unwrap_or_else(|e| e.into_inner())
}

struct Active {
    /// 录音会话序号：60 秒看门狗只收口自己那一段
    id: u64,
    /// 采集帧接收端（流本体在专属线程里，kill 发送端 drop 即停）
    rx: Option<mpsc::Receiver<Vec<i16>>>,
    /// 停止信号发送端：drop = 常驻线程收尾 = 流停
    kill: Option<mpsc::Sender<()>>,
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

/// 限时识别：模型推理在后台线程执行，超时视为失败（孤儿线程由引擎锁挡住并发）
fn transcribe_with_timeout<R: tauri::Runtime>(
    app: &AppHandle<R>,
    pcm: Vec<i16>,
) -> Result<String, String> {
    let worker = app.clone();
    let budget = Duration::from_secs(ASR_TIMEOUT_SECS);
    match run_with_timeout(budget, move || asr::transcribe(&worker, &pcm)) {
        Ok(result) => result,
        Err(message) => Err(message),
    }
}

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
    // 命令层同时拿到带稳定错误码的 Err（两条通道一个真相）
    fn precondition_fail<R: tauri::Runtime>(app: &AppHandle<R>, err: CommandError) -> CommandError {
        let phase = VcPhase::Error {
            code: err.code().as_str().into(),
            message: err.message(),
        };
        emit_state(app, &phase);
        err
    }
    // 每次按下把浮窗锚定到鼠标所在显示器（录音与回复期间不再随鼠标跳屏；
    // 前置检查失败转错误态时卡片也出现在当前屏）
    crate::voice::pill::anchor_to_cursor(app);
    // 上一轮语音回合还在途：同热键按下 = 停止它，而不是开新录音。
    // 裁决结果先存局部再 match：守卫若跨 arm 存活，停止路径里再取
    // 回合表会自锁。
    let decision = turn_tracker().decide_press(Instant::now());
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
    if !crate::vc::config::vc_enabled_with(app) {
        return Err(precondition_fail(app, CommandError::VcDisabled));
    }
    if !crate::ui::ui_enabled_with(app, &crate::ui::SystemUiTokenStore) {
        return Err(precondition_fail(app, CommandError::VcUiAutomationOff));
    }
    if !models::models_ready(app) {
        return Err(precondition_fail(
            app,
            CommandError::VcModelUnavailable(
                "语音模型未下载：请到 设置 › 语音操控 下载语音模型".into(),
            ),
        ));
    }
    let mic = permission::current();
    if mic != permission::MicPermission::Granted {
        return Err(precondition_fail(
            app,
            CommandError::VcMicDenied(permission::hint_for(mic, permission::is_bundled())),
        ));
    }
    // 遮蔽名单：前台应用命中名单时不开麦克风、不采集；名单读不出来也
    // 不开麦（fail-closed）——隐私开关坏了不能静默退回采集
    match crate::vc::blocklist::blocked_focused_app(app) {
        Ok(Some(app_name)) => {
            crate::audit::write_event(
                app,
                crate::audit::AuditLevel::Info,
                "vc.blocked_app_skip",
                &[("app", app_name.clone())],
            );
            let phase = VcPhase::Error {
                code: "blocked_app".into(),
                message: format!(
                    "「{app_name}」在你设置的遮蔽名单里：不读取界面也不截图。可在 设置 › 语音操控 调整遮蔽名单。"
                ),
            };
            emit_state(app, &phase);
            return Ok(phase);
        }
        Ok(None) => {}
        Err(e) => {
            crate::audit::write_event(
                app,
                crate::audit::AuditLevel::Warn,
                "vc.blocklist_unavailable",
                &[("stage", "press".to_string())],
            );
            let phase = VcPhase::Error {
                code: "blocklist_unavailable".into(),
                message: format!("读取遮蔽名单失败，为保护隐私不开启录音：{e}"),
            };
            emit_state(app, &phase);
            return Ok(phase);
        }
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
    let level = job.level;
    let record_id = RECORD_SEQ.fetch_add(1, Ordering::Relaxed) + 1;
    let (level_stop_tx, level_stop_rx) = mpsc::channel::<()>();
    // 60 秒看门狗：到点仍停在同一段录音上就自动收口；提前结束/取消时
    // timer_stop 发送端被 drop，线程立即醒来退出
    let (timer_stop_tx, timer_stop_rx) = mpsc::channel::<()>();
    st.active = Some(Active {
        id: record_id,
        rx: Some(job.rx),
        kill: job.kill,
        level_stop: Some(level_stop_tx),
        timer_stop: Some(timer_stop_tx),
        started_at: Instant::now(),
    });
    // 终态广播在持锁时先发：与松开侧的 Finalizing 严格按发生顺序到达
    let phase = VcPhase::Recording;
    emit_state(app, &phase);
    let level_app = app.clone();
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
    let worker_app = app.clone();
    std::thread::spawn(move || finalize_capture(&worker_app, active, guard));
    Ok(phase)
}

/// 收口线程主体：停流 → 排空 PCM → VAD 裁剪 → 识别 → 提交/报错。
/// 终态广播与放开收口闸在同一把状态锁内完成：按下侧看到闸放开时终态
/// 已经发出，不会出现 Idle 晚于新录音 Recording 的乱序。
fn finalize_capture<R: tauri::Runtime>(
    app: &AppHandle<R>,
    mut active: Active,
    mut guard: FinalizeGuard,
) {
    let seq = guard.seq;
    // 停采集：drop kill 发送端 → 常驻线程收尾 → 流停；rx 留着收尾帧。
    // 电平线程与 60 秒看门狗同时停掉，避免识别阶段继续广播或再次触发收口。
    active.kill = None;
    active.level_stop = None;
    active.timer_stop = None;
    let mut pcm: Vec<i16> = active.rx.take().map(drain_frames).unwrap_or_default();
    if truncate_to_record_limit(active.started_at.elapsed(), &mut pcm) {
        log::warn!(target: "voice", "录音达到 {MAX_RECORD_SECS}s 上限，已截断并自动收口");
    }
    let finish_phase = |app: &AppHandle<R>, guard: &mut FinalizeGuard, phase: VcPhase| {
        let mut st = capture_state();
        FinalizeGuard::clear_locked(&mut st, seq);
        emit_state(app, &phase);
        guard.disarm();
    };
    // VAD 裁剪：模型缺失时如实报错（不静默降级成整段送识别）
    let trimmed = match vad::VadSession::load(app) {
        Ok(mut session) => vad::trim_silence(&pcm, &mut session),
        Err(e) => {
            finish_phase(
                app,
                &mut guard,
                VcPhase::Error {
                    code: "vad_unavailable".into(),
                    message: e,
                },
            );
            return;
        }
    };
    if finalize_cancelled() {
        finish_phase(app, &mut guard, VcPhase::Cancelled);
        return;
    }
    if trimmed.is_empty() {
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
    let transcript = match transcribe_with_timeout(app, trimmed) {
        Ok(transcript) if transcript.trim().is_empty() => {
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
    // 提交与取消在同一把锁内裁决：取消后不登记在途回合，也不再发转录
    let mut st = capture_state();
    if st.cancel_finalize {
        // 识别期间被取消（如关闭语音操控开关）：丢弃结果，不建在途回合
        FinalizeGuard::clear_locked(&mut st, seq);
        emit_state(app, &VcPhase::Cancelled);
        guard.disarm();
        return;
    }
    let turn_id = uuid::Uuid::new_v4().to_string();
    // 先登记再发事件：主窗口/热键可能在事件到达后立刻动作，不能有窗口期
    turn_tracker().track(&turn_id, Instant::now());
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
    let active = {
        let mut st = capture_state();
        // 收口（VAD/识别）进行中：置取消标记，收口线程在产出转录前放弃结果
        if st.finalizing {
            st.cancel_finalize = true;
        }
        st.active.take()
    };
    if let Some(mut active) = active {
        active.kill = None; // 常驻线程收尾，流停
        active.level_stop = None;
        active.timer_stop = None;
        // 排空残留帧（发送端已关，try_recv 很快 Err，循环自然结束）
        while active_rx_drain(&mut active).is_some() {}
    }
    let phase = VcPhase::Cancelled;
    emit_state(app, &phase);
    Ok(phase)
}

/// 供开关关闭等路径调用：取消进行中的录音/收口（停流、停电平、丢弃缓冲）
pub(crate) fn cancel_active<R: tauri::Runtime>(app: &AppHandle<R>) {
    if let Err(e) = cancel_sync(app) {
        log::warn!(target: "voice", "取消进行中的语音会话失败：{e}");
    }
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
pub(crate) fn discard_tracked_turn(turn_id: &str) {
    turn_tracker().end(turn_id);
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
        turn_tracker().end(&self.turn_id);
        crate::bot::clear_pending_stop(&self.app, &self.session_id);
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
        let removed = turn_tracker().end(&self.turn_id);
        crate::bot::clear_pending_stop(&self.app, &self.session_id);
        if removed.is_some() {
            self.emit_terminal(status, detail);
        }
    }
}

impl<R: tauri::Runtime> Drop for VoiceTurnGuard<R> {
    fn drop(&mut self) {
        self.finish("failed", Some("语音回合未完成"));
    }
}

/// 主窗口把语音回合交给聊天发送链后绑定会话（只认当前在途的同一 turnId）
#[tauri::command]
pub fn vc_turn_bind(turn_id: String, session_id: String) -> CommandResult<()> {
    bind_tracked_turn(&turn_id, &session_id);
    Ok(())
}

/// 主窗口通知语音回合已结束（拒绝 / 发送失败 / 握手兜底）
#[tauri::command]
pub fn vc_turn_end<R: tauri::Runtime>(app: AppHandle<R>, turn_id: String) -> CommandResult<()> {
    if let Some(turn) = turn_tracker().end(&turn_id) {
        if let Some(sid) = turn.session_id.as_deref() {
            crate::bot::clear_pending_stop(&app, sid);
        }
    }
    Ok(())
}

/// 浮窗 / 主窗口停止当前语音回合：只认语音口径的待消费停止请求，
/// 返回置位数量（0 = 当前没有可停的语音回合）
#[tauri::command]
pub fn vc_stop<R: tauri::Runtime>(app: AppHandle<R>, session_id: String) -> Result<usize, String> {
    crate::bot::bot_stop_for_voice(&app, Some(session_id))
}

/// 模型循环出口的终态上报：绑定的语音回合结束时清掉在途登记
pub(crate) fn note_bot_turn_status(session_id: Option<&str>, status: &str) {
    turn_tracker().terminal_status(session_id, status);
}

/// 关闭语音操控时清掉在途登记，避免重新开启后热键被旧状态占住
pub(crate) fn clear_tracked_turn() {
    turn_tracker().clear();
}

/// 当前内核状态（胶囊挂载时对齐用；事件是主通道，命令是兜底）。
/// 只读不发事件：挂载查询不得用快照冲掉事件流里刚到的录音/工作态。
#[tauri::command]
pub fn vc_state() -> CommandResult<VcPhase> {
    let st = capture_state();
    Ok(current_phase(st.finalizing, st.active.is_some()))
}

/// 测试钩子：装一段假录音会话（无真实采集设备也能验关闭开关取消录音）
#[cfg(test)]
pub(crate) fn install_active_for_test() {
    let (kill_tx, _kill_rx) = mpsc::channel::<()>();
    let (level_tx, _level_rx) = mpsc::channel::<()>();
    let (frame_tx, frame_rx) = mpsc::channel::<Vec<i16>>();
    drop(frame_tx);
    capture_state().active = Some(Active {
        id: 0,
        rx: Some(frame_rx),
        kill: Some(kill_tx),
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
        tracker.bind(turn_id, sid);
    }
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

    /// 到上限后 PCM 截断到 60s × 16kHz；未到上限不动
    #[test]
    fn record_limit_truncates_pcm_only_after_deadline() {
        let mut short = vec![1_i16; 1600];
        assert!(!truncate_to_record_limit(
            Duration::from_secs(MAX_RECORD_SECS - 1),
            &mut short
        ));
        assert_eq!(short.len(), 1600, "未到上限不得截断");
        let cap = (MAX_RECORD_SECS as usize) * TARGET_SAMPLE_RATE;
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
        assert!(
            press.contains("blocklist_unavailable"),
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
            .split("pub fn vc_state")
            .nth(1)
            .and_then(|s| s.split("#[cfg(test)]").next())
            .expect("vc_state 必须存在");
        assert!(
            state.contains("current_phase") && state.contains("capture_state"),
            "vc_state 必须如实报告 finalizing 阶段"
        );
        assert!(
            !state.contains("emit_state"),
            "vc_state 只读不发事件，避免挂载快照冲掉刚到的状态事件"
        );
        let config = include_str!("../vc/config.rs");
        assert!(
            config.contains("cancel_active(app)"),
            "关闭语音操控开关必须取消进行中的录音"
        );
        for needle in [
            "CommandError::VcDisabled",
            "CommandError::VcUiAutomationOff",
            "CommandError::VcModelUnavailable",
            "CommandError::VcMicDenied",
        ] {
            assert!(
                press.contains(needle),
                "前置失败必须映射到语音错误码：{needle}"
            );
        }
        let preconditions = press
            .split("if !crate::vc::config::vc_enabled_with")
            .nth(1)
            .and_then(|s| s.split("let job = match audio::start_capture").next())
            .expect("按下前置检查区段必须存在");
        assert!(
            !preconditions.contains("CommandError::Internal"),
            "按下前置失败不得再统一降级为 Internal"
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
            "crate::voice::vc_stop",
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
        let active_pos = body.find("capture_state()").expect("必须检查并发会话");
        assert!(
            vc_pos < ui_pos && ui_pos < model_pos && model_pos < mic_pos && mic_pos < active_pos,
            "前置检查顺序：开关 → ui → 模型 → 麦克风权限 → 并发"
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

    /// 限时执行：按时完成返回结果，超时返回可读错误
    #[test]
    fn run_with_timeout_reports_result_and_timeout() {
        let ok = run_with_timeout(Duration::from_millis(200), || 7).expect("按时完成");
        assert_eq!(ok, 7);
        let timed_out = run_with_timeout(Duration::from_millis(10), || {
            std::thread::sleep(Duration::from_millis(120));
            9
        });
        assert!(
            timed_out.as_ref().is_err_and(|e| e.contains("超时")),
            "超时必须返回可读错误：{timed_out:?}"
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
            "turn_tracker().end(&self.turn_id)",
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
}
