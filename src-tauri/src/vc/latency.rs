//! 语音回合延迟埋点与最近延迟环形缓冲。
//!
//! 只在内存中记录时间戳与计数值，**不记录转录文本、窗口标题、截图路径或界面
//! 内容**；每轮结束（完成/停止/失败/被丢弃）写一条 `vc.latency` 审计，并把
//! 最近至多 10 条保留在环形缓冲里供 `vc_diagnostics_get` 只读返回。

use std::collections::{HashMap, VecDeque};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use tauri::AppHandle;

use crate::audit::AuditLevel;

/// 最近延迟环形缓冲容量
pub(crate) const RECENT_LATENCY_CAP: usize = 10;
/// 句级计时表上限（异常路径未清理时兜底，避免无界增长）
const MAX_TRACKED_UTTERANCES: usize = 32;
/// 回合计时表上限（正常每轮结束即移除，仅作兜底）
const MAX_TRACKED_TURNS: usize = 32;
/// 未收口句计时过期清理阈值
const STALE_UTTERANCE_AGE: Duration = Duration::from_secs(120);

#[derive(Clone, Debug)]
struct UtteranceTiming {
    started_at: Instant,
    endpoint_at: Option<Instant>,
    final_at: Option<Instant>,
    partial_first_ms: Option<u64>,
    partial_count: u32,
}

#[derive(Clone, Debug)]
struct TurnTiming {
    turn_id: String,
    session_id: Option<String>,
    final_at: Option<Instant>,
    endpoint_to_final_ms: Option<u64>,
    final_to_bind_ms: Option<u64>,
    bind_at: Option<Instant>,
    prefetch: String,
    prefetch_age_ms: Option<u64>,
    context_ms: Option<u64>,
    stop_at: Option<Instant>,
    partial_first_ms: Option<u64>,
    partial_count: u32,
    model_first_ms: Option<u64>,
    model_ms: u64,
    first_tool_ms: Option<u64>,
    llm_calls: u32,
}

/// 一条延迟记录（诊断与审计共用；字段为耗时毫秒数与结果标签，无敏感内容）
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct LatencyRecord {
    pub(crate) turn: String,
    pub(crate) session: String,
    pub(crate) status: String,
    pub(crate) endpoint_to_final_ms: u64,
    pub(crate) final_to_bind_ms: u64,
    pub(crate) prefetch: String,
    pub(crate) prefetch_age_ms: u64,
    pub(crate) context_ms: u64,
    pub(crate) turn_total_ms: u64,
    pub(crate) stop_to_terminal_ms: u64,
    pub(crate) partial_first_ms: u64,
    pub(crate) partial_count: u32,
    pub(crate) model_first_ms: u64,
    pub(crate) model_ms: u64,
    pub(crate) first_tool_ms: u64,
    pub(crate) llm_calls: u32,
}

static UTTERANCES: OnceLock<Mutex<HashMap<String, UtteranceTiming>>> = OnceLock::new();
static TURNS: OnceLock<Mutex<HashMap<String, TurnTiming>>> = OnceLock::new();
static RECENT: OnceLock<Mutex<VecDeque<LatencyRecord>>> = OnceLock::new();

fn utterances() -> &'static Mutex<HashMap<String, UtteranceTiming>> {
    UTTERANCES.get_or_init(|| Mutex::new(HashMap::new()))
}

fn turns() -> &'static Mutex<HashMap<String, TurnTiming>> {
    TURNS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn recent_ring() -> &'static Mutex<VecDeque<LatencyRecord>> {
    RECENT.get_or_init(|| Mutex::new(VecDeque::new()))
}

fn elapsed_ms(from: Instant, to: Instant) -> u64 {
    to.saturating_duration_since(from).as_millis() as u64
}

/// 语音起点（VAD 确认起点）：开始计 partial 时延与句级耗时
pub(crate) fn on_speech_start(utterance_id: &str) {
    let mut map = utterances().lock().unwrap_or_else(|p| p.into_inner());
    if map.len() >= MAX_TRACKED_UTTERANCES {
        let now = Instant::now();
        map.retain(|_, u| now.saturating_duration_since(u.started_at) < STALE_UTTERANCE_AGE);
        if map.len() >= MAX_TRACKED_UTTERANCES {
            map.clear();
        }
    }
    map.insert(
        utterance_id.to_string(),
        UtteranceTiming {
            started_at: Instant::now(),
            endpoint_at: None,
            final_at: None,
            partial_first_ms: None,
            partial_count: 0,
        },
    );
}

/// 句端点（PTT 为松开时刻；免提为静音断句时刻）：只记首次
pub(crate) fn mark_endpoint(utterance_id: &str) {
    let mut map = utterances().lock().unwrap_or_else(|p| p.into_inner());
    if let Some(u) = map.get_mut(utterance_id) {
        if u.endpoint_at.is_none() {
            u.endpoint_at = Some(Instant::now());
        }
    }
}

/// 产出临时字：记录首次 partial 相对起点的耗时与次数
pub(crate) fn note_partial(utterance_id: &str) {
    let mut map = utterances().lock().unwrap_or_else(|p| p.into_inner());
    if let Some(u) = map.get_mut(utterance_id) {
        if u.partial_count == 0 {
            u.partial_first_ms = Some(elapsed_ms(u.started_at, Instant::now()));
        }
        u.partial_count = u.partial_count.saturating_add(1);
    }
}

/// 终稿识别完成时刻（早于可能的待发排队，供 `final_to_bind_ms` 使用）
pub(crate) fn mark_final(utterance_id: &str) {
    let mut map = utterances().lock().unwrap_or_else(|p| p.into_inner());
    if let Some(u) = map.get_mut(utterance_id) {
        if u.final_at.is_none() {
            u.final_at = Some(Instant::now());
        }
    }
}

/// 丢弃未成轮的句计时（错误/取消/本地停止词）
pub(crate) fn discard_utterance(utterance_id: &str) {
    utterances()
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .remove(utterance_id);
}

/// 同上，句 id 可选（收口早退路径未必已拿到句 id）
pub(crate) fn discard_utterance_opt(utterance_id: Option<&str>) {
    if let Some(id) = utterance_id {
        discard_utterance(id);
    }
}

/// 终稿成为一轮（创建 turnId）：把句级计时迁入回合记录
pub(crate) fn begin_turn(turn_id: &str, utterance_id: &str) {
    let now = Instant::now();
    let utterance = utterances()
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .remove(utterance_id);
    let final_at = utterance.as_ref().and_then(|u| u.final_at).unwrap_or(now);
    let endpoint_to_final_ms = utterance
        .as_ref()
        .and_then(|u| u.endpoint_at.map(|e| elapsed_ms(e, final_at)));
    let partial_first_ms = utterance.as_ref().and_then(|u| u.partial_first_ms);
    let partial_count = utterance.as_ref().map(|u| u.partial_count).unwrap_or(0);
    let mut map = turns().lock().unwrap_or_else(|p| p.into_inner());
    if map.len() >= MAX_TRACKED_TURNS {
        map.clear();
    }
    map.insert(
        turn_id.to_string(),
        TurnTiming {
            turn_id: turn_id.to_string(),
            session_id: None,
            final_at: Some(final_at),
            endpoint_to_final_ms,
            final_to_bind_ms: None,
            bind_at: None,
            prefetch: "none".to_string(),
            prefetch_age_ms: None,
            context_ms: None,
            stop_at: None,
            partial_first_ms,
            partial_count,
            model_first_ms: None,
            model_ms: 0,
            first_tool_ms: None,
            llm_calls: 0,
        },
    );
}

/// 回合绑定聊天会话（`vc_turn_bind`）：记录 final→bind 耗时
pub(crate) fn note_bind(turn_id: &str, session_id: &str) {
    let now = Instant::now();
    let mut map = turns().lock().unwrap_or_else(|p| p.into_inner());
    if let Some(t) = map.get_mut(turn_id) {
        t.session_id = Some(session_id.to_string());
        if t.bind_at.is_none() {
            t.bind_at = Some(now);
            if let Some(final_at) = t.final_at {
                t.final_to_bind_ms = Some(elapsed_ms(final_at, now));
            }
        }
    }
}

/// `begin_vc_turn` 装配结果：预取结论、预取年龄与上下文装配耗时
pub(crate) fn note_context(turn_id: &str, prefetch: &str, age_ms: u64, context_ms: u64) {
    let mut map = turns().lock().unwrap_or_else(|p| p.into_inner());
    if let Some(t) = map.get_mut(turn_id) {
        t.prefetch = prefetch.to_string();
        t.prefetch_age_ms = Some(age_ms);
        t.context_ms = Some(context_ms);
    }
}

/// 回合模型段起点：绑定时刻优先，未绑定（如提前收尾）回落到终稿时刻
fn turn_base(timing: &TurnTiming) -> Option<Instant> {
    timing.bind_at.or(timing.final_at)
}

/// 首个非 usage 的流内容事件（正文/思考/工具调用起始）：只记首次等待耗时
pub(crate) fn note_model_first(turn_id: &str) {
    let now = Instant::now();
    let mut map = turns().lock().unwrap_or_else(|p| p.into_inner());
    if let Some(t) = map.get_mut(turn_id) {
        if t.model_first_ms.is_none() {
            t.model_first_ms = turn_base(t).map(|base| elapsed_ms(base, now));
        }
    }
}

/// 一轮模型请求段累计耗时（含重试轮，不含工具执行与确认等待）
pub(crate) fn note_model_round(turn_id: &str, ms: u64) {
    let mut map = turns().lock().unwrap_or_else(|p| p.into_inner());
    if let Some(t) = map.get_mut(turn_id) {
        t.model_ms = t.model_ms.saturating_add(ms);
    }
}

/// 首个工具调用发出：只记首次等待耗时（起点同模型段）
pub(crate) fn note_first_tool(turn_id: &str) {
    let now = Instant::now();
    let mut map = turns().lock().unwrap_or_else(|p| p.into_inner());
    if let Some(t) = map.get_mut(turn_id) {
        if t.first_tool_ms.is_none() {
            t.first_tool_ms = turn_base(t).map(|base| elapsed_ms(base, now));
        }
    }
}

/// 实际模型请求轮数计数（每次请求轮 +1）
pub(crate) fn note_llm_call(turn_id: &str) {
    let mut map = turns().lock().unwrap_or_else(|p| p.into_inner());
    if let Some(t) = map.get_mut(turn_id) {
        t.llm_calls = t.llm_calls.saturating_add(1);
    }
}

/// 记录一次语音停止请求（按会话匹配当前在途回合；未指定会话时匹配全部）
pub(crate) fn note_stop_request(session_id: Option<&str>) {
    let now = Instant::now();
    let mut map = turns().lock().unwrap_or_else(|p| p.into_inner());
    for t in map.values_mut() {
        let matches = match session_id {
            Some(sid) => t.session_id.as_deref() == Some(sid),
            None => true,
        };
        if matches && t.stop_at.is_none() {
            t.stop_at = Some(now);
        }
    }
}

fn build_record(timing: &TurnTiming, status: &str, now: Instant) -> LatencyRecord {
    let total_start = timing.bind_at.or(timing.final_at).unwrap_or(now);
    LatencyRecord {
        turn: timing.turn_id.clone(),
        session: timing.session_id.clone().unwrap_or_default(),
        status: status.to_string(),
        endpoint_to_final_ms: timing.endpoint_to_final_ms.unwrap_or(0),
        final_to_bind_ms: timing.final_to_bind_ms.unwrap_or(0),
        prefetch: timing.prefetch.clone(),
        prefetch_age_ms: timing.prefetch_age_ms.unwrap_or(0),
        context_ms: timing.context_ms.unwrap_or(0),
        turn_total_ms: elapsed_ms(total_start, now),
        stop_to_terminal_ms: timing.stop_at.map(|s| elapsed_ms(s, now)).unwrap_or(0),
        partial_first_ms: timing.partial_first_ms.unwrap_or(0),
        partial_count: timing.partial_count,
        model_first_ms: timing.model_first_ms.unwrap_or(0),
        model_ms: timing.model_ms,
        first_tool_ms: timing.first_tool_ms.unwrap_or(0),
        llm_calls: timing.llm_calls,
    }
}

fn push_bounded(ring: &mut VecDeque<LatencyRecord>, record: LatencyRecord) {
    while ring.len() >= RECENT_LATENCY_CAP {
        ring.pop_front();
    }
    ring.push_back(record);
}

fn push_record(record: LatencyRecord) {
    let mut ring = recent_ring().lock().unwrap_or_else(|p| p.into_inner());
    push_bounded(&mut ring, record);
}

fn audit_latency<R: tauri::Runtime>(app: &AppHandle<R>, rec: &LatencyRecord) {
    crate::audit::write_event(
        app,
        AuditLevel::Info,
        "vc.latency",
        &[
            ("turn", rec.turn.clone()),
            ("session", rec.session.clone()),
            ("status", rec.status.clone()),
            ("endpoint_to_final_ms", rec.endpoint_to_final_ms.to_string()),
            ("final_to_bind_ms", rec.final_to_bind_ms.to_string()),
            ("prefetch", rec.prefetch.clone()),
            ("prefetch_age_ms", rec.prefetch_age_ms.to_string()),
            ("context_ms", rec.context_ms.to_string()),
            ("turn_total_ms", rec.turn_total_ms.to_string()),
            ("stop_to_terminal_ms", rec.stop_to_terminal_ms.to_string()),
            ("partial_first_ms", rec.partial_first_ms.to_string()),
            ("partial_count", rec.partial_count.to_string()),
            ("model_first_ms", rec.model_first_ms.to_string()),
            ("model_ms", rec.model_ms.to_string()),
            ("first_tool_ms", rec.first_tool_ms.to_string()),
            ("llm_calls", rec.llm_calls.to_string()),
        ],
    );
}

fn emit_finished<R: tauri::Runtime>(app: &AppHandle<R>, timing: &TurnTiming, status: &str) {
    let record = build_record(timing, status, Instant::now());
    push_record(record.clone());
    audit_latency(app, &record);
}

/// 一轮语音回合结束（完成/停止/失败/被拒绝）：写 `vc.latency` 并写入环形缓冲。
/// 同一 turnId 重复结束会被忽略（记录已从表里取走）。
pub(crate) fn finish_turn<R: tauri::Runtime>(app: &AppHandle<R>, turn_id: &str, status: &str) {
    let timing = turns()
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .remove(turn_id);
    if let Some(timing) = timing {
        emit_finished(app, &timing, status);
    }
}

/// 关闭开关/退出时收尾全部尚未结束的回合记录
pub(crate) fn finish_open_turns<R: tauri::Runtime>(app: &AppHandle<R>, status: &str) {
    let drained: Vec<TurnTiming> = {
        let mut map = turns().lock().unwrap_or_else(|p| p.into_inner());
        map.drain().map(|(_, timing)| timing).collect()
    };
    for timing in drained {
        emit_finished(app, &timing, status);
    }
}

/// 尚未成轮就被丢弃的句（待发槽被替换 / 等待旧轮清空超时 / 会话停止时的待发句）
pub(crate) fn record_dropped_utterance<R: tauri::Runtime>(
    app: &AppHandle<R>,
    utterance_id: &str,
    status: &str,
) {
    let utterance = utterances()
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .remove(utterance_id);
    let endpoint_to_final_ms = utterance
        .as_ref()
        .and_then(|u| u.endpoint_at.zip(u.final_at))
        .map(|(e, f)| elapsed_ms(e, f))
        .unwrap_or(0);
    let partial_first_ms = utterance
        .as_ref()
        .and_then(|u| u.partial_first_ms)
        .unwrap_or(0);
    let partial_count = utterance.as_ref().map(|u| u.partial_count).unwrap_or(0);
    let record = LatencyRecord {
        turn: String::new(),
        session: String::new(),
        status: status.to_string(),
        endpoint_to_final_ms,
        final_to_bind_ms: 0,
        prefetch: "none".to_string(),
        prefetch_age_ms: 0,
        context_ms: 0,
        turn_total_ms: 0,
        stop_to_terminal_ms: 0,
        partial_first_ms,
        partial_count,
        model_first_ms: 0,
        model_ms: 0,
        first_tool_ms: 0,
        llm_calls: 0,
    };
    push_record(record.clone());
    audit_latency(app, &record);
}

/// 最近延迟（最旧在前，最多 10 条；重启清空）
pub(crate) fn recent() -> Vec<LatencyRecord> {
    recent_ring()
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .iter()
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_record_fills_all_fields_without_sensitive_content() {
        let now = Instant::now();
        let timing = TurnTiming {
            turn_id: "turn-1".into(),
            session_id: Some("sess-1".into()),
            final_at: Some(now - Duration::from_millis(500)),
            endpoint_to_final_ms: Some(300),
            final_to_bind_ms: Some(80),
            bind_at: Some(now - Duration::from_millis(420)),
            prefetch: "hit".into(),
            prefetch_age_ms: Some(250),
            context_ms: Some(40),
            stop_at: Some(now - Duration::from_millis(120)),
            partial_first_ms: Some(900),
            partial_count: 4,
            model_first_ms: Some(210),
            model_ms: 640,
            first_tool_ms: Some(520),
            llm_calls: 3,
        };
        let record = build_record(&timing, "stopped", now);
        assert_eq!(record.turn, "turn-1");
        assert_eq!(record.session, "sess-1");
        assert_eq!(record.status, "stopped");
        assert_eq!(record.endpoint_to_final_ms, 300);
        assert_eq!(record.final_to_bind_ms, 80);
        assert_eq!(record.prefetch, "hit");
        assert_eq!(record.prefetch_age_ms, 250);
        assert_eq!(record.context_ms, 40);
        assert_eq!(record.turn_total_ms, 420);
        assert_eq!(record.stop_to_terminal_ms, 120);
        assert_eq!(record.partial_first_ms, 900);
        assert_eq!(record.partial_count, 4);
        assert_eq!(record.model_first_ms, 210);
        assert_eq!(record.model_ms, 640);
        assert_eq!(record.first_tool_ms, 520);
        assert_eq!(record.llm_calls, 3);

        let json = serde_json::to_value(&record).expect("序列化");
        let obj = json.as_object().expect("对象");
        for key in [
            "turn",
            "session",
            "status",
            "endpointToFinalMs",
            "finalToBindMs",
            "prefetch",
            "prefetchAgeMs",
            "contextMs",
            "turnTotalMs",
            "stopToTerminalMs",
            "partialFirstMs",
            "partialCount",
            "modelFirstMs",
            "modelMs",
            "firstToolMs",
            "llmCalls",
        ] {
            assert!(obj.contains_key(key), "延迟记录必须包含字段 {key}");
        }
        let text = json.to_string();
        for forbidden in ["转录", "屏幕", "窗口标题", "transcript", "screenshot"] {
            assert!(
                !text.contains(forbidden),
                "延迟记录不得包含敏感内容字段 {forbidden}"
            );
        }
    }

    #[test]
    fn ring_keeps_latest_ten_records() {
        let mut ring = VecDeque::new();
        for i in 0..12 {
            push_bounded(
                &mut ring,
                LatencyRecord {
                    turn: format!("t{i}"),
                    session: String::new(),
                    status: "completed".into(),
                    endpoint_to_final_ms: 0,
                    final_to_bind_ms: 0,
                    prefetch: "none".into(),
                    prefetch_age_ms: 0,
                    context_ms: 0,
                    turn_total_ms: 0,
                    stop_to_terminal_ms: 0,
                    partial_first_ms: 0,
                    partial_count: 0,
                    model_first_ms: 0,
                    model_ms: 0,
                    first_tool_ms: 0,
                    llm_calls: 0,
                },
            );
        }
        assert_eq!(ring.len(), RECENT_LATENCY_CAP);
        assert_eq!(ring.front().map(|r| r.turn.as_str()), Some("t2"));
        assert_eq!(ring.back().map(|r| r.turn.as_str()), Some("t11"));
    }

    #[test]
    fn utterance_timing_tracks_partials_endpoint_and_final() {
        let _tracker = crate::voice::tracker_test_lock();
        let uid = format!("u-latency-{}", std::process::id());
        let tid = format!("t-latency-{}", std::process::id());
        on_speech_start(&uid);
        note_partial(&uid);
        note_partial(&uid);
        mark_endpoint(&uid);
        std::thread::sleep(Duration::from_millis(5));
        mark_final(&uid);
        begin_turn(&tid, &uid);
        {
            let map = turns().lock().unwrap_or_else(|p| p.into_inner());
            let timing = map.get(&tid).expect("回合记录必须建立");
            assert_eq!(timing.partial_count, 2);
            assert!(timing.partial_first_ms.is_some());
            assert!(timing.endpoint_to_final_ms.is_some());
            assert_eq!(timing.prefetch, "none");
        }
        let record = build_record(
            turns()
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .get(&tid)
                .expect("回合记录仍在"),
            "completed",
            Instant::now(),
        );
        assert_eq!(record.partial_count, 2);
        assert!(record.endpoint_to_final_ms >= 5);
        turns()
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .remove(&tid);
    }

    #[test]
    fn latency_audit_source_carries_all_keys_and_no_transcript() {
        let src = include_str!("latency.rs");
        let body = src
            .split("fn audit_latency")
            .nth(1)
            .and_then(|s| s.split("fn emit_finished").next())
            .expect("audit_latency 必须存在");
        for key in [
            "\"turn\"",
            "\"session\"",
            "\"status\"",
            "\"endpoint_to_final_ms\"",
            "\"final_to_bind_ms\"",
            "\"prefetch\"",
            "\"prefetch_age_ms\"",
            "\"context_ms\"",
            "\"turn_total_ms\"",
            "\"stop_to_terminal_ms\"",
            "\"partial_first_ms\"",
            "\"partial_count\"",
            "\"model_first_ms\"",
            "\"model_ms\"",
            "\"first_tool_ms\"",
            "\"llm_calls\"",
            "\"vc.latency\"",
        ] {
            assert!(body.contains(key), "vc.latency 审计必须输出字段 {key}");
        }
        for forbidden in [
            "transcript",
            "title",
            "detail",
            "screenshot",
            "spoken",
            "png",
        ] {
            assert!(
                !body.contains(forbidden),
                "vc.latency 审计不得带敏感字段 {forbidden}"
            );
        }
    }

    #[test]
    fn finish_turn_writes_audit_and_dropped_utterance_is_recorded() {
        let _tracker = crate::voice::tracker_test_lock();
        let app = tauri::test::mock_app();
        let handle = app.handle().clone();
        let turn = format!("t-latency-audit-{}", std::process::id());
        let utterance = format!("u-latency-audit-{}", std::process::id());
        on_speech_start(&utterance);
        mark_endpoint(&utterance);
        std::thread::sleep(Duration::from_millis(5));
        mark_final(&utterance);
        begin_turn(&turn, &utterance);
        note_bind(&turn, "sess-audit");
        note_context(&turn, "hit", 250, 30);
        note_llm_call(&turn);
        note_model_round(&turn, 42);
        note_model_first(&turn);
        note_first_tool(&turn);
        note_stop_request(Some("sess-audit"));
        finish_turn(&handle, &turn, "stopped");
        let log = std::fs::read_to_string(crate::db::data_dir(&handle).join("bot.log"))
            .unwrap_or_default();
        assert!(
            log.contains("vc.latency")
                && log.contains(&turn)
                && log.contains("stopped")
                && log.contains("hit"),
            "回合结束必须写 vc.latency 审计：{log}"
        );
        assert!(
            log.contains("model_first_ms=")
                && log.contains("model_ms=42")
                && log.contains("first_tool_ms=")
                && log.contains("llm_calls=1"),
            "vc.latency 审计必须输出模型段字段：{log}"
        );
        let found: Vec<_> = recent().into_iter().filter(|r| r.turn == turn).collect();
        assert_eq!(found.len(), 1, "一轮结束只写一条延迟记录");
        assert_eq!(found[0].status, "stopped");
        assert_eq!(found[0].prefetch, "hit");
        assert_eq!(found[0].prefetch_age_ms, 250);
        assert_eq!(found[0].context_ms, 30);
        assert_eq!(found[0].llm_calls, 1);
        assert_eq!(found[0].model_ms, 42);
        assert!(found[0].endpoint_to_final_ms >= 5);
        // 同一回合重复收尾幂等：不重复写缓冲/审计
        finish_turn(&handle, &turn, "completed");
        assert_eq!(
            recent().into_iter().filter(|r| r.turn == turn).count(),
            1,
            "重复 finish 必须幂等"
        );

        let dropped = format!("u-latency-drop-{}", std::process::id());
        on_speech_start(&dropped);
        mark_endpoint(&dropped);
        std::thread::sleep(Duration::from_millis(3));
        mark_final(&dropped);
        record_dropped_utterance(&handle, &dropped, "timeout");
        let found = recent()
            .into_iter()
            .find(|r| r.status == "timeout" && r.turn.is_empty());
        let dropped_rec = found.expect("被丢弃句必须写入延迟记录（turn 为空）");
        assert_eq!(dropped_rec.model_first_ms, 0);
        assert_eq!(dropped_rec.model_ms, 0);
        assert_eq!(dropped_rec.first_tool_ms, 0);
        assert_eq!(dropped_rec.llm_calls, 0);
        let log = std::fs::read_to_string(crate::db::data_dir(&handle).join("bot.log"))
            .unwrap_or_default();
        assert!(
            log.contains("vc.latency") && log.contains("timeout"),
            "被丢弃句也必须写 vc.latency 审计"
        );
    }

    #[test]
    fn model_timing_notes_default_to_zero_and_first_wins() {
        let _tracker = crate::voice::tracker_test_lock();
        let uid = format!("u-latency-model-{}", std::process::id());
        let tid = format!("t-latency-model-{}", std::process::id());
        on_speech_start(&uid);
        mark_endpoint(&uid);
        mark_final(&uid);
        begin_turn(&tid, &uid);
        let empty = build_record(
            turns()
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .get(&tid)
                .expect("回合记录必须建立"),
            "completed",
            Instant::now(),
        );
        assert_eq!(empty.model_first_ms, 0);
        assert_eq!(empty.model_ms, 0);
        assert_eq!(empty.first_tool_ms, 0);
        assert_eq!(empty.llm_calls, 0);

        note_bind(&tid, "sess-model");
        std::thread::sleep(Duration::from_millis(5));
        note_model_first(&tid);
        let first_snapshot = turns()
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get(&tid)
            .and_then(|t| t.model_first_ms)
            .expect("首次模型输出必须记下");
        note_llm_call(&tid);
        note_model_round(&tid, 40);
        note_first_tool(&tid);
        std::thread::sleep(Duration::from_millis(5));
        note_model_first(&tid);
        note_first_tool(&tid);
        note_llm_call(&tid);
        note_model_round(&tid, 15);

        let record = build_record(
            turns()
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .get(&tid)
                .expect("回合记录仍在"),
            "completed",
            Instant::now(),
        );
        assert!(
            first_snapshot >= 5,
            "model_first_ms 应相对绑定时刻计时：{first_snapshot}"
        );
        assert_eq!(
            record.model_first_ms, first_snapshot,
            "重复首输出只保留首次"
        );
        assert!(
            record.first_tool_ms >= record.model_first_ms,
            "首个工具调用不早于首个输出"
        );
        assert_eq!(record.model_ms, 55, "多轮请求段累计");
        assert_eq!(record.llm_calls, 2, "请求轮数按次累加");
        turns()
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .remove(&tid);
    }

    #[test]
    fn model_first_falls_back_to_final_when_unbound_and_unknown_turn_is_noop() {
        let _tracker = crate::voice::tracker_test_lock();
        let uid = format!("u-latency-unbound-{}", std::process::id());
        let tid = format!("t-latency-unbound-{}", std::process::id());
        on_speech_start(&uid);
        mark_endpoint(&uid);
        std::thread::sleep(Duration::from_millis(3));
        mark_final(&uid);
        begin_turn(&tid, &uid);
        std::thread::sleep(Duration::from_millis(3));
        note_model_first(&tid);
        let record = build_record(
            turns()
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .get(&tid)
                .expect("回合记录仍在"),
            "completed",
            Instant::now(),
        );
        assert!(
            record.model_first_ms >= 3,
            "未绑定时以终稿时刻为起点：{}",
            record.model_first_ms
        );
        note_model_first("no-such-turn");
        note_model_round("no-such-turn", 10);
        note_first_tool("no-such-turn");
        note_llm_call("no-such-turn");
        turns()
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .remove(&tid);
    }
}
