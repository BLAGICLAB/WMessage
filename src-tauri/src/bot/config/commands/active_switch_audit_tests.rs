use super::{active_switch_audit, apply_active_model_switch};
use crate::bot::config::schema::derive_legacy_fields_from_active;
use crate::bot::config::types::{
    ActiveModelId, ApiProvider, BotConfig, ModelEntry, ModelsByProvider,
};

fn entry(id: &str, base_url: &str, model: &str) -> ModelEntry {
    ModelEntry {
        id: id.into(),
        label: format!("label-{id}"),
        base_url: base_url.into(),
        model: model.into(),
        vendor: None,
        enabled: true,
        context_k: None,
        temperature: None,
        top_p: None,
        max_tokens: None,
        system_prompt: None,
    }
}

/// 切换审计载荷：事件名 + from/to/provider/prev_provider 四个字段齐备
#[test]
fn active_switch_audit_carries_from_to_provider_fields() {
    let (event, kv) = active_switch_audit("m-old".into(), "m-new", "anthropic", "openai".into());
    assert_eq!(event, "config.active_switched");
    assert_eq!(
        kv,
        vec![
            ("from", "m-old".to_string()),
            ("to", "m-new".to_string()),
            ("provider", "anthropic".to_string()),
            ("prev_provider", "openai".to_string()),
        ]
    );
}

/// 跨协议切换：先取切换前的 active / 协议，再走 apply + derive，最后摊审计字段——
/// 与 bot_set_active_model 同序，钉住审计里的 from/to/provider 与切换结果一致
#[test]
fn cross_protocol_switch_audit_matches_switch_result() {
    let mut cfg = BotConfig {
        api_provider: Some(ApiProvider::Openai.as_str().into()),
        models_by_provider: Some(ModelsByProvider {
            openai: vec![entry("a", "https://a.example", "m-a")],
            anthropic: vec![entry("c", "https://c.example", "m-c")],
        }),
        active_model_id: Some(ActiveModelId {
            openai: Some("a".into()),
            anthropic: None,
        }),
        ..Default::default()
    };
    let prev_active = cfg
        .active_model_id
        .as_ref()
        .map(|a| {
            a.openai
                .clone()
                .or_else(|| a.anthropic.clone())
                .unwrap_or_default()
        })
        .unwrap_or_default();
    let prev_provider = cfg.api_provider.clone().unwrap_or_default();
    apply_active_model_switch(&mut cfg, "c").expect("跨协议命中应 Ok");
    derive_legacy_fields_from_active(&mut cfg);
    let new_provider = ApiProvider::from_cfg(cfg.api_provider.as_deref())
        .as_str()
        .to_string();
    let (event, kv) = active_switch_audit(prev_active, "c", &new_provider, prev_provider);
    assert_eq!(event, "config.active_switched");
    assert_eq!(
        kv,
        vec![
            ("from", "a".to_string()),
            ("to", "c".to_string()),
            ("provider", "anthropic".to_string()),
            ("prev_provider", "openai".to_string()),
        ]
    );
    // 派生老字段跟着新协议（审计里的 provider 与请求侧同源）
    assert_eq!(cfg.base_url, "https://c.example");
    assert_eq!(cfg.model, "m-c");
}

/// 审计行真实落到 bot.log：格式 `INFO | config.active_switched | from=... | to=... | ...`
#[test]
fn active_switch_audit_line_written_to_bot_log() {
    let (event, kv) = active_switch_audit("a".into(), "c", "anthropic", "openai".into());
    let _serial = crate::db::lock::lock_or_recover(
        &crate::audit::BOT_LOG_TEST_LOCK,
        "active_switch_audit_tests",
    );
    let app = tauri::test::mock_app();
    let log = crate::db::data_dir(app.handle()).join("bot.log");
    let before = std::fs::read_to_string(&log).unwrap_or_default();
    crate::audit::write_event(app.handle(), crate::audit::AuditLevel::Info, event, &kv);
    let after = std::fs::read_to_string(&log).expect("bot.log 应已写入");
    let needle =
        "config.active_switched | from=a | to=c | provider=anthropic | prev_provider=openai";
    assert_eq!(
        after.matches(needle).count(),
        before.matches(needle).count() + 1,
        "审计行应新增一条：{after}"
    );
}
