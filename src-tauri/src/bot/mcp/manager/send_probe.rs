//! 编译探针：McpManager 进 tauri 托管状态 + spawn 的 future 必须 Send/Sync。
//! rmcp 类型若失去 Send/Sync（升级换版常见回归），在这里响亮失败。
use super::*;

#[test]
fn manager_and_service_are_send_sync() {
    fn assert_send<T: Send>() {}
    fn assert_sync<T: Sync>() {}
    assert_send::<McpManager>();
    assert_sync::<McpManager>();
    type S = RunningService<RoleClient, Box<dyn DynService<RoleClient>>>;
    assert_send::<S>();
    assert_sync::<S>();
}

/// 白名单与共享构造的一致性：直接调用生产构造 `procs::build_whitelisted_command`，
/// 遍历表内每项断言可构造且程序名等于命令本身；白名单外命令必须被拒绝且文案与
/// 保存校验同口径。新增白名单项漏改构造臂、或白名单外命令被误放行都会在这里
/// 变红（Mimosa 闸要求逐臂字面量构造，不得改成变量传进程名）。
#[test]
fn stdio_allowlist_and_spawn_match_stay_in_sync() {
    use crate::bot::mcp::config::STDIO_LAUNCH_ALLOWLIST;

    for cmd in STDIO_LAUNCH_ALLOWLIST {
        let built = crate::bot::procs::build_whitelisted_command(cmd)
            .unwrap_or_else(|e| panic!("白名单项「{cmd}」构造失败：{e}"));
        assert_eq!(
            built.get_program(),
            std::ffi::OsStr::new(cmd),
            "构造出的程序名必须等于白名单项本身"
        );
    }
    for cmd in ["bash", "sh", "/bin/sh", "curl", "sh -c", ""] {
        let err =
            crate::bot::procs::build_whitelisted_command(cmd).expect_err("白名单外命令必须被拒绝");
        let expected = format!(
            "命令「{cmd}」不在启动器白名单内（允许：{}）",
            STDIO_LAUNCH_ALLOWLIST.join(" / ")
        );
        assert_eq!(err, expected, "拒绝文案必须与保存校验口径一致");
    }
}
