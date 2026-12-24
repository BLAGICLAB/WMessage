//! 语音识别（ASR）：Kaldi 兼容 fbank + LFR + CMVN + ONNX 推理 + CTC 解码。
//!
//! 参数与 sherpa-onnx 源码逐项对齐（SenseVoice 特化口径，非标准 fbank 默认值）：
//! - 窗型 **Hamming**（不是 Povey）、high_freq=**0**（全 Nyquist 8000 Hz）、
//!   snip_edges=**true**——三处均为 SenseVoice 在 `offline-recognizer-sense-voice-impl.h`
//!   的 `InitFeatConfig` 里显式覆写后的值（其余沿用 FeatureExtractorConfig 默认）。
//! - LFR 参数（window_size=7, window_shift=6）来自 ONNX 模型元数据 `lfr_window_size`
//!   / `lfr_window_shift`，不是硬编码。
//! - CMVN（neg_mean / inv_stddev）同样来自 ONNX 元数据，无独立 am.mvn 文件。
//!
//! 以下参数为 FeatureExtractorConfig 默认值（未覆写）：
//! frame_shift=10ms(160 样本)、frame_length=25ms(400 样本)、preemph=0.97、
//! remove_dc=true、dither=0、round_to_power_of_two=true(FFT=512)、use_energy=false。

use std::sync::{Arc, Mutex, OnceLock};

/// frame_shift 10ms @ 16kHz
const FRAME_SHIFT: usize = 160;
/// frame_length 25ms @ 16kHz
const FRAME_LENGTH: usize = 400;
/// FFT 大小（400 向上取 2 的幂 = 512）
const FFT_SIZE: usize = 512;
/// 功率谱 bin 数（DC 到 Nyquist 含端点）
const POWER_BINS: usize = FFT_SIZE / 2 + 1;
/// mel 频带数
const MEL_BINS: usize = 80;
/// fbank 最低频率（Hz）
const LOW_FREQ: f32 = 20.0;
/// fbank 最高频率（Hz；0 = Nyquist = 8000）
const HIGH_FREQ: f32 = 0.0;
/// 预加重系数
const PREEMPH: f32 = 0.97;
/// LFR：堆叠帧数（来自模型元数据）
const LFR_WINDOW_SIZE: usize = 7;
/// LFR：步进帧数（来自模型元数据）
const LFR_WINDOW_SHIFT: usize = 6;
/// LFR 输出维度（80 × 7）
const LFR_DIM: usize = MEL_BINS * LFR_WINDOW_SIZE;
/// blank token ID
const BLANK_ID: usize = 0;
/// SenseVoice 输出开头固定 4 个头部 token（语言 / 情感 / 事件 / ITN 标记），
/// 解码时跳过（与 sherpa-onnx `ConvertSenseVoiceResult` 的 start = 4 对齐）
const PREFIX_TOKENS: usize = 4;
/// 语言自动检测（模型元数据 `lang_auto`，缺失时兜底）
const LANGUAGE_AUTO: i32 = 0;
/// 逆文本规整（模型元数据 `with_itn`，缺失时兜底）：带标点与数字规整
const WITH_ITN: i32 = 14;

// ── Mel 滤波器组 ───────────────────────────────────────────────────────────

/// Kaldi 的 mel 变换：mel(f) = 1127 × ln(1 + f / 700)
fn hz_to_mel(hz: f32) -> f32 {
    1127.0 * (1.0 + hz / 700.0).ln()
}

/// Kaldi 的 mel 逆变换：f = 700 × (exp(mel / 1127) − 1)
fn mel_to_hz(mel: f32) -> f32 {
    700.0 * ((mel / 1127.0).exp() - 1.0)
}

/// Kaldi 兼容的三角 mel 滤波器组构造（纯函数可测）。
///
/// 返回 `mel_bins × power_bins` 矩阵（行优先扁平化）；每个 mel bin 是三角形
/// 权重，频率轴按 `sample_rate / fft_size` 均匀分布。
fn build_mel_filterbank(
    num_bins: usize,
    fft_size: usize,
    sample_rate: f32,
    low_freq: f32,
    high_freq: f32,
) -> Vec<f32> {
    let power_bins = fft_size / 2 + 1;
    let nyquist = sample_rate / 2.0;
    // high_freq ≤ 0 表示「Nyquist + high_freq」（0 = 全 Nyquist）
    let high = if high_freq <= 0.0 {
        nyquist + high_freq
    } else {
        high_freq
    };
    let low_mel = hz_to_mel(low_freq);
    let high_mel = hz_to_mel(high);
    // num_bins + 2 个边界点（三角形两侧各有相邻 bin 的中心做边缘）
    let mel_delta = (high_mel - low_mel) / (num_bins + 1) as f32;

    let mut filterbank = vec![0.0_f32; num_bins * power_bins];
    for bin in 0..num_bins {
        let left_mel = low_mel + bin as f32 * mel_delta;
        let center_mel = low_mel + (bin + 1) as f32 * mel_delta;
        let right_mel = low_mel + (bin + 2) as f32 * mel_delta;
        let left_hz = mel_to_hz(left_mel);
        let center_hz = mel_to_hz(center_mel);
        let right_hz = mel_to_hz(right_mel);
        for (k, fb) in filterbank[bin * power_bins..(bin + 1) * power_bins]
            .iter_mut()
            .enumerate()
        {
            let freq = k as f32 * sample_rate / fft_size as f32;
            *fb = if freq > left_hz && freq < right_hz {
                if freq <= center_hz {
                    (freq - left_hz) / (center_hz - left_hz)
                } else {
                    (right_hz - freq) / (right_hz - center_hz)
                }
            } else {
                0.0
            };
        }
    }
    filterbank
}

/// 惰性缓存的 mel 滤波器组矩阵（80 × 257）
fn mel_bank() -> &'static Vec<f32> {
    static BANK: OnceLock<Vec<f32>> = OnceLock::new();
    BANK.get_or_init(|| {
        build_mel_filterbank(MEL_BINS, FFT_SIZE, TARGET_RATE as f32, LOW_FREQ, HIGH_FREQ)
    })
}

use crate::voice::audio::TARGET_RATE;

// ── 帧处理 ─────────────────────────────────────────────────────────────────

/// Hamming 窗系数（纯函数可测）：w[n] = 0.54 − 0.46 × cos(2πn / (N−1))
fn hamming_window(n: usize) -> Vec<f32> {
    (0..n)
        .map(|i| 0.54 - 0.46 * (2.0 * std::f32::consts::PI * i as f32 / (n - 1) as f32).cos())
        .collect()
}

/// 帧提取（snip_edges=true：帧不越界，帧数 = (N − frame_len) / shift + 1）
fn extract_frames(pcm: &[i16]) -> Vec<Vec<f32>> {
    if pcm.len() < FRAME_LENGTH {
        return Vec::new();
    }
    let num_frames = (pcm.len() - FRAME_LENGTH) / FRAME_SHIFT + 1;
    (0..num_frames)
        .map(|i| {
            let start = i * FRAME_SHIFT;
            pcm[start..start + FRAME_LENGTH]
                .iter()
                .map(|&s| s as f32)
                .collect()
        })
        .collect()
}

/// 单帧 → 80 维 fbank 特征（DC 去偏 → 预加重 → Hamming 窗 → FFT → 功率谱 → mel → log）
fn frame_to_fbank(frame: &[f32], window: &[f32], fft: &dyn rustfft::Fft<f32>) -> Vec<f32> {
    let mut buf = vec![0.0_f32; FRAME_LENGTH];
    buf.copy_from_slice(frame);
    // DC 偏移去除
    let mean = buf.iter().sum::<f32>() / buf.len() as f32;
    for s in buf.iter_mut() {
        *s -= mean;
    }
    // 预加重
    for i in (1..buf.len()).rev() {
        buf[i] -= PREEMPH * buf[i - 1];
    }
    // Hamming 窗
    for (s, w) in buf.iter_mut().zip(window.iter()) {
        *s *= w;
    }
    // 零填充到 FFT 大小并执行 FFT
    let mut complex: Vec<rustfft::num_complex::Complex<f32>> = buf
        .iter()
        .map(|&s| rustfft::num_complex::Complex::new(s, 0.0))
        .collect();
    complex.resize(FFT_SIZE, rustfft::num_complex::Complex::new(0.0, 0.0));
    fft.process(&mut complex);
    // 功率谱（DC 到 Nyquist）
    let power: Vec<f32> = complex[..POWER_BINS]
        .iter()
        .map(|c| c.re * c.re + c.im * c.im)
        .collect();
    // mel 滤波 + 自然对数
    let bank = mel_bank();
    (0..MEL_BINS)
        .map(|bin| {
            let sum: f32 = power
                .iter()
                .zip(&bank[bin * POWER_BINS..(bin + 1) * POWER_BINS])
                .map(|(p, w)| p * w)
                .sum();
            // log with epsilon floor（防 log(0) = -inf）
            (sum.max(1e-10_f32)).ln()
        })
        .collect()
}

// ── LFR（低帧率堆叠）────────────────────────────────────────────────────

/// 低帧率堆叠：每 output 帧取 window_size 帧拼接；边缘重复首末帧
/// （与 sherpa-onnx `lfr.cc` `ApplyLfr` 逐行对齐）。
pub(crate) fn apply_lfr(
    input: &[f32],
    input_dim: usize,
    window_size: usize,
    window_shift: usize,
) -> Vec<f32> {
    if input.is_empty() || input_dim == 0 {
        return Vec::new();
    }
    let input_frames = input.len() / input_dim;
    let output_frames = 1 + (input_frames - 1) / window_shift;
    let output_dim = input_dim * window_size;
    let mut output = vec![0.0_f32; output_frames * output_dim];
    let left_context = (window_size - 1) / 2;

    for i in 0..output_frames {
        let center_frame = i * window_shift;
        let left_padding = left_context.saturating_sub(center_frame);
        let first_input_frame = center_frame.saturating_sub(left_context);
        let max_offset = input_frames - 1 - first_input_frame;

        for j in 0..window_size {
            let input_frame = if j >= left_padding {
                let offset = j - left_padding;
                if offset > max_offset {
                    input_frames - 1
                } else {
                    first_input_frame + offset
                }
            } else {
                0 // j < left_padding 时用第 0 帧（左边缘重复首帧）
            };
            let src = &input[input_frame * input_dim..(input_frame + 1) * input_dim];
            let dst_off = i * output_dim + j * input_dim;
            output[dst_off..dst_off + input_dim].copy_from_slice(src);
        }
    }
    output
}

// ── CMVN ───────────────────────────────────────────────────────────────────

/// CMVN：(x + neg_mean) × inv_stddev（逐维度，neg_mean 已取负所以是加法）
fn apply_cmvn(features: &mut [f32], dim: usize, neg_mean: &[f32], inv_stddev: &[f32]) {
    for (i, v) in features.iter_mut().enumerate() {
        let d = i % dim;
        *v = (*v + neg_mean[d]) * inv_stddev[d];
    }
}

// ── CTC 贪婪解码 ───────────────────────────────────────────────────────────

/// CTC 贪婪解码：argmax → 去连续重复 → 去 blank，返回 token id 序列
pub(crate) fn ctc_greedy_ids(
    logits: &[f32],
    num_frames: usize,
    vocab_size: usize,
    blank_id: usize,
) -> Vec<usize> {
    let mut prev = blank_id;
    let mut ids = Vec::new();
    for t in 0..num_frames {
        let frame = &logits[t * vocab_size..(t + 1) * vocab_size];
        let best = frame
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.partial_cmp(b.1).unwrap_or(std::cmp::Ordering::Equal))
            .map(|(i, _)| i)
            .unwrap_or(blank_id);
        if best != prev && best != blank_id {
            ids.push(best);
        }
        prev = best;
    }
    ids
}

/// SenseVoice 输出解码：跳过开头 4 个头部 token（语言 / 情感 / 事件 / ITN），
/// 过滤特殊 token（`<|...|>` / `<s>` / `</s>` / `<unk>`），把 SentencePiece
/// 空格标记 `▁` 还原为空格。
pub(crate) fn decode_sense_voice(
    logits: &[f32],
    num_frames: usize,
    vocab_size: usize,
    tokens: &[String],
) -> String {
    let mut out = String::new();
    for id in ctc_greedy_ids(logits, num_frames, vocab_size, BLANK_ID)
        .into_iter()
        .skip(PREFIX_TOKENS)
    {
        let Some(tok) = tokens.get(id) else {
            continue;
        };
        if tok.starts_with("<|") || matches!(tok.as_str(), "<s>" | "</s>" | "<unk>") {
            continue;
        }
        out.push_str(&tok.replace('▁', " "));
    }
    out.trim().to_string()
}

/// 加载词表文件（tokens.txt：`token id` 每行，ID 从 0 起连续；空文件 / 格式
/// 错误 / ID 跳号都报错——坏词表会让解码静默错位）
fn load_tokens(path: &std::path::Path) -> Result<Vec<String>, String> {
    let content = std::fs::read_to_string(path).map_err(|e| format!("读词表失败：{e}"))?;
    let mut tokens = Vec::new();
    for (idx, line) in content.lines().enumerate() {
        let line_no = idx + 1;
        if line.trim().is_empty() {
            continue;
        }
        let (tok, id_str) = line
            .rsplit_once(|c: char| c.is_whitespace())
            .ok_or_else(|| format!("词表第 {line_no} 行格式错误（应为 `token id`）"))?;
        let id: usize = id_str
            .trim()
            .parse()
            .map_err(|_| format!("词表第 {line_no} 行 ID 不是数字：{id_str}"))?;
        let expected = tokens.len();
        if id != expected {
            return Err(format!(
                "词表第 {line_no} 行 ID 不连续：期望 {expected}，实际 {id}"
            ));
        }
        tokens.push(tok.trim().to_string());
    }
    if tokens.is_empty() {
        return Err("词表为空".into());
    }
    Ok(tokens)
}

// ── ONNX 元数据 ────────────────────────────────────────────────────────────

/// 从 ONNX 模型元数据读取的 CMVN 参数
pub(crate) struct CmvnParams {
    pub neg_mean: Vec<f32>,
    pub inv_stddev: Vec<f32>,
}

/// 解析逗号分隔的 float 字符串（ONNX 元数据的存储格式）
fn parse_float_csv(s: &str) -> Vec<f32> {
    s.split(',')
        .filter_map(|v| v.trim().parse::<f32>().ok())
        .collect()
}

/// 从 ONNX 元数据解析出的模型参数（LFR / CMVN / 推理控制 token）
struct ModelMeta {
    cmvn: CmvnParams,
    window_size: usize,
    window_shift: usize,
    language: i32,
    text_norm: i32,
}

fn meta_i32(md: &ort::session::ModelMetadata<'_>, key: &str, fallback: i32) -> i32 {
    md.custom(key)
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(fallback)
}

/// 从 ort 会话的元数据提取 CMVN 参数、LFR 参数与推理控制 token
fn read_metadata(session: &ort::session::Session) -> Result<ModelMeta, String> {
    let md = session
        .metadata()
        .map_err(|e| format!("读模型元数据失败：{e}"))?;
    let neg_mean = parse_float_csv(md.custom("neg_mean").ok_or("元数据缺 neg_mean")?.as_str());
    let inv_stddev = parse_float_csv(
        md.custom("inv_stddev")
            .ok_or("元数据缺 inv_stddev")?
            .as_str(),
    );
    let window_size: usize = md
        .custom("lfr_window_size")
        .and_then(|v| v.parse().ok())
        .unwrap_or(LFR_WINDOW_SIZE);
    let window_shift: usize = md
        .custom("lfr_window_shift")
        .and_then(|v| v.parse().ok())
        .unwrap_or(LFR_WINDOW_SHIFT);
    if neg_mean.len() != LFR_DIM || inv_stddev.len() != LFR_DIM {
        return Err(format!(
            "元数据 CMVN 维度不符：neg_mean={} inv_stddev={}（期望 {LFR_DIM}）",
            neg_mean.len(),
            inv_stddev.len()
        ));
    }
    Ok(ModelMeta {
        cmvn: CmvnParams {
            neg_mean,
            inv_stddev,
        },
        window_size,
        window_shift,
        language: meta_i32(&md, "lang_auto", LANGUAGE_AUTO),
        text_norm: meta_i32(&md, "with_itn", WITH_ITN),
    })
}

// ── 主入口 ─────────────────────────────────────────────────────────────────

use crate::voice::models;
use tauri::AppHandle;

/// 模型会话缓存（首次使用后常驻；含 ort Session + 元数据 + 词表）
struct AsrEngine {
    session: Mutex<ort::session::Session>,
    cmvn: CmvnParams,
    window_size: usize,
    window_shift: usize,
    language: i32,
    text_norm: i32,
    tokens: Vec<String>,
}

/// 只缓存**成功**加载的引擎：首次加载失败（瞬时 ORT 异常 / 模型刚下载完）
/// 不写缓存，用户重新下载模型后无需重启即可重试
static ENGINE: OnceLock<Mutex<Option<Arc<AsrEngine>>>> = OnceLock::new();

/// 加载识别引擎（模型 + 词表 + 元数据）；失败直接返回原因、不写缓存
fn load_engine<R: tauri::Runtime>(app: &AppHandle<R>) -> Result<AsrEngine, String> {
    let dir = models::models_dir(app);
    let model_path = dir.join("sensevoice/model.int8.onnx");
    let tokens_path = dir.join("sensevoice/tokens.txt");
    if !model_path.exists() {
        return Err("识别模型未下载：请到 设置 › 语音操控 下载语音模型".into());
    }
    crate::ort_env::preflight()?;
    let session = std::panic::catch_unwind(|| {
        ort::session::Session::builder()
            .map_err(|e| format!("ORT 会话构建失败：{e}"))?
            .commit_from_file(&model_path)
            .map_err(|e| format!("加载识别模型失败：{e}"))
    })
    .map_err(|_| "识别模型加载 panic（ORT 环境异常）".to_string())??;
    let meta = read_metadata(&session)?;
    let tokens = load_tokens(&tokens_path)?;
    Ok(AsrEngine {
        session: Mutex::new(session),
        cmvn: meta.cmvn,
        window_size: meta.window_size,
        window_shift: meta.window_shift,
        language: meta.language,
        text_norm: meta.text_norm,
        tokens,
    })
}

/// 惰性加载识别引擎：命中缓存直接复用；未命中时加载并在成功后写入缓存
fn engine<R: tauri::Runtime>(app: &AppHandle<R>) -> Result<Arc<AsrEngine>, String> {
    let cell = ENGINE.get_or_init(|| Mutex::new(None));
    if let Ok(guard) = cell.lock() {
        if let Some(engine) = guard.as_ref() {
            return Ok(Arc::clone(engine));
        }
    }
    let loaded = Arc::new(load_engine(app)?);
    let mut guard = cell.lock().map_err(|_| "识别引擎缓存锁中毒".to_string())?;
    if let Some(existing) = guard.as_ref() {
        return Ok(Arc::clone(existing));
    }
    *guard = Some(Arc::clone(&loaded));
    Ok(loaded)
}

/// 识别一段 16k 单声道 PCM（已过 VAD 静音裁剪），返回文本。
pub(crate) fn transcribe<R: tauri::Runtime>(
    app: &AppHandle<R>,
    pcm: &[i16],
) -> Result<String, String> {
    let eng = engine(app)?;
    let vocab_size = eng.tokens.len();
    if vocab_size == 0 {
        return Err("识别词表为空".into());
    }

    // ── fbank ──
    let fft = rustfft::FftPlanner::<f32>::new().plan_fft_forward(FFT_SIZE);
    let window = hamming_window(FRAME_LENGTH);
    let frames = extract_frames(pcm);
    if frames.is_empty() {
        return Err("没有识别到语音（录音太短）".into());
    }
    let fbank: Vec<Vec<f32>> = frames
        .iter()
        .map(|f| frame_to_fbank(f, &window, fft.as_ref()))
        .collect();

    // ── LFR：80×N → 560×M（扁平化后堆叠）──
    let flat: Vec<f32> = fbank.concat();
    let ws = eng.window_size;
    let wshift = eng.window_shift;
    let stacked = apply_lfr(&flat, MEL_BINS, ws, wshift);
    let num_frames = stacked.len() / LFR_DIM;

    // ── CMVN ──
    let mut input = stacked;
    apply_cmvn(
        &mut input,
        LFR_DIM,
        &eng.cmvn.neg_mean,
        &eng.cmvn.inv_stddev,
    );

    // ── ONNX 推理：SenseVoice 需要 x / x_length / language / text_norm 四个输入 ──
    use ort::value::Tensor;
    let x = Tensor::from_array(([1usize, num_frames, LFR_DIM], input))
        .map_err(|e| format!("构造模型输入失败：{e}"))?;
    let x_length = Tensor::from_array(([1usize], vec![num_frames as i32]))
        .map_err(|e| format!("构造长度输入失败：{e}"))?;
    let language = Tensor::from_array(([1usize], vec![eng.language]))
        .map_err(|e| format!("构造语言输入失败：{e}"))?;
    let text_norm = Tensor::from_array(([1usize], vec![eng.text_norm]))
        .map_err(|e| format!("构造规整输入失败：{e}"))?;
    // 超时孤儿线程可能还占着会话锁：这里不阻塞等锁，直接让本次重试失败
    let mut session = match eng.session.try_lock() {
        Ok(guard) => guard,
        Err(std::sync::TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
        Err(std::sync::TryLockError::WouldBlock) => {
            return Err("上一次语音识别尚未完成，请稍后重试".into())
        }
    };
    let outputs = session
        .run(ort::inputs![
            "x" => x,
            "x_length" => x_length,
            "language" => language,
            "text_norm" => text_norm
        ])
        .map_err(|e| format!("模型推理失败：{e}"))?;
    let mut iter = outputs.iter();
    let (_, out_value) = iter.next().ok_or("模型输出缺失")?;
    let Ok((_shape, logits)) = out_value.try_extract_tensor::<f32>() else {
        return Err("模型输出类型不符（期望 f32）".into());
    };

    // ── CTC 解码：输出比输入多 4 帧（模型自带头部），以实际 logits 帧数为准 ──
    let output_frames = logits.len() / vocab_size;
    Ok(decode_sense_voice(
        logits,
        output_frames,
        vocab_size,
        &eng.tokens,
    ))
}

// ── 模型目录（转发给 models.rs 的既有实现）─────────────────────────────────

// ── 测试 ───────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    // ── mel 滤波器组 ──

    /// 矩阵形状 + 权重非负 + 每个 mel bin 有非零权重的 FFT bin
    #[test]
    fn mel_filterbank_shape_and_weights() {
        let fb = build_mel_filterbank(80, 512, 16000.0, 20.0, 0.0);
        assert_eq!(fb.len(), 80 * 257, "矩阵应为 80×257");
        assert!(fb.iter().all(|&w| w >= 0.0), "权重必须非负");
        for bin in 0..80 {
            let row = &fb[bin * 257..(bin + 1) * 257];
            assert!(
                row.iter().any(|&w| w > 0.0),
                "mel bin {} 必须有非零权重",
                bin
            );
        }
    }

    /// Mel 变换往返：mel(f) → f(mel) ≈ f
    #[test]
    fn mel_roundtrip() {
        let f = 1000.0;
        let m = hz_to_mel(f);
        let f2 = mel_to_hz(m);
        assert!((f - f2).abs() < 0.01, "mel 往返 {f} → {m} → {f2}");
    }

    /// Hamming 窗：中点最接近 1.0（对称窗的最大值在中点附近）
    #[test]
    fn hamming_window_peaks_at_center() {
        let w = hamming_window(400);
        let mid = w[200];
        assert!(mid > 0.99, "Hamming 中点接近 1.0，收到 {mid}");
        assert!(w[0] < 0.1, "Hamming 首点接近 0，收到 {}", w[0]);
    }

    // ── 帧提取 ──

    /// snip_edges=true：帧数 = (N − frame_len) / shift + 1；帧不越界
    #[test]
    fn frame_count_formula() {
        let pcm = vec![0i16; 16000]; // 1 秒
        let frames = extract_frames(&pcm);
        // (16000 - 400) / 160 + 1 = 97 + 1 = 98
        assert_eq!(frames.len(), 98, "1 秒 16k 音频应有 98 帧");
        assert_eq!(frames[0].len(), FRAME_LENGTH, "每帧应为 400 样本");
    }

    /// 太短的音频不产帧
    #[test]
    fn short_audio_produces_no_frames() {
        let pcm = vec![0i16; FRAME_LENGTH - 1];
        assert!(extract_frames(&pcm).is_empty());
    }

    // ── LFR ──

    /// LFR：7 帧窗口、6 帧步进；3 帧输入 → 1 帧输出（首尾边缘重复）
    #[test]
    fn lfr_basic_stacking() {
        let dim = 4;
        // 3 帧 × 4 维
        let input: Vec<f32> = (0..3 * dim).map(|i| i as f32).collect();
        let out = apply_lfr(&input, dim, 7, 6);
        // output_frames = 1 + floor((3-1) / 6) = 1
        assert_eq!(out.len(), dim * 7, "输出应为 7 × 4 维");
        // 第一个窗口全用第 0 帧（left_context=3 > center=0）
        assert_eq!(out[0..4], input[0..4], "左边缘重复首帧");
    }

    /// LFR：6 帧输入 → 1 帧输出（center=0 仍在左边缘）
    #[test]
    fn lfr_six_frames_one_output() {
        let dim = 2;
        let input: Vec<f32> = (0..6 * dim).map(|i| i as f32).collect();
        let out = apply_lfr(&input, dim, 7, 6);
        assert_eq!(out.len(), dim * 7, "6 帧输入应产 1 个 LFR 窗");
    }

    /// LFR：12 帧输入 → 2 帧输出（center=0 和 center=6）
    #[test]
    fn lfr_twelve_frames_two_outputs() {
        let dim = 2;
        let input: Vec<f32> = (0..12 * dim).map(|i| i as f32).collect();
        let out = apply_lfr(&input, dim, 7, 6);
        assert_eq!(out.len(), dim * 7 * 2, "12 帧输入应产 2 个 LFR 窗");
    }

    /// LFR：空输入 → 空输出
    #[test]
    fn lfr_empty_input() {
        assert!(apply_lfr(&[], 80, 7, 6).is_empty());
    }

    // ── CMVN ──

    /// CMVN：(x + neg_mean) × inv_stddev
    #[test]
    fn cmvn_formula() {
        let mut features = vec![1.0, 2.0, 3.0, 4.0]; // 2 帧 × 2 维
        let neg_mean = vec![-1.0, -2.0];
        let inv_stddev = vec![2.0, 3.0];
        apply_cmvn(&mut features, 2, &neg_mean, &inv_stddev);
        assert_eq!(features, vec![0.0, 0.0, 4.0, 6.0]);
    }

    // ── CTC 解码 ──

    /// CTC：连续重复去重 + blank 去除
    #[test]
    fn ctc_dedup_and_blank_removal() {
        // 3 帧 × 4 类（id=0 是 blank，id=1 = 「你」，id=2 = 「好」）
        let vocab_size = 4;
        let mut logits = vec![0.0; 3 * vocab_size];
        // 帧 0：argmax = 1（你）
        logits[1] = 1.0;
        // 帧 1：argmax = 1（你，重复——去重）
        logits[vocab_size + 1] = 1.0;
        // 帧 2：argmax = 2（好）
        logits[2 * vocab_size + 2] = 1.0;
        let ids = ctc_greedy_ids(&logits, 3, vocab_size, 0);
        assert_eq!(ids, vec![1, 2], "去重后应为「你」「好」");
    }

    /// CTC：blank 隔开的重复不算重复（你 blank 你 = 你你）
    #[test]
    fn ctc_blank_separates_repeats() {
        let vocab_size = 3;
        let mut logits = vec![0.0; 4 * vocab_size];
        // 帧 0：你 / 帧 1：blank / 帧 2：你 / 帧 3：好
        logits[1] = 1.0;
        logits[vocab_size] = 1.0;
        logits[2 * vocab_size + 1] = 1.0;
        logits[3 * vocab_size + 2] = 1.0;
        let ids = ctc_greedy_ids(&logits, 4, vocab_size, 0);
        assert_eq!(ids, vec![1, 1, 2], "blank 隔开重复应保留");
    }

    /// SenseVoice 解码：跳过 4 个头部 token（语言/情感/事件/ITN），过滤特殊 token，
    /// SentencePiece 的 `▁` 还原为空格
    #[test]
    fn decode_skips_prefix_and_special_tokens() {
        let tokens: Vec<String> = [
            "<unk>",
            "<s>",
            "</s>",
            "<|zh|>",
            "<|NEUTRAL|>",
            "<|Speech|>",
            "<|withitn|>",
            "开",
            "▁hello",
            "▁world",
            "<|SPECIAL_TOKEN_1|>",
            "。",
        ]
        .into_iter()
        .map(str::to_string)
        .collect();
        let vocab_size = tokens.len();
        // 帧 0..3 = 头部 4 token；帧 4 blank；帧 5 「开」；帧 6..7 ▁hello；帧 8..9 ▁world；
        // 帧 10 特殊 token（应被过滤）；帧 11 句号
        let frame_ids = [3usize, 4, 5, 6, 0, 7, 8, 8, 9, 9, 10, 11];
        let mut logits = vec![0.0_f32; frame_ids.len() * vocab_size];
        for (t, &id) in frame_ids.iter().enumerate() {
            logits[t * vocab_size + id] = 1.0;
        }
        let text = decode_sense_voice(&logits, frame_ids.len(), vocab_size, &tokens);
        assert_eq!(text, "开 hello world。", "收到「{text}」");
    }

    // ── 词表 ──

    /// tokens.txt 解析：每行按空格切分取 token 部分
    #[test]
    fn token_parsing_format() {
        let dir = std::env::temp_dir().join(format!("vc-tok-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("tokens.txt");
        std::fs::write(&path, "<unk> 0\n<s> 1\n你 2\n好 3\n").unwrap();
        let tokens = load_tokens(&path).unwrap();
        assert_eq!(tokens, vec!["<unk>", "<s>", "你", "好"]);
        // 带空格 token 也能按最后一个空白切出 ID
        std::fs::write(&path, "▁hello 0\n你 1\n").unwrap();
        assert_eq!(load_tokens(&path).unwrap(), vec!["▁hello", "你"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 坏词表必须报错：空表、格式错误、ID 跳号、ID 非数字
    #[test]
    fn token_parsing_rejects_broken_tables() {
        let dir = std::env::temp_dir().join(format!("vc-tok-bad-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("tokens.txt");
        for (body, needle) in [
            ("", "为空"),
            ("<unk> 0\n<s> 2\n", "不连续"),
            ("<unk>\n", "格式错误"),
            ("<unk> x\n", "不是数字"),
        ] {
            std::fs::write(&path, body).unwrap();
            let err = load_tokens(&path).expect_err("坏词表必须报错");
            assert!(err.contains(needle), "错误信息应包含「{needle}」：{err}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 接线守卫：识别前校验词表非空 + 会话锁用 try_lock 防孤儿线程永久阻塞
    #[test]
    fn transcribe_guards_empty_vocab_and_busy_session() {
        let src = include_str!("asr.rs");
        let meta = src
            .split("fn read_metadata")
            .nth(1)
            .and_then(|s| s.split("// ── 主入口").next())
            .expect("read_metadata 必须存在");
        assert!(
            meta.contains("neg_mean.len() != LFR_DIM")
                && meta.contains("inv_stddev.len() != LFR_DIM"),
            "CMVN 维度不符必须报错"
        );
        let body = src
            .split("pub(crate) fn transcribe")
            .nth(1)
            .and_then(|s| s.split("\n// ──").next())
            .expect("transcribe 必须存在");
        assert!(body.contains("vocab_size == 0"), "空词表必须在推理前拒绝");
        assert!(
            body.contains("try_lock()") && !body.contains(".lock().expect"),
            "会话锁必须 try_lock，超时孤儿线程不得阻塞重试"
        );
    }

    // ── 接线守卫 ──

    /// 引擎缓存只存成功结果：加载失败不写缓存，后续调用仍会真实重试
    #[test]
    fn engine_cache_only_stores_successful_loads() {
        let src = include_str!("asr.rs");
        assert!(
            !src.contains(concat!("OnceLock<Result<", "AsrEngine")),
            "不得把失败结果永久缓存进 OnceLock"
        );
        assert!(
            src.contains("static ENGINE: OnceLock<Mutex<Option<Arc<AsrEngine>>>>"),
            "引擎缓存必须是可重试的成功缓存"
        );
        let body = src
            .split("fn engine<R: tauri::Runtime>")
            .nth(1)
            .and_then(|s| s.split("/// 识别一段").next())
            .expect("engine 必须存在");
        let load_at = body.find("load_engine(app)?").expect("未命中必须加载");
        let store_at = body.find("*guard = Some").expect("成功后写缓存");
        assert!(
            load_at < store_at,
            "必须先加载成功再写缓存（失败路径直接返回不落缓存）"
        );
    }

    /// 接线守卫：engine 失败不缓存——mock 数据目录缺模型时连续两次都返回 Err
    #[test]
    fn missing_model_engine_call_returns_err_each_time() {
        let app = tauri::test::mock_app();
        let handle = app.handle().clone();
        assert!(engine(&handle).is_err());
        assert!(engine(&handle).is_err());
    }

    // ── 黄金特征向量对拍（独立参考实现见 scripts/gen-voice-asr-golden.py）──

    fn synth_golden_pcm(case: &serde_json::Value) -> Vec<i16> {
        let len = case["len"].as_u64().expect("用例 len") as usize;
        match case["kind"].as_str().expect("用例 kind") {
            "tones" => {
                let dc = case.get("dc").and_then(|v| v.as_f64()).unwrap_or(0.0);
                let components: Vec<(f64, f64, f64)> = case["components"]
                    .as_array()
                    .expect("tones 需要 components")
                    .iter()
                    .map(|c| {
                        (
                            c["amp"].as_f64().expect("amp"),
                            c["freq"].as_f64().expect("freq"),
                            c.get("phase").and_then(|v| v.as_f64()).unwrap_or(0.0),
                        )
                    })
                    .collect();
                (0..len)
                    .map(|i| {
                        let mut value = dc;
                        for (amp, freq, phase) in &components {
                            value += amp
                                * (std::f64::consts::TAU * freq * i as f64 / TARGET_RATE as f64
                                    + phase)
                                    .sin();
                        }
                        value.trunc().clamp(-32768.0, 32767.0) as i16
                    })
                    .collect()
            }
            "lcg_noise" => {
                let mut state = case["seed"].as_u64().expect("seed") as u32;
                (0..len)
                    .map(|_| {
                        state = state.wrapping_mul(1103515245).wrapping_add(12345) & 0x7fff_ffff;
                        (((state >> 15) & 0x7fff) as i32 - 16384) as i16
                    })
                    .collect()
            }
            other => panic!("未知用例类型：{other}"),
        }
    }

    fn assert_feature_close(label: &str, got: &[f32], want: &[f32]) {
        assert_eq!(got.len(), want.len(), "{label} 长度不一致");
        let mut worst = 0.0_f32;
        let mut worst_idx = 0usize;
        for (i, (g, w)) in got.iter().zip(want.iter()).enumerate() {
            let rel = (g - w).abs() / (1.0 + w.abs());
            if rel > worst {
                worst = rel;
                worst_idx = i;
            }
        }
        assert!(
            worst <= 1e-3,
            "{label} 与参考实现偏差过大：idx={worst_idx} got={} want={} rel={worst}",
            got[worst_idx],
            want[worst_idx]
        );
    }

    /// 10 条合成音频的 fbank / LFR / CMVN 与独立 numpy 参考实现逐值对拍，
    /// 覆盖空/不足一帧、整帧边界与长度对齐
    #[test]
    fn golden_fbank_lfr_cmvn_matches_reference() {
        let fixture: serde_json::Value =
            serde_json::from_str(include_str!("../../tests/fixtures/voice_asr_golden.json"))
                .expect("黄金向量 fixture JSON 可解析");
        assert_eq!(fixture["sample_rate"].as_u64(), Some(TARGET_RATE as u64));
        assert_eq!(
            fixture["lfr_window_size"].as_u64(),
            Some(LFR_WINDOW_SIZE as u64)
        );
        assert_eq!(
            fixture["lfr_window_shift"].as_u64(),
            Some(LFR_WINDOW_SHIFT as u64)
        );
        let read_vec = |key: &str| -> Vec<f32> {
            fixture[key]
                .as_array()
                .unwrap_or_else(|| panic!("fixture 缺 {key}"))
                .iter()
                .map(|v| v.as_f64().expect("数值") as f32)
                .collect()
        };
        let neg_mean = read_vec("neg_mean");
        let inv_stddev = read_vec("inv_stddev");
        assert_eq!(neg_mean.len(), LFR_DIM);
        assert_eq!(inv_stddev.len(), LFR_DIM);

        let cases = fixture["cases"].as_array().expect("cases");
        assert_eq!(cases.len(), 10, "黄金向量应为 10 条合成音频");
        let fft = rustfft::FftPlanner::<f32>::new().plan_fft_forward(FFT_SIZE);
        let window = hamming_window(FRAME_LENGTH);
        for case in cases {
            let name = case["name"].as_str().expect("用例 name");
            let pcm = synth_golden_pcm(case);
            let frames = extract_frames(&pcm);
            assert_eq!(
                frames.len(),
                case["frame_count"].as_u64().expect("frame_count") as usize,
                "{name} 帧数"
            );
            let fbank: Vec<f32> = frames
                .iter()
                .flat_map(|f| frame_to_fbank(f, &window, fft.as_ref()))
                .collect();
            let want_fbank: Vec<f32> = case["fbank"]
                .as_array()
                .expect("fbank")
                .iter()
                .map(|v| v.as_f64().expect("数值") as f32)
                .collect();
            assert_eq!(fbank.len(), frames.len() * MEL_BINS, "{name} fbank 形状");
            assert_feature_close(&format!("{name}/fbank"), &fbank, &want_fbank);

            let lfr = apply_lfr(&fbank, MEL_BINS, LFR_WINDOW_SIZE, LFR_WINDOW_SHIFT);
            let want_lfr: Vec<f32> = case["lfr"]
                .as_array()
                .expect("lfr")
                .iter()
                .map(|v| v.as_f64().expect("数值") as f32)
                .collect();
            assert_eq!(
                lfr.len(),
                case["lfr_frames"].as_u64().expect("lfr_frames") as usize * LFR_DIM,
                "{name} LFR 形状"
            );
            assert_feature_close(&format!("{name}/lfr"), &lfr, &want_lfr);

            let mut cmvn = lfr;
            apply_cmvn(&mut cmvn, LFR_DIM, &neg_mean, &inv_stddev);
            let want_cmvn: Vec<f32> = case["cmvn"]
                .as_array()
                .expect("cmvn")
                .iter()
                .map(|v| v.as_f64().expect("数值") as f32)
                .collect();
            assert_feature_close(&format!("{name}/cmvn"), &cmvn, &want_cmvn);
        }
    }

    /// 真模型推理冒烟（手动）：需模型已下载，可用 WMESSAGE_VOICE_MODEL_DIR 指定目录
    #[test]
    #[ignore = "真模型推理冒烟（需模型已下载，手动跑）"]
    fn real_model_pipeline_smoke() {
        let app = tauri::test::mock_app();
        let handle = app.handle().clone();
        let eng = engine(&handle)
            .expect("识别模型应已下载（可用 WMESSAGE_VOICE_MODEL_DIR 指定 voice-models 目录）");
        assert_eq!(eng.cmvn.neg_mean.len(), LFR_DIM);
        assert_eq!(eng.cmvn.inv_stddev.len(), LFR_DIM);
        assert_eq!(eng.window_size, LFR_WINDOW_SIZE);
        assert_eq!(eng.window_shift, LFR_WINDOW_SHIFT);
        assert!(
            eng.tokens.len() > 1000,
            "词表规模异常：{}",
            eng.tokens.len()
        );
        let pcm: Vec<i16> = (0..TARGET_RATE as usize)
            .map(|i| {
                ((i as f32 * 440.0 * std::f32::consts::TAU / TARGET_RATE as f32).sin() * 6000.0)
                    as i16
            })
            .collect();
        transcribe(&handle, &pcm).expect("合成音频不应让推理失败");
    }

    /// transcribe 必须按 SenseVoice 契约喂全四个输入并走解码函数
    /// （只传 x 的真模型推理必报 Missing Input: text_norm）
    #[test]
    fn transcribe_uses_engine_and_full_inputs() {
        let src = include_str!("asr.rs");
        let body = src
            .split("pub(crate) fn transcribe")
            .nth(1)
            .and_then(|s| s.split("\n// ──").next())
            .expect("transcribe 必须存在");
        for needle in [
            "engine(app)",
            "frame_to_fbank",
            "decode_sense_voice",
            "\"x_length\"",
            "\"language\"",
            "\"text_norm\"",
        ] {
            assert!(body.contains(needle), "transcribe 必须包含 {needle}");
        }
    }
}
