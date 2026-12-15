//! 程序模块：apps 表 + app_runs 表
//!
//! 「程序」= 大模型开发时写好的确定性小程序（脚本 + 输入声明），运行态点一下
//! 跑、不连大模型。设计稿：`docs/APPS-DESIGN-2026-10-15.md`。
//!
//! 库内只存元数据；脚本文件落在 `{data_dir}/apps/<id>/app.py`（库存相对路径），
//! 与技能系统同思路——版本控制、备份、迁移都跟文件走。
//!
//! status 三态：
//! - `draft`     草稿，上架前 M2 由 AI 调用 `apps_create` 写入
//! - `enabled`   程序页可见可运行，M1 起就支持（手工/AI 都能上架）
//! - `archived`  主动隐藏，仍在数据目录里

use serde::{Deserialize, Serialize};

/// apps 表单源 DDL：生产建表（db::ensure）与集成测试建表共用，防手抄漂移
pub const APPS_DDL: &str = "CREATE TABLE IF NOT EXISTS apps (
   id              TEXT PRIMARY KEY,
   name            TEXT NOT NULL,
   description    TEXT NOT NULL,
   icon            TEXT NOT NULL,
   input_schema    TEXT NOT NULL,
   script_path    TEXT NOT NULL,
   manual          TEXT NOT NULL,
   status          TEXT NOT NULL,
   enabled_at     INTEGER,
   created_at     INTEGER NOT NULL,
   updated_at     INTEGER NOT NULL,
   timeout_secs   INTEGER,
   runtime        TEXT NOT NULL DEFAULT 'batch'
 );";

/// app_runs 表单源 DDL：每次运行的元数据（产物路径在 `data_dir/apps/<id>/output/<run_id>/`）
pub const APP_RUNS_DDL: &str = "CREATE TABLE IF NOT EXISTS app_runs (
   id              INTEGER PRIMARY KEY AUTOINCREMENT,
   app_id         TEXT NOT NULL,
   started_at     INTEGER NOT NULL,
   finished_at    INTEGER,
   duration_ms    INTEGER,
   status         TEXT NOT NULL,
   summary        TEXT,
   owner_boot_id  TEXT,
   kind           TEXT NOT NULL DEFAULT 'batch'
 );";

/// app_versions 表单源 DDL：程序本体版本快照（每次创建/更新/回滚存一份完整内容）。
/// 选型理由（为何不用 git）：单脚本线性改、Windows 绿色版不带 git、
/// data/ 敏感数据不进历史；回滚 = 旧内容整体写回，本身也记为新版本
pub const APP_VERSIONS_DDL: &str = "CREATE TABLE IF NOT EXISTS app_versions (
   id             INTEGER PRIMARY KEY AUTOINCREMENT,
   app_id         TEXT NOT NULL,
   version        INTEGER NOT NULL,
   name           TEXT NOT NULL,
   description    TEXT NOT NULL,
   icon           TEXT NOT NULL,
   input_schema   TEXT NOT NULL,
   script         TEXT NOT NULL,
   manual         TEXT NOT NULL,
   source         TEXT NOT NULL,
   created_at     INTEGER NOT NULL,
   runtime        TEXT NOT NULL DEFAULT 'batch',
   UNIQUE(app_id, version)
 );";

/// 缺省运行方式 / 运行种类：老程序与老包没有 runtime 字段时一律按 batch 读
pub fn default_batch() -> String {
    "batch".into()
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct App {
    pub id: String,
    pub name: String,
    pub description: String,
    pub icon: String,
    /// 输入声明 JSON：
    /// - 文件夹模式 `{"kind":"folder"}`（约定 `data/ input/ output/`，无字段）
    /// - 表单模式 `{"kind":"form","fields":[{"key","label","type","required","placeholder"}]}`
    pub input_schema: String,
    /// `{data_dir}/apps/<id>/` 之下的相对路径（M1 恒为 `app.py`）
    pub script_path: String,
    pub manual: String,
    pub status: String,
    pub enabled_at: Option<i64>,
    pub created_at: i64,
    pub updated_at: i64,
    /// 本程序声明的单次运行时长上限（秒）：None = 未声明（运行时用内置默认 120s）。
    ///
    /// **为什么是程序的属性而不是全局常量**：耗时与输入规模成正比的程序
    /// （语音转写、装依赖、长文档处理）要多久，在登记时就是已知的——
    /// 它不是运行时才出现的意外。全局墙钟拿来管这类活，砍掉的是正常业务。
    /// 写侧钳到 apps 域独立的 `APPS_MAX_TIMEOUT_SECS`（1800s，不走 run_python
    /// 工具路径的 600s 钳制——声明值 = 生效值）。
    pub timeout_secs: Option<u64>,
    /// 运行方式：`batch`（默认，一次性脚本）| `session`（常驻多轮交互）
    #[serde(default = "default_batch")]
    pub runtime: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct AppRun {
    pub id: i64,
    pub app_id: String,
    pub started_at: i64,
    pub finished_at: Option<i64>,
    pub duration_ms: Option<i64>,
    pub status: String,
    pub summary: Option<String>,
    /// 运行种类：`batch` | `session`
    #[serde(default = "default_batch")]
    pub kind: String,
}

pub fn upsert_app(conn: &rusqlite::Connection, a: &App) -> Result<(), String> {
    conn.execute(
        "INSERT INTO apps (
            id, name, description, icon, input_schema, script_path, manual, status,
            enabled_at, created_at, updated_at, timeout_secs, runtime
         ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)
         ON CONFLICT(id) DO UPDATE SET
            name=excluded.name,
            description=excluded.description,
            icon=excluded.icon,
            input_schema=excluded.input_schema,
            script_path=excluded.script_path,
            manual=excluded.manual,
            status=excluded.status,
            enabled_at=excluded.enabled_at,
            updated_at=excluded.updated_at,
            timeout_secs=excluded.timeout_secs,
            runtime=excluded.runtime",
        rusqlite::params![
            a.id,
            a.name,
            a.description,
            a.icon,
            a.input_schema,
            a.script_path,
            a.manual,
            a.status,
            a.enabled_at,
            a.created_at,
            a.updated_at,
            a.timeout_secs,
            a.runtime,
        ],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// 非归档程序（草稿 + 已启用）：M2 程序页展示与 bot 工具 apps_list 共用
pub fn list_active_apps(conn: &rusqlite::Connection) -> Result<Vec<App>, String> {
    list_by_status(conn, "status != 'archived'")
}

/// 抹掉某程序的全部库内痕迹：三张表同事务删。
///
/// 三张表之间**没有外键**（apps_runs / app_versions 只存 app_id 文本），所以删
/// apps 主行不会级联——只删主行会留下两堆孤儿行，且它们永远没人再读，是纯粹的
/// 库膨胀。因此这里必须显式三条一起删，同事务保证「要么都删要么都不删」。
///
/// 返回删除的 app_versions + app_runs 行数，供调用方留痕核对。
pub fn delete_app_rows(conn: &rusqlite::Connection, id: &str) -> Result<usize, String> {
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    let versions = tx
        .execute("DELETE FROM app_versions WHERE app_id = ?1", [id])
        .map_err(|e| e.to_string())?;
    let runs = tx
        .execute("DELETE FROM app_runs WHERE app_id = ?1", [id])
        .map_err(|e| e.to_string())?;
    tx.execute("DELETE FROM apps WHERE id = ?1", [id])
        .map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok(versions + runs)
}

/// 已归档程序：程序页「已归档」视图 + 恢复入口的数据源。程序页只列非归档，
/// 没有这份列表的话归档就是有去无回的单向门
pub fn list_archived_apps(conn: &rusqlite::Connection) -> Result<Vec<App>, String> {
    list_by_status(conn, "status = 'archived'")
}

fn list_by_status(conn: &rusqlite::Connection, where_clause: &str) -> Result<Vec<App>, String> {
    let sql = format!(
        "SELECT id, name, description, icon, input_schema, script_path, manual, status,
                enabled_at, created_at, updated_at, timeout_secs, runtime
         FROM apps WHERE {where_clause} ORDER BY updated_at DESC"
    );
    let mut stmt = conn.prepare(&sql).map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |r| {
            Ok(App {
                id: r.get(0)?,
                name: r.get(1)?,
                description: r.get(2)?,
                icon: r.get(3)?,
                input_schema: r.get(4)?,
                script_path: r.get(5)?,
                manual: r.get(6)?,
                status: r.get(7)?,
                enabled_at: r.get(8)?,
                created_at: r.get(9)?,
                updated_at: r.get(10)?,
                timeout_secs: r.get(11)?,
                runtime: r.get(12)?,
            })
        })
        .map_err(|e| e.to_string())?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())
}

pub fn get_app(conn: &rusqlite::Connection, id: &str) -> Result<Option<App>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT id, name, description, icon, input_schema, script_path, manual, status,
                    enabled_at, created_at, updated_at, timeout_secs, runtime
             FROM apps WHERE id = ?1",
        )
        .map_err(|e| e.to_string())?;
    let mut rows = stmt
        .query_map([id], |r| {
            Ok(App {
                id: r.get(0)?,
                name: r.get(1)?,
                description: r.get(2)?,
                icon: r.get(3)?,
                input_schema: r.get(4)?,
                script_path: r.get(5)?,
                manual: r.get(6)?,
                status: r.get(7)?,
                enabled_at: r.get(8)?,
                created_at: r.get(9)?,
                updated_at: r.get(10)?,
                timeout_secs: r.get(11)?,
                runtime: r.get(12)?,
            })
        })
        .map_err(|e| e.to_string())?;
    rows.next().transpose().map_err(|e| e.to_string())
}

#[allow(clippy::too_many_arguments)]
pub fn record_app_run(
    conn: &rusqlite::Connection,
    app_id: &str,
    started_at: i64,
    status: &str,
    owner_boot_id: &str,
    kind: &str,
) -> Result<i64, String> {
    conn.execute(
        "INSERT INTO app_runs (app_id, started_at, status, owner_boot_id, kind)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        rusqlite::params![app_id, started_at, status, owner_boot_id, kind],
    )
    .map_err(|e| e.to_string())?;
    Ok(conn.last_insert_rowid())
}

pub fn finish_app_run(
    conn: &rusqlite::Connection,
    run_id: i64,
    finished_at: i64,
    duration_ms: i64,
    status: &str,
    summary: Option<&str>,
) -> Result<(), String> {
    conn.execute(
        "UPDATE app_runs SET finished_at = ?1, duration_ms = ?2, status = ?3, summary = ?4
         WHERE id = ?5",
        rusqlite::params![finished_at, duration_ms, status, summary, run_id],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn list_app_runs(
    conn: &rusqlite::Connection,
    app_id: &str,
    limit: i64,
) -> Result<Vec<AppRun>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT id, app_id, started_at, finished_at, duration_ms, status, summary, kind
             FROM app_runs WHERE app_id = ?1
             ORDER BY id DESC LIMIT ?2",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(rusqlite::params![app_id, limit], |r| {
            Ok(AppRun {
                id: r.get(0)?,
                app_id: r.get(1)?,
                started_at: r.get(2)?,
                finished_at: r.get(3)?,
                duration_ms: r.get(4)?,
                status: r.get(5)?,
                summary: r.get(6)?,
                kind: r.get(7)?,
            })
        })
        .map_err(|e| e.to_string())?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())
}

// ── 版本快照（app_versions） ──

/// 版本快照全文行（回滚/查看用；列表走 [`AppVersionMeta`] 防脚本大文本过 IPC）
#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct AppVersion {
    pub id: i64,
    pub app_id: String,
    /// 每程序单调递增（1 起），UNIQUE(app_id, version)
    pub version: i64,
    pub name: String,
    pub description: String,
    pub icon: String,
    pub input_schema: String,
    /// app.py 全文快照
    pub script: String,
    pub manual: String,
    /// create / update / restore
    pub source: String,
    pub created_at: i64,
    /// 运行方式随内容契约入快照（回滚恢复内容时一并恢复）
    #[serde(default = "default_batch")]
    pub runtime: String,
}

/// 版本列表行（不含 script/manual 大文本）
#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct AppVersionMeta {
    pub id: i64,
    pub app_id: String,
    pub version: i64,
    pub name: String,
    pub icon: String,
    pub source: String,
    pub created_at: i64,
}

/// 下一版本号 = 每程序当前最大版本 + 1（空 = 1）
pub fn next_app_version(conn: &rusqlite::Connection, app_id: &str) -> Result<i64, String> {
    conn.query_row(
        "SELECT COALESCE(MAX(version), 0) + 1 FROM app_versions WHERE app_id = ?1",
        [app_id],
        |r| r.get(0),
    )
    .map_err(|e| e.to_string())
}

pub fn insert_app_version(conn: &rusqlite::Connection, v: &AppVersion) -> Result<(), String> {
    conn.execute(
        "INSERT INTO app_versions (
            app_id, version, name, description, icon, input_schema, script, manual,
            source, created_at, runtime
         ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
        rusqlite::params![
            v.app_id,
            v.version,
            v.name,
            v.description,
            v.icon,
            v.input_schema,
            v.script,
            v.manual,
            v.source,
            v.created_at,
            v.runtime,
        ],
    )
    .map(|_| ())
    .map_err(|e| e.to_string())
}

/// 版本列表（新→旧），不含脚本/说明书大文本
pub fn list_app_version_metas(
    conn: &rusqlite::Connection,
    app_id: &str,
    limit: i64,
) -> Result<Vec<AppVersionMeta>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT id, app_id, version, name, icon, source, created_at
             FROM app_versions WHERE app_id = ?1
             ORDER BY version DESC LIMIT ?2",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(rusqlite::params![app_id, limit], |r| {
            Ok(AppVersionMeta {
                id: r.get(0)?,
                app_id: r.get(1)?,
                version: r.get(2)?,
                name: r.get(3)?,
                icon: r.get(4)?,
                source: r.get(5)?,
                created_at: r.get(6)?,
            })
        })
        .map_err(|e| e.to_string())?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())
}

/// 取某版本全文（无则 None）
pub fn get_app_version(
    conn: &rusqlite::Connection,
    app_id: &str,
    version: i64,
) -> Result<Option<AppVersion>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT id, app_id, version, name, description, icon, input_schema, script,
                    manual, source, created_at, runtime
             FROM app_versions WHERE app_id = ?1 AND version = ?2",
        )
        .map_err(|e| e.to_string())?;
    let mut rows = stmt
        .query_map(rusqlite::params![app_id, version], |r| {
            Ok(AppVersion {
                id: r.get(0)?,
                app_id: r.get(1)?,
                version: r.get(2)?,
                name: r.get(3)?,
                description: r.get(4)?,
                icon: r.get(5)?,
                input_schema: r.get(6)?,
                script: r.get(7)?,
                manual: r.get(8)?,
                source: r.get(9)?,
                created_at: r.get(10)?,
                runtime: r.get(11)?,
            })
        })
        .map_err(|e| e.to_string())?;
    rows.next().transpose().map_err(|e| e.to_string())
}

/// 滚动保留每程序最近 `keep` 个版本（超出按版本号从小到大删）
pub fn trim_app_versions(
    conn: &rusqlite::Connection,
    app_id: &str,
    keep: i64,
) -> Result<(), String> {
    conn.execute(
        "DELETE FROM app_versions WHERE app_id = ?1
         AND version <= (SELECT MAX(version) FROM app_versions WHERE app_id = ?1) - ?2",
        rusqlite::params![app_id, keep],
    )
    .map(|_| ())
    .map_err(|e| e.to_string())
}
