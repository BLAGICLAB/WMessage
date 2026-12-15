//! 程序包：导出（打成 zip）与导入（解包 → 预览 → 落盘为草稿）。
//!
//! 设计稿：`docs/APPS-PACKAGE-SHARE-DESIGN-2026-12-09.md`。
//!
//! 三条硬约束：
//! - **白名单式条目**：包内只允许 `manifest.json` / `app.py` / `data/**`；
//!   `input/`、`output/`、运行历史、绝对路径、`..`、软链一律整包拒收。
//! - **导入只落草稿**：走 `manage::create_app_core`（自带 id / 重名 / manifest /
//!   inputSchema / 脚本校验 + 落库 draft + 版本快照同事务），不自动运行、不上架。
//! - **失败不留半份**：落盘中途失败即删库行 + 删目录（核本身不回滚文件，由调用方兜底）。
//!
//! `data/` **不走** `validate_extra_files` 的字符集与个数闸：那道闸管的是 AI 写进来的
//! 附加文件（ASCII 路径、≤10 个 / 200KB / 1MB），而用户手工放进 `data/` 的常驻数据
//! 常常是中文文件名、几十个文件——用那道闸会让「能导出、装不进」。`data/` 这里按
//! 包级限额管（单文件 / 总量 / 条目数 / 深度 / 路径安全），与解包闸同一口径。

use std::collections::{BTreeMap, HashSet};
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};

use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use tauri::AppHandle;

use crate::db;
use crate::db::apps::App;
use crate::error::{CommandError, CommandResult};

use super::manage;

/// 包格式标识与格式版本（过新的格式一律拒收，不做静默降级解析）。
pub const PACKAGE_FORMAT: &str = "wmessage-app-package";
pub const PACKAGE_FORMAT_VERSION: u32 = 1;

const MANIFEST_ENTRY: &str = "manifest.json";
const SCRIPT_ENTRY: &str = "app.py";
const DATA_DIR: &str = "data";

/// 包级限额（沿用 `bot_archive` 的解包口径）：防压缩炸弹，也防「声明尺寸撒谎」。
const PKG_MAX_ENTRY_BYTES: u64 = 64 * 1024 * 1024;
const PKG_MAX_TOTAL_BYTES: u64 = 256 * 1024 * 1024;
const PKG_MAX_ENTRIES: usize = 5000;
/// `data/` 目录树深度上限（与技能导入的递归拷贝同值）。
const DATA_MAX_DEPTH: usize = 16;

// ── 包格式 ────────────────────────────────────────────────────────────────

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ExportedBy {
    /// 导出时的应用版本（导入端只提示，不拦）
    pub app_version: String,
    /// 导出端平台（`std::env::consts::OS`）
    pub platform: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct PackagedApp {
    pub id: String,
    pub name: String,
    pub description: String,
    pub icon: String,
    pub input_schema: String,
    pub script_path: String,
    pub manual: String,
    pub timeout_secs: Option<u64>,
    /// 运行方式：batch（旧包缺省）/ session
    #[serde(default = "crate::db::apps::default_batch")]
    pub runtime: String,
    /// 导出时的程序版本号（`app_versions` 最大版本）
    pub version: i64,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct PackagedFile {
    /// 包内相对路径（`/` 分隔）
    pub path: String,
    pub bytes: u64,
    pub sha256: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct PackageDeps {
    /// 需要的 pip 包名（import 名已按环境探针清单映射）
    pub python: Vec<String>,
    /// 映射不到已知 pip 包的 import 模块名（本地模块或未登记的包），如实列出不猜
    pub unknown_imports: Vec<String>,
    /// false = 依赖扫描没跑成（本机无 Python / 沙箱开关关闭），清单仅供参考
    pub scanned: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct AppPackageManifest {
    pub format: String,
    pub format_version: u32,
    pub exported_at: i64,
    pub exported_by: ExportedBy,
    pub app: PackagedApp,
    pub includes_data: bool,
    pub files: Vec<PackagedFile>,
    pub deps: PackageDeps,
}

/// 导出结果（前端展示用；包本身已落盘）。
#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ExportReport {
    pub path: String,
    pub file_name: String,
    pub version: i64,
    pub includes_data: bool,
    pub entries: usize,
    pub total_bytes: u64,
}

// ── 通用小件 ──────────────────────────────────────────────────────────────

fn io_err(what: &str, e: impl std::fmt::Display) -> CommandError {
    CommandError::IoError(format!("{what}：{e}"))
}

fn reject(reason: impl Into<String>) -> CommandError {
    CommandError::DomainRule {
        domain: "app-package".into(),
        reason: reason.into(),
    }
}

fn sha256_hex_bytes(bytes: &[u8]) -> String {
    use sha2::Digest;
    let mut h = sha2::Sha256::new();
    h.update(bytes);
    format!("{:x}", h.finalize())
}

/// 流式算文件 sha256（`data/` 里可能是几十 MB 的表，整读进内存没必要）。
fn sha256_of_file(path: &Path) -> Result<(u64, String), CommandError> {
    use sha2::Digest;
    let mut f =
        File::open(path).map_err(|e| io_err(&format!("读取 {} 失败", path.display()), e))?;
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

/// `data/` 相对路径安全闸：单分量、无 `..`、无绝对路径、无控制字符与 Windows 保留字符。
///
/// 与 `validate_extra_files` 的 ASCII 字符集不同——这里放行中文文件名（用户手工放进
/// `data/` 的常驻数据常是中文名），但路径穿越与保留字符一律拒。
fn validate_data_rel(rel: &str) -> Result<(), CommandError> {
    if rel.is_empty() || rel.ends_with('/') {
        return Err(reject(format!("data 条目路径无效：{rel}")));
    }
    if rel.contains('\\') {
        return Err(reject(format!(
            "data 条目路径含反斜杠（包内路径须用 /）：{rel}"
        )));
    }
    let p = Path::new(rel);
    let mut comps = p.components();
    match comps.next() {
        Some(Component::Normal(s)) if s == DATA_DIR => {}
        _ => return Err(reject(format!("data 条目必须落在 data/ 之下：{rel}"))),
    }
    let mut depth = 1usize;
    for comp in comps {
        let s = match comp {
            Component::Normal(s) => s.to_string_lossy().to_string(),
            _ => return Err(reject(format!("data 条目路径含非法组件：{rel}"))),
        };
        if s.is_empty() || s == "." || s == ".." {
            return Err(reject(format!("data 条目路径含非法组件：{rel}")));
        }
        if s.chars().any(|c| {
            c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*' | '/' | '\\')
        }) {
            return Err(reject(format!("data 条目路径组件「{s}」含不允许的字符")));
        }
        depth += 1;
        if depth > DATA_MAX_DEPTH {
            return Err(reject(format!(
                "data 条目嵌套超过 {DATA_MAX_DEPTH} 层上限：{rel}"
            )));
        }
    }
    Ok(())
}

/// 收集 `data/` 下的普通文件（相对路径 + 绝对路径），按相对路径排序。
///
/// 软链跳过（跟随会把程序目录外的内容带进包），特殊文件（FIFO/socket/设备）拒绝。
fn collect_data_files(dir: &Path) -> Result<Vec<(String, PathBuf)>, CommandError> {
    let root = dir.join(DATA_DIR);
    let mut out = Vec::new();
    if !root.exists() {
        return Ok(out);
    }
    walk_data(&root, "", 0, &mut out)?;
    out.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(out)
}

fn walk_data(
    cur: &Path,
    rel_prefix: &str,
    depth: usize,
    out: &mut Vec<(String, PathBuf)>,
) -> Result<(), CommandError> {
    if depth >= DATA_MAX_DEPTH {
        return Err(reject(format!(
            "data/ 嵌套超过 {DATA_MAX_DEPTH} 层上限：{rel_prefix}"
        )));
    }
    let rd = std::fs::read_dir(cur).map_err(|e| io_err("读取 data/ 目录失败", e))?;
    for entry in rd {
        let entry = entry.map_err(|e| io_err("读取 data/ 条目失败", e))?;
        let name = entry.file_name().to_string_lossy().to_string();
        let rel = if rel_prefix.is_empty() {
            format!("{DATA_DIR}/{name}")
        } else {
            format!("{rel_prefix}/{name}")
        };
        validate_data_rel(&rel)?;
        let ty = entry
            .file_type()
            .map_err(|e| io_err("读取 data/ 条目类型失败", e))?;
        if ty.is_symlink() {
            continue; // 软链不进包
        }
        if ty.is_dir() {
            walk_data(&entry.path(), &rel, depth + 1, out)?;
        } else if ty.is_file() {
            out.push((rel, entry.path()));
        } else {
            return Err(reject(format!("data/ 含不支持的特殊文件，拒绝导出：{rel}")));
        }
    }
    Ok(())
}

// ── 导出 ──────────────────────────────────────────────────────────────────

/// 导出核：把一个程序打成 zip 落到 `out`（纯函数，不依赖 AppHandle）。
///
/// `version` 由调用方给（`app_versions` 最大版本号）；`deps` 由依赖扫描给。
pub fn export_package_core(
    app: &App,
    version: i64,
    dir: &Path,
    include_data: bool,
    deps: PackageDeps,
    exported_at: i64,
    exported_by: ExportedBy,
    out: &Path,
) -> Result<ExportReport, CommandError> {
    let script_path = dir.join(SCRIPT_ENTRY);
    let script = std::fs::read_to_string(&script_path).map_err(|_| {
        reject(format!(
            "程序「{}」的 app.py 读不到（目录 {}），无法导出",
            app.id,
            dir.display()
        ))
    })?;
    if script.trim().is_empty() {
        return Err(reject(format!(
            "程序「{}」的 app.py 为空，无法导出",
            app.id
        )));
    }

    let mut files: Vec<PackagedFile> = Vec::new();
    files.push(PackagedFile {
        path: SCRIPT_ENTRY.to_string(),
        bytes: script.len() as u64,
        sha256: sha256_hex_bytes(script.as_bytes()),
    });

    let data_files = if include_data {
        collect_data_files(dir)?
    } else {
        Vec::new()
    };
    let mut data_meta: Vec<(String, PathBuf, u64, String)> = Vec::new();
    for (rel, abs) in &data_files {
        let (bytes, sha) = sha256_of_file(abs)?;
        if bytes > PKG_MAX_ENTRY_BYTES {
            return Err(reject(format!(
                "data/{rel} 单文件 {bytes} 字节超过包级上限 {PKG_MAX_ENTRY_BYTES}"
            )));
        }
        data_meta.push((rel.clone(), abs.clone(), bytes, sha));
    }
    for (rel, _, bytes, sha) in &data_meta {
        files.push(PackagedFile {
            path: rel.clone(),
            bytes: *bytes,
            sha256: sha.clone(),
        });
    }

    let manifest = AppPackageManifest {
        format: PACKAGE_FORMAT.to_string(),
        format_version: PACKAGE_FORMAT_VERSION,
        exported_at,
        exported_by,
        app: PackagedApp {
            id: app.id.clone(),
            name: app.name.clone(),
            description: app.description.clone(),
            icon: app.icon.clone(),
            input_schema: app.input_schema.clone(),
            script_path: SCRIPT_ENTRY.to_string(),
            manual: app.manual.clone(),
            timeout_secs: app.timeout_secs,
            runtime: app.runtime.clone(),
            version,
        },
        includes_data: include_data,
        files,
        deps,
    };
    let manifest_bytes =
        serde_json::to_vec_pretty(&manifest).map_err(|e| io_err("生成包清单失败", e))?;

    let parent = out
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .ok_or_else(|| reject("导出路径无效（没有父目录）"))?;
    std::fs::create_dir_all(parent).map_err(|e| io_err("创建导出目录失败", e))?;
    let tmp = out.with_file_name(format!(
        "{}.tmp-{}",
        out.file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "app-package.zip".into()),
        uuid::Uuid::new_v4()
    ));

    let written = write_package_zip(&tmp, &manifest_bytes, &script, &data_meta);
    let (entries, total_bytes) = match written {
        Ok(v) => v,
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            return Err(e);
        }
    };
    if let Err(e) = std::fs::rename(&tmp, out) {
        let _ = std::fs::remove_file(&tmp);
        return Err(io_err("导出包落盘失败", e));
    }

    Ok(ExportReport {
        path: out.to_string_lossy().to_string(),
        file_name: out
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default(),
        version,
        includes_data: include_data,
        entries,
        total_bytes,
    })
}

/// 写 zip：先清单后脚本再 data（临时文件，成功后由调用方 rename 成目标名）。
fn write_package_zip(
    tmp: &Path,
    manifest_bytes: &[u8],
    script: &str,
    data_meta: &[(String, PathBuf, u64, String)],
) -> Result<(usize, u64), CommandError> {
    let file = File::create(tmp).map_err(|e| io_err("创建导出临时文件失败", e))?;
    let mut zw = zip::ZipWriter::new(file);
    let opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .last_modified_time(zip::DateTime::default_for_write());

    let mut total = 0u64;
    let mut entries = 0usize;

    zw.start_file(MANIFEST_ENTRY, opts)
        .map_err(|e| io_err("写入包清单失败", e))?;
    zw.write_all(manifest_bytes)
        .map_err(|e| io_err("写入包清单失败", e))?;
    total += manifest_bytes.len() as u64;
    entries += 1;

    zw.start_file(SCRIPT_ENTRY, opts)
        .map_err(|e| io_err("写入 app.py 失败", e))?;
    zw.write_all(script.as_bytes())
        .map_err(|e| io_err("写入 app.py 失败", e))?;
    total += script.len() as u64;
    entries += 1;

    for (rel, abs, _, _) in data_meta {
        let mut f = File::open(abs).map_err(|e| io_err(&format!("读取 {rel} 失败"), e))?;
        zw.start_file(rel.as_str(), opts)
            .map_err(|e| io_err(&format!("写入 {rel} 失败"), e))?;
        let copied =
            std::io::copy(&mut f, &mut zw).map_err(|e| io_err(&format!("写入 {rel} 失败"), e))?;
        total += copied;
        entries += 1;
        if total > PKG_MAX_TOTAL_BYTES {
            let _ = zw.finish();
            return Err(reject(format!(
                "导出包总量超过包级上限 {PKG_MAX_TOTAL_BYTES} 字节"
            )));
        }
    }

    zw.finish().map_err(|e| io_err("收尾导出包失败", e))?;
    Ok((entries, total))
}

// ── 载入（解包 + 校验）────────────────────────────────────────────────────

/// 已解到工作目录、且通过全部校验的包。
#[derive(Debug)]
pub struct LoadedPackage {
    pub manifest: AppPackageManifest,
    pub script: String,
    /// `data/` 条目：包内相对路径 + 工作目录里的绝对路径 + 字节数 + sha256
    pub data_files: Vec<(String, PathBuf, u64, String)>,
    pub total_bytes: u64,
}

/// 载入包：解到 `work_dir` 并做白名单 / 限额 / sha256 / 格式版本校验。
///
/// 任何一条不过都整包拒收——不留「导了一半」的包，也不做静默跳过。
pub fn load_package(pkg: &Path, work_dir: &Path) -> Result<LoadedPackage, CommandError> {
    let file = File::open(pkg).map_err(|e| io_err("打开程序包失败", e))?;
    let mut archive =
        zip::ZipArchive::new(file).map_err(|e| reject(format!("不是可读的 zip 包：{e}")))?;
    std::fs::create_dir_all(work_dir).map_err(|e| io_err("创建解包目录失败", e))?;

    let mut manifest_bytes: Option<Vec<u8>> = None;
    let mut script: Option<String> = None;
    let mut data_files: Vec<(String, PathBuf, u64, String)> = Vec::new();
    let mut actual: BTreeMap<String, (u64, String)> = BTreeMap::new();
    let mut total = 0u64;
    let mut seen_entries = 0usize;

    for i in 0..archive.len() {
        seen_entries += 1;
        if seen_entries > PKG_MAX_ENTRIES {
            return Err(reject(format!(
                "包内条目超过 {PKG_MAX_ENTRIES} 上限，疑似压缩炸弹"
            )));
        }
        let mut entry = archive
            .by_index(i)
            .map_err(|e| reject(format!("包内第 {i} 个条目读取失败：{e}")))?;
        let name = entry.name().to_string();
        if name.contains('\\') {
            return Err(reject(format!("包内条目路径含反斜杠（须用 /）：{name}")));
        }
        if entry.is_dir() {
            // 目录条目本身不带内容：只允许 data/ 之下的目录，其余（input/ 等）即拒
            let trimmed = name.trim_end_matches('/');
            if trimmed != DATA_DIR && !trimmed.starts_with(&format!("{DATA_DIR}/")) {
                return Err(reject(format!("包内含不允许的目录条目：{name}")));
            }
            continue;
        }
        if let Some(mode) = entry.unix_mode() {
            if mode & 0o170000 == 0o120000 {
                return Err(reject(format!("包内含符号链接条目，拒绝导入：{name}")));
            }
        }
        let declared = entry.size();
        if declared > PKG_MAX_ENTRY_BYTES {
            return Err(reject(format!(
                "包内条目 {name} 超过单文件上限 {PKG_MAX_ENTRY_BYTES} 字节"
            )));
        }

        let is_manifest = name == MANIFEST_ENTRY;
        let is_script = name == SCRIPT_ENTRY;
        if !is_manifest && !is_script && !name.starts_with(&format!("{DATA_DIR}/")) {
            return Err(reject(format!(
                "包内含不允许的条目：{name}（只允许 {MANIFEST_ENTRY} / {SCRIPT_ENTRY} / {DATA_DIR}/**）"
            )));
        }
        if is_manifest && manifest_bytes.is_some() {
            return Err(reject("包内出现重复的 manifest.json"));
        }
        if is_script && script.is_some() {
            return Err(reject("包内出现重复的 app.py"));
        }
        if !is_manifest && !is_script {
            validate_data_rel(&name)?;
            if actual.contains_key(&name) {
                return Err(reject(format!("包内出现重复条目：{name}")));
            }
        }

        // 声明尺寸不可信：按上限 +1 读，真超了就是超
        let mut buf = Vec::new();
        entry
            .by_ref()
            .take(PKG_MAX_ENTRY_BYTES + 1)
            .read_to_end(&mut buf)
            .map_err(|e| io_err(&format!("读取包内条目 {name} 失败"), e))?;
        if buf.len() as u64 > PKG_MAX_ENTRY_BYTES {
            return Err(reject(format!(
                "包内条目 {name} 实际大小超过单文件上限 {PKG_MAX_ENTRY_BYTES} 字节"
            )));
        }
        total += buf.len() as u64;
        if total > PKG_MAX_TOTAL_BYTES {
            return Err(reject(format!(
                "包内总量超过上限 {PKG_MAX_TOTAL_BYTES} 字节，疑似压缩炸弹"
            )));
        }
        let sha = sha256_hex_bytes(&buf);
        actual.insert(name.clone(), (buf.len() as u64, sha.clone()));

        if is_manifest {
            manifest_bytes = Some(buf);
        } else if is_script {
            script =
                Some(String::from_utf8(buf).map_err(|_| reject("包内 app.py 不是 UTF-8 文本"))?);
        } else {
            let target = work_dir.join(&name);
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent).map_err(|e| io_err("创建解包目录失败", e))?;
            }
            std::fs::write(&target, &buf).map_err(|e| io_err(&format!("解包 {name} 失败"), e))?;
            data_files.push((name.clone(), target, buf.len() as u64, sha));
        }
    }

    let manifest_bytes =
        manifest_bytes.ok_or_else(|| reject(format!("包内缺少 {MANIFEST_ENTRY}")))?;
    let script = script.ok_or_else(|| reject(format!("包内缺少 {SCRIPT_ENTRY}")))?;
    let manifest: AppPackageManifest = serde_json::from_slice(&manifest_bytes)
        .map_err(|e| reject(format!("包清单解析失败：{e}")))?;
    if manifest.format != PACKAGE_FORMAT {
        return Err(reject(format!(
            "不是 wmessage 程序包（format={}）",
            manifest.format
        )));
    }
    if manifest.format_version > PACKAGE_FORMAT_VERSION {
        return Err(reject(format!(
            "程序包格式版本过新（v{}，本机支持 ≤v{PACKAGE_FORMAT_VERSION}），请先升级应用",
            manifest.format_version
        )));
    }

    // 清单声明的文件集必须与包内实际条目一一对应（manifest.json 自身除外）
    let declared: HashSet<&str> = manifest.files.iter().map(|f| f.path.as_str()).collect();
    for f in &manifest.files {
        match actual.get(&f.path) {
            None => return Err(reject(format!("清单声明的文件在包内不存在：{}", f.path))),
            Some((bytes, sha)) => {
                if *bytes != f.bytes || *sha != f.sha256 {
                    return Err(reject(format!(
                        "文件校验不符（可能被改包或传输损坏）：{}",
                        f.path
                    )));
                }
            }
        }
    }
    for path in actual.keys() {
        if path == MANIFEST_ENTRY {
            continue;
        }
        if !declared.contains(path.as_str()) {
            return Err(reject(format!("包内有条目未在清单中声明：{path}")));
        }
    }

    // manifest 字段先过一遍既有校验核（与创建同口径），预览阶段就能报出来
    manage::validate_app_id(&manifest.app.id)?;
    manage::validate_manifest_meta(
        &manifest.app.name,
        &manifest.app.description,
        &manifest.app.icon,
        &manifest.app.manual,
    )?;
    manage::validate_input_schema(&manifest.app.input_schema).map_err(|reason| {
        CommandError::InvalidArgument {
            field: "inputSchema".into(),
            value: String::new(),
            reason,
        }
    })?;
    manage::validate_runtime(&manifest.app.runtime)?;

    Ok(LoadedPackage {
        manifest,
        script,
        data_files,
        total_bytes: total,
    })
}

// ── 预览 ──────────────────────────────────────────────────────────────────

/// 预览所需的本机事实（由命令层查库 / 探环境后填入）。
pub struct PreviewEnv {
    /// 本机是否已有同 id 程序
    pub id_exists: bool,
    /// 同 id 冲突时建议的替代 id（`<id>-2` 起）
    pub suggested_id: Option<String>,
    /// 对包内脚本**在本机重新扫一遍**得到的依赖（比清单里的更准：清单是导出机的结论）
    pub deps: PackageDeps,
    /// 本机缺失的 pip 包
    pub missing_deps: Vec<String>,
    /// 缺包时的一条安装命令
    pub install_hint: Option<String>,
    /// 本机是否检测到 Python
    pub python_available: bool,
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct PackagePreview {
    pub manifest: AppPackageManifest,
    /// 脚本全文（预览必须让用户看见要跑的是什么）
    pub script: String,
    pub data_files: Vec<PackagedFile>,
    pub total_bytes: u64,
    pub id_conflict: bool,
    pub suggested_id: Option<String>,
    pub deps: PackageDeps,
    pub missing_deps: Vec<String>,
    pub install_hint: Option<String>,
    pub python_available: bool,
    /// 导出端平台与本机不同（只提示，不拦）
    pub platform_mismatch: bool,
}

pub fn build_preview(loaded: &LoadedPackage, env: PreviewEnv) -> PackagePreview {
    let data_files = loaded
        .data_files
        .iter()
        .map(|(path, _, bytes, sha256)| PackagedFile {
            path: path.clone(),
            bytes: *bytes,
            sha256: sha256.clone(),
        })
        .collect();
    PackagePreview {
        manifest: loaded.manifest.clone(),
        script: loaded.script.clone(),
        data_files,
        total_bytes: loaded.total_bytes,
        id_conflict: env.id_exists,
        suggested_id: env.suggested_id,
        deps: env.deps,
        missing_deps: env.missing_deps,
        install_hint: env.install_hint,
        python_available: env.python_available,
        platform_mismatch: loaded.manifest.exported_by.platform != std::env::consts::OS,
    }
}

/// 同 id 冲突时的替代 id：`<id>-2`、`<id>-3`… 直到本机没有（上限 50，防死循环）。
pub fn suggest_free_id(base: &str, exists: &dyn Fn(&str) -> bool) -> Option<String> {
    (2..=50)
        .map(|n| format!("{base}-{n}"))
        .find(|cand| !exists(cand))
}

// ── 导入落盘 ──────────────────────────────────────────────────────────────

/// 导入核：把已载入的包落成一个**草稿**程序（库行 + 版本快照 + `data/` 文件）。
///
/// `id_override` 用于「改名导入」（同 id 已存在时）。任何一步失败都回滚：
/// 删三张表的行 + 删目录，不留半份。
pub fn import_package_core(
    dir: &Path,
    conn: &Connection,
    loaded: &LoadedPackage,
    id_override: Option<&str>,
    now_ms: i64,
) -> Result<App, CommandError> {
    let id = id_override.unwrap_or(&loaded.manifest.app.id);
    manage::validate_app_id(id)?;
    // 两条前置闸必须在任何写动作之前过：同 id 已有程序（默认拒绝，不改写对方的东西）、
    // 目录已被占（无库行的孤儿目录里可能有用户自己的文件，导入不该覆盖它）。
    if db::apps::get_app(conn, id)
        .map_err(CommandError::DbError)?
        .is_some()
    {
        return Err(CommandError::DomainRule {
            domain: "apps".into(),
            reason: format!("程序「{id}」已存在：请改名导入，或先在程序页删除"),
        });
    }
    if dir.exists() {
        return Err(reject(format!(
            "目录 {} 已存在但没有对应程序记录，请先清理该目录或改名导入",
            dir.display()
        )));
    }

    let m = &loaded.manifest.app;
    let created = manage::create_app_core_with_runtime(
        dir,
        conn,
        id,
        &m.name,
        &m.description,
        &m.icon,
        &m.input_schema,
        &loaded.script,
        &[],
        &m.manual,
        m.timeout_secs,
        &m.runtime,
        now_ms,
    );
    let app = match created {
        Ok(app) => app,
        Err(e) => {
            // 库行没落（create_app_core 的库写是单事务），只需清掉刚建的目录
            remove_dir_quietly(dir);
            return Err(e);
        }
    };

    // data/ 逐条落盘：目标位置被符号链接占位一律拒（防把内容写到程序目录之外）
    for (rel, abs, _, _) in &loaded.data_files {
        let target = dir.join(rel);
        if let Some(parent) = target.parent() {
            if let Err(e) = std::fs::create_dir_all(parent) {
                rollback_import(dir, conn, id);
                return Err(io_err("创建 data/ 子目录失败", e));
            }
        }
        if let Err(e) = manage::reject_symlink_target(&target) {
            rollback_import(dir, conn, id);
            return Err(e);
        }
        if let Err(e) = std::fs::copy(abs, &target) {
            rollback_import(dir, conn, id);
            return Err(io_err(&format!("写入 {rel} 失败"), e));
        }
    }

    Ok(app)
}

/// 导入回滚：库行三表同删 + 目录整体删掉（目录不存在不算失败）。
///
/// 只在「本次导入已经落了库行」之后调用——前置闸保证此刻目录里只有本次导入的内容。
fn rollback_import(dir: &Path, conn: &Connection, id: &str) {
    if let Err(e) = db::apps::delete_app_rows(conn, id) {
        log::warn!("程序包导入回滚：删除库行失败（{id}）：{e}");
    }
    remove_dir_quietly(dir);
}

fn remove_dir_quietly(dir: &Path) {
    if let Err(e) = std::fs::remove_dir_all(dir) {
        if e.kind() != std::io::ErrorKind::NotFound {
            log::warn!("程序包导入清理目录失败（{}）：{e}", dir.display());
        }
    }
}

// ── 依赖扫描 ──────────────────────────────────────────────────────────────

/// 扫脚本的顶层 import：走既有 Python 沙箱 + 标准库 `ast`（零新增依赖）。
///
/// 跑不成（本机无 Python / 沙箱开关关闭 / 语法错误）时返回 `scanned: false`，
/// 由调用方如实告诉用户「依赖没扫出来」，不猜。
pub async fn scan_script_imports(app: &AppHandle, script: &str) -> PackageDeps {
    let code = build_import_scan_code(script);
    let out = crate::py::document::py_exec_sync_async(app.clone(), code, Some(30), None).await;
    let Ok(run) = out else {
        return PackageDeps::default();
    };
    if run.exit_code != Some(0) {
        return PackageDeps::default();
    }
    let modules: Vec<String> = match serde_json::from_str(run.stdout.trim()) {
        Ok(v) => v,
        Err(_) => return PackageDeps::default(),
    };
    classify_imports(&modules)
}

/// import 模块名 → 依赖清单（纯函数，单测直打）。
pub fn classify_imports(modules: &[String]) -> PackageDeps {
    let mut python: Vec<String> = Vec::new();
    let mut unknown: Vec<String> = Vec::new();
    for m in modules {
        match crate::env_probe::pip_name_for_import(m) {
            Some(pip) => {
                if !python.iter().any(|p| p == pip) {
                    python.push(pip.to_string());
                }
            }
            None => {
                if !unknown.iter().any(|u| u == m) {
                    unknown.push(m.clone());
                }
            }
        }
    }
    python.sort();
    unknown.sort();
    PackageDeps {
        python,
        unknown_imports: unknown,
        scanned: true,
    }
}

/// 沙箱代码：脚本源码内联进来（沙箱 stdin 是 null，没有别的通道），用 `ast` 取顶层模块名，
/// 剔除标准库（`sys.stdlib_module_names`，3.10+；老版本退化为不过滤，由映射表兜底）。
fn build_import_scan_code(script: &str) -> String {
    format!(
        "import ast, json, sys\nSRC = {}\nmods = set()\n\
         for node in ast.walk(ast.parse(SRC)):\n\
         \x20   if isinstance(node, ast.Import):\n\
         \x20       for a in node.names:\n\
         \x20           mods.add(a.name.split('.')[0])\n\
         \x20   elif isinstance(node, ast.ImportFrom) and node.level == 0 and node.module:\n\
         \x20       mods.add(node.module.split('.')[0])\n\
         std = getattr(sys, 'stdlib_module_names', set())\n\
         print(json.dumps(sorted(m for m in mods if m not in std and m != '__future__')))\n",
        crate::py::ast::py_str_literal(script)
    )
}

/// 本机缺哪些依赖（对照环境探针）+ 一条安装命令。
pub fn missing_deps_on_this_machine(deps: &PackageDeps) -> (Vec<String>, Option<String>, bool) {
    let env = crate::env_probe::env_check_blocking();
    let python_available = env.python.available;
    let mut missing = Vec::new();
    for pip in &deps.python {
        let found = env.python.packages.iter().find(|p| &p.name == pip);
        match found {
            Some(p) if !p.available => missing.push(pip.clone()),
            Some(_) => {}
            // 探针清单里没有它（清单只收 18 个常用包）：不能断言「装了」，如实算未知
            None => {}
        }
    }
    let hint = crate::env_probe::pip_install_command(&missing);
    (missing, hint, python_available)
}

// ── 命令层 ────────────────────────────────────────────────────────────────

/// 工作目录守卫：无论成功失败都清掉解包目录。
struct WorkDir(PathBuf);

impl WorkDir {
    fn new() -> Result<Self, CommandError> {
        let dir = std::env::temp_dir().join(format!("wmessage-app-pkg-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).map_err(|e| io_err("创建解包目录失败", e))?;
        Ok(WorkDir(dir))
    }
    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for WorkDir {
    fn drop(&mut self) {
        if let Err(e) = std::fs::remove_dir_all(&self.0) {
            if e.kind() != std::io::ErrorKind::NotFound {
                log::warn!("清理程序包工作目录失败（{}）：{e}", self.0.display());
            }
        }
    }
}

fn load_app_row(app: &AppHandle, id: &str) -> Result<App, CommandError> {
    let conn = db::open_db(app).map_err(CommandError::DbError)?;
    db::apps::get_app(&conn, id)
        .map_err(CommandError::DbError)?
        .ok_or_else(|| CommandError::TaskNotFound(id.to_string()))
}

/// 程序当前版本号（`app_versions` 最大版本；无快照时按 1 计）。
fn current_version(conn: &Connection, id: &str) -> Result<i64, CommandError> {
    let next = db::apps::next_app_version(conn, id).map_err(CommandError::DbError)?;
    Ok((next - 1).max(1))
}
/// 导出程序为 zip 包（程序页「导出」）。
#[tauri::command]
pub async fn apps_export_package(
    app: AppHandle,
    id: String,
    include_data: bool,
    target_path: String,
) -> CommandResult<ExportReport> {
    let target = PathBuf::from(&target_path);
    if target.as_os_str().is_empty() {
        return Err(CommandError::InvalidArgument {
            field: "targetPath".into(),
            value: target_path,
            reason: "导出路径为空".into(),
        });
    }
    let app_row = load_app_row(&app, &id)?;
    let version = {
        let conn = db::open_db(&app).map_err(CommandError::DbError)?;
        current_version(&conn, &id)?
    };
    let dir = super::app_dir(&app, &id);
    let script = std::fs::read_to_string(dir.join(SCRIPT_ENTRY)).unwrap_or_default();
    let deps = if script.trim().is_empty() {
        PackageDeps::default()
    } else {
        scan_script_imports(&app, &script).await
    };
    let exported_by = ExportedBy {
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        platform: std::env::consts::OS.to_string(),
    };
    let now = db::now_ms();
    let app2 = app.clone();
    let id_for_log = id.clone();
    let report = tauri::async_runtime::spawn_blocking(move || {
        export_package_core(
            &app_row,
            version,
            &dir,
            include_data,
            deps,
            now,
            exported_by,
            &target,
        )
    })
    .await
    .map_err(|e| CommandError::Internal(format!("导出线程 join 失败：{e}")))?;
    let report = match report {
        Ok(r) => r,
        Err(e) => {
            crate::audit_event!(
                &app2,
                crate::audit::AuditLevel::Warn,
                "apps.package_export_failed",
                "app" => id_for_log,
                "reason" => crate::bot::truncate_for_log(&e.to_string(), 200),
            );
            return Err(e);
        }
    };
    crate::audit_event!(
        &app2,
        crate::audit::AuditLevel::Info,
        "apps.package_exported",
        "app" => id_for_log,
        "version" => report.version.to_string(),
        "includesData" => report.includes_data.to_string(),
        "entries" => report.entries.to_string(),
        "bytes" => report.total_bytes.to_string(),
    );
    Ok(report)
}

/// 预览程序包（导入第一段：不落任何盘）。
#[tauri::command]
pub async fn apps_inspect_package(app: AppHandle, path: String) -> CommandResult<PackagePreview> {
    let pkg = PathBuf::from(&path);
    let work = WorkDir::new()?;
    let work_dir = work.path().to_path_buf();
    let pkg_for_load = pkg.clone();
    let loaded =
        tauri::async_runtime::spawn_blocking(move || load_package(&pkg_for_load, &work_dir))
            .await
            .map_err(|e| CommandError::Internal(format!("解包线程 join 失败：{e}")))?;
    let loaded = match loaded {
        Ok(l) => l,
        Err(e) => {
            crate::audit_event!(
                &app,
                crate::audit::AuditLevel::Warn,
                "apps.package_rejected",
                "stage" => "inspect",
                "reason" => crate::bot::truncate_for_log(&e.to_string(), 200),
            );
            return Err(e);
        }
    };

    let id = loaded.manifest.app.id.clone();
    let (id_exists, suggested_id) = {
        let conn = db::open_db(&app).map_err(CommandError::DbError)?;
        let exists = db::apps::get_app(&conn, &id)
            .map_err(CommandError::DbError)?
            .is_some();
        let suggested = if exists {
            suggest_free_id(&id, &|cand| {
                db::apps::get_app(&conn, cand)
                    .map(|o| o.is_some())
                    .unwrap_or(true)
            })
        } else {
            None
        };
        (exists, suggested)
    };

    let deps = scan_script_imports(&app, &loaded.script).await;
    let (missing_deps, install_hint, python_available) = if deps.scanned {
        missing_deps_on_this_machine(&deps)
    } else {
        (Vec::new(), None, false)
    };
    let env = PreviewEnv {
        id_exists,
        suggested_id,
        deps,
        missing_deps,
        install_hint,
        python_available,
    };
    Ok(build_preview(&loaded, env))
}

/// 导入程序包（导入第二段：落盘为**草稿**，不上架、不自动运行）。
#[tauri::command]
pub async fn apps_import_package(
    app: AppHandle,
    path: String,
    id_override: Option<String>,
) -> CommandResult<App> {
    let pkg = PathBuf::from(&path);
    let work = WorkDir::new()?;
    let work_dir = work.path().to_path_buf();
    let pkg_for_load = pkg.clone();
    let loaded =
        tauri::async_runtime::spawn_blocking(move || load_package(&pkg_for_load, &work_dir))
            .await
            .map_err(|e| CommandError::Internal(format!("解包线程 join 失败：{e}")))?;
    let loaded = match loaded {
        Ok(l) => l,
        Err(e) => {
            crate::audit_event!(
                &app,
                crate::audit::AuditLevel::Warn,
                "apps.package_rejected",
                "stage" => "import",
                "reason" => crate::bot::truncate_for_log(&e.to_string(), 200),
            );
            return Err(e);
        }
    };

    let id = id_override
        .clone()
        .unwrap_or_else(|| loaded.manifest.app.id.clone());
    let dir = super::app_dir(&app, &id);
    let now = db::now_ms();
    let data_file_count = loaded.data_files.len();
    let app2 = app.clone();
    let id_for_log = id.clone();
    let imported = tauri::async_runtime::spawn_blocking(move || {
        // 与其他程序写口同闸：导入与 AI 改程序并发时串行化
        let _g = db::lock_db_write();
        let conn = db::open_db(&app2).map_err(CommandError::DbError)?;
        import_package_core(&dir, &conn, &loaded, id_override.as_deref(), now)
    })
    .await
    .map_err(|e| CommandError::Internal(format!("导入线程 join 失败：{e}")))?;
    let imported = match imported {
        Ok(a) => a,
        Err(e) => {
            crate::audit_event!(
                &app,
                crate::audit::AuditLevel::Warn,
                "apps.package_rejected",
                "stage" => "import",
                "app" => id_for_log,
                "reason" => crate::bot::truncate_for_log(&e.to_string(), 200),
            );
            return Err(e);
        }
    };
    crate::audit_event!(
        &app,
        crate::audit::AuditLevel::Info,
        "apps.package_imported",
        "app" => imported.id.clone(),
        "dataFiles" => data_file_count.to_string(),
        "status" => imported.status.clone(),
    );
    Ok(imported)
}

#[cfg(test)]
mod tests;
