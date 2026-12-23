//! 槽位判据的单测（从 manager.rs 内联模块搬出：文件行数上限 1500）。
//!
//! 覆盖：Connecting 停滞判定（40s 窗）、工具代数必须随槽位变更前进。

use super::*;

/// Connecting 停滞判定：超窗（40s）判停滞——那是在途 future 已被 drop
/// （模型循环中止），槽位不会自己落定，读侧要按 Down 处理让发现路径重来。
/// 窗内不算；非 Connecting 槽位一律不算。
///
/// 这个判定目前零测试覆盖：40s 这个魔法数与边界比较一旦被改坏
/// （比如写成 `>=` 或改成 4000），没有任何用例会红。
/// 槽位变更必须 bump 工具代数：mount 侧的动态段缓存以代数为失效依据，
/// 漏 bump = 模型看到的工具清单漂移（缓存永不重建）。disconnect 是最轻的
/// 可观测变更面（幂等 no-op 也会走清扫收尾）。
#[tokio::test]
async fn disconnect_bumps_tools_generation() {
    let _g = SHARED_MCP_TEST_LOCK.lock().await;
    let before = shared().tools_generation();
    shared().disconnect("no-such-server").await;
    assert!(
        shared().tools_generation() > before,
        "disconnect 后代数必须前进（缓存失效依据）"
    );
}

#[test]
fn connecting_slot_is_stale_only_after_the_window() {
    let now = crate::db::now_ms();
    assert!(
        !slot_connecting_stale(&Slot::Connecting { since_ms: now }),
        "刚进入 Connecting 不算停滞"
    );
    assert!(
        slot_connecting_stale(&Slot::Connecting {
            since_ms: now - CONNECTING_STALE_MS - 1,
        }),
        "超窗必须判停滞（自愈判据）"
    );
    assert!(
        !slot_connecting_stale(&Slot::Down { error: "x".into() }),
        "非 Connecting 槽位一律不算停滞"
    );
}

/// 配置对齐与工具发现写槽都必须 bump 代数：apply_config 用盘上快照建 Idle
/// 或摘槽、discover_tools 新写入 Idle/Down，都不经过 ensure_connected /
/// disconnect / call_tool——漏 bump 会让 mount 动态段缓存永远停在上代，
/// 模型看不到刚发现的工具（直到下次无关调用）。这里用必失败的 python3
/// 子进程走真实发现路径（不碰钥匙串/网络）。
#[tokio::test]
async fn apply_config_and_discovery_bump_tools_generation() {
    let cfg = McpServerConfig {
        id: "bump-disc".into(),
        name: "bump-disc".into(),
        transport: "stdio".into(),
        command: Some("python3".into()),
        args: vec!["-c".into(), "import sys; sys.exit(2)".into()],
        enabled: true,
        ..Default::default()
    };
    let mgr = McpManager::default();
    let cache = crate::bot::mcp::tool_cache::ToolCache::default();
    let before_cfg = mgr.tools_generation();
    mgr.apply_config(std::slice::from_ref(&cfg), &cache).await;
    let after_cfg = mgr.tools_generation();
    assert!(
        after_cfg > before_cfg,
        "apply_config 写槽必须 bump 工具代数（模型清单缓存失效依据）"
    );
    let app = tauri::test::mock_app();
    mgr.discover_tools_for(app.handle(), &cfg.id).await;
    assert!(
        mgr.tools_generation() > after_cfg,
        "发现成功/失败写槽必须 bump 工具代数（新工具要当轮进模型清单）"
    );
    assert_eq!(mgr.status_of(&cfg.id).state, "down", "故意退出应判发现失败");
}

/// 发现失败后的冷却：冷却期内本轮不再把该服务器列入发现目标（不反复重连），
/// 用户显式动作（改配置 / 点「工具」清冷却 / 开关）解除后恢复发现。
#[tokio::test]
async fn discovery_cooldown_blocks_retry_and_explicit_actions_clear_it() {
    let cfg = McpServerConfig {
        id: "cool".into(),
        name: "cool".into(),
        transport: "stdio".into(),
        command: Some("python3".into()),
        enabled: true,
        ..Default::default()
    };
    let mgr = McpManager::default();
    let cache = crate::bot::mcp::tool_cache::ToolCache::default();
    mgr.apply_config(std::slice::from_ref(&cfg), &cache).await;
    assert_eq!(mgr.status_of("cool").state, "pending");
    assert_eq!(
        mgr.servers_needing_discovery().len(),
        1,
        "待发现的启用服务器默认进入发现目标"
    );

    let now = crate::db::now_ms();
    let set_cooling = |until: i64| {
        mgr.discovery_retry_at
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert("cool".into(), until);
    };
    set_cooling(now + DISCOVERY_RETRY_COOLDOWN_MS);
    assert!(mgr.discovery_cooling("cool"), "冷却窗口内必须视为冷却");
    assert!(
        mgr.servers_needing_discovery().is_empty(),
        "冷却期内不再发起发现（不反复重连）"
    );

    // 改配置（含开关）→ 清冷却
    mgr.apply_config(std::slice::from_ref(&cfg), &cache).await;
    assert!(!mgr.discovery_cooling("cool"), "配置重载应解除冷却");
    assert_eq!(mgr.servers_needing_discovery().len(), 1);

    // 点「工具」显式清冷却
    set_cooling(now + DISCOVERY_RETRY_COOLDOWN_MS);
    mgr.clear_discovery_cooldown("cool");
    assert!(!mgr.discovery_cooling("cool"), "显式清冷却必须生效");

    // 冷却到点后自然放行
    set_cooling(now - 1);
    assert!(!mgr.discovery_cooling("cool"), "过期冷却不得继续拦发现");
    assert_eq!(mgr.servers_needing_discovery().len(), 1);

    // 断连同样是显式动作：一并清冷却
    set_cooling(now + DISCOVERY_RETRY_COOLDOWN_MS);
    mgr.disconnect("cool").await;
    assert!(!mgr.discovery_cooling("cool"), "disconnect 应解除冷却");
}
