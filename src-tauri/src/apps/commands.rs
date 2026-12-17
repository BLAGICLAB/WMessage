//! apps 模块 Tauri commands：list/run/create/archive/恢复 + 运行历史/版本回滚
//!
//! 入参字段名（camelCase）即 manifest 的字段名（name/description/icon/...）；
//! manifest 字段约束是 AI 上架工具的合同（设计稿 `docs/APPS-DESIGN-2026-10-15.md`
//! §2 与 M1 代码规范文档的 `docs/APP-DEV-CONVENTIONS.md`）。
//! 修改/删除元数据的 bot 路径走 manage 核（apps_update_files），页面路径
//! 只保留用户主动的归档/恢复/回滚——命令层不再有全量 update 口。

use std::path::PathBuf;

use serde::Deserialize;
use tauri::AppHandle;

use crate::apps::commands::manifest_contract as mc;
use crate::apps::{self as apps_runner, AppRunResult};
use crate::db::apps as db_apps;
use crate::db::apps::{App, AppRun};
use crate::error::{CommandError, CommandResult};

/// 程序页 M2 全量视图（草稿 + 已启用，按 updated_at 倒序）：
/// 草稿卡带「草稿」徽章可试跑，归档不出现在程序页
#[tauri::command]
pub async fn apps_list_active(app: AppHandle) -> CommandResult<Vec<App>> {
    tauri::async_runtime::spawn_blocking(move || {
        let conn = crate::db::open_db(&app).map_err(CommandError::DbError)?;
        db_apps::list_active_apps(&conn).map_err(CommandError::DbError)
    })
    .await
    .map_err(|e| CommandError::from(format!("程序列表线程 join 失败：{e}")))?
}

/// 跑一个 app。表单模式把 `params` 传 JSON 串；文件夹模式传 None
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunArgs {
    pub id: String,
    pub params: Option<String>,
    pub timeout_secs: Option<u64>,
}

#[tauri::command]
pub async fn apps_run(app: AppHandle, args: RunArgs) -> CommandResult<AppRunResult> {
    let a = {
        let app2 = app.clone();
        let id = args.id.clone();
        tauri::async_runtime::spawn_blocking(move || {
            db_apps::get_app(&open_db_or(&app2)?, &id)
                .map_err(CommandError::DbError)?
                .ok_or_else(|| CommandError::TaskNotFound(id.clone()))
        })
        .await
        .map_err(|e| CommandError::from(format!("程序读取线程 join 失败：{e}")))?
    }?;
    // M2 试跑闭环：草稿可运行（AI 创建后用户先试跑再上架）；归档不可运行
    if a.status == mc::STATUS_ARCHIVED {
        return Err(CommandError::InvalidArgument {
            field: "id".into(),
            value: a.status.clone(),
            reason: "已归档程序不可运行".into(),
        });
    }
    // Python 执行面统一闸：「允许机器人执行 Python」关着且非 yolo 时，程序页
    // 同样不能跑——同一执行面同一口径，关掉开关不能只挡工具不挡程序
    crate::py::commands::ensure_py_enabled(&app).map_err(|reason| {
        CommandError::InvalidArgument {
            field: "pythonEnabled".into(),
            value: "false".into(),
            reason,
        }
    })?;
    // 超时来源优先级：调用方显式传入 > 程序声明的运行时长 > 内置默认。
    // 程序声明是**这个程序自己的属性**（登记时就知道它要跑多久），
    // 全局墙钟不该拿小程序的尺子量批量程序。resolve_run_timeout 统一把
    // 结果钳到 apps 天花板（1800s）——谁给的数都越不过那道顶。
    let timeout = resolve_run_timeout(args.timeout_secs, a.timeout_secs);
    // 执行内部阻塞等子进程至多 timeout 秒，必须挪进阻塞线程池（钉死 async
    // worker 会拖垮其余命令）；不持全局写锁——长跑的子进程不能挡住别的写者，
    // 内部两次短写靠 busy_timeout 兜底。
    // 停止接线：每次运行起一个后台 StopGuard（非交互、无会话归属），令牌
    // 传进阻塞运行——/stop 全停与退出清理都能中断在途程序（最长 1800s
    // 不能停就是失控）；guard 活到运行结束，Drop 自动注销。
    let app_name = a.name.clone();
    let res = {
        let app2 = app.clone();
        tauri::async_runtime::spawn_blocking(move || {
            let guard = crate::bot::StopGuard::new(&app2, false, None);
            let token = guard.token();
            let r = if a.runtime == mc::RUNTIME_SESSION {
                apps_runner::run_session(
                    &a,
                    &a.script_path,
                    args.params.as_deref(),
                    Some(timeout),
                    &app2,
                    Some(&token),
                )
            } else {
                apps_runner::run(
                    &a,
                    &a.script_path,
                    args.params.as_deref(),
                    Some(timeout),
                    &app2,
                    Some(&token),
                )
            };
            drop(guard);
            r
        })
        .await
        .map_err(|e| CommandError::from(format!("程序运行线程 join 失败：{e}")))?
        .map_err(runner_err)?
    };
    // 系统通知：跑完/失败给个轻提示（M1 不做结果面板里的丰富展示）；
    // 投递走 Effects 队列——发送失败重试、超限审计，不再静默丢
    let title = format!(
        "程序「{}」{}",
        app_name,
        match res.exit_code {
            Some(0) => "运行完成",
            _ => "运行失败",
        }
    );
    let key = format!("app_done:{}", res.run_id);
    if let Err(e) = crate::bot::effects::enqueue_notify(
        &app,
        &key,
        title,
        res.summary.clone().unwrap_or_default(),
    )
    .await
    {
        crate::audit_event!(
            &app,
            crate::audit::AuditLevel::Warn,
            "notify_enqueue_failed",
            "key" => key,
            "err" => crate::bot::truncate_for_log(&e, 120)
        );
    }
    Ok(res)
}

/// 程序 session 前端回传动作的入参
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionActionArgs {
    pub run_id: i64,
    pub action: String,
    #[serde(default)]
    pub payload: serde_json::Value,
}

/// 把用户动作转发给在途 session：只接受当前 UI 声明过的动作，整行不超协议上限。
#[tauri::command]
pub async fn apps_session_action(app: AppHandle, args: SessionActionArgs) -> CommandResult<()> {
    let sessions = crate::app_state::apps_sessions(&app);
    let (action_tx, allowed_actions) = {
        let map = crate::db::lock::lock_or_recover(sessions.as_ref(), "app_state::apps_sessions");
        let entry = map
            .get(&args.run_id)
            .ok_or_else(|| CommandError::DomainRule {
                domain: "apps".into(),
                reason: "会话不存在或已结束".into(),
            })?;
        (entry.action_tx.clone(), entry.allowed_actions.clone())
    };
    let allowed = {
        let guard = crate::db::lock::lock_or_recover(
            allowed_actions.as_ref(),
            "apps::session_allowed_actions",
        );
        guard.clone()
    };
    let action = crate::apps::session::prepare_action(&allowed, &args.action, args.payload)?;
    action_tx
        .send(action)
        .map_err(|_| CommandError::DomainRule {
            domain: "apps".into(),
            reason: "会话已结束".into(),
        })
}

/// 取消在途 session（程序页离开 / 停止按钮）：`run_id` 为 None 时取消该程序的所有
/// 活动会话；返回置位的会话数（幂等，已结束返回 0）。
#[tauri::command]
pub async fn apps_session_cancel(
    app: AppHandle,
    app_id: String,
    run_id: Option<i64>,
) -> CommandResult<usize> {
    let sessions = crate::app_state::apps_sessions(&app);
    let map = crate::db::lock::lock_or_recover(sessions.as_ref(), "app_state::apps_sessions");
    let mut n = 0usize;
    for (id, entry) in map.iter() {
        if let Some(target) = run_id {
            if *id != target {
                continue;
            }
        }
        if entry.app_id == app_id {
            entry.cancel.stop();
            n += 1;
        }
    }
    Ok(n)
}

/// 打开 session UI 的 `file` 节点指向的产物：只允许当前 run 的 `output/<run_id>/`
/// 之内（与 UI 清洗同一把尺，打开时再校验一次防 TOCTOU）。
#[tauri::command]
pub async fn apps_session_open_file(
    app: AppHandle,
    app_id: String,
    run_id: i64,
    path: String,
) -> CommandResult<()> {
    crate::apps::manage::validate_app_id(&app_id)?;
    let output_dir = apps_runner::app_dir(&app, &app_id)
        .join("output")
        .join(run_id.to_string());
    let rel = crate::apps::ui::validate_output_rel_path(&output_dir, &path).map_err(|reason| {
        CommandError::InvalidArgument {
            field: "path".into(),
            value: path.clone(),
            reason,
        }
    })?;
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || -> CommandResult<()> {
        let target = output_dir.join(&rel);
        if !target.exists() {
            return Err(CommandError::IoError(format!("产物文件不存在：{rel}")));
        }
        let canon_out = std::fs::canonicalize(&output_dir)
            .map_err(|e| CommandError::IoError(format!("产物目录不可访问：{e}")))?;
        let canon = std::fs::canonicalize(&target)
            .map_err(|e| CommandError::IoError(format!("解析产物文件失败：{e}")))?;
        if !canon.starts_with(&canon_out) {
            return Err(CommandError::InvalidArgument {
                field: "path".into(),
                value: rel,
                reason: "文件路径越界（不在本次产物目录内）".into(),
            });
        }
        let open_path = crate::bot::strip_verbatim(canon)
            .to_string_lossy()
            .to_string();
        use tauri_plugin_opener::OpenerExt;
        app2.opener()
            .open_path(open_path, None::<&str>)
            .map_err(|e| CommandError::IoError(format!("打开产物文件失败：{e}")))
    })
    .await
    .map_err(|e| CommandError::Internal(format!("打开产物文件线程 join 失败：{e}")))?
}

/// 读一行**可操作**的程序：存在且未归档（清空 input/ 与导入输入共用）
async fn load_active_app(app: &AppHandle, id: &str) -> CommandResult<App> {
    let app2 = app.clone();
    let id2 = id.to_string();
    let a = tauri::async_runtime::spawn_blocking(move || {
        db_apps::get_app(&open_db_or(&app2)?, &id2)
            .map_err(CommandError::DbError)?
            .ok_or_else(|| CommandError::TaskNotFound(id2.clone()))
    })
    .await
    .map_err(|e| CommandError::Internal(format!("程序读取线程 join 失败：{e}")))??;
    if a.status == mc::STATUS_ARCHIVED {
        return Err(CommandError::InvalidArgument {
            field: "id".into(),
            value: a.status.clone(),
            reason: "已归档程序不可导入输入".into(),
        });
    }
    Ok(a)
}

/// 清空程序的 `input/`：条目移入系统回收站（可恢复），目录本身保留。
/// 程序页点「运行」的第一步——本次运行只带这次导入的输入。
#[tauri::command]
pub async fn apps_clear_input(app: AppHandle, id: String) -> CommandResult<usize> {
    load_active_app(&app, &id).await?;
    let dir = apps_runner::app_dir(&app, &id);
    let cleared =
        tauri::async_runtime::spawn_blocking(move || crate::apps::manage::clear_input_core(&dir))
            .await
            .map_err(|e| CommandError::Internal(format!("清空 input 线程 join 失败：{e}")))?;
    let cleared = cleared?;
    crate::audit_event!(
        &app,
        crate::audit::AuditLevel::Info,
        "apps.input_cleared",
        "app" => id,
        "removed" => cleared.to_string(),
    );
    Ok(cleared)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportInputsArgs {
    pub id: String,
    pub paths: Vec<String>,
}

/// 把用户选中的文件**复制**进程序的 `input/`（原件不动）。
/// 整批预检：重名 / 符号链接 / 非文件任一命中就整批拒绝，不留「导了一半」的状态。
#[tauri::command]
pub async fn apps_import_inputs(
    app: AppHandle,
    args: ImportInputsArgs,
) -> CommandResult<Vec<String>> {
    load_active_app(&app, &args.id).await?;
    let dir = apps_runner::app_dir(&app, &args.id);
    let paths = args.paths;
    let id_for_audit = args.id.clone();
    let app_for_audit = app.clone();
    let imported = tauri::async_runtime::spawn_blocking(move || {
        let mut audit = |msg: &str| {
            crate::audit_event!(
                &app_for_audit,
                crate::audit::AuditLevel::Warn,
                "apps.import_zone_strip_failed",
                "detail" => crate::bot::truncate_for_log(msg, 200)
            );
        };
        crate::apps::manage::import_inputs_core(&dir, &paths, &mut audit)
    })
    .await
    .map_err(|e| CommandError::Internal(format!("导入输入线程 join 失败：{e}")))?;
    let imported = imported?;
    crate::audit_event!(
        &app,
        crate::audit::AuditLevel::Info,
        "apps.inputs_imported",
        "app" => id_for_audit,
        "count" => imported.len().to_string(),
    );
    Ok(imported)
}

/// 上架（手工路径；M2 起 AI 走 bot 工具 apps_create 落草稿，不走本命令）。
/// 脚本文件必须已落在 `{data_dir}/apps/<id>/` 下，命令只登记元数据 + 检查脚本可读
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateArgs {
    pub id: String,
    pub name: String,
    pub description: String,
    pub icon: String,
    pub input_schema: String,
    /// 相对 app_dir 的脚本路径（M1 恒 `app.py`）
    pub script_path: String,
    pub manual: String,
    /// draft / enabled；M1 推荐传 enabled
    pub status: String,
    /// 声明的单次运行时长（秒）：None = 未声明（运行时用内置默认）
    pub timeout_secs: Option<u64>,
    /// 运行方式：batch（缺省）/ session（常驻多轮交互）
    #[serde(default)]
    pub runtime: Option<String>,
}

#[tauri::command]
pub async fn apps_create(app: AppHandle, args: CreateArgs) -> CommandResult<App> {
    let a = build_app_from_create(&app, &args)?;
    apps_runner::preflight_script(&app, &a, &a.script_path).map_err(runner_err)?;
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || -> CommandResult<App> {
        // 与 bot 工具同款写闸：页面手工上架与 AI 改程序并发时串行化，
        // 防 SQLITE_BUSY 与版本号竞态（db::DB_WRITE_LOCK 的约定）
        let _g = crate::db::lock_db_write();
        let conn = crate::db::open_db(&app2).map_err(CommandError::DbError)?;
        // upsert 语义会静默覆盖同 id 程序，重名必须先拒（与 bot 核同规）
        crate::apps::manage::ensure_app_absent(&conn, &a.id)?;
        let dir = apps_runner::app_dir(&app2, &a.id);
        // 落库 + 版本快照同一事务（口径同 manage 核）
        let tx = conn
            .unchecked_transaction()
            .map_err(|e| CommandError::DbError(e.to_string()))?;
        db_apps::upsert_app(&tx, &a.clone()).map_err(CommandError::DbError)?;
        crate::apps::manage::record_app_version(&tx, &dir, &a, "create", crate::db::now_ms())?;
        tx.commit()
            .map_err(|e| CommandError::DbError(e.to_string()))?;
        Ok(a)
    })
    .await
    .map_err(|e| CommandError::from(format!("程序上架线程 join 失败：{e}")))?
}

/// 在系统文件管理器中定位/打开程序的产物目录：
/// - 传 `run_id`（>0）且 `output/<run_id>/` 已存在（且解析后未越出 output 根）
///   → 目标为该次运行目录（结果卡直达本次产物）；
/// - 未传 / 非法值 / 目录不在 → 回落 `output/` 根（根不存在则先创建）。
/// 返回目标目录路径。路径由 id 与整数 run_id 派生（id 先经路径分量校验），
/// 用户主动点击触发，无 LLM 参与——不走 bot 工具的白名单闸。
#[tauri::command]
pub async fn apps_open_output(
    app: AppHandle,
    id: String,
    run_id: Option<i64>,
) -> CommandResult<String> {
    crate::apps::manage::validate_app_id(&id)?;
    {
        let app2 = app.clone();
        let id2 = id.clone();
        let found = tauri::async_runtime::spawn_blocking(move || {
            db_apps::get_app(&open_db_or(&app2)?, &id2)
                .map_err(CommandError::DbError)?
                .ok_or_else(|| CommandError::TaskNotFound(id2.clone()))
        })
        .await
        .map_err(|e| CommandError::from(format!("程序读取线程 join 失败：{e}")))?;
        let _ = found?;
    }
    let root = apps_runner::app_dir(&app, &id).join("output");
    std::fs::create_dir_all(&root).map_err(|e| CommandError::DbError(e.to_string()))?;
    let dir = resolve_output_dir(&root, run_id);
    use tauri_plugin_opener::OpenerExt;
    app.opener()
        .reveal_item_in_dir(&dir)
        .map_err(|e| CommandError::DbError(e.to_string()))?;
    Ok(dir.to_string_lossy().to_string())
}

/// 解析 `apps_open_output` 的目标目录（纯函数，单测直打）：
/// 带正 `run_id` 且 `output/<run_id>/` 是目录、canonicalize 后仍在 output 根内
/// → 该次运行目录；否则（未传 / 非正数 / 目录不在 / 越界 symlink）→ `output/` 根。
/// 不预先创建不存在的历史 run 目录。
fn resolve_output_dir(output_root: &std::path::Path, run_id: Option<i64>) -> std::path::PathBuf {
    let Some(rid) = run_id.filter(|r| *r > 0) else {
        return output_root.to_path_buf();
    };
    let run_dir = output_root.join(rid.to_string());
    if !run_dir.is_dir() {
        return output_root.to_path_buf();
    }
    // 防程序自己在 output/ 里造 symlink 指向别处：canonicalize 后必须仍在 output 根内
    let (Ok(root_canon), Ok(run_canon)) = (
        std::fs::canonicalize(output_root),
        std::fs::canonicalize(&run_dir),
    ) else {
        return output_root.to_path_buf();
    };
    if run_canon.starts_with(&root_canon) {
        run_dir
    } else {
        output_root.to_path_buf()
    }
}

/// 已归档程序列表（程序页「已归档」视图 + 恢复入口）
#[tauri::command]
pub async fn apps_list_archived(app: AppHandle) -> CommandResult<Vec<App>> {
    tauri::async_runtime::spawn_blocking(move || {
        let conn = crate::db::open_db(&app).map_err(CommandError::DbError)?;
        db_apps::list_archived_apps(&conn).map_err(CommandError::DbError)
    })
    .await
    .map_err(|e| CommandError::from(format!("归档列表线程 join 失败：{e}")))?
}

/// 归档（程序页用户动作；脚本/数据/版本/运行历史原地保留，可恢复）
#[tauri::command]
pub async fn apps_archive(app: AppHandle, id: String) -> CommandResult<App> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let _g = crate::db::lock_db_write();
        let conn = crate::db::open_db(&app2).map_err(CommandError::DbError)?;
        crate::apps::manage::archive_core(&conn, &id, crate::db::now_ms())
    })
    .await
    .map_err(|e| CommandError::from(format!("程序归档线程 join 失败：{e}")))?
}

/// 恢复归档程序 → 草稿态（回到程序页可试跑，重新上架由用户满意后再定）
#[tauri::command]
pub async fn apps_unarchive(app: AppHandle, id: String) -> CommandResult<App> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let _g = crate::db::lock_db_write();
        let conn = crate::db::open_db(&app2).map_err(CommandError::DbError)?;
        crate::apps::manage::unarchive_core(&conn, &id, crate::db::now_ms())
    })
    .await
    .map_err(|e| CommandError::from(format!("程序恢复线程 join 失败：{e}")))?
}

/// 草稿上架（程序页用户动作）：用户试跑满意后点卡片上的「上架」，
/// 草稿 → 已启用。只改生命周期、不记版本快照；归档程序拒绝（先恢复）
#[tauri::command]
pub async fn apps_publish(app: AppHandle, id: String) -> CommandResult<App> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let _g = crate::db::lock_db_write();
        let conn = crate::db::open_db(&app2).map_err(CommandError::DbError)?;
        crate::apps::manage::publish_core(&conn, &id, crate::db::now_ms())
    })
    .await
    .map_err(|e| CommandError::Internal(format!("程序上架线程 join 失败：{e}")))?
}

/// 彻底删除归档程序：库内三张表的行 + 程序目录全部抹掉，不可逆。
/// 只受理已归档程序——归档视图里那个删除键是唯一入口。
#[tauri::command]
pub async fn apps_delete(app: AppHandle, id: String) -> CommandResult<()> {
    let app2 = app.clone();
    let id2 = id.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let _g = crate::db::lock_db_write();
        let conn = crate::db::open_db(&app2).map_err(CommandError::DbError)?;
        let dir = apps_runner::app_dir(&app2, &id2);
        crate::apps::manage::delete_core(&dir, &conn, &id2)
    })
    .await
    .map_err(|e| CommandError::from(format!("程序删除线程 join 失败：{e}")))?
}

/// 最近运行历史（程序页 + 管理面板）
#[tauri::command]
pub async fn apps_runs_list(
    app: AppHandle,
    app_id: String,
    limit: Option<i64>,
) -> CommandResult<Vec<AppRun>> {
    tauri::async_runtime::spawn_blocking(move || {
        apps_runner::recent_runs(&app, &app_id, limit.unwrap_or(20)).map_err(CommandError::DbError)
    })
    .await
    .map_err(|e| CommandError::from(format!("运行历史线程 join 失败：{e}")))?
}

/// 版本快照列表（程序页「版本」页签；新→旧，不含脚本全文防 IPC 大载荷）
#[tauri::command]
pub async fn apps_versions_list(
    app: AppHandle,
    app_id: String,
    limit: Option<i64>,
) -> CommandResult<Vec<db_apps::AppVersionMeta>> {
    tauri::async_runtime::spawn_blocking(move || {
        let conn = open_db_or(&app)?;
        db_apps::list_app_version_metas(&conn, &app_id, limit.unwrap_or(100))
            .map_err(CommandError::DbError)
    })
    .await
    .map_err(|e| CommandError::from(format!("版本列表线程 join 失败：{e}")))?
}

/// 回滚到历史版本（程序页用户动作）：内容整体回旧版、生命周期状态保留，
/// 回滚本身记为新版本（可再回滚撤销）。无 LLM 参与，不走 bot 工具白名单闸
#[tauri::command]
pub async fn apps_version_restore(
    app: AppHandle,
    app_id: String,
    version: i64,
) -> CommandResult<App> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || -> CommandResult<App> {
        // fs 重写 + 事务落库，与其他写口同闸串行
        let _g = crate::db::lock_db_write();
        let conn = crate::db::open_db(&app2).map_err(CommandError::DbError)?;
        let dir = apps_runner::app_dir(&app2, &app_id);
        crate::apps::manage::restore_version_core(
            &dir,
            &conn,
            &app_id,
            version,
            crate::db::now_ms(),
        )
    })
    .await
    .map_err(|e| CommandError::from(format!("程序回滚线程 join 失败：{e}")))?
}

// ─── helpers ─────────────────────────────────────────────────────────

/// 单次运行的时长上限（纯函数，单测直打）：
///
/// 来源优先级 = 调用方显式传入 > 程序声明的运行时长 > 内置默认。
/// 天花板是 `APPS_MAX_TIMEOUT_SECS`（1800s，用户直跑的长批量活）——不复用
/// run_python 工具路径的 600s 上限：程序页没有子 agent 停滞判定，窗可以更长。
pub fn resolve_run_timeout(caller_secs: Option<u64>, declared_secs: Option<u64>) -> u64 {
    caller_secs
        .or(declared_secs)
        .unwrap_or(crate::py::runtime::DEFAULT_TIMEOUT_SECS)
        .min(crate::bot::constants::APPS_MAX_TIMEOUT_SECS)
}

fn open_db_or(app: &AppHandle) -> Result<rusqlite::Connection, CommandError> {
    crate::db::open_db(app).map_err(CommandError::DbError)
}

/// runner/预检的 String 错误 → 领域错误：此前全装进 DbError，前端按
/// 「数据库错误」归类展示，与真实成因（脚本缺失/启动失败）不符
fn runner_err(e: String) -> CommandError {
    CommandError::DomainRule {
        domain: "apps".into(),
        reason: e,
    }
}

fn build_app_from_create(app: &AppHandle, args: &CreateArgs) -> Result<App, CommandError> {
    // 状态只收上架二态：任意字符串入库会让程序页状态判断与 apps_run 的
    // 归档判定全部失效；「归档」不是创建态，走 apps_archive
    if !matches!(args.status.as_str(), mc::STATUS_DRAFT | mc::STATUS_ENABLED) {
        return Err(CommandError::InvalidArgument {
            field: "status".into(),
            value: args.status.clone(),
            reason: "status 只接受 draft / enabled".into(),
        });
    }
    // 版本快照按 app.py 落盘读原文、bot 工具也恒写 app.py——放野值会让
    // 快照记错脚本、回滚写回错误内容，命令层与全链路对齐
    if args.script_path != "app.py" {
        return Err(CommandError::InvalidArgument {
            field: "scriptPath".into(),
            value: args.script_path.clone(),
            reason: "脚本路径恒为 app.py（相对 app 目录）".into(),
        });
    }
    let now = crate::db::now_ms();
    let enabled_at = if args.status == "enabled" {
        Some(now)
    } else {
        None
    };
    let runtime = crate::apps::manage::normalize_runtime(args.runtime.as_deref())?;
    // M2 起 manifest 契约统一强制（id 分量 / 字段长度 / inputSchema 合法性），
    // 手工上架与 AI 上架同规（`docs/APP-DEV-CONVENTIONS.md` §2）
    crate::apps::manage::validate_app_id(&args.id)?;
    crate::apps::manage::validate_manifest_meta(
        &args.name,
        &args.description,
        &args.icon,
        &args.manual,
    )?;
    crate::apps::manage::validate_input_schema(&args.input_schema).map_err(|reason| {
        CommandError::InvalidArgument {
            field: "inputSchema".into(),
            value: String::new(),
            reason,
        }
    })?;
    // 顺带建 app 目录与 data/ input/ output/ 契约目录（让上架=可试跑原子化）
    let dir: PathBuf = apps_runner::app_dir(app, &args.id);
    apps_runner::ensure_contract_dirs(&dir).map_err(|e| CommandError::DbError(e.to_string()))?;
    Ok(App {
        id: args.id.clone(),
        name: args.name.clone(),
        description: args.description.clone(),
        icon: args.icon.clone(),
        input_schema: args.input_schema.clone(),
        script_path: args.script_path.clone(),
        manual: args.manual.clone(),
        status: args.status.clone(),
        enabled_at,
        created_at: now,
        updated_at: now,
        timeout_secs: crate::apps::manage::normalize_declared_timeout(args.timeout_secs),
        runtime,
    })
}

/// 文档化：AI 上架工具时 inputs/scripts 形状必须满足
/// - `name` / `description` ≤ 200 / 500 字
/// - `icon` ≤ 4 字符（emoji）
/// - `input_schema` 是合法 JSON（文件夹 or 表单）
/// - `script_path` 相对 `apps/<id>/`，M1 恒为 `app.py`
/// - `status`: draft / enabled / archived
pub mod manifest_contract {
    pub const NAME_MAX: usize = 200;
    pub const DESCRIPTION_MAX: usize = 500;
    pub const ICON_MAX: usize = 8; // 留余量兼容复杂 emoji
    pub const MANUAL_MAX: usize = 8000;
    pub const STATUS_DRAFT: &str = "draft";
    pub const STATUS_ENABLED: &str = "enabled";
    pub const STATUS_ARCHIVED: &str = "archived";
    pub const RUNTIME_BATCH: &str = "batch";
    pub const RUNTIME_SESSION: &str = "session";
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bot::constants::APPS_MAX_TIMEOUT_SECS;
    use crate::py::runtime::DEFAULT_TIMEOUT_SECS;

    /// 运行超时的来源优先级：调用方 > 程序声明 > 内置默认；越不过天花板
    #[test]
    fn run_timeout_prefers_caller_then_declaration_then_default() {
        assert_eq!(resolve_run_timeout(None, None), DEFAULT_TIMEOUT_SECS);
        assert_eq!(resolve_run_timeout(None, Some(1800)), 1800, "声明值生效");
        assert_eq!(
            resolve_run_timeout(Some(120), Some(1800)),
            120,
            "调用方显式值盖过声明"
        );
        assert_eq!(
            resolve_run_timeout(Some(9999), None),
            APPS_MAX_TIMEOUT_SECS,
            "超上限的调用方值钳到天花板"
        );
        assert_eq!(
            resolve_run_timeout(None, Some(9999)),
            APPS_MAX_TIMEOUT_SECS,
            "超上限的声明值钳到天花板"
        );
    }

    /// 打开产物目录的目标解析：有该次运行目录 → 直达 output/<runId>/；
    /// 未传 / 非正数 / 目录不在 / 越界 symlink → 回落 output/ 根
    #[test]
    fn open_output_target_prefers_existing_run_dir_and_falls_back_to_root() {
        let tmp = tempfile::tempdir().unwrap();
        let output = tmp.path().join("output");
        std::fs::create_dir_all(&output).unwrap();
        let root = output.clone();
        assert_eq!(resolve_output_dir(&output, None), root);
        assert_eq!(resolve_output_dir(&output, Some(7)), root, "目录不在回落根");
        let run_dir = output.join("7");
        std::fs::create_dir_all(&run_dir).unwrap();
        assert_eq!(resolve_output_dir(&output, Some(7)), run_dir);
        assert_eq!(resolve_output_dir(&output, Some(0)), root);
        assert_eq!(resolve_output_dir(&output, Some(-3)), root);
        // 越界 symlink：指向 output 根外 → 回落根（不跟随泄漏）
        #[cfg(unix)]
        {
            let outside = tmp.path().join("outside");
            std::fs::create_dir_all(&outside).unwrap();
            std::os::unix::fs::symlink(&outside, output.join("8")).unwrap();
            assert_eq!(resolve_output_dir(&output, Some(8)), root);
        }
    }

    /// 老客户端不带 timeoutSecs 也要能反序列化（缺字段 = 未声明，不能是报错）
    #[test]
    fn create_args_tolerate_missing_timeout_field() {
        let args: CreateArgs = serde_json::from_str(
            r#"{"id":"a","name":"n","description":"","icon":"📦",
                "inputSchema":"{\"kind\":\"folder\"}","scriptPath":"app.py",
                "manual":"","status":"draft"}"#,
        )
        .expect("缺 timeoutSecs 的旧载荷要能反序列化");
        assert_eq!(args.timeout_secs, None);
        assert_eq!(args.runtime, None, "缺 runtime 的旧载荷按缺省 batch 处理");
    }
}
