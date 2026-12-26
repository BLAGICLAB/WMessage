//! 语音操控模型设置与视觉探针。
//!
//! - 设置页可选独立操控模型（`bot-config.json` 的 `voiceModelId`，空 = 跟随
//!   主模型）；语音回合的模型覆盖解析仍在 `bot_model_loop::shell`，这里只负责
//!   读写该配置项（配置写路径必须走 `update_config_file`，避免覆盖其它键与
//!   并发丢更新）。
//! - 视觉探针：首次使用某个模型看图前，发两张内置测试图（128×128 的数字 7 与
//!   数字 3）并核对回答，判定它是否真的能看图；明确判定结果按
//!   「协议|base_url|模型」进程内缓存（可在设置页强制重测刷新），网络 / HTTP
//!   失败不缓存。
//! - 自动降级：语音回合带待附截图时先过 `decide_voice_shot`——判定不能看图
//!   或探针失败则不注入截图、给模型补一句降级说明，并广播 `vc-vision-fallback`
//!   让浮窗胶囊说明。模型配置解析失败时保持原行为（仍按原链路附图），避免
//!   配置错误额外改变回合行为。

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use base64::Engine as _;
use serde_json::Value;
use tauri::AppHandle;

use crate::bot::ApiProvider;
use crate::error::{CommandError, CommandResult};

/// 内置测试图（128×128 PNG）：左图白底黑色数字 7，右图浅蓝底黑色数字 3
const PROBE_IMAGES: &[&[u8]] = &[
    include_bytes!("probe_image.png"),
    include_bytes!("probe_image_alt.png"),
];
/// 探针提问：按顺序只输出两个数字，答复可机械判定
const PROBE_PROMPT: &str =
    "请按从左到右的顺序回答这两张图片中的数字，只输出两个数字，用英文逗号分隔（不要写“第几张”）。";
/// 探针输出预算：答复很短，但默认开启思考的模型会把 max_tokens 计入思考，
/// 预算太小会只产出 thinking 块、没有正文
const PROBE_MAX_TOKENS: u32 = 1024;
/// 探针单次请求超时（秒）：兼顾本地视觉模型冷启动与思考模型延迟
const PROBE_TIMEOUT_SECS: u64 = 20;
/// 探针期望的两张图数字（按顺序）
const PROBE_EXPECTED_DIGITS: [&str; 2] = ["7", "3"];

/// 视觉能力判定结果（明确判定才会进缓存）
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct VisionVerdict {
    pub(crate) sees_image: bool,
    pub(crate) detail: String,
}

/// 一次探针的返回（含是否命中缓存）
#[derive(Clone, Debug, PartialEq, Eq)]
struct ProbeOutcome {
    verdict: VisionVerdict,
    model: String,
    cached: bool,
}

/// 探针目标（解析后的生效模型参数）
#[derive(Clone, Debug)]
struct ProbeTarget {
    base_url: String,
    model: String,
    provider: ApiProvider,
    api_key: String,
}

/// 语音回合截图注入决策
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ShotDecision {
    pub(crate) attach: bool,
    pub(crate) detail: Option<String>,
}

impl ShotDecision {
    fn attach() -> Self {
        Self {
            attach: true,
            detail: None,
        }
    }
}

/// 设置页操控模型选项（camelCase 对齐前端）
#[derive(serde::Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct VoiceModelOption {
    pub id: String,
    pub label: String,
    pub model: String,
    pub provider: String,
    pub enabled: bool,
    pub vendor: Option<String>,
}

/// `vc_voice_model_get` 返回：当前选择 + 可选条目
#[derive(serde::Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct VoiceModelInfo {
    pub current: Option<String>,
    pub options: Vec<VoiceModelOption>,
}

/// `vc_probe_model` 返回（camelCase 对齐前端）
#[derive(serde::Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ProbeResult {
    pub sees_image: bool,
    pub detail: String,
    pub model: String,
    pub cached: bool,
}

// ── 操控模型配置 ────────────────────────────────────────────────────────────

fn normalized_voice_model_id(cfg: &crate::bot::BotConfig) -> Option<String> {
    cfg.voice_model_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn find_model_entry<'a>(
    mbp: Option<&'a crate::bot::ModelsByProvider>,
    id: &str,
) -> Option<&'a crate::bot::ModelEntry> {
    let mbp = mbp?;
    mbp.openai
        .iter()
        .find(|e| e.id == id)
        .or_else(|| mbp.anthropic.iter().find(|e| e.id == id))
}

fn option_for(entry: &crate::bot::ModelEntry, provider: &str) -> VoiceModelOption {
    VoiceModelOption {
        id: entry.id.clone(),
        label: if entry.label.trim().is_empty() {
            entry.id.clone()
        } else {
            entry.label.clone()
        },
        model: entry.model.clone(),
        provider: provider.to_string(),
        enabled: entry.enabled,
        vendor: entry.vendor.clone(),
    }
}

/// 模型库全部条目 → 设置页选项（openai 在前、anthropic 在后；停用条目也带上
/// 让前端显式标灰，不悄悄藏掉）
fn voice_model_options(cfg: &crate::bot::BotConfig) -> Vec<VoiceModelOption> {
    let Some(mbp) = cfg.models_by_provider.as_ref() else {
        return Vec::new();
    };
    mbp.openai
        .iter()
        .map(|e| option_for(e, "openai"))
        .chain(mbp.anthropic.iter().map(|e| option_for(e, "anthropic")))
        .collect()
}

/// 校验并归一化待保存的操控模型条目 id：None/空串 = 跟随主模型；Some(id) 必须
/// 命中已启用的模型库条目（不存在 / 已停用都是 InvalidArgument）
fn validate_voice_model_entry(
    cfg: &crate::bot::BotConfig,
    entry_id: Option<&str>,
) -> CommandResult<Option<String>> {
    let Some(id) = entry_id.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    let Some(entry) = find_model_entry(cfg.models_by_provider.as_ref(), id) else {
        return Err(CommandError::InvalidArgument {
            field: "entryId".into(),
            value: id.into(),
            reason: "模型条目不存在，请先在 设置→模型设置 添加".into(),
        });
    };
    if !entry.enabled {
        return Err(CommandError::InvalidArgument {
            field: "entryId".into(),
            value: id.into(),
            reason: format!("模型条目「{}」已停用，请先启用", entry.label),
        });
    }
    Ok(Some(id.to_string()))
}

fn set_voice_model(app: &AppHandle, next: Option<String>) -> CommandResult<Option<String>> {
    let cfg = crate::bot::load_config(app);
    let next = validate_voice_model_entry(&cfg, next.as_deref())?;
    let current = normalized_voice_model_id(&cfg);
    if current == next {
        return Ok(current);
    }
    let to_save = next.clone();
    crate::bot::update_config_file(app, move |cfg| {
        cfg.voice_model_id = to_save;
    })?;
    crate::audit::write_event(
        app,
        crate::audit::AuditLevel::Info,
        "vc.voice_model_change",
        &[
            ("model", next.clone().unwrap_or_else(|| "main".to_string())),
            ("user", crate::ui::os_user()),
        ],
    );
    Ok(next)
}

/// 读取当前操控模型与可选条目
#[tauri::command]
pub async fn vc_voice_model_get(app: AppHandle) -> CommandResult<VoiceModelInfo> {
    let info = tauri::async_runtime::spawn_blocking(move || {
        let cfg = crate::bot::load_config(&app);
        VoiceModelInfo {
            current: normalized_voice_model_id(&cfg),
            options: voice_model_options(&cfg),
        }
    })
    .await
    .map_err(|e| CommandError::Internal(format!("读取操控模型设置失败：{e}")))?;
    Ok(info)
}

/// 保存操控模型（`entry_id` 空 = 跟随主模型）；同值幂等不重复审计
#[tauri::command]
pub async fn vc_voice_model_set(
    app: AppHandle,
    entry_id: Option<String>,
) -> CommandResult<Option<String>> {
    tauri::async_runtime::spawn_blocking(move || set_voice_model(&app, entry_id))
        .await
        .map_err(|e| CommandError::Internal(format!("保存操控模型设置失败：{e}")))?
}

// ── 视觉探针 ────────────────────────────────────────────────────────────────

fn probe_cache() -> &'static Mutex<HashMap<String, VisionVerdict>> {
    static PROBE_CACHE: OnceLock<Mutex<HashMap<String, VisionVerdict>>> = OnceLock::new();
    PROBE_CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// 缓存键：协议 + 规范化 base_url + 模型名（条目 id 换了但目标相同可复用判定）
fn probe_cache_key(provider: ApiProvider, base_url: &str, model: &str) -> String {
    format!(
        "{}|{}|{}",
        provider.as_str(),
        base_url.trim().trim_end_matches('/'),
        model.trim()
    )
}

/// 从探针回复里提取数字序列（纯函数）：ASCII 数字按连续串读，中文数字逐字
/// 映射；其余字符忽略（分隔符、标点、题号说明文字不入数字序列）。
fn extract_probe_digits(reply: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut ascii_run = String::new();
    let flush = |run: &mut String, out: &mut Vec<String>| {
        if !run.is_empty() {
            out.push(std::mem::take(run));
        }
    };
    for ch in reply.chars() {
        if ch.is_ascii_digit() {
            ascii_run.push(ch);
            continue;
        }
        flush(&mut ascii_run, &mut out);
        let cn = match ch {
            '零' | '〇' => Some("0"),
            '一' => Some("1"),
            '二' | '两' => Some("2"),
            '三' => Some("3"),
            '四' => Some("4"),
            '五' => Some("5"),
            '六' => Some("6"),
            '七' => Some("7"),
            '八' => Some("8"),
            '九' => Some("9"),
            _ => None,
        };
        if let Some(d) = cn {
            out.push(d.to_string());
        }
    }
    flush(&mut ascii_run, &mut out);
    out
}

/// 模型回复 → 能力判定（纯函数）：先认拒绝/否定词（「无法 / 看不到 / 不是 /
/// 没有 / cannot」等），再要求按顺序答出两张测试图的数字 7、3（ASCII 或中文
/// 数字）；多答、少答、答错或空回复都按未能识别处理
pub(crate) fn parse_vision_reply(reply: &str) -> VisionVerdict {
    const REFUSAL_MARKERS: &[&str] = &[
        "无法",
        "不能",
        "看不到",
        "看不见",
        "没法",
        "不支持",
        "没有",
        "未提供",
        "读取不了",
        "打不开",
        "看不出",
        "不是",
        "不确定",
        "不清楚",
        "无法查看",
        "无法识别",
        "cannot",
        "can not",
        "can't",
        "unable",
        "not support",
        "no image",
        "no picture",
        "don't see",
        "do not see",
        "not see",
        "is not",
        "isn't",
        "unsure",
        "uncertain",
    ];
    let trimmed = reply.trim();
    let lower = trimmed.to_lowercase();
    if REFUSAL_MARKERS.iter().any(|m| lower.contains(m)) {
        return VisionVerdict {
            sees_image: false,
            detail: format!(
                "模型回复无法查看图片：{}",
                crate::bot::truncate_for_log(trimmed, 80)
            ),
        };
    }
    let digits = extract_probe_digits(&lower);
    let matches = digits.len() == PROBE_EXPECTED_DIGITS.len()
        && digits
            .iter()
            .zip(PROBE_EXPECTED_DIGITS.iter())
            .all(|(got, want)| got == want);
    if matches {
        return VisionVerdict {
            sees_image: true,
            detail: "模型能看图（两张测试图的数字 7、3 都识别正确）".into(),
        };
    }
    let snippet = if trimmed.is_empty() {
        "空回复".to_string()
    } else {
        crate::bot::truncate_for_log(trimmed, 80)
    };
    VisionVerdict {
        sees_image: false,
        detail: format!("模型未能识别内置测试图（回复：{snippet}）"),
    }
}

fn extract_openai_text(v: &Value) -> Option<String> {
    match v.pointer("/choices/0/message/content")? {
        Value::String(s) => Some(s.clone()),
        Value::Array(blocks) => {
            let parts: Vec<&str> = blocks
                .iter()
                .filter_map(|b| b.get("text").and_then(|t| t.as_str()))
                .collect();
            if parts.is_empty() {
                None
            } else {
                Some(parts.join("\n"))
            }
        }
        _ => None,
    }
}

fn extract_anthropic_text(v: &Value) -> Option<String> {
    let blocks = v.get("content")?.as_array()?;
    let parts: Vec<&str> = blocks
        .iter()
        .filter(|b| b.get("type").and_then(|t| t.as_str()) == Some("text"))
        .filter_map(|b| b.get("text").and_then(|t| t.as_str()))
        .collect();
    if parts.is_empty() {
        None
    } else {
        Some(parts.join("\n"))
    }
}

/// 发一份探针 HTTP 请求（不判断响应状态，由调用方统一处理状态码、重试与解析）
async fn post_probe_request(
    client: &reqwest::Client,
    target: &ProbeTarget,
    is_anthropic: bool,
    url: &str,
    body: &Value,
) -> Result<(u16, String), String> {
    let mut req = client.post(url).json(body);
    let key = target.api_key.trim();
    if is_anthropic {
        req = if key.is_empty() {
            req.header("anthropic-version", crate::bot::ANTHROPIC_VERSION)
        } else {
            crate::bot::apply_anthropic_auth(req, key)
        };
    } else if !key.is_empty() {
        req = req.bearer_auth(key);
    }
    let resp = req.send().await.map_err(|e| format!("请求发送失败：{e}"))?;
    let status = resp.status().as_u16();
    let text = resp
        .text()
        .await
        .map_err(|e| format!("读取响应失败：{e}"))?;
    Ok((status, text))
}

/// 仅支持 adaptive 思考的上游会以 400 拒绝 `thinking.type=disabled`；只在这种
/// 明确指向 thinking/disabled 的参数错误时回退重试，普通 400 不重发
fn thinking_disabled_rejected(status: u16, body: &str) -> bool {
    if status != 400 {
        return false;
    }
    let lower = body.to_ascii_lowercase();
    lower.contains("thinking") || lower.contains("disabled")
}

/// 响应没有可提取正文时的可定位错误：带上块类型 / stop_reason / finish_reason，
/// 不携带模型输出正文（会进入审计日志与界面错误提示）
fn missing_probe_text_error(value: &Value, is_anthropic: bool) -> String {
    if is_anthropic {
        let stop_reason = value
            .get("stop_reason")
            .and_then(|s| s.as_str())
            .unwrap_or("未知");
        let kinds: Vec<&str> = value
            .get("content")
            .and_then(|c| c.as_array())
            .map(|blocks| {
                blocks
                    .iter()
                    .filter_map(|b| b.get("type").and_then(|t| t.as_str()))
                    .collect()
            })
            .unwrap_or_default();
        let kinds_label = if kinds.is_empty() {
            "无内容块".to_string()
        } else {
            kinds.join("+")
        };
        let note = if kinds
            .iter()
            .any(|k| matches!(*k, "thinking" | "redacted_thinking"))
        {
            "只有思考块没有正文"
        } else {
            "没有文本内容"
        };
        return format!("响应{note}（stop_reason={stop_reason}，内容块={kinds_label}）");
    }
    let finish_reason = value
        .pointer("/choices/0/finish_reason")
        .and_then(|s| s.as_str())
        .unwrap_or("未知");
    let content_hint = if value.pointer("/choices/0/message/content").is_some() {
        "content 里没有 text 项"
    } else {
        "缺 choices/0/message/content"
    };
    format!("响应里没有文本内容（finish_reason={finish_reason}，{content_hint}）")
}

/// 发一次探针请求并取回模型文本（不读写缓存，不写审计）
async fn call_probe_model(target: &ProbeTarget) -> Result<String, String> {
    let mut content = vec![serde_json::json!({"type": "text", "text": PROBE_PROMPT})];
    for png in PROBE_IMAGES {
        let data_url = format!(
            "data:image/png;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(png)
        );
        content.push(serde_json::json!({
            "type": "image_url",
            "image_url": {"url": data_url},
        }));
    }
    let msgs = vec![serde_json::json!({
        "role": "user",
        "content": content,
    })];
    let is_anthropic = target.provider == ApiProvider::Anthropic;
    let (url, mut body) = if is_anthropic {
        let mut body = crate::bot::build_anthropic_body(
            &target.model,
            &msgs,
            &serde_json::json!([]),
            PROBE_MAX_TOKENS,
            false,
        )
        .map_err(|e| format!("构造视觉探针请求失败：{e}"))?;
        // DeepSeek-Flash 等 Anthropic 协议模型默认开启思考，思考 token 计入
        // max_tokens；不关闭会吃光预算只回 thinking 块、没有正文可判分。
        body["thinking"] = serde_json::json!({"type": "disabled"});
        (crate::bot::anthropic_messages_url(&target.base_url), body)
    } else {
        (
            format!(
                "{}/chat/completions",
                target.base_url.trim().trim_end_matches('/')
            ),
            serde_json::json!({
                "model": target.model,
                "messages": msgs,
                "max_tokens": PROBE_MAX_TOKENS,
                "stream": false,
            }),
        )
    };
    let client = crate::bot::shared_llm_client();
    let fut = async {
        let (mut status, mut text) =
            post_probe_request(client, target, is_anthropic, &url, &body).await?;
        if is_anthropic && thinking_disabled_rejected(status, &text) {
            if let Some(obj) = body.as_object_mut() {
                obj.remove("thinking");
            }
            (status, text) = post_probe_request(client, target, is_anthropic, &url, &body).await?;
        }
        if !(200..300).contains(&status) {
            return Err(format!(
                "上游返回 HTTP {}：{}",
                status,
                crate::bot::truncate_for_log(text.trim(), 160)
            ));
        }
        let value: Value =
            serde_json::from_str(&text).map_err(|e| format!("响应不是 JSON：{e}"))?;
        let reply = if is_anthropic {
            extract_anthropic_text(&value)
        } else {
            extract_openai_text(&value)
        };
        reply.ok_or_else(|| missing_probe_text_error(&value, is_anthropic))
    };
    match tokio::time::timeout(std::time::Duration::from_secs(PROBE_TIMEOUT_SECS), fut).await {
        Ok(result) => result,
        Err(_) => Err(format!("视觉探针超时（{PROBE_TIMEOUT_SECS} 秒）")),
    }
}

/// 探针（带缓存，`force` 时忽略缓存重测）：命中缓存直接返回；未命中或强制
/// 重测时发请求并解析，成功判定写入/覆盖缓存。请求失败不写缓存（下次重试）。
async fn probe_target_cached(target: &ProbeTarget, force: bool) -> Result<ProbeOutcome, String> {
    let key = probe_cache_key(target.provider, &target.base_url, &target.model);
    if !force {
        let cached = probe_cache()
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get(&key)
            .cloned();
        if let Some(verdict) = cached {
            return Ok(ProbeOutcome {
                verdict,
                model: target.model.clone(),
                cached: true,
            });
        }
    }
    let reply = call_probe_model(target).await?;
    let verdict = parse_vision_reply(&reply);
    probe_cache()
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .insert(key, verdict.clone());
    Ok(ProbeOutcome {
        verdict,
        model: target.model.clone(),
        cached: false,
    })
}

/// 按条目 id 解析探针目标（过厂商验证门；缺 key / 条目缺失等返回明确错误）
fn resolve_target_by_entry_id(
    cfg: &crate::bot::BotConfig,
    entry_id: &str,
) -> CommandResult<ProbeTarget> {
    let resolved = crate::bot::resolve_model_override(
        cfg.models_by_provider.as_ref(),
        entry_id,
        None,
        &cfg.no_auth_vendors,
    )
    .map_err(|e| CommandError::InvalidArgument {
        field: "entryId".into(),
        value: entry_id.into(),
        reason: e.to_string(),
    })?;
    crate::bot::ensure_vendor_verified(resolved.vendor.as_deref(), &cfg.verified_vendors)
        .map_err(|e| CommandError::LlmRequestFailed(format!("视觉探针无法使用该模型：{e}")))?;
    Ok(ProbeTarget {
        base_url: resolved.base_url,
        model: resolved.model,
        provider: ApiProvider::from_cfg(Some(resolved.api_provider.as_str())),
        api_key: resolved.api_key,
    })
}

/// 解析主模型探针目标（同主循环口径：厂商验证门 + 免鉴权感知 key）
fn resolve_main_target(cfg: &crate::bot::BotConfig) -> CommandResult<ProbeTarget> {
    let vendor = crate::bot::active_model_entry(
        cfg.api_provider.as_deref(),
        cfg.active_model_id.as_ref(),
        cfg.models_by_provider.as_ref(),
    )
    .and_then(|e| e.vendor.clone());
    crate::bot::ensure_vendor_verified(vendor.as_deref(), &cfg.verified_vendors)
        .map_err(|e| CommandError::LlmRequestFailed(format!("视觉探针无法使用主模型：{e}")))?;
    let api_key = crate::bot::read_llm_auth(
        cfg.api_provider.as_deref(),
        cfg.active_model_id.as_ref(),
        cfg.models_by_provider.as_ref(),
        &cfg.no_auth_vendors,
    )?;
    Ok(ProbeTarget {
        base_url: cfg.base_url.clone(),
        model: cfg.model.clone(),
        provider: ApiProvider::from_cfg(cfg.api_provider.as_deref()),
        api_key,
    })
}

/// 语音回合自动探针目标：优先 voiceModelId，解析失败回落主模型（与
/// bot_model_loop::shell 的覆盖回落语义一致）；两者都解析不出来返回 None
fn resolve_auto_target(cfg: &crate::bot::BotConfig) -> Option<ProbeTarget> {
    if let Some(id) = normalized_voice_model_id(cfg) {
        if let Ok(target) = resolve_target_by_entry_id(cfg, &id) {
            return Some(target);
        }
    }
    resolve_main_target(cfg).ok()
}

/// 探针 + 审计（每次调用都记 `vc.probe_model`：source=manual/auto、
/// model、sees_image、cached；失败记 Warn 与 result=error）
async fn probe_with_audit<R: tauri::Runtime>(
    app: &AppHandle<R>,
    target: &ProbeTarget,
    source: &str,
    force: bool,
) -> Result<ProbeOutcome, String> {
    match probe_target_cached(target, force).await {
        Ok(out) => {
            crate::audit::write_event(
                app,
                crate::audit::AuditLevel::Info,
                "vc.probe_model",
                &[
                    ("source", source.to_string()),
                    ("model", target.model.clone()),
                    ("sees_image", out.verdict.sees_image.to_string()),
                    ("cached", out.cached.to_string()),
                ],
            );
            Ok(out)
        }
        Err(e) => {
            crate::audit::write_event(
                app,
                crate::audit::AuditLevel::Warn,
                "vc.probe_model",
                &[
                    ("source", source.to_string()),
                    ("model", target.model.clone()),
                    ("result", "error".to_string()),
                    ("err", crate::bot::truncate_for_log(&e, 160)),
                ],
            );
            Err(e)
        }
    }
}

/// 手动视觉探针命令：`model_id` 为空 = 主模型/跟随主模型；`force` 为真时
/// 忽略缓存重新探测（设置页「测试视觉能力」走强制重测）
#[tauri::command]
pub async fn vc_probe_model(
    app: AppHandle,
    model_id: Option<String>,
    force: Option<bool>,
) -> CommandResult<ProbeResult> {
    let force = force.unwrap_or(false);
    let entry_id = model_id
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let app_cfg = app.clone();
    let target = tauri::async_runtime::spawn_blocking(move || {
        let cfg = crate::bot::load_config(&app_cfg);
        match entry_id.as_deref() {
            Some(id) => resolve_target_by_entry_id(&cfg, id),
            None => resolve_main_target(&cfg),
        }
    })
    .await
    .map_err(|e| CommandError::Internal(format!("视觉探针目标解析任务失败：{e}")))??;
    match probe_with_audit(&app, &target, "manual", force).await {
        Ok(out) => Ok(ProbeResult {
            sees_image: out.verdict.sees_image,
            detail: out.verdict.detail,
            model: out.model,
            cached: out.cached,
        }),
        Err(e) => Err(CommandError::LlmRequestFailed(e)),
    }
}

// ── 语音回合自动降级 ────────────────────────────────────────────────────────

/// 各语音会话本轮的截图注入决策（回合起点已判定则动作后反馈直接复用；
/// 注销会话时清掉）
static SESSION_SHOT_DECISIONS: OnceLock<Mutex<HashMap<String, ShotDecision>>> = OnceLock::new();

fn session_shot_decisions() -> &'static Mutex<HashMap<String, ShotDecision>> {
    SESSION_SHOT_DECISIONS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn remember_session_decision(session_id: Option<&str>, decision: &ShotDecision) {
    let Some(sid) = session_id.map(str::trim).filter(|s| !s.is_empty()) else {
        return;
    };
    session_shot_decisions()
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .insert(sid.to_string(), decision.clone());
}

fn cached_session_decision(session_id: Option<&str>) -> Option<ShotDecision> {
    let sid = session_id.map(str::trim).filter(|s| !s.is_empty())?;
    session_shot_decisions()
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .get(sid)
        .cloned()
}

/// 注销语音会话时清掉该会话的视觉判定缓存
pub(crate) fn clear_session_shot_decision(session_id: &str) {
    session_shot_decisions()
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .remove(session_id);
}

/// 语音会话当前是否已判定为不能看图（非语音会话/未判定返回 false）：
/// 模型循环据此丢弃任何工具附图，避免 text-only 模型收到图片报错
pub(crate) fn voice_vision_blocked(session_id: Option<&str>) -> bool {
    session_id.is_some_and(|sid| crate::vc::is_vc_session(Some(sid)))
        && cached_session_decision(session_id).is_some_and(|d| !d.attach)
}

fn verdict_decision(verdict: &VisionVerdict, model: &str) -> ShotDecision {
    if verdict.sees_image {
        return ShotDecision::attach();
    }
    ShotDecision {
        attach: false,
        detail: Some(format!(
            "当前模型（{}）不支持看图，本轮只用控件树文本",
            crate::bot::truncate_for_log(model, 60)
        )),
    }
}

fn probe_failure_decision(err: &str) -> ShotDecision {
    ShotDecision {
        attach: false,
        detail: Some(format!(
            "视觉探针失败（{}），本轮只用控件树文本",
            crate::bot::truncate_for_log(err, 120)
        )),
    }
}

fn announce_vision_fallback<R: tauri::Runtime>(
    app: &AppHandle<R>,
    session_id: Option<&str>,
    model: &str,
    detail: &str,
) {
    crate::audit::write_event(
        app,
        crate::audit::AuditLevel::Info,
        "vc.vision_fallback",
        &[
            ("session", session_id.unwrap_or("").to_string()),
            ("model", model.to_string()),
        ],
    );
    crate::bot::stream_log::emit_recorded(
        app,
        session_id,
        "vc-vision-fallback",
        serde_json::json!({"model": model, "detail": detail}),
    );
}

/// 语音回合截图注入决策（在取走待附截图之后调用）：
/// - 探针能看图 → 正常注入截图；
/// - 判定不能看图 → 不注入并给胶囊说明；
/// - 探针失败 → 本轮保守降级为只用树文本并说明（失败不缓存，下轮重试）；
/// - 目标解析失败（缺 key / 厂商未验证等）→ 保持原行为仍附图，不额外改口径。
pub(crate) async fn decide_voice_shot<R: tauri::Runtime>(
    app: &AppHandle<R>,
    session_id: Option<&str>,
) -> ShotDecision {
    let decision = async {
        let app_cfg = app.clone();
        let target = match tauri::async_runtime::spawn_blocking(move || {
            let cfg = crate::bot::load_config(&app_cfg);
            resolve_auto_target(&cfg)
        })
        .await
        {
            Ok(Some(target)) => target,
            _ => return ShotDecision::attach(),
        };
        match probe_with_audit(app, &target, "auto", false).await {
            Ok(out) => {
                let decision = verdict_decision(&out.verdict, &target.model);
                if let Some(detail) = decision.detail.as_deref() {
                    announce_vision_fallback(app, session_id, &target.model, detail);
                }
                decision
            }
            Err(e) => {
                let decision = probe_failure_decision(&e);
                if let Some(detail) = decision.detail.as_deref() {
                    announce_vision_fallback(app, session_id, &target.model, detail);
                }
                decision
            }
        }
    }
    .await;
    remember_session_decision(session_id, &decision);
    decision
}

/// 动作后反馈用：同一语音回合只判定一次——回合起点已判定则直接复用缓存
/// （不重复探针、不重复审计/广播降级）；尚未判定时才走 `decide_voice_shot`。
/// 返回 (决策, 是否命中缓存)。
pub(crate) async fn ensure_voice_shot_decision<R: tauri::Runtime>(
    app: &AppHandle<R>,
    session_id: Option<&str>,
) -> (ShotDecision, bool) {
    if let Some(decision) = cached_session_decision(session_id) {
        return (decision, true);
    }
    let decision = decide_voice_shot(app, session_id).await;
    (decision, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_cfg() -> crate::bot::BotConfig {
        crate::bot::BotConfig {
            models_by_provider: Some(crate::bot::ModelsByProvider {
                openai: vec![
                    crate::bot::ModelEntry {
                        id: "m-vision".into(),
                        label: "视觉模型".into(),
                        base_url: "https://api.example/v1".into(),
                        model: "vision-1".into(),
                        vendor: Some("openai".into()),
                        enabled: true,
                        context_k: None,
                        temperature: None,
                        top_p: None,
                        max_tokens: None,
                        system_prompt: None,
                    },
                    crate::bot::ModelEntry {
                        id: "m-off".into(),
                        label: "停用模型".into(),
                        base_url: "https://api.example/v1".into(),
                        model: "old-1".into(),
                        vendor: None,
                        enabled: false,
                        context_k: None,
                        temperature: None,
                        top_p: None,
                        max_tokens: None,
                        system_prompt: None,
                    },
                ],
                anthropic: vec![crate::bot::ModelEntry {
                    id: "m-claude".into(),
                    label: "".into(),
                    base_url: "https://api.anthropic.example".into(),
                    model: "claude-x".into(),
                    vendor: Some("anthropic".into()),
                    enabled: true,
                    context_k: None,
                    temperature: None,
                    top_p: None,
                    max_tokens: None,
                    system_prompt: None,
                }],
            }),
            ..Default::default()
        }
    }

    /// 回复解析：必须按顺序答出 7、3（ASCII 或中文）；拒绝/否定词优先判否定
    /// （即使顺带提了正确答案）；只答一个、答错、多答题号或空回复都判否定
    #[test]
    fn parse_vision_reply_handles_sees_refusals_and_wrong_answers() {
        assert!(parse_vision_reply("7,3").sees_image);
        assert!(parse_vision_reply("7，3").sees_image);
        assert!(parse_vision_reply("图片里的数字是七和三").sees_image);
        assert!(parse_vision_reply("The numbers in the images are 7 and 3.").sees_image);

        let refused = parse_vision_reply("抱歉，我无法查看图片");
        assert!(!refused.sees_image);
        assert!(refused.detail.contains("无法查看图片"));
        assert!(!parse_vision_reply("I cannot see images, maybe 7,3").sees_image);
        assert!(!parse_vision_reply("I'm unable to view pictures").sees_image);
        assert!(!parse_vision_reply("图片里没有内容").sees_image);
        assert!(
            !parse_vision_reply("图片里不是数字 7").sees_image,
            "否定句不能因为含 7 被误判为能看图"
        );
        assert!(
            !parse_vision_reply("画面上没有 7").sees_image,
            "否定句不能因为含 7 被误判为能看图"
        );

        let wrong = parse_vision_reply("1");
        assert!(!wrong.sees_image);
        assert!(wrong.detail.contains("未能识别"));
        assert!(
            !parse_vision_reply("7").sees_image,
            "只答出一个数字不足以判定能看图"
        );
        assert!(
            !parse_vision_reply("第1张是7，第2张是3").sees_image,
            "题号等额外数字会被当作多答，拒绝判定"
        );
        assert!(!parse_vision_reply("3,7").sees_image, "顺序错误同样判否定");
        let empty = parse_vision_reply("   ");
        assert!(!empty.sees_image);
        assert!(empty.detail.contains("空回复"));
    }

    /// 选项序列化：openai 在前、anthropic 在后；空 label 回落 id；停用条目带 enabled=false
    #[test]
    fn voice_model_options_preserve_protocol_order_and_flags() {
        let cfg = sample_cfg();
        let opts = voice_model_options(&cfg);
        assert_eq!(opts.len(), 3);
        assert_eq!(opts[0].id, "m-vision");
        assert_eq!(opts[0].provider, "openai");
        assert!(opts[0].enabled);
        assert_eq!(opts[1].id, "m-off");
        assert!(!opts[1].enabled);
        assert_eq!(opts[2].id, "m-claude");
        assert_eq!(opts[2].provider, "anthropic");
        assert_eq!(opts[2].label, "m-claude", "空标签必须回落条目 id");
    }

    /// 保存前校验：空/空白 = 跟随主模型；已启用条目通过；缺失与停用都是
    /// InvalidArgument 且字段名固定 entryId
    #[test]
    fn validate_voice_model_entry_rejects_missing_and_disabled() {
        let cfg = sample_cfg();
        assert_eq!(validate_voice_model_entry(&cfg, None).unwrap(), None);
        assert_eq!(validate_voice_model_entry(&cfg, Some("  ")).unwrap(), None);
        assert_eq!(
            validate_voice_model_entry(&cfg, Some(" m-vision ")).unwrap(),
            Some("m-vision".into())
        );
        let missing = validate_voice_model_entry(&cfg, Some("nope")).unwrap_err();
        assert!(matches!(
            missing,
            CommandError::InvalidArgument { ref field, .. } if field == "entryId"
        ));
        let disabled = validate_voice_model_entry(&cfg, Some("m-off")).unwrap_err();
        assert!(matches!(
            disabled,
            CommandError::InvalidArgument { ref reason, .. } if reason.contains("已停用")
        ));
    }

    /// 缓存键：协议不同 / base_url 尾斜杠归一 / 模型名不同都区分
    #[test]
    fn probe_cache_key_normalizes_provider_url_and_model() {
        assert_eq!(
            probe_cache_key(ApiProvider::Openai, "http://127.0.0.1:9/v1/", "m"),
            "openai|http://127.0.0.1:9/v1|m"
        );
        assert_ne!(
            probe_cache_key(ApiProvider::Openai, "http://127.0.0.1:9/v1", "m"),
            probe_cache_key(ApiProvider::Anthropic, "http://127.0.0.1:9/v1", "m")
        );
        assert_ne!(
            probe_cache_key(ApiProvider::Openai, "http://127.0.0.1:9/v1", "m"),
            probe_cache_key(ApiProvider::Openai, "http://127.0.0.1:9/v1", "m2")
        );
    }

    /// 本地桩：收一份请求，回指定状态与 JSON 正文；返回 (base_url, 线程句柄)
    fn spawn_stub(
        status: u16,
        body: &'static str,
    ) -> (String, std::thread::JoinHandle<(String, String)>) {
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let port = server.server_addr().to_ip().unwrap().port();
        let handle = std::thread::spawn(move || {
            let mut req = server.recv().unwrap();
            let url = req.url().to_string();
            let mut raw = String::new();
            req.as_reader().read_to_string(&mut raw).unwrap();
            req.respond(tiny_http::Response::from_string(body).with_status_code(status))
                .unwrap();
            (url, raw)
        });
        (format!("http://127.0.0.1:{port}"), handle)
    }

    /// OpenAI 协议：请求带 data URL 图片且走 /chat/completions；答 7 判能看；
    /// 二次调用命中缓存（不再发请求，桩线程只收一份）
    #[tokio::test]
    async fn openai_probe_reads_reply_and_caches_verdict() {
        let (base, handle) = spawn_stub(200, r#"{"choices":[{"message":{"content":"7,3"}}]}"#);
        let target = ProbeTarget {
            base_url: format!("{base}/v1"),
            model: "probe-model-openai".into(),
            provider: ApiProvider::Openai,
            api_key: "sk-test".into(),
        };
        let first = probe_target_cached(&target, false)
            .await
            .expect("探针应成功");
        assert!(first.verdict.sees_image);
        assert!(!first.cached);
        assert_eq!(first.model, "probe-model-openai");
        let (url, raw) = handle.join().expect("stub 线程");
        assert_eq!(url, "/v1/chat/completions");
        let sent: Value = serde_json::from_str(&raw).expect("请求体必须是 JSON");
        assert_eq!(sent["model"], "probe-model-openai");
        assert_eq!(sent["stream"], false);
        assert_eq!(sent["max_tokens"], 1024);
        assert_eq!(sent["max_tokens"], PROBE_MAX_TOKENS);
        let content = sent["messages"][0]["content"]
            .as_array()
            .expect("多模态数组");
        assert_eq!(content[0]["type"], "text");
        assert_eq!(content[1]["type"], "image_url");
        assert_eq!(content[2]["type"], "image_url");
        let image_url = content[1]["image_url"]["url"].as_str().expect("data url");
        let image_url_2 = content[2]["image_url"]["url"].as_str().expect("data url");
        assert!(image_url.starts_with("data:image/png;base64,"));
        assert!(image_url_2.starts_with("data:image/png;base64,"));
        assert_ne!(image_url, image_url_2, "两张测试图必须不同");

        let second = probe_target_cached(&target, false)
            .await
            .expect("缓存命中应成功");
        assert!(second.verdict.sees_image);
        assert!(second.cached, "第二次调用必须命中缓存");
    }

    /// 强制重测忽略缓存并覆盖为新判定；随后普通调用命中新缓存
    #[tokio::test]
    async fn forced_probe_refreshes_cached_verdict() {
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let port = server.server_addr().to_ip().unwrap().port();
        let handle = std::thread::spawn(move || {
            for body in [
                r#"{"choices":[{"message":{"content":"无法识别"}}]}"#,
                r#"{"choices":[{"message":{"content":"7,3"}}]}"#,
            ] {
                let mut req = server.recv().unwrap();
                let mut raw = String::new();
                req.as_reader().read_to_string(&mut raw).unwrap();
                req.respond(tiny_http::Response::from_string(body).with_status_code(200))
                    .unwrap();
            }
        });
        let target = ProbeTarget {
            base_url: format!("http://127.0.0.1:{port}/v1"),
            model: "probe-model-force".into(),
            provider: ApiProvider::Openai,
            api_key: String::new(),
        };
        let first = probe_target_cached(&target, false)
            .await
            .expect("首次探针应返回判定");
        assert!(!first.verdict.sees_image);
        assert!(!first.cached);

        let refreshed = probe_target_cached(&target, true)
            .await
            .expect("强制重测应成功");
        assert!(refreshed.verdict.sees_image, "强制重测必须覆盖旧缓存");
        assert!(!refreshed.cached);

        let cached = probe_target_cached(&target, false)
            .await
            .expect("缓存命中应成功");
        assert!(cached.verdict.sees_image);
        assert!(cached.cached);
        handle.join().expect("stub 线程");
    }

    /// Anthropic 协议：走 /v1/messages 且图片转换为 base64 image 块；
    /// 文本块回答「七」判能看
    #[tokio::test]
    async fn anthropic_probe_uses_messages_url_and_image_block() {
        let (base, handle) = spawn_stub(
            200,
            r#"{"content":[{"type":"text","text":"图片中的数字是七和三"}]}"#,
        );
        let target = ProbeTarget {
            base_url: base.clone(),
            model: "probe-model-anthropic".into(),
            provider: ApiProvider::Anthropic,
            api_key: "sk-ant-test".into(),
        };
        let out = probe_target_cached(&target, false)
            .await
            .expect("探针应成功");
        assert!(out.verdict.sees_image);
        let (url, raw) = handle.join().expect("stub 线程");
        assert_eq!(url, "/v1/messages");
        let sent: Value = serde_json::from_str(&raw).expect("请求体必须是 JSON");
        assert_eq!(sent["model"], "probe-model-anthropic");
        assert_eq!(
            sent["thinking"],
            serde_json::json!({"type": "disabled"}),
            "Anthropic 探针必须显式关闭思考，避免默认思考吃光输出预算"
        );
        assert_eq!(sent["max_tokens"], 1024);
        let blocks = sent["messages"][0]["content"]
            .as_array()
            .expect("内容块数组");
        let images: Vec<_> = blocks.iter().filter(|b| b["type"] == "image").collect();
        assert_eq!(images.len(), 2, "必须带两张测试图的 image 块");
        assert_eq!(images[0]["source"]["type"], "base64");
        assert_eq!(images[0]["source"]["media_type"], "image/png");
        assert_eq!(images[1]["source"]["type"], "base64");
    }

    /// 仅支持 adaptive 思考的模型会拒绝 `thinking.type=disabled`：探测去掉该字段
    /// 重试一次，其余请求参数保持不变
    #[tokio::test]
    async fn anthropic_probe_retries_without_thinking_when_disabled_rejected() {
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let port = server.server_addr().to_ip().unwrap().port();
        let handle = std::thread::spawn(move || {
            let mut bodies = Vec::new();
            for (status, body) in [
                (
                    400,
                    r#"{"error":{"message":"thinking.type disabled is not supported"}}"#,
                ),
                (
                    200,
                    r#"{"content":[{"type":"text","text":"7,3"}],"stop_reason":"end_turn"}"#,
                ),
            ] {
                let mut req = server.recv().unwrap();
                let mut raw = String::new();
                req.as_reader().read_to_string(&mut raw).unwrap();
                bodies.push(raw);
                req.respond(tiny_http::Response::from_string(body).with_status_code(status))
                    .unwrap();
            }
            bodies
        });
        let target = ProbeTarget {
            base_url: format!("http://127.0.0.1:{port}"),
            model: "probe-thinking-adaptive".into(),
            provider: ApiProvider::Anthropic,
            api_key: String::new(),
        };
        let out = probe_target_cached(&target, false)
            .await
            .expect("拒绝 disabled 后应去字段重试成功");
        assert!(out.verdict.sees_image);
        let bodies = handle.join().expect("stub 线程");
        assert_eq!(bodies.len(), 2, "必须且只能重试一次");
        let first: Value = serde_json::from_str(&bodies[0]).expect("首次请求体");
        let second: Value = serde_json::from_str(&bodies[1]).expect("重试请求体");
        assert_eq!(first["thinking"], serde_json::json!({"type": "disabled"}));
        assert_eq!(first["max_tokens"], 1024);
        assert!(
            second.get("thinking").is_none(),
            "重试必须去掉 thinking 字段：{second}"
        );
        assert_eq!(second["max_tokens"], 1024);
        assert_eq!(second["model"], "probe-thinking-adaptive");
    }

    /// 只返回思考块、没有 text 块的 200 响应必须给出可定位原因（块类型与
    /// stop_reason），且失败不写缓存（连续两次都重新请求）
    #[tokio::test]
    async fn anthropic_probe_reports_thinking_only_reply_without_caching() {
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let port = server.server_addr().to_ip().unwrap().port();
        let handle = std::thread::spawn(move || {
            for _ in 0..2 {
                let mut req = server.recv().unwrap();
                let mut raw = String::new();
                req.as_reader().read_to_string(&mut raw).unwrap();
                req.respond(
                    tiny_http::Response::from_string(
                        r#"{"content":[{"type":"thinking","thinking":"..."}],"stop_reason":"max_tokens"}"#,
                    )
                    .with_status_code(200),
                )
                .unwrap();
            }
        });
        let target = ProbeTarget {
            base_url: format!("http://127.0.0.1:{port}"),
            model: "probe-thinking-only".into(),
            provider: ApiProvider::Anthropic,
            api_key: String::new(),
        };
        let first = probe_target_cached(&target, false).await.unwrap_err();
        assert!(first.contains("thinking"), "错误应带块类型：{first}");
        assert!(
            first.contains("max_tokens"),
            "错误应带 stop_reason：{first}"
        );
        let second = probe_target_cached(&target, false).await.unwrap_err();
        assert!(
            second.contains("thinking"),
            "空正文失败不得进缓存：{second}"
        );
        handle.join().expect("stub 线程");
    }

    /// 上游 HTTP 失败：返回 Err 且不写缓存（连续两次都打桩，桩共用同一端口
    /// 收两份请求也都能回错）
    #[tokio::test]
    async fn failed_probe_is_not_cached() {
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let port = server.server_addr().to_ip().unwrap().port();
        let handle = std::thread::spawn(move || {
            for _ in 0..2 {
                let mut req = server.recv().unwrap();
                let mut raw = String::new();
                req.as_reader().read_to_string(&mut raw).unwrap();
                req.respond(
                    tiny_http::Response::from_string(r#"{"error":"no vision"}"#)
                        .with_status_code(400),
                )
                .unwrap();
            }
        });
        let target = ProbeTarget {
            base_url: format!("http://127.0.0.1:{port}/v1"),
            model: "probe-model-fail".into(),
            provider: ApiProvider::Openai,
            api_key: String::new(),
        };
        let first = probe_target_cached(&target, false).await.unwrap_err();
        assert!(first.contains("HTTP 400"), "错误应带状态码：{first}");
        let second = probe_target_cached(&target, false).await.unwrap_err();
        assert!(second.contains("HTTP 400"), "失败不得进缓存，第二次应重试");
        handle.join().expect("stub 线程");
    }

    /// 判定 → 回合决策：能看图附图；不能看图不附图并给出含模型名的说明；
    /// 探针失败不附图并说明原因
    #[test]
    fn shot_decisions_cover_attach_fallback_and_probe_failure() {
        let sees = VisionVerdict {
            sees_image: true,
            detail: "ok".into(),
        };
        assert_eq!(verdict_decision(&sees, "m"), ShotDecision::attach());

        let unseen = parse_vision_reply("我看不到图片");
        let d = verdict_decision(&unseen, "vision-x");
        assert!(!d.attach);
        let detail = d.detail.expect("降级必须带说明");
        assert!(detail.contains("vision-x"));
        assert!(detail.contains("只用控件树文本"));

        let fail = probe_failure_decision("连接超时");
        assert!(!fail.attach);
        let detail = fail.detail.expect("失败也必须带说明");
        assert!(detail.contains("视觉探针失败"));
        assert!(detail.contains("只用控件树文本"));
    }

    /// 会话级截图决策缓存：存入后读取一致，clear 后清空（注销会话不残留）
    #[test]
    fn session_decision_cache_round_trips_and_clears() {
        let sid = format!("vc-model-cache-{}", std::process::id());
        clear_session_shot_decision(&sid);
        assert!(cached_session_decision(Some(&sid)).is_none());
        let deny = ShotDecision {
            attach: false,
            detail: Some("当前模型不支持看图".into()),
        };
        remember_session_decision(Some(&sid), &deny);
        assert_eq!(cached_session_decision(Some(&sid)), Some(deny));
        clear_session_shot_decision(&sid);
        assert!(cached_session_decision(Some(&sid)).is_none());
        remember_session_decision(None, &ShotDecision::attach());
        assert!(cached_session_decision(None).is_none(), "无会话不缓存");
    }

    /// 语音会话视觉降级判定：已缓存 attach=false 时对在册语音会话返回 true；
    /// 非语音会话 / 未判定 / attach=true 返回 false
    #[test]
    fn voice_vision_blocked_only_reports_known_fallback_for_vc_session() {
        let sid = format!("vc-vision-blocked-{}", std::process::id());
        crate::vc::register_vc_session(&sid);
        assert!(
            !voice_vision_blocked(Some(&sid)),
            "未判定前不阻断（由调用方决定是否探针）"
        );
        remember_session_decision(
            Some(&sid),
            &ShotDecision {
                attach: false,
                detail: Some("不能看图".into()),
            },
        );
        assert!(voice_vision_blocked(Some(&sid)));
        assert!(!voice_vision_blocked(None));
        remember_session_decision(Some(&sid), &ShotDecision::attach());
        assert!(!voice_vision_blocked(Some(&sid)));
        crate::vc::unregister_vc_session(&sid);
    }

    /// 接线守卫：三条命令已注册、flow 在取走截图后调用决策并并入降级说明、
    /// 事件与审计名落盘（避免只写了函数没接线）
    #[test]
    fn production_wiring_covers_commands_flow_and_events() {
        let commands = include_str!("../startup/commands.rs");
        for name in [
            "crate::vc::model::vc_voice_model_get",
            "crate::vc::model::vc_voice_model_set",
            "crate::vc::model::vc_probe_model",
        ] {
            assert!(
                commands.contains(name),
                "命名命令必须在 generate_handler 注册：{name}"
            );
        }
        let flow = include_str!("../bot_chat/flow.rs");
        let take = flow.find("take_pending_shot").expect("flow 必须取待附截图");
        let decide = flow
            .find("decide_voice_shot")
            .expect("flow 必须调用视觉降级判定");
        let note = flow
            .find("append_last_user_note")
            .expect("flow 必须把降级说明并入末条用户消息");
        assert!(
            take < decide && decide < note,
            "顺序必须是取截图 → 判定 → 降级说明：take={take} decide={decide} note={note}"
        );
        let src = include_str!("model.rs");
        for needle in [
            "vc.voice_model_change",
            "vc.probe_model",
            "vc.vision_fallback",
            "vc-vision-fallback",
        ] {
            assert!(src.contains(needle), "事件名必须存在：{needle}");
        }
        let mod_src = include_str!("mod.rs");
        assert!(
            mod_src.contains("clear_session_shot_decision"),
            "注销语音会话必须清掉视觉判定缓存"
        );
        let ui = include_str!("../bot_ui.rs");
        assert!(
            ui.contains("ensure_voice_shot_decision"),
            "动作后反馈必须复用会话级视觉判定（不能每次动作重复探针）"
        );
    }
}
