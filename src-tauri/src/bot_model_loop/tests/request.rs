//! 模型循环单元测试（request 桶）：发送段失败的分层文案。

use crate::bot::ApiProvider;
use crate::bot_model_loop::request::{apply_request_auth, send_failure_user_text, SendFail};

fn auth_request(provider: ApiProvider, api_key: &str) -> reqwest::Request {
    apply_request_auth(
        reqwest::Client::new().post("https://example.test/v1/messages"),
        provider,
        api_key,
    )
    .build()
    .expect("请求应可构造")
}

/// 空 key = 免鉴权厂商：两协议都完全不带鉴权头，空白也算空（严格网关
/// 收到 `Bearer ` 空值头会直接 400）。
#[test]
fn empty_api_key_sends_no_auth_headers_for_either_provider() {
    for provider in [ApiProvider::Openai, ApiProvider::Anthropic] {
        for key in ["", "   "] {
            let req = auth_request(provider, key);
            let h = req.headers();
            assert!(
                h.get("authorization").is_none(),
                "{provider:?} 不应带 Bearer"
            );
            assert!(
                h.get("x-api-key").is_none(),
                "{provider:?} 不应带 x-api-key"
            );
            assert!(
                h.get("anthropic-version").is_none(),
                "{provider:?} 不应带 anthropic-version"
            );
        }
    }
}

/// 非空 key：OpenAI 只挂 Bearer（不带 Anthropic 头），Anthropic 挂
/// x-api-key + anthropic-version（不带 Bearer），值取 trim 后结果。
#[test]
fn non_empty_api_key_applies_provider_specific_auth_headers() {
    let openai = auth_request(ApiProvider::Openai, "  sk-openai  ");
    assert_eq!(
        openai
            .headers()
            .get("authorization")
            .and_then(|v| v.to_str().ok()),
        Some("Bearer sk-openai")
    );
    assert!(openai.headers().get("x-api-key").is_none());
    assert!(openai.headers().get("anthropic-version").is_none());

    let anthropic = auth_request(ApiProvider::Anthropic, "  sk-ant  ");
    assert_eq!(
        anthropic
            .headers()
            .get("x-api-key")
            .and_then(|v| v.to_str().ok()),
        Some("sk-ant")
    );
    assert_eq!(
        anthropic
            .headers()
            .get("anthropic-version")
            .and_then(|v| v.to_str().ok()),
        Some(crate::bot_anthropic::ANTHROPIC_VERSION)
    );
    assert!(anthropic.headers().get("authorization").is_none());
}

/// 发送段用户文案：成因短语 + 重试指引，原始 reqwest 串不出现（读侧同口径）。
#[test]
fn send_failure_user_text_is_layered_with_retry_guidance() {
    let t = send_failure_user_text("连接失败");
    assert!(t.contains("网络连接中断（连接失败）"));
    assert!(t.contains("「重试」"));
    assert!(!t.contains("error sending request"));
    assert!(!t.contains("reqwest"));
}

/// 响应头超时分支：用户文案走同一分层句式；审计 raw 保留旧判据串
/// （日志对账口径不变——超时秒数只在 raw 里）。
#[test]
fn send_fail_header_timeout_splits_user_text_and_raw() {
    let f = SendFail::header_timeout(60);
    assert!(f.user_text.contains("网络连接中断（响应头 60s 无响应）"));
    assert!(f.user_text.contains("「重试」"));
    assert_eq!(f.raw, "响应头超时（60s 无响应，判定服务端挂起）");
}
