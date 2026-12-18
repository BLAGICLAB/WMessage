use super::*;

pub(super) fn validate_content(content: &str) -> CommandResult<String> {
    let t = content.trim();
    if t.is_empty() {
        return Err(CommandError::InvalidArgument {
            field: "content".into(),
            value: content.to_string(),
            reason: "定时任务内容不能为空".into(),
        });
    }
    if t.chars().count() > MAX_JOB_CONTENT {
        return Err(CommandError::InvalidArgument {
            field: "content".into(),
            value: content.to_string(),
            reason: format!("定时任务内容超过 {MAX_JOB_CONTENT} 字上限"),
        });
    }
    Ok(t.to_string())
}

/// 作业类型归一化：缺省 = 内容型；只收 content / app 两值
pub fn normalize_job_kind(raw: Option<&str>) -> Result<String, String> {
    match raw.map(str::trim) {
        None | Some("") => Ok(JOB_KIND_CONTENT.to_string()),
        Some(JOB_KIND_CONTENT) => Ok(JOB_KIND_CONTENT.to_string()),
        Some(JOB_KIND_APP) => Ok(JOB_KIND_APP.to_string()),
        Some(other) => Err(format!(
            "kind 只接受 {JOB_KIND_CONTENT} / {JOB_KIND_APP}（收到「{other}」）"
        )),
    }
}

/// 程序参数规范化：空/缺 = None；非空必须是 JSON 对象且序列化 ≤ 64KB。
/// 入库统一 compact 串，同一份参数只有一种落库形态。
pub fn normalize_app_params(raw: Option<&str>) -> Result<Option<String>, String> {
    let Some(t) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    let parsed: serde_json::Value =
        serde_json::from_str(t).map_err(|e| format!("appParams 不是合法 JSON：{e}"))?;
    if !parsed.is_object() {
        return Err("appParams 必须是 JSON 对象（表单字段键值）".into());
    }
    let compact =
        serde_json::to_string(&parsed).map_err(|e| format!("appParams 序列化失败：{e}"))?;
    if compact.len() > MAX_APP_PARAMS_BYTES {
        return Err(format!("appParams 超过 {MAX_APP_PARAMS_BYTES} 字节上限"));
    }
    Ok(Some(compact))
}

/// 程序型作业的目标程序校验：存在 / 未归档 / 一次性（batch）。
pub(crate) fn validate_app_job_target(
    conn: &rusqlite::Connection,
    app_id: &str,
) -> Result<crate::db::apps::App, CommandError> {
    use crate::apps::commands::manifest_contract as mc;
    let reject = |reason: String| CommandError::InvalidArgument {
        field: "appId".into(),
        value: app_id.to_string(),
        reason,
    };
    let app = crate::db::apps::get_app(conn, app_id)
        .map_err(CommandError::DbError)?
        .ok_or_else(|| reject(format!("未找到程序「{app_id}」")))?;
    if app.status == mc::STATUS_ARCHIVED {
        return Err(reject(format!(
            "程序「{}」已归档，不能设为定时作业",
            app.name
        )));
    }
    if app.runtime == mc::RUNTIME_SESSION {
        return Err(reject(format!(
            "程序「{}」是常驻会话程序，定时作业暂只支持一次性程序",
            app.name
        )));
    }
    Ok(app)
}
