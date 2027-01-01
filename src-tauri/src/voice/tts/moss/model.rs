//! 自然音色模型文件：清单、按需下载、进度广播与哈希校验。
//!
//! 模型不进仓库与安装包，落在 `{voice_models}/` 下两个官方目录
//! （`MOSS-TTS-Nano-100M-ONNX` 与 `MOSS-Audio-Tokenizer-Nano-ONNX`，目录名保持
//! 官方布局，外部数据文件按相对路径由 ONNX Runtime 解析）：
//! - 完整推理只需 8 个文件：清单 + 三份 TTS 图 + 两份全局/局部权重 + 一份
//!   音频解码图 + 一份解码权重，合计约 717MB；
//! - 下载先写 `.part`，大小与 sha256 都通过后才改成正式文件；每个文件按序尝试
//!   ModelScope 与 hf-mirror（清单只在 hf-mirror 是当前版本，先试它）；
//! - 就绪校验按「路径 + 大小 + 修改时间」缓存，避免每次读设置都重哈希 700MB；
//! - 进度以 `tts-natural-progress` 事件广播（每跨 1MiB 一条）。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, SystemTime};

use serde::Serialize;
use sha2::Digest;
use tauri::{AppHandle, Emitter};

/// 单份模型文件与下载源（先列 ModelScope 再回退 hf-mirror；清单只在 hf-mirror）
struct ModelFile {
    dir: &'static str,
    file: &'static str,
    hf_only: bool,
    bytes: u64,
    sha256: &'static str,
}

impl ModelFile {
    fn rel(&self) -> String {
        format!("{}/{}", self.dir, self.file)
    }

    fn path(&self, root: &Path) -> PathBuf {
        root.join(self.dir).join(self.file)
    }

    fn urls(&self) -> Vec<String> {
        let hf = format!(
            "https://hf-mirror.com/OpenMOSS-Team/{}/resolve/main/{}",
            self.dir, self.file
        );
        if self.hf_only {
            return vec![hf];
        }
        vec![
            format!(
                "https://modelscope.cn/api/v1/models/openmoss/{}/repo?Revision=master&FilePath={}",
                self.dir, self.file
            ),
            hf,
        ]
    }
}

pub(super) const TTS_DIR: &str = "MOSS-TTS-Nano-100M-ONNX";
pub(super) const CODEC_DIR: &str = "MOSS-Audio-Tokenizer-Nano-ONNX";
pub(super) const MANIFEST_FILE: &str = "browser_poc_manifest.json";
pub(super) const PREFILL_FILE: &str = "moss_tts_prefill.onnx";
pub(super) const DECODE_STEP_FILE: &str = "moss_tts_decode_step.onnx";
pub(super) const FIXED_FRAME_FILE: &str = "moss_tts_local_fixed_sampled_frame.onnx";
pub(super) const GLOBAL_SHARED_FILE: &str = "moss_tts_global_shared.data";
pub(super) const LOCAL_SHARED_FILE: &str = "moss_tts_local_shared.data";
pub(super) const CODEC_DECODE_FULL_FILE: &str = "moss_audio_tokenizer_decode_full.onnx";
pub(super) const CODEC_DECODE_SHARED_FILE: &str = "moss_audio_tokenizer_decode_shared.data";

const MOSS_MANIFEST: ModelFile = ModelFile {
    dir: TTS_DIR,
    file: MANIFEST_FILE,
    hf_only: true,
    bytes: 503_354,
    sha256: "097d80e993dc29f0bae427590b4f77084a161cb578b50d82c29f455d5faa9eee",
};

const MOSS_PREFILL: ModelFile = ModelFile {
    dir: TTS_DIR,
    file: PREFILL_FILE,
    hf_only: false,
    bytes: 283_305,
    sha256: "d56126dcd0574c2f15d98fc6b35eda68d0386b5bd9c5e38e28548d6f2ea8f3db",
};

const MOSS_DECODE_STEP: ModelFile = ModelFile {
    dir: TTS_DIR,
    file: DECODE_STEP_FILE,
    hf_only: false,
    bytes: 291_483,
    sha256: "698cbc2fc1c2feca16e5895614ed52bbb32ded10f236c076f477b2e69abf32d8",
};

const MOSS_FIXED_FRAME: ModelFile = ModelFile {
    dir: TTS_DIR,
    file: FIXED_FRAME_FILE,
    hf_only: false,
    bytes: 471_262,
    sha256: "40cdb00efc171c450cf91468e01429caa41b0252222cd308e978f58fe354afa8",
};

const MOSS_GLOBAL_SHARED: ModelFile = ModelFile {
    dir: TTS_DIR,
    file: GLOBAL_SHARED_FILE,
    hf_only: false,
    bytes: 440_813_568,
    sha256: "bce8312c3df6a44545302cae229b61054fe0672e0b252ba59cba47adeed831dc",
};

const MOSS_LOCAL_SHARED: ModelFile = ModelFile {
    dir: TTS_DIR,
    file: LOCAL_SHARED_FILE,
    hf_only: false,
    bytes: 229_678_080,
    sha256: "bae7782032c0fb12490ab42afe009f87ae6c75a0f0596fc7b5c08e4d5ee93916",
};

const CODEC_DECODE_FULL: ModelFile = ModelFile {
    dir: CODEC_DIR,
    file: CODEC_DECODE_FULL_FILE,
    hf_only: false,
    bytes: 681_902,
    sha256: "0fbbafe3fd4afa2a019af5c5ced204af6e2d1db044fa40f021525d2aee95b4ac",
};

const CODEC_DECODE_SHARED: ModelFile = ModelFile {
    dir: CODEC_DIR,
    file: CODEC_DECODE_SHARED_FILE,
    hf_only: false,
    bytes: 44_198_912,
    sha256: "e69d52e0f4e84ca27850557ee54face46632d3a5a16c89bd246c7c408466dcad",
};

const MODEL_FILES: [ModelFile; 8] = [
    MOSS_MANIFEST,
    MOSS_PREFILL,
    MOSS_DECODE_STEP,
    MOSS_FIXED_FRAME,
    MOSS_GLOBAL_SHARED,
    MOSS_LOCAL_SHARED,
    CODEC_DECODE_FULL,
    CODEC_DECODE_SHARED,
];

/// 模型总大小（字节）
fn total_bytes() -> u64 {
    MODEL_FILES.iter().map(|spec| spec.bytes).sum()
}

/// 自然音色模型状态（设置页展示与路由判定）
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct NaturalModelStatus {
    pub(crate) ready: bool,
    pub(crate) downloading: bool,
    pub(crate) total_bytes: u64,
    pub(crate) received_bytes: u64,
    pub(crate) current_file: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) degraded_reason: Option<String>,
}

/// 模型操作失败：下载冲突（忙）或实际失败
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum ModelError {
    Busy(String),
    Failed(String),
}

#[derive(Clone, Default)]
struct ProgressSnapshot {
    file: String,
    overall_got: u64,
    overall_total: u64,
}

struct OpState {
    downloading: bool,
    removing: bool,
    progress: Option<ProgressSnapshot>,
}

static STATE: Mutex<OpState> = Mutex::new(OpState {
    downloading: false,
    removing: false,
    progress: None,
});

/// 操作中的 RAII 守卫：Drop 时释放标记（提前返回/panic 不会留下「永远在下载中」）
pub(super) struct OpGuard {
    kind: OpKind,
}

enum OpKind {
    Download,
    Remove,
}

impl Drop for OpGuard {
    fn drop(&mut self) {
        let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
        match self.kind {
            OpKind::Download => {
                state.downloading = false;
                state.progress = None;
            }
            OpKind::Remove => {
                state.removing = false;
            }
        }
    }
}

fn begin_op(kind: OpKind) -> Result<OpGuard, ModelError> {
    let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
    if state.downloading || state.removing {
        return Err(ModelError::Busy(
            "自然音色模型正在下载或删除中，请稍候".into(),
        ));
    }
    match kind {
        OpKind::Download => {
            state.downloading = true;
            state.progress = Some(ProgressSnapshot {
                overall_total: total_bytes(),
                ..ProgressSnapshot::default()
            });
        }
        OpKind::Remove => state.removing = true,
    }
    Ok(OpGuard { kind })
}

pub(super) fn begin_remove() -> Result<OpGuard, ModelError> {
    begin_op(OpKind::Remove)
}

/// 已通过 sha256 校验的文件戳（大小 + 修改时间 + 实际摘要）
type FileStamp = (u64, Option<SystemTime>, String);
static VERIFIED: OnceLock<Mutex<HashMap<PathBuf, FileStamp>>> = OnceLock::new();

fn verified_cache() -> &'static Mutex<HashMap<PathBuf, FileStamp>> {
    VERIFIED.get_or_init(|| Mutex::new(HashMap::new()))
}

fn sha256_file(path: &Path) -> std::io::Result<String> {
    use std::io::Read;
    let mut file = std::fs::File::open(path)?;
    let mut hasher = sha2::Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

fn file_ready(path: &Path, bytes: u64, sha: &str) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    if meta.len() != bytes {
        return false;
    }
    let stamp = (meta.len(), meta.modified().ok());
    let cached = verified_cache()
        .lock()
        .ok()
        .and_then(|cache| cache.get(path).cloned())
        .filter(|(len, modified, _)| (*len, *modified) == stamp)
        .map(|(_, _, digest)| digest);
    if let Some(digest) = cached {
        return digest == sha;
    }
    let Ok(digest) = sha256_file(path) else {
        return false;
    };
    if digest != sha {
        return false;
    }
    if let Ok(mut cache) = verified_cache().lock() {
        cache.insert(
            path.to_path_buf(),
            (meta.len(), meta.modified().ok(), digest),
        );
    }
    true
}

/// 刚下载并经流式校验落盘的文件直接写入已验证缓存，避免随后状态查询再哈希一遍
fn remember_verified(path: &Path, sha: &str) {
    if let Ok(meta) = std::fs::metadata(path) {
        if let Ok(mut cache) = verified_cache().lock() {
            cache.insert(
                path.to_path_buf(),
                (meta.len(), meta.modified().ok(), sha.to_string()),
            );
        }
    }
}

fn spec_ready(root: &Path, spec: &ModelFile) -> bool {
    file_ready(&spec.path(root), spec.bytes, spec.sha256)
}

/// 启动朗读前的快速就绪判定：只核对存在与字节数，不做全量哈希
pub(super) fn fast_ready(root: &Path) -> bool {
    MODEL_FILES
        .iter()
        .all(|spec| std::fs::metadata(spec.path(root)).is_ok_and(|meta| meta.len() == spec.bytes))
}

fn read_progress() -> (bool, Option<ProgressSnapshot>) {
    let state = STATE.lock().unwrap_or_else(|e| e.into_inner());
    (state.downloading, state.progress.clone())
}

pub(super) fn status(root: &Path, degraded_reason: Option<String>) -> NaturalModelStatus {
    let total = total_bytes();
    let ready = MODEL_FILES.iter().all(|spec| spec_ready(root, spec));
    let (downloading, progress) = read_progress();
    let (received_bytes, current_file) = if ready {
        (total, String::new())
    } else if downloading {
        match progress {
            Some(snapshot) => (snapshot.overall_got, snapshot.file),
            None => (0, String::new()),
        }
    } else {
        (0, String::new())
    };
    NaturalModelStatus {
        ready,
        downloading,
        total_bytes: total,
        received_bytes,
        current_file,
        degraded_reason,
    }
}

fn file_name(rel: &str) -> String {
    rel.rsplit('/').next().unwrap_or(rel).to_string()
}

fn emit_progress<R: tauri::Runtime>(app: &AppHandle<R>, snapshot: &ProgressSnapshot) {
    let _ = app.emit(
        "tts-natural-progress",
        serde_json::json!({
            "file": snapshot.file,
            "overallGot": snapshot.overall_got,
            "overallTotal": snapshot.overall_total,
        }),
    );
}

fn record_progress<R: tauri::Runtime>(app: &AppHandle<R>, snapshot: ProgressSnapshot) {
    {
        let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
        if !state.downloading {
            return;
        }
        state.progress = Some(snapshot.clone());
    }
    emit_progress(app, &snapshot);
}

async fn fetch_to_part<R: tauri::Runtime>(
    client: &reqwest::Client,
    url: &str,
    spec: &ModelFile,
    part: &Path,
    app: &AppHandle<R>,
    progress: &mut ProgressSnapshot,
    completed_before: u64,
) -> Result<(), String> {
    use std::io::Write;
    let mut resp = client
        .get(url)
        .header("User-Agent", "wmessage-voice")
        .send()
        .await
        .map_err(|e| format!("请求失败：{e}"))?;
    if !resp.status().is_success() {
        return Err(format!("HTTP {}", resp.status()));
    }
    let mut file = std::fs::File::create(part).map_err(|e| format!("创建模型临时文件失败：{e}"))?;
    let mut hasher = sha2::Sha256::new();
    let mut got: u64 = 0;
    let mut last_progress_mb = 0u64;
    loop {
        let next = tokio::time::timeout(Duration::from_secs(60), resp.chunk())
            .await
            .map_err(|_| "读取下载流超时".to_string())?
            .map_err(|e| format!("读取下载流失败：{e}"))?;
        let Some(chunk) = next else {
            break;
        };
        got += chunk.len() as u64;
        if got > spec.bytes {
            return Err(format!("下载超过期望大小（{} 字节）", spec.bytes));
        }
        file.write_all(&chunk)
            .map_err(|e| format!("写入模型临时文件失败：{e}"))?;
        hasher.update(&chunk);
        let mb = got / (1024 * 1024);
        if mb > last_progress_mb {
            last_progress_mb = mb;
            progress.overall_got = completed_before + got;
            record_progress(app, progress.clone());
        }
    }
    file.flush()
        .map_err(|e| format!("刷新模型临时文件失败：{e}"))?;
    if got != spec.bytes {
        return Err(format!(
            "模型下载不完整：收到 {got} 字节，应为 {} 字节",
            spec.bytes
        ));
    }
    let digest = format!("{:x}", hasher.finalize());
    if digest != spec.sha256 {
        return Err("模型校验失败（sha256 对不上，疑似下载损坏）".into());
    }
    Ok(())
}

fn part_path(path: &Path) -> PathBuf {
    path.with_extension("part")
}

/// 下载缺失的模型文件并校验；全部就绪后返回状态（先释放操作守卫再取状态）
pub(super) async fn download<R: tauri::Runtime>(
    root: &Path,
    app: &AppHandle<R>,
) -> Result<NaturalModelStatus, ModelError> {
    {
        let _guard = begin_op(OpKind::Download)?;
        let total = total_bytes();
        let ready: Vec<bool> = MODEL_FILES
            .iter()
            .map(|spec| spec_ready(root, spec))
            .collect();
        let mut completed: u64 = MODEL_FILES
            .iter()
            .zip(&ready)
            .filter(|(_, &is_ready)| is_ready)
            .map(|(spec, _)| spec.bytes)
            .sum();
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(20))
            .build()
            .map_err(|e| ModelError::Failed(format!("构建下载客户端失败：{e}")))?;
        for (spec, is_ready) in MODEL_FILES.iter().zip(ready) {
            if is_ready {
                continue;
            }
            let path = spec.path(root);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)
                    .map_err(|e| ModelError::Failed(format!("创建模型目录失败：{e}")))?;
            }
            let part = part_path(&path);
            let mut last_err = String::new();
            let mut done = false;
            for url in spec.urls() {
                let _ = std::fs::remove_file(&part);
                let mut progress = ProgressSnapshot {
                    file: file_name(&spec.rel()),
                    overall_got: completed,
                    overall_total: total,
                };
                record_progress(app, progress.clone());
                match fetch_to_part(&client, &url, spec, &part, app, &mut progress, completed).await
                {
                    Ok(()) => {
                        if path.exists() {
                            let _ = std::fs::remove_file(&path);
                        }
                        std::fs::rename(&part, &path)
                            .map_err(|e| ModelError::Failed(format!("写入模型文件失败：{e}")))?;
                        remember_verified(&path, spec.sha256);
                        completed += spec.bytes;
                        progress.overall_got = completed;
                        record_progress(app, progress);
                        done = true;
                        break;
                    }
                    Err(e) => {
                        let _ = std::fs::remove_file(&part);
                        last_err = e;
                    }
                }
            }
            if !done {
                return Err(ModelError::Failed(format!(
                    "{} 所有下载源都失败：{last_err}",
                    file_name(&spec.rel())
                )));
            }
        }
    }
    Ok(status(root, None))
}

/// 删除两个模型目录并清掉相关校验缓存
pub(super) fn remove_files(root: &Path) -> Result<(), String> {
    for dir in [TTS_DIR, CODEC_DIR] {
        let path = root.join(dir);
        match std::fs::remove_dir_all(&path) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("删除模型目录失败：{e}")),
        }
    }
    if let Ok(mut cache) = verified_cache().lock() {
        cache.retain(|path, _| !path.starts_with(root));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_files_match_official_sizes_and_unique_paths() {
        assert_eq!(MODEL_FILES.len(), 8);
        assert_eq!(total_bytes(), 716_921_866);
        let mut seen = std::collections::HashSet::new();
        for spec in &MODEL_FILES {
            assert!(!spec.urls().is_empty(), "{} 必须至少一个下载源", spec.rel());
            assert_eq!(spec.sha256.len(), 64, "{} 的 sha256 长度不对", spec.rel());
            let rel = spec.rel();
            assert!(seen.insert(rel.clone()), "路径重复：{rel}");
            assert!(
                rel.starts_with("MOSS-TTS-Nano-100M-ONNX/")
                    || rel.starts_with("MOSS-Audio-Tokenizer-Nano-ONNX/"),
                "目录布局必须保持官方两目录"
            );
        }
        assert_eq!(
            MOSS_MANIFEST.sha256,
            "097d80e993dc29f0bae427590b4f77084a161cb578b50d82c29f455d5faa9eee"
        );
        assert_eq!(
            MOSS_GLOBAL_SHARED.sha256,
            "bce8312c3df6a44545302cae229b61054fe0672e0b252ba59cba47adeed831dc"
        );
        assert_eq!(
            CODEC_DECODE_SHARED.sha256,
            "e69d52e0f4e84ca27850557ee54face46632d3a5a16c89bd246c7c408466dcad"
        );
    }

    #[test]
    fn file_ready_checks_size_hash_and_cache_invalidation() {
        let dir = tempfile::tempdir().expect("临时目录");
        let path = dir.path().join("sample.bin");
        let payload = b"moss-test-payload";
        std::fs::write(&path, payload).expect("写测试文件");
        let mut hasher = sha2::Sha256::new();
        hasher.update(payload);
        let digest = format!("{:x}", hasher.finalize());
        assert!(file_ready(&path, payload.len() as u64, &digest));
        assert!(!file_ready(&path, payload.len() as u64 + 1, &digest));
        assert!(!file_ready(
            &path,
            payload.len() as u64,
            "0".repeat(64).as_str()
        ));
        assert!(!file_ready(&dir.path().join("missing.bin"), 1, &digest));

        let tampered = b"moss-test-payloaX";
        std::fs::write(&path, tampered).expect("写篡改文件");
        assert!(
            !file_ready(&path, payload.len() as u64, &digest),
            "内容变了必须重验"
        );
        std::fs::write(&path, payload).expect("写回正确文件");
        assert!(file_ready(&path, payload.len() as u64, &digest));
    }

    #[test]
    fn fast_ready_requires_every_file_exact_size() {
        let dir = tempfile::tempdir().expect("临时目录");
        assert!(!fast_ready(dir.path()));
        std::fs::create_dir_all(dir.path().join(TTS_DIR)).expect("建目录");
        std::fs::write(MOSS_MANIFEST.path(dir.path()), vec![0u8; 10]).expect("写短文件");
        assert!(!fast_ready(dir.path()));
        std::fs::write(
            MOSS_MANIFEST.path(dir.path()),
            vec![0u8; MOSS_MANIFEST.bytes as usize],
        )
        .expect("写正确大小");
        assert!(!fast_ready(dir.path()), "其余文件缺失仍不就绪");
    }

    #[test]
    fn status_reports_not_ready_without_download() {
        let dir = tempfile::tempdir().expect("临时目录");
        let status = status(dir.path(), None);
        assert!(!status.ready);
        assert!(!status.downloading);
        assert_eq!(status.total_bytes, 716_921_866);
        assert_eq!(status.received_bytes, 0);
        assert_eq!(status.current_file, "");
        assert!(status.degraded_reason.is_none());
    }

    #[test]
    fn remove_files_deletes_only_model_directories() {
        let dir = tempfile::tempdir().expect("临时目录");
        std::fs::create_dir_all(dir.path().join(TTS_DIR).join("nested")).expect("建目录");
        std::fs::create_dir_all(dir.path().join(CODEC_DIR)).expect("建目录");
        std::fs::write(dir.path().join(TTS_DIR).join("nested/a.bin"), b"x").expect("写文件");
        std::fs::write(dir.path().join(CODEC_DIR).join("b.bin"), b"y").expect("写文件");
        std::fs::write(dir.path().join("keep.txt"), b"keep").expect("写保留文件");
        remove_files(dir.path()).expect("删除模型目录");
        assert!(!dir.path().join(TTS_DIR).exists());
        assert!(!dir.path().join(CODEC_DIR).exists());
        assert!(dir.path().join("keep.txt").exists());
        remove_files(dir.path()).expect("重复删除幂等");
    }

    #[test]
    fn part_path_uses_part_extension() {
        let path = PathBuf::from("/tmp/MOSS-TTS-Nano-100M-ONNX/moss_tts_prefill.onnx");
        assert_eq!(
            part_path(&path),
            PathBuf::from("/tmp/MOSS-TTS-Nano-100M-ONNX/moss_tts_prefill.part")
        );
    }
}
