//! 流式聆听内核：采集帧 → 逐块 VAD 打分 → 分段状态机（预录 / 起点确认 /
//! 静音断句 / 单句上限）+ 临时字调度。
//!
//! - 纯 `Segmenter` 只吃「帧 + 概率」吐事件，可用假评分源单测；
//! - `ScoreSource` 抽象 VAD 会话（生产为 Silero ONNX，测试可注入假源）；
//! - `run_worker` 在独立线程消费 `CaptureJob.rx`，cpal 回调只投帧不阻塞；
//!   PTT 手动收口只产最终语音段回给收口线程，免提模式按 700ms 静音自动断句。

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, TryRecvError};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

use crate::voice::audio::{CaptureJob, TARGET_RATE};
use crate::voice::vad::{VadSession, SPEECH_THRESHOLD};

/// 一帧时长（毫秒）：512 样本 @16k
pub(crate) const FRAME_MS: u64 = 32;
/// 起点前预录（毫秒）
pub(crate) const PRE_ROLL_MS: u64 = 400;
/// 预录环形缓冲帧数（约 13 帧 = 416ms，避免截首字）
pub(crate) const PRE_ROLL_FRAMES: usize = PRE_ROLL_MS.div_ceil(FRAME_MS) as usize;
/// 连续多少帧语音判定起点（2 帧 ≈ 64ms）
pub(crate) const ONSET_FRAMES: usize = 2;
/// 连续多少帧语音确认打断（3 帧 ≈ 96ms，降低误打断）
pub(crate) const BARGE_IN_FRAMES: usize = 3;
/// 免提断句尾部静音（毫秒）
pub(crate) const ENDPOINT_SILENCE_MS: u64 = 700;
/// 尾静音帧数（22 帧 = 704ms）
pub(crate) const ENDPOINT_SILENCE_FRAMES: usize = ENDPOINT_SILENCE_MS.div_ceil(FRAME_MS) as usize;
/// 句尾保留（毫秒，沿用既有 VAD 语义）
pub(crate) const TAIL_PAD_MS: u64 = 300;
/// 句尾保留样本数
pub(crate) const TAIL_PAD_SAMPLES: usize = TARGET_RATE as usize * TAIL_PAD_MS as usize / 1000;
/// 免提单句上限（毫秒）
pub(crate) const HANDSFREE_MAX_UTTERANCE_MS: u64 = 30_000;
/// 免提单句上限样本数
const HANDSFREE_MAX_SAMPLES: usize =
    TARGET_RATE as usize * (HANDSFREE_MAX_UTTERANCE_MS as usize / 1000);
/// 临时字起点：累计语音达到 1.2 秒后
pub(crate) const PARTIAL_MIN_SPEECH_MS: u64 = 1_200;
const PARTIAL_MIN_SPEECH_SAMPLES: usize =
    TARGET_RATE as usize * PARTIAL_MIN_SPEECH_MS as usize / 1000;
/// 临时字刷新间隔（毫秒）
pub(crate) const PARTIAL_INTERVAL_MS: u64 = 550;
const PARTIAL_INTERVAL_SAMPLES: usize = TARGET_RATE as usize * PARTIAL_INTERVAL_MS as usize / 1000;
/// 工作线程轮询命令的间隔（毫秒）
const WORKER_POLL_MS: u64 = 10;
/// 手动收口时等待采集尾帧的上限（毫秒）
const FINAL_DRAIN_TIMEOUT_MS: u64 = 200;

/// 聆听模式：PTT 手动收口 / 免提自动断句
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ListenMode {
    Ptt,
    Handsfree,
}

/// 一句话结束的原因
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SegmentEndReason {
    Manual,
    Silence,
    MaxDuration,
}

/// 纯分段器事件
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum SegmentEvent {
    SpeechStart {
        seq: u64,
    },
    BargeIn {
        seq: u64,
    },
    SpeechEnd {
        seq: u64,
        pcm: Vec<i16>,
        reason: SegmentEndReason,
    },
}

struct ActiveUtterance {
    seq: u64,
    pcm: Vec<i16>,
    last_speech_end: usize,
    consecutive_speech: usize,
    trailing_silence_frames: usize,
    speech_samples: usize,
    barge_emitted: bool,
}

fn trimmed_tail(active: &ActiveUtterance) -> Vec<i16> {
    let end = (active.last_speech_end + TAIL_PAD_SAMPLES).min(active.pcm.len());
    active.pcm[..end].to_vec()
}

/// 流式分段状态机：只依赖「帧 + 该帧语音概率」，与音频/模型解耦可单测。
pub(crate) struct Segmenter {
    mode: ListenMode,
    pre_roll: VecDeque<Vec<i16>>,
    idle_streak: usize,
    active: Option<ActiveUtterance>,
    next_seq: u64,
}

impl Segmenter {
    pub(crate) fn new(mode: ListenMode) -> Self {
        Self {
            mode,
            pre_roll: VecDeque::with_capacity(PRE_ROLL_FRAMES),
            idle_streak: 0,
            active: None,
            next_seq: 0,
        }
    }

    #[cfg(test)]
    pub(crate) fn has_active(&self) -> bool {
        self.active.is_some()
    }

    pub(crate) fn active_seq(&self) -> Option<u64> {
        self.active.as_ref().map(|a| a.seq)
    }

    pub(crate) fn active_pcm(&self) -> Option<&[i16]> {
        self.active.as_ref().map(|a| a.pcm.as_slice())
    }

    pub(crate) fn active_pcm_len(&self) -> usize {
        self.active.as_ref().map_or(0, |a| a.pcm.len())
    }

    pub(crate) fn active_speech_samples(&self) -> usize {
        self.active.as_ref().map_or(0, |a| a.speech_samples)
    }

    /// 喂一帧（512 样本级）与它的 VAD 概率，返回本次触发的事件。
    pub(crate) fn push(&mut self, frame: &[i16], prob: f32) -> Vec<SegmentEvent> {
        let mut events = Vec::new();
        let is_speech = prob >= SPEECH_THRESHOLD;
        if self.active.is_none() {
            if self.pre_roll.len() == PRE_ROLL_FRAMES {
                self.pre_roll.pop_front();
            }
            self.pre_roll.push_back(frame.to_vec());
            self.idle_streak = if is_speech { self.idle_streak + 1 } else { 0 };
            if self.idle_streak >= ONSET_FRAMES {
                let mut pcm = Vec::new();
                for f in self.pre_roll.drain(..) {
                    pcm.extend_from_slice(&f);
                }
                let onset_samples = self.idle_streak * frame.len();
                self.next_seq += 1;
                let seq = self.next_seq;
                self.active = Some(ActiveUtterance {
                    seq,
                    last_speech_end: pcm.len(),
                    pcm,
                    consecutive_speech: self.idle_streak,
                    trailing_silence_frames: 0,
                    speech_samples: onset_samples,
                    barge_emitted: false,
                });
                self.idle_streak = 0;
                events.push(SegmentEvent::SpeechStart { seq });
            }
            return events;
        }

        let mut finished: Option<SegmentEvent> = None;
        let mode = self.mode;
        if let Some(active) = self.active.as_mut() {
            active.pcm.extend_from_slice(frame);
            if is_speech {
                active.consecutive_speech += 1;
                active.trailing_silence_frames = 0;
                active.speech_samples += frame.len();
                active.last_speech_end = active.pcm.len();
                if !active.barge_emitted && active.consecutive_speech >= BARGE_IN_FRAMES {
                    active.barge_emitted = true;
                    events.push(SegmentEvent::BargeIn { seq: active.seq });
                }
            } else {
                active.consecutive_speech = 0;
                active.trailing_silence_frames += 1;
            }
            if mode == ListenMode::Handsfree {
                if active.trailing_silence_frames >= ENDPOINT_SILENCE_FRAMES {
                    finished = Some(SegmentEvent::SpeechEnd {
                        seq: active.seq,
                        pcm: trimmed_tail(active),
                        reason: SegmentEndReason::Silence,
                    });
                } else if active.pcm.len() >= HANDSFREE_MAX_SAMPLES {
                    active.pcm.truncate(HANDSFREE_MAX_SAMPLES);
                    finished = Some(SegmentEvent::SpeechEnd {
                        seq: active.seq,
                        pcm: active.pcm.clone(),
                        reason: SegmentEndReason::MaxDuration,
                    });
                }
            }
        }
        if let Some(event) = finished {
            self.active = None;
            events.push(event);
        }
        events
    }

    /// 手动收口（PTT 松开 / 免提结束）：有在途句就产出，不等静音；无语音返回 None。
    pub(crate) fn manual_finalize(&mut self) -> Option<SegmentEvent> {
        self.pre_roll.clear();
        self.idle_streak = 0;
        let active = self.active.take()?;
        Some(SegmentEvent::SpeechEnd {
            seq: active.seq,
            pcm: trimmed_tail(&active),
            reason: SegmentEndReason::Manual,
        })
    }

    /// 取消 / 新一轮开始：丢弃全部缓冲与状态
    pub(crate) fn reset(&mut self) {
        self.pre_roll.clear();
        self.idle_streak = 0;
        self.active = None;
    }
}

/// 临时字节拍器：累计语音 ≥1.2s 发第一条，此后约每 550ms 一条（同句 seq 递增）
#[derive(Default)]
pub(crate) struct PartialScheduler {
    seq: u64,
    next_due_samples: Option<usize>,
}

impl PartialScheduler {
    pub(crate) fn reset(&mut self) {
        *self = Self::default();
    }

    pub(crate) fn poll(&mut self, utterance_samples: usize, speech_samples: usize) -> Option<u64> {
        if speech_samples < PARTIAL_MIN_SPEECH_SAMPLES {
            return None;
        }
        let due = match self.next_due_samples {
            None => true,
            Some(due) => utterance_samples >= due,
        };
        if !due {
            return None;
        }
        self.seq += 1;
        self.next_due_samples = Some(utterance_samples + PARTIAL_INTERVAL_SAMPLES);
        Some(self.seq)
    }
}

/// 聆听线程发给会话层的内部事件
pub(crate) enum ListenEvent {
    SpeechStart {
        utterance_id: String,
    },
    BargeIn {
        utterance_id: String,
    },
    UtteranceEnded {
        utterance_id: String,
    },
    Utterance {
        utterance_id: String,
        pcm: Vec<i16>,
        reason: SegmentEndReason,
    },
    VadError {
        message: String,
    },
}

/// 聆听线程回给手动收口线程的结果
#[derive(Debug)]
pub(crate) enum ListenOutcome {
    Utterance {
        utterance_id: String,
        pcm: Vec<i16>,
        reason: SegmentEndReason,
    },
    NoSpeech,
    Error {
        code: &'static str,
        message: String,
    },
}

pub(crate) type ListenEventSink = Arc<dyn Fn(ListenEvent) + Send + Sync>;
pub(crate) type PartialFn = Arc<dyn Fn(&str, u64, Vec<i16>) + Send + Sync>;

/// VAD 逐块评分源（生产是 Silero 会话；测试可注入假源）
pub(crate) trait ScoreSource: Send {
    fn score(&mut self, chunk: &[i16]) -> Result<f32, String>;
    fn reset(&mut self);
    fn failure(&self) -> Option<String> {
        None
    }
}

impl ScoreSource for VadSession {
    fn score(&mut self, chunk: &[i16]) -> Result<f32, String> {
        self.score_chunk(chunk)
    }

    fn reset(&mut self) {
        VadSession::reset(self);
    }
}

struct FailedScorer(String);

impl ScoreSource for FailedScorer {
    fn score(&mut self, _chunk: &[i16]) -> Result<f32, String> {
        Err(self.0.clone())
    }

    fn reset(&mut self) {}

    fn failure(&self) -> Option<String> {
        Some(self.0.clone())
    }
}

enum WorkerCmd {
    Finalize {
        reply: mpsc::Sender<ListenOutcome>,
    },
    /// 免提取消当前句：丢弃分段缓冲与临时字，采集流保持打开
    DiscardCurrent,
    Cancel,
}

/// 聆听线程句柄：命令通道 + join；Drop 兜底取消并等线程退出（无残留）
pub(crate) struct ListeningHandle {
    cmd_tx: mpsc::Sender<WorkerCmd>,
    join: Option<JoinHandle<()>>,
    /// 放弃等待后静默旧线程的事件与临时字回调，避免超时残留干扰新会话
    muted: Arc<AtomicBool>,
}

impl ListeningHandle {
    /// 请求手动收口（PTT 松开）：停流→排空尾帧→产出最终语音段
    pub(crate) fn request_finalize(&mut self) -> Option<mpsc::Receiver<ListenOutcome>> {
        let (tx, rx) = mpsc::channel();
        if self.cmd_tx.send(WorkerCmd::Finalize { reply: tx }).is_ok() {
            Some(rx)
        } else {
            None
        }
    }

    /// 丢弃当前句但保持聆听线程运行（免提取消）
    pub(crate) fn discard_current(&mut self) {
        let _ = self.cmd_tx.send(WorkerCmd::DiscardCurrent);
    }

    /// 取消并等待聆听线程退出（丢弃缓冲，不产转录）
    pub(crate) fn cancel(&mut self) {
        let _ = self.cmd_tx.send(WorkerCmd::Cancel);
        self.join_worker();
    }

    /// 等待线程结束（已发出 Finalize 后调用）
    pub(crate) fn join_worker(&mut self) {
        if let Some(handle) = self.join.take() {
            let _ = handle.join();
        }
    }

    /// 放弃等待：静默旧线程并发送取消，join 句柄丢弃即分离，不阻塞调用线程
    pub(crate) fn detach(mut self) {
        self.muted.store(true, Ordering::SeqCst);
        let _ = self.cmd_tx.send(WorkerCmd::Cancel);
        self.join.take();
    }
}

impl Drop for ListeningHandle {
    fn drop(&mut self) {
        if self.join.is_some() {
            let _ = self.cmd_tx.send(WorkerCmd::Cancel);
            self.join_worker();
        }
    }
}

/// 启动聆听线程（生产入口）：VAD 会话在聆听线程内加载，加载失败也照常消费帧，
/// 收口时如实返回 `vad_unavailable`（不静默整段送识别）。
pub(crate) fn spawn<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    job: CaptureJob,
    mode: ListenMode,
    events: ListenEventSink,
    partials: PartialFn,
) -> ListeningHandle {
    let worker_app = app.clone();
    let scorer_loader = move || -> Box<dyn ScoreSource> {
        match VadSession::load(&worker_app) {
            Ok(session) => Box::new(session),
            Err(e) => Box::new(FailedScorer(e)),
        }
    };
    spawn_worker(job, mode, events, partials, scorer_loader)
}

fn spawn_worker(
    job: CaptureJob,
    mode: ListenMode,
    events: ListenEventSink,
    partials: PartialFn,
    load_scorer: impl FnOnce() -> Box<dyn ScoreSource> + Send + 'static,
) -> ListeningHandle {
    let muted = Arc::new(AtomicBool::new(false));
    let events_mute = Arc::clone(&muted);
    let raw_events = events;
    let events: ListenEventSink = Arc::new(move |event| {
        if !events_mute.load(Ordering::SeqCst) {
            raw_events(event);
        }
    });
    let partials_mute = Arc::clone(&muted);
    let raw_partials = partials;
    let partials: PartialFn = Arc::new(move |uid, seq, pcm| {
        if !partials_mute.load(Ordering::SeqCst) {
            raw_partials(uid, seq, pcm);
        }
    });
    let (cmd_tx, cmd_rx) = mpsc::channel();
    let join = std::thread::spawn(move || {
        let scorer = load_scorer();
        run_worker(job, mode, cmd_rx, events, partials, scorer);
    });
    ListeningHandle {
        cmd_tx,
        join: Some(join),
        muted,
    }
}

#[cfg(test)]
pub(crate) fn spawn_test_worker(
    mode: ListenMode,
    events: ListenEventSink,
    partials: PartialFn,
) -> (ListeningHandle, mpsc::Sender<Vec<i16>>) {
    struct AlwaysSpeech;

    impl ScoreSource for AlwaysSpeech {
        fn score(&mut self, chunk: &[i16]) -> Result<f32, String> {
            Ok(if chunk.iter().any(|s| s.abs() > 10) {
                0.9
            } else {
                0.0
            })
        }

        fn reset(&mut self) {}
    }

    spawn_test_worker_with_scorer(mode, events, partials, Box::new(AlwaysSpeech))
}

#[cfg(test)]
pub(crate) fn spawn_test_worker_with_scorer(
    mode: ListenMode,
    events: ListenEventSink,
    partials: PartialFn,
    scorer: Box<dyn ScoreSource>,
) -> (ListeningHandle, mpsc::Sender<Vec<i16>>) {
    let (frame_tx, rx) = mpsc::channel();
    let (kill_tx, _kill_rx) = mpsc::channel();
    let job = CaptureJob {
        rx,
        kill: Some(kill_tx),
        level: Arc::new(std::sync::atomic::AtomicU32::new(0)),
    };
    let handle = spawn_worker(job, mode, events, partials, move || scorer);
    (handle, frame_tx)
}

struct WorkerState {
    mode: ListenMode,
    segmenter: Segmenter,
    scheduler: PartialScheduler,
    current_utterance: Option<String>,
    vad_error: Option<String>,
}

fn handle_frame(
    state: &mut WorkerState,
    scorer: &mut dyn ScoreSource,
    frame: &[i16],
    events: &ListenEventSink,
    partials: &PartialFn,
) {
    if state.vad_error.is_some() {
        return;
    }
    let prob = match scorer.score(frame) {
        Ok(p) => p,
        Err(e) => {
            state.vad_error = Some(e.clone());
            state.segmenter.reset();
            state.scheduler.reset();
            if let Some(uid) = state.current_utterance.take() {
                events(ListenEvent::UtteranceEnded { utterance_id: uid });
            }
            events(ListenEvent::VadError { message: e });
            return;
        }
    };
    let segment_events = state.segmenter.push(frame, prob);
    for event in segment_events {
        match event {
            SegmentEvent::SpeechStart { seq } => {
                let _ = seq;
                state.scheduler.reset();
                let uid = uuid::Uuid::new_v4().to_string();
                state.current_utterance = Some(uid.clone());
                events(ListenEvent::SpeechStart { utterance_id: uid });
            }
            SegmentEvent::BargeIn { seq } => {
                let _ = seq;
                if let Some(uid) = state.current_utterance.clone() {
                    events(ListenEvent::BargeIn { utterance_id: uid });
                }
            }
            SegmentEvent::SpeechEnd { seq, pcm, reason } => {
                let _ = seq;
                let uid = state
                    .current_utterance
                    .take()
                    .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
                state.scheduler.reset();
                events(ListenEvent::UtteranceEnded {
                    utterance_id: uid.clone(),
                });
                if state.mode == ListenMode::Handsfree {
                    events(ListenEvent::Utterance {
                        utterance_id: uid,
                        pcm,
                        reason,
                    });
                }
                scorer.reset();
            }
        }
    }
    if let (Some(uid), Some(_seq)) = (
        state.current_utterance.clone(),
        state.segmenter.active_seq(),
    ) {
        if let Some(partial_seq) = state.scheduler.poll(
            state.segmenter.active_pcm_len(),
            state.segmenter.active_speech_samples(),
        ) {
            if let Some(pcm) = state.segmenter.active_pcm() {
                partials(&uid, partial_seq, pcm.to_vec());
            }
        }
    }
}

fn finish_outcome(
    state: &mut WorkerState,
    scorer: &dyn ScoreSource,
    events: &ListenEventSink,
) -> ListenOutcome {
    if state.vad_error.is_none() {
        state.vad_error = scorer.failure();
    }
    if let Some(message) = state.vad_error.take() {
        state.segmenter.reset();
        state.scheduler.reset();
        if let Some(uid) = state.current_utterance.take() {
            events(ListenEvent::UtteranceEnded { utterance_id: uid });
        }
        return ListenOutcome::Error {
            code: "vad_unavailable",
            message,
        };
    }
    match state.segmenter.manual_finalize() {
        Some(SegmentEvent::SpeechEnd { pcm, reason, .. }) => {
            let uid = state
                .current_utterance
                .take()
                .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
            events(ListenEvent::UtteranceEnded {
                utterance_id: uid.clone(),
            });
            state.scheduler.reset();
            ListenOutcome::Utterance {
                utterance_id: uid,
                pcm,
                reason,
            }
        }
        _ => {
            if let Some(uid) = state.current_utterance.take() {
                events(ListenEvent::UtteranceEnded { utterance_id: uid });
            }
            state.scheduler.reset();
            ListenOutcome::NoSpeech
        }
    }
}

fn run_worker(
    mut job: CaptureJob,
    mode: ListenMode,
    cmd_rx: mpsc::Receiver<WorkerCmd>,
    events: ListenEventSink,
    partials: PartialFn,
    mut scorer: Box<dyn ScoreSource>,
) {
    let mut state = WorkerState {
        mode,
        segmenter: Segmenter::new(mode),
        scheduler: PartialScheduler::default(),
        current_utterance: None,
        vad_error: None,
    };
    let mut stream_open = true;
    loop {
        match cmd_rx.try_recv() {
            Ok(WorkerCmd::Finalize { reply }) => {
                job.stop();
                while let Ok(frame) = job
                    .rx
                    .recv_timeout(Duration::from_millis(FINAL_DRAIN_TIMEOUT_MS))
                {
                    handle_frame(&mut state, &mut *scorer, &frame, &events, &partials);
                }
                let outcome = finish_outcome(&mut state, &*scorer, &events);
                let _ = reply.send(outcome);
                return;
            }
            Ok(WorkerCmd::DiscardCurrent) => {
                state.segmenter.reset();
                state.scheduler.reset();
                if let Some(uid) = state.current_utterance.take() {
                    events(ListenEvent::UtteranceEnded { utterance_id: uid });
                }
                scorer.reset();
            }
            Ok(WorkerCmd::Cancel) | Err(TryRecvError::Disconnected) => {
                job.stop();
                if let Some(uid) = state.current_utterance.take() {
                    events(ListenEvent::UtteranceEnded { utterance_id: uid });
                }
                state.segmenter.reset();
                state.scheduler.reset();
                return;
            }
            Err(TryRecvError::Empty) => {}
        }
        if !stream_open {
            std::thread::sleep(Duration::from_millis(WORKER_POLL_MS));
            continue;
        }
        match job.rx.recv_timeout(Duration::from_millis(WORKER_POLL_MS)) {
            Ok(frame) => handle_frame(&mut state, &mut *scorer, &frame, &events, &partials),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                stream_open = false;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU32;
    use std::sync::Mutex;

    fn frame_with(value: i16) -> Vec<i16> {
        vec![value; 512]
    }

    fn collect(seg: &mut Segmenter, frame: &[i16], prob: f32, out: &mut Vec<SegmentEvent>) {
        out.extend(seg.push(frame, prob));
    }

    /// 常量口径与方案默认参数一致
    #[test]
    fn constants_match_the_design() {
        assert_eq!(PRE_ROLL_MS, 400);
        assert_eq!(PRE_ROLL_FRAMES, 13);
        assert_eq!(ONSET_FRAMES, 2);
        assert_eq!(BARGE_IN_FRAMES, 3);
        assert_eq!(ENDPOINT_SILENCE_MS, 700);
        assert_eq!(ENDPOINT_SILENCE_FRAMES, 22);
        assert_eq!(TAIL_PAD_MS, 300);
        assert_eq!(TAIL_PAD_SAMPLES, 4800);
        assert_eq!(HANDSFREE_MAX_UTTERANCE_MS, 30_000);
        assert_eq!(PARTIAL_MIN_SPEECH_MS, 1_200);
        assert_eq!(PARTIAL_INTERVAL_MS, 550);
    }

    /// 起点需连续 2 帧；预录缓冲保留起点前约 13 帧，首字不被截掉
    #[test]
    fn onset_needs_two_frames_and_preserves_pre_roll() {
        let mut seg = Segmenter::new(ListenMode::Ptt);
        let mut events = Vec::new();
        for _ in 0..13 {
            collect(&mut seg, &frame_with(0), 0.0, &mut events);
        }
        assert!(events.is_empty(), "静音不得产生起点");
        collect(&mut seg, &frame_with(1000), 0.9, &mut events);
        assert!(events.is_empty(), "单帧语音不是起点（需连续 2 帧）");
        collect(&mut seg, &frame_with(2000), 0.9, &mut events);
        assert_eq!(events, vec![SegmentEvent::SpeechStart { seq: 1 }]);
        let active = seg.active_pcm().expect("起点后该有在途句");
        assert_eq!(active.len(), PRE_ROLL_FRAMES * 512);
        assert_eq!(active[0], 0, "应从句前预录开始");
        assert_eq!(
            active[PRE_ROLL_FRAMES * 512 - 1024],
            1000,
            "首帧语音必须在段内（不截首字）"
        );
        assert_eq!(seg.active_speech_samples(), 2 * 512);
        let end = seg.manual_finalize().expect("手动收口必须产出终段");
        match end {
            SegmentEvent::SpeechEnd { pcm, reason, .. } => {
                assert_eq!(reason, SegmentEndReason::Manual);
                assert_eq!(pcm.len(), PRE_ROLL_FRAMES * 512);
                assert_eq!(pcm[PRE_ROLL_FRAMES * 512 - 1024], 1000);
            }
            other => panic!(" unexpected event {other:?}"),
        }
    }

    /// 免提：尾部静音 700ms（22 帧）自动断句，句尾只保留 300ms 尾音
    #[test]
    fn handsfree_silence_endpoint_breaks_at_700ms() {
        let mut seg = Segmenter::new(ListenMode::Handsfree);
        let mut events = Vec::new();
        for _ in 0..10 {
            collect(&mut seg, &frame_with(500), 0.9, &mut events);
        }
        assert_eq!(
            events
                .iter()
                .filter(|e| matches!(e, SegmentEvent::SpeechStart { .. }))
                .count(),
            1
        );
        events.clear();
        let mut silent_frames = 0usize;
        let mut ended = None;
        for _ in 0..40 {
            collect(&mut seg, &frame_with(0), 0.0, &mut events);
            silent_frames += 1;
            if let Some(ev) = events
                .iter()
                .find(|e| matches!(e, SegmentEvent::SpeechEnd { .. }))
            {
                ended = Some(ev.clone());
                break;
            }
        }
        let SegmentEvent::SpeechEnd { pcm, reason, .. } = ended.expect("静音 700ms 应自动断句")
        else {
            unreachable!();
        };
        assert_eq!(reason, SegmentEndReason::Silence);
        assert_eq!(silent_frames, ENDPOINT_SILENCE_FRAMES);
        let elapsed_ms = silent_frames as u64 * FRAME_MS;
        assert!(
            (700u64..=700 + 64).contains(&elapsed_ms),
            "断句误差应在 ±64ms 内：{elapsed_ms}ms"
        );
        assert_eq!(pcm.len(), 10 * 512 + TAIL_PAD_SAMPLES, "句尾应保留 300ms");
        assert!(!seg.has_active(), "断句后回到空闲");
    }

    /// 免提单句 30s 上限强制收口并截断
    #[test]
    fn handsfree_max_utterance_ends_at_30s() {
        let mut seg = Segmenter::new(ListenMode::Handsfree);
        let mut events = Vec::new();
        let mut frames = 0usize;
        let mut end_event = None;
        for _ in 0..1200 {
            collect(&mut seg, &frame_with(321), 0.9, &mut events);
            frames += 1;
            if let Some(ev) = events
                .iter()
                .find(|e| matches!(e, SegmentEvent::SpeechEnd { .. }))
            {
                end_event = Some(ev.clone());
                break;
            }
        }
        let SegmentEvent::SpeechEnd { pcm, reason, .. } = end_event.expect("30s 必须强制收口")
        else {
            unreachable!();
        };
        assert_eq!(reason, SegmentEndReason::MaxDuration);
        assert_eq!(pcm.len(), HANDSFREE_MAX_SAMPLES);
        let elapsed_ms = frames as u64 * FRAME_MS;
        assert!(
            (elapsed_ms as i64 - 30_000).abs() <= 64,
            "30s 上限误差应 ≤64ms：{elapsed_ms}ms"
        );
    }

    /// PTT 手动收口不等 700ms 静音；取消/无语音不产句
    #[test]
    fn ptt_manual_finalize_is_immediate_and_silence_yields_nothing() {
        let mut seg = Segmenter::new(ListenMode::Ptt);
        let mut events = Vec::new();
        for _ in 0..20 {
            collect(&mut seg, &frame_with(0), 0.0, &mut events);
        }
        assert!(seg.manual_finalize().is_none(), "无语音不得产出句子");
        for _ in 0..3 {
            collect(&mut seg, &frame_with(7), 0.9, &mut events);
        }
        collect(&mut seg, &frame_with(0), 0.0, &mut events);
        assert!(
            !events
                .iter()
                .any(|e| matches!(e, SegmentEvent::SpeechEnd { .. })),
            "PTT 不应因静音自动断句"
        );
        let end = seg.manual_finalize().expect("松开即收口");
        assert!(matches!(
            end,
            SegmentEvent::SpeechEnd {
                reason: SegmentEndReason::Manual,
                ..
            }
        ));
    }

    /// 取消清空状态：不产终段；下一句 seq 递增且缓冲干净
    #[test]
    fn cancel_clears_buffers_and_next_utterance_starts_clean() {
        let mut seg = Segmenter::new(ListenMode::Ptt);
        let mut events = Vec::new();
        for _ in 0..3 {
            collect(&mut seg, &frame_with(9), 0.9, &mut events);
        }
        assert!(seg.has_active());
        seg.reset();
        assert!(!seg.has_active());
        assert!(seg.manual_finalize().is_none());
        events.clear();
        collect(&mut seg, &frame_with(1), 0.9, &mut events);
        collect(&mut seg, &frame_with(2), 0.9, &mut events);
        assert_eq!(events, vec![SegmentEvent::SpeechStart { seq: 2 }]);
        let pcm = seg.active_pcm().unwrap();
        assert_eq!(pcm.len(), 2 * 512, "取消后不得混入上一句缓冲");
    }

    /// 打断事件：连续 3 帧语音触发一次 BargeIn（与起点 2 帧区分）
    #[test]
    fn barge_in_emits_once_at_three_consecutive_speech_frames() {
        let mut seg = Segmenter::new(ListenMode::Handsfree);
        let mut events = Vec::new();
        collect(&mut seg, &frame_with(1), 0.9, &mut events);
        collect(&mut seg, &frame_with(2), 0.9, &mut events);
        assert_eq!(events, vec![SegmentEvent::SpeechStart { seq: 1 }]);
        events.clear();
        collect(&mut seg, &frame_with(3), 0.9, &mut events);
        assert_eq!(events, vec![SegmentEvent::BargeIn { seq: 1 }]);
        events.clear();
        for _ in 0..3 {
            collect(&mut seg, &frame_with(4), 0.9, &mut events);
        }
        assert!(events.is_empty(), "同句打断只触发一次");
    }

    /// 临时字节拍：累计语音满 1.2s 才出第一条，此后间隔约 550ms
    #[test]
    fn partial_scheduler_waits_for_1200ms_speech_and_cadences_550ms() {
        let mut sched = PartialScheduler::default();
        let mut stamps = Vec::new();
        for frame_idx in 1usize..=120 {
            let max_val = frame_idx * 512;
            if let Some(seq) = sched.poll(max_val, max_val) {
                stamps.push((frame_idx, seq));
            }
        }
        assert!(stamps.len() >= 3, "长语音应产出多条临时字：{stamps:?}");
        let first_ms = stamps[0].0 as u64 * FRAME_MS;
        assert!(
            (1200..1200 + 64).contains(&first_ms),
            "首条应在累计语音 1.2s 附近：{first_ms}ms"
        );
        assert_eq!(stamps[0].1, 1);
        for pair in stamps.windows(2) {
            let gap_ms = (pair[1].0 - pair[0].0) as u64 * FRAME_MS;
            assert!(
                (544..=576).contains(&gap_ms),
                "刷新间隔约 550ms（±32ms 帧量化）：{gap_ms}ms"
            );
            assert_eq!(pair[1].1, pair[0].1 + 1, "同句 seq 必须递增");
        }
        // 语音累计不足 1.2s：静音再多也不发
        let mut sched2 = PartialScheduler::default();
        assert!(sched2.poll(40 * 512, 10 * 512).is_none());
    }

    fn fake_job() -> (CaptureJob, mpsc::Sender<Vec<i16>>) {
        let (tx, rx) = mpsc::channel();
        let (kill_tx, _kill_rx) = mpsc::channel();
        let job = CaptureJob {
            rx,
            kill: Some(kill_tx),
            level: Arc::new(AtomicU32::new(0)),
        };
        (job, tx)
    }

    struct LevelScorer;
    impl ScoreSource for LevelScorer {
        fn score(&mut self, chunk: &[i16]) -> Result<f32, String> {
            let level = chunk.first().copied().unwrap_or(0).abs();
            Ok(if level > 10 { 0.9 } else { 0.0 })
        }
        fn reset(&mut self) {}
    }

    /// 聆听线程：VAD 模型缺失时收口如实报 vad_unavailable（不静默送识别）
    #[test]
    fn worker_reports_vad_unavailable_when_model_missing() {
        let (job, _frame_tx) = fake_job();
        let events: ListenEventSink = Arc::new(|_| {});
        let partials: PartialFn = Arc::new(|_, _, _| {});
        let mut handle = spawn_worker(job, ListenMode::Ptt, events, partials, || {
            Box::new(FailedScorer(
                "VAD 模型未下载：请到 设置 › 语音操控 下载语音模型".into(),
            ))
        });
        let rx = handle.request_finalize().expect("worker 应接受收口");
        let outcome = rx
            .recv_timeout(Duration::from_secs(2))
            .expect("收口必须返回");
        match outcome {
            ListenOutcome::Error { code, message } => {
                assert_eq!(code, "vad_unavailable");
                assert!(message.contains("VAD 模型未下载"));
            }
            other => panic!("应报 vad_unavailable：{other:?}"),
        }
        handle.join_worker();
    }

    /// 聆听线程：起点事件 + 预录保留 + 收口回传最终段
    #[test]
    fn worker_emits_speech_start_and_returns_utterance() {
        let (job, frame_tx) = fake_job();
        let (ev_tx, ev_rx) = mpsc::channel();
        let events: ListenEventSink = Arc::new(move |e| {
            let _ = ev_tx.send(e);
        });
        let partials: PartialFn = Arc::new(|_, _, _| {});
        let mut handle = spawn_worker(job, ListenMode::Ptt, events, partials, || {
            Box::new(LevelScorer)
        });
        for _ in 0..5 {
            frame_tx.send(frame_with(0)).unwrap();
        }
        for _ in 0..3 {
            frame_tx.send(frame_with(1000)).unwrap();
        }
        let mut saw_start = false;
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        while !saw_start {
            let ev = ev_rx
                .recv_timeout(Duration::from_millis(100))
                .expect("应收到事件");
            if matches!(ev, ListenEvent::SpeechStart { .. }) {
                saw_start = true;
            }
            assert!(std::time::Instant::now() < deadline, "等待起点超时");
        }
        let rx = handle.request_finalize().expect("收口");
        let outcome = rx.recv_timeout(Duration::from_secs(2)).expect("结果");
        match outcome {
            ListenOutcome::Utterance { pcm, reason, .. } => {
                assert_eq!(reason, SegmentEndReason::Manual);
                assert!(pcm.len() >= 3 * 512, "语音主体不得丢失");
                assert!(pcm.contains(&1000), "首字必须在段内");
            }
            other => panic!("应产出语音段：{other:?}"),
        }
        handle.join_worker();
    }

    /// 聆听线程：长语音按节拍产出临时字；收口/取消后不再回调
    #[test]
    fn worker_emits_partials_then_cancels_cleanly() {
        let (job, frame_tx) = fake_job();
        let events: ListenEventSink = Arc::new(|_| {});
        let partials_seen = Arc::new(Mutex::new(Vec::<(u64, usize)>::new()));
        let partials_clone = partials_seen.clone();
        let partials: PartialFn = Arc::new(move |_uid, seq, pcm| {
            partials_clone.lock().unwrap().push((seq, pcm.len()));
        });
        let mut handle = spawn_worker(job, ListenMode::Ptt, events, partials, || {
            Box::new(LevelScorer)
        });
        for _ in 0..45 {
            frame_tx.send(frame_with(1000)).unwrap();
        }
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        loop {
            if !partials_seen.lock().unwrap().is_empty() {
                break;
            }
            assert!(std::time::Instant::now() < deadline, "等待临时字超时");
            std::thread::sleep(Duration::from_millis(5));
        }
        let seen = partials_seen.lock().unwrap().clone();
        assert_eq!(seen[0].0, 1, "首条临时字 seq 从 1 起");
        assert!(seen[0].1 >= 38 * 512, "首条至少覆盖 1.2s 累计语音");
        handle.cancel();
        let count = partials_seen.lock().unwrap().len();
        std::thread::sleep(Duration::from_millis(30));
        assert_eq!(
            partials_seen.lock().unwrap().len(),
            count,
            "取消后聆听线程已退出，不得再产出临时字"
        );
    }

    /// 20 次启停无残留：每次 cancel 后 join 立即返回（线程已结束）
    #[test]
    fn twenty_worker_sessions_cancel_and_join_without_residue() {
        for _ in 0..20 {
            let (job, frame_tx) = fake_job();
            let events: ListenEventSink = Arc::new(|_| {});
            let partials: PartialFn = Arc::new(|_, _, _| {});
            let mut handle = spawn_worker(job, ListenMode::Ptt, events, partials, || {
                Box::new(LevelScorer)
            });
            frame_tx.send(frame_with(1000)).unwrap();
            frame_tx.send(frame_with(1000)).unwrap();
            std::thread::sleep(Duration::from_millis(2));
            handle.cancel();
        }
    }

    /// 模型加载失败：无帧也要在收口时报错（不能因为没有评分调用而漏掉）
    #[test]
    fn missing_model_error_without_any_frames() {
        let (job, _frame_tx) = fake_job();
        let events: ListenEventSink = Arc::new(|_| {});
        let partials: PartialFn = Arc::new(|_, _, _| {});
        let mut handle = spawn_worker(job, ListenMode::Ptt, events, partials, || {
            Box::new(FailedScorer("模型未下载".into()))
        });
        let rx = handle.request_finalize().unwrap();
        let outcome = rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(matches!(
            outcome,
            ListenOutcome::Error {
                code: "vad_unavailable",
                ..
            }
        ));
        handle.join_worker();
    }

    struct BlockingScorer {
        entered: Arc<(Mutex<bool>, std::sync::Condvar)>,
        release: Arc<(Mutex<bool>, std::sync::Condvar)>,
    }

    impl ScoreSource for BlockingScorer {
        fn score(&mut self, _chunk: &[i16]) -> Result<f32, String> {
            {
                let (lock, cv) = &*self.entered;
                *lock.lock().unwrap_or_else(|e| e.into_inner()) = true;
                cv.notify_all();
            }
            let (lock, cv) = &*self.release;
            let mut done = lock.lock().unwrap_or_else(|e| e.into_inner());
            while !*done {
                done = cv.wait(done).unwrap_or_else(|e| e.into_inner());
            }
            Ok(0.9)
        }
        fn reset(&mut self) {}
    }

    /// 收口超时放弃：detach 立即返回，旧线程恢复后事件/临时字全部静默
    #[test]
    fn detach_mutes_stuck_worker_without_blocking() {
        let (job, frame_tx) = fake_job();
        let entered = Arc::new((Mutex::new(false), std::sync::Condvar::new()));
        let release = Arc::new((Mutex::new(false), std::sync::Condvar::new()));
        let entered_scorer = Arc::clone(&entered);
        let release_scorer = Arc::clone(&release);
        let (ev_tx, ev_rx) = mpsc::channel();
        let events: ListenEventSink = Arc::new(move |event| {
            let _ = ev_tx.send(event);
        });
        let (part_tx, part_rx) = mpsc::channel();
        let partials: PartialFn = Arc::new(move |uid, seq, pcm| {
            let _ = part_tx.send((uid.to_string(), seq, pcm.len()));
        });
        let handle = spawn_worker(job, ListenMode::Ptt, events, partials, move || {
            Box::new(BlockingScorer {
                entered: entered_scorer,
                release: release_scorer,
            })
        });
        for _ in 0..3 {
            frame_tx.send(frame_with(1000)).unwrap();
        }
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        {
            let (lock, cv) = &*entered;
            let mut seen = lock.lock().unwrap_or_else(|e| e.into_inner());
            while !*seen {
                let left = deadline.saturating_duration_since(std::time::Instant::now());
                assert!(!left.is_zero(), "等待 worker 进入评分超时");
                let guard = cv
                    .wait_timeout(seen, left)
                    .unwrap_or_else(|e| e.into_inner())
                    .0;
                seen = guard;
            }
        }
        let start = std::time::Instant::now();
        handle.detach();
        assert!(
            start.elapsed() < Duration::from_millis(200),
            "detach 不得阻塞等待卡住的聆听线程"
        );
        {
            let (lock, cv) = &*release;
            *lock.lock().unwrap_or_else(|e| e.into_inner()) = true;
            cv.notify_all();
        }
        std::thread::sleep(Duration::from_millis(80));
        assert!(ev_rx.try_recv().is_err(), "detach 后旧线程事件必须静默");
        assert!(part_rx.try_recv().is_err(), "detach 后旧线程临时字必须静默");
        drop(frame_tx);
    }
}
