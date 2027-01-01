//! MCP 外部工具挂载层（阶段 3，机制 A）：连接槽 × 工具快照 → agent 工具清单。
//!
//! 职责（纯增量，不动内置工具（registry::BUILTIN_TOOL_COUNT 个）的任何注册路径）：
//! - `mcp_mounted_tools()`：当前可挂载条目（函数名已消歧、schema 已整形）
//! - `mcp_tools_json_body()`：拼进主 agent tools JSON 尾部的动态段
//! - `find_mounted(func_name)`：阶段 4 dispatch 反查（函数名 → 服务器 id + 原始工具名）
//!
//! 命名：`mcp_{服务器前缀}_{工具名}`（config::mcp_tool_name，64 字节硬上限内）。
//! 不同服务器净化后前缀相同且工具同名会撞名——由 `NameRegistry` 消歧。
//!
//! **名字必须跨断连稳定**（`NameRegistry` 的存在理由）：挂载表按连接槽**实时
//! 重建**，而连接会断、会重连——若每次重建都按「当前在场顺序」重新编号，
//! 同前缀服务器的 `_2` 序号会漂移：模型按旧 schema 调的名字会被路由到**另一台**
//! 服务器（跨服务器静默错调）。登记簿把「名字 ↔ 服务器」的绑定钉住：已分配过
//! 的名字不再变，schema 与 dispatch 反查同源。
//!
//! 会话边界：MCP 工具只进**主 agent** 清单（registry::tools_json_with_mcp 对
//! 子 agent 会话短路返回白名单——设计 §5.1：子 agent 工具面静态、可枚举、可审计）。

mod catalog;

use rmcp::model::CallToolResult;

use super::config::McpServerConfig;
use super::manager::shared;

pub(crate) use catalog::{
    find_mounted, is_blocked_tool_name, is_mutating_mounted, mcp_tools_json_body,
    mcp_tools_json_body_for_voice, mountable_tool_count,
};
pub use catalog::{mcp_mounted_tools, McpMountedTool, McpToolRef, NameRegistry};

/// 工具结果文本总长上限（字节，与模型循环工具漏斗同源，防爆上下文）
///
/// 取档位预设的均衡档值——MCP 结果在挂载期就被截断（工具还没进模型循环，
/// 那条漏斗管不到），所以这个上限是它唯一的兜底。
const MAX_RESULT_BYTES: usize = crate::bot::constants::TOOL_OUTPUT_BYTES;

/// 宿主拒绝挂载的外部工具名（单一事实源，按服务器侧**原始**工具名匹配，与服务器
/// 身份无关——用户自己加的同款服务器同样拦）。
///
/// MCP 工具过 dispatch 的闸栈，但不过工具本体层与能力层的那几道（mutating 分类 /
/// 幻觉守卫 / 目的地闸 / 确认弹窗与授权档 / 分类器兜底 / 沙箱），所以「等价于在宿主
/// 上执行任意代码」的工具不能只靠提示词约束。不挂载即无从调用：schema 里不出现，
/// 名字也进不了登记簿，dispatch 反查不到。
///
/// `browser_run_code_unsafe` 自述「executes arbitrary JavaScript in the Playwright
/// server process and is RCE-equivalent」；它属 core 能力集，而 `--caps` 只能追加
/// 能力、不能移除，宿主侧不挂载是唯一关得掉它的地方。
///
/// 刻意不做成配置字段：设置页保存时按表单字段重建整条服务器配置，前端不认识的
/// 字段每次保存都会被静默抹掉（抹掉 = 重新放开），等于给一个看似可配的开关。
pub(crate) const BLOCKED_TOOL_NAMES: &[&str] = &["browser_run_code_unsafe"];

// ── 能力层收编：首调确认 + 目的地闸（调远端之前的两道闸）──────────────────

/// 过目的地闸的 MCP 工具类（名字分段包含匹配，与 classify_mutating 同套路）：
/// 导航/下载/抓取类工具会把「模型塞进参数的 URL」交给外部执行——那是数据
/// 外传的通道，与 http_request/fetch_url 同一风险面（此前 MCP 是暗道：
/// `check_destination` 唯一调用点在 bot_web/http.rs，Playwright 的
/// browser_navigate 可任意出网）。其余 MCP 工具的 URL 参数不过闸——
/// 不是出口语义。
const MCP_NAV_NAME_HINTS: &[&str] = &["navigate", "goto", "download", "fetch", "browse", "url"];

pub(crate) fn is_nav_class_tool(tool_name: &str) -> bool {
    tool_name.split(['_', '-', '.']).any(|s| {
        MCP_NAV_NAME_HINTS
            .iter()
            .any(|h| s.to_ascii_lowercase().contains(h))
    })
}

/// 从入参 JSON 里收集 http(s) URL 字符串（递归数组/对象；其他标量不参与）
fn collect_arg_urls(v: &serde_json::Value, out: &mut Vec<String>) {
    match v {
        serde_json::Value::String(s) => {
            if s.starts_with("http://") || s.starts_with("https://") {
                out.push(s.clone());
            }
        }
        serde_json::Value::Array(a) => a.iter().for_each(|x| collect_arg_urls(x, out)),
        serde_json::Value::Object(m) => m.values().for_each(|x| collect_arg_urls(x, out)),
        _ => {}
    }
}

/// 会话级首调批准缓存：(session_id, server_id)。批准记会话——对一台外部
/// 服务器的信任是一次会话内的决定，新会话重新问。无配置世代：服务器删除后
/// 条目无害（工具不可达），同 id 重装沿用当次批准可接受（用户已对这台服务器
/// 说过「允许」）。
static SERVER_CONFIRM_GRANTS: std::sync::OnceLock<
    std::sync::Mutex<std::collections::HashSet<(String, String)>>,
> = std::sync::OnceLock::new();

fn confirm_grants() -> &'static std::sync::Mutex<std::collections::HashSet<(String, String)>> {
    SERVER_CONFIRM_GRANTS.get_or_init(|| std::sync::Mutex::new(std::collections::HashSet::new()))
}

fn server_granted(sid: &str, server_id: &str) -> bool {
    confirm_grants()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .contains(&(sid.to_string(), server_id.to_string()))
}

fn grant_server(sid: &str, server_id: &str) {
    confirm_grants()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert((sid.to_string(), server_id.to_string()));
}

/// 服务器首调确认（全部 MCP 工具，调远端之前）：新服务器第一次被调用弹一次
/// 确认，批准记会话。无人值守（interactive=false：程序页运行 / eval）不弹窗
/// 直接拒；yolo 档是用户显式全放行，整层跳过（与目的地闸同口径）。
/// 返回 Some = 已拒（调用方直接返回）；None = 放行。
/// 首调确认三段决策（纯函数可测）：grant 缓存命中 → Allow；无人值守（没人看
/// 弹窗）→ Deny——静默调用外部服务器不可接受，这是能力层最后一条闸；yolo 是
/// 用户显式全放行 → AllowGrant（放行并记会话缓存）；其余 → Ask（弹确认窗）。
/// 顺序即语义：grant 优先于无人值守、无人值守优先于 yolo。
#[derive(Debug)]
enum FirstCallDecision {
    Allow,
    AllowGrant,
    Deny(String),
    Ask { detail: String },
}

fn first_call_decision(
    granted: bool,
    interactive: bool,
    yolo: bool,
    server_name: &str,
    func_name: &str,
) -> FirstCallDecision {
    if granted {
        return FirstCallDecision::Allow;
    }
    if !interactive {
        return FirstCallDecision::Deny(format!(
            "外部 MCP 服务器「{server_name}」未被批准过，无人值守场景不弹确认窗、本次调用拒绝；请改用内置工具或让会话内用户先批准"
        ));
    }
    if yolo {
        return FirstCallDecision::AllowGrant;
    }
    FirstCallDecision::Ask {
        detail: format!(
            "外部 MCP 服务器「{server_name}」将被首次调用（工具 {func_name}）。批准仅本会话内有效；长期信任请在设置页管理该服务器。"
        ),
    }
}

async fn confirm_server_once<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    mounted: &McpToolRef,
    interactive: bool,
    session_id: Option<&str>,
) -> Option<crate::bot::registry::ToolResult> {
    let sid = session_id.unwrap_or("");
    let yolo = crate::bot::perm_mode(app) == crate::bot::PermMode::Yolo;
    let decision = first_call_decision(
        server_granted(sid, &mounted.server_id),
        interactive,
        yolo,
        &mounted.server_name,
        &mounted.func_name,
    );
    match decision {
        FirstCallDecision::Allow => None,
        FirstCallDecision::AllowGrant => {
            grant_server(sid, &mounted.server_id);
            None
        }
        FirstCallDecision::Deny(text) => Some(crate::bot::registry::ToolResult::denied(text)),
        FirstCallDecision::Ask { detail } => {
            if !crate::bot_slash::ask_user_confirm(app, "mcp", &detail, interactive, session_id)
                .await
            {
                return Some(crate::bot::registry::ToolResult::denied(format!(
                    "用户未批准首次调用外部 MCP 服务器「{}」；如需继续请用户确认，或改用内置工具",
                    mounted.server_name
                )));
            }
            grant_server(sid, &mounted.server_id);
            None
        }
    }
}

/// 目的地闸（导航/下载类 MCP 工具，调远端之前）：扫入参里的 URL 型字符串，
/// 逐个过 `check_destination`（白名单 / 会话授权 / 按次确认与 http_request
/// 完全同一套，含 yolo 与无人值守分支）。只闸**入参**——服务器内部重定向
/// 宿主不可见，那是 2-10 专项的边界。返回 Some = 已拒。
async fn destination_gate_for_mcp<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    name: &str,
    mounted: &McpToolRef,
    args_value: &serde_json::Value,
    interactive: bool,
    session_id: Option<&str>,
) -> Option<crate::bot::registry::ToolResult> {
    if !is_nav_class_tool(&mounted.tool_name) {
        return None;
    }
    let mut urls = Vec::new();
    collect_arg_urls(args_value, &mut urls);
    for url in urls {
        let Some(host) = url::Url::parse(&url)
            .ok()
            .and_then(|u| u.host_str().map(str::to_string))
        else {
            continue; // 非 http(s) 或无 host 的串不参与（闸是出口语义）
        };
        if let crate::bot_web::DestOutcome::Denied { reason, .. } =
            crate::bot_web::check_destination(app, name, &host, interactive, session_id).await
        {
            return Some(crate::bot::registry::ToolResult::denied(format!(
                "MCP 工具 {name} 的入参 URL（{url}）被目的地闸拒绝：{reason}"
            )));
        }
    }
    None
}

// ── 语音会话白名单浏览器动作闸：语音确认 + 改动预算 ─────────────────────

/// 语音会话里白名单 MCP 工具的执行前闸（只在语音会话生效，普通聊天零变化）：
/// - 非白名单 MCP 工具即使在语音会话里也拒绝（与 dispatch 范围闸同源，双保险）；
/// - 变更类动作（annotations 判定）先请用户确认（语音浮窗确认卡 + 语音确认），
///   批准后才计入语音改动预算；拒绝 / 超预算不执行；
/// - 只读工具（snapshot / find / wait_for）直接放行。
async fn voice_mcp_action_gate<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    mounted: &McpToolRef,
    args: &str,
    interactive: bool,
    session_id: Option<&str>,
) -> Option<crate::bot::registry::ToolResult> {
    if !crate::vc::is_vc_session(session_id) {
        return None;
    }
    if !crate::vc::scope::mcp_tool_allowed_in_vc(&mounted.server_id, &mounted.tool_name) {
        return Some(crate::bot::registry::ToolResult::denied(format!(
            "⚠️ 语音操控会话里不开放 MCP 工具「{}」；只放行内置 Playwright 浏览器工具白名单。",
            mounted.tool_name
        )));
    }
    if !mounted.mutating {
        return None;
    }
    let detail = voice_mcp_action_detail(&mounted.tool_name, args);
    let approved = crate::bot_slash::ask_user_confirm(
        app,
        &mounted.tool_name,
        &detail,
        interactive,
        session_id,
    )
    .await;
    if !approved {
        return Some(crate::bot::registry::ToolResult::denied(format!(
            "用户未确认语音会话里的浏览器动作「{}」，未执行。",
            mounted.tool_name
        )));
    }
    if let Err(msg) = crate::vc::consume_mutating(session_id) {
        return Some(crate::bot::registry::ToolResult::denied(msg));
    }
    None
}

/// 语音 MCP 动作确认详情（纯函数）：按工具与参数生成人话描述；可能来自识别
/// 文本的部分统一放在「输入：」/「选择：」之后（`private_safe_detail` 据此在
/// 审计 / 系统通知脱敏，确认卡仍展示完整原文）；未知形态不倾倒原始入参。
fn voice_mcp_action_detail(tool_name: &str, args: &str) -> String {
    let v: serde_json::Value = serde_json::from_str(args).unwrap_or(serde_json::Value::Null);
    let s = |k: &str| {
        v.get(k)
            .and_then(|x| x.as_str())
            .map(str::trim)
            .unwrap_or("")
    };
    let clip = |t: &str, n: usize| crate::bot::truncate_for_log(t, n);
    let elem = || -> String {
        let e = s("element");
        if e.is_empty() {
            clip(s("target"), 60)
        } else {
            clip(e, 60)
        }
    };
    match tool_name {
        "browser_navigate" => format!("打开网页：{}", clip(s("url"), 200)),
        "browser_navigate_back" => "浏览器后退到上一页".to_string(),
        "browser_click" => format!("点击网页元素「{}」", elem()),
        "browser_type" => {
            let submit = v.get("submit").and_then(|x| x.as_bool()).unwrap_or(false);
            format!(
                "在网页元素「{}」输入：{}{}",
                elem(),
                clip(s("text"), 80),
                if submit {
                    "（输入后按回车提交）"
                } else {
                    ""
                }
            )
        }
        "browser_fill_form" => {
            let fields = v
                .get("fields")
                .and_then(|x| x.as_array())
                .cloned()
                .unwrap_or_default();
            let pairs: Vec<String> = fields
                .iter()
                .map(|f| {
                    let name = f.get("name").and_then(|x| x.as_str()).unwrap_or("字段");
                    let value = f.get("value").and_then(|x| x.as_str()).unwrap_or("");
                    format!("{}={}", clip(name, 30), clip(value, 60))
                })
                .collect();
            format!(
                "填写网页表单（{} 项）输入：{}",
                fields.len(),
                clip(&pairs.join("；"), 300)
            )
        }
        "browser_press_key" => format!("在浏览器按「{}」键", clip(s("key"), 30)),
        "browser_select_option" => {
            let vals: Vec<String> = v
                .get("values")
                .and_then(|x| x.as_array())
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_str())
                        .map(|x| clip(x, 40))
                        .collect()
                })
                .unwrap_or_default();
            format!("在网页元素「{}」选择：{}", elem(), vals.join("、"))
        }
        "browser_hover" => format!("悬停在网页元素「{}」上", elem()),
        "browser_tabs" => format!("操作浏览器标签页：{}", clip(s("action"), 20)),
        _ => format!("执行浏览器动作：{tool_name}"),
    }
}

// 阶段 4：dispatch 路由桥

/// MCP 工具面的配置严格读取（路径注入，纯 IO 可单测）。
///
/// 「配置读取失败」不得伪装成「服务器已被删除」：`load_config` 按仓库惯例把
/// 解析失败**当空**返回（with_config 的判别式约定），只看它的返回值分不清
/// 「真删了」和「文件坏了」。这里做严格解析探针：
/// - 文件不存在 / 空文件 → `Ok(vec![])`（首次安装 = 无配置，空语义正确）；
/// - 解析失败 → `Err`（坏文件响亮上报，模型拿到可行动的错误而不是误导）；
/// - 解析成功 → 解析出的服务器列表（直接解析 BotConfig，不走会吞错的
///   `load_config`；返回的服务器尚未水合 env/headers——调用方必须走
///   `load_servers_for_dispatch` 补水合，否则调用期子进程与 HTTP 请求头
///   拿不到 keyring 里的机密）。
pub(crate) fn load_mcp_servers_strict(
    path: std::path::PathBuf,
) -> Result<Vec<crate::bot::mcp::config::McpServerConfig>, String> {
    let Ok(raw) = std::fs::read_to_string(&path) else {
        return Ok(Vec::new()); // 无文件 = 无配置（首次安装）
    };
    if raw.trim().is_empty() {
        return Ok(Vec::new());
    }
    serde_json::from_str::<crate::bot::BotConfig>(&raw)
        .map(|cfg| cfg.mcp_servers.unwrap_or_default())
        .map_err(|e| format!("配置解析失败（文件损坏？）：{e}"))
}

/// dispatch 用：严格读取 + 安全水合 keyring 里的 env/headers。
/// 按需拉起的 stdio 子进程与 HTTP 请求头都依赖这些机密（只读 bare 配置
/// 会丢 token / 监听端口等环境变量）；与 `load_config` 同源水合，读失败
/// 仍留空 + WARN，不吞配置解析错误。同步 IO（文件 + 钥匙串），调用方必须
/// 在 blocking 线程上跑。
fn load_servers_for_dispatch<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    path: std::path::PathBuf,
) -> Result<Vec<crate::bot::mcp::config::McpServerConfig>, String> {
    let mut servers = load_mcp_servers_strict(path)?;
    for s in &mut servers {
        crate::bot::mcp::secrets::hydrate_server_secrets(app, s);
    }
    Ok(servers)
}

/// dispatch 查表 miss 时的 MCP 兜底路由。
/// 边界（全部由上游保证，此处不重复）：
/// - 子 agent 会话到不了这里——dispatch 的白名单闸在查表前已拒（MCP 工具不在任何 profile 白名单）；
/// - 审计由 execute_tool_impl 统一包（tool.call / tool.return 已发出）。
/// 服务器删除/禁用/未连接都是**文本返回**（仓库惯例：不炸主循环，模型拿到
/// 明确错误自己绕开）；只有反查不到挂载表（模型编造的工具名）走 Error 状态。
pub(crate) async fn execute_mcp_tool(
    app: &tauri::AppHandle,
    name: &str,
    args: &str,
    session_id: Option<&str>,
    interactive: bool,
) -> crate::bot::registry::ToolResult {
    // elicitation 桥接（D-7）：进程级 app 注册（幂等）——spawn_service 构造
    // ElicitBridge 时取用；早期发现阶段未注册时 elicitation 自动 Decline
    crate::bot::mcp::elicit::set_app(app.clone());
    let Some(mounted) = find_mounted(name) else {
        return crate::bot::registry::ToolResult::error(format!("未知工具：{name}"), Vec::new());
    };
    // 配置读取 + 钥匙串水合是同步 IO：挪 spawn_blocking，不阻塞
    // tokio worker——dispatch 的工具调用全在 runtime 线程上 await 这里
    let app_cfg = app.clone();
    let joined = tauri::async_runtime::spawn_blocking(move || {
        load_servers_for_dispatch(&app_cfg, crate::bot::config::io::config_path(&app_cfg))
    })
    .await
    .map_err(|e| e.to_string());
    let servers = match joined {
        Ok(Ok(servers)) => servers,
        // 读/解析失败（或 join 失败）必须响亮：伪装成「配置为空」会把
        // 「服务器已被删除」的错误发给模型，误导它放弃合法工具
        // （M261 判据 2 的实机缺陷形态）
        Ok(Err(e)) | Err(e) => {
            return crate::bot::registry::ToolResult::error(
                format!("MCP 配置读取失败（{e}），请重试；重试仍失败请检查设置页"),
                Vec::new(),
            );
        }
    };
    let server = servers.into_iter().find(|s| s.id == mounted.server_id);
    match server {
        Some(cfg) if cfg.enabled => {
            // 能力层收编：各道闸都在调远端之前，先到先拒。
            // 1) 服务器首调确认（全部 MCP 工具，批准记会话）
            if let Some(denied) = confirm_server_once(app, &mounted, interactive, session_id).await
            {
                return denied;
            }
            // 2) 导航/下载类工具的 URL 型入参过目的地闸（与 http_request 同一套）
            let args_for_gate: serde_json::Value =
                serde_json::from_str(args).unwrap_or(serde_json::Value::Null);
            if let Some(denied) = destination_gate_for_mcp(
                app,
                name,
                &mounted,
                &args_for_gate,
                interactive,
                session_id,
            )
            .await
            {
                return denied;
            }
            // 3) 语音会话白名单浏览器动作：变更类动作确认 + 语音改动预算
            if let Some(denied) =
                voice_mcp_action_gate(app, &mounted, args, interactive, session_id).await
            {
                return denied;
            }
            let (out, original_bytes) = execute_mcp_direct(&cfg, &mounted, args, session_id).await;
            if original_bytes > MAX_RESULT_BYTES {
                audit_mcp_over_budget(app, name, &mounted.server_name, original_bytes);
            }
            out
        }
        Some(_) => crate::bot::registry::ToolResult::denied(format!(
            "MCP 服务器「{}」已被禁用，工具 {name} 不可用；下轮清单刷新后不再出现",
            mounted.server_name
        )),
        None => crate::bot::registry::ToolResult::denied(format!(
            "MCP 服务器「{}」已被删除，工具 {name} 不可用；下轮清单刷新后不再出现",
            mounted.server_name
        )),
    }
}

/// 外部工具的超预算留痕：内置工具的 `tool.output.over_budget` 在回灌漏斗发
/// （按注册表命中取 cap），外部 MCP 工具不进注册表、那条事件天然缺失——
/// 这里按同一事件名补上，server 字段区分来源。「所有工具调用都有审计」这个
/// 直觉对 MCP 也成立，靠这条补齐；外部工具**不进**幻觉守卫
/// （claims_mutation 只从内置注册表派生，外部工具的落盘行为宿主不可知、
/// 无从给判据）是既有口径，别把这条审计误读成守卫接入。
fn audit_mcp_over_budget<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    tool: &str,
    server: &str,
    original_bytes: usize,
) {
    crate::audit::write_event(
        app,
        crate::audit::AuditLevel::Info,
        "tool.output.over_budget",
        &[
            ("tool", tool.to_string()),
            ("server", server.to_string()),
            ("output_bytes", original_bytes.to_string()),
            ("max_bytes", MAX_RESULT_BYTES.to_string()),
        ],
    );
}

/// 调用内核（无 AppHandle，单测直打）：带超时调远端 + 结果整形。
/// 返回 (结果, 整形前总字节数)——原始规模要进审计留痕（execute_mcp_tool 侧发），
/// 截断后的长度回不去原始值。
pub(crate) async fn execute_mcp_direct(
    cfg: &McpServerConfig,
    mounted: &McpToolRef,
    args: &str,
    session_id: Option<&str>,
) -> (crate::bot::registry::ToolResult, usize) {
    // 参数解析（ 评审：不再把 Null 静默透传远端）——非法 JSON 本地明确回
    // warn 文本，模型拿错误自己重发；空串按空对象（无参工具的常见形态）
    let parsed: serde_json::Value = if args.trim().is_empty() {
        serde_json::json!({})
    } else {
        match serde_json::from_str(args) {
            Ok(v) => v,
            Err(e) => {
                return (
                    crate::bot::registry::ToolResult::warn(
                        format!("MCP 参数不是合法 JSON，未发起调用：{e}；请以 JSON 对象重发参数"),
                        Vec::new(),
                    ),
                    0,
                );
            }
        }
    };
    // 合法 JSON 但非对象（数组/字符串/数字等）也不透传：透传后远端按对象收参
    // 会拿不到字段 → 无参静默调用。本地明确回 warn，模型拿错误自己重发。
    if !parsed.is_object() {
        return (
            crate::bot::registry::ToolResult::warn(
                format!(
                    "MCP 工具参数必须是 JSON 对象，未发起调用：{}；请以 JSON 对象重发参数",
                    mounted.func_name
                ),
                Vec::new(),
            ),
            0,
        );
    }
    // 在途调用登记（D-7 elicitation）：call_locks 已保证同 server 串行，
    // elicitation 到达时按 server_id 反查会话归属；调用完注销（RAII 保证
    // panic/早退也注销）
    struct ActiveCallGuard(String);
    impl Drop for ActiveCallGuard {
        fn drop(&mut self) {
            crate::bot::mcp::elicit::unregister_active_call(&self.0);
        }
    }
    crate::bot::mcp::elicit::register_active_call(&cfg.id, session_id.unwrap_or(""), &cfg.name);
    let _active_guard = ActiveCallGuard(cfg.id.clone());
    match shared().call_tool(cfg, &mounted.tool_name, parsed).await {
        Ok(result) => {
            let (text, original_bytes) = shape_result_text(&result);
            if result.is_error == Some(true) {
                (
                    crate::bot::registry::ToolResult::error(
                        format!("MCP 工具报告错误：\n{text}"),
                        Vec::new(),
                    ),
                    original_bytes,
                )
            } else {
                (
                    crate::bot::registry::ToolResult::ok(text, Vec::new()),
                    original_bytes,
                )
            }
        }
        Err(e) => (
            crate::bot::registry::ToolResult::error(format!("MCP 调用失败：{e}"), Vec::new()),
            0,
        ),
    }
}

/// CallToolResult → 模型可读文本：text 内容原样拼接，非文本块占位说明，
/// structuredContent 附后。总长钳 MAX_RESULT_BYTES（fetch_url 同口径，防爆上下文）。
/// 返回 (文本, 整形前总字节数)——超限留痕要的是原始规模。
fn shape_result_text(result: &CallToolResult) -> (String, usize) {
    let mut parts: Vec<String> = Vec::new();
    for block in &result.content {
        match block {
            rmcp::model::ContentBlock::Text(t) => parts.push(t.text.to_string()),
            rmcp::model::ContentBlock::Image(_) => {
                parts.push("（图片内容：本工具无法在文本回话中展示，请让用户直接查看）".into())
            }
            rmcp::model::ContentBlock::Audio(_) => parts.push("（音频内容，略）".into()),
            rmcp::model::ContentBlock::Resource(_) | rmcp::model::ContentBlock::ResourceLink(_) => {
                parts.push("（内嵌资源内容，略）".into())
            }
            // #[non_exhaustive]：协议升级新增内容类型时兜底
            _ => parts.push("（未知内容类型，略）".into()),
        }
    }
    if let Some(sc) = &result.structured_content {
        // 先序列化按上限钳制再入栈（内存优化：
        // 超大 structuredContent 不先全量入 parts 再 join）；截断标注由下方
        // 整段截断统一给出（sc 钳到上限后加前缀必然再触发总长钳制）
        let mut s = sc.to_string();
        if s.len() > MAX_RESULT_BYTES {
            s = crate::bot::format::truncate_bytes(&s, MAX_RESULT_BYTES);
        }
        parts.push(format!("[structuredContent] {s}"));
    }
    let mut text = if parts.is_empty() {
        "（工具执行完成，无返回内容）".to_string()
    } else {
        parts.join("\n")
    };
    let total = text.len();
    if total > MAX_RESULT_BYTES {
        text = crate::bot::format::truncate_bytes(&text, MAX_RESULT_BYTES);
        text.push_str(&format!("\n\n（内容过长已截断：原 {total} 字节）"));
    }
    (text, total)
}

#[cfg(test)]
pub(crate) use catalog::build_tools_json_body;

#[cfg(test)]
mod tests;
