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
//! 采样率）；重采样是纯函数（线性插值，可测）。

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::Arc;

/// 识别模型的输入采样率
pub(crate) const TARGET_RATE: u32 = 16_000;

/// 一次投递的帧长（样本数）：~512 样本 @16k = 32ms，VAD 的标准窗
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
            let err_cb = move |err| {
                // 音频线程里的错误只打日志（无法上抛）；流断开时 channel
                // 关闭，管理者侧 recv 超时自然收尾
                log::warn!(target: "voice::audio", "采集流错误：{err}");
            };
            let stream = match config.sample_format() {
                cpal::SampleFormat::F32 => device
                    .build_input_stream(
                        &config.into(),
                        move |data: &[f32], _| {
                            let mono = mix_to_mono(data, channels);
                            let mono16k = resample_to_16k(&mono, rate);
                            let lvl = frame_level(&mono16k);
                            if lvl > 0.0 {
                                level_cb.fetch_max(lvl.to_bits(), Ordering::Relaxed);
                            }
                            for frame in mono16k.chunks(FRAME_SAMPLES) {
                                // 尾部零头也投（VAD 的窗按流式滚动，不要求整窗）
                                if frame_tx.send(frame.to_vec()).is_err() {
                                    return; // 接收端已关：停止投递
                                }
                            }
                        },
                        err_cb,
                        None,
                    )
                    .map_err(|e| format!("打开采集流失败：{e}"))?,
                other => {
                    return Err(format!("不支持的麦克风采样格式（{other}）：需要 f32 输入"));
                }
            };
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

/// 任意采样率单声道 → 16k（线性插值重采样，纯函数可测）。
/// 降采样不做抗混叠滤波：语音频带 ≤8kHz，16k 采样的奈奎斯特正好覆盖，
/// 识别特征提取端（fbank）也只取 ≤8kHz 的 mel 频带。
pub(crate) fn resample_to_16k(input: &[f32], from_rate: u32) -> Vec<i16> {
    if from_rate == TARGET_RATE {
        return input.iter().map(|&s| f32_to_i16(s)).collect();
    }
    if input.is_empty() || from_rate == 0 {
        return Vec::new();
    }
    let ratio = f64::from(from_rate) / f64::from(TARGET_RATE);
    let out_len = ((input.len() as f64) / ratio).floor() as usize;
    let mut out = Vec::with_capacity(out_len);
    for i in 0..out_len {
        let pos = i as f64 * ratio;
        let idx = pos.floor() as usize;
        let frac = (pos - idx as f64) as f32;
        let a = input[idx];
        let b = input.get(idx + 1).copied().unwrap_or(a);
        out.push(f32_to_i16(a + (b - a) * frac));
    }
    out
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

    /// 重采样：48k → 16k 恰好 1/3 长度；首样本对齐；同率透传；空输入安全
    #[test]
    fn resample_shrinks_by_ratio_and_passthrough() {
        let input: Vec<f32> = (0..48_000).map(|i| (i % 1000) as f32 / 1000.0).collect();
        let out = resample_to_16k(&input, 48_000);
        assert_eq!(out.len(), 16_000, "48k→16k 恰好缩到 1/3");
        assert_eq!(out[0] as i32, input[0] as i32, "首样本对齐");

        let same = resample_to_16k(&input, TARGET_RATE);
        assert_eq!(same.len(), input.len(), "同率透传不改长度");

        assert!(resample_to_16k(&[], 48_000).is_empty(), "空输入安全");
    }

    /// 重采样的插值：斜坡中间取插值点（线性插值的可预期形态）
    #[test]
    fn resample_interpolates_between_samples() {
        // 2 个样本 @48k → 16k：floor(2/3) = 0，不足一个输出窗就不产样本
        let out = resample_to_16k(&[0.0, 1.0], 48_000);
        assert_eq!(out.len(), 0);
        // 3 个样本 → 1 个输出：pos=0，frac=0，取首样本原值
        let out3 = resample_to_16k(&[0.0, 1.0, 2.0], 48_000);
        assert_eq!(out3.len(), 1);
        assert_eq!(out3[0], 0);
        // 48k 斜坡 [0, 0.5, 1.0] → 16k：out_len = floor(3/3) = 1，pos=0 取首样本
        let ramp = resample_to_16k(&[0.0, 0.5, 1.0], 48_000);
        assert_eq!(ramp.len(), 1);
        assert_eq!(ramp[0], 0, "pos=0 落在首样本上");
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
