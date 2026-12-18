use super::{
    anon_probe_hint, drop_vendor_from_no_auth, probe_promotes_vendor, sanitize_no_auth_vendors,
    sanitize_ui_trusted_apps,
};

/// 名单清洗：trim / 去空 / 去重（trim 后字面）
#[test]
fn sanitize_trims_dedups_and_drops_empty() {
    let out = sanitize_no_auth_vendors(vec![
        " 我的服务 ".into(),
        "我的服务".into(), // trim 后重复 → 丢
        "  ".into(),       // 纯空白 → 丢
        "Ollama".into(),
        "".into(),
    ]);
    assert_eq!(out, vec!["我的服务".to_string(), "Ollama".to_string()]);
    assert_eq!(sanitize_no_auth_vendors(vec![]), Vec::<String>::new());
    assert_eq!(
        sanitize_no_auth_vendors(vec!["  ".into(), "".into()]),
        Vec::<String>::new(),
        "全非法 = 空名单（合法值：全部厂商要求 key）"
    );
}

/// UI 信任应用名单清洗：同款 trim / 去空 / 去重（大小写保留——判定侧
/// 按字面精确比，这里不归一）
#[test]
fn sanitize_ui_trusted_apps_trims_dedups_and_drops_empty() {
    let out = sanitize_ui_trusted_apps(vec![
        " 微信 ".into(),
        "微信".into(),   // trim 后重复 → 丢
        "Finder".into(), // 大小写保留
        "finder".into(), // 与 Finder 不同字面：都保留
        "".into(),
    ]);
    assert_eq!(
        out,
        vec![
            "微信".to_string(),
            "Finder".to_string(),
            "finder".to_string()
        ]
    );
    assert_eq!(sanitize_ui_trusted_apps(vec![]), Vec::<String>::new());
}

/// 匿名探活提示：普通厂商给「去填 key」提示；免鉴权厂商不给（匿名即正常形态）。
#[test]
fn anon_probe_hint_skipped_for_no_auth_vendors() {
    let hint = anon_probe_hint(Some("DeepSeek"), false).expect("普通厂商应有提示");
    assert!(hint.contains("DeepSeek") && hint.contains("Key"), "{hint}");
    assert!(
        anon_probe_hint(None, false).is_some(),
        "无厂商（全局 key 槽位）也有提示"
    );
    assert!(
        anon_probe_hint(Some("我的本地服务"), true).is_none(),
        "免鉴权厂商匿名 2xx 就是验证通过，不给「去填 key」提示"
    );
}

/// 探活转正判据（V224 的防线）：普通厂商匿名 2xx **不转正**（端点通着
/// 不等于 key 有效，转正后请求侧会拿主 key 打这个 base_url）；免鉴权厂商
/// 匿名 2xx **转正**（它请求侧本来就不带鉴权，验的正是要发的东西）。
#[test]
fn probe_promotes_only_authenticated_or_no_auth_vendors() {
    assert!(
        probe_promotes_vendor(true, true, false),
        "带鉴权 + 2xx → 转正"
    );
    assert!(
        !probe_promotes_vendor(true, false, false),
        "普通厂商匿名 2xx → 不转正（转正后请求侧会拿主 key 打这个 base_url）"
    );
    assert!(
        probe_promotes_vendor(true, false, true),
        "免鉴权厂商匿名 2xx → 转正（本地模型服务鉴权形态就是匿名）"
    );
    assert!(
        !probe_promotes_vendor(false, true, true),
        "探活失败一律不转正"
    );
}

/// 写了 key 的厂商同步移出免鉴权名单（V225 的防线，V226 同族）：
/// 填 key 表达的就是「这厂商要鉴权」，名单残留会让新 key 永远发不出去
/// （免鉴权判定先于 key 读取）。
#[test]
fn writing_key_drops_vendor_from_no_auth_list() {
    let list = vec!["本地服务".to_string(), "Ollama".to_string()];
    let out = drop_vendor_from_no_auth(list.clone(), "Ollama");
    assert!(
        !out.iter().any(|v| v == "Ollama"),
        "写了 key 的厂商必须移出免鉴权名单：{out:?}"
    );
    assert!(
        out.iter().any(|v| v == "本地服务"),
        "其他厂商不受影响：{out:?}"
    );
    assert_eq!(
        drop_vendor_from_no_auth(list.clone(), "没在名单里的").len(),
        2,
        "不在名单里的厂商不改变名单"
    );
}
