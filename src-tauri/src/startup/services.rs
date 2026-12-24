//! 启动同步初始化：整库恢复、日志、全局状态、物化、调度器与 UI 装配。
//!
//! 由 `lib.rs::run()` 的 setup 块拆出；阶段函数由 `startup::init` 按原顺序调用。

use tauri::{Emitter, Manager};
use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Modifiers, Shortcut};

use crate::{
    api_auth, api_handlers, api_server, app_state, bot, bot_onions, bot_scheduler, bot_skills,
    bring_main_to_front, db, due_notify, paths, trace_sink,
};

/// 同步初始化（一）：整库恢复替换 → panic 钩子 + logger → 全局状态容器。
pub(super) fn init_base(app: &tauri::App) {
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
}

/// 同步初始化（二）：目录审计、运行时文件迁移、内置技能/配置物化、
/// 路由重建、调度器/痕迹/通知/巡检启动与 API 自动恢复。
pub(super) fn init_services(app: &tauri::App) {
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
}

/// 全局快捷键修饰键：macOS 用 Cmd+Ctrl（避开 Cmd+Shift+N 与 Finder 新建文件夹冲突），
/// Windows/Linux 用 Ctrl+Alt（避开 Ctrl+Shift+N 与浏览器隐身窗口冲突）。
/// 主窗口固定键与按住说话热键校验共用这一份平台口径。
fn app_hotkey_mods() -> Modifiers {
    if cfg!(target_os = "macos") {
        Modifiers::SUPER | Modifiers::CONTROL
    } else {
        Modifiers::CONTROL | Modifiers::ALT
    }
}

const APP_HOTKEY_CODES: [Code; 3] = [Code::KeyW, Code::KeyN, Code::KeyT];

/// 主窗口固定全局快捷键（W/N/T）的构造入口
pub(crate) fn app_shortcut(code: Code) -> Shortcut {
    Shortcut::new(Some(app_hotkey_mods()), code)
}

/// 该快捷键是否与主窗口固定热键（W/N/T）同值：注册与热键校验共用同一张表
pub(crate) fn is_reserved_app_shortcut(sc: &Shortcut) -> bool {
    APP_HOTKEY_CODES
        .iter()
        .any(|code| sc.matches(app_hotkey_mods(), *code))
}

/// 同步初始化（三）：全局快捷键注册、主窗口关闭隐藏、系统托盘。
pub(super) fn init_ui(app: &tauri::App) {
    // 语音操控已开启时把桌面胶囊浮窗建起来（关闭时无操作；开关变更由
    // vc_set_enabled 触发的 pill::sync 负责）
    crate::voice::pill::sync(app.handle());

    // M5 全局快捷键：唤起/隐藏主窗口 + 快速新建任务 + 切换主题（键位见 run() 顶部注释）。
    // 容错：快捷键被其他应用占用时只记日志，绝不让 App 启动失败
    let shortcut = app.global_shortcut();
    for (key, label) in [
        (Code::KeyW, "W（唤起主窗口）"),
        (Code::KeyN, "N（快速新建）"),
        (Code::KeyT, "T（切换主题）"),
    ] {
        if let Err(e) = shortcut.register(app_shortcut(key)) {
            log::warn!(
                target: "shortcut",
                "注册快捷键 {label} 失败（可能被其他应用占用）：{e}"
            );
        }
    }

    // 按住说话热键：独立配置、仅功能开启时注册（失败记日志不阻塞启动）
    crate::voice::hotkey::init(app.handle());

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

            let icon = Image::from_bytes(include_bytes!("../../icons/tray-wm-32.png"))?;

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
                            let _ =
                                app.emit_to("main", "chat-focus-session", serde_json::json!({}));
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
}
