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
mod startup;
pub mod tag_similar;
pub mod task_autotag;
pub mod task_out;
pub mod tool_guard;
pub mod trace_sink;
mod ui;
pub mod vc;
pub mod voice;
use tauri::{Emitter, Manager};
use tauri_plugin_autostart::MacosLauncher;
use tauri_plugin_global_shortcut::{Code, ShortcutState};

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
    for row in rows {
        crate::api::broadcast_task_change(app, "updated", row);
    }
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
                    // 语音操控 PTT（按住说话）：按下开始录音，松开收口转写——
                    // 与 W/N/T 的「只响应按下」不同，两侧都要接。
                    if shortcut.key == Code::KeyV {
                        let app = app.clone();
                        let pressed = event.state() == ShortcutState::Pressed;
                        tauri::async_runtime::spawn(async move {
                            let r = if pressed {
                                crate::voice::vc_press(app.clone()).await
                            } else {
                                crate::voice::vc_release(app.clone()).await
                            };
                            if let Err(e) = r {
                                log::warn!(target: "voice", "PTT 热键处理失败：{e}");
                            }
                        });
                        return;
                    }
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
            startup::init(app);
            Ok(())
        })
        .invoke_handler(startup::invoke_handler())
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
        let text = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/src/startup/services.rs"
        ))
        .expect("startup/services.rs 必须可读");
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

    /// 关窗走隐藏而不是退出（进程常驻）；托盘左键/双击与「打开主窗口」菜单
    /// 都把主窗口带回前台（窗口不重建 → 前端当前视图保持不变）。
    #[test]
    fn close_hides_to_tray_and_tray_restores_main_window() {
        let text = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/src/startup/services.rs"
        ))
        .expect("startup/services.rs 必须可读");
        // 按字符取窗口（注释含中文，按字节切片会落在 UTF-8 字符中间 panic）
        let scope_after =
            |pos: usize, n: usize| -> String { text[pos..].chars().take(n).collect() };
        let close_pos = text
            .find("WindowEvent::CloseRequested")
            .expect("主窗口关闭事件必须被接管");
        let close_scope = scope_after(close_pos, 400);
        assert!(
            close_scope.contains("api.prevent_close()"),
            "关闭主窗口不得真的销毁窗口（须 prevent_close）: {close_scope:?}"
        );
        assert!(
            close_scope.contains(".hide()"),
            "关闭主窗口必须改为隐藏（转托盘常驻）: {close_scope:?}"
        );
        let click_pos = text
            .find("TrayIconEvent::Click")
            .expect("托盘左键单击必须接唤回");
        let click_scope = scope_after(click_pos, 900);
        assert!(
            click_scope.contains("bring_main_to_front"),
            "托盘单击/双击必须把主窗口带回前台: {click_scope:?}"
        );
        for id in ["tray_open", "tray_chat"] {
            let pos = text
                .find(&format!("\"{id}\" =>"))
                .unwrap_or_else(|| panic!("缺少托盘菜单分支 {id}"));
            let scope = scope_after(pos, 400);
            assert!(
                scope.contains("bring_main_to_front"),
                "托盘菜单 {id} 必须唤回主窗口: {scope:?}"
            );
        }
        let chat_pos = text.find("\"tray_chat\" =>").expect("缺少 tray_chat 分支");
        let chat_scope = scope_after(chat_pos, 500);
        assert!(
            chat_scope.contains("chat-focus-session"),
            "托盘「打开聊天」必须广播 chat-focus-session: {chat_scope:?}"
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
    ///（命令注册清单在 startup/commands.rs，检查该文件）
    #[test]
    fn dead_commands_not_registered() {
        let text = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/src/startup/commands.rs"
        ))
        .unwrap();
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
