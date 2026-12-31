//! 免提会话协调：静置退出、自动断句后的终稿分配、单槽待发转录与开口打断。
//!
//! 单槽不变量：`TurnTracker` 同一时刻只跟踪一个语音回合；旧轮仍在停止收敛时，
//! 新句终稿进入本模块的单槽 `pending`（latest-wins），等回合表清空（条件变量唤醒）
//! 再创建 turnId、迁预取、发 `vc-transcript-ready`。免提中每次说话起点都重新计
//! 静置计时；30 秒无新语音且无在途回合/识别/待发句时自动停会话并关麦。

use std::collections::HashMap;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::{AppHandle, Emitter, Runtime};

use super::listen::ListenMode;
use super::{VcPhase, VcSessionSnapshot};
use crate::error::CommandError;

/// 免提静置自动退出上限（毫秒）
pub(crate) const HANDSFREE_IDLE_TIMEOUT: Duration = Duration::from_secs(30);
/// 等待旧轮清空的上限（毫秒）
const PENDING_WAIT: Duration = Duration::from_secs(10);
/// 静置看门狗轮询间隔（毫秒）
const WATCHDOG_TICK: Duration = Duration::from_millis(250);
/// 每多少个看门狗 tick 复检一次开关 / 模型 / 权限（约 1 秒）
const HEALTH_CHECK_EVERY: u32 = 4;
/// 单句超长截断提示文案
const TRUNCATE_NOTICE: &str = "单句已达 30 秒上限，已自动发送";

/// 免提会话结束原因（审计 `vc.handsfree_stop` 的 reason 字段）
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StopReason {
    User,
    Hotkey,
    IdleTimeout,
    Disabled,
    Error,
    Exit,
}

impl StopReason {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            StopReason::User => "user",
            StopReason::Hotkey => "hotkey",
            StopReason::IdleTimeout => "idle_timeout",
            StopReason::Disabled => "disabled",
            StopReason::Error => "error",
            StopReason::Exit => "exit",
        }
    }
}

/// 采集前置失败原因（PTT 按下 / 免提启动 / 免提健康检查共用）
#[derive(Clone, Debug)]
pub(crate) enum CaptureGate {
    Disabled,
    UiAutomationOff,
    ModelUnavailable(String),
    MicDenied(String),
    BlockedApp(String),
    BlocklistUnavailable(String),
}

impl CaptureGate {
    pub(crate) fn error_phase(&self) -> VcPhase {
        match self {
            CaptureGate::Disabled => VcPhase::Idle,
            CaptureGate::UiAutomationOff => {
                Self::command_error_phase(CommandError::VcUiAutomationOff)
            }
            CaptureGate::ModelUnavailable(detail) => {
                Self::command_error_phase(CommandError::VcModelUnavailable(detail.clone()))
            }
            CaptureGate::MicDenied(detail) => {
                Self::command_error_phase(CommandError::VcMicDenied(detail.clone()))
            }
            CaptureGate::BlockedApp(app_name) => VcPhase::Error {
                code: "blocked_app".into(),
                message: format!(
                    "「{app_name}」在你设置的遮蔽名单里：不读取界面也不截图。可在 设置 › 语音操控 调整遮蔽名单。"
                ),
            },
            CaptureGate::BlocklistUnavailable(e) => VcPhase::Error {
                code: "blocklist_unavailable".into(),
                message: format!("读取遮蔽名单失败，为保护隐私不开启录音：{e}"),
            },
        }
    }

    fn command_error_phase(err: CommandError) -> VcPhase {
        VcPhase::Error {
            code: err.code().as_str().into(),
            message: err.message(),
        }
    }
}

/// 采集前置检查（按序快速失败）：功能开关 → UI 自动化总开关 → 模型就绪 →
/// 麦克风权限 → 遮蔽名单（命中或读取失败都不开麦）
pub(crate) fn capture_gate<R: Runtime>(app: &AppHandle<R>, stage: &str) -> Result<(), CaptureGate> {
    if !crate::vc::config::vc_enabled_with(app) {
        return Err(CaptureGate::Disabled);
    }
    if !crate::ui::ui_enabled_with(app, &crate::ui::SystemUiTokenStore) {
        return Err(CaptureGate::UiAutomationOff);
    }
    if !super::models::models_ready(app) {
        return Err(CaptureGate::ModelUnavailable(
            "语音模型未下载：请到 设置 › 语音操控 下载语音模型".into(),
        ));
    }
    let mic = super::permission::current();
    if mic != super::permission::MicPermission::Granted {
        return Err(CaptureGate::MicDenied(super::permission::hint_for(
            mic,
            super::permission::is_bundled(),
        )));
    }
    match crate::vc::blocklist::blocked_focused_app(app) {
        Ok(Some(app_name)) => {
            crate::audit::write_event(
                app,
                crate::audit::AuditLevel::Info,
                "vc.blocked_app_skip",
                &[("app", app_name.clone())],
            );
            Err(CaptureGate::BlockedApp(app_name))
        }
        Ok(None) => Ok(()),
        Err(e) => {
            crate::audit::write_event(
                app,
                crate::audit::AuditLevel::Warn,
                "vc.blocklist_unavailable",
                &[("stage", stage.to_string())],
            );
            Err(CaptureGate::BlocklistUnavailable(e.to_string()))
        }
    }
}

/// 免提会话状态事件载荷（广播：浮窗渲染免提中，主窗口发送钩子据此排队打断）
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct VcSessionEvent {
    pub(crate) active: bool,
    pub(crate) hands_free: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) notice: Option<String>,
}

/// 开口打断事件载荷（仅发 vc-pill）
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct VcBargeIn {
    pub(crate) interrupted_turn_id: String,
    pub(crate) utterance_id: String,
}

impl VcSessionSnapshot {
    pub(crate) fn from_phase(phase: &VcPhase, hands_free: bool) -> Self {
        match phase {
            VcPhase::Idle => Self {
                phase: "idle".into(),
                code: None,
                message: None,
                hands_free,
            },
            VcPhase::Recording => Self {
                phase: "recording".into(),
                code: None,
                message: None,
                hands_free,
            },
            VcPhase::Finalizing => Self {
                phase: "finalizing".into(),
                code: None,
                message: None,
                hands_free,
            },
            VcPhase::Cancelled => Self {
                phase: "cancelled".into(),
                code: None,
                message: None,
                hands_free,
            },
            VcPhase::Error { code, message } => Self {
                phase: "error".into(),
                code: Some(code.clone()),
                message: Some(message.clone()),
                hands_free,
            },
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct PendingTranscript {
    id: u64,
    text: String,
    utterance_id: String,
}

/// 触发过开口打断的句子 → 被打断的旧回合（停止词终稿迟到时仍按此语境拦截）
#[derive(Clone, Debug)]
struct BargeStopTarget {
    turn_id: String,
    session_id: Option<String>,
}

pub(crate) struct SessionState {
    active: bool,
    generation: u64,
    cancel_epoch: u64,
    last_voice_at: Instant,
    speech_active: bool,
    finals_in_flight: usize,
    pending: Option<PendingTranscript>,
    pending_seq: u64,
    barge_stops: HashMap<String, BargeStopTarget>,
    watchdog_stop: Option<mpsc::Sender<()>>,
    watchdog_join: Option<JoinHandle<()>>,
}

impl SessionState {
    fn new() -> Self {
        Self {
            active: false,
            generation: 0,
            cancel_epoch: 0,
            last_voice_at: Instant::now(),
            speech_active: false,
            finals_in_flight: 0,
            pending: None,
            pending_seq: 0,
            barge_stops: HashMap::new(),
            watchdog_stop: None,
            watchdog_join: None,
        }
    }

    pub(crate) fn is_active(&self) -> bool {
        self.active
    }

    /// 激活一次新的免提会话：重置全部会话内状态并创建看门狗停止通道
    pub(crate) fn activate(&mut self, now: Instant) -> (u64, mpsc::Receiver<()>) {
        self.generation = self.generation.wrapping_add(1);
        self.cancel_epoch = self.cancel_epoch.wrapping_add(1);
        self.active = true;
        self.last_voice_at = now;
        self.speech_active = false;
        self.finals_in_flight = 0;
        self.pending = None;
        self.pending_seq = 0;
        self.barge_stops.clear();
        let (tx, rx) = mpsc::channel();
        self.watchdog_stop = Some(tx);
        self.watchdog_join = None;
        (self.generation, rx)
    }

    pub(crate) fn attach_watchdog(&mut self, generation: u64, handle: JoinHandle<()>) {
        if self.active && self.generation == generation {
            self.watchdog_join = Some(handle);
        }
    }
}

static SESSION: OnceLock<Mutex<SessionState>> = OnceLock::new();

pub(crate) fn lock_state() -> MutexGuard<'static, SessionState> {
    SESSION
        .get_or_init(|| Mutex::new(SessionState::new()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

pub(crate) fn is_active() -> bool {
    lock_state().active
}

/// 当前正在聆听的句 id（收口时取，供延迟埋点与预取清理）
pub(crate) fn current_utterance_id() -> Option<String> {
    super::CURRENT_UTTERANCE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

/// 回收超时未绑定的旧回合并补写被丢弃的延迟记录
pub(crate) fn reap_stale_turn<R: Runtime>(app: &AppHandle<R>) {
    if let Some(turn_id) = super::reap_stale_unbound_turn(Instant::now()) {
        crate::vc::latency::finish_turn(app, &turn_id, "dropped");
    }
}

/// 纯静置判定：无在途活动且距最近语音活动达到上限
pub(crate) fn idle_due(
    now: Instant,
    last_voice_at: Instant,
    timeout: Duration,
    busy: bool,
) -> bool {
    !busy && now.saturating_duration_since(last_voice_at) >= timeout
}

pub(crate) fn emit_session_event<R: Runtime>(
    app: &AppHandle<R>,
    active: bool,
    hands_free: bool,
    notice: Option<String>,
) {
    let _ = app.emit(
        "vc-session",
        VcSessionEvent {
            active,
            hands_free,
            notice,
        },
    );
}

/// 说话起点：重置静置计时并标记正在说话
pub(crate) fn on_speech_start() {
    let mut st = lock_state();
    if !st.active {
        return;
    }
    st.last_voice_at = Instant::now();
    st.speech_active = true;
}

/// 一句结束：清掉正在说话标记并重置静置计时
pub(crate) fn on_speech_ended() {
    let mut st = lock_state();
    if !st.active {
        return;
    }
    st.speech_active = false;
    st.last_voice_at = Instant::now();
}

/// 免提单句终稿：递增在途识别计数并交后台线程限时识别
pub(crate) fn on_utterance<R: Runtime>(
    app: AppHandle<R>,
    utterance_id: String,
    pcm: Vec<i16>,
    max_duration: bool,
) {
    let token = {
        let mut st = lock_state();
        if !st.active {
            return;
        }
        st.finals_in_flight += 1;
        st.speech_active = false;
        st.last_voice_at = Instant::now();
        (st.generation, st.cancel_epoch)
    };
    if max_duration {
        emit_session_event(&app, true, true, Some(TRUNCATE_NOTICE.to_string()));
        crate::audit::write_event(
            &app,
            crate::audit::AuditLevel::Info,
            "vc.utterance_truncated",
            &[],
        );
    }
    std::thread::spawn(move || {
        let result = super::transcribe_with_timeout(&app, &utterance_id, pcm);
        complete_final(&app, token.0, token.1, utterance_id, result);
    });
}

/// 流式 VAD 打分失败：免提中按错误停会话并关麦；PTT 由既有收口流程处理。
/// 该回调跑在聆听线程上，停止会 join 聆听线程，必须换线程收尾避免自等待。
pub(crate) fn on_vad_error<R: Runtime>(app: AppHandle<R>, message: String) {
    if !is_active() {
        return;
    }
    std::thread::spawn(move || {
        let phase = VcPhase::Error {
            code: "vad_unavailable".into(),
            message,
        };
        if let Err(e) = stop_with_phase(&app, StopReason::Error, phase) {
            log::warn!(target: "voice::session", "VAD 错误后停止免提会话失败：{e}");
        }
    });
}

fn complete_final<R: Runtime>(
    app: &AppHandle<R>,
    generation: u64,
    cancel_epoch: u64,
    utterance_id: String,
    result: Result<String, String>,
) {
    let still_current = {
        let mut st = lock_state();
        if !st.active || st.generation != generation {
            return;
        }
        st.finals_in_flight = st.finals_in_flight.saturating_sub(1);
        st.last_voice_at = Instant::now();
        st.cancel_epoch == cancel_epoch
    };
    if !still_current {
        lock_state().barge_stops.remove(&utterance_id);
        crate::vc::latency::discard_utterance(&utterance_id);
        return;
    }
    match result {
        Ok(text) => {
            let text = text.trim().to_string();
            if text.is_empty() {
                lock_state().barge_stops.remove(&utterance_id);
                crate::vc::latency::discard_utterance(&utterance_id);
                log::debug!(
                    target: "voice::session",
                    "免提语音段识别为空 utterance={utterance_id}，忽略并继续聆听"
                );
                return;
            }
            crate::vc::latency::mark_final(&utterance_id);
            match resolve_voice_confirm(app, &text, false) {
                VoiceConfirmOutcome::None => {}
                VoiceConfirmOutcome::Answered => {
                    lock_state().barge_stops.remove(&utterance_id);
                    crate::vc::latency::discard_utterance(&utterance_id);
                    crate::vc::context::cancel_utterance_prefetch(&utterance_id);
                    return;
                }
                VoiceConfirmOutcome::Unclear => {
                    // 有待确认但这句话不是明确答复：按拒绝兜底落答复并打断旧轮，
                    // 后面照常走本地停止词与派发（这句话改当新指令或停止）
                    let _ = resolve_voice_confirm(app, &text, true);
                    on_barge_in(app.clone(), &utterance_id);
                }
            }
            if try_local_stop_word(app, Some(&utterance_id), &text) {
                crate::vc::latency::discard_utterance(&utterance_id);
                crate::vc::context::cancel_utterance_prefetch(&utterance_id);
                return;
            }
            match crate::voice::ask::resolve_voice_ask(app, &text) {
                crate::voice::ask::VoiceAskOutcome::None => {}
                crate::voice::ask::VoiceAskOutcome::Answered
                | crate::voice::ask::VoiceAskOutcome::Stale => {
                    lock_state().barge_stops.remove(&utterance_id);
                    crate::vc::latency::discard_utterance(&utterance_id);
                    crate::vc::context::cancel_utterance_prefetch(&utterance_id);
                    return;
                }
                crate::voice::ask::VoiceAskOutcome::Unclear => {
                    // 听不清或不像选项：按原口径强制打断旧轮（提问随后过期），
                    // 本句继续走停止词与派发
                    barge_in_inner(app.clone(), &utterance_id, true);
                    // 与本句开口打断在终稿先被停止词判定消费的时序对齐，
                    // 新指令派发前不保留本句的打断归因
                    lock_state().barge_stops.remove(&utterance_id);
                }
            }
            dispatch_transcript(app, generation, cancel_epoch, utterance_id, text);
        }
        Err(message) => {
            lock_state().barge_stops.remove(&utterance_id);
            crate::vc::latency::discard_utterance(&utterance_id);
            log::warn!(target: "voice::session", "免提终稿识别失败：{message}");
            let phase = VcPhase::Error {
                code: "asr_unavailable".into(),
                message,
            };
            if let Err(e) = stop_with_phase(app, StopReason::Error, phase) {
                log::warn!(target: "voice::session", "识别失败后停止免提会话失败：{e}");
            }
        }
    }
}

/// 本地停止词：整句精确命中白名单时直接停止。语境包括当前已绑定在途回合，
/// 以及本条句子上次触发过开口打断的旧回合（旧轮已先停、终稿迟到仍归因拦截）。
/// 不建新 turnId、不发转录、不落行、不调模型、不走快车道；返回是否已拦截。
pub(crate) fn try_local_stop_word<R: Runtime>(
    app: &AppHandle<R>,
    utterance_id: Option<&str>,
    transcript: &str,
) -> bool {
    let barge_target = utterance_id.and_then(|uid| lock_state().barge_stops.remove(uid));
    if !crate::vc::fastpath::is_local_stop_phrase(transcript) {
        return false;
    }
    let target = barge_target.or_else(|| {
        let tracker = super::turn_tracker();
        tracker.current.as_ref().and_then(|turn| {
            turn.session_id.as_ref().map(|sid| BargeStopTarget {
                turn_id: turn.turn_id.clone(),
                session_id: Some(sid.clone()),
            })
        })
    });
    let Some(target) = target else {
        return false;
    };
    let still_bound = {
        let tracker = super::turn_tracker();
        tracker.current.as_ref().is_some_and(|turn| {
            turn.turn_id == target.turn_id && turn.session_id == target.session_id
        })
    };
    if still_bound {
        if let Some(session_id) = target.session_id.clone() {
            match crate::bot::bot_stop_for_voice(app, Some(session_id.clone())) {
                Ok(stopped) if stopped > 0 => {
                    let _ = app.emit_to("vc-pill", "vc-stop-requested", ());
                }
                Ok(_) => {}
                Err(e) => log::warn!(target: "voice::session", "本地停止词停止语音回合失败：{e}"),
            }
        }
    }
    let mut fields: Vec<(&str, String)> = Vec::new();
    if let Some(session_id) = target.session_id {
        fields.push(("session", session_id));
    }
    fields.push(("turn", target.turn_id));
    crate::audit::write_event(app, crate::audit::AuditLevel::Info, "vc.stop_word", &fields);
    crate::vc::r#override::stop(None);
    true
}

fn dispatch_transcript<R: Runtime>(
    app: &AppHandle<R>,
    generation: u64,
    cancel_epoch: u64,
    utterance_id: String,
    text: String,
) {
    dispatch_transcript_with_wait(
        app,
        generation,
        cancel_epoch,
        utterance_id,
        text,
        PENDING_WAIT,
    );
}

fn dispatch_transcript_with_wait<R: Runtime>(
    app: &AppHandle<R>,
    generation: u64,
    cancel_epoch: u64,
    utterance_id: String,
    text: String,
    wait: Duration,
) {
    let turn_id = uuid::Uuid::new_v4().to_string();
    let mut superseded_utterance: Option<String> = None;
    let pending_id: Option<u64>;
    {
        let mut st = lock_state();
        if !st.active || st.generation != generation || st.cancel_epoch != cancel_epoch {
            crate::vc::latency::discard_utterance(&utterance_id);
            return;
        }
        if let Some(old) = st.pending.take() {
            superseded_utterance = Some(old.utterance_id);
        }
        if super::try_track_turn_if_idle(&turn_id) {
            pending_id = None;
        } else {
            st.pending_seq = st.pending_seq.wrapping_add(1);
            let id = st.pending_seq;
            pending_id = Some(id);
            st.pending = Some(PendingTranscript {
                id,
                text: text.clone(),
                utterance_id: utterance_id.clone(),
            });
        }
    }
    if let Some(old_utterance) = superseded_utterance {
        crate::vc::context::cancel_utterance_prefetch(&old_utterance);
        crate::vc::latency::record_dropped_utterance(app, &old_utterance, "superseded");
        crate::audit::write_event(
            app,
            crate::audit::AuditLevel::Warn,
            "vc.barge_in_dropped",
            &[("reason", "superseded".to_string())],
        );
    }
    if let Some(id) = pending_id {
        let waiter_app = app.clone();
        let waiter_utterance = utterance_id;
        std::thread::spawn(move || {
            pending_waiter_loop(
                waiter_app,
                generation,
                cancel_epoch,
                id,
                waiter_utterance,
                wait,
            );
        });
        return;
    }
    emit_transcript_ready(app, &utterance_id, turn_id, text);
}

fn emit_transcript_ready<R: Runtime>(
    app: &AppHandle<R>,
    utterance_id: &str,
    turn_id: String,
    text: String,
) {
    crate::vc::latency::begin_turn(&turn_id, utterance_id);
    crate::vc::context::migrate_prefetch_to_turn(utterance_id, &turn_id);
    let _ = app.emit(
        "vc-transcript-ready",
        super::VcTranscriptReady { turn_id, text },
    );
}

enum PendingDecision {
    Wait,
    Send(PendingTranscript, String),
    Timeout(PendingTranscript),
}

fn pending_waiter_loop<R: Runtime>(
    app: AppHandle<R>,
    generation: u64,
    cancel_epoch: u64,
    pending_id: u64,
    current_utterance: String,
    wait: Duration,
) {
    let deadline = Instant::now() + wait;
    loop {
        let decision = {
            let mut st = lock_state();
            if !st.active || st.generation != generation || st.cancel_epoch != cancel_epoch {
                crate::vc::latency::discard_utterance(&current_utterance);
                return;
            }
            let Some(current) = st.pending.as_ref() else {
                return;
            };
            if current.id != pending_id {
                crate::vc::latency::discard_utterance(&current_utterance);
                return;
            }
            if let Some(reaped) = super::reap_stale_unbound_turn(Instant::now()) {
                crate::vc::latency::finish_turn(&app, &reaped, "dropped");
                log::debug!(target: "voice::session", "回收超时未绑定的旧语音回合，释放待发队列");
            }
            let turn_id = uuid::Uuid::new_v4().to_string();
            if super::try_track_turn_if_idle(&turn_id) {
                match st.pending.take() {
                    Some(taken) => PendingDecision::Send(taken, turn_id),
                    None => return,
                }
            } else if Instant::now() >= deadline {
                match st.pending.take() {
                    Some(taken) => PendingDecision::Timeout(taken),
                    None => return,
                }
            } else {
                PendingDecision::Wait
            }
        };
        match decision {
            PendingDecision::Wait => {
                super::wait_turn_change(Duration::from_millis(100));
            }
            PendingDecision::Send(taken, turn_id) => {
                emit_transcript_ready(&app, &taken.utterance_id, turn_id, taken.text);
                return;
            }
            PendingDecision::Timeout(taken) => {
                crate::vc::context::cancel_utterance_prefetch(&taken.utterance_id);
                crate::vc::latency::record_dropped_utterance(&app, &taken.utterance_id, "timeout");
                crate::audit::write_event(
                    &app,
                    crate::audit::AuditLevel::Warn,
                    "vc.barge_in_dropped",
                    &[("reason", "timeout".to_string())],
                );
                let _ = current_utterance;
                let phase = VcPhase::Error {
                    code: "turn_pending".into(),
                    message: "上一轮还在停止中，请再说一次".into(),
                };
                super::emit_state(&app, &phase);
                return;
            }
        }
    }
}

/// 语音确认短语解析结果
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum VoiceConfirmReply {
    Approve,
    Deny,
    Unclear,
}

/// 语音确认短语白名单（`|` 分隔；归一后整句精确匹配，不做子串 / 前缀匹配）
const VOICE_CONFIRM_APPROVE: &str = "确认|确定|允许|同意|可以|没问题|好的|好|行|继续|是的|对|允许一次|yes|ok|okay|confirm|allow|approve|sure|go ahead";
const VOICE_CONFIRM_DENY: &str =
    "拒绝|取消|不要|不行|不可以|不允许|不同意|算了|不用了|no|nope|cancel|deny|reject|stop";

/// 整句解析语音确认答复（纯函数可测）：经 normalize_transcript 归一
/// （小写 / 去首尾标点 / 剥客套前后缀 / 折空白）后精确匹配白名单。
pub(crate) fn parse_voice_confirm_reply(input: &str) -> VoiceConfirmReply {
    let s = crate::vc::fastpath::normalize_transcript(input);
    if s.is_empty() {
        return VoiceConfirmReply::Unclear;
    }
    if VOICE_CONFIRM_APPROVE.split('|').any(|p| p == s) {
        return VoiceConfirmReply::Approve;
    }
    if VOICE_CONFIRM_DENY.split('|').any(|p| p == s) {
        return VoiceConfirmReply::Deny;
    }
    VoiceConfirmReply::Unclear
}

/// 待确认语音请求处理结果
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum VoiceConfirmOutcome {
    /// 当前没有待确认请求（整句与确认无关，调用方按普通语音继续）
    None,
    /// 已按语音答复落库（确认 / 拒绝 / 不明确兜底拒绝）
    Answered,
    /// 有待确认请求但这句话不是明确答复（仅免提、deny_when_unclear=false 时返回）
    Unclear,
}

/// 该语音会话是否有待语音确认的确认请求（确认卡仍挂着）
pub(crate) fn has_pending_voice_confirm<R: Runtime>(app: &AppHandle<R>, session_id: &str) -> bool {
    let map = crate::db::lock::lock_or_recover(crate::app_state::confirms(app), "voice confirm");
    map.values()
        .any(|r| r.voice && r.session_id.as_deref() == Some(session_id))
}

/// 取该会话最早的语音待确认条目（按入表时刻）
fn take_pending_voice_confirm<R: Runtime>(
    app: &AppHandle<R>,
    session_id: &str,
) -> Option<(String, crate::app_state::PendingConfirmRequest)> {
    let mut map =
        crate::db::lock::lock_or_recover(crate::app_state::confirms(app), "voice confirm");
    let id = map
        .iter()
        .filter(|(_, r)| r.voice && r.session_id.as_deref() == Some(session_id))
        .min_by_key(|(_, r)| r.created_at_ms)
        .map(|(id, _)| id.clone())?;
    map.remove(&id).map(|req| (id, req))
}

/// 把语音答复落到待确认请求上：批准恒为「仅本次」（always=false，绝不写信任
/// 名单）；拒绝留 confirm_denied；审计 vc.confirm_voice。
fn apply_voice_confirm<R: Runtime>(
    app: &AppHandle<R>,
    request_id: &str,
    req: crate::app_state::PendingConfirmRequest,
    approved: bool,
    reason: &str,
) {
    let crate::app_state::PendingConfirmRequest {
        tx,
        session_id,
        tool,
        ..
    } = req;
    crate::bot::skill_confirm_result(app, approved, session_id.as_deref(), request_id);
    if !approved {
        crate::audit_event!(
            app,
            crate::audit::AuditLevel::Info,
            "confirm_denied",
            "id" => request_id.chars().take(8).collect::<String>(),
            "reason" => "语音拒绝"
        );
    }
    crate::audit::write_event(
        app,
        crate::audit::AuditLevel::Info,
        "vc.confirm_voice",
        &[
            ("tool", tool),
            ("approved", approved.to_string()),
            ("reason", reason.to_string()),
        ],
    );
    if tx
        .send(crate::bot::ConfirmReply {
            approved,
            always: false,
        })
        .is_err()
    {
        log::debug!(target: "voice::session", "语音确认答复送达失败：等待方已退出");
    }
}

/// 处理一句语音对确认请求的答复。`deny_when_unclear`：句子不明确时是否按
/// 拒绝兜底落答复（PTT 收口为 true；免提为 false——免提会先打断旧轮再按新
/// 指令派发，由调用方以 true 再落拒绝）。
pub(crate) fn resolve_voice_confirm<R: Runtime>(
    app: &AppHandle<R>,
    transcript: &str,
    deny_when_unclear: bool,
) -> VoiceConfirmOutcome {
    let Some(session_id) = super::tracked_turn_session() else {
        return VoiceConfirmOutcome::None;
    };
    if !has_pending_voice_confirm(app, &session_id) {
        return VoiceConfirmOutcome::None;
    }
    let (approved, reason) = match parse_voice_confirm_reply(transcript) {
        VoiceConfirmReply::Approve => (true, "voice_approve"),
        VoiceConfirmReply::Deny => (false, "voice_deny"),
        VoiceConfirmReply::Unclear => {
            if !deny_when_unclear {
                return VoiceConfirmOutcome::Unclear;
            }
            (false, "voice_unclear_denied")
        }
    };
    let Some((request_id, req)) = take_pending_voice_confirm(app, &session_id) else {
        return VoiceConfirmOutcome::None;
    };
    apply_voice_confirm(app, &request_id, req, approved, reason);
    VoiceConfirmOutcome::Answered
}

/// 免提中收到开口打断：只在确有在途语音回合时生效；已绑定立即停，未绑定标记绑定即停。
/// 在途回合挂着语音待确认卡时不停回合——这句话可能是语音答复（确认 / 取消），
/// 交终稿解析处理；挂着待答提问时同样先不打断（交终稿解析选项 / 假设），
/// `force` 为真时跳过提问早退（听不清或新指令按原口径强制打断）。
pub(crate) fn on_barge_in<R: Runtime>(app: AppHandle<R>, utterance_id: &str) {
    barge_in_inner(app, utterance_id, false);
}

fn barge_in_inner<R: Runtime>(app: AppHandle<R>, utterance_id: &str, force: bool) {
    let target = {
        let mut st = lock_state();
        if !st.active {
            return;
        }
        if st.barge_stops.contains_key(utterance_id) {
            return;
        }
        st.last_voice_at = Instant::now();
        if let Some(sid) = super::tracked_turn_session() {
            if has_pending_voice_confirm(&app, &sid) {
                return;
            }
            if !force && crate::voice::ask::has_pending_for_session(&sid) {
                crate::voice::ask::arm_answer_intent(&sid);
                return;
            }
        }
        if let Some(reaped) = super::reap_stale_unbound_turn(Instant::now()) {
            crate::vc::latency::finish_turn(&app, &reaped, "dropped");
            return;
        }
        let Some(mark) = super::mark_stop_target() else {
            return;
        };
        let barge_target = match &mark {
            super::StopTarget::Bound {
                turn_id,
                session_id,
            } => BargeStopTarget {
                turn_id: turn_id.clone(),
                session_id: Some(session_id.clone()),
            },
            super::StopTarget::Unbound { turn_id } => BargeStopTarget {
                turn_id: turn_id.clone(),
                session_id: None,
            },
        };
        st.barge_stops
            .insert(utterance_id.to_string(), barge_target);
        mark
    };
    let turn_id = match &target {
        super::StopTarget::Bound { turn_id, .. } => turn_id.clone(),
        super::StopTarget::Unbound { turn_id } => turn_id.clone(),
    };
    if let super::StopTarget::Bound { session_id, .. } = &target {
        if let Err(e) = crate::bot::bot_stop_for_voice(&app, Some(session_id.clone())) {
            log::warn!(target: "voice::session", "开口打断停止旧回合失败：{e}");
        }
    }
    crate::audit::write_event(
        &app,
        crate::audit::AuditLevel::Info,
        "vc.barge_in",
        &[
            ("turn", turn_id.clone()),
            ("utterance", utterance_id.to_string()),
        ],
    );
    let _ = app.emit_to(
        "vc-pill",
        "vc-barge-in",
        VcBargeIn {
            interrupted_turn_id: turn_id,
            utterance_id: utterance_id.to_string(),
        },
    );
}

/// 免提取消当前句：丢弃在途识别/待发句/预取并清前端临时字，采集流保持打开
pub(crate) fn discard_current<R: Runtime>(app: &AppHandle<R>) {
    let dropped_pending = {
        let mut st = lock_state();
        if !st.active {
            return;
        }
        st.cancel_epoch = st.cancel_epoch.wrapping_add(1);
        st.speech_active = false;
        st.barge_stops.clear();
        st.last_voice_at = Instant::now();
        st.pending.take()
    };
    if let Some(pending) = dropped_pending {
        crate::vc::latency::record_dropped_utterance(app, &pending.utterance_id, "cancelled");
    }
    {
        let mut cs = super::capture_state();
        if let Some(active) = cs.active.as_mut() {
            if active.mode == ListenMode::Handsfree {
                if let Some(worker) = active.worker.as_mut() {
                    worker.discard_current();
                }
            }
        }
    }
    if let Some(uid) = super::take_current_utterance() {
        super::asr_lane(app).cancel_partials(&uid);
        crate::vc::latency::record_dropped_utterance(app, &uid, "cancelled");
    }
    crate::vc::context::cancel_active_prefetch();
    super::wake_turn_waiters();
    if is_active() {
        emit_session_event(app, true, true, None);
    }
}

fn stop_current_turn<R: Runtime>(app: &AppHandle<R>) -> Result<usize, String> {
    match super::mark_stop_target() {
        Some(super::StopTarget::Bound { session_id, .. }) => {
            crate::bot::bot_stop_for_voice(app, Some(session_id))
        }
        _ => Ok(0),
    }
}

/// 停止免提会话：幂等；关麦、清在途识别/待发/预取、停当前轮、发事件与审计
pub(crate) fn stop_with_phase<R: Runtime>(
    app: &AppHandle<R>,
    reason: StopReason,
    phase: VcPhase,
) -> Result<bool, String> {
    let (stop_tx, watchdog_join, dropped_pending) = {
        let mut st = lock_state();
        if !st.active {
            return Ok(false);
        }
        st.active = false;
        st.generation = st.generation.wrapping_add(1);
        st.cancel_epoch = st.cancel_epoch.wrapping_add(1);
        let dropped_pending = st.pending.take();
        st.speech_active = false;
        st.finals_in_flight = 0;
        st.barge_stops.clear();
        (
            st.watchdog_stop.take(),
            st.watchdog_join.take(),
            dropped_pending,
        )
    };
    drop(stop_tx);
    let turn_result = stop_current_turn(app);
    crate::vc::r#override::stop(None);
    if let Some(pending) = dropped_pending {
        crate::vc::latency::record_dropped_utterance(app, &pending.utterance_id, "stopped");
    }
    let active = {
        let mut cs = super::capture_state();
        match cs.active.as_ref() {
            Some(active) if active.mode == ListenMode::Handsfree => cs.active.take(),
            _ => None,
        }
    };
    if let Some(mut active) = active {
        active.level_stop = None;
        active.timer_stop = None;
        if let Some(mut worker) = active.worker.take() {
            worker.cancel();
        }
    }
    if let Some(uid) = super::take_current_utterance() {
        super::asr_lane(app).cancel_partials(&uid);
        crate::vc::latency::record_dropped_utterance(app, &uid, "stopped");
    }
    crate::vc::context::cancel_active_prefetch();
    super::wake_turn_waiters();
    if let Some(join) = watchdog_join {
        if join.thread().id() != std::thread::current().id() {
            let _ = join.join();
        }
    }
    emit_session_event(app, false, false, None);
    super::emit_state(app, &phase);
    crate::audit::write_event(
        app,
        crate::audit::AuditLevel::Info,
        "vc.handsfree_stop",
        &[("reason", reason.as_str().to_string())],
    );
    turn_result.map(|_| true)
}

pub(crate) fn stop_for_exit<R: Runtime>(app: &AppHandle<R>) {
    if !is_active() {
        return;
    }
    if let Err(e) = stop_with_phase(app, StopReason::Exit, VcPhase::Idle) {
        log::warn!(target: "voice::session", "应用退出时停止免提会话失败：{e}");
    }
}

/// 启动静置看门狗（调用方在激活会话后启动；句柄挂在会话状态上随停止收尾）
pub(crate) fn spawn_watchdog<R: Runtime>(
    app: AppHandle<R>,
    generation: u64,
    rx: mpsc::Receiver<()>,
) {
    let handle = std::thread::spawn(move || watchdog_loop(app, generation, rx));
    let mut st = lock_state();
    st.attach_watchdog(generation, handle);
}

fn watchdog_loop<R: Runtime>(app: AppHandle<R>, generation: u64, rx: mpsc::Receiver<()>) {
    watchdog_loop_with(
        app,
        generation,
        rx,
        HANDSFREE_IDLE_TIMEOUT,
        WATCHDOG_TICK,
        Some(HEALTH_CHECK_EVERY),
    );
}

fn watchdog_loop_with<R: Runtime>(
    app: AppHandle<R>,
    generation: u64,
    rx: mpsc::Receiver<()>,
    idle_timeout: Duration,
    tick: Duration,
    health_every: Option<u32>,
) {
    let mut ticks = 0_u32;
    loop {
        match rx.recv_timeout(tick) {
            Ok(()) | Err(RecvTimeoutError::Disconnected) => return,
            Err(RecvTimeoutError::Timeout) => {}
        }
        let snapshot = {
            let st = lock_state();
            if !st.active || st.generation != generation {
                return;
            }
            (
                st.last_voice_at,
                st.speech_active,
                st.finals_in_flight,
                st.pending.is_some(),
            )
        };
        if let Some(every) = health_every {
            ticks = ticks.wrapping_add(1);
            if every > 0 && ticks.is_multiple_of(every) {
                if let Err(gate) = capture_gate(&app, "handsfree") {
                    let (reason, phase) = match gate {
                        CaptureGate::Disabled => (StopReason::Disabled, VcPhase::Idle),
                        other => (StopReason::Error, other.error_phase()),
                    };
                    if let Err(e) = stop_with_phase(&app, reason, phase) {
                        log::warn!(target: "voice::session", "健康检查停止免提会话失败：{e}");
                    }
                    return;
                }
            }
        }
        let busy = snapshot.1 || snapshot.2 > 0 || snapshot.3 || super::tracker_has_current();
        let now = Instant::now();
        if busy {
            let mut st = lock_state();
            if st.active && st.generation == generation {
                st.last_voice_at = now;
            }
        } else if idle_due(now, snapshot.0, idle_timeout, false) {
            if let Err(e) = stop_with_phase(&app, StopReason::IdleTimeout, VcPhase::Idle) {
                log::warn!(target: "voice::session", "静置停止免提会话失败：{e}");
            }
            return;
        }
    }
}

#[cfg(test)]
#[path = "session_tests.rs"]
mod tests;
