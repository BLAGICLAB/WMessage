use super::*;

static TEST_LOCK: Mutex<()> = Mutex::new(());

fn sc(mods: Modifiers, key: Code) -> Shortcut {
    Shortcut::new(Some(mods), key)
}

/// 平台默认与旧三键的规范字符串、展示文案、预设列表
#[test]
fn platform_defaults_and_presets_match_design() {
    let mac_default = default_for(Platform::Macos);
    assert_eq!(mac_default.into_string(), "control+KeyV");
    assert_eq!(display_for(Platform::Macos, &mac_default), "⌃V");
    let mac_legacy = legacy_for(Platform::Macos);
    assert_eq!(mac_legacy.into_string(), "control+super+KeyV");
    assert_eq!(display_for(Platform::Macos, &mac_legacy), "⌃⌘V");
    let mac_presets = presets_for(Platform::Macos);
    assert_eq!(
        mac_presets
            .iter()
            .map(|p| p.shortcut.as_str())
            .collect::<Vec<_>>(),
        vec!["control+KeyV", "control+KeyQ", "control+super+KeyV"]
    );
    assert_eq!(mac_presets[1].display, "⌃Q");

    let win_default = default_for(Platform::Windows);
    assert_eq!(win_default.into_string(), "control+KeyQ");
    assert_eq!(display_for(Platform::Windows, &win_default), "Ctrl+Q");
    let win_legacy = legacy_for(Platform::Windows);
    assert_eq!(win_legacy.into_string(), "control+alt+KeyV");
    assert_eq!(display_for(Platform::Windows, &win_legacy), "Ctrl+Alt+V");
    let win_presets = presets_for(Platform::Windows);
    assert_eq!(
        win_presets
            .iter()
            .map(|p| p.shortcut.as_str())
            .collect::<Vec<_>>(),
        vec!["control+KeyQ", "control+alt+KeyV"]
    );

    let other_default = default_for(Platform::Other);
    assert_eq!(other_default.into_string(), "control+alt+KeyV");
    assert_eq!(
        presets_for(Platform::Other)
            .iter()
            .map(|p| p.shortcut.as_str())
            .collect::<Vec<_>>(),
        vec!["control+alt+KeyV"]
    );
}

/// 配置字符串往返：into_string → from_str 保持 modifiers / key / id 一致
#[test]
fn shortcut_string_round_trips() {
    for platform in [Platform::Macos, Platform::Windows, Platform::Other] {
        for shortcut in [
            default_for(platform),
            legacy_for(platform),
            sc(Modifiers::CONTROL, Code::KeyQ),
            sc(Modifiers::CONTROL, Code::Backquote),
            sc(Modifiers::ALT, Code::F5),
            sc(Modifiers::CONTROL, Code::Digit7),
            sc(Modifiers::ALT, Code::Space),
        ] {
            let text = shortcut.into_string();
            let parsed = Shortcut::from_str(&text).expect("规范字符串必须可解析");
            assert_eq!(parsed, shortcut, "{text} 往返不一致");
        }
    }
}

/// 展示文案覆盖字母、数字、F 键、标点与空格
#[test]
fn display_labels_cover_keys_and_modifiers() {
    assert_eq!(
        display_for(Platform::Macos, &sc(Modifiers::CONTROL, Code::KeyQ)),
        "⌃Q"
    );
    assert_eq!(
        display_for(Platform::Macos, &sc(Modifiers::ALT, Code::Quote)),
        "⌥'"
    );
    assert_eq!(
        display_for(Platform::Windows, &sc(Modifiers::CONTROL, Code::F12)),
        "Ctrl+F12"
    );
    assert_eq!(
        display_for(Platform::Windows, &sc(Modifiers::CONTROL, Code::Digit0)),
        "Ctrl+0"
    );
    assert_eq!(
        display_for(
            Platform::Windows,
            &sc(Modifiers::CONTROL, Code::BracketLeft)
        ),
        "Ctrl+["
    );
    assert_eq!(
        display_for(Platform::Windows, &sc(Modifiers::CONTROL, Code::Space)),
        "Ctrl+Space"
    );
}

#[test]
fn valid_two_key_combinations_pass() {
    assert!(validate_for(Platform::Macos, &sc(Modifiers::CONTROL, Code::KeyV)).is_ok());
    assert!(validate_for(Platform::Macos, &sc(Modifiers::CONTROL, Code::KeyQ)).is_ok());
    assert!(validate_for(Platform::Windows, &sc(Modifiers::CONTROL, Code::KeyQ)).is_ok());
    assert!(validate_for(Platform::Windows, &sc(Modifiers::CONTROL, Code::KeyD)).is_ok());
    assert!(validate_for(Platform::Windows, &sc(Modifiers::CONTROL, Code::Digit1)).is_ok());
    assert!(validate_for(Platform::Windows, &sc(Modifiers::CONTROL, Code::Slash)).is_ok());
    // 各平台旧三键作为兼容预设放行
    assert!(validate_for(Platform::Macos, &legacy_for(Platform::Macos)).is_ok());
    assert!(validate_for(Platform::Windows, &legacy_for(Platform::Windows)).is_ok());
    assert!(validate_for(Platform::Other, &legacy_for(Platform::Other)).is_ok());
}

#[test]
fn invalid_shapes_are_rejected() {
    // 无修饰单键
    assert!(validate_for(Platform::Macos, &Shortcut::new(None, Code::KeyQ)).is_err());
    // 仅 Shift（抄大写字母 / 符号输入）
    assert!(validate_for(Platform::Macos, &sc(Modifiers::SHIFT, Code::KeyQ)).is_err());
    assert!(validate_for(
        Platform::Windows,
        &sc(Modifiers::SHIFT | Modifiers::CONTROL, Code::KeyQ)
    )
    .is_err());
    // 两个非 Shift 修饰键（除旧三键外）
    assert!(validate_for(
        Platform::Windows,
        &sc(Modifiers::CONTROL | Modifiers::ALT, Code::KeyQ)
    )
    .is_err());
    assert!(validate_for(
        Platform::Macos,
        &sc(Modifiers::CONTROL | Modifiers::SUPER, Code::KeyQ)
    )
    .is_err());
    // 跨平台旧三键不放行
    assert!(validate_for(Platform::Macos, &legacy_for(Platform::Windows)).is_err());
    assert!(validate_for(Platform::Windows, &legacy_for(Platform::Macos)).is_err());
    // 控制键不做主键
    for key in [
        Code::Tab,
        Code::Escape,
        Code::Enter,
        Code::Backspace,
        Code::ArrowUp,
    ] {
        assert!(
            validate_for(Platform::Windows, &sc(Modifiers::CONTROL, key)).is_err(),
            "{key:?} 不应被接受"
        );
    }
    // 与 W/N/T 固定热键冲突
    for code in [Code::KeyW, Code::KeyN, Code::KeyT] {
        let app_sc = crate::startup::app_shortcut(code);
        assert!(conflicts_with_app_hotkeys(&app_sc));
        assert!(validate_for(Platform::current(), &app_sc).is_err());
    }
    assert!(!conflicts_with_app_hotkeys(&sc(
        Modifiers::CONTROL,
        Code::KeyQ
    )));
}

#[test]
fn system_reserved_shortcuts_are_rejected() {
    // macOS：任何 ⌘ 单键组合与 Control 文本编辑键
    assert!(validate_for(Platform::Macos, &sc(Modifiers::SUPER, Code::KeyV)).is_err());
    assert!(validate_for(Platform::Macos, &sc(Modifiers::SUPER, Code::Space)).is_err());
    for key in [Code::KeyA, Code::KeyE, Code::KeyK, Code::KeyY] {
        assert!(
            validate_for(Platform::Macos, &sc(Modifiers::CONTROL, key)).is_err(),
            "⌃{key:?} 是 macOS 文本编辑键"
        );
    }
    // 通用：Ctrl+Space 切换输入法 / 输入源
    assert!(validate_for(Platform::Macos, &sc(Modifiers::CONTROL, Code::Space)).is_err());
    assert!(validate_for(Platform::Windows, &sc(Modifiers::CONTROL, Code::Space)).is_err());
    // Windows：Win / Alt 助记键 / 粘贴与文本编辑
    assert!(validate_for(Platform::Windows, &sc(Modifiers::SUPER, Code::KeyQ)).is_err());
    assert!(validate_for(Platform::Windows, &sc(Modifiers::ALT, Code::KeyF)).is_err());
    assert!(validate_for(Platform::Windows, &sc(Modifiers::ALT, Code::Space)).is_err());
    for key in [
        Code::KeyV,
        Code::KeyC,
        Code::KeyX,
        Code::KeyA,
        Code::KeyZ,
        Code::KeyY,
    ] {
        assert!(
            validate_for(Platform::Windows, &sc(Modifiers::CONTROL, key)).is_err(),
            "Ctrl+{key:?} 是通用文本编辑 / 剪贴板键"
        );
    }
}

#[test]
fn application_shortcut_warnings_are_soft() {
    let mac_v = warnings_for(Platform::Macos, &sc(Modifiers::CONTROL, Code::KeyV));
    assert!(mac_v.iter().any(|w| w.contains("终端")));
    let mac_alt_letter = warnings_for(Platform::Macos, &sc(Modifiers::ALT, Code::KeyF));
    assert!(mac_alt_letter.iter().any(|w| w.contains("特殊字符")));
    let win_q = warnings_for(Platform::Windows, &sc(Modifiers::CONTROL, Code::KeyQ));
    assert!(win_q.iter().any(|w| w.contains("退出")));
    let win_d = warnings_for(Platform::Windows, &sc(Modifiers::CONTROL, Code::KeyD));
    assert!(win_d.is_empty());
}

#[test]
fn stored_config_parses_and_falls_back_on_bad_input() {
    let ok = r#"{"version":1,"hotkey":"control+KeyQ"}"#;
    assert_eq!(
        parse_stored(ok, Platform::Macos),
        Some(sc(Modifiers::CONTROL, Code::KeyQ))
    );
    // 非法 JSON / 未知键 / 不合法组合 / 缺字段都回落 None
    assert!(parse_stored("{oops", Platform::Macos).is_none());
    assert!(parse_stored(
        r#"{"version":1,"hotkey":"control+NotAKey"}"#,
        Platform::Macos
    )
    .is_none());
    assert!(parse_stored(r#"{"version":1,"hotkey":"control+KeyV"}"#, Platform::Macos).is_some());
    assert!(
        parse_stored(r#"{"version":1,"hotkey":"super+KeyQ"}"#, Platform::Macos).is_none(),
        "被系统保留的组合应按非法配置回落默认"
    );
    assert!(parse_stored(r#"{"hotkey":"control+KeyQ"}"#, Platform::Macos).is_none());
}

#[test]
fn settings_file_round_trips_on_mock_app() {
    let _g = TEST_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    let app = tauri::test::mock_app();
    let handle = app.handle().clone();
    let path = settings_path(&handle);
    let _ = std::fs::remove_file(&path);
    let flag = crate::paths::flags_dir(&handle).join("vc-enabled.flag");
    let _ = std::fs::remove_file(&flag);

    let platform = Platform::current();
    let before = info_for(&handle, platform);
    assert_eq!(before.shortcut, default_for(platform).into_string());
    assert!(before.is_default);
    assert!(!before.registered, "功能关闭时不注册");
    assert!(!before.presets.is_empty());

    // 功能关闭时改键只落配置，不发审计
    let log_path = crate::db::data_dir(&handle).join("bot.log");
    let before_audit = std::fs::read_to_string(&log_path)
        .unwrap_or_default()
        .matches("vc.hotkey_change")
        .count();
    let alt = if platform == Platform::Macos {
        "control+KeyQ"
    } else {
        "control+KeyD"
    };
    let updated = set_hotkey_with(&handle, alt).expect("关闭态改键应成功");
    assert!(!updated.is_default);
    assert_eq!(updated.shortcut, alt);
    let saved = std::fs::read_to_string(&path).expect("必须写配置文件");
    assert!(saved.contains("control+KeyQ") || saved.contains("control+KeyD"));
    assert_eq!(
        std::fs::read_to_string(&log_path)
            .unwrap_or_default()
            .matches("vc.hotkey_change")
            .count(),
        before_audit + 1,
        "改键必须写一条审计"
    );

    // 同值幂等：不重复写审计
    let again = set_hotkey_with(&handle, alt).expect("同值幂等成功");
    assert_eq!(again.shortcut, alt);
    assert_eq!(
        std::fs::read_to_string(&log_path)
            .unwrap_or_default()
            .matches("vc.hotkey_change")
            .count(),
        before_audit + 1
    );

    // 非法组合：InvalidArgument 且配置不变
    let err = set_hotkey_with(&handle, "shift+KeyQ").expect_err("Shift 组合必须被拒");
    assert_eq!(err.code(), crate::error::CommandErrorCode::InvalidArgument);
    assert_eq!(
        configured_shortcut(&handle, platform).into_string(),
        alt,
        "被拒后配置保持不变"
    );

    // 恢复默认
    let restored =
        set_hotkey_with(&handle, &default_for(platform).into_string()).expect("恢复默认应成功");
    assert!(restored.is_default);

    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(&flag);
}

#[test]
fn vc_hotkey_commands_are_registered() {
    let src = include_str!("../startup/commands.rs");
    assert!(src.contains("crate::voice::hotkey::vc_hotkey_get"));
    assert!(src.contains("crate::voice::hotkey::vc_hotkey_set"));
    assert!(src.contains("crate::voice::hotkey::vc_auto_collapse_get"));
    assert!(src.contains("crate::voice::hotkey::vc_auto_collapse_set"));
    assert!(src.contains("crate::voice::hotkey::vc_mouse_auto_approve_get"));
    assert!(src.contains("crate::voice::hotkey::vc_mouse_auto_approve_set"));
}

/// 鼠标操作免确认开关：默认关、旧配置兼容、翻转留审计、同值幂等，且与热键/自动收起互不覆盖
#[test]
fn mouse_auto_approve_defaults_off_persists_and_preserves_settings() {
    let _g = TEST_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    let app = tauri::test::mock_app();
    let handle = app.handle().clone();
    let path = settings_path(&handle);
    std::fs::create_dir_all(path.parent().expect("配置目录")).expect("创建配置目录");
    let _ = std::fs::remove_file(&path);
    let flag = crate::paths::flags_dir(&handle).join("vc-enabled.flag");
    let _ = std::fs::remove_file(&flag);

    assert!(!mouse_auto_approve_enabled(&handle), "默认关闭（保留确认）");
    // 旧版配置（无 mouseAutoApprove 字段）按关闭解析；损坏配置也按关闭
    std::fs::write(&path, r#"{"version":1,"hotkey":"control+KeyQ"}"#).expect("写旧配置");
    assert!(!mouse_auto_approve_enabled(&handle), "旧配置缺字段按关闭");
    std::fs::write(&path, "{oops").expect("写坏配置");
    assert!(!mouse_auto_approve_enabled(&handle), "损坏配置按关闭");
    std::fs::write(&path, r#"{"version":1,"hotkey":"control+KeyQ"}"#).expect("写旧配置");

    let log_path = crate::db::data_dir(&handle).join("bot.log");
    let audit_count = || {
        std::fs::read_to_string(&log_path)
            .unwrap_or_default()
            .matches("vc.mouse_auto_approve_change")
            .count()
    };
    let before = audit_count();

    assert!(set_mouse_auto_approve_with(&handle, true).expect("开启鼠标免确认"));
    assert!(mouse_auto_approve_enabled(&handle));
    let saved = std::fs::read_to_string(&path).expect("配置必须落盘");
    let parsed: serde_json::Value = serde_json::from_str(&saved).expect("合法 JSON");
    assert_eq!(parsed["mouseAutoApprove"], true);
    assert_eq!(parsed["hotkey"], "control+KeyQ", "不得丢失热键配置");
    assert_eq!(audit_count(), before + 1, "翻转必须留一条审计");

    assert!(set_mouse_auto_approve_with(&handle, true).expect("同值幂等"));
    assert_eq!(audit_count(), before + 1, "同值重复写不算变更");

    // 开启自动收起不得覆盖鼠标免确认，反之亦然
    assert!(set_auto_collapse_with(&handle, true).expect("开启自动收起"));
    assert!(
        mouse_auto_approve_enabled(&handle),
        "自动收起不得覆盖鼠标免确认"
    );
    assert!(!set_mouse_auto_approve_with(&handle, false).expect("关闭鼠标免确认"));
    assert!(auto_collapse_enabled(&handle), "鼠标免确认不得覆盖自动收起");
    assert_eq!(audit_count(), before + 2, "关闭必须留一条审计");

    // 改热键保留这两个设置
    let alt = if Platform::current() == Platform::Macos {
        "control+KeyJ"
    } else {
        "control+KeyD"
    };
    set_hotkey_with(&handle, alt).expect("改键应成功");
    let saved = std::fs::read_to_string(&path).expect("配置必须落盘");
    let parsed: serde_json::Value = serde_json::from_str(&saved).expect("合法 JSON");
    assert_eq!(parsed["autoCollapse"], true, "改热键不得重置自动收起");
    assert_eq!(
        parsed["mouseAutoApprove"], false,
        "改热键不得重置鼠标免确认"
    );

    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(&flag);
}

/// 自动收起开关：默认关、旧配置兼容、落盘保留热键、同值幂等、改键不丢、翻转留审计
#[test]
fn auto_collapse_defaults_off_persists_and_keeps_hotkey() {
    let _g = TEST_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    let app = tauri::test::mock_app();
    let handle = app.handle().clone();
    let path = settings_path(&handle);
    std::fs::create_dir_all(path.parent().expect("配置目录")).expect("创建配置目录");
    let _ = std::fs::remove_file(&path);
    let flag = crate::paths::flags_dir(&handle).join("vc-enabled.flag");
    let _ = std::fs::remove_file(&flag);

    assert!(!auto_collapse_enabled(&handle), "默认关闭");
    // 旧版配置（无 autoCollapse 字段）按关闭解析；损坏配置也按关闭
    std::fs::write(&path, r#"{"version":1,"hotkey":"control+KeyQ"}"#).expect("写旧配置");
    assert!(!auto_collapse_enabled(&handle), "旧配置缺字段按关闭");
    std::fs::write(&path, "{oops").expect("写坏配置");
    assert!(!auto_collapse_enabled(&handle), "损坏配置按关闭");
    // 恢复一份合法旧配置，验证开启自动收起不会改写原热键
    std::fs::write(&path, r#"{"version":1,"hotkey":"control+KeyQ"}"#).expect("写旧配置");

    let log_path = crate::db::data_dir(&handle).join("bot.log");
    let audit_count = || {
        std::fs::read_to_string(&log_path)
            .unwrap_or_default()
            .matches("vc.auto_collapse_change")
            .count()
    };
    let before = audit_count();

    // 从旧配置开启：保留原热键并落盘 autoCollapse=true
    assert!(set_auto_collapse_with(&handle, true).expect("开启自动收起"));
    assert!(auto_collapse_enabled(&handle));
    let saved = std::fs::read_to_string(&path).expect("配置必须落盘");
    let parsed: serde_json::Value = serde_json::from_str(&saved).expect("合法 JSON");
    assert_eq!(parsed["autoCollapse"], true);
    assert_eq!(parsed["hotkey"], "control+KeyQ", "不得丢失热键配置");
    assert_eq!(audit_count(), before + 1, "翻转必须留一条审计");

    // 同值幂等：不重复写审计
    assert!(set_auto_collapse_with(&handle, true).expect("同值幂等"));
    assert_eq!(audit_count(), before + 1, "同值重复写不算变更");

    // 改热键保留自动收起开关
    let alt = if Platform::current() == Platform::Macos {
        "control+KeyJ"
    } else {
        "control+KeyD"
    };
    set_hotkey_with(&handle, alt).expect("改键应成功");
    assert!(auto_collapse_enabled(&handle), "改热键不得重置自动收起");
    let saved = std::fs::read_to_string(&path).expect("配置必须落盘");
    assert!(saved.contains("\"autoCollapse\": true"));

    // 关闭再留一条审计
    assert!(!set_auto_collapse_with(&handle, false).expect("关闭自动收起"));
    assert!(!auto_collapse_enabled(&handle));
    assert_eq!(audit_count(), before + 2, "关闭必须留一条审计");

    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(&flag);
}

/// 配置损坏（热键字符串无法识别）时切换自动收起不得静默重置热键为默认
#[test]
fn auto_collapse_toggle_preserves_unparseable_hotkey() {
    let _g = TEST_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    let app = tauri::test::mock_app();
    let handle = app.handle().clone();
    let path = settings_path(&handle);
    std::fs::create_dir_all(path.parent().expect("配置目录")).expect("创建配置目录");
    let _ = std::fs::remove_file(&path);
    let flag = crate::paths::flags_dir(&handle).join("vc-enabled.flag");
    let _ = std::fs::remove_file(&flag);

    let broken = r#"{"version":1,"hotkey":"no-such-modifier+KeyZ","autoCollapse":false}"#;
    std::fs::write(&path, broken).expect("写损坏热键配置");
    assert!(
        parse_stored(broken, Platform::current()).is_none(),
        "用例热键必须确实无法识别"
    );

    assert!(set_auto_collapse_with(&handle, true).expect("开启自动收起"));
    let saved = std::fs::read_to_string(&path).expect("配置必须落盘");
    let parsed: serde_json::Value = serde_json::from_str(&saved).expect("合法 JSON");
    assert_eq!(
        parsed["hotkey"], "no-such-modifier+KeyZ",
        "损坏热键字符串必须原样保留，不得被默认键位覆写"
    );
    assert_eq!(parsed["autoCollapse"], true);
    assert_eq!(
        configured_shortcut(&handle, Platform::current()),
        default_for(Platform::current()),
        "运行期仍按默认键位回落，不因坏配置卡死"
    );

    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(&flag);
}

/// 开关路径顺序：开启先注册热键再写 flag；关闭删 flag 后注销热键
#[test]
fn enable_path_registers_before_flag_and_disable_unregisters() {
    let src = include_str!("../vc/config.rs");
    let body = src
        .split("pub(crate) fn vc_set_enabled_with")
        .nth(1)
        .and_then(|s| s.split("\n}\n").next())
        .expect("vc_set_enabled_with 必须存在");
    let reg = body
        .find("hotkey::ensure_registered_locked")
        .expect("开启前必须注册热键");
    let write = body.find("write_flag_file").expect("必须写开关 flag");
    assert!(reg < write, "必须先注册热键成功再写 flag");
    assert!(
        body.contains("hotkey::unregister_current_locked"),
        "关闭必须注销热键"
    );
    assert!(
        body.contains("hotkey::op_lock()"),
        "开关与设置页改热键共用 op_lock，不得并发交错"
    );
}

/// 事件分发改按当前注册的 PTT 快捷键判断，不再硬编码 KeyV
#[test]
fn lib_dispatches_ptt_by_registered_shortcut() {
    let src = include_str!("../lib.rs");
    assert!(
        src.contains("is_ptt_shortcut"),
        "lib.rs 必须按当前 PTT 快捷键分发"
    );
    assert!(
        !src.contains("shortcut.key == Code::KeyV"),
        "lib.rs 不得再硬编码 KeyV"
    );
}
