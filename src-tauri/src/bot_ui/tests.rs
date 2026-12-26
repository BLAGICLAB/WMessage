//! UI 自动化工具层（bot_ui）的安全闸 / 目标解析 / 接线守卫测试。

use super::*;

/// 点击确认判定 = 应用级白名单（唯一免确认依据）：名单内免确认、其余一律
/// 确认（含无标题控件——白名单外的应用整窗都不信任，无需再分标题有无）
#[test]
fn click_confirm_is_decided_by_app_trust_alone() {
    assert!(click_needs_confirm(false), "白名单外默认确认");
    assert!(!click_needs_confirm(true), "信任应用免确认");
}

/// 接线守卫：ui_click / ui_type / ui_mouse（click 落点命中）都必须走统一的
/// 语音确认底线内核（可信应用里的无标题控件、Place order 等不可逆动作都不能漏确认）
#[test]
fn ui_click_and_type_use_shared_vc_confirm_policy() {
    let src = include_str!("../bot_ui.rs");
    let mouse = include_str!("mouse.rs");
    let src_prod = crate::bot::test_files::prod_slice(src);
    let mouse_prod = crate::bot::test_files::prod_slice(mouse);
    let total = src_prod
        .matches("node_needs_confirm(trusted, vc, &node)")
        .count()
        + mouse_prod
            .matches("node_needs_confirm(trusted, vc, node)")
            .count();
    assert_eq!(
        total, 3,
        "ui_click / ui_type / ui_mouse 都必须调用 vc::policy::node_needs_confirm"
    );
    assert_eq!(
        src_prod
            .matches("node_needs_confirm(trusted, vc, &node)")
            .count(),
        2,
        "ui_click 与 ui_type 两处调用保持不变"
    );
    assert_eq!(
        mouse_prod
            .matches("node_needs_confirm(trusted, vc, node)")
            .count(),
        1,
        "ui_mouse 的 click 落点判定调用统一确认底线"
    );
    for (name, text) in [("bot_ui.rs", src), ("mouse.rs", mouse)] {
        assert!(
            !text.contains("action_is_irreversible(&crate::vc::policy::node_action_text("),
            "{name} 不得再在内联判定里只读词表（会绕过无标题控件确认底线）"
        );
    }
}

/// 信任名单判定：应用名或应用标识 trim 后字面精确比较（大小写敏感），
/// 空名不命中——应用名来自系统枚举，填错了等同于没加（弹窗照旧），不会误放行
#[test]
fn app_trust_matching_is_exact_and_trimmed() {
    let trusted = vec![
        "微信".to_string(),
        "Finder".to_string(),
        "com.google.Chrome".to_string(),
    ];
    assert!(app_is_trusted_in(&trusted, "微信", None));
    assert!(
        app_is_trusted_in(&trusted, " 微信 ", None),
        "首尾空白是输入噪声"
    );
    assert!(app_is_trusted_in(&trusted, "Finder", None));
    assert!(
        !app_is_trusted_in(&trusted, "finder", None),
        "大小写敏感：不误放行"
    );
    assert!(
        !app_is_trusted_in(&trusted, "微信插件", None),
        "前缀同名不误配"
    );
    assert!(
        !app_is_trusted_in(&trusted, "Chrome", Some("com.brave.Browser")),
        "只写名字片段不得命中"
    );
    assert!(
        app_is_trusted_in(&trusted, "Google Chrome", Some("com.google.Chrome")),
        "应用标识（bundle id）命中即可"
    );
    assert!(!app_is_trusted_in(&trusted, "", None));
    assert!(!app_is_trusted_in(&[], "微信", None), "空名单 = 全部要确认");
}

/// 信任名单接线：load_config 读 bot-config.json 的 uiTrustedApps，
/// 改配置后立即生效（不缓存旧值），文件缺失回默认全员确认。
#[test]
fn app_is_trusted_reads_ui_trusted_apps_from_loaded_config() {
    let app = tauri::test::mock_app();
    let path = crate::bot::config::io::config_path(app.handle());
    let _ = std::fs::remove_file(&path);
    let win = |app_name: &str, app_id: Option<&str>| UiWindow {
        id: "1:0".into(),
        app: app_name.into(),
        app_id: app_id.map(str::to_string),
        pid: 1,
        title: "窗口".into(),
        focused: false,
    };
    assert!(
        !app_is_trusted(app.handle(), &win("Finder", None)),
        "无配置默认全部要确认"
    );
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    let write = |apps: &str| {
        std::fs::write(
            &path,
            format!(
                r#"{{"schemaVersion":{},"uiTrustedApps":{apps}}}"#,
                crate::bot::config::types::BOT_CONFIG_SCHEMA_VERSION
            ),
        )
        .unwrap();
    };
    write(r#"["Finder"]"#);
    assert!(app_is_trusted(app.handle(), &win("Finder", None)));
    assert!(!app_is_trusted(app.handle(), &win("Safari", None)));
    write(r#"["Safari"]"#);
    assert!(
        app_is_trusted(app.handle(), &win("Safari", None)),
        "改配置后立即生效"
    );
    assert!(!app_is_trusted(app.handle(), &win("Finder", None)));
    write(r#"["com.google.Chrome"]"#);
    assert!(
        app_is_trusted(
            app.handle(),
            &win("Google Chrome", Some("com.google.Chrome"))
        ),
        "名单条目写应用标识也能生效"
    );
    let _ = std::fs::remove_file(&path);
}

/// 深度上限语义：显式请求被尊重到硬顶，而不是被压回默认值
///
/// 浏览器 / Electron 的内容控件在窗口壳下第 8 层上下（窗口 → 页签 →
/// 滚动区 → WebArea → 容器 → 控件），默认 6 看不进内容区；把模型显式
/// 要的深度压回 6，等于「网页里的控件永远不可见」。
#[test]
fn requested_depth_is_honored_up_to_the_hard_limit() {
    assert_eq!(clamp_max_depth(None), 6, "不传用默认值");
    assert_eq!(clamp_max_depth(Some(2)), 2, "显式给浅值照收");
    assert_eq!(clamp_max_depth(Some(16)), 16, "网页内容区需要 16 层");
    assert_eq!(clamp_max_depth(Some(999)), 16, "超界钳到硬顶，不压回默认值");
}

/// ui_type 不接受带换行的文本：注入换行等于按回车键，会当场发出去
#[test]
fn ui_type_rejects_text_carrying_line_breaks() {
    assert!(
        gate_no_line_break("早上好\n").is_some(),
        "带换行的文本必须被拒绝（否则回车键把消息直接发出去）"
    );
    assert!(
        gate_no_line_break("早上好\r\n").is_some(),
        "CRLF 同样要拒绝"
    );
    assert!(
        gate_no_line_break("早上好\r").is_some(),
        "单独的 CR 也是回车键"
    );
    assert!(
        gate_no_line_break("早上好").is_none(),
        "普通单行文本不该被拦"
    );
}

/// 注入前的前台闸：目标窗口不在前台、或者判不出来，都不注入
#[test]
fn injection_must_wait_for_the_target_window_to_come_to_front() {
    assert!(
        foreground_verdict(Ok(true)).is_ok(),
        "目标窗口在前台才允许注入"
    );
    assert!(
        foreground_verdict(Ok(false)).is_err(),
        "不在前台必须拒绝（键盘事件会打进用户正在用的应用）"
    );
    assert!(
        foreground_verdict(Err("读不到前台窗口".to_string())).is_err(),
        "判不出来也必须拒绝（fail-closed）"
    );
}

/// 敏感控件闸：密码 / 验证码类角色要拦
#[test]
fn sensitive_gate_hits_password_fields() {
    let node = UiNode {
        id: "1:0.0".into(),
        role: "AXSecureTextField".into(),
        title: "密码".into(),
        description: String::new(),
        value: None,
        identifier: None,
        enabled: Some(true),
        position: None,
        size: None,
        depth: 0,
        actionable: false,
        is_password: false,
    };
    assert!(gate_sensitive(&node).is_some(), "密码框必须拒绝");
    let normal = UiNode {
        role: "AXTextField".into(),
        title: "搜索框".into(),
        ..node
    };
    assert!(gate_sensitive(&normal).is_none(), "普通输入框不该拦");
}

/// 敏感词 "pin" 按整词匹配：子串匹配会把 Spinner / shipping / typing
/// 这类控件当密码框拒掉——危险词侧的 "ok" 早有同款整词豁免
#[test]
fn sensitive_pin_matches_whole_word_only() {
    let mk = |role: &str, title: &str| UiNode {
        id: "1:0.0".into(),
        role: role.into(),
        title: title.into(),
        description: String::new(),
        value: None,
        identifier: None,
        enabled: Some(true),
        position: None,
        size: None,
        depth: 0,
        actionable: false,
        is_password: false,
    };
    for (role, title) in [
        ("AXButton", "Spinner"),
        ("AXTextField", "shipping"),
        ("AXTextField", "typing"),
        ("AXButton", "Spinning wheel"),
    ] {
        let n = mk(role, title);
        assert!(
            gate_sensitive(&n).is_none(),
            "{title} 不是密码框，不该被 pin 子串误伤"
        );
    }
    // 真正的 PIN 输入框（整词）照拦
    assert!(gate_sensitive(&mk("AXTextField", "PIN")).is_some());
    assert!(gate_sensitive(&mk("AXTextField", "请输入 pin")).is_some());
}

/// 敏感控件闸：角色是密码框、标题为空时也要拦
///
/// 只按文案判的旧实现在这里会放行——macOS 的 AXSecureTextField 标题常是空的，
/// 于是「密码框可被代填」。
#[test]
fn sensitive_gate_blocks_password_role_without_a_title() {
    let node = UiNode {
        id: "1:0.0".into(),
        role: "AXSecureTextField".into(),
        title: String::new(),
        description: String::new(),
        value: None,
        identifier: None,
        enabled: Some(true),
        position: None,
        size: None,
        depth: 0,
        actionable: false,
        is_password: false,
    };
    assert!(
        gate_sensitive(&node).is_some(),
        "AXSecureTextField 必须拒绝（标题为空时更不能放行）"
    );
}

/// 敏感控件闸：Windows UIA 报 IsPassword 的控件也要拦
///
/// UIA 的密码框在本地化环境里角色只是普通「编辑」，Name 也可能是空的——
/// 靠角色文案判会漏，只能看 IsPassword 属性。
#[test]
fn sensitive_gate_blocks_uia_password_flag() {
    let node = UiNode {
        id: "1:0.1".into(),
        role: "编辑".into(),
        title: String::new(),
        description: String::new(),
        value: None,
        identifier: None,
        enabled: Some(true),
        position: None,
        size: None,
        depth: 0,
        actionable: false,
        is_password: true,
    };
    assert!(
        gate_sensitive(&node).is_some(),
        "UIA 报 IsPassword 的控件必须拒绝"
    );
}

/// 窗口复用闸：同一下标补位成别的窗口时，旧的窗口 id 必须失效
///
/// macOS 的窗口 id 是 `pid:AXWindows 下标`，窗口关掉后同应用的新窗口补位到
/// 同一下标——旧 id 会指向另一扇窗。只查「id 还存在」的闸门查不出这件事。
#[test]
fn reused_window_id_must_not_pass_the_gate() {
    let gated = UiWindow {
        id: "501:0".into(),
        app: "WeChat".into(),
        app_id: None,
        pid: 501,
        title: "张三的聊天".into(),
        focused: false,
    };
    let same = UiWindow {
        title: "张三的聊天".into(),
        ..gated.clone()
    };
    let reused = UiWindow {
        title: "李四的聊天".into(),
        ..gated.clone()
    };
    assert!(
        window_identity_ok(&gated, Some(&same)),
        "还是那扇窗（标题没变）要放行"
    );
    assert!(
        !window_identity_ok(&gated, Some(&reused)),
        "标题变了说明这一格补位成了别的窗口，必须拒绝动作"
    );
    assert!(
        !window_identity_ok(&gated, None),
        "窗口已经关了，必须拒绝动作"
    );
    let untitled = UiWindow {
        title: String::new(),
        ..gated.clone()
    };
    assert!(
        window_identity_ok(&untitled, Some(&reused)),
        "闸门放行时窗口就没标题（面板 / 托盘窗）——没有可比信号，按旧口径放行"
    );
}

/// 确认弹窗 detail 必须点名应用并提示信任名单入口（白名单外每次点击都问，
/// 确认疲劳的出路是把放心的应用一次性加入名单——提示文案是那条路的路标）
#[test]
fn confirm_detail_names_app_and_whitelist_hint() {
    let untrusted = click_confirm_detail("聊天窗", "WeChat", "发送", "AXButton", false);
    assert!(
        untrusted.contains("WeChat"),
        "detail 必须含应用名：{untrusted}"
    );
    assert!(
        untrusted.contains("信任应用"),
        "必须提示名单入口：{untrusted}"
    );
    let trusted = click_confirm_detail("聊天窗", "WeChat", "发送", "AXButton", true);
    assert!(
        !trusted.contains("信任名单"),
        "信任应用的文案不带名单提示：{trusted}"
    );
    let untitled = click_confirm_detail("窗", "AppX", "", "AXButton", false);
    assert!(
        untitled.contains("AXButton") && untitled.contains("该控件没有标题"),
        "无标题控件退化到角色名并说明保守策略：{untitled}"
    );
}

/// 注入段必须串行：两个会话的注入不能交错
///
/// 键盘事件路由给前台应用——A 会话 focus 完、B 会话插进来 type，文本就进
/// 了另一个控件（用户看着像自己打的字，实际发到别处去了）。
#[test]
fn injection_sections_must_not_interleave() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let inflight = AtomicUsize::new(0);
    let max_seen = AtomicUsize::new(0);
    std::thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| {
                for _ in 0..20 {
                    with_inject_lock(|| {
                        let n = inflight.fetch_add(1, Ordering::SeqCst) + 1;
                        max_seen.fetch_max(n, Ordering::SeqCst);
                        std::thread::sleep(std::time::Duration::from_millis(1));
                        inflight.fetch_sub(1, Ordering::SeqCst);
                    });
                }
            });
        }
    });
    assert_eq!(
        max_seen.load(Ordering::SeqCst),
        1,
        "注入段必须整体串行：两个会话交错会把文本打进别的控件"
    );
}

/// 接线守卫：桌面工具（六件套 + 按键 / 滚动 / 批处理）必须真的接进工具表
#[test]
fn ui_tools_are_wired_into_registry() {
    let src = include_str!("../bot/registry/schemas.rs");
    for name in [
        "list_windows",
        "activate_window",
        "ui_inspect",
        "ui_click",
        "ui_type",
        "wait_for_element",
        "ui_key",
        "ui_scroll",
        "ui_batch",
        "ui_mouse",
    ] {
        assert!(
            src.contains(&format!("name: \"{name}\"")),
            "{name} 必须登记进 TOOLS_TABLE"
        );
    }
}

/// 控件文本匹配口径：标题 / 角色 / 标识 / 描述 / 值都算，大小写不敏感
///
/// 网页控件的文案常落在 value（如 AXStaticText 的「加入购物车」），只按标题
/// 找等于网页控件整类搜不到。
#[test]
fn node_query_matches_value_and_description() {
    let mut node = UiNode {
        id: "1:0.0".into(),
        role: "AXStaticText".into(),
        title: String::new(),
        description: String::new(),
        value: Some("加入购物车".into()),
        identifier: None,
        enabled: Some(true),
        position: None,
        size: None,
        depth: 0,
        actionable: false,
        is_password: false,
    };
    assert!(
        node_matches_query(&node, "加入购物车"),
        "值承载文案的控件要能按值匹配"
    );
    assert!(
        node_matches_query(&node, "axstatictext"),
        "角色匹配大小写不敏感"
    );
    node.description = "购物车按钮".into();
    assert!(node_matches_query(&node, "购物车按钮"), "描述也要参与匹配");
    node.identifier = Some("add-to-cart".into());
    assert!(node_matches_query(&node, "add-to"), "标识也要参与匹配");
    assert!(
        !node_matches_query(&node, "立即购买"),
        "不匹配的查询不得命中"
    );
}

/// 可读名回退：标题 → 值 → 描述 → 无（空白标题不算标题）
#[test]
fn node_display_label_falls_back_to_value_then_description() {
    let mut node = UiNode {
        id: "1:0.0".into(),
        role: "AXStaticText".into(),
        title: String::new(),
        description: String::new(),
        value: None,
        identifier: None,
        enabled: Some(true),
        position: None,
        size: None,
        depth: 0,
        actionable: false,
        is_password: false,
    };
    assert_eq!(
        node_display_label(&node),
        None,
        "全空时交给调用方用角色兜底"
    );
    node.description = "说明".into();
    assert_eq!(node_display_label(&node), Some("说明"));
    node.value = Some("加入购物车".into());
    assert_eq!(
        node_display_label(&node),
        Some("加入购物车"),
        "值优先于描述"
    );
    node.title = "购物车按钮".into();
    assert_eq!(node_display_label(&node), Some("购物车按钮"));
    node.title = "  ".into();
    assert_eq!(
        node_display_label(&node),
        Some("加入购物车"),
        "空白标题不算标题"
    );
}

/// 目标挑选：优先可直接触发的匹配（同文案常同时落在按钮和按钮里的静态
/// 文字上），没有可触发匹配再退回第一个匹配
#[test]
fn pick_target_prefers_actionable_match() {
    let mk = |id: &str, title: &str, value: Option<&str>, actionable: bool| UiNode {
        id: id.into(),
        role: if actionable {
            "AXButton".into()
        } else {
            "AXStaticText".into()
        },
        title: title.into(),
        description: String::new(),
        value: value.map(str::to_string),
        identifier: None,
        enabled: Some(true),
        position: None,
        size: None,
        depth: 0,
        actionable,
        is_password: false,
    };
    let tree = vec![
        mk("1:0.0", "加入购物车", None, false),
        mk("1:0.1", "加入购物车", None, true),
    ];
    assert_eq!(
        pick_target(&tree, "加入购物车").map(|n| n.id.as_str()),
        Some("1:0.1"),
        "优先挑可直接触发的控件"
    );
    let only_text = vec![mk("1:0.0", "", Some("加入购物车"), false)];
    assert_eq!(
        pick_target(&only_text, "加入购物车").map(|n| n.id.as_str()),
        Some("1:0.0"),
        "没有可触发匹配时退回第一个匹配（含按值匹配）"
    );
    assert!(
        pick_target(&tree, "立即购买").is_none(),
        "没有匹配就是没有匹配"
    );
}

/// 节点预算：真实商品页（JD）的「加入购物车」节点排到树里第 700 名之后，
/// 200 的旧上限会把网页控件整段截掉
#[test]
fn node_budget_covers_real_web_pages() {
    // 真实商品页（JD）的「加入购物车」节点排到第 712 个
    let required = 1_000usize;
    assert!(
        DEFAULT_MAX_NODES >= required,
        "节点上限必须覆盖真实商品页（第 712 个节点），现在 {}",
        DEFAULT_MAX_NODES
    );
}

/// 确认通过后、注入之前必须先回置目标窗口前台
///
/// 普通会话确认弹窗挂在主窗口里：用户点「允许」的那一刻主窗口成了前台，目标
/// 窗口被挤到后台。不复位就直接撞上注入前的前台闸，已批准的动作被自己的主窗口
/// 拦下，模型重试又得再弹一次确认（死循环）。语音会话在非激活浮窗里确认虽不
/// 抢焦点，但四个注入类工具统一在确认闸之后、真正注入之前补这一次置前。
#[test]
fn confirmed_actions_restore_foreground_before_injecting() {
    let src = include_str!("../bot_ui.rs");
    for (marker, end_marker, inject_marker) in [
        (
            "/// ui_click：点击窗口里的控件",
            "/// ui_type：往窗口里的输入框输入文本",
            "crate::ui::press_node(",
        ),
        (
            "/// ui_type：往窗口里的输入框输入文本",
            "/// wait_for_element：等某个控件出现",
            "crate::ui::type_text(",
        ),
        (
            "/// ui_key：往前台窗口的焦点控件注入一个白名单键",
            "/// ui_scroll：滚动窗口内容",
            "crate::ui::send_key(",
        ),
        (
            "/// ui_scroll：滚动窗口内容",
            "\n#[cfg(test)]",
            "crate::ui::scroll_window(",
        ),
    ] {
        let body = src
            .split(marker)
            .nth(1)
            .and_then(|s| s.split(end_marker).next())
            .unwrap_or_else(|| panic!("{marker} 必须存在"));
        let gate_at = body
            .find("gate_dangerous(")
            .unwrap_or_else(|| panic!("{marker} 必须经过危险动作闸"));
        let restore_at = body
            .find("restore_foreground_after_confirm(")
            .unwrap_or_else(|| panic!("{marker} 动作前必须回置前台"));
        let inject_at = body
            .find(inject_marker)
            .unwrap_or_else(|| panic!("{marker} 必须真正执行注入 {inject_marker}"));
        assert!(
            gate_at < restore_at && restore_at < inject_at,
            "{marker} 回置前台必须在确认闸之后、注入之前"
        );
        assert!(
            body[..restore_at].contains("if needs_confirm"),
            "{marker} 只对确认过的动作回置前台"
        );
    }
    let mouse = include_str!("mouse.rs");
    let gate_at = mouse
        .find("gate_dangerous(")
        .expect("ui_mouse 必须经过危险动作闸");
    let restore_at = mouse
        .find("restore_foreground_after_confirm(")
        .expect("ui_mouse 动作前必须回置前台");
    let inject_at = mouse
        .find("perform_mouse_gesture(")
        .expect("ui_mouse 必须真正执行鼠标手势");
    assert!(
        gate_at < restore_at && restore_at < inject_at,
        "ui_mouse 回置前台必须在确认闸之后、鼠标手势之前"
    );
    assert!(
        mouse[..restore_at].contains("if needs_confirm"),
        "ui_mouse 只对确认过的动作回置前台"
    );
}

/// ui_click 的确认详情 / 成功文案用可读名：网页控件标题为空、文案在值里
#[test]
fn ui_click_speaks_the_control_value_when_title_is_empty() {
    let src = include_str!("../bot_ui.rs");
    let click = src
        .split("/// ui_click：点击窗口里的控件")
        .nth(1)
        .and_then(|s| s.split("/// ui_type：往窗口里的输入框输入文本").next())
        .expect("ui_click 必须存在");
    assert!(
        click.contains("node_display_label(&node)"),
        "确认弹窗与成功文案必须用标题/值/描述的可读名兜底"
    );
}

/// 遮蔽名单下沉到工具层：窗口级闸门、截图、动作反馈与窗口列表都必须拦截，
/// 且名单读不出来时 fail-closed（不能按空名单放行）
#[test]
fn every_ui_tool_gate_checks_blocklist_fail_closed() {
    let src = include_str!("../bot_ui.rs");
    let gate = src
        .split("fn gate_window<R: tauri::Runtime>(")
        .nth(1)
        .and_then(|s| s.split("fn gate_window_unchanged").next())
        .expect("gate_window 必须存在");
    assert!(
        gate.contains("gate_app_with(app, &w.app)"),
        "窗口级闸门必须查遮蔽名单（命中拒绝并留审计）"
    );
    assert!(
        gate.contains("vc.blocked_app_skip") && gate.contains("ToolResult::denied(msg)"),
        "命中遮蔽名单必须记审计并拒绝"
    );
    // 窗口类工具统一经 gate_window(app, &window_id) 拦截（不含 list_windows）
    let gate_calls = src.matches("gate_window(app, &window_id)").count();
    assert!(
        gate_calls >= 7,
        "窗口类工具必须统一经 gate_window 拦截遮蔽应用，实际 {gate_calls} 处"
    );

    let trace = src
        .split("async fn trace_shot<R: tauri::Runtime>(")
        .nth(1)
        .and_then(|s| s.split("async fn vc_action_feedback").next())
        .expect("trace_shot 必须存在");
    assert!(
        trace.contains("blocked_focused_app(app)"),
        "追踪截图前必须再查遮蔽名单"
    );
    assert!(
        trace.contains("vc.blocked_app_skip") && trace.contains("return None"),
        "遮蔽应用不得留下追踪截图"
    );

    let feedback = src
        .split("async fn vc_action_feedback<R: tauri::Runtime>(")
        .nth(1)
        .and_then(|s| s.split("pub async fn tool_list_windows").next())
        .expect("vc_action_feedback 必须存在");
    assert!(
        feedback.contains("gate_app_with(app, app_name)"),
        "动作反馈截图前必须查遮蔽名单"
    );

    let list = src
        .split("pub async fn tool_list_windows<R: tauri::Runtime>(")
        .nth(1)
        .expect("tool_list_windows 必须存在");
    assert!(
        list.contains("blocked_apps_with(app)"),
        "窗口列表必须读取遮蔽名单并过滤"
    );
    assert!(
        list.contains("已隐藏"),
        "过滤掉的窗口数量必须向模型说明（避免它以为窗口不存在）"
    );
    let mouse = include_str!("mouse.rs");
    for anchor in [
        "super::gate_window(app, &wid)",
        "super::trace_shot(app, \"before\")",
        "super::trace_shot(app, \"after\")",
        "super::vc_action_feedback(",
    ] {
        assert!(
            mouse.contains(anchor),
            "ui_mouse 必须复用窗口 / 留痕截图 / 动作反馈的遮蔽名单拦截：缺 {anchor}"
        );
    }
}

/// 动作后截屏看图接线：反馈走内存直传（不落盘），模型能看图且本轮张数未用尽
/// 才附图；五个动作工具与批量终帧接入反馈，批量步骤和本地快车道关闭逐工具反馈。
#[test]
fn action_feedback_is_inline_and_wired_to_actions() {
    let src = include_str!("../bot_ui.rs");
    let feedback = src
        .split("async fn vc_action_feedback<R: tauri::Runtime>(")
        .nth(1)
        .and_then(|s| s.split("// ── 工具").next())
        .expect("vc_action_feedback 必须存在");
    for anchor in [
        "ensure_voice_shot_decision",
        "action_shot_available",
        "consume_action_shot",
        "context::action_feedback(",
        "VC_MAX_ACTION_SHOTS_PER_TURN",
    ] {
        assert!(
            feedback.contains(anchor),
            "动作反馈必须包含 {anchor}（视觉门控 / 额度 / 差分与终帧）"
        );
    }
    assert!(
        !feedback.contains("std::fs::write") && !feedback.contains("wm-ui-vc-settle"),
        "动作反馈截图必须内存直传，不得再落盘写 settle 文件"
    );
    let impl_src = src
        .split("impl VcActionFeedback {")
        .nth(1)
        .and_then(|s| s.split("/// 语音会话的动作后反馈").next())
        .expect("VcActionFeedback 实现必须存在");
    assert!(
        impl_src.contains("with_inline_images")
            && impl_src.contains("self.inline_images.is_empty()"),
        "动作反馈结果必须携带内存图片并在文本里提示模型看图"
    );
    let calls = src.matches("let fb = vc_action_feedback(").count();
    assert!(
        calls >= 5,
        "activate/click/type/key/scroll 五个动作都必须接动作反馈，实际 {calls} 处"
    );
    let mouse = include_str!("mouse.rs");
    assert!(
        mouse.contains("super::vc_action_feedback("),
        "ui_mouse 的 click / drag 必须接动作反馈（move 不附截图也不耗额度）"
    );
    let batch = include_str!("batch.rs");
    let exec = batch
        .split("async fn execute_step<R: tauri::Runtime>(")
        .nth(1)
        .and_then(|s| s.split("#[derive(Clone, Copy, PartialEq, Eq)]").next())
        .expect("execute_step 必须存在");
    for tool in [
        "tool_activate_window",
        "tool_ui_click",
        "tool_ui_type",
        "tool_ui_key",
        "tool_ui_scroll",
        "tool_ui_mouse",
    ] {
        let line = exec
            .lines()
            .find(|l| l.contains(tool))
            .unwrap_or_else(|| panic!("execute_step 必须调用 {tool}"));
        assert!(
            line.contains(", false)"),
            "批量步骤必须关闭逐工具反馈（{tool}）：{line}"
        );
    }
    assert!(
        batch.contains("any_success && crate::vc::is_vc_session(session_id)")
            && batch.contains("super::vc_action_feedback(")
            && batch.contains("fb.apply(&mut text)"),
        "批量结束必须对最后成功窗口附一次终帧反馈"
    );
    let fast = include_str!("../vc/fastpath.rs");
    let fast_prod = fast.split("#[cfg(test)]").next().expect("快车道生产段");
    assert!(
        fast_prod.contains("execute_tool_fast_path"),
        "本地快车道必须经 dispatch 统一入口执行（钩子 / 审计 / trace 与规则闸同一套）"
    );
    assert!(
        !fast_prod.contains("crate::bot::tool_activate_window(")
            && !fast_prod.contains("crate::bot::tool_ui_scroll("),
        "本地快车道不得直调桌面工具绕过 dispatch"
    );
    assert!(
        fast_prod.contains("None") && fast_prod.contains("turn: None"),
        "快车道不是模型轮次，trace 不得伪造 turn"
    );
}
