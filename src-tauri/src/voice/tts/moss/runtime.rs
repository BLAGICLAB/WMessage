//! MOSS-TTS-Nano-100M-ONNX 推理链（Rust + ort）。
//!
//! 只走官方最小推理路径，四个 ONNX 会话：
//! `moss_tts_prefill`（整段请求预填充）→ `moss_tts_local_fixed_sampled_frame`
//! （每帧 16 个音频码 + 是否继续）→ `moss_tts_decode_step`（KV-cache 自回归）→
//! `moss_audio_tokenizer_decode_full`（整段音频解码，48kHz 立体声 f32）。
//! 文本用内置 `tokenizer.json`（由官方 SentencePiece 词表转换，Apache-2.0）
//! 编码；请求行交替填充文本 token 行与参考音色音频码行，模板取自官方清单；
//! 内置音色从清单的 18 个参考音色中选择（默认 `Junhao`）。长句按 75 token
//! 分块（与官方默认一致），
//! 每块独立生成后拼接（块间 0.24s 静音）。生成每帧检查取消标志与 RTF 预算，
//! 超预算返回 [`SynthError::TooSlow`] 交给上层回退系统引擎。

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ort::session::builder::GraphOptimizationLevel;
use ort::session::Session;
use ort::value::{DynValue, Tensor};
use serde::{Deserialize, Serialize};
use tokenizers::Tokenizer;

use super::model::{
    CODEC_DECODE_FULL_FILE, CODEC_DIR, DECODE_STEP_FILE, FIXED_FRAME_FILE, MANIFEST_FILE,
    PREFILL_FILE, TTS_DIR,
};

pub(super) const SAMPLE_RATE: u32 = 48_000;
pub(super) const CHANNELS: usize = 2;

const N_VQ: usize = 16;
const ROW_WIDTH: usize = N_VQ + 1;
const HIDDEN_SIZE: usize = 768;
const GLOBAL_LAYERS: usize = 12;
const CODEBOOK_SIZE: usize = 1024;
const VOCAB_SIZE: usize = 16_384;
const AUDIO_PAD: i32 = 1024;
const AUDIO_START: i32 = 6;
const AUDIO_END: i32 = 7;
const AUDIO_USER_SLOT: i32 = 8;
const AUDIO_ASSISTANT_SLOT: i32 = 9;
const MAX_NEW_FRAMES: usize = 375;
const MAX_TEXT_TOKENS_PER_CHUNK: usize = 75;
/// 每帧 80ms 音频（3840 样本 @48kHz 立体声）
const FRAME_SECONDS: f64 = 0.08;
/// 块间停顿 0.24s（立体声采样帧数）
const CHUNK_PAUSE_FRAMES: usize = 11_520;
/// 自回归速度红线：超过「已生成音频时长 × 倍率 + 宽限」判定为合成跟不上
const RTF_LIMIT: f64 = 1.15;
const RTF_GRACE_SECONDS: f64 = 0.5;
const MIN_RTF_CHECK_FRAMES: usize = 8;

pub(super) const DEFAULT_VOICE: &str = "Junhao";

/// 自然音色档内置参考音色（来自模型清单 `builtin_voices`，模型文件按 sha256 锁定）
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct NaturalVoiceInfo {
    pub(crate) id: &'static str,
    pub(crate) group: &'static str,
    pub(crate) description: &'static str,
}

/// 与 `browser_poc_manifest.json` 的 `builtin_voices` 一致（顺序：中文、英文、日文）
const BUILTIN_VOICES: [(&str, &str, &str); 18] = [
    ("Junhao", "中文男声", "欢迎关注模思智能"),
    ("Zhiming", "中文男声", "京味胡同闲聊"),
    ("Weiguo", "中文男声", "说书"),
    ("Xiaoyu", "中文女声", "明星"),
    ("Yuewen", "中文女声", "机车"),
    ("Lingyu", "中文女声", "深夜电台"),
    ("Trump", "英文男声", "Trump"),
    ("Ava", "英文女声", "The Bitter Lesson"),
    ("Bella", "英文女声", "A Gentle Reminder"),
    ("Adam", "英文男声", "English News"),
    ("Nathan", "英文男声", "The Quiet Motion of the World"),
    ("Soyo", "日文女声", "Soyo"),
    ("Saki", "日文女声", "Saki"),
    ("Mortis", "日文女声", "Mortis"),
    ("Umiri", "日文女声", "Umiri"),
    ("Mei", "日文女声", "Togawa"),
    ("Anon", "日文女声", "Anon"),
    ("Arisa", "日文女声", "Arisa"),
];

pub(super) fn builtin_voices() -> Vec<NaturalVoiceInfo> {
    BUILTIN_VOICES
        .iter()
        .map(|&(id, group, description)| NaturalVoiceInfo {
            id,
            group,
            description,
        })
        .collect()
}

pub(super) fn is_builtin_voice(id: &str) -> bool {
    BUILTIN_VOICES.iter().any(|&(voice, _, _)| voice == id)
}

const TOKENIZER_JSON: &[u8] = include_bytes!("tokenizer.json");

const PAST_INPUT_NAMES: [&str; GLOBAL_LAYERS * 2] = [
    "past_key_0",
    "past_value_0",
    "past_key_1",
    "past_value_1",
    "past_key_2",
    "past_value_2",
    "past_key_3",
    "past_value_3",
    "past_key_4",
    "past_value_4",
    "past_key_5",
    "past_value_5",
    "past_key_6",
    "past_value_6",
    "past_key_7",
    "past_value_7",
    "past_key_8",
    "past_value_8",
    "past_key_9",
    "past_value_9",
    "past_key_10",
    "past_value_10",
    "past_key_11",
    "past_value_11",
];

/// 合成失败分类：取消（停播/卸载，不触发回退）或失败/过慢（触发系统引擎回退）
#[derive(Debug, PartialEq, Eq)]
pub(super) enum SynthError {
    Cancelled,
    Failed(String),
    TooSlow(String),
}

#[derive(Deserialize)]
struct RawManifest {
    tts_config: RawTtsConfig,
    prompt_templates: RawPromptTemplates,
    builtin_voices: Vec<RawVoice>,
}

#[derive(Deserialize)]
struct RawTtsConfig {
    n_vq: usize,
    audio_pad_token_id: i32,
    audio_start_token_id: i32,
    audio_end_token_id: i32,
    audio_user_slot_token_id: i32,
    audio_assistant_slot_token_id: i32,
    audio_codebook_sizes: Vec<usize>,
    vocab_size: usize,
}

#[derive(Deserialize)]
struct RawPromptTemplates {
    user_prompt_prefix_token_ids: Vec<i32>,
    user_prompt_after_reference_token_ids: Vec<i32>,
    assistant_prompt_prefix_token_ids: Vec<i32>,
}

#[derive(Debug, Deserialize)]
struct RawVoice {
    voice: String,
    prompt_audio_codes: Vec<Vec<i32>>,
}

/// 请求行模板（文本侧）
struct PromptTemplates {
    prefix: Vec<i32>,
    after_reference: Vec<i32>,
    assistant_prefix: Vec<i32>,
}

/// 确定性 xorshift64*（无需新增随机数依赖；均匀落在 [0, 1)）
struct Rng {
    state: u64,
}

impl Rng {
    fn new(seed: u64) -> Self {
        Self {
            state: if seed == 0 {
                0x9E37_79B9_7F4A_7C15
            } else {
                seed
            },
        }
    }

    fn from_entropy() -> Self {
        use std::sync::atomic::{AtomicU64, Ordering};
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0);
        let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
        Self::new(nanos ^ seq.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xA5A5_5A5A_1234_5678)
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.state;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.state = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn uniform(&mut self) -> f32 {
        let steps = (self.next_u64() >> 40) as f32;
        let value = steps / 16_777_216.0;
        value.clamp(0.0, 0.999_999_94)
    }
}

/// 合成引擎：四个 ONNX 会话 + 分词器 + 内置音色参考码
pub(super) struct Runtime {
    model_dir: PathBuf,
    voice_id: String,
    tokenizer: Tokenizer,
    templates: PromptTemplates,
    prompt_codes: Vec<Vec<i32>>,
    prefill: Session,
    decode: Session,
    sample: Session,
    codec: Session,
    rng: Rng,
}

/// 从清单内置音色中选出指定名称并校验参考码形状
fn select_voice<'a>(voices: &'a [RawVoice], requested: &str) -> Result<&'a RawVoice, String> {
    let voice = voices
        .iter()
        .find(|voice| voice.voice == requested)
        .ok_or_else(|| format!("未找到内置自然音色：{requested}"))?;
    if voice.prompt_audio_codes.is_empty() {
        return Err(format!("内置音色 {requested} 参考码为空"));
    }
    for row in &voice.prompt_audio_codes {
        if row.len() != N_VQ {
            return Err(format!(
                "内置音色 {requested} 参考码列数异常：{}",
                row.len()
            ));
        }
    }
    Ok(voice)
}

impl Runtime {
    /// 加载模型与分词器（阻塞；由合成线程调用并在 Unload 时整体释放）
    pub(super) fn load(model_dir: &Path, threads: usize, voice_id: &str) -> Result<Self, String> {
        let tts_dir = model_dir.join(TTS_DIR);
        let codec_dir = model_dir.join(CODEC_DIR);
        let manifest_path = tts_dir.join(MANIFEST_FILE);
        let manifest_text = std::fs::read_to_string(&manifest_path)
            .map_err(|e| format!("读取模型清单失败（{}）：{e}", manifest_path.display()))?;
        let raw: RawManifest =
            serde_json::from_str(&manifest_text).map_err(|e| format!("解析模型清单失败：{e}"))?;
        validate_config(&raw.tts_config)?;
        let voice = select_voice(&raw.builtin_voices, voice_id)?;
        let templates = PromptTemplates {
            prefix: raw.prompt_templates.user_prompt_prefix_token_ids,
            after_reference: raw.prompt_templates.user_prompt_after_reference_token_ids,
            assistant_prefix: raw.prompt_templates.assistant_prompt_prefix_token_ids,
        };
        let tokenizer = Tokenizer::from_bytes(TOKENIZER_JSON)
            .map_err(|e| format!("内置分词器加载失败：{e}"))?;
        let prefill_path = tts_dir.join(PREFILL_FILE);
        let decode_path = tts_dir.join(DECODE_STEP_FILE);
        let sample_path = tts_dir.join(FIXED_FRAME_FILE);
        let codec_path = codec_dir.join(CODEC_DECODE_FULL_FILE);
        let prefill = load_session(&prefill_path, threads)?;
        let decode = load_session(&decode_path, threads)?;
        let sample = load_session(&sample_path, threads)?;
        let codec = load_session(&codec_path, threads)?;
        Ok(Self {
            model_dir: model_dir.to_path_buf(),
            voice_id: voice.voice.clone(),
            tokenizer,
            templates,
            prompt_codes: voice.prompt_audio_codes.clone(),
            prefill,
            decode,
            sample,
            codec,
            rng: Rng::from_entropy(),
        })
    }

    pub(super) fn model_dir(&self) -> &Path {
        &self.model_dir
    }

    pub(super) fn voice_id(&self) -> &str {
        &self.voice_id
    }

    /// 合成一句文本为 48kHz 立体声交错 f32 PCM（已限幅到 [-1, 1]）
    pub(super) fn synthesize(
        &mut self,
        text: &str,
        cancel: &dyn Fn() -> bool,
    ) -> Result<Vec<f32>, SynthError> {
        let normalized = normalize_speak_text(text);
        if normalized.is_empty() {
            return Ok(Vec::new());
        }
        let chunks = split_text_chunks(&self.tokenizer, &normalized).map_err(SynthError::Failed)?;
        let mut pcm: Vec<f32> = Vec::new();
        for (index, chunk) in chunks.iter().enumerate() {
            if cancel() {
                return Err(SynthError::Cancelled);
            }
            let chunk_text = normalize_speak_text(chunk);
            if chunk_text.is_empty() {
                continue;
            }
            let token_ids =
                encode_text(&self.tokenizer, &chunk_text).map_err(SynthError::Failed)?;
            if token_ids.is_empty() {
                continue;
            }
            let rows = build_request_rows(&self.templates, &self.prompt_codes, &token_ids);
            let frames = self.generate_frames(rows, cancel)?;
            if frames.is_empty() {
                continue;
            }
            let chunk_pcm = self.decode_frames(&frames)?;
            pcm.extend_from_slice(&chunk_pcm);
            if index + 1 < chunks.len() {
                pcm.extend(std::iter::repeat_n(0.0, CHUNK_PAUSE_FRAMES * CHANNELS));
            }
        }
        Ok(pcm)
    }

    fn generate_frames(
        &mut self,
        rows: RequestRows,
        cancel: &dyn Fn() -> bool,
    ) -> Result<Vec<Vec<i32>>, SynthError> {
        let seq = rows.seq;
        let attention = vec![1i32; seq];
        let prefill_feeds: Vec<(&str, DynValue)> = {
            let ids = Tensor::from_array((vec![1usize, seq, ROW_WIDTH], rows.ids))
                .map_err(|e| SynthError::Failed(format!("构造预填充输入失败：{e}")))?;
            let mask = Tensor::from_array((vec![1usize, seq], attention))
                .map_err(|e| SynthError::Failed(format!("构造注意力掩码失败：{e}")))?;
            vec![("input_ids", ids.into()), ("attention_mask", mask.into())]
        };
        let (mut hidden, mut past) = {
            let outputs = self
                .prefill
                .run(prefill_feeds)
                .map_err(|e| SynthError::Failed(format!("预填充推理失败：{e}")))?;
            let mut iter = outputs.into_iter();
            let (name, hidden_value) = iter
                .next()
                .ok_or_else(|| SynthError::Failed("预填充没有输出".to_string()))?;
            if name != "global_hidden" {
                return Err(SynthError::Failed(format!("预填充输出顺序异常：{name}")));
            }
            let hidden = extract_last_hidden(&hidden_value)?;
            let mut past = Vec::with_capacity(GLOBAL_LAYERS * 2);
            for _ in 0..GLOBAL_LAYERS * 2 {
                let Some((_, value)) = iter.next() else {
                    return Err(SynthError::Failed("预填充 KV 输出不足".to_string()));
                };
                past.push(value);
            }
            if iter.next().is_some() {
                return Err(SynthError::Failed("预填充 KV 输出过多".to_string()));
            }
            (hidden, past)
        };

        let mut seen = vec![false; N_VQ * CODEBOOK_SIZE];
        let mut frames: Vec<Vec<i32>> = Vec::new();
        let started = Instant::now();

        for past_valid in (seq as i32..).take(MAX_NEW_FRAMES) {
            if cancel() {
                return Err(SynthError::Cancelled);
            }
            let mask_vec: Vec<i32> = seen.iter().map(|&hit| i32::from(hit)).collect();
            let assistant_u = self.rng.uniform();
            let audio_u: Vec<f32> = (0..N_VQ).map(|_| self.rng.uniform()).collect();
            let sample_feeds: Vec<(&str, DynValue)> = {
                let hidden_t = Tensor::from_array((vec![1usize, HIDDEN_SIZE], hidden.clone()))
                    .map_err(|e| SynthError::Failed(format!("构造采样输入失败：{e}")))?;
                let mask_t = Tensor::from_array((vec![1usize, N_VQ, CODEBOOK_SIZE], mask_vec))
                    .map_err(|e| SynthError::Failed(format!("构造重复掩码失败：{e}")))?;
                let assistant_t = Tensor::from_array((vec![1usize], vec![assistant_u]))
                    .map_err(|e| SynthError::Failed(format!("构造采样随机数失败：{e}")))?;
                let audio_t = Tensor::from_array((vec![1usize, N_VQ], audio_u))
                    .map_err(|e| SynthError::Failed(format!("构造采样随机数失败：{e}")))?;
                vec![
                    ("global_hidden", hidden_t.into()),
                    ("repetition_seen_mask", mask_t.into()),
                    ("assistant_random_u", assistant_t.into()),
                    ("audio_random_u", audio_t.into()),
                ]
            };
            let (should_continue, frame) = {
                let outputs = self
                    .sample
                    .run(sample_feeds)
                    .map_err(|e| SynthError::Failed(format!("帧采样推理失败：{e}")))?;
                let mut iter = outputs.into_iter();
                let (first_name, cont_value) = iter
                    .next()
                    .ok_or_else(|| SynthError::Failed("帧采样没有输出".to_string()))?;
                if first_name != "should_continue" {
                    return Err(SynthError::Failed(format!(
                        "帧采样输出顺序异常：{first_name}"
                    )));
                }
                let (cont_shape, cont_data) = cont_value
                    .try_extract_tensor::<i32>()
                    .map_err(|e| SynthError::Failed(format!("读取继续标志失败：{e}")))?;
                if cont_shape.num_elements() != 1 || cont_data.is_empty() {
                    return Err(SynthError::Failed("继续标志形状异常".to_string()));
                }
                let should_continue = cont_data[0] != 0;
                let (frame_name, frame_value) = iter
                    .next()
                    .ok_or_else(|| SynthError::Failed("帧采样缺少音频码".to_string()))?;
                if frame_name != "frame_token_ids" {
                    return Err(SynthError::Failed(format!(
                        "帧采样输出顺序异常：{frame_name}"
                    )));
                }
                let (frame_shape, frame_data) = frame_value
                    .try_extract_tensor::<i32>()
                    .map_err(|e| SynthError::Failed(format!("读取音频码失败：{e}")))?;
                if frame_shape.num_elements() != N_VQ {
                    return Err(SynthError::Failed("音频码长度异常".to_string()));
                }
                (should_continue, frame_data.to_vec())
            };
            if !should_continue {
                break;
            }
            for (channel, &token) in frame.iter().enumerate() {
                if !(0..CODEBOOK_SIZE as i32).contains(&token) {
                    return Err(SynthError::Failed(format!(
                        "采样出越界音频码：channel={channel} token={token}"
                    )));
                }
                seen[channel * CODEBOOK_SIZE + token as usize] = true;
            }
            frames.push(frame.clone());

            let mut next_row = vec![AUDIO_PAD; ROW_WIDTH];
            next_row[0] = AUDIO_ASSISTANT_SLOT;
            next_row[1..].copy_from_slice(&frame);
            let decode_feeds: Vec<(&str, DynValue)> = {
                let ids = Tensor::from_array((vec![1usize, 1, ROW_WIDTH], next_row))
                    .map_err(|e| SynthError::Failed(format!("构造解码输入失败：{e}")))?;
                let lengths = Tensor::from_array((vec![1usize], vec![past_valid]))
                    .map_err(|e| SynthError::Failed(format!("构造位置输入失败：{e}")))?;
                let mut feeds: Vec<(&str, DynValue)> =
                    Vec::with_capacity(2 + PAST_INPUT_NAMES.len());
                feeds.push(("input_ids", ids.into()));
                feeds.push(("past_valid_lengths", lengths.into()));
                let mut previous = std::mem::take(&mut past).into_iter();
                for name in PAST_INPUT_NAMES {
                    let Some(value) = previous.next() else {
                        return Err(SynthError::Failed("KV 缓存数量不足".to_string()));
                    };
                    feeds.push((name, value));
                }
                if previous.next().is_some() {
                    return Err(SynthError::Failed("KV 缓存数量过多".to_string()));
                }
                feeds
            };
            let (next_hidden, next_past) = {
                let outputs = self
                    .decode
                    .run(decode_feeds)
                    .map_err(|e| SynthError::Failed(format!("解码步推理失败：{e}")))?;
                let mut iter = outputs.into_iter();
                let (name, hidden_value) = iter
                    .next()
                    .ok_or_else(|| SynthError::Failed("解码步没有输出".to_string()))?;
                if name != "global_hidden" {
                    return Err(SynthError::Failed(format!("解码步输出顺序异常：{name}")));
                }
                let next_hidden = extract_last_hidden(&hidden_value)?;
                let mut next_past = Vec::with_capacity(GLOBAL_LAYERS * 2);
                for _ in 0..GLOBAL_LAYERS * 2 {
                    let Some((_, value)) = iter.next() else {
                        return Err(SynthError::Failed("解码步 KV 输出不足".to_string()));
                    };
                    next_past.push(value);
                }
                if iter.next().is_some() {
                    return Err(SynthError::Failed("解码步 KV 输出过多".to_string()));
                }
                (next_hidden, next_past)
            };
            hidden = next_hidden;
            past = next_past;

            if budget_exceeded(started.elapsed(), frames.len()) {
                let rtf = rtf_of(started.elapsed(), frames.len());
                return Err(SynthError::TooSlow(format!(
                    "当前设备合成速度不足（约为实时的 {rtf:.2} 倍）"
                )));
            }
        }
        Ok(frames)
    }

    fn decode_frames(&mut self, frames: &[Vec<i32>]) -> Result<Vec<f32>, SynthError> {
        if frames.is_empty() {
            return Ok(Vec::new());
        }
        let frame_count = frames.len();
        let mut flat = Vec::with_capacity(frame_count * N_VQ);
        for frame in frames {
            flat.extend_from_slice(frame);
        }
        let feeds: Vec<(&str, DynValue)> = {
            let codes = Tensor::from_array((vec![1usize, frame_count, N_VQ], flat))
                .map_err(|e| SynthError::Failed(format!("构造音频码输入失败：{e}")))?;
            let lengths = Tensor::from_array((vec![1usize], vec![frame_count as i32]))
                .map_err(|e| SynthError::Failed(format!("构造音频长度输入失败：{e}")))?;
            vec![
                ("audio_codes", codes.into()),
                ("audio_code_lengths", lengths.into()),
            ]
        };
        let outputs = self
            .codec
            .run(feeds)
            .map_err(|e| SynthError::Failed(format!("音频解码失败：{e}")))?;
        let mut iter = outputs.into_iter();
        let (audio_name, audio_value) = iter
            .next()
            .ok_or_else(|| SynthError::Failed("音频解码没有输出".to_string()))?;
        let (length_name, length_value) = iter
            .next()
            .ok_or_else(|| SynthError::Failed("音频解码缺少长度输出".to_string()))?;
        if audio_name != "audio" || length_name != "audio_lengths" {
            return Err(SynthError::Failed(format!(
                "音频解码输出顺序异常：{audio_name}/{length_name}"
            )));
        }
        let (length_shape, length_data) = length_value
            .try_extract_tensor::<i32>()
            .map_err(|e| SynthError::Failed(format!("读取音频长度失败：{e}")))?;
        if length_shape.num_elements() != 1 || length_data.is_empty() {
            return Err(SynthError::Failed("音频长度形状异常".to_string()));
        }
        let (shape, data) = audio_value
            .try_extract_tensor::<f32>()
            .map_err(|e| SynthError::Failed(format!("读取音频输出失败：{e}")))?;
        if shape.len() != 3 || shape[0] != 1 || shape[1] != CHANNELS as i64 || shape[2] <= 0 {
            return Err(SynthError::Failed(format!("音频输出形状异常：{shape:?}")));
        }
        let total_samples = shape[2] as usize;
        let audio_len = (length_data[0].max(0) as usize).min(total_samples);
        if audio_len == 0 {
            return Ok(Vec::new());
        }
        if data.len() < total_samples * CHANNELS {
            return Err(SynthError::Failed("音频输出数据长度不足".to_string()));
        }
        let left = &data[..total_samples];
        let right = &data[total_samples..total_samples * CHANNELS];
        let mut pcm = Vec::with_capacity(audio_len * CHANNELS);
        for index in 0..audio_len {
            pcm.push(left[index].clamp(-1.0, 1.0));
            pcm.push(right[index].clamp(-1.0, 1.0));
        }
        Ok(pcm)
    }
}

fn validate_config(config: &RawTtsConfig) -> Result<(), String> {
    let codebook_ok = config.audio_codebook_sizes.len() == N_VQ
        && config
            .audio_codebook_sizes
            .iter()
            .all(|&size| size == CODEBOOK_SIZE);
    if config.n_vq != N_VQ
        || config.audio_pad_token_id != AUDIO_PAD
        || config.audio_start_token_id != AUDIO_START
        || config.audio_end_token_id != AUDIO_END
        || config.audio_user_slot_token_id != AUDIO_USER_SLOT
        || config.audio_assistant_slot_token_id != AUDIO_ASSISTANT_SLOT
        || config.vocab_size != VOCAB_SIZE
        || !codebook_ok
    {
        return Err("模型清单与当前推理实现版本不一致，请重新下载模型".to_string());
    }
    Ok(())
}

fn load_session(path: &Path, threads: usize) -> Result<Session, String> {
    if !path.is_file() {
        return Err(format!("模型文件缺失：{}", path.display()));
    }
    let mut builder = Session::builder()
        .map_err(|e| format!("ORT 会话构建失败：{e}"))?
        .with_optimization_level(GraphOptimizationLevel::All)
        .map_err(|e| format!("ORT 优化级别设置失败：{e}"))?
        .with_intra_threads(threads.max(1))
        .map_err(|e| format!("ORT 线程设置失败：{e}"))?
        .with_inter_threads(1)
        .map_err(|e| format!("ORT 线程设置失败：{e}"))?;
    builder
        .commit_from_file(path)
        .map_err(|e| format!("加载模型 {} 失败：{e}", path.display()))
}

fn extract_last_hidden(value: &DynValue) -> Result<Vec<f32>, SynthError> {
    let (shape, data) = value
        .try_extract_tensor::<f32>()
        .map_err(|e| SynthError::Failed(format!("读取全局隐状态失败：{e}")))?;
    if shape.len() == 2 && shape[0] == 1 && shape[1] == HIDDEN_SIZE as i64 {
        if data.len() < HIDDEN_SIZE {
            return Err(SynthError::Failed("全局隐状态数据不足".to_string()));
        }
        return Ok(data[..HIDDEN_SIZE].to_vec());
    }
    if shape.len() == 3 && shape[0] == 1 && shape[2] == HIDDEN_SIZE as i64 && shape[1] >= 1 {
        let start = (shape[1] as usize - 1) * HIDDEN_SIZE;
        if data.len() < start + HIDDEN_SIZE {
            return Err(SynthError::Failed("全局隐状态数据不足".to_string()));
        }
        return Ok(data[start..start + HIDDEN_SIZE].to_vec());
    }
    Err(SynthError::Failed(format!("全局隐状态形状异常：{shape:?}")))
}

/// 请求行：文本 token 行 `[token, pad×16]` 与参考音色码行 `[user_slot, c0..c15]`
struct RequestRows {
    ids: Vec<i32>,
    seq: usize,
}

fn push_text_rows(out: &mut Vec<i32>, tokens: &[i32]) {
    for &token in tokens {
        out.push(token);
        out.extend(std::iter::repeat_n(AUDIO_PAD, N_VQ));
    }
}

fn push_audio_rows(out: &mut Vec<i32>, codes: &[Vec<i32>]) {
    for row in codes {
        out.push(AUDIO_USER_SLOT);
        out.extend_from_slice(row);
    }
}

fn build_request_rows(
    templates: &PromptTemplates,
    prompt_codes: &[Vec<i32>],
    text_tokens: &[i32],
) -> RequestRows {
    let mut ids: Vec<i32> = Vec::new();
    let mut seq = 0usize;
    push_text_rows(&mut ids, &templates.prefix);
    seq += templates.prefix.len();
    push_text_rows(&mut ids, &[AUDIO_START]);
    seq += 1;
    push_audio_rows(&mut ids, prompt_codes);
    seq += prompt_codes.len();
    push_text_rows(&mut ids, &[AUDIO_END]);
    seq += 1;
    push_text_rows(&mut ids, &templates.after_reference);
    seq += templates.after_reference.len();
    push_text_rows(&mut ids, text_tokens);
    seq += text_tokens.len();
    push_text_rows(&mut ids, &templates.assistant_prefix);
    seq += templates.assistant_prefix.len();
    push_text_rows(&mut ids, &[AUDIO_START]);
    seq += 1;
    RequestRows { ids, seq }
}

/// 文本清洗：去零宽/控制字符、压空白、必要时补句末句号
fn normalize_speak_text(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len() + 1);
    let mut pending_space = false;
    for ch in raw.chars() {
        if matches!(ch, '\u{200b}'..='\u{200d}' | '\u{feff}') {
            continue;
        }
        if ch.is_whitespace() {
            if !out.is_empty() {
                pending_space = true;
            }
            continue;
        }
        if ch.is_control() {
            continue;
        }
        if pending_space {
            out.push(' ');
            pending_space = false;
        }
        out.push(ch);
    }
    let trimmed = out.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let mut text = trimmed.to_string();
    if let Some(index) = trailing_soft_punctuation_index(&text) {
        let len = text[index..]
            .chars()
            .next()
            .map(char::len_utf8)
            .unwrap_or(0);
        text.replace_range(index..index + len, "。");
    } else if !ends_with_punctuation(&text) {
        text.push('。');
    }
    text
}

/// 句末（忽略后引号/括号）是逗号/顿号/冒号等非终止标点时返回其字节下标；
/// 模型收到这类收尾容易拖出不结束的长静音，统一改成句号
fn trailing_soft_punctuation_index(text: &str) -> Option<usize> {
    for (index, ch) in text.char_indices().rev() {
        if is_closing_wrapper(ch) {
            continue;
        }
        return matches!(ch, '，' | ',' | '、' | '：' | ':').then_some(index);
    }
    None
}

fn ends_with_punctuation(text: &str) -> bool {
    let mut chars = text.chars().rev();
    let mut last = None;
    for ch in chars.by_ref() {
        if is_closing_wrapper(ch) {
            continue;
        }
        last = Some(ch);
        break;
    }
    match last {
        Some(ch) => is_punctuation(ch),
        None => true,
    }
}

fn is_closing_wrapper(ch: char) -> bool {
    matches!(
        ch,
        '”' | '’' | '」' | '』' | '）' | ')' | '】' | '》' | '"' | '\'' | ']' | '}'
    )
}

fn is_punctuation(ch: char) -> bool {
    matches!(
        ch,
        '。' | '，'
            | '、'
            | '；'
            | '：'
            | '？'
            | '！'
            | '…'
            | '—'
            | '–'
            | '·'
            | '.'
            | ','
            | ';'
            | ':'
            | '?'
            | '!'
            | '-'
            | '~'
    )
}

fn encode_text(tokenizer: &Tokenizer, text: &str) -> Result<Vec<i32>, String> {
    let encoding = tokenizer
        .encode(text, false)
        .map_err(|e| format!("文本分词失败：{e}"))?;
    Ok(encoding.get_ids().iter().map(|&id| id as i32).collect())
}

/// 按官方 75 token 预算切分长句：优先在标点/空白处断开，否则按字符二分
fn split_text_chunks(tokenizer: &Tokenizer, text: &str) -> Result<Vec<String>, String> {
    let mut remaining = text.trim().to_string();
    if remaining.is_empty() {
        return Ok(Vec::new());
    }
    let mut chunks = Vec::new();
    loop {
        let token_count = encode_text(tokenizer, &remaining)?.len();
        if token_count <= MAX_TEXT_TOKENS_PER_CHUNK {
            chunks.push(remaining);
            break;
        }
        let char_ends: Vec<(usize, usize, char)> = remaining
            .char_indices()
            .map(|(byte_idx, ch)| (byte_idx, byte_idx + ch.len_utf8(), ch))
            .collect();
        let mut low = 1usize;
        let mut high = char_ends.len();
        let mut best = 1usize;
        while low <= high {
            let mid = low + (high - low) / 2;
            let end = char_ends
                .get(mid.saturating_sub(1))
                .map(|&(_, end, _)| end)
                .unwrap_or(remaining.len());
            let candidate = remaining[..end].trim();
            if encode_text(tokenizer, candidate)?.len() <= MAX_TEXT_TOKENS_PER_CHUNK {
                best = mid;
                low = mid + 1;
            } else if mid <= 1 {
                break;
            } else {
                high = mid - 1;
            }
        }
        let best_end = char_ends
            .get(best.saturating_sub(1))
            .map(|&(_, end, _)| end)
            .unwrap_or(remaining.len());
        let mut cut = best_end;
        for &(_, end, ch) in char_ends[..best].iter().rev().take(16) {
            if is_punctuation(ch) || ch == ' ' || ch == '\t' {
                if end > 0 {
                    cut = end;
                }
                break;
            }
        }
        let piece = remaining[..cut].trim().to_string();
        if piece.is_empty() {
            return Err("长句切分失败：切出空片段".to_string());
        }
        chunks.push(piece);
        remaining = remaining[cut..].trim().to_string();
        if remaining.is_empty() {
            break;
        }
    }
    Ok(chunks)
}

fn budget_exceeded(elapsed: Duration, frames: usize) -> bool {
    if frames < MIN_RTF_CHECK_FRAMES {
        return false;
    }
    elapsed.as_secs_f64() > frames as f64 * FRAME_SECONDS * RTF_LIMIT + RTF_GRACE_SECONDS
}

fn rtf_of(elapsed: Duration, frames: usize) -> f64 {
    let audio_seconds = frames as f64 * FRAME_SECONDS;
    if audio_seconds <= 0.0 {
        return 0.0;
    }
    elapsed.as_secs_f64() / audio_seconds
}

#[cfg(test)]
mod tests {
    use super::*;

    fn templates() -> PromptTemplates {
        PromptTemplates {
            prefix: vec![1, 2, 3],
            after_reference: vec![4, 5],
            assistant_prefix: vec![6],
        }
    }

    fn raw_voice(name: &str, frames: usize) -> RawVoice {
        RawVoice {
            voice: name.to_string(),
            prompt_audio_codes: (0..frames).map(|_| vec![0; N_VQ]).collect(),
        }
    }

    #[test]
    fn select_voice_uses_requested_preset_and_rejects_unknown_or_bad_codes() {
        let voices = vec![raw_voice("Junhao", 2), raw_voice("Xiaoyu", 3)];
        let picked = select_voice(&voices, "Xiaoyu").expect("找到指定音色");
        assert_eq!(picked.voice, "Xiaoyu");
        assert_eq!(picked.prompt_audio_codes.len(), 3);
        assert!(select_voice(&voices, "Missing")
            .expect_err("未知音色必须拒绝")
            .contains("Missing"));

        let empty = vec![RawVoice {
            voice: "Empty".into(),
            prompt_audio_codes: Vec::new(),
        }];
        assert!(select_voice(&empty, "Empty")
            .expect_err("空参考码必须拒绝")
            .contains("为空"));
        let bad_cols = vec![RawVoice {
            voice: "Bad".into(),
            prompt_audio_codes: vec![vec![0; N_VQ - 1]],
        }];
        assert!(select_voice(&bad_cols, "Bad")
            .expect_err("列数异常必须拒绝")
            .contains("列数异常"));

        let list = builtin_voices();
        assert_eq!(list.len(), 18);
        assert_eq!(list[0].id, DEFAULT_VOICE);
        assert!(is_builtin_voice(DEFAULT_VOICE));
        assert!(is_builtin_voice("Xiaoyu"));
        assert!(!is_builtin_voice("missing"));
    }

    #[test]
    fn rng_uniform_is_bounded_and_deterministic() {
        let mut a = Rng::new(42);
        let mut b = Rng::new(42);
        let first: Vec<f32> = (0..8).map(|_| a.uniform()).collect();
        let second: Vec<f32> = (0..8).map(|_| b.uniform()).collect();
        assert_eq!(first, second);
        assert!(first.iter().all(|&v| (0.0..0.999_999_94).contains(&v)));
        assert!(first.windows(2).any(|pair| pair[0] != pair[1]));
        let mut c = Rng::new(7);
        assert_ne!(c.uniform(), first[0]);
    }

    #[test]
    fn normalize_whitespace_zero_width_and_terminal_punctuation() {
        assert_eq!(normalize_speak_text("  hello\n world  "), "hello world。");
        assert_eq!(normalize_speak_text("你好\u{200b}！"), "你好！");
        assert_eq!(normalize_speak_text("你好。"), "你好。");
        assert_eq!(normalize_speak_text("hello.”"), "hello.”");
        assert_eq!(normalize_speak_text("   "), "");
        assert_eq!(normalize_speak_text("a\tb"), "a b。");
    }

    #[test]
    fn normalize_trailing_soft_punctuation_to_terminal() {
        assert_eq!(normalize_speak_text("你好，"), "你好。");
        assert_eq!(normalize_speak_text("他说：“好，”"), "他说：“好。”");
        assert_eq!(normalize_speak_text("hello,"), "hello。");
        assert_eq!(normalize_speak_text("说明："), "说明。");
        assert_eq!(normalize_speak_text("甲、"), "甲。");
        assert_eq!(normalize_speak_text("hello.”"), "hello.”");
    }

    #[test]
    fn embedded_tokenizer_matches_official_sample_ids() {
        let tokenizer = Tokenizer::from_bytes(TOKENIZER_JSON).expect("内置分词器");
        assert_eq!(
            encode_text(&tokenizer, "你好。").expect("分词"),
            vec![3985, 10445, 10382]
        );
        assert_eq!(
            encode_text(
                &tokenizer,
                "欢迎关注模思智能、上海创智学院与复旦大学自然语言处理实验室。"
            )
            .expect("分词"),
            vec![
                8651, 2691, 11099, 10670, 7669, 10508, 4627, 11074, 11315, 6439, 10617, 10859,
                11643, 2957, 1531, 4139, 2305, 4146, 11255, 10382
            ]
        );
    }

    #[test]
    fn embedded_tokenizer_normalizes_fullwidth_punctuation() {
        let tokenizer = Tokenizer::from_bytes(TOKENIZER_JSON).expect("内置分词器");
        assert_eq!(
            encode_text(&tokenizer, "你好，这是自然音色朗读测试。").expect("分词"),
            vec![3985, 10445, 10364, 818, 1531, 10892, 10706, 11952, 11163, 7306, 10382]
        );
        assert_eq!(
            encode_text(
                &tokenizer,
                "真的吗？太好了！请稍等；马上处理：完成（1/3）。"
            )
            .expect("分词"),
            vec![
                10356, 1281, 10658, 10402, 10613, 1584, 11449, 10926, 11678, 10589, 11939, 2922,
                2305, 11492, 2808, 12907, 10385, 10465, 10386, 13325, 10382
            ]
        );
        assert_eq!(
            encode_text(&tokenizer, "2027年1月1日 08:03，温度 25℃。").expect("分词"),
            vec![
                2907, 10778, 10492, 10385, 10672, 10385, 10656, 10356, 10441, 10744, 11492, 10441,
                555, 8192, 5238, 16320, 10462, 10382
            ]
        );
    }

    #[test]
    fn request_rows_interleave_text_and_reference_audio() {
        let prompt_codes = vec![
            (0..N_VQ as i32).map(|i| 100 + i).collect::<Vec<i32>>(),
            (0..N_VQ as i32).map(|i| 200 + i).collect::<Vec<i32>>(),
        ];
        let text_tokens = vec![1000, 1001];
        let rows = build_request_rows(&templates(), &prompt_codes, &text_tokens);
        // prefix(3)+audio_start(1)=4, audio=2, suffix(1+2+2+1+1)=7 → 13 行
        assert_eq!(rows.seq, 13);
        assert_eq!(rows.ids.len(), 13 * ROW_WIDTH);
        let row =
            |index: usize| -> &[i32] { &rows.ids[index * ROW_WIDTH..(index + 1) * ROW_WIDTH] };
        assert_eq!(row(0)[0], 1);
        assert!(row(0)[1..].iter().all(|&v| v == AUDIO_PAD));
        assert_eq!(row(3)[0], AUDIO_START);
        assert_eq!(row(4)[0], AUDIO_USER_SLOT);
        assert_eq!(row(4)[1], 100);
        assert_eq!(row(4)[16], 115);
        assert_eq!(row(5)[0], AUDIO_USER_SLOT);
        assert_eq!(row(5)[1], 200);
        assert_eq!(row(6)[0], AUDIO_END);
        assert_eq!(row(7)[0], 4);
        assert_eq!(row(8)[0], 5);
        assert_eq!(row(9)[0], 1000);
        assert_eq!(row(10)[0], 1001);
        assert_eq!(row(11)[0], 6);
        assert_eq!(row(12)[0], AUDIO_START);
    }

    #[test]
    fn long_text_splits_within_token_budget_and_round_trips() {
        let tokenizer = Tokenizer::from_bytes(TOKENIZER_JSON).expect("内置分词器");
        let short = "你好。".to_string();
        assert_eq!(
            split_text_chunks(&tokenizer, &short).expect("切分"),
            vec![short.clone()]
        );
        let long = "你好，".repeat(40);
        let chunks = split_text_chunks(&tokenizer, &long).expect("切分");
        assert!(chunks.len() > 1, "超预算长句必须切分");
        let mut joined = String::new();
        for chunk in &chunks {
            assert!(!chunk.is_empty());
            let count = encode_text(&tokenizer, chunk).expect("分词").len();
            assert!(
                count <= MAX_TEXT_TOKENS_PER_CHUNK,
                "片段 token 数 {count} 超出预算"
            );
            let speak_text = normalize_speak_text(chunk);
            assert!(
                speak_text.ends_with('。'),
                "送入模型的片段必须补成完整句：{speak_text}"
            );
            joined.push_str(chunk);
        }
        assert_eq!(joined, long);
    }

    #[test]
    fn rtf_budget_triggers_only_for_sustained_slow_generation() {
        assert!(!budget_exceeded(Duration::from_millis(200), 8));
        assert!(
            !budget_exceeded(Duration::from_secs(2), 4),
            "不足最少帧数不判定"
        );
        assert!(budget_exceeded(Duration::from_secs(2), 8));
        assert!(!budget_exceeded(Duration::from_millis(4200), 60));
        assert!(budget_exceeded(Duration::from_millis(7000), 60));
        assert!((rtf_of(Duration::from_millis(800), 10) - 1.0).abs() < 1e-9);
    }

    #[test]
    #[ignore = "需要真实 MOSS 模型（WMESSAGE_MOSS_MODEL_DIR 指向模型根目录）"]
    fn real_model_synthesizes_audio() {
        let Some(root) = std::env::var_os("WMESSAGE_MOSS_MODEL_DIR") else {
            return;
        };
        let root = PathBuf::from(root);
        let manifest_path = root.join(TTS_DIR).join(MANIFEST_FILE);
        let manifest_text = std::fs::read_to_string(&manifest_path).expect("读取模型清单");
        let manifest: RawManifest = serde_json::from_str(&manifest_text).expect("解析模型清单");
        for voice in builtin_voices() {
            let found = manifest
                .builtin_voices
                .iter()
                .find(|row| row.voice == voice.id);
            assert!(
                found.is_some_and(|row| !row.prompt_audio_codes.is_empty()),
                "内置音色 {} 不在模型清单中或参考码为空",
                voice.id
            );
        }
        let started = Instant::now();
        let mut runtime = Runtime::load(&root, 4, DEFAULT_VOICE).expect("加载 MOSS 模型");
        let load = started.elapsed();
        let synth_started = Instant::now();
        let pcm = runtime
            .synthesize("你好，这是自然音色朗读测试。", &|| false)
            .expect("合成音频");
        let synth = synth_started.elapsed();
        assert!(!pcm.is_empty(), "必须产出音频");
        assert_eq!(pcm.len() % CHANNELS, 0);
        assert!(pcm.iter().all(|&sample| (-1.0..=1.0).contains(&sample)));
        let seconds = pcm.len() as f64 / CHANNELS as f64 / SAMPLE_RATE as f64;
        eprintln!(
            "moss load={load:?} synth={synth:?} audio={seconds:.2}s rtf={:.3}",
            synth.as_secs_f64() / seconds.max(0.001)
        );
        drop(runtime);
        let mut alt = Runtime::load(&root, 4, "Xiaoyu").expect("加载 Xiaoyu 音色");
        assert_eq!(alt.voice_id(), "Xiaoyu");
        let alt_pcm = alt
            .synthesize("你好，这是自然音色朗读测试。", &|| false)
            .expect("合成 Xiaoyu 音色");
        assert!(!alt_pcm.is_empty(), "切换音色后必须产出音频");
    }
}
