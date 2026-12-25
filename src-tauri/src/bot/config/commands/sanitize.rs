use super::super::types::BotConfig;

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
pub(super) fn drop_vendor_from_no_auth(list: Vec<String>, vendor: &str) -> Vec<String> {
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
/// 这几个字段前端视图与保存载荷里都没有：
/// - `final_selfcheck_round_gap` / `selfcheck_model_id` / `voice_model_id` /
///   `verifier_retry_max` —— 只归终稿自检与语音档链路读改，设置页没有输入框；
/// - `mcp_servers` —— 由 MCP 面板的 mcp_server_* 命令单独落盘，
///   设置页碰它就等于「改任何一个开关顺手清空所有 MCP 服务器」。
///
/// 盘上值写入时已钳制过，回填不再二次钳制。
pub(crate) fn preserve_non_ui_fields(incoming: &mut BotConfig, disk: &BotConfig) {
    incoming.final_selfcheck_round_gap = disk.final_selfcheck_round_gap;
    incoming.selfcheck_model_id = disk.selfcheck_model_id.clone();
    incoming.voice_model_id = disk.voice_model_id.clone();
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
pub(super) fn clamp_agent_params(config: &mut BotConfig) {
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
