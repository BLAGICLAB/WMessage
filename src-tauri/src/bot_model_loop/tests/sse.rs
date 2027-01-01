//! 模型循环单元测试（sse 桶）。
//!
//! 覆盖读流侧的一条边界：用户叫停后到达的在途数据不再推流，但正文照旧记账。

use super::*;
use crate::bot_model_loop::{LlmHttp, ModelLoopDeps, ModelTimingEvent};
use crate::bot_slash::StopGuard;
use std::sync::{Arc, Mutex};

#[cfg(test)]
mod stop_emit_gate_tests {
    use super::*;

    /// 一块 OpenAI 形状的 SSE 数据（正文增量）。
    const CHUNK: &str = "data: {\"choices\":[{\"delta\":{\"content\":\"你好\"}}]}\n\n";

    fn llm_http() -> LlmHttp {
        LlmHttp {
            client: reqwest::Client::new(),
            base_url: "http://127.0.0.1:1".into(),
            api_key: "k".into(),
            model: "m".into(),
            provider: crate::bot::ApiProvider::Openai,
            max_tokens: 1024,
            reasoning: crate::bot::reasoning::ReasoningWire::None,
            temperature: None,
            top_p: None,
            system_prompt: None,
        }
    }

    /// 单块 body 的 200 mock 响应（拆行 / 注释 / 超限等用例共用）
    fn mock_response(chunk: &str) -> reqwest::Response {
        let chunk = chunk.to_string();
        let body = reqwest::Body::wrap_stream(futures_util::stream::once(async move {
            Ok::<_, std::io::Error>(chunk)
        }));
        reqwest::Response::from(
            http::Response::builder()
                .status(200)
                .body(body)
                .expect("应能造出响应"),
        )
    }

    type EmitFn = dyn Fn(&str, serde_json::Value) + Send + Sync;
    type AuditFn =
        dyn Fn(crate::audit::AuditLevel, &'static str, Vec<(&'static str, String)>) + Send + Sync;

    fn noop_skill_finish(_: bool, _: &str) -> String {
        String::new()
    }
    fn noop_skill_run(_: Option<&str>) -> Option<crate::bot_skills::SkillRun> {
        None
    }
    fn noop_on_round(_: usize) {}

    static NOOP_SKILL_FINISH: fn(bool, &str) -> String = noop_skill_finish;
    static NOOP_SKILL_RUN: fn(Option<&str>) -> Option<crate::bot_skills::SkillRun> = noop_skill_run;
    static NOOP_ON_ROUND: fn(usize) = noop_on_round;

    /// 测试直驱 read_sse_stream 的最小 deps：只需传入 emit 与 audit 两个观测口
    fn deps<'a>(emit: &'a EmitFn, audit: &'a AuditFn) -> ModelLoopDeps<'a> {
        deps_with_timing(emit, audit, None)
    }

    /// 带模型计时观测口的 deps（未接线时传 None）
    fn deps_with_timing<'a>(
        emit: &'a EmitFn,
        audit: &'a AuditFn,
        model_timing: Option<&'a (dyn Fn(ModelTimingEvent) + Send + Sync)>,
    ) -> ModelLoopDeps<'a> {
        ModelLoopDeps {
            fuse_cap_override: None,
            emit,
            audit,
            skill_finish: &NOOP_SKILL_FINISH,
            active_skill_run: &NOOP_SKILL_RUN,
            conv_sidecar_dir: None,
            final_selfcheck_round_gap: Some(0),
            final_selfcheck_http: None,
            on_round: &NOOP_ON_ROUND,
            turn_status: None,
            model_timing,
            deliverable_ready: None,
            repeat_ask: None,
            session_tools: None,
            guard_claim_keywords: &[],
            file_receipts: None,
        }
    }

    /// 用户叫停后到达的那一块数据：不再往前端推流式增量，但正文照旧记账。
    ///
    /// 回归背景（真机 2026-10-26）：读流循环只在**每轮开头**查一次停止标志，
    /// 用户按停止时往往正卡在 `stream.next()` 上——在途的那块数据到了照样
    /// 被解析、被推出。那段迟到增量到达时回合往往已经收尾，前端据此新开
    /// 一个没人收的「正在思考」气泡，活体指示永远转。
    #[tokio::test]
    async fn stopped_flag_suppresses_delta_emit_but_keeps_text() {
        let app = tauri::test::mock_app();
        let stop = StopGuard::new(app.handle(), true, Some("s1".to_string()));
        // body 的第一次 poll 就置停止标志：在途数据到达的同时用户按了停止
        let token = stop.token();
        let body = reqwest::Body::wrap_stream(futures_util::stream::once(async move {
            token.stop();
            Ok::<_, std::io::Error>(CHUNK.to_string())
        }));
        let resp = reqwest::Response::from(
            http::Response::builder()
                .status(200)
                .body(body)
                .expect("应能造出响应"),
        );

        let emitted: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let sink = emitted.clone();
        let emit = move |ev: &str, _payload: serde_json::Value| {
            sink.lock().expect("锁不该中毒").push(ev.to_string());
        };
        let audit =
            |_: crate::audit::AuditLevel, _: &'static str, _: Vec<(&'static str, String)>| {};
        let deps = deps(&emit, &audit);

        let sse = match read_sse_stream(&llm_http(), resp, &stop, &deps, false, false).await {
            Ok(s) => s,
            Err(f) => panic!("流读取不该失败：{}", f.err),
        };
        assert!(sse.stopped, "用户叫停后这一轮必须标记为 stopped");
        // 闸只挡「推流」，不挡「记账」：正文照旧进最终答复（否则答复丢字）
        assert!(
            sse.final_text.contains("你好"),
            "停止后正文仍要记账：{:?}",
            sse.final_text
        );
        let events = emitted.lock().expect("锁不该中毒").clone();
        assert!(
            !events.iter().any(|e| e == "bot-chat-delta"),
            "停止后不得再推流式增量（前端据此会开一个没人收的活体气泡）：{events:?}"
        );
    }

    /// 没叫停时推流照旧（闸不能误伤正常回合）。
    #[tokio::test]
    async fn running_stream_still_emits_delta() {
        let app = tauri::test::mock_app();
        let stop = StopGuard::new(app.handle(), true, Some("s1".to_string()));
        let resp = mock_response(CHUNK);

        let emitted: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let sink = emitted.clone();
        let emit = move |ev: &str, _payload: serde_json::Value| {
            sink.lock().expect("锁不该中毒").push(ev.to_string());
        };
        let audit =
            |_: crate::audit::AuditLevel, _: &'static str, _: Vec<(&'static str, String)>| {};
        let deps = deps(&emit, &audit);

        let sse = match read_sse_stream(&llm_http(), resp, &stop, &deps, false, false).await {
            Ok(s) => s,
            Err(f) => panic!("流读取不该失败：{}", f.err),
        };
        assert!(!sse.stopped, "没叫停就不该标记 stopped");
        let events = emitted.lock().expect("锁不该中毒").clone();
        assert!(
            events.iter().any(|e| e == "bot-chat-delta"),
            "正常回合必须照旧推流：{events:?}"
        );
    }

    /// 一条事件拆多条 data: 行（代理按传输边界断开重发）。
    /// 逐行独立解析会把两半都当坏块跳过，正文就丢了；重拼必须无缝——
    /// 切断点可能落在 JSON token 中间，插入任何分隔符都会把语法弄坏。
    #[tokio::test]
    async fn split_data_lines_are_joined_into_one_event() {
        let app = tauri::test::mock_app();
        let stop = StopGuard::new(app.handle(), true, Some("s1".to_string()));
        let resp =
            mock_response("data: {\"choices\":[{\"delta\":{\ndata: \"content\":\"世界\"}}]}\n\n");

        let emitted: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let sink = emitted.clone();
        let emit = move |ev: &str, _payload: serde_json::Value| {
            sink.lock().expect("锁不该中毒").push(ev.to_string());
        };
        let audit =
            |_: crate::audit::AuditLevel, _: &'static str, _: Vec<(&'static str, String)>| {};
        let deps = deps(&emit, &audit);

        let sse = match read_sse_stream(&llm_http(), resp, &stop, &deps, false, false).await {
            Ok(s) => s,
            Err(f) => panic!("拆行事件不该被当坏块：{}", f.err),
        };
        assert!(
            sse.final_text.contains("世界"),
            "拆成两条 data: 行的一条事件要拼回完整载荷：{:?}",
            sse.final_text
        );
    }

    /// 切断点落在 JSON 键名中间的极端形状：重拼若补任何分隔符（\n），键名
    /// 会被劈成两半（"delt\na"）→ JSON 语法坏 → 整块解析失败正文丢。无缝
    /// 拼接是唯一的正确语义。回归锚点：实机假 SSE 服务（split 模式）复验过。
    #[tokio::test]
    async fn split_inside_a_json_key_is_still_reassembled() {
        let app = tauri::test::mock_app();
        let stop = StopGuard::new(app.handle(), true, Some("s1".to_string()));
        // 把 "delta" 键名从中间劈开：第一行止于 "delt，第二行起于 a"
        let resp =
            mock_response("data: {\"choices\":[{\"delt\ndata: a\":{\"content\":\"世界\"}}]}\n\n");

        let emitted: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let sink = emitted.clone();
        let emit = move |ev: &str, _payload: serde_json::Value| {
            sink.lock().expect("锁不该中毒").push(ev.to_string());
        };
        let audit =
            |_: crate::audit::AuditLevel, _: &'static str, _: Vec<(&'static str, String)>| {};
        let deps = deps(&emit, &audit);

        let sse = match read_sse_stream(&llm_http(), resp, &stop, &deps, false, false).await {
            Ok(s) => s,
            Err(f) => panic!("键名中间切断不该丢整块：{}", f.err),
        };
        assert!(
            sse.final_text.contains("世界"),
            "键名被劈开的切断点要无缝拼回：{:?}",
            sse.final_text
        );
    }

    /// 注释行（`:` 开头的 keep-alive）按 SSE 规范不终结事件：一条事件的
    /// 两半 data 行被注释隔开时仍要拼回一条——把它当事件边界会两半都丢。
    #[tokio::test]
    async fn comment_lines_do_not_break_data_batch() {
        let app = tauri::test::mock_app();
        let stop = StopGuard::new(app.handle(), true, Some("s1".to_string()));
        let resp = mock_response(
            "data: {\"choices\":[{\"delta\":{\n: keep-alive\ndata: \"content\":\"拼回\"}}]}\n\n",
        );
        let emitted: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let sink = emitted.clone();
        let emit = move |ev: &str, _: serde_json::Value| {
            sink.lock().expect("锁不该中毒").push(ev.to_string());
        };
        let audit =
            |_: crate::audit::AuditLevel, _: &'static str, _: Vec<(&'static str, String)>| {};
        let deps = deps(&emit, &audit);
        let sse = match read_sse_stream(&llm_http(), resp, &stop, &deps, false, false).await {
            Ok(s) => s,
            Err(f) => panic!("注释行不该让流失败：{}", f.err),
        };
        assert!(
            sse.final_text.contains("拼回"),
            "注释行隔开的两半 data 行要拼回一条：{:?}",
            sse.final_text
        );
    }

    /// 无事件边界、连续 data 行的攒批超 2MB 上限：截停 + 审计一次，流本身
    /// 不失败（丢批保会话，与单行超限同口径）——不设上限时故障/恶意流可
    /// 绕过单行配额无限攒内存。
    #[tokio::test]
    async fn oversized_data_batch_is_truncated_with_audit() {
        let app = tauri::test::mock_app();
        let stop = StopGuard::new(app.handle(), true, Some("s1".to_string()));
        // ~2.6MB 的 data 行流，不给事件边界（不空行）
        let mut body_text = String::with_capacity(3 * 1024 * 1024);
        for _ in 0..2_600 {
            body_text.push_str("data: ");
            body_text.push_str(&"x".repeat(1000));
            body_text.push('\n');
        }
        let resp = mock_response(&body_text);
        let audits: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let sink = audits.clone();
        let emit = |_: &str, _: serde_json::Value| {};
        let audit =
            move |_: crate::audit::AuditLevel, ev: &'static str, _: Vec<(&'static str, String)>| {
                sink.lock().expect("锁不该中毒").push(ev.to_string());
            };
        let deps = deps(&emit, &audit);
        let sse = match read_sse_stream(&llm_http(), resp, &stop, &deps, false, false).await {
            Ok(s) => s,
            Err(f) => panic!("攒批超限是截停不是流失败：{}", f.err),
        };
        let events = audits.lock().expect("锁不该中毒").clone();
        assert!(
            events.iter().any(|e| e == "llm.sse_data_batch_truncated"),
            "超限截停要留一次审计：{events:?}"
        );
        assert!(
            events
                .iter()
                .filter(|e| *e == "llm.sse_data_batch_truncated")
                .count()
                <= 1,
            "截停审计每条流只留一次：{events:?}"
        );
        assert!(
            sse.final_text.is_empty(),
            "被截停的攒批内容不进正文：{:?}",
            sse.final_text
        );
    }

    /// 首个内容事件包含思考增量：一次读流只上报一次 FirstOutput
    #[tokio::test]
    async fn first_output_reported_once_for_think_then_text() {
        let app = tauri::test::mock_app();
        let stop = StopGuard::new(app.handle(), true, Some("s1".to_string()));
        let chunk = concat!(
            "data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"想\"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\"答\"},\"finish_reason\":\"stop\"}]}\n\n",
            "data: [DONE]\n\n"
        );
        let resp = mock_response(chunk);
        let emitted: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let sink = emitted.clone();
        let emit = move |ev: &str, _: serde_json::Value| {
            sink.lock().expect("锁不该中毒").push(ev.to_string());
        };
        let audit =
            |_: crate::audit::AuditLevel, _: &'static str, _: Vec<(&'static str, String)>| {};
        let events: Arc<Mutex<Vec<ModelTimingEvent>>> = Arc::new(Mutex::new(Vec::new()));
        let seen = events.clone();
        let timing = move |ev: ModelTimingEvent| {
            seen.lock().expect("锁不该中毒").push(ev);
        };
        let deps = deps_with_timing(&emit, &audit, Some(&timing));
        let sse = match read_sse_stream(&llm_http(), resp, &stop, &deps, false, false).await {
            Ok(s) => s,
            Err(f) => panic!("流读取不该失败：{}", f.err),
        };
        assert_eq!(
            *events.lock().expect("锁不该中毒"),
            vec![ModelTimingEvent::FirstOutput],
            "思考增量即首个内容，同流后续正文不得重复上报"
        );
        assert!(sse.first_output_reported);
        let names = emitted.lock().expect("锁不该中毒").clone();
        assert!(names.iter().any(|e| e == "bot-think-delta"), "{names:?}");
        assert!(names.iter().any(|e| e == "bot-chat-delta"), "{names:?}");
    }

    /// 读流阶段未吐内容、仅收尾冲刷吐出尾部正文时，收尾侧必须补报 FirstOutput
    #[tokio::test]
    async fn first_output_reported_when_only_tail_flush_emits() {
        let app = tauri::test::mock_app();
        let stop = StopGuard::new(app.handle(), true, Some("s1".to_string()));
        // 结尾是 <think> 的不完整前缀，读流期被 feed_think 留在缓冲里不 emit
        let chunk = concat!(
            "data: {\"choices\":[{\"delta\":{\"content\":\"<thi\"},\"finish_reason\":\"stop\"}]}\n\n",
            "data: [DONE]\n\n"
        );
        let resp = mock_response(chunk);
        let emitted: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let sink = emitted.clone();
        let emit = move |ev: &str, _: serde_json::Value| {
            sink.lock().expect("锁不该中毒").push(ev.to_string());
        };
        let audit =
            |_: crate::audit::AuditLevel, _: &'static str, _: Vec<(&'static str, String)>| {};
        let events: Arc<Mutex<Vec<ModelTimingEvent>>> = Arc::new(Mutex::new(Vec::new()));
        let seen = events.clone();
        let timing = move |ev: ModelTimingEvent| {
            seen.lock().expect("锁不该中毒").push(ev);
        };
        let deps = deps_with_timing(&emit, &audit, Some(&timing));
        let sse = match read_sse_stream(&llm_http(), resp, &stop, &deps, false, false).await {
            Ok(s) => s,
            Err(f) => panic!("流读取不该失败：{}", f.err),
        };
        assert!(
            events.lock().expect("锁不该中毒").is_empty(),
            "读流期没有吐出内容，不得提前上报首输出"
        );
        assert!(!sse.first_output_reported);
        let round = match stream_round(sse, &deps, false, false) {
            Ok(r) => r,
            Err(f) => panic!("收尾冲刷不该失败：{}", f.err),
        };
        assert_eq!(round.final_text, "<thi");
        assert_eq!(
            *events.lock().expect("锁不该中毒"),
            vec![ModelTimingEvent::FirstOutput],
            "尾部冲刷是首个内容时也必须上报"
        );
        assert!(emitted
            .lock()
            .expect("锁不该中毒")
            .iter()
            .any(|e| e == "bot-chat-delta"));
    }

    /// 空流（无正文也无尾部冲刷）不得补报 FirstOutput：model_first_ms 保持缺省 0
    #[tokio::test]
    async fn empty_stream_does_not_report_first_output() {
        let app = tauri::test::mock_app();
        let stop = StopGuard::new(app.handle(), true, Some("s1".to_string()));
        let chunk = "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n\
                     data: [DONE]\n\n";
        let resp = mock_response(chunk);
        let emitted: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let sink = emitted.clone();
        let emit = move |ev: &str, _: serde_json::Value| {
            sink.lock().expect("锁不该中毒").push(ev.to_string());
        };
        let audit =
            |_: crate::audit::AuditLevel, _: &'static str, _: Vec<(&'static str, String)>| {};
        let events: Arc<Mutex<Vec<ModelTimingEvent>>> = Arc::new(Mutex::new(Vec::new()));
        let seen = events.clone();
        let timing = move |ev: ModelTimingEvent| {
            seen.lock().expect("锁不该中毒").push(ev);
        };
        let deps = deps_with_timing(&emit, &audit, Some(&timing));
        let sse = match read_sse_stream(&llm_http(), resp, &stop, &deps, false, false).await {
            Ok(s) => s,
            Err(f) => panic!("空流读取不该失败：{}", f.err),
        };
        assert!(!sse.first_output_reported);
        let round = match stream_round(sse, &deps, false, false) {
            Ok(r) => r,
            Err(f) => panic!("空流收尾不该失败：{}", f.err),
        };
        assert!(round.final_text.is_empty());
        assert!(
            events.lock().expect("锁不该中毒").is_empty(),
            "无内容事件且无尾部冲刷时不得上报 FirstOutput"
        );
    }
}
