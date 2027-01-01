//! 语音识别的全局单线程调度队列（partial / final）。
//!
//! SenseVoice 是非流式整段识别，且全局 `ENGINE` 的会话锁用 `try_lock` 防孤儿
//! 线程永久阻塞重试。若 partial（临时字）与 final（终稿）各自并发调用识别，
//! 就会互相撞锁、让终稿报「上一次语音识别尚未完成」。所有语音识别任务统一
//! 提交给同一个 worker 串行执行：
//! - partial 只做视觉反馈：单飞合并（同句在途最多一个 + 一个待跑最新）、
//!   输入只取最近 12 秒、解码超预算自动降频直至本轮停用、错误一律吞掉；
//! - final 优先：入队即丢弃排队中的 partial，等在途 partial 完成后立刻执行，
//!   不因 partial 改变终稿错误口径（超时由调用方按既有 30 秒口径处理）。

use std::collections::{HashSet, VecDeque};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// 临时字单次输入上限：只取最近 12 秒（超长时临时字仅作视觉反馈）
const PARTIAL_MAX_INPUT_SECS: usize = 12;
const PARTIAL_WINDOW_SAMPLES: usize =
    PARTIAL_MAX_INPUT_SECS * crate::voice::audio::TARGET_RATE as usize;

/// partial 基础刷新间隔（与聆听内核的调度节奏同源）
const PARTIAL_BASE_INTERVAL_MS: u64 = crate::voice::listen::PARTIAL_INTERVAL_MS;
/// 上次 partial 解码耗时超过它就降频（间隔翻倍）
const PARTIAL_SLOW_MS: u64 = 400;
/// 间隔翻倍的上限
const PARTIAL_INTERVAL_MAX_MS: u64 = 2_000;
/// 单次 partial 解码耗时超过它记一次超预算
const PARTIAL_DISABLE_MS: u64 = 1_200;
/// 连续超预算达到次数后本轮停用临时字
const PARTIAL_DISABLE_STREAK: u32 = 2;
/// 间隔判定容差：生产侧 550ms 固定节拍的调度抖动不误杀
const PARTIAL_GAP_TOLERANCE_MS: u64 = 40;

/// 识别后端：输入 16k 单声道 PCM，返回文本或可读错误。
pub(crate) type TranscribeFn = Arc<dyn Fn(&[i16]) -> Result<String, String> + Send + Sync>;

/// 临时字结果回调：仅在解码成功且文本非空时调用（错误在队列内吞掉）。
pub(crate) type PartialSink = Arc<dyn Fn(&str, u64, &str) + Send + Sync>;

/// partial 自适应节流状态：观察解码耗时并决定下一次是否允许启动。
#[derive(Debug)]
pub(crate) struct PartialThrottle {
    interval_ms: u64,
    slow_streak: u32,
    disabled: bool,
}

impl Default for PartialThrottle {
    fn default() -> Self {
        Self {
            interval_ms: PARTIAL_BASE_INTERVAL_MS,
            slow_streak: 0,
            disabled: false,
        }
    }
}

impl PartialThrottle {
    /// 记录一次 partial 解码耗时（毫秒），更新降频 / 停用状态。
    /// - 耗时 > 400ms：间隔翻倍（上限 2s）；
    /// - 连续 2 次耗时 > 1200ms：本轮停用临时字（只保留终稿）。
    pub(crate) fn observe(&mut self, duration_ms: u64) {
        if duration_ms > PARTIAL_SLOW_MS {
            self.interval_ms = (self.interval_ms * 2).min(PARTIAL_INTERVAL_MAX_MS);
        }
        if duration_ms > PARTIAL_DISABLE_MS {
            self.slow_streak += 1;
            if self.slow_streak >= PARTIAL_DISABLE_STREAK {
                self.disabled = true;
            }
        } else {
            self.slow_streak = 0;
        }
    }

    pub(crate) fn disabled(&self) -> bool {
        self.disabled
    }

    pub(crate) fn interval_ms(&self) -> u64 {
        self.interval_ms
    }

    /// 距上次 partial 启动已过 elapsed_ms 时是否允许启动（含节拍容差）
    pub(crate) fn allows_start(&self, elapsed_ms: u64) -> bool {
        !self.disabled && elapsed_ms + PARTIAL_GAP_TOLERANCE_MS >= self.interval_ms
    }
}

/// 临时字输入窗口：超过上限取尾部（最近 12 秒）
fn tail_window(pcm: &[i16]) -> &[i16] {
    if pcm.len() > PARTIAL_WINDOW_SAMPLES {
        &pcm[pcm.len() - PARTIAL_WINDOW_SAMPLES..]
    } else {
        pcm
    }
}

enum LaneCmd {
    Partial {
        utterance_id: String,
        seq: u64,
        pcm: Vec<i16>,
    },
    Final {
        utterance_id: String,
        pcm: Vec<i16>,
        reply: Sender<Result<String, String>>,
    },
    Cancel {
        utterance_id: String,
    },
}

struct PendingPartial {
    utterance_id: String,
    seq: u64,
    pcm: Vec<i16>,
}

struct FinalTask {
    utterance_id: String,
    pcm: Vec<i16>,
    reply: Sender<Result<String, String>>,
}

/// 全局识别队列句柄：克隆代价低，内部只有一个串行 worker 线程。
pub(crate) struct AsrLane {
    tx: Sender<LaneCmd>,
}

impl AsrLane {
    /// 启动队列 worker（测试可注入 mock 后端与结果回调；生产注入 `asr::transcribe`）。
    pub(crate) fn spawn(transcribe: TranscribeFn, on_partial: PartialSink) -> Self {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || lane_loop(rx, transcribe, on_partial));
        Self { tx }
    }

    /// 提交一个临时字任务（丢弃式结果；过期/合并/节流由队列裁决）
    pub(crate) fn submit_partial(&self, utterance_id: &str, seq: u64, pcm: Vec<i16>) {
        let _ = self.tx.send(LaneCmd::Partial {
            utterance_id: utterance_id.to_string(),
            seq,
            pcm,
        });
    }

    /// 丢弃某句排队中的临时字（收口/取消时清空）
    pub(crate) fn cancel_partials(&self, utterance_id: &str) {
        let _ = self.tx.send(LaneCmd::Cancel {
            utterance_id: utterance_id.to_string(),
        });
    }

    /// 提交终稿识别任务并返回结果接收端（超时由调用方控制）
    pub(crate) fn submit_final(
        &self,
        utterance_id: &str,
        pcm: Vec<i16>,
    ) -> Receiver<Result<String, String>> {
        let (tx, rx) = mpsc::channel();
        let _ = self.tx.send(LaneCmd::Final {
            utterance_id: utterance_id.to_string(),
            pcm,
            reply: tx,
        });
        rx
    }
}

fn absorb(
    cmd: LaneCmd,
    pending: &mut Option<PendingPartial>,
    finals: &mut VecDeque<FinalTask>,
    final_pending: &mut HashSet<String>,
) {
    match cmd {
        LaneCmd::Partial {
            utterance_id,
            seq,
            pcm,
        } => {
            if final_pending.contains(&utterance_id) {
                return;
            }
            if let Some(cur) = pending {
                if cur.utterance_id == utterance_id && cur.seq >= seq {
                    return;
                }
            }
            *pending = Some(PendingPartial {
                utterance_id,
                seq,
                pcm,
            });
        }
        LaneCmd::Final {
            utterance_id,
            pcm,
            reply,
        } => {
            final_pending.insert(utterance_id.clone());
            *pending = None;
            finals.push_back(FinalTask {
                utterance_id,
                pcm,
                reply,
            });
        }
        LaneCmd::Cancel { utterance_id } => {
            if pending
                .as_ref()
                .is_some_and(|p| p.utterance_id == utterance_id)
            {
                *pending = None;
            }
        }
    }
}

fn lane_loop(rx: Receiver<LaneCmd>, transcribe: TranscribeFn, on_partial: PartialSink) {
    let mut pending_partial: Option<PendingPartial> = None;
    let mut finals: VecDeque<FinalTask> = VecDeque::new();
    let mut final_pending: HashSet<String> = HashSet::new();
    let mut throttle_uid: Option<String> = None;
    let mut throttle = PartialThrottle::default();
    let mut last_partial_start: Option<Instant> = None;

    loop {
        if finals.is_empty() && pending_partial.is_none() {
            match rx.recv() {
                Ok(cmd) => absorb(cmd, &mut pending_partial, &mut finals, &mut final_pending),
                Err(_) => break,
            }
        }
        // 先把已经到达的命令全部并入状态：终稿入队会立刻清掉排队 partial
        while let Ok(cmd) = rx.try_recv() {
            absorb(cmd, &mut pending_partial, &mut finals, &mut final_pending);
        }
        // 终稿优先于任何排队 partial
        if let Some(task) = finals.pop_front() {
            let result = transcribe(&task.pcm);
            let _ = task.reply.send(result);
            final_pending.remove(&task.utterance_id);
            continue;
        }
        let Some(pending) = pending_partial.as_ref() else {
            continue;
        };
        if final_pending.contains(&pending.utterance_id) {
            pending_partial = None;
            continue;
        }
        if throttle_uid.as_deref() != Some(pending.utterance_id.as_str()) {
            throttle_uid = Some(pending.utterance_id.clone());
            throttle = PartialThrottle::default();
            last_partial_start = None;
        }
        if throttle.disabled() {
            pending_partial = None;
            continue;
        }
        if let Some(last) = last_partial_start {
            let elapsed_ms = last.elapsed().as_millis() as u64;
            if !throttle.allows_start(elapsed_ms) {
                // 未到自适应间隔：保留最新待跑 partial 等到点；期间终稿/新 partial 仍可并入
                let wait_ms = throttle
                    .interval_ms()
                    .saturating_sub(elapsed_ms + PARTIAL_GAP_TOLERANCE_MS)
                    .max(1);
                match rx.recv_timeout(Duration::from_millis(wait_ms)) {
                    Ok(cmd) => {
                        absorb(cmd, &mut pending_partial, &mut finals, &mut final_pending);
                    }
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => break,
                }
                continue;
            }
        }
        let Some(task) = pending_partial.take() else {
            continue;
        };
        let input = tail_window(&task.pcm);
        let started = Instant::now();
        last_partial_start = Some(started);
        if let Ok(text) = transcribe(input) {
            let text = text.trim();
            if !text.is_empty() {
                on_partial(&task.utterance_id, task.seq, text);
            }
        }
        throttle.observe(started.elapsed().as_millis() as u64);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Condvar, Mutex};
    use std::time::Duration;

    /// 自适应节流：>400ms 间隔翻倍至上限 2s；连续两次 >1200ms 本轮停用
    #[test]
    fn throttle_doubles_interval_and_disables_after_consecutive_overruns() {
        let mut t = PartialThrottle::default();
        assert_eq!(t.interval_ms(), 550);
        assert!(t.allows_start(550));
        t.observe(300);
        assert_eq!(t.interval_ms(), 550, "400ms 内不降频");
        t.observe(450);
        assert_eq!(t.interval_ms(), 1100);
        assert!(!t.allows_start(600), "间隔翻倍后 600ms 还没到点");
        assert!(t.allows_start(1100));
        t.observe(450);
        assert_eq!(t.interval_ms(), 2000, "翻倍封顶 2s");
    }

    #[test]
    fn throttle_interval_caps_at_two_seconds() {
        let mut t = PartialThrottle::default();
        t.observe(500);
        assert_eq!(t.interval_ms(), 1100);
        t.observe(500);
        assert_eq!(t.interval_ms(), 2000, "翻倍封顶 2s");
        t.observe(500);
        assert_eq!(t.interval_ms(), 2000);
    }

    #[test]
    fn throttle_disables_only_after_consecutive_severe_overruns() {
        let mut t = PartialThrottle::default();
        t.observe(1300);
        assert!(!t.disabled(), "一次超预算还不该停用");
        t.observe(200);
        t.observe(1300);
        assert!(!t.disabled(), "中间有快的一轮会重置连续计数");
        t.observe(1300);
        assert!(t.disabled(), "连续两次 >1200ms 本轮停用临时字");
        assert!(!t.allows_start(10_000));
    }

    struct Gate {
        state: Mutex<(bool, bool)>,
        cv: Condvar,
    }

    impl Gate {
        fn new() -> Arc<Self> {
            Arc::new(Self {
                state: Mutex::new((false, false)),
                cv: Condvar::new(),
            })
        }

        fn mark_entered(&self) {
            self.state.lock().unwrap().0 = true;
            self.cv.notify_all();
        }

        fn wait_entered(&self) {
            let mut g = self.state.lock().unwrap();
            while !g.0 {
                g = self.cv.wait(g).unwrap();
            }
        }

        fn release(&self) {
            self.state.lock().unwrap().1 = true;
            self.cv.notify_all();
        }

        fn wait_released(&self) {
            let mut g = self.state.lock().unwrap();
            while !g.1 {
                g = self.cv.wait(g).unwrap();
            }
        }
    }

    /// 终稿入队立即丢弃排队 partial；在途 partial 完成后终稿优先执行，正确回调
    #[test]
    fn final_drops_queued_partials_and_runs_after_inflight() {
        let gate = Gate::new();
        let gate_probe = gate.clone();
        let calls = Arc::new(Mutex::new(Vec::<usize>::new()));
        let calls_clone = calls.clone();
        let transcribe: TranscribeFn = Arc::new(move |pcm: &[i16]| {
            calls_clone.lock().unwrap().push(pcm.len());
            if pcm.len() == 111 {
                gate_probe.mark_entered();
                gate_probe.wait_released();
                return Ok("临时字".into());
            }
            Ok("终稿文本".into())
        });
        let partials = Arc::new(Mutex::new(Vec::<(String, u64, String)>::new()));
        let partials_clone = partials.clone();
        let sink: PartialSink = Arc::new(move |uid, seq, text| {
            partials_clone
                .lock()
                .unwrap()
                .push((uid.to_string(), seq, text.to_string()));
        });
        let lane = AsrLane::spawn(transcribe, sink);
        // 第一个 partial（111 样本）在途时阻塞
        lane.submit_partial("u1", 1, vec![1; 111]);
        gate.wait_entered();
        // 在途期间：排队 partial seq2 + 终稿
        lane.submit_partial("u1", 2, vec![2; 222]);
        let rx = lane.submit_final("u1", vec![3; 333]);
        // 放行在途 partial
        gate.release();
        let result = rx
            .recv_timeout(Duration::from_secs(2))
            .expect("终稿必须返回")
            .expect("终稿成功");
        assert_eq!(result, "终稿文本");
        let seen = calls.lock().unwrap().clone();
        assert_eq!(
            seen,
            vec![111, 333],
            "排队 partial(222) 必须被丢弃，终稿优先"
        );
        let p = partials.lock().unwrap().clone();
        assert_eq!(p.len(), 1);
        assert_eq!(p[0].2, "临时字");
        // 在途 partial 的文本先回调；终稿由调用方接收
    }

    /// 单飞合并：在途 partial 期间多次提交只保留最新 seq，旧待跑被覆盖
    #[test]
    fn partials_coalesce_to_latest_while_one_is_inflight() {
        let gate = Gate::new();
        let gate_probe = gate.clone();
        let calls = Arc::new(Mutex::new(Vec::<usize>::new()));
        let calls_clone = calls.clone();
        let transcribe: TranscribeFn = Arc::new(move |pcm: &[i16]| {
            calls_clone.lock().unwrap().push(pcm.len());
            if pcm.len() == 100 {
                gate_probe.mark_entered();
                gate_probe.wait_released();
            }
            Ok(format!("len={}", pcm.len()))
        });
        let partials = Arc::new(Mutex::new(Vec::<(u64, String)>::new()));
        let partials_clone = partials.clone();
        let sink: PartialSink = Arc::new(move |_uid, seq, text| {
            partials_clone.lock().unwrap().push((seq, text.to_string()));
        });
        let lane = AsrLane::spawn(transcribe, sink);
        lane.submit_partial("u1", 1, vec![1; 100]);
        gate.wait_entered();
        lane.submit_partial("u1", 2, vec![2; 200]);
        lane.submit_partial("u1", 3, vec![3; 300]);
        gate.release();
        // 等到收到第二条 partial（seq=3）
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            if partials.lock().unwrap().len() >= 2 {
                break;
            }
            assert!(Instant::now() < deadline, "等待合并后的 partial 超时");
            std::thread::sleep(Duration::from_millis(5));
        }
        let p = partials.lock().unwrap().clone();
        assert_eq!(p[0].0, 1);
        assert_eq!(
            p[1],
            (3, "len=300".to_string()),
            "旧待跑 seq=2 被覆盖，只跑最新"
        );
        let seen = calls.lock().unwrap().clone();
        assert_eq!(seen, vec![100, 300]);
    }

    /// 节拍间隔：背靠背提交的第二个 partial 会等到间隔到点才跑，且终稿可随时插队
    #[test]
    fn partial_interval_spaces_bursty_second_partial() {
        let transcribe: TranscribeFn = Arc::new(|_pcm: &[i16]| Ok("x".into()));
        let stamps = Arc::new(Mutex::new(Vec::<(u64, Instant)>::new()));
        let stamps_clone = stamps.clone();
        let sink: PartialSink = Arc::new(move |_uid, seq, _text| {
            stamps_clone.lock().unwrap().push((seq, Instant::now()));
        });
        let lane = AsrLane::spawn(transcribe, sink);
        lane.submit_partial("u1", 1, vec![1; 50]);
        // 等首条真正执行完再提交第二条（不在待跑槽里互相覆盖）
        let deadline = Instant::now() + Duration::from_secs(2);
        while stamps.lock().unwrap().is_empty() {
            assert!(Instant::now() < deadline, "首条 partial 未执行");
            std::thread::sleep(Duration::from_millis(5));
        }
        lane.submit_partial("u1", 2, vec![2; 60]);
        let deadline = Instant::now() + Duration::from_secs(2);
        while stamps.lock().unwrap().len() < 2 {
            assert!(Instant::now() < deadline, "第二条 partial 未执行");
            std::thread::sleep(Duration::from_millis(5));
        }
        let s = stamps.lock().unwrap().clone();
        let gap = s[1].1.duration_since(s[0].1).as_millis() as u64;
        assert!(
            gap >= 450,
            "两条 partial 之间必须按约 550ms 节拍间隔：{gap}ms"
        );
        assert_eq!((s[0].0, s[1].0), (1, 2));
        let rx = lane.submit_final("u1", vec![3; 70]);
        assert!(rx.recv_timeout(Duration::from_secs(2)).unwrap().is_ok());
    }

    /// 输入窗口：超 12 秒只取最近 12 秒尾部
    #[test]
    fn partial_input_is_trimmed_to_tail_window() {
        let got_len = Arc::new(AtomicUsize::new(0));
        let got_len_clone = got_len.clone();
        let transcribe: TranscribeFn = Arc::new(move |pcm: &[i16]| {
            got_len_clone.store(pcm.len(), Ordering::SeqCst);
            Ok("临时".into())
        });
        let done = Arc::new((Mutex::new(false), Condvar::new()));
        let done_probe = done.clone();
        let sink: PartialSink = Arc::new(move |_uid, _seq, _text| {
            let (m, cv) = &*done_probe;
            *m.lock().unwrap() = true;
            cv.notify_all();
        });
        let lane = AsrLane::spawn(transcribe, sink);
        let long = vec![7_i16; PARTIAL_WINDOW_SAMPLES + 9000];
        lane.submit_partial("u1", 1, long);
        let (m, cv) = &*done;
        let mut g = m.lock().unwrap();
        let deadline = Instant::now() + Duration::from_secs(2);
        while !*g {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                panic!("等待 partial 回调超时");
            }
            let (ng, _) = cv.wait_timeout(g, left).unwrap();
            g = ng;
        }
        assert_eq!(got_len.load(Ordering::SeqCst), PARTIAL_WINDOW_SAMPLES);
    }

    /// 串行不并发：多次终稿同时提交也只有一个调用在途，全部成功（终稿不报 busy）
    #[test]
    fn finals_are_serialized_and_never_report_busy() {
        let active = Arc::new(AtomicUsize::new(0));
        let peak = Arc::new(AtomicUsize::new(0));
        let active_clone = active.clone();
        let peak_clone = peak.clone();
        let transcribe: TranscribeFn = Arc::new(move |_pcm: &[i16]| {
            let now = active_clone.fetch_add(1, Ordering::SeqCst) + 1;
            peak_clone.fetch_max(now, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(2));
            active_clone.fetch_sub(1, Ordering::SeqCst);
            Ok("ok".into())
        });
        let sink: PartialSink = Arc::new(|_, _, _| {});
        let lane = Arc::new(AsrLane::spawn(transcribe, sink));
        let mut rxs = Vec::new();
        for i in 0..12 {
            rxs.push(lane.submit_final(&format!("u{i}"), vec![0; 64]));
        }
        for rx in rxs {
            assert_eq!(
                rx.recv_timeout(Duration::from_secs(3)).unwrap().unwrap(),
                "ok"
            );
        }
        assert_eq!(peak.load(Ordering::SeqCst), 1, "识别必须串行，不得并发撞锁");
    }

    /// partial 错误吞掉不影响终稿；取消丢弃排队 partial
    #[test]
    fn partial_errors_are_swallowed_and_cancel_drops_queued_partial() {
        let transcribe: TranscribeFn = Arc::new(|pcm: &[i16]| {
            if pcm.len() == 10 {
                return Err("partial 失败".into());
            }
            if pcm.len() == 20 {
                return Err("上一次语音识别尚未完成，请稍后重试".into());
            }
            Ok("终稿".into())
        });
        let partials = Arc::new(AtomicUsize::new(0));
        let partials_clone = partials.clone();
        let sink: PartialSink = Arc::new(move |_, _, _| {
            partials_clone.fetch_add(1, Ordering::SeqCst);
        });
        let lane = AsrLane::spawn(transcribe, sink);
        lane.submit_partial("u1", 1, vec![0; 10]);
        lane.submit_partial("u1", 2, vec![0; 20]);
        lane.cancel_partials("u1");
        let rx = lane.submit_final("u1", vec![0; 30]);
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(2)).unwrap().unwrap(),
            "终稿"
        );
        assert_eq!(
            partials.load(Ordering::SeqCst),
            0,
            "partial 错误必须吞掉，不改变 UI/终稿"
        );
    }
}
