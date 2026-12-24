//! 语音识别（ASR）的接缝：切片 1 只定义接口与就绪判定，识别 DSP
//! （fbank 特征 → LFR → CMVN → ONNX 推理 → CTC 解码）在切片 2 落地。
//!
//! 模型与词表已随 models.rs 就位（sensevoice/model.int8.onnx + tokens.txt，
//! 均有实测哈希）；切片 2 的对拍夹具也齐：sherpa-onnx 同仓的测试音频可经
//! GitHub 取到，识别结果以它为参考实现。
//!
//! 就绪判定与下载按钮的接线（models::status）现在就生效；`transcribe` 在
//! DSP 落地前恒返回未就绪错误——VoiceManager 把它转成 vc-error 事件
//! （文案指向设置下载，不静默、不假装识别成功）。

/// 识别一段 16k 单声道 PCM（已过 VAD 静音裁剪），返回文本。
///
/// 切片 2 前恒返回 Err——错误文案是面向用户的行动指引（设置页下载），
/// VoiceManager 原样上抛进 vc-error 事件。
pub(crate) fn transcribe(_pcm: &[i16]) -> Result<String, String> {
    Err(
        "语音识别引擎尚未就绪（切片 2 实现中）：模型已可下载，请到 设置 › 语音操控 下载并等待后续版本"
            .into(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 切片 1 的诚实语义：seam 未实现时必须显式报「未就绪」而不是空串成功
    /// ——静默成功会让胶囊把「没识别到」误报成「识别完成」
    #[test]
    fn transcribe_must_fail_loudly_before_slice_2() {
        let r = transcribe(&[0i16; 512]);
        let msg = r.expect_err("DSP 未落地前必须返回 Err");
        assert!(
            msg.contains("设置 › 语音操控"),
            "错误文案必须给行动指引，收到：{msg}"
        );
    }
}
