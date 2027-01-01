use std::collections::HashMap;
use std::sync::Mutex;

use rmcp::model::{Tool, ToolAnnotations};
use serde_json::json;

use super::BLOCKED_TOOL_NAMES;
use crate::bot::mcp::config::mcp_tool_name;
use crate::bot::mcp::manager::shared;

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
    pub(super) by_owner: HashMap<(String, String), String>,
    /// 函数名 → 归属（新分配时查重：已用名不许再分给别人）
    pub(super) by_name: HashMap<String, (String, String)>,
}

impl NameRegistry {
    /// 取该（服务器, 工具）的函数名：已分配过就沿用，没有才新分配。
    ///
    /// 新分配时避开所有**已用名**（含别的服务器已占用的、以及别的工具恰好叫
    /// `read 2` 这种真实名）——保证函数名全局唯一，schema 里不出现重名。
    pub(super) fn assign(&mut self, server_id: &str, server_name: &str, tool_name: &str) -> String {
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
    pub(super) fn owner(&self, func_name: &str) -> Option<(String, String)> {
        self.by_name.get(func_name).cloned()
    }
}

/// 进程级登记簿（名字跨断连 / 重连稳定）。
static REGISTRY: std::sync::OnceLock<Mutex<NameRegistry>> = std::sync::OnceLock::new();

pub(super) fn registry() -> &'static Mutex<NameRegistry> {
    REGISTRY.get_or_init(|| Mutex::new(NameRegistry::default()))
}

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
pub(super) const MAX_TOTAL_MOUNTED_TOOLS: usize = 512;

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

/// 语音档动态段：只输出内置 Playwright 白名单工具的 schema（空表 = 空串）。
/// 与普通段分开缓存，代数同源（槽位/工具清单变更都会 bump tools_generation）。
pub(crate) fn mcp_tools_json_body_for_voice() -> String {
    let gen = shared().tools_generation();
    {
        let cache = VOICE_TOOLS_JSON_CACHE
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if let Some((g, body)) = cache.as_ref() {
            if *g == gen {
                return body.clone();
            }
        }
    }
    let entries = mcp_mounted_tools();
    let body = voice_tools_json_body_from_entries(&entries);
    *VOICE_TOOLS_JSON_CACHE
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = Some((gen, body.clone()));
    body
}

/// 语音白名单过滤内核（纯函数，单测直打）：只保留归属内置 Playwright 且
/// 工具名在白名单内的条目——其它 MCP 服务器与未列工具一律不拼给语音档。
pub(crate) fn voice_tools_json_body_from_entries(entries: &[McpMountedTool]) -> String {
    let mut s = String::new();
    for e in entries
        .iter()
        .filter(|e| crate::vc::scope::mcp_tool_allowed_in_vc(&e.server_id, &e.tool_name))
    {
        s.push_str(",\n  ");
        s.push_str(&e.schema.to_string());
    }
    s
}

/// 动态段缓存（代数 → 拼好的 JSON 串）。并发重建都有效、后写覆盖——
/// 指纹是代数本身，不依赖重建顺序。
static TOOLS_JSON_CACHE: std::sync::Mutex<Option<(u64, String)>> = std::sync::Mutex::new(None);

/// 语音档动态段缓存（键同为工具代数）。
static VOICE_TOOLS_JSON_CACHE: std::sync::Mutex<Option<(u64, String)>> =
    std::sync::Mutex::new(None);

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
