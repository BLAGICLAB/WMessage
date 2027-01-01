//! Silero VAD：流式语音活动检测（说话起止逐块打分）。
//!
//! 模型：`voice-models/silero_vad_16k_op15.onnx`（v5 16k op15，约 1.2MB，
//! models.rs 负责下载与校验）。流式语义：模型带内部 RNN 状态，每次喂
//! 512 样本（32ms）出一条语音概率；按模型输入契约，实际送进模型的是
//! 「上一块末尾 64 样本 + 本块 512 样本」共 576 样本（缺上下文时语音概率
//! 恒接近 0）。状态与上下文跨调用保持，`reset` 回零点。
//!
//! 分段（预录 / 起点 / 断句 / 尾音）由 `listen.rs` 消费逐块概率完成。

use crate::voice::audio::{FRAME_SAMPLES as CHUNK, TARGET_RATE};

/// 上下文样本数（64 = 4ms）：Silero v5 的 ONNX 模型要求把上一块末尾 64 个
/// 样本拼在本块前面（输入 576 样本），否则语音概率恒接近 0
const CONTEXT_SAMPLES: usize = 64;
/// 判定「有人在说话」的概率阈值（官方示例口径 0.5）
pub(crate) const SPEECH_THRESHOLD: f32 = 0.5;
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

#[cfg(test)]
mod tests {
    use super::*;

    /// 常量口径：窗长 / 上下文 / 阈值 / 尾部保留 / 状态形状与文档一致（改值要同步设计文档）
    #[test]
    fn constants_match_the_design() {
        assert_eq!(CHUNK, 512);
        assert_eq!(CONTEXT_SAMPLES, 64);
        assert_eq!(SPEECH_THRESHOLD, 0.5);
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
}
