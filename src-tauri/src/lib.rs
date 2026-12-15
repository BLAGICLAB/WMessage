// Learn more about Tauri commands at https://tauri.app/develop/calling-rust/
//
// 超长函数只 **warn** 不 deny（clippy.toml 阈值 200；口径：禁止为过 lint 拆函数，
// 拆不拆看内聚性，超长清单只作留档观察）。
#![warn(clippy::too_many_lines)]
mod api;
mod api_auth;
mod api_handlers;
mod api_server;
mod app_state;
pub mod apps;
pub mod ask_engine;
mod audit;
pub mod bing;
pub mod bot;
mod bot_anthropic;
mod bot_archive;
pub mod bot_artifacts;
pub mod bot_chat;
mod bot_desktop;
mod bot_fs;
mod bot_manage_file;
mod bot_model_loop;
pub mod bot_onions;
pub mod bot_orchestrator;
mod bot_plan;
mod bot_py;
mod bot_reminders;
mod bot_scheduler;
pub mod bot_skills;
mod bot_slash;
mod bot_ui;
mod bot_web;
pub mod db;
mod due_notify;
pub mod env_probe;
pub mod error;
mod exec_steps;
pub mod intent_router;
pub mod llm_text;
pub mod memory;
pub mod meta;
mod migration;
mod mutation;
mod notifications;
mod ocr;
mod ort_env;
pub mod overflow;
pub mod paths;
mod platform;
mod profile;
pub mod prompt_builder;
mod prompts;
pub mod py;
pub mod tag_similar;
pub mod task_autotag;
pub mod task_out;
pub mod tool_guard;
pub mod trace_sink;
mod ui;
use tauri::{Emitter, Manager};
use tauri_plugin_autostart::MacosLauncher;
use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Modifiers, Shortcut, ShortcutState};

/// 复制文件 + 任务标题到剪贴板：
/// - 文件类粘贴（Finder / 飞书 / 微信）得到真实文件
/// - 文本类粘贴得到任务标题
#[tauri::command]
fn copy_file_with_title(path: String, title: String) -> error::CommandResult<()> {
    #[cfg(target_os = "macos")]
    {
        // F2（Phase 6b）：平台 helper 仍为 Result<(), String>，经 From<String> → Internal 转换
        platform::copy_file::copy_files_macos(&[path.as_str()], &title)
            .map_err(error::CommandError::from)
    }
    #[cfg(windows)]
    {
        return platform::copy_file::copy_files_windows(&[path.as_str()], &title);
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let _ = (path, title);
        return Err(error::CommandError::DomainRule {
            domain: "platform".to_string(),
            reason: "复制文件暂不支持当前平台".to_string(),
        });
    }
}

/// 唤起主窗口并强制置顶（单一真相）
///
/// 规则：所有唤起主窗口的路径（聊天区 📌、
/// 全局快捷键、托盘点击/菜单）都必须把主窗口推到桌面屏幕最顶层才能看见。
/// 仅 setFocus 在 Windows 上不一定推到 z-order 最顶层（其他窗口抢焦点时被遮住），
/// 需 alwaysOnTop 短暂闪烁 80ms 强制重排后再恢复（不长驻，避免干扰用户正常使用电脑）。
/// 80ms 等待挪到后台线程 —— 主线程 sleep(80ms) 会冻结 UI（全局快捷键/托盘点击
/// 处理全在主线程）。
/// 泛型 Runtime（ 先例）：mock runtime 可直测不阻塞语义。
pub fn bring_main_to_front<R: tauri::Runtime>(window: &tauri::WebviewWindow<R>) {
    let _ = window.show();
    let _ = window.unminimize();
    let _ = window.set_focus();
    let _ = window.set_always_on_top(true);
    let w = window.clone();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(80));
        let _ = w.set_always_on_top(false);
    });
}

/// Tauri 命令包装：供前端 ChatPanel 调用，与 4 个 Rust 内部调用点同逻辑
#[tauri::command]
fn focus_main_window(app: tauri::AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        bring_main_to_front(&w);
    }
}

// ── 归档卡标签整理（手动触发，0 后台）──
// 入口：ArchivePage 「整理标签」按钮 → 弹窗显示簇 + 用户选主 → 改源
// 落 tag_merge_history 表 → 设置页「操作历史」可按 run_id 撤销
#[tauri::command]
async fn tags_consolidate_scan(
    app: tauri::AppHandle,
) -> Result<crate::bot::tags_consolidate::ClusterScanResult, String> {
    // 同步扫描（全表读 + 逐对嵌入）放 blocking 池，不占 async worker
    tauri::async_runtime::spawn_blocking(move || {
        let conn = crate::db::open_db(&app).map_err(|e| e.to_string())?;
        crate::bot::tags_consolidate::cluster_archived_tags(&conn, None)
    })
    .await
    .map_err(|e| format!("标签整理扫描线程失败：{e}"))?
}

/// 标签合并改写了归档卡的 tags —— 广播出去，归档页与图谱才不会长期显示旧标签。
/// 行级事件走 `tasks-updated`（前端合并 UI 态），`tasks-changed` 让其余页面重读。
fn broadcast_rewritten_tasks(app: &tauri::AppHandle, rows: &[crate::db::Task]) {
    let _ = app.emit("tasks-changed", ());
    if rows.is_empty() {
        return;
    }
    let _ = app.emit_to(
        "main",
        "tasks-updated",
        serde_json::json!({
            "source": crate::mutation::MutationOrigin::Main.as_str(),
            "upserts": rows,
            "deletes": []
        }),
    );
}

#[tauri::command]
async fn tags_consolidate_merge(
    app: tauri::AppHandle,
    main: String,
    members: Vec<String>,
) -> Result<crate::bot::tags_consolidate::RunRecord, String> {
    // 合并走写连接：改写与回滚凭据必须同一把写锁下的同一事务，
    // 否则并发写者能在改写与 history 行之间插进来。
    let (run, rows) = crate::db::lock::with_write_conn(&app, move |conn| {
        let member_refs: Vec<&str> = members.iter().map(String::as_str).collect();
        let run = crate::bot::tags_consolidate::merge_tag_cluster(conn, &main, &member_refs)?;
        let mut rows = Vec::new();
        for id in &run.affected_task_ids {
            if let Some(t) = crate::db::load_task(conn, id)? {
                rows.push(t);
            }
        }
        Ok((run, rows))
    })
    .await?;
    crate::audit::write_event(
        &app,
        crate::audit::AuditLevel::Info,
        "tag_merge",
        &[
            ("run_id", run.run_id.clone()),
            ("merged_from", run.merged_from.join(",")),
            ("merged_to", run.merged_to.clone()),
            (
                "affected_task_count",
                run.affected_task_ids.len().to_string(),
            ),
            (
                "before_tags_per_task",
                serde_json::to_string(&run.previous_tags).unwrap_or_default(),
            ),
        ],
    );
    broadcast_rewritten_tasks(&app, &rows);
    Ok(run)
}

#[tauri::command]
async fn tags_consolidate_rollback(
    app: tauri::AppHandle,
    run_id: String,
) -> Result<crate::bot::tags_consolidate::RollbackResult, String> {
    let app_for_audit = app.clone();
    let (result, rows) = crate::db::lock::with_write_conn(&app, move |conn| {
        let r = crate::bot::tags_consolidate::rollback_tag_merge(&app_for_audit, conn, &run_id)?;
        let mut rows = Vec::new();
        for id in &r.restored_task_ids {
            if let Some(t) = crate::db::load_task(conn, id)? {
                rows.push(t);
            }
        }
        Ok((r, rows))
    })
    .await?;
    broadcast_rewritten_tasks(&app, &rows);
    Ok(result)
}

#[tauri::command]
fn tags_consolidate_list_runs(app: tauri::AppHandle) -> Result<Vec<TagMergeRunSummary>, String> {
    let conn = crate::db::open_db(&app).map_err(|e| e.to_string())?;
    let mut stmt = conn
        .prepare(
            "SELECT run_id, merged_to, merged_from, affected_task_count, created_at, rolled_back_at
             FROM tag_merge_history ORDER BY created_at DESC LIMIT 50",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |row| {
            Ok(TagMergeRunSummary {
                run_id: row.get(0)?,
                merged_to: row.get(1)?,
                merged_from: row.get(2)?,
                affected_task_count: row.get(3)?,
                created_at: row.get(4)?,
                rolled_back_at: row.get(5)?,
            })
        })
        .map_err(|e| e.to_string())?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())
}

#[derive(serde::Serialize)]
struct TagMergeRunSummary {
    run_id: String,
    merged_to: String,
    merged_from: String,
    affected_task_count: i64,
    created_at: i64,
    rolled_back_at: Option<i64>,
}

// 平台相关 copy_file_* helper 已迁到 `platform/copy_file.rs`。
// `copy_file_with_title`（本文件顶层 tauri command）按平台 cfg 调
// `platform::copy_file::copy_files_macos` / `copy_files_windows`。

/// 退出前统一清理（macOS Cmd+Q / Windows 托盘「退出」都走 RunEvent::ExitRequested）。
/// 只销毁主窗口不够：API 服务线程、SSE writer、活动 Skill、在途 Python 子进程会
/// 随进程强退变孤儿。顺序：置位全部在途执行实例停止标志（在途模型循环需要取消点，
/// 否则生成文件写一半、sched_last 已消费但执行无声消失）→ 停 API
///（不再接新请求；G1 accept + SSE writer 全 join，保留 api-enabled.flag 供下次
/// 启动自动恢复）→ 终止活动 Skill → drain 等在途执行收尾（≤2s，不强等）→
/// 置退出标志并按注册表杀在途 Python 整树 → 结构化审计。
/// 泛型 Runtime（与  同先例）：mock runtime 可直测全链路。
fn cleanup_on_exit<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    cleanup_on_exit_with(app, bot_py::kill_all_py_children);
}

/// 退出清理只跑一次。
///
/// 正常退出**两条路都会到**：先 `ExitRequested`（可被拦）后 `Exit`（真退出）。
/// 清理不是幂等无害的——重复跑会把「已停的服务」再报一遍、审计也写两条。
/// 用一次性门闩把两条路合成一次。
static EXIT_CLEANED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn cleanup_on_exit_once<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    if EXIT_CLEANED.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return;
    }
    cleanup_on_exit(app);
}

/// 退出时等在途执行实例收尾的宽限（StopGuard 轮询点收到标志后
/// 自行收尾；LLM 流卡住时最坏等满即放弃，进程退出优先）
const EXIT_DRAIN_GRACE: std::time::Duration = std::time::Duration::from_secs(2);

/// 轮询执行注册表直到排空（StopGuard Drop 注销，归零 = 全部收尾完）或超时
fn wait_executions_drained<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    grace: std::time::Duration,
) -> bool {
    let deadline = std::time::Instant::now() + grace;
    loop {
        if bot_slash::active_execution_count(app) == 0 {
            return true;
        }
        if std::time::Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

/// 可测内核：kill_py 注入 —— 测试不传全局 kill_all（会把并行测试
/// 注册的在途子进程一起杀掉），生产固定接 bot_py::kill_all_py_children。
fn cleanup_on_exit_with<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    kill_py: impl FnOnce() -> usize,
) {
    // 第一步置位全部在途执行实例（含后台定时）的停止标志，
    // 后续 API/Skill 清理的时间本身就是模型循环响应标志的窗口
    let exec_stopped = bot_slash::stop_all_executions(app);
    let api_stopped = match app.try_state::<api_server::ApiState>() {
        Some(state) => api_handlers::api_stop_for_exit(app, &state).is_ok(),
        None => false,
    };
    bot_skills::skill_terminate_all(app, "应用退出", None);
    let exec_drained = wait_executions_drained(app, EXIT_DRAIN_GRACE);
    // 先置退出标志再杀 Python——PY_RUN_GATE 上的排队者过锁后
    // 复查标志直接拒绝，不会 spawn 出无人收割的孤儿进程
    bot_py::mark_exiting();
    let py_killed = kill_py();
    // 受管长驻服务收尾：走降级信号阶梯 + 回收脱离进程组的子孙，
    // 退出时必须收干净——长驻进程留着就是宿主管不到的孤儿
    let services_stopped = bot::services::stop_all(app);
    // MCP 服务器连接收尾：本地子进程走信号阶梯停干净（脱离进程组的子孙一并回收），
    // 再取消全部令牌让连接收尾
    let mcp_stopped = bot::mcp::manager::shutdown_all(app);
    audit::write_event(
        app,
        audit::AuditLevel::Info,
        "app_exit_cleanup",
        &[
            ("api_stopped", api_stopped.to_string()),
            ("py_killed", py_killed.to_string()),
            ("services_stopped", services_stopped.to_string()),
            ("mcp_stopped", mcp_stopped.to_string()),
            ("exec_stopped", exec_stopped.to_string()),
            ("exec_drained", exec_drained.to_string()),
        ],
    );
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
// 应用装配主体：插件/状态/命令注册线性铺开，拆分无益
#[allow(clippy::too_many_lines)]
pub fn run() {
    // 全局快捷键修饰键：macOS 用 Cmd+Ctrl（避开 Cmd+Shift+N 与 Finder 新建文件夹冲突），
    // Windows/Linux 用 Ctrl+Alt（避开 Ctrl+Shift+N 与浏览器隐身窗口冲突）
    let hotkey_mods = if cfg!(target_os = "macos") {
        Modifiers::SUPER | Modifiers::CONTROL
    } else {
        Modifiers::CONTROL | Modifiers::ALT
    };

    tauri::Builder::default()
        // 单实例必须第一个注册（插件要求）：二次启动时唤起已有主窗口后自行退出，
        // 修复 Windows 上多次双击 exe 开出多个前端的问题
        .plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| {
            if let Some(w) = app.get_webview_window("main") {
                bring_main_to_front(&w);
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        // 剪贴板写入（ clipboard_write 工具，Rust 侧 ClipboardExt）
        .plugin(tauri_plugin_clipboard_manager::init())
        // 开机自启动：登录系统时自动拉起 wmessage。macOS 走 LaunchAgent，
        // 不传额外 args（保持纯净启动，不带任何隐藏 flag）
        .plugin(tauri_plugin_autostart::init(
            MacosLauncher::LaunchAgent,
            None,
        ))
        // 系统通知：任务卡截止提醒（due_notify）；macOS 需用户授权（前端启动时请求）
        .plugin(tauri_plugin_notification::init())
        // 检查更新：设置页按钮手动触发（不做启动自动检查/静默更新），
        // 源 = GitHub Releases latest.json；下载与验签由插件完成，签名公钥在 tauri.conf.json；
        // Windows 安装段由插件拉起安装器后 exit(0)，重启是安装器 /R 参数的职责，无需 process 插件
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(move |app, shortcut, event| {
                    if event.state() != ShortcutState::Pressed {
                        return;
                    }
                    let Some(main) = app.get_webview_window("main") else {
                        return;
                    };
                    match shortcut.key {
                        // 唤起/隐藏主窗口（macOS: Cmd+Ctrl+W；Win/Linux: Ctrl+Alt+W）
                        Code::KeyW => {
                            if main.is_visible().unwrap_or(false) {
                                let _ = main.hide();
                            } else {
                                bring_main_to_front(&main);
                            }
                        }
                        // 唤起主窗口 + 快速新建任务（macOS: Cmd+Ctrl+N；Win/Linux: Ctrl+Alt+N）
                        Code::KeyN => {
                            bring_main_to_front(&main);
                            let _ = app.emit("quick-add", ());
                        }
                        // 全局切换深/浅色主题（macOS: Cmd+Ctrl+T；Win/Linux: Ctrl+Alt+T）。
                        // 只发给主窗口，由它写 localStorage，避免多窗口互相触发。
                        Code::KeyT => {
                            let _ = app.emit_to("main", "toggle-theme", ());
                        }
                        _ => {}
                    }
                })
                .build(),
        )
        .setup(move |app| {
            // 整库恢复的启动替换：标记在场即原子换库。必须最先跑——下面任何
            // 一条路径 open_db 都会把生产库建/开起来，恢复窗口就没了
            crate::db::backup::apply_pending_restore(app.handle());

            // 日志两件套尽早就位：全局 panic 钩子（panic 写 ERROR 审计）+
            // log 门面（log::warn! 等标准宏直落 bot.log）。之前的 log 宏调用
            // 被静默丢弃（未初始化语义），最早期路径用 audit_event!
            let log_dir = db::data_dir(app.handle());
            crate::audit::install_panic_hook(log_dir.clone());
            if log::set_boxed_logger(Box::new(crate::audit::AuditLogger::new(log_dir))).is_ok() {
                log::set_max_level(log::LevelFilter::Info);
            }

            // 本地 HTTP API 状态（默认关闭，设置页开关控制）
            app.manage(api_server::ApiState::default());
            // 全局可变状态容器（单一入口）；产物登记表已迁入，其余表逐张迁移
            app.manage(app_state::AppState::default());
            // 程序运行的僵尸行清扫：进程上次被杀时 app_runs 的 running 行没人回写，
            // 状态永远停在 running。启动即扫一遍，把陈旧行标成失败。
            {
                let handle = app.handle().clone();
                tauri::async_runtime::spawn_blocking(move || {
                    apps::sweep_stale_runs(&handle);
                });
            }
            // MCP 宿主（阶段 2）：进程级连接管理器 + 启动时对齐配置
            //（按需启停：**不连**——启用的服务器进「静默待命」，模型真调用时才拉起）
            {
                bot::mcp::manager::shared();
                let handle = app.handle().clone();
                tauri::async_runtime::spawn(async move {
                    bot::mcp::manager::shared()
                        .reload_from_config(&handle)
                        .await;
                });
            }

            // 数据目录定版留痕：db / profile / log / 技能全靠 paths::data_dir 定版，
            // 而它是「按 exe 位置推断」的——app_data / 测试隔离两条分支任一
            // 判错，程序会对着另一个库读写（表现为「任务卡凭空消失」）。
            // 每次启动记下本次真正用的目录：出事后 grep 一行即知该查哪个 wmessage.db，
            // 不用再靠目录结构反推。
            {
                let dir = db::data_dir(app.handle());
                crate::audit_event!(
                    app.handle(),
                    crate::audit::AuditLevel::Info,
                    "app_data_dir",
                    "path" => dir.to_string_lossy().to_string()
                );
            }

            // 运行期文件收口：老版本散在数据目录根的 flag/token 迁进 runtime/flags
            //（幂等 rename；移动成功才记 Info 审计）
            {
                let moved = paths::migrate_legacy_runtime_files(app.handle());
                if !moved.is_empty() {
                    crate::audit_event!(
                        app.handle(),
                        crate::audit::AuditLevel::Info,
                        "runtime_files_migrated",
                        "files" => moved.join(",")
                    );
                }
            }

            // 内置技能物化：缺失/版本变化的内置技能写入 builtin_skills（尽力而为：
            // 失败逐项审计不阻断启动）。须在 rebuild_intent_routes 之前——新物化的
            // 技能当次启动就要进路由
            bot_skills::materialize_at_startup(app.handle());

            // per-onion 配置档物化：把内置的 probe / writereditor / validator 三份
            // yaml 落进数据目录（已有同名不覆盖）。不做这一步，模型按 schema 里
            // 写的配置档名派发只会得到「文件不存在」
            bot_onions::materialize_builtin_configs(app.handle());

            // 动态技能路由：启动时按已安装技能的 frontmatter intents 建路由表；
            // 之后 skills_import / skills_delete 成功会各自重建
            bot_skills::rebuild_intent_routes(app.handle());

            // 定时任务卡调度器：每 30s 扫一次到点任务并自动执行
            bot_scheduler::start_scheduler(app.handle().clone());

            // 执行痕迹采集管道（Agent 透明化设计 §4.2）：mpsc 后台攒批落库
            trace_sink::init(app.handle().clone());

            // 截止通知：每 30s 扫一次活跃任务卡，截止前 1 小时 / 截止时刻发系统通知
            due_notify::start_due_notifier(app.handle().clone());

            // 受管服务日志上限巡检：每 30s 把超 8MB 的输出截到最近的部分
            bot::services::start_output_sweeper(app.handle().clone());

            // 开关持久化：上次退出前 API 开启过，则自动恢复（写 api-enabled.flag）
            {
                let handle = app.handle().clone();
                if api_auth::should_autostart(&handle) {
                    let state = app.state::<api_server::ApiState>();
                    if let Err(e) = api_handlers::commands::api_start(handle, state) {
                        log::warn!(target: "api", "auto-start failed: {e}");
                    }
                }
            }

            // 旧版本明文 key 迁移：bot-config.json 里的 apiKey → 系统凭据存储
            //
            // **整段搬进 blocking 线程**：迁移要读/写钥匙串，重建二进制后签名
            // 变化 → ACL 失效 → 弹授权框；SecKeychain* 同步阻塞，主线程上等
            // 弹窗 = 启动流程停住（白屏/卡启动）。迁移失败只记日志、后续写
            // 路径会重试，所以不等它完成（fire-and-forget），内部顺序仍按
            // 原来串行执行。
            {
                let handle = app.handle().clone();
                tauri::async_runtime::spawn_blocking(move || {
                    // schema 版本先补：写回保留全部既有字段（含明文 key），
                    // 所以必须在下面两个「清明文」迁移之前跑，顺序反了会丢 key
                    if let Err(e) = bot::migrate_bot_config_schema(&handle) {
                        log::warn!(target: "bot::migrate", "config schema migration failed: {e}");
                    }
                    if let Err(e) = bot::migrate_legacy_key(&handle) {
                        log::warn!(target: "bot::migrate", "legacy key migration failed: {e}");
                    }
                    // Tavily/Brave 搜索 key 同样从配置文件明文迁进 keyring
                    if let Err(e) = bot::migrate_search_keys(&handle) {
                        log::warn!(target: "bot::migrate", "search key migration failed: {e}");
                    }
                    // MCP env/headers 明文 → keyring/降级文件（幂等；
                    // 无机密 = 短路）。持 CONFIG_WRITE_LOCK（与其他迁移同款互斥）；
                    // 失败只记日志不中止启动——后续任何配置写路径会重试迁移
                    {
                        let g = crate::bot::config::io::lock_config_write();
                        if let Err(e) =
                            crate::bot::config::io::migrate_mcp_server_secrets_locked(&handle)
                        {
                            log::warn!(target: "bot::migrate", "mcp secret migration failed: {e}");
                        }
                        drop(g);
                    }
                });
            }

            // 内置 MCP 条目补写（当前：Playwright 浏览器操控）：缺失才写，
            // 用户改过的条目原样保留。必须在上面那批迁移之后——明文 env/headers
            // 未迁进凭据存储就写回配置，会被 skip_serializing 剥掉等于丢数据。
            // 条目默认停用，写盘不触发连接。
            //
            // **整段跑在 blocking 线程**：补写前要迁 MCP 机密
            // （写钥匙串）+ 持 CONFIG_WRITE_LOCK 写盘——主线程上等授权弹窗
            // 或等另一条迁移线程释放锁 = 启动即白屏。补写只落配置盘，
            // 不触发连接，下一轮读配置自然看到（MCP 工具按需挂载）。
            {
                let handle = app.handle().clone();
                tauri::async_runtime::spawn_blocking(move || {
                    bot::mcp::builtin::materialize_at_startup(&handle);
                });
            }

            // UI 自动化总开关自检：盘上有 flag 但令牌对不上（老版本写的 `1`、或
            // 别的进程自己建的 flag）→ 留一行审计，别让它无声地当「没开」。
            // 整段跑 blocking 线程：校验要读钥匙串，主线程上等授权弹窗 = 启动即白屏。
            {
                let handle = app.handle().clone();
                tauri::async_runtime::spawn_blocking(move || {
                    crate::ui::audit_flag_state_at_startup(&handle);
                });
            }

            // 记忆 v2：嵌入引擎后台预热；定时记忆整理调度器
            //（bot_scheduler 同模式，10 分钟检查一次配置到点；旧 v1 记忆系统
            //（bot_facts 表）已删除，老库残表无害不清理）
            memory::embed::warmup_async();
            // ort 环境启动自检（后台线程，不占启动时）：失败一次性告警通知 +
            // 审计，成功收掉历史告警——缺 VC++ 运行库的机器上语义记忆静默
            // 失效时，用户至少知道为什么
            {
                let handle = app.handle().clone();
                std::thread::spawn(move || crate::ort_env::startup_selfcheck(&handle));
            }
            // 数据库完整性启动自检（后台线程）：打开失败（迁移/打开错）与
            // quick_check 异常各走一次性服务告警 + 审计，干净收掉历史告警——
            // 库面坏了用户至少知道为什么，而不是等「任务卡凭空消失」
            {
                let handle = app.handle().clone();
                std::thread::spawn(move || crate::db::integrity::startup_selfcheck(&handle));
            }
            // 语义记忆引擎启动自检（后台线程）：加载失败（模型目录缺失/onnx
            // 环境问题）一次性服务告警——降级为关键词模式此前只有一行 stderr，
            // 用户永远不知道记忆检索为什么「变笨了」；成功收掉历史告警
            {
                let handle = app.handle().clone();
                std::thread::spawn(move || memory::embed::startup_selfcheck(&handle));
            }
            memory::consolidate::start_consolidation_scheduler(app.handle().clone());
            // correction 聚类兜底定时器：5 min 一轮；事件驱动（同条 correction
            // 立即路径触发）的空隙补漏，主要服务「崩溃重启漏最后一条」「用户离线
            // 期间攒 N 条」两种场景。幂等同 cluster_correction_lessons_blocking。
            bot::corrections::start_correction_cluster_scheduler(app.handle().clone());

            // 模型元数据：启动后台先落离线种子（表空才落，毫秒级），再同步
            // models.dev 刷新覆盖（网络失败只记审计、用库内缓存，不 panic 不
            // 阻断启动；手动同步走 meta_sync_models_dev 命令）
            {
                let handle = app.handle().clone();
                tauri::async_runtime::spawn(async move {
                    match meta::sync::ensure_seed(&handle).await {
                        // 种子落库成功（断网启动的离线兜底）也要留痕：无声成功
                        // 时事后无法区分「本地有种子」与「这次刚播的种」
                        Ok(Some(stats)) => {
                            audit::write_event(
                                &handle,
                                audit::AuditLevel::Info,
                                "meta_seed_models_dev",
                                &[
                                    ("providers", stats.providers.to_string()),
                                    ("models", stats.models.to_string()),
                                ],
                            );
                        }
                        Ok(None) => {}
                        Err(e) => {
                            audit::write_event(
                                &handle,
                                audit::AuditLevel::Warn,
                                "meta_seed_models_dev",
                                &[("err", e)],
                            );
                        }
                    }
                    if let Err(e) = meta::sync::sync_models_dev(&handle).await {
                        audit::write_event(
                            &handle,
                            audit::AuditLevel::Warn,
                            "meta_sync_models_dev",
                            &[("err", e)],
                        );
                    }
                });
            }

            // 记录账早修：启动即 replay 上轮未提交的 pending journal（此前收编在轮询
            // 线程 60s 后的首跑，不一致要挂满启动后首个 11 分钟）。blocking 线程跑，
            // 守卫获取有界等待不占主线程；守卫互斥保 journal 单写者
            {
                let handle = app.handle().clone();
                tauri::async_runtime::spawn_blocking(move || {
                    migration::replay_pending_at_startup(&handle);
                });
            }
            // 桌面清理：后台轮询线程（每 10 分钟检测到期归档任务并执行规则迁移）
            {
                let handle = app.handle().clone();
                migration::spawn_polling(handle);
            }

            // 清扫残留的 py-runs 临时目录（spawn 失败/崩溃遗留，超 1 小时即删）
            bot_py::sweep_stale_py_runs(app.handle());

            // 清扫上一世遗留的子 agent 僵尸行（running/queued）：进程重启后
            // 没有 runner 会再收尾它们，不清就在子 agent 面板里永远转圈。
            // **必须先于派发器**——派发器会把待补派的 queued 行置回 running，
            // 清扫若在其后跑会把恢复中的行误杀成 failed。DB 开库是同步 IO，
            // 挪进 spawn_blocking 不占主线程；派发器的 spawn 挂在清扫完成后
            //（顺序约束由 chain 保证，不再是「主线程同步跑完才走到下一行」）
            {
                let handle = app.handle().clone();
                let audit_handle = app.handle().clone();
                tauri::async_runtime::spawn(async move {
                    let h = handle.clone();
                    let swept = tauri::async_runtime::spawn_blocking(move || {
                        bot_orchestrator::sweep_zombie_subagents(&h);
                    })
                    .await;
                    if let Err(e) = swept {
                        audit::write_event(
                            &audit_handle,
                            audit::AuditLevel::Warn,
                            "subagent_zombie_sweep_join_fail",
                            &[("err", e.to_string())],
                        );
                    }
                    // 统一副作用队列派发器（系统通知投递等）：清扫完成后再起，
                    // 崩溃遗留的到期行自动补投（at-least-once）
                    bot::effects::spawn_dispatcher(&handle);
                });
            }

            // 工作单元启动清扫：working 行的执行现场随进程消失，一律按中断收；
            // 同一连接顺手把上世遗留的 running trace 收尾成 stopped（不收则
            // 活动页永远「进行中」，围观侧拿 running 判 inflight 会锁死该会话）
            {
                let handle = app.handle().clone();
                let audit_handle = app.handle().clone();
                tauri::async_runtime::spawn(async move {
                    let res = tauri::async_runtime::spawn_blocking(move || {
                        let mut conn = crate::db::open_db(&handle)?;
                        let _g = crate::db::lock_db_write();
                        let work = crate::db::work_items::sweep_all_working(&mut conn)?;
                        let traces = crate::db::trace::sweep_stale_running_traces(&conn)?;
                        Ok(work + traces)
                    })
                    .await;
                    let err = match res {
                        Ok(Ok(_)) => return,
                        Ok(Err(e)) => e,
                        Err(e) => e.to_string(),
                    };
                    audit::write_event(
                        &audit_handle,
                        audit::AuditLevel::Warn,
                        "work_items_sweep_failed",
                        &[("err", err)],
                    );
                });
            }

            // 执行痕迹保留期自动清扫（启动一次 + 每天一次）：设置页公示的
            // 「保留期（天）」原先只有手动按钮会删，公示值与实际行为不符
            db::trace::spawn_retention_sweep(app.handle());
            // 通知 pending 超时回收（72h 转 dismissed，待答豁免）：启动 + 每日
            crate::notifications::spawn_pending_sweep(app.handle());

            // 溢出文件保留期清扫（同节奏）：指针写进模型上下文的路径有时效，
            // 过期不扫会让 data_dir/overflow 无限涨
            overflow::spawn_sweep(app.handle());

            // 启动即预建 AI 产物目录（解析即建，不等首次生成产物才懒建）；
            // 失败只记 WARN 不阻塞启动——生成产物时 gen_dir 还会再试
            if let Err(e) = db::gen_dir(app.handle()) {
                audit::write_event(
                    app.handle(),
                    audit::AuditLevel::Warn,
                    "gen_dir_init_fail",
                    &[("err", e.to_string())],
                );
            }

            // M5 全局快捷键：唤起/隐藏主窗口 + 快速新建任务（键位见 run() 顶部注释）。
            // 容错：快捷键被其他应用占用时只记日志，绝不让 App 启动失败
            let shortcut = app.global_shortcut();
            for (i, key) in [Code::KeyW, Code::KeyN, Code::KeyT].iter().enumerate() {
                if let Err(e) = shortcut.register(Shortcut::new(Some(hotkey_mods), *key)) {
                    log::warn!(
                        target: "shortcut",
                        "注册快捷键 {} 失败（可能被其他应用占用）：{e}",
                        ["W（唤起主窗口）", "N（快速新建）", "T（切换主题）"][i]
                    );
                }
            }

            // 主窗口「关闭」改为隐藏（托盘常驻：菜单与全局快捷键仍能把它唤回来，
            // 直接退出会连后台定时任务一起停掉）。
            // 真正退出：macOS 走 Cmd+Q（见下方 RunEvent::ExitRequested）；
            // Windows 走托盘右键「退出」（见下方托盘菜单）。
            if let Some(main) = app.get_webview_window("main") {
                let main2 = main.clone();
                main.on_window_event(move |event| {
                    if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                        api.prevent_close();
                        let _ = main2.hide();
                    }
                });
            }

            // 系统托盘（三平台；tauri 2
            // tray-icon feature 已三平台支持）：#3 图标，右键菜单「打开主窗口 / 退出」，
            // 左键单击/双击恢复主窗口。Linux 需 libappindicator，缺失时初始化失败 ——
            // 降级为无托盘仅记日志，绝不让 App 启动失败（与快捷键注册容错同策略）。
            {
                use tauri::image::Image;
                use tauri::menu::{MenuBuilder, MenuItemBuilder};
                use tauri::tray::{MouseButton, TrayIconBuilder, TrayIconEvent};

                let build_tray = || -> tauri::Result<()> {
                    let open = MenuItemBuilder::with_id("tray_open", "打开主窗口").build(&*app)?;
                    let chat = MenuItemBuilder::with_id("tray_chat", "打开聊天").build(&*app)?;
                    let quit = MenuItemBuilder::with_id("tray_quit", "退出").build(&*app)?;
                    let menu = MenuBuilder::new(&*app)
                        .items(&[&open, &chat, &quit])
                        .build()?;

                    let icon = Image::from_bytes(include_bytes!("../icons/tray-wm-32.png"))?;

                    TrayIconBuilder::with_id("main-tray")
                        .icon(icon)
                        // template 图：macOS 菜单栏随深浅色自适应
                        .icon_as_template(true)
                        .tooltip("WMessage")
                        .menu(&menu)
                        .show_menu_on_left_click(false)
                        .on_menu_event(|app, event| match event.id().as_ref() {
                            "tray_open" => {
                                if let Some(w) = app.get_webview_window("main") {
                                    bring_main_to_front(&w);
                                }
                            }
                            // 聊天页无载荷：只切视图，ChatPanel 不动当前会话
                            // （事件名沿用 chat-focus-session——带 sessionId 时才切会话）
                            "tray_chat" => {
                                if let Some(w) = app.get_webview_window("main") {
                                    bring_main_to_front(&w);
                                    let _ = app.emit_to(
                                        "main",
                                        "chat-focus-session",
                                        serde_json::json!({}),
                                    );
                                }
                            }
                            "tray_quit" => {
                                app.exit(0);
                            }
                            _ => {}
                        })
                        .on_tray_icon_event(|tray, event| match event {
                            TrayIconEvent::Click {
                                button: MouseButton::Left,
                                ..
                            }
                            | TrayIconEvent::DoubleClick {
                                button: MouseButton::Left,
                                ..
                            } => {
                                if let Some(w) = tray.app_handle().get_webview_window("main") {
                                    bring_main_to_front(&w);
                                }
                            }
                            _ => {}
                        })
                        .build(&*app)?;
                    Ok(())
                };
                if let Err(e) = build_tray() {
                    log::warn!(
                        target: "tray",
                        "系统托盘初始化失败（Linux 可能缺 libappindicator）：{e}"
                    );
                }
            }

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            tags_consolidate_scan,
            tags_consolidate_merge,
            tags_consolidate_rollback,
            tags_consolidate_list_runs,
            bing::bing_daily,
            copy_file_with_title,
            focus_main_window,
            audit::frontend_event_report,
            audit::error_log_read,
            audit::logs_bundle_text,
            bot_skills::bot_preview_text,
            bot_skills::bot_probe_paths,
            bot_skills::bot_open_gen_dir,
            bot_skills::open_file_path,
            bot_skills::pick_files_dialog,
            bot_skills::delete_bound_file,
            crate::db::tasks::bind_files,
            crate::db::tasks::db_load,
            crate::db::tasks::db_upsert,
            crate::db::tasks::db_delete,
            crate::db::tasks::tasks_delete_non_self,
            crate::db::tasks::task_set_column,
            crate::db::tasks::task_patch,
            crate::db::tasks::tasks_export,
            crate::db::tasks::tasks_import,
            crate::db::backup::db_backup,
            crate::db::backup::db_inspect_backup,
            crate::db::backup::db_restore,
            crate::db::backup::bot_history_export,
            crate::db::backup::scheduled_jobs_export,
            crate::db::backup::disk_usage_report,
            crate::db::paths::db_open_data_dir,
            crate::db::people::people_list,
            crate::tag_similar::tag_similar_pairs,
            crate::task_autotag::task_autotag,
            crate::ask_engine::ask_respond,
            crate::apps::commands::apps_list_active,
            crate::apps::commands::apps_run,
            crate::apps::commands::apps_session_action,
            crate::apps::commands::apps_session_cancel,
            crate::apps::commands::apps_session_open_file,
            crate::apps::commands::apps_create,
            crate::apps::commands::apps_archive,
            crate::apps::commands::apps_unarchive,
            crate::apps::commands::apps_publish,
            crate::apps::commands::apps_list_archived,
            crate::apps::commands::apps_delete,
            crate::apps::commands::apps_runs_list,
            crate::apps::commands::apps_versions_list,
            crate::apps::commands::apps_version_restore,
            crate::apps::commands::apps_open_output,
            crate::apps::commands::apps_clear_input,
            crate::apps::commands::apps_import_inputs,
            crate::apps::package::apps_export_package,
            crate::apps::package::apps_inspect_package,
            crate::apps::package::apps_import_package,
            crate::bot::schedule_overview,
            crate::bot::schedule_set_enabled,
            crate::bot::scheduled_job_fire,
            crate::bot::plan_state::bot_plan_state,
            crate::db::schedule_jobs::scheduled_job_create,
            crate::db::work_items::needs_attention_list,
            crate::db::trace::trace_list,
            crate::db::trace::trace_detail,
            crate::db::trace::trace_clear_before,
            crate::db::trace::usage_stats_daily,
            crate::db::trace::usage_stats_by_model,
            crate::db::trace::usage_stats_daily_by_model,
            crate::db::trace::file_rollback,
            crate::db::trace::bot_session_file_changes,
            crate::db::trace::trace_export,
            crate::db::schedule_jobs::scheduled_job_update,
            crate::db::schedule_jobs::scheduled_job_delete,
            crate::ui::ui_get_enabled,
            crate::ui::ui_set_enabled,
            crate::db::schedule_jobs::scheduled_job_history,
            crate::db::schedule_jobs::scheduled_job_finished,
            crate::db::reminders::reminder_create,
            crate::db::reminders::reminder_update,
            crate::db::reminders::reminder_delete,
            crate::db::reminders::reminder_set_enabled,
            crate::db::workspace::workspace_load,
            crate::db::workspace::workspace_upsert,
            crate::db::workspace::workspace_delete,
            crate::db::workspace::workspace_export,
            crate::db::workspace::workspace_import,
            crate::db::bot_history::bot_history_load,
            crate::db::bot_history::bot_history_load_page,
            crate::db::bot_history::bot_history_clear,
            crate::db::bot_sessions::bot_sessions_load,
            crate::db::bot_sessions::bot_session_create,
            crate::db::bot_sessions::bot_session_delete,
            crate::db::bot_sessions::bot_session_rename,
            api_handlers::commands::api_start,
            api_handlers::commands::api_stop,
            api_handlers::commands::api_status,
            api_handlers::commands::api_rotate_token,
            bot_slash::bot_get_enabled,
            bot_slash::bot_set_enabled,
            bot::bot_get_config,
            bot::bot_set_config,
            bot::bot_set_active_model,
            bot::bot_set_perm_mode,
            bot::bot_effective_params,
            bot::stream_log::bot_inflight_list,
            bot::stream_log::bot_stream_replay,
            bot::memory_tuning_get,
            bot::memory_tuning_set,
            bot::instructions::instructions_get,
            bot::instructions::instructions_set,
            bot::mcp::commands::mcp_server_save,
            bot::mcp::commands::mcp_server_delete,
            bot::mcp::commands::mcp_server_toggle,
            bot::mcp::commands::mcp_status,
            bot::mcp::commands::mcp_server_tools,
            bot::mcp::commands::mcp_mounted_tool_names,
            bot::mcp::commands::mcp_secret_backup_status,
            bot::mcp::commands::mcp_secret_backup_delete,
            bot::mcp::commands::mcp_server_secrets_masked,
            bot::mcp::elicit::elicit_respond,
            bot::mcp::oauth::mcp_oauth_login,
            bot::mcp::oauth::mcp_oauth_logout,
            bot::mcp::oauth::mcp_oauth_status,
            memory::consolidate::memory_consolidate_now,
            memory::extract::mem_pending_approve,
            memory::extract::mem_pending_list,
            memory::extract::mem_pending_reject,
            memory::panel::mem_delete,
            memory::panel::mem_export,
            memory::panel::mem_import,
            memory::panel::mem_list,
            memory::panel::mem_stats,
            memory::panel::mem_update,
            bot_chat::bot_chat,
            bot_chat::bot_history_drop,
            bot_chat::bot_history_drop_after,
            bot_chat::bot_history_replace_summary,
            bot_chat::bot_turn_rollback,
            bot_chat::bot_execute_task,
            bot_orchestrator::cancel_subagent,
            bot_orchestrator::list_subagents,
            bot_slash::bot_stop,
            bot_chat::bot_compact,
            bot_slash::bot_confirm_response,
            bot_slash::bot_pending_confirms,
            bot_artifacts::confirm_artifact_batch,
            bot::bot_log_read,
            bot::config::commands::bot_test_connection,
            bot::config::commands::bot_clear_vendor_key,
            bot_py::py_get_enabled,
            bot_py::py_set_enabled,
            env_probe::env_check,
            bot::services::service_get_enabled,
            bot::services::service_set_enabled,
            bot::services::service_get_expose_net_allowed,
            bot::services::service_set_expose_net_allowed,
            bot::services::services_list,
            bot::services::services_stop,
            bot_skills::skills_list,
            bot_skills::skills_import,
            bot_skills::skills_delete,
            bot_skills::skills_set_enabled,
            bot_skills::skills_open_dir,
            bot_onions::onions_list,
            bot_onions::onions_import,
            bot_onions::onions_export,
            bot_py::word_template_list,
            bot_py::word_template_import,
            bot_py::word_template_delete,
            bot_py::word_template_set_default,
            bot_py::word_template_params_get,
            bot_py::word_template_params_update,
            bot_py::word_template_reextract,
            profile::profile_get,
            profile::profile_set_name,
            profile::profile_set_avatar,
            profile::profile_remove_avatar,
            migration::commands::migration_rules_load,
            migration::commands::migration_rules_import,
            migration::commands::migration_rules_template_save,
            migration::commands::migration_log_read,
            migration::commands::migration_run,
            migration::commands::migration_status,
            migration::commands::migration_scan,
            migration::commands::migration_sources_load,
            migration::commands::migration_sources_save,
            migration::commands::migration_sources_add_folder,
            meta::meta_list_providers,
            meta::meta_models_by_provider,
            meta::meta_sync_models_dev,
            notifications::notifications_list,
            notifications::frontend_service_alert,
            notifications::notifications_pending_count,
            bot_desktop::onboarding_probe,
            notifications::notifications_resolve,
            notifications::notifications_clear_done,
        ])
        .build(tauri::generate_context!())
        // 启动期 panic 可接受（进程起不来就退）：Tauri builder 编译失败 = 环境/配置损坏，
        // 此时进程本来就该退出，让 OS 接管并提示用户。无业务热路径，无替代转换面。
        .expect("error while building tauri application")
        .run(|app, event| {
            // 真退出入口：macOS Cmd+Q / Windows 托盘右键「退出」（app.exit(0)）都会走到这里。
            // 主窗口 CloseRequested 被上面 prevent（改成隐藏），这里直接销毁主窗口，
            // 让退出流程正常走完。
            if let tauri::RunEvent::ExitRequested { .. } = event {
                // 先清理资源（API server / 活动 Skill / 在途 Python 子进程），
                // 再销毁主窗口 —— 只 destroy 的话，子进程与服务线程全部变孤儿
                cleanup_on_exit_once(app);
                if let Some(main) = app.get_webview_window("main") {
                    let _ = main.destroy();
                }
            }
            // 兜底：ExitRequested 不是每次都会走到（托盘直接退出、启动期失败、
            // 某些退出路径只发 Exit）——真退出这一刻必须再收一次，否则受管服务 /
            // 在途 Python / MCP 子进程全部变孤儿（宿主管不到，还占着端口）。
            if let tauri::RunEvent::Exit = event {
                cleanup_on_exit_once(app);
            }
        });
}

#[cfg(test)]
mod f2_copy_file_tests {
    /// F2（Phase 6b）：copy_file_with_title 的平台 helper 仍产 String 错误，
    /// 经 From<String> → CommandError::Internal 转换后 code 稳定、message 不丢。
    /// （macOS 分支直写 NSPasteboard，单测不碰真实剪贴板，只覆盖转换层。）
    #[test]
    fn string_error_converts_to_internal_with_message_preserved() {
        let helper: Result<(), String> = Err("打开剪贴板失败".into());
        let err = helper
            .map_err(crate::error::CommandError::from)
            .unwrap_err();
        assert_eq!(err.code(), crate::error::CommandErrorCode::Internal);
        assert!(err.message().contains("打开剪贴板失败"));
    }
}

#[cfg(test)]
mod capability_tests {
    /// opener 路径 scope **必须整体不存在**。
    ///
    /// 收口过程分四步（每步的 commit 见 git log）：scope 一度写成裸 `**`，后收窄
    /// 成 `$APPDATA/** + $HOME/**`（当时主窗 openPath 还用来打开任务绑定文件）；
    /// 任务绑定文件改走 Rust `open_file_path` 后摘除那部分；再摘除 `$HOME/**`
    /// （XSS 后可开 ~/.ssh）；最后一个前端 `openPath()` 调用点（SkillsPanel 打开
    /// 技能目录）因便携模式被拒——技能目录锚定在 exe 旁、不在 $APPDATA 内——也
    /// 改走 Rust 侧 opener（`skills_open_dir`，路径由 skills_dir() 决定）。
    /// 终态：前端不再有任何「开本地路径」的通路，scope 整条移除（只收紧不放松）。
    ///
    /// 本测试锁死 capabilities/default.json 防回退：
    /// - `opener:allow-open-path` 必须不存在（前端开路径一律走 Rust 命令）
    /// - `opener:default` 必须存在（聊天链接 openUrl 依赖）
    /// 若未来确需恢复前端开路径，先在此说明理由并重建窄 scope（禁 $HOME/裸通配）。
    #[test]
    fn opener_path_scope_must_stay_absent() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/capabilities/default.json");
        let text = std::fs::read_to_string(path).expect("capabilities/default.json 必须可读");
        let json: serde_json::Value = serde_json::from_str(&text).expect("必须是合法 JSON");
        let perms = json["permissions"]
            .as_array()
            .expect("permissions 必须是数组");
        // permissions 数组混有两种形态：裸权限名字符串（"opener:default"）与
        // 带 scope 的对象（{identifier, allow}）——分开取标识符再断言
        let idents: Vec<&str> = perms
            .iter()
            .filter_map(|p| p.as_str())
            .chain(
                perms
                    .iter()
                    .filter_map(|p| p.get("identifier").and_then(|v| v.as_str())),
            )
            .collect();

        // 1. allow-open-path 必须不存在（前端开本地路径一律走 Rust 命令）
        assert!(
            !idents.contains(&"opener:allow-open-path"),
            "opener:allow-open-path 必须不存在：前端开路径已全部收口到 Rust 命令\
             （open_file_path / skills_open_dir），恢复 scope 前先说明理由"
        );

        // 2. opener:default 必须存在（聊天链接 openUrl 依赖）
        assert!(
            idents.contains(&"opener:default"),
            "opener:default 必须存在（openUrl 依赖）"
        );
    }
}

#[cfg(test)]
mod tray_tests {
    /// 托盘初始化不得限定 cfg(windows) —— tauri 2 tray-icon 三平台支持，
    /// Linux/macOS 走同一初始化（Linux 缺 libappindicator 时降级记日志，不启动失败）。
    /// 本测试锁死 lib.rs 防回退；编译通过即证明 macOS 平台托盘代码路径有效。
    #[test]
    fn tray_init_is_not_windows_gated() {
        let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/src/lib.rs"))
            .expect("lib.rs 必须可读");
        let pos = text
            .find("TrayIconBuilder::with_id")
            .expect("必须有托盘初始化");
        // 托盘初始化语句前 300 字符内不得有 cfg 平台门
        let before = &text[..pos];
        let tail = &before[before.len().saturating_sub(300)..];
        assert!(
            !tail.contains("#[cfg("),
            "托盘初始化不得被 cfg 平台门限制（P2-31 三平台）: {tail:?}"
        );
        // 初始化失败必须降级记日志（stderr 或 log 门面，不得用 ? 让 setup 失败）
        let after = &text[pos..];
        let scope = &after[..after.len().min(2500)];
        assert!(
            scope.contains("eprintln!") || scope.contains("log::warn!"),
            "托盘初始化失败必须降级记日志，不得中断启动: {scope:?}"
        );
    }
}

#[cfg(test)]
mod version_tests {
    /// 版本号单一真相源 = src-tauri/Cargo.toml（多处手动维护会漂移：
    /// conf 1.0.0 / Cargo 0.1.0 / package.json 0.1.0 / 便携包 1.0.1 就曾不一致）。
    /// tauri.conf.json 不得再写 version（tauri 2 构建期回退 CARGO_PKG_VERSION，
    /// 见 tauri-codegen context.rs）；package.json 由 pnpm prebuild 的
    /// scripts/sync-version.mjs 同步，必须与 Cargo.toml 一致。
    #[test]
    fn version_single_source_is_cargo_toml() {
        let conf_path = concat!(env!("CARGO_MANIFEST_DIR"), "/tauri.conf.json");
        let conf: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(conf_path).expect("tauri.conf.json 必须可读"),
        )
        .expect("必须是合法 JSON");
        assert!(
            conf.get("version").is_none(),
            "tauri.conf.json 不得写 version（单一真相源是 Cargo.toml，构建期自动回退）"
        );
        let pkg_path = concat!(env!("CARGO_MANIFEST_DIR"), "/../package.json");
        let pkg: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(pkg_path).expect("package.json 必须可读"),
        )
        .expect("必须是合法 JSON");
        assert_eq!(
            pkg["version"]
                .as_str()
                .expect("package.json 必须有 version"),
            env!("CARGO_PKG_VERSION"),
            "package.json version 与 Cargo.toml 漂移：跑 pnpm run sync-version 同步"
        );
    }
}

#[cfg(test)]
mod bring_front_tests {
    /// bring_main_to_front 不得阻塞调用线程 —— 80ms 置顶闪烁的等待
    /// 在后台线程，调用方（全局快捷键/托盘事件处理，全跑主线程）立即返回。
    #[test]
    fn bring_main_to_front_does_not_block_caller() {
        let app = tauri::test::mock_app();
        let w = tauri::WebviewWindowBuilder::new(
            app.handle(),
            "main",
            tauri::WebviewUrl::App("index.html".into()),
        )
        .build()
        .expect("mock 窗口应创建成功");
        let start = std::time::Instant::now();
        super::bring_main_to_front(&w);
        let elapsed = start.elapsed();
        assert!(
            elapsed < std::time::Duration::from_millis(80),
            "调用线程被阻塞了 {elapsed:?}（80ms sleep 应在后台线程）"
        );
        // 后台线程收尾（mock 窗口的 set_always_on_top 为 no-op，最多等 80ms+ 宽限）
        std::thread::sleep(std::time::Duration::from_millis(150));
    }
}

#[cfg(test)]
mod exit_cleanup_tests {
    use tauri::Manager;

    /// ExitRequested 清理 —— mock 一个 Running 态 Skill + 真实启动 API server，
    /// cleanup_on_exit 后：API 状态释放且端口关闭、Skill 终止、api-enabled.flag 保留
    ///（退出 ≠ 用户关开关，下次启动应自动恢复）、app_exit_cleanup 审计落行。
    #[test]
    fn cleanup_on_exit_releases_api_and_skill() {
        // 闸门测试锁：EXITING 是进程级全局标志，本用例在退出清理里会置位它、
        // 收尾再复位；并行的闸门用例可能正好读到中间态（拿到本该被拒的许可，
        // 或把本该被拒的申请放行）。持锁到用例结束。
        let _serial = crate::py::runtime::gate_test_lock();
        // 撤锁：本测试做的两类「全局广播」——skill_terminate_all(None) 与
        // stop_all_executions ——现在都按传入 app 取实例；下面 manage 了独立 AppState，
        // 广播只落在本用例自己的表上，不再干扰并行的 state 清理 / StopReader 用例。
        let app = tauri::test::mock_app();
        let handle = app.handle().clone();
        app.manage(crate::api_server::ApiState::default());
        // 注入独立状态容器（停止注册表随 AppState 隔离）
        app.manage(crate::app_state::AppState::default());
        // 真实启动 API server（固定生产端口；MemStore 免 Wry 绑定的 TauriStore，
        // server/线程/端口与 api_start 同为 start_api 真路径）
        {
            let store: std::sync::Arc<dyn crate::api::TaskStore> =
                std::sync::Arc::new(crate::api::MemStore {
                    tasks: std::sync::Mutex::new(Vec::new()),
                    hub: crate::api_server::EventHub::new(),
                });
            let running = crate::api_server::start_api(
                crate::api::API_PORT,
                "test-token".into(),
                store,
                None,
                None,
                None,
            )
            .expect("API 应启动成功");
            let state = app.state::<crate::api_server::ApiState>();
            *crate::db::lock::lock_or_recover(
                &state.0,
                "lib::cleanup_on_exit_releases_api_and_skill::state.0",
            ) = Some(running);
        }
        // mock 一个活动 Skill（Paused：terminate_all 覆盖 Running+Paused；
        // 不用 Running 是避免污染并行测试的 is_skill_active 全局断言）
        crate::bot::test_insert_skill_run(&handle, "p2-24-skill", crate::bot::SkillState::Paused);
        // 模拟「API 开启中退出」：enabled flag 存在（api_start 成功后会写）
        let dir = crate::db::data_dir(&handle);
        std::fs::create_dir_all(&dir).unwrap();
        let flag = crate::api_auth::enabled_flag_path(&handle);
        std::fs::create_dir_all(flag.parent().unwrap()).unwrap();
        std::fs::write(&flag, b"1").unwrap();

        // 退出清理必须置位在途执行实例（含后台 interactive=false）的停止标志
        // 停止表随 AppState，本用例注入独立实例（下面 cleanup_on_exit_with
        // 用的是同一 handle → 同一实例，断言口径不变）
        let exec_guard = crate::bot::StopGuard::new(&handle, false, None);
        // kill fn 注入 spy：全局 kill_all 会误杀并行测试注册的在途子进程，
        // 真杀路径由 bot_py::kill_py_children 单测覆盖
        let kill_called = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let kc = kill_called.clone();
        super::cleanup_on_exit_with(&handle, move || {
            kc.store(true, std::sync::atomic::Ordering::SeqCst);
            0
        });
        assert!(
            kill_called.load(std::sync::atomic::Ordering::SeqCst),
            "退出清理必须调用 Python 子进程清理"
        );
        assert!(
            exec_guard.stopped(),
            "退出清理必须置位在途执行实例的停止标志"
        );
        drop(exec_guard);

        // API 已停：state 清空 + 端口拒绝连接
        {
            let state = app.state::<crate::api_server::ApiState>();
            assert!(
                crate::db::lock::lock_or_recover(
                    &state.0,
                    "lib::cleanup_on_exit_releases_api_and_skill::state.0"
                )
                .is_none(),
                "API 状态应已释放"
            );
        }
        assert!(
            std::net::TcpStream::connect(("127.0.0.1", crate::api::API_PORT)).is_err(),
            "API 端口应已关闭"
        );
        // Skill 已终止
        assert_eq!(
            crate::bot::test_skill_run_state(&handle, "p2-24-skill"),
            Some(crate::bot::SkillState::Terminated),
            "活动 Skill 应被终止"
        );
        // enabled flag 保留：退出路径区别于用户主动 api_stop（下次启动自动恢复）
        assert!(flag.exists(), "退出路径不得清 api-enabled.flag");
        // 审计落行
        let log = std::fs::read_to_string(dir.join("bot.log")).expect("bot.log 应存在");
        assert!(
            log.contains("app_exit_cleanup"),
            "缺 app_exit_cleanup 审计行"
        );

        // 收尾：清掉本测试在数据目录产生的文件与 Skill run，不污染其他测试
        let _ = std::fs::remove_file(&flag);
        crate::bot::test_remove_skill_run(&handle, "p2-24-skill");
        // 复位 EXITING——否则本进程后续任何走生产 run_python() 的
        // 测试都会被「应用正在退出」误拒
        crate::bot::reset_exiting_for_test();
    }
}

#[cfg(test)]
mod dead_command_tests {
    /// 死命令 bind_file / db_merge 已下线——前端零调用
    /// （TodoCard 用的是复数形 bind_files，保留）。源码锁防回退重新注册。
    ///（匹配串用 concat! 拼接：本测试自身就在 lib.rs 里，裸写字面量会自匹配误判）
    #[test]
    fn dead_commands_not_registered() {
        let text =
            std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/src/lib.rs")).unwrap();
        assert!(
            !text.contains(concat!("db::bind", "_file,")),
            "db::bind_file 死命令不得再注册（bind_files 复数形保留）"
        );
        assert!(
            !text.contains(concat!("db::db", "_merge,")),
            "db::db_merge 死命令不得再注册"
        );
        assert!(
            text.contains("crate::db::tasks::bind_files,"),
            "bind_files 复数形必须保留（TodoCard 前端在用）"
        );
        // 命令体本体也已删除（含仅它使用的 load_external）——
        // Sprint D 后 db 改为目录（src/db/mod.rs + 子模块），
        // 检查入口文件就够：bind_files 已迁到 src/db/tasks.rs。
        let db =
            std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/src/db/mod.rs")).unwrap();
        assert!(
            !db.contains(concat!("fn bind", "_file(")),
            "bind_file 命令体应已删除"
        );
        assert!(
            !db.contains(concat!("fn db", "_merge(")),
            "db_merge 命令体应已删除"
        );
        assert!(
            !db.contains(concat!("fn load", "_external(")),
            "load_external 应随 db_merge 一并删除"
        );
    }
}
