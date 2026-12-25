//! ui_batch：把一组确定性的桌面界面动作打包成一个批次，按顺序直接执行。
//!
//! 推理与确定性动作分开：看界面、决定下一步留给模型逐轮推理；已经看清目标、
//! 中间不需要观察的连续动作一次提交、逐步直跑，减少模型往返。批次不是并发
//! 执行——同一时刻只有一个前台窗口，每步仍逐个调用单工具，逐道过安全闸、
//! 确认与会话预算；首个失败或被拒的步骤即停，其余步骤记为已跳过，每步状态
//! 通过 `bot-ui-step` 广播给前端。

use tauri::AppHandle;

use crate::bot::registry::{ToolResult, ToolStatus};
use crate::bot::StopGuard;

/// 单批最多步骤数（与 schema 的 maxItems 同口径）
pub(crate) const MAX_STEPS: usize = 12;
/// 步骤事件 detail 的截断长度（只作状态摘要，字幕不读它）
const DETAIL_MAX_CHARS: usize = 80;

#[derive(Clone, Copy, PartialEq, Eq)]
enum BatchAction {
    ActivateWindow,
    UiClick,
    UiType,
    UiKey,
    UiScroll,
    WaitForElement,
}

impl BatchAction {
    fn parse(raw: &str) -> Option<Self> {
        match raw.trim() {
            "activate_window" => Some(Self::ActivateWindow),
            "ui_click" => Some(Self::UiClick),
            "ui_type" => Some(Self::UiType),
            "ui_key" => Some(Self::UiKey),
            "ui_scroll" => Some(Self::UiScroll),
            "wait_for_element" => Some(Self::WaitForElement),
            _ => None,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::ActivateWindow => "activate_window",
            Self::UiClick => "ui_click",
            Self::UiType => "ui_type",
            Self::UiKey => "ui_key",
            Self::UiScroll => "ui_scroll",
            Self::WaitForElement => "wait_for_element",
        }
    }
}

struct BatchStep {
    action: BatchAction,
    window_id: String,
    target: Option<String>,
    text: Option<String>,
    key: Option<String>,
    direction: Option<String>,
    lines: Option<i64>,
    query: Option<String>,
    timeout_ms: Option<i64>,
}

/// 全量预检：任何一步参数不合法整批拒绝、零执行。
///
/// 预检只拦「必然会被单工具参数闸拒绝」的错——不替代单工具的窗口 / 权限 /
/// 确认 / 预算闸（那些仍逐步执行时逐道过）。
fn parse_steps(args: &str) -> Result<Vec<BatchStep>, String> {
    let v = crate::bot::parse_args(args);
    let raw_steps = v.get("steps").and_then(|s| s.as_array()).ok_or_else(|| {
        format!("ui_batch 缺少 steps 参数（按顺序排列的动作数组，1-{MAX_STEPS} 步）")
    })?;
    if raw_steps.is_empty() {
        return Err("ui_batch 的 steps 不能为空：至少给 1 个动作步骤".into());
    }
    if raw_steps.len() > MAX_STEPS {
        return Err(format!(
            "ui_batch 的 steps 最多 {MAX_STEPS} 步（收到 {} 步）：只把已经看清目标的确定性动作放进同一批，其余步骤等看过界面再发下一批",
            raw_steps.len()
        ));
    }
    let top_window = v
        .get("windowId")
        .and_then(|x| x.as_str())
        .map(str::trim)
        .unwrap_or("")
        .to_string();
    let mut steps = Vec::with_capacity(raw_steps.len());
    for (i, raw) in raw_steps.iter().enumerate() {
        let n = i + 1;
        let obj = raw.as_object().ok_or_else(|| {
            format!("ui_batch 第 {n} 步格式不对：每一步必须是对象（至少含 action）")
        })?;
        let action_raw = obj
            .get("action")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .trim();
        let action = BatchAction::parse(action_raw).ok_or_else(|| {
            format!(
                "ui_batch 第 {n} 步的 action「{action_raw}」不支持：只接受 activate_window / ui_click / ui_type / ui_key / ui_scroll / wait_for_element；list_windows / ui_inspect / screenshot 是观察步骤，留在批次外用"
            )
        })?;
        let step_window = obj
            .get("windowId")
            .and_then(|x| x.as_str())
            .map(str::trim)
            .unwrap_or("");
        let window_id = if step_window.is_empty() {
            top_window.clone()
        } else {
            step_window.to_string()
        };
        if window_id.is_empty() {
            return Err(format!(
                "ui_batch 第 {n} 步缺少 windowId（顶层 windowId 也没给）：先用 list_windows 拿窗口 id"
            ));
        }
        let field = |name: &str| -> Option<String> {
            obj.get(name)
                .and_then(|x| x.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        };
        let mut step = BatchStep {
            action,
            window_id,
            target: None,
            text: None,
            key: None,
            direction: None,
            lines: None,
            query: None,
            timeout_ms: None,
        };
        match action {
            BatchAction::ActivateWindow => {}
            BatchAction::UiClick => {
                step.target = Some(field("target").ok_or_else(|| {
                    format!(
                        "ui_batch 第 {n} 步（ui_click）缺少 target 参数（控件 id 或标题关键词）"
                    )
                })?);
            }
            BatchAction::UiType => {
                step.target = Some(field("target").ok_or_else(|| {
                    format!("ui_batch 第 {n} 步（ui_type）缺少 target 参数（控件 id 或标题关键词）")
                })?);
                let text = obj
                    .get("text")
                    .and_then(|x| x.as_str())
                    .unwrap_or("")
                    .to_string();
                if text.is_empty() {
                    return Err(format!(
                        "ui_batch 第 {n} 步（ui_type）缺少 text 参数（要输入的内容）"
                    ));
                }
                if text.contains('\n') || text.contains('\r') {
                    return Err(format!(
                        "ui_batch 第 {n} 步（ui_type）拒绝带换行符的文本：注入换行等于按回车键，目标应用会当场发送 / 提交；多行内容按行拆成多次 ui_type 或分成多个批次"
                    ));
                }
                step.text = Some(text);
            }
            BatchAction::UiKey => {
                let key = field("key")
                    .ok_or_else(|| format!("ui_batch 第 {n} 步（ui_key）缺少 key 参数"))?;
                if crate::ui::parse_ui_key(&key).is_none() {
                    return Err(format!(
                        "ui_batch 第 {n} 步（ui_key）的键名「{key}」不在白名单内：只接受 enter / tab / escape / backspace / delete / home / end / pageup / pagedown / up / down / left / right / find / selectAll，不接受任意组合键"
                    ));
                }
                step.key = Some(key);
            }
            BatchAction::UiScroll => {
                let raw_dir = field("direction").ok_or_else(|| {
                    format!("ui_batch 第 {n} 步（ui_scroll）缺少 direction 参数（up / down）")
                })?;
                let dir = raw_dir.to_ascii_lowercase();
                if dir != "up" && dir != "down" {
                    return Err(format!(
                        "ui_batch 第 {n} 步（ui_scroll）的 direction 只接受 up（上滚，往回看）或 down（下滚），收到「{raw_dir}」"
                    ));
                }
                step.direction = Some(dir);
                step.lines = obj.get("lines").and_then(|x| x.as_i64());
            }
            BatchAction::WaitForElement => {
                step.query = Some(field("query").ok_or_else(|| {
                    format!(
                        "ui_batch 第 {n} 步（wait_for_element）缺少 query 参数（要找的控件标题 / 角色关键词）"
                    )
                })?);
                step.timeout_ms = obj.get("timeoutMs").and_then(|x| x.as_i64());
            }
        }
        steps.push(step);
    }
    Ok(steps)
}

/// 单步 → 对应单工具的入参 JSON（预检后的归一化值，windowId 已补全）
fn step_args(step: &BatchStep) -> String {
    let mut v = serde_json::Map::new();
    v.insert("windowId".into(), serde_json::json!(step.window_id));
    match step.action {
        BatchAction::ActivateWindow => {}
        BatchAction::UiClick => {
            v.insert(
                "target".into(),
                serde_json::json!(step.target.as_deref().unwrap_or_default()),
            );
        }
        BatchAction::UiType => {
            v.insert(
                "target".into(),
                serde_json::json!(step.target.as_deref().unwrap_or_default()),
            );
            v.insert(
                "text".into(),
                serde_json::json!(step.text.as_deref().unwrap_or_default()),
            );
        }
        BatchAction::UiKey => {
            v.insert(
                "key".into(),
                serde_json::json!(step.key.as_deref().unwrap_or_default()),
            );
        }
        BatchAction::UiScroll => {
            v.insert(
                "direction".into(),
                serde_json::json!(step.direction.as_deref().unwrap_or_default()),
            );
            if let Some(lines) = step.lines {
                v.insert("lines".into(), serde_json::json!(lines));
            }
        }
        BatchAction::WaitForElement => {
            v.insert(
                "query".into(),
                serde_json::json!(step.query.as_deref().unwrap_or_default()),
            );
            if let Some(ms) = step.timeout_ms {
                v.insert("timeoutMs".into(), serde_json::json!(ms));
            }
        }
    }
    serde_json::Value::Object(v).to_string()
}

async fn execute_step<R: tauri::Runtime>(
    app: &AppHandle<R>,
    step: &BatchStep,
    interactive: bool,
    session_id: Option<&str>,
) -> ToolResult {
    let args = step_args(step);
    // 批内步骤关闭逐步反馈：整批只在最后附一张当前界面截图，避免 12 步批
    // 每步等一次 settle 截图、也避免中间步骤截图浪费每轮张数额度
    match step.action {
        BatchAction::ActivateWindow => {
            super::tool_activate_window(app, &args, session_id, false).await
        }
        BatchAction::UiClick => {
            super::tool_ui_click(app, &args, interactive, session_id, false).await
        }
        BatchAction::UiType => {
            super::tool_ui_type(app, &args, interactive, session_id, false).await
        }
        BatchAction::UiKey => super::tool_ui_key(app, &args, interactive, session_id, false).await,
        BatchAction::UiScroll => {
            super::tool_ui_scroll(app, &args, interactive, session_id, false).await
        }
        BatchAction::WaitForElement => super::tool_wait_for_element(app, &args).await,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum StepOutcome {
    Ok,
    Warn,
    Failed,
    Denied,
    Skipped,
}

impl StepOutcome {
    fn from_tool_status(status: ToolStatus) -> Self {
        match status {
            ToolStatus::Ok => Self::Ok,
            ToolStatus::Warn => Self::Warn,
            ToolStatus::Error => Self::Failed,
            ToolStatus::Denied => Self::Denied,
        }
    }

    fn wire(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Warn => "warn",
            Self::Failed => "failed",
            Self::Denied => "denied",
            Self::Skipped => "skipped",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Ok => "完成",
            Self::Warn => "完成（有告警）",
            Self::Failed => "失败",
            Self::Denied => "被拒",
            Self::Skipped => "已跳过",
        }
    }
}

fn step_event_payload(
    index: usize,
    total: usize,
    action: &str,
    status: &str,
    detail: &str,
) -> serde_json::Value {
    serde_json::json!({
        "index": index,
        "total": total,
        "action": action,
        "status": status,
        "detail": detail,
    })
}

fn emit_step<R: tauri::Runtime>(
    app: &AppHandle<R>,
    session_id: Option<&str>,
    index: usize,
    total: usize,
    action: &str,
    status: &str,
    detail: &str,
) {
    crate::bot::stream_log::emit_recorded(
        app,
        session_id,
        "bot-ui-step",
        step_event_payload(index, total, action, status, detail),
    );
}

fn summarize_detail(text: &str) -> String {
    let first = text
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("");
    crate::bot::truncate_for_log(first, DETAIL_MAX_CHARS)
}

fn append_skipped<R: tauri::Runtime>(
    app: &AppHandle<R>,
    session_id: Option<&str>,
    steps: &[BatchStep],
    from: usize,
    total: usize,
    outcomes: &mut Vec<StepOutcome>,
    lines: &mut Vec<String>,
    detail: &str,
) {
    for (j, step) in steps.iter().enumerate().skip(from) {
        let idx = j + 1;
        let outcome = StepOutcome::Skipped;
        outcomes.push(outcome);
        emit_step(
            app,
            session_id,
            idx,
            total,
            step.action.name(),
            outcome.wire(),
            detail,
        );
        lines.push(format!(
            "{idx}. [{}] {}：{detail}",
            outcome.label(),
            step.action.name()
        ));
    }
}

/// ui_batch：一次提交多步确定性桌面动作，按顺序逐步直接执行（不是并发）。
pub async fn tool_ui_batch<R: tauri::Runtime>(
    app: &AppHandle<R>,
    args: &str,
    interactive: bool,
    session_id: Option<&str>,
    stop: Option<&StopGuard>,
) -> ToolResult {
    let steps = match parse_steps(args) {
        Ok(s) => s,
        Err(msg) => return ToolResult::denied(msg),
    };
    let total = steps.len();
    let mut outcomes: Vec<StepOutcome> = Vec::with_capacity(total);
    let mut lines: Vec<String> = Vec::with_capacity(total + 1);
    let mut last_ok_window: Option<String> = None;
    let mut executed = 0usize;
    let mut stopped = false;
    for (i, step) in steps.iter().enumerate() {
        let index = i + 1;
        if stop.is_some_and(|guard| guard.stopped()) {
            stopped = true;
            append_skipped(
                app,
                session_id,
                &steps,
                i,
                total,
                &mut outcomes,
                &mut lines,
                "已停止，未执行",
            );
            break;
        }
        emit_step(
            app,
            session_id,
            index,
            total,
            step.action.name(),
            "running",
            "",
        );
        let res = execute_step(app, step, interactive, session_id).await;
        executed += 1;
        let outcome = StepOutcome::from_tool_status(res.status);
        emit_step(
            app,
            session_id,
            index,
            total,
            step.action.name(),
            outcome.wire(),
            &summarize_detail(&res.text),
        );
        lines.push(format!(
            "{index}. [{}] {}",
            outcome.label(),
            step.action.name()
        ));
        let body = res.text.trim();
        if !body.is_empty() {
            for line in body.lines() {
                lines.push(format!("   {line}"));
            }
        }
        if res.status.is_success() {
            last_ok_window = Some(step.window_id.clone());
        }
        outcomes.push(outcome);
        if !res.status.is_success() {
            append_skipped(
                app,
                session_id,
                &steps,
                i + 1,
                total,
                &mut outcomes,
                &mut lines,
                "前一步未成功，未执行",
            );
            break;
        }
    }
    let any_success = outcomes
        .iter()
        .any(|o| matches!(o, StepOutcome::Ok | StepOutcome::Warn));
    let any_failed = outcomes
        .iter()
        .any(|o| matches!(o, StepOutcome::Failed | StepOutcome::Denied));
    let any_error = outcomes.iter().any(|o| matches!(o, StepOutcome::Failed));
    let any_denied = outcomes.iter().any(|o| matches!(o, StepOutcome::Denied));
    let any_warn = outcomes.iter().any(|o| matches!(o, StepOutcome::Warn));
    let any_skipped = outcomes.iter().any(|o| matches!(o, StepOutcome::Skipped));
    let status = if !any_success && any_failed {
        if any_denied && !any_error {
            ToolStatus::Denied
        } else {
            ToolStatus::Error
        }
    } else if !any_success {
        ToolStatus::Denied
    } else if any_failed {
        ToolStatus::Error
    } else if any_warn || any_skipped {
        ToolStatus::Warn
    } else {
        ToolStatus::Ok
    };
    let mut text = format!(
        "批量操作（按顺序逐步直接执行，首错 / 被拒即停）：共 {total} 步，已执行 {executed} 步{}。\n{}",
        if stopped { "，已停止" } else { "" },
        lines.join("\n")
    );
    if total > 1 {
        text.push_str(
            "\n注：批量只附最后状态的界面截图（模型能看图且本轮张数未用尽时），各步骤结果见上。",
        );
    }
    let mut inline_images = Vec::new();
    if any_success && crate::vc::is_vc_session(session_id) {
        if let Some(wid) = last_ok_window.as_deref() {
            if let Ok(w) = super::gate_window(app, wid) {
                let fb =
                    super::vc_action_feedback(app, true, session_id, wid, &w.app, &w.title, None)
                        .await;
                inline_images = fb.apply(&mut text);
            }
        }
    }
    ToolResult {
        text,
        refs: Vec::new(),
        status,
        images: Vec::new(),
        file_changes: Vec::new(),
        card: None,
        inline_images: if inline_images.is_empty() {
            None
        } else {
            Some(Box::new(inline_images))
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_preflight_err(args: &str, needle: &str) {
        let err = parse_steps(args).err().unwrap_or_else(|| {
            panic!("预期预检拒绝（{needle}），却通过了：{args}");
        });
        assert!(
            err.contains(needle),
            "拒绝文案应包含「{needle}」，收到：{err}"
        );
    }

    #[test]
    fn preflight_rejects_bad_batches_before_any_execution() {
        assert_preflight_err("{}", "steps");
        assert_preflight_err(r#"{"steps":[]}"#, "不能为空");
        let thirteen = serde_json::json!({
            "windowId": "w1",
            "steps": (0..13).map(|_| serde_json::json!({"action":"activate_window"})).collect::<Vec<_>>()
        });
        assert_preflight_err(&thirteen.to_string(), "最多 12 步");
        assert_preflight_err(
            r#"{"windowId":"w1","steps":[{"action":"ui_inspect"}]}"#,
            "不支持",
        );
        assert_preflight_err(
            r#"{"windowId":"w1","steps":[{"action":"ui_inspect"}]}"#,
            "观察步骤",
        );
        assert_preflight_err(r#"{"steps":[{"action":"activate_window"}]}"#, "windowId");
        assert_preflight_err(
            r#"{"windowId":"w1","steps":[{"action":"ui_click"}]}"#,
            "target",
        );
        assert_preflight_err(
            r#"{"windowId":"w1","steps":[{"action":"ui_type","target":"输入框"}]}"#,
            "text",
        );
        assert_preflight_err(
            r#"{"windowId":"w1","steps":[{"action":"ui_type","target":"输入框","text":"第一行\n第二行"}]}"#,
            "换行",
        );
        assert_preflight_err(
            r#"{"windowId":"w1","steps":[{"action":"ui_key","key":"cmd+a"}]}"#,
            "白名单",
        );
        assert_preflight_err(
            r#"{"windowId":"w1","steps":[{"action":"ui_scroll","direction":"left"}]}"#,
            "direction",
        );
        assert_preflight_err(
            r#"{"windowId":"w1","steps":[{"action":"wait_for_element"}]}"#,
            "query",
        );
        // 第 2 步错：整批拒绝，第 1 步也不能先执行
        assert_preflight_err(
            r#"{"windowId":"w1","steps":[{"action":"activate_window"},{"action":"ui_click"}]}"#,
            "第 2 步",
        );
    }

    #[test]
    fn preflight_resolves_window_override_and_keeps_step_params() {
        let steps = parse_steps(
            r#"{
              "windowId": "w-top",
              "steps": [
                {"action": "activate_window"},
                {"action": "ui_type", "windowId": "w-2", "target": "搜索", "text": "你好"},
                {"action": "ui_scroll", "direction": "Down", "lines": 7},
                {"action": "ui_key", "key": "Enter"},
                {"action": "wait_for_element", "query": "发送", "timeoutMs": 1200}
              ]
            }"#,
        )
        .expect("合法批次必须通过预检");
        assert_eq!(steps.len(), 5);
        assert_eq!(steps[0].window_id, "w-top", "顶层 windowId 供整批复用");
        assert_eq!(steps[1].window_id, "w-2", "步骤内 windowId 覆盖顶层");
        let typed: serde_json::Value =
            serde_json::from_str(&step_args(&steps[1])).expect("步骤参数必须是合法 JSON");
        assert_eq!(typed["windowId"], "w-2");
        assert_eq!(typed["target"], "搜索");
        assert_eq!(typed["text"], "你好", "输入文本不能被 trim 改写");
        let scrolled: serde_json::Value =
            serde_json::from_str(&step_args(&steps[2])).expect("步骤参数必须是合法 JSON");
        assert_eq!(scrolled["direction"], "down");
        assert_eq!(scrolled["lines"], 7);
        let waited: serde_json::Value =
            serde_json::from_str(&step_args(&steps[4])).expect("步骤参数必须是合法 JSON");
        assert_eq!(waited["timeoutMs"], 1200);
    }

    #[test]
    fn schema_and_registry_registration_match_batch_contract() {
        let def = crate::bot::registry::tools_index()
            .get("ui_batch")
            .expect("ui_batch 必须登记进 TOOLS_TABLE");
        assert!(
            def.mutating,
            "ui_batch 能在别的应用里产生真实副作用，必须是变更类"
        );
        assert!(
            def.claims_patterns.contains(&"已点击")
                && def.claims_patterns.contains(&"已输入")
                && def.claims_patterns.contains(&"已按下"),
            "批次里动作的成功话术必须能对上凭证"
        );
        let schema: serde_json::Value =
            serde_json::from_str(def.schema).expect("ui_batch schema 必须是合法 JSON");
        assert_eq!(schema["function"]["name"], "ui_batch");
        let params = &schema["function"]["parameters"];
        assert_eq!(params["required"], serde_json::json!(["steps"]));
        assert_eq!(params["properties"]["steps"]["maxItems"], 12);
        let actions = params["properties"]["steps"]["items"]["properties"]["action"]["enum"]
            .as_array()
            .expect("action 必须是枚举");
        for name in [
            "activate_window",
            "ui_click",
            "ui_type",
            "ui_key",
            "ui_scroll",
            "wait_for_element",
        ] {
            assert!(
                actions.iter().any(|a| a.as_str() == Some(name)),
                "schema 缺动作 {name}"
            );
        }
        assert!(
            !actions.iter().any(|a| a.as_str() == Some("ui_inspect")),
            "观察类工具不得进批次"
        );
    }

    #[test]
    fn preflight_denial_emits_no_step_events() {
        let app = tauri::test::mock_app();
        let handle = app.handle().clone();
        let sid = format!("ui-batch-pre-{}", uuid::Uuid::new_v4());
        crate::bot::stream_log::begin(&sid);
        let args =
            r#"{"windowId":"w1","steps":[{"action":"activate_window"},{"action":"ui_click"}]}"#;
        let res =
            tauri::async_runtime::block_on(tool_ui_batch(&handle, args, false, Some(&sid), None));
        assert_eq!(res.status, ToolStatus::Denied);
        assert!(
            res.text.contains("第 2 步"),
            "预检错误必须指向出错步骤：{}",
            res.text
        );
        let replay = crate::bot::stream_log::replay(&sid, 0);
        assert!(
            replay.events.iter().all(|e| e.event != "bot-ui-step"),
            "预检拒绝必须零执行、零步骤事件"
        );
        crate::bot::stream_log::finish(&sid);
    }

    #[test]
    fn stopped_before_first_step_skips_everything_with_steps_visible() {
        let app = tauri::test::mock_app();
        let handle = app.handle().clone();
        let guard = StopGuard::new_for_test();
        guard.force_stop();
        let sid = format!("ui-batch-stop-{}", uuid::Uuid::new_v4());
        crate::bot::stream_log::begin(&sid);
        let args = r#"{"windowId":"w1","steps":[{"action":"activate_window"},{"action":"ui_click","target":"发送"}]}"#;
        let res = tauri::async_runtime::block_on(tool_ui_batch(
            &handle,
            args,
            false,
            Some(&sid),
            Some(&guard),
        ));
        assert_eq!(res.status, ToolStatus::Denied);
        assert!(res.text.contains("已停止"), "要说明停止原因：{}", res.text);
        assert!(
            res.text.contains("已跳过"),
            "余步要逐条标为已跳过：{}",
            res.text
        );
        let replay = crate::bot::stream_log::replay(&sid, 0);
        let steps: Vec<_> = replay
            .events
            .iter()
            .filter(|e| e.event == "bot-ui-step")
            .collect();
        assert_eq!(steps.len(), 2, "每一步都要广播可见状态");
        for (i, ev) in steps.iter().enumerate() {
            assert_eq!(ev.payload["index"], i + 1);
            assert_eq!(ev.payload["total"], 2);
            assert_eq!(ev.payload["status"], "skipped");
            assert_eq!(
                ev.payload["action"],
                if i == 0 {
                    "activate_window"
                } else {
                    "ui_click"
                }
            );
            assert!(
                ev.payload["detail"].as_str().is_some(),
                "载荷要带 detail 字段"
            );
        }
        crate::bot::stream_log::finish(&sid);
    }

    #[test]
    #[allow(clippy::await_holding_lock)]
    // 与 ui::tests / vc::runner 用例互斥：这里要确保 UI 自动化开关为关（共享 flag 文件）
    fn first_step_denied_stops_remaining_and_reports_each_step() {
        let app = tauri::test::mock_app();
        let handle = app.handle().clone();
        let _g = crate::ui::UI_FLAG_TEST_LOCK
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        let dir = crate::paths::flags_dir(&handle);
        let _ = std::fs::remove_file(dir.join("ui-enabled.flag"));
        let sid = format!("ui-batch-run-{}", uuid::Uuid::new_v4());
        crate::bot::stream_log::begin(&sid);
        let args = r#"{"windowId":"w1","steps":[{"action":"ui_click","target":"发送"},{"action":"ui_key","key":"enter"}]}"#;
        let res =
            tauri::async_runtime::block_on(tool_ui_batch(&handle, args, false, Some(&sid), None));
        assert_eq!(res.status, ToolStatus::Denied, "首步被拒且零成功 → Denied");
        assert!(
            res.text.contains("UI 自动化未开启"),
            "首步拒绝原因要原样带给模型：{}",
            res.text
        );
        assert!(
            res.text.contains("前一步未成功，未执行"),
            "后续步骤要标为已跳过：{}",
            res.text
        );
        let replay = crate::bot::stream_log::replay(&sid, 0);
        let steps: Vec<_> = replay
            .events
            .iter()
            .filter(|e| e.event == "bot-ui-step")
            .collect();
        let states: Vec<(&str, &str)> = steps
            .iter()
            .map(|e| {
                (
                    e.payload["status"].as_str().unwrap_or(""),
                    e.payload["action"].as_str().unwrap_or(""),
                )
            })
            .collect();
        assert_eq!(
            states,
            vec![
                ("running", "ui_click"),
                ("denied", "ui_click"),
                ("skipped", "ui_key"),
            ],
            "每步要先 running 再终态，余步标 skipped"
        );
        crate::bot::stream_log::finish(&sid);
    }
}
