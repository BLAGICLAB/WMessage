//! UI 自动化工具层（六件套）+ 安全闸。
//!
//! 六件套：`list_windows` / `activate_window` / `ui_inspect` / `ui_click` /
//! `ui_type` / `wait_for_element`。
//!
//! 四道闸（这活儿是替用户操作别的应用，权限面最大，必须层层收）：
//! 1. **总开关**：设置页没开「UI 自动化」时全部拒绝（flag 文件，`ui::ui_enabled`）；
//! 2. **窗口级授权**：每个动作都必须指定 window_id，且该窗口必须真实存在——
//!    不接受裸坐标、不接受「当前前台窗口」这种含糊目标；
//! 3. **危险动作确认**：点「发送 / 提交 / 支付 / 删除」这类按钮前弹窗请用户确认
//!    （60s 无响应默认拒绝）；
//! 4. **敏感控件禁打**：密码框一类控件不接受输入。
//!
//! 每次动作留痕：审计日志（工具 / 窗口 / 控件 / 动作）+ 前后各一张截图（落
//! AI_Gen_Files），截图路径写进工具结果，模型可据此核对动作是否真的生效。
//!
//! 定位（与 Playwright 的分工）：本模块管**页面之外**——原生应用（微信 / 飞书 /
//! Excel）、系统弹窗（下载框 / 支付确认 / 验证码）、接管已登录的窗口。为网站做
//! UI 自动化是降级（坐标点击不如元素定位），不做。

use std::path::PathBuf;

use tauri::AppHandle;

use crate::bot::registry::ToolResult;
use crate::ui::{UiNode, UiWindow};

/// 控件树最大深度（默认；超出即截断——深层树在原生应用里动辄几百节点）
const DEFAULT_MAX_DEPTH: usize = 6;
/// 显式请求深度的硬顶：浏览器 / Electron 的内容控件在窗口壳下第 8 层上下
/// （窗口 → 页签 → 滚动区 → WebArea → 容器 → 控件），默认 6 看不进内容区。
/// 深度硬顶只防极端深树，节点总量另有闸（DEFAULT_MAX_NODES）。
pub(crate) const MAX_DEPTH_LIMIT: usize = 16;

/// 深度参数的统一口径：不传用默认，显式值钳到硬顶（不压回默认值）
fn clamp_max_depth(requested: Option<u64>) -> usize {
    requested
        .map(|d| (d as usize).min(MAX_DEPTH_LIMIT))
        .unwrap_or(DEFAULT_MAX_DEPTH)
}
/// 控件树最多返回多少节点
pub(crate) const DEFAULT_MAX_NODES: usize = 200;
/// wait_for_element 默认等待上限
const DEFAULT_WAIT_MS: i64 = 5_000;
/// wait_for_element 等待上限（硬顶）
const MAX_WAIT_MS: i64 = 30_000;
/// 轮询间隔
const POLL_INTERVAL_MS: u64 = 300;

/// 敏感词侧同款整词豁免（"pin" 子串会误伤 Spinner / shipping / typing）
const SENSITIVE_WHOLE_WORDS: &[&str] = &["pin"];

/// 敏感控件关键词：命中即拒绝输入（密码 / 验证码 / 支付密码）
const SENSITIVE_KEYWORDS: &[&str] = &[
    "password",
    "passwd",
    "密码",
    "验证码",
    "支付密码",
    "安全码",
    "cvv",
    "pin",
];

/// 开关闸：未开启直接拒绝
async fn gate_enabled(app: &AppHandle) -> Option<ToolResult> {
    if crate::ui::ui_enabled(app).await {
        return None;
    }
    Some(ToolResult::denied(
        "UI 自动化未开启：请到 设置页 打开「允许机器人操作桌面界面」后再用这些工具。",
    ))
}

/// 窗口闸：窗口必须真实存在（窗口级授权）
fn gate_window(window_id: &str) -> Result<UiWindow, ToolResult> {
    let windows = match crate::ui::list_windows() {
        Ok(w) => w,
        Err(e) => {
            return Err(ToolResult::error(e, Vec::new()));
        }
    };
    match windows.into_iter().find(|w| w.id == window_id) {
        Some(w) => Ok(w),
        None => Err(ToolResult::denied(format!(
            "窗口 {window_id} 不存在（可能已关闭）。先用 list_windows 重新取窗口列表。"
        ))),
    }
}

/// 窗口身份比对：闸门放行时的那扇窗 vs 动作前再读到的那扇窗
///
/// macOS 的窗口 id 形如 `pid:AXWindows 下标`：窗口 A 关掉后，同应用的新窗口
/// B 会补位到同一下标，旧 id 就指向了另一扇窗。闸门只查「这个 id 还存在」，
/// 查不出「还是不是当初那扇窗」——动作前再核一次标题，变了就是换了窗。
///
/// 闸门放行时窗口就没标题（面板 / 托盘窗）时没有可比信号，按旧口径放行。
fn window_identity_ok(gated: &UiWindow, current: Option<&UiWindow>) -> bool {
    match current {
        None => false,
        Some(c) => gated.title.trim().is_empty() || c.title == gated.title,
    }
}

/// 窗口复用闸：动作前复核窗口身份，换了窗就拒绝动作
fn gate_window_unchanged(window_id: &str, gated: &UiWindow) -> Result<(), ToolResult> {
    let current = match crate::ui::list_windows() {
        Ok(ws) => ws.into_iter().find(|w| w.id == window_id),
        Err(e) => return Err(ToolResult::error(e, Vec::new())),
    };
    if window_identity_ok(gated, current.as_ref()) {
        return Ok(());
    }
    let now_title = current
        .as_ref()
        .map(|w| w.title.as_str())
        .unwrap_or("（窗口已关闭）");
    Err(ToolResult::denied(format!(
        "窗口 {window_id} 已经不是刚才那扇窗了（标题从「{}」变成「{now_title}」）：\
         同一下标补位到了别的窗口，界面可能已经变了。\
         请重新 list_windows 取窗口 id 与控件 id 后再操作。",
        gated.title
    )))
}

/// 危险动作闸：需要确认的点击弹窗等用户点头
///
/// needs_confirm 由调用方判定：应用不在信任名单（见 `click_needs_confirm`）。
async fn gate_dangerous(
    app: &AppHandle,
    tool: &str,
    detail: &str,
    needs_confirm: bool,
    interactive: bool,
    session_id: Option<&str>,
) -> Option<ToolResult> {
    if !needs_confirm {
        return None;
    }
    let approved =
        crate::bot_slash::ask_user_confirm(app, tool, detail, interactive, session_id).await;
    if approved {
        return None;
    }
    Some(ToolResult::denied("用户拒绝了这次操作，未执行。"))
}

/// 整词匹配：词元恰好等于该词（不做正则，避开 Unicode 词边界的坑）
fn contains_word(hay: &str, needle: &str) -> bool {
    hay.split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .any(|w| w == needle)
}

/// 信任名单判定内核（纯函数可测）：应用名 trim 后字面精确比较（大小写敏感）——
/// 应用名来自系统枚举（UiWindow.app），不是用户手打的自由文本；按字面比避免
/// 「微信」误配「微信插件」这类前缀同名的别家应用。名单清洗在 save 侧
/// （sanitize_ui_trusted_apps：trim/去空/去重）。
fn app_is_trusted_in(trusted: &[String], app_name: &str) -> bool {
    let target = app_name.trim();
    !target.is_empty() && trusted.iter().any(|t| t == target)
}

/// 按当前加载配置判定应用是否在信任名单（ui_click / ui_type 共用接线）
fn app_is_trusted<R: tauri::Runtime>(app: &tauri::AppHandle<R>, app_name: &str) -> bool {
    let cfg = crate::bot::load_config(app);
    app_is_trusted_in(&cfg.ui_trusted_apps, app_name)
}

/// 点击是否要用户确认：**应用级白名单是唯一免确认依据**——用户显式信任过的
/// 应用窗口免确认，其余一律确认。此前靠危险关键词表（26 条），第三方应用里
/// 「立即购买」「同意」「授权」「转账」这类变体全不在表内 = 白名单外应用可以
/// 免确认点击，表是打不完的补丁。敏感控件输入闸（SENSITIVE_KEYWORDS 拒绝
/// 输入）与本闸独立，不受信任名单影响——信任应用不等于可以填密码。
fn click_needs_confirm(app_trusted: bool) -> bool {
    !app_trusted
}

/// 点击确认弹窗的 detail 文案（纯函数可测）：点名窗口/应用/控件；白名单外
/// 应用附名单入口提示——确认疲劳的出路是把放心的应用一次性加入名单，
/// 提示文案是那条路的路标。
fn click_confirm_detail(
    window_title: &str,
    app: &str,
    node_title: &str,
    node_role: &str,
    trusted: bool,
) -> String {
    let untitled = node_title.trim().is_empty();
    format!(
        "在「{}」（应用 {}）里点击「{}」{}",
        window_title,
        app,
        if untitled { node_role } else { node_title },
        if trusted {
            String::new()
        } else {
            format!(
                "。{}不在信任名单，每次点击都要确认；把应用「{}」加入设置页「信任应用」名单后可免确认",
                if untitled { "该控件没有标题，" } else { "" },
                app
            )
        }
    )
}

/// ui_type 的文本闸：注入的换行等于按回车键
///
/// 微信 / 飞书 / Electron 这类应用收到回车就当场发送或提交——而本工具的承诺是
/// 「输入完不会自动发出去，发送是另一次 ui_click」。所以带换行的文本直接拒绝，
/// 不静默剥除：剥了模型会以为换行已经打进去，下一轮再发一次。
fn gate_no_line_break(text: &str) -> Option<ToolResult> {
    if text.contains('\n') || text.contains('\r') {
        return Some(ToolResult::denied(
            "ui_type 拒绝带换行符的文本：注入换行等于按回车键，目标应用会当场发送 / 提交，\
             而发送必须是另一次 ui_click。请去掉换行后重试（多行内容按行拆成多次 ui_type）。",
        ));
    }
    None
}

/// 敏感控件角色：这类角色本身就是密码框
///
/// macOS 的密码框角色是 AXSecureTextField，标题常是空的——只按「标题 / 标识里
/// 有没有『密码』这类词」判，等于把闸门交给应用作者的文案习惯。
const SENSITIVE_ROLES: &[&str] = &["AXSecureTextField"];

/// 注入互斥锁：进程级
///
/// 键盘 / 鼠标注入是全局资源：A 会话 focus 完、B 会话插进来 type，文本就进错
/// 控件了（用户看着像自己打的字，实际发到了另一个输入框）。注入段必须整体
/// 串行——锁覆盖「聚焦 + 注入」整段，不只是单个字符。
static INJECT_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// 注入段加锁执行（锁内只有注入本身，不含截图等慢操作）
fn with_inject_lock<T>(f: impl FnOnce() -> T) -> T {
    let _g = crate::db::lock::lock_or_recover(&INJECT_LOCK, "bot_ui::INJECT_LOCK");
    f()
}

/// 前台判定的结论：放行还是拒绝
///
/// 三种输入三种结论——在前台放行、不在前台拒绝、**判不出来也拒绝**（fail-closed）：
/// 宁可少注入一次，也不要把字符打进用户正在用的另一个应用。
fn foreground_verdict(fg: Result<bool, String>) -> Result<(), String> {
    match fg {
        Ok(true) => Ok(()),
        Ok(false) => Err(
            "目标窗口不在前台：键盘注入会落进当前正在使用的应用（前台不是目标窗口）。\
             先调 activate_window 把目标窗口置前，再输入。"
                .to_string(),
        ),
        Err(e) => Err(format!("没法确认目标窗口是否在前台，已放弃注入：{e}")),
    }
}

/// 敏感控件闸：密码 / 验证码一类控件不接受输入
fn gate_sensitive(node: &UiNode) -> Option<ToolResult> {
    // 角色与平台标志优先于文案：密码框的标题可能是空的
    let role = node.role.to_ascii_lowercase();
    if node.is_password || SENSITIVE_ROLES.iter().any(|r| role.eq_ignore_ascii_case(r)) {
        return Some(sensitive_denied(node));
    }
    let hay = format!(
        "{} {} {}",
        node.role,
        node.identifier.clone().unwrap_or_default(),
        node.title
    )
    .to_lowercase();
    if SENSITIVE_KEYWORDS.iter().any(|k| {
        if SENSITIVE_WHOLE_WORDS.contains(k) {
            contains_word(&hay, k)
        } else {
            hay.contains(k)
        }
    }) {
        return Some(sensitive_denied(node));
    }
    None
}

/// 敏感控件拒绝文案（标题空时用角色，模型才知道拦的是哪个控件）
fn sensitive_denied(node: &UiNode) -> ToolResult {
    ToolResult::denied(format!(
        "拒绝操作：目标控件是敏感控件（{}），不代填密码 / 验证码类内容。",
        if node.title.is_empty() {
            &node.role
        } else {
            &node.title
        }
    ))
}

/// 目标解析：控件 id 直接用；否则按标题 / 角色 / 标识模糊匹配树里的控件
fn resolve_target(window_id: &str, target: &str, max_depth: usize) -> Result<UiNode, ToolResult> {
    let t = target.trim();
    if t.is_empty() {
        return Err(ToolResult::denied(
            "缺少 target 参数（控件 id 或控件标题关键词）",
        ));
    }
    // 形如 <pid>:<窗口序号>[.<路径>] 的控件 id：直接用
    if t.contains(':') && t.split(':').count() == 2 {
        let tree = match crate::ui::inspect_tree(window_id, max_depth, DEFAULT_MAX_NODES) {
            Ok(nodes) => nodes,
            Err(e) => return Err(ToolResult::error(e, Vec::new())),
        };
        if let Some(node) = tree.iter().find(|n| n.id == t) {
            return Ok(node.clone());
        }
        return Err(ToolResult::denied(format!(
            "控件 {t} 不在窗口 {window_id} 的当前界面里（界面可能已变，先 ui_inspect 重新看）"
        )));
    }
    // 否则按标题 / 角色 / 标识匹配
    let tree = match crate::ui::inspect_tree(window_id, max_depth, DEFAULT_MAX_NODES) {
        Ok(nodes) => nodes,
        Err(e) => return Err(ToolResult::error(e, Vec::new())),
    };
    let needle = t.to_lowercase();
    let hit = tree
        .iter()
        .find(|n| {
            n.title.to_lowercase().contains(&needle)
                || n.role.to_lowercase().contains(&needle)
                || n.identifier
                    .as_ref()
                    .map(|i| i.to_lowercase().contains(&needle))
                    .unwrap_or(false)
        })
        .cloned();
    match hit {
        Some(n) => Ok(n),
        None => Err(ToolResult::denied(format!(
            "窗口 {window_id} 里找不到匹配「{t}」的控件（先 ui_inspect 看看有哪些控件）"
        ))),
    }
}

/// 动作留痕截图（落 AI_Gen_Files；失败只记日志不阻断动作）
async fn trace_shot(app: &AppHandle, tag: &str) -> Option<PathBuf> {
    let dir = match crate::db::gen_dir(app) {
        Ok(d) => d,
        Err(_) => return None,
    };
    let ts = crate::db::now_ms();
    let path = dir.join(format!("wm-ui-{tag}-{ts}.png"));
    let p = path.clone();
    let ok = tauri::async_runtime::spawn_blocking(move || crate::bot_desktop::capture_to(&p))
        .await
        .unwrap_or(false);
    if ok {
        Some(path)
    } else {
        None
    }
}

/// 语音会话的动作后反馈（docs/VOICE-CONTROL-SCREENCAST-RESEARCH-2026-12-24.md
/// §4.1）：树语义差分优先——差分文本比一张截图
/// 便宜一个量级，模型直接拿到「点了之后界面上什么变了」；树看不出变化（纯
/// 视觉变化或动作没生效）才补 settle 终帧截图（落 AI_Gen_Files，路径进
/// images 给模型视觉确认）。普通聊天（vc=false）零开销，行为与批 1 一致。
/// pre_tree 是动作前的树快照（动作后重读一棵与它 diff）。
async fn vc_action_feedback(
    app: &AppHandle,
    vc: bool,
    window_id: &str,
    title: &str,
    pre_tree: Option<Vec<UiNode>>,
) -> (String, Vec<String>) {
    if !vc {
        return (String::new(), Vec::new());
    }
    let post = crate::vc::context::snapshot_tree(window_id).await;
    let (diff, png) = crate::vc::context::action_feedback(
        window_id,
        title,
        pre_tree.as_deref(),
        post.as_deref().unwrap_or(&[]),
    )
    .await;
    let mut images = Vec::new();
    if let Some(png) = png {
        if let Ok(dir) = crate::db::gen_dir(app) {
            let path = dir.join(format!("wm-ui-vc-settle-{}.png", crate::db::now_ms()));
            if std::fs::write(&path, &png).is_ok() {
                images.push(path.display().to_string());
            }
        }
    }
    (diff, images)
}

// ── 工具 ───────────────────────────────────────────────────────────────────

/// list_windows：列出可接管的窗口
pub async fn tool_list_windows(app: &AppHandle, _args: &str) -> ToolResult {
    if let Some(t) = gate_enabled(app).await {
        return t;
    }
    match crate::ui::list_windows() {
        Ok(windows) => {
            if windows.is_empty() {
                return ToolResult::ok(
                    "当前没有可接管的窗口（只列有标题的窗口；无标题面板 / 托盘窗不在清单里）"
                        .to_string(),
                    Vec::new(),
                );
            }
            let lines: Vec<String> = windows
                .iter()
                .map(|w| {
                    format!(
                        "- id: {} | 应用: {} | 标题: {}{}",
                        w.id,
                        w.app,
                        w.title,
                        if w.focused { "（前台）" } else { "" }
                    )
                })
                .collect();
            ToolResult::ok(
                format!("可接管窗口 {} 个：\n{}", windows.len(), lines.join("\n")),
                Vec::new(),
            )
        }
        Err(e) => ToolResult::error(e, Vec::new()),
    }
}

/// activate_window：把窗口切到前台
pub async fn tool_activate_window(app: &AppHandle, args: &str) -> ToolResult {
    if let Some(t) = gate_enabled(app).await {
        return t;
    }
    let v = crate::bot::parse_args(args);
    let window_id = v["windowId"].as_str().unwrap_or("").trim().to_string();
    if window_id.is_empty() {
        return ToolResult::denied(
            "activate_window 缺少 windowId 参数（先用 list_windows 拿窗口 id）",
        );
    }
    let w = match gate_window(&window_id) {
        Ok(w) => w,
        Err(t) => return t,
    };
    // 置前与注入共用 INJECT_LOCK：并发会话的 activate_window 落在另一会话
    // 「前台校验通过 → 注入」之间时，注入的键盘事件会进被置前的窗口。
    // 平台调用走阻塞线程，锁语义与注入段一致。
    let wid = window_id.clone();
    let act = tauri::async_runtime::spawn_blocking(move || {
        with_inject_lock(|| crate::ui::activate_window(&wid))
    })
    .await
    .unwrap_or_else(|e| Err(format!("激活线程失败：{e}")));
    match act {
        Ok(()) => {
            crate::bot::audit_log(
                app,
                &format!(
                    "ui.activate | window: {window_id} | {}",
                    crate::bot::truncate_for_log(&w.title, 80)
                ),
            );
            ToolResult::ok(format!("已激活窗口：{}（{}）", w.title, w.app), Vec::new())
        }
        Err(e) => ToolResult::error(format!("激活窗口失败：{e}"), Vec::new()),
    }
}

/// ui_inspect：读窗口的控件树
pub async fn tool_ui_inspect(app: &AppHandle, args: &str) -> ToolResult {
    if let Some(t) = gate_enabled(app).await {
        return t;
    }
    let v = crate::bot::parse_args(args);
    let window_id = v["windowId"].as_str().unwrap_or("").trim().to_string();
    if window_id.is_empty() {
        return ToolResult::denied("ui_inspect 缺少 windowId 参数（先用 list_windows 拿窗口 id）");
    }
    let w = match gate_window(&window_id) {
        Ok(w) => w,
        Err(t) => return t,
    };
    let max_depth = clamp_max_depth(v["maxDepth"].as_u64());
    let query = v["query"].as_str().unwrap_or("").trim().to_lowercase();
    let nodes = match crate::ui::inspect_tree(&window_id, max_depth, DEFAULT_MAX_NODES) {
        Ok(n) => n,
        Err(e) => return ToolResult::error(e, Vec::new()),
    };
    let filtered: Vec<&UiNode> = if query.is_empty() {
        nodes.iter().collect()
    } else {
        nodes
            .iter()
            .filter(|n| {
                n.title.to_lowercase().contains(&query)
                    || n.role.to_lowercase().contains(&query)
                    || n.identifier
                        .as_ref()
                        .map(|i| i.to_lowercase().contains(&query))
                        .unwrap_or(false)
                    || n.value
                        .as_ref()
                        .map(|v| v.to_lowercase().contains(&query))
                        .unwrap_or(false)
            })
            .collect()
    };
    if filtered.is_empty() {
        return ToolResult::ok(
            format!(
                "窗口 {}（{}）里没有匹配「{query}」的控件（共读到 {} 个控件）",
                w.title,
                w.app,
                nodes.len()
            ),
            Vec::new(),
        );
    }
    let lines: Vec<String> = filtered
        .iter()
        .take(80)
        .map(|n| {
            let mut s = format!(
                "- id: {} | 角色: {} | 标题: {}",
                n.id,
                if n.role.is_empty() { "?" } else { &n.role },
                if n.title.is_empty() { "-" } else { &n.title }
            );
            if let Some(v) = &n.value {
                if !v.is_empty() {
                    s.push_str(&format!(" | 值: {v}"));
                }
            }
            if n.enabled == Some(false) {
                s.push_str(" | 不可用");
            }
            if n.actionable {
                s.push_str(" | 可直接触发");
            }
            s
        })
        .collect();
    ToolResult::ok(
        format!(
            "窗口 {}（{}）里匹配到 {} 个控件：\n{}",
            w.title,
            w.app,
            filtered.len(),
            lines.join("\n")
        ),
        Vec::new(),
    )
}

/// ui_click：点击窗口里的控件
pub async fn tool_ui_click(
    app: &AppHandle,
    args: &str,
    interactive: bool,
    session_id: Option<&str>,
) -> ToolResult {
    if let Some(t) = gate_enabled(app).await {
        return t;
    }
    let v = crate::bot::parse_args(args);
    let window_id = v["windowId"].as_str().unwrap_or("").trim().to_string();
    if window_id.is_empty() {
        return ToolResult::denied("ui_click 缺少 windowId 参数（先用 list_windows 拿窗口 id）");
    }
    let target = v["target"].as_str().unwrap_or("").trim().to_string();
    let w = match gate_window(&window_id) {
        Ok(w) => w,
        Err(t) => return t,
    };
    let node = match resolve_target(&window_id, &target, MAX_DEPTH_LIMIT) {
        Ok(n) => n,
        Err(t) => return t,
    };
    // 控件身份：闸门审的就是这个节点，动作必须落在同一个控件上
    let identity = crate::ui::NodeIdentity::of(&node);
    // 危险动作闸（应用级白名单 + 语音会话不可逆底线）：信任名单内应用的窗口
    // 点击免确认，其余一律确认——关键词表追不完变体，用户对哪个应用放心就该
    // 由哪个应用说了算。语音会话在白名单之下加一道底线：命中不可逆词表
    // （发送 / 支付 / 删除……）的控件一律确认——语音多一层识别误差，而用户的
    // 双手不在键盘上
    let trusted = app_is_trusted(app, &w.app);
    let vc = crate::vc::is_vc_session(session_id);
    let needs_confirm = click_needs_confirm(trusted)
        || (vc
            && crate::vc::policy::action_is_irreversible(&crate::vc::policy::node_action_text(
                &node,
            )));
    let detail = click_confirm_detail(&w.title, &w.app, &node.title, &node.role, trusted);
    if let Some(t) = gate_dangerous(
        app,
        "ui_click",
        &detail,
        needs_confirm,
        interactive,
        session_id,
    )
    .await
    {
        return t;
    }
    let before = trace_shot(app, "before").await;
    // 窗口复用闸：确认弹窗可能等了很久，期间窗口可能已经换了——动作前再核一次
    if let Err(t) = gate_window_unchanged(&window_id, &w) {
        return t;
    }

    // 语音会话预算：确认过了才计——用户拒绝的动作不占预算
    if let Err(msg) = crate::vc::consume_mutating(session_id) {
        return ToolResult::denied(msg);
    }
    // 语音会话：动作前抓一棵树快照供语义差分（普通聊天零开销）
    let pre_tree = if vc {
        crate::vc::context::snapshot_tree(&window_id).await
    } else {
        None
    };
    let click_res = tauri::async_runtime::spawn_blocking({
        let node_id = node.id.clone();
        move || with_inject_lock(|| crate::ui::press_node(&node_id, &identity))
    })
    .await
    .unwrap_or_else(|e| Err(format!("点击线程失败：{e}")));
    match click_res {
        Ok(()) => {
            let after = trace_shot(app, "after").await;
            crate::bot::audit_log(
                app,
                &format!(
                    "ui.click | window: {window_id} | node: {} | title: {}",
                    node.id,
                    crate::bot::truncate_for_log(&node.title, 60)
                ),
            );
            let mut text = format!(
                "已点击「{}」（控件 {}）",
                if node.title.is_empty() {
                    &node.role
                } else {
                    &node.title
                },
                node.id
            );
            if let Some(b) = &before {
                text.push_str(&format!("\n动作前截图：{}", b.display()));
            }
            if let Some(a) = &after {
                text.push_str(&format!("\n动作后截图：{}", a.display()));
            }
            let (vc_diff, vc_images) =
                vc_action_feedback(app, vc, &window_id, &w.title, pre_tree).await;
            if !vc_diff.is_empty() {
                text.push('\n');
                text.push_str(vc_diff.trim_end());
            }
            for p in &vc_images {
                text.push_str(&format!(
                    "\n动作后窗口截图（界面树无变化，已附供视觉确认）：{p}"
                ));
            }
            if vc_images.is_empty() {
                ToolResult::ok(text, Vec::new())
            } else {
                ToolResult::ok_with_images(text, Vec::new(), vc_images)
            }
        }
        Err(e) => ToolResult::error(format!("点击失败：{e}"), Vec::new()),
    }
}

/// ui_type：往窗口里的输入框输入文本
pub async fn tool_ui_type(
    app: &AppHandle,
    args: &str,
    interactive: bool,
    session_id: Option<&str>,
) -> ToolResult {
    if let Some(t) = gate_enabled(app).await {
        return t;
    }
    let v = crate::bot::parse_args(args);
    let window_id = v["windowId"].as_str().unwrap_or("").trim().to_string();
    if window_id.is_empty() {
        return ToolResult::denied("ui_type 缺少 windowId 参数（先用 list_windows 拿窗口 id）");
    }
    let target = v["target"].as_str().unwrap_or("").trim().to_string();
    let text = v["text"].as_str().unwrap_or("").to_string();
    if text.is_empty() {
        return ToolResult::denied("ui_type 缺少 text 参数（要输入的内容）");
    }
    // 文本闸：注入换行等于按回车键，目标应用会当场发送 / 提交
    if let Some(t) = gate_no_line_break(&text) {
        return t;
    }
    let w = match gate_window(&window_id) {
        Ok(w) => w,
        Err(t) => return t,
    };
    let node = match resolve_target(&window_id, &target, MAX_DEPTH_LIMIT) {
        Ok(n) => n,
        Err(t) => return t,
    };
    // 敏感控件闸
    if let Some(t) = gate_sensitive(&node) {
        return t;
    }
    // 控件身份：闸门审的就是这个节点，注入必须落在同一个控件上
    let identity = crate::ui::NodeIdentity::of(&node);
    // 前台闸：键盘事件路由给前台应用，目标窗口不在前台就会打进用户正在用的
    // 另一个应用（另一扇聊天窗、终端、地址栏）。判不出来也不注入。
    if let Err(msg) = foreground_verdict(crate::ui::window_is_foreground(&window_id)) {
        return ToolResult::denied(msg);
    }
    // 危险动作闸：往「发送 / 提交」框里打字同样要确认（点了发送就是发出去）。
    // 信任名单内应用的窗口操作免确认（应用级白名单与 ui_click 同口径）；语音
    // 会话叠加不可逆底线（命中词表的控件一律确认）
    let trusted = app_is_trusted(app, &w.app);
    let vc = crate::vc::is_vc_session(session_id);
    let needs_confirm = click_needs_confirm(trusted)
        || (vc
            && crate::vc::policy::action_is_irreversible(&crate::vc::policy::node_action_text(
                &node,
            )));
    let detail = format!(
        "在「{}」（应用 {}）的「{}」里输入：{}",
        w.title,
        w.app,
        if node.title.is_empty() {
            &node.role
        } else {
            &node.title
        },
        crate::bot::truncate_for_log(&text, 60)
    );
    if let Some(t) = gate_dangerous(
        app,
        "ui_type",
        &detail,
        needs_confirm,
        interactive,
        session_id,
    )
    .await
    {
        return t;
    }
    let before = trace_shot(app, "before").await;
    // 窗口复用闸：确认弹窗可能等了很久，期间窗口可能已经换了——注入前再核一次
    if let Err(t) = gate_window_unchanged(&window_id, &w) {
        return t;
    }

    // 语音会话预算：确认过了才计——用户拒绝的动作不占预算
    if let Err(msg) = crate::vc::consume_mutating(session_id) {
        return ToolResult::denied(msg);
    }
    // 语音会话：动作前抓一棵树快照供语义差分（普通聊天零开销）
    let pre_tree = if vc {
        crate::vc::context::snapshot_tree(&window_id).await
    } else {
        None
    };
    let node_id = node.id.clone();
    let typed = text.clone();
    let wid = window_id.clone();
    let res = tauri::async_runtime::spawn_blocking(move || {
        with_inject_lock(|| {
            crate::ui::focus_node(&node_id, &identity)?;
            // 锁内复检前台：进入本锁之前经过确认弹窗（最长 60s）、截图、窗口
            // 复核与等锁——每个 await 点之间用户都可能切走前台。入口处的前台
            // 校验只负责快速失败，真正作数的是这一道。
            foreground_verdict(crate::ui::window_is_foreground(&wid))?;
            crate::ui::type_text(&typed)
        })
    })
    .await
    .unwrap_or_else(|e| Err(format!("输入线程失败：{e}")));
    match res {
        Ok(()) => {
            let after = trace_shot(app, "after").await;
            crate::bot::audit_log(
                app,
                &format!(
                    "ui.type | window: {window_id} | node: {} | {} chars",
                    node.id,
                    text.chars().count()
                ),
            );
            let mut out = format!(
                "已输入 {} 个字符到「{}」（控件 {}）",
                text.chars().count(),
                if node.title.is_empty() {
                    &node.role
                } else {
                    &node.title
                },
                node.id
            );
            if let Some(b) = &before {
                out.push_str(&format!("\n动作前截图：{}", b.display()));
            }
            if let Some(a) = &after {
                out.push_str(&format!("\n动作后截图：{}", a.display()));
            }
            let (vc_diff, vc_images) =
                vc_action_feedback(app, vc, &window_id, &w.title, pre_tree).await;
            if !vc_diff.is_empty() {
                out.push('\n');
                out.push_str(vc_diff.trim_end());
            }
            for p in &vc_images {
                out.push_str(&format!(
                    "\n动作后窗口截图（界面树无变化，已附供视觉确认）：{p}"
                ));
            }
            if vc_images.is_empty() {
                ToolResult::ok(out, Vec::new())
            } else {
                ToolResult::ok_with_images(out, Vec::new(), vc_images)
            }
        }
        Err(e) => ToolResult::error(format!("输入失败：{e}"), Vec::new()),
    }
}

/// wait_for_element：等某个控件出现
pub async fn tool_wait_for_element(app: &AppHandle, args: &str) -> ToolResult {
    if let Some(t) = gate_enabled(app).await {
        return t;
    }
    let v = crate::bot::parse_args(args);
    let window_id = v["windowId"].as_str().unwrap_or("").trim().to_string();
    if window_id.is_empty() {
        return ToolResult::denied(
            "wait_for_element 缺少 windowId 参数（先用 list_windows 拿窗口 id）",
        );
    }
    let query = v["query"].as_str().unwrap_or("").trim().to_lowercase();
    if query.is_empty() {
        return ToolResult::denied(
            "wait_for_element 缺少 query 参数（要找的控件标题 / 角色关键词）",
        );
    }
    let timeout_ms = v["timeoutMs"]
        .as_i64()
        .unwrap_or(DEFAULT_WAIT_MS)
        .clamp(0, MAX_WAIT_MS);
    let w = match gate_window(&window_id) {
        Ok(w) => w,
        Err(t) => return t,
    };
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(timeout_ms as u64);
    loop {
        let nodes = crate::ui::inspect_tree(&window_id, MAX_DEPTH_LIMIT, DEFAULT_MAX_NODES)
            .unwrap_or_default();
        if let Some(node) = nodes.iter().find(|n| {
            n.title.to_lowercase().contains(&query)
                || n.role.to_lowercase().contains(&query)
                || n.identifier
                    .as_ref()
                    .map(|i| i.to_lowercase().contains(&query))
                    .unwrap_or(false)
        }) {
            return ToolResult::ok(
                format!(
                    "已找到控件「{}」（id: {}，角色 {}），出现在「{}」（{}）",
                    if node.title.is_empty() {
                        &node.role
                    } else {
                        &node.title
                    },
                    node.id,
                    node.role,
                    w.title,
                    w.app
                ),
                Vec::new(),
            );
        }
        if std::time::Instant::now() >= deadline {
            return ToolResult::error(
                format!(
                    "等待 {:?} 结束：窗口「{}」（{}）里始终没出现匹配「{}」的控件",
                    std::time::Duration::from_millis(timeout_ms as u64),
                    w.title,
                    w.app,
                    query
                ),
                Vec::new(),
            );
        }
        tokio::time::sleep(std::time::Duration::from_millis(POLL_INTERVAL_MS)).await;
    }
}

/// ui_key：往前台窗口的焦点控件注入一个白名单键
///
/// 只接受 `parse_ui_key` 白名单内的键名（不接受任意组合键——组合键空间太大且
/// 不可审）。回车等于确认 / 发送：语音会话里一律弹窗确认（`vc::policy` 的
/// 底线口径），普通聊天随应用级白名单。
pub async fn tool_ui_key(
    app: &AppHandle,
    args: &str,
    interactive: bool,
    session_id: Option<&str>,
) -> ToolResult {
    if let Some(t) = gate_enabled(app).await {
        return t;
    }
    let v = crate::bot::parse_args(args);
    let window_id = v["windowId"].as_str().unwrap_or("").trim().to_string();
    if window_id.is_empty() {
        return ToolResult::denied("ui_key 缺少 windowId 参数（先用 list_windows 拿窗口 id）");
    }
    let key_name = v["key"].as_str().unwrap_or("").trim().to_string();
    let key = match crate::ui::parse_ui_key(&key_name) {
        Some(k) => k,
        None => {
            return ToolResult::denied(format!(
                "不支持的键名「{key_name}」。允许的键名：enter、tab、escape、backspace、delete、\
                 home、end、pageup、pagedown、up、down、left、right、find（查找）、selectAll（全选）。\
                 不接受任意组合键。"
            ));
        }
    };
    let w = match gate_window(&window_id) {
        Ok(w) => w,
        Err(t) => return t,
    };
    // 前台闸（fail-closed）：键盘事件路由给前台应用的焦点控件，目标窗口不在
    // 前台就会打进用户正在用的另一个应用。同 ui_type 口径。
    if let Err(msg) = foreground_verdict(crate::ui::window_is_foreground(&window_id)) {
        return ToolResult::denied(msg);
    }
    // 危险动作闸：白名单口径 ∪（语音会话里的回车——回车等于确认 / 发送）
    let trusted = app_is_trusted(app, &w.app);
    let vc = crate::vc::is_vc_session(session_id);
    let detail = format!(
        "在「{}」（应用 {}）里按下 {}",
        w.title,
        w.app,
        key.display_name()
    );
    if let Some(t) = gate_dangerous(
        app,
        "ui_key",
        &detail,
        crate::vc::policy::key_needs_confirm(trusted, vc, key),
        interactive,
        session_id,
    )
    .await
    {
        return t;
    }
    let before = trace_shot(app, "before").await;
    // 窗口复用闸：确认弹窗可能等了很久，期间窗口可能已经换了——注入前再核一次
    if let Err(t) = gate_window_unchanged(&window_id, &w) {
        return t;
    }

    // 语音会话预算：确认过了才计——用户拒绝的动作不占预算
    if let Err(msg) = crate::vc::consume_mutating(session_id) {
        return ToolResult::denied(msg);
    }
    // 语音会话：动作前抓一棵树快照供语义差分（普通聊天零开销）
    let pre_tree = if vc {
        crate::vc::context::snapshot_tree(&window_id).await
    } else {
        None
    };
    let wid = window_id.clone();
    let res = tauri::async_runtime::spawn_blocking(move || {
        with_inject_lock(|| {
            // 锁内复检前台：确认弹窗（最长 60s）与截图期间用户可能切走前台
            foreground_verdict(crate::ui::window_is_foreground(&wid))?;
            crate::ui::send_key(key)
        })
    })
    .await
    .unwrap_or_else(|e| Err(format!("按键线程失败：{e}")));
    match res {
        Ok(()) => {
            let after = trace_shot(app, "after").await;
            crate::bot::audit_log(
                app,
                &format!(
                    "ui.key | window: {window_id} | key: {} | app: {}",
                    key.display_name(),
                    w.app
                ),
            );
            let mut out = format!("已按下 {}（窗口「{}」）", key.display_name(), w.title);
            if let Some(b) = &before {
                out.push_str(&format!("\n动作前截图：{}", b.display()));
            }
            if let Some(a) = &after {
                out.push_str(&format!("\n动作后截图：{}", a.display()));
            }
            let (vc_diff, vc_images) =
                vc_action_feedback(app, vc, &window_id, &w.title, pre_tree).await;
            if !vc_diff.is_empty() {
                out.push('\n');
                out.push_str(vc_diff.trim_end());
            }
            for p in &vc_images {
                out.push_str(&format!(
                    "\n动作后窗口截图（界面树无变化，已附供视觉确认）：{p}"
                ));
            }
            if vc_images.is_empty() {
                ToolResult::ok(out, Vec::new())
            } else {
                ToolResult::ok_with_images(out, Vec::new(), vc_images)
            }
        }
        Err(e) => ToolResult::error(format!("按键失败：{e}"), Vec::new()),
    }
}

/// ui_scroll：滚动窗口内容
///
/// 滚轮事件路由给光标下的窗口：工具先把光标移到窗口中心再滚（用户会看见光标
/// 动一下）。前台闸挡住「滚错窗口」的大多数情况——被别的窗口盖住时滚的就是
/// 盖住它的那扇，与坐标兜底点击同款风险，如实告知不假装没这回事。
pub async fn tool_ui_scroll(
    app: &AppHandle,
    args: &str,
    interactive: bool,
    session_id: Option<&str>,
) -> ToolResult {
    if let Some(t) = gate_enabled(app).await {
        return t;
    }
    let v = crate::bot::parse_args(args);
    let window_id = v["windowId"].as_str().unwrap_or("").trim().to_string();
    if window_id.is_empty() {
        return ToolResult::denied("ui_scroll 缺少 windowId 参数（先用 list_windows 拿窗口 id）");
    }
    let direction = match v["direction"]
        .as_str()
        .unwrap_or("")
        .trim()
        .to_lowercase()
        .as_str()
    {
        "up" => crate::ui::UiScrollDirection::Up,
        "down" => crate::ui::UiScrollDirection::Down,
        other => {
            return ToolResult::denied(format!(
                "direction 只接受 up（上滚，往回看）或 down（下滚），收到「{other}」"
            ));
        }
    };
    let lines = v["lines"].as_i64().unwrap_or(5).clamp(1, 30);
    let w = match gate_window(&window_id) {
        Ok(w) => w,
        Err(t) => return t,
    };
    // 前台闸（fail-closed）：与坐标兜底点击同一理由——前台窗口才值得信任
    // 「光标落点就是目标窗口」
    if let Err(msg) = foreground_verdict(crate::ui::window_is_foreground(&window_id)) {
        return ToolResult::denied(msg);
    }
    // 危险动作闸：滚动不改状态，随应用级白名单口径（语音会话不叠加底线——
    // 滚动不在不可逆词表语义里）
    let trusted = app_is_trusted(app, &w.app);
    let detail = format!(
        "在「{}」（应用 {}）里{} {} 行",
        w.title,
        w.app,
        if direction == crate::ui::UiScrollDirection::Up {
            "上滚"
        } else {
            "下滚"
        },
        lines
    );
    if let Some(t) = gate_dangerous(
        app,
        "ui_scroll",
        &detail,
        click_needs_confirm(trusted),
        interactive,
        session_id,
    )
    .await
    {
        return t;
    }
    if let Err(t) = gate_window_unchanged(&window_id, &w) {
        return t;
    }
    let dir = direction;
    let wid = window_id.clone();
    let res = tauri::async_runtime::spawn_blocking(move || {
        with_inject_lock(|| {
            foreground_verdict(crate::ui::window_is_foreground(&wid))?;
            crate::ui::scroll_window(&wid, dir, lines)
        })
    })
    .await
    .unwrap_or_else(|e| Err(format!("滚动线程失败：{e}")));
    match res {
        Ok(()) => {
            crate::bot::audit_log(
                app,
                &format!(
                    "ui.scroll | window: {window_id} | direction: {} | lines: {lines} | app: {}",
                    if dir == crate::ui::UiScrollDirection::Up {
                        "up"
                    } else {
                        "down"
                    },
                    w.app
                ),
            );
            ToolResult::ok(
                format!(
                    "已{} {} 行（窗口「{}」）",
                    if dir == crate::ui::UiScrollDirection::Up {
                        "上滚"
                    } else {
                        "下滚"
                    },
                    lines,
                    w.title
                ),
                Vec::new(),
            )
        }
        Err(e) => ToolResult::error(format!("滚动失败：{e}"), Vec::new()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 点击确认判定 = 应用级白名单（唯一免确认依据）：名单内免确认、其余一律
    /// 确认（含无标题控件——白名单外的应用整窗都不信任，无需再分标题有无）
    #[test]
    fn click_confirm_is_decided_by_app_trust_alone() {
        assert!(click_needs_confirm(false), "白名单外默认确认");
        assert!(!click_needs_confirm(true), "信任应用免确认");
    }

    /// 信任名单判定：trim 后字面精确比较（大小写敏感），空名不命中——
    /// 应用名来自系统枚举，填错了等同于没加（弹窗照旧），不会误放行别家应用
    #[test]
    fn app_trust_matching_is_exact_and_trimmed() {
        let trusted = vec!["微信".to_string(), "Finder".to_string()];
        assert!(app_is_trusted_in(&trusted, "微信"));
        assert!(app_is_trusted_in(&trusted, " 微信 "), "首尾空白是输入噪声");
        assert!(app_is_trusted_in(&trusted, "Finder"));
        assert!(
            !app_is_trusted_in(&trusted, "finder"),
            "大小写敏感：不误放行"
        );
        assert!(!app_is_trusted_in(&trusted, "微信插件"), "前缀同名不误配");
        assert!(!app_is_trusted_in(&trusted, ""));
        assert!(!app_is_trusted_in(&[], "微信"), "空名单 = 全部要确认");
    }

    /// 信任名单接线：load_config 读 bot-config.json 的 uiTrustedApps，
    /// 改配置后立即生效（不缓存旧值），文件缺失回默认全员确认。
    #[test]
    fn app_is_trusted_reads_ui_trusted_apps_from_loaded_config() {
        let app = tauri::test::mock_app();
        let path = crate::bot::config::io::config_path(app.handle());
        let _ = std::fs::remove_file(&path);
        assert!(
            !app_is_trusted(app.handle(), "Finder"),
            "无配置默认全部要确认"
        );
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        let write = |apps: &str| {
            std::fs::write(
                &path,
                format!(
                    r#"{{"schemaVersion":{},"uiTrustedApps":{apps}}}"#,
                    crate::bot::config::types::BOT_CONFIG_SCHEMA_VERSION
                ),
            )
            .unwrap();
        };
        write(r#"["Finder"]"#);
        assert!(app_is_trusted(app.handle(), "Finder"));
        assert!(!app_is_trusted(app.handle(), "Safari"));
        write(r#"["Safari"]"#);
        assert!(app_is_trusted(app.handle(), "Safari"), "改配置后立即生效");
        assert!(!app_is_trusted(app.handle(), "Finder"));
        let _ = std::fs::remove_file(&path);
    }

    /// 深度上限语义：显式请求被尊重到硬顶，而不是被压回默认值
    ///
    /// 浏览器 / Electron 的内容控件在窗口壳下第 8 层上下（窗口 → 页签 →
    /// 滚动区 → WebArea → 容器 → 控件），默认 6 看不进内容区；把模型显式
    /// 要的深度压回 6，等于「网页里的控件永远不可见」。
    #[test]
    fn requested_depth_is_honored_up_to_the_hard_limit() {
        assert_eq!(clamp_max_depth(None), 6, "不传用默认值");
        assert_eq!(clamp_max_depth(Some(2)), 2, "显式给浅值照收");
        assert_eq!(clamp_max_depth(Some(16)), 16, "网页内容区需要 16 层");
        assert_eq!(clamp_max_depth(Some(999)), 16, "超界钳到硬顶，不压回默认值");
    }

    /// ui_type 不接受带换行的文本：注入换行等于按回车键，会当场发出去
    #[test]
    fn ui_type_rejects_text_carrying_line_breaks() {
        assert!(
            gate_no_line_break("早上好\n").is_some(),
            "带换行的文本必须被拒绝（否则回车键把消息直接发出去）"
        );
        assert!(
            gate_no_line_break("早上好\r\n").is_some(),
            "CRLF 同样要拒绝"
        );
        assert!(
            gate_no_line_break("早上好\r").is_some(),
            "单独的 CR 也是回车键"
        );
        assert!(
            gate_no_line_break("早上好").is_none(),
            "普通单行文本不该被拦"
        );
    }

    /// 注入前的前台闸：目标窗口不在前台、或者判不出来，都不注入
    #[test]
    fn injection_must_wait_for_the_target_window_to_come_to_front() {
        assert!(
            foreground_verdict(Ok(true)).is_ok(),
            "目标窗口在前台才允许注入"
        );
        assert!(
            foreground_verdict(Ok(false)).is_err(),
            "不在前台必须拒绝（键盘事件会打进用户正在用的应用）"
        );
        assert!(
            foreground_verdict(Err("读不到前台窗口".to_string())).is_err(),
            "判不出来也必须拒绝（fail-closed）"
        );
    }

    /// 敏感控件闸：密码 / 验证码类角色要拦
    #[test]
    fn sensitive_gate_hits_password_fields() {
        let node = UiNode {
            id: "1:0.0".into(),
            role: "AXSecureTextField".into(),
            title: "密码".into(),
            description: String::new(),
            value: None,
            identifier: None,
            enabled: Some(true),
            position: None,
            size: None,
            depth: 0,
            actionable: false,
            is_password: false,
        };
        assert!(gate_sensitive(&node).is_some(), "密码框必须拒绝");
        let normal = UiNode {
            role: "AXTextField".into(),
            title: "搜索框".into(),
            ..node
        };
        assert!(gate_sensitive(&normal).is_none(), "普通输入框不该拦");
    }

    /// 敏感词 "pin" 按整词匹配：子串匹配会把 Spinner / shipping / typing
    /// 这类控件当密码框拒掉——危险词侧的 "ok" 早有同款整词豁免
    #[test]
    fn sensitive_pin_matches_whole_word_only() {
        let mk = |role: &str, title: &str| UiNode {
            id: "1:0.0".into(),
            role: role.into(),
            title: title.into(),
            description: String::new(),
            value: None,
            identifier: None,
            enabled: Some(true),
            position: None,
            size: None,
            depth: 0,
            actionable: false,
            is_password: false,
        };
        for (role, title) in [
            ("AXButton", "Spinner"),
            ("AXTextField", "shipping"),
            ("AXTextField", "typing"),
            ("AXButton", "Spinning wheel"),
        ] {
            let n = mk(role, title);
            assert!(
                gate_sensitive(&n).is_none(),
                "{title} 不是密码框，不该被 pin 子串误伤"
            );
        }
        // 真正的 PIN 输入框（整词）照拦
        assert!(gate_sensitive(&mk("AXTextField", "PIN")).is_some());
        assert!(gate_sensitive(&mk("AXTextField", "请输入 pin")).is_some());
    }

    /// 敏感控件闸：角色是密码框、标题为空时也要拦
    ///
    /// 只按文案判的旧实现在这里会放行——macOS 的 AXSecureTextField 标题常是空的，
    /// 于是「密码框可被代填」。
    #[test]
    fn sensitive_gate_blocks_password_role_without_a_title() {
        let node = UiNode {
            id: "1:0.0".into(),
            role: "AXSecureTextField".into(),
            title: String::new(),
            description: String::new(),
            value: None,
            identifier: None,
            enabled: Some(true),
            position: None,
            size: None,
            depth: 0,
            actionable: false,
            is_password: false,
        };
        assert!(
            gate_sensitive(&node).is_some(),
            "AXSecureTextField 必须拒绝（标题为空时更不能放行）"
        );
    }

    /// 敏感控件闸：Windows UIA 报 IsPassword 的控件也要拦
    ///
    /// UIA 的密码框在本地化环境里角色只是普通「编辑」，Name 也可能是空的——
    /// 靠角色文案判会漏，只能看 IsPassword 属性。
    #[test]
    fn sensitive_gate_blocks_uia_password_flag() {
        let node = UiNode {
            id: "1:0.1".into(),
            role: "编辑".into(),
            title: String::new(),
            description: String::new(),
            value: None,
            identifier: None,
            enabled: Some(true),
            position: None,
            size: None,
            depth: 0,
            actionable: false,
            is_password: true,
        };
        assert!(
            gate_sensitive(&node).is_some(),
            "UIA 报 IsPassword 的控件必须拒绝"
        );
    }

    /// 窗口复用闸：同一下标补位成别的窗口时，旧的窗口 id 必须失效
    ///
    /// macOS 的窗口 id 是 `pid:AXWindows 下标`，窗口关掉后同应用的新窗口补位到
    /// 同一下标——旧 id 会指向另一扇窗。只查「id 还存在」的闸门查不出这件事。
    #[test]
    fn reused_window_id_must_not_pass_the_gate() {
        let gated = UiWindow {
            id: "501:0".into(),
            app: "WeChat".into(),
            pid: 501,
            title: "张三的聊天".into(),
            focused: false,
        };
        let same = UiWindow {
            title: "张三的聊天".into(),
            ..gated.clone()
        };
        let reused = UiWindow {
            title: "李四的聊天".into(),
            ..gated.clone()
        };
        assert!(
            window_identity_ok(&gated, Some(&same)),
            "还是那扇窗（标题没变）要放行"
        );
        assert!(
            !window_identity_ok(&gated, Some(&reused)),
            "标题变了说明这一格补位成了别的窗口，必须拒绝动作"
        );
        assert!(
            !window_identity_ok(&gated, None),
            "窗口已经关了，必须拒绝动作"
        );
        let untitled = UiWindow {
            title: String::new(),
            ..gated.clone()
        };
        assert!(
            window_identity_ok(&untitled, Some(&reused)),
            "闸门放行时窗口就没标题（面板 / 托盘窗）——没有可比信号，按旧口径放行"
        );
    }

    /// 确认弹窗 detail 必须点名应用并提示信任名单入口（白名单外每次点击都问，
    /// 确认疲劳的出路是把放心的应用一次性加入名单——提示文案是那条路的路标）
    #[test]
    fn confirm_detail_names_app_and_whitelist_hint() {
        let untrusted = click_confirm_detail("聊天窗", "WeChat", "发送", "AXButton", false);
        assert!(
            untrusted.contains("WeChat"),
            "detail 必须含应用名：{untrusted}"
        );
        assert!(
            untrusted.contains("信任应用"),
            "必须提示名单入口：{untrusted}"
        );
        let trusted = click_confirm_detail("聊天窗", "WeChat", "发送", "AXButton", true);
        assert!(
            !trusted.contains("信任名单"),
            "信任应用的文案不带名单提示：{trusted}"
        );
        let untitled = click_confirm_detail("窗", "AppX", "", "AXButton", false);
        assert!(
            untitled.contains("AXButton") && untitled.contains("该控件没有标题"),
            "无标题控件退化到角色名并说明保守策略：{untitled}"
        );
    }

    /// 注入段必须串行：两个会话的注入不能交错
    ///
    /// 键盘事件路由给前台应用——A 会话 focus 完、B 会话插进来 type，文本就进
    /// 了另一个控件（用户看着像自己打的字，实际发到别处去了）。
    #[test]
    fn injection_sections_must_not_interleave() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let inflight = AtomicUsize::new(0);
        let max_seen = AtomicUsize::new(0);
        std::thread::scope(|s| {
            for _ in 0..4 {
                s.spawn(|| {
                    for _ in 0..20 {
                        with_inject_lock(|| {
                            let n = inflight.fetch_add(1, Ordering::SeqCst) + 1;
                            max_seen.fetch_max(n, Ordering::SeqCst);
                            std::thread::sleep(std::time::Duration::from_millis(1));
                            inflight.fetch_sub(1, Ordering::SeqCst);
                        });
                    }
                });
            }
        });
        assert_eq!(
            max_seen.load(Ordering::SeqCst),
            1,
            "注入段必须整体串行：两个会话交错会把文本打进别的控件"
        );
    }

    /// 接线守卫：六件套必须真的接进工具表
    #[test]
    fn ui_tools_are_wired_into_registry() {
        let src = include_str!("bot/registry/schemas.rs");
        for name in [
            "list_windows",
            "activate_window",
            "ui_inspect",
            "ui_click",
            "ui_type",
            "wait_for_element",
        ] {
            assert!(
                src.contains(&format!("name: \"{name}\"")),
                "{name} 必须登记进 TOOLS_TABLE"
            );
        }
    }
}
