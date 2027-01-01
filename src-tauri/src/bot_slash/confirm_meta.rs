//! UI 自动化确认弹窗的分级元数据、「始终信任此应用」写入与在途确认列表。
//!
//! 确认内核仍在 `bot_slash.rs`；这里放纯判定与接线辅助，避免把弹窗分级
//! 文案散落在工具层。

use tauri::AppHandle;

use crate::vc::policy::{
    CONFIRM_REASON_ENTER_KEY, CONFIRM_REASON_GENERIC_DANGER, CONFIRM_REASON_IRREVERSIBLE_ACTION,
    CONFIRM_REASON_SCREEN_TARGET, CONFIRM_REASON_UNTITLED_CONTROL, CONFIRM_REASON_UNTRUSTED_APP,
};

/// UI 确认弹窗里「始终信任此应用」要写入的名单条目
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TrustAppTarget {
    /// 弹窗按钮上展示的应用名
    pub(crate) label: String,
    /// 写入 `uiTrustedApps` 的条目（系统上报的应用名或应用标识）
    pub(crate) key: String,
}

impl TrustAppTarget {
    pub(crate) fn new(label: &str, key: &str) -> Self {
        Self {
            label: label.trim().to_string(),
            key: key.trim().to_string(),
        }
    }
}

/// 一次确认请求的分级元数据
#[derive(Debug, Clone)]
pub(super) struct ConfirmMeta {
    pub(super) kind: &'static str,
    pub(super) reason: &'static str,
    pub(super) severity: &'static str,
    pub(super) trust_app: Option<TrustAppTarget>,
}

impl ConfirmMeta {
    pub(super) fn danger() -> Self {
        Self {
            kind: super::CONFIRM_KIND_DANGER,
            reason: CONFIRM_REASON_GENERIC_DANGER,
            severity: "high",
            trust_app: None,
        }
    }

    pub(super) fn file_access() -> Self {
        Self {
            kind: super::CONFIRM_KIND_FILE_ACCESS,
            reason: "file_access",
            severity: "normal",
            trust_app: None,
        }
    }
}

/// 确认原因 → 弹窗分级：只有不可逆动作 / 回车 / 其它危险操作标「高危」，
/// 应用不在信任名单、无标题控件与整屏坐标目标只是普通「需确认」
pub(super) fn confirm_severity(reason: &str) -> &'static str {
    match reason {
        CONFIRM_REASON_UNTRUSTED_APP
        | CONFIRM_REASON_UNTITLED_CONTROL
        | CONFIRM_REASON_SCREEN_TARGET => "normal",
        CONFIRM_REASON_IRREVERSIBLE_ACTION
        | CONFIRM_REASON_ENTER_KEY
        | CONFIRM_REASON_GENERIC_DANGER => "high",
        _ => "high",
    }
}

/// UI 自动化动作确认：带触发原因与可选的「始终信任此应用」目标；分级由
/// 原因推导
pub(crate) async fn ask_ui_confirm<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    tool: &str,
    detail: &str,
    reason: &'static str,
    trust_app: Option<TrustAppTarget>,
    interactive: bool,
    session_id: Option<&str>,
) -> bool {
    let meta = ConfirmMeta {
        kind: super::CONFIRM_KIND_DANGER,
        reason,
        severity: confirm_severity(reason),
        trust_app,
    };
    super::ask_confirm_inner(app, tool, detail, &meta, interactive, session_id)
        .await
        .approved
}

/// 把确认窗「始终信任此应用」写进 `uiTrustedApps`（去重；失败只留审计不拦已批准动作）
pub(super) fn add_trusted_app(app: &AppHandle, target: &TrustAppTarget) {
    let key = target.key.trim();
    if key.is_empty() {
        return;
    }
    let key_owned = key.to_string();
    let res = crate::bot::update_config_file(app, |cfg| {
        ensure_trusted_app_entry(&mut cfg.ui_trusted_apps, &key_owned);
    });
    match res {
        Ok(()) => crate::audit_event!(
            app,
            crate::audit::AuditLevel::Info,
            "ui.trust_app_added",
            "app" => target.label,
            "key" => key,
        ),
        Err(e) => crate::audit_event!(
            app,
            crate::audit::AuditLevel::Warn,
            "ui.trust_app_add_failed",
            "app" => target.label,
            "key" => key,
            "error" => e,
        ),
    }
}

/// 信任名单去重追加（纯函数可测）：空串忽略，已存在原样返回 false
pub(super) fn ensure_trusted_app_entry(list: &mut Vec<String>, key: &str) -> bool {
    let key = key.trim();
    if key.is_empty() || list.iter().any(|x| x.trim() == key) {
        return false;
    }
    list.push(key.to_string());
    true
}

/// 按呈现宿主过滤在途确认：普通会话给主窗口 ConfirmMap，语音会话给浮窗
pub(super) fn pending_confirms_for<R: tauri::Runtime>(
    app: &AppHandle<R>,
    voice: bool,
) -> Vec<PendingConfirmView> {
    const CONFIRM_TIMEOUT_MS: i64 = 60_000;
    let map = crate::db::lock::lock_or_recover(super::confirms(app), "bot_slash confirms");
    let now = crate::db::now_ms();
    let mut rows: Vec<PendingConfirmView> = map
        .iter()
        .filter(|(_, r)| r.voice == voice)
        .map(|(id, r)| PendingConfirmView {
            id: id.clone(),
            tool: r.tool.clone(),
            detail: r.detail.clone(),
            kind: r.kind.clone(),
            reason: r.reason.clone(),
            severity: r.severity.clone(),
            trust_app: r.trust_app.as_ref().map(|t| t.label.clone()),
            session_id: r.session_id.clone(),
            remaining_secs: ((r.created_at_ms + CONFIRM_TIMEOUT_MS - now).max(0) / 1000) as u64,
        })
        .collect();
    rows.sort_by_key(|r| r.remaining_secs);
    rows
}

/// `bot_pending_confirms` / `vc_pending_confirms` 的行载荷（serde camelCase 与前端对齐）。
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingConfirmView {
    pub id: String,
    pub tool: String,
    pub detail: String,
    pub kind: String,
    pub reason: String,
    pub severity: String,
    pub trust_app: Option<String>,
    pub session_id: Option<String>,
    /// 后端 60s deadline 的剩余整秒（0 = 已到期/即将被默认拒绝）
    pub remaining_secs: u64,
}

/// 隐私安全的确认详情（用于审计日志 / 系统通知 / 跳过留痕）：ui_type、
/// 语音浏览器工具与 hand_off_to_chat 的输入 / 选择 / 任务正文（可能来自口述
/// 或密码等私密文本）不进日志与通知，只保留目标定位；确认弹窗（主窗口
/// ConfirmMap 与语音浮窗确认卡）用完整 detail 供用户确认
pub(super) fn private_safe_detail(tool: &str, detail: &str) -> String {
    if tool == "ui_type" {
        return match detail.split_once("输入：") {
            Some((head, _)) => format!("{head}输入内容已隐去（在确认弹窗中查看）"),
            None => "ui_type 输入内容已隐去（在确认弹窗中查看）".to_string(),
        };
    }
    if tool == "hand_off_to_chat" {
        return match detail.split_once("任务：") {
            Some((head, _)) => format!("{head}任务内容已隐去（在确认弹窗中查看）"),
            None => "hand_off_to_chat 任务内容已隐去（在确认弹窗中查看）".to_string(),
        };
    }
    if tool.starts_with("browser_") {
        for (sep, label) in [
            ("输入：", "输入内容已隐去（在确认弹窗中查看）"),
            ("选择：", "选择内容已隐去（在确认弹窗中查看）"),
        ] {
            if let Some((head, _)) = detail.split_once(sep) {
                return format!("{head}{label}");
            }
        }
    }
    crate::bot::truncate_for_log(detail, 120)
}

/// 等一次确认应答：500ms 片轮询，先收应答后判停止/超时（答案优先）。
/// oneshot 关闭（/stop 摘走条目等路径）必须立即退出——关闭的通道每次
/// poll 立即就绪，继续循环就退化成无让出的忙等烧到 60s deadline。
/// 返回 (应答, 是否因 /stop 退出)。
pub(super) async fn wait_confirm_reply(
    mut rx: tokio::sync::oneshot::Receiver<super::ConfirmReply>,
    is_stopped: impl Fn() -> bool,
) -> (Option<super::ConfirmReply>, bool) {
    let _wait_guard = crate::vc::r#override::user_wait_started();
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(60);
    loop {
        match tokio::time::timeout(std::time::Duration::from_millis(500), &mut rx).await {
            Ok(Ok(reply)) => return (Some(reply), false),
            // 通道关闭多半是 /stop 摘走了条目——回查一次以保住审计里的拒绝原因
            Ok(Err(_)) => return (None, is_stopped()),
            Err(_) => {}
        }
        if is_stopped() {
            return (None, true);
        }
        if tokio::time::Instant::now() >= deadline {
            return (None, false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vc::policy::{
        CONFIRM_REASON_ENTER_KEY, CONFIRM_REASON_IRREVERSIBLE_ACTION, CONFIRM_REASON_SCREEN_TARGET,
        CONFIRM_REASON_UNTITLED_CONTROL, CONFIRM_REASON_UNTRUSTED_APP,
    };

    #[test]
    fn trusted_app_entry_is_appended_once() {
        let mut list = vec!["Google Chrome".to_string()];
        assert!(!ensure_trusted_app_entry(&mut list, " Google Chrome "));
        assert_eq!(list, vec!["Google Chrome".to_string()]);
        assert!(ensure_trusted_app_entry(&mut list, "com.google.Chrome"));
        assert_eq!(
            list,
            vec!["Google Chrome".to_string(), "com.google.Chrome".to_string()]
        );
        assert!(!ensure_trusted_app_entry(&mut list, "  "));
    }

    #[test]
    fn confirm_severity_distinguishes_trust_prompts_from_irreversible() {
        assert_eq!(confirm_severity(CONFIRM_REASON_UNTRUSTED_APP), "normal");
        assert_eq!(confirm_severity(CONFIRM_REASON_UNTITLED_CONTROL), "normal");
        assert_eq!(confirm_severity(CONFIRM_REASON_SCREEN_TARGET), "normal");
        assert_eq!(confirm_severity(CONFIRM_REASON_IRREVERSIBLE_ACTION), "high");
        assert_eq!(confirm_severity(CONFIRM_REASON_ENTER_KEY), "high");
        assert_eq!(confirm_severity(CONFIRM_REASON_GENERIC_DANGER), "high");
    }
}
