//! 启动白名单与状态机：白名单逐臂构造 + 只有活着的状态算占名额。

use super::*;

// ── 白名单与状态 ──

#[test]
fn build_command_rejects_non_allowlisted_launcher() {
    let r = build_command("bash", &[], Path::new("/tmp"));
    assert!(r.is_err(), "白名单外的启动器必须拒绝");
    let msg = r.err().unwrap_or_default();
    assert!(msg.contains("白名单"), "错误文案要点明白名单：{msg}");
}

#[test]
fn build_command_accepts_allowlisted_launcher() {
    let r = build_command("node", &["--version".to_string()], Path::new("/tmp"));
    assert!(r.is_ok(), "白名单内的启动器必须放行");
}

#[test]
fn build_command_allowlist_matches_mcp_source_of_truth() {
    // 与 MCP 侧同一份白名单（单一事实源）：多出来的启动器都该被拒
    for cmd in STDIO_LAUNCH_ALLOWLIST {
        assert!(
            build_command(cmd, &[], Path::new("/tmp")).is_ok(),
            "白名单内的 {cmd} 应放行"
        );
    }
    for cmd in ["bash", "sh", "/bin/sh", "curl", "sh -c"] {
        assert!(
            build_command(cmd, &[], Path::new("/tmp")).is_err(),
            "{cmd} 不在白名单内，必须拒绝"
        );
    }
}

#[test]
fn state_active_only_for_live_states() {
    assert!(ServiceState::Starting.is_active());
    assert!(ServiceState::Running.is_active());
    assert!(ServiceState::Stopping.is_active());
    assert!(!ServiceState::Exited.is_active());
    assert!(!ServiceState::Failed.is_active());
}

// ── 就绪提升（原子 compare-and-set） ──

/// 造一个刚 spawn、还在等就绪判据的条目。
fn starting_entry() -> ServiceEntry {
    Arc::new(Mutex::new(ManagedService::new(
        "svc_promote".to_string(),
        String::new(),
        "python3".to_string(),
        Vec::new(),
        std::env::temp_dir(),
        4242,
        4242,
        PathBuf::new(),
        PathBuf::new(),
        None,
    )))
}

#[test]
fn promote_running_lifts_starting_to_running_and_freezes_the_snapshot() {
    let entry = starting_entry();
    assert!(promote_running(&entry, "READY on http://127.0.0.1:5173"));
    let g = entry.lock().unwrap_or_else(|e| e.into_inner());
    assert_eq!(g.state, ServiceState::Running);
    assert_eq!(
        g.ready_snapshot.as_deref(),
        Some("READY on http://127.0.0.1:5173"),
        "就绪瞬间的 stdout 尾部要固化下来"
    );
}

#[test]
fn promote_running_refuses_when_watcher_already_marked_terminal() {
    // watcher 在就绪判定之后把进程记成了终态：提升必须拒绝，且不许碰终态字段——
    // 覆盖回 Running 之后没有任何写点能再纠正它。
    let entry = starting_entry();
    {
        let mut g = entry.lock().unwrap_or_else(|e| e.into_inner());
        g.state = ServiceState::Exited;
        g.exit_code = Some(0);
        g.exited_at_ms = Some(123);
    }
    assert!(
        !promote_running(&entry, "READY"),
        "终态不得被覆盖回 Running"
    );
    let g = entry.lock().unwrap_or_else(|e| e.into_inner());
    assert_eq!(g.state, ServiceState::Exited);
    assert_eq!(g.exit_code, Some(0), "退出码是 watcher 记下的，不许动");
    assert_eq!(g.exited_at_ms, Some(123));
    assert!(g.ready_snapshot.is_none(), "没提升成就没有就绪快照");
    assert!(!g.state.is_active(), "死进程不得再占并发名额");
}

#[test]
fn promote_running_refuses_while_a_stop_is_in_flight() {
    let entry = starting_entry();
    entry.lock().unwrap_or_else(|e| e.into_inner()).state = ServiceState::Stopping;
    assert!(
        !promote_running(&entry, "READY"),
        "停止流程进行中不得被说成 Running"
    );
    assert_eq!(
        entry.lock().unwrap_or_else(|e| e.into_inner()).state,
        ServiceState::Stopping
    );
}
