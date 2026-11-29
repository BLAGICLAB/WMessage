//! 读侧失败原因登记处（每台服务器一个共享槽）。
//!
//! 读侧（行长闸）把「响应超单行上限已被截断」这类**具体原因**写进槽里，
//! 命令层在断连时取走它当主文案——rmcp 只把失败折成 `TransportClosed`，
//! 不带原因（实测：模型只看到「MCP 服务器连接已断开」，分不清「返回体
//! 太大，请缩小」与「服务器挂了」；后者会让模型重试一个必然再失败的调用）。
//!
//! 槽的生命周期跟着连接走：新连接建立即清空（上一条连接留下的原因不该被
//! 下一次无关的断连背锅）；取出即清空（原因只对紧接着的那次断连有效）。

use std::collections::HashMap;
use std::sync::Mutex;

use super::super::stdio_transport::{new_read_error_slot, ReadErrorSlot};

/// 各服务器的读侧失败原因槽（连接级共享：读侧写、命令层读）。
#[derive(Default)]
pub(super) struct ReadErrorRegistry {
    slots: Mutex<HashMap<String, ReadErrorSlot>>,
}

impl ReadErrorRegistry {
    /// 取某台服务器的槽（不存在则建一个）。
    pub(super) fn slot(&self, id: &str) -> ReadErrorSlot {
        self.slots
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entry(id.to_string())
            .or_insert_with(new_read_error_slot)
            .clone()
    }

    /// 取走某台服务器的原因（取出即清空）。
    pub(super) fn take(&self, id: &str) -> Option<String> {
        let slot = self
            .slots
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(id)
            .cloned()?;
        let mut guard = slot.lock().unwrap_or_else(|e| e.into_inner());
        guard.take()
    }

    /// 清掉某台服务器的原因（新连接建立时调）。
    pub(super) fn clear(&self, id: &str) {
        let slot = self
            .slots
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(id)
            .cloned();
        if let Some(slot) = slot {
            let mut guard = slot.lock().unwrap_or_else(|e| e.into_inner());
            *guard = None;
        }
    }
}

/// 断连文案（纯函数，便于单测）：有读侧具体原因就用它当主文案——
/// 「返回体太大，请缩小」比「连接已断开」可行动得多（模型据此改返回体，
/// 而不是重试一个必然再失败的调用）。没有原因才退回通用文案。
pub(super) fn transport_closed_message(reason: Option<String>) -> String {
    match reason {
        Some(r) => format!("MCP 调用失败：{r}（已标记，下次调用自动重连）"),
        None => "MCP 服务器连接已断开（已标记，下次调用自动重连）".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bot::mcp::stdio_transport::READ_ERROR_TRUNCATED_MESSAGE;

    /// 断连文案：读侧给了具体原因就用它当主文案（可行动），没有才退回
    /// 通用文案。rmcp 只折成 TransportClosed 不带原因——不接住这个原因，
    /// 模型看到的就只是「连接已断开」，分不清「返回体太大」与「服务器挂了」。
    #[test]
    fn transport_closed_message_prefers_the_read_side_reason() {
        let with_reason = transport_closed_message(Some(READ_ERROR_TRUNCATED_MESSAGE.to_string()));
        assert!(
            with_reason.contains("超过单行上限"),
            "有读侧原因时必须出现在文案里：{with_reason}"
        );
        assert!(
            with_reason.contains("请让该工具返回更小的结果"),
            "文案要可行动（告诉模型怎么改）：{with_reason}"
        );
        let without_reason = transport_closed_message(None);
        assert!(
            without_reason.contains("连接已断开"),
            "没有原因时退回通用文案：{without_reason}"
        );
    }

    /// 原因槽的生命周期：取出即清空（原因只对紧接着的那次断连有效，
    /// 不能被后续无关断连反复引用）；clear 后（= 新连接建立）不留残因。
    #[test]
    fn reason_is_taken_once_and_cleared_on_new_connection() {
        let reg = ReadErrorRegistry::default();
        let slot = reg.slot("srv1");
        *slot.lock().unwrap_or_else(|e| e.into_inner()) = Some("原因".to_string());
        assert_eq!(reg.take("srv1").as_deref(), Some("原因"));
        assert_eq!(reg.take("srv1"), None, "原因取出即清空");

        *slot.lock().unwrap_or_else(|e| e.into_inner()) = Some("旧原因".to_string());
        reg.clear("srv1");
        assert_eq!(reg.take("srv1"), None, "新连接建立即清空旧原因");
    }
}
