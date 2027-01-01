//! Slash 命令与旁路基础设施：
//!
//! 主入口 `bot_chat`（在 bot_chat.rs）走 run_model_loop + 工具循环；
//! 这里集中「停止执行实例」「危险操作确认」「机器人总开关」三类旁路能力：
//! - `/stop` 快捷命令（bot_stop）：遍历 StopRegistry 把 interactive=true 的实例标志置位，
//!   并级联取消本会话在跑子 agent（停了等待也停后台活）
//! - 弹窗确认：普通会话由主窗口 ConfirmMap 呈现（删除任务等危险操作走
//!   ask_user_confirm 两按钮；文件访问授权走 ask_path_confirm 三按钮：
//!   允许一次/始终允许该目录/拒绝）；语音会话只由语音浮窗 vc-pill 呈现并直接应答
//! - 机器人总开关（bot_get_enabled / bot_set_enabled）：flag 文件持久化
//!
//! 设计目标：bot_chat / bot_execute_task / bot_scheduler 共享 StopGuard，
//! 切到这里后 bot_model_loop.rs 只 import StopGuard，不再持有底层注册表。

use std::sync::mpsc;
use std::time::Duration;

use crate::error::CommandResult;
use tauri::{AppHandle, Emitter, Manager};

mod confirm_meta;
pub use confirm_meta::PendingConfirmView;
use confirm_meta::{
    add_trusted_app, pending_confirms_for, private_safe_detail, wait_confirm_reply, ConfirmMeta,
};
pub(crate) use confirm_meta::{ask_ui_confirm, TrustAppTarget};

// /stop 停止标志（按执行实例隔离）

/// 活跃执行实例注册表：stop_id → (停止标志, 是否用户交互触发, 归属会话 id)
/// 注册表带会话：/stop 只停当前会话的实例，别的会话的 Skill/任务卡执行不受影响
// 停止注册表已进 `AppState`（`NEXT_STOP_ID` 留在 app_state 作全局发号器）；
// StopGuard 本体、/stop 的 interactive 会话筛选口径、Drop 注销语义全部未动。
use crate::app_state::{stop_registry, NEXT_STOP_ID};

/// 执行实例的停止标志：run_model_loop 在流式/工具循环检查点检查；Drop 时注销
/// （interactive=true 表示由用户聊天/点 🤖 触发，/stop 只停这类实例，不动后台定时）
/// 携带 session_id（触发会话；后台定时任务为 None），
/// 供流式事件会话标记 / Skill 与确认按会话归属过滤；interactive 供流式广播开关
/// （后台任务不发流式增量，防串进用户当前对话气泡）。
pub struct StopGuard {
    pub(crate) id: u64,
    flag: std::sync::Arc<std::sync::atomic::AtomicBool>,
    interactive: bool,
    session_id: Option<String>,
    /// 注册表句柄（阶段 3.3）：与构造时取的注入实例是同一个 `Mutex`，
    /// Drop 里拿不到 `app`，靠这份 Arc 注销
    registry: std::sync::Arc<crate::app_state::StopMap>,
}

impl StopGuard {
    pub fn new<R: tauri::Runtime>(
        app: &tauri::AppHandle<R>,
        interactive: bool,
        session_id: Option<String>,
    ) -> Self {
        let id = NEXT_STOP_ID.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
        let flag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let registry = stop_registry(app);
        if let Ok(mut m) = registry.lock() {
            m.insert(id, (flag.clone(), interactive, session_id.clone()));
        }
        let guard = Self {
            id,
            flag,
            interactive,
            session_id,
            registry,
        };
        // 语音同热键停止可能先于守卫创建到达：创建时消费暂存的停止请求
        if guard.interactive
            && guard
                .session_id
                .as_deref()
                .is_some_and(|sid| take_pending_stop(app, sid))
        {
            guard.flag.store(true, std::sync::atomic::Ordering::SeqCst);
        }
        guard
    }

    pub fn stopped(&self) -> bool {
        self.flag.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// 是否用户交互触发（聊天 / 🤖 / 逐步执行）；后台定时任务为 false
    pub fn is_interactive(&self) -> bool {
        self.interactive
    }

    /// 触发会话 id（后台定时任务为 None）：Skill/确认/逐步执行按此归属过滤
    pub fn session_id(&self) -> Option<&str> {
        self.session_id.as_deref()
    }

    /// 派生停止令牌：与 guard 共享同一标志，但 owned + 'static，
    /// 可跨 spawn_blocking 边界传给 run_python（&StopGuard 借用无法进 'static 闭包）
    pub fn token(&self) -> StopToken {
        StopToken(self.flag.clone())
    }

    /// 强制置位自身标志：单测模拟 /stop 用（不经注册表，只停本实例）
    pub fn force_stop(&self) {
        self.flag.store(true, std::sync::atomic::Ordering::SeqCst);
    }
}

/// StopGuard 的 'static 停止令牌：只读共享标志，供阻塞执行层轮询
#[derive(Clone)]
pub struct StopToken(std::sync::Arc<std::sync::atomic::AtomicBool>);

impl StopToken {
    pub fn stopped(&self) -> bool {
        self.0.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// 远程置位停止标志cancel_subagent 持令牌停对应 runner）
    pub fn stop(&self) {
        self.0.store(true, std::sync::atomic::Ordering::SeqCst);
    }

    /// 单测造一个可置位的停止令牌：唯一的生产构造路径是 `StopGuard::token()`，
    /// 而它要 AppHandle——编排层的等待单测没有 handle（只测等待循环本身）。
    #[cfg(test)]
    pub(crate) fn new_for_test() -> Self {
        Self(std::sync::Arc::new(std::sync::atomic::AtomicBool::new(
            false,
        )))
    }
}

impl Drop for StopGuard {
    fn drop(&mut self) {
        if let Ok(mut m) = self.registry.lock() {
            m.remove(&self.id);
        }
    }
}

#[cfg(test)]
impl StopGuard {
    /// 单测造一个不经注册表的 guard：真实构造要 AppHandle（注册进全局
    /// StopMap + drop 反注册），恢复链等纯逻辑单测只读 `stopped()` 这一位，
    /// 空注册表 + id=0 即可（drop 时从空表 remove，无害）。
    pub(crate) fn new_for_test() -> Self {
        Self {
            id: 0,
            flag: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            interactive: true,
            session_id: None,
            registry: std::sync::Arc::new(std::sync::Mutex::new(std::collections::HashMap::new())),
        }
    }
}

/// 应用退出：置位**全部**执行实例的停止标志——
/// 与 /stop（只停本会话 interactive 实例）不同，进程都要退了，不存在会话误伤；
/// 后台定时任务平时没有任何停止入口，退出是唯一叫停机会。返回置位数量。
pub fn stop_all_executions<R: tauri::Runtime>(app: &tauri::AppHandle<R>) -> usize {
    let registry = stop_registry(app);
    let Ok(m) = registry.lock() else {
        return 0;
    };
    let mut n = 0;
    for (flag, _, _) in m.values() {
        flag.store(true, std::sync::atomic::Ordering::SeqCst);
        n += 1;
    }
    n
}

/// 在途执行实例数（退出清理 drain 等待用；StopGuard Drop 时注销，归零 = 全部收尾完）
pub fn active_execution_count<R: tauri::Runtime>(app: &tauri::AppHandle<R>) -> usize {
    stop_registry(app).lock().map(|m| m.len()).unwrap_or(0)
}

// 原 `STOP_TEST_LOCK` 已删除。
// 理由：表随 `AppState` 注入，`stop_all_executions` / `active_execution_count`
// 都按传入的 app 取实例；相关用例（bot_slash 两个 + bot_py 一个 + lib.rs 退出清理）
// 各自注入独立实例，且**没有任何调用方再对兜底实例做全局广播**
// → 「并行置位别人 StopGuard」这条路已从结构上消失。

/// /stop 快捷命令：停止**当前会话**用户交互触发的执行并级联取消其在跑子 agent
/// （bot_chat / 🤖 任务卡执行），后台定时（interactive=false）与别的会话不受影响
/// （避免会话 B 的 /stop 误杀会话 A 的活动 Skill 与子 agent）
///
/// 返回置位的执行实例数：前端据此知道「停了几条」。原先 `map(|_| ())` 把计数
/// 丢了，前端只能靠「有没有在途」猜，停没停成功都拿不到。
#[tauri::command]
pub fn bot_stop<R: tauri::Runtime>(
    app: AppHandle<R>,
    session_id: Option<String>,
) -> Result<usize, String> {
    bot_stop_impl(&app, session_id, false)
}

/// 语音回合同热键停止：目标会话的执行守卫若尚未创建（前端已接受回合、后端
/// 还在进命令前），暂存一笔待消费停止请求并计入生效数；`StopGuard::new`
/// 创建时消费并立即置位，避免「浮窗显示正在停止、机器人却继续执行」。
pub(crate) fn bot_stop_for_voice<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    session_id: Option<String>,
) -> Result<usize, String> {
    crate::vc::latency::note_stop_request(session_id.as_deref());
    bot_stop_impl(app, session_id, true)
}

fn bot_stop_impl<R: tauri::Runtime>(
    app: &AppHandle<R>,
    session_id: Option<String>,
    defer_to_next_guard: bool,
) -> Result<usize, String> {
    // /stop 本身留痕——区分「用户停过」与「自己跑完」
    crate::bot::audit_log(
        app,
        // session_id 前端传入，转义防日志伪造/多行撕裂
        &format!(
            "bot_stop | session: {}",
            crate::bot::truncate_for_log(session_id.as_deref().unwrap_or("<none>"), 60)
        ),
    );
    // Skill 调度器联动：强制终止本会话的活动技能（None = 全部会话）
    crate::bot_skills::skill_terminate_all(app, "用户停止", session_id.as_deref());
    // 逐步执行联动：清掉本会话挂起的子任务确认
    let app2 = app.clone();
    let sid = session_id.clone();
    tauri::async_runtime::spawn(async move {
        crate::exec_steps::clear_for(&app2, sid.as_deref(), "/stop").await;
    });
    // 锁中毒返回 Err 给前端，不静默吞；
    // 确认弹窗收尾与注册表无关，锁失败也要照常执行
    let stopped = flag_session_stopped(app, session_id.as_deref())?;
    let mut effective = stopped;
    if defer_to_next_guard && stopped == 0 {
        if let Some(sid) = session_id.as_deref().filter(|s| !s.trim().is_empty()) {
            // 只有在途语音回合确实绑在这个会话上才暂存待消费请求：
            // 其余情况写 pending 只会留下陈旧标记误伤后续回合
            if crate::voice::tracked_session_matches(sid) {
                record_pending_stop(app, sid);
                effective = 1;
            }
        }
    }
    let app = app.clone();
    // 本会话在途确认弹窗立即按拒绝收尾——sender 随条目 drop，
    // 等待侧 rx 立即收到 Err 走超时拒绝分支；/stop 后迟到的确认点击不再放行危险动作
    {
        let mut map = crate::db::lock::lock_or_recover(confirms(&app), "app_state::confirms");
        let keys: Vec<String> = map
            .iter()
            .filter(|(_, r)| r.session_id.as_deref() == session_id.as_deref())
            .map(|(k, _)| k.clone())
            .collect();
        for k in keys {
            map.remove(&k);
        }
    }
    // 级联取消本会话在跑子 agent：/stop 只置位交互标志的话，后台子 agent
    // 会继续跑完并经汇报轮自动续上主会话——用户视角就是「停了还在跑」。
    // cancel_subagent_async 自带终态复核、审计与 runner 令牌停机；行留库
    // （与删会话级联同口径，runner 收尾还要读行）。后台执行，不阻塞命令返回。
    if let Some(sid) = session_id.as_deref() {
        let app2 = app.clone();
        let sid = sid.to_string();
        tauri::async_runtime::spawn(async move {
            let conn = match crate::db::open_db(&app2) {
                Ok(c) => c,
                Err(e) => {
                    crate::bot::audit_log(&app2, &format!("bot_stop 级联查询失败（开库）：{}", e));
                    return;
                }
            };
            let rows = match crate::db::subagents::load_live_subagents_by_session(&conn, &sid) {
                Ok(r) => r,
                Err(e) => {
                    crate::bot::audit_log(
                        &app2,
                        &format!("bot_stop 级联查询失败：sid={} | {}", sid, e),
                    );
                    return;
                }
            };
            for row in rows {
                if let Err(e) =
                    crate::bot_orchestrator::cancel_subagent_async(&app2, &row.id, "用户停止").await
                {
                    crate::bot::audit_log(
                        &app2,
                        &format!("bot_stop 级联取消失败：{} | {}", row.id, e.message()),
                    );
                }
            }
        });
    }
    // 置位数量原样带回前端（0 = 本会话没有可停的交互实例）
    Ok(effective)
}

/// 待消费停止请求的有效期（毫秒）：覆盖「前端已接受语音回合 → 后端创建
/// StopGuard」的窗口；超时视为失效，避免旧请求误伤后续回合
const PENDING_STOP_TTL_MS: i64 = 10_000;

/// 记一笔待消费停止请求（语音同热键停止在守卫创建前到达）
fn record_pending_stop<R: tauri::Runtime>(app: &tauri::AppHandle<R>, session_id: &str) {
    let map = crate::app_state::pending_stops(app);
    let Ok(mut m) = map.lock() else {
        log::warn!(target: "bot_slash", "待消费停止请求表锁中毒，停止请求未登记");
        return;
    };
    let now = crate::db::now_ms();
    m.retain(|_, ts| now.saturating_sub(*ts) <= PENDING_STOP_TTL_MS);
    m.insert(session_id.to_string(), now);
}

/// 消费待消费停止请求：有效期内返回 true（读取即移除）
fn take_pending_stop<R: tauri::Runtime>(app: &tauri::AppHandle<R>, session_id: &str) -> bool {
    let map = crate::app_state::pending_stops(app);
    let Ok(mut m) = map.lock() else {
        return false;
    };
    let now = crate::db::now_ms();
    m.remove(session_id)
        .is_some_and(|ts| now.saturating_sub(ts) <= PENDING_STOP_TTL_MS)
}

/// 清掉某会话暂存的待消费停止请求（语音回合收尾时调用：旧请求不得误伤下一轮）
pub(crate) fn clear_pending_stop<R: tauri::Runtime>(app: &tauri::AppHandle<R>, session_id: &str) {
    let map = crate::app_state::pending_stops(app);
    let Ok(mut m) = map.lock() else {
        log::warn!(target: "bot_slash", "待消费停止请求表锁中毒，清理未生效");
        return;
    };
    m.remove(session_id);
}

/// 语音回合超时看门狗：到点强制置位停止标志并留审计；回合提前结束时
/// Drop 取消（发送端 drop → 线程立即退出）
pub(crate) struct VoiceTurnTimer {
    _cancel: mpsc::Sender<()>,
}

/// 启动语音回合超时计时（预算 = `bot::constants::VC_TURN_TIMEOUT_SECS`）
pub(crate) fn start_voice_turn_timer<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    token: StopToken,
    session_id: String,
) -> VoiceTurnTimer {
    let (cancel_tx, cancel_rx) = mpsc::channel::<()>();
    let app = app.clone();
    let budget = Duration::from_secs(u64::from(crate::bot::constants::VC_TURN_TIMEOUT_SECS));
    std::thread::spawn(move || match cancel_rx.recv_timeout(budget) {
        Ok(()) | Err(mpsc::RecvTimeoutError::Disconnected) => {}
        Err(mpsc::RecvTimeoutError::Timeout) => {
            if token.stopped() {
                return;
            }
            token.stop();
            crate::audit::write_event(
                &app,
                crate::audit::AuditLevel::Warn,
                "vc.turn_timeout",
                &[
                    (
                        "session",
                        crate::bot::truncate_for_log(&session_id, 60).to_string(),
                    ),
                    (
                        "budget_secs",
                        crate::bot::constants::VC_TURN_TIMEOUT_SECS.to_string(),
                    ),
                ],
            );
            let _ = app.emit_to("vc-pill", "vc-stop-requested", ());
        }
    });
    VoiceTurnTimer { _cancel: cancel_tx }
}

/// /stop 置位内核：本会话交互实例的停止标志置位，返回置位数量。
/// 锁中毒返回 Err，前端可感知失败。
/// 抽成纯函数便于单测（tauri command 绑定 Wry AppHandle，mock_app 无法直调——
/// 与 bot_py.rs 的 resolve_doc_path 同先例）。
fn flag_session_stopped<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    session_id: Option<&str>,
) -> Result<usize, String> {
    let registry = stop_registry(app);
    let m = registry
        .lock()
        .map_err(|_| "停止注册表锁中毒：停止标志未能置位".to_string())?;
    let mut n = 0;
    for (flag, interactive, sid2) in m.values() {
        // 会话隔离：只停本会话的交互实例；session 不匹配的不动
        if *interactive && sid2.as_deref() == session_id {
            flag.store(true, std::sync::atomic::Ordering::SeqCst);
            n += 1;
        }
    }
    Ok(n)
}

// 危险操作确认（删除任务弹窗）

/// 授权弹窗的用户选择：
/// 删任务等二选一场景只用 Once/Deny；file_access 场景多一个 Always（始终允许该目录）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfirmChoice {
    /// 允许本次
    Once,
    /// 允许且把该目录写进 allowedDirs（仅 file_access 弹窗有此按钮）
    Always,
    /// 拒绝 / 超时 / 呈现宿主不可见 / 后台执行（安全兜底）
    Deny,
}

/// 前端回传：approved 放行与否 + always 是否「始终允许」（file_access 的
/// 「始终允许该目录」或 UI 确认的「始终信任此应用」）
#[derive(Debug, Clone, Copy)]
pub(crate) struct ConfirmReply {
    pub(crate) approved: bool,
    pub(crate) always: bool,
}

// 阶段 3.1：待确认请求表（ConfirmMap / CONFIRMS / confirms）的定义已集中到
// `crate::app_state`。ConfirmReply 只是被 map 值类型引用到，定义留在这里，
// 可见性放宽到 pub(crate)（非公开 API）；字段同放宽供语音确认直接回填答复
// （always 恒为 false，语音不写信任名单）。
use crate::app_state::confirms;

/// 确认窗种类：危险动作确认（删除、装技能、覆盖文件、危险 UI 点击…）。
///
/// 这类确认会让本会话的活动技能转入暂停等确认——确认通过后按技能自身的
/// resumable 语义恢复或终止。
pub const CONFIRM_KIND_DANGER: &str = "danger";

/// 确认窗种类：文件访问授权（白名单外路径的例行权限询问）。
///
/// 这是**环境权限**，不是技能的风险节点：弹窗期间工具调用本身阻塞，技能不会
/// 并发推进，不需要靠暂停冻结。故它不触发技能暂停。
pub const CONFIRM_KIND_FILE_ACCESS: &str = "file_access";

/// 弹窗确认公共内核：普通会话发 "bot-confirm" 给主窗口 ConfirmMap，语音会话
/// 只发 "vc-confirm" 给语音浮窗 vc-pill（不置前/不弹主窗口）；载荷带 kind
/// 与确认分级元数据，60s 超时默认拒绝（安全兜底）。非交互执行
/// （interactive=false：程序页运行 / eval / 退出清理）直接拒绝不弹窗——
/// 无人在场时弹窗只会串进用户当前会话且必然超时。呈现宿主不可见时同样直接
/// 拒绝，不白等 60s（普通会话查主窗口，语音会话查语音浮窗）。定时作业不属此列：
/// 它以有人在场（interactive=true）跑，窗口可见会真弹窗，不可见走上面的立即拒。
async fn ask_confirm_inner<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    tool: &str,
    detail: &str,
    meta: &ConfirmMeta,
    interactive: bool,
    session_id: Option<&str>,
) -> ConfirmReply {
    let kind = meta.kind;
    let deny = ConfirmReply {
        approved: false,
        always: false,
    };
    if !interactive {
        crate::bot::audit_log(
            app,
            &format!(
                "confirm_skipped | {tool} | {} | 后台执行不弹窗，默认拒绝",
                private_safe_detail(tool, detail)
            ),
        );
        return deny;
    }
    // 确认窗 id 先造出来：技能暂停要记它，确认结果只认这个 id
    // （认错暂停被误恢复/误终止，比不恢复更糟）。
    let id = uuid::Uuid::new_v4().simple().to_string();
    // Skill 调度器联动：**只有危险动作确认**才把本会话活动技能转入 Paused。
    //
    // 文件访问授权是环境的例行权限询问，不是技能的风险节点——两类确认接到
    // 同一个钩子上，等于让「读一个白名单外路径」拥有杀技能的权力：技能不支持
    // 断点续跑时（resumable=false）确认通过后即终止，用户点一次「允许」就把
    // 整段流程连同已做的工作一起作废。
    if kind == CONFIRM_KIND_DANGER {
        crate::bot_skills::skill_mark_paused(app, tool, session_id, &id);
    }
    // 语音会话确认只由语音浮窗 vc-pill 呈现与应答（不置前主窗口、不广播
    // bot-confirm）；普通会话仍由主窗口 ConfirmMap 呈现。
    let is_vc = session_id.is_some_and(|sid| crate::vc::is_vc_session(Some(sid)));
    if is_vc {
        crate::audit::write_event(
            app,
            crate::audit::AuditLevel::Info,
            "vc.confirm_required",
            &[
                ("tool", tool.to_string()),
                ("detail", private_safe_detail(tool, detail)),
            ],
        );
    }
    // 呈现宿主不可见时没人能点确认，等满超时只会白等一轮——直接按默认拒绝走。
    // 语音会话检查语音浮窗（主窗口隐藏/遮挡不影响确认），普通会话检查主窗口。
    let (host_window, host_name) = if is_vc {
        ("vc-pill", "语音浮窗")
    } else {
        ("main", "主窗口")
    };
    let host_visible = app
        .get_webview_window(host_window)
        .and_then(|w| w.is_visible().ok())
        .unwrap_or(false);
    if !host_visible {
        crate::bot::audit_log(
            app,
            &format!(
                "confirm_skipped | {tool} | {} | {host_name}不可见，默认拒绝",
                private_safe_detail(tool, detail)
            ),
        );
        crate::bot_skills::skill_confirm_result(app, false, session_id, &id);
        return deny;
    }
    let (tx, rx) = tokio::sync::oneshot::channel();
    crate::db::lock::lock_or_recover(confirms(app), "bot_slash confirms").insert(
        id.clone(),
        crate::app_state::PendingConfirmRequest {
            tx,
            session_id: session_id.map(|s| s.to_string()),
            tool: tool.to_string(),
            detail: detail.to_string(),
            kind: kind.to_string(),
            reason: meta.reason.to_string(),
            severity: meta.severity.to_string(),
            trust_app: meta.trust_app.clone(),
            voice: is_vc,
            created_at_ms: crate::db::now_ms(),
        },
    );
    if is_vc {
        // 语音会话只发浮窗确认事件（带完整分级元数据与原始详情供用户确认）；
        // 不广播 bot-confirm，主窗口 ConfirmMap 不会弹窗或抢答。
        let _ = app.emit_to(
            "vc-pill",
            "vc-confirm",
            serde_json::json!({
                "id": id,
                "tool": tool,
                "detail": detail,
                "kind": kind,
                "reason": meta.reason,
                "severity": meta.severity,
                "trustApp": meta.trust_app.as_ref().map(|t| t.label.clone()),
                "sessionId": session_id,
                "turnId": session_id.and_then(crate::voice::active_voice_turn),
            }),
        );
    } else {
        // 走统一出口盖章 + 进回放缓冲：webview 重载后挂载的 ConfirmMap 按
        // bot_pending_confirms 重查这张表还原弹窗，事件丢了也恢复得回来
        crate::bot::stream_log::emit_recorded(
            app,
            session_id,
            "bot-confirm",
            serde_json::json!({
                "id": id,
                "tool": tool,
                "detail": detail,
                "kind": kind,
                "reason": meta.reason,
                "severity": meta.severity,
                "trustApp": meta.trust_app.as_ref().map(|t| t.label.clone()),
            }),
        );
    }
    // 语音会话的系统通知只在确认真的入表待答后发：呈现宿主不可见的立即拒绝
    // 路径没弹窗，浮窗若先转待确认会永远等不到答复
    let mut pill_notified = false;
    if is_vc {
        let safe = private_safe_detail(tool, detail);
        notify_voice_confirm(app, tool, &safe);
        pill_notified = true;
    }
    crate::bot::audit_log(
        app,
        &format!(
            "confirm | id: {} | kind: {kind} | {tool} | {}",
            id.chars().take(8).collect::<String>(),
            private_safe_detail(tool, detail)
        ),
    );
    // 500ms 粒度同时盯应答与 /stop：用户按停止后这一步不该再挂满 60s
    //（engine_ask_user 同口径）。先收应答后判停止/超时，同时就绪时答案优先。
    let (reply, stopped) = wait_confirm_reply(rx, || {
        session_id
            .map(|sid| is_session_stopped(app, sid))
            .unwrap_or(false)
    })
    .await;
    let result = match reply {
        Some(reply) => reply,
        None => {
            crate::db::lock::lock_or_recover(confirms(app), "bot_slash confirms").remove(&id);
            let reason = if stopped { "/stop" } else { "60s 无响应" };
            // 确认超时/停止默认拒绝留痕
            crate::bot::audit_log(
                app,
                &format!(
                    "confirm_timeout | {tool} | {} | {reason}，默认拒绝",
                    private_safe_detail(tool, detail)
                ),
            );
            crate::bot_skills::skill_confirm_result(app, false, session_id, &id); // 超时默认拒绝
            deny
        }
    };
    if pill_notified {
        let _ = app.emit_to(
            "vc-pill",
            "vc-confirm-resolved",
            serde_json::json!({ "id": id }),
        );
    }
    result
}

/// 语音确认的系统通知（插件未注册 / 发送失败只记日志，不阻断确认弹窗）
fn notify_voice_confirm<R: tauri::Runtime>(app: &tauri::AppHandle<R>, tool: &str, detail: &str) {
    let Some(state) = app.try_state::<tauri_plugin_notification::Notification<R>>() else {
        log::warn!(target: "bot_slash", "系统通知插件未注册，语音确认通知未发送");
        return;
    };
    if let Err(e) = state
        .inner()
        .builder()
        .title("语音操控需要确认")
        .body(format!(
            "{}：{}",
            tool,
            crate::bot::truncate_for_log(detail, 120)
        ))
        .show()
    {
        log::warn!(target: "bot_slash", "语音确认系统通知发送失败：{e}");
    }
}

/// 在途确认列表（主窗口 ConfirmMap 挂载时重查还原弹窗用；只含普通会话）。
///
/// 语音会话的确认只由语音浮窗呈现（`vc_pending_confirms`），这里过滤掉，
/// 避免主窗口重载还原时把浮窗的确认当成多余项自动拒掉。
///
/// 按入表时刻升序（FIFO）：呈现 UI 只有一格，「还原哪条」必须是确定的。
/// remaining_secs 按后端 60s deadline 算剩余——前端倒计时不重置满格。
#[tauri::command]
pub fn bot_pending_confirms<R: tauri::Runtime>(app: AppHandle<R>) -> Vec<PendingConfirmView> {
    pending_confirms_for(&app, false)
}

/// 语音会话在途确认列表（浮窗进入回合时重查还原用；只含语音会话）。
#[tauri::command]
pub fn vc_pending_confirms<R: tauri::Runtime>(app: AppHandle<R>) -> Vec<PendingConfirmView> {
    pending_confirms_for(&app, true)
}

/// 某会话是否有执行实例已被置位停止：/stop 后的等待类操作（确认弹窗等）
/// 不持有 StopGuard，只能按会话号反查注册表。
pub(crate) fn is_session_stopped<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    session_id: &str,
) -> bool {
    stop_registry(app)
        .lock()
        .map(|m| {
            m.values().any(|(flag, _, sid)| {
                flag.load(std::sync::atomic::Ordering::SeqCst) && sid.as_deref() == Some(session_id)
            })
        })
        .unwrap_or(false)
}

/// 请求用户确认危险操作（如删除任务）；60s 超时默认拒绝（安全兜底）
pub async fn ask_user_confirm<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    tool: &str,
    detail: &str,
    interactive: bool,
    session_id: Option<&str>,
) -> bool {
    ask_confirm_inner(
        app,
        tool,
        detail,
        &ConfirmMeta::danger(),
        interactive,
        session_id,
    )
    .await
    .approved
}

/// 文件访问授权（Kimi CLI 风格）：白名单外路径弹三选一窗
/// （允许一次 / 始终允许该目录 / 拒绝）。呈现宿主不可见/超时/后台执行 → Deny。
pub async fn ask_path_confirm<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    tool: &str,
    detail: &str,
    interactive: bool,
    session_id: Option<&str>,
) -> ConfirmChoice {
    match ask_confirm_inner(
        app,
        tool,
        detail,
        &ConfirmMeta::file_access(),
        interactive,
        session_id,
    )
    .await
    {
        ConfirmReply {
            approved: true,
            always: true,
        } => ConfirmChoice::Always,
        ConfirmReply {
            approved: true,
            always: false,
        } => ConfirmChoice::Once,
        _ => ConfirmChoice::Deny,
    }
}

/// 确认响应：允许/拒绝（前端点击后回传）；always 为 true 时——file_access 弹窗
/// 是「始终允许该目录」，UI 自动化弹窗是「始终信任此应用」（写入信任名单）。
/// 老调用（删任务两按钮）不传 → None → false。会话归属从 ConfirmMap 条目取回：
/// skill_confirm_result 按会话过滤。
#[tauri::command]
pub fn bot_confirm_response(
    app: AppHandle,
    request_id: String,
    approved: bool,
    always: Option<bool>,
) -> Result<(), String> {
    let entry = take_confirm(&app, &request_id)?;
    let crate::app_state::PendingConfirmRequest {
        tx,
        session_id,
        trust_app,
        ..
    } = entry;
    // Skill 调度器联动：确认结果 → 本会话技能恢复 Running / 拒绝终止 / 暂停即终止
    // 确认窗绑定：request_id 就是产生这次暂停的确认窗 id——别的确认窗的答案
    // 碰巧落到这里时不会误伤这条暂停。
    crate::bot_skills::skill_confirm_result(&app, approved, session_id.as_deref(), &request_id);
    // 用户点「拒绝」留痕
    if !approved {
        crate::bot::audit_log(
            &app,
            &format!(
                "confirm_denied | id: {} | 用户拒绝",
                request_id.chars().take(8).collect::<String>()
            ),
        );
    }
    let always = always.unwrap_or(false);
    if approved && always {
        if let Some(target) = trust_app.as_ref() {
            add_trusted_app(&app, target);
        }
    }
    deliver_confirm(tx, ConfirmReply { approved, always })
}

/// 取待确认条目（不存在/已超时 → Err）。
fn take_confirm<R: tauri::Runtime>(
    app: &AppHandle<R>,
    request_id: &str,
) -> Result<crate::app_state::PendingConfirmRequest, String> {
    crate::db::lock::lock_or_recover(confirms(app), "bot_slash confirms")
        .remove(request_id)
        .ok_or_else(|| {
            format!(
                "确认请求不存在或已超时：{}",
                request_id.chars().take(8).collect::<String>()
            )
        })
}

/// 回填确认结果（等待方已退出时返回 Err）。
fn deliver_confirm(
    tx: tokio::sync::oneshot::Sender<ConfirmReply>,
    reply: ConfirmReply,
) -> Result<(), String> {
    tx.send(reply)
        .map_err(|_| "确认结果送达失败：等待方已退出（可能已超时）".to_string())
}

// 开关持久化

fn bot_flag_path<R: tauri::Runtime>(app: &tauri::AppHandle<R>) -> std::path::PathBuf {
    crate::paths::flags_dir(app).join("bot-enabled.flag")
}

/// 机器人聊天开关读取（泛型 Runtime，mock runtime 可调）
pub(crate) fn bot_enabled<R: tauri::Runtime>(app: &tauri::AppHandle<R>) -> bool {
    bot_flag_path(app).exists()
}

/// 机器人聊天当前是否开启。
///
/// **覆盖面**：聊天发起（bot_chat）与定时作业派发（bot_scheduler 判 Held）。
/// 提醒（bot_reminders）与任务卡截止通知（due_notify）**不读本开关**——
/// 「到点说一句话」是系统通知不是机器人动作，关开关期间照发（见两模块头
/// 注释与 SPEC 总开关段；这是有意口径，不是漏接）。
#[tauri::command]
pub fn bot_get_enabled(app: AppHandle) -> bool {
    bot_enabled(&app)
}

/// 设置机器人聊天开关（写/删 flag，返回生效后的状态）
#[tauri::command]
pub fn bot_set_enabled(app: AppHandle, enabled: bool) -> CommandResult<bool> {
    let dir = crate::paths::flags_dir(&app);
    std::fs::create_dir_all(&dir)?;
    if enabled {
        std::fs::write(bot_flag_path(&app), b"1")?;
    } else {
        // 承认语义：flag 文件本就不存在 = 禁用目标已达成，非吞错
        // （与 keyring.rs PlaintextFile 分支 Err(NotFound) => Ok(()) 同款）
        match std::fs::remove_file(bot_flag_path(&app)) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(enabled)
}
/// 测试用 mock handle：注入独立 `AppState`（停止注册表/确认表随 AppState 隔离）
#[cfg(test)]
fn test_handle() -> tauri::AppHandle<tauri::test::MockRuntime> {
    let app = tauri::test::mock_app();
    app.manage(crate::app_state::AppState::default());
    app.handle().clone()
}

#[cfg(test)]
mod stop_all_tests {
    /// 退出置位必须同时覆盖 interactive 与后台（interactive=false）
    /// 两类实例——/stop 只停交互实例，退出清理不能漏掉后台任务
    #[test]
    fn stop_all_covers_interactive_and_background() {
        // 表随 AppState，本用例用独立实例 → 不共享全局态，无需串行锁
        let app = super::test_handle();
        let g1 = super::StopGuard::new(&app, true, Some("batch5-s1".into()));
        let g2 = super::StopGuard::new(&app, false, None);
        // 精确计数：注入实例只装本用例两个守卫——若实例被共享，别的并行用例
        // 注册的 StopGuard 会让这里 > 2（这就是「隔离」的可观测证据）
        assert_eq!(super::active_execution_count(&app), 2);
        let n = super::stop_all_executions(&app);
        assert_eq!(n, 2, "只应置位本实例的两个守卫");
        assert!(g1.stopped() && g2.stopped(), "两类实例都必须被置位");
    }
}

#[cfg(test)]
mod command_result_tests {
    // 注入式 mock handle 统一在文件作用域定义
    use super::test_handle as mock_handle;

    /// 接线守卫：bot_stop 必须把置位数量返回给前端。
    ///
    /// 原先把计数 `map(|_| ())` 丢了：前端只能靠「有没有在途」猜，停没停
    /// 成功、停了几条都拿不到。命令绑定 Wry AppHandle 没法直接单测，故钉源码。
    /// 匹配串用 `concat!` 拆分防自匹配（本测试自身的源码不算命中）。
    #[test]
    fn bot_stop_returns_the_stopped_count() {
        let src = include_str!("bot_slash.rs");
        assert!(
            !src.contains(concat!("stopped.map(|_| (", "))")),
            "bot_stop 不得丢弃置位数量"
        );
        assert!(
            src.contains(concat!(
                "pub fn bot_stop<R: tauri::Runtime>(",
                "\n    app: AppHandle<R>,\n    session_id: Option<String>,\n) -> Result<usize, ",
                "String>"
            )),
            "bot_stop 的返回类型必须是置位数量"
        );
        assert!(
            src.contains(concat!("bot_stop | session: ", "{}")),
            "bot_stop 必须留审计行（判据要求 bot.log 出现 bot_stop | session: <id>）"
        );
    }

    /// /stop 级联守卫：置位交互标志之外，本会话在跑子 agent 必须一并取消——
    /// 否则主回合停在 check 等待里时后台活继续跑完，还会经汇报轮自动续上
    /// 主会话（用户视角「停了还在跑」）。命令绑定 Wry AppHandle 没法直接单测，
    /// 故钉源码：级联路径必须走 load_live_subagents_by_session + cancel_subagent_async。
    /// 匹配串用 `concat!` 拆分防自匹配（本测试自身的源码不算命中）。
    #[test]
    fn bot_stop_cascades_cancel_to_live_subagents() {
        let src = include_str!("bot_slash.rs");
        assert!(
            src.contains(concat!(
                "crate::db::subagents::load_live_subagents_by_",
                "session(&conn, &sid)"
            )),
            "级联必须按会话查在跑子 agent"
        );
        assert!(
            src.contains(concat!(
                "cancel_subagent_",
                "async(&app2, &row.id, \"用户停止\")"
            )),
            "在跑子 agent 必须逐个取消"
        );
    }

    /// /stop 置位内核只停本会话交互实例并返回数量；
    /// 锁中毒路径经 map_err 返回 Err（命令绑定 Wry AppHandle 无法单测，测内核）。
    #[test]
    fn flag_session_stopped_only_hits_own_session_interactive() {
        // 注入独立实例，不再与别的持 StopGuard 用例互斥
        let app = mock_handle();
        let g1 = super::StopGuard::new(&app, true, Some("t1-3-sess".into()));
        let g2 = super::StopGuard::new(&app, true, Some("t1-3-other".into()));
        let g3 = super::StopGuard::new(&app, false, Some("t1-3-sess".into()));
        let n = super::flag_session_stopped(&app, Some("t1-3-sess")).expect("锁正常应 Ok");
        assert_eq!(n, 1, "只应置位本会话的交互实例");
        assert!(g1.stopped());
        assert!(!g2.stopped(), "别的会话不受影响");
        assert!(!g3.stopped(), "后台实例不受影响");
    }

    /// 语音同热键停止先于 StopGuard 创建：暂存请求必须在守卫创建时消费并置位
    #[test]
    fn pending_stop_before_guard_is_consumed_on_creation() {
        let app = mock_handle();
        super::record_pending_stop(&app, "vc-pending-sess");
        let g = super::StopGuard::new(&app, true, Some("vc-pending-sess".into()));
        assert!(g.stopped(), "先到的停止请求必须在守卫创建时生效");
        let g2 = super::StopGuard::new(&app, true, Some("vc-pending-sess".into()));
        assert!(!g2.stopped(), "消费一次即移除，不误伤后续回合");
        // 过期请求作废
        let map = crate::app_state::pending_stops(&app);
        crate::db::lock::lock_or_recover(map, "pending_stops test")
            .insert("vc-stale-sess".into(), crate::db::now_ms() - 60_000);
        let g3 = super::StopGuard::new(&app, true, Some("vc-stale-sess".into()));
        assert!(!g3.stopped(), "过期停止请求不得生效");
        // 后台实例不消费交互停止
        super::record_pending_stop(&app, "vc-bg-sess");
        let g4 = super::StopGuard::new(&app, false, Some("vc-bg-sess".into()));
        assert!(!g4.stopped());
    }

    /// 语音停止在无在册守卫时暂存并计为生效；守卫创建后立即停止。
    /// 未绑定在途语音回合的会话不写 pending（避免陈旧标记误伤后续回合）
    #[test]
    fn bot_stop_for_voice_defers_until_guard_exists() {
        let _tracker = crate::voice::tracker_test_lock();
        let app = mock_handle();
        // 没有在途语音登记：不暂存、不计生效
        let n =
            super::bot_stop_for_voice(&app, Some("vc-unbound-sess".into())).expect("停止应成功");
        assert_eq!(n, 0, "未绑定在途语音回合时不得暂存停止请求");

        crate::voice::track_turn_for_test("turn-defer", Some("vc-defer-sess"));
        let n = super::bot_stop_for_voice(&app, Some("vc-defer-sess".into())).expect("停止应成功");
        assert_eq!(n, 1, "尚未创建守卫时暂存停止请求并计为生效");
        let g = super::StopGuard::new(&app, true, Some("vc-defer-sess".into()));
        assert!(g.stopped(), "守卫创建时消费暂存请求并立即停止");
        crate::voice::discard_tracked_turn(&app, "turn-defer");
        let g2 = super::StopGuard::new(&app, true, Some("vc-defer-other".into()));
        let n = super::bot_stop_for_voice(&app, Some("vc-defer-other".into())).expect("停止应成功");
        assert_eq!(n, 1, "已有守卫时直接置位并返回生效数");
        assert!(g2.stopped());
    }

    /// 语音回合 3 分钟超时预算常量与看门狗接线
    #[test]
    fn voice_turn_timeout_budget_and_watchdog_are_wired() {
        assert_eq!(crate::bot::constants::VC_TURN_TIMEOUT_SECS, 180);
        let chat = include_str!("bot_chat.rs");
        assert!(
            chat.contains("start_voice_turn_timer"),
            "语音回合入口必须启动超时看门狗"
        );
        let src = include_str!("bot_slash.rs");
        assert!(src.contains("vc.turn_timeout"), "超时强制停止必须留审计");
        let stop = src
            .split("pub(crate) fn start_voice_turn_timer")
            .nth(1)
            .and_then(|s| s.split("\n}\n").next())
            .expect("start_voice_turn_timer 必须存在");
        assert!(
            stop.contains("token.stop()"),
            "超时后必须置位停止令牌强制停止模型循环"
        );
    }

    /// 同会话两条并行交互执行（例如主回合 + 任务卡执行同时跑）：
    /// 置位数量必须是 2，前端停止回显照此显示「已停 N 条」。
    #[test]
    fn flag_session_stopped_counts_two_parallel_in_same_session() {
        let app = mock_handle();
        let g1 = super::StopGuard::new(&app, true, Some("t1-par-sess".into()));
        let g2 = super::StopGuard::new(&app, true, Some("t1-par-sess".into()));
        let g3 = super::StopGuard::new(&app, true, Some("t1-par-other".into()));
        let g4 = super::StopGuard::new(&app, false, Some("t1-par-sess".into()));
        let n = super::flag_session_stopped(&app, Some("t1-par-sess")).expect("锁正常应 Ok");
        assert_eq!(n, 2, "同会话两条并行交互实例都应置位并计数");
        assert!(g1.stopped() && g2.stopped(), "两条同会话并行实例都必须停");
        assert!(!g3.stopped(), "别的会话不受影响");
        assert!(!g4.stopped(), "后台实例不受影响");
    }

    /// 不存在/已超时的确认请求 → Err
    #[test]
    fn take_confirm_unknown_id_errs() {
        let e = super::take_confirm(&mock_handle(), "t1-3-no-such-id").unwrap_err();
        assert!(e.contains("不存在或已超时"), "Err 应说明原因：{e}");
    }

    /// 待确认表迁入 `AppState` 后，注入实例之间必须隔离
    /// （迁移前是进程级全局表，`cargo test --lib` 同进程并行用例会互相看见对方条目）。
    #[test]
    fn confirm_requests_isolated_between_injected_instances() {
        let a = mock_handle();
        let b = mock_handle();
        let (tx, _rx) = tokio::sync::oneshot::channel();
        crate::db::lock::lock_or_recover(super::confirms(&a), "bot_slash confirms").insert(
            "req-iso".into(),
            crate::app_state::PendingConfirmRequest {
                tx,
                session_id: Some("sess-1".into()),
                tool: "test_tool".into(),
                detail: "d".into(),
                kind: super::CONFIRM_KIND_DANGER.into(),
                reason: crate::vc::policy::CONFIRM_REASON_GENERIC_DANGER.into(),
                severity: "high".into(),
                trust_app: None,
                voice: false,
                created_at_ms: crate::db::now_ms(),
            },
        );
        assert_eq!(
            crate::db::lock::lock_or_recover(super::confirms(&a), "bot_slash confirms").len(),
            1
        );
        assert_eq!(
            crate::db::lock::lock_or_recover(super::confirms(&b), "bot_slash confirms").len(),
            0,
            "另一个注入实例不得看到该条目"
        );
        // take_confirm 走注入实例：取走后本实例为空
        let taken = super::take_confirm(&a, "req-iso");
        assert!(taken.is_ok(), "注入实例内应能取到");
        assert_eq!(
            crate::db::lock::lock_or_recover(super::confirms(&a), "bot_slash confirms").len(),
            0
        );
    }

    /// 等待方已退出（rx dropped）时回填失败必须可见
    #[test]
    fn deliver_confirm_dropped_receiver_errs() {
        let (tx, rx) = tokio::sync::oneshot::channel();
        drop(rx);
        let r = super::deliver_confirm(
            tx,
            super::ConfirmReply {
                approved: true,
                always: false,
            },
        );
        assert!(r.is_err(), "送达失败应返回 Err");
        // 对照：rx 存活时正常送达
        let (tx, rx) = tokio::sync::oneshot::channel();
        super::deliver_confirm(
            tx,
            super::ConfirmReply {
                approved: false,
                always: true,
            },
        )
        .expect("rx 存活应送达");
        let reply = rx.blocking_recv().unwrap();
        assert!(!reply.approved && reply.always);
    }
}

#[cfg(test)]
mod voice_confirm_tests {
    use super::test_handle as mock_handle;

    /// 语音会话确认路径：不置前主窗口，只查浮窗可见性 + 审计 vc.confirm_required；
    /// 浮窗不存在时按默认拒绝，不让流程白等
    #[tokio::test]
    async fn voice_confirm_uses_pill_host_and_audits() {
        let app = mock_handle();
        let sid = format!("vc-confirm-{}", std::process::id());
        crate::vc::register_vc_session(&sid);
        let log_path = crate::db::data_dir(&app).join("bot.log");
        let before = std::fs::read_to_string(&log_path)
            .unwrap_or_default()
            .matches("vc.confirm_required")
            .count();
        let approved =
            super::ask_user_confirm(&app, "ui_click", "点击「发送」", true, Some(&sid)).await;
        assert!(!approved, "语音浮窗不可见时按默认拒绝");
        let after = std::fs::read_to_string(&log_path).unwrap_or_default();
        assert_eq!(
            after.matches("vc.confirm_required").count(),
            before + 1,
            "语音会话的确认请求必须审计 vc.confirm_required"
        );
        assert!(after.contains("confirm_skipped"), "拒绝路径照旧留痕");
        assert!(
            after.contains("语音浮窗不可见"),
            "拒绝原因必须点名语音浮窗\n{after}"
        );
        // 非语音会话不写语音确认审计
        let ordinary = format!("ordinary-{}", std::process::id());
        let _ =
            super::ask_user_confirm(&app, "ui_click", "点击「发送」", true, Some(&ordinary)).await;
        let after2 = std::fs::read_to_string(&log_path).unwrap_or_default();
        assert_eq!(
            after2.matches("vc.confirm_required").count(),
            before + 1,
            "非语音会话不得写语音确认审计"
        );
        crate::vc::unregister_vc_session(&sid);
    }

    /// 接线守卫：语音确认只在语音浮窗呈现（不置前主窗口、不广播 bot-confirm），
    /// 浮窗事件带完整分级元数据；审计/通知仍走脱敏详情
    #[test]
    fn voice_confirm_wires_pill_dialog_notification_and_audit() {
        let src = include_str!("bot_slash.rs");
        let body = src
            .split("async fn ask_confirm_inner")
            .nth(1)
            .and_then(|s| s.split("fn notify_voice_confirm").next())
            .expect("ask_confirm_inner 必须存在");
        let vc = body
            .find("is_vc_session")
            .expect("确认路径必须识别语音会话");
        let visible = body
            .find("let host_visible")
            .expect("呈现宿主可见性检查必须存在");
        assert!(
            vc < visible,
            "语音判定必须在宿主可见性检查之前：vc={vc} visible={visible}"
        );
        assert!(
            !body.contains("bring_main_to_front"),
            "语音确认只由浮窗呈现，不得再把主窗口带到前台"
        );
        assert!(
            body.contains("get_webview_window(host_window)"),
            "宿主可见性必须按语音会话/普通会话分别查浮窗或主窗口"
        );
        assert!(body.contains("vc.confirm_required"), "语音确认必须留审计");
        assert!(
            body.contains("notify_voice_confirm"),
            "语音确认必须发系统通知"
        );
        assert!(body.contains("vc-confirm"), "语音确认必须通知浮窗");
        assert!(
            body.contains("vc-confirm-resolved"),
            "确认收尾必须发解决事件，浮窗不得卡在待确认"
        );
        assert!(
            body.contains("private_safe_detail"),
            "确认审计/通知/拒绝留痕必须走脱敏详情"
        );
        for field in [
            "\"detail\": detail",
            "\"kind\": kind",
            "\"reason\": meta.reason",
            "\"severity\": meta.severity",
            "\"trustApp\"",
        ] {
            assert!(
                body.contains(field),
                "vc-confirm 事件必须携带确认卡所需字段：{field}"
            );
        }
        let notify_pos = body.find("notify_voice_confirm").expect("通知调用");
        assert!(
            visible < notify_pos,
            "系统通知必须在宿主可见性检查与入表之后发"
        );
        let emit_pos = body.find("\"vc-confirm\"").expect("浮窗确认事件");
        assert!(
            visible < emit_pos,
            "vc-confirm 必须在宿主可见性检查与入表之后发"
        );
        // 通知必须使用脱敏详情；只有确认卡载荷本身用完整 detail
        assert!(
            body.contains("notify_voice_confirm(app, tool, &safe)"),
            "系统通知必须发送脱敏详情"
        );
        assert!(
            !body.contains("notify_voice_confirm(app, tool, detail)"),
            "系统通知不得发送原始详情"
        );
        // 语音分支不广播 bot-confirm：主窗口 ConfirmMap 不得抢答或弹窗
        let vc_branch = body
            .split("if is_vc {")
            .find(|s| s.contains("app.emit_to("))
            .and_then(|s| s.split("} else {").next())
            .expect("缺少语音确认事件分支");
        assert!(
            vc_branch.contains("\"vc-confirm\"") && !vc_branch.contains("\"bot-confirm\""),
            "语音分支只能发 vc-confirm，不得广播 bot-confirm"
        );
        assert!(
            src.contains("try_state::<tauri_plugin_notification::Notification<R>>()"),
            "系统通知走现有 notification 插件"
        );
    }

    /// ui_type 输入内容在审计/通知/拒绝留痕出口必须脱敏，其余工具保留原详情
    #[test]
    fn ui_type_detail_is_masked_outside_confirm_dialog() {
        let raw = "在「聊天」（应用 WeChat）的「输入框」里输入：我的密码是 hunter2";
        let safe = super::private_safe_detail("ui_type", raw);
        assert!(safe.contains("输入内容已隐去"), "必须标明已隐去：{safe}");
        assert!(
            !safe.contains("hunter2"),
            "输入文本不得出现在安全详情里：{safe}"
        );
        assert!(safe.contains("输入框"), "目标定位保留给审计核对：{safe}");
        let click = super::private_safe_detail("ui_click", "在「微信」里点击「删除」");
        assert!(click.contains("删除"), "非 ui_type 工具详情保持原样");
        assert_eq!(
            super::private_safe_detail("ui_type", "无分隔符的详情"),
            "ui_type 输入内容已隐去（在确认弹窗中查看）",
            "格式意外变化时宁可全隐也不泄露"
        );
        let browser_type =
            super::private_safe_detail("browser_type", "在网页元素「搜索框」输入：我的身份证号");
        assert!(
            browser_type.contains("搜索框") && browser_type.contains("输入内容已隐去"),
            "{browser_type}"
        );
        assert!(!browser_type.contains("身份证号"), "{browser_type}");
        let browser_select = super::private_safe_detail(
            "browser_select_option",
            "在网页元素「城市」选择：北京、上海",
        );
        assert!(browser_select.contains("城市") && browser_select.contains("选择内容已隐去"));
        assert!(!browser_select.contains("北京"));
        let browser_click = super::private_safe_detail("browser_click", "点击网页元素「提交」");
        assert_eq!(browser_click, "点击网页元素「提交」");
        let handoff = super::private_safe_detail(
            "hand_off_to_chat",
            "转交任务给聊天助手（新建聊天会话并在后台执行）\n附带上下文：是（6 字屏幕/对话背景）\n任务：帮我输入密码 hunter2",
        );
        assert!(handoff.contains("附带上下文：是（6 字屏幕/对话背景）"));
        assert!(!handoff.contains("hunter2"));
        assert!(handoff.contains("任务内容已隐去"));
    }
}

#[cfg(test)]
mod confirm_skill_pause_tests {
    use super::test_handle as mock_handle;
    use super::{wait_confirm_reply, ConfirmReply};

    /// 文件访问授权（白名单外路径的例行权限询问）不得把活动技能转入暂停。
    ///
    /// 回归背景：文件访问授权与危险动作确认复用了同一个确认内核，内核无条件
    /// 触发 skill_mark_paused —— 不支持断点续跑的技能（resumable=false）在用户
    /// 点「允许」之后直接终止，整段流程连同已做的工作一起作废。
    ///
    /// 用 mock handle 走「主窗口不可见 → 直接拒绝」分支：确认被拒也不该
    /// 暂停/终止技能（拒绝路径同样经过 skill_confirm_result）。
    #[tokio::test]
    async fn file_access_confirm_leaves_skill_running() {
        let app = mock_handle();
        let mut run = crate::bot_skills::test_run(8);
        run.name = "confirm-pause-file-access".into();
        run.state = crate::bot_skills::SkillState::Running;
        run.resumable = false; // 事故机型：暂停即终止
        run.session_id = Some("sess-file-access".into());
        let runs = crate::bot_skills::skill_runs(&app);
        crate::db::lock::lock_or_recover(&runs, "bot_slash confirm_skill_pause_tests")
            .insert(run.name.clone(), run);

        let choice = super::ask_path_confirm(
            &app,
            "list_files",
            "访问白名单外路径：C:\\Users\\x\\AppData\\Local\\Temp",
            true,
            Some("sess-file-access"),
        )
        .await;
        assert!(
            matches!(choice, super::ConfirmChoice::Deny),
            "mock handle 没有 main 窗口，应按默认拒绝收场"
        );

        let runs = crate::bot_skills::skill_runs(&app);
        let state = crate::db::lock::lock_or_recover(&runs, "bot_slash confirm_skill_pause_tests")
            .get("confirm-pause-file-access")
            .map(|r| r.state.clone());
        assert_eq!(
            state,
            Some(crate::bot_skills::SkillState::Running),
            "文件访问授权不得暂停（更不得终止）活动技能"
        );
    }

    /// 危险动作确认仍要暂停技能——文件访问授权分流不能把这条也放跑。
    #[tokio::test]
    async fn danger_confirm_pauses_skill() {
        let app = mock_handle();
        let mut run = crate::bot_skills::test_run(8);
        run.name = "confirm-pause-danger".into();
        run.state = crate::bot_skills::SkillState::Running;
        run.session_id = Some("sess-danger".into());
        // 确认超时的裁决看 started_at_ms：test_run 的初值是假 epoch，
        // 按真实 now 起算才会走「未超时」分支
        run.started_at_ms = crate::db::now_ms();
        let runs = crate::bot_skills::skill_runs(&app);
        crate::db::lock::lock_or_recover(&runs, "bot_slash confirm_skill_pause_tests")
            .insert(run.name.clone(), run);

        // 危险确认被拒 → 技能终止（回滚语义），说明确认确实作用到了技能
        let approved = super::ask_user_confirm(
            &app,
            "delete_task",
            "删除任务：演示",
            true,
            Some("sess-danger"),
        )
        .await;
        assert!(!approved, "mock handle 无 main 窗口，危险确认应被拒");

        let runs = crate::bot_skills::skill_runs(&app);
        let state = crate::db::lock::lock_or_recover(&runs, "bot_slash confirm_skill_pause_tests")
            .get("confirm-pause-danger")
            .map(|r| r.state.clone());
        assert_eq!(
            state,
            Some(crate::bot_skills::SkillState::Terminated),
            "危险动作确认被拒 → 技能终止（回滚语义）"
        );
    }

    /// 等待环对「通道关闭」必须立即退出：关闭的 oneshot 每次 poll 立即就绪，
    /// 不退出就退化成无让出的忙等烧到 60s deadline。关闭 = sender 被 drop。
    #[tokio::test]
    async fn wait_confirm_reply_exits_promptly_on_closed_channel() {
        let (tx, rx) = tokio::sync::oneshot::channel::<ConfirmReply>();
        drop(tx);
        let started = std::time::Instant::now();
        let (reply, stopped) = wait_confirm_reply(rx, || false).await;
        assert!(reply.is_none() && !stopped);
        assert!(
            started.elapsed() < std::time::Duration::from_secs(2),
            "通道关闭应立即退出，实际等了 {:?}",
            started.elapsed()
        );
    }

    #[tokio::test]
    async fn wait_confirm_reply_answer_wins_and_stop_classified() {
        // 已就绪的应答立即返回
        let (tx, rx) = tokio::sync::oneshot::channel::<ConfirmReply>();
        tx.send(ConfirmReply {
            approved: true,
            always: false,
        })
        .unwrap();
        let (reply, stopped) = wait_confirm_reply(rx, || true).await;
        assert!(reply.expect("应答优先").approved && !stopped);

        // /stop 命中即退出，且 stopped 标记要能区分拒绝原因
        let (_tx2, rx2) = tokio::sync::oneshot::channel::<ConfirmReply>();
        let started = std::time::Instant::now();
        let (reply2, stopped2) = wait_confirm_reply(rx2, || true).await;
        assert!(reply2.is_none() && stopped2);
        assert!(
            started.elapsed() < std::time::Duration::from_secs(2),
            "停止应立即生效，实际等了 {:?}",
            started.elapsed()
        );
    }

    /// 重查还原的三要素：按入表时刻 FIFO（呈现 UI 一格，「还原哪条」必须
    /// 确定）、剩余秒数按后端 deadline 算（不重置满 60）、过期条目剩余为 0。
    #[test]
    fn pending_confirms_ordered_fifo_with_backend_remaining_secs() {
        let app = mock_handle();
        let now = crate::db::now_ms();
        let mk = |id: &str, age_ms: i64| {
            let (tx, _rx) = tokio::sync::oneshot::channel();
            crate::app_state::PendingConfirmRequest {
                tx,
                session_id: None,
                tool: format!("tool-{id}"),
                detail: "d".into(),
                kind: super::CONFIRM_KIND_DANGER.into(),
                reason: crate::vc::policy::CONFIRM_REASON_UNTRUSTED_APP.into(),
                severity: "normal".into(),
                trust_app: Some(super::TrustAppTarget::new("Google Chrome", "Google Chrome")),
                voice: false,
                created_at_ms: now - age_ms,
            }
        };
        {
            let mut map =
                crate::db::lock::lock_or_recover(super::confirms(&app), "bot_slash confirms");
            map.insert("fresh".into(), mk("fresh", 1_000));
            map.insert("old".into(), mk("old", 50_000));
            map.insert("expired".into(), mk("expired", 61_000));
        }
        let rows = super::bot_pending_confirms(app);
        assert_eq!(
            rows.iter().map(|r| r.tool.as_str()).collect::<Vec<_>>(),
            vec!["tool-expired", "tool-old", "tool-fresh"],
            "按剩余时长升序 = 入表先后（FIFO）：{:?}",
            rows.iter().map(|r| r.tool.clone()).collect::<Vec<_>>()
        );
        assert_eq!(rows[0].remaining_secs, 0, "已过期的剩余为 0");
        assert!(
            rows[1].remaining_secs > 0 && rows[1].remaining_secs <= 10,
            "50s 前入表 → 剩余约 10s：{}",
            rows[1].remaining_secs
        );
        assert!(
            rows[2].remaining_secs > 50 && rows[2].remaining_secs <= 60,
            "刚入表 → 剩余接近 60s：{}",
            rows[2].remaining_secs
        );
        assert_eq!(rows[0].reason, "untrusted_app");
        assert_eq!(rows[0].severity, "normal");
        assert_eq!(rows[0].trust_app.as_deref(), Some("Google Chrome"));
    }

    /// 在途确认按呈现宿主分流：主窗口 ConfirmMap 只看到普通会话，语音浮窗
    /// 只看到语音会话；两边重查还原互不抢答
    #[test]
    fn pending_confirms_split_voice_and_main_hosts() {
        let app = mock_handle();
        let now = crate::db::now_ms();
        let mk = |tool: &str, voice: bool| {
            let (tx, _rx) = tokio::sync::oneshot::channel();
            crate::app_state::PendingConfirmRequest {
                tx,
                session_id: Some(
                    if voice {
                        "vc-split-sess"
                    } else {
                        "main-split-sess"
                    }
                    .into(),
                ),
                tool: tool.into(),
                detail: "d".into(),
                kind: super::CONFIRM_KIND_DANGER.into(),
                reason: crate::vc::policy::CONFIRM_REASON_GENERIC_DANGER.into(),
                severity: "high".into(),
                trust_app: None,
                voice,
                created_at_ms: now,
            }
        };
        {
            let mut map =
                crate::db::lock::lock_or_recover(super::confirms(&app), "bot_slash confirms");
            map.insert("main-1".into(), mk("ui_click", false));
            map.insert("voice-1".into(), mk("hand_off_to_chat", true));
        }
        let main_rows = super::bot_pending_confirms(app.clone());
        assert_eq!(
            main_rows
                .iter()
                .map(|r| r.tool.as_str())
                .collect::<Vec<_>>(),
            vec!["ui_click"],
            "主窗口重查只能拿到普通会话确认"
        );
        let voice_rows = super::vc_pending_confirms(app);
        assert_eq!(
            voice_rows
                .iter()
                .map(|r| r.tool.as_str())
                .collect::<Vec<_>>(),
            vec!["hand_off_to_chat"],
            "语音浮窗重查只能拿到语音会话确认"
        );
    }
}
