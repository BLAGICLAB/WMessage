//! ui_mouse 单测（独立测试子模块，与 `bot_chat/image_attach_tests.rs` 同形）。

use super::*;

fn node(title: &str, role: &str) -> UiNode {
    UiNode {
        id: "1:0.0".into(),
        role: role.into(),
        title: title.into(),
        description: String::new(),
        value: None,
        identifier: None,
        enabled: Some(true),
        position: Some((0.0, 0.0)),
        size: Some((10.0, 10.0)),
        depth: 0,
        actionable: true,
        is_password: false,
    }
}

fn window() -> UiWindow {
    UiWindow {
        id: "1:0".into(),
        app: "WeChat".into(),
        app_id: None,
        pid: 1,
        title: "聊天窗".into(),
        focused: true,
    }
}

#[test]
fn parse_mouse_request_validates_gestures_and_coordinates() {
    let ok = parse_mouse_request(&serde_json::json!({
        "windowId": "1:0", "gesture": "click", "x": 500, "y": 250
    }))
    .expect("合法 click 必须通过");
    assert_eq!(ok.gesture, UiMouseGesture::Click);
    assert_eq!(ok.button, UiMouseButton::Left, "未写 button 默认左键");
    assert_eq!(ok.count, 1, "未写 count 默认单击");
    assert_eq!((ok.x, ok.y), (500.0, 250.0));
    assert!(
        parse_mouse_request(&serde_json::json!({"windowId":"1:0","gesture":"click","x":1}))
            .is_err(),
        "缺 y 必须拒绝"
    );
    assert!(
        parse_mouse_request(&serde_json::json!({"windowId":"1:0","x":1,"y":1})).is_err(),
        "缺 gesture 必须拒绝"
    );
    assert!(
        parse_mouse_request(&serde_json::json!({"windowId":"1:0","gesture":"wheel","x":1,"y":1}))
            .is_err(),
        "手势白名单外必须拒绝"
    );
    assert!(
        parse_mouse_request(&serde_json::json!({"windowId":"1:0","gesture":"move","x":1001,"y":1}))
            .is_err(),
        "坐标超 0-1000 必须拒绝"
    );
    assert!(
        parse_mouse_request(
            &serde_json::json!({"windowId":"1:0","gesture":"move","x":"500","y":1})
        )
        .is_err(),
        "字符串坐标必须拒绝"
    );
    assert!(
        parse_mouse_request(
            &serde_json::json!({"windowId":"1:0","gesture":"drag","x":100,"y":100})
        )
        .is_err(),
        "drag 缺终点必须拒绝"
    );
    let drag = parse_mouse_request(&serde_json::json!({
        "windowId":"1:0","gesture":"drag","x":100,"y":100,"toX":800,"toY":700
    }))
    .expect("合法 drag 必须通过");
    assert_eq!((drag.to_x, drag.to_y), (Some(800.0), Some(700.0)));
    assert_eq!(
        drag.button,
        UiMouseButton::Left,
        "drag 未写 button 默认左键"
    );
    let right_drag = parse_mouse_request(&serde_json::json!({
        "windowId":"1:0","gesture":"drag","button":"right","x":100,"y":100,"toX":800,"toY":700
    }))
    .expect("右键拖拽必须通过");
    assert_eq!(right_drag.button, UiMouseButton::Right);
    let right = parse_mouse_request(&serde_json::json!({
        "windowId":"1:0","gesture":"click","button":"Right","count":2,"x":10,"y":20
    }))
    .expect("右键双击必须通过");
    assert_eq!(right.gesture, UiMouseGesture::Click);
    assert_eq!(right.button, UiMouseButton::Right);
    assert_eq!(right.count, 2);
    assert!(
        parse_mouse_request(&serde_json::json!({
            "windowId":"1:0","gesture":"click","button":"back","x":10,"y":20
        }))
        .is_err(),
        "按键白名单外必须拒绝"
    );
    for bad_count in [
        serde_json::json!(0),
        serde_json::json!(4),
        serde_json::json!(1.5),
    ] {
        assert!(
            parse_mouse_request(&serde_json::json!({
                "windowId":"1:0","gesture":"click","count":bad_count,"x":10,"y":20
            }))
            .is_err(),
            "count 非 1-3 整数必须拒绝：{bad_count}"
        );
    }
    let scroll = parse_mouse_request(&serde_json::json!({
        "windowId":"1:0","gesture":"scroll","x":500,"y":500,"direction":"Down","lines":9
    }))
    .expect("合法 scroll 必须通过");
    assert_eq!(scroll.gesture, UiMouseGesture::Scroll);
    assert_eq!(scroll.direction, Some(UiScrollDirection::Down));
    assert_eq!(scroll.lines, 9);
    let scroll_default = parse_mouse_request(&serde_json::json!({
        "windowId":"1:0","gesture":"scroll","x":500,"y":500,"direction":"up"
    }))
    .expect("缺省 lines 的 scroll 必须通过");
    assert_eq!(scroll_default.lines, 5, "scroll 未写 lines 默认 5 行");
    assert!(
        parse_mouse_request(&serde_json::json!({
            "windowId":"1:0","gesture":"scroll","x":500,"y":500
        }))
        .is_err(),
        "scroll 缺 direction 必须拒绝"
    );
    assert!(
        parse_mouse_request(&serde_json::json!({
            "windowId":"1:0","gesture":"scroll","x":500,"y":500,"direction":"left"
        }))
        .is_err(),
        "scroll 方向白名单外必须拒绝"
    );
    let edge = parse_mouse_request(&serde_json::json!({
        "windowId":"1:0","gesture":"move","x":0,"y":1000
    }))
    .expect("边界坐标 0 与 1000 必须通过");
    assert_eq!((edge.x, edge.y), (0.0, 1000.0));
}

#[test]
fn confirm_policy_follows_app_trust_vc_default_and_auto_approve() {
    let untitled = node("", "AXButton");
    let titled = node("草稿", "AXButton");
    let danger = node("发送", "AXButton");

    // 普通会话维持原口径：只看应用级信任名单
    for gesture in [
        UiMouseGesture::Move,
        UiMouseGesture::Click,
        UiMouseGesture::Drag,
        UiMouseGesture::Scroll,
    ] {
        assert_eq!(
            mouse_confirm_decision(true, false, false, gesture, Some(&titled)),
            (false, CONFIRM_REASON_GENERIC_DANGER),
            "普通会话可信应用 {gesture:?} 免确认"
        );
        assert_eq!(
            mouse_confirm_decision(true, false, false, gesture, Some(&danger)),
            (false, CONFIRM_REASON_GENERIC_DANGER),
            "普通会话不叠加语音不可逆底线：{gesture:?}"
        );
        assert_eq!(
            mouse_confirm_decision(false, false, false, gesture, Some(&titled)),
            (true, CONFIRM_REASON_UNTRUSTED_APP),
            "普通会话名单外 {gesture:?} 仍确认"
        );
    }

    // 语音会话默认「只留不可逆确认」：move 一律免确认；其余只对未信任应用与不可逆控件确认
    assert_eq!(
        mouse_confirm_decision(false, true, false, UiMouseGesture::Move, None),
        (false, CONFIRM_REASON_GENERIC_DANGER),
        "move 不操作应用内容，语音会话一律免确认"
    );
    assert_eq!(
        mouse_confirm_decision(true, true, false, UiMouseGesture::Move, None),
        (false, CONFIRM_REASON_GENERIC_DANGER)
    );
    assert_eq!(
        mouse_confirm_decision(true, true, false, UiMouseGesture::Scroll, None),
        (false, CONFIRM_REASON_GENERIC_DANGER),
        "可信应用 scroll 免确认（与 ui_scroll 同口径）"
    );
    assert_eq!(
        mouse_confirm_decision(false, true, false, UiMouseGesture::Scroll, None),
        (true, CONFIRM_REASON_UNTRUSTED_APP),
        "名单外应用 scroll 仍确认"
    );
    assert_eq!(
        mouse_confirm_decision(true, true, false, UiMouseGesture::Drag, None),
        (false, CONFIRM_REASON_GENERIC_DANGER),
        "可信应用 drag 不再一律确认"
    );
    assert_eq!(
        mouse_confirm_decision(false, true, false, UiMouseGesture::Drag, None),
        (true, CONFIRM_REASON_UNTRUSTED_APP),
        "名单外应用 drag 仍确认"
    );
    assert_eq!(
        mouse_confirm_decision(true, true, false, UiMouseGesture::Click, Some(&titled)),
        (false, CONFIRM_REASON_GENERIC_DANGER),
        "可信应用普通点击免确认"
    );
    assert_eq!(
        mouse_confirm_decision(true, true, false, UiMouseGesture::Click, Some(&untitled)),
        (false, CONFIRM_REASON_GENERIC_DANGER),
        "可信应用无标题控件不再单独确认"
    );
    assert_eq!(
        mouse_confirm_decision(true, true, false, UiMouseGesture::Click, None),
        (false, CONFIRM_REASON_GENERIC_DANGER),
        "可信应用未识别落点不单独确认"
    );
    assert_eq!(
        mouse_confirm_decision(true, true, false, UiMouseGesture::Click, Some(&danger)),
        (true, CONFIRM_REASON_IRREVERSIBLE_ACTION),
        "可信应用命中不可逆控件必须确认"
    );
    assert_eq!(
        mouse_confirm_decision(false, true, false, UiMouseGesture::Click, Some(&titled)),
        (true, CONFIRM_REASON_UNTRUSTED_APP),
        "名单外应用点击仍确认"
    );
    assert_eq!(
        mouse_confirm_decision(false, true, false, UiMouseGesture::Click, Some(&danger)),
        (true, CONFIRM_REASON_IRREVERSIBLE_ACTION),
        "不可逆动作优先于名单外原因"
    );

    // 设置开启「鼠标操作免确认」：语音会话内全部手势免确认（含不可逆与名单外应用）
    let cases: [(UiMouseGesture, Option<&UiNode>); 6] = [
        (UiMouseGesture::Move, None),
        (UiMouseGesture::Scroll, None),
        (UiMouseGesture::Drag, None),
        (UiMouseGesture::Click, Some(&titled)),
        (UiMouseGesture::Click, Some(&untitled)),
        (UiMouseGesture::Click, Some(&danger)),
    ];
    for trusted in [true, false] {
        for (gesture, hit) in &cases {
            assert_eq!(
                mouse_confirm_decision(trusted, true, true, *gesture, *hit),
                (false, CONFIRM_REASON_GENERIC_DANGER),
                "鼠标免确认开启后 trusted={trusted} {gesture:?} 不再弹确认"
            );
        }
    }
    assert_eq!(
        mouse_confirm_decision(false, true, true, UiMouseGesture::Click, None),
        (false, CONFIRM_REASON_GENERIC_DANGER)
    );
}

#[test]
fn parse_mouse_request_accepts_screen_mode_when_window_omitted() {
    let screen = parse_mouse_request(&serde_json::json!({
        "gesture": "click", "x": 990, "y": 30
    }))
    .expect("不传 windowId 走整屏坐标模式");
    assert!(screen.is_screen());
    assert_eq!(screen.audit_window(), "screen");
    for raw in [
        serde_json::json!("screen"),
        serde_json::json!(" SCREEN "),
        serde_json::json!(""),
    ] {
        let req = parse_mouse_request(&serde_json::json!({
            "windowId": raw, "gesture": "move", "x": 10, "y": 20
        }))
        .expect("screen / 空 windowId 也与缺省同口径");
        assert!(req.is_screen(), "windowId={raw} 应走整屏模式");
    }
    let win = parse_mouse_request(&serde_json::json!({
        "windowId": "1:0", "gesture": "move", "x": 10, "y": 20
    }))
    .expect("真实窗口 id 仍走窗口模式");
    assert_eq!(win.window_id.as_deref(), Some("1:0"));
    assert_eq!(win.audit_window(), "1:0");
    assert!(!win.is_screen());
    assert!(
        parse_mouse_request(&serde_json::json!({
            "windowId": 123, "gesture": "move", "x": 10, "y": 20
        }))
        .is_err(),
        "windowId 非字符串必须拒绝"
    );
}

fn screen_hits(start: Option<ScreenHit>, end: Option<ScreenHit>) -> ScreenHits {
    ScreenHits { start, end }
}

#[test]
fn screen_confirm_non_vc_always_asks() {
    let clock = ScreenHit {
        node: node("时钟", "AXMenuBarItem"),
        pid: 99,
        app: "控制中心".into(),
    };
    let hits = screen_hits(Some(clock.clone()), Some(clock));
    for gesture in [
        UiMouseGesture::Move,
        UiMouseGesture::Click,
        UiMouseGesture::Drag,
        UiMouseGesture::Scroll,
    ] {
        assert_eq!(
            screen_mouse_confirm_decision(false, false, gesture, &hits, true, true),
            (true, CONFIRM_REASON_SCREEN_TARGET),
            "普通会话整屏 {gesture:?} 保持一律确认"
        );
    }
}

#[test]
fn screen_confirm_vc_default_uses_hit_app_trust() {
    let send = ScreenHit {
        node: node("发送", "AXButton"),
        pid: 42,
        app: "WeChat".into(),
    };
    let clock = ScreenHit {
        node: node("时钟", "AXMenuBarItem"),
        pid: 99,
        app: "控制中心".into(),
    };
    let clock_hits = screen_hits(Some(clock.clone()), None);
    let send_hits = screen_hits(Some(send.clone()), None);
    let none_hits = screen_hits(None, None);

    assert_eq!(
        screen_mouse_confirm_decision(true, false, UiMouseGesture::Move, &clock_hits, false, false),
        (false, CONFIRM_REASON_GENERIC_DANGER),
        "语音会话整屏 move 一律免确认"
    );
    assert_eq!(
        screen_mouse_confirm_decision(true, false, UiMouseGesture::Click, &clock_hits, true, false),
        (false, CONFIRM_REASON_GENERIC_DANGER),
        "命中可信应用的普通整屏点击免确认"
    );
    assert_eq!(
        screen_mouse_confirm_decision(
            true,
            false,
            UiMouseGesture::Click,
            &clock_hits,
            false,
            false
        ),
        (true, CONFIRM_REASON_UNTRUSTED_APP),
        "命中未信任应用的整屏点击确认"
    );
    assert_eq!(
        screen_mouse_confirm_decision(true, false, UiMouseGesture::Click, &send_hits, true, false),
        (true, CONFIRM_REASON_IRREVERSIBLE_ACTION),
        "整屏点到不可逆控件即使应用可信也确认"
    );
    assert_eq!(
        screen_mouse_confirm_decision(true, false, UiMouseGesture::Click, &send_hits, false, false),
        (true, CONFIRM_REASON_IRREVERSIBLE_ACTION),
        "整屏点不可逆控件优先标不可逆原因"
    );
    assert_eq!(
        screen_mouse_confirm_decision(true, false, UiMouseGesture::Click, &none_hits, false, false),
        (true, CONFIRM_REASON_SCREEN_TARGET),
        "整屏命中未知时 fail-closed"
    );
    assert_eq!(
        screen_mouse_confirm_decision(
            true,
            false,
            UiMouseGesture::Scroll,
            &clock_hits,
            true,
            false
        ),
        (false, CONFIRM_REASON_GENERIC_DANGER)
    );
    assert_eq!(
        screen_mouse_confirm_decision(
            true,
            false,
            UiMouseGesture::Scroll,
            &clock_hits,
            false,
            false
        ),
        (true, CONFIRM_REASON_UNTRUSTED_APP)
    );
    assert_eq!(
        screen_mouse_confirm_decision(
            true,
            false,
            UiMouseGesture::Scroll,
            &none_hits,
            false,
            false
        ),
        (true, CONFIRM_REASON_SCREEN_TARGET)
    );
    let drag_both = screen_hits(Some(clock.clone()), Some(clock.clone()));
    assert_eq!(
        screen_mouse_confirm_decision(true, false, UiMouseGesture::Drag, &drag_both, true, true),
        (false, CONFIRM_REASON_GENERIC_DANGER),
        "起终点都在可信应用内的整屏拖拽免确认"
    );
    assert_eq!(
        screen_mouse_confirm_decision(true, false, UiMouseGesture::Drag, &drag_both, true, false),
        (true, CONFIRM_REASON_UNTRUSTED_APP),
        "整屏拖拽任一端未信任仍确认"
    );
    let drag_missing = screen_hits(Some(clock), None);
    assert_eq!(
        screen_mouse_confirm_decision(true, false, UiMouseGesture::Drag, &drag_missing, true, true),
        (true, CONFIRM_REASON_SCREEN_TARGET),
        "整屏拖拽终点命中未知时 fail-closed"
    );
}

#[test]
fn screen_confirm_vc_auto_approve_skips_all() {
    let send = ScreenHit {
        node: node("发送", "AXButton"),
        pid: 42,
        app: "WeChat".into(),
    };
    let hits = screen_hits(Some(send.clone()), Some(send));
    let none_hits = screen_hits(None, None);
    for gesture in [
        UiMouseGesture::Move,
        UiMouseGesture::Click,
        UiMouseGesture::Drag,
        UiMouseGesture::Scroll,
    ] {
        for trusted in [true, false] {
            assert_eq!(
                screen_mouse_confirm_decision(true, true, gesture, &hits, trusted, trusted),
                (false, CONFIRM_REASON_GENERIC_DANGER),
                "鼠标免确认开启后整屏 {gesture:?} 全部免确认"
            );
        }
    }
    assert_eq!(
        screen_mouse_confirm_decision(true, true, UiMouseGesture::Click, &none_hits, false, false),
        (false, CONFIRM_REASON_GENERIC_DANGER)
    );
}

#[test]
fn screen_hit_key_detects_target_changes() {
    let base = ScreenHit {
        node: node("时钟", "AXMenuBarItem"),
        pid: 9,
        app: "控制中心".into(),
    };
    let same = base.clone();
    assert_eq!(screen_hit_key(Some(&base)), screen_hit_key(Some(&same)));
    let mut other_pid = base.clone();
    other_pid.pid = 10;
    assert_ne!(
        screen_hit_key(Some(&base)),
        screen_hit_key(Some(&other_pid))
    );
    let mut other_title = base.clone();
    other_title.node.title = "别的控件".into();
    assert_ne!(
        screen_hit_key(Some(&base)),
        screen_hit_key(Some(&other_title))
    );
    assert_ne!(screen_hit_key(Some(&base)), screen_hit_key(None));
}

#[test]
fn confirm_detail_names_window_app_and_gesture() {
    let w = window();
    let base = || MouseRequest {
        window_id: Some("1:0".into()),
        gesture: UiMouseGesture::Click,
        button: UiMouseButton::Left,
        count: 1,
        direction: None,
        lines: DEFAULT_SCROLL_LINES,
        x: 500.0,
        y: 400.0,
        to_x: None,
        to_y: None,
    };
    let req = base();
    let detail = mouse_confirm_detail(&w, &req, Some(&node("发送", "AXButton")), false);
    assert!(
        detail.contains("聊天窗") && detail.contains("WeChat") && detail.contains("发送"),
        "详情要点名窗口 / 应用 / 命中控件：{detail}"
    );
    assert!(
        detail.contains("信任应用"),
        "未信任应用要提示名单入口：{detail}"
    );
    let drag = MouseRequest {
        gesture: UiMouseGesture::Drag,
        button: UiMouseButton::Left,
        to_x: Some(800.0),
        to_y: Some(200.0),
        ..base()
    };
    let detail = mouse_confirm_detail(&w, &drag, None, true);
    assert!(
        detail.contains("拖到") && detail.contains("800") && detail.contains("200"),
        "拖拽详情要带起终点：{detail}"
    );
    assert!(
        !detail.contains("信任应用"),
        "信任应用文案不带名单提示：{detail}"
    );
    // 整屏确认详情：未信任应用给信任入口提示，命中未知/普通会话按整屏保守提示
    let clock = ScreenHit {
        node: node("时钟", "AXMenuBarItem"),
        pid: 99,
        app: "控制中心".into(),
    };
    let screen_req = MouseRequest {
        window_id: None,
        gesture: UiMouseGesture::Click,
        button: UiMouseButton::Left,
        count: 1,
        direction: None,
        lines: DEFAULT_SCROLL_LINES,
        x: 990.0,
        y: 30.0,
        to_x: None,
        to_y: None,
    };
    let screen_detail = screen_confirm_detail(&screen_req, Some(&clock), None);
    assert!(
        screen_detail.contains("整屏坐标")
            && screen_detail.contains("控制中心")
            && screen_detail.contains("时钟"),
        "整屏确认详情要点名命中应用与控件：{screen_detail}"
    );
    assert!(
        !screen_detail.contains("信任应用"),
        "普通会话整屏确认无信任入口提示：{screen_detail}"
    );
    let trust_detail = screen_confirm_detail(&screen_req, Some(&clock), Some("控制中心"));
    assert!(
        trust_detail.contains("信任应用")
            && trust_detail.contains("始终信任")
            && trust_detail.contains("应用「控制中心」不在信任名单"),
        "语音会话未信任应用的整屏确认要提示信任入口：{trust_detail}"
    );
    let end_untrusted = screen_confirm_detail(&screen_req, Some(&clock), Some("备忘录"));
    assert!(
        end_untrusted.contains("应用「备忘录」不在信任名单"),
        "drag 终点未信任时提示的必须是终点应用而不是起点命中：{end_untrusted}"
    );
    let unknown_detail = screen_confirm_detail(&screen_req, None, None);
    assert!(
        unknown_detail.contains("整屏坐标操作每次都要确认") && !unknown_detail.contains("信任应用"),
        "命中未知时不给始终信任提示：{unknown_detail}"
    );
    let send_hit = ScreenHit {
        node: node("发送", "AXButton"),
        pid: 42,
        app: "WeChat".into(),
    };
    let text = screen_mouse_success_text(&screen_req, Some(&send_hit), None, None);
    assert!(
        text.starts_with("已点击屏幕坐标"),
        "保留 claims 前缀：{text}"
    );
    assert!(text.contains("WeChat") && text.contains("发送"), "{text}");
    let drag = MouseRequest {
        gesture: UiMouseGesture::Drag,
        to_x: Some(900.0),
        to_y: Some(100.0),
        ..screen_req
    };
    let text = screen_mouse_success_text(&drag, None, None, None);
    assert!(text.contains("已拖动") && text.contains("900"), "{text}");
    let right_double = MouseRequest {
        button: UiMouseButton::Right,
        count: 2,
        ..base()
    };
    let detail = mouse_confirm_detail(&w, &right_double, None, true);
    assert!(
        detail.contains("右键 2 连击") && detail.contains("500") && detail.contains("400"),
        "右键双击详情要说明按键与连击：{detail}"
    );
    let scroll = MouseRequest {
        gesture: UiMouseGesture::Scroll,
        direction: Some(UiScrollDirection::Down),
        lines: 7,
        ..base()
    };
    let detail = mouse_confirm_detail(&w, &scroll, None, true);
    assert!(
        detail.contains("向下滚动 7 行"),
        "滚轮详情要带方向与行数：{detail}"
    );
    assert_eq!(click_verb(UiMouseButton::Left, 1), "点击");
    assert_eq!(click_verb(UiMouseButton::Left, 2), "双击");
    assert_eq!(click_verb(UiMouseButton::Middle, 1), "中键点击");
}

/// 手势视觉状态与前端光标浮窗的类名契约（右键 / 中键 / 滚轮方向）
#[test]
fn gesture_visual_states_match_cursor_overlay_contract() {
    assert_eq!(click_state(UiMouseButton::Left), "click");
    assert_eq!(click_state(UiMouseButton::Right), "right-click");
    assert_eq!(click_state(UiMouseButton::Middle), "middle-click");
    assert_eq!(scroll_state(UiScrollDirection::Up), "scroll-up");
    assert_eq!(scroll_state(UiScrollDirection::Down), "scroll-down");
}

#[test]
fn mouse_foreground_verdict_is_fail_closed() {
    assert!(mouse_foreground_verdict(Ok(true)).is_ok());
    assert!(mouse_foreground_verdict(Ok(false)).is_err());
    assert!(mouse_foreground_verdict(Err("读不到前台".into())).is_err());
}

#[test]
fn mouse_tool_uses_gates_and_overlay() {
    let src = include_str!("mouse.rs");
    for needle in [
        "gate_enabled(app)",
        "super::gate_window(app, &wid)",
        "gate_dangerous(",
        "gate_window_unchanged(&wid, &w)",
        "consume_mutating(session_id)",
        "restore_foreground_after_confirm(&wid_for_blocking)",
        "with_inject_lock(",
        "foreground_verdict",
        "trace_shot(app, \"before\")",
        "trace_shot(app, \"after\")",
        "vc_action_feedback(",
        "voice::cursor::begin(",
        "voice::cursor::move_to(",
        "voice::cursor::set_state(",
        "voice::cursor::finish(",
        "press_button_at(",
        "release_button_at(",
        "drag_button_to(",
        "scroll_at(",
        "click_state(",
        "scroll_state(",
        "tool_ui_mouse_screen(app, &req, interactive, session_id)",
        "primary_screen_frame(",
        "screen_hit_test(",
        "screen_gate_hits(",
        "verify_screen_point(",
        "screen_mouse_confirm_decision(",
        "CONFIRM_REASON_SCREEN_TARGET",
    ] {
        assert!(src.contains(needle), "ui_mouse 必须接上 {needle}");
    }
    let screen = src
        .split("async fn tool_ui_mouse_screen")
        .nth(1)
        .expect("整屏坐标入口必须存在");
    for forbidden in [
        "gate_window(",
        "gate_window_unchanged(",
        "window_is_foreground(",
        "restore_foreground_after_confirm(",
        "vc_action_feedback(",
    ] {
        assert!(
            !screen.contains(forbidden),
            "整屏坐标模式不应依赖窗口闸 / 前台校验 / 窗口级反馈：{forbidden}"
        );
    }
    assert!(
        src.contains(
            "let auto_approve = vc && crate::voice::hotkey::mouse_auto_approve_enabled(app);"
        ),
        "语音会话必须读取鼠标操作免确认开关"
    );
    assert!(
        src.contains("action_is_irreversible(&node_action_text("),
        "click 命中不可逆控件必须走语音确认底线"
    );
    assert!(
        src.contains("super::app_name_is_trusted(app, &h.app)"),
        "整屏命中应用必须按信任名单判定"
    );
    assert!(
        src.contains("crate::bot_slash::TrustAppTarget::new(name, name)"),
        "整屏未信任应用的确认卡必须提供始终信任目标"
    );
    assert!(
        src.contains(
            "let side_effect = matches!(req.gesture, UiMouseGesture::Click | UiMouseGesture::Drag);"
        ),
        "只有 click / drag 扣预算与留前后追踪截图（move / scroll 不计）"
    );
    assert!(
        src.contains("let wants_feedback = side_effect || req.gesture == UiMouseGesture::Scroll;"),
        "click / drag / scroll 都要接动作反馈"
    );
    assert!(
        src.contains("resolve_hit_semantic(")
            && src.contains("crate::ui::inspect_tree(&wid, 16, 2000)"),
        "无标签容器命中必须读窗口树做语义解析"
    );
}

fn boxed_node(
    tit: &str,
    role: &str,
    actionable: bool,
    position: (f64, f64),
    size: (f64, f64),
) -> UiNode {
    UiNode {
        id: "1:0.1".into(),
        role: role.into(),
        title: tit.into(),
        description: String::new(),
        value: None,
        identifier: None,
        enabled: Some(true),
        position: Some(position),
        size: Some(size),
        depth: 1,
        actionable,
        is_password: false,
    }
}

#[test]
fn unlabeled_container_detection() {
    let container = boxed_node("", "AXGroup", false, (0.0, 0.0), (100.0, 100.0));
    assert!(is_unlabeled_container(&container), "无标题非可交互容器");
    let mut blank_desc = container.clone();
    blank_desc.description = "  ".into();
    blank_desc.value = Some("".into());
    assert!(
        is_unlabeled_container(&blank_desc),
        "空白描述/取值也算无标签"
    );
    let actionable = boxed_node("", "AXButton", true, (0.0, 0.0), (100.0, 100.0));
    assert!(
        !is_unlabeled_container(&actionable),
        "可交互无标题按钮不是容器"
    );
    let titled = boxed_node("提交", "AXGroup", false, (0.0, 0.0), (100.0, 100.0));
    assert!(!is_unlabeled_container(&titled), "有标题的容器不算");
    let valued = boxed_node("", "AXStaticText", false, (0.0, 0.0), (100.0, 100.0));
    assert!(!is_unlabeled_container(&UiNode {
        value: Some("加载更多".into()),
        ..valued
    }));
}

#[test]
fn resolve_hit_semantic_prefers_actionable_then_smallest_area() {
    let probe = boxed_node("", "AXGroup", false, (0.0, 0.0), (200.0, 200.0));
    let point = (100.0, 100.0);
    // 大容器（有标题）> 小非可交互文本 > 可交互按钮：优先可交互控件
    let page = boxed_node("设置页", "AXGroup", false, (0.0, 0.0), (200.0, 200.0));
    let text = boxed_node("登录", "AXStaticText", false, (80.0, 80.0), (40.0, 40.0));
    let button = boxed_node("登录", "AXButton", true, (60.0, 60.0), (80.0, 80.0));
    let resolved =
        resolve_hit_semantic(&probe, point, &[page.clone(), text.clone(), button.clone()])
            .expect("应解析到可交互按钮");
    assert_eq!(resolved.role, "AXButton");
    assert_eq!(resolved.title, "登录");
    // 同类多个可交互控件：取面积最小（最具体）
    let big_btn = boxed_node("卡片", "AXLink", true, (0.0, 0.0), (200.0, 200.0));
    let small_btn = boxed_node("详情", "AXButton", true, (90.0, 90.0), (20.0, 20.0));
    let resolved = resolve_hit_semantic(&probe, point, &[big_btn, small_btn]).expect("取小按钮");
    assert_eq!(resolved.title, "详情");
    // 只有非可交互文本：仍解析（可读名进入确认材料），且可读名补进 title
    let mut via_value = boxed_node("", "AXStaticText", false, (90.0, 90.0), (20.0, 20.0));
    via_value.value = Some("删除账号".into());
    let resolved = resolve_hit_semantic(&probe, point, &[page, via_value]).expect("退回带名文本");
    assert_eq!(
        resolved.title, "删除账号",
        "可读名补进 title 供确认口径判定"
    );
    assert!(
        action_is_irreversible(&node_action_text(&resolved)),
        "补名后不可逆词表能命中「删除」"
    );
}

#[test]
fn resolve_hit_semantic_keeps_conservative_fallback() {
    let probe = boxed_node("", "AXGroup", false, (0.0, 0.0), (200.0, 200.0));
    let point = (100.0, 100.0);
    // 不包含落点的带名控件不采纳
    let outside = boxed_node("别处按钮", "AXButton", true, (300.0, 300.0), (50.0, 50.0));
    assert!(
        resolve_hit_semantic(&probe, point, &[outside]).is_none(),
        "落点外候选不采纳"
    );
    // 缺位置/尺寸的节点不采纳
    let mut no_rect = boxed_node("无几何", "AXButton", true, (0.0, 0.0), (10.0, 10.0));
    no_rect.position = None;
    assert!(resolve_hit_semantic(&probe, point, &[no_rect]).is_none());
    // 有标题的非容器命中不做解析（保持原命中：不拿别的控件顶替）
    let titled = boxed_node("按钮", "AXButton", true, (90.0, 90.0), (20.0, 20.0));
    assert!(
        resolve_hit_semantic(&titled, point, std::slice::from_ref(&titled)).is_none(),
        "非无标签容器不做语义替换"
    );
}

/// 回归（VC-23）：整屏命中读取失败时，落点在本应用窗口上按自身窗口拒绝提示，
/// 其余错误保持读取失败错误；命中读取入口与注入前复核都要走这条分类。
#[test]
fn screen_hit_failure_classifies_own_window_denial() {
    let own = screen_hit_failure("整屏坐标命中读取失败（AXError CannotComplete）", true);
    assert_eq!(
        own.status,
        crate::bot::registry::ToolStatus::Denied,
        "自身窗口落点应按拒绝处理，而不是工具执行错误"
    );
    assert_eq!(own.text, OWN_WINDOW_SCREEN_DENIED);
    let other = screen_hit_failure("整屏坐标命中读取失败（AXError(-25208)）", false);
    assert_eq!(other.status, crate::bot::registry::ToolStatus::Error);
    assert!(
        other.text.starts_with("读取整屏落点命中失败："),
        "非自身窗口错误保持原读取失败提示：{}",
        other.text
    );
    let src = include_str!("mouse.rs");
    let hits = src
        .split("async fn screen_hits_for")
        .nth(1)
        .and_then(|s| s.split("fn screen_gate_hit").next())
        .expect("screen_hits_for 必须存在");
    assert!(
        hits.contains("screen_hit_failure_at("),
        "整屏命中读取失败必须按自身窗口分类后再报错"
    );
    let verify = src
        .split("fn verify_screen_point")
        .nth(1)
        .and_then(|s| s.split("fn click_state").next())
        .expect("verify_screen_point 必须存在");
    assert!(
        verify.contains("screen_hit_failure_at("),
        "注入前落点复核命中读取失败同样要区分自身窗口"
    );
}
