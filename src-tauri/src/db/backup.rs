//! 整库备份与恢复（设置页「数据管理」）：zip（manifest.json + wmessage.db）。
//!
//! 设计要点：
//! - **快照一致性**：用 SQLite 在线备份 API（rusqlite `backup` feature）拿页级
//!   一致快照——进程内多连接边跑边写，checkpoint+裸拷在拷贝窗口可能撞上读者
//!   连接关闭触发的 checkpoint，快照会撕裂；backup API 无此窗口。
//! - **失败不留半份**：快照 → 校验 → 打包 → 清场，任一步失败删 staging。
//! - **恢复三段**：预览（不落盘）→ 确认 → 暂存（staging + flag）→ 下次启动
//!   顶端原子替换。恢复生效必须重启：进程内多连接无法安全热替换库文件
//!   （旧连接继续写旧 inode，新库收不到写入必然分叉）。
//! - **密钥不在包内**（结构性：系统凭据存储不可搬），manifest 附「需重录清单」
//!   （只记 slot 名与配置在场性，不读值），换机当 checklist。

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use tauri::AppHandle;

use crate::error::{CommandError, CommandResult};

/// 包格式标识与格式版本（过新的格式一律拒收，不做静默降级解析）
pub const BACKUP_FORMAT: &str = "wmessage-db-backup";
pub const BACKUP_FORMAT_VERSION: u32 = 1;

/// 快照步进页数与步间暂停（备份 API 每步拷 N 页，步间让出连接给在线流量）
const SNAPSHOT_PAGES_PER_STEP: usize = 256;
const SNAPSHOT_PAUSE_MS: u64 = 10;

/// 数据目录文件命名：staging 快照前缀（每次备份缀 uuid 防并发互踩）/
/// 待恢复库 / 恢复前旧库（单代）
const SNAPSHOT_PREFIX: &str = "wmessage.db.backup-";
const PENDING_NAME: &str = "wmessage.db.pending-restore";
const PRERESTORE_NAME: &str = "wmessage.db.pre-restore";
/// 恢复暂存完成标记（runtime/flags 下；内容 JSON：file + sha256）
const RESTORE_FLAG: &str = "db-restore-pending.flag";

/// 清单条目读取上限（正常清单仅几十个表项，几 MiB 已极宽裕）
pub(crate) const MANIFEST_MAX_BYTES: u64 = 4 * 1024 * 1024;
/// 解出库文件上限（防 zip bomb 拖垮内存/写满盘）
pub(crate) const EXTRACT_DB_MAX_BYTES: u64 = 1024 * 1024 * 1024;

// ── 包格式 ────────────────────────────────────────────────────────────────

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct BackupManifest {
    pub format: String,
    pub format_version: u32,
    pub exported_at: i64,
    pub exported_by: ExportedBy,
    /// 导出时的 schema 版本戳（恢复预览据此提示跨版本风险）
    pub schema_version: i32,
    pub db: PackagedDb,
    pub tables: Vec<TableCount>,
    /// 覆盖面逐项标注（已含/未含）
    pub coverage: Vec<CoverageItem>,
    /// 密钥需重录清单（只记 slot 名与在场性，无值）
    pub secrets_reentry: Vec<SecretSlot>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ExportedBy {
    pub app_version: String,
    pub platform: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct PackagedDb {
    pub file_name: String,
    pub bytes: u64,
    pub sha256: String,
    /// 快照内库面状态（quick_check 干净才允许打包）
    pub integrity: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct TableCount {
    pub name: String,
    pub rows: i64,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct CoverageItem {
    pub key: String,
    pub label: String,
    pub included: bool,
    pub note: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct SecretSlot {
    /// keyring 条目名（wmessage.bot.v1 service 下）或 mcp:{id} / mcp-oauth:{id}
    pub slot: String,
    pub label: String,
    /// 该 slot 当前是否配置了值（在场性探测，不读值）
    pub configured: bool,
}

/// 导出结果（前端展示用；包本身已落盘）
#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct BackupReport {
    pub path: String,
    pub file_name: String,
    pub entries: usize,
    pub total_bytes: u64,
    pub table_kinds: usize,
    pub tables_total_rows: i64,
    pub secrets_configured: usize,
    pub secrets_total: usize,
}

/// 恢复预览（inspect 命令返回；不落任何盘）
#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct BackupPreview {
    pub exported_at: i64,
    pub app_version: String,
    pub platform: String,
    pub schema_version: i32,
    /// false = 备份来自不同 schema 版本（新版备份恢复进旧版程序：提示风险）
    pub schema_version_matches: bool,
    pub db_bytes: u64,
    pub db_sha256: String,
    pub integrity: String,
    pub tables: Vec<TableCount>,
    pub coverage: Vec<CoverageItem>,
    pub secrets_reentry: Vec<SecretSlot>,
    /// 预览口径提示：恢复暂存成功后需重启应用生效
    pub restart_required: bool,
}

/// 恢复暂存结果（restore 命令返回）
#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct RestoreStaged {
    pub staged: bool,
    pub restart_required: bool,
    pub db_bytes: u64,
}

// ── 通用小件 ──────────────────────────────────────────────────────────────

fn io_err(what: &str, e: impl std::fmt::Display) -> CommandError {
    CommandError::IoError(format!("{what}：{e}"))
}

fn reject(reason: impl Into<String>) -> CommandError {
    CommandError::DomainRule {
        domain: "db-backup".into(),
        reason: reason.into(),
    }
}

/// 流式算文件 sha256（库文件可能几十 MB，不整读进内存）
fn sha256_of_file(path: &Path) -> Result<(u64, String), CommandError> {
    use sha2::Digest;
    let mut f = std::fs::File::open(path).map_err(|e| io_err("读取文件失败", e))?;
    let mut h = sha2::Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    let mut total = 0u64;
    loop {
        let n = f.read(&mut buf).map_err(|e| io_err("读取文件失败", e))?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
        total += n as u64;
    }
    Ok((total, format!("{:x}", h.finalize())))
}

/// 快照连接上的表行数清单（按 sqlite_master 动态枚举，新表自动纳入清单）
fn table_counts(conn: &Connection) -> Result<Vec<TableCount>, CommandError> {
    let names: Vec<String> = {
        let mut stmt = conn
            .prepare("SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%' ORDER BY name")
            .map_err(|e| io_err("枚举表清单失败", e))?;
        let rows = stmt
            .query_map([], |r| r.get::<_, String>(0))
            .map_err(|e| io_err("枚举表清单失败", e))?;
        rows.collect::<Result<_, _>>()
            .map_err(|e| io_err("读表清单失败", e))?
    };
    let mut out = Vec::new();
    for name in names {
        let sql = format!("SELECT COUNT(*) FROM \"{name}\"");
        let rows: i64 = conn
            .query_row(&sql, [], |r| r.get(0))
            .map_err(|e| io_err(&format!("统计表 {name} 行数失败"), e))?;
        out.push(TableCount { name, rows });
    }
    Ok(out)
}

// ── 覆盖面标注（1-2 的「已含/未含」逐项标注）─────────────────────────────

/// 备份包覆盖面：库内数据全含；数据目录里的配置/技能/产物文件与密钥不含，
/// 逐项注明替代路径。随包落 manifest.json，恢复预览原样展示。
fn coverage_items() -> Vec<CoverageItem> {
    let item = |key: &str, label: &str, included: bool, note: &str| CoverageItem {
        key: key.to_string(),
        label: label.to_string(),
        included,
        note: note.to_string(),
    };
    vec![
        item(
            "sqlite",
            "库内数据（任务卡/成员/工作区/聊天/定时作业/提醒/子 agent/通知/程序/执行痕迹等全部表）",
            true,
            "整库文件级备份，逐表行数见 tables",
        ),
        item(
            "config_json",
            "bot-config.json（厂商/模型/MCP/开关等设置）",
            false,
            "换机后按设置页重配",
        ),
        item(
            "profile_instructions",
            "profile.json / instructions.md",
            false,
            "换机后重填",
        ),
        item("onions", "onions/*.yaml 配置档", false, "设置页有手动导出"),
        item("skills", "skills/ 目录（用户技能）", false, "从来源重装"),
        item(
            "gen_files",
            "AI_Gen_Files 产物",
            false,
            "用户资产，不进备份",
        ),
        item(
            "secrets",
            "系统凭据存储中的密钥",
            false,
            "见需重录清单 secretsReentry",
        ),
    ]
}

// ── 密钥需重录清单 ────────────────────────────────────────────────────────

/// 密钥需重录清单：主 keyring 四 slot + 按配置枚举的厂商 key + MCP 服务器
/// 机密与 OAuth 令牌。只做在场性探测，永不读值——探测故障按「未配置」降级
/// （清单是 checklist 不是账本，宁可漏报当场看到，不可谎报在场）。
/// 密钥需重录清单（具体 AppHandle：keyring/MCP 探测面是具体类型）
fn secrets_reentry_items(app: &AppHandle) -> Vec<SecretSlot> {
    use crate::bot::config::keyring as kr;
    let slot = |name: &str, label: &str, configured: bool| SecretSlot {
        slot: name.to_string(),
        label: label.to_string(),
        configured,
    };
    let mut out = vec![
        slot(
            "api-key",
            "主模型 API Key",
            kr::has_api_key().unwrap_or(false),
        ),
        slot(
            "tavily_api_key",
            "Tavily 搜索 Key",
            kr::has_search_key(crate::bot::config::types::KeySlot::Tavily).unwrap_or(false),
        ),
        slot(
            "brave_api_key",
            "Brave 搜索 Key",
            kr::has_search_key(crate::bot::config::types::KeySlot::Brave).unwrap_or(false),
        ),
        slot(
            "deepseek_api_key",
            "DeepSeek 平台 Key",
            kr::has_search_key(crate::bot::config::types::KeySlot::Deepseek).unwrap_or(false),
        ),
    ];
    // 厂商 key：keyring 无法枚举条目，按配置里出现过的厂商名逐个探测（与
    // bot_get_config 的 vendor_keys 同一口径）
    let cfg = crate::bot::config::io::load_config(app);
    let mut vendors: Vec<String> = cfg
        .models_by_provider
        .as_ref()
        .map(|m| {
            m.openai
                .iter()
                .chain(m.anthropic.iter())
                .filter_map(|e| e.vendor.clone())
                .collect()
        })
        .unwrap_or_default();
    vendors.sort();
    vendors.dedup();
    for v in vendors {
        let configured = kr::has_vendor_key(&v).unwrap_or(false);
        out.push(slot(
            &format!("vendor:{v}"),
            &format!("厂商「{v}」Key"),
            configured,
        ));
    }
    // MCP 服务器机密与 OAuth 令牌（按配置枚举服务器 id）
    for server in cfg.mcp_servers.iter().flatten() {
        let has_secret = crate::bot::mcp::secrets::raw_read(app, &format!("mcp:{}", server.id))
            .ok()
            .flatten()
            .map(|blob| !blob.is_empty())
            .unwrap_or(false);
        if has_secret {
            out.push(slot(
                &format!("mcp:{}", server.id),
                &format!("MCP「{}」机密（env/headers）", server.name),
                true,
            ));
        }
        let has_oauth = crate::bot::mcp::oauth::oauth_has_token(app, &server.id);
        if has_oauth {
            out.push(slot(
                &format!("mcp-oauth:{}", server.id),
                &format!("MCP「{}」OAuth 令牌", server.name),
                true,
            ));
        }
    }
    out
}

// ── 备份 ──────────────────────────────────────────────────────────────────

/// 在线一致性快照：SQLite 备份 API 页级拷到 staging 文件（残留直接覆盖重建）
fn make_snapshot(src: &Connection, staging: &Path) -> Result<(), CommandError> {
    let mut dst = Connection::open(staging).map_err(|e| io_err("创建快照文件失败", e))?;
    let backup = rusqlite::backup::Backup::new(src, &mut dst)
        .map_err(|e| io_err("初始化在线备份失败", e))?;
    backup
        .run_to_completion(
            SNAPSHOT_PAGES_PER_STEP as i32,
            Duration::from_millis(SNAPSHOT_PAUSE_MS),
            None,
        )
        .map_err(|e| io_err("在线备份失败", e))?;
    drop(backup);
    drop(dst);
    Ok(())
}

/// 备份内核（blocking 线程跑）：快照 → 自检 → manifest → zip → 清 staging。
/// 纯 `&Connection` + 目录参数形态——不碰 AppHandle（测试自建库文件直打，
/// 不跟共享测试库互踩）。密钥需重录清单由调用方给：生产传 `secrets_reentry_items`
/// 的结果（探测会碰真钥匙串），测试注入桩。
pub(crate) fn backup_core_in(
    db: &Connection,
    work_dir: &Path,
    target: &Path,
    secrets_reentry: Vec<SecretSlot>,
) -> Result<BackupReport, CommandError> {
    let staging = work_dir.join(format!(
        "{SNAPSHOT_PREFIX}{}",
        uuid::Uuid::new_v4().simple()
    ));
    let result = (|| -> Result<BackupReport, CommandError> {
        make_snapshot(db, &staging)?;
        let (db_bytes, sha) = sha256_of_file(&staging)?;
        let snap_conn = Connection::open(&staging).map_err(|e| io_err("打开快照失败", e))?;
        // 快照自检 fail-closed：撕了的快照不打包
        match crate::db::integrity::quick_check_result(&snap_conn) {
            crate::db::integrity::CheckOutcome::Clean => {}
            other => {
                return Err(reject(format!(
                    "快照完整性自检未通过（{other:?}），已放弃打包——请重试，反复出现说明库面异常"
                )));
            }
        }
        let tables = table_counts(&snap_conn)?;
        let schema_version: i32 = snap_conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .map_err(|e| io_err("读 schema 版本失败", e))?;
        drop(snap_conn);
        let manifest = BackupManifest {
            format: BACKUP_FORMAT.to_string(),
            format_version: BACKUP_FORMAT_VERSION,
            exported_at: crate::db::now_ms(),
            exported_by: ExportedBy {
                app_version: env!("CARGO_PKG_VERSION").to_string(),
                platform: std::env::consts::OS.to_string(),
            },
            schema_version,
            db: PackagedDb {
                file_name: "wmessage.db".to_string(),
                bytes: db_bytes,
                sha256: sha,
                integrity: "quick_check:ok".to_string(),
            },
            tables,
            coverage: coverage_items(),
            secrets_reentry,
        };
        let tables_total = manifest.tables.iter().map(|t| t.rows).sum();
        let total_bytes = write_backup_zip(target, &manifest, &staging)?;
        let configured = manifest
            .secrets_reentry
            .iter()
            .filter(|s| s.configured)
            .count();
        Ok(BackupReport {
            path: target.to_string_lossy().into_owned(),
            file_name: target
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            entries: 2,
            total_bytes,
            table_kinds: manifest.tables.len(),
            tables_total_rows: tables_total,
            secrets_configured: configured,
            secrets_total: manifest.secrets_reentry.len(),
        })
    })();
    // 成败都清 staging（失败不留半份）
    let _ = std::fs::remove_file(&staging);
    result
}

/// 备份目标路径基础闸（与 JSON 导出 `check_export_path` 同口径，不限扩展名）：
/// 非空 → 词法拒 `..` → 文件名合法 → 父目录存在且为目录（canonicalize 解析软链）
/// → 目标已存在时拒符号链 / 拒目录（写穿透与覆盖目录风险，fail-closed）。
pub(crate) fn validate_backup_target(path: &Path) -> Result<(), CommandError> {
    let reject = |reason: &str| CommandError::InvalidArgument {
        field: "targetPath".into(),
        value: path.to_string_lossy().chars().take(120).collect(),
        reason: reason.into(),
    };
    if path.as_os_str().is_empty() {
        return Err(reject("导出路径为空"));
    }
    if path
        .components()
        .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return Err(reject("路径不允许包含 .."));
    }
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return Err(reject("路径必须以文件名结尾"));
    };
    if name.is_empty() || name == "." || name == ".." {
        return Err(reject("路径必须以文件名结尾"));
    }
    let Some(parent) = path.parent().filter(|d| !d.as_os_str().is_empty()) else {
        return Err(reject("缺少父目录"));
    };
    let parent_canon = std::fs::canonicalize(parent)
        .map_err(|e| reject(&format!("父目录不存在或无法解析：{e}")))?;
    if !parent_canon.is_dir() {
        return Err(reject("父目录不是目录"));
    }
    if let Ok(meta) = std::fs::symlink_metadata(path) {
        if meta.file_type().is_symlink() {
            return Err(reject("目标路径是符号链，拒绝写入"));
        }
        if meta.is_dir() {
            return Err(reject("目标路径是目录"));
        }
    }
    Ok(())
}

/// 打包：manifest.json + wmessage.db（db 条目流式写入，不整读进内存）
///
/// 原子写口径与 `db/paths.rs::atomic_write_via_tmp` 一致：先写同目录临时文件，
/// 成功 fsync 后 rename 覆盖目标；任一步失败清掉临时文件——绝不留下半份包，
/// 也不截断已存在的同名备份。
fn write_backup_zip(
    target: &Path,
    manifest: &BackupManifest,
    db_path: &Path,
) -> Result<u64, CommandError> {
    let manifest_json =
        serde_json::to_string_pretty(manifest).map_err(|e| io_err("序列化清单失败", e))?;
    let Some(file_name) = target.file_name().and_then(|n| n.to_str()) else {
        return Err(io_err("无效的备份目标", "缺少文件名"));
    };
    if let Some(parent) = target.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|e| io_err("创建导出目录失败", e))?;
        }
    }
    // 每次用独立后缀：并发直接 invoke 同一目标时不会互相覆盖半成品
    let tmp = target.with_file_name(format!(
        ".{file_name}.{}.tmp",
        uuid::Uuid::new_v4().simple()
    ));
    let write_result = (|| -> Result<std::fs::File, CommandError> {
        let file = std::fs::File::create(&tmp).map_err(|e| io_err("创建备份临时文件失败", e))?;
        let mut zw = zip::ZipWriter::new(file);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        zw.start_file("manifest.json", opts)
            .map_err(|e| io_err("写清单条目失败", e))?;
        zw.write_all(manifest_json.as_bytes())
            .map_err(|e| io_err("写清单失败", e))?;
        zw.start_file("wmessage.db", opts)
            .map_err(|e| io_err("写库条目失败", e))?;
        let mut db_file = std::fs::File::open(db_path).map_err(|e| io_err("读快照失败", e))?;
        std::io::copy(&mut db_file, &mut zw).map_err(|e| io_err("写库条目失败", e))?;
        let file = zw.finish().map_err(|e| io_err("收尾备份包失败", e))?;
        file.sync_all().map_err(|e| io_err("刷盘备份包失败", e))?;
        Ok(file)
    })();
    let file = match write_result {
        Ok(f) => f,
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            return Err(e);
        }
    };
    drop(file);
    if let Err(e) = std::fs::rename(&tmp, target) {
        let _ = std::fs::remove_file(&tmp);
        return Err(io_err("写入备份包失败", e));
    }
    // rename 原子但不耐久：fsync 父目录兜底（best-effort；同 atomic_write_via_tmp）
    #[cfg(unix)]
    if let Some(dir) = target.parent().filter(|d| !d.as_os_str().is_empty()) {
        if let Err(e) = std::fs::File::open(dir).and_then(|d| d.sync_all()) {
            eprintln!("[db] 目录 fsync 失败：{} path={}", e, dir.display());
        }
    }
    let meta = std::fs::metadata(target).map_err(|e| io_err("读备份包元数据失败", e))?;
    Ok(meta.len())
}

// ── 读取与恢复 ────────────────────────────────────────────────────────────

/// 读包校验（inspect/restore 共用第一段）：manifest 有界读 → 解析 → 格式与
/// 版本闸 →（db 条目的 sha/字节对拍由 extract_db 负责）
fn load_manifest<R: Read + std::io::Seek>(reader: R) -> Result<BackupManifest, CommandError> {
    let mut arch = zip::ZipArchive::new(reader).map_err(|e| io_err("打开备份包失败", e))?;
    let mf = arch
        .by_name("manifest.json")
        .map_err(|e| io_err("读清单条目失败（缺 manifest.json？）", e))?;
    if mf.size() > MANIFEST_MAX_BYTES {
        return Err(reject(format!(
            "清单条目过大（{} 字节，上限 {MANIFEST_MAX_BYTES} 字节），拒收",
            mf.size()
        )));
    }
    let mut raw = String::new();
    let mut limited = mf.take(MANIFEST_MAX_BYTES + 1);
    limited
        .read_to_string(&mut raw)
        .map_err(|e| io_err("读清单失败", e))?;
    if raw.len() as u64 > MANIFEST_MAX_BYTES {
        return Err(reject(format!(
            "清单条目超过上限 {MANIFEST_MAX_BYTES} 字节，拒收"
        )));
    }
    let manifest: BackupManifest =
        serde_json::from_str(&raw).map_err(|e| reject(format!("清单解析失败：{e}")))?;
    if manifest.format != BACKUP_FORMAT {
        return Err(reject(format!(
            "不是 wmessage 整库备份包（format={}）",
            manifest.format
        )));
    }
    if manifest.format_version > BACKUP_FORMAT_VERSION {
        return Err(reject(format!(
            "备份包格式过新（v{}，本程序支持 v{BACKUP_FORMAT_VERSION}），请先升级程序",
            manifest.format_version
        )));
    }
    Ok(manifest)
}

/// 解出 db 条目（流式写 target + 同步算 sha256 + 体积上界/声明对拍）。
/// 返回写入字节数；超限、体积不符或 sha 不符都删除残件并拒收。
fn extract_db<R: Read + std::io::Seek>(
    reader: R,
    db: &PackagedDb,
    target: &Path,
) -> Result<u64, CommandError> {
    use sha2::Digest;
    if db.bytes > EXTRACT_DB_MAX_BYTES {
        return Err(reject(format!(
            "库文件超出体积上限（清单声明 {} 字节，上限 {EXTRACT_DB_MAX_BYTES} 字节），拒收",
            db.bytes
        )));
    }
    let mut arch = zip::ZipArchive::new(reader).map_err(|e| io_err("打开备份包失败", e))?;
    let mut entry = arch
        .by_name("wmessage.db")
        .map_err(|e| io_err("读库条目失败（缺 wmessage.db？）", e))?;
    if entry.size() > db.bytes || entry.size() > EXTRACT_DB_MAX_BYTES {
        return Err(reject(format!(
            "库条目体积与清单不符或超出上限（条目 {} 字节，声明 {} 字节，上限 {} 字节），拒收",
            entry.size(),
            db.bytes,
            EXTRACT_DB_MAX_BYTES
        )));
    }
    let mut h = sha2::Sha256::new();
    let mut out = std::fs::File::create(target).map_err(|e| io_err("创建暂存文件失败", e))?;
    let mut buf = vec![0u8; 64 * 1024];
    let mut total = 0u64;
    let read_result = (|| -> Result<(), CommandError> {
        loop {
            let n = entry
                .read(&mut buf)
                .map_err(|e| io_err("读库条目失败", e))?;
            if n == 0 {
                break;
            }
            total += n as u64;
            if total > db.bytes || total > EXTRACT_DB_MAX_BYTES {
                return Err(reject(format!(
                    "库条目体积超出清单声明或上限（已读 {total} 字节，声明 {} 字节，上限 {EXTRACT_DB_MAX_BYTES} 字节），拒收",
                    db.bytes
                )));
            }
            h.update(&buf[..n]);
            out.write_all(&buf[..n])
                .map_err(|e| io_err("写暂存文件失败", e))?;
        }
        out.sync_all().map_err(|e| io_err("刷盘暂存文件失败", e))?;
        Ok(())
    })();
    drop(out);
    if let Err(e) = read_result {
        let _ = std::fs::remove_file(target);
        return Err(e);
    }
    if total != db.bytes {
        let _ = std::fs::remove_file(target);
        return Err(reject(format!(
            "库文件体积与清单声明不符（声明 {} 字节，实际 {total} 字节），拒收",
            db.bytes
        )));
    }
    let got = format!("{:x}", h.finalize());
    if got != db.sha256 {
        let _ = std::fs::remove_file(target);
        return Err(reject(format!(
            "库文件校验不符（包内声明 {}，实际 {got}），备份包已损坏，拒收",
            db.sha256
        )));
    }
    Ok(total)
}

/// 预览临时目录（Drop 即清；预览不碰数据目录与生产库）
struct TempGuard(PathBuf);
impl TempGuard {
    fn new() -> Result<Self, CommandError> {
        let dir =
            std::env::temp_dir().join(format!("wmessage-db-inspect-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).map_err(|e| io_err("创建预览临时目录失败", e))?;
        Ok(TempGuard(dir))
    }
}
impl Drop for TempGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// 预览内核：读包 → sha 对拍 → 解到临时目录跑 quick_check → 汇总提示
pub(crate) fn inspect_core(zip_path: &Path) -> Result<BackupPreview, CommandError> {
    let manifest =
        load_manifest(std::fs::File::open(zip_path).map_err(|e| io_err("打开备份包失败", e))?)?;
    let tmp = TempGuard::new()?;
    let staged = tmp.0.join("inspect.db");
    let reader = std::fs::File::open(zip_path).map_err(|e| io_err("打开备份包失败", e))?;
    let db_bytes = extract_db(reader, &manifest.db, &staged)?;
    let conn = Connection::open(&staged).map_err(|e| io_err("打开解出库失败", e))?;
    let integrity = match crate::db::integrity::quick_check_result(&conn) {
        crate::db::integrity::CheckOutcome::Clean => "quick_check:ok".to_string(),
        other => format!("{other:?}"),
    };
    drop(conn);
    Ok(BackupPreview {
        exported_at: manifest.exported_at,
        app_version: manifest.exported_by.app_version,
        platform: manifest.exported_by.platform,
        schema_version: manifest.schema_version,
        schema_version_matches: manifest.schema_version == crate::db::migrations::SCHEMA_VERSION,
        db_bytes,
        db_sha256: manifest.db.sha256,
        integrity,
        tables: manifest.tables,
        coverage: manifest.coverage,
        secrets_reentry: manifest.secrets_reentry,
        restart_required: true,
    })
}

/// 恢复暂存内核（可测）：读包 → 校验 → 解到 dir 的唯一临时文件 → quick_check
/// → 写恢复标记（flags 目录）→ rename 落位 pending。失败只清临时文件，不触碰
/// 此前已成功暂存的 pending 与标记（生产库零改动）。
pub(crate) fn restore_stage_in(
    dir: &Path,
    flags: &Path,
    zip_path: &Path,
) -> Result<RestoreStaged, CommandError> {
    let manifest =
        load_manifest(std::fs::File::open(zip_path).map_err(|e| io_err("打开备份包失败", e))?)?;
    let pending = dir.join(PENDING_NAME);
    let flag_path = flags.join(RESTORE_FLAG);
    let temp = dir.join(format!(
        "{PENDING_NAME}.{}.tmp",
        uuid::Uuid::new_v4().simple()
    ));
    let result = (|| -> Result<RestoreStaged, CommandError> {
        let reader = std::fs::File::open(zip_path).map_err(|e| io_err("打开备份包失败", e))?;
        let db_bytes = extract_db(reader, &manifest.db, &temp)?;
        let conn = Connection::open(&temp).map_err(|e| io_err("打开暂存库失败", e))?;
        match crate::db::integrity::quick_check_result(&conn) {
            crate::db::integrity::CheckOutcome::Clean => {}
            other => {
                return Err(reject(format!(
                    "暂存库自检未通过（{other:?}），已放弃恢复——备份包可能损坏"
                )));
            }
        }
        drop(conn);
        std::fs::create_dir_all(flags).map_err(|e| io_err("创建 flags 目录失败", e))?;
        let old_flag = std::fs::read(&flag_path).ok();
        let flag_payload =
            serde_json::json!({ "file": PENDING_NAME, "sha256": manifest.db.sha256 });
        // 先写标记再落位暂存件：写标记失败时既有 pending/flag 都未被动过；
        // 落位失败则回滚旧标记，保证二次恢复失败不会丢掉上一次已确认的暂存
        crate::db::atomic_write(&flag_path, &flag_payload.to_string())
            .map_err(|e| CommandError::IoError(format!("写恢复标记失败：{e}")))?;
        if let Err(e) = std::fs::rename(&temp, &pending) {
            if let Err(rollback) = restore_old_flag(&flag_path, old_flag.as_deref()) {
                eprintln!(
                    "[db] 回滚恢复标记失败：{rollback} path={}",
                    flag_path.display()
                );
            }
            return Err(io_err("落位恢复暂存件失败", e));
        }
        Ok(RestoreStaged {
            staged: true,
            restart_required: true,
            db_bytes,
        })
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    result
}

/// 恢复旧恢复标记载荷（rename 落位失败时回滚；原本无标记则清掉新写的）
fn restore_old_flag(path: &Path, old: Option<&[u8]>) -> Result<(), String> {
    match old {
        Some(bytes) => crate::db::atomic_write_bytes(path, bytes),
        None => std::fs::remove_file(path).map_err(|e| e.to_string()),
    }
}

/// 恢复标记载荷
#[derive(Deserialize)]
struct RestoreFlagPayload {
    file: String,
    sha256: String,
}

/// 启动替换结果（生产调用方按变体记审计）
pub(crate) enum ApplyRestoreOutcome {
    /// 无标记，无事发生
    Idle,
    /// 替换完成
    Applied,
    /// 上次启动已完成替换、标记没来得及清——收尾清标记
    AlreadyApplied,
    /// 暂存件校验失败/标记损坏：已清理，生产库未动
    Rejected,
    /// rename 失败：标记保留，下次启动重试
    SwapFailed,
}

/// 启动替换纯内核（可测）：标记在场 → 校验暂存件 sha → 旧库让位单代保底 →
/// 原子替换 → 清标记。**必须在任何 open_db 之前调用**（setup 最早段）。
///
/// 崩溃窗口处理：旧库让位后、新库落位前崩溃 → 下次启动标记仍在、暂存件仍在
/// → 重走替换；新库落位后、标记未清 → 暂存件已不在 → AlreadyApplied 收尾。
/// 任一步 sha 不符 → 删暂存与标记（fail-closed，不接管）。
pub(crate) fn apply_pending_restore_in(dir: &Path, flags: &Path) -> ApplyRestoreOutcome {
    let flag_path = flags.join(RESTORE_FLAG);
    let Ok(raw) = std::fs::read_to_string(&flag_path) else {
        return ApplyRestoreOutcome::Idle;
    };
    let Ok(payload) = serde_json::from_str::<RestoreFlagPayload>(&raw) else {
        let _ = std::fs::remove_file(&flag_path);
        return ApplyRestoreOutcome::Rejected;
    };
    let staged = dir.join(&payload.file);
    if !staged.exists() {
        let _ = std::fs::remove_file(&flag_path);
        return ApplyRestoreOutcome::AlreadyApplied;
    }
    let sha_ok = sha256_of_file(&staged)
        .map(|(_, s)| s == payload.sha256)
        .unwrap_or(false);
    if !sha_ok {
        let _ = std::fs::remove_file(&staged);
        let _ = std::fs::remove_file(&flag_path);
        return ApplyRestoreOutcome::Rejected;
    }
    let db_path = dir.join("wmessage.db");
    if db_path.exists() {
        let prerestore = dir.join(PRERESTORE_NAME);
        let _ = std::fs::remove_file(&prerestore); // 单代保底：上一代让位
        if std::fs::rename(&db_path, &prerestore).is_err() {
            return ApplyRestoreOutcome::SwapFailed;
        }
    }
    // 旧边车必须随旧库走：新库与旧 WAL 配对 = 按旧库日志回放（损坏）
    for ext in ["-wal", "-shm"] {
        let mut s = db_path.clone().into_os_string();
        s.push(ext);
        let _ = std::fs::remove_file(std::path::PathBuf::from(s));
    }
    if std::fs::rename(&staged, &db_path).is_err() {
        return ApplyRestoreOutcome::SwapFailed;
    }
    let _ = std::fs::remove_file(&flag_path);
    ApplyRestoreOutcome::Applied
}

/// 启动顶端恢复执行（审计包装）：**必须在任何 open_db 之前调用**。
pub fn apply_pending_restore(app: &tauri::AppHandle<impl tauri::Runtime>) {
    let outcome =
        apply_pending_restore_in(&crate::db::data_dir(app), &crate::paths::flags_dir(app));
    match outcome {
        ApplyRestoreOutcome::Idle => {}
        ApplyRestoreOutcome::Applied => {
            crate::audit_event!(
                app,
                crate::audit::AuditLevel::Info,
                "db.restore_applied",
                "prerestore" => PRERESTORE_NAME,
            );
        }
        ApplyRestoreOutcome::AlreadyApplied => {
            audit_warn(
                app,
                "db.restore_already_applied",
                "恢复标记在场但暂存件已不在（上次启动已完成替换），已清标记",
            );
        }
        ApplyRestoreOutcome::Rejected => {
            audit_warn(
                app,
                "db.restore_staged_rejected",
                "恢复暂存校验不符/标记损坏，已一并丢弃（生产库未动）",
            );
        }
        ApplyRestoreOutcome::SwapFailed => {
            audit_error(
                app,
                "db.restore_swap_failed",
                "恢复替换的 rename 失败，恢复未执行，下次启动重试",
            );
        }
    }
}

fn audit_warn(app: &tauri::AppHandle<impl tauri::Runtime>, event: &str, msg: &str) {
    crate::audit_event!(app, crate::audit::AuditLevel::Warn, event, "msg" => msg);
}

fn audit_error(app: &tauri::AppHandle<impl tauri::Runtime>, event: &str, msg: &str) {
    crate::audit_event!(app, crate::audit::AuditLevel::Error, event, "msg" => msg);
}

// ── tauri 命令 ────────────────────────────────────────────────────────────

/// 整库备份命令壳（泛型 Runtime + 可注入密钥清单，单测可用 MockRuntime 直调）：
/// 空路径拒收 → 目标路径闸 → 阻塞线程内开库（在线快照打 zip）→ 审计。
pub(crate) async fn db_backup_with_secrets<R, F>(
    app: tauri::AppHandle<R>,
    target_path: String,
    secrets: F,
) -> CommandResult<BackupReport>
where
    R: tauri::Runtime,
    F: FnOnce(&tauri::AppHandle<R>) -> Vec<SecretSlot> + Send + 'static,
{
    let target = PathBuf::from(&target_path);
    if target.as_os_str().is_empty() {
        return Err(CommandError::InvalidArgument {
            field: "targetPath".into(),
            value: target_path,
            reason: "导出路径为空".into(),
        });
    }
    let app2 = app.clone();
    let res = tauri::async_runtime::spawn_blocking(move || {
        validate_backup_target(&target)?;
        let conn = crate::db::open_db(&app2).map_err(CommandError::DbError)?;
        backup_core_in(&conn, &crate::db::data_dir(&app2), &target, secrets(&app2))
    })
    .await
    .map_err(|e| CommandError::Internal(format!("备份线程 join 失败：{e}")))?;
    match &res {
        Ok(r) => crate::audit_event!(
            &app,
            crate::audit::AuditLevel::Info,
            "db.backup",
            "bytes" => r.total_bytes.to_string(),
            "tables" => r.table_kinds.to_string(),
        ),
        Err(e) => crate::audit_event!(
            &app,
            crate::audit::AuditLevel::Warn,
            "db.backup_failed",
            "reason" => crate::bot::truncate_for_log(&e.to_string(), 200),
        ),
    }
    res
}

/// 整库备份（设置页「数据管理」）：在线快照打 zip 到用户选定路径
#[tauri::command]
pub async fn db_backup(app: AppHandle, target_path: String) -> CommandResult<BackupReport> {
    db_backup_with_secrets(app, target_path, secrets_reentry_items).await
}

/// 恢复预览（第一段，不落任何盘）
#[tauri::command]
pub async fn db_inspect_backup<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    path: String,
) -> CommandResult<BackupPreview> {
    let zip_path = PathBuf::from(&path);
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let preview = inspect_core(&zip_path)?;
        crate::audit_event!(
            &app2,
            crate::audit::AuditLevel::Info,
            "db.backup_inspected",
            "schemaVersion" => preview.schema_version.to_string(),
        );
        Ok(preview)
    })
    .await
    .map_err(|e| CommandError::Internal(format!("预览线程 join 失败：{e}")))?
}

/// 恢复暂存（第二段，确认后调用；生效需重启）
#[tauri::command]
pub async fn db_restore<R: tauri::Runtime>(
    app: tauri::AppHandle<R>,
    path: String,
) -> CommandResult<RestoreStaged> {
    let zip_path = PathBuf::from(&path);
    let app_for_audit = app.clone();
    let res = tauri::async_runtime::spawn_blocking(move || {
        restore_stage_in(
            &crate::db::data_dir(&app),
            &crate::paths::flags_dir(&app),
            &zip_path,
        )
    })
    .await
    .map_err(|e| CommandError::Internal(format!("恢复线程 join 失败：{e}")))?;
    match &res {
        Ok(_) => crate::audit_event!(
            &app_for_audit,
            crate::audit::AuditLevel::Warn,
            "db.restore_staged",
            "path" => crate::bot::truncate_for_log(&path, 200),
        ),
        Err(e) => crate::audit_event!(
            &app_for_audit,
            crate::audit::AuditLevel::Warn,
            "db.restore_staged_failed",
            "reason" => crate::bot::truncate_for_log(&e.to_string(), 200),
        ),
    }
    res
}

// ── 数据导出（与 tasks_export 同形：信封 + version + 落盘到过闸路径）──────

/// 聊天记录导出行（bot_messages 全列显式选取，serializable 直出）
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ChatExportMsgRow {
    id: i64,
    session_id: Option<String>,
    role: String,
    content: String,
    refs: Option<String>,
    thinking: Option<String>,
    tools: Option<String>,
    turn_status: Option<String>,
    msg_id: Option<String>,
    trace_id: Option<i64>,
    file_changes: Option<String>,
    created_at: i64,
    ord: i64,
}

/// 聊天记录导出内核（可测）：全部会话 + 全部消息，按会话/顺序排好
pub(crate) fn export_chat_json(conn: &Connection) -> Result<(String, usize), String> {
    let sessions: Vec<serde_json::Value> = {
        let mut stmt = conn
            .prepare(
                "SELECT id, title, created_at, updated_at, is_subagent, onion_config, onion_max_turn
                 FROM bot_sessions ORDER BY created_at, id",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                Ok(serde_json::json!({
                    "id": r.get::<_, String>(0)?,
                    "title": r.get::<_, String>(1)?,
                    "createdAt": r.get::<_, i64>(2)?,
                    "updatedAt": r.get::<_, i64>(3)?,
                    "isSubagent": r.get::<_, i64>(4)? == 1,
                    "onionConfig": r.get::<_, Option<String>>(5)?,
                    "onionMaxTurn": r.get::<_, Option<i64>>(6)?,
                }))
            })
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?
    };
    let messages: Vec<ChatExportMsgRow> = {
        let mut stmt = conn
            .prepare(
                "SELECT id, session_id, role, content, refs, thinking, tools, turn_status,
                        msg_id, trace_id, file_changes, created_at, ord
                 FROM bot_messages ORDER BY session_id, ord, id",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                Ok(ChatExportMsgRow {
                    id: r.get(0)?,
                    session_id: r.get(1)?,
                    role: r.get(2)?,
                    content: r.get(3)?,
                    refs: r.get(4)?,
                    thinking: r.get(5)?,
                    tools: r.get(6)?,
                    turn_status: r.get(7)?,
                    msg_id: r.get(8)?,
                    trace_id: r.get(9)?,
                    file_changes: r.get(10)?,
                    created_at: r.get(11)?,
                    ord: r.get(12)?,
                })
            })
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?
    };
    let count = messages.len() + sessions.len();
    let file = serde_json::json!({
        "version": 1,
        "exportedAt": crate::db::now_ms(),
        "sessions": sessions,
        "messages": messages,
    });
    let json = serde_json::to_string_pretty(&file).map_err(|e| e.to_string())?;
    Ok((json, count))
}

/// 定时作业与提醒导出内核（可测）：jobs + reminders 两个清单
pub(crate) fn export_jobs_json(conn: &Connection) -> Result<(String, usize), String> {
    let jobs = crate::db::load_scheduled_jobs(conn)?;
    let reminders = crate::db::load_reminders(conn)?;
    let count = jobs.len() + reminders.len();
    let file = serde_json::json!({
        "version": 1,
        "exportedAt": crate::db::now_ms(),
        "jobs": jobs,
        "reminders": reminders,
    });
    let json = serde_json::to_string_pretty(&file).map_err(|e| e.to_string())?;
    Ok((json, count))
}

/// 导出命令共用壳：路径闸 + 写锁（快照一致）+ 内核 + 原子落盘 + 审计。
/// 与 tasks_export 同口径；kind 用于审计事件名与错误文案。
pub(crate) async fn run_json_export<R, F>(
    app: tauri::AppHandle<R>,
    path: String,
    kind: &str,
    label: &str,
    core: F,
) -> CommandResult<usize>
where
    R: tauri::Runtime,
    F: FnOnce(&Connection) -> Result<(String, usize), String> + Send + 'static,
{
    crate::db::tasks_transfer::check_export_path_gate(path.clone()).await?;
    let kind_s = kind.to_string();
    let label_s = label.to_string();
    let path_for_write = path.clone();
    let app_for_audit = app.clone();
    let res = tauri::async_runtime::spawn_blocking(move || -> CommandResult<usize> {
        let _g = crate::db::lock_db_write();
        let conn = crate::db::open_db(&app)?;
        let (json, count) = core(&conn)?;
        crate::db::atomic_write(std::path::Path::new(&path_for_write), &json)
            .map_err(|e| CommandError::IoError(format!("写入文件失败：{e}")))?;
        Ok(count)
    })
    .await
    .map_err(|e| CommandError::Internal(format!("{label_s}线程 join 失败：{e}")))?;
    let count = res?;
    crate::audit_event!(
        &app_for_audit,
        crate::audit::AuditLevel::Info,
        &kind_s,
        "count" => count.to_string(),
        "path" => crate::bot::truncate_for_log(&path, 200),
    );
    Ok(count)
}

/// 聊天记录导出（全部会话 + 消息，JSON 落到过闸路径）
#[tauri::command]
pub async fn bot_history_export(app: AppHandle, target_path: String) -> CommandResult<usize> {
    run_json_export(
        app,
        target_path,
        "bot_history_export",
        "聊天记录导出",
        export_chat_json,
    )
    .await
}

/// 定时作业与提醒导出（jobs + reminders，JSON 落到过闸路径）
#[tauri::command]
pub async fn scheduled_jobs_export(app: AppHandle, target_path: String) -> CommandResult<usize> {
    run_json_export(
        app,
        target_path,
        "scheduled_jobs_export",
        "作业导出",
        export_jobs_json,
    )
    .await
}

// ── 磁盘占用（设置页只读展示）────────────────────────────────────────────

/// 单项占用
#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct DiskUsageEntry {
    pub key: String,
    pub label: String,
    pub bytes: u64,
}

/// 递归目录字节数（不存在 = 0；单文件读不到按 0 计——只读展示面，不为它红）
fn dir_size_recursive(dir: &Path) -> u64 {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return 0;
    };
    let mut total = 0u64;
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            total += dir_size_recursive(&p);
        } else if let Ok(md) = e.metadata() {
            total += md.len();
        }
    }
    total
}

/// 数据目录占用报告（设置页「数据备份与导出」卡只读展示）：库三件 +
/// 产物/程序/溢出/快照四个目录。此前全仓无占用入口——overflow 保留期清扫
/// 不工作的话目录会无限涨，用户没有任何办法看见。
/// 占用报告内核（纯目录参数）：库三件合计 + 四个目录递归字节数，固定五条
pub(crate) fn disk_usage_report_in(dir: &Path) -> Vec<DiskUsageEntry> {
    let db_three = ["wmessage.db", "wmessage.db-wal", "wmessage.db-shm"]
        .iter()
        .filter_map(|n| std::fs::metadata(dir.join(n)).ok().map(|m| m.len()))
        .sum::<u64>();
    let entry = |key: &str, label: &str, bytes: u64| DiskUsageEntry {
        key: key.to_string(),
        label: label.to_string(),
        bytes,
    };
    vec![
        entry("db", "数据库（任务/聊天/作业等全部表）", db_three),
        entry(
            "gen_files",
            "AI 产物（AI_Gen_Files）",
            dir_size_recursive(&dir.join("AI_Gen_Files")),
        ),
        entry(
            "apps",
            "程序模块（apps，含产物与历史）",
            dir_size_recursive(&dir.join("apps")),
        ),
        entry(
            "overflow",
            "工具大结果暂存（overflow，按保留期自动清扫）",
            dir_size_recursive(&dir.join("overflow")),
        ),
        entry(
            "checkpoints",
            "回滚快照（checkpoints，随痕迹保留期清理）",
            dir_size_recursive(&dir.join("checkpoints")),
        ),
    ]
}

#[tauri::command]
pub async fn disk_usage_report(app: AppHandle) -> CommandResult<Vec<DiskUsageEntry>> {
    tauri::async_runtime::spawn_blocking(move || {
        let dir = crate::db::data_dir(&app);
        Ok(disk_usage_report_in(&dir))
    })
    .await
    .map_err(|e| CommandError::Internal(format!("占用统计线程 join 失败：{e}")))?
}
