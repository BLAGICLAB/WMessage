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
