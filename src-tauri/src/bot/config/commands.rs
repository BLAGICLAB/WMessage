//! Bot 配置模块的 tauri 命令（7 个）+ perm_mode 公开 helper。
//!
//! - `bot_get_config` 设置页读取（含老配置迁移兜底）
//! - `bot_set_config` 设置页保存（key 走 keyring，配置文件强制剥 key）
//! - `bot_set_active_model` 聊天区 🧠 下拉窄口径切 active 模型
//! - `bot_log_read` 设置页读 bot.log 审计日志
//! - `bot_test_connection` 厂商详情页模型行「测试连接」（只判 HTTP 状态）
//! - `perm_mode` 当前授权模式（chat 入口用）

use tauri::AppHandle;

use crate::error::{CommandError, CommandResult};

use super::audit;
use super::io;
use super::keyring;
use super::schema;
use super::types::{
    ActiveModelId, ApiProvider, BotConfig, BotConfigView, ModelsByProvider, PermMode,
};

// perm_mode

/// 当前授权模式（读 bot-config.json；缺文件/缺字段/非法值都回 Ask）
pub fn perm_mode(app: &AppHandle) -> PermMode {
    PermMode::from_cfg(io::load_config(app).perm_mode.as_deref())
}

/// 当前任务卡归档天数（读 bot-config.json；None → 7 默认；钳 1..=365）。
/// migration 兜底归档（run.rs 阶段一）与前端 applyArchiveRule 同源此值，
/// 两侧阈值恒一致（前端经 BotConfigView.archiveAfterDays）。
pub fn archive_after_days(app: &AppHandle) -> u32 {
    super::types::resolve_archive_after_days(io::load_config(app).archive_after_days)
}

// bot_get_config

/// 四个 slot 的钥匙串存在性查询——**只能在 blocking 线程上跑**。
///
/// 钥匙串读在 macOS 上会弹授权框（重建二进制后签名变化 → ACL 失效），
/// 而 SecKeychainFindGenericPassword 是同步阻塞调用：主线程上等弹窗时
/// run loop 停住，WebKit 连首帧都提交不了（实测：DOM 有内容、画面全白、
/// 0% CPU、零错误面、无任何提示）。调用方必须把它放在 spawn_blocking
/// 线程上（见 bot_get_config）。
///
/// 语义：真实故障（钥匙串锁定/权限拒绝）**不吞成「未配置」**，结构化
/// KeyringError 上抛，设置页可提示用户检查 keychain。
fn read_key_status_blocking() -> CommandResult<(bool, bool, bool, bool)> {
    Ok((
        keyring::has_api_key()?,
        // 搜索 key 同策略：真实故障透传 Err，不吞成 false
        keyring::has_search_key(super::types::KeySlot::Tavily)?,
        keyring::has_search_key(super::types::KeySlot::Brave)?,
        keyring::has_search_key(super::types::KeySlot::Deepseek)?,
    ))
}

#[tauri::command]
pub async fn bot_get_config(app: AppHandle) -> CommandResult<BotConfigView> {
    // **整段钥匙串相关的工作（明文 key 迁移 + 4 个 slot 的存在性查询）都搬进
    // blocking 线程池**：钥匙串读在 macOS 上会弹授权框（重建二进制后签名变化 →
    // ACL 失效 → 弹窗等用户点），而 SecKeychainFindGenericPassword 是同步阻塞
    // 调用——在主线程上等弹窗，主线程的 run loop 就停了，WebKit 连首帧都提交
    // 不了（实测：DOM 有内容 19092 字符、画面全白、0% CPU、零错误面、无任何
    // 提示）。移出主线程后弹窗照样弹（用户点一次授权即可），但界面不再冻结。
    let (key_status, cfg) = tauri::async_runtime::spawn_blocking({
        let app = app.clone();
        move || -> CommandResult<((bool, bool, bool, bool), crate::bot::BotConfig)> {
            // 兜底：设置页读配置时也确保无明文残留；迁移幂等可重试，失败记审计不阻断读取
            if let Err(e) = io::migrate_legacy_key(&app) {
                audit::audit_log(
                    &app,
                    &format!(
                        "bot_config.migrate_legacy_key_failed | {}",
                        audit::escape_for_log(&e, 200)
                    ),
                );
            }
            // 兜底：Tavily/Brave 明文 key 同样迁进 keyring；同上记审计不阻断
            if let Err(e) = io::migrate_search_keys(&app) {
                audit::audit_log(
                    &app,
                    &format!(
                        "bot_config.migrate_search_keys_failed | {}",
                        audit::escape_for_log(&e, 200)
                    ),
                );
            }
            Ok((
                read_key_status_blocking()?,
                // 读盘（内含 MCP 机密水合 → 读钥匙串）也在同一条 blocking 线程上：
                // 放回主线程等于把同一把钥匙串读又搬回阻塞路径。
                io::load_config(&app),
            ))
        }
    })
    .await
    .map_err(|e| {
        CommandError::KeyringError(format!("读取 API Key 状态失败（系统凭据存储）：{e}"))
    })??;
    let (has_api_key, has_tavily_key, has_brave_key, has_deepseek_key) = key_status;
    // 老配置（无 models_by_provider、有 base_url/model）在内存里补一份
    // ModelEntry + active_model_id，让设置页能展示出来；不写盘，等用户主动保存
    // 才一并落盘。
    let mut cfg = cfg;
    schema::migrate_legacy_models(&mut cfg);
    // 保证前端拿到永远完整的两协议子字段。
    // get_or_insert_with 保证 cfg.models_by_provider 是 Some；字段 #[serde(default)]
    // 保证反序列化时缺字段补空 Vec。两者联手让前端任何路径都不会拿到 undefined。
    // 前端那 5 处 `?? []` 兑底是最后一道防线。
    let _ = cfg
        .models_by_provider
        .get_or_insert_with(ModelsByProvider::default);
    // 已存 key 的厂商列表：keyring 无法枚举条目，按配置里出现过的厂商名逐个探测。
    // 真实 keyring 故障透传 Err（与 has_api_key 同策略）
    let mut vendor_names: Vec<String> = cfg
        .models_by_provider
        .as_ref()
        .map(|m| {
            m.openai
                .iter()
                .chain(m.anthropic.iter())
                .filter_map(|e| e.vendor.clone())
                .collect()
        })
        .unwrap_or_default();
    vendor_names.sort();
    vendor_names.dedup();
    let mut vendor_keys = Vec::new();
    for v in vendor_names {
        if keyring::has_vendor_key_off_main(v.clone()).await? {
            vendor_keys.push(v);
        }
    }
    Ok(BotConfigView {
        base_url: cfg.base_url,
        model: cfg.model,
        has_api_key,
        bypass_llm_on_pre_step_hit: cfg.bypass_llm_on_pre_step_hit,
        allowed_dirs: cfg.allowed_dirs,
        allowed_domains: cfg.allowed_domains.unwrap_or_default(),
        has_tavily_key,
        tavily_enabled: cfg.tavily_enabled,
        has_brave_key,
        brave_enabled: cfg.brave_enabled,
        has_deepseek_key,
        deepseek_enabled: cfg.deepseek_enabled,
        deepseek_fetch_enabled: cfg.deepseek_fetch_enabled,
        python_timeout_secs: cfg.python_timeout_secs,
        final_selfcheck_round_gap: cfg.final_selfcheck_round_gap,
        selfcheck_model_id: cfg.selfcheck_model_id,
        // 回落成内置默认再给前端：设置页编辑的是「当前生效表」，
        // 让它对着空列表编辑会以为内置词都被人删了
        guard_claim_keywords: cfg
            .guard_claim_keywords
            .clone()
            .unwrap_or_else(crate::bot::registry::default_execution_claim_patterns),
        guard_claim_default_keywords: crate::bot::registry::default_execution_claim_patterns(),
        verifier_retry_max: cfg.verifier_retry_max,
        archive_after_days: cfg.archive_after_days,
        perm_mode: cfg.perm_mode,
        api_provider: cfg.api_provider,
        models_by_provider: cfg.models_by_provider,
        active_model_id: cfg.active_model_id,
        ui_font_size: cfg.ui_font_size,
        memory_consolidation: cfg.memory_consolidation.unwrap_or_default(),
        memory_control: cfg.memory_control,
        memory_tuning: cfg.memory_tuning,
        mcp_servers: cfg.mcp_servers.unwrap_or_default(),
        disabled_vendors: cfg.disabled_vendors,
        no_auth_vendors: cfg.no_auth_vendors,
        vendor_keys,
        verified_vendors: cfg.verified_vendors,
        tool_rules: cfg.tool_rules,
        ui_trusted_apps: cfg.ui_trusted_apps,
    })
}

/// tool_rules 落盘清洗（纯函数单测直打）：tool 名 trim 后非空、action ∈
/// {allow, ask, deny}、同 tool 首条保留（评估本就首中即停，存重复无意义）；
/// 清洗后为空 → None（文件不留空数组）。
/// 目的地白名单清洗：trim / 去空 / 去重（按归一前字面，与评估侧宽松匹配不冲突——
/// 重复条目只是噪声）；空表归一 None。条目合法性（可否 parse 成 host）不在写入侧拦：
/// 编辑到一半的条目报错是噪声，匹配侧对无效条目静默失效。
pub(crate) fn sanitize_allowed_domains(list: Option<Vec<String>>) -> Option<Vec<String>> {
    let list = list?;
    let mut seen = std::collections::HashSet::new();
    let out: Vec<String> = list
        .into_iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty() && seen.insert(s.clone()))
        .collect();
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

pub(crate) fn sanitize_tool_rules(
    rules: Option<Vec<super::types::ToolRule>>,
) -> Option<Vec<super::types::ToolRule>> {
    let rules = rules?;
    let mut seen = std::collections::HashSet::new();
    let mut out: Vec<super::types::ToolRule> = Vec::new();
    for r in rules {
        let tool = r.tool.trim().to_string();
        // dedup 按 trim 后的 tool 名（与评估侧 r.tool != tool 的字面比较一致）
        if tool.is_empty()
            || !matches!(r.action.as_str(), "allow" | "ask" | "deny")
            || !seen.insert(tool.clone())
        {
            continue;
        }
        out.push(super::types::ToolRule {
            tool,
            action: r.action,
        });
    }
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

/// 免鉴权厂商名单清洗（纯函数单测直打）：trim / 去空 / 去重（trim 后字面）。
/// 判定侧（keyring::vendor_is_no_auth / resolve_model_override）按 trim 后字面
/// 比较，这里不归一大小写——「Ollama」与「ollama」视为两个名字，用户填哪个、
/// 厂商条目就叫哪个，改名后名单失效是可见行为（探活不再匿名转正）。
pub(crate) fn sanitize_no_auth_vendors(list: Vec<String>) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    list.into_iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty() && seen.insert(s.clone()))
        .collect()
}

/// 写了 key 的厂商同步移出免鉴权名单（互斥，纯函数单测直打）：
/// 填 key 表达的就是「这厂商要鉴权」，名单残留会让新 key 永远发不出去
/// （免鉴权判定先于 key 读取）。
fn drop_vendor_from_no_auth(list: Vec<String>, vendor: &str) -> Vec<String> {
    list.into_iter().filter(|x| x != vendor).collect()
}

/// UI 自动化信任应用名单清洗（纯函数单测直打）：trim / 去空 / 去重（trim 后字面）。
/// 判定侧（bot_ui::app_is_trusted_in）按 trim 后字面精确比较（大小写敏感）——
/// 应用名来自系统枚举，窗口标题会变但 app 名稳定；填错了等同于没加（弹窗照旧），
/// 不会误放行别的应用。
pub(crate) fn sanitize_ui_trusted_apps(list: Vec<String>) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    list.into_iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty() && seen.insert(s.clone()))
        .collect()
}

// bot_set_config

/// 触发词表防丢（纯函数，单测直打）：incoming 为 None 说明前端这次**没带**
/// 这个字段（整体替换写的老毛病），盘上有值就留着。
///
/// 只挡「漏传」，不挡「清空」——用户显式存空数组（Some(vec![])）是关掉
/// 执行类触发器，语义是另一回事，照写不误。
pub(crate) fn preserve_guard_keywords(incoming: &mut BotConfig, disk: &BotConfig) {
    if incoming.guard_claim_keywords.is_none() {
        incoming.guard_claim_keywords = disk.guard_claim_keywords.clone();
    }
}

/// 设置页整体替换写不丢「设置页无编辑入口」的字段（纯函数，单测直打）：
/// **盘上值权威**。
///
/// 这四个字段前端视图与保存载荷里都没有：
/// - `final_selfcheck_round_gap` / `selfcheck_model_id` / `verifier_retry_max`
///   —— 只归终稿自检链路读改，设置页没有输入框；
/// - `mcp_servers` —— 由 MCP 面板的 mcp_server_* 命令单独落盘，
///   设置页碰它就等于「改任何一个开关顺手清空所有 MCP 服务器」。
///
/// 盘上值写入时已钳制过，回填不再二次钳制。
pub(crate) fn preserve_non_ui_fields(incoming: &mut BotConfig, disk: &BotConfig) {
    incoming.final_selfcheck_round_gap = disk.final_selfcheck_round_gap;
    incoming.selfcheck_model_id = disk.selfcheck_model_id.clone();
    incoming.verifier_retry_max = disk.verifier_retry_max;
    incoming.mcp_servers = disk.mcp_servers.clone();
}

/// 保存配置。api_key / tavily_key / brave_key / deepseek_key / vendor_key
/// 几个顶层参数同语义：
/// Some(非空) 写入系统凭据存储并覆盖；None/空串不动已存的 key。
/// （Tavily/Brave/DeepSeek key 与主 key 同模式，不落配置文件；
/// vendor_key 按厂商名分条目存储——厂商页一厂一 key）
#[derive(serde::Deserialize)]
pub struct VendorKeyParam {
    pub vendor: String,
    pub key: String,
}

/// 可用性失效（纯函数，单测直打）：已验证厂商名单剔除三类——
/// 1) key 被本次保存覆盖的厂商（新 key 未验证过）；
/// 2) 配置里已消失的厂商（删除厂商/重命名）；
/// 3) 条目签名（协议 + Base URL）集合变了的厂商——改 URL、换协议搬移、
///    增删条目都体现为集合差异；集合无序（BTreeSet），条目顺序变化不误剔。
pub(crate) fn prune_verified_vendors(
    incoming: &mut BotConfig,
    disk: &BotConfig,
    key_overwritten: Option<&str>,
) {
    // 厂商 → 条目签名集合：(协议, base_url) 无序去重
    fn sig_sets(
        cfg: &BotConfig,
    ) -> std::collections::BTreeMap<String, std::collections::BTreeSet<(String, String)>> {
        let mut m: std::collections::BTreeMap<
            String,
            std::collections::BTreeSet<(String, String)>,
        > = Default::default();
        if let Some(mbp) = &cfg.models_by_provider {
            for (proto, list) in [("openai", &mbp.openai), ("anthropic", &mbp.anthropic)] {
                for e in list {
                    if let Some(v) = &e.vendor {
                        m.entry(v.clone())
                            .or_default()
                            .insert((proto.to_string(), e.base_url.clone()));
                    }
                }
            }
        }
        m
    }
    let new_sigs = sig_sets(incoming);
    let old_sigs = sig_sets(disk);
    incoming.verified_vendors.retain(|v| {
        if Some(v.as_str()) == key_overwritten {
            return false;
        }
        match (new_sigs.get(v), old_sigs.get(v)) {
            (Some(n), Some(o)) => n == o,
            _ => false,
        }
    });
}

/// Agent 运行参数落盘前钳制（None = 内置默认不动）。
///
/// 边界单源：bot::params clamp_* / py::runtime::clamp_timeout_secs，与读侧
/// resolver 共用同一组数字——写侧钳过的值就是运行时生效的值，设置页显示的
/// 与实际跑的是同一个数。
///
/// 单独成函数是为了能单测：`bot_set_config` 要 AppHandle，测不到里面这一段。
fn clamp_agent_params(config: &mut BotConfig) {
    // Python 执行超时：运行期钳在 py::runtime::resolve_timeout_with_cap，但那条只在
    // **执行时**生效——写侧不钳的话设置页写下去 10000、显示 10000、实际跑 300。
    // 写侧用同一个上界钳一遍（边界仍是 py::runtime 那一个常量）。
    config.python_timeout_secs = config
        .python_timeout_secs
        .map(crate::py::runtime::clamp_timeout_secs);
    // final 自检间隔（0..=100）与 verifier 重试（0..=2）：流程键保留为
    // bot-config.json 手改项，写侧钳一遍保证落盘值 = 生效值。
    config.final_selfcheck_round_gap = config
        .final_selfcheck_round_gap
        .map(|n| n.clamp(0, crate::bot::constants::FINAL_SELFCHECK_ROUND_GAP_CAP));
    config.verifier_retry_max = config
        .verifier_retry_max
        .map(crate::bot::params::clamp_verifier_retry_max);
}

#[tauri::command]
pub(crate) async fn bot_set_config(
    app: AppHandle,
    config: BotConfig,
    api_key: Option<String>,
    tavily_key: Option<String>,
    brave_key: Option<String>,
    deepseek_key: Option<String>,
    vendor_key: Option<VendorKeyParam>,
) -> CommandResult<()> {
    let mut keys_written: Vec<(&'static str, String)> = Vec::new();
    if let Some(k) = api_key {
        let k = k.trim();
        if !k.is_empty() {
            keyring::write_api_key_off_main(k.to_string()).await?;
            keys_written.push(("slot", "llm".into()));
        }
    }
    let mut key_overwritten: Option<String> = None;
    if let Some(vk) = vendor_key {
        let (v, k) = (vk.vendor.trim(), vk.key.trim());
        if !v.is_empty() && !k.is_empty() {
            keyring::write_vendor_key_off_main(v.to_string(), k.to_string()).await?;
            key_overwritten = Some(v.to_string());
            keys_written.push(("slot", format!("vendor:{}", v)));
        }
    }
    for (slot, key) in [
        (super::types::KeySlot::Tavily, tavily_key),
        (super::types::KeySlot::Brave, brave_key),
        (super::types::KeySlot::Deepseek, deepseek_key),
    ] {
        if let Some(k) = key {
            let k = k.trim();
            if !k.is_empty() {
                keyring::write_search_key_off_main(slot, k.to_string()).await?;
                keys_written.push(("slot", slot.keyring_user().into()));
            }
        }
    }
    // 文件里只留非敏感配置，各明文 key 槽位（api/tavily/brave/deepseek）在写盘
    // 路径强制剥除（双保险：前端误把 key 塞进 config 对象也不落明文）
    // 新结构（models_by_provider + active_model_id）落盘前回填
    // base_url/model/api_provider 三个派生字段——bot_model_loop 只看老字段。
    let mut config = config;
    schema::derive_legacy_fields_from_active(&mut config);
    // 归档天数落盘前钳制（None 保留 = 默认 7；Some(0)/超界钳到 1..=365）
    config.archive_after_days = config
        .archive_after_days
        .map(|n| n.clamp(1, super::types::MAX_ARCHIVE_DAYS));
    // Agent 运行参数落盘前钳制（None = 内置默认不动；与 archive 同款）——
    // 边界单源：bot::params clamp_*，与读侧 resolver 共用
    clamp_agent_params(&mut config);
    // 终稿自检间隔落盘前钳制（0..=100：0 = 关闭；上限放宽到 100 留充足调整空间，
    // 真实触发频率受 final_text 字数 / function_calls / round gap 共同约束）
    config.final_selfcheck_round_gap = config
        .final_selfcheck_round_gap
        .map(|n| n.clamp(0, crate::bot::constants::FINAL_SELFCHECK_ROUND_GAP_CAP));
    // 侧调模型条目 id：trim + 空串归一 None（设置页清空输入框 = 关闭侧调）
    config.selfcheck_model_id = config
        .selfcheck_model_id
        .take()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    // verifier 重试上限落盘前钳制（0..=VERIFIER_RETRY_MAX_CAP：0 = 不重试；上限 2
    // 防止无限循环烧 token——重试烧完仍失败的任务属于硬阻塞，如实汇报比继续烧省）
    config.verifier_retry_max = config
        .verifier_retry_max
        .map(crate::bot::params::clamp_verifier_retry_max);
    // tool_rules 清洗——空 tool 名/非法 action/重复 tool 剔除；空表归一 None
    config.tool_rules = sanitize_tool_rules(config.tool_rules.take());
    // 目的地白名单清洗：trim / 去空 / 去重；空表归一 None（与 tool_rules 同款）
    config.allowed_domains = sanitize_allowed_domains(config.allowed_domains.take());
    // 免鉴权厂商名单清洗：trim / 去空 / 去重（空 Vec 合法 = 全部厂商要求 key）
    config.no_auth_vendors = sanitize_no_auth_vendors(config.no_auth_vendors);
    // UI 自动化信任应用名单清洗：trim / 去空 / 去重（空 Vec 合法 = 全部应用要确认）
    config.ui_trusted_apps = sanitize_ui_trusted_apps(config.ui_trusted_apps);
    // 写了 key 的厂商同步移出免鉴权名单（互斥）：填 key 表达的就是「这厂商要鉴权」，
    // 名单残留会让新 key 永远发不出去（免鉴权判定先于 key 读取）
    if let Some(v) = key_overwritten.as_deref() {
        config.no_auth_vendors = drop_vendor_from_no_auth(config.no_auth_vendors, v);
    }
    // 前端整体替换写不丢「设置页无编辑入口」的字段。读盘回填必须与写**同锁**
    //（评审 HIGH：无锁 load → 有锁 write 之间 persist_last_run 等并发写会被
    // 本写覆盖——丢更新窗口）；write_bot_config_file 自带加锁不可重入，走 _locked 变体
    let _g = super::io::lock_config_write();
    // MCP env/headers 机密迁移先于读取与写盘：skip_serializing 使任何写回都会
    // 把文件里未迁移的明文剥掉，keyring 无副本即永久丢失——迁移失败中止本次写
    //（明文原样保留，与 mcp::commands::with_locked_config 同口径）
    super::io::migrate_mcp_server_secrets_locked(&app).map_err(CommandError::from)?;
    let disk = super::io::load_config(&app);
    preserve_guard_keywords(&mut config, &disk);
    preserve_non_ui_fields(&mut config, &disk);
    prune_verified_vendors(&mut config, &disk, key_overwritten.as_deref());
    // 配置与 key 的变更必须留痕（此前全程零审计）：事后要查得到「配置什么时候
    // 被谁改的、key 什么时候被写过」。只记槽名 / 厂商名 / 模型计数，
    // key 本体一个字节都不落日志。摘要先取（config 马上要 move 进写盘）。
    let (n_openai, n_anthropic) = config
        .models_by_provider
        .as_ref()
        .map(|m| (m.openai.len(), m.anthropic.len()))
        .unwrap_or((0, 0));
    let active = config
        .active_model_id
        .as_ref()
        .map(|a| {
            a.openai
                .clone()
                .or_else(|| a.anthropic.clone())
                .unwrap_or_default()
        })
        .unwrap_or_default();
    super::io::write_bot_config_file_locked(&crate::db::data_dir(&app), config)?;
    // 配置一变，按它发出去的会话授权就不能再信（白名单/provider/MCP/授权档都变了）
    crate::bot_web::invalidate_grants();
    let mut kv: Vec<(&'static str, String)> = vec![
        ("models_openai", n_openai.to_string()),
        ("models_anthropic", n_anthropic.to_string()),
        ("active", active),
    ];
    kv.extend(keys_written);
    crate::audit::write_event(&app, crate::audit::AuditLevel::Info, "config.saved", &kv);
    Ok(())
}

// bot_set_active_model

/// 纯逻辑（单测锚点）：校验 model_id 存在于**任一协议**的模型列表并置为 active。
/// 聊天区 🧠 下拉双协议同列展示：命中**另一协议**的模型 → 连协议一起切
/// （api_provider + 该协议的 active_model_id），derive 老字段自然跟随新协议。
/// 列表为空 / id 两边都不在（已删除）→ InvalidArgument 响亮失败，
/// 不静默回退到 first——用户点的是哪一个就该切哪一个。
pub(crate) fn apply_active_model_switch(cfg: &mut BotConfig, model_id: &str) -> CommandResult<()> {
    let mbp = cfg
        .models_by_provider
        .get_or_insert_with(ModelsByProvider::default);
    let in_openai = mbp.openai.iter().any(|e| e.id == model_id);
    let in_anthropic = mbp.anthropic.iter().any(|e| e.id == model_id);
    if !in_openai && !in_anthropic {
        return Err(CommandError::InvalidArgument {
            field: "modelId".into(),
            value: model_id.into(),
            reason: "模型 id 不在任一协议的模型列表中".into(),
        });
    }
    // 目标条目带厂商且未通过连接测试 → 拒绝切换（与请求侧 ensure_vendor_verified
    // 同一不变量：active 只指向已验证厂商；聊天下拉已过滤，这里兜非下拉入口）
    let target_vendor = mbp
        .openai
        .iter()
        .chain(mbp.anthropic.iter())
        .find(|e| e.id == model_id)
        .and_then(|e| e.vendor.clone());
    schema::ensure_vendor_verified(target_vendor.as_deref(), &cfg.verified_vendors)
        .map_err(CommandError::from)?;
    // 跨协议命中 → 协议跟着模型走（id 是前端 UUID，两边同时命中理论不可达；
    // 真发生则保持当前协议不动，防御处理）
    if in_anthropic && !in_openai {
        cfg.api_provider = Some(ApiProvider::Anthropic.as_str().into());
    } else if in_openai && !in_anthropic {
        cfg.api_provider = Some(ApiProvider::Openai.as_str().into());
    }
    let provider = ApiProvider::from_cfg(cfg.api_provider.as_deref());
    let active = cfg
        .active_model_id
        .get_or_insert_with(ActiveModelId::default);
    match provider {
        ApiProvider::Openai => active.openai = Some(model_id.into()),
        ApiProvider::Anthropic => active.anthropic = Some(model_id.into()),
    }
    Ok(())
}

/// 窄口径切换 active 模型（聊天区 🧠 下拉专用）：读盘上最新配置（单一事实源），
/// 只动目标协议的 active_model_id（双协议同列：跨协议选中时连 api_provider
/// 一起切），派生 base_url/model 老字段后落盘。
/// **不做整份配置写回**——避免前端旧快照覆盖设置页并发修改的字段（白名单/开关等）。
/// key 相关路径完全不触碰。返回切换后的 BotConfigView，前端免二次读取。
#[tauri::command]
pub(crate) async fn bot_set_active_model(
    app: AppHandle,
    model_id: String,
) -> CommandResult<BotConfigView> {
    // 读改写全程持 CONFIG_WRITE_LOCK——与 bot_set_config 同锁，消除并发丢更新
    let _g = io::lock_config_write();
    // MCP env/headers 机密迁移先于读取与写盘：skip_serializing 写回即剥明文，
    // keyring 无副本即永久丢失——迁移失败中止本次写
    io::migrate_mcp_server_secrets_locked(&app).map_err(CommandError::from)?;
    let mut cfg = io::load_config(&app);
    schema::migrate_legacy_models(&mut cfg);
    // 切换前的 active 记下来给审计：事后要查得到「active 从哪切到哪」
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
    apply_active_model_switch(&mut cfg, &model_id)?;
    schema::derive_legacy_fields_from_active(&mut cfg);
    let new_provider = ApiProvider::from_cfg(cfg.api_provider.as_deref())
        .as_str()
        .to_string();
    io::write_bot_config_file_locked(&crate::db::data_dir(&app), cfg)?;
    // active 模型切换会换 provider base_url——信任域变了，会话授权随之失效
    crate::bot_web::invalidate_grants();
    crate::audit::write_event(
        &app,
        crate::audit::AuditLevel::Info,
        "config.active_switched",
        &[
            ("from", prev_active),
            ("to", model_id.clone()),
            ("provider", new_provider),
            ("prev_provider", prev_provider),
        ],
    );
    // bot_get_config 内 migrate_legacy_key/migrate_search_keys 会再取同一把非重入
    // CONFIG_WRITE_LOCK——必须先放本函数的写锁再读，否则必然自锁死。
    drop(_g);
    bot_get_config(app).await
}

/// 授权模式落盘的纯函数：只认 ask/yolo 两个合法值，退役值（strict/auto）与
/// 非法值按 Ask 归一（与 `PermMode::from_cfg` 同口径——安全默认偏严，
/// 不因为前端传了脏值就放宽成 yolo）。
pub(crate) fn apply_perm_mode(cfg: &mut BotConfig, mode: &str) -> PermMode {
    let m = PermMode::from_cfg(Some(mode));
    cfg.perm_mode = Some(m.as_str().to_string());
    m
}

/// 窄口径改授权模式（聊天区 🛡 下拉专用）：读盘上最新配置（单一事实源），
/// 只动 perm_mode 一个字段后落盘。
/// **不做整份配置写回**——与 bot_set_active_model 同理：整份回写会用前端旧快照
/// 覆盖设置页并发修改的字段（白名单/开关/密钥开关等）。
/// key 相关路径完全不触碰。返回更新后的 BotConfigView，前端免二次读取。
#[tauri::command]
pub(crate) async fn bot_set_perm_mode(
    app: AppHandle,
    mode: String,
) -> CommandResult<BotConfigView> {
    // 读改写全程持 CONFIG_WRITE_LOCK——与 bot_set_config / bot_set_active_model
    // 同锁，消除并发丢更新
    let _g = io::lock_config_write();
    // MCP env/headers 机密迁移先于读取与写盘：skip_serializing 写回即剥明文，
    // keyring 无副本即永久丢失——迁移失败中止本次写
    io::migrate_mcp_server_secrets_locked(&app).map_err(CommandError::from)?;
    let mut cfg = io::load_config(&app);
    let applied = apply_perm_mode(&mut cfg, &mode);
    io::write_bot_config_file_locked(&crate::db::data_dir(&app), cfg)?;
    // 授权档变化直接改变目的地判定行为（yolo↔ask），会话授权不再可信
    crate::bot_web::invalidate_grants();
    crate::audit::write_event(
        &app,
        crate::audit::AuditLevel::Info,
        "bot.perm_mode_set",
        &[("mode", applied.as_str().to_string())],
    );
    // bot_get_config 内的 migrate_* 会再取同一把非重入 CONFIG_WRITE_LOCK——
    // 必须先放写锁再读，否则必然自锁死。
    drop(_g);
    bot_get_config(app).await
}

/// 清除指定厂商的 API Key（keyring 条目按厂商名分存）；
/// 先把厂商移出已验证名单（配置落盘成功）再删 key——顺序保证失败时
/// fail-closed（宁可用不了，不留「key 没了但还显示已验证」的假绿）。
/// 残余中间态（第二步删 key 失败）：名单已移除但 key 还在，用户会看到报错，
/// 下次 test_connection 会凭仍可读的 key 重新验证回绿——失败方向与
/// fail-closed 一致且可重试恢复，不改先移名单后删 key 的次序。
#[tauri::command]
pub(crate) async fn bot_clear_vendor_key(app: AppHandle, vendor: String) -> CommandResult<()> {
    let vendor = vendor.trim();
    super::io::update_config_file(&app, |cfg| {
        cfg.verified_vendors.retain(|v| v != vendor);
    })?;
    keyring::delete_vendor_key_off_main(vendor.to_string()).await
}

/// 记忆检索参数读取（memoryTuning；已过 clamped，前端只见合法值）
#[tauri::command]
pub(crate) fn memory_tuning_get(app: AppHandle) -> CommandResult<crate::memory::MemoryTuning> {
    Ok(io::read_memory_tuning(&app))
}

/// 记忆检索参数写回（None = 移除配置块回落默认；写入前服务端 clamped 兜底）
#[tauri::command]
pub(crate) fn memory_tuning_set(
    app: AppHandle,
    tuning: Option<crate::memory::MemoryTuning>,
) -> CommandResult<()> {
    io::write_memory_tuning_at(&io::config_path(&app), tuning).map_err(CommandError::from)
}

#[cfg(test)]
/// bot_set_config 的「盘上值回填」测试。回填的是前端整体替换写碰不到、
/// 但又不能被整体替换写清掉的字段：设置页无编辑入口的配置项与
/// 触发词表（前端有入口，所以只挡漏传、不挡显式清空）。
mod preserve_tests {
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
            verifier_retry_max: Some(2),
            mcp_servers: Some(vec![srv("srv-a"), srv("srv-b")]),
            ..Default::default()
        };
        // 前端整体替换写：这些字段一个都没带
        let mut incoming = BotConfig::default();

        preserve_non_ui_fields(&mut incoming, &disk);

        assert_eq!(incoming.final_selfcheck_round_gap, Some(7));
        assert_eq!(incoming.selfcheck_model_id.as_deref(), Some("m-selfcheck"));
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
}

// bot_test_connection

/// 连接测试结果（厂商详情页模型行插头按钮）：只判 HTTP 状态，不解析 body。
/// ok = 2xx；非 2xx（401/403 等）→ ok:false + status；网络错/超时 → ok:false + error。
/// status/error 为 None 时不序列化，前端按字段有无区分失败类别。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionTestResult {
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// 可测内核（注入 client + key，不碰 AppHandle/keyring，集成测试直打）：
/// 探活路径按协议归一化——openai → GET {base}/models；anthropic →
/// POST {base}/v1/messages 发空 JSON 体（路径归一复用 anthropic_messages_url）：
/// Anthropic 兼容端点不保证提供 /v1/models（DeepSeek 的 /anthropic 就没有，
/// GET 必 404），/v1/messages 是协议里唯一必有的路由；空体在参数校验层被拒，
/// 不会计费。判读（仅 anthropic 放宽）：2xx，或 4xx 中非 401/403/404 → 端点通
///（400/422 = 路由在但空体不合法，429 = 限流同样证明路由在且服务活着）；
/// 401/403 = 鉴权失败、404 = 路径错、5xx = 服务端错，均如实失败。
/// openai 分支维持只认 2xx（兼容端点都有 /models，无需放宽）。
/// 鉴权：openai → Authorization: Bearer；anthropic → x-api-key + anthropic-version
///（apply_anthropic_auth）。有 key 才带鉴权头（部分代理 /models 免鉴权）。
/// 5s 超时（连接测试是前台交互，不能让慢厂商挂住 UI）。
pub async fn probe_connection(
    client: &reqwest::Client,
    base_url: &str,
    api_format: &str,
    api_key: &str,
) -> ConnectionTestResult {
    let anthropic = api_format == "anthropic";
    let url = if anthropic {
        crate::bot_anthropic::anthropic_messages_url(base_url)
    } else {
        let b = base_url.trim_end_matches('/');
        // 误粘完整端点的填法先剥掉端点尾段，否则探测路径叠成 /chat/completions/models
        let b = b
            .strip_suffix("/v1/messages")
            .or_else(|| b.strip_suffix("/messages"))
            .or_else(|| b.strip_suffix("/chat/completions"))
            .unwrap_or(b);
        format!("{b}/models")
    };
    let key = api_key.trim();
    let mut req = if anthropic {
        client.post(&url).json(&serde_json::json!({}))
    } else {
        client.get(&url)
    };
    if !key.is_empty() {
        req = if anthropic {
            crate::bot_anthropic::apply_anthropic_auth(req, key)
        } else {
            req.header("Authorization", format!("Bearer {key}"))
        };
    }
    match req.timeout(std::time::Duration::from_secs(5)).send().await {
        Ok(resp) => {
            let status = resp.status();
            let code = status.as_u16();
            let ok = if anthropic {
                status.is_success()
                    || ((400..500).contains(&code) && !matches!(code, 401 | 403 | 404))
            } else {
                status.is_success()
            };
            ConnectionTestResult {
                ok,
                status: Some(code),
                error: None,
            }
        }
        Err(e) => ConnectionTestResult {
            ok: false,
            status: None,
            error: Some(e.to_string()),
        },
    }
}

/// 探活结果的**转正判据**（纯函数，单测直打）：
///
/// - 没带鉴权（厂商没配 key）时，2xx 只说明端点通着，不说明 key 有效——
///   不能凭它把厂商转成「已验证」（转正后请求侧会拿主 key 打这个 base_url）；
/// - 例外：免鉴权厂商（本地模型服务，在 `no_auth_vendors` 名单）请求侧本来
///   就不带鉴权，匿名 2xx 验证的正是要发的东西 → **匿名即转正**。
fn probe_promotes_vendor(probe_ok: bool, authenticated: bool, no_auth: bool) -> bool {
    probe_ok && (authenticated || no_auth)
}

/// 匿名探活的「未配 key」提示（纯函数，单测直打）：普通厂商匿名 2xx 只证明
/// 端点通着不算验证通过，要给出「去填 key」的可行动提示；免鉴权厂商
///（本地模型服务）匿名就是它的正常鉴权形态，**没有**这个提示。
/// 返回 None = 探活结果原样返回。
fn anon_probe_hint(vendor: Option<&str>, no_auth: bool) -> Option<String> {
    if no_auth {
        return None;
    }
    Some(match vendor {
        Some(v) => format!(
            "厂商「{v}」还没配 API Key：本次只探了端点连通性（未带鉴权），不算连接测试通过。请先在厂商页填该厂商的 Key。"
        ),
        None =>
            "全局还没配 API Key：本次只探了端点连通性（未带鉴权），不算连接测试通过。请先在设置里填全局主 Key。"
                .to_string(),
    })
}

/// 厂商详情页模型行「测试连接」（参照 open-webui POST /verify）：
/// key 从系统凭据存储读：传了 vendor 时该厂商的厂商级 key 优先，没配过才回落
/// 全局主 key；厂商 keyring 真实故障（钥匙串锁定/权限拒绝）上抛 KeyringError，
/// 不静默拿全局 key 去探测（会报出误导性的「厂商鉴权失败」401）。
/// 全局主 key 读不到（未配置 / 故障）按无 key 探活——无 key 时厂商会回 401，
/// 状态如实返回。
/// 免鉴权厂商（本地模型服务，在 no_auth_vendors 名单）：匿名探活就是正常形态，
/// 匿名 2xx 即转正——请求侧对这些厂商同样不带鉴权头，匿名探活验证的就是
/// 请求侧真正要发的东西。
/// 结果落盘可用性：ok → 厂商进 verified_vendors（设置页绿点 + 聊天下拉放行），
/// 失败 → 移出；写盘失败记审计，不阻断测试结果的返回。
#[tauri::command]
pub async fn bot_test_connection(
    app: AppHandle,
    base_url: String,
    api_format: String,
    vendor: Option<String>,
) -> CommandResult<ConnectionTestResult> {
    use crate::bot_model_loop::shared_llm_client;

    let vendor = vendor
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_string);
    // 免鉴权名单以盘上配置为准（探活是用户刚点了保存之后的动作，
    // 盘上值就是刚保存的名单；trim 口径与 sanitize 一致）
    let no_auth = match &vendor {
        Some(v) => io::load_config(&app)
            .no_auth_vendors
            .iter()
            .any(|x| x.trim() == v.as_str()),
        None => false,
    };
    // 探活带哪个 key：厂商页用该厂商自己的 key；厂商没配 key 就**不带鉴权**探，
    // 不借用全局主 key——探的 base_url 是用户填的（可能指向任何第三方），
    // 把主 key 发过去等于把它交出去。无厂商的老条目用全局主 key。
    let vendor_key = match &vendor {
        Some(v) => Some(keyring::read_vendor_key_off_main(v.to_string()).await?),
        None => None,
    };
    let global_key = tauri::async_runtime::spawn_blocking(keyring::read_api_key)
        .await
        .map_err(|e| CommandError::KeyringError(format!("读取 API Key 失败（系统凭据存储）：{e}")))?
        .unwrap_or_default();
    let key = match keyring::probe_auth(
        vendor.as_deref(),
        vendor_key.as_deref(),
        global_key.as_str(),
    ) {
        keyring::ProbeAuth::WithKey(k) => k,
        keyring::ProbeAuth::Anonymous => String::new(),
    };
    let authenticated = !key.trim().is_empty();
    let r = probe_connection(shared_llm_client(), &base_url, &api_format, &key).await;
    let verified = probe_promotes_vendor(r.ok, authenticated, no_auth);
    if let Some(v) = vendor.as_deref() {
        let ok = verified;
        if let Err(e) = super::io::update_config_file(&app, |cfg| {
            if ok {
                if !cfg.verified_vendors.iter().any(|x| x == v) {
                    cfg.verified_vendors.push(v.to_string());
                }
            } else {
                cfg.verified_vendors.retain(|x| x != v);
            }
        }) {
            // 写盘失败 = 验证态没落盘（下次启动回到未验证）：记审计，不回改测试结果
            super::audit::audit_log(
                &app,
                &format!(
                    "bot_config.verified_vendors_persist_failed | {}",
                    super::audit::escape_for_log(&e.to_string(), 200)
                ),
            );
        }
    }
    // 未配 key：如实说清「这次只探了连通性」，别报「连接测试通过」。
    // 无厂商的老条目与厂商条目分开说——unwrap_or_default 会把空厂商名
    // 拼进「厂商「」还没配 API Key」，指路方向也是错的（该配全局 key）。
    // 免鉴权厂商没有这道提示（匿名转正即成功）。
    if r.ok && !authenticated {
        if let Some(hint) = anon_probe_hint(vendor.as_deref(), no_auth) {
            return Ok(ConnectionTestResult {
                ok: false,
                status: r.status,
                error: Some(hint),
            });
        }
    }
    Ok(r)
}

#[cfg(test)]
mod test_connection_tests {
    use super::ConnectionTestResult;

    #[test]
    fn result_serializes_camel_case_and_skips_none() {
        let ok = ConnectionTestResult {
            ok: true,
            status: Some(200),
            error: None,
        };
        let json = serde_json::to_string(&ok).unwrap();
        assert_eq!(json, r#"{"ok":true,"status":200}"#);

        let err = ConnectionTestResult {
            ok: false,
            status: None,
            error: Some("boom".into()),
        };
        let json = serde_json::to_string(&err).unwrap();
        assert_eq!(json, r#"{"ok":false,"error":"boom"}"#);
    }
}

/// boot 期钥匙串读必须离开主线程：SecKeychainFindGenericPassword 是同步阻塞
/// 调用，主线程上等授权弹窗 → run loop 停 → WebKit 提交不了首帧 → 白屏
/// （实测：DOM 有内容、画面全白、0% CPU、零错误面）。命令改 async +
/// spawn_blocking 后，弹窗照弹但界面不冻结。
///
/// 钉结构两件事：①命令体**不裸调**钥匙串查询（只能经
/// read_key_status_blocking，那处已注明必须在 blocking 线程上跑）；
/// ②读盘（内含 MCP 机密水合 → 读钥匙串）在 spawn_blocking 闭包内。
#[cfg(test)]
mod boot_keychain_off_main_thread_tests {
    #[test]
    fn get_config_reads_keyring_inside_spawn_blocking() {
        let src = include_str!("commands.rs");
        let body = src
            .split_once("pub async fn bot_get_config(")
            .expect("bot_get_config 应存在")
            .1
            .split_once("fn bot_set_active_model(")
            .expect("下一个函数应存在")
            .0;
        assert!(
            body.contains("spawn_blocking"),
            "钥匙串读必须走 spawn_blocking（主线程读 → 弹窗等授权时白屏）"
        );
        // 命令体里不出现裸的钥匙串查询（否则等于把阻塞搬回主线程）
        assert!(
            !body.contains("keyring::has_api_key()"),
            "命令体不得裸调钥匙串查询——统一走 read_key_status_blocking \
             （它必须在 blocking 线程上跑）"
        );
        // 闭包区间：起点 = spawn_blocking({，终点 = 闭包收尾 })
        let open_at = body
            .find("spawn_blocking({")
            .expect("应有 spawn_blocking 闭包");
        let close_at = body[open_at..]
            .find("})")
            .map(|i| i + open_at)
            .expect("闭包应有收尾");
        for call in ["read_key_status_blocking()", "io::load_config(&app)"] {
            let at = body.find(call).unwrap_or_else(|| panic!("应包含 {call}"));
            assert!(
                at > open_at && at < close_at,
                "{call} 必须在 spawn_blocking 闭包内（闭包外 = 阻塞主线程 → 白屏）"
            );
        }
    }

    /// 命令层不得**直调**同步版钥匙串 API——那些会在主线程上等授权弹窗
    /// （点「保存 API Key」时整个应用无响应）。一律走 `*_off_main` 包装
    /// （keyring.rs 里已注明必须在 blocking 线程上跑）。
    #[test]
    fn commands_do_not_call_sync_keyring_api_directly() {
        // 只扫生产代码段（测试模块在文件尾）——否则本守卫会匹配到自己的字面量
        let src = include_str!("commands.rs");
        let prod = src.split_once("#[cfg(test)]").expect("文件应有测试模块").0;
        // 允许出现在「read_key_status_blocking」内部的那几处（它在 blocking 线程上跑）
        let blocking_fn = prod
            .split_once("fn read_key_status_blocking(")
            .expect("应有 read_key_status_blocking")
            .1
            .split_once("\n}\n")
            .expect("函数体应有边界")
            .0;
        let outside: String = prod.replace(blocking_fn, "");
        for call in [
            "keyring::write_api_key(",
            "keyring::write_vendor_key(",
            "keyring::delete_vendor_key(",
            "keyring::write_search_key(",
            "keyring::read_vendor_key(",
            "keyring::has_vendor_key(",
        ] {
            assert!(
                !outside.contains(call),
                "命令层不得直调 {call}——主线程等授权弹窗会冻住界面；\
                 走对应的 *_off_main 包装"
            );
        }
    }
}

#[cfg(test)]
mod tool_rule_sanitize_tests {
    use super::super::types::ToolRule;
    use super::sanitize_tool_rules;

    fn rule(tool: &str, action: &str) -> ToolRule {
        ToolRule {
            tool: tool.into(),
            action: action.into(),
        }
    }

    /// 清洗：非法 action / 空 tool 剔除；同 tool 重复保留首条；tool 名 trim
    #[test]
    fn sanitize_filters_and_dedups() {
        let out = sanitize_tool_rules(Some(vec![
            rule(" edit_file ", "allow"),
            rule("edit_file", "deny"),   // 重复 → 丢（首条已收）
            rule("", "ask"),             // 空 tool → 丢
            rule("run_python", "bogus"), // 非法 action → 丢
            rule("web_search", "ask"),
        ]))
        .expect("有合法项不应归 None");
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].tool, "edit_file");
        assert_eq!(out[0].action, "allow", "同 tool 首条保留");
        assert_eq!(out[1].tool, "web_search");
    }

    /// 全非法 / None / 空表 → None（文件不留空数组）
    #[test]
    fn sanitize_none_when_empty_or_dirty() {
        assert_eq!(sanitize_tool_rules(None), None);
        assert_eq!(sanitize_tool_rules(Some(vec![])), None);
        assert_eq!(sanitize_tool_rules(Some(vec![rule("x", "nope")])), None);
    }
}

#[cfg(test)]
mod no_auth_vendors_tests {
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
}

#[cfg(test)]
mod perm_mode_tests {
    use super::super::types::{BotConfig, PermMode, ToolRule};
    use super::{apply_perm_mode, clamp_agent_params, sanitize_tool_rules};

    fn rule(tool: &str, action: &str) -> ToolRule {
        ToolRule {
            tool: tool.into(),
            action: action.into(),
        }
    }

    /// 授权档位落盘：两档原样写，退役值/非法值按 ask 归一。
    ///
    /// 非法值必须落到 **ask**（弹窗）而不是 yolo（全放行）：这里是唯一一处
    /// 「用户在前端点了某个东西」直接变成「机器人放行多大」的边界，
    /// 传错值就当成最宽档处理等于凭空放宽权限。
    #[test]
    fn apply_perm_mode_normalizes_illegal_to_ask() {
        for (input, want) in [
            ("ask", PermMode::Ask),
            ("yolo", PermMode::Yolo),
            (" yolo ", PermMode::Yolo),
            // 退役档与非法值同口径：一律落 ask，绝不落 yolo
            ("strict", PermMode::Ask),
            ("auto", PermMode::Ask),
            ("YOlo", PermMode::Ask),
            ("bogus", PermMode::Ask),
            ("", PermMode::Ask),
        ] {
            let mut cfg = BotConfig::default();
            let got = apply_perm_mode(&mut cfg, input);
            assert_eq!(got, want, "input={input:?}");
            // 落盘的是归一后的字符串，不是原始入参：否则下次读侧又按
            // from_cfg 归一次，界面上显示的档位与文件里的会对不上
            assert_eq!(
                cfg.perm_mode.as_deref(),
                Some(want.as_str()),
                "input={input:?} 落盘值应归一"
            );
        }
    }

    /// 档位切换不能碰别的字段：窄命令只动 perm_mode，
    /// 整份回写会覆盖设置页并发修改的白名单/开关。
    #[test]
    fn apply_perm_mode_touches_only_perm_mode() {
        let mut cfg = BotConfig {
            tool_rules: sanitize_tool_rules(Some(vec![rule("edit_file", "ask")])),
            python_timeout_secs: Some(120),
            perm_mode: Some("ask".into()),
            ..Default::default()
        };
        let before_rules = cfg.tool_rules.clone();
        apply_perm_mode(&mut cfg, "yolo");
        assert_eq!(cfg.perm_mode.as_deref(), Some("yolo"));
        assert_eq!(
            cfg.python_timeout_secs,
            Some(120),
            "python_timeout_secs 不该被动过"
        );
        assert_eq!(cfg.tool_rules, before_rules, "tool_rules 不该被动过");
    }

    /// 落盘值 = 生效值：越界配置必须在写侧就被钳到运行时真正认的那个数。
    ///
    /// 写侧不钳 = 设置页显示用户设的值、运行时按另一个值走（用户看到的和
    /// 实际生效的不是一回事）。三个保留键（Python 超时 / final 自检间隔 /
    /// verifier 重试）逐个验证落盘值 = 生效值。
    #[test]
    fn clamp_agent_params_makes_stored_value_equal_effective_value() {
        let mut cfg = BotConfig {
            python_timeout_secs: Some(10_000),
            final_selfcheck_round_gap: Some(999),
            verifier_retry_max: Some(999),
            ..Default::default()
        };
        clamp_agent_params(&mut cfg);
        assert_eq!(
            cfg.python_timeout_secs,
            Some(crate::py::runtime::clamp_timeout_secs(10_000)),
            "Python 超时写侧此前不钳：设置页显示 10000、运行时按上限跑"
        );
        assert_eq!(
            cfg.python_timeout_secs,
            Some(crate::bot::constants::PY_MAX_TIMEOUT_SECS),
            "落盘值必须等于生效值（天花板常量一改这里跟着走）"
        );
        assert_eq!(
            cfg.final_selfcheck_round_gap,
            Some(crate::bot::constants::FINAL_SELFCHECK_ROUND_GAP_CAP)
        );
        assert_eq!(
            cfg.verifier_retry_max,
            Some(crate::bot::params::clamp_verifier_retry_max(999))
        );
    }

    /// 钳制不碰「未配置」这一态：None 仍是 None（= 用内置默认）。
    #[test]
    fn clamp_agent_params_keeps_none() {
        let mut cfg = BotConfig::default();
        clamp_agent_params(&mut cfg);
        assert_eq!(cfg.python_timeout_secs, None, "未配置不该被写成 0 之类的值");
        assert_eq!(cfg.final_selfcheck_round_gap, None);
        assert_eq!(cfg.verifier_retry_max, None);
    }
}
