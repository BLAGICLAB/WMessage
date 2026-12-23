//! 启动后台任务：清扫、迁移链、自检、元数据同步、journal replay 与派发器。
//!
//! 由 `lib.rs::run()` 的 setup 块拆出；阶段函数由 `startup::init` 按原顺序调用。
//! 每块保留原有 `spawn_blocking` / `spawn` / `std::thread::spawn` 捕获与顺序约束。

use crate::{apps, audit, bot, bot_orchestrator, bot_py, db, memory, meta, migration, overflow};

/// 后台任务（一）：程序运行僵尸行清扫、MCP 宿主初始化与配置重载。
pub(super) fn spawn_early(app: &tauri::App) {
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
    // 进程级 app 先登记：HTTP MCP 客户端的 OAuth Bearer 挂载与 elicitation
    // 桥接都靠它，任何发现/登录路径都可能早于首次工具调用。
    {
        bot::mcp::elicit::set_app(app.handle().clone());
        bot::mcp::manager::shared();
        let handle = app.handle().clone();
        tauri::async_runtime::spawn(async move {
            bot::mcp::manager::shared()
                .reload_from_config(&handle)
                .await;
        });
    }
}

/// 后台任务（二）：legacy key 迁移链、内置 MCP 补写、UI flag 审计、记忆预热与三项自检、
/// 整理/聚类调度、meta 种子同步、journal replay、迁移轮询、各类清扫与副作用派发器。
pub(super) fn spawn_background(app: &tauri::App) {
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
                if let Err(e) = crate::bot::config::io::migrate_mcp_server_secrets_locked(&handle) {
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
}
