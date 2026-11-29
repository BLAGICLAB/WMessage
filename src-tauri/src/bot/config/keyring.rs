//! Keyring 后端 + IO + slot 管理 + 迁移。
//!
//! 三个 KeySlot 共享同一套后端分发（System / PlaintextFile）+ 迁移逻辑；
//! 顺序：
//! - 后端探测（Linux secret-service 不可用时降级明文文件）
//! - 按后端分发 read/has/write/delete
//! - System 后端恢复可用时把降级明文迁回 keychain
//! - v0 service 名 → v1 带版本后缀 service 名迁移

use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::error::{CommandError, CommandResult};

use super::types::{
    ActiveModelId, ApiProvider, KeySlot, ModelsByProvider, KEYRING_SERVICE, LEGACY_KEYRING_SERVICE,
};

// 后端探测

/// 凭据后端。Linux 的 keyring 走 secret-service（zbus/dbus）—— headless
/// 服务器/容器/最小桌面无 dbus 会话时，keyring 调用直接 PlatformFailure，用户 key
/// 存不住且只会看到「系统凭据存储访问失败」。运行时探测，不可用降级明文文件
/// （chmod 0600，与 api-token.txt 同策略）+ WARN 审计。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum KeyBackend {
    /// 系统凭据存储（macOS 钥匙串 / Windows 凭据管理器 / Linux secret-service）
    System,
    /// 降级：数据目录 bot-api-key.txt 明文文件（仅 Linux 无 secret-service 时启用）
    PlaintextFile,
}

/// 可测内核：后端选择纯函数
pub(crate) fn backend_for(secret_service_ok: bool) -> KeyBackend {
    if secret_service_ok {
        KeyBackend::System
    } else {
        KeyBackend::PlaintextFile
    }
}

/// secret-service 运行时探测（Linux）：dbus session 总线存在即认为可用。
/// 判据：DBUS_SESSION_BUS_ADDRESS 环境变量，或 $XDG_RUNTIME_DIR/bus socket。
/// 其他平台恒 true（macOS/Windows 凭据存储无外部服务依赖）。
#[cfg(target_os = "linux")]
fn secret_service_available() -> bool {
    secret_service_available_with(
        std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_some_and(|v| !v.is_empty()),
        std::env::var("XDG_RUNTIME_DIR").ok().as_deref(),
    )
}

#[cfg(not(target_os = "linux"))]
fn secret_service_available() -> bool {
    true
}

/// 可测内核：dbus 地址存在，或 XDG_RUNTIME_DIR 下有 bus socket
///（非 Linux 仅测试使用：生产 secret_service_available 恒 true）
#[cfg_attr(all(not(target_os = "linux"), not(test)), allow(dead_code))]
pub(crate) fn secret_service_available_with(
    has_dbus_addr: bool,
    xdg_runtime_dir: Option<&str>,
) -> bool {
    if has_dbus_addr {
        return true;
    }
    xdg_runtime_dir
        .map(|d| std::path::Path::new(d).join("bus").exists())
        .unwrap_or(false)
}

pub(crate) fn key_backend() -> KeyBackend {
    backend_for(secret_service_available())
}

/// Linux 应用数据目录（无 AppHandle 场景，降级 key 路径用）：对齐 tauri
/// app_data_dir 规则 —— $XDG_DATA_HOME/com.renshi.wmessage，缺省
/// ~/.local/share/com.renshi.wmessage。非 Linux 返回 None（降级后端不会启用）。
#[cfg(target_os = "linux")]
fn linux_app_data_dir() -> Option<std::path::PathBuf> {
    if let Some(x) = std::env::var_os("XDG_DATA_HOME") {
        if !x.is_empty() {
            return Some(std::path::PathBuf::from(x).join("com.renshi.wmessage"));
        }
    }
    std::env::var_os("HOME")
        .map(|h| std::path::PathBuf::from(h).join(".local/share/com.renshi.wmessage"))
}

#[cfg(not(target_os = "linux"))]
fn linux_app_data_dir() -> Option<std::path::PathBuf> {
    None
}

/// 降级后端的 key 文件目录：与数据目录同一策略——优先复用 probe_log_dir
/// 已定版的缓存结果（防每次探测瞬时失败导致 key 文件与数据库分裂两地）；
/// 未初始化（如启动早期 keyring 迁移先于首次 data_dir 调用）回退原现探逻辑。
fn plaintext_key_dir() -> std::path::PathBuf {
    if let Some(cached) = crate::paths::cached_probe_dir() {
        return cached;
    }
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(|p| p.to_path_buf()));
    crate::paths::probe_dir(exe_dir.as_deref(), linux_app_data_dir())
}

/// 按 KeySlot 参数化（LLM/Tavily/Brave 各一个降级文件）。
pub(crate) fn plaintext_key_path_for(slot: KeySlot) -> std::path::PathBuf {
    plaintext_key_dir().join(slot.plaintext_filename())
}

/// 降级告警：每进程首用降级后端时记一条 WARN 审计（避免每次读 key 刷屏；
/// 三个 slot 共用同一次告警，审计文案带触发 slot 的文件名）。
/// 写在与 key 文件同目录的 bot.log（无 AppHandle，走 write_warn_audit_to）。
fn warn_fallback_once(slot: KeySlot) {
    static WARNED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if WARNED.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return;
    }
    if let Some(dir) = plaintext_key_path_for(slot)
        .parent()
        .map(|p| p.to_path_buf())
    {
        let reason = format!(
            "secret-service 不可用（无 dbus 会话），API Key 降级明文文件存储（0600）：{}",
            slot.plaintext_filename()
        );
        crate::audit::write_warn_audit_to(
            &dir,
            "keyring_fallback_plaintext",
            &[("reason", &reason)],
        );
    }
}

/// 降级文件读取：文件缺失 = 未配置（对齐 System 路径 NoEntry → KeyringError
/// 同 code，前端 hint 一致）；真实 IO 故障 → KeyringError，不静默吞。
fn read_key_file_from(p: &std::path::Path) -> CommandResult<String> {
    match std::fs::read_to_string(p) {
        Ok(s) => {
            let k = s.trim().to_string();
            if k.is_empty() {
                return Err(CommandError::KeyringError(
                    "未配置 API Key（降级文件存储为空）".into(),
                ));
            }
            Ok(k)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Err(CommandError::KeyringError(
            "未配置 API Key（降级文件存储）".into(),
        )),
        Err(e) => Err(CommandError::KeyringError(format!(
            "读取 API Key 失败（降级文件存储）：{e}"
        ))),
    }
}

/// 降级文件写入：父目录不存在则创建；Unix 创建即 0600（OpenOptionsExt::mode，
/// 与 api-token.txt 同策略——无「先写后 chmod」的 umask 窗口，chmod 失败问题不存在）。
/// Windows：无 DACL 等价收紧——权限语义仅在 Unix 承诺（wontfix-with-rationale：
/// 本仓无 Windows CI/验证手段，写 ACL 无法保证正确；降级存储本就是 keyring 不可用时的兜底）。
fn write_key_file_to(p: &std::path::Path, key: &str) -> CommandResult<()> {
    if let Some(dir) = p.parent() {
        std::fs::create_dir_all(dir).map_err(|e| {
            CommandError::KeyringError(format!("保存 API Key 失败（降级文件存储）：{e}"))
        })?;
    }
    // 先写同目录临时文件、刷盘后原子 rename 覆盖：若直接 truncate 原文件，
    // 中途断电/磁盘满会把 key 文件截成空或半截，下次读出「未配置」或坏 key
    let tmp = p.with_extension("tmp");
    let write_result = (|| -> std::io::Result<()> {
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600); // 创建时即 0600，无「先 0644 后 chmod」窗口
        }
        let mut f = opts.open(&tmp)?;
        f.write_all(key.as_bytes())?;
        f.sync_all()?; // 内容落盘后再 rename，防换名后数据仍在页缓存里
        std::fs::rename(&tmp, p)?;
        Ok(())
    })();
    if write_result.is_err() {
        let _ = std::fs::remove_file(&tmp); // 失败清掉半截临时文件，原文件未被触碰
    }
    write_result.map_err(|e| {
        CommandError::KeyringError(format!("保存 API Key 失败（降级文件存储）：{e}"))
    })?;
    #[cfg(unix)]
    {
        // 已存在文件 mode() 不生效，补 chmod；失败记 WARN（不静默吞）
        use std::os::unix::fs::PermissionsExt;
        if std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o600)).is_err() {
            if let Some(dir) = p.parent().map(|d| d.to_path_buf()) {
                crate::audit::write_warn_audit_to(
                    &dir,
                    "keyring_fallback_chmod_failed",
                    &[("file", "bot-api-key.txt")],
                );
            }
        }
    }
    Ok(())
}

// keyring entry 构造

pub(crate) fn key_entry(slot: KeySlot) -> CommandResult<keyring::Entry> {
    key_entry_for_service(KEYRING_SERVICE, slot)
}

/// 指定 service 名的条目（v0 → v1 迁移需要同时访问新旧两个 service）。
pub(crate) fn key_entry_for_service(service: &str, slot: KeySlot) -> CommandResult<keyring::Entry> {
    keyring::Entry::new(service, slot.keyring_user())
        .map_err(|e| CommandError::KeyringError(format!("系统凭据存储不可用：{e}")))
}

// 按后端分发

/// 按后端分发读取（可测：PlaintextFile + 注入路径即「mock secret-service 不可用」）；
/// 带 slot（System 后端按 slot 选 keyring 条目）
pub(crate) fn read_api_key_at(
    backend: KeyBackend,
    file: &std::path::Path,
    slot: KeySlot,
) -> CommandResult<String> {
    match backend {
        KeyBackend::System => classify_get_password(key_entry(slot)?.get_password()),
        KeyBackend::PlaintextFile => read_key_file_from(file),
    }
}

/// 按后端分发存在性检查：缺失 → Ok(false)（对齐 classify_has_key 的 NoEntry 语义）；
/// 真实读取故障 → Err，不吞成 false
pub(crate) fn has_api_key_at(
    backend: KeyBackend,
    file: &std::path::Path,
    slot: KeySlot,
) -> CommandResult<bool> {
    match backend {
        KeyBackend::System => match key_entry(slot) {
            Ok(e) => classify_has_key(e.get_password()),
            Err(e) => Err(e),
        },
        KeyBackend::PlaintextFile => match std::fs::read_to_string(file) {
            Ok(s) => Ok(!s.trim().is_empty()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(CommandError::KeyringError(format!(
                "检查 API Key 失败（降级文件存储）：{e}"
            ))),
        },
    }
}

/// 按后端分发写入
pub(crate) fn write_api_key_at(
    backend: KeyBackend,
    file: &std::path::Path,
    key: &str,
    slot: KeySlot,
) -> CommandResult<()> {
    match backend {
        KeyBackend::System => key_entry(slot)?
            .set_password(key)
            .map_err(|e| CommandError::KeyringError(format!("保存 API Key 失败：{e}"))),
        KeyBackend::PlaintextFile => write_key_file_to(file, key),
    }
}

/// get_password 结果分类：
/// - `NoEntry`（良性：key 存了/未存）→ `Ok("")`，调用方用 `!k.trim().is_empty()` 判
///   fallback——这与原「未配置 fallback 全局」行为等价（keyring 4.x Error
///   12 变体中 NoEntry 是唯一良性的，详见 `wmessage-keyring-error-semantics`）
/// - 其他 11 个 Error 变体（`PlatformFailure` `NoStorageAccess` `BadDataFormat`
///   `BadStoreFormat` 等）→ 映射为 `KeyringError` 结构化变体上抛——避免
///   钥匙串锁/损坏/格式坏时被静默吞成「无 key」导致跨厂商兜底泄漏
///
/// 不走 String 逃生舱（同类故障产出两种 code，前端 hintForCode 失配）。
/// 抽成纯函数便于单测（keyring 真实存储在测试环境不可用）。
pub(crate) fn classify_get_password(r: Result<String, keyring::Error>) -> CommandResult<String> {
    use keyring::Error;
    match r {
        Ok(k) => Ok(k),
        Err(Error::NoEntry) => Ok(String::new()),
        Err(e) => {
            // #[non_exhaustive] 兜底：keyring 4.x+ 未来新增的变体不静默吞——
            // 全部当作真错误上抛，保持调用方语义
            Err(CommandError::KeyringError(format!(
                // 报错自标识后端：降级路径的文案带「降级文件存储」，这里带
                // 「系统凭据存储」——两条路共用「读取 API Key 失败」前缀时，
                // 排查不至于被降级字样带偏方向
                "读取 API Key 失败（系统凭据存储）：{e}"
            )))
        }
    }
}

/// 「key 不存在」（NoEntry）→ Ok(false)；
/// keyring 真实故障（钥匙串锁定 / 权限拒绝）→ Err(KeyringError)，不静默吞成 false。
pub(crate) fn classify_has_key(r: Result<String, keyring::Error>) -> CommandResult<bool> {
    match r {
        Ok(_) => Ok(true),
        Err(keyring::Error::NoEntry) => Ok(false),
        Err(e) => Err(CommandError::KeyringError(format!(
            "检查 API Key 失败（系统凭据存储）：{e}"
        ))),
    }
}

// slot 顶层入口

pub(crate) fn read_api_key() -> CommandResult<String> {
    read_key_of_slot(KeySlot::Llm)
}

pub(crate) fn has_api_key() -> CommandResult<bool> {
    has_key_of_slot(KeySlot::Llm)
}

/// 按 slot 读取：降级后端记 WARN；System 后端顺带做降级文件回迁 + v0 service 迁移
pub(crate) fn read_key_of_slot(slot: KeySlot) -> CommandResult<String> {
    let backend = key_backend();
    if backend == KeyBackend::PlaintextFile {
        warn_fallback_once(slot);
    } else {
        prepare_system_backend(slot);
    }
    read_api_key_at(backend, &plaintext_key_path_for(slot), slot)
}

/// 按 slot 存在性检查
pub(crate) fn has_key_of_slot(slot: KeySlot) -> CommandResult<bool> {
    let backend = key_backend();
    if backend == KeyBackend::PlaintextFile {
        warn_fallback_once(slot);
    } else {
        prepare_system_backend(slot);
    }
    has_api_key_at(backend, &plaintext_key_path_for(slot), slot)
}

pub(crate) fn write_api_key(key: &str) -> CommandResult<()> {
    write_key_of_slot(KeySlot::Llm, key)
}

/// 按 slot 写入
pub(crate) fn write_key_of_slot(slot: KeySlot, key: &str) -> CommandResult<()> {
    let backend = key_backend();
    if backend == KeyBackend::PlaintextFile {
        warn_fallback_once(slot);
    }
    write_api_key_at(backend, &plaintext_key_path_for(slot), key, slot)
}

// 搜索 key（Tavily/Brave）

/// 读搜索 key：未配置返回空串（搜索 key 是可选配置，区别于主 LLM key 的硬错误）；
/// keyring 真实故障（锁定/权限拒绝）透传 Err，不静默吞成空串（与 has_api_key 同策略）。
pub fn read_search_key(slot: KeySlot) -> CommandResult<String> {
    // 先 has 后 read：has 的 NoEntry → Ok(false) 语义即「未配置」；
    // 真实故障在 has 处已透传 Err
    if !has_key_of_slot(slot)? {
        return Ok(String::new());
    }
    read_key_of_slot(slot)
}

/// 搜索 key 存在性检查（bot_get_config 组 view 用）
pub(crate) fn has_search_key(slot: KeySlot) -> CommandResult<bool> {
    has_key_of_slot(slot)
}

/// 写搜索 key（bot_set_config 顶层参数用；Some(非空) 覆盖语义在调用方）
pub(crate) fn write_search_key(slot: KeySlot, key: &str) -> CommandResult<()> {
    write_key_of_slot(slot, key)
}

// System 后端迁移

/// System 后端恢复可用时，把降级明文 key 迁回 keychain
/// 并删除文件——否则降级文件永久残留（clear 走当前后端，PlaintextFile 分支轮不到），
/// 用户以为「早就只用 keychain 了」，明文副本却留在数据目录。幂等：无文件直接返回。
/// 按 slot 处理（LLM/Tavily/Brave 各自的降级文件都回迁）。
fn migrate_plaintext_key_if_system(slot: KeySlot) {
    let p = plaintext_key_path_for(slot);
    if !p.exists() {
        return;
    }
    // 读不出内容不删文件（数据保留优先），迁回 keychain 成功才删
    let migrated = read_key_file_from(&p)
        .ok()
        .and_then(|key| key_entry(slot).ok().map(|e| e.set_password(&key)))
        .and_then(|r| r.ok())
        .is_some();
    if migrated {
        let _ = std::fs::remove_file(&p);
        if let Some(dir) = p.parent().map(|d| d.to_path_buf()) {
            crate::audit::write_warn_audit_to(
                &dir,
                "keyring_migrated_from_plaintext",
                &[("file", slot.plaintext_filename())],
            );
        }
    }
}

/// 每 slot「旧 service 已探测过」标记（进程级）：
/// 稳态（v1 有条目 / 根本没配 key / v0 也没有）后不再多读一次旧 service，
/// 与迁移前的 keyring 调用次数一致。
///
/// 标记按槽位各持一个，不走「定长数组 + 槽位下标」：数组长度得跟槽位
/// 数量手动对齐，漏改一次就是运行期下标越界 panic（新增槽位后读它就炸，
/// 与 keyring 是否可用无关）。改成穷尽 match 取标记后，新增槽位时这里
/// 编译不过，坑挡在编译期。
static LLM_SERVICE_MIGRATED: AtomicBool = AtomicBool::new(false);
static TAVILY_SERVICE_MIGRATED: AtomicBool = AtomicBool::new(false);
static BRAVE_SERVICE_MIGRATED: AtomicBool = AtomicBool::new(false);
static DEEPSEEK_SERVICE_MIGRATED: AtomicBool = AtomicBool::new(false);

/// 取某槽位的「已探测过」标记（穷尽 match → 新增槽位漏配标记时编译失败）
fn migrated_flag(slot: KeySlot) -> &'static AtomicBool {
    match slot {
        KeySlot::Llm => &LLM_SERVICE_MIGRATED,
        KeySlot::Tavily => &TAVILY_SERVICE_MIGRATED,
        KeySlot::Brave => &BRAVE_SERVICE_MIGRATED,
        KeySlot::Deepseek => &DEEPSEEK_SERVICE_MIGRATED,
    }
}

/// v0 → v1 service 名迁移（幂等）：
/// 新（带版本后缀）条目已有非空值 → no-op（不覆盖用户新 key）；
/// v0 有条目而新条目为空 → 复制过来，成功后删除 v0 条目。
/// keyring 故障静默返回且不置「已探测」标记（下次读取再试）——
/// 迁移绝不能挡住用户已有的 key（数据保留优先，与 migrate_plaintext_key_if_system 同策略）。
fn migrate_legacy_keyring_entry(slot: KeySlot) {
    let flag = migrated_flag(slot);
    if flag.load(Ordering::SeqCst) {
        return;
    }
    let Ok(new_entry) = key_entry(slot) else {
        return;
    };
    match new_entry.get_password() {
        Ok(v) if !v.trim().is_empty() => {
            flag.store(true, Ordering::SeqCst);
            return; // 已是新版条目，无需求
        }
        Ok(_) | Err(keyring::Error::NoEntry) => {} // 空/未配置：继续看 v0 条目
        Err(_) => return,                          // keyring 故障：下次再试
    }
    let Ok(old_entry) = key_entry_for_service(LEGACY_KEYRING_SERVICE, slot) else {
        return;
    };
    match old_entry.get_password() {
        Ok(old) => {
            let old = old.trim().to_string();
            if !old.is_empty() && new_entry.set_password(&old).is_ok() {
                let _ = old_entry.delete_credential(); // 删除失败不致命：v1 已有值，下次早退
                if let Some(dir) = plaintext_key_path_for(slot)
                    .parent()
                    .map(|p| p.to_path_buf())
                {
                    crate::audit::write_warn_audit_to(
                        &dir,
                        "keyring_service_migrated",
                        &[
                            ("slot", slot.keyring_user()),
                            ("from", LEGACY_KEYRING_SERVICE),
                        ],
                    );
                }
            } else {
                return; // 空值不搬 / 写失败：保留 v0，下次再试
            }
        }
        Err(keyring::Error::NoEntry) => {} // 无 v0 遗留条目：迁移态已确认
        Err(_) => return,                  // keyring 故障：下次再试
    }
    flag.store(true, Ordering::SeqCst);
}

/// System 后端读取前的准备工作（两步都幂等）：
/// v0 service 条目迁进带版本后缀的新条目 + 降级明文文件回迁 keychain。
/// 顺序有讲究：legacy 迁移在前——若先回迁明文，v1 有了值会让 legacy 迁移
/// 早退（新条目非空即 no-op），v0 旧条目从此无人清理；先 legacy 后明文，
/// 明文（降级窗口里更新的 key）最后落 v1，覆盖顺序天然正确。
fn prepare_system_backend(slot: KeySlot) {
    migrate_legacy_keyring_entry(slot);
    migrate_plaintext_key_if_system(slot);
}

// 厂商级 LLM key（按厂商名分条目）
// 设置页厂商页一厂一 key：keyring 条目用户名 `vendor:{厂商名}`，与全局 "api-key"
// 条目隔离；Linux 降级后端每厂商一个 0600 明文文件。新条目无历史包袱，
// 不走 v0 service 迁移/明文回迁（prepare_system_backend 只服务三个固定 slot）。

/// keyring 条目用户名：vendor:{厂商名}
fn vendor_account(vendor: &str) -> String {
    format!("vendor:{}", vendor.trim())
}

/// 降级文件名：路径不友好字符折叠为 _（中文/字母/数字/.-_ 保留）；
/// 尾部追加原名的 FNV-1a 短散列——防净化撞名（"a b"/"a/b" 同名折叠）
/// 与大小写不敏感文件系统上的 Kimi/kimi 互覆（厂商 key 静默串号）
fn vendor_plaintext_filename(vendor: &str) -> String {
    let v = vendor.trim();
    let safe: String = v
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let mut h: u32 = 0x811c_9dc5;
    for b in v.as_bytes() {
        h ^= u32::from(*b);
        h = h.wrapping_mul(0x0100_0193);
    }
    format!("bot-api-key-vendor-{safe}-{h:08x}.txt")
}

fn vendor_plaintext_path(vendor: &str) -> std::path::PathBuf {
    plaintext_key_dir().join(vendor_plaintext_filename(vendor))
}

fn vendor_entry(vendor: &str) -> CommandResult<keyring::Entry> {
    keyring::Entry::new(KEYRING_SERVICE, &vendor_account(vendor))
        .map_err(|e| CommandError::KeyringError(format!("系统凭据存储不可用：{e}")))
}

/// 厂商名守卫：空名会造出无意义条目（keyring 用户名 "vendor:" / 文件名 "--hash"）
fn require_vendor(vendor: &str) -> CommandResult<&str> {
    let v = vendor.trim();
    if v.is_empty() {
        return Err(CommandError::InvalidArgument {
            field: "vendor".into(),
            value: vendor.into(),
            reason: "厂商名不能为空".into(),
        });
    }
    Ok(v)
}

/// 读厂商 key：未配置 → KeyringError（同 read_api_key 的 NoEntry 口径）
pub(crate) fn read_vendor_key(vendor: &str) -> CommandResult<String> {
    let vendor = require_vendor(vendor)?;
    let backend = key_backend();
    if backend == KeyBackend::PlaintextFile {
        warn_fallback_once(KeySlot::Llm);
    }
    match backend {
        KeyBackend::System => classify_get_password(vendor_entry(vendor)?.get_password()),
        KeyBackend::PlaintextFile => read_key_file_from(&vendor_plaintext_path(vendor)),
    }
}

/// 厂商 key 存在性检查（bot_get_config 组 vendorKeys 列表用）
pub(crate) fn has_vendor_key(vendor: &str) -> CommandResult<bool> {
    let vendor = require_vendor(vendor)?;
    let backend = key_backend();
    if backend == KeyBackend::PlaintextFile {
        warn_fallback_once(KeySlot::Llm);
    }
    match backend {
        KeyBackend::System => classify_has_key(vendor_entry(vendor)?.get_password()),
        KeyBackend::PlaintextFile => match std::fs::read_to_string(vendor_plaintext_path(vendor)) {
            Ok(s) => Ok(!s.trim().is_empty()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(CommandError::KeyringError(format!(
                "检查 API Key 失败（降级文件存储）：{e}"
            ))),
        },
    }
}

/// 写厂商 key（bot_set_config 的 vendorKey 参数用）
pub(crate) fn write_vendor_key(vendor: &str, key: &str) -> CommandResult<()> {
    let vendor = require_vendor(vendor)?;
    let backend = key_backend();
    if backend == KeyBackend::PlaintextFile {
        warn_fallback_once(KeySlot::Llm);
    }
    match backend {
        KeyBackend::System => vendor_entry(vendor)?
            .set_password(key)
            .map_err(|e| CommandError::KeyringError(format!("保存 API Key 失败：{e}"))),
        KeyBackend::PlaintextFile => write_key_file_to(&vendor_plaintext_path(vendor), key),
    }
}

// ── 钥匙串操作一律走 blocking 线程（2026-11-29 加）─────────────────────
//
// macOS 上读/写受保护条目会弹授权框（重建二进制后签名变化 → ACL 失效），
// 而 SecKeychain* 是同步阻塞调用：在主线程上等弹窗，主线程的 run loop 就停了
// ——界面冻结（保存 API Key 时最直观：点「保存」后整个应用无响应，直到用户
// 处理弹窗）。boot 首帧那条路径已因此改为 spawn_blocking（见
// bot::config::commands::read_key_status_blocking），这里把读写两侧补齐：
// 命令层一律调这些 async 包装，不直接调同步版。

/// 把 blocking 线程的 JoinError 折成结构化 KeyringError。
fn join_keyring_error(what: &str, e: impl std::fmt::Display) -> CommandError {
    CommandError::KeyringError(format!("{what}失败（系统凭据存储）：{e}"))
}

/// 读厂商 key（离开主线程）。
pub(crate) async fn read_vendor_key_off_main(vendor: String) -> CommandResult<String> {
    tauri::async_runtime::spawn_blocking(move || read_vendor_key(&vendor))
        .await
        .map_err(|e| join_keyring_error("读取厂商 Key", e))?
}

/// 厂商 key 是否存在（离开主线程）。
pub(crate) async fn has_vendor_key_off_main(vendor: String) -> CommandResult<bool> {
    tauri::async_runtime::spawn_blocking(move || has_vendor_key(&vendor))
        .await
        .map_err(|e| join_keyring_error("检查厂商 Key", e))?
}

/// 写厂商 key（离开主线程）。
pub(crate) async fn write_vendor_key_off_main(vendor: String, key: String) -> CommandResult<()> {
    tauri::async_runtime::spawn_blocking(move || write_vendor_key(&vendor, &key))
        .await
        .map_err(|e| join_keyring_error("保存厂商 Key", e))?
}

/// 写全局主 key（离开主线程）。
pub(crate) async fn write_api_key_off_main(key: String) -> CommandResult<()> {
    tauri::async_runtime::spawn_blocking(move || write_api_key(&key))
        .await
        .map_err(|e| join_keyring_error("保存 API Key", e))?
}

/// 删厂商 key（离开主线程，幂等）。
pub(crate) async fn delete_vendor_key_off_main(vendor: String) -> CommandResult<()> {
    tauri::async_runtime::spawn_blocking(move || delete_vendor_key(&vendor))
        .await
        .map_err(|e| join_keyring_error("清除厂商 Key", e))?
}

/// 写搜索 key（离开主线程）。
pub(crate) async fn write_search_key_off_main(slot: KeySlot, key: String) -> CommandResult<()> {
    tauri::async_runtime::spawn_blocking(move || write_search_key(slot, &key))
        .await
        .map_err(|e| join_keyring_error("保存搜索 Key", e))?
}

/// 删厂商 key（幂等：不存在 = Ok）
pub(crate) fn delete_vendor_key(vendor: &str) -> CommandResult<()> {
    let vendor = require_vendor(vendor)?;
    let backend = key_backend();
    if backend == KeyBackend::PlaintextFile {
        warn_fallback_once(KeySlot::Llm);
    }
    match backend {
        KeyBackend::System => vendor_entry(vendor)?
            .delete_credential()
            .map_err(|e| CommandError::KeyringError(format!("清除 API Key 失败：{e}"))),
        KeyBackend::PlaintextFile => match std::fs::remove_file(vendor_plaintext_path(vendor)) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(CommandError::KeyringError(format!(
                "清除 API Key 失败（降级文件存储）：{e}"
            ))),
        },
    }
}

/// active 模型所属厂商名（当前协议 + active_model_id → 条目 vendor 字段）；
/// 无 active / 条目无 vendor（老配置）→ None
pub(crate) fn active_vendor_of(
    api_provider: Option<&str>,
    active_model_id: Option<&ActiveModelId>,
    models_by_provider: Option<&ModelsByProvider>,
) -> Option<String> {
    let active = active_model_id?;
    let mbp = models_by_provider?;
    let (id, list) = match ApiProvider::from_cfg(api_provider) {
        ApiProvider::Openai => (active.openai.as_ref()?, &mbp.openai),
        ApiProvider::Anthropic => (active.anthropic.as_ref()?, &mbp.anthropic),
    };
    list.iter()
        .find(|e| &e.id == id)
        .and_then(|e| e.vendor.clone())
        .filter(|v| !v.trim().is_empty())
}

/// LLM 请求用 key 的来源（纯判定，可单测）
///
/// 厂商条目**必须用自己的 key**：厂商没配 key 时不借用全局主 key——主 key 会带着
/// 这个厂商的 base_url 出门（那个 base_url 是用户填的，可能指向任何第三方），
/// 等于把主 key 交出去。老条目（没有 vendor 字段）没有厂商概念，仍用全局主 key。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LlmKeySource {
    /// 用该厂商自己的 key
    VendorKey,
    /// 该厂商没配 key：不借用全局主 key（请求侧报 ApiKeyMissing）
    VendorKeyMissing,
    /// 老条目（无厂商）：用全局主 key
    GlobalKey,
}

/// 请求用 key 的来源判定（纯函数）
pub(crate) fn llm_key_source(vendor: Option<&str>, has_vendor_key: bool) -> LlmKeySource {
    match vendor.map(str::trim).filter(|v| !v.is_empty()) {
        Some(_) if has_vendor_key => LlmKeySource::VendorKey,
        Some(_) => LlmKeySource::VendorKeyMissing,
        None => LlmKeySource::GlobalKey,
    }
}

/// 探活（连接测试）用哪个 key（纯判定，可单测）
///
/// 厂商页用该厂商自己的 key；**厂商没配 key 就不带鉴权探**——不借用全局主 key：
/// 探的 base_url 是用户填的（可能指向任何第三方），把主 key 发过去等于交出去。
/// 无厂商的老条目用全局主 key（那条 base_url 就是全局配置里的那个）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ProbeAuth {
    /// 带这个 key 探
    WithKey(String),
    /// 不带鉴权探（端点通着 ≠ key 有效）
    Anonymous,
}

pub(crate) fn probe_auth(
    vendor: Option<&str>,
    vendor_key: Option<&str>,
    global_key: &str,
) -> ProbeAuth {
    match vendor.map(str::trim).filter(|v| !v.is_empty()) {
        Some(_) => match vendor_key.map(str::trim).filter(|k| !k.is_empty()) {
            Some(k) => ProbeAuth::WithKey(k.to_string()),
            None => ProbeAuth::Anonymous,
        },
        None => ProbeAuth::WithKey(global_key.to_string()),
    }
}

/// 解析 LLM 请求用 key：active 模型所属厂商的厂商级 key 优先，
/// 没配过则报错（不借用全局主 key——主 key 会带着该厂商的 base_url 出门）。
/// keyring 真实故障（钥匙串锁定/权限拒绝）不透传吞掉：厂商路径报错直接上抛，
/// 不静默回落全局 key（否则用户拿别的厂商的 key 打过去拿 401，误判成厂商故障）。
pub fn read_llm_key(
    api_provider: Option<&str>,
    active_model_id: Option<&ActiveModelId>,
    models_by_provider: Option<&ModelsByProvider>,
) -> CommandResult<String> {
    if let Some(vendor) = active_vendor_of(api_provider, active_model_id, models_by_provider) {
        // has 先行：Ok(false)=未配置；Err=真实故障（上抛）。
        // 随后的 read 同理必须透传 Err：has 与 read 是两次独立 keychain 访问，
        // 中途真实故障若被吞掉就会静默回落全局 key，请求带错 key 出门换 401
        let has = has_vendor_key(&vendor)?;
        match llm_key_source(Some(&vendor), has) {
            LlmKeySource::VendorKey => {
                let k = read_vendor_key(&vendor)?;
                if !k.trim().is_empty() {
                    return Ok(k);
                }
            }
            LlmKeySource::VendorKeyMissing => {
                // 该厂商没配自己的 key：报缺 key，不借用全局主 key（它会带着
                // 这个厂商的 base_url 出门——可能指向第三方）
                return Err(CommandError::ApiKeyMissing);
            }
            LlmKeySource::GlobalKey => {}
        }
    }
    read_api_key()
}

/// active 厂商是否在免鉴权名单里（纯函数，单测锚点）：
/// trim 后非空才参与判定，与 active_vendor_of 的过滤同口径。
pub(crate) fn vendor_is_no_auth(vendor: Option<&str>, no_auth_vendors: &[String]) -> bool {
    vendor
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(|v| no_auth_vendors.iter().any(|x| x == v))
        .unwrap_or(false)
}

/// 解析 LLM 请求的鉴权材料（read_llm_key 的免鉴权感知包装）：
/// active 厂商在 `no_auth_vendors`（本地模型服务）→ **Ok(空串)**，含义唯一：
/// 请求侧跳过鉴权头，即使 keyring 里残留旧 key 也不发（名单判定先于任何
/// keyring I/O）。其余厂商转发 read_llm_key 原语义，空 key 在这里收敛成
/// ApiKeyMissing——本函数返回空串当且仅当「免鉴权」，调用方无需再判。
pub fn read_llm_auth(
    api_provider: Option<&str>,
    active_model_id: Option<&ActiveModelId>,
    models_by_provider: Option<&ModelsByProvider>,
    no_auth_vendors: &[String],
) -> CommandResult<String> {
    let vendor = active_vendor_of(api_provider, active_model_id, models_by_provider);
    if vendor_is_no_auth(vendor.as_deref(), no_auth_vendors) {
        return Ok(String::new());
    }
    let k = read_llm_key(api_provider, active_model_id, models_by_provider)?;
    if k.trim().is_empty() {
        return Err(CommandError::ApiKeyMissing);
    }
    Ok(k)
}

// 抑制 unused 警告：AppHandle 暂未直接用于本模块（迁移走数据目录）

#[cfg(test)]
mod vendor_key_tests {
    use super::*;
    use crate::bot::config::types::{ActiveModelId, ModelEntry, ModelsByProvider};

    fn entry(id: &str, vendor: Option<&str>) -> ModelEntry {
        ModelEntry {
            id: id.into(),
            label: id.into(),
            base_url: "https://api.example.com/v1".into(),
            model: "m".into(),
            vendor: vendor.map(str::to_string),
            enabled: true,
            context_k: None,
            temperature: None,
            top_p: None,
            max_tokens: None,
            system_prompt: None,
        }
    }

    /// 厂商条目没配自己的 key 时，**不借用全局主 key**
    ///
    /// 回归背景：厂商条目借全局主 key 时，这个 key 会带着该厂商的 base_url 出门
    /// ——那个 base_url 是用户填的，可能指向任何第三方，等于把主 key 交出去。
    #[test]
    fn vendor_entries_never_borrow_the_global_key() {
        assert_eq!(
            llm_key_source(Some("MiniMax"), true),
            LlmKeySource::VendorKey,
            "厂商有自己的 key 就用它的"
        );
        assert_eq!(
            llm_key_source(Some("MiniMax"), false),
            LlmKeySource::VendorKeyMissing,
            "厂商没配 key 就不许借用全局主 key"
        );
        assert_eq!(
            llm_key_source(None, false),
            LlmKeySource::GlobalKey,
            "无厂商的老条目没有厂商概念，仍用全局主 key"
        );
        assert_eq!(
            llm_key_source(Some("  "), false),
            LlmKeySource::GlobalKey,
            "空厂商名等同无厂商"
        );
    }

    /// 探活（连接测试）同理：厂商没配 key 就不带鉴权探
    ///
    /// 探的 base_url 是用户填的，带上主 key 就等于把它交给那个地址。
    #[test]
    fn probe_never_sends_the_global_key_to_a_vendor_endpoint() {
        assert_eq!(
            probe_auth(Some("MiniMax"), Some("vendor-key"), "global-key"),
            ProbeAuth::WithKey("vendor-key".to_string()),
            "厂商有自己的 key 就带它探"
        );
        assert_eq!(
            probe_auth(Some("MiniMax"), None, "global-key"),
            ProbeAuth::Anonymous,
            "厂商没配 key 就不带鉴权探（不借全局主 key）"
        );
        assert_eq!(
            probe_auth(Some("MiniMax"), Some("  "), "global-key"),
            ProbeAuth::Anonymous,
            "厂商 key 是空白等同于没配"
        );
        assert_eq!(
            probe_auth(None, None, "global-key"),
            ProbeAuth::WithKey("global-key".to_string()),
            "无厂商的老条目用全局主 key"
        );
    }

    /// 免鉴权名单判定（纯函数）：命中 → true；未命中/无厂商/空白厂商/空白名单
    /// → false。trim 后字面比较（名单由 sanitize 保证已 trim，这里兜尾部空白）。
    #[test]
    fn vendor_is_no_auth_membership_is_literal_and_trimmed() {
        let list = vec!["我的本地服务".to_string(), "Ollama".to_string()];
        assert!(vendor_is_no_auth(Some("我的本地服务"), &list));
        assert!(vendor_is_no_auth(Some(" 我的本地服务 "), &list));
        assert!(vendor_is_no_auth(Some("Ollama"), &list));
        assert!(
            !vendor_is_no_auth(Some("ollama"), &list),
            "字面比较不归一大小写"
        );
        assert!(!vendor_is_no_auth(Some("DeepSeek"), &list));
        assert!(!vendor_is_no_auth(Some(""), &list));
        assert!(!vendor_is_no_auth(Some("  "), &list));
        assert!(!vendor_is_no_auth(None, &list));
        assert!(
            !vendor_is_no_auth(Some("我的本地服务"), &[]),
            "空名单 = 全部要求 key"
        );
    }

    #[test]
    fn vendor_plaintext_filename_sanitizes_path_hostile_chars() {
        // 净化 + 短散列后缀：前缀可读、撞名可区分
        let mm = vendor_plaintext_filename("MiniMax");
        assert!(mm.starts_with("bot-api-key-vendor-MiniMax-"));
        assert!(mm.ends_with(".txt"));
        // 净化撞名（"a b" vs "a/b"）靠散列区分；大小写差异同样区分
        assert_ne!(
            vendor_plaintext_filename("a b"),
            vendor_plaintext_filename("a/b")
        );
        assert_ne!(
            vendor_plaintext_filename("Kimi"),
            vendor_plaintext_filename("kimi")
        );
        // 中文保留
        assert!(vendor_plaintext_filename("阿里云百炼").contains("阿里云百炼"));
    }

    #[test]
    fn active_vendor_of_resolves_active_entry_vendor() {
        let mbp = ModelsByProvider {
            openai: vec![entry("m1", Some("DeepSeek")), entry("m2", Some("Kimi"))],
            anthropic: vec![entry("m3", None)],
        };
        let active = ActiveModelId {
            openai: Some("m2".into()),
            anthropic: Some("m3".into()),
        };
        assert_eq!(
            active_vendor_of(Some("openai"), Some(&active), Some(&mbp)).as_deref(),
            Some("Kimi")
        );
        // anthropic 的 active 条目无 vendor（老配置）→ None（回落全局 key）
        assert_eq!(
            active_vendor_of(Some("anthropic"), Some(&active), Some(&mbp)),
            None
        );
        // 无 active / 无列表 → None
        assert_eq!(active_vendor_of(Some("openai"), None, Some(&mbp)), None);
        assert_eq!(active_vendor_of(Some("openai"), Some(&active), None), None);
    }

    /// keyring::Error 分类：NoEntry 走 fallback（Ok("")），
    /// 其他 11 个 Error 变体上抛（Err(KeyringError)）。锁住 NoEntry vs 真错误
    /// 的分流——防未来重构又把 NoEntry 包成错误上抛，让「未配置」看起来像故障。
    #[test]
    fn classify_get_password_no_entry_maps_to_empty_string_for_fallback() {
        let r: Result<String, keyring::Error> = Err(keyring::Error::NoEntry);
        let got = classify_get_password(r).expect("NoEntry 必须不报错");
        assert_eq!(
            got, "",
            "NoEntry → Ok(\"\") 触发调用方 !k.trim().is_empty() fallback"
        );
    }

    #[test]
    fn classify_get_password_real_errors_propagate_as_keyring_error() {
        // 锁 4 个常见「真错误」变体：都不允许静默 fallback
        for variant in [
            keyring::Error::PlatformFailure("mock platform fail".into()),
            keyring::Error::NoStorageAccess("mock locked keychain".into()),
            keyring::Error::BadDataFormat(vec![0xff], "mock decrypt fail".into()),
            keyring::Error::BadStoreFormat("mock store corrupt".into()),
        ] {
            let r: Result<String, keyring::Error> = Err(variant);
            let err =
                classify_get_password(r).expect_err("真错误必须上抛，不能 fallback 到空字符串");
            // 错误包成结构化 KeyringError code（前端 hintForCode 能匹配）
            // 而不是吞成空字符串让调用方误以为「未配置」走全局兜底泄漏
            let s = err.to_string();
            assert!(
                s.contains("读取") || s.contains("Key"),
                "KeyringError 错误信息应带上下文，得到：{s}"
            );
        }
    }

    #[test]
    fn classify_get_password_keeps_ok_intact() {
        // 正常返回（含前后空白、空字符串、非常规字符）都原样透传
        let cases = [
            "k1",
            "  key with spaces  ",
            "带有中文的 key 值",
            "", // 空字符串：调用方用 !k.trim().is_empty() 判 fallback
        ];
        for k in cases {
            let r: Result<String, keyring::Error> = Ok(k.into());
            let got = classify_get_password(r).expect("Ok 永不报错");
            assert_eq!(got, k, "Ok 透传不改写：input={k:?}");
        }
    }
}

#[cfg(test)]
mod service_migration_tests {
    use super::*;

    /// 每个槽位都要能取到自己的「旧 service 已探测过」标记，且互相独立。
    ///
    /// 槽位从 3 个加到 4 个时，标记数组没跟着扩容 → DeepSeek 槽位
    /// 下标 3 越界 panic。Windows 上凭据后端恒为 System，读该槽位
    /// 必炸，而 `bot_get_config` 无条件读它 → 启动即退。
    /// 标记改成按槽位穷尽 match 取后，新增槽位编译不过；这里再锁住
    /// 「各槽位不共用同一个标记」（共用会让一个槽位的迁移态污染另一个）。
    #[test]
    fn every_slot_has_its_own_migration_marker() {
        let slots = [
            KeySlot::Llm,
            KeySlot::Tavily,
            KeySlot::Brave,
            KeySlot::Deepseek,
        ];
        let flags: Vec<&AtomicBool> = slots.iter().map(|s| migrated_flag(*s)).collect();
        for (i, a) in flags.iter().enumerate() {
            for (j, b) in flags.iter().enumerate() {
                if i != j {
                    assert!(
                        !std::ptr::eq(*a, *b),
                        "两个槽位共用了同一个迁移标记：槽位 {i} 与槽位 {j}"
                    );
                }
            }
        }
    }
}
