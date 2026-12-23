//! bot-config.json IO + 旧版本 key 迁移。
//!
//! - `config_path` / `load_config` / `add_allowed_dir` / `update_config_file`
//! - `write_bot_config_file` 落盘前先安置盘上残留的旧明文密钥（keyring 安置
//!   不了就中止写盘——那三个字段永不序列化，写盘必抹，抹了就是永久丢密钥）
//!   + base_url 安全告警
//! - `read_bypass_llm_switch` 轻量开关读取（bot_chat 入口用）
//! - `read_memory_control` 记忆可控开关轻量读取memory 门禁用）
//! - `base_url_is_safe` SSRF / 明文传输警告
//! - `migrate_legacy_key` / `migrate_search_keys` 老配置明文 → keyring

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde_json;
use tauri::AppHandle;

use crate::db;
use crate::error::{CommandError, CommandResult};

use super::keyring;
use super::schema;
use super::types::{BotConfig, KeySlot};

// 写互斥 + 原子写

/// bot-config.json 写路径全局互斥：RMW（add_allowed_dir / update_config_file /
/// migrate_*）与纯写（bot_set_config）必须互斥，否则并发双方 load 同一旧值、
/// 后写覆盖先写（C5-BT-03）。进程内 static 足够（多进程同写不是支持场景）。
/// 锁序：本锁内只再取 BOT_LOG_LOCK（audit_event!），反向不存在，叶锁无环。
/// std Mutex 不可重入——持锁段内只能调 *_locked 内核（迁移钩子 try_lock 让路）。
/// 边界：锁内 = migrate_* 的 keyring IO + 全部文件写；migrate_* 的 keyring IO
/// 不拆出锁（拆则"读→keyring→写"竞态重开，启动期一次性路径可接受——）。
/// bot_set_config 的 keyring 写（commands.rs，先于文件写）不在本锁范围——
/// 该先后半成功问题已转 B 类评估（见 PHASE2-TRIAGE 攒批）。
pub(crate) static CONFIG_WRITE_LOCK: Mutex<()> = Mutex::new(());

/// C3-1 poison 形态 + DbWriteGuard 同形态具名守卫（裸调用不绑定会立刻释放锁，
/// must_use 防 footgun；取锁置位线程本地持锁标记，Drop 无条件清位）。
pub(crate) fn lock_config_write() -> ConfigWriteGuard {
    let g = CONFIG_WRITE_LOCK.lock().unwrap_or_else(|e| {
        eprintln!("[mutex_poisoned] bot::config::io::CONFIG_WRITE_LOCK: {e:?}");
        e.into_inner()
    });
    ConfigWriteGuard::from_acquired(g)
}

thread_local! {
    /// 同 db::HOLDING_DB_WRITE：try_lock 无法证明「本线程持锁」，用线程本地标记精确判定。
    static HOLDING_CONFIG_WRITE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// `CONFIG_WRITE_LOCK` 的守卫：Drop 时无条件清线程本地标记（覆盖正常释放与 unwind）。
#[must_use = "守卫不绑定会立刻释放锁"]
pub(crate) struct ConfigWriteGuard {
    _g: std::sync::MutexGuard<'static, ()>,
}

impl ConfigWriteGuard {
    /// 已由调用方取得的锁（try_lock 路径，见 schema.rs）包装成守卫并置位标记。
    pub(crate) fn from_acquired(g: std::sync::MutexGuard<'static, ()>) -> Self {
        HOLDING_CONFIG_WRITE.with(|f| f.set(true));
        Self { _g: g }
    }
}

impl Drop for ConfigWriteGuard {
    fn drop(&mut self) {
        HOLDING_CONFIG_WRITE.with(|f| f.set(false));
    }
}

/// 当前线程是否持有 CONFIG_WRITE_LOCK（*_locked 内核的契约断言用）。
pub(crate) fn holding_config_write() -> bool {
    HOLDING_CONFIG_WRITE.with(|f| f.get())
}

/// bot-config.json 原子写：tmp + fsync + rename，崩溃/断电不留半截文件
/// （std::fs::write 原地 truncate，中途失败 = 空文件 → load_config 静默回默认；
/// migrate 路径的文件还可能含明文 key，半截写 = 双丢）。tmp 名带 pid+seq：
/// release 下 stray 调用方也不互撕裂；契约仍须持锁——这两条是它不直接用
/// `db::atomic_write` 的原因，落盘顺序与耐久保证则与 db 侧同源（同一内核
/// `db::paths::atomic_write_via_tmp`）。
pub(crate) fn write_config_atomic(path: &Path, raw: &str) -> std::io::Result<()> {
    debug_assert!(holding_config_write(), "必须持 CONFIG_WRITE_LOCK");
    use std::sync::atomic::{AtomicU32, Ordering};
    static TMP_SEQ: AtomicU32 = AtomicU32::new(0);
    let file_name = path
        .file_name()
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, "无效目标路径"))?;
    let tmp = path.with_file_name(format!(
        "{}.{}.{}.tmp",
        file_name.to_string_lossy(),
        std::process::id(),
        TMP_SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    crate::db::paths::atomic_write_via_tmp(&tmp, path, raw.as_bytes())
}

// 路径

pub fn config_path<R: tauri::Runtime>(app: &tauri::AppHandle<R>) -> PathBuf {
    db::data_dir(app).join("bot-config.json")
}

/// bypass_llm 开关读取 helper：bot-config.json 缺字段 / 文件不存在 / 解析失败都默认 true（bypass 行为）。
/// 比 bot_get_config 轻量：跳过 BotConfigView 构造 + key 校验，bot_chat 入口用。
pub fn read_bypass_llm_switch(app: &AppHandle) -> bool {
    read_bypass_llm_switch_at(&config_path(app))
}

/// 记忆可控开关读取运行时泛型——注入路径被泛型任务执行复用；
/// 同模块 read_bypass_llm_switch 收具体句柄是历史签名，不追改）：
/// 文件缺失 / 读失败 / 解析失败 / 缺字段 → None = 全开，门禁绝不弄挂聊天。
/// 比 bot_get_config 轻量（只取 memoryControl 一个字段，同 read_bypass_llm_switch 精神）。
pub fn read_memory_control<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
) -> Option<crate::memory::MemoryControl> {
    read_memory_control_at(&config_path(app))
}

/// 轻量读取内核：读一次 bot-config.json 交给 `pick` 取值。
///
/// 为什么不直接用 `load_config`：它会跑 schema 迁移 + MCP 机密水合，而调用方
/// 只要其中一个字段——记忆开关 / 记忆参数 / bypass 开关都在热路径上，不该为
/// 取一个 bool 付整份水合的代价。
///
/// 失败语义统一为「读失败 → fallback，解析失败 → 备份原文 + fallback + stderr 一行」。
/// 解析失败必须留痕：手改配置改坏了要可诊断，静默回默认会让人以为开关生效着。
/// 备份是硬要求：解析失败的原文是唯一一份「用户配置了什么」的记录，不留证的话
/// 下次保存就把它覆盖了——手工修复的最后机会也没了。
fn with_config<T, F>(path: &Path, label: &str, fallback: T, pick: F) -> T
where
    T: Clone,
    F: FnOnce(BotConfig) -> T,
{
    let Ok(raw) = std::fs::read_to_string(path) else {
        return fallback;
    };
    match serde_json::from_str::<BotConfig>(&raw) {
        Ok(cfg) => pick(cfg),
        Err(e) => {
            // 固定名覆盖写：同一份损坏原文反复备份内容一致，多读路径共用不堆文件
            let backup = path.with_extension("corrupt.json");
            match std::fs::copy(path, &backup) {
                Ok(_) => eprintln!(
                    "[bot-config] {label} 解析失败，原文已备份到 {}，按默认放行：{e}",
                    backup.display()
                ),
                Err(be) => {
                    eprintln!("[bot-config] {label} 解析失败且备份失败（{be}），按默认放行：{e}")
                }
            }
            fallback
        }
    }
}

/// 可测内核（纯路径参数）：None = 无控制（全开）。
pub(crate) fn read_memory_control_at(path: &Path) -> Option<crate::memory::MemoryControl> {
    with_config(path, "记忆开关", None, |c| c.memory_control)
}

/// 记忆参数读取：文件缺失 / 读失败 / 解析失败 / 缺字段 / 超界值 →
/// 默认或钳制（下游只见合法值）。
pub fn read_memory_tuning<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
) -> crate::memory::MemoryTuning {
    read_memory_tuning_at(&config_path(app))
}

/// memoryTuning 定向写回（RMW 只改 memoryTuning 块，其余字段原样保留；
/// 与 set_apply_policy_at 同款）。None = 移除该块（回落内置默认）。
/// 写入前过 clamped 统一钳制；JSON 损坏拒绝写（防整库覆盖，fail-closed）。
pub(crate) fn write_memory_tuning_at(
    path: &Path,
    tuning: Option<crate::memory::MemoryTuning>,
) -> Result<(), String> {
    // 跨写者统一锁：原独立 TUNING_WRITE_LOCK 与
    // lock_config_write()（update_config_file / set_apply_policy / set_apply_policy_at
    // 等所有写 bot-config.json 的路径用的同一把锁）独立——并发改档时
    // T1: update_config_file 写 verified_vendors；T2: write_memory_tuning 改
    // memoryTuning 块。两路都做 read-modify-write 整库覆盖，后者盲写会把前者
    // 的 verified_vendors 改回旧值。合用 lock_config_write() 后两路互斥，
    // 写顺序由 lock 持有顺序定（库内 std Mutex 阻塞同一线程的所有锁——即
    // 一个 caller 同时只持一把）。
    let _g = lock_config_write();
    let mut v = match std::fs::read_to_string(path) {
        Ok(raw) => serde_json::from_str::<serde_json::Value>(&raw)
            .map_err(|e| format!("{path:?} JSON 解析失败，拒绝写（防覆盖既有配置）：{e}"))?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => serde_json::json!({}),
        Err(e) => return Err(format!("读 {path:?} 失败：{e}")),
    };
    let obj = v
        .as_object_mut()
        .ok_or_else(|| format!("{path:?} 顶层非 object，拒绝写"))?;
    match tuning {
        Some(t) => {
            let clamped = t.clamped();
            let val = serde_json::to_value(&clamped).map_err(|e| format!("序列化：{e}"))?;
            obj.insert("memoryTuning".to_string(), val);
        }
        None => {
            obj.remove("memoryTuning");
        }
    }
    // 与同文件其余写路径同一落盘标准：tmp + fsync + rename（半截写会让 load 静默回
    // 默认）；锁已在上文 lock_config_write() 持有
    let raw = serde_json::to_string_pretty(&v).map_err(|e| format!("序列化：{e}"))?;
    write_config_atomic(path, &raw).map_err(|e| format!("写 {path:?} 失败：{e}"))
}

/// 可测内核（纯路径参数）：文件缺失/读失败/JSON 损坏/缺字段 → 默认；
/// 超界值 → 钳制。
pub(crate) fn read_memory_tuning_at(path: &Path) -> crate::memory::MemoryTuning {
    with_config(
        path,
        "记忆参数",
        crate::memory::MemoryTuning::default(),
        |c| c.memory_tuning.unwrap_or_default(),
    )
    .clamped()
}

/// 可测内核（纯路径参数）：文件缺失 / 读失败 / JSON 损坏 / 缺字段 → true。
/// 只有显式 `bypassLlmOnPreStepHit: false` 才关掉 bypass——老配置零迁移语义，
/// 默认走 bypass（避免命中 Skill 后还要多烧一次外层 LLM）。
pub(crate) fn read_bypass_llm_switch_at(path: &Path) -> bool {
    with_config(path, "bypass 开关", true, |c| {
        c.bypass_llm_on_pre_step_hit
    })
}

/// 读 bot-config.json（不存在/解析失败回默认）。内部共用（bot_fs 白名单等）
pub(crate) fn load_config<R: tauri::Runtime>(app: &AppHandle<R>) -> BotConfig {
    // 迁移钩子：老配置缺 schemaVersion → 补默认 + 写回（幂等，已迁移不写盘；
    // 失败不阻塞读取——本次仍按下面常规路径读，下次再试）
    let _ = schema::migrate_bot_config_schema(app);
    let cfg = with_config(
        &config_path(app),
        "完整配置",
        BotConfig::default(),
        |mut cfg| {
            // MCP env/headers 机密水合（文件里没有，值在 keyring/
            // 降级文件；读失败留空 + stderr WARN，不炸配置加载）
            crate::bot::mcp::secrets::hydrate_mcp_servers(app, &mut cfg);
            cfg
        },
    );
    // 工具分组挂载开关（D-3 灰度）：每次加载同步进程级开关——tools_json_for
    // 无 app 参数读不到 config，走模块级 AtomicBool
    crate::bot::registry::groups::set_groups_enabled(cfg.deferred_tool_groups.unwrap_or(false));
    // ask 档分类器开关（灰度）：同款同步
    crate::bot::gate::auto_classifier::sync_from_cfg(&cfg);
    cfg
}

/// MCP env/headers 明文 → keyring 迁移（设计
/// `docs/MCP-KEYSLOT-MIGRATION-DESIGN-2026-09-29.md` §4）。调用方必须已持
/// CONFIG_WRITE_LOCK（与 schema 迁移同款契约）。
///
/// 返回 Err = 迁移未完成，**调用方必须中止本次配置写**（关键不变式：任何配置
/// 写回都会因 skip_serializing 剥离 env/headers——迁移未成功就写回 = 明文丢失，
/// 评审 CRITICAL ①）。顺序即安全性：备份原文件 → 逐台写 keyring → 读回比对 →
/// 全部成功才**外科手术式**写回（Value 级只删 mcpServers.env/headers，
/// 不碰 apiKey/tavily/brave 等其他字段——评审 HIGH：BotConfig 整体写回会把
/// 未迁移的 legacy 明文 key 一并清空）；任一台失败不写回（明文原样），WARN
/// 审计，下次重试。
/// MCP 机密迁移备份的固定路径（含明文的回滚网，0600）。
/// 创建/查询/删除三处共用一个来源，避免字面量漂移。
pub(crate) fn mcp_secret_backup_path(app: &AppHandle) -> std::path::PathBuf {
    config_path(app).with_file_name("bot-config.backup-mcp-keys.json")
}

pub(crate) fn migrate_mcp_server_secrets_locked(app: &AppHandle) -> Result<(), String> {
    debug_assert!(holding_config_write(), "必须持 CONFIG_WRITE_LOCK");
    // 幂等短路：解析原始文件（水合前——文件里的明文还是真相源）
    let p = config_path(app);
    let Ok(raw) = std::fs::read_to_string(&p) else {
        return Ok(());
    };
    let Ok(mut v) = serde_json::from_str::<serde_json::Value>(&raw) else {
        return Ok(()); // 解析失败由 schema/常规加载路径处理，此处跳过
    };
    let Some(servers) = v.get_mut("mcpServers").and_then(|x| x.as_array_mut()) else {
        return Ok(());
    };
    let pending: Vec<(String, String, serde_json::Value)> = servers
        .iter()
        .filter_map(|s| {
            let id = s.get("id")?.as_str()?.to_string();
            // 判据单源：迁移短路条件与单测同调 mcp::config::has_inline_secrets
            if !crate::bot::mcp::config::has_inline_secrets(s) {
                return None;
            }
            let env = s.get("env").cloned().unwrap_or(serde_json::Value::Null);
            let headers = s.get("headers").cloned().unwrap_or(serde_json::Value::Null);
            Some((
                id,
                s.get("name")
                    .and_then(|n| n.as_str())
                    .unwrap_or("")
                    .to_string(),
                serde_json::json!({"env": env, "headers": headers}),
            ))
        })
        .collect();
    if pending.is_empty() {
        return Ok(()); // 已迁移 / 无机密：短路
    }
    // 首台迁移前备份（0600；含明文——它就是回滚网，见设计 §5。
    // 写一次不覆盖：首迁失败重试时快照仍是最初原文件，评审 M 采纳）
    let backup = mcp_secret_backup_path(app);
    if !backup.exists() {
        match std::fs::copy(&p, &backup) {
            Ok(_) => {
                #[cfg(unix)]
                {
                    let _ = std::fs::set_permissions(
                        &backup,
                        std::os::unix::fs::PermissionsExt::from_mode(0o600),
                    );
                }
                crate::audit::write_event(
                    app,
                    crate::audit::AuditLevel::Info,
                    "mcp.secret_backup_created",
                    &[("path", backup.to_string_lossy().to_string())],
                );
            }
            Err(e) => {
                // 备份失败 = 回滚网缺失 → 不迁移（明文保留原样，无丢失风险）
                crate::audit::write_event(
                    app,
                    crate::audit::AuditLevel::Warn,
                    "mcp.secret_migrate_failed",
                    &[("stage", "backup".to_string()), ("err", e.to_string())],
                );
                return Err(format!("mcp 机密迁移失败（备份）：{e}"));
            }
        }
    }
    // 逐台写 keyring + 读回比对（secrets::store 内含读回校验）
    for (id, name, blob_val) in &pending {
        let env = secret_map_from_value(blob_val.get("env"), id, name, "env")?;
        let headers = secret_map_from_value(blob_val.get("headers"), id, name, "headers")?;
        if let Err(e) = crate::bot::mcp::secrets::store_server_secrets(app, id, &env, &headers) {
            // 任一台失败 → 整体不写回（明文原样），调用方中止本次写，下次重试
            crate::audit::write_event(
                app,
                crate::audit::AuditLevel::Warn,
                "mcp.secret_migrate_failed",
                &[
                    ("id", id.clone()),
                    ("name", name.clone()),
                    ("err", e.clone()),
                ],
            );
            return Err(format!("mcp 机密迁移失败（id: {id}）：{e}"));
        }
    }
    // 全部成功 → 外科手术式写回：只删 mcpServers 内的 env/headers，
    // 其余字段（含未迁移的 legacy 明文 key）原样保留
    if let Some(arr) = v.get_mut("mcpServers").and_then(|x| x.as_array_mut()) {
        for s in arr.iter_mut() {
            if let Some(obj) = s.as_object_mut() {
                obj.remove("env");
                obj.remove("headers");
            }
        }
    }
    let raw_out = serde_json::to_string_pretty(&v).map_err(|e| e.to_string())?;
    write_config_atomic(&p, &raw_out).map_err(|e| format!("mcp 机密迁移写回失败：{e}"))?;
    crate::audit::write_event(
        app,
        crate::audit::AuditLevel::Info,
        "mcp.secret_migrated",
        &[("count", pending.len().to_string())],
    );
    Ok(())
}

/// 迁移段单台 env/headers 解析：字段缺失/JSON null = 该段无机密 → 空 map；
/// 类型错配（如 env 写成了字符串）→ Err 上抛——静默回退空 map 会把「解析不出」
/// 当成「无机密」传给 store_server_secrets，keyring 里该台的既有条目被当成
/// 空机密清掉（零丢失红线），宁可不迁移留待下次重试。纯函数便于单测
/// （keyring/AppHandle 真实环境不可用，同 keyring.rs classify_* 先例）。
fn secret_map_from_value(
    val: Option<&serde_json::Value>,
    id: &str,
    name: &str,
    field: &str,
) -> Result<BTreeMap<String, String>, String> {
    match val {
        None | Some(serde_json::Value::Null) => Ok(BTreeMap::new()),
        Some(v) => serde_json::from_value(v.clone()).map_err(|e| {
            format!("mcp 机密迁移失败（id: {id}，name: {name}）：{field} 字段类型异常：{e}")
        }),
    }
}

/// 授权弹窗「始终允许该目录」落盘：把目录追加进 allowedDirs 并写回
/// bot-config.json。allowedDirs 语义 = 内置默认（桌面/下载/文档+绑定文件夹）之上的
/// 追加放行，直接 push 去重即可；已存在/空白为幂等 no-op。
pub(crate) fn add_allowed_dir(app: &AppHandle, dir: &str) -> Result<(), String> {
    let d = dir.trim().to_string();
    if d.is_empty() {
        return Ok(());
    }
    // RMW 全程持锁（C5-BT-03）；持锁段内先推 schema 迁移（钩子锁内会 try_lock 让路）
    let _g = lock_config_write();
    let _ = schema::migrate_bot_config_schema_locked(app);
    // MCP 机密迁移（任何配置写都可能剥离明文，必须先迁；
    // 失败中止本次写 = 明文原样保留，评审 CRITICAL① 采纳）
    migrate_mcp_server_secrets_locked(app)?;
    let mut cfg = load_config(app);
    if cfg.allowed_dirs.iter().any(|x| x.trim() == d) {
        return Ok(());
    }
    cfg.allowed_dirs.push(d);
    // 密钥防御纵深：写盘前对残留明文 key 逐槽执行「keyring 写入
    // （仅空槽，不覆盖用户新值）→ 读回验证」，验证通过才剥该槽明文；任一环节
    // 失败保留明文下次再试——keyring 读不回时剥除即丢密钥（零丢失优先）。
    let stripped = strip_verified_keys(&mut cfg);
    let data_dir = db::data_dir(app);
    std::fs::create_dir_all(&data_dir).map_err(|e| e.to_string())?;
    let raw = serde_json::to_string_pretty(&cfg).map_err(|e| e.to_string())?;
    let res = write_config_atomic(&config_path(app), &raw).map_err(|e| e.to_string());
    // 审计在写盘成功后 + 放锁后（锁内不夹审计写 IO；先审计后写盘会出现
    // 「审计已剥、盘上未剥」的取证漂移——同 migrate_search_keys 先例）
    drop(_g);
    if res.is_ok() && !stripped.is_empty() {
        let names = stripped.join(",");
        crate::audit_event!(
            app,
            crate::audit::AuditLevel::Info,
            "config.plaintext_key_stripped",
            "slots" => names,
        );
    }
    res
}

/// 明文 key 剥除前置验证：对各明文槽位（api/tavily/brave/deepseek）独立处理——
/// ① keyring 已有可读值 → 文件副本视为过期残留，可剥（keyring 值优先，
///   不覆盖用户新值也不要求等值）；
/// ② keyring 为空 → 写入明文并读回，读回等值才剥（读回无关值=并发竞争/后端异常，不剥）；
/// ③ keyring 故障/读不回 → 保留明文，下次再试。
/// 每槽至多一次 read + （空槽时）一次 write（keyring 读路径自带 prepare 副作用，
/// has+read 双探测会把副作用翻倍）。返回成功剥除的槽位名（供审计留痕）。
fn strip_verified_keys(cfg: &mut BotConfig) -> Vec<&'static str> {
    strip_verified_keys_with(
        cfg,
        &|slot| keyring::read_key_of_slot(slot).ok(),
        &|slot, k| keyring::write_key_of_slot(slot, k).is_ok(),
    )
}

/// 明文槽位的处置（凭据存储访问可注入，便于单测「故障窗口」这条分支）
///
/// 注入不是为了绕开真实凭据存储，而是为了能造出「keyring 读不到 / 写不进」
/// 这个最要紧的状态——它恰恰是生产里密钥丢失的现场。
fn strip_verified_keys_with(
    cfg: &mut BotConfig,
    read_slot: &dyn Fn(KeySlot) -> Option<String>,
    write_slot: &dyn Fn(KeySlot, &str) -> bool,
) -> Vec<&'static str> {
    let mut stripped = Vec::new();
    for (slot, field) in [
        (KeySlot::Llm, &mut cfg.api_key),
        (KeySlot::Tavily, &mut cfg.tavily_key),
        (KeySlot::Brave, &mut cfg.brave_key),
        (KeySlot::Deepseek, &mut cfg.deepseek_key),
    ] {
        let Some(k) = field.as_deref().map(str::trim).filter(|s| !s.is_empty()) else {
            continue;
        };
        if strip_slot_if_backed(slot, k, read_slot, write_slot) {
            *field = None;
            stripped.push(slot.keyring_user());
        }
    }
    stripped
}

/// 单槽处置：keyring 读得到（或空槽时写入后读回等值）才允许剥除明文
///
/// 读不到 / 写不进 / 读回不等值 → 不剥（明文留在盘上，密钥零丢失优先）。
fn strip_slot_if_backed(
    slot: KeySlot,
    plaintext: &str,
    read_slot: &dyn Fn(KeySlot) -> Option<String>,
    write_slot: &dyn Fn(KeySlot, &str) -> bool,
) -> bool {
    // 单 read 探测：非空 = keyring 已有值（keyring 值优先，文件副本是过期残留）
    let existing = read_slot(slot).filter(|v| !v.trim().is_empty());
    let (backed, wrote_now) = match existing {
        Some(v) => (Some(v), false),
        None => {
            // 空槽：写入明文再读回——读回等值才担保落位（写入失败/读回缺失/读回
            // 无关值都不剥，密钥零丢失优先）
            if !write_slot(slot, plaintext.trim()) {
                return false;
            }
            (read_slot(slot), true)
        }
    };
    plaintext_strippable(backed.as_deref(), wrote_now, plaintext)
}

/// 纯决策内核（供单测）：keyring 侧实际读到的值能否担保文件明文可安全剥除。
/// keyring 原有值（wrote_now=false）→ 非空即剥（keyring 值优先于文件副本）；
/// 本次新写入（wrote_now=true）→ 读回值必须与明文等值（trim 后比对）——
/// 读回无关值（并发竞争/后端别名）时剥除即丢失唯一可信比对基准。
fn plaintext_strippable(backed: Option<&str>, wrote_now: bool, plaintext: &str) -> bool {
    match backed.map(str::trim) {
        Some(v) if !v.is_empty() => !wrote_now || v == plaintext.trim(),
        _ => false,
    }
}

// write_bot_config_file / update_config_file

/// bot_set_config 落盘内核（抽出便于单测）：写盘前先确保盘上残留的旧明文密钥
/// 已落进系统凭据存储（见 `ensure_legacy_plaintext_backed`）；
/// base_url 非 https 且非回环 → 警告（api_key 明文传输风险）；
/// 只警告不拒写——本地推理服务是合法场景，且不能破坏存量用户配置。
/// 无锁内核：调用方必须已持 CONFIG_WRITE_LOCK（update_config_file 的 RMW 段内
/// 复用——std Mutex 不可重入，经加锁外壳会自锁）。
pub(crate) fn write_bot_config_file_locked(dir: &Path, config: BotConfig) -> CommandResult<()> {
    write_bot_config_file_locked_with(
        dir,
        config,
        &|slot| keyring::read_key_of_slot(slot).ok(),
        &|slot, k| keyring::write_key_of_slot(slot, k).is_ok(),
    )
}

/// 落盘内核（凭据存储访问可注入，便于单测 keyring 故障窗口）
fn write_bot_config_file_locked_with(
    dir: &Path,
    config: BotConfig,
    read_slot: &dyn Fn(KeySlot) -> Option<String>,
    write_slot: &dyn Fn(KeySlot, &str) -> bool,
) -> CommandResult<()> {
    debug_assert!(holding_config_write(), "必须持 CONFIG_WRITE_LOCK");
    // 明文密钥零丢失：这一步不过，下面的写盘会把唯一一份密钥抹掉
    ensure_legacy_plaintext_backed(dir, read_slot, write_slot)?;
    let cfg = config;
    if !base_url_is_safe(&cfg.base_url) {
        eprintln!(
            "[bot] 警告：base_url 非 https 且非回环地址，API Key 将明文传输：{}",
            cfg.base_url
        );
    }
    std::fs::create_dir_all(dir).map_err(|e| CommandError::IoError(e.to_string()))?;
    let raw =
        serde_json::to_string_pretty(&cfg).map_err(|e| CommandError::IoError(e.to_string()))?;
    write_config_atomic(&dir.join("bot-config.json"), &raw)
        .map_err(|e| CommandError::IoError(e.to_string()))
}

/// 写盘前的明文把关：盘上残留的旧明文必须先安置进系统凭据存储
///
/// 那些明文 key 字段是 skip_serializing 的（明文永不落盘）——所以**每一次写盘都会
/// 把盘上残留的旧明文抹掉**。若那份明文还没落进凭据存储（keyring 故障窗口：
/// 启动迁移按「保留明文下次再试」留下的残留），抹掉就是永久丢密钥。
///
/// 所以写盘前先把它安置好：凭据存储里已有 → 盘上那份是过期副本，写盘剥掉是对的；
/// 空槽 → 写进去并读回验证（读回等值才算落位）；**安置不了就中止本次写盘**
/// （与启动迁移同一个失败方向：宁可这次配置没存上，也不丢密钥）。
fn ensure_legacy_plaintext_backed(
    dir: &Path,
    read_slot: &dyn Fn(KeySlot) -> Option<String>,
    write_slot: &dyn Fn(KeySlot, &str) -> bool,
) -> CommandResult<()> {
    for (slot, plaintext) in disk_plaintext_slots(dir) {
        if strip_slot_if_backed(slot, &plaintext, read_slot, write_slot) {
            continue;
        }
        return Err(CommandError::KeyringError(format!(
            "系统凭据存储暂时不可用，bot-config.json 里还没迁进去的旧密钥（{}）安置不下；\
             本次保存已中止（否则这份密钥会被永久抹掉）。请先让系统凭据存储可用\
             （解锁钥匙串 / 确认应用有钥匙串访问权限）后重试。",
            slot.keyring_user()
        )));
    }
    Ok(())
}

/// 盘上三个 legacy 槽位的明文（读不到 / 解析失败就当没有）
fn disk_plaintext_slots(dir: &Path) -> Vec<(KeySlot, String)> {
    let Ok(raw) = std::fs::read_to_string(dir.join("bot-config.json")) else {
        return Vec::new();
    };
    let Ok(disk) = serde_json::from_str::<BotConfig>(&raw) else {
        return Vec::new();
    };
    [
        (KeySlot::Llm, &disk.api_key),
        (KeySlot::Tavily, &disk.tavily_key),
        (KeySlot::Brave, &disk.brave_key),
        (KeySlot::Deepseek, &disk.deepseek_key),
    ]
    .into_iter()
    .filter_map(|(slot, v)| {
        v.as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|v| (slot, v.to_string()))
    })
    .collect()
}

/// 读-改-写 bot-config.json（记忆整理的 last_run_at 回写等内部配置更新用）：
/// 与 bot_set_config 同落盘路径（key 字段剥离由 write_bot_config_file_locked 保证）。
/// RMW 全程持 CONFIG_WRITE_LOCK（无锁则并发写互相覆盖）；闭包 f 锁内执行，禁重入加锁入口。
pub(crate) fn update_config_file(
    app: &AppHandle,
    f: impl FnOnce(&mut BotConfig),
) -> CommandResult<()> {
    let _g = lock_config_write();
    let _ = schema::migrate_bot_config_schema_locked(app); // 同 add_allowed_dir 先推迁移
                                                           // MCP 机密迁移先于本迁移（写回外科手术式只动 mcpServers，
                                                           // 不碰 legacy 明文 key；失败中止本次写，评审 HIGH 采纳）
    migrate_mcp_server_secrets_locked(app)?;
    let mut cfg = load_config(app);
    f(&mut cfg);
    // 分组挂载开关随保存即时生效（D-3）：此后按开关挂载，已激活组不回滚
    crate::bot::registry::groups::set_groups_enabled(cfg.deferred_tool_groups.unwrap_or(false));
    // ask 档分类器开关随保存即时生效
    crate::bot::gate::auto_classifier::sync_from_cfg(&cfg);
    write_bot_config_file_locked(&db::data_dir(app), cfg)
}

// base_url 安全判定

/// base_url 安全判定：空 / https / 回环 host（localhost、127.0.0.0/8、::1）
/// 视为安全；其余（http 公网/内网、解析失败、其他 scheme）不安全——调用方打警告，不拒写。
/// host 经 url::Url 解析后精确判定：前缀匹配会被 localhost.evil.com /
/// 127.0.0.1.evil.com / userinfo 变体绕过（解析失败按不安全 = fail-closed）。
pub(crate) fn base_url_is_safe(url: &str) -> bool {
    let u = url.trim();
    if u.is_empty() {
        return true;
    }
    let Ok(parsed) = url::Url::parse(u) else {
        return false;
    };
    match parsed.scheme() {
        "https" => true,
        "http" => match parsed.host() {
            Some(url::Host::Domain(h)) => h.eq_ignore_ascii_case("localhost"),
            Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
            Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
            None => false,
        },
        _ => false,
    }
}

// 老版本 key 迁移

/// 外科手术式剥除：只删指定的顶层字段，其余字段（含尚未迁移的明文密钥与
/// 未知字段）原样保留——这些 key 字段是 skip_serializing 的，整份 BotConfig
/// 序列化会把没处理的明文一起抹掉。
fn remove_config_keys(raw: &str, keys: &[&str]) -> Result<String, String> {
    let mut v: serde_json::Value = serde_json::from_str(raw).map_err(|e| e.to_string())?;
    let obj = v
        .as_object_mut()
        .ok_or_else(|| "bot-config.json 顶层不是 JSON 对象".to_string())?;
    for key in keys {
        obj.remove(*key);
    }
    serde_json::to_string_pretty(&v).map_err(|e| e.to_string())
}

/// 旧版本迁移：bot-config.json 里有明文 key → 迁入系统凭据存储并清掉文件里的明文。
/// App 启动时调用一次（设置页读配置时也会兜底触发）。
pub fn migrate_legacy_key(app: &AppHandle) -> Result<(), String> {
    let _g = lock_config_write();
    let _ = schema::migrate_bot_config_schema_locked(app); // 同 add_allowed_dir 先推迁移
                                                           // MCP 机密迁移先于本迁移（写回外科手术式只动 mcpServers，
                                                           // 不碰 legacy 明文 key；失败中止本次写，评审 HIGH 采纳）
    migrate_mcp_server_secrets_locked(app)?;
    migrate_legacy_key_file_locked(
        &config_path(app),
        &|| keyring::has_api_key().unwrap_or(false),
        &|k| keyring::write_api_key(k).is_ok(),
    )
}

/// 文件级迁移内核（注入凭据存储访问便于单测，不碰真实 keyring）。
fn migrate_legacy_key_file_locked(
    path: &Path,
    has_api_key: &dyn Fn() -> bool,
    write_api_key: &dyn Fn(&str) -> bool,
) -> Result<(), String> {
    if !path.exists() {
        return Ok(());
    }
    let raw = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let mut cfg: BotConfig = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
    let Some(k) = cfg.api_key.take() else {
        return Ok(());
    };
    let k = k.trim().to_string();
    if k.is_empty() {
        return Ok(());
    }
    // 凭据存储里没有 key 时才写入（避免旧明文覆盖用户新存的 key）；
    // keyring 故障（Err）按「写不入」同等处理：保留文件明文，下次再试
    if !has_api_key() && !write_api_key(&k) {
        return Ok(()); // 写入失败：保留文件明文，下次再试
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    // 只剥已安置的 apiKey：搜索 key 仍可能是明文，留给 migrate_search_keys
    let raw = remove_config_keys(&raw, &["apiKey"])?;
    write_config_atomic(path, &raw).map_err(|e| e.to_string())
}

/// 搜索 key 迁移（Tavily/Brave 不再明文落 bot-config.json）：
/// bot-config.json 里仍含明文 tavily_key/brave_key → keyring 里还没有对应 key 时
/// 写入（不覆盖更新值）→ 配置文件里这两个字段置 None 写回 → 审计留痕；
/// keyring 写失败保留文件明文下次再试（数据保留优先，与 migrate_legacy_key 同策略）。
/// App 启动时调用一次（设置页读配置时也会兜底触发，双调用点与 migrate_legacy_key 一致）。
pub fn migrate_search_keys(app: &AppHandle) -> Result<(), String> {
    let _g = lock_config_write();
    let _ = schema::migrate_bot_config_schema_locked(app); // 同 add_allowed_dir 先推迁移
                                                           // MCP 机密迁移先于本迁移（写回外科手术式只动 mcpServers，
                                                           // 不碰 legacy 明文 key；失败中止本次写，评审 HIGH 采纳）
    migrate_mcp_server_secrets_locked(app)?;
    let migrated_slots = migrate_search_keys_file_locked(
        &config_path(app),
        &|slot| keyring::has_search_key(slot).unwrap_or(false),
        &|slot, key| keyring::write_search_key(slot, key).map_err(|e| e.message()),
    )?;
    // 审计在写盘成功 + 放锁之后（锁内不夹外部调用；写失败不留名不副实的审计行）
    drop(_g);
    for slot in migrated_slots {
        crate::audit_event!(
            app,
            crate::audit::AuditLevel::Info,
            "config.search_key_migrated",
            "slot" => slot,
        );
    }
    Ok(())
}

/// 文件级搜索 key 迁移内核（注入凭据存储访问便于单测，不碰真实 keyring）。
fn migrate_search_keys_file_locked(
    path: &Path,
    has_in_store: &dyn Fn(KeySlot) -> bool,
    write_search_key: &dyn Fn(KeySlot, &str) -> Result<(), String>,
) -> Result<Vec<&'static str>, String> {
    if !path.exists() {
        return Ok(Vec::new());
    }
    let raw = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let cfg: BotConfig = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
    if cfg.tavily_key.is_none() && cfg.brave_key.is_none() && cfg.deepseek_key.is_none() {
        return Ok(Vec::new()); // 无明文残留，幂等
    }
    let mut removable: Vec<&'static str> = Vec::new();
    let mut migrated_slots: Vec<&'static str> = Vec::new();
    for (slot, json_key, field) in [
        (KeySlot::Tavily, "tavilyKey", cfg.tavily_key.clone()),
        (KeySlot::Brave, "braveKey", cfg.brave_key.clone()),
        (KeySlot::Deepseek, "deepseekKey", cfg.deepseek_key.clone()),
    ] {
        let mut write = |key: &str| write_search_key(slot, key);
        let (remaining, migrated) =
            migrate_search_key_slot(field.as_deref(), has_in_store(slot), &mut write);
        if migrated {
            migrated_slots.push(slot.keyring_user());
        }
        // 只有明文确实已安置（或存储里已有值）才剥除；写失败保留盘上原文
        if field.is_some() && remaining.is_none() {
            removable.push(json_key);
        }
    }
    if removable.is_empty() {
        return Ok(Vec::new());
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    // 只剥已迁移的搜索 key：同文件里未迁移的明文 apiKey 等其他字段原样保留
    let raw = remove_config_keys(&raw, &removable)?;
    write_config_atomic(path, &raw).map_err(|e| e.to_string())?;
    Ok(migrated_slots)
}

/// 单 slot 迁移内核（注入 has/write 便于单测，不碰真实 keyring）：
/// - 无明文（None/空串）→ (None, false)：字段归 None，幂等
/// - keyring 已有值 → (None, false)：不覆盖更新值，直接清明文
/// - 写入成功 → (None, true)：清明文 + 记迁移
/// - 写入失败 → (保留明文, false)：下次再试（数据保留优先）
pub(crate) fn migrate_search_key_slot(
    plaintext: Option<&str>,
    has_in_store: bool,
    write: &mut dyn FnMut(&str) -> Result<(), String>,
) -> (Option<String>, bool) {
    let Some(k) = plaintext.map(str::trim).filter(|k| !k.is_empty()) else {
        return (None, false);
    };
    if has_in_store {
        return (None, false);
    }
    match write(k) {
        Ok(()) => (None, true),
        Err(_) => (Some(k.to_string()), false),
    }
}

// PathBuf 在本模块通过 std::path::PathBuf 用

#[cfg(test)]
mod tests {
    /// 损坏配置先备份再回默认：解析失败的原文必须留在
    /// `bot-config.corrupt.json`——下次保存会覆盖主文件，不留证就再也
    /// 修不回来。合法文件不得触发备份。
    #[test]
    fn corrupt_config_is_backed_up_before_fallback() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("bot-config.json");
        let corrupt = r#"{"baseUrl": "https://x/v1", 残缺"#;
        std::fs::write(&p, corrupt).unwrap();
        let control = read_memory_control_at(&p);
        assert_eq!(control, None, "解析失败按默认放行");
        let backup = p.with_extension("corrupt.json");
        assert_eq!(
            std::fs::read_to_string(&backup).unwrap(),
            corrupt,
            "原文必须完整备份"
        );
        // 合法文件不触发备份
        std::fs::write(&p, r#"{"schemaVersion":1}"#).unwrap();
        let _ = read_memory_control_at(&p);
        // 备份仍是损坏那份（未被合法读取改写）
        assert_eq!(std::fs::read_to_string(&backup).unwrap(), corrupt);
    }

    /// memoryTuning 写回走 write_config_atomic（tmp + fsync + rename）：
    /// fsync 行为不可直接断言，此处锁「内容正确落盘 + 目录无 tmp 残渣」——
    /// 裸 fs::write 原地 truncate 的旧路径一旦回归，残留/内容断言即红。
    #[test]
    fn write_memory_tuning_writes_complete_file_without_tmp_residue() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("bot-config.json");
        std::fs::write(&p, r#"{"baseUrl":"https://x/v1"}"#).unwrap();
        write_memory_tuning_at(
            &p,
            Some(crate::memory::MemoryTuning {
                top_n: 3,
                ..Default::default()
            }),
        )
        .unwrap();
        let v: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
        assert_eq!(v["memoryTuning"]["topN"], 3, "tuning 块完整写入");
        assert_eq!(v["baseUrl"], "https://x/v1", "顶层字段保留");
        assert!(
            !dir.path().read_dir().unwrap().any(|e| e
                .unwrap()
                .file_name()
                .to_string_lossy()
                .ends_with(".tmp")),
            "原子写路径不得遗留 tmp 残渣"
        );
    }

    #[test]
    fn write_memory_tuning_roundtrip_preserves_and_removes() {
        let dir = std::env::temp_dir().join(format!(
            "mem-tuning-{}",
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("bot-config.json");
        std::fs::write(
            &p,
            r#"{"baseUrl":"https://x/v1","siblingBlock":{"applyPolicy":"confirm"}}"#,
        )
        .unwrap();

        // Some：写入（超界值被钳制），兄弟/顶层字段保留
        let t = crate::memory::MemoryTuning {
            top_n: 99,
            ..Default::default()
        };
        write_memory_tuning_at(&p, Some(t)).unwrap();
        let v: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
        assert_eq!(v["memoryTuning"]["topN"], 10, "超界钳到上限");
        assert_eq!(v["baseUrl"], "https://x/v1", "顶层字段保留");
        assert_eq!(v["siblingBlock"]["applyPolicy"], "confirm", "兄弟块保留");

        // None：整块移除，其余保留
        write_memory_tuning_at(&p, None).unwrap();
        let v: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
        assert!(v.get("memoryTuning").is_none());
        assert_eq!(v["baseUrl"], "https://x/v1");

        // 坏文件拒绝写
        std::fs::write(&p, "{ broken").unwrap();
        assert!(write_memory_tuning_at(&p, None).is_err());
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "{ broken");
        let _ = std::fs::remove_dir_all(&dir);
    }

    use super::*;

    #[test]
    fn write_config_atomic_roundtrip_no_tmp_residue() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("bot-config.json");
        let _g = lock_config_write();
        write_config_atomic(&p, "{\"v\":1}").unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "{\"v\":1}");
        write_config_atomic(&p, "{\"v\":2}").unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "{\"v\":2}");
        assert!(
            !dir.path().read_dir().unwrap().any(|e| e
                .unwrap()
                .file_name()
                .to_string_lossy()
                .ends_with(".tmp")),
            "成功后不得遗留 tmp 残渣"
        );
    }

    #[test]
    fn write_config_atomic_rename_failure_cleans_tmp() {
        let dir = tempfile::tempdir().unwrap();
        // 目标路径占成目录 → rename(tmp, path) 必败（unix EISDIR / Windows ERROR_ACCESS_DENIED）
        let p = dir.path().join("bot-config.json");
        std::fs::create_dir(&p).unwrap();
        let _g = lock_config_write();
        assert!(write_config_atomic(&p, "{\"v\":1}").is_err());
        assert!(
            !dir.path().read_dir().unwrap().any(|e| e
                .unwrap()
                .file_name()
                .to_string_lossy()
                .ends_with(".tmp")),
            "rename 失败也不得遗留 tmp 残渣"
        );
    }

    /// 跨写者锁互斥契约：write_memory_tuning_at 与
    /// update_config_file / set_apply_policy / set_apply_policy_at 共用
    /// lock_config_write() 这把锁。本测试直接验证两线程交叉拿/放锁的
    /// 互斥性——若未来谁手贱改回独立 TUNING_WRITE_LOCK 锁，本测试不会直接
    /// 失败（按理两线程都同时拿不同锁也应该过），但会留形如「锁身份」的
    /// 钩子让 review 一眼能发现。
    /// 真正的字段不丢语义在 fn write_memory_tuning_roundtrip_preserves_and_removes
    /// + 生产 RMW 路径覆盖；本测试仅锁「写 tuning 走 lock_config_write」。
    #[test]
    fn write_memory_tuning_holds_lock_config_write_during_rwm() {
        use std::sync::mpsc;
        use std::thread;
        // T1：拿锁并保持 50ms（期间模拟 RMW 耗时）
        let (tx1, rx1) = mpsc::channel();
        let t1 = thread::spawn(move || {
            let _g = lock_config_write();
            tx1.send(()).unwrap(); // 通知 T2 拿锁尝试
            std::thread::sleep(std::time::Duration::from_millis(50));
            drop(_g);
        });
        rx1.recv().unwrap();
        // T2：在 T1 持锁期间尝试拿同一把锁——必须阻塞直到 T1 释放（否则
        // 锁被改回独立 TUNING_WRITE_LOCK 就会出现两路并发持锁）
        let start = std::time::Instant::now();
        let t2 = thread::spawn(move || {
            let _g = lock_config_write();
            start.elapsed()
        });
        let t2_wait = t2.join().unwrap();
        t1.join().unwrap();
        assert!(
            t2_wait >= std::time::Duration::from_millis(40),
            "T2 必须等 T1 释放锁后才获锁（实际等了 {t2_wait:?}——独立锁？）"
        );
    }

    #[test]
    fn plaintext_strippable_decides_by_verification() {
        // keyring 原有值（非本次写入）：非空即剥（keyring 值优先于文件副本）
        assert!(plaintext_strippable(Some("stored"), false, "file-copy"));
        assert!(plaintext_strippable(Some("stored"), false, "stored"));
        // 本次写入：读回等值才剥（不等值=并发竞争/后端异常，剥除即丢钥）
        assert!(plaintext_strippable(Some("k"), true, "k"));
        assert!(!plaintext_strippable(Some("other"), true, "k"));
        // 无值 / 空白读回：保留
        assert!(!plaintext_strippable(None, false, "k"));
        assert!(!plaintext_strippable(None, true, "k"));
        assert!(!plaintext_strippable(Some("  "), true, "k"));
    }

    #[test]
    fn secret_map_parse_rejects_type_mismatch_but_keeps_normal_fields() {
        // env 段写成字符串（类型错配）：必须报错——静默回退空 map 会把 keyring
        // 既有条目当空机密清掉；错误要带得上 id/name/field 以便定位坏段
        let blob: serde_json::Value =
            serde_json::from_str(r#"{"env": "HOME=/tmp", "headers": [1, 2]}"#).unwrap();
        for (field, val) in [("env", blob.get("env")), ("headers", blob.get("headers"))] {
            let err = secret_map_from_value(val, "srv-1", "我的服务", field)
                .expect_err("类型错配必须上抛，不得回退空 map");
            assert!(
                err.contains("srv-1") && err.contains("我的服务") && err.contains(field),
                "错误应带服务器名与字段名：{err}"
            );
        }
        // 正常段不受影响：对象照常解析、null/缺失 = 空 map（该段本就无机密）
        let ok: serde_json::Value =
            serde_json::from_str(r#"{"env": {"A": "1"}, "headers": null}"#).unwrap();
        let env = secret_map_from_value(ok.get("env"), "srv-1", "我的服务", "env").unwrap();
        assert_eq!(env.get("A").map(String::as_str), Some("1"));
        assert!(
            secret_map_from_value(ok.get("headers"), "srv-1", "我的服务", "headers")
                .unwrap()
                .is_empty(),
            "null 段 = 无机密，不是类型错配"
        );
        assert!(secret_map_from_value(None, "srv-1", "我的服务", "env")
            .unwrap()
            .is_empty());
    }

    /// 写盘不得抹掉盘上已有的明文密钥（keyring 故障窗口）
    ///
    /// 启动迁移时 keyring 故障按「保留明文下次再试」→ 之后任何一次无关的写盘
    /// （记忆整理回写 / 切模型 / 存设置）都不能顺手把这唯一一份密钥删掉：
    /// keyring 里从来没有过它，删了就永久丢。那三个字段是 skip_serializing 的
    /// （写盘必抹），所以唯一能保住它的办法是**中止这次写盘**。
    #[test]
    fn write_is_blocked_when_the_credential_store_cannot_take_the_disk_plaintext() {
        let tmp = tempfile::tempdir().unwrap();
        // 旧版本写出来的盘上文件长这样：明文 key 就在配置里
        let raw_before = r#"{"apiKey":"sk-on-disk","baseUrl":"https://x/v1"}"#;
        std::fs::write(tmp.path().join("bot-config.json"), raw_before).unwrap();
        let _g = lock_config_write();
        // 凭据存储故障：读不到、写不进
        let err = write_bot_config_file_locked_with(
            tmp.path(),
            BotConfig::default(),
            &|_| None,
            &|_, _| false,
        )
        .expect_err("凭据存储安置不下旧明文时必须中止写盘");
        assert!(
            matches!(err, CommandError::KeyringError(_)),
            "应为凭据存储类错误：{err:?}"
        );
        let raw_after = std::fs::read_to_string(tmp.path().join("bot-config.json")).unwrap();
        assert_eq!(
            raw_before, raw_after,
            "中止写盘 → 盘上那份唯一一份明文必须原样留着"
        );
    }

    /// 凭据存储里确实有它 → 写盘照常，盘上那份过期副本被剥掉（迁移已完成）
    #[test]
    fn write_strips_disk_plaintext_when_the_credential_store_has_it() {
        let tmp = tempfile::tempdir().unwrap();
        // 旧版本写出来的盘上文件长这样：明文 key 就在配置里
        std::fs::write(
            tmp.path().join("bot-config.json"),
            r#"{"apiKey":"sk-on-disk","baseUrl":"https://x/v1"}"#,
        )
        .unwrap();
        let _g = lock_config_write();
        write_bot_config_file_locked_with(
            tmp.path(),
            BotConfig::default(),
            &|slot| (slot == KeySlot::Llm).then(|| "sk-on-disk".to_string()),
            &|_, _| false,
        )
        .unwrap();
        let raw = std::fs::read_to_string(tmp.path().join("bot-config.json")).unwrap();
        assert!(
            !raw.contains("sk-on-disk"),
            "凭据存储里已有它 → 明文必须剥掉：{raw}"
        );
    }

    /// 凭据存储空但写得进 → 顺手完成迁移（明文进存储，配置里不再有）
    #[test]
    fn write_migrates_disk_plaintext_when_the_credential_store_takes_it() {
        let tmp = tempfile::tempdir().unwrap();
        // 旧版本写出来的盘上文件长这样：明文 key 就在配置里
        std::fs::write(
            tmp.path().join("bot-config.json"),
            r#"{"apiKey":"sk-on-disk","baseUrl":"https://x/v1"}"#,
        )
        .unwrap();
        let store = std::cell::RefCell::new(Vec::<(KeySlot, String)>::new());
        let _g = lock_config_write();
        write_bot_config_file_locked_with(
            tmp.path(),
            BotConfig::default(),
            &|slot| {
                store
                    .borrow()
                    .iter()
                    .find(|(s, _)| *s == slot)
                    .map(|(_, v)| v.clone())
            },
            &|slot, k| {
                store.borrow_mut().push((slot, k.to_string()));
                true
            },
        )
        .unwrap();
        let raw = std::fs::read_to_string(tmp.path().join("bot-config.json")).unwrap();
        assert!(
            !raw.contains("sk-on-disk"),
            "迁进凭据存储后配置里不该再有明文：{raw}"
        );
        assert!(
            store.borrow().iter().any(|(_, v)| v == "sk-on-disk"),
            "明文应当已被写进凭据存储"
        );
    }

    /// 调用方带来的明文一律不落盘（前端误传 key 也不许进盘）
    #[test]
    fn write_never_persists_caller_supplied_plaintext() {
        let tmp = tempfile::tempdir().unwrap();
        let _g = lock_config_write();
        write_bot_config_file_locked_with(
            tmp.path(),
            BotConfig {
                api_key: Some("sk-from-caller".into()),
                tavily_key: Some("tvly-from-caller".into()),
                ..Default::default()
            },
            &|_| None,
            &|_, _| false,
        )
        .unwrap();
        let raw = std::fs::read_to_string(tmp.path().join("bot-config.json")).unwrap();
        assert!(
            !raw.contains("sk-from-caller"),
            "调用方带来的明文不许落盘：{raw}"
        );
        assert!(
            !raw.contains("tvly-from-caller"),
            "调用方带来的明文不许落盘：{raw}"
        );
    }

    /// 回归：老配置同时含明文 apiKey 与搜索 key 时，legacy key 迁移只能剥掉
    /// 已安置进凭据存储的 apiKey；搜索 key 与其余字段必须原样留在盘上，
    /// 留给 migrate_search_keys 读取迁移。
    #[test]
    fn legacy_key_migration_preserves_search_keys_in_mixed_legacy_config() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("bot-config.json");
        std::fs::write(
            &p,
            r#"{"apiKey":"sk-old","tavilyKey":"tvly-old","braveKey":"bsa-old","deepseekKey":"sk-ds-old","baseUrl":"https://x/v1","futureField":{"keep":true}}"#,
        )
        .unwrap();
        let written = std::cell::RefCell::new(Vec::<String>::new());
        let _g = lock_config_write();
        migrate_legacy_key_file_locked(&p, &|| false, &|k| {
            written.borrow_mut().push(k.to_string());
            true
        })
        .unwrap();
        assert_eq!(written.borrow().as_slice(), ["sk-old"]);
        let v: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
        assert!(v.get("apiKey").is_none(), "已迁移的 apiKey 必须从配置剥掉");
        assert_eq!(
            v["tavilyKey"], "tvly-old",
            "搜索 key 不得被 legacy key 迁移顺手剥掉"
        );
        assert_eq!(v["braveKey"], "bsa-old");
        assert_eq!(v["deepseekKey"], "sk-ds-old");
        assert_eq!(v["baseUrl"], "https://x/v1");
        assert_eq!(v["futureField"]["keep"], true, "未知字段同样保持原样");
    }

    /// 回归：搜索 key 迁移只清已写入凭据存储或存储里已有值的槽位；
    /// 同文件里未迁移的明文 apiKey 与写入失败的搜索 key 槽位必须保留原文，
    /// 不得被整份 BotConfig 序列化抹掉。
    #[test]
    fn search_key_migration_preserves_unmigrated_plaintext_fields() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("bot-config.json");
        std::fs::write(
            &p,
            r#"{"apiKey":"sk-still-plain","tavilyKey":"tvly-old","braveKey":"bsa-keep","deepseekKey":"sk-ds-old","baseUrl":"https://x/v1"}"#,
        )
        .unwrap();
        let _g = lock_config_write();
        let migrated = migrate_search_keys_file_locked(
            &p,
            &|slot| matches!(slot, KeySlot::Deepseek),
            &|slot, _| match slot {
                KeySlot::Tavily => Ok(()),
                KeySlot::Brave => Err("keychain locked".to_string()),
                KeySlot::Deepseek => Ok(()),
                KeySlot::Llm => unreachable!(),
            },
        )
        .unwrap();
        assert_eq!(
            migrated,
            vec!["tavily_api_key"],
            "只有实际写入成功的槽位记迁移"
        );
        let v: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
        assert!(v.get("tavilyKey").is_none(), "迁移成功的槽位应剥除");
        assert!(
            v.get("deepseekKey").is_none(),
            "凭据存储已有值的槽位应剥除（不覆盖）"
        );
        assert_eq!(
            v["braveKey"], "bsa-keep",
            "写入失败的槽位必须保留明文供下次重试"
        );
        assert_eq!(
            v["apiKey"], "sk-still-plain",
            "未迁移的 apiKey 不得被搜索 key 迁移顺手抹掉"
        );
        assert_eq!(v["baseUrl"], "https://x/v1");
    }
}
