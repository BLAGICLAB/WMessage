//! 自然音色播放线程：cpal 输出流、队列播放与播完通知。
//!
//! 输出流由独立线程创建、持有与释放（部分平台要求音频流在同线程析构）。
//! 合成线程把整句 PCM 交给本线程，本线程按设备采样率与声道转换后入队，
//! 回调只做队列取数与采样格式转换；每句播完按已消费帧数广播 `idle`，队列
//! 空闲 3 秒后关闭输出流释放设备；`Stop` 清空队列并立即确认。

use std::collections::VecDeque;
use std::sync::atomic::Ordering;
use std::sync::{mpsc, Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample, Stream, StreamConfig};

use super::super::{EventSink, TtsMeta, TtsStateEvent};
use super::runtime::{CHANNELS as SRC_CHANNELS, SAMPLE_RATE};
use super::{note_degraded, FallbackFn, STOP_EPOCH};

/// 无队列 3 秒后释放音频输出设备
const IDLE_STREAM_CLOSE: Duration = Duration::from_secs(3);
/// 播放线程轮询命令的间隔（决定停播确认延迟上限）
const POLL_INTERVAL: Duration = Duration::from_millis(40);

pub(super) struct PlayRequest {
    pub(super) epoch: u64,
    pub(super) pcm: Vec<f32>,
    pub(super) meta: TtsMeta,
    pub(super) sink: EventSink,
    pub(super) fallback: FallbackFn,
}

enum PlaybackCommand {
    Play(PlayRequest),
    Stop { ack: Option<mpsc::Sender<()>> },
    Shutdown,
}

struct QueueState {
    samples: VecDeque<f32>,
    frames_played: u64,
}

struct Utterance {
    end_frame: u64,
    meta: TtsMeta,
    sink: EventSink,
}

struct ActiveStream {
    _stream: Stream,
    rate: u32,
    channels: usize,
}

struct PlayerState {
    queue: Arc<Mutex<QueueState>>,
    utterances: VecDeque<Utterance>,
    stream: Option<ActiveStream>,
    idle_since: Option<Instant>,
}

static PLAYER: OnceLock<Result<mpsc::Sender<PlaybackCommand>, String>> = OnceLock::new();

fn sender() -> Result<&'static mpsc::Sender<PlaybackCommand>, String> {
    match PLAYER.get_or_init(|| {
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("wmessage-tts-player".to_string())
            .spawn(move || run_player(rx))
            .map(|_| tx)
            .map_err(|e| format!("启动播放线程失败：{e}"))
    }) {
        Ok(tx) => Ok(tx),
        Err(e) => Err(e.clone()),
    }
}

/// 交给播放线程入队；播放线程不可用时把原因交回合成线程走回退
pub(super) fn play(request: PlayRequest) -> Result<(), String> {
    let tx = sender()?;
    tx.send(PlaybackCommand::Play(request))
        .map_err(|_| "自然音色播放线程已退出".to_string())
}

/// 清空队列并等待确认（最多等 timeout）
pub(super) fn stop_blocking(timeout: Duration) {
    let Some(entry) = PLAYER.get() else {
        return;
    };
    let tx = match entry {
        Ok(tx) => tx,
        Err(e) => {
            log::warn!(target: "voice::tts", "自然音色播放线程不可用：{e}");
            return;
        }
    };
    let (ack_tx, ack_rx) = mpsc::channel();
    if tx
        .send(PlaybackCommand::Stop { ack: Some(ack_tx) })
        .is_err()
    {
        return;
    }
    if ack_rx.recv_timeout(timeout).is_err() {
        log::warn!(target: "voice::tts", "等待自然音色停播确认超时");
    }
}

pub(super) fn shutdown() {
    if let Some(Ok(tx)) = PLAYER.get() {
        let _ = tx.send(PlaybackCommand::Shutdown);
    }
}

fn run_player(rx: mpsc::Receiver<PlaybackCommand>) {
    let queue = Arc::new(Mutex::new(QueueState {
        samples: VecDeque::new(),
        frames_played: 0,
    }));
    let mut state = PlayerState {
        queue,
        utterances: VecDeque::new(),
        stream: None,
        idle_since: None,
    };
    loop {
        match rx.recv_timeout(POLL_INTERVAL) {
            Ok(PlaybackCommand::Play(req)) => handle_play(&mut state, req),
            Ok(PlaybackCommand::Stop { ack }) => {
                handle_stop(&mut state);
                if let Some(ack) = ack {
                    let _ = ack.send(());
                }
            }
            Ok(PlaybackCommand::Shutdown) => break,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
        finish_utterances(&mut state);
        maybe_close_idle_stream(&mut state);
    }
    handle_stop(&mut state);
}

fn handle_play(state: &mut PlayerState, req: PlayRequest) {
    if req.epoch != STOP_EPOCH.load(Ordering::SeqCst) {
        return;
    }
    if state.stream.is_none() {
        match build_stream(Arc::clone(&state.queue)) {
            Ok(stream) => state.stream = Some(stream),
            Err(reason) => {
                note_degraded(&reason);
                (req.fallback)(&reason);
                return;
            }
        }
    }
    let Some(stream) = state.stream.as_ref() else {
        return;
    };
    let converted =
        interleaved_stereo_to_device(&req.pcm, SAMPLE_RATE, stream.rate, stream.channels);
    if converted.is_empty() {
        (req.sink)(TtsStateEvent::idle(&req.meta));
        return;
    }
    let added_frames = (converted.len() / stream.channels.max(1)) as u64;
    let end_frame = {
        let mut queue = state.queue.lock().unwrap_or_else(|e| e.into_inner());
        let pending_frames = (queue.samples.len() / stream.channels.max(1)) as u64;
        queue.samples.extend(converted);
        queue
            .frames_played
            .saturating_add(pending_frames)
            .saturating_add(added_frames)
    };
    state.utterances.push_back(Utterance {
        end_frame,
        meta: req.meta,
        sink: req.sink,
    });
    state.idle_since = None;
}

fn handle_stop(state: &mut PlayerState) {
    state.stream = None;
    state.utterances.clear();
    state.idle_since = None;
    let mut queue = state.queue.lock().unwrap_or_else(|e| e.into_inner());
    queue.samples.clear();
    queue.frames_played = 0;
}

fn finish_utterances(state: &mut PlayerState) {
    while let Some(front) = state.utterances.front() {
        let done = {
            let queue = state.queue.lock().unwrap_or_else(|e| e.into_inner());
            queue.frames_played >= front.end_frame
        };
        if !done {
            break;
        }
        if let Some(front) = state.utterances.pop_front() {
            (front.sink)(TtsStateEvent::idle(&front.meta));
        }
    }
}

fn maybe_close_idle_stream(state: &mut PlayerState) {
    if !state.utterances.is_empty() || state.stream.is_none() {
        state.idle_since = None;
        return;
    }
    let queue_empty = state
        .queue
        .lock()
        .map(|queue| queue.samples.is_empty())
        .unwrap_or(true);
    if !queue_empty {
        return;
    }
    match state.idle_since {
        Some(since) if since.elapsed() >= IDLE_STREAM_CLOSE => {
            state.stream = None;
            if let Ok(mut queue) = state.queue.lock() {
                queue.frames_played = 0;
            }
            state.idle_since = None;
        }
        Some(_) => {}
        None => state.idle_since = Some(Instant::now()),
    }
}

fn build_stream(queue: Arc<Mutex<QueueState>>) -> Result<ActiveStream, String> {
    let host = cpal::default_host();
    let device = host
        .default_output_device()
        .ok_or_else(|| "未找到可用的音频输出设备".to_string())?;
    let supported = device
        .default_output_config()
        .map_err(|e| format!("读取音频输出配置失败：{e}"))?;
    let sample_format = supported.sample_format();
    let config = supported.config();
    let rate = config.sample_rate.0;
    let channels = (config.channels as usize).max(1);
    let stream = match sample_format {
        SampleFormat::I8 => build_typed::<i8>(&device, &config, channels, queue)?,
        SampleFormat::I16 => build_typed::<i16>(&device, &config, channels, queue)?,
        SampleFormat::I32 => build_typed::<i32>(&device, &config, channels, queue)?,
        SampleFormat::I64 => build_typed::<i64>(&device, &config, channels, queue)?,
        SampleFormat::U8 => build_typed::<u8>(&device, &config, channels, queue)?,
        SampleFormat::U16 => build_typed::<u16>(&device, &config, channels, queue)?,
        SampleFormat::U32 => build_typed::<u32>(&device, &config, channels, queue)?,
        SampleFormat::U64 => build_typed::<u64>(&device, &config, channels, queue)?,
        SampleFormat::F32 => build_typed::<f32>(&device, &config, channels, queue)?,
        SampleFormat::F64 => build_typed::<f64>(&device, &config, channels, queue)?,
        other => return Err(format!("不支持的音频采样格式：{other:?}")),
    };
    stream
        .play()
        .map_err(|e| format!("启动音频播放失败：{e}"))?;
    Ok(ActiveStream {
        _stream: stream,
        rate,
        channels,
    })
}

fn build_typed<T>(
    device: &cpal::Device,
    config: &StreamConfig,
    channels: usize,
    queue: Arc<Mutex<QueueState>>,
) -> Result<Stream, String>
where
    T: SizedSample + FromSample<f32> + 'static,
{
    let err_fn = |err| log::warn!(target: "voice::tts", "自然音色播放输出错误：{err}");
    device
        .build_output_stream::<T, _, _>(
            config,
            move |data: &mut [T], _: &cpal::OutputCallbackInfo| {
                write_output::<T>(data, channels, &queue);
            },
            err_fn,
            None,
        )
        .map_err(|e| format!("创建音频输出流失败：{e}"))
}

fn write_output<T: SizedSample + FromSample<f32>>(
    data: &mut [T],
    channels: usize,
    queue: &Mutex<QueueState>,
) {
    let channels = channels.max(1);
    let mut state = queue.lock().unwrap_or_else(|e| e.into_inner());
    let mut played: u64 = 0;
    for frame in data.chunks_mut(channels) {
        if state.samples.len() >= channels {
            for slot in frame.iter_mut() {
                let sample = state.samples.pop_front().unwrap_or(0.0);
                *slot = T::from_sample(sample);
            }
            played += 1;
        } else {
            for slot in frame.iter_mut() {
                *slot = T::from_sample(0.0f32);
            }
        }
    }
    state.frames_played = state.frames_played.saturating_add(played);
}

/// 48kHz 立体声交错 f32 → 设备采样率/声道交错 f32（限幅到 [-1, 1]）
fn interleaved_stereo_to_device(
    src: &[f32],
    src_rate: u32,
    dst_rate: u32,
    dst_channels: usize,
) -> Vec<f32> {
    let dst_channels = dst_channels.max(1);
    let src_frames = src.len() / SRC_CHANNELS;
    if src_frames == 0 || src_rate == 0 || dst_rate == 0 {
        return Vec::new();
    }
    if src_rate == dst_rate {
        let mut out = Vec::with_capacity(src_frames * dst_channels);
        for frame in src.chunks_exact(SRC_CHANNELS) {
            map_frame(frame[0], frame[1], dst_channels, &mut out);
        }
        return out;
    }
    let out_frames = (src_frames * dst_rate as usize).div_ceil(src_rate as usize);
    let mut out = Vec::with_capacity(out_frames * dst_channels);
    for index in 0..out_frames {
        let pos = index as f64 * src_rate as f64 / dst_rate as f64;
        let base = pos.floor() as usize;
        let frac = (pos - base as f64) as f32;
        let (l0, r0) = frame_at(src, src_frames, base);
        let (l1, r1) = frame_at(src, src_frames, base + 1);
        let left = l0 + (l1 - l0) * frac;
        let right = r0 + (r1 - r0) * frac;
        map_frame(left, right, dst_channels, &mut out);
    }
    out
}

fn frame_at(src: &[f32], frames: usize, index: usize) -> (f32, f32) {
    let idx = index.min(frames - 1);
    (src[idx * SRC_CHANNELS], src[idx * SRC_CHANNELS + 1])
}

fn map_frame(left: f32, right: f32, channels: usize, out: &mut Vec<f32>) {
    let left = left.clamp(-1.0, 1.0);
    let right = right.clamp(-1.0, 1.0);
    match channels {
        1 => out.push((left + right) * 0.5),
        2 => {
            out.push(left);
            out.push(right);
        }
        _ => {
            out.push(left);
            out.push(right);
            out.resize(out.len() + channels - 2, 0.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stereo(frames: &[(f32, f32)]) -> Vec<f32> {
        let mut out = Vec::with_capacity(frames.len() * 2);
        for &(l, r) in frames {
            out.push(l);
            out.push(r);
        }
        out
    }

    #[test]
    fn same_rate_stereo_passes_through_clamped() {
        let src = stereo(&[(0.25, -0.5), (1.5, -2.0)]);
        let out = interleaved_stereo_to_device(&src, 48_000, 48_000, 2);
        assert_eq!(out, vec![0.25, -0.5, 1.0, -1.0]);
    }

    #[test]
    fn mono_mixes_channels_and_multichannel_pads_silence() {
        let src = stereo(&[(1.0, 0.0), (0.5, -0.5)]);
        assert_eq!(
            interleaved_stereo_to_device(&src, 48_000, 48_000, 1),
            vec![0.5, 0.0]
        );
        let out = interleaved_stereo_to_device(&src, 48_000, 48_000, 4);
        assert_eq!(out, vec![1.0, 0.0, 0.0, 0.0, 0.5, -0.5, 0.0, 0.0]);
    }

    #[test]
    fn resampling_matches_target_length_and_endpoints() {
        let frames = 48_000;
        let src = stereo(
            &(0..frames)
                .map(|i| (0.5 * i as f32 / 48000.0, 0.0))
                .collect::<Vec<_>>(),
        );
        let half = interleaved_stereo_to_device(&src, 48_000, 24_000, 2);
        assert_eq!(half.len(), 24_000 * 2);
        assert!((half[0]).abs() < 1e-6);
        assert!((half[half.len() - 2] - 0.5).abs() < 0.01);

        let cd = interleaved_stereo_to_device(&src, 48_000, 44_100, 2);
        assert_eq!(cd.len(), 44_100 * 2);
        let short = interleaved_stereo_to_device(&stereo(&[(0.1, 0.2)]), 48_000, 44_100, 2);
        assert_eq!(short, vec![0.1, 0.2]);

        assert!(interleaved_stereo_to_device(&[], 48_000, 44_100, 2).is_empty());
    }
}
