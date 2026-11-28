//! 槽位缺失时不得插回 Down 残影（V257 的防线）。
//!
//! 场景：用户禁用/删除服务器 → apply_config 摘掉槽位 → 在途调用随后
//! TransportClosed 失败走到 mark_down。若此时插回 Down，面板会对**已禁用**
//! 的服务器显示 "down"——与 discover 侧 Idle 复活同族的误导态。
use super::*;

/// 槽位不存在时 mark_down 不得造出 Down 槽（已禁用/已删服务器保持摘除）。
#[test]
fn mark_down_does_not_resurrect_slot_for_disabled_server() {
    let mgr = shared();
    let id = "smoke-v257-absent";
    // 前置：确保没有这个槽位（别的用例可能留过）
    mgr.slots().remove(id);

    mgr.mark_down(id, 0, "TransportClosed".to_string());

    assert!(
        !mgr.slots().contains_key(id),
        "槽位已不存在时不得插回 Down 残影（已禁用服务器会显示成 down）"
    );
}

/// 已有槽位照常落 Down（守卫不能把正常失败路径也掐掉）。
#[test]
fn mark_down_still_marks_existing_slot() {
    let mgr = shared();
    let id = "smoke-v257-present";
    mgr.slots().insert(
        id.to_string(),
        Slot::Idle {
            name: "静默待命".to_string(),
            tools: Vec::new(),
            discovered: true,
        },
    );

    mgr.mark_down(id, 42, "boom".to_string());

    assert!(
        matches!(mgr.slots().get(id), Some(Slot::Down { .. })),
        "已有槽位应照常落 Down"
    );
    mgr.slots().remove(id);
}
