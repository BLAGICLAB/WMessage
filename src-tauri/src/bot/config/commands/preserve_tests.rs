use super::*;

/// 设置页保存不得清空「设置页无编辑入口」的字段。
/// 这四个字段不在前端载荷里，整体替换写会把它们从磁盘抹掉——
/// 改任何一个开关就会连带清空 MCP 服务器列表。
#[test]
fn preserve_non_ui_fields_keeps_disk_values_when_incoming_omits_them() {
    use crate::bot::mcp::config::McpServerConfig;
    let srv = |id: &str| McpServerConfig {
        id: id.into(),
        name: id.into(),
        ..Default::default()
    };
    let disk = BotConfig {
        final_selfcheck_round_gap: Some(7),
        selfcheck_model_id: Some("m-selfcheck".into()),
        voice_model_id: Some("m-voice".into()),
        verifier_retry_max: Some(2),
        mcp_servers: Some(vec![srv("srv-a"), srv("srv-b")]),
        ..Default::default()
    };
    // 前端整体替换写：这些字段一个都没带
    let mut incoming = BotConfig::default();

    preserve_non_ui_fields(&mut incoming, &disk);

    assert_eq!(incoming.final_selfcheck_round_gap, Some(7));
    assert_eq!(incoming.selfcheck_model_id.as_deref(), Some("m-selfcheck"));
    assert_eq!(incoming.voice_model_id.as_deref(), Some("m-voice"));
    assert_eq!(incoming.verifier_retry_max, Some(2));
    assert_eq!(
        incoming.mcp_servers.as_deref().map(|v| v.len()),
        Some(2),
        "MCP 服务器列表必须原样保住"
    );
    assert_eq!(incoming.mcp_servers.as_ref().unwrap()[1].id, "srv-b");
}

/// 盘上为空时不应凭空造值（回填不是初始化）。
#[test]
fn preserve_non_ui_fields_leaves_defaults_when_disk_empty() {
    let mut incoming = BotConfig::default();
    preserve_non_ui_fields(&mut incoming, &BotConfig::default());
    assert_eq!(incoming.final_selfcheck_round_gap, None);
    assert_eq!(incoming.selfcheck_model_id, None);
    assert_eq!(incoming.voice_model_id, None);
    assert_eq!(incoming.verifier_retry_max, None);
    assert_eq!(incoming.mcp_servers, None);
}

#[test]
fn prune_verified_vendors_drops_overwritten_missing_and_url_changed() {
    use crate::bot::config::types::{ModelEntry, ModelsByProvider};
    let entry = |vendor: &str, url: &str| ModelEntry {
        id: "m1".into(),
        label: "m".into(),
        base_url: url.into(),
        model: "m".into(),
        vendor: Some(vendor.into()),
        enabled: true,
        context_k: None,
        temperature: None,
        top_p: None,
        max_tokens: None,
        system_prompt: None,
    };
    let cfg_with = |entries: Vec<ModelEntry>| BotConfig {
        models_by_provider: Some(ModelsByProvider {
            openai: entries,
            anthropic: vec![],
        }),
        ..Default::default()
    };
    // 盘上：DeepSeek/Kimi 已验证；新配置：DeepSeek URL 未变、Kimi URL 变了、
    // OpenAI 已被删除、MiniMax 本次被覆盖 key
    let disk = cfg_with(vec![
        entry("DeepSeek", "https://a"),
        entry("Kimi", "https://k1"),
    ]);
    let mut incoming = cfg_with(vec![
        entry("DeepSeek", "https://a"),
        entry("Kimi", "https://k2"),
        entry("MiniMax", "https://m"),
    ]);
    incoming.verified_vendors = vec![
        "DeepSeek".into(),
        "Kimi".into(),
        "OpenAI".into(),
        "MiniMax".into(),
    ];
    prune_verified_vendors(&mut incoming, &disk, Some("MiniMax"));
    // 只剩 DeepSeek：Kimi（URL 变）/OpenAI（消失）/MiniMax（key 覆盖）全部失效
    assert_eq!(incoming.verified_vendors, vec!["DeepSeek".to_string()]);

    // 条目顺序变化（重应用预设会把条目挪到列表尾）不误剔
    let disk2 = cfg_with(vec![
        entry("DeepSeek", "https://a"),
        entry("Kimi", "https://k"),
    ]);
    let mut incoming2 = cfg_with(vec![
        entry("Kimi", "https://k"),
        entry("DeepSeek", "https://a"),
    ]);
    incoming2.verified_vendors = vec!["DeepSeek".into(), "Kimi".into()];
    prune_verified_vendors(&mut incoming2, &disk2, None);
    assert_eq!(
        incoming2.verified_vendors,
        vec!["DeepSeek".to_string(), "Kimi".to_string()],
        "仅顺序变化不应失效"
    );

    // 换协议搬移（同 URL）也失效——验证是按旧协议测的
    let disk3 = cfg_with(vec![entry("DeepSeek", "https://a")]);
    let mut incoming3 = BotConfig {
        models_by_provider: Some(crate::bot::config::types::ModelsByProvider {
            openai: vec![],
            anthropic: vec![entry("DeepSeek", "https://a")],
        }),
        ..Default::default()
    };
    incoming3.verified_vendors = vec!["DeepSeek".into()];
    prune_verified_vendors(&mut incoming3, &disk3, None);
    assert!(incoming3.verified_vendors.is_empty(), "换协议应失效");
}

#[test]
fn prune_verified_vendors_kept_when_only_entry_params_change() {
    // 可用性只看 key / URL / 协议：编辑条目级推理参数
    //（temperature/top_p/max_tokens/system_prompt）不改变条目签名，
    // verified_vendors 必须原样保留
    use crate::bot::config::types::{ModelEntry, ModelsByProvider};
    let entry = |vendor: &str, params: bool| ModelEntry {
        id: "m1".into(),
        label: "m".into(),
        base_url: "https://a".into(),
        model: "m".into(),
        vendor: Some(vendor.into()),
        enabled: true,
        context_k: None,
        temperature: params.then_some(0.7),
        top_p: params.then_some(0.9),
        max_tokens: params.then_some(16_384),
        system_prompt: params.then(|| "用中文回复".to_string()),
    };
    let cfg_with = |entries: Vec<ModelEntry>| BotConfig {
        models_by_provider: Some(ModelsByProvider {
            openai: entries,
            anthropic: vec![],
        }),
        ..Default::default()
    };
    let disk = cfg_with(vec![entry("DeepSeek", false)]);
    let mut incoming = cfg_with(vec![entry("DeepSeek", true)]);
    incoming.verified_vendors = vec!["DeepSeek".into()];
    prune_verified_vendors(&mut incoming, &disk, None);
    assert_eq!(
        incoming.verified_vendors,
        vec!["DeepSeek".to_string()],
        "仅条目参数变化不应失效"
    );
}

#[test]
fn preserve_guard_keywords_only_fills_missing_not_explicit_clear() {
    // 前端整体替换写：没带这个字段（None）时保留盘上值，否则设置页任意
    // 一次保存都会把用户的词表清掉
    let disk = BotConfig {
        guard_claim_keywords: Some(vec!["我搞定了".to_string()]),
        ..Default::default()
    };
    let mut incoming = BotConfig::default();
    preserve_guard_keywords(&mut incoming, &disk);
    assert_eq!(
        incoming.guard_claim_keywords,
        Some(vec!["我搞定了".to_string()]),
        "漏传时应保留盘上词表"
    );

    // 用户显式存空数组 = 关掉这道触发器，是合法取值，照写不误
    let mut clearing = BotConfig {
        guard_claim_keywords: Some(Vec::new()),
        ..Default::default()
    };
    preserve_guard_keywords(&mut clearing, &disk);
    assert_eq!(
        clearing.guard_claim_keywords,
        Some(Vec::new()),
        "显式清空不该被回填"
    );

    // 用户自定义过 = 尊重用户的，不被盘上默认覆盖
    let mut custom = BotConfig {
        guard_claim_keywords: Some(vec!["完事了".to_string()]),
        ..Default::default()
    };
    preserve_guard_keywords(&mut custom, &disk);
    assert_eq!(
        custom.guard_claim_keywords,
        Some(vec!["完事了".to_string()])
    );
}
