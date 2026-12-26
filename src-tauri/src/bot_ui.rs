//! UI 自动化工具层（六件套 + 按键 / 滚动 / agent 鼠标 / 批次执行）+ 安全闸。
//!
//! 六件套：`list_windows` / `activate_window` / `ui_inspect` / `ui_click` /
//! `ui_type` / `wait_for_element`；另有 `ui_key` / `ui_scroll`、坐标级 agent
//! 鼠标 `ui_mouse`（`mouse.rs`，带可见光标浮层）与把确定性动作按顺序直跑的
//! `ui_batch`（`batch.rs`，每步仍逐个走单工具与全部闸）。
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

mod batch;
mod mouse;
mod trust;
pub use batch::tool_ui_batch;
pub(crate) use batch::MAX_STEPS as MAX_BATCH_STEPS;
pub use mouse::tool_ui_mouse;
#[cfg(test)]
pub(crate) use trust::app_is_trusted_in;
pub use trust::{
    __cmd__ui_trusted_app_candidates, __tauri_command_name_ui_trusted_app_candidates,
    ui_trusted_app_candidates,
};
pub(crate) use trust::{app_is_trusted, app_name_is_trusted};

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
///
/// 网页（Chromium / Electron）的控件树比原生应用大一个量级：实机京东商品页
/// 在 depth 15 已有 800+ 节点，「加入购物车」落在第 712 个——200 的上限会
/// 把页面正文整段截掉，只剩浏览器外壳。放大上限给网页留余量；深度硬顶
/// （MAX_DEPTH_LIMIT）与 ui_inspect 的展示行数（最多 80 条）仍各自收口。
pub(crate) const DEFAULT_MAX_NODES: usize = 2000;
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
async fn gate_enabled<R: tauri::Runtime>(app: &AppHandle<R>) -> Option<ToolResult> {
    if crate::ui::ui_enabled(app).await {
        return None;
    }
    Some(ToolResult::denied(
        "UI 自动化未开启：请到 设置页 打开「允许机器人操作桌面界面」后再用这些工具。",
    ))
}

/// 窗口闸：窗口必须真实存在（窗口级授权）+ 遮蔽名单闸（工具层兜底：
/// 工作过程中切到名单内应用、或非语音会话对着名单内应用操作，都拒绝）
fn gate_window<R: tauri::Runtime>(
    app: &AppHandle<R>,
    window_id: &str,
) -> Result<UiWindow, ToolResult> {
    let windows = match crate::ui::list_windows() {
        Ok(w) => w,
        Err(e) => {
            return Err(ToolResult::error(e, Vec::new()));
        }
    };
    let Some(w) = windows.into_iter().find(|w| w.id == window_id) else {
        return Err(ToolResult::denied(format!(
            "窗口 {window_id} 不存在（可能已关闭）。先用 list_windows 重新取窗口列表。"
        )));
    };
    if let Err(msg) = crate::vc::blocklist::gate_app_with(app, &w.app) {
        crate::audit::write_event(
            app,
            crate::audit::AuditLevel::Info,
            "vc.blocked_app_skip",
            &[("app", w.app.clone()), ("via", "tool".to_string())],
        );
        return Err(ToolResult::denied(msg));
    }
    Ok(w)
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
/// reason 决定弹窗分级；未信任应用带「始终信任此应用」目标。
async fn gate_dangerous<R: tauri::Runtime>(
    app: &AppHandle<R>,
    tool: &str,
    detail: &str,
    needs_confirm: bool,
    reason: &'static str,
    trust_app: Option<crate::bot_slash::TrustAppTarget>,
    interactive: bool,
    session_id: Option<&str>,
) -> Option<ToolResult> {
    if !needs_confirm {
        return None;
    }
    let approved = crate::bot_slash::ask_ui_confirm(
        app,
        tool,
        detail,
        reason,
        trust_app,
        interactive,
        session_id,
    )
    .await;
    if approved {
        return None;
    }
    Some(ToolResult::denied("用户拒绝了这次操作，未执行。"))
}

/// 未受信任应用的信任目标（确认窗「始终信任此应用」写入系统上报的应用名）
fn trust_target_for(window: &UiWindow, trusted: bool) -> Option<crate::bot_slash::TrustAppTarget> {
    (!trusted).then(|| crate::bot_slash::TrustAppTarget::new(&window.app, &window.app))
}

/// 整词匹配：词元恰好等于该词（不做正则，避开 Unicode 词边界的坑）
fn contains_word(hay: &str, needle: &str) -> bool {
    hay.split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .any(|w| w == needle)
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
                "。{}不在信任名单，每次点击都要确认；把应用「{}」加入设置页「信任应用」名单，或直接点本次确认窗的「始终信任」后可免确认",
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

/// 确认通过后把目标窗口重新置前
///
/// 确认弹窗只挂在主窗口里：用户点「允许」的那一刻主窗口成了前台，目标窗口
/// 被挤到后台。紧接着的前台闸若不放行，这次已批准的动作就被自己的主窗口
/// 拦下；模型重试又会再弹一次确认，形成死循环。确认通过后把目标窗口置回
/// 前台再注入——用户批准的就是对这个窗口的操作。
fn restore_foreground_after_confirm(window_id: &str) -> Result<(), String> {
    if matches!(crate::ui::window_is_foreground(window_id), Ok(true)) {
        return Ok(());
    }
    if let Err(e) = crate::ui::activate_window(window_id) {
        return Err(format!("确认后无法把目标窗口重新置前：{e}"));
    }
    match crate::ui::window_is_foreground(window_id) {
        Ok(true) => Ok(()),
        Ok(false) => {
            Err("确认后目标窗口未回到前台，已放弃注入（请重新 activate_window 再试）".to_string())
        }
        Err(e) => Err(format!("确认后没法确认目标窗口在前台，已放弃注入：{e}")),
    }
}

/// 控件的可读名：标题为空时退回当前值 / 描述（网页控件常用值承载文案，
/// 如 AXStaticText 的「加入购物车」），都没有才返回 None 由调用方用角色兜底
fn node_display_label(node: &UiNode) -> Option<&str> {
    if !node.title.trim().is_empty() {
        return Some(node.title.as_str());
    }
    if let Some(v) = node.value.as_deref() {
        if !v.trim().is_empty() {
            return Some(v);
        }
    }
    if !node.description.trim().is_empty() {
        return Some(node.description.as_str());
    }
    None
}

/// 控件文本匹配（ui_inspect 过滤与 target 解析同一口径）：标题 / 角色 / 标识 / 描述 / 当前值
fn node_matches_query(node: &UiNode, needle_lower: &str) -> bool {
    node.title.to_lowercase().contains(needle_lower)
        || node.role.to_lowercase().contains(needle_lower)
        || node
            .identifier
            .as_ref()
            .map(|i| i.to_lowercase().contains(needle_lower))
            .unwrap_or(false)
        || node.description.to_lowercase().contains(needle_lower)
        || node
            .value
            .as_ref()
            .map(|v| v.to_lowercase().contains(needle_lower))
            .unwrap_or(false)
}

/// 从树里挑目标：优先可直接触发的控件（同一段文案常是按钮里的静态文字），
/// 没有再退回第一个匹配
fn pick_target<'a>(tree: &'a [UiNode], needle_lower: &str) -> Option<&'a UiNode> {
    tree.iter()
        .find(|n| n.actionable && node_matches_query(n, needle_lower))
        .or_else(|| tree.iter().find(|n| node_matches_query(n, needle_lower)))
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
    match pick_target(&tree, &needle) {
        Some(n) => Ok(n.clone()),
        None => Err(ToolResult::denied(format!(
            "窗口 {window_id} 里找不到匹配「{t}」的控件（先 ui_inspect 看看有哪些控件）"
        ))),
    }
}

/// 动作留痕截图（落 AI_Gen_Files；失败只记日志不阻断动作）。
/// 截图前查遮蔽名单：前台是名单内应用就不截（fail-closed），日志也不记
async fn trace_shot<R: tauri::Runtime>(app: &AppHandle<R>, tag: &str) -> Option<PathBuf> {
    match crate::vc::blocklist::blocked_focused_app(app) {
        Ok(Some(name)) => {
            crate::audit::write_event(
                app,
                crate::audit::AuditLevel::Info,
                "vc.blocked_app_skip",
                &[("app", name), ("via", "trace_shot".to_string())],
            );
            return None;
        }
        Ok(None) => {}
        Err(e) => {
            log::warn!(target: "bot_ui", "读取遮蔽名单失败，跳过留痕截图：{e}");
            return None;
        }
    }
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

/// 语音会话动作后反馈结果：树语义差分 + 内存截图 + 降级/额度说明。
struct VcActionFeedback {
    diff: String,
    inline_images: Vec<Vec<u8>>,
    notes: Vec<String>,
}

impl VcActionFeedback {
    fn empty() -> Self {
        Self {
            diff: String::new(),
            inline_images: Vec::new(),
            notes: Vec::new(),
        }
    }

    /// 把差分 / 说明 / 附图提示并进结果文本，返回内存图片（供 ToolResult 构造）。
    fn apply(self, out: &mut String) -> Vec<Vec<u8>> {
        if !self.diff.is_empty() {
            out.push('\n');
            out.push_str(self.diff.trim_end());
        }
        for note in &self.notes {
            out.push('\n');
            out.push_str(note);
        }
        if !self.inline_images.is_empty() {
            out.push_str("\n动作后窗口截图已附，请用视觉核对执行结果。");
        }
        self.inline_images
    }

    fn finish(self, text: String) -> ToolResult {
        let mut out = text;
        let inline_images = self.apply(&mut out);
        ToolResult::ok(out, Vec::new()).with_inline_images(inline_images)
    }
}

/// 语音会话的动作后反馈（docs/VOICE-CONTROL-SCREENCAST-RESEARCH-2026-12-24.md
/// §4.1）：树语义差分 + settle 终帧截图（内存直传，不落盘）。
/// 模型能看图且本轮张数未用尽时总是附图（差分文本同时保留）；不能看图或额度
/// 用尽只给差分文本。普通聊天（vc=false）零开销，行为与批 1 一致。
/// pre_tree 是动作前的树快照（动作后重读一棵与它 diff；None 跳过差分只取终帧）。
async fn vc_action_feedback<R: tauri::Runtime>(
    app: &AppHandle<R>,
    vc: bool,
    session_id: Option<&str>,
    window_id: &str,
    app_name: &str,
    title: &str,
    pre_tree: Option<Vec<UiNode>>,
) -> VcActionFeedback {
    if !vc {
        return VcActionFeedback::empty();
    }
    // 反馈同样受遮蔽名单约束：动作期间名单可能被改/切到名单内应用，
    // 命中就不再读树、不再截图
    if let Err(msg) = crate::vc::blocklist::gate_app_with(app, app_name) {
        crate::audit::write_event(
            app,
            crate::audit::AuditLevel::Info,
            "vc.blocked_app_skip",
            &[
                ("app", app_name.to_string()),
                ("via", "feedback".to_string()),
            ],
        );
        log::warn!(target: "bot_ui", "动作反馈被遮蔽名单拦截：{msg}");
        return VcActionFeedback::empty();
    }
    let (decision, cached) = crate::vc::model::ensure_voice_shot_decision(app, session_id).await;
    let mut notes = Vec::new();
    if !decision.attach && !cached {
        if let Some(detail) = decision.detail.as_deref() {
            notes.push(format!(
                "〔视觉降级〕{detail}。请只依据控件树文本定位控件，不要假设能看到截图。"
            ));
        }
    }
    let post = if pre_tree.is_some() {
        crate::vc::context::snapshot_tree(window_id).await
    } else {
        None
    };
    let shot_budget = decision.attach && crate::vc::action_shot_available(session_id);
    if decision.attach && !shot_budget {
        notes.push(format!(
            "（本轮动作后截图已达上限（{} 张），不再附图，可继续依据控件树文本操作）",
            crate::bot::constants::VC_MAX_ACTION_SHOTS_PER_TURN
        ));
    }
    let (diff, png) = crate::vc::context::action_feedback(
        window_id,
        title,
        pre_tree.as_deref(),
        post.as_deref(),
        shot_budget,
    )
    .await;
    let mut inline_images = Vec::new();
    if let Some(png) = png {
        match crate::vc::consume_action_shot(session_id) {
            Ok(()) => inline_images.push(png),
            Err(msg) => notes.push(format!("（{msg}）")),
        }
    }
    VcActionFeedback {
        diff,
        inline_images,
        notes,
    }
}

// ── 工具 ───────────────────────────────────────────────────────────────────

/// list_windows：列出可接管的窗口
pub async fn tool_list_windows<R: tauri::Runtime>(app: &AppHandle<R>, _args: &str) -> ToolResult {
    if let Some(t) = gate_enabled(app).await {
        return t;
    }
    // 遮蔽名单读不出来就不列窗口（fail-closed）：窗口清单本身也是界面信息
    let blocked = match crate::vc::blocklist::blocked_apps_with(app) {
        Ok(b) => b,
        Err(e) => {
            return ToolResult::denied(format!("读取遮蔽名单失败，为保护隐私不列出窗口：{e}"));
        }
    };
    match crate::ui::list_windows() {
        Ok(windows) => {
            let total = windows.len();
            let windows: Vec<_> = windows
                .into_iter()
                .filter(|w| !crate::vc::blocklist::app_is_blocked(&w.app, &blocked))
                .collect();
            let hidden = total - windows.len();
            let mut tail = String::new();
            if hidden > 0 {
                tail = format!("\n另有 {hidden} 个窗口在遮蔽名单里，已隐藏。");
            }
            if windows.is_empty() {
                return ToolResult::ok(
                    format!(
                        "当前没有可接管的窗口（只列有标题的窗口；无标题面板 / 托盘窗不在清单里）{tail}"
                    ),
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
                format!(
                    "可接管窗口 {} 个：\n{}{tail}",
                    windows.len(),
                    lines.join("\n")
                ),
                Vec::new(),
            )
        }
        Err(e) => ToolResult::error(e, Vec::new()),
    }
}

/// activate_window：把窗口切到前台（语音会话可选在置前后附一张稳定帧供核对）
pub async fn tool_activate_window<R: tauri::Runtime>(
    app: &AppHandle<R>,
    args: &str,
    session_id: Option<&str>,
    feedback: bool,
) -> ToolResult {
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
    let w = match gate_window(app, &window_id) {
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
            let vc = crate::vc::is_vc_session(session_id);
            let fb = vc_action_feedback(
                app,
                vc && feedback,
                session_id,
                &window_id,
                &w.app,
                &w.title,
                None,
            )
            .await;
            fb.finish(format!("已激活窗口：{}（{}）", w.title, w.app))
        }
        Err(e) => ToolResult::error(format!("激活窗口失败：{e}"), Vec::new()),
    }
}

/// ui_inspect：读窗口的控件树
pub async fn tool_ui_inspect<R: tauri::Runtime>(app: &AppHandle<R>, args: &str) -> ToolResult {
    if let Some(t) = gate_enabled(app).await {
        return t;
    }
    let v = crate::bot::parse_args(args);
    let window_id = v["windowId"].as_str().unwrap_or("").trim().to_string();
    if window_id.is_empty() {
        return ToolResult::denied("ui_inspect 缺少 windowId 参数（先用 list_windows 拿窗口 id）");
    }
    let w = match gate_window(app, &window_id) {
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
            .filter(|n| node_matches_query(n, &query))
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
pub async fn tool_ui_click<R: tauri::Runtime>(
    app: &AppHandle<R>,
    args: &str,
    interactive: bool,
    session_id: Option<&str>,
    feedback: bool,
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
    let w = match gate_window(app, &window_id) {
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
    let trusted = app_is_trusted(app, &w);
    let vc = crate::vc::is_vc_session(session_id);
    let needs_confirm = crate::vc::policy::node_needs_confirm(trusted, vc, &node);
    let detail = click_confirm_detail(
        &w.title,
        &w.app,
        node_display_label(&node).unwrap_or(""),
        &node.role,
        trusted,
    );
    let reason = crate::vc::policy::node_confirm_reason(trusted, vc, &node);
    if let Some(t) = gate_dangerous(
        app,
        "ui_click",
        &detail,
        needs_confirm,
        reason,
        trust_target_for(&w, trusted),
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
    // 语音会话：动作前抓一棵树快照供语义差分（普通聊天 / 批内步骤零开销）
    let pre_tree = if vc && feedback {
        crate::vc::context::snapshot_tree(&window_id).await
    } else {
        None
    };
    let click_res = tauri::async_runtime::spawn_blocking({
        let node_id = node.id.clone();
        let wid = window_id.clone();
        move || {
            with_inject_lock(|| {
                // 确认弹窗点完「允许」后主窗口成了前台，目标窗口被挤到后台：
                // 尽力把它置回前台（坐标兜底点击依赖它在最前）。置前失败不拦
                // AXPress——纯 AX 触发不需要前台，真走坐标兜底由 press_node 报错
                if needs_confirm {
                    if let Err(e) = restore_foreground_after_confirm(&wid) {
                        log::warn!("ui.click 确认后重新置前失败：{e}");
                    }
                }
                crate::ui::press_node(&node_id, &identity)
            })
        }
    })
    .await
    .unwrap_or_else(|e| Err(format!("点击线程失败：{e}")));
    match click_res {
        Ok(()) => {
            let after = trace_shot(app, "after").await;
            let label = node_display_label(&node).unwrap_or(&node.role);
            crate::bot::audit_log(
                app,
                &format!(
                    "ui.click | window: {window_id} | node: {} | title: {}",
                    node.id,
                    crate::bot::truncate_for_log(label, 60)
                ),
            );
            let mut text = format!("已点击「{}」（控件 {}）", label, node.id);
            if let Some(b) = &before {
                text.push_str(&format!("\n动作前截图：{}", b.display()));
            }
            if let Some(a) = &after {
                text.push_str(&format!("\n动作后截图：{}", a.display()));
            }
            let fb = vc_action_feedback(
                app,
                vc && feedback,
                session_id,
                &window_id,
                &w.app,
                &w.title,
                pre_tree,
            )
            .await;
            fb.finish(text)
        }
        Err(e) => ToolResult::error(format!("点击失败：{e}"), Vec::new()),
    }
}

/// ui_type：往窗口里的输入框输入文本
pub async fn tool_ui_type<R: tauri::Runtime>(
    app: &AppHandle<R>,
    args: &str,
    interactive: bool,
    session_id: Option<&str>,
    feedback: bool,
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
    let w = match gate_window(app, &window_id) {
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
    let trusted = app_is_trusted(app, &w);
    let vc = crate::vc::is_vc_session(session_id);
    let needs_confirm = crate::vc::policy::node_needs_confirm(trusted, vc, &node);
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
    let reason = crate::vc::policy::node_confirm_reason(trusted, vc, &node);
    if let Some(t) = gate_dangerous(
        app,
        "ui_type",
        &detail,
        needs_confirm,
        reason,
        trust_target_for(&w, trusted),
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
    // 语音会话：动作前抓一棵树快照供语义差分（普通聊天 / 批内步骤零开销）
    let pre_tree = if vc && feedback {
        crate::vc::context::snapshot_tree(&window_id).await
    } else {
        None
    };
    let node_id = node.id.clone();
    let typed = text.clone();
    let wid = window_id.clone();
    let res = tauri::async_runtime::spawn_blocking(move || {
        with_inject_lock(|| {
            // 确认弹窗点完「允许」后主窗口成了前台，目标窗口被挤到后台：用户
            // 批准的就是对这个窗口的操作，注入前先把它置回前台
            if needs_confirm {
                restore_foreground_after_confirm(&wid)?;
            }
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
            let fb = vc_action_feedback(
                app,
                vc && feedback,
                session_id,
                &window_id,
                &w.app,
                &w.title,
                pre_tree,
            )
            .await;
            fb.finish(out)
        }
        Err(e) => ToolResult::error(format!("输入失败：{e}"), Vec::new()),
    }
}

/// wait_for_element：等某个控件出现
pub async fn tool_wait_for_element<R: tauri::Runtime>(
    app: &AppHandle<R>,
    args: &str,
) -> ToolResult {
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
    let w = match gate_window(app, &window_id) {
        Ok(w) => w,
        Err(t) => return t,
    };
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(timeout_ms as u64);
    loop {
        let nodes = crate::ui::inspect_tree(&window_id, MAX_DEPTH_LIMIT, DEFAULT_MAX_NODES)
            .unwrap_or_default();
        if let Some(node) = nodes.iter().find(|n| node_matches_query(n, &query)) {
            return ToolResult::ok(
                format!(
                    "已找到控件「{}」（id: {}，角色 {}），出现在「{}」（{}）",
                    node_display_label(node).unwrap_or(&node.role),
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
pub async fn tool_ui_key<R: tauri::Runtime>(
    app: &AppHandle<R>,
    args: &str,
    interactive: bool,
    session_id: Option<&str>,
    feedback: bool,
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
    let w = match gate_window(app, &window_id) {
        Ok(w) => w,
        Err(t) => return t,
    };
    // 前台闸（fail-closed）：键盘事件路由给前台应用的焦点控件，目标窗口不在
    // 前台就会打进用户正在用的另一个应用。同 ui_type 口径。
    if let Err(msg) = foreground_verdict(crate::ui::window_is_foreground(&window_id)) {
        return ToolResult::denied(msg);
    }
    // 危险动作闸：白名单口径 ∪（语音会话里的回车——回车等于确认 / 发送）
    let trusted = app_is_trusted(app, &w);
    let vc = crate::vc::is_vc_session(session_id);
    let detail = format!(
        "在「{}」（应用 {}）里按下 {}",
        w.title,
        w.app,
        key.display_name()
    );
    let needs_confirm = crate::vc::policy::key_needs_confirm(trusted, vc, key);
    let reason = crate::vc::policy::key_confirm_reason(trusted, vc, key);
    if let Some(t) = gate_dangerous(
        app,
        "ui_key",
        &detail,
        needs_confirm,
        reason,
        trust_target_for(&w, trusted),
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
    // 语音会话：动作前抓一棵树快照供语义差分（普通聊天 / 批内步骤零开销）
    let pre_tree = if vc && feedback {
        crate::vc::context::snapshot_tree(&window_id).await
    } else {
        None
    };
    let wid = window_id.clone();
    let res = tauri::async_runtime::spawn_blocking(move || {
        with_inject_lock(|| {
            // 确认弹窗点完「允许」后主窗口成了前台：按键注入前先把目标窗口置回
            if needs_confirm {
                restore_foreground_after_confirm(&wid)?;
            }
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
            let fb = vc_action_feedback(
                app,
                vc && feedback,
                session_id,
                &window_id,
                &w.app,
                &w.title,
                pre_tree,
            )
            .await;
            fb.finish(out)
        }
        Err(e) => ToolResult::error(format!("按键失败：{e}"), Vec::new()),
    }
}

/// ui_scroll：滚动窗口内容
///
/// 滚轮事件路由给光标下的窗口：工具先把光标移到窗口中心再滚（用户会看见光标
/// 动一下）。前台闸挡住「滚错窗口」的大多数情况——被别的窗口盖住时滚的就是
/// 盖住它的那扇，与坐标兜底点击同款风险，如实告知不假装没这回事。
pub async fn tool_ui_scroll<R: tauri::Runtime>(
    app: &AppHandle<R>,
    args: &str,
    interactive: bool,
    session_id: Option<&str>,
    feedback: bool,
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
    let w = match gate_window(app, &window_id) {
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
    let trusted = app_is_trusted(app, &w);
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
    let needs_confirm = click_needs_confirm(trusted);
    let reason = if trusted {
        crate::vc::policy::CONFIRM_REASON_GENERIC_DANGER
    } else {
        crate::vc::policy::CONFIRM_REASON_UNTRUSTED_APP
    };
    if let Some(t) = gate_dangerous(
        app,
        "ui_scroll",
        &detail,
        needs_confirm,
        reason,
        trust_target_for(&w, trusted),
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
    // 语音会话：动作前抓一棵树快照供语义差分（普通聊天 / 批内步骤零开销）
    let vc = crate::vc::is_vc_session(session_id);
    let pre_tree = if vc && feedback {
        crate::vc::context::snapshot_tree(&window_id).await
    } else {
        None
    };
    let dir = direction;
    let wid = window_id.clone();
    let res = tauri::async_runtime::spawn_blocking(move || {
        with_inject_lock(|| {
            // 确认弹窗点完「允许」后主窗口成了前台：滚动前先把目标窗口置回
            if needs_confirm {
                restore_foreground_after_confirm(&wid)?;
            }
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
            let base = format!(
                "已{} {} 行（窗口「{}」）",
                if dir == crate::ui::UiScrollDirection::Up {
                    "上滚"
                } else {
                    "下滚"
                },
                lines,
                w.title
            );
            let fb = vc_action_feedback(
                app,
                vc && feedback,
                session_id,
                &window_id,
                &w.app,
                &w.title,
                pre_tree,
            )
            .await;
            fb.finish(base)
        }
        Err(e) => ToolResult::error(format!("滚动失败：{e}"), Vec::new()),
    }
}

#[cfg(test)]
mod tests;
