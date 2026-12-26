//! 语音操控的功能开关（设置页「语音操控」分区）。
//!
//! 形态：标志文件（`vc-enabled.flag`，0600），与 py / services / api 等默认关
//! 模块同款——**flag 缺失 = 关**。与 ui 总开关的区别：那道闸管「机器人能否
//! 动手」（flag + 凭据存储令牌双因子），这道只管功能入口（胶囊显隐与按住
//! 说话热键），不构成执行闸，所以不需要令牌化；真正的执行前置（ui_enabled）
//! 与动作闸都在工具层，不受本开关影响。
//!
//! 开关变更留审计并同步桌面浮窗（胶囊即时退出 / 出现）；关闭会取消进行中的
//! 录音与会话收口。

use tauri::AppHandle;

use crate::error::{CommandError, CommandResult};

fn vc_flag_path<R: tauri::Runtime>(app: &AppHandle<R>) -> std::path::PathBuf {
    crate::paths::flags_dir(app).join("vc-enabled.flag")
}

pub(crate) fn vc_enabled_with<R: tauri::Runtime>(app: &AppHandle<R>) -> bool {
    vc_flag_path(app).exists()
}

/// 语音操控是否开启（胶囊显隐与未来热键入口的总闸）
pub async fn vc_enabled<R: tauri::Runtime>(app: &AppHandle<R>) -> bool {
    let app = app.clone();
    match tauri::async_runtime::spawn_blocking(move || vc_enabled_with(&app)).await {
        Ok(v) => v,
        Err(e) => {
            log::warn!(target: "vc::flag", "读语音操控开关失败，按未开启处理：{e}");
            false
        }
    }
}

/// 开 / 关语音操控。写 flag 复用 ui 的 0600 写入器；变更留审计并同步桌面
/// 浮窗（胶囊即时退出 / 出现，不等下一次查询）。
pub(crate) fn vc_set_enabled_with<R: tauri::Runtime>(
    app: &AppHandle<R>,
    enabled: bool,
) -> CommandResult<bool> {
    // 与设置页改热键共用串行闸：注册/注销与开关切换不得交错
    let _hotkey_guard = crate::voice::hotkey::op_lock();
    let dir = crate::paths::flags_dir(app);
    std::fs::create_dir_all(&dir).map_err(|e| CommandError::IoError(e.to_string()))?;
    let path = vc_flag_path(app);
    let before = vc_enabled_with(app);
    if enabled {
        // 先注册按住说话热键成功再写 flag：注册失败时开关保持关闭，
        // 避免「已开启但按键不可用」的半截状态
        if !before {
            crate::voice::hotkey::ensure_registered_locked(app)?;
        }
        if let Err(e) = crate::ui::write_flag_file(&path, b"1") {
            if !before {
                crate::voice::hotkey::unregister_current_locked(app);
            }
            return Err(CommandError::IoError(format!("写语音操控开关失败：{e}")));
        }
    } else {
        // 只吞 NotFound；权限 / 占用等失败必须上抛——否则盘上残留 flag，
        // vc_get_enabled 仍返回 true，与刚返回的「已禁用」自相矛盾
        match std::fs::remove_file(&path) {
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => {
                return Err(CommandError::IoError(format!(
                    "删除语音操控开关标志文件失败：{e}"
                )))
            }
        }
        // 关闭时取消进行中的录音/收口：热键已注销后松开事件不会再来，
        // 不主动收掉会让麦克风采集线程与电平线程一直残留
        crate::voice::cancel_active(app);
        // flag 已删：注销按住说话热键（失败只记日志，保证关闭后不残留）
        crate::voice::hotkey::unregister_current_locked(app);
        // 关闭时停掉正在跑的语音回合（不动 pending：关闭后新回合进不来，
        // 在这里把旧请求一起清掉，避免重新开启后被陈旧停止标记误伤）
        for sid in crate::voice::active_voice_sessions() {
            if let Err(e) = crate::bot::bot_stop(app.clone(), Some(sid.clone())) {
                log::warn!(target: "vc::flag", "关闭语音操控时停止会话回合失败：{sid} / {e}");
            }
            crate::bot::clear_pending_stop(app, &sid);
        }
        if let Some(sid) = crate::voice::tracked_turn_session() {
            if let Err(e) = crate::bot::bot_stop(app.clone(), Some(sid.clone())) {
                log::warn!(target: "vc::flag", "关闭语音操控时停止在途语音回合失败：{sid} / {e}");
            }
            crate::bot::clear_pending_stop(app, &sid);
        }
        // 关闭时清掉在途语音回合登记，避免重新开启后热键被旧状态占住
        crate::voice::clear_tracked_turn(app);
    }
    let after = vc_enabled_with(app);
    if before != after {
        crate::audit::write_event(
            app,
            crate::audit::AuditLevel::Info,
            "vc.enable_toggle",
            &[
                ("enabled", after.to_string()),
                ("user", crate::ui::os_user()),
            ],
        );
        // 桌面浮窗胶囊随开关即时出现 / 退出
        crate::voice::pill::sync(app);
    }
    Ok(after)
}

#[tauri::command]
pub async fn vc_get_enabled<R: tauri::Runtime>(app: AppHandle<R>) -> bool {
    vc_enabled(&app).await
}

#[tauri::command]
pub async fn vc_set_enabled<R: tauri::Runtime>(
    app: AppHandle<R>,
    enabled: bool,
) -> CommandResult<bool> {
    tauri::async_runtime::spawn_blocking(move || vc_set_enabled_with(&app, enabled))
        .await
        .map_err(|e| CommandError::IoError(format!("语音操控开关执行失败：{e}")))?
}

#[cfg(test)]
mod tests {
    use super::*;

    /// flag 路径与 ui flag 同目录（进程内共享）——动 flag 的测试串着跑
    static VC_FLAG_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    /// 默认关；开了之后 get=true；关掉删干净（不留半截状态）
    #[test]
    fn vc_toggle_round_trips() {
        let _g = VC_FLAG_TEST_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        let _tracker = crate::voice::tracker_test_lock();
        let app = tauri::test::mock_app();
        let handle = app.handle().clone();
        // 回到「关」：盘上可能残留别的测试留下的 flag
        let _ = std::fs::remove_file(vc_flag_path(&handle));

        assert!(!vc_enabled_with(&handle), "默认关闭");
        let on = vc_set_enabled_with(&handle, true).expect("开启语音操控");
        assert!(on);
        assert!(vc_enabled_with(&handle), "开启后判据成立");
        let off = vc_set_enabled_with(&handle, false).expect("关闭语音操控");
        assert!(!off);
        assert!(!vc_flag_path(&handle).exists(), "关闭必须删掉 flag");
        assert!(!vc_enabled_with(&handle), "关闭后判据不成立");
    }

    /// 重复写同值不算变更（不发审计不广播）；开关变更必须留审计事件
    #[test]
    fn vc_toggle_change_leaves_audit_only_on_flip() {
        fn bot_log(app: &tauri::AppHandle<tauri::test::MockRuntime>) -> String {
            std::fs::read_to_string(crate::db::data_dir(app).join("bot.log")).unwrap_or_default()
        }
        let _g = VC_FLAG_TEST_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        let _tracker = crate::voice::tracker_test_lock();
        let app = tauri::test::mock_app();
        let handle = app.handle().clone();
        let _ = std::fs::remove_file(vc_flag_path(&handle));

        let before = bot_log(&handle).matches("vc.enable_toggle").count();
        // 写同值（关 → 关）：不算变更，不留痕
        let _ = vc_set_enabled_with(&handle, false).expect("重复关闭");
        assert_eq!(
            bot_log(&handle).matches("vc.enable_toggle").count(),
            before,
            "同值重复写不算变更"
        );
        // 真 flips 各留一条
        let _ = vc_set_enabled_with(&handle, true).expect("开启");
        let after_on = bot_log(&handle).matches("vc.enable_toggle").count();
        assert_eq!(after_on, before + 1, "开启必须留一条审计");
        let _ = vc_set_enabled_with(&handle, false).expect("关闭");
        assert_eq!(
            bot_log(&handle).matches("vc.enable_toggle").count(),
            after_on + 1,
            "关闭必须留一条审计"
        );
        // flag 内容必须是「1」（0600 写入器写的就是传入字节）
        let _ = vc_set_enabled_with(&handle, true).expect("再开");
        let flag = std::fs::read_to_string(vc_flag_path(&handle)).expect("flag 必须落盘");
        assert_eq!(flag, "1");
        let _ = vc_set_enabled_with(&handle, false).expect("复原关闭");
    }

    /// 接线守卫：开关命令必须注册进 invoke_handler
    #[test]
    fn vc_flag_commands_are_registered() {
        let src = include_str!("../startup/commands.rs");
        assert!(
            src.contains("crate::vc::config::vc_get_enabled"),
            "vc_get_enabled 必须注册进 invoke_handler"
        );
        assert!(
            src.contains("crate::vc::config::vc_set_enabled"),
            "vc_set_enabled 必须注册进 invoke_handler"
        );
    }

    /// 关闭开关时必须取消进行中的录音（停流/停电平/清占位），不能留给进程退出
    #[test]
    fn disabling_vc_cancels_active_recording() {
        let _g = VC_FLAG_TEST_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        let _tracker = crate::voice::tracker_test_lock();
        let app = tauri::test::mock_app();
        let handle = app.handle().clone();
        let _ = std::fs::remove_file(vc_flag_path(&handle));
        crate::voice::clear_tracked_turn(&handle);
        let _ = vc_set_enabled_with(&handle, true).expect("开启语音操控");
        crate::voice::install_active_for_test();
        assert!(crate::voice::active_for_test(), "测试前置：录音占位应存在");
        let off = vc_set_enabled_with(&handle, false).expect("关闭语音操控");
        assert!(!off);
        assert!(
            !crate::voice::active_for_test(),
            "关闭开关必须取消进行中的录音会话"
        );
    }

    /// 接线守卫：开关变更必须同步桌面浮窗（胶囊即时退出 / 出现）并留审计
    #[test]
    fn vc_set_must_sync_pill_and_audit() {
        let src = include_str!("config.rs");
        let body = src
            .split("pub(crate) fn vc_set_enabled_with")
            .nth(1)
            .and_then(|s| s.split("\n}\n").next())
            .expect("vc_set_enabled_with 必须存在");
        assert!(
            body.contains("pill::sync"),
            "开关变更必须同步语音胶囊浮窗（即时退出 / 出现）"
        );
        assert!(body.contains("vc.enable_toggle"), "开关变更必须留审计");
    }
}
