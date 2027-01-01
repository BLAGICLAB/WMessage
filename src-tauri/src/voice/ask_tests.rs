//! 语音作答提问卡的独立测试子模块（解析纯函数 + 登记/作答/审计）。

use super::*;
use tauri::Manager;

fn opts(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_string()).collect()
}

fn mock_app() -> AppHandle<tauri::test::MockRuntime> {
    let app = tauri::test::mock_app();
    app.manage(crate::app_state::AppState::default());
    app.handle().clone()
}

fn warm_db(handle: &AppHandle<tauri::test::MockRuntime>) {
    let _g = crate::db::lock_db_write();
    drop(crate::db::open_db(handle).expect("warm-up 开库"));
}

fn seed_notification(
    handle: &AppHandle<tauri::test::MockRuntime>,
    qid: &str,
    options: &[&str],
    assumption: &str,
) -> Result<(), String> {
    let _g = crate::db::lock_db_write();
    let conn = crate::db::open_db(handle).map_err(|e| e.to_string())?;
    crate::notifications::notif_insert(
        &conn,
        &crate::ask_engine::question_notif_id(qid),
        crate::notifications::KIND_TASK_QUESTION,
        "任务卡提问",
        "选哪个方案？",
        &serde_json::json!({
            "questionId": qid,
            "taskId": "t1",
            "nodeTitle": "写初稿",
            "question": "选哪个方案？",
            "options": options,
            "assumption": assumption,
        }),
    )
    .map(|_| ())
}

fn log_text(handle: &AppHandle<tauri::test::MockRuntime>) -> String {
    std::fs::read_to_string(crate::db::data_dir(handle).join("bot.log")).unwrap_or_default()
}

fn audit_lines_with(handle: &AppHandle<tauri::test::MockRuntime>, needle: &str) -> Vec<String> {
    log_text(handle)
        .lines()
        .filter(|line| line.contains(needle))
        .map(str::to_string)
        .collect()
}

#[test]
fn parse_labels_ordinals_text_and_assume() {
    let three = opts(&["甲", "乙", "丙"]);
    for input in ["A", "a", "选 a", "选A吧", "A 选项", "选项a"] {
        assert_eq!(
            parse_voice_ask_reply(input, &three),
            VoiceAskMatch::Option {
                index: 0,
                kind: VoiceAskMatchKind::Label
            },
            "字母 A 应选第 0 项：{input:?}"
        );
    }
    assert_eq!(
        parse_voice_ask_reply("B", &three),
        VoiceAskMatch::Option {
            index: 1,
            kind: VoiceAskMatchKind::Label
        }
    );
    assert_eq!(
        parse_voice_ask_reply("C", &three),
        VoiceAskMatch::Option {
            index: 2,
            kind: VoiceAskMatchKind::Label
        }
    );
    let four = opts(&["甲", "乙", "丙", "丁"]);
    assert_eq!(
        parse_voice_ask_reply("D", &four),
        VoiceAskMatch::Option {
            index: 3,
            kind: VoiceAskMatchKind::Label
        }
    );

    for input in [
        "第二个",
        "第2个",
        "第 2 个",
        "第 2 项",
        "第 2 个选项",
        "选第 2 个",
        "二",
        "选第二个",
        "第二项",
        "第二个选项",
        "第2项",
    ] {
        assert_eq!(
            parse_voice_ask_reply(input, &three),
            VoiceAskMatch::Option {
                index: 1,
                kind: VoiceAskMatchKind::Ordinal
            },
            "序号 2 应选第 1 项：{input:?}"
        );
    }
    for input in [
        "第一个",
        "第1个",
        "第 1 个",
        "第 1 项",
        "第 1 个选项",
        "第 1",
        "1",
        "一",
        "选项一",
        "第一个选项",
    ] {
        assert_eq!(
            parse_voice_ask_reply(input, &three),
            VoiceAskMatch::Option {
                index: 0,
                kind: VoiceAskMatchKind::Ordinal
            },
            "序号 1 应选第 0 项：{input:?}"
        );
    }
    assert_eq!(
        parse_voice_ask_reply("第四个", &four),
        VoiceAskMatch::Option {
            index: 3,
            kind: VoiceAskMatchKind::Ordinal
        }
    );
    assert_eq!(
        parse_voice_ask_reply("请选第一个，谢谢", &opts(&["甲", "乙"])),
        VoiceAskMatch::Option {
            index: 0,
            kind: VoiceAskMatchKind::Ordinal
        },
        "客套前后缀应在归一阶段剥掉"
    );

    let allow = opts(&["允许", "不允许"]);
    for input in ["允许", "选允许"] {
        assert_eq!(
            parse_voice_ask_reply(input, &allow),
            VoiceAskMatch::Option {
                index: 0,
                kind: VoiceAskMatchKind::Text
            },
            "选项原文精确匹配：{input:?}"
        );
    }
    assert_eq!(
        parse_voice_ask_reply("不允许", &allow),
        VoiceAskMatch::Option {
            index: 1,
            kind: VoiceAskMatchKind::Text
        }
    );
    assert_eq!(
        parse_voice_ask_reply("请选不允许，谢谢", &allow),
        VoiceAskMatch::Option {
            index: 1,
            kind: VoiceAskMatchKind::Text
        }
    );

    for input in [
        "按假设继续",
        "按假设",
        "按你的假设继续",
        "跳过",
        "跳过这题",
        "忽略",
        "你决定",
        "默认",
        "assume",
        "skip",
        "ignore",
    ] {
        assert_eq!(
            parse_voice_ask_reply(input, &three),
            VoiceAskMatch::Assume,
            "假设短语整句命中：{input:?}"
        );
    }
}

#[test]
fn parse_reports_out_of_range_no_match_and_empty() {
    let three = opts(&["甲", "乙", "丙"]);
    assert_eq!(
        parse_voice_ask_reply("D", &three),
        VoiceAskMatch::Unclear {
            reason: "out_of_range"
        },
        "3 个选项说 D 判越界"
    );
    let four = opts(&["甲", "乙", "丙", "丁"]);
    assert_eq!(
        parse_voice_ask_reply("第五个", &four),
        VoiceAskMatch::Unclear {
            reason: "out_of_range"
        }
    );
    assert_eq!(
        parse_voice_ask_reply("E", &four),
        VoiceAskMatch::Unclear { reason: "no_match" },
        "字母只认 a-d，不猜 e 或同音字"
    );
    for input in ["打开备忘录", "现在几点", "取消", "算了"] {
        assert_eq!(
            parse_voice_ask_reply(input, &three),
            VoiceAskMatch::Unclear { reason: "no_match" },
            "无关话不命中：{input:?}"
        );
    }
    for input in ["", "   ", "。。。", "！？"] {
        assert_eq!(
            parse_voice_ask_reply(input, &three),
            VoiceAskMatch::Unclear { reason: "empty" },
            "空或纯标点判空：{input:?}"
        );
    }
    assert_eq!(
        parse_voice_ask_reply("A", &[]),
        VoiceAskMatch::Unclear {
            reason: "out_of_range"
        },
        "无选项时字母没有可落到的下标"
    );
}

#[test]
fn parse_prefers_full_option_text_and_first_duplicate() {
    let prefixed = opts(&["微信", "用微信"]);
    assert_eq!(
        parse_voice_ask_reply("用微信", &prefixed),
        VoiceAskMatch::Option {
            index: 1,
            kind: VoiceAskMatchKind::Text
        },
        "整句恰为选项原文时不得被前缀剥离改成另一项"
    );
    let duplicated = opts(&["是", "否", "是"]);
    assert_eq!(
        parse_voice_ask_reply("是", &duplicated),
        VoiceAskMatch::Option {
            index: 0,
            kind: VoiceAskMatchKind::Text
        },
        "重复选项文本取第一个"
    );
    assert_eq!(
        parse_voice_ask_reply("选方案", &opts(&["方案", "甲方案"])),
        VoiceAskMatch::Option {
            index: 0,
            kind: VoiceAskMatchKind::Text
        }
    );
}

#[test]
fn register_requires_active_voice_turn_and_guard_clears() {
    let _tracker = super::super::tracker_test_lock();
    let sid = "ask-reg-sess";
    let no_voice = register(sid, "ask-reg-q0", VoiceAskSource::User, &opts(&["甲"]));
    assert!(
        !has_pending_for_session(sid),
        "无在途语音回合（普通聊天/任务卡）不得登记"
    );
    drop(no_voice);

    let fence = super::super::VoiceTurnFence::bind("ask-reg-turn", sid);
    let guard = register(
        sid,
        "ask-reg-q1",
        VoiceAskSource::User,
        &opts(&["甲", "乙"]),
    );
    assert!(has_pending_for_session(sid), "在途语音回合应登记");
    assert!(!has_pending_for_session("ask-reg-other"), "只命中登记会话");
    let entry = find_pending(sid).expect("应能找到登记项");
    assert_eq!(entry.question_id, "ask-reg-q1");
    assert_eq!(entry.voice_turn_id, "ask-reg-turn");
    assert_eq!(entry.source, VoiceAskSource::User);
    assert_eq!(entry.options, vec!["甲", "乙"]);
    drop(guard);
    assert!(
        !has_pending_for_session(sid),
        "守卫 Drop 必须注销登记（重复 Drop 幂等）"
    );
    drop(fence);
}

#[test]
fn resolve_without_tracked_session_or_pending_is_none() {
    let _tracker = super::super::tracker_test_lock();
    let handle = mock_app();
    assert_eq!(
        resolve_voice_ask(&handle, "A"),
        VoiceAskOutcome::None,
        "没有在途绑定会话时不参与"
    );
    let sid = "ask-none-sess";
    super::super::track_turn_for_test("ask-none-turn", Some(sid));
    assert_eq!(
        resolve_voice_ask(&handle, "打开备忘录"),
        VoiceAskOutcome::None,
        "没有待答提问与作答意图时应走原路径"
    );
    super::super::discard_tracked_turn(&handle, "ask-none-turn");
}

#[test]
fn resolve_without_tracked_session_consumes_answer_intent_as_stale() {
    let _tracker = super::super::tracker_test_lock();
    let handle = mock_app();
    arm_answer_intent("ask-lost-sess");
    assert_eq!(
        resolve_voice_ask(&handle, "A"),
        VoiceAskOutcome::Stale,
        "在途会话已清时带作答意图的句子仍须按 Stale 丢弃，不能当新指令派发"
    );
    let lines = audit_lines_with(&handle, "action=ignored");
    assert!(
        lines
            .iter()
            .any(|line| line.contains("vc.ask_voice") && line.contains("reason=stale")),
        "无绑定会话的失效作答应审计 reason=stale：{lines:?}"
    );
    assert_eq!(
        resolve_voice_ask(&handle, "打开备忘录"),
        VoiceAskOutcome::None,
        "作答意图一次性消费后回到原路径"
    );
}

#[test]
fn resolve_user_option_submits_and_audits_structural_fields() {
    let _tracker = super::super::tracker_test_lock();
    let handle = mock_app();
    warm_db(&handle);
    let sid = "ask-ans-sess";
    let qid = format!("q-{}", uuid::Uuid::new_v4().simple());
    let prefix: String = qid.chars().take(8).collect();
    let secret_option = "星云方案甲";
    let other_option = "星云方案乙";
    seed_notification(&handle, &qid, &[secret_option, other_option], secret_option)
        .expect("落通知");
    super::super::track_turn_for_test("ask-ans-turn", Some(sid));
    let fence = super::super::VoiceTurnFence::bind("ask-ans-turn", sid);
    let guard = register(
        sid,
        &qid,
        VoiceAskSource::User,
        &opts(&[secret_option, other_option]),
    );
    let (tx, mut rx) = tokio::sync::oneshot::channel::<crate::ask_engine::AskReply>();
    crate::app_state::question_waiters(&handle)
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(qid.clone(), tx);
    assert_eq!(
        resolve_voice_ask(&handle, "选第二个"),
        VoiceAskOutcome::Answered
    );
    let reply = rx.try_recv().expect("waiter 应被唤醒");
    assert_eq!(reply.action, crate::ask_engine::ACTION_ANSWER);
    assert_eq!(reply.text, other_option);
    assert!(
        crate::app_state::question_waiters(&handle)
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&qid)
            .is_none(),
        "提交后 waiter 必须摘除"
    );
    let lines = audit_lines_with(&handle, &format!("qid={prefix}"));
    let ask_line = lines
        .iter()
        .find(|line| line.contains("vc.ask_voice"))
        .unwrap_or_else(|| panic!("缺少 vc.ask_voice 审计：{lines:?}"));
    for needle in [
        "source=ask",
        "action=answer",
        "matched=ordinal",
        "index=1",
        "reason=-",
    ] {
        assert!(ask_line.contains(needle), "审计缺少 {needle}：{ask_line}");
    }
    for forbidden in [secret_option, other_option, "选第二个", "选哪个方案？"] {
        assert!(
            !ask_line.contains(forbidden),
            "vc.ask_voice 不得带原文：{ask_line}"
        );
    }
    assert!(
        log_text(&handle).contains("ask_answered"),
        "提交必须沿用 ask_answered 审计"
    );
    drop(guard);
    drop(fence);
    super::super::discard_tracked_turn(&handle, "ask-ans-turn");
}

#[test]
fn resolve_user_assume_submits_assume_action() {
    let _tracker = super::super::tracker_test_lock();
    let handle = mock_app();
    warm_db(&handle);
    let sid = "ask-assume-sess";
    let qid = format!("q-{}", uuid::Uuid::new_v4().simple());
    let prefix: String = qid.chars().take(8).collect();
    seed_notification(&handle, &qid, &["方案甲", "方案乙"], "方案甲").expect("落通知");
    super::super::track_turn_for_test("ask-assume-turn", Some(sid));
    let fence = super::super::VoiceTurnFence::bind("ask-assume-turn", sid);
    let guard = register(
        sid,
        &qid,
        VoiceAskSource::User,
        &opts(&["方案甲", "方案乙"]),
    );
    let (tx, mut rx) = tokio::sync::oneshot::channel::<crate::ask_engine::AskReply>();
    crate::app_state::question_waiters(&handle)
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(qid.clone(), tx);
    assert_eq!(
        resolve_voice_ask(&handle, "按假设继续"),
        VoiceAskOutcome::Answered
    );
    let reply = rx.try_recv().expect("waiter 应被唤醒");
    assert_eq!(reply.action, crate::ask_engine::ACTION_ASSUME);
    assert!(
        reply.text.contains("方案甲"),
        "假设文本回灌：{}",
        reply.text
    );
    let lines = audit_lines_with(&handle, &format!("qid={prefix}"));
    let ask_line = lines
        .iter()
        .find(|line| line.contains("vc.ask_voice"))
        .unwrap_or_else(|| panic!("缺少 vc.ask_voice 审计：{lines:?}"));
    for needle in ["action=assume", "matched=assume", "index=-", "reason=-"] {
        assert!(ask_line.contains(needle), "审计缺少 {needle}：{ask_line}");
    }
    drop(guard);
    drop(fence);
    super::super::discard_tracked_turn(&handle, "ask-assume-turn");
}

#[test]
fn resolve_unclear_keeps_pending_and_never_submits() {
    let _tracker = super::super::tracker_test_lock();
    let handle = mock_app();
    let sid = "ask-unclear-sess";
    let qid = format!("q-{}", uuid::Uuid::new_v4().simple());
    let prefix: String = qid.chars().take(8).collect();
    super::super::track_turn_for_test("ask-unclear-turn", Some(sid));
    let fence = super::super::VoiceTurnFence::bind("ask-unclear-turn", sid);
    let guard = register(
        sid,
        &qid,
        VoiceAskSource::User,
        &opts(&["方案甲", "方案乙"]),
    );
    let before = log_text(&handle).matches("ask_answered").count();
    assert_eq!(
        resolve_voice_ask(&handle, "打开备忘录"),
        VoiceAskOutcome::Unclear
    );
    assert_eq!(
        log_text(&handle).matches("ask_answered").count(),
        before,
        "不明确不得提交"
    );
    assert!(
        has_pending_for_session(sid),
        "PTT 不明确必须保留提问可供重说或点选"
    );
    let lines = audit_lines_with(&handle, &format!("qid={prefix}"));
    let ask_line = lines
        .iter()
        .find(|line| line.contains("vc.ask_voice"))
        .unwrap_or_else(|| panic!("缺少 vc.ask_voice 审计：{lines:?}"));
    for needle in ["action=unclear", "matched=-", "index=-", "reason=no_match"] {
        assert!(ask_line.contains(needle), "审计缺少 {needle}：{ask_line}");
    }
    // 越界字母同样不提交，审计 reason=out_of_range
    assert_eq!(resolve_voice_ask(&handle, "D"), VoiceAskOutcome::Unclear);
    let lines = audit_lines_with(&handle, &format!("qid={prefix}"));
    assert!(
        lines
            .iter()
            .any(|line| line.contains("reason=out_of_range")),
        "越界字母应审计 out_of_range：{lines:?}"
    );
    drop(guard);
    drop(fence);
    super::super::discard_tracked_turn(&handle, "ask-unclear-turn");
}

#[test]
fn resolve_stale_when_session_stopped_or_turn_changed_or_entry_gone() {
    let _tracker = super::super::tracker_test_lock();
    let handle = mock_app();

    // 1) 停止窗口：会话被置位停止 → Stale + reason=stopping，不提交
    let sid = "ask-stop-sess";
    let qid = format!("q-{}", uuid::Uuid::new_v4().simple());
    let prefix: String = qid.chars().take(8).collect();
    super::super::track_turn_for_test("ask-stop-turn", Some(sid));
    let fence = super::super::VoiceTurnFence::bind("ask-stop-turn", sid);
    let guard = register(
        sid,
        &qid,
        VoiceAskSource::User,
        &opts(&["方案甲", "方案乙"]),
    );
    let stop_guard = crate::bot::StopGuard::new(&handle, true, Some(sid.to_string()));
    stop_guard.force_stop();
    assert_eq!(
        resolve_voice_ask(&handle, "A"),
        VoiceAskOutcome::Stale,
        "停止窗口内终稿不得提交、不得派发"
    );
    let lines = audit_lines_with(&handle, &format!("qid={prefix}"));
    let ask_line = lines
        .iter()
        .find(|line| line.contains("vc.ask_voice"))
        .unwrap_or_else(|| panic!("缺少 vc.ask_voice 审计：{lines:?}"));
    assert!(
        ask_line.contains("action=ignored") && ask_line.contains("reason=stopping"),
        "停止窗口审计应为 ignored/stopping：{ask_line}"
    );
    drop(stop_guard);
    drop(guard);
    drop(fence);
    super::super::discard_tracked_turn(&handle, "ask-stop-turn");

    // 2) 回合已换：登记时的 turn_id 不等于当前 active_voice_turn → Stale + reason=stale
    let sid2 = "ask-oldturn-sess";
    let qid2 = format!("q-{}", uuid::Uuid::new_v4().simple());
    let prefix2: String = qid2.chars().take(8).collect();
    super::super::track_turn_for_test("ask-oldturn-bound", Some(sid2));
    let old_fence = super::super::VoiceTurnFence::bind("ask-oldturn-old", sid2);
    let guard2 = register(sid2, &qid2, VoiceAskSource::User, &opts(&["方案甲"]));
    drop(old_fence);
    let _new_fence = super::super::VoiceTurnFence::bind("ask-oldturn-new", sid2);
    assert_eq!(
        resolve_voice_ask(&handle, "A"),
        VoiceAskOutcome::Stale,
        "旧回合的提问不得被新回合作答"
    );
    let lines = audit_lines_with(&handle, &format!("qid={prefix2}"));
    let ask_line = lines
        .iter()
        .find(|line| line.contains("vc.ask_voice"))
        .unwrap_or_else(|| panic!("缺少 vc.ask_voice 审计：{lines:?}"));
    assert!(
        ask_line.contains("action=ignored") && ask_line.contains("reason=stale"),
        "旧回合审计应为 ignored/stale：{ask_line}"
    );
    drop(guard2);
    drop(_new_fence);
    super::super::discard_tracked_turn(&handle, "ask-oldturn-bound");

    // 3) 作答意图已置但登记已消失（提问在识别期间被点选/超时）→ Stale 丢弃
    let sid3 = "ask-intent-sess";
    super::super::track_turn_for_test("ask-intent-turn", Some(sid3));
    arm_answer_intent(sid3);
    assert_eq!(
        resolve_voice_ask(&handle, "A"),
        VoiceAskOutcome::Stale,
        "因待答提问才开录的句子不得在提问消失后被当新指令派发"
    );
    let lines = audit_lines_with(&handle, "action=ignored");
    let ask_line = lines
        .iter()
        .rev()
        .find(|line| line.contains("vc.ask_voice"))
        .unwrap_or_else(|| panic!("缺少 vc.ask_voice 审计：{lines:?}"));
    assert!(
        ask_line.contains("qid=-") && ask_line.contains("source=-"),
        "登记已消失时结构字段用占位：{ask_line}"
    );
    assert_eq!(
        resolve_voice_ask(&handle, "打开备忘录"),
        VoiceAskOutcome::None,
        "作答意图一次性消费，同一会话下一句回到原路径"
    );
    super::super::discard_tracked_turn(&handle, "ask-intent-turn");
}

#[test]
fn resolve_stale_when_user_notification_gone() {
    let _tracker = super::super::tracker_test_lock();
    let handle = mock_app();
    warm_db(&handle);
    let sid = "ask-gone-sess";
    let qid = format!("q-{}", uuid::Uuid::new_v4().simple());
    let prefix: String = qid.chars().take(8).collect();
    super::super::track_turn_for_test("ask-gone-turn", Some(sid));
    let fence = super::super::VoiceTurnFence::bind("ask-gone-turn", sid);
    let guard = register(sid, &qid, VoiceAskSource::User, &opts(&["方案甲"]));
    assert_eq!(
        resolve_voice_ask(&handle, "A"),
        VoiceAskOutcome::Stale,
        "通知已消失（超时回收/重复应答）按幂等落空处理"
    );
    let lines = audit_lines_with(&handle, &format!("qid={prefix}"));
    let ask_line = lines
        .iter()
        .find(|line| line.contains("vc.ask_voice"))
        .unwrap_or_else(|| panic!("缺少 vc.ask_voice 审计：{lines:?}"));
    assert!(
        ask_line.contains("action=ignored") && ask_line.contains("reason=stale"),
        "幂等落空审计应为 ignored/stale：{ask_line}"
    );
    drop(guard);
    drop(fence);
    super::super::discard_tracked_turn(&handle, "ask-gone-turn");
}

#[test]
fn resolve_elicit_submits_option_and_ignore_empty() {
    let _tracker = super::super::tracker_test_lock();
    let handle = mock_app();
    let sid = "ask-elicit-sess";
    super::super::track_turn_for_test("ask-elicit-turn", Some(sid));
    let fence = super::super::VoiceTurnFence::bind("ask-elicit-turn", sid);

    // 选项原文 → elicit_respond 收到该文本
    let qid = format!("elicit:{}", uuid::Uuid::new_v4().simple());
    let prefix: String = qid
        .rsplit_once(':')
        .map(|(_, tail)| tail)
        .unwrap_or(&qid)
        .chars()
        .take(8)
        .collect();
    let guard = register(
        sid,
        &qid,
        VoiceAskSource::Elicit,
        &opts(&["允许", "不允许"]),
    );
    let (tx, mut rx) = tokio::sync::oneshot::channel::<String>();
    crate::bot::mcp::elicit::insert_waiter_for_test(&qid, tx);
    assert_eq!(resolve_voice_ask(&handle, "B"), VoiceAskOutcome::Answered);
    assert_eq!(rx.try_recv().expect("elicit waiter 应被唤醒"), "不允许");
    let lines = audit_lines_with(&handle, &format!("qid={prefix}"));
    let ask_line = lines
        .iter()
        .find(|line| line.contains("vc.ask_voice"))
        .unwrap_or_else(|| panic!("缺少 vc.ask_voice 审计：{lines:?}"));
    for needle in ["source=elicit", "action=answer", "matched=label", "index=1"] {
        assert!(ask_line.contains(needle), "审计缺少 {needle}：{ask_line}");
    }
    assert!(
        !ask_line.contains("不允许") && !ask_line.contains("允许"),
        "elicit 应答值不得进审计：{ask_line}"
    );
    drop(guard);

    // 假设短语 → 空串拒绝（dismiss），审计 action=ignore
    let qid2 = format!("elicit:{}", uuid::Uuid::new_v4().simple());
    let prefix2: String = qid2
        .rsplit_once(':')
        .map(|(_, tail)| tail)
        .unwrap_or(&qid2)
        .chars()
        .take(8)
        .collect();
    let guard2 = register(
        sid,
        &qid2,
        VoiceAskSource::Elicit,
        &opts(&["允许", "不允许"]),
    );
    let (tx2, mut rx2) = tokio::sync::oneshot::channel::<String>();
    crate::bot::mcp::elicit::insert_waiter_for_test(&qid2, tx2);
    assert_eq!(
        resolve_voice_ask(&handle, "忽略"),
        VoiceAskOutcome::Answered
    );
    assert_eq!(rx2.try_recv().expect("elicit waiter 应被唤醒"), "");
    let lines = audit_lines_with(&handle, &format!("qid={prefix2}"));
    let ask_line = lines
        .iter()
        .find(|line| line.contains("vc.ask_voice"))
        .unwrap_or_else(|| panic!("缺少 vc.ask_voice 审计：{lines:?}"));
    for needle in ["source=elicit", "action=ignore", "matched=assume"] {
        assert!(ask_line.contains(needle), "审计缺少 {needle}：{ask_line}");
    }
    drop(guard2);

    // 等待方已不在 → 幂等落空 Stale
    let qid3 = format!("elicit:{}", uuid::Uuid::new_v4().simple());
    let guard3 = register(
        sid,
        &qid3,
        VoiceAskSource::Elicit,
        &opts(&["允许", "不允许"]),
    );
    assert_eq!(resolve_voice_ask(&handle, "A"), VoiceAskOutcome::Stale);
    drop(guard3);

    drop(fence);
    super::super::discard_tracked_turn(&handle, "ask-elicit-turn");
}

#[test]
fn ptt_wiring_orders_ask_after_stop_word_and_before_turn_creation() {
    let src = include_str!("mod.rs");
    let press = src
        .split("fn press_sync")
        .nth(1)
        .and_then(|s| s.split("fn release_sync").next())
        .expect("press_sync 必须存在");
    let confirm_pos = press
        .find("has_pending_voice_confirm(app, &sid)")
        .expect("PTT 按下必须识别待确认卡");
    let ask_pos = press
        .find("ask::has_pending_for_session(&sid)")
        .expect("PTT 按下必须识别待答提问");
    assert!(confirm_pos < ask_pos, "确认卡优先于待答提问");
    assert!(
        press.contains("ask::arm_answer_intent(&sid)"),
        "转语音作答前必须置作答意图标记"
    );
    let finalize = src
        .split("fn finalize_capture")
        .nth(1)
        .and_then(|s| s.split("fn cancel_sync").next())
        .expect("finalize_capture 必须存在");
    let confirm_pos = finalize
        .find("resolve_voice_confirm")
        .expect("PTT 终稿必须解析确认卡");
    let stop_pos = finalize
        .find("try_local_stop_word")
        .expect("PTT 终稿必须判定本地停止词");
    let ask_pos = finalize
        .find("resolve_voice_ask")
        .expect("PTT 终稿必须解析待答提问");
    let turn_pos = finalize
        .find("let turn_id = uuid::Uuid::new_v4()")
        .expect("PTT 终稿必须创建 turnId");
    assert!(
        confirm_pos < stop_pos && stop_pos < ask_pos && ask_pos < turn_pos,
        "终稿顺序必须是确认卡 → 本地停止词 → 语音作答 → 建 turnId"
    );
    let ask_src = include_str!("ask.rs");
    for needle in ["is_session_stopped", "vc.ask_voice", "active_voice_turn"] {
        assert!(ask_src.contains(needle), "voice/ask.rs 缺少 {needle}");
    }
}
