//! 机器人多会话元数据

use rusqlite::OptionalExtension;
use serde::{Deserialize, Serialize};
use tauri::async_runtime;
use tauri::AppHandle;

use crate::error::{CommandError, CommandResult};

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct BotMsgRow {
    /// 消息身份（uuid 文本，出生即有、终身不变）：前端预生成（用户行乐观
    /// 对账）或由写内核就地补服务端 id。None = 调用方不关心身份，写内核
    /// 会生成；读路径原样带回（存量旧行为 NULL）。serde 缺字段落 None，
    /// 老前端载荷不受影响。
    #[serde(default)]
    pub msg_id: Option<String>,
    pub role: String,
    pub content: String,
    pub refs_json: Option<String>,
    pub thinking: Option<String>,
    pub tools_json: Option<String>,
    /// 回合终态（bot_model_loop::TurnStatus 的机器读标识）。
    /// None = 用户消息 / 后端自己写的行 / 旧行——没有回合概念，不是「进行中」
    pub turn_status: Option<String>,
    /// 本轮结构化文件变更（bot-file-changed 聚合的 JSON 数组，前端
    /// FileChangeLite 形状）；None = 本轮没有文件产出
    #[serde(default)]
    pub file_changes_json: Option<String>,
    /// 执行痕迹行号（exec_traces）：消息 → 执行轨迹直达。None = 本轮没开 trace
    #[serde(default)]
    pub trace_id: Option<i64>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct BotSession {
    pub id: String,
    pub title: String,
    pub created_at: i64,
    pub updated_at: i64,
    /// 子 agent 执行会话标记（U20D 批 5：会话路由从「标题 🧩 前缀」升级为
    /// 结构化字段；runner 建会话时置 1，普通会话/存量旧会话为 0）。
    ///
    /// 这一列是真源：会话列表靠它把子 agent 会话挡在外面，活会话的判定走
    /// tool_guard 的会话注册表。**载荷里的这一位恒为 false**——列表查询
    /// 过滤了 is_subagent = 0，前端也没有消费者。别拿它当路由依据。
    pub is_subagent: bool,
}

/// 会话列表（子 agent 会话不列出）。
///
/// 走 spawn_blocking：open_db 每次都跑全套 DDL + 迁移，是实打实的同步磁盘 I/O。
/// 同步命令在 Tauri v2 里跑主线程，聊天页一挂载就拉一次列表，等于把界面冻住。
#[tauri::command]
pub async fn bot_sessions_load(app: AppHandle) -> CommandResult<Vec<BotSession>> {
    async_runtime::spawn_blocking(move || {
        let conn = super::open_db(&app)?;
        let mut stmt = conn
            .prepare(
                // 子 agent 会话不列出：它是内部执行标识（tool_guard 的闸与流式路由
                // 都以 session id 为键），对用户只以聊天内嵌的子 agent 区域呈现。
                // 一堆执行现场混进对话列表会把真正的对话淹掉。
                // 语音操控会话（session_kind='voice'）同样不进聊天会话列表：
                // 它是独立的语音档执行会话，消息与上下文和聊天互不混用。
                // 过滤的代价：载荷里的 is_subagent 位恒为 false（见字段注释）
                "SELECT id, title, created_at, updated_at, is_subagent FROM bot_sessions \
                 WHERE is_subagent = 0 AND session_kind = 'chat' ORDER BY updated_at DESC",
            )
            .map_err(|e| CommandError::DbError(e.to_string()))?;
        let rows = stmt
            .query_map([], |r| {
                Ok(BotSession {
                    id: r.get::<_, String>(0)?,
                    title: r.get::<_, String>(1)?,
                    created_at: r.get::<_, i64>(2)?,
                    updated_at: r.get::<_, i64>(3)?,
                    is_subagent: r.get::<_, i64>(4)? != 0,
                })
            })
            .map_err(|e| CommandError::DbError(e.to_string()))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| CommandError::DbError(e.to_string()))
    })
    .await
    .map_err(|e| CommandError::from(format!("会话列表读取线程 join 失败：{e}")))?
}

/// 语音会话列表（语音记录页）：只列独立语音会话行（session_kind='voice'），
/// 按最近更新倒序；聊天会话与子 agent 会话都不出现（bot_sessions_load 反之只列
/// 聊天会话，两侧共用同一张表与同一份 BotSession 形状）。
#[tauri::command]
pub async fn vc_voice_sessions_load(app: AppHandle) -> CommandResult<Vec<BotSession>> {
    async_runtime::spawn_blocking(move || {
        let conn = super::open_db(&app)?;
        let mut stmt = conn
            .prepare(
                "SELECT id, title, created_at, updated_at, is_subagent FROM bot_sessions \
                 WHERE is_subagent = 0 AND session_kind = 'voice' ORDER BY updated_at DESC",
            )
            .map_err(|e| CommandError::DbError(e.to_string()))?;
        let rows = stmt
            .query_map([], |r| {
                Ok(BotSession {
                    id: r.get::<_, String>(0)?,
                    title: r.get::<_, String>(1)?,
                    created_at: r.get::<_, i64>(2)?,
                    updated_at: r.get::<_, i64>(3)?,
                    is_subagent: r.get::<_, i64>(4)? != 0,
                })
            })
            .map_err(|e| CommandError::DbError(e.to_string()))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| CommandError::DbError(e.to_string()))
    })
    .await
    .map_err(|e| CommandError::Internal(format!("语音记录读取线程 join 失败：{e}")))?
}

//
pub fn bot_session_create_inner(
    conn: &rusqlite::Connection,
    title: Option<String>,
) -> Result<BotSession, String> {
    bot_session_create_with_kind_inner(conn, title, false, "chat")
}

/// 子 agent 执行会话创建（U20D 批 5）：is_subagent=1 结构化标记——
/// 会话列表据此把子 agent 会话挡在对话列表外；取消入口是子 agent 条带上的
/// 取消键（cancel_subagent，按子 agent id 直查行），不依赖标题 emoji 前缀。
pub fn bot_session_create_subagent_inner(
    conn: &rusqlite::Connection,
    title: Option<String>,
) -> Result<BotSession, String> {
    bot_session_create_with_kind_inner(conn, title, true, "chat")
}

/// 语音操控会话创建：独立会话行（session_kind='voice'，不进聊天会话列表）。
/// 语音档的提示 / 工具面 / 模型覆盖都以这条会话 id 为准。
pub fn bot_session_create_voice_inner(
    conn: &rusqlite::Connection,
    title: Option<String>,
) -> Result<BotSession, String> {
    bot_session_create_with_kind_inner(conn, title, false, "voice")
}

fn bot_session_create_with_kind_inner(
    conn: &rusqlite::Connection,
    title: Option<String>,
    is_subagent: bool,
    session_kind: &str,
) -> Result<BotSession, String> {
    let id = uuid::Uuid::new_v4().simple().to_string();
    let now = crate::db::now_ms();
    let title = title
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| "新对话".into());
    conn.execute(
        "INSERT INTO bot_sessions (id, title, created_at, updated_at, is_subagent, session_kind) \
         VALUES (?1, ?2, ?3, ?3, ?4, ?5)",
        rusqlite::params![id, title, now, is_subagent as i64, session_kind],
    )
    .map_err(|e| e.to_string())?;
    Ok(BotSession {
        id,
        title,
        created_at: now,
        updated_at: now,
        is_subagent,
    })
}

/// 某会话的 per-onion 元配置（两层配置的 DB 侧）。
///
/// 独立小查询而不进 `bot_sessions_load` 的列表 SELECT：会话列表每次整表读进
/// 内存，多两列是小事，但**子 agent 会话被 load 显式过滤掉**——真正用 onion
/// 配置的就是它们，配置读不到等于这套配置没有消费者。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionOnion {
    /// 指向 `<数据目录>/onions/<name>.yaml` 的文件名（不含扩展名）
    pub config: String,
    /// 会话级 max_turn 覆盖；None = 用 yaml / 全局默认
    pub max_turn: Option<i64>,
}

pub fn bot_session_onion(
    conn: &rusqlite::Connection,
    session_id: &str,
) -> Result<Option<SessionOnion>, String> {
    let mut stmt = conn
        .prepare("SELECT onion_config, onion_max_turn FROM bot_sessions WHERE id = ?1")
        .map_err(|e| e.to_string())?;
    let mut rows = stmt
        .query(rusqlite::params![session_id])
        .map_err(|e| e.to_string())?;
    let Some(row) = rows.next().map_err(|e| e.to_string())? else {
        return Ok(None);
    };
    let config: Option<String> = row.get(0).map_err(|e| e.to_string())?;
    let max_turn: Option<i64> = row.get(1).map_err(|e| e.to_string())?;
    Ok(config
        .filter(|c| !c.trim().is_empty())
        .map(|config| SessionOnion { config, max_turn }))
}

/// 给会话绑定 per-onion 配置（设置页导入后调用；None = 解除绑定）。
pub fn bot_session_set_onion(
    conn: &rusqlite::Connection,
    session_id: &str,
    config: Option<&str>,
    max_turn: Option<i64>,
) -> Result<(), String> {
    let n = conn
        .execute(
            "UPDATE bot_sessions SET onion_config = ?2, onion_max_turn = ?3 WHERE id = ?1",
            rusqlite::params![session_id, config, max_turn],
        )
        .map_err(|e| e.to_string())?;
    if n == 0 {
        return Err(format!("会话 {session_id} 不存在"));
    }
    Ok(())
}

/// 新建会话。
///
/// 走 spawn_blocking：open_db（建连 + PRAGMA + 幂等 DDL）是同步磁盘 I/O，
/// 同步命令在 Tauri v2 里跑主线程。
#[tauri::command]
pub async fn bot_session_create(
    app: AppHandle,
    title: Option<String>,
) -> CommandResult<BotSession> {
    async_runtime::spawn_blocking(move || {
        // open_db（建连 + PRAGMA + 幂等 DDL）是同步磁盘 I/O，放在写锁外——
        // 临界区只覆盖 SQL 写，别让建连耗时串行化其他写者
        let conn = super::open_db(&app)?;
        let _g = crate::db::lock::lock_or_recover(
            &super::DB_WRITE_LOCK,
            "db::bot_sessions DB_WRITE_LOCK",
        );
        bot_session_create_inner(&conn, title).map_err(CommandError::DbError)
    })
    .await
    .map_err(|e| CommandError::from(format!("会话创建线程 join 失败：{e}")))?
}

/// 在事务里删除单条会话的联动行（消息 / work_items / 终态子 agent / 在途子
/// agent 取消 / 会话行本身）。提交与进程内清理由调用方负责。
fn delete_session_rows(tx: &rusqlite::Transaction<'_>, id: &str) -> CommandResult<()> {
    tx.execute("DELETE FROM bot_messages WHERE session_id = ?1", [id])
        .map_err(|e| CommandError::DbError(e.to_string()))?;
    // work_items 随会话走：work_items 全仓无 DELETE、无解除命令，failed 行
    // （含启动清扫收成的）会在「需要人处理」聚合面永久报警且用户无从消除。
    // subagents 已按「随删即 ack」处理（只清终态行），work_items 是同一聚合
    // 面三源里唯一没有 ack 的——删除会话是用户的终止动作，报警随行终止。
    // UNIQUE(session_id)，每会话至多一行，无需按终态区分。
    tx.execute("DELETE FROM work_items WHERE session_id = ?1", [id])
        .map_err(|e| CommandError::DbError(e.to_string()))?;
    // 子 agent 行随会话走：subagents 无外键，不清就成永久孤儿（会话都没了，
    // list_subagents 再也不会查它）。只清终态行——在途行的 runner 还要靠它
    // 收尾，删了会让 finalize 找不到行；这类行只能等下次启动的僵尸清扫收掉
    //（本进程运行期内没有第二次清扫）
    tx.execute(
        "DELETE FROM subagents
          WHERE (parent_session_id = ?1 OR session_id = ?1)
            AND status IN ('succeeded','failed','cancelled','budget_exceeded')",
        [id],
    )
    .map_err(|e| CommandError::DbError(e.to_string()))?;
    // 在途子 agent 一并取消：父会话没了，它的产物没人收、它的行没人看得见，
    // 再跑下去是纯浪费（烧完整份预算、还照落盘写文件）。置终态后 runner 的
    // 2s watcher 见到终态即停工具循环。
    //
    // 行留着不删——runner 收尾还要读它（删了 finalize 找不到行）。
    let live = crate::db::subagents::load_live_subagents_by_session(tx, id)
        .map_err(CommandError::DbError)?;
    let now = crate::db::now_ms();
    for row in live {
        crate::db::subagents::update_subagent_status(
            tx,
            &row.id,
            crate::db::subagents::SubagentStatus::Cancelled,
            now,
            Some("父会话已删除"),
        )
        .map_err(CommandError::DbError)?;
    }
    tx.execute("DELETE FROM bot_sessions WHERE id = ?1", [id])
        .map_err(|e| CommandError::DbError(e.to_string()))?;
    Ok(())
}

pub fn bot_session_delete_inner(conn: &mut rusqlite::Connection, id: &str) -> CommandResult<()> {
    let tx = conn
        .transaction()
        .map_err(|e| CommandError::DbError(e.to_string()))?;
    delete_session_rows(&tx, id)?;
    tx.commit()
        .map_err(|e| CommandError::DbError(e.to_string()))?;
    // 会话激活的休眠工具组随会话回收：进程级 HashMap 按会话号累积，无删除路径
    // 就只增不减（开关默认关不显，开了才见堆积）
    crate::bot::registry::groups::deactivate_session_groups(id);
    Ok(())
}

/// 语音记录单条删除（只在会话确实是 `session_kind='voice'` 时执行完整会话级联）
pub fn voice_record_delete_inner(conn: &mut rusqlite::Connection, id: &str) -> CommandResult<()> {
    let kind: Option<String> = conn
        .query_row(
            "SELECT session_kind FROM bot_sessions WHERE id = ?1",
            [id],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| CommandError::DbError(e.to_string()))?;
    if kind.as_deref() != Some("voice") {
        return Err(CommandError::InvalidArgument {
            field: "id".into(),
            value: id.to_string(),
            reason: "语音记录不存在".into(),
        });
    }
    bot_session_delete_inner(conn, id)
}

/// 所有语音会话 id（按主键顺序，供清空与在途检查共用）
fn voice_session_ids(conn: &rusqlite::Connection) -> CommandResult<Vec<String>> {
    let mut stmt = conn
        .prepare("SELECT id FROM bot_sessions WHERE session_kind = 'voice' ORDER BY id")
        .map_err(|e| CommandError::DbError(e.to_string()))?;
    let rows = stmt
        .query_map([], |r| r.get::<_, String>(0))
        .map_err(|e| CommandError::DbError(e.to_string()))?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| CommandError::DbError(e.to_string()))
}

/// 全部语音记录删除（事务内一次性删除所有 `session_kind='voice'` 会话及其消息）
pub fn voice_records_clear_inner(conn: &mut rusqlite::Connection) -> CommandResult<u64> {
    let ids = voice_session_ids(conn)?;
    if ids.is_empty() {
        return Ok(0);
    }
    let tx = conn
        .transaction()
        .map_err(|e| CommandError::DbError(e.to_string()))?;
    for id in &ids {
        delete_session_rows(&tx, id)?;
    }
    tx.commit()
        .map_err(|e| CommandError::DbError(e.to_string()))?;
    for id in &ids {
        crate::bot::registry::groups::deactivate_session_groups(id);
    }
    Ok(ids.len() as u64)
}

/// 语音会话自动标题：只替换仍为默认占位标题的 `session_kind='voice'` 会话，
/// 已有标题（首轮已命名或用户改名）保持不动。返回实际更新行数。
pub fn set_voice_session_default_title_inner(
    conn: &rusqlite::Connection,
    id: &str,
    default_title: &str,
    title: &str,
) -> Result<usize, String> {
    conn.execute(
        "UPDATE bot_sessions SET title = ?2 \
         WHERE id = ?1 AND session_kind = 'voice' AND title = ?3",
        rusqlite::params![id, title, default_title],
    )
    .map_err(|e| e.to_string())
}

/// 删除单条语音记录（只允许 `session_kind='voice'`；语音回合执行中拒绝）
#[tauri::command]
pub async fn vc_voice_record_delete(app: AppHandle, id: String) -> CommandResult<()> {
    if crate::vc::is_vc_session(Some(&id)) {
        return Err(CommandError::VcBusy(
            "语音回合进行中，结束后再删除这条记录".into(),
        ));
    }
    let app_bg = app.clone();
    let sid = id.clone();
    async_runtime::spawn_blocking(move || {
        let _g = crate::db::lock::lock_or_recover(
            &super::DB_WRITE_LOCK,
            "db::bot_sessions DB_WRITE_LOCK",
        );
        let mut conn = super::open_db(&app_bg)?;
        voice_record_delete_inner(&mut conn, &sid)
    })
    .await
    .map_err(|e| CommandError::Internal(format!("语音记录删除线程 join 失败：{e}")))??;
    crate::vc::runner::forget_voice_session(&id);
    crate::audit::write_event(
        &app,
        crate::audit::AuditLevel::Info,
        "vc.voice_records_delete",
        &[
            ("scope", "single".to_string()),
            ("session", id),
            ("removed", "1".to_string()),
            ("user", crate::ui::os_user()),
        ],
    );
    Ok(())
}

/// 清空全部语音记录（有语音回合执行中时拒绝；返回删除条数）
#[tauri::command]
pub async fn vc_voice_records_clear(app: AppHandle) -> CommandResult<u64> {
    let app_bg = app.clone();
    let removed = async_runtime::spawn_blocking(move || {
        let _g = crate::db::lock::lock_or_recover(
            &super::DB_WRITE_LOCK,
            "db::bot_sessions DB_WRITE_LOCK",
        );
        let mut conn = super::open_db(&app_bg)?;
        let ids = voice_session_ids(&conn)?;
        if ids.iter().any(|id| crate::vc::is_vc_session(Some(id))) {
            return Err(CommandError::VcBusy(
                "语音回合进行中，结束后再清空语音记录".into(),
            ));
        }
        voice_records_clear_inner(&mut conn)
    })
    .await
    .map_err(|e| CommandError::Internal(format!("语音记录清空线程 join 失败：{e}")))??;
    crate::vc::runner::forget_voice_session_slot();
    if removed > 0 {
        crate::audit::write_event(
            &app,
            crate::audit::AuditLevel::Info,
            "vc.voice_records_delete",
            &[
                ("scope", "all".to_string()),
                ("removed", removed.to_string()),
                ("user", crate::ui::os_user()),
            ],
        );
    }
    Ok(removed)
}

#[tauri::command]
pub async fn bot_session_delete(app: AppHandle, id: String) -> CommandResult<()> {
    async_runtime::spawn_blocking(move || {
        let _g = crate::db::lock::lock_or_recover(
            &super::DB_WRITE_LOCK,
            "db::bot_sessions DB_WRITE_LOCK",
        );
        let mut conn = super::open_db(&app)?;
        bot_session_delete_inner(&mut conn, &id)
    })
    .await
    .map_err(|e| CommandError::from(format!("会话删除线程 join 失败：{e}")))?
}

/// 重命名会话。
///
/// 走 spawn_blocking：open_db（建连 + PRAGMA + 幂等 DDL）是同步磁盘 I/O，
/// 同步命令在 Tauri v2 里跑主线程。
#[tauri::command]
pub async fn bot_session_rename(app: AppHandle, id: String, title: String) -> CommandResult<()> {
    let title = title.trim().to_string();
    if title.is_empty() {
        return Err(CommandError::InvalidArgument {
            field: "title".into(),
            value: String::new(),
            reason: "会话标题不能为空（或全为空白字符）".into(),
        });
    }
    async_runtime::spawn_blocking(move || {
        // 同 bot_session_create：open_db 在写锁外，临界区只覆盖 UPDATE
        let conn = super::open_db(&app)?;
        let _g = crate::db::lock::lock_or_recover(
            &super::DB_WRITE_LOCK,
            "db::bot_sessions DB_WRITE_LOCK",
        );
        let now = crate::db::now_ms();
        let rows = conn
            .execute(
                "UPDATE bot_sessions SET title = ?1, updated_at = ?2 WHERE id = ?3",
                rusqlite::params![title, now, id],
            )
            .map_err(|e| e.to_string())?;
        if rows == 0 {
            return Err(CommandError::InvalidArgument {
                field: "id".into(),
                value: id.to_string(),
                reason: "会话不存在（重命名未命中任何行）".into(),
            });
        }
        Ok(())
    })
    .await
    .map_err(|e| CommandError::from(format!("会话重命名线程 join 失败：{e}")))?
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mem_db() -> rusqlite::Connection {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE bot_sessions (
                id          TEXT PRIMARY KEY,
                title       TEXT NOT NULL,
                created_at  INTEGER NOT NULL,
                updated_at  INTEGER NOT NULL,
                is_subagent INTEGER NOT NULL DEFAULT 0,
                session_kind TEXT NOT NULL DEFAULT 'chat'
            );",
        )
        .unwrap();
        conn
    }

    /// 会话列表载荷里的 is_subagent 恒为 false：那条查询过滤了 is_subagent = 0。
    ///
    /// 这个字段因此不是路由依据——子 agent 会话根本不进列表。真源是 DB 的
    /// is_subagent 列与 tool_guard 的会话注册表，前端也没有消费者。
    /// 这条测试钉住过滤条件：过滤一去，字段就不再恒 false（子 agent 执行
    /// 现场会混进对话列表）。
    #[test]
    fn session_list_query_keeps_excluding_subagent_sessions() {
        let src = include_str!("bot_sessions.rs");
        let at = src
            .find(concat!(
                "SELECT id, title, created_at, updated_at, is_subagent FROM bot_",
                "sessions"
            ))
            .expect("会话列表查询");
        // 按字符切窗（按字节切会切在多字节汉字中间）
        let window: String = src[at..].chars().take(200).collect();
        assert!(
            window.contains("WHERE is_subagent = 0"),
            "会话列表必须过滤掉子 agent 会话：{window}"
        );
        assert!(
            window.contains("session_kind = 'chat'"),
            "会话列表必须过滤掉语音操控会话：{window}"
        );
    }

    /// 语音会话行：session_kind='voice' 且 is_subagent=0；聊天列表查询只返回
    /// 普通会话（语音会话不进侧栏）
    #[test]
    fn voice_session_kind_persists_and_is_hidden_from_chat_list() {
        let conn = mem_db();
        let voice = bot_session_create_voice_inner(&conn, Some("语音操控".into())).unwrap();
        let chat = bot_session_create_inner(&conn, Some("普通会话".into())).unwrap();
        let kind_of = |id: &str| -> String {
            conn.query_row(
                "SELECT session_kind FROM bot_sessions WHERE id = ?1",
                [id],
                |r| r.get(0),
            )
            .unwrap()
        };
        assert_eq!(kind_of(&voice.id), "voice");
        assert_eq!(kind_of(&chat.id), "chat");
        assert!(!voice.is_subagent, "语音会话不是子 agent 会话");
        let listed: Vec<String> = conn
            .prepare(
                "SELECT id FROM bot_sessions \
                 WHERE is_subagent = 0 AND session_kind = 'chat' ORDER BY updated_at DESC",
            )
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .map(|r| r.unwrap())
            .collect();
        assert!(
            listed.contains(&chat.id) && !listed.contains(&voice.id),
            "聊天会话列表只列 chat 会话，语音会话不出现：{listed:?}"
        );
        // 语音记录页的对偶查询：只列 voice 会话，聊天会话不出现
        let voice_listed: Vec<String> = conn
            .prepare(
                "SELECT id FROM bot_sessions \
                 WHERE is_subagent = 0 AND session_kind = 'voice' ORDER BY updated_at DESC",
            )
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .map(|r| r.unwrap())
            .collect();
        assert_eq!(
            voice_listed,
            vec![voice.id.clone()],
            "语音记录查询只列 voice 会话：{voice_listed:?}"
        );
    }

    /// 语音记录页查询与聊天列表的口径互斥：源内查询条件锁死（防写错成
    /// session_kind='chat' 或漏过滤子 agent）
    #[test]
    fn voice_sessions_query_lists_only_voice_sessions() {
        let src = include_str!("bot_sessions.rs");
        let at = src
            .find("pub async fn vc_voice_sessions_load(")
            .expect("语音记录查询命令");
        let body: String = src[at..].chars().take(900).collect();
        assert!(body.contains("is_subagent = 0 AND session_kind = 'voice'"));
        assert!(body.contains("ORDER BY updated_at DESC"));
    }

    /// 自动标题只替换仍为默认占位的语音会话：首轮命名后不再改，聊天会话不动
    #[test]
    fn default_voice_title_updates_once_and_only_voice_rows() {
        let conn = mem_db();
        let voice = bot_session_create_voice_inner(&conn, Some("语音操控".into())).unwrap();
        let chat = bot_session_create_inner(&conn, Some("语音操控".into())).unwrap();
        let n = set_voice_session_default_title_inner(&conn, &voice.id, "语音操控", "打开计算器")
            .unwrap();
        assert_eq!(n, 1, "默认标题的语音会话首轮应被命名");
        let title = |id: &str| -> String {
            conn.query_row("SELECT title FROM bot_sessions WHERE id = ?1", [id], |r| {
                r.get(0)
            })
            .unwrap()
        };
        assert_eq!(title(&voice.id), "打开计算器");
        let again =
            set_voice_session_default_title_inner(&conn, &voice.id, "语音操控", "另一句").unwrap();
        assert_eq!(again, 0, "已有标题不得被后续轮次覆盖");
        assert_eq!(title(&voice.id), "打开计算器");
        let chat_try =
            set_voice_session_default_title_inner(&conn, &chat.id, "语音操控", "不该改").unwrap();
        assert_eq!(chat_try, 0, "聊天会话不得被语音自动标题改写");
        assert_eq!(title(&chat.id), "语音操控");
    }

    /// 语音记录删除/清空命令必须注册进 invoke_handler（漏注册前端调用直接报错）
    #[test]
    fn voice_record_delete_commands_are_registered() {
        let startup = include_str!("../startup/commands.rs");
        assert!(startup.contains("vc_voice_record_delete"));
        assert!(startup.contains("vc_voice_records_clear"));
    }

    /// 接线守卫：这四个会话命令不得是同步命令。
    ///
    /// Tauri v2 的同步命令在主线程执行，而 `open_db` 每次都跑全套 DDL + 迁移
    /// （实打实的同步磁盘 I/O）——聊天页一挂载就拉一次会话列表，界面会被冻住。
    #[test]
    fn session_commands_run_off_the_main_thread() {
        let src = include_str!("bot_sessions.rs");
        for name in [
            "bot_sessions_load",
            "vc_voice_sessions_load",
            "vc_voice_record_delete",
            "vc_voice_records_clear",
            "bot_session_create",
            "bot_session_rename",
        ] {
            let at = src
                .find(&format!("pub async fn {name}("))
                .unwrap_or_else(|| panic!("{name} 必须是 async 命令，否则跑在主线程"));
            // 光 async 不够：async 命令体里直接做同步阻塞 I/O，只是把阻塞从
            // 主线程挪到了执行线程。必须下到 spawn_blocking。
            // 按字符切窗（按字节切会切在多字节汉字中间）
            let body: String = src[at..].chars().take(600).collect();
            assert!(
                body.contains("spawn_blocking"),
                "{name} 必须在 spawn_blocking 里跑——async 命令体里直接做同步 I/O \
                 只是把阻塞挪了地方"
            );
        }
    }

    /// U20D 批 5：subagent 变体写 is_subagent=1，普通创建默认 0——
    /// 前端停止键路由（cancel_subagent vs bot_stop）的数据源
    #[test]
    fn subagent_flag_persists_and_loads() {
        let conn = mem_db();
        let sub = bot_session_create_subagent_inner(&conn, Some("子任务：调研".into())).unwrap();
        let normal = bot_session_create_inner(&conn, Some("普通会话".into())).unwrap();
        assert!(sub.is_subagent, "subagent 变体必须置 1");
        assert!(sub.title.starts_with("子任务："), "标题无 emoji 前缀");
        assert!(!normal.is_subagent, "普通创建默认 0");

        let mut stmt = conn
            .prepare("SELECT id, title, created_at, updated_at, is_subagent FROM bot_sessions")
            .unwrap();
        let rows: Vec<BotSession> = stmt
            .query_map([], |r| {
                Ok(BotSession {
                    id: r.get(0)?,
                    title: r.get(1)?,
                    created_at: r.get(2)?,
                    updated_at: r.get(3)?,
                    is_subagent: r.get::<_, i64>(4)? != 0,
                })
            })
            .unwrap()
            .map(|r| r.unwrap())
            .collect();
        assert_eq!(rows.len(), 2, "两条会话都落库");
        assert_eq!(
            rows.iter().filter(|s| s.is_subagent).count(),
            1,
            "恰好一条标记为子 agent 会话"
        );
    }

    /// 前后端的字段名靠 camelCase serde 对齐：前端发 `turnStatus`，后端收
    /// `turn_status`。名字对不上不会报错——serde 把多出来的键丢掉，字段静默
    /// 变 None，回合终态就这么没了。
    #[test]
    fn turn_status_uses_camel_case_on_the_wire() {
        let row = BotMsgRow {
            msg_id: None,
            file_changes_json: None,
            trace_id: None,
            role: "assistant".into(),
            content: "答".into(),
            refs_json: None,
            thinking: None,
            tools_json: None,
            turn_status: Some("completed".into()),
        };
        let v = serde_json::to_value(&row).expect("序列化");
        assert_eq!(v["turnStatus"], "completed", "线上字段名必须是 turnStatus");
        let back: BotMsgRow = serde_json::from_value(serde_json::json!({
            "role": "assistant",
            "content": "答",
            "turnStatus": "completed",
        }))
        .expect("反序列化");
        assert_eq!(
            back.turn_status.as_deref(),
            Some("completed"),
            "前端发什么后端就得收什么"
        );
    }
}
