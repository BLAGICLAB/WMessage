//! Bot 配置 + 审计底座（阶段 2 拆分后位置）。
//!
//! 阶段 1：原 bot.rs 行 55–1193 全部配置/keyring/审计/constants/check_len 代码
//! 搬入 `bot/config.rs`；阶段 2（本次 run5）：`bot/config.rs` 1923 行 → 7 子模块。
//!
//! 公开路径由 `bot.rs` 的 `pub use config::{...}` 块统一再导出：
//! 所有外部调用走 `crate::bot::<item>`，不直接访问 `crate::bot::config::<item>`。
//! 因此子模块边界不破坏外部接口——facade 模式。
//!
//! 模块分层：
//! - `types`    核心数据类型（KeySlot/BotConfig/ModelEntry/ModelsByProvider/
//!  ActiveModelId/ApiProvider/PermMode/BotConfigView）
//!  + 12 个 MAX_* 常量 + check_len + keyring service 名
//! - `schema`   双协议模型迁移（migrate_legacy_models/derive_default_label/
//!  derive_legacy_fields_from_active）+ max_tokens 解析
//!  + bot-config.json schema 版本号迁移（migrate_config_value/
//!  migrate_config_file/migrate_bot_config_schema）
//! - `keyring`  keyring 后端探测（System / PlaintextFile）+ 按后端分发
//!  read/has/write/delete + 3 个 KeySlot 顶层入口
//!  + System 后端 v0→v1 service 迁移 + 降级明文回迁
//! - `io`       bot-config.json 读写（load_config/write_bot_config_file/
//!  add_allowed_dir/update_config_file/read_bypass_llm_switch/
//!  base_url_is_safe）+ 老版本明文 key 迁移
//!  （migrate_legacy_key/migrate_search_keys/migrate_search_key_slot）
//! - `audit`    bot.log 审计：free-form 兼容入口（audit_log/audit_log_hook，
//!  已桥接到 audit::write_event 单一写侧）+ escape_for_log/truncate_for_log
//!  + read_log_tail
//! - `commands` 7 个 tauri command（bot_get_config/bot_set_config/bot_set_active_model/
//!  bot_log_read/bot_test_connection）+ perm_mode helper

pub mod audit;
pub mod commands;
pub mod io;
pub mod keyring;
pub mod schema;
pub mod types;

// bot.rs facade re-exports
// bot.rs 的 `pub use config::{...}` 块需要这些符号在 crate::bot::config::* 路径可见。
// 子模块内符号分别 re-export 到此，供 facade 一一加载，保持外部路径 crate::bot::X 不变。

pub use crate::memory::MemoryTuning;
pub use audit::{audit_log, audit_log_hook};
// 收窄批（M-9）：子树外零引用的 pub fn 降 pub(crate)，re-export 随同降级。
pub(crate) use audit::bot_log_read;
#[cfg(test)]
use commands::apply_active_model_switch;
pub use commands::{archive_after_days, bot_get_config, perm_mode};
pub(crate) use commands::{
    bot_set_active_model, bot_set_config, bot_set_perm_mode, memory_tuning_get, memory_tuning_set,
};
pub use io::{
    config_path, migrate_legacy_key, migrate_search_keys, read_bypass_llm_switch,
    read_memory_control, read_memory_tuning,
};
pub(crate) use keyring::{read_llm_auth, read_search_key, read_vendor_key};
pub(crate) use schema::EffectiveInference;
pub use schema::{
    active_model_entry, ensure_vendor_verified, DEFAULT_MAX_TOKENS, MAX_MAX_TOKENS, MIN_MAX_TOKENS,
};
pub(crate) use schema::{effective_inference, migrate_bot_config_schema};
pub(crate) use types::check_len;
pub use types::{
    resolve_model_override, ActiveModelId, ApiProvider, BotConfig, BotConfigView, KeySlot,
    ModelEntry, ModelsByProvider, PermMode, ResolvedModel, BOT_CONFIG_SCHEMA_VERSION,
    DEFAULT_ARCHIVE_DAYS, KEYRING_SERVICE, KEYRING_USER, MAX_ARCHIVE_DAYS, MAX_DUE, MAX_KEYWORD,
    MAX_NOTE, MAX_SUBTASK_TEXT, MAX_TAGS, MAX_TAG_LEN, MAX_TITLE,
};

// pub(crate) 项：bot.rs 的 `pub(crate) use config::{...}` 块需要。
pub(crate) use audit::{escape_for_log, truncate_for_log};
pub(crate) use io::{add_allowed_dir, load_config, update_config_file};

// tauri 命令宏生成物（__cmd__* / __tauri_command_name_*）：在 commands.rs 里
// #[tauri::command] 函数旁边自动生成；宏工件可见性随命令函数走（收窄批后
// bot_get_config 保持 pub，其余降 pub(crate)）。
pub use commands::{__cmd__bot_get_config, __tauri_command_name_bot_get_config};
pub(crate) use commands::{
    __cmd__bot_set_active_model, __cmd__bot_set_config, __cmd__bot_set_perm_mode,
    __cmd__memory_tuning_get, __cmd__memory_tuning_set, __tauri_command_name_bot_set_active_model,
    __tauri_command_name_bot_set_config, __tauri_command_name_bot_set_perm_mode,
    __tauri_command_name_memory_tuning_get, __tauri_command_name_memory_tuning_set,
};
// bot_log_read 是 #[tauri::command] 但住在 audit.rs（同模块同生命周期），
// 宏生成物也在 audit 里。__cmd__bot_log_read 与 __tauri_command_name_bot_log_read
// 因此走 audit 子模块 re-export。
pub(crate) use audit::{__cmd__bot_log_read, __tauri_command_name_bot_log_read};

// 抑制 unused 警告：escape_for_log / truncate_for_log 跨模块被外部 bot_chat / bot_model_loop
// 仍通过 bot.rs 的 `pub use config::{...}` 路径使用，本模块测试不直接覆盖
// （truncate_for_log 是 escape_for_log 的别名）。

// 单元测试

#[cfg(test)]
mod tests {
    // 跨 6 个子模块的集成测试，super::* 只拿 mod.rs 顶层项，所以这里显式列每个子模块的入口。
    use super::*;
    use crate::bot::config::audit::read_log_tail;
    use crate::bot::config::io::{
        base_url_is_safe, migrate_search_key_slot, read_bypass_llm_switch_at,
        read_memory_control_at, read_memory_tuning_at, write_bot_config_file_locked,
    };
    use crate::bot::config::keyring::{
        backend_for, classify_get_password, classify_has_key, has_api_key_at, read_api_key_at,
        secret_service_available_with, write_api_key_at, KeyBackend,
    };
    use crate::bot::config::schema::{
        derive_legacy_fields_from_active, migrate_config_file, resolve_max_tokens,
        SCHEMA_VERSION_KEY,
    };
    use crate::bot::config::schema::{DEFAULT_MAX_TOKENS, MAX_MAX_TOKENS, MIN_MAX_TOKENS};

    // ── bot_set_active_model 纯逻辑：命中置 active，未命中响亮失败 ──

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

    //  厂商中心：ModelEntry.vendor 序列化往返 + 老配置缺字段向后兼容
    #[test]
    fn model_entry_vendor_roundtrip_and_legacy_compat() {
        use crate::bot::config::types::ModelEntry;
        let e = ModelEntry {
            id: "m1".into(),
            label: "MiniMax".into(),
            base_url: "https://api.minimaxi.com/anthropic".into(),
            model: "MiniMax-M3".into(),
            vendor: Some("MiniMax".into()),
            enabled: true,
            context_k: Some(1024.0),
            temperature: None,
            top_p: None,
            max_tokens: None,
            system_prompt: None,
        };
        let json = serde_json::to_string(&e).unwrap();
        assert!(json.contains("\"vendor\":\"MiniMax\""));
        let back: ModelEntry = serde_json::from_str(&json).unwrap();
        assert_eq!(back.vendor.as_deref(), Some("MiniMax"));
        assert!(back.enabled);
        assert_eq!(back.context_k, Some(1024.0));

        // 老配置 JSON 无 vendor 字段 → None（不拒绝加载）
        let legacy = r#"{"id":"m2","label":"旧条目","baseUrl":"https://x","model":"m"}"#;
        let old: ModelEntry = serde_json::from_str(legacy).unwrap();
        assert_eq!(old.vendor, None);
        // None 不写进序列化输出（保持配置文件干净）
        let clean = serde_json::to_string(&old).unwrap();
        assert!(!clean.contains("vendor"));
    }

    // 失效的「视觉能力」字段下线：老配置里的 capabilities 必须仍能加载
    // （serde 默认忽略未知字段，不因历史字段拒绝用户配置），且不再被写出
    #[test]
    fn legacy_capabilities_field_is_ignored_not_rejected() {
        let legacy = r#"{"id":"m2","label":"旧条目","baseUrl":"https://x","model":"m","capabilities":["视觉"]}"#;
        let old: ModelEntry = serde_json::from_str(legacy).expect("老配置必须能加载");
        assert_eq!(old.id, "m2");
        // 回写后历史字段消失（配置文件不再积累无人消费的键）
        let clean = serde_json::to_string(&old).unwrap();
        assert!(!clean.contains("capabilities"));
    }

    // 每模型推理参数覆盖：temperature/top_p/max_tokens/system_prompt 序列化往返
    // + 老配置缺字段向后兼容
    #[test]
    fn model_entry_inference_params_roundtrip_and_legacy_compat() {
        let mut e = entry("m1", "https://x", "m");
        e.temperature = Some(0.7);
        e.top_p = Some(0.9);
        e.max_tokens = Some(4096);
        e.system_prompt = Some("你是助手".into());
        let json = serde_json::to_string(&e).unwrap();
        // camelCase 键名协议锁：topP/maxTokens/systemPrompt
        assert!(json.contains(r#""temperature":0.7"#));
        assert!(json.contains(r#""topP":0.9"#));
        assert!(json.contains(r#""maxTokens":4096"#));
        assert!(json.contains(r#""systemPrompt":"你是助手""#));
        let back: ModelEntry = serde_json::from_str(&json).unwrap();
        assert_eq!(back.temperature, Some(0.7));
        assert_eq!(back.top_p, Some(0.9));
        assert_eq!(back.max_tokens, Some(4096));
        assert_eq!(back.system_prompt.as_deref(), Some("你是助手"));

        // 老配置 JSON 无这些字段 → None（不拒绝加载）；
        // None 不写进序列化输出（保持配置文件干净）
        let legacy = r#"{"id":"m2","label":"旧条目","baseUrl":"https://x","model":"m"}"#;
        let old: ModelEntry = serde_json::from_str(legacy).unwrap();
        assert_eq!(old.temperature, None);
        assert_eq!(old.top_p, None);
        assert_eq!(old.max_tokens, None);
        assert_eq!(old.system_prompt, None);
        let clean = serde_json::to_string(&old).unwrap();
        assert!(!clean.contains("temperature"));
        assert!(!clean.contains("topP"));
        assert!(!clean.contains("maxTokens"));
        assert!(!clean.contains("systemPrompt"));
    }

    // 条目级推理参数互不串扰：同协议两条目各自覆盖不同参数，改一条 /
    // 切 active 不影响另一条；没覆盖的条目回落到全局/默认，不借邻居的值
    #[test]
    fn model_entry_inference_params_isolated_across_entries() {
        let mut a = entry("a", "https://a.example", "m-a");
        a.temperature = Some(0.2);
        a.top_p = Some(0.3);
        a.max_tokens = Some(1024);
        a.system_prompt = Some("条目A的系统提示".into());
        let mut b = entry("b", "https://b.example", "m-b");
        b.temperature = Some(0.9);
        b.top_p = Some(0.8);
        b.max_tokens = Some(8192);
        b.system_prompt = Some("条目B的系统提示".into());
        let mut c = entry("c", "https://c.example", "m-c");
        c.temperature = Some(0.5);
        let mut cfg = BotConfig {
            api_provider: Some("openai".into()),
            models_by_provider: Some(ModelsByProvider {
                openai: vec![a, b],
                anthropic: vec![c],
            }),
            active_model_id: Some(ActiveModelId {
                openai: Some("a".into()),
                anthropic: None,
            }),
            ..Default::default()
        };
        let eff = |cfg: &BotConfig, global_max: Option<u32>| {
            crate::bot::config::schema::effective_inference(
                cfg.api_provider.as_deref(),
                global_max,
                cfg.active_model_id.as_ref(),
                cfg.models_by_provider.as_ref(),
            )
        };
        let ea = eff(&cfg, Some(2048));
        assert_eq!(ea.temperature, Some(0.2));
        assert_eq!(ea.top_p, Some(0.3));
        assert_eq!(ea.max_tokens, 1024);
        assert_eq!(ea.system_prompt.as_deref(), Some("条目A的系统提示"));

        // 切到同厂商的 b：b 的覆盖值不受 a 影响
        cfg.active_model_id.as_mut().expect("active 已建").openai = Some("b".into());
        // 生产调用传 None（全局 max_tokens 已退役）：条目级覆盖照样生效
        let eb = eff(&cfg, None);
        assert_eq!(eb.temperature, Some(0.9));
        assert_eq!(eb.top_p, Some(0.8));
        assert_eq!(eb.max_tokens, 8192);
        assert_eq!(eb.system_prompt.as_deref(), Some("条目B的系统提示"));

        // 改 a 的条目参数不影响 b
        let entries = cfg.models_by_provider.as_mut().expect("models 已建");
        entries.openai[0].temperature = Some(1.1);
        entries.openai[0].system_prompt = None;
        let eb_again = eff(&cfg, None);
        assert_eq!(eb_again.temperature, Some(0.9));
        assert_eq!(eb_again.system_prompt.as_deref(), Some("条目B的系统提示"));

        // 序列化回读：两条各自保留自己的参数，互不串写
        let json = serde_json::to_string(&cfg).expect("配置应可序列化");
        let back: BotConfig = serde_json::from_str(&json).expect("配置应可回读");
        let openai = &back.models_by_provider.as_ref().expect("models").openai;
        assert_eq!(openai[0].temperature, Some(1.1));
        assert_eq!(openai[0].max_tokens, Some(1024));
        assert_eq!(openai[0].system_prompt, None);
        assert_eq!(openai[1].temperature, Some(0.9));
        assert_eq!(openai[1].top_p, Some(0.8));
        assert_eq!(openai[1].max_tokens, Some(8192));
        assert_eq!(openai[1].system_prompt.as_deref(), Some("条目B的系统提示"));

        // 跨协议切换：anthropic 条目自己的参数照旧，openai 条目的参数不被重写；
        // 没覆盖 max_tokens 的条目回落全局值
        apply_active_model_switch(&mut cfg, "c").expect("跨协议命中应 Ok");
        let ec = eff(&cfg, Some(2048));
        assert_eq!(ec.temperature, Some(0.5));
        assert_eq!(ec.max_tokens, 2048, "条目 max_tokens 为 None 时回落全局");
        assert_eq!(
            cfg.models_by_provider.as_ref().expect("models").openai[1].max_tokens,
            Some(8192),
            "切到 anthropic 不动 openai 条目参数"
        );

        // 未覆盖任何参数的条目：不借同厂商邻居的值，回落全局/默认
        let entries = cfg.models_by_provider.as_mut().expect("models");
        entries.openai[0].temperature = None;
        entries.openai[0].top_p = None;
        entries.openai[0].max_tokens = None;
        entries.anthropic[0].max_tokens = None;
        cfg.active_model_id.as_mut().expect("active 已建").openai = Some("a".into());
        cfg.api_provider = Some("openai".into());
        let ea_default = eff(&cfg, Some(2048));
        assert_eq!(ea_default.temperature, None);
        assert_eq!(ea_default.top_p, None);
        assert_eq!(ea_default.max_tokens, 2048);
        assert_eq!(ea_default.system_prompt, None);
        let ea_builtin = eff(&cfg, None);
        assert_eq!(
            ea_builtin.max_tokens, DEFAULT_MAX_TOKENS,
            "条目与全局都没覆盖时回落内置默认"
        );
    }

    // 厂商级开关：disabledVendors 序列化往返 + 老配置缺字段向后兼容
    #[test]
    fn disabled_vendors_roundtrip_and_legacy_compat() {
        // 老配置 JSON 无 disabledVendors 字段 → 空 Vec（不拒绝加载）
        let legacy = r#"{"baseUrl":"https://api.example.com/v1","model":"m"}"#;
        let old: BotConfig = serde_json::from_str(legacy).unwrap();
        assert!(old.disabled_vendors.is_empty());
        // 空 Vec 不写进序列化输出（保持配置文件干净）
        let clean = serde_json::to_string(&old).unwrap();
        assert!(!clean.contains("disabledVendors"));

        // 写入 → 读回保真（camelCase 键名）
        let cfg = BotConfig {
            disabled_vendors: vec!["OpenAI".into(), "自定义".into()],
            ..Default::default()
        };
        let json = serde_json::to_string(&cfg).unwrap();
        assert!(json.contains(r#""disabledVendors":["OpenAI","自定义"]"#));
        let back: BotConfig = serde_json::from_str(&json).unwrap();
        assert_eq!(back.disabled_vendors, vec!["OpenAI", "自定义"]);
    }

    #[test]
    fn apply_active_model_switch_sets_active_and_derives_legacy() {
        let mut cfg = BotConfig {
            models_by_provider: Some(ModelsByProvider {
                openai: vec![
                    entry("a", "https://a.example", "m-a"),
                    entry("b", "https://b.example", "m-b"),
                ],
                anthropic: vec![],
            }),
            ..Default::default()
        };
        apply_active_model_switch(&mut cfg, "b").expect("命中应 Ok");
        assert_eq!(
            cfg.active_model_id.as_ref().unwrap().openai.as_deref(),
            Some("b")
        );
        // 派生老字段随 active 切换（与 bot_set_config 同一 derive 函数）
        derive_legacy_fields_from_active(&mut cfg);
        assert_eq!(cfg.base_url, "https://b.example");
        assert_eq!(cfg.model, "m-b");
    }

    #[test]
    fn apply_active_model_switch_rejects_unknown_and_empty_list() {
        let mut cfg = BotConfig {
            models_by_provider: Some(ModelsByProvider {
                openai: vec![entry("a", "u", "m-a")],
                anthropic: vec![],
            }),
            ..Default::default()
        };
        assert!(apply_active_model_switch(&mut cfg, "nope").is_err());
        // 列表为空同样拒绝（不静默回退）
        let mut empty = BotConfig {
            models_by_provider: Some(ModelsByProvider::default()),
            ..Default::default()
        };
        assert!(apply_active_model_switch(&mut empty, "a").is_err());
    }

    #[test]
    fn apply_active_model_switch_rejects_unverified_vendor() {
        // 条目带厂商且未过连接测试 → 拒绝切换，active 指针不动
        //（已验证厂商 / 无 vendor 老条目不受影响）
        let vendor_entry = |id: &str, vendor: &str| ModelEntry {
            vendor: Some(vendor.into()),
            ..entry(id, "https://x.example", "m-x")
        };
        let mut cfg = BotConfig {
            api_provider: Some("openai".into()),
            models_by_provider: Some(ModelsByProvider {
                openai: vec![vendor_entry("new", "DeepSeek"), entry("legacy", "u", "m")],
                anthropic: vec![vendor_entry("mm", "MiniMax")],
            }),
            active_model_id: Some(ActiveModelId {
                openai: Some("legacy".into()),
                anthropic: None,
            }),
            verified_vendors: vec!["MiniMax".into()],
            ..Default::default()
        };
        assert!(apply_active_model_switch(&mut cfg, "new").is_err());
        assert_eq!(
            cfg.active_model_id.as_ref().unwrap().openai.as_deref(),
            Some("legacy"),
            "拒绝后 active 不动"
        );
        // 已验证厂商（跨协议）照常切
        apply_active_model_switch(&mut cfg, "mm").expect("已验证厂商应放行");
        assert_eq!(cfg.api_provider.as_deref(), Some("anthropic"));
        // 无 vendor 老条目无验证概念，照常切
        apply_active_model_switch(&mut cfg, "legacy").expect("老条目应放行");
    }

    #[test]
    fn apply_active_model_switch_cross_protocol_switches_provider() {
        // 双协议同列：当前协议 openai，点 anthropic 列表里的模型 →
        // 连协议一起切（api_provider + 该协议 active），derive 后老字段跟过去
        let mut cfg = BotConfig {
            models_by_provider: Some(ModelsByProvider {
                openai: vec![entry("a", "https://a.example", "m-a")],
                anthropic: vec![entry("c", "https://c.example", "m-c")],
            }),
            ..Default::default()
        };
        apply_active_model_switch(&mut cfg, "c").expect("跨协议命中应 Ok");
        assert_eq!(cfg.api_provider.as_deref(), Some("anthropic"));
        assert_eq!(
            cfg.active_model_id.as_ref().unwrap().anthropic.as_deref(),
            Some("c")
        );
        // 当前协议自己的列表照常切换，不动 api_provider
        apply_active_model_switch(&mut cfg, "a").expect("本协议命中应 Ok");
        assert_eq!(cfg.api_provider.as_deref(), Some("openai"));
        assert_eq!(
            cfg.active_model_id.as_ref().unwrap().openai.as_deref(),
            Some("a")
        );
        // 两边都不在 → 仍然拒绝
        assert!(apply_active_model_switch(&mut cfg, "nope").is_err());
    }
    use crate::bot::config::types::{
        ApiProvider, BotConfig, KeySlot, ModelEntry, ModelsByProvider, PermMode,
        BOT_CONFIG_SCHEMA_VERSION, KEYRING_SERVICE, LEGACY_KEYRING_SERVICE,
    };

    // bot_config_tests（基础类型 + 默认 + 老配置）

    #[test]
    fn default_has_bypass_llm_on_pre_step_hit_true() {
        let cfg = BotConfig::default();
        assert!(
            cfg.bypass_llm_on_pre_step_hit,
            "Default impl 应默认开启新行为（bypass=true）"
        );
    }

    #[test]
    fn old_config_without_bypass_field_deserializes_to_true() {
        // 模拟老用户 bot-config.json 没有 bypass_llm_on_pre_step_hit 字段
        let raw = r#"{"baseUrl":"https://api.deepseek.com/v1","model":"deepseek-chat"}"#;
        let cfg: BotConfig =
            serde_json::from_str(raw).expect("老配置应通过 struct 级 #[serde(default)] 兼容");
        assert!(
            cfg.bypass_llm_on_pre_step_hit,
            "老配置缺字段应默认 true（开启新行为，保证 release 不破现有用户）"
        );
    }

    #[test]
    fn perm_mode_defaults_to_ask() {
        // 老配置缺 permMode 字段 → None → Ask（默认档：白名单外弹授权）
        let raw = r#"{"baseUrl":"https://api.deepseek.com/v1","model":"deepseek-chat"}"#;
        let cfg: BotConfig = serde_json::from_str(raw).unwrap();
        assert_eq!(PermMode::from_cfg(cfg.perm_mode.as_deref()), PermMode::Ask);
        assert_eq!(PermMode::from_cfg(None), PermMode::Ask);
    }

    #[test]
    fn perm_mode_parses_known_values_and_falls_back() {
        assert_eq!(PermMode::from_cfg(Some("ask")), PermMode::Ask);
        assert_eq!(PermMode::from_cfg(Some("yolo")), PermMode::Yolo);
        // 退役值（strict/auto）与非法值/空白一律回退 Ask（安全默认偏严一侧的可用形态）
        assert_eq!(
            PermMode::from_cfg(Some("strict")),
            PermMode::Ask,
            "退役档回落 Ask"
        );
        assert_eq!(
            PermMode::from_cfg(Some("auto")),
            PermMode::Ask,
            "退役档回落 Ask"
        );
        assert_eq!(
            PermMode::from_cfg(Some("YOLO ")),
            PermMode::Ask,
            "大小写不识别，回退 Ask"
        );
        assert_eq!(PermMode::from_cfg(Some("garbage")), PermMode::Ask);
        assert_eq!(PermMode::from_cfg(Some("")), PermMode::Ask);
        // as_str 往返
        assert_eq!(PermMode::Ask.as_str(), "ask");
        assert_eq!(PermMode::Yolo.as_str(), "yolo");
    }

    #[test]
    fn api_provider_defaults_to_openai_and_falls_back() {
        // 老配置缺 apiProvider 字段 → None → Openai（Anthropic 兼容模式对
        // 老配置零影响）；非法值/空白防御回退 Openai（与 PermMode::from_cfg 同风格）
        let raw = r#"{"baseUrl":"https://api.deepseek.com/v1","model":"deepseek-chat"}"#;
        let cfg: BotConfig = serde_json::from_str(raw).unwrap();
        assert_eq!(
            ApiProvider::from_cfg(cfg.api_provider.as_deref()),
            ApiProvider::Openai
        );
        assert_eq!(ApiProvider::from_cfg(None), ApiProvider::Openai);
        assert_eq!(ApiProvider::from_cfg(Some("openai")), ApiProvider::Openai);
        assert_eq!(
            ApiProvider::from_cfg(Some("anthropic")),
            ApiProvider::Anthropic
        );
        assert_eq!(
            ApiProvider::from_cfg(Some("Anthropic")),
            ApiProvider::Openai,
            "大小写不识别，回退 Openai"
        );
        assert_eq!(ApiProvider::from_cfg(Some("garbage")), ApiProvider::Openai);
        assert_eq!(ApiProvider::Openai.as_str(), "openai");
        assert_eq!(ApiProvider::Anthropic.as_str(), "anthropic");
    }

    #[test]
    fn max_tokens_default_and_clamped() {
        assert_eq!(
            resolve_max_tokens(None),
            DEFAULT_MAX_TOKENS,
            "None 走 DEFAULT_MAX_TOKENS 默认"
        );
        assert_eq!(resolve_max_tokens(Some(4096)), 4096);
        assert_eq!(
            resolve_max_tokens(Some(1)),
            MIN_MAX_TOKENS,
            "低于下限钳 256"
        );
        assert_eq!(
            resolve_max_tokens(Some(999_999)),
            MAX_MAX_TOKENS,
            "高于上限钳到 MAX_MAX_TOKENS"
        );
    }

    // ── 任务卡归档天数（数据管理设置，前端 archiveRule.ts 同规则） ──

    #[test]
    fn archive_after_days_default_and_clamped() {
        use crate::bot::config::types::{
            resolve_archive_after_days, DEFAULT_ARCHIVE_DAYS, MAX_ARCHIVE_DAYS,
        };
        assert_eq!(
            resolve_archive_after_days(None),
            DEFAULT_ARCHIVE_DAYS,
            "None = 默认 7 天"
        );
        assert_eq!(resolve_archive_after_days(Some(30)), 30);
        assert_eq!(
            resolve_archive_after_days(Some(0)),
            1,
            "0 钳到下限 1（防规则被打死）"
        );
        assert_eq!(
            resolve_archive_after_days(Some(10_000)),
            MAX_ARCHIVE_DAYS,
            "超界钳 365"
        );
    }

    #[test]
    fn archive_after_days_roundtrip_and_legacy_compat() {
        // 老配置 JSON 无 archiveAfterDays 字段 → None（不拒绝加载，行为=默认 7）
        let legacy = r#"{"baseUrl":"https://api.example.com/v1","model":"m"}"#;
        let old: BotConfig = serde_json::from_str(legacy).unwrap();
        assert_eq!(old.archive_after_days, None);
        // None 不写进序列化输出（保持配置文件干净）
        assert!(
            !serde_json::to_string(&old)
                .unwrap()
                .contains("archiveAfterDays"),
            "None 不落盘"
        );
        // 写入 → 读回保真（camelCase 键名）
        let cfg = BotConfig {
            archive_after_days: Some(30),
            ..Default::default()
        };
        let json = serde_json::to_string(&cfg).unwrap();
        assert!(json.contains(r#""archiveAfterDays":30"#));
        let back: BotConfig = serde_json::from_str(&json).unwrap();
        assert_eq!(back.archive_after_days, Some(30));
    }

    // ── bot-config.json schema 迁移 ──

    #[test]
    fn config_schema_migration_fills_missing_version_and_preserves_fields() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("bot-config.json");
        std::fs::write(
            &p,
            r#"{"baseUrl":"https://api.example.com/v1","model":"m","apiKey":"***","allowedDirs":["/a"]}"#,
        )
        .unwrap();
        let got = migrate_config_file(&p).unwrap();
        assert_eq!(got, Some((0, BOT_CONFIG_SCHEMA_VERSION)), "缺字段必须补写");
        let v: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
        assert_eq!(
            v[SCHEMA_VERSION_KEY],
            serde_json::json!(BOT_CONFIG_SCHEMA_VERSION)
        );
        // 明文 key / 其他字段原样保留：迁移只管版本号，清明文是 migrate_legacy_key 的职责
        assert_eq!(v["apiKey"], serde_json::json!("***"));
        assert_eq!(v["allowedDirs"][0], serde_json::json!("/a"));
    }

    #[test]
    fn config_schema_migration_is_idempotent_and_skips_future_version() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("bot-config.json");
        // 已是当前版本 → 不再写回（load_config 热路径不产生无谓写盘）
        std::fs::write(
            &p,
            format!(r#"{{"{SCHEMA_VERSION_KEY}":{BOT_CONFIG_SCHEMA_VERSION}}}"#),
        )
        .unwrap();
        assert_eq!(migrate_config_file(&p).unwrap(), None);
        // 未来版本（用户装过更新版后回退）→ 不降级、不动文件
        std::fs::write(&p, format!(r#"{{"{SCHEMA_VERSION_KEY}":999}}"#)).unwrap();
        assert_eq!(migrate_config_file(&p).unwrap(), None);
        let v: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
        assert_eq!(v[SCHEMA_VERSION_KEY], serde_json::json!(999));
    }

    #[test]
    fn config_schema_migration_tolerates_missing_or_broken_file() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("nope.json");
        assert_eq!(migrate_config_file(&missing).unwrap(), None);
        // JSON 损坏 / 非对象：不在这里纠错（读取侧回默认），更不能 panic
        let broken = dir.path().join("broken.json");
        std::fs::write(&broken, "{not json").unwrap();
        assert_eq!(migrate_config_file(&broken).unwrap(), None);
        let arr = dir.path().join("array.json");
        std::fs::write(&arr, "[1,2,3]").unwrap();
        assert_eq!(migrate_config_file(&arr).unwrap(), None);
    }

    #[test]
    fn bot_config_default_and_legacy_deserialize_carry_current_version() {
        assert_eq!(
            BotConfig::default().schema_version,
            BOT_CONFIG_SCHEMA_VERSION
        );
        // 老配置（无 schemaVersion 字段）：字段级 default 兜底为当前版本
        let cfg: BotConfig =
            serde_json::from_str(r#"{"baseUrl":"https://api.example.com/v1"}"#).unwrap();
        assert_eq!(cfg.schema_version, BOT_CONFIG_SCHEMA_VERSION);
    }

    #[test]
    fn keyring_service_names_are_versioned() {
        // 协议锁：service 名变更必须同步「新 + 旧」两个常量，否则存量用户 key 读不到
        assert_eq!(KEYRING_SERVICE, "wmessage.bot.v1");
        assert_eq!(LEGACY_KEYRING_SERVICE, "wmessage_bot");
    }

    ///  的 bypass 开关语义：只有显式 false 才关，其余（文件缺失 / 读失败 /
    /// JSON 损坏 / 缺字段）一律 true——默认走 bypass（命中 Skill 后不再多烧一次
    /// 外层 LLM）。走可测内核（纯路径参数），不碰 mock app 的共享数据目录。
    #[test]
    fn bypass_llm_switch_defaults_true_and_honors_explicit_false() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("bot-config.json");
        // 文件不存在 → true
        assert!(read_bypass_llm_switch_at(&p), "文件缺失应默认 bypass");
        // 缺字段（老配置）→ true
        std::fs::write(&p, r#"{"baseUrl":"https://api.example.com/v1"}"#).unwrap();
        assert!(read_bypass_llm_switch_at(&p), "缺字段应默认 bypass");
        // 显式 true / false → 跟随配置
        std::fs::write(&p, r#"{"bypassLlmOnPreStepHit":true}"#).unwrap();
        assert!(read_bypass_llm_switch_at(&p));
        std::fs::write(&p, r#"{"bypassLlmOnPreStepHit":false}"#).unwrap();
        assert!(!read_bypass_llm_switch_at(&p), "显式 false 必须关掉 bypass");
        // JSON 损坏 → true（聊天入口不能被坏配置挡住）
        std::fs::write(&p, "{not json").unwrap();
        assert!(
            read_bypass_llm_switch_at(&p),
            "损坏配置应默认 bypass 而非 panic"
        );
    }

    ///  记忆开关读取语义：文件缺失 / 损坏 / 缺字段 → None（全开，门禁不弄挂聊天）；
    /// 显式关闭的块才生效。走可测内核（纯路径参数），不碰 mock app 的共享数据目录。
    #[test]
    fn read_memory_control_defaults_none_and_honors_explicit_block() {
        use crate::memory::MemoryControl;
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("bot-config.json");
        // 文件不存在 → None（全开）
        assert_eq!(read_memory_control_at(&p), None);
        // 缺字段（老配置）→ None
        std::fs::write(&p, r#"{"baseUrl":"https://api.example.com/v1"}"#).unwrap();
        assert_eq!(read_memory_control_at(&p), None);
        // 显式关闭块 → 原样带出
        std::fs::write(
            &p,
            r#"{"memoryControl":{"injectionEnabled":false,"autoWriteEnabled":true}}"#,
        )
        .unwrap();
        assert_eq!(
            read_memory_control_at(&p),
            Some(MemoryControl {
                injection_enabled: false,
                auto_write_enabled: true,
                auto_extract: "off".into(),
            })
        );
        // 半字段 → serde default 补全缺的字段（全开）
        std::fs::write(&p, r#"{"memoryControl":{"injectionEnabled":false}}"#).unwrap();
        assert_eq!(
            read_memory_control_at(&p),
            Some(MemoryControl {
                injection_enabled: false,
                auto_write_enabled: true,
                auto_extract: "off".into(),
            })
        );
        // 空对象 → 全开；显式 null → None（= 无控制）
        std::fs::write(&p, r#"{"memoryControl":{}}"#).unwrap();
        assert_eq!(read_memory_control_at(&p), Some(MemoryControl::default()));
        std::fs::write(&p, r#"{"memoryControl":null}"#).unwrap();
        assert_eq!(read_memory_control_at(&p), None);
        // JSON 损坏 → None（门禁不 panic）
        std::fs::write(&p, "{not json").unwrap();
        assert_eq!(read_memory_control_at(&p), None, "损坏配置应全开而非 panic");
    }

    /// 三个轻量读取器共用一个内核（`with_config`），失败语义必须一致：
    /// 同一个坏文件上，三者各自回到文档承诺的默认值，不得有一个 panic、
    /// 也不得有一个比另外两个更「聪明」——那正是合并前各写一份的漂移点。
    #[test]
    fn lightweight_readers_share_one_failure_semantics() {
        use crate::memory::{MemoryControl, MemoryTuning};
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("bot-config.json");
        // 文件缺失
        assert_eq!(read_memory_control_at(&p), None);
        assert_eq!(read_memory_tuning_at(&p), MemoryTuning::default());
        assert!(read_bypass_llm_switch_at(&p));
        // 同一个坏文件：三者都退回默认值
        std::fs::write(&p, "{not json").unwrap();
        assert_eq!(read_memory_control_at(&p), None);
        assert_eq!(read_memory_tuning_at(&p), MemoryTuning::default());
        assert!(read_bypass_llm_switch_at(&p));
        // 同一份好文件：三者各取自己的字段，互不串味
        std::fs::write(
            &p,
            r#"{"bypassLlmOnPreStepHit":false,"memoryControl":{"injectionEnabled":false},
                "memoryTuning":{"injectionBudgetChars":99999999}}"#,
        )
        .unwrap();
        assert_eq!(
            read_memory_control_at(&p),
            Some(MemoryControl {
                injection_enabled: false,
                ..MemoryControl::default()
            })
        );
        // 超界值被钳到合法区间上沿（不是原值，也不是默认值）
        let budget = read_memory_tuning_at(&p).injection_budget_chars;
        assert!(
            (MemoryTuning::default().injection_budget_chars..=8000).contains(&budget),
            "99999999 应被钳制，实际 {budget}"
        );
        assert!(!read_bypass_llm_switch_at(&p));
    }

    ///  记忆参数读取：缺字段/缺块/损坏 → 默认；超界值 → 钳制。
    #[test]
    fn read_memory_tuning_defaults_and_clamps() {
        use crate::memory::MemoryTuning;
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("bot-config.json");
        // 无文件 / 缺块 / 损坏 → 默认
        assert_eq!(read_memory_tuning_at(&p), MemoryTuning::default());
        std::fs::write(&p, r#"{"baseUrl":"https://api.example.com/v1"}"#).unwrap();
        assert_eq!(read_memory_tuning_at(&p), MemoryTuning::default());
        std::fs::write(&p, "{not json").unwrap();
        assert_eq!(read_memory_tuning_at(&p), MemoryTuning::default());
        // 部分字段 → 缺的补默认；超界 → 钳制
        std::fs::write(
            &p,
            r#"{"memoryTuning":{"topN":99,"capacity":5,"dedupMergeCosine":7}}"#,
        )
        .unwrap();
        let t = read_memory_tuning_at(&p);
        assert_eq!(t.top_n, 10);
        assert_eq!(t.capacity, 100);
        assert_eq!(t.dedup_merge_cosine, 1.0);
        assert_eq!(t.recent_n, 3, "未写的字段补默认");
    }

    // keyring 错误分类纯函数单测

    /// 真实 keychain 在测试环境不可用，用构造的 keyring::Error 注入故障。
    fn platform_failure() -> ::keyring::Error {
        ::keyring::Error::PlatformFailure(Box::new(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "keychain locked",
        )))
    }

    #[test]
    fn read_api_key_keyring_failure_maps_to_keyring_error_variant() {
        // keyring 故障（钥匙串锁定/权限拒绝）→ KeyringError 结构化变体，不走 String 逃生舱
        let err = classify_get_password(Err(platform_failure())).unwrap_err();
        assert_eq!(err.code(), crate::error::CommandErrorCode::KeyringError);
        assert!(err.message().contains("读取 API Key 失败"));
        // error.rs 定义：KeyringError recoverable=false（用户需先解锁 keychain，重试无意义）
        assert!(!err.is_recoverable());
    }

    #[test]
    fn read_api_key_success_passes_value_through() {
        let key = classify_get_password(Ok("sk-test".into())).unwrap();
        assert_eq!(key, "sk-test");
    }

    #[test]
    fn has_api_key_no_entry_is_ok_false() {
        // 「key 不存在」不是故障：Ok(false)，前端显示「未配置 API Key」
        let r = classify_has_key(Err(::keyring::Error::NoEntry)).unwrap();
        assert!(!r);
    }

    #[test]
    fn has_api_key_keyring_failure_not_swallowed_to_false() {
        // keyring 真实故障不得吞成 false（「反复填 key 仍失败无提示」假象）
        let err = classify_has_key(Err(platform_failure())).unwrap_err();
        assert_eq!(err.code(), crate::error::CommandErrorCode::KeyringError);
        assert!(err.message().contains("检查 API Key 失败"));
    }

    #[test]
    fn has_api_key_present_is_ok_true() {
        assert!(classify_has_key(Ok("sk-test".into())).unwrap());
    }

    // Linux secret-service 探测 + 降级明文文件后端

    #[test]
    fn backend_for_selects_plaintext_when_secret_service_down() {
        assert_eq!(backend_for(true), KeyBackend::System);
        assert_eq!(backend_for(false), KeyBackend::PlaintextFile);
    }

    #[test]
    fn secret_service_probe_dbus_addr_or_bus_socket() {
        assert!(
            secret_service_available_with(true, None),
            "有 dbus 地址即可用"
        );
        assert!(
            !secret_service_available_with(false, None),
            "无任何线索 = 不可用"
        );
        let tmp = tempfile::tempdir().unwrap();
        let d = tmp.path().to_str().unwrap();
        assert!(
            !secret_service_available_with(false, Some(d)),
            "XDG_RUNTIME_DIR 无 bus socket = 不可用"
        );
        std::fs::write(tmp.path().join("bus"), b"").unwrap();
        assert!(
            secret_service_available_with(false, Some(d)),
            "XDG_RUNTIME_DIR/bus 存在即可用"
        );
    }

    #[test]
    fn plaintext_write_creates_parent_dirs() {
        let tmp = tempfile::tempdir().unwrap();
        let f = tmp.path().join("nested").join("bot-api-key.txt");
        write_api_key_at(KeyBackend::PlaintextFile, &f, "sk-x", KeySlot::Llm).unwrap();
        assert_eq!(
            read_api_key_at(KeyBackend::PlaintextFile, &f, KeySlot::Llm).unwrap(),
            "sk-x"
        );
    }

    #[test]
    fn fallback_warn_audit_lands_in_bot_log() {
        // 降级告警：WARN 级别 + 事件名 + reason 落 bot.log（write_warn_audit_to）
        let tmp = tempfile::tempdir().unwrap();
        crate::audit::write_warn_audit_to(
            tmp.path(),
            "keyring_fallback_plaintext",
            &[("reason", "secret-service 不可用")],
        );
        let log = std::fs::read_to_string(tmp.path().join("bot.log")).unwrap();
        assert!(
            log.contains("WARN | keyring_fallback_plaintext"),
            "缺 WARN 审计行: {log:?}"
        );
        assert!(log.contains("reason=secret-service 不可用"), "got: {log:?}");
    }

    // 搜索 key 进 keyring

    #[test]
    fn key_slot_keyring_user_and_filename_distinct() {
        // 三个用途的 keyring 条目名 / 降级文件名必须互不相同，且 LLM 保持既有值不变
        assert_eq!(KeySlot::Llm.keyring_user(), "api-key");
        assert_eq!(KeySlot::Llm.plaintext_filename(), "bot-api-key.txt");
        assert_eq!(KeySlot::Tavily.keyring_user(), "tavily_api_key");
        assert_eq!(KeySlot::Tavily.plaintext_filename(), "bot-tavily-key.txt");
        assert_eq!(KeySlot::Brave.keyring_user(), "brave_api_key");
        assert_eq!(KeySlot::Brave.plaintext_filename(), "bot-brave-key.txt");
    }

    #[test]
    fn search_slot_plaintext_backend_roundtrip() {
        // Tavily/Brave 槽位走同一套后端分发（PlaintextFile 注入路径可测）
        let tmp = tempfile::tempdir().unwrap();
        for slot in [KeySlot::Tavily, KeySlot::Brave] {
            let f = tmp.path().join(slot.plaintext_filename());
            assert!(!has_api_key_at(KeyBackend::PlaintextFile, &f, slot).unwrap());
            write_api_key_at(KeyBackend::PlaintextFile, &f, "tvly-x", slot).unwrap();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                assert_eq!(
                    std::fs::metadata(&f).unwrap().permissions().mode() & 0o777,
                    0o600,
                    "搜索 key 降级文件同样必须 0600"
                );
            }
            assert_eq!(
                read_api_key_at(KeyBackend::PlaintextFile, &f, slot).unwrap(),
                "tvly-x"
            );
            assert!(has_api_key_at(KeyBackend::PlaintextFile, &f, slot).unwrap());
            // 覆盖写
            write_api_key_at(KeyBackend::PlaintextFile, &f, "tvly-y", slot).unwrap();
            assert_eq!(
                read_api_key_at(KeyBackend::PlaintextFile, &f, slot).unwrap(),
                "tvly-y"
            );
        }
    }

    #[test]
    fn migrate_slot_migrates_plaintext_to_store() {
        let mut written: Vec<String> = Vec::new();
        let (remaining, migrated) = migrate_search_key_slot(Some("tvly-plain"), false, &mut |k| {
            written.push(k.to_string());
            Ok(())
        });
        assert_eq!(written, vec!["tvly-plain"], "应写入 keyring");
        assert_eq!(remaining, None, "写成功 → 配置字段清掉明文");
        assert!(migrated, "应记迁移");
    }

    #[test]
    fn migrate_slot_does_not_overwrite_existing_store_value() {
        // keyring 已有值（用户可能在别处更新过）→ 不覆盖，直接清明文
        let mut written: Vec<String> = Vec::new();
        let (remaining, migrated) =
            migrate_search_key_slot(Some("tvly-old-plain"), true, &mut |k| {
                written.push(k.to_string());
                Ok(())
            });
        assert!(written.is_empty(), "keyring 已有值时不得覆盖写入");
        assert_eq!(remaining, None, "明文仍应清掉（目标 = 文件不留明文）");
        assert!(!migrated, "未发生写入不算迁移（不记迁移审计）");
    }

    #[test]
    fn migrate_slot_write_failure_keeps_plaintext() {
        // keyring 写失败 → 保留文件明文，下次再试（数据保留优先）
        let (remaining, migrated) = migrate_search_key_slot(Some("tvly-plain"), false, &mut |_| {
            Err("keychain locked".to_string())
        });
        assert_eq!(remaining.as_deref(), Some("tvly-plain"), "写失败保留明文");
        assert!(!migrated);
    }

    #[test]
    fn migrate_slot_no_plaintext_is_idempotent() {
        let (r1, m1) = migrate_search_key_slot(None, false, &mut |_| Ok(()));
        assert_eq!((r1, m1), (None, false));
        // 空串/空白视同无明文
        let (r2, m2) = migrate_search_key_slot(Some("  "), false, &mut |_| Ok(()));
        assert_eq!((r2, m2), (None, false));
    }

    #[test]
    fn write_bot_config_file_strips_all_key_fields() {
        // bot_set_config 双保险回归：前端误把 key 塞进 config 对象也不落明文
        let tmp = tempfile::tempdir().unwrap();
        let cfg = BotConfig {
            api_key: Some("***".into()),
            tavily_key: Some("tvly-plain".into()),
            brave_key: Some("bsa-plain".into()),
            deepseek_key: Some("sk-plain".into()),
            ..Default::default()
        };
        let _g = io::lock_config_write();
        write_bot_config_file_locked(tmp.path(), cfg).unwrap();
        let raw = std::fs::read_to_string(tmp.path().join("bot-config.json")).unwrap();
        assert!(!raw.contains("***"), "LLM key 不得落盘：{raw}");
        assert!(!raw.contains("tvly-plain"), "Tavily key 不得落盘：{raw}");
        assert!(!raw.contains("bsa-plain"), "Brave key 不得落盘：{raw}");
        assert!(!raw.contains("sk-plain"), "DeepSeek key 不得落盘：{raw}");
        // 字段本身也应消失（skip_serializing 永不序列化 + 强制 None）
        let saved: BotConfig = serde_json::from_str(&raw).unwrap();
        assert!(
            saved.api_key.is_none()
                && saved.tavily_key.is_none()
                && saved.brave_key.is_none()
                && saved.deepseek_key.is_none()
        );
    }

    // bot_log_read

    #[test]
    fn read_log_tail_missing_file_returns_placeholder() {
        // 文件不存在 = 日志确实没东西 → Ok 占位文案（前端按「暂无日志」显示）
        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path().join("bot.log");
        assert_eq!(read_log_tail(&p, None).unwrap(), "（暂无日志）");
    }

    #[test]
    fn read_log_tail_io_error_not_swallowed() {
        // 路径是目录 → read_to_string 失败（非 NotFound）→ Err(IoError)，不静默吞
        let tmp = tempfile::tempdir().unwrap();
        let err = read_log_tail(tmp.path(), None).unwrap_err();
        assert_eq!(err.code(), crate::error::CommandErrorCode::IoError);
        assert!(!err.is_recoverable());
    }

    #[test]
    fn read_log_tail_returns_reversed_tail_with_limit() {
        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path().join("bot.log");
        std::fs::write(&p, "l1\nl2\nl3\n").unwrap();
        assert_eq!(read_log_tail(&p, Some(2)).unwrap(), "l3\nl2");
        assert_eq!(read_log_tail(&p, None).unwrap(), "l3\nl2\nl1");
    }

    #[test]
    fn bot_log_read_fail_audit_line_written() {
        // ERROR 审计走 write_error_audit（泛型 Runtime，mock_app 跑同一条生产代码路径）。
        // 读路径必须与生产写入路径一致：probe_log_dir 解析（根治后
        // 在 cargo target 路径下走 app_data_dir，不再用 target/debug/deps）。
        // 删除/读全量共享 bot.log，必须持测试串行锁（与 audit 模块同名用例互斥）
        let _serial = crate::db::lock::lock_or_recover(
            &crate::audit::BOT_LOG_TEST_LOCK,
            "bot::config::mod::BOT_LOG_TEST_LOCK",
        );
        let app = tauri::test::mock_app();
        crate::audit::write_error_audit(app.handle(), "bot_log_read_fail", &[("err", "boom")]);
        // 与 audit.rs:481（write_error_audit）一致：用 probe_log_dir 解析而非
        // current_exe().parent()——后者在 probe_log_dir 根治后不再
        // 命中 target/debug/deps 共享区，会读到旧进程的残留行。
        let log = crate::paths::probe_log_dir(app.handle()).join("bot.log");
        let content = std::fs::read_to_string(&log).unwrap();
        assert!(
            content.contains("bot_log_read_fail"),
            "ERROR 审计行应出现: {content}"
        );
        assert!(content.contains("boom"), "审计行应含 err 信息: {content}");
        let _ = std::fs::remove_file(&log);
    }

    // audit_log free-form 行拆解（桥接后写侧单源在 audit::write_at，
    // 本模块只测拆解口径；写内核行为由 audit.rs 自己的单测覆盖）

    /// 「事件名 | 细节」拆成 (event, detail=...)；事件名空白归一、无分隔整行进事件名
    #[test]
    fn split_freeform_line_names_event_and_detail() {
        let (e, d) = super::audit::split_freeform_line("skill_create | name: x");
        assert_eq!(e, "skill_create");
        assert_eq!(d.as_deref(), Some("name: x"));

        // 多段细节原样保留（只在首个 " | " 切一次）
        let (e2, d2) = super::audit::split_freeform_line("hallucination_guard | kind: a | more");
        assert_eq!(e2, "hallucination_guard");
        assert_eq!(d2.as_deref(), Some("kind: a | more"));

        // 无分隔：整行是事件名（空白归一成 _）
        let (e3, d3) = super::audit::split_freeform_line("plain note line");
        assert_eq!(e3, "plain_note_line");
        assert_eq!(d3, None);

        // 纯空白/空行退回 bot_note（trim 后为空才触发；「 | x」trim 后成
        // 「| x」无分隔，整行归一成事件名——也是合法退化路径）
        let (e4, d4) = super::audit::split_freeform_line(" | only detail");
        assert_eq!(e4, "|_only_detail");
        assert_eq!(d4, None);
        let (e5, d5) = super::audit::split_freeform_line("   ");
        assert_eq!(e5, "bot_note");
        assert_eq!(d5, None);
    }

    /// 桥接端到端：audit_log 落出的行必须是结构化格式（INFO 前缀 + detail=），
    /// 不再是老的裸 free-form 行——bot.log 全部行同一写法从这里保证
    #[test]
    fn audit_log_bridges_to_structured_line() {
        let app = tauri::test::mock_app();
        let _g = crate::audit::BOT_LOG_TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let p = crate::db::data_dir(app.handle()).join("bot.log");
        let _ = std::fs::remove_file(&p);
        super::audit::audit_log(app.handle(), "bridge_probe | value: 1");
        let content = std::fs::read_to_string(&p).unwrap();
        assert!(
            content.contains("INFO | bridge_probe | detail=value: 1"),
            "桥接后必须落结构化行：{content}"
        );
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn split_freeform_line_never_panics_on_dirty_input() {
        // 控制字符 / 超长行 / 非法 UTF-8 边界：拆解必须不 panic（审计路径禁 panic），
        // 事件名恒非空（空退 bot_note）
        for dirty in ["\u{0}\u{7}脏输入 | x", "", " | ", "a", &"长".repeat(500)] {
            let (e, _) = super::audit::split_freeform_line(dirty);
            assert!(!e.is_empty(), "脏输入 {dirty:?} 的事件名不得为空");
            assert!(e.chars().count() <= 64, "事件名必须截 64");
        }
    }

    // base_url 安全判定

    #[test]
    fn base_url_safety_classification() {
        // 安全：https
        assert!(base_url_is_safe("https://api.deepseek.com/v1"));
        // 安全：空（未配置，无可 warn）
        assert!(base_url_is_safe(""));
        assert!(base_url_is_safe("   "));
        // 安全：回环（本地推理服务合法场景）
        assert!(base_url_is_safe("http://localhost:11434/v1"));
        assert!(base_url_is_safe("http://127.0.0.1:8000/v1"));
        assert!(base_url_is_safe("http://[::1]:8080"));
        // 不安全：http 公网 / 内网
        assert!(!base_url_is_safe("http://api.example.com/v1"));
        assert!(!base_url_is_safe("http://192.168.1.10:8000/v1"));
        assert!(!base_url_is_safe("ftp://example.com"));
        // 不安全：前缀匹配时代的绕过变体（host 精确判定后全拒）
        assert!(!base_url_is_safe("http://localhost.evil.com"));
        assert!(!base_url_is_safe("http://127.0.0.1.evil.com"));
        assert!(!base_url_is_safe("http://[::1].evil.com"));
        // 安全：userinfo 不影响连接目标——host 解析后确为回环
        assert!(base_url_is_safe("http://attacker.com@127.0.0.1"));
    }
}
