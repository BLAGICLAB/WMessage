// edit_task 排期（planStart / planEnd）读写纯函数测试

use super::*;

fn card(plan_start: Option<&str>, plan_end: Option<&str>) -> crate::db::Task {
    crate::db::Task {
        plan_start: plan_start.map(|s| s.to_string()),
        plan_end: plan_end.map(|s| s.to_string()),
        parent_id: None,
        id: "id-plan".to_string(),
        title: "排期卡".to_string(),
        due: None,
        note: None,
        tags: None,
        files: None,
        column: TaskStatus::Todo,
        subtasks: None,
        completed_at: None,
        created_at: None,
        archived: None,
        deleted_at: None,
        collapsed: None,
        order: None,
        updated_at: None,
        bot_assigned: None,
        assignee: None,
        result: None,
        depends_on: None,
        model: None,
        owner_id: None,
        expected_updated_at: None,
    }
}

/// 没传排期参数 = 不动卡：RMW 写回时原排期必须原样保留（否则模型改个备注
/// 就把用户的周网格块抹了）。
#[test]
fn plan_args_absent_keeps_existing_window() {
    let mut t = card(Some("2026-12-08T09:00"), Some("2026-12-08T10:00"));
    let r = apply_plan_args(&mut t, &serde_json::json!({ "note": "改备注" }));
    assert_eq!(r, Ok(None));
    assert_eq!(t.plan_start.as_deref(), Some("2026-12-08T09:00"));
    assert_eq!(t.plan_end.as_deref(), Some("2026-12-08T10:00"));
}

#[test]
fn plan_args_write_pair_and_report_change() {
    let mut t = card(None, None);
    let r = apply_plan_args(
        &mut t,
        &serde_json::json!({ "planStart": "2026-12-08T09:00", "planEnd": "2026-12-08T10:30" }),
    );
    assert_eq!(r, Ok(Some("排期")));
    assert_eq!(t.plan_start.as_deref(), Some("2026-12-08T09:00"));
    assert_eq!(t.plan_end.as_deref(), Some("2026-12-08T10:30"));
}

/// 只给开始时间 → 按默认 60 分钟自动算结束，且**覆盖**卡上原有结束（用户说的是
/// 「排到 9 点」，旧结束是上一次排期的残留，合并会留下说不通的窗口）。回执标签
/// 点明结束是算出来的。
#[test]
fn plan_args_start_only_defaults_to_60_minutes() {
    let mut t = card(Some("2026-12-08T09:00"), Some("2026-12-08T10:00"));
    let r = apply_plan_args(
        &mut t,
        &serde_json::json!({ "planStart": "2026-12-08T14:00" }),
    );
    assert_eq!(r, Ok(Some("排期（结束时间按默认 60 分钟计算）")));
    assert_eq!(t.plan_start.as_deref(), Some("2026-12-08T14:00"));
    assert_eq!(t.plan_end.as_deref(), Some("2026-12-08T15:00"));
}

/// 默认时长跨午夜照实算（网格会把溢出 18:00 的部分折进次日渲染），不夹制——
/// 夹制会悄悄改掉用户给的时间。
#[test]
fn plan_args_start_only_default_crosses_midnight() {
    let mut t = card(None, None);
    let r = apply_plan_args(
        &mut t,
        &serde_json::json!({ "planStart": "2026-12-08T23:30" }),
    );
    assert_eq!(r, Ok(Some("排期（结束时间按默认 60 分钟计算）")));
    assert_eq!(t.plan_start.as_deref(), Some("2026-12-08T23:30"));
    assert_eq!(t.plan_end.as_deref(), Some("2026-12-09T00:30"));
}

/// 开始给了、结束传空串 = 没给结束，仍走默认 60 分钟（不是清除）。
#[test]
fn plan_args_empty_end_falls_back_to_default() {
    let mut t = card(None, None);
    let r = apply_plan_args(
        &mut t,
        &serde_json::json!({ "planStart": "2026-12-08T09:00", "planEnd": "" }),
    );
    assert_eq!(r, Ok(Some("排期（结束时间按默认 60 分钟计算）")));
    assert_eq!(t.plan_end.as_deref(), Some("2026-12-08T10:00"));
}

#[test]
fn plan_args_empty_strings_clear_both() {
    let mut t = card(Some("2026-12-08T09:00"), Some("2026-12-08T10:00"));
    let r = apply_plan_args(
        &mut t,
        &serde_json::json!({ "planStart": "", "planEnd": "  " }),
    );
    assert_eq!(r, Ok(Some("排期")));
    assert_eq!(t.plan_start, None);
    assert_eq!(t.plan_end, None);
}

/// 格式与 task_patch 同口径（db::tasks::plan_time_format_error）：
/// 半截值 / 越界 / 空格分隔 / 只给日期都拒，拒因点明合法格式。
#[test]
fn plan_args_reject_bad_format() {
    for bad in [
        "2026-12-08 09:00",
        "2026-12-08",
        "2026-12",
        "2026-02-31T09:00",
        "2026-12-08T25:00",
        "明天下午",
    ] {
        let mut t = card(None, None);
        let err = apply_plan_args(
            &mut t,
            &serde_json::json!({ "planStart": bad, "planEnd": "2026-12-08T10:00" }),
        )
        .unwrap_err();
        assert!(
            err.contains("YYYY-MM-DDTHH:mm"),
            "拒因要点明合法格式（{bad}）：{err}"
        );
        // 拒写不留半写状态
        assert_eq!(t.plan_start, None, "{bad} 不应写进 plan_start");
        assert_eq!(t.plan_end, None, "{bad} 不应写进 plan_end");
    }
}

/// 类型错也响亮拒：静默当「没传」会让模型以为改成了。
#[test]
fn plan_args_reject_non_string() {
    let mut t = card(None, None);
    let err = apply_plan_args(&mut t, &serde_json::json!({ "planStart": 20261208 })).unwrap_err();
    assert!(err.contains("必须是字符串"), "{err}");
    assert_eq!(t.plan_start, None);
}

/// 结束必须晚于开始：相等与反向都拒（周网格对反向窗口不画块）。
#[test]
fn plan_args_reject_end_not_after_start() {
    for (s, e) in [
        ("2026-12-08T09:00", "2026-12-08T09:00"),
        ("2026-12-08T10:00", "2026-12-08T09:00"),
    ] {
        let mut t = card(None, None);
        let err = apply_plan_args(&mut t, &serde_json::json!({ "planStart": s, "planEnd": e }))
            .unwrap_err();
        assert!(err.contains("结束必须晚于开始"), "{s}~{e}：{err}");
    }
}

/// 只有结束时间 → 拒，且拒因要模型**先问用户**要开始时间（不拿卡上现值去凑：
/// 用户没说要从几点开始，凑出来的窗口是猜的）。
#[test]
fn plan_args_end_only_asks_for_start() {
    let mut t = card(Some("2026-12-08T09:00"), Some("2026-12-08T10:00"));
    let err = apply_plan_args(
        &mut t,
        &serde_json::json!({ "planEnd": "2026-12-08T11:00" }),
    )
    .unwrap_err();
    assert!(err.contains("planStart"), "{err}");
    assert!(err.contains("向用户确认"), "拒因要指向问用户：{err}");
    // 拒写不留半写状态
    assert_eq!(t.plan_start.as_deref(), Some("2026-12-08T09:00"));
    assert_eq!(t.plan_end.as_deref(), Some("2026-12-08T10:00"));
}

/// 只传一个空串不是清除（模型漏一个键就静默清了排期）——拒因给两种合法用法。
#[test]
fn plan_args_single_empty_string_is_not_clear() {
    let mut t = card(Some("2026-12-08T09:00"), Some("2026-12-08T10:00"));
    let err = apply_plan_args(&mut t, &serde_json::json!({ "planStart": "" })).unwrap_err();
    assert!(err.contains("都传空串"), "{err}");
    assert_eq!(t.plan_start.as_deref(), Some("2026-12-08T09:00"));
    assert_eq!(t.plan_end.as_deref(), Some("2026-12-08T10:00"));
}

/// 排期现状文案三态：未排期 / 完整窗口 / 半边残缺（task_patch 允许单边清空，
/// 库里可能存着半边排期——照实说，不替它补齐）。
#[test]
fn plan_status_text_covers_three_states() {
    assert_eq!(plan_status_text(&card(None, None)), "未排期");
    assert_eq!(
        plan_status_text(&card(Some("2026-12-08T09:00"), Some("2026-12-08T10:00"))),
        "2026-12-08T09:00 ~ 2026-12-08T10:00"
    );
    assert!(plan_status_text(&card(Some("2026-12-08T09:00"), None)).contains("缺结束"));
    assert!(plan_status_text(&card(None, Some("2026-12-08T10:00"))).contains("缺开始"));
}

/// schema 必须把两个排期参数暴露给模型，且不进 required（都是可选）。
#[test]
fn edit_task_schema_exposes_plan_params() {
    let v: serde_json::Value = serde_json::from_str(crate::bot::registry::SCHEMA_EDIT_TASK)
        .expect("SCHEMA_EDIT_TASK 必须是合法 JSON");
    let props = v
        .pointer("/function/parameters/properties")
        .and_then(|p| p.as_object())
        .expect("edit_task schema 必须有 properties");
    for key in ["planStart", "planEnd"] {
        let p = props.get(key).unwrap_or_else(|| panic!("缺 {key} 参数"));
        assert_eq!(p["type"], "string", "{key} 应为 string");
        assert!(
            p["description"]
                .as_str()
                .unwrap_or_default()
                .contains("YYYY-MM-DDTHH:mm"),
            "{key} 描述要写明合法格式"
        );
    }
    let required: Vec<&str> = v
        .pointer("/function/parameters/required")
        .and_then(|r| r.as_array())
        .map(|a| a.iter().filter_map(|x| x.as_str()).collect())
        .unwrap_or_default();
    assert!(!required.contains(&"planStart") && !required.contains(&"planEnd"));
    // 只读查询入口要写在工具描述里，否则模型不知道「不传修改字段」能查排期
    let desc = v["function"]["description"].as_str().unwrap_or_default();
    assert!(
        desc.contains("只读查询"),
        "工具描述要点明只读查询排期：{desc}"
    );
}

/// 接线层源码守卫：`tool_edit_task` 是 `AppHandle<Wry>` 专用签名，测试里的
/// `MockRuntime` 句柄进不去，真实工具跑不起来（要跑得把 7 个工具签名泛型化，
/// 超出本次改动范围）。纯函数层已由上面各条覆盖，这里锁住那几行接线不被摘掉：
/// 排期应用器必须在「没有可修改的字段」判空**之前**调用，且只读分支必须走 denied。
#[test]
fn tool_edit_task_wiring_is_intact() {
    let src = include_str!("task.rs");
    let start = src
        .find("pub(crate) async fn tool_edit_task(")
        .expect("task.rs 里有 tool_edit_task");
    let end = src[start..]
        .find("pub(crate) async fn tool_add_subtask(")
        .map(|i| start + i)
        .expect("tool_edit_task 之后是 tool_add_subtask");
    let body = &src[start..end];

    let apply = body
        .find("apply_plan_args(&mut next, &v)")
        .expect("tool_edit_task 必须调用 apply_plan_args——排期参数否则被静默丢弃");
    let empty_check = body
        .find("if changed.is_empty()")
        .expect("tool_edit_task 必须保留「没有可修改的字段」判空");
    assert!(
        apply < empty_check,
        "排期应用器要在判空之前调用：晚于判空则「只传排期」会被当成没改任何字段"
    );

    // 只读分支（判空 → prepare_for_upsert 之间）必须是 denied，不能是 ok：
    // ok 会让幻觉守卫记成「动过手」，模型随后可谎称已排期。
    let readonly = &body[empty_check..];
    let readonly = &readonly[..readonly
        .find("prepare_for_upsert")
        .expect("判空之后应接 prepare_for_upsert")];
    assert!(
        readonly.contains("ToolResult::denied("),
        "只读分支必须走 denied：{readonly}"
    );
    assert!(
        !readonly.contains("ToolResult::ok("),
        "只读分支不得走 ok（幻觉守卫会记成动过手）：{readonly}"
    );
    assert!(
        readonly.contains("plan_status_text(&task)"),
        "只读回执要带上当前排期，且读的是定位到的原卡 task"
    );
}
