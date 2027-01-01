//! 流读取失败的两条处置：重发本轮 / 收尾技能。
//!
//! 回归背景：SSE 读侧两条错误出口（idle 超时 / 连接中断）原先直接穿出循环体，
//! 活动技能 run 停在 Running —— 下一条消息进来还会被当成本会话的活动技能推进，
//! 技能一被暂停/终止就整段作废（用户看到的是「什么也没干」）。

use super::*;

/// 一条完整 data 行（正文已吐给前端），后接截断。
/// 用于「已经吐过内容 → 不得重发」的判据。
const EMITTED_CHUNK: &str = r#"data: {"id":"chatcmpl-mock","object":"chat.completion.chunk","created":1234567890,"model":"mock-model","choices":[{"delta":{"role":"assistant","content":"已经吐出来了"},"index":0,"finish_reason":null}]}

"#;

/// 断流且什么都没吐 → 重发本轮，重发成功即正常收场。
///
/// 「什么都没吐」= body 里没有完整的 data 行（解析不出任何 delta）。
#[tokio::test]
async fn stream_failure_before_any_output_retries_the_round() {
    let server = MockLlmServer::start();
    server.push_behavior(MockBehavior::TruncatedStream(String::new()));
    server.push_behavior(MockBehavior::TextReply("重发成功了".into()));

    let h = CoreHarness::new();
    let exec = |_name: String, _args: String, _trace: ToolCallTrace| async {
        ToolResult::ok("ok", Vec::new())
    };

    let (text, _, _) = run_model_loop_core(
        &core_http(&server),
        user_msgs(),
        5,
        &h.stop,
        None,
        &h.deps(),
        &exec,
        noop_replan,
    )
    .await
    .expect("断流后重发本轮应成功");

    assert_eq!(text, "重发成功了");
    assert_eq!(
        server.request_count(),
        2,
        "断流（没吐过内容）应重发本轮一次：原请求 + 重发"
    );
    assert!(
        h.events().contains(&"llm.stream_retry"),
        "应留 llm.stream_retry 审计：{:?}",
        h.events()
    );
}

/// 已经吐过内容 → 不重发（重发就是把用户看过的正文再来一遍），直接失败。
///
/// 断流分类与流内错误对齐：报 `LlmRequestFailed`（recoverable=true），文案
/// 分层——用户只看到「现象 + 成因 + 本轮未完成」，reqwest 原始串与「内部
/// 错误」字样都不出现在用户可见文案里（原始串只进审计的 err/err_chain）。
#[tokio::test]
async fn stream_failure_after_output_does_not_retry() {
    let server = MockLlmServer::start();
    server.push_behavior(MockBehavior::TruncatedStream(EMITTED_CHUNK.to_string()));
    server.push_behavior(MockBehavior::TextReply("不该被用到".into()));

    let h = CoreHarness::new();
    let exec = |_name: String, _args: String, _trace: ToolCallTrace| async {
        ToolResult::ok("ok", Vec::new())
    };

    let err = run_model_loop_core(
        &core_http(&server),
        user_msgs(),
        5,
        &h.stop,
        None,
        &h.deps(),
        &exec,
        noop_replan,
    )
    .await
    .expect_err("已吐过内容时不得重发，应直接失败");

    assert!(
        matches!(err, CommandError::LlmRequestFailed(_)),
        "读侧断流应报 LlmRequestFailed（对齐流内错误分类）：{err:?}"
    );
    assert!(err.is_recoverable(), "断流必须可恢复：{err}");
    let msg = err.to_string();
    assert!(
        msg.contains("网络连接中断") && msg.contains("本轮未完成"),
        "文案应给现象与结论：{msg}"
    );
    assert!(
        !msg.contains("内部错误") && !msg.contains("error decoding response body"),
        "用户文案不得出现「内部错误」或 reqwest 原始串：{msg}"
    );
    assert_eq!(
        server.request_count(),
        1,
        "已经吐过内容不得重发本轮（重发＝重复内容）"
    );
}

/// 放弃重试时必须收尾技能——不留悬空 run；重试事实要进用户文案。
#[tokio::test]
async fn stream_failure_finishes_active_skill() {
    let server = MockLlmServer::start();
    // 两次都断：第一次触发重发，第二次才放弃
    server.push_behavior(MockBehavior::TruncatedStream(String::new()));
    server.push_behavior(MockBehavior::TruncatedStream(String::new()));

    let h = CoreHarness::new();
    let exec = |_name: String, _args: String, _trace: ToolCallTrace| async {
        ToolResult::ok("ok", Vec::new())
    };

    let err = run_model_loop_core(
        &core_http(&server),
        user_msgs(),
        5,
        &h.stop,
        None,
        &h.deps(),
        &exec,
        noop_replan,
    )
    .await
    .expect_err("两次断流应报错");

    let calls = h.skill_finish_calls();
    assert!(
        calls
            .iter()
            .any(|(ok, reason)| !*ok && reason.contains("流式响应中断")),
        "放弃重试时必须收尾技能（不留悬空 run）：{calls:?}"
    );
    let msg = err.to_string();
    assert!(
        msg.contains("已自动重试 1 次仍失败"),
        "重试过的事实要补进文案（错误对象出生在重试判定之前）：{msg}"
    );
}

/// 断流审计必须带全诊断量（err_chain / bytes / elapsed_ms / phase）。
///
/// reqwest 的 Display 恒为 "error decoding response body" 一句包装串，真因
/// （hyper 的连接中断）只在 `source()` 链里——没有 err_chain，六次断流六次
/// 同一句废话，成因永远查不出（实机 2026-11-13 日志即此形态）。
#[tokio::test]
async fn stream_failure_audit_carries_diagnostic_fields() {
    let server = MockLlmServer::start();
    server.push_behavior(MockBehavior::TruncatedStream(String::new()));
    server.push_behavior(MockBehavior::TextReply("重发成功".into()));

    let h = CoreHarness::new();
    let captured: Arc<Mutex<Vec<(&'static str, Vec<(String, String)>)>>> =
        Arc::new(Mutex::new(Vec::new()));
    let cap2 = captured.clone();
    let audit: &'static (dyn Fn(AuditLevel, &'static str, Vec<(&'static str, String)>)
                  + Send
                  + Sync) = Box::leak(Box::new(
        move |_level: AuditLevel, event: &'static str, kv: Vec<(&'static str, String)>| {
            cap2.lock().unwrap().push((
                event,
                kv.iter()
                    .map(|(k, v)| ((*k).to_string(), v.clone()))
                    .collect(),
            ));
        },
    ));
    let mut deps = h.deps();
    deps.audit = audit;

    let exec = |_name: String, _args: String, _trace: ToolCallTrace| async {
        ToolResult::ok("ok", Vec::new())
    };
    let (text, _, _) = run_model_loop_core(
        &core_http(&server),
        user_msgs(),
        5,
        &h.stop,
        None,
        &deps,
        &exec,
        noop_replan,
    )
    .await
    .expect("断流后重发本轮应成功");

    assert_eq!(text, "重发成功");
    let recs = captured.lock().unwrap().clone();
    let (_, kv) = recs
        .iter()
        .find(|(e, _)| *e == "llm.stream_failed")
        .expect("断流应记 llm.stream_failed 审计");
    let get = |k: &str| {
        kv.iter()
            .find(|(kk, _)| kk == k)
            .map(|(_, v)| v.clone())
            .unwrap_or_default()
    };
    let chain = get("err_chain");
    assert!(
        chain.contains("error decoding response body"),
        "链首应为 reqwest 包装串：{chain}"
    );
    assert!(chain.contains(" ← "), "source 链应逐层展开真因：{chain}");
    assert!(!get("bytes").is_empty(), "已收字节数必须在审计里");
    assert!(!get("elapsed_ms").is_empty(), "断点耗时必须在审计里");
    assert_eq!(get("phase"), "body");
}

/// 只吐过思考就断流 → 重发本轮（思考是过程不是答复正文）。
///
/// 实机配置思考恒开，旧判据下第一个思考增量就把「已吐内容」置真，
/// `llm.stream_retry` 整条通道死代码化——一次断流 = 整轮白干。
#[tokio::test]
async fn thinking_only_stream_failure_retries_the_round() {
    let server = MockLlmServer::start();
    let think_then_truncate = concat!(
        r#"data: {"id":"chatcmpl-mock","object":"chat.completion.chunk","created":1234567890,"model":"mock-model","choices":[{"delta":{"role":"assistant","reasoning_content":"想了半截"},"index":0,"finish_reason":null}]}"#,
        "\n\n",
    );
    server.push_behavior(MockBehavior::TruncatedStream(
        think_then_truncate.to_string(),
    ));
    server.push_behavior(MockBehavior::TextReply("重发成功了".into()));

    let h = CoreHarness::new();
    let exec = |_name: String, _args: String, _trace: ToolCallTrace| async {
        ToolResult::ok("ok", Vec::new())
    };

    let (text, _, _) = run_model_loop_core(
        &core_http(&server),
        user_msgs(),
        5,
        &h.stop,
        None,
        &h.deps(),
        &exec,
        noop_replan,
    )
    .await
    .expect("只吐过思考就断流应重发本轮");

    assert_eq!(text, "重发成功了");
    assert_eq!(
        server.request_count(),
        2,
        "只吐过思考就断流应重发本轮一次：原请求 + 重发"
    );
    assert!(
        h.events().contains(&"llm.stream_retry"),
        "应留 llm.stream_retry 审计：{:?}",
        h.events()
    );
}

/// 重发本轮前必须发一次 `bot-turn-restart` 清场——前端与落库事实（
/// turn_record）靠它撤走本轮已出的思考增量，否则用户看到两段思考拼接。
#[tokio::test]
async fn restart_event_emitted_before_stream_retry() {
    let server = MockLlmServer::start();
    server.push_behavior(MockBehavior::TruncatedStream(String::new()));
    server.push_behavior(MockBehavior::TextReply("重发成功".into()));

    let h = CoreHarness::new();
    let seen: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let seen2 = seen.clone();
    let emit: &'static (dyn Fn(&str, serde_json::Value) + Send + Sync) =
        Box::leak(Box::new(move |event: &str, _payload: serde_json::Value| {
            seen2.lock().unwrap().push(event.to_string());
        }));
    let mut deps = h.deps();
    deps.emit = emit;

    let exec = |_name: String, _args: String, _trace: ToolCallTrace| async {
        ToolResult::ok("ok", Vec::new())
    };
    let (text, _, _) = run_model_loop_core(
        &core_http(&server),
        user_msgs(),
        5,
        &h.stop,
        None,
        &deps,
        &exec,
        noop_replan,
    )
    .await
    .expect("断流后重发本轮应成功");

    assert_eq!(text, "重发成功");
    let log = seen.lock().unwrap().clone();
    assert_eq!(
        log.iter()
            .filter(|e| e.as_str() == "bot-turn-restart")
            .count(),
        1,
        "重发前恰好发一次清场事件：{log:?}"
    );
    assert!(
        h.events().contains(&"llm.stream_retry"),
        "清场事件伴随重发审计：{:?}",
        h.events()
    );
}

/// 流失败重发：每次请求尝试各有一对 RequestStarted / RoundFinished，
/// 首输出在未吐内容的失败轮之后的重发轮才上报
#[tokio::test]
async fn stream_retry_reports_paired_round_events_and_delayed_first_output() {
    let server = MockLlmServer::start();
    server.push_behavior(MockBehavior::TruncatedStream(String::new()));
    server.push_behavior(MockBehavior::TextReply("重发成功了".into()));
    let h = CoreHarness::new();
    let events: Arc<Mutex<Vec<ModelTimingEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let sink = events.clone();
    let timing = move |ev: ModelTimingEvent| {
        sink.lock().unwrap().push(ev);
    };
    let deps = ModelLoopDeps {
        model_timing: Some(&timing),
        ..h.deps()
    };
    let exec = |_name: String, _args: String, _trace: ToolCallTrace| async {
        ToolResult::ok("ok", Vec::new())
    };
    let (text, _, _) = run_model_loop_core(
        &core_http(&server),
        user_msgs(),
        5,
        &h.stop,
        None,
        &deps,
        exec,
        noop_replan,
    )
    .await
    .expect("断流后重发本轮应成功");
    assert_eq!(text, "重发成功了");
    let got = events.lock().unwrap().clone();
    assert_eq!(
        got.iter()
            .filter(|e| **e == ModelTimingEvent::RequestStarted)
            .count(),
        2,
        "失败尝试也要计入请求轮：{got:?}"
    );
    assert_eq!(
        got.iter()
            .filter(|e| matches!(e, ModelTimingEvent::RoundFinished(_)))
            .count(),
        2,
        "每次请求轮开始与结束必须一一对应：{got:?}"
    );
    assert_eq!(
        got.iter()
            .filter(|e| **e == ModelTimingEvent::FirstOutput)
            .count(),
        1,
        "未吐内容的失败轮不得报首输出：{got:?}"
    );
    assert!(
        !got.contains(&ModelTimingEvent::FirstTool),
        "无工具调用不得上报 FirstTool：{got:?}"
    );
    let retry_start = got
        .iter()
        .enumerate()
        .skip(1)
        .find(|(_, e)| **e == ModelTimingEvent::RequestStarted)
        .map(|(i, _)| i)
        .expect("应有第二次请求");
    let output_at = got
        .iter()
        .position(|e| *e == ModelTimingEvent::FirstOutput)
        .expect("重发成功轮应上报首输出");
    assert!(
        output_at > retry_start,
        "首输出必须落在重发轮而非空失败轮：{got:?}"
    );
    assert!(
        matches!(got.last(), Some(ModelTimingEvent::RoundFinished(_))),
        "最后一个事件必须是末轮结束：{got:?}"
    );
}
