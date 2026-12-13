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

use std::collections::HashMap;
use std::sync::Mutex;

use rmcp::model::{CallToolResult, Tool, ToolAnnotations};
use serde_json::json;

use super::config::mcp_tool_name;
use super::config::McpServerConfig;
use super::manager::shared;

/// 单个可挂载的外部工具条目（schema 与反查的单一来源）
#[derive(Debug, Clone)]
pub struct McpMountedTool {
    /// agent 看到的 function 名（消歧后）
    pub func_name: String,
    /// 来源服务器配置 id（挂载反查回 `config::io` 按 id 取配置 + call 路由）
    pub server_id: String,
    /// 来源服务器显示名（错误文案/描述兜底用，区别于 id）
    pub server_name: String,
    /// 服务器侧原始工具名（调用时透传）
    pub tool_name: String,
    /// OpenAI function schema（parameters = 服务器给的 inputSchema 原样）
    pub schema: serde_json::Value,
    /// 变更类标记（服务器 annotations 优先，缺省按名启发式；见 [classify_mutating]）
    pub mutating: bool,
}

/// 路由引用：函数名 → 服务器 + 原始工具名。**不含 schema**——路由不需要它
/// （反查可能命中一台当前离线的服务器，那时没有 schema 可给）。
#[derive(Debug, Clone)]
pub struct McpToolRef {
    pub func_name: String,
    pub server_id: String,
    pub server_name: String,
    pub tool_name: String,
    /// 变更类标记（随挂载条目透传；主循环的自检触发按它判定）
    pub mutating: bool,
}

/// 工具结果文本总长上限（字节，与模型循环工具漏斗同源，防爆上下文）
///
/// 取档位预设的均衡档值——MCP 结果在挂载期就被截断（工具还没进模型循环，
/// 那条漏斗管不到），所以这个上限是它唯一的兜底。
const MAX_RESULT_BYTES: usize = crate::bot::constants::TOOL_OUTPUT_BYTES;

/// 单工具 schema 序列化体积上限（字节）。：
/// inputSchema 服务器侧原样透传，无上限会每轮全量拼进 tools JSON。超限不丢
/// 工具（保功能）：参数 schema 降级为宽松空对象，模型按描述调用、服务器侧校验兜底。
const MAX_SCHEMA_BYTES: usize = 8 * 1024;

/// 描述整形：trim + 512 字符截断 + 缺省兜底（描述是模型选工具的主要依据，
/// 超长服务器描述不能挤爆主上下文）
fn shape_description(server_name: &str, t: &Tool) -> String {
    let from_server = t
        .description
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let desc = match from_server {
        Some(d) => d.to_string(),
        None => format!("外部 MCP 工具（服务器：{server_name}）"),
    };
    desc.chars().take(512).collect()
}

/// 构建单条挂载 schema（纯函数）：parameters 用服务器 inputSchema 原样
/// （类型上恒为 object Map；空 Map 也是合法空 schema）。
/// 序列化超 MAX_SCHEMA_BYTES 时降级——宽松空参数 + 描述标注，不丢工具。
fn tool_schema(server_name: &str, func_name: &str, t: &Tool) -> serde_json::Value {
    let desc = shape_description(server_name, t);
    let params = serde_json::Value::Object((*t.input_schema).clone());
    let schema = json!({
        "type": "function",
        "function": {
            "name": func_name,
            "description": desc.clone(),
            "parameters": params,
        }
    });
    let oversized = serde_json::to_string(&schema)
        .map(|s| s.len() > MAX_SCHEMA_BYTES)
        .unwrap_or(true);
    if oversized {
        return json!({
            "type": "function",
            "function": {
                "name": func_name,
                "description": format!("{desc}（inputSchema 过大已省略，按无固定参数调用）"),
                "parameters": { "type": "object", "additionalProperties": true },
            }
        });
    }
    schema
}

/// 64 字节函数名钳制（消歧后缀可能顶破上限）：超限时尾部 8 字节换 6 位哈希。
/// 与 config::mcp_tool_name 同款套路；输入恒 ASCII，按字节截断安全。
fn clamp_fn_name(name: String) -> String {
    const MAX: usize = 64;
    if name.len() <= MAX {
        return name;
    }
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    name.hash(&mut h);
    let suffix = format!("{:06x}", h.finish() & 0xffffff);
    let keep = MAX - suffix.len() - 1;
    format!("{}_{suffix}", &name[..keep])
}

/// 函数名登记簿：`(服务器 id, 工具名) ↔ 函数名` 的双向绑定。
///
/// **已分配的名字不再变**。挂载表按连接槽实时重建，而连接会断、会重连：若每次
/// 重建都按「当前在场顺序」重新编号，同前缀服务器的 `_2` 序号会漂移——模型按旧
/// schema 调的名字会被路由到**另一台**服务器（跨服务器静默错调）。
///
/// 名字一经分配即**占用**（不再释放给别的归属）：服务器改名后旧名仍归它所有，
/// 免得「旧名被别人接管 → 模型的旧调用落到别人头上」。
#[derive(Default)]
pub struct NameRegistry {
    /// 归属 → 函数名
    by_owner: HashMap<(String, String), String>,
    /// 函数名 → 归属（新分配时查重：已用名不许再分给别人）
    by_name: HashMap<String, (String, String)>,
}

impl NameRegistry {
    /// 取该（服务器, 工具）的函数名：已分配过就沿用，没有才新分配。
    ///
    /// 新分配时避开所有**已用名**（含别的服务器已占用的、以及别的工具恰好叫
    /// `read 2` 这种真实名）——保证函数名全局唯一，schema 里不出现重名。
    fn assign(&mut self, server_id: &str, server_name: &str, tool_name: &str) -> String {
        let key = (server_id.to_string(), tool_name.to_string());
        if let Some(name) = self.by_owner.get(&key) {
            return name.clone();
        }
        let base = mcp_tool_name(server_name, tool_name);
        let mut n = 1usize;
        let mut candidate = base.clone();
        while self.by_name.contains_key(&candidate) {
            n += 1;
            candidate = clamp_fn_name(format!("{base}_{n}"));
        }
        self.by_owner.insert(key.clone(), candidate.clone());
        self.by_name.insert(candidate.clone(), key);
        candidate
    }

    /// 反查：函数名 → 归属（服务器 id, 工具名）。
    fn owner(&self, func_name: &str) -> Option<(String, String)> {
        self.by_name.get(func_name).cloned()
    }
}

/// 进程级登记簿（名字跨断连 / 重连稳定）。
static REGISTRY: std::sync::OnceLock<Mutex<NameRegistry>> = std::sync::OnceLock::new();

fn registry() -> &'static Mutex<NameRegistry> {
    REGISTRY.get_or_init(|| Mutex::new(NameRegistry::default()))
}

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

/// 宿主是否拒绝挂载该工具（按服务器侧**原始**工具名）。屏蔽名单匹配的单一事实源：
/// 挂载、设置页计数、「查看工具」的标注三处都走它，免得口径各写一份后漂移。
pub(crate) fn is_blocked_tool_name(tool_name: &str) -> bool {
    BLOCKED_TOOL_NAMES.contains(&tool_name)
}

/// 变更类名字启发式的动词段（按 `_`/`-`/`.` 分段后全等匹配；命中即判变更类）。
/// 只做「改环境」类动作的保守清单：查/读/列/搜类不入表——宁漏勿滥，
/// MCP 工具本来就落「不可核验凭证」的幻觉守卫豁免面，这里误判的代价只是
/// 多触发一次收尾自检，漏判只是少触发。
const MUTATING_NAME_HINTS: &[&str] = &[
    "create",
    "add",
    "update",
    "delete",
    "remove",
    "set",
    "write",
    "edit",
    "patch",
    "insert",
    "move",
    "rename",
    "copy",
    "submit",
    "send",
    "click",
    "fill",
    "type",
    "select",
    "navigate",
    "goto",
    "open",
    "download",
    "upload",
    "install",
    "uninstall",
    "apply",
    "commit",
    "push",
    "merge",
    "rebase",
    "reset",
    "restore",
    "rollback",
    "cancel",
    "clear",
    "flush",
    "start",
    "stop",
    "kill",
    "toggle",
    "enable",
    "disable",
    "grant",
    "revoke",
    "buy",
    "purchase",
    "pay",
    "transfer",
    "approve",
];

/// MCP 工具是否变更类（纯函数，可测）。
/// 服务器 annotations 优先（MCP 规范的 hint 语义）：`read_only_hint=true` 恒否；
/// `destructive_hint=true` 恒是；**只声明 additive（destructive=false）也算变更**——
/// 建文件就是改环境；annotations 在但两个 hint 都缺省时按规范的默认
/// （destructive 默认 true）判是。无 annotations 按工具名分段启发式。
pub(crate) fn classify_mutating(tool_name: &str, annotations: Option<&ToolAnnotations>) -> bool {
    if let Some(a) = annotations {
        if a.read_only_hint == Some(true) {
            return false;
        }
        // destructive 缺省 = true（规范默认），So true/false 两态都判变更
        return true;
    }
    let segments: Vec<String> = tool_name
        .split(['_', '-', '.'])
        .map(|s| s.to_ascii_lowercase())
        .collect();
    // 分段内做包含匹配：复合动词段（deleterow / batch_create）也命中
    segments
        .iter()
        .any(|s| MUTATING_NAME_HINTS.iter().any(|h| s.contains(h)))
}

/// 一台服务器的工具里，宿主会挂给模型的条数（设置页计数用）。
///
/// 与 `build_mounted_tools` 同口径，所以面板上的数字 = 模型真能调到的数量。
/// 不含全局 `MAX_TOTAL_MOUNTED_TOOLS` 那一层：那是跨服务器保序截断，单台计数
/// 反映不了（触顶时靠后的服务器整台被截掉，另行留痕）。
pub(crate) fn mountable_tool_count(tools: &[Tool]) -> usize {
    tools
        .iter()
        .filter(|t| !is_blocked_tool_name(t.name.as_ref()))
        .count()
}

/// 构建挂载条目（纯函数内核，单测直打）。函数名全局唯一：
/// 同 base 撞名加 `_2`/`_3`；后缀撞到**真实工具名**也继续递增
///（评审：A 服务器有 "read" 和 "read 2"、B 服务器（同前缀）有 "read" 时，
/// 朴素计数会产出两个 mcp_p_read_2）——登记簿查重保证 schema 无重名。
///
/// 名字来自登记簿：**同一台服务器的同一个工具，重连前后拿到同一个名字**
/// （消歧序号不随在场服务器变化而漂移）。
pub(crate) fn build_mounted_tools(
    servers: &[(String, String, Vec<Tool>)],
    registry: &mut NameRegistry,
) -> Vec<McpMountedTool> {
    let mut out = Vec::new();
    for (server_id, server_name, tools) in servers {
        for t in tools {
            let tool_name: &str = t.name.as_ref();
            // 屏蔽名单先于名字分配：被屏蔽的工具不进登记簿，dispatch 反查不到
            if is_blocked_tool_name(tool_name) {
                continue;
            }
            if out.len() >= MAX_TOTAL_MOUNTED_TOOLS {
                return out;
            }
            let func = registry.assign(server_id, server_name, tool_name);
            out.push(McpMountedTool {
                schema: tool_schema(server_name, &func, t),
                mutating: classify_mutating(tool_name, t.annotations.as_ref()),
                func_name: func,
                server_id: server_id.clone(),
                server_name: server_name.clone(),
                tool_name: tool_name.to_string(),
            });
        }
    }
    out
}

/// 聚合挂载的总条数上限：单服务器 128、服务器 20，理论上限 2560 条——
/// 全量进 tools JSON 会把每轮请求的 prompt 体量顶爆，且上限随配置线性膨胀
/// 无告警。截断按配置顺序保序（前序服务器优先），触顶时审计留痕。
const MAX_TOTAL_MOUNTED_TOOLS: usize = 512;

/// 当前可挂载条目（读全局连接槽；无连接 → 空表）
pub fn mcp_mounted_tools() -> Vec<McpMountedTool> {
    let mut reg = registry().lock().unwrap_or_else(|e| e.into_inner());
    build_mounted_tools(&shared().mounted(), &mut reg)
}

/// dispatch 反查（阶段 4）：函数名 → 挂载条目（拿 server_id 查配置、tool_name 调远端）。
///
/// **先查登记簿**（名字 ↔ 服务器的绑定跨断连稳定）：服务器当前离线也照样能定位
/// 到它——dispatch 随后走 `ensure_connected` 按需拉起（按需启停：调用这一刻才
/// 启子进程），而不是把模型按旧 schema 调用的名字报成「未知工具」。服务器显示名
/// 从实时挂载表取（取不到 = 服务器已删，退回 id 兜底）。
pub(crate) fn find_mounted(func_name: &str) -> Option<McpToolRef> {
    // 登记簿的锁在取到归属后立刻放掉——下面还要调 mcp_mounted_tools()（它自己
    // 会拿这把锁），std Mutex 不可重入，嵌套持有即死锁。
    let (server_id, tool_name) = {
        let reg = registry().lock().unwrap_or_else(|e| e.into_inner());
        reg.owner(func_name)?
    };
    // 服务器显示名与变更类标记：登记簿只存归属，两者都从实时挂载表取（按
    // server_id + tool_name 对准）；取不到显示名（服务器已删）时退回 id
    //（错误文案兜底用，区别于 id 的语义在正常路径上成立）；取不到标记
    //（服务器已删/离线）判否——离线的工具调用不成功，mutating 标记用不上
    let live = mcp_mounted_tools()
        .into_iter()
        .find(|t| t.server_id == server_id && t.tool_name == tool_name);
    let server_name = live
        .as_ref()
        .map(|t| t.server_name.clone())
        .unwrap_or_else(|| server_id.clone());
    let mutating = live.map(|t| t.mutating).unwrap_or(false);
    Some(McpToolRef {
        func_name: func_name.to_string(),
        server_id,
        server_name,
        tool_name,
        mutating,
    })
}

/// 已挂载的 MCP 工具是否变更类（主循环自检触发与 mutation_succeeded 的判定源）。
/// 反查不到（未挂载/已删）恒否——内置工具走 `registry::TOOLS_TABLE` 自己的表。
pub(crate) fn is_mutating_mounted(func_name: &str) -> bool {
    find_mounted(func_name).map(|r| r.mutating).unwrap_or(false)
}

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

async fn confirm_server_once(
    app: &tauri::AppHandle,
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
async fn destination_gate_for_mcp(
    app: &tauri::AppHandle,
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

// 阶段 4：dispatch 路由桥

/// MCP 工具面的配置严格读取（路径注入，纯 IO 可单测）。
///
/// 「配置读取失败」不得伪装成「服务器已被删除」：`load_config` 按仓库惯例把
/// 解析失败**当空**返回（with_config 的判别式约定），只看它的返回值分不清
/// 「真删了」和「文件坏了」。这里做严格解析探针：
/// - 文件不存在 / 空文件 → `Ok(vec![])`（首次安装 = 无配置，空语义正确）；
/// - 解析失败 → `Err`（坏文件响亮上报，模型拿到可行动的错误而不是误导）；
/// - 解析成功 → 解析出的服务器列表（直接解析 BotConfig，不走会吞错的
///   `load_config`——水合缺失对 dispatch 面无害：stdio 连接参数不依赖它）。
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
    // load_config 是同步文件读（ 评审 HIGH）：挪 spawn_blocking，不阻塞
    // tokio worker——dispatch 的工具调用全在 runtime 线程上 await 这里
    let app_cfg = app.clone();
    let joined = tauri::async_runtime::spawn_blocking(move || {
        load_mcp_servers_strict(crate::bot::config::io::config_path(&app_cfg))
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
            // 能力层收编：两道闸都在调远端之前，先到先拒。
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

/// 拼进主 agent tools JSON 的动态段：`",\n  {schema}..."` 序列（空表 = 空串）。
/// registry::tools_json_with_mcp 把它插进静态 JSON 的尾部 `"\n]"` 之前。
pub(crate) fn mcp_tools_json_body() -> String {
    // 每轮模型请求都拼一次动态段：mounted() 全量 clone + 每工具 schema
    // 序列化 + 字符串拼接。代数缓存——槽位/工具清单任何变更都会 bump
    // （manager::touch_tools_generation），代数没变直接复用上一次拼好的串。
    let gen = shared().tools_generation();
    {
        let cache = TOOLS_JSON_CACHE.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((g, body)) = cache.as_ref() {
            if *g == gen {
                return body.clone();
            }
        }
    }
    let body = build_tools_json_body(&shared().mounted());
    *TOOLS_JSON_CACHE.lock().unwrap_or_else(|e| e.into_inner()) = Some((gen, body.clone()));
    body
}

/// 动态段缓存（代数 → 拼好的 JSON 串）。并发重建都有效、后写覆盖——
/// 指纹是代数本身，不依赖重建顺序。
static TOOLS_JSON_CACHE: std::sync::Mutex<Option<(u64, String)>> = std::sync::Mutex::new(None);

/// 同上（纯函数内核，单测直打）。名字走登记簿——与 dispatch 反查同一本，
/// 否则「模型看到的名字」与「路由用的名字」会分家。
pub(crate) fn build_tools_json_body(servers: &[(String, String, Vec<Tool>)]) -> String {
    let mut reg = registry().lock().unwrap_or_else(|e| e.into_inner());
    let entries = build_mounted_tools(servers, &mut reg);
    let mut s = String::new();
    for e in &entries {
        s.push_str(",\n  ");
        s.push_str(&e.schema.to_string());
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 配置严格读取探针三态：坏文件响亮 Err（不得伪装成「服务器已删除」）、
    /// 无文件/空文件当无配置（首次安装语义）、好文件解出服务器列表。
    /// 这是 M261 判据 2 的防线（实机抓到过伪装形态）。
    #[test]
    fn load_mcp_servers_strict_three_states() {
        let dir = tempfile::tempdir().unwrap();
        // 坏文件 → Err（响亮）
        let bad = dir.path().join("cfg.json");
        std::fs::write(&bad, "{ broken").unwrap();
        let err = load_mcp_servers_strict(bad).unwrap_err();
        assert!(
            err.contains("配置解析失败"),
            "坏文件必须报配置读取失败而不是当空：{err}"
        );
        // 无文件 → Ok 空（首次安装）
        assert!(
            load_mcp_servers_strict(dir.path().join("missing.json"))
                .unwrap()
                .is_empty(),
            "无文件 = 无配置（首次安装语义）"
        );
        // 好文件（带一台服务器）→ 解出列表
        let good = dir.path().join("good.json");
        std::fs::write(
            &good,
            r#"{"schemaVersion":2,"mcpServers":[{"id":"s1","name":"fs","transport":"stdio","enabled":true}]}"#,
        )
        .unwrap();
        let servers = load_mcp_servers_strict(good).unwrap();
        assert_eq!(servers.len(), 1, "好文件应解出服务器列表");
        assert_eq!(servers[0].id, "s1");
    }

    fn tool(name: &str, desc: &str) -> Tool {
        serde_json::from_value(json!({
            "name": name,
            "description": desc,
            "inputSchema": {"type": "object", "properties": {"x": {"type": "string"}}}
        }))
        .unwrap()
    }

    fn tool_with_annotations(name: &str, desc: &str, annotations: serde_json::Value) -> Tool {
        serde_json::from_value(json!({
            "name": name,
            "description": desc,
            "inputSchema": {"type": "object", "properties": {}},
            "annotations": annotations,
        }))
        .unwrap()
    }

    /// 变更类判定：annotations 优先于启发式，hint 缺省按规范默认判是；
    /// 无 annotations 时按工具名分段启发式（查/读类不入表判否）。
    #[test]
    fn classify_mutating_annotations_then_name_heuristic() {
        let ro = json!({"readOnlyHint": true});
        let destructive = json!({"destructiveHint": true});
        let additive = json!({"destructiveHint": false});
        let empty = json!({});
        // read_only 恒否
        assert!(!classify_mutating(
            "whatever",
            Some(&tool_with_annotations("w", "d", ro).annotations.unwrap())
        ));
        // destructive 恒是
        assert!(classify_mutating(
            "whatever",
            Some(
                &tool_with_annotations("w", "d", destructive)
                    .annotations
                    .unwrap()
            )
        ));
        // additive（destructive=false）也是变更——建文件就是改环境
        assert!(classify_mutating(
            "whatever",
            Some(
                &tool_with_annotations("w", "d", additive)
                    .annotations
                    .unwrap()
            )
        ));
        // annotations 在但 hint 全缺省：规范默认 destructive=true
        assert!(classify_mutating(
            "snapshot",
            Some(&tool_with_annotations("s", "d", empty).annotations.unwrap())
        ));
        // 无 annotations 走名字启发式
        assert!(classify_mutating("browser_click", None));
        assert!(classify_mutating("create_task", None));
        assert!(classify_mutating("db-delete-row", None));
        assert!(classify_mutating("db.DELETEROW.v1", None));
        assert!(!classify_mutating("browser_snapshot", None));
        assert!(!classify_mutating("search_notes", None));
        assert!(!classify_mutating("get_weather", None));
        // 大小写是噪声不是语义
        assert!(classify_mutating("Browser_Click", None));
    }

    /// 挂载条目必须带上变更类标记（主循环自检触发的判定源）
    #[test]
    fn build_mounted_tools_stamps_mutating_flag() {
        let tools = vec![
            tool("browser_snapshot", "只读"),
            tool("browser_click", "点击"),
        ];
        let mounted = build(&[server("srv", "Playwright", tools)]);
        let snap = mounted
            .iter()
            .find(|m| m.tool_name == "browser_snapshot")
            .unwrap();
        let click = mounted
            .iter()
            .find(|m| m.tool_name == "browser_click")
            .unwrap();
        assert!(!snap.mutating, "读类工具不得判变更");
        assert!(click.mutating, "点击类工具按启发式判变更");
    }

    /// 导航/下载类工具判定（目的地闸的触发面）：名字分段包含匹配。
    /// browser_* 全族命中（含 browse 片段）——闸的真正起效靠 URL 参数存在，
    /// snapshot/tabs 这类无 URL 参数的工具天然空过，判进闸类无害。
    #[test]
    fn nav_class_tool_matching() {
        assert!(is_nav_class_tool("browser_navigate"));
        assert!(is_nav_class_tool("browser_tabs"));
        assert!(is_nav_class_tool("goto_page"));
        assert!(is_nav_class_tool("download_file"));
        assert!(is_nav_class_tool("fetch_page"));
        assert!(is_nav_class_tool("open_url"));
        assert!(is_nav_class_tool("read-url"));
        assert!(!is_nav_class_tool("list_files"));
        assert!(!is_nav_class_tool("get_weather"));
    }

    /// 入参 JSON 里的 URL 收集：递归数组/对象、只收 http(s)；顺序随 Map
    /// 遍历序（非插入序）语义无关——按集合比
    #[test]
    fn collect_arg_urls_walks_nested_values() {
        let v = serde_json::json!({
            "url": "https://a.com/x",
            "nested": { "links": ["https://b.com", "ftp://c.com", "not a url"] },
            "n": 3,
        });
        let mut out = Vec::new();
        collect_arg_urls(&v, &mut out);
        out.sort();
        assert_eq!(
            out,
            vec!["https://a.com/x".to_string(), "https://b.com".to_string()]
        );
    }

    /// 会话级首调批准缓存：grant 后命中、跨 server_id 不串
    #[test]
    fn server_confirm_grants_are_session_scoped() {
        grant_server("sess-1", "srv-a");
        assert!(server_granted("sess-1", "srv-a"));
        assert!(!server_granted("sess-2", "srv-a"), "别的会话不继承");
        assert!(!server_granted("sess-1", "srv-b"), "别的服务器不继承");
    }

    /// V283 锚点（首调三段决策矩阵，顺序即语义）：grant 命中放行（优先）；
    /// 无人值守直接拒（不得落到 yolo/确认窗）；yolo 放行并记缓存；其余进
    /// 确认窗（文案点名服务器与工具 + 「批准仅本会话内有效」）。
    #[test]
    fn first_call_decision_matrix() {
        use FirstCallDecision::*;
        // grant 命中：放行且优先于一切（无人值守也放）
        assert!(matches!(
            first_call_decision(true, false, false, "srv", "tool"),
            Allow
        ));
        // 无人值守：直接拒（yolo 也不放——没人在场时 yolo 无意义）
        match first_call_decision(false, false, true, "冒烟桩", "mcp_____probe") {
            Deny(text) => {
                assert!(text.contains("无人值守场景不弹确认窗"), "实际 {text}");
                assert!(text.contains("冒烟桩"), "拒文点名服务器");
            }
            other => panic!("无人值守必须 Deny，实际 {other:?}"),
        }
        // yolo：显式全放行，记缓存
        assert!(matches!(
            first_call_decision(false, true, true, "srv", "tool"),
            AllowGrant
        ));
        // 其余：进确认窗，文案三要素
        match first_call_decision(false, true, false, "冒烟桩", "mcp_____probe") {
            Ask { detail } => {
                assert!(detail.contains("冒烟桩"), "点名服务器");
                assert!(detail.contains("mcp_____probe"), "点名工具");
                assert!(detail.contains("批准仅本会话内有效"), "会话级语义");
            }
            other => panic!("默认应进确认窗，实际 {other:?}"),
        }
    }

    fn server(id: &str, name: &str, tools: Vec<Tool>) -> (String, String, Vec<Tool>) {
        (id.into(), name.into(), tools)
    }

    /// 每次构建用一本新登记簿（与生产的进程级登记簿同形，但用例之间互不干扰）
    fn build(servers: &[(String, String, Vec<Tool>)]) -> Vec<McpMountedTool> {
        build_mounted_tools(servers, &mut NameRegistry::default())
    }

    /// 聚合总条数钳：超过 MAX_TOTAL_MOUNTED_TOOLS 保序截尾（前序服务器优先），
    /// 防多服务器大清单把每轮请求的 prompt 体量顶爆且无告警。
    #[test]
    fn build_mounted_tools_truncates_at_total_cap() {
        let per = MAX_TOTAL_MOUNTED_TOOLS / 2 + 5;
        let servers = [
            server(
                "s1",
                "first",
                (0..per).map(|i| tool(&format!("t{i}"), "x")).collect(),
            ),
            server(
                "s2",
                "second",
                (0..per).map(|i| tool(&format!("u{i}"), "x")).collect(),
            ),
        ];
        let out = build(&servers);
        assert_eq!(out.len(), MAX_TOTAL_MOUNTED_TOOLS, "截到总上限");
        // 保序截尾：前序服务器条目全保留，截掉的只有尾段
        let s1 = out.iter().filter(|e| e.server_id == "s1").count();
        assert_eq!(s1, per, "前序服务器条目全保留");
        let below = build(&[server("s1", "first", vec![tool("read", "读")])]);
        assert_eq!(below.len(), 1, "远低于上限不截");
    }

    /// 屏蔽名单：等价 RCE 的外部工具不挂载，**且不分配名字**——名字进不了登记簿，
    /// dispatch 反查就路由不到它（只从 schema 里摘掉、名字照旧分配的话，模型按旧
    /// schema 调的名字仍会真的执行）。判据按服务器身份无关：用户自己加的同款
    /// Playwright 服务器同样拦。
    #[test]
    fn blocked_tool_names_are_neither_mounted_nor_registered() {
        let mut reg = NameRegistry::default();
        let out = build_mounted_tools(
            &[server(
                "s1",
                "playwright",
                vec![
                    tool("browser_run_code_unsafe", "RCE"),
                    tool("browser_navigate", "导航"),
                ],
            )],
            &mut reg,
        );
        assert_eq!(out.len(), 1, "只挂载未被屏蔽的工具");
        assert_eq!(out[0].tool_name, "browser_navigate");
        assert!(
            !reg.by_owner
                .contains_key(&("s1".to_string(), "browser_run_code_unsafe".to_string())),
            "被屏蔽的工具不得进登记簿（否则 dispatch 仍能反查路由到它）"
        );
        assert!(
            reg.by_name
                .values()
                .all(|(_, t)| t != "browser_run_code_unsafe"),
            "登记簿里不得出现被屏蔽工具的任何函数名"
        );
    }

    /// 屏蔽名单同样作用于模型看到的 schema 动态段（build_tools_json_body 与
    /// dispatch 反查同源，都走 build_mounted_tools）。
    #[test]
    fn blocked_tool_names_are_absent_from_tools_json_body() {
        let body = build_tools_json_body(&[server(
            "s1",
            "playwright",
            vec![
                tool("browser_run_code_unsafe", "RCE"),
                tool("browser_navigate", "导航"),
            ],
        )]);
        assert!(
            !body.contains("browser_run_code_unsafe"),
            "被屏蔽的工具不得出现在 tools JSON 里：{body}"
        );
        assert!(
            body.contains("browser_navigate"),
            "其余工具照常挂载：{body}"
        );
    }

    /// 面板计数与挂载同口径：屏蔽名单里的工具不计入——设置页那个「N 个工具」
    /// 必须等于模型真能调到的数量，否则面板显示 25、模型只看到 24。
    #[test]
    fn mountable_count_matches_what_gets_mounted() {
        let tools = vec![
            tool("browser_run_code_unsafe", "RCE"),
            tool("browser_navigate", "导航"),
            tool("browser_snapshot", "快照"),
        ];
        assert_eq!(mountable_tool_count(&tools), 2, "屏蔽名不计入面板计数");
        let mounted = build_mounted_tools(
            &[server("s1", "playwright", tools.clone())],
            &mut NameRegistry::default(),
        );
        assert_eq!(
            mountable_tool_count(&tools),
            mounted.len(),
            "计数口径必须与实际挂载条数一致（同一份清单，模型看到几个就是几个）"
        );
        assert!(is_blocked_tool_name("browser_run_code_unsafe"));
        assert!(!is_blocked_tool_name("browser_navigate"));
        assert_eq!(mountable_tool_count(&[]), 0, "空清单计数为 0");
    }

    #[test]
    fn mounted_entries_carry_names_schema_and_lookup_key() {
        let out = build(&[server("s1", "fs", vec![tool("read", "读文件")])]);
        assert_eq!(out.len(), 1);
        let e = &out[0];
        assert_eq!(e.func_name, "mcp_fs_read");
        assert_eq!(e.server_id, "s1");
        assert_eq!(e.tool_name, "read");
        assert_eq!(e.schema["type"], "function");
        assert_eq!(e.schema["function"]["name"], "mcp_fs_read");
        assert_eq!(e.schema["function"]["description"], "读文件");
        assert_eq!(e.schema["function"]["parameters"]["type"], "object");
    }

    #[test]
    fn same_prefix_tools_are_disambiguated_in_build_order() {
        // 「my tool」和「my.tool」前缀同为 my_tool，read 工具撞名 → 第二个加 _2
        let out = build(&[
            server("a", "my tool", vec![tool("read", "A 的读")]),
            server("b", "my.tool", vec![tool("read", "B 的读")]),
        ]);
        let names: Vec<&str> = out.iter().map(|e| e.func_name.as_str()).collect();
        assert_eq!(names, ["mcp_my_tool_read", "mcp_my_tool_read_2"]);
        // 反查语义：名字唯一可定位（阶段 4 的路由键）
        assert_eq!(out[1].server_id, "b");
    }

    #[test]
    fn disambiguation_suffix_colliding_with_real_tool_name_stays_unique() {
        // 评审：A 有 "read" + "read 2"（净化后 read_2），B（同前缀）有 "read"。
        // 朴素计数会给 B 产出 mcp_p_read_2 —— 与 A 的真实 read_2 重名。
        // used 集合查重后 B 应顺延到 read_3，schema 无重名。
        let out = build(&[
            server("a", "p", vec![tool("read", "A"), tool("read 2", "A2")]),
            server("b", "p", vec![tool("read", "B")]),
        ]);
        let names: Vec<&str> = out.iter().map(|e| e.func_name.as_str()).collect();
        assert_eq!(names, ["mcp_p_read", "mcp_p_read_2", "mcp_p_read_3"]);
        let unique: std::collections::HashSet<&str> = names.iter().copied().collect();
        assert_eq!(unique.len(), names.len(), "函数名必须全局唯一");
    }

    #[test]
    fn disambiguation_is_deterministic_for_sorted_input() {
        // 评审：同一份输入必须产出同一份命名（manager::mounted() 已按
        // server_id 排序后再喂进来）；这里锁纯函数层的确定性。
        let input = [
            server("a", "p", vec![tool("read", "A")]),
            server("b", "p", vec![tool("read", "B")]),
        ];
        let run1: Vec<String> = build(&input).into_iter().map(|e| e.func_name).collect();
        let run2: Vec<String> = build(&input).into_iter().map(|e| e.func_name).collect();
        assert_eq!(run1, run2);
    }

    /// 核心回归：同前缀两台服务器，A 断连期间 **B 的序号不得漂移**。
    ///
    /// 旧实现按「当前在场顺序」重新编号：A 一离开，B 的 `mcp_p_read_2` 就变成
    /// `mcp_p_read`——模型按旧 schema 调 A 的 `mcp_p_read` 会被路由到 **B**
    /// （跨服务器静默错调）。
    #[test]
    fn names_survive_a_server_dropping_out() {
        let mut reg = NameRegistry::default();
        let both = build_mounted_tools(
            &[
                server("a", "p", vec![tool("read", "A")]),
                server("b", "p", vec![tool("read", "B")]),
            ],
            &mut reg,
        );
        assert_eq!(both[0].func_name, "mcp_p_read");
        assert_eq!(both[1].func_name, "mcp_p_read_2");
        // A 断连（重建集合里只剩 B）→ B 的名字不能变
        let only_b = build_mounted_tools(&[server("b", "p", vec![tool("read", "B")])], &mut reg);
        assert_eq!(
            only_b[0].func_name, "mcp_p_read_2",
            "A 断连不能让 B 的消歧序号漂移（否则旧名会落到别人头上）"
        );
        // 旧名仍归 A：模型按旧 schema 调 A 的工具不会落到 B
        assert_eq!(reg.owner("mcp_p_read").unwrap().0, "a");
        assert_eq!(reg.owner("mcp_p_read_2").unwrap().0, "b");
    }

    /// 服务器当前离线时，dispatch 仍要能按名字定位到它——随后走
    /// `ensure_connected` 按需拉起，而不是把模型按旧 schema 调的名字报成「未知工具」。
    #[test]
    fn lookup_resolves_a_tool_of_an_offline_server() {
        {
            let mut reg = registry().lock().unwrap_or_else(|e| e.into_inner());
            reg.assign("offline-probe", "offline probe", "read");
        }
        // 该服务器不在实时挂载表里（没连上）→ 仍能反查到归属
        let r = find_mounted("mcp_offline_probe_read").expect("登记簿里分配过的名字应能反查");
        assert_eq!(r.server_id, "offline-probe");
        assert_eq!(r.tool_name, "read");
    }

    #[test]
    fn missing_description_falls_back_and_long_is_truncated() {
        let mut long = tool("t", "");
        long.description = Some("长".repeat(2000).into());
        let out = build(&[server("s", "srv", vec![tool("nodesc", ""), long])]);
        assert_eq!(
            out[0].schema["function"]["description"],
            "外部 MCP 工具（服务器：srv）"
        );
        let d = out[1].schema["function"]["description"].as_str().unwrap();
        assert_eq!(d.chars().count(), 512);
    }

    #[test]
    fn json_body_is_comma_separated_and_empty_when_no_servers() {
        assert_eq!(build_tools_json_body(&[]), "");
        let body = build_tools_json_body(&[server("s", "fs", vec![tool("a", ""), tool("b", "")])]);
        assert!(body.starts_with(",\n  "), "以逗号开头供拼接：{body}");
        assert!(body.contains("\"mcp_fs_a\""));
        assert!(body.contains("\"mcp_fs_b\""));
        // 必须是合法 JSON 片段：去掉开头逗号、包上数组括号后能 parse
        let v: serde_json::Value =
            serde_json::from_str(&format!("[{}]\n", body.trim_start_matches(','))).unwrap();
        assert_eq!(v.as_array().unwrap().len(), 2);
    }

    /// 超大 inputSchema 降级为宽松空参数 + 描述标注，单 schema 不超上限
    #[test]
    fn oversized_input_schema_degrades_to_permissive_params() {
        let mut props = serde_json::Map::new();
        for i in 0..400 {
            props.insert(
                format!("very_long_property_name_{i}_aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"),
                json!({ "type": "string", "description": "x".repeat(64) }),
            );
        }
        let big: Tool = serde_json::from_value(json!({
            "name": "big",
            "description": "大 schema 工具",
            "inputSchema": { "type": "object", "properties": props }
        }))
        .unwrap();
        let out = build(&[server("s", "srv", vec![big])]);
        let schema = &out[0].schema;
        assert!(
            serde_json::to_string(schema).unwrap().len() <= 8 * 1024,
            "降级后 schema 应在上限内"
        );
        assert_eq!(schema["function"]["parameters"]["type"], "object");
        assert_eq!(
            schema["function"]["parameters"]["additionalProperties"],
            true
        );
        assert!(
            schema["function"]["description"]
                .as_str()
                .unwrap()
                .contains("过大已省略"),
            "描述应标注降级"
        );
    }

    /// 超大 structuredContent 不再无界拼入结果——总量被钳在上限附近，
    /// 截断标注由整段截断统一给出；整形前总字节数一并返回（审计留痕用）
    #[test]
    fn overlong_structured_content_is_capped() {
        // 超限内容按**当前上限**造：上限改档位后写死 50000 的话，
        // 上限调到 128KB 时这条测试就不再触发截断——它会「通过」但什么都没验。
        let overlong = MAX_RESULT_BYTES + 20_000;
        let result: CallToolResult = serde_json::from_value(json!({
            "content": [],
            "structuredContent": { "data": "x".repeat(overlong) },
        }))
        .expect("构造 CallToolResult");
        let (text, original) = shape_result_text(&result);
        assert!(
            text.len() <= MAX_RESULT_BYTES + 60,
            "应在上限附近：{}",
            text.len()
        );
        assert!(text.contains("内容过长已截断"), "应有截断标注");
        assert!(
            original > MAX_RESULT_BYTES,
            "整形前总长应超上限（留痕判据）：{original}"
        );
        assert!(
            text.contains(&format!("原 {original} 字节")),
            "截断标注里的原始字节数应与返回值同一个数：{text:.60}"
        );
    }

    /// 超预算留痕必须真落 bot.log：外部工具不进注册表，内置漏斗的
    /// over_budget 事件对它们不发——这条审计是唯一痕迹。
    #[test]
    fn mcp_over_budget_audit_lands_in_bot_log() {
        let app = tauri::test::mock_app();
        audit_mcp_over_budget(app.handle(), "mcp_probe_over_budget", "probe", 48_000);
        let log = crate::db::paths::data_dir(app.handle()).join("bot.log");
        let content = std::fs::read_to_string(&log).expect("bot.log 应可读");
        assert!(
            content.contains("tool.output.over_budget"),
            "事件名必须落日志"
        );
        assert!(
            content.contains("mcp_probe_over_budget") && content.contains("output_bytes=48000"),
            "工具名与原始字节数必须一起在，末行：{}",
            content.lines().last().unwrap_or_default()
        );
    }

    /// execute_mcp_tool 必须把超限判定接到审计上：它绑死 Wry AppHandle，
    /// MockRuntime 单测直驱不了——用源码文本守卫钉住接线在位（只查生产切片，
    /// 防测试区自我应答）。
    #[test]
    fn execute_mcp_tool_wires_over_budget_audit() {
        let src = include_str!("mount.rs");
        let prod = src
            .split_once("#[cfg(test)]")
            .map(|(p, _)| p)
            .unwrap_or(src);
        assert!(
            prod.contains("if original_bytes > MAX_RESULT_BYTES"),
            "execute_mcp_tool 必须在原始字节数超限时发 over_budget 审计"
        );
    }

    /// 非对象合法 JSON 参数（数组/字符串）不透传远端——透传会变成无参静默调用，
    /// 本地 warn 回显（校验在 call_tool 之前，无需真实连接）
    #[tokio::test]
    async fn non_object_args_are_rejected_before_remote_call() {
        let cfg = McpServerConfig::default();
        let mounted = McpToolRef {
            func_name: "mcp_fs_read".into(),
            server_id: "s1".into(),
            server_name: "fs".into(),
            tool_name: "read".into(),
            mutating: false,
        };
        for args in ["[1,2]", "\"x\"", "42"] {
            let (out, original) = execute_mcp_direct(&cfg, &mounted, args, Some("s-test")).await;
            assert!(
                out.text.contains("必须是 JSON 对象"),
                "args={args} 应本地拒绝：{:?}",
                out.text
            );
            assert_eq!(original, 0, "本地拒绝的调用无原始结果规模可言");
        }
        // 空参（无参工具常见形态）仍按空对象放行——不会卡在本地校验
        let (empty, _) = execute_mcp_direct(&cfg, &mounted, "", Some("s-test")).await;
        assert!(
            !empty.text.contains("必须是 JSON 对象"),
            "空串应放行：{:?}",
            empty.text
        );
    }
}
