//! 麦克风采集：cpal 输入流 → 单声道 16k i16 帧。
//!
//! 线程边界（三个硬约束决定的结构）：
//! - cpal 回调跑在**音频驱动线程**上，只做最便宜的事（重采样并投 channel）
//!   ——VAD / 识别都在管理者线程上跑，回调绝不阻塞；
//! - `cpal::Stream` **不是 Send** 且必须在**建流线程**上 drop——所以设备枚举
//!   与建流全部发生在专属常驻线程内部（`start_capture` 只回传帧接收端与
//!   停止信号，建流结果经握手 channel 回传），管理者永远碰不到流本体；
//! - 停止 = kill 发送端 drop → 常驻线程的 `recv` 断开 → 线程退出 → 流在
//!   **建流的同一线程**上 drop（cpal 的宿主要求）。
//!
//! 采样策略：设备几乎都是 44.1k / 48k，统一重采样到 16k（识别模型的输入
//! 采样率）；降采样走 6 阶 Butterworth 低通抗混叠 + 线性插值，并跨回调保留
//! 采样相位与余样（不逐回调丢尾样）。

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::Arc;

use cpal::FromSample;

/// 识别模型的输入采样率
pub(crate) const TARGET_RATE: u32 = 16_000;

/// 一次投递的帧长（样本数）：恰好 512 样本 @16k = 32ms，VAD 的标准窗。
/// 下游分段器按「帧数 × 32ms」换算预录/起点/打断/断句阈值，VAD 也要求每窗
/// 512 样本（短帧会被补零并清掉上下文）；回调输出不足一帧时须留存到下次回调。
pub(crate) const FRAME_SAMPLES: usize = 512;

/// 电平增益：正常说话 RMS 通常只占满幅 5%–20%，乘 4 让音量落在 0.2–0.8
const LEVEL_GAIN: f32 = 4.0;

/// 一路采集任务：帧接收端 + 停止信号 + 实时电平（流本体留在常驻线程，见模块注释）。
/// 电平用独立原子槽传递，读取方不消费帧通道，PCM 一帧不丢。
pub(crate) struct CaptureJob {
    pub(crate) rx: mpsc::Receiver<Vec<i16>>,
    pub(crate) kill: Option<mpsc::Sender<()>>,
    /// 最近窗口内的峰值电平（f32 位模式，非负浮点按位比较即数值比较）
    pub(crate) level: Arc<AtomicU32>,
}

impl CaptureJob {
    /// 停止采集（drop 停止信号；帧接收端保留供收尾排空）
    #[allow(dead_code)] // release / cancel 路径用（编译器看不到 manager 的 drop 模式）
    pub(crate) fn stop(&mut self) {
        self.kill = None;
    }
}

/// 打开默认输入设备的采集流（建流在专属线程内完成，握手等待其结果）。
/// 设备不存在 / 无输入流 / 格式协商失败都如实报错（不静默出空流）。
pub(crate) fn start_capture() -> Result<CaptureJob, String> {
    let (frame_tx, rx) = mpsc::channel::<Vec<i16>>();
    let (kill_tx, kill_rx) = mpsc::channel::<()>();
    let (result_tx, result_rx) = mpsc::channel::<Result<(), String>>();
    let level = Arc::new(AtomicU32::new(0));
    let level_cb = Arc::clone(&level);

    // 建流 + 常驻线程：设备枚举、格式协商、流构建、帧投递全在这里；
    // 流的生命周期 = 本线程的生命周期（drop 在建流线程上，满足 cpal 约束）
    std::thread::spawn(move || {
        let setup = (|| -> Result<(), String> {
            use cpal::traits::{DeviceTrait, HostTrait};
            let host = cpal::default_host();
            let device = host.default_input_device().ok_or("找不到麦克风输入设备")?;
            let config = device
                .default_input_config()
                .map_err(|e| format!("读麦克风默认格式失败：{e}"))?;
            let rate = config.sample_rate().0;
            let channels = config.channels();
            let sample_format = config.sample_format();
            let stream_config: cpal::StreamConfig = config.into();
            let stream = match sample_format {
                cpal::SampleFormat::F32 => build_input_stream::<f32>(
                    &device,
                    &stream_config,
                    channels,
                    rate,
                    frame_tx,
                    level_cb,
                ),
                cpal::SampleFormat::I16 => build_input_stream::<i16>(
                    &device,
                    &stream_config,
                    channels,
                    rate,
                    frame_tx,
                    level_cb,
                ),
                cpal::SampleFormat::I32 => build_input_stream::<i32>(
                    &device,
                    &stream_config,
                    channels,
                    rate,
                    frame_tx,
                    level_cb,
                ),
                cpal::SampleFormat::I64 => build_input_stream::<i64>(
                    &device,
                    &stream_config,
                    channels,
                    rate,
                    frame_tx,
                    level_cb,
                ),
                cpal::SampleFormat::I8 => build_input_stream::<i8>(
                    &device,
                    &stream_config,
                    channels,
                    rate,
                    frame_tx,
                    level_cb,
                ),
                cpal::SampleFormat::U16 => build_input_stream::<u16>(
                    &device,
                    &stream_config,
                    channels,
                    rate,
                    frame_tx,
                    level_cb,
                ),
                cpal::SampleFormat::U32 => build_input_stream::<u32>(
                    &device,
                    &stream_config,
                    channels,
                    rate,
                    frame_tx,
                    level_cb,
                ),
                cpal::SampleFormat::U64 => build_input_stream::<u64>(
                    &device,
                    &stream_config,
                    channels,
                    rate,
                    frame_tx,
                    level_cb,
                ),
                cpal::SampleFormat::U8 => build_input_stream::<u8>(
                    &device,
                    &stream_config,
                    channels,
                    rate,
                    frame_tx,
                    level_cb,
                ),
                cpal::SampleFormat::F64 => build_input_stream::<f64>(
                    &device,
                    &stream_config,
                    channels,
                    rate,
                    frame_tx,
                    level_cb,
                ),
                other => Err(format!("不支持的麦克风采样格式（{other}）")),
            }?;
            result_tx.send(Ok(())).ok();
            // 常驻：kill 断开（停止信号发送端被 drop）或显式信号即退出，
            // 退出时上面的 `_stream` 落地 = 停流
            let _stream = stream;
            loop {
                match kill_rx.recv_timeout(std::time::Duration::from_millis(200)) {
                    Ok(()) | Err(RecvTimeoutError::Disconnected) => break,
                    Err(RecvTimeoutError::Timeout) => {}
                }
            }
            Ok(())
        })();
        if let Err(e) = setup {
            result_tx.send(Err(e)).ok();
        }
    });

    // 握手：等建流结果（设备枚举 + 建流是毫秒级；不会等到 60s）
    let result = result_rx
        .recv_timeout(std::time::Duration::from_secs(10))
        .map_err(|e| format!("建流线程无响应：{e}"))?;
    result?;
    Ok(CaptureJob {
        rx,
        kill: Some(kill_tx),
        level,
    })
}

/// 单个设备采样 → 归一化 f32（-1.0..1.0）：支持 8/16/32/64 位整型与浮点格式
fn sample_to_f32<T>(sample: T) -> f32
where
    T: cpal::Sample,
    f32: FromSample<T>,
{
    use cpal::Sample as _;
    f32::from_sample(sample)
}

/// 固定帧长重分块器：把任意长度的 16k 采样流切成恰好 [`FRAME_SAMPLES`] 样本的
/// 整帧，不足一帧的余样留到下一次回调。cpal 回调粒度由设备缓冲决定（48k 下
/// 常见 512 帧回调，重采样后约 171 样本），直接按回调切块会产出短帧。
pub(crate) struct FrameChunker {
    pending: Vec<i16>,
}

impl FrameChunker {
    pub(crate) fn new() -> Self {
        Self {
            pending: Vec::with_capacity(FRAME_SAMPLES),
        }
    }

    /// 追加一段采样，返回本次凑齐的整帧（每帧恰好 FRAME_SAMPLES 样本）
    pub(crate) fn push(&mut self, input: &[i16]) -> Vec<Vec<i16>> {
        self.pending.extend_from_slice(input);
        let full = self.pending.len() / FRAME_SAMPLES;
        if full == 0 {
            return Vec::new();
        }
        let rest = self.pending.split_off(full * FRAME_SAMPLES);
        let frames = self
            .pending
            .chunks_exact(FRAME_SAMPLES)
            .map(<[i16]>::to_vec)
            .collect();
        self.pending = rest;
        frames
    }
}

/// 按设备的实际采样格式建流：回调里转 f32 → 混单声道 → 状态化重采样 → 固定帧投递。
/// cpal 回调跑在音频驱动线程上，只做轻量转换与投递。
fn build_input_stream<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    channels: u16,
    rate: u32,
    frame_tx: mpsc::Sender<Vec<i16>>,
    level_cb: Arc<AtomicU32>,
) -> Result<cpal::Stream, String>
where
    T: cpal::SizedSample,
    f32: FromSample<T>,
{
    use cpal::traits::{DeviceTrait, StreamTrait};

    let mut resampler = StreamResampler::new(rate);
    let mut chunker = FrameChunker::new();
    let err_cb = move |err| {
        // 音频线程里的错误只打日志（无法上抛）；流断开时 channel
        // 关闭，管理者侧 recv 超时自然收尾
        log::warn!(target: "voice::audio", "采集流错误：{err}");
    };
    let stream = device
        .build_input_stream(
            config,
            move |data: &[T], _| {
                let samples: Vec<f32> = data.iter().map(|&s| sample_to_f32(s)).collect();
                let mono = mix_to_mono(&samples, channels);
                let mono16k = resampler.push(&mono);
                let lvl = frame_level(&mono16k);
                if lvl > 0.0 {
                    level_cb.fetch_max(lvl.to_bits(), Ordering::Relaxed);
                }
                for frame in chunker.push(&mono16k) {
                    if frame_tx.send(frame).is_err() {
                        return; // 接收端已关：停止投递
                    }
                }
            },
            err_cb,
            None,
        )
        .map_err(|e| format!("打开采集流失败：{e}"))?;
    // WASAPI 的流建好时处于暂停态（playing=false），必须显式 play() 才
    // AudioClient::Start；不调会静默产空帧。CoreAudio 建流即启动，play 幂等。
    stream.play().map_err(|e| format!("启动采集流失败：{e}"))?;
    Ok(stream)
}

/// 一帧 PCM 的归一化电平（RMS × 增益，夹到 0..1）；空帧记为 0
pub(crate) fn frame_level(samples: &[i16]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let sum_sq: f64 = samples
        .iter()
        .map(|&s| {
            let x = f64::from(s) / 32768.0;
            x * x
        })
        .sum();
    let rms = (sum_sq / samples.len() as f64).sqrt();
    ((rms as f32) * LEVEL_GAIN).clamp(0.0, 1.0)
}

/// 枚举输入设备名（设置分区「麦克风」下拉用；拿不到设备返回空表）
#[allow(dead_code)] // 设置分区「麦克风」下拉随内核收尾批次接线，先备好
pub(crate) fn list_input_devices() -> Vec<String> {
    use cpal::traits::{DeviceTrait, HostTrait};
    let host = cpal::default_host();
    match host.devices() {
        Ok(devices) => devices.filter_map(|d| d.name().ok()).collect(),
        Err(_) => Vec::new(),
    }
}

/// 降采样抗混叠截止频率（Hz）：略低于 16k 的奈奎斯特 8kHz，避免高频折叠
const ANTI_ALIAS_CUTOFF_HZ: f64 = 7_200.0;
/// 6 阶 Butterworth 低通的三节 biquad 品质因数（Q = 1/(2·sin((2k-1)π/12))）
const BUTTERWORTH_Q6: [f64; 3] = [
    0.517_638_090_2,
    std::f64::consts::FRAC_1_SQRT_2,
    1.931_851_652_6,
];

/// 二阶 IIR 低通节（转置直接 II 型，状态跨回调保持）
#[derive(Clone, Copy)]
struct Biquad {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
    z1: f64,
    z2: f64,
}

impl Biquad {
    /// RBJ cookbook 低通系数（按采样率归一化）
    fn lowpass(sample_rate: f64, cutoff_hz: f64, q: f64) -> Self {
        let w0 = 2.0 * std::f64::consts::PI * cutoff_hz / sample_rate;
        let cos_w0 = w0.cos();
        let alpha = w0.sin() / (2.0 * q);
        let a0 = 1.0 + alpha;
        let b0 = ((1.0 - cos_w0) / 2.0) / a0;
        let b1 = (1.0 - cos_w0) / a0;
        let b2 = b0;
        let a1 = (-2.0 * cos_w0) / a0;
        let a2 = (1.0 - alpha) / a0;
        Self {
            b0,
            b1,
            b2,
            a1,
            a2,
            z1: 0.0,
            z2: 0.0,
        }
    }

    fn process(&mut self, x: f64) -> f64 {
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        y
    }
}

/// 状态化重采样器：任意采样率单声道 f32 → 16k i16。
///
/// 降采样先过 6 阶 Butterworth 低通（截止 7.2kHz）做抗混叠，再线性插值；
/// 内部缓冲与输出相位跨回调保留，分块调用与整段调用的输出逐样本一致
/// （不会像逐回调 floor(len/ratio) 那样每次都丢掉小数尾样）。
pub(crate) struct StreamResampler {
    from_rate: u32,
    ratio: f64,
    lowpass: Option<[Biquad; 3]>,
    /// 待输出的（已滤波）输入样本，buf[0] 对应下个输出位置 next_pos 的整数基准
    buf: Vec<f32>,
    /// 下一个输出样本在 buf 坐标系中的位置（可为小数）
    next_pos: f64,
}

impl StreamResampler {
    pub(crate) fn new(from_rate: u32) -> Self {
        let ratio = if from_rate == 0 || from_rate == TARGET_RATE {
            1.0
        } else {
            f64::from(from_rate) / f64::from(TARGET_RATE)
        };
        let lowpass = (from_rate > TARGET_RATE).then(|| {
            BUTTERWORTH_Q6.map(|q| Biquad::lowpass(f64::from(from_rate), ANTI_ALIAS_CUTOFF_HZ, q))
        });
        Self {
            from_rate,
            ratio,
            lowpass,
            buf: Vec::new(),
            next_pos: 0.0,
        }
    }

    /// 推入一段单声道 f32 采样，返回本次可确定的 16k i16 输出
    pub(crate) fn push(&mut self, input: &[f32]) -> Vec<i16> {
        if input.is_empty() || self.from_rate == 0 {
            return Vec::new();
        }
        if self.from_rate == TARGET_RATE {
            return input.iter().map(|&s| f32_to_i16(s)).collect();
        }
        if let Some(filters) = self.lowpass.as_mut() {
            self.buf.reserve(input.len());
            for &s in input {
                let mut y = f64::from(s);
                for filter in filters.iter_mut() {
                    y = filter.process(y);
                }
                self.buf.push(y as f32);
            }
        } else {
            self.buf.extend_from_slice(input);
        }
        let mut out = Vec::with_capacity((input.len() as f64 / self.ratio).ceil() as usize);
        loop {
            let idx = self.next_pos.floor() as usize;
            // 线性插值需要 idx 与 idx+1 两个样本；不足时留到下次回调（保住相位）
            if idx + 1 >= self.buf.len() {
                break;
            }
            let frac = (self.next_pos - idx as f64) as f32;
            let a = self.buf[idx];
            let b = self.buf[idx + 1];
            out.push(f32_to_i16(a + (b - a) * frac));
            self.next_pos += self.ratio;
        }
        let consumed = self.next_pos.floor() as usize;
        if consumed > 0 {
            let keep_from = consumed.min(self.buf.len().saturating_sub(1));
            if keep_from > 0 {
                self.buf.drain(0..keep_from);
                self.next_pos -= keep_from as f64;
            }
        }
        out
    }
}

/// 任意采样率单声道 → 16k（一次性包装；状态化内核见 `StreamResampler`）
#[cfg(test)]
pub(crate) fn resample_to_16k(input: &[f32], from_rate: u32) -> Vec<i16> {
    StreamResampler::new(from_rate).push(input)
}

/// f32 → i16：先限幅（[-1, 1] 之外的采样削到边界，不回卷）。
/// 边界口径对称：-1.0 → i16::MIN、+1.0 → i16::MAX（乘 32767 的正侧口径
/// 与 Silero / whisper 参考实现一致；负侧不折半）。
fn f32_to_i16(s: f32) -> i16 {
    let clamped = s.clamp(-1.0, 1.0);
    if clamped < 0.0 {
        (clamped * 32768.0) as i16
    } else {
        (clamped * 32767.0) as i16
    }
}

/// 多声道 → 单声道（平均混音；cpal 默认给交错的 f32）
pub(crate) fn mix_to_mono(interleaved: &[f32], channels: u16) -> Vec<f32> {
    let channels = channels.max(1) as usize;
    if channels == 1 {
        return interleaved.to_vec();
    }
    interleaved
        .chunks(channels)
        .map(|ch| ch.iter().sum::<f32>() / channels as f32)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 重采样：48k → 16k 恰好 1/3 长度；同率透传；空输入安全
    #[test]
    fn resample_shrinks_by_ratio_and_passthrough() {
        let input: Vec<f32> = (0..48_000).map(|i| (i % 1000) as f32 / 1000.0).collect();
        let out = resample_to_16k(&input, 48_000);
        assert_eq!(out.len(), 16_000, "48k→16k 恰好缩到 1/3");

        let same = resample_to_16k(&input, TARGET_RATE);
        assert_eq!(same.len(), input.len(), "同率透传不改长度");
        assert_eq!(same[0], f32_to_i16(input[0]), "同率透传逐样本一致");

        assert!(resample_to_16k(&[], 48_000).is_empty(), "空输入安全");
        assert!(
            resample_to_16k(&[0.1, 0.2], 0).is_empty(),
            "非法采样率安全返回空"
        );
    }

    /// 状态化重采样：任意分块与整段输出逐样本一致（跨回调不丢相位/尾样）
    #[test]
    fn streaming_resampler_preserves_phase_across_callbacks() {
        let rate = 48_000u32;
        let signal: Vec<f32> = (0..rate)
            .map(|i| (2.0 * std::f32::consts::PI * 440.0 * i as f32 / rate as f32).sin() * 0.5)
            .collect();
        let whole = resample_to_16k(&signal, rate);
        assert_eq!(whole.len(), 16_000, "1 秒 48k 信号必须精确产出 16000 样本");

        let sizes = [512usize, 1000, 333, 7, 2048, 1, 64, 123];
        let mut chunked_out: Vec<i16> = Vec::new();
        let mut resampler = StreamResampler::new(rate);
        let mut offset = 0usize;
        let mut i = 0usize;
        while offset < signal.len() {
            let n = sizes[i % sizes.len()].min(signal.len() - offset);
            chunked_out.extend(resampler.push(&signal[offset..offset + n]));
            offset += n;
            i += 1;
        }
        assert_eq!(chunked_out, whole, "分块输出必须与整段输出逐样本一致");

        // 440Hz 语音频带通过：输出 RMS 接近输入 0.5/√2
        let rms = rms_i16(&whole);
        assert!(
            (rms - 0.5 / std::f64::consts::SQRT_2).abs() < 0.04,
            "通带信号 RMS 不应明显衰减：{rms}"
        );
    }

    /// 降采样抗混叠：48k 下 >8kHz 的 10kHz 单音必须被低通压住（不折叠进语音带）
    #[test]
    fn downsample_lowpass_attenuates_above_nyquist_tones() {
        let rate = 48_000u32;
        let tone = |hz: f32| -> Vec<f32> {
            (0..rate)
                .map(|i| (2.0 * std::f32::consts::PI * hz * i as f32 / rate as f32).sin() * 0.8)
                .collect()
        };
        let high = rms_i16(&resample_to_16k(&tone(10_000.0), rate));
        let pass = rms_i16(&resample_to_16k(&tone(1_000.0), rate));
        assert!(
            high < 0.12,
            "10kHz 高频必须被抗混叠低通强衰减（否则会折叠成 6kHz 假音），实测 RMS={high}"
        );
        assert!(
            (pass - 0.8 / std::f64::consts::SQRT_2).abs() < 0.05,
            "1kHz 语音频带应基本无衰减，实测 RMS={pass}"
        );
    }

    /// 多采样格式转换：整型归一到 [-1,1] 原点居中，浮点近原值
    #[test]
    fn sample_format_conversion_covers_integer_and_float() {
        assert!((sample_to_f32(i16::MAX) - 1.0).abs() < 0.001);
        assert!((sample_to_f32(i16::MIN) + 1.0).abs() < 0.001);
        assert!(sample_to_f32(0i16).abs() < 1e-6);
        assert!(sample_to_f32(0i32).abs() < 1e-6);
        assert!((sample_to_f32(i32::MAX) - 1.0).abs() < 0.001);
        assert!(sample_to_f32(0i64).abs() < 1e-6);
        assert!(sample_to_f32(0i8).abs() < 1e-6);
        assert!(sample_to_f32(32768u16).abs() < 0.001);
        assert!(sample_to_f32(1u32 << 31).abs() < 1e-6);
        assert!(sample_to_f32(128u8).abs() < 0.01);
        assert!((sample_to_f32(0.25f32) - 0.25).abs() < 1e-6);
        assert!((sample_to_f32(0.25f64) - 0.25).abs() < 1e-6);
    }

    /// 接线守卫：采集流必须覆盖常见整型/浮点采样格式（不再只接 F32）
    #[test]
    fn capture_stream_supports_all_sample_formats() {
        let src = include_str!("audio.rs");
        for fmt in [
            "I8", "I16", "I32", "I64", "U8", "U16", "U32", "U64", "F32", "F64",
        ] {
            let needle = format!("cpal::SampleFormat::{fmt} => build_input_stream::<");
            assert!(src.contains(&needle), "采集流缺少采样格式分支：{fmt}");
        }
        assert!(
            !src.contains(concat!("SampleFormat::F32 => devi", "ce")),
            "不得再把非 F32 设备拒之门外（旧 match 分支）"
        );
    }

    /// 接线守卫：建流后必须显式 play()——WASAPI 建流默认暂停，不启动会恒空
    #[test]
    fn capture_stream_must_call_play_after_build() {
        let src = include_str!("audio.rs");
        let body = src
            .split("fn build_input_stream<T>")
            .nth(1)
            .and_then(|s| s.split("/// 一帧 PCM 的归一化电平").next())
            .expect("build_input_stream 必须存在");
        assert!(
            body.contains("StreamTrait"),
            "必须引入 cpal::traits::StreamTrait 才能调用 play"
        );
        let build = body.find("build_input_stream(").expect("必须建流");
        let play = body.find(".play()").expect("建流后必须调用 play()");
        assert!(build < play, "play() 必须在 build_input_stream 之后调用");
    }

    fn rms_i16(samples: &[i16]) -> f64 {
        if samples.is_empty() {
            return 0.0;
        }
        let sum: f64 = samples
            .iter()
            .map(|&s| {
                let x = f64::from(s) / 32768.0;
                x * x
            })
            .sum();
        (sum / samples.len() as f64).sqrt()
    }

    /// f32→i16 限幅：越界削到边界不回卷；常规值线性映射
    #[test]
    fn f32_conversion_clamps_instead_of_wrapping() {
        assert_eq!(f32_to_i16(2.0), i16::MAX, "越上限削到边界");
        assert_eq!(f32_to_i16(-2.0), i16::MIN, "越下限削到边界");
        assert_eq!(f32_to_i16(0.0), 0);
        assert!((f32_to_i16(0.5) - 16383).abs() <= 1);
    }

    /// 混音：立体声取均值；单声道透传
    #[test]
    fn stereo_mixes_to_mono_by_averaging() {
        let mono = mix_to_mono(&[0.1, 0.3, 0.5], 1);
        assert_eq!(mono, vec![0.1, 0.3, 0.5]);
        let stereo = mix_to_mono(&[0.1, 0.3, 0.5, 0.7], 2);
        assert!((stereo[0] - 0.2).abs() < 1e-6);
        assert!((stereo[1] - 0.6).abs() < 1e-6);
    }

    /// 电平：静音为 0；满幅方波经增益夹到 1；半幅信号落在中间；空帧安全
    #[test]
    fn frame_level_normalizes_rms_with_gain_and_clamp() {
        assert_eq!(frame_level(&[]), 0.0);
        assert_eq!(frame_level(&[0; 512]), 0.0);
        let full = vec![i16::MAX; 512];
        assert_eq!(frame_level(&full), 1.0, "满幅乘增益后夹到 1");
        let half: Vec<i16> = vec![16384; 512];
        let lvl = frame_level(&half);
        assert!(
            (lvl - 1.0).abs() < 0.01,
            "半幅 RMS=0.5 × 4 也应夹到 1，实际 {lvl}"
        );
        // 约 10% 满幅 → 0.4 左右，正常语音处于可分辨区间
        let speech: Vec<i16> = vec![3277; 512];
        let lvl = frame_level(&speech);
        assert!((lvl - 0.4).abs() < 0.02, "10% 满幅应约 0.4，实际 {lvl}");
        // 极小的底噪保持非负且有限
        let quiet: Vec<i16> = vec![10; 512];
        let lvl = frame_level(&quiet);
        assert!(lvl > 0.0 && lvl < 0.01, "底噪应接近 0，实际 {lvl}");
    }

    /// 电平槽只增不减：同一轮询窗内取峰值，swap(0) 清零后下一窗重新累积
    #[test]
    fn level_slot_keeps_peak_until_swapped() {
        let slot = AtomicU32::new(0);
        slot.fetch_max(0.2_f32.to_bits(), Ordering::Relaxed);
        slot.fetch_max(0.7_f32.to_bits(), Ordering::Relaxed);
        slot.fetch_max(0.3_f32.to_bits(), Ordering::Relaxed);
        assert_eq!(f32::from_bits(slot.swap(0, Ordering::Relaxed)), 0.7);
        assert_eq!(f32::from_bits(slot.swap(0, Ordering::Relaxed)), 0.0);
    }

    /// 回调输出必须跨回调重分块为恰好 512 样本整帧：48k 下常见 512 帧回调
    /// 重采样后仅约 171 样本；直接按回调切块会在 VAD 窗前补零并让 listen.rs
    /// 的帧数阈值整体缩短（设计 700ms 的静音断句实际只剩约 235ms）。
    #[test]
    fn callback_output_is_reblocked_into_exact_512_sample_frames() {
        let callback_frames = 512usize;
        let callbacks = 20usize;
        let source: Vec<f32> = (0..callback_frames * callbacks)
            .map(|i| (2.0 * std::f32::consts::PI * 300.0 * i as f32 / 48_000.0).sin() * 0.2)
            .collect();
        let mut resampler = StreamResampler::new(48_000);
        let mut chunker = FrameChunker::new();
        let mut frames = Vec::new();
        for cb in source.chunks(callback_frames) {
            let mono16k = resampler.push(cb);
            assert!(mono16k.len() < FRAME_SAMPLES, "48k 单次回调不足一帧");
            frames.extend(chunker.push(&mono16k));
        }
        assert!(!frames.is_empty());
        assert!(
            frames.iter().all(|f| f.len() == FRAME_SAMPLES),
            "投递帧必须恰好 512 样本"
        );
        let flat: Vec<i16> = frames.concat();
        let whole = resample_to_16k(&source, 48_000);
        assert_eq!(frames.len(), whole.len() / FRAME_SAMPLES);
        assert_eq!(flat.len(), frames.len() * FRAME_SAMPLES);
        assert_eq!(
            &flat[..],
            &whole[..flat.len()],
            "整帧内容必须与整段重采样一致"
        );
    }

    /// 重分块器：任意输入粒度都只吐 512 整帧，跨调用余样不丢且顺序连续
    #[test]
    fn frame_chunker_carries_remainder_across_variable_input_sizes() {
        let input: Vec<i16> = (0..3000).map(|i| (i % 1000) as i16 - 500).collect();
        let sizes = [1usize, 171, 341, 512, 160, 7, 1024];
        let mut chunker = FrameChunker::new();
        let mut frames = Vec::new();
        let mut offset = 0usize;
        let mut n = 0usize;
        while offset < input.len() {
            let take = sizes[n % sizes.len()].min(input.len() - offset);
            frames.extend(chunker.push(&input[offset..offset + take]));
            offset += take;
            n += 1;
        }
        assert!(
            frames.iter().all(|f| f.len() == FRAME_SAMPLES),
            "每帧必须恰好 512 样本"
        );
        assert_eq!(frames.len(), 5, "3000 样本只够 5 个整帧");
        assert_eq!(frames.concat(), input[..2560], "余样 440 样本留在缓冲");
        frames.extend(chunker.push(&[7i16; 72]));
        assert_eq!(frames.len(), 6);
        assert_eq!(&frames[5][..440], &input[2560..]);
        assert!(frames[5][440..].iter().all(|&v| v == 7));
    }

    /// 接线守卫：采集回调必须经 FrameChunker 重分块后再投递
    #[test]
    fn capture_callback_reblocks_before_sending() {
        let src = include_str!("audio.rs");
        let body = src
            .split("fn build_input_stream<T>")
            .nth(1)
            .and_then(|s| s.split("/// 一帧 PCM 的归一化电平").next())
            .expect("build_input_stream 必须存在");
        assert!(body.contains("FrameChunker"), "回调必须经固定帧重分块");
        assert!(
            !body.contains(".chunks(FRAME_SAMPLES)"),
            "不得再按单次回调直接切短帧投递"
        );
    }

    /// 设备枚举：开发机至少有一个输入设备（无麦环境会红——那是环境问题，
    /// 应该显式看到而不是跳过）
    #[test]
    fn input_device_enumeration_works() {
        let names = list_input_devices();
        assert!(
            !names.is_empty(),
            "枚举不到任何输入设备：确认本机有麦克风（虚拟机 / 无音频环境除外）"
        );
    }

    /// 建流线程握手：无麦克风的设备枚举失败要如实报错（不悬挂）
    #[test]
    fn start_capture_reports_missing_device() {
        // 本机有麦克风时不走这条路径——把测试做在「握手不悬挂」的语义上：
        // 直接验证 start_capture 在真机返回 Ok（设备在）或 Err（设备真不在），
        // 两种都是合法结论，唯独不允许挂死
        let started = std::time::Instant::now();
        let r = start_capture();
        assert!(
            started.elapsed() < std::time::Duration::from_secs(15),
            "建流握手必须在 15 秒内有结论（悬挂 = 线程死锁）"
        );
        match r {
            Ok(mut job) => job.stop(),
            Err(msg) => assert!(!msg.is_empty(), "错误必须有原因"),
        }
    }
}
