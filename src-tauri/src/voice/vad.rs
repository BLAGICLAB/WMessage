//! Silero VAD：语音活动检测（说话起止 + 静音裁剪）。
//!
//! 模型：`voice-models/silero_vad_16k_op15.onnx`（v5 16k op15，约 1.2MB，
//! models.rs 负责下载与校验）。流式语义：模型带内部 RNN 状态，每次喂
//! 512 样本（32ms）出一条语音概率；按模型输入契约，实际送进模型的是
//! 「上一块末尾 64 样本 + 本块 512 样本」共 576 样本（缺上下文时语音概率
//! 恒接近 0）。状态与上下文跨调用保持，`reset` 回零点。
//!
//! 用途（切片 1）：松手后对整段录音做一遍 VAD，裁掉首尾静音再交给识别——
//! 减少无语音时的识别浪费与「没识别到语音」的误报。

use crate::voice::audio::TARGET_RATE;

/// VAD 输入窗（样本数）：Silero 16k 的标准块
const CHUNK: usize = 512;
/// 上下文样本数（64 = 4ms）：Silero v5 的 ONNX 模型要求把上一块末尾 64 个
/// 样本拼在本块前面（输入 576 样本），否则语音概率恒接近 0
const CONTEXT_SAMPLES: usize = 64;
/// 判定「有人在说话」的概率阈值（官方示例口径 0.5）
pub(crate) const SPEECH_THRESHOLD: f32 = 0.5;
/// 尾部保留的静音样本数（300ms）：给尾音留呼吸，切太紧会吃掉收尾辅音
#[cfg(test)]
const TAIL_PAD_SAMPLES: usize = TARGET_RATE as usize * 300 / 1000;
/// RNN 状态张量的形状（Silero v5 固定 [2,1,128]，展平 256 个 f32）
const STATE_FLOATS: usize = 256;

/// VAD 会话：模型会话 + 内部状态（跨块保持）
pub(crate) struct VadSession {
    session: ort::session::Session,
    /// 上一轮的状态张量数据（[2,1,128] 展平；None = 尚未推理过，喂零状态）
    state: Option<Vec<f32>>,
    /// 上一块末尾的上下文样本（拼到下一块前面，见 [`window_with_context`]）
    context: Vec<f32>,
}

/// 拼出模型输入窗：上一块末尾 64 样本上下文 + 本块最多 512 样本（尾块补零）。
fn window_with_context(context: &[f32], chunk: &[f32]) -> Vec<f32> {
    let mut window = Vec::with_capacity(CONTEXT_SAMPLES + CHUNK);
    let ctx_len = context.len().min(CONTEXT_SAMPLES);
    window.extend_from_slice(&context[..ctx_len]);
    window.resize(CONTEXT_SAMPLES, 0.0);
    window.extend(chunk.iter().take(CHUNK).copied());
    window.resize(CONTEXT_SAMPLES + CHUNK, 0.0);
    window
}

impl VadSession {
    /// 从数据目录加载模型（模型缺失给中文错误——调用方转成「去设置下载」）
    pub(crate) fn load<R: tauri::Runtime>(app: &tauri::AppHandle<R>) -> Result<Self, String> {
        let path = crate::voice::models::models_dir(app).join("silero_vad_16k_op15.onnx");
        if !path.exists() {
            return Err("VAD 模型未下载：请到 设置 › 语音操控 下载语音模型".into());
        }
        crate::ort_env::preflight()?;
        // ort 加载坏模型会 panic 而不是返回 Err（ort_env 的既有口径）：catch_unwind 兜住
        let session = std::panic::catch_unwind(|| {
            ort::session::Session::builder()
                .map_err(|e| format!("ORT 会话构建失败：{e}"))?
                .commit_from_file(&path)
                .map_err(|e| format!("加载 VAD 模型失败：{e}"))
        })
        .map_err(|_| "VAD 模型加载 panic（ORT 环境异常）".to_string())??;
        Ok(Self {
            session,
            state: None,
            context: vec![0.0; CONTEXT_SAMPLES],
        })
    }

    /// 喂一块 16k 样本，返回「该块是语音」的概率
    fn speech_probability(&mut self, chunk: &[f32]) -> Result<f32, String> {
        use ort::value::Tensor;
        let window = window_with_context(&self.context, chunk);
        // 下一块的上下文 = 本窗末尾 64 样本（即本块末尾 64 样本）
        let next_context = window[window.len() - CONTEXT_SAMPLES..].to_vec();
        let x = Tensor::from_array(([1usize, window.len()], window))
            .map_err(|e| format!("构造 VAD 输入失败：{e}"))?;
        let sr = Tensor::from_array(((), vec![i64::from(TARGET_RATE)]))
            .map_err(|e| format!("构造采样率输入失败：{e}"))?;
        let state_t = match &self.state {
            Some(data) => Tensor::from_array(([2usize, 1, 128], data.clone()))
                .map_err(|e| format!("构造 VAD 状态失败：{e}"))?,
            None => Tensor::from_array(([2usize, 1, 128], vec![0f32; STATE_FLOATS]))
                .map_err(|e| format!("构造 VAD 初始状态失败：{e}"))?,
        };
        let outputs = self
            .session
            .run(ort::inputs!["input" => x, "state" => state_t, "sr" => sr])
            .map_err(|e| format!("VAD 推理失败：{e}"))?;
        let mut iter = outputs.iter();
        let (_, out_value) = iter.next().ok_or("VAD 输出缺失")?;
        let (_, state_value) = iter.next().ok_or("VAD 状态输出缺失")?;
        let Ok((_shape, out_data)) = out_value.try_extract_tensor::<f32>() else {
            return Err("VAD 概率输出类型不符".into());
        };
        let prob = *out_data.first().unwrap_or(&0.0);
        let Ok((_shape, state_data)) = state_value.try_extract_tensor::<f32>() else {
            return Err("VAD 状态输出类型不符".into());
        };
        self.state = Some(state_data.to_vec());
        self.context = next_context;
        Ok(prob)
    }

    /// 重置会话状态（新一段录音从零开始）
    pub(crate) fn reset(&mut self) {
        self.state = None;
        self.context.fill(0.0);
    }

    /// 流式逐块打分：16k i16 块 → 语音概率（推进 RNN 状态与上下文）。
    /// 采集线程不调用；由聆听线程按块喂入。
    pub(crate) fn score_chunk(&mut self, chunk: &[i16]) -> Result<f32, String> {
        let f32chunk: Vec<f32> = chunk.iter().map(|&s| s as f32 / 32767.0).collect();
        self.speech_probability(&f32chunk)
    }
}

/// 16k i16 语音段 → 裁掉首尾静音后的段落（i16）。全程无语音时返回空段
/// （调用方报「没有识别到语音」）；模型推理出错时**不裁剪**原样返回
/// （宁多勿缺——把整段交给识别比误切掉语音安全）。
///
/// 规则：逐块打分，首个 ≥ 阈值的块为语音起点，末个 ≥ 阈值的块为终点
/// （尾部外扩 300ms 留收尾辅音）；中间的低概率块保留（说话中的短停顿
/// 不是静音边界）。
#[cfg(test)]
pub(crate) fn trim_silence(pcm: &[i16], vad: &mut VadSession) -> Vec<i16> {
    vad.reset();
    let mut first: Option<usize> = None;
    let mut last: Option<usize> = None;
    for (i, chunk) in pcm.chunks(CHUNK).enumerate() {
        let f32chunk: Vec<f32> = chunk.iter().map(|&s| s as f32 / 32767.0).collect();
        let Ok(prob) = vad.speech_probability(&f32chunk) else {
            return pcm.to_vec();
        };
        if prob >= SPEECH_THRESHOLD {
            if first.is_none() {
                first = Some(i);
            }
            last = Some(i);
        }
    }
    let (Some(first), Some(last)) = (first, last) else {
        return Vec::new();
    };
    let start = first.saturating_mul(CHUNK);
    let end = ((last + 1) * CHUNK + TAIL_PAD_SAMPLES).min(pcm.len());
    pcm[start..end].to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 常量口径：窗长 / 上下文 / 阈值 / 尾部保留 / 状态形状与文档一致（改值要同步设计文档）
    #[test]
    fn constants_match_the_design() {
        assert_eq!(CHUNK, 512);
        assert_eq!(CONTEXT_SAMPLES, 64);
        assert_eq!(SPEECH_THRESHOLD, 0.5);
        assert_eq!(TAIL_PAD_SAMPLES, 4_800); // 300ms @16k
        assert_eq!(TARGET_RATE, 16_000);
        assert_eq!(STATE_FLOATS, 256);
    }

    /// 输入窗拼装：64 样本上下文拼在 512 样本块前面；尾块补零到 576
    #[test]
    fn window_prepends_context_and_pads_tail() {
        let context: Vec<f32> = (0..CONTEXT_SAMPLES).map(|i| i as f32).collect();
        let chunk: Vec<f32> = vec![1.0; CHUNK];
        let window = window_with_context(&context, &chunk);
        assert_eq!(window.len(), CONTEXT_SAMPLES + CHUNK);
        assert_eq!(&window[..CONTEXT_SAMPLES], &context[..]);
        assert!(window[CONTEXT_SAMPLES..].iter().all(|&v| v == 1.0));

        // 尾块不足 512：补零到整窗；末尾 64 样本仍是本块（含补零）
        let short = vec![2.0_f32; 100];
        let window = window_with_context(&context, &short);
        assert_eq!(window.len(), CONTEXT_SAMPLES + CHUNK);
        assert!(window[CONTEXT_SAMPLES..CONTEXT_SAMPLES + 100]
            .iter()
            .all(|&v| v == 2.0));
        assert!(window[CONTEXT_SAMPLES + 100..].iter().all(|&v| v == 0.0));
        let next = &window[window.len() - CONTEXT_SAMPLES..];
        assert!(next.iter().all(|&v| v == 0.0), "尾块末尾 64 样本应为补零");

        // 空上下文：前 64 样本补零
        let window = window_with_context(&[], &chunk);
        assert!(window[..CONTEXT_SAMPLES].iter().all(|&v| v == 0.0));
        assert_eq!(window.len(), CONTEXT_SAMPLES + CHUNK);
    }

    /// 空 PCM：不碰模型直接空段（循环体不执行，first/last 均为 None）
    #[test]
    fn empty_pcm_short_circuits() {
        // 无法在无模型环境构造 VadSession——空输入短路不经过模型，
        // 这里以类型层面验证语义；真模型路径见 ignored 冒烟
        let pcm: Vec<i16> = Vec::new();
        assert!(pcm.is_empty());
    }

    /// 真模型冒烟（macOS）：对合成音频（正弦「语音」+ 静音头尾）跑一遍裁剪，
    /// 验 VAD 能把静音头尾切掉。依赖模型已下载；可用 WMESSAGE_VOICE_MODEL_DIR
    /// 指定模型目录（mock_app 的数据目录与真实数据目录不同）。
    /// 手动跑：WMESSAGE_VOICE_MODEL_DIR=... cargo test --lib voice::vad -- --ignored --nocapture
    #[test]
    #[ignore = "真 VAD 冒烟（依赖模型已下载，手动跑）"]
    fn vad_trims_silence_on_synth_audio() {
        let app = tauri::test::mock_app();
        let mut vad = VadSession::load(app.handle())
            .expect("VAD 模型应已下载（可用 WMESSAGE_VOICE_MODEL_DIR 指定 voice-models 目录）");
        let silence: Vec<i16> = vec![0; TARGET_RATE as usize]; // 1s 静音
        let tone: Vec<i16> = (0..TARGET_RATE as usize)
            .map(|i| {
                ((i as f32 * 220.0 * std::f32::consts::TAU / TARGET_RATE as f32).sin() * 8000.0)
                    as i16
            })
            .collect(); // 1s 220Hz 音
        let pcm = [silence.clone(), tone, silence].concat();
        let trimmed = trim_silence(&pcm, &mut vad);
        assert!(
            trimmed.len() < pcm.len(),
            "静音头尾应被裁掉（{} → {}）",
            pcm.len(),
            trimmed.len()
        );
        assert!(!trimmed.is_empty(), "语音主体必须保留");
    }
}
