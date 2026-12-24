//! 语音模型管理：模型文件清单、按需下载（进度事件）、哈希校验。
//!
//! 模型不进仓库，落在用户数据目录 `voice-models/` 下：
//! - `silero_vad_16k_op15.onnx`：Silero VAD v5（16k，op15 量化），约 1.2MB——
//!   语音活动检测（说话起止），来源 snakers4/silero-vad（MIT）
//! - `sensevoice/model.int8.onnx` + `sensevoice/tokens.txt`：SenseVoice-Small
//!   int8（sherpa-onnx 导出版），约 239MB——中文语音识别，来源 hf-mirror 镜像的
//!   csukuangfj/sherpa-onnx-sense-voice-zh-en-ja-ko-yue-2024-07-17
//!
//! 下载通道按序尝试（国内网络实测：hf-mirror 与 api.github.com 可达，
//! raw.githubusercontent 不可达）；每份文件下载完先验大小再验 sha256，
//! 对不上删除重报——不落半份坏模型。

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::SystemTime;

use sha2::Digest;
use tauri::AppHandle;

use crate::error::{CommandError, CommandResult};

/// VAD 模型（16k 专用版；全带版 2.2MB 是 8k/16k 双头的，用不上）
const SILERO: ModelSpec = ModelSpec {
    file: "silero_vad_16k_op15.onnx",
    urls: &[
        "https://api.github.com/repos/snakers4/silero-vad/contents/src/silero_vad/data/silero_vad_16k_op15.onnx",
        "https://raw.githubusercontent.com/snakers4/silero-vad/main/src/silero_vad/data/silero_vad_16k_op15.onnx",
    ],
    bytes: 1_250_932,
    sha256: Some("59892301a48e373121ff29ef512598b4e5ff7ebba1a461e05d490fb3c21b354b"),
    accept: "application/vnd.github.raw",
};

/// SenseVoice 识别模型（int8 量化版）
const SENSEVOICE_MODEL: ModelSpec = ModelSpec {
    file: "sensevoice/model.int8.onnx",
    urls: &[
        "https://hf-mirror.com/csukuangfj/sherpa-onnx-sense-voice-zh-en-ja-ko-yue-2024-07-17/resolve/main/model.int8.onnx",
    ],
    bytes: 239_233_841,
    // 本机全量下载实测（2026-12-24，hf-mirror 源）；换源时必须重算
    sha256: Some("c71f0ce00bec95b07744e116345e33d8cbbe08cef896382cf907bf4b51a2cd51"),
    accept: "",
};

/// SenseVoice 词表（CTC 解码的 token → 文字映射）
const SENSEVOICE_TOKENS: ModelSpec = ModelSpec {
    file: "sensevoice/tokens.txt",
    urls: &[
        "https://hf-mirror.com/csukuangfj/sherpa-onnx-sense-voice-zh-en-ja-ko-yue-2024-07-17/resolve/main/tokens.txt",
    ],
    bytes: 315_894,
    sha256: Some("f449eb28dc567533d7fa59be34e2abca8784f771850c78a47fb731a31429a1dc"),
    accept: "",
};

const MODELS: [(&str, ModelSpec); 3] = [
    ("silero", SILERO),
    ("sensevoice", SENSEVOICE_MODEL),
    ("sensevoice_tokens", SENSEVOICE_TOKENS),
];

#[derive(Clone, Copy)]
struct ModelSpec {
    file: &'static str,
    urls: &'static [&'static str],
    bytes: u64,
    sha256: Option<&'static str>,
    /// 部分源要求特定 Accept 头；空串 = 不带（如 api.github.com 的 contents
    /// 接口要带 Accept 才回原文，否则回 JSON 元数据）
    accept: &'static str,
}

/// 语音模型根目录：默认 `{data_dir}/voice-models/`；环境变量
/// `WMESSAGE_VOICE_MODEL_DIR` 显式指定时优先（手工放置 / 真模型冒烟测试）。
pub(crate) fn models_dir<R: tauri::Runtime>(app: &AppHandle<R>) -> std::path::PathBuf {
    resolve_models_dir(
        crate::db::data_dir(app),
        std::env::var_os("WMESSAGE_VOICE_MODEL_DIR"),
    )
}

fn resolve_models_dir(
    data_dir: std::path::PathBuf,
    env_override: Option<std::ffi::OsString>,
) -> std::path::PathBuf {
    match env_override {
        Some(dir) if !dir.is_empty() => std::path::PathBuf::from(dir),
        _ => data_dir.join("voice-models"),
    }
}

fn spec_path<R: tauri::Runtime>(app: &AppHandle<R>, spec: &ModelSpec) -> std::path::PathBuf {
    models_dir(app).join(spec.file)
}

/// 已通过 sha256 校验的文件戳（大小 + 修改时间）
type FileStamp = (u64, Option<SystemTime>);

/// 校验通过缓存（路径 → 文件戳）：239MB 识别模型每次热键按下都全量读盘哈希
/// 会拖慢 press（松开先到导致会话错位）；文件大小与 mtime 不变即命中缓存，
/// 文件被改/换后戳变化重新全量校验。
static VERIFIED: OnceLock<Mutex<HashMap<PathBuf, FileStamp>>> = OnceLock::new();

fn verified_cache() -> &'static Mutex<HashMap<PathBuf, FileStamp>> {
    VERIFIED.get_or_init(|| Mutex::new(HashMap::new()))
}

/// 流式读取文件算 sha256（分块缓冲，不把 239MB 模型整份读进内存）
fn sha256_file(path: &std::path::Path) -> std::io::Result<String> {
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

/// 单份模型是否就绪（存在且大小对得上；sha 已知时一并验，验过且文件未变走缓存）
fn spec_ready<R: tauri::Runtime>(app: &AppHandle<R>, spec: &ModelSpec) -> bool {
    let path = spec_path(app, spec);
    let Ok(meta) = std::fs::metadata(&path) else {
        return false;
    };
    if meta.len() != spec.bytes {
        return false;
    }
    if let Some(sha) = spec.sha256 {
        let stamp: FileStamp = (meta.len(), meta.modified().ok());
        let cached = verified_cache()
            .lock()
            .map(|cache| cache.get(&path) == Some(&stamp))
            .unwrap_or(false);
        if cached {
            return true;
        }
        let Ok(digest) = sha256_file(&path) else {
            return false;
        };
        if digest != sha {
            return false;
        }
        if let Ok(mut cache) = verified_cache().lock() {
            cache.insert(path, stamp);
        }
    }
    true
}

/// 语音内核是否就绪（三份模型全部在位）——设置分区状态行与按下热键的前置
pub(crate) fn models_ready<R: tauri::Runtime>(app: &AppHandle<R>) -> bool {
    MODELS.iter().all(|(_, spec)| spec_ready(app, spec))
}

/// 各模型就绪状态（设置分区「下载」按钮的渲染依据）
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceModelStatus {
    pub silero: bool,
    pub sensevoice: bool,
    pub sensevoice_tokens: bool,
    /// 三份全部就绪
    pub ready: bool,
}

pub(crate) fn status<R: tauri::Runtime>(app: &AppHandle<R>) -> VoiceModelStatus {
    let silero = spec_ready(app, &SILERO);
    let sensevoice = spec_ready(app, &SENSEVOICE_MODEL);
    let sensevoice_tokens = spec_ready(app, &SENSEVOICE_TOKENS);
    VoiceModelStatus {
        silero,
        sensevoice,
        sensevoice_tokens,
        ready: silero && sensevoice && sensevoice_tokens,
    }
}

#[tauri::command]
pub async fn vc_model_status<R: tauri::Runtime>(app: AppHandle<R>) -> VoiceModelStatus {
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || status(&app))
        .await
        .unwrap_or(VoiceModelStatus {
            silero: false,
            sensevoice: false,
            sensevoice_tokens: false,
            ready: false,
        })
}

/// 按 key 下载一份模型（silero / sensevoice / sensevoice_tokens），流式下载 +
/// `vc-model-progress` 事件（got/total 字节），完成时验大小与 sha。
/// 已就绪的模型直接返回成功（幂等）；下载中重复调用报错（防双跑）。
#[tauri::command]
pub async fn vc_model_download<R: tauri::Runtime>(
    app: AppHandle<R>,
    key: String,
) -> CommandResult<VoiceModelStatus> {
    let spec = MODELS
        .iter()
        .find(|(k, _)| *k == key)
        .map(|(_, spec)| *spec)
        .ok_or_else(|| CommandError::VcModelUnavailable(format!("未知模型：{key}")))?;
    // 下载中的互斥用 tokio Mutex（guard 要跨 await，std 的 guard 会把 future
    // 变成非 Send，Tauri 命令要求可 Send）
    {
        // std 锁：guard 在 await 前显式 drop（下载等待期间不占锁）
        let mut guard = DOWNLOADING.lock().unwrap_or_else(|e| e.into_inner());
        if guard.iter().any(|k| k.as_str() == key) {
            return Err(CommandError::VcBusy(
                "该模型正在下载中，请等当前下载完成".into(),
            ));
        }
        guard.push(key.to_string());
    }
    // RAII 守卫：下载 panic / 提前返回也会把 key 摘掉，不留「永远在下载中」
    let _download_guard = DownloadGuard(key);
    download_async(&app, &spec).await?;
    Ok(status(&app))
}

/// 下载进行中的模型 key（进程级防双跑）
static DOWNLOADING: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// 下载中 key 的 RAII 守卫：Drop 时摘除
struct DownloadGuard(String);

impl Drop for DownloadGuard {
    fn drop(&mut self) {
        DOWNLOADING
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|k| k.as_str() != self.0);
    }
}

async fn download_async<R: tauri::Runtime>(
    app: &AppHandle<R>,
    spec: &ModelSpec,
) -> CommandResult<()> {
    if spec_ready(app, spec) {
        return Ok(());
    }
    let path = spec_path(app, spec);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| CommandError::IoError(e.to_string()))?;
    }
    // 半份文件先写 .part，边收边写盘边算哈希，校验通过才改名——
    // 中断不留「存在但坏」的假模型，也不把整份模型缓存在内存里
    let part = path.with_extension("part");
    let mut last_err = String::new();
    for url in spec.urls {
        let _ = std::fs::remove_file(&part);
        match fetch_model_to_part(url, spec, &part, app).await {
            Ok(()) => {
                // 复核落盘的 .part：大小与 sha256 都通过了才换成正式文件
                let ready = std::fs::metadata(&part).is_ok_and(|m| m.len() == spec.bytes);
                let digest_ok = match (ready, spec.sha256) {
                    (true, Some(want)) => sha256_file(&part).is_ok_and(|got| got == want),
                    (true, None) => true,
                    (false, _) => false,
                };
                if !digest_ok {
                    let _ = std::fs::remove_file(&part);
                    last_err = if ready {
                        "模型校验失败（sha256 对不上，疑似下载损坏）".into()
                    } else {
                        format!("模型下载不完整：应为 {} 字节", spec.bytes)
                    };
                    continue;
                }
                std::fs::rename(&part, &path).map_err(|e| CommandError::IoError(e.to_string()))?;
                return Ok(());
            }
            Err(e) => {
                let _ = std::fs::remove_file(&part);
                last_err = e;
            }
        }
    }
    Err(CommandError::VcModelUnavailable(format!(
        "模型下载失败（所有源都不可达）：{last_err}。请检查网络后重试。"
    )))
}

/// 单源流式下载：async reqwest 读字节流，边收边写 `.part` 并增量算 sha256；
/// 每 1MB 发一条 `vc-model-progress` 进度事件（不刷屏）；收满期望字节数即
/// 截断（防止坏源无限吐）。失败时调用方删除 `.part`。
async fn fetch_model_to_part<R: tauri::Runtime>(
    url: &str,
    spec: &ModelSpec,
    part: &std::path::Path,
    app: &tauri::AppHandle<R>,
) -> Result<(), String> {
    use std::io::Write;
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(600))
        .build()
        .map_err(|e| format!("构建下载客户端失败：{e}"))?;
    let mut req = client.get(url).header("User-Agent", "wmessage-voice");
    if !spec.accept.is_empty() {
        req = req.header("Accept", spec.accept);
    }
    let mut resp = req.send().await.map_err(|e| format!("请求失败：{e}"))?;
    if !resp.status().is_success() {
        return Err(format!("HTTP {}", resp.status()));
    }
    let mut file = std::fs::File::create(part).map_err(|e| format!("创建模型临时文件失败：{e}"))?;
    let mut hasher = sha2::Sha256::new();
    let mut got: u64 = 0;
    let mut last_progress_mb = 0u64;
    loop {
        let Some(chunk) = resp
            .chunk()
            .await
            .map_err(|e| format!("读取下载流失败：{e}"))?
        else {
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
            use tauri::Emitter;
            let _ = app.emit(
                "vc-model-progress",
                serde_json::json!({
                    "file": url.rsplit('/').next().unwrap_or(url),
                    "got": got,
                    "total": spec.bytes,
                }),
            );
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
    if let Some(sha) = spec.sha256 {
        let digest = format!("{:x}", hasher.finalize());
        if digest != sha {
            return Err("模型校验失败（sha256 对不上，疑似下载损坏）".into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 三份模型清单：来源、期望大小与哈希口径完整（每份至少一个 URL；
    /// 三份哈希均为本机全量下载实测，换源时必须重算）
    #[test]
    fn model_specs_are_complete() {
        assert_eq!(MODELS.len(), 3);
        for (key, spec) in MODELS.iter() {
            assert!(!spec.urls.is_empty(), "{key} 必须至少一个下载源");
            assert!(spec.bytes > 0, "{key} 必须有期望大小");
            assert!(spec.sha256.is_some(), "{key} 必须有实测哈希");
        }
        assert_eq!(
            SILERO.sha256,
            Some("59892301a48e373121ff29ef512598b4e5ff7ebba1a461e05d490fb3c21b354b")
        );
        assert_eq!(
            SENSEVOICE_MODEL.sha256,
            Some("c71f0ce00bec95b07744e116345e33d8cbbe08cef896382cf907bf4b51a2cd51")
        );
        assert_eq!(
            SENSEVOICE_TOKENS.sha256,
            Some("f449eb28dc567533d7fa59be34e2abca8784f771850c78a47fb731a31429a1dc")
        );
    }

    /// 就绪判定：文件缺失 / 大小不对 / sha 不对都判未就绪；对得上才判就绪
    #[test]
    fn readiness_checks_size_and_hash() {
        let app = tauri::test::mock_app();
        let handle = app.handle().clone();
        let dir = models_dir(&handle);
        std::fs::create_dir_all(&dir).expect("建模型目录");
        let path = dir.join(SILERO.file);

        assert!(!spec_ready(&handle, &SILERO), "缺失 = 未就绪");
        std::fs::write(&path, b"short").expect("写短文件");
        assert!(!spec_ready(&handle, &SILERO), "大小不对 = 未就绪");

        // 用真实的 VAD 模型字节（tests/fixtures 里的 1.2MB 夹具）验哈希路径
        let fixture = include_bytes!("../../tests/fixtures/silero_vad_16k_op15.onnx");
        std::fs::write(&path, fixture).expect("写夹具");
        assert!(spec_ready(&handle, &SILERO), "哈希对得上必须就绪");

        // 内容改一个字节：sha 必须拦住（防下载损坏被当就绪）
        let mut tampered = fixture.to_vec();
        tampered[0] ^= 0xff;
        std::fs::write(&path, &tampered).expect("写篡改文件");
        assert!(!spec_ready(&handle, &SILERO), "篡改 = 未就绪");

        // 改回正确内容后重新判就绪；删掉文件后缓存不得继续放行
        std::fs::write(&path, fixture).expect("写回夹具");
        assert!(spec_ready(&handle, &SILERO), "内容恢复后应就绪");
        std::fs::remove_file(&path).expect("删夹具");
        assert!(!spec_ready(&handle, &SILERO), "删除后缓存不能继续判就绪");
    }

    /// VAD 模型夹具必须就是清单里的那一份（改了模型忘了换夹具，这里会红）
    #[test]
    fn vad_fixture_matches_the_spec_hash() {
        let fixture = include_bytes!("../../tests/fixtures/silero_vad_16k_op15.onnx");
        let mut hasher = sha2::Sha256::new();
        hasher.update(fixture);
        let digest = format!("{:x}", hasher.finalize());
        assert_eq!(digest, SILERO.sha256.expect("silero 必须有已知哈希"));
        assert_eq!(fixture.len() as u64, SILERO.bytes);
    }

    /// 流式哈希与夹具哈希一致；缺失文件返回 Err
    #[test]
    fn sha256_file_matches_known_digest() {
        let dir = std::env::temp_dir().join(format!("wm-sha-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("建临时目录");
        let path = dir.join("silero.onnx");
        let fixture = include_bytes!("../../tests/fixtures/silero_vad_16k_op15.onnx");
        std::fs::write(&path, fixture).expect("写夹具");
        assert_eq!(
            sha256_file(&path).expect("流式哈希"),
            SILERO.sha256.expect("silero sha")
        );
        assert!(sha256_file(&dir.join("missing.onnx")).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 校验与下载都走流式写盘 + 增量哈希，不再整文件读入/缓存内存
    #[test]
    fn verify_and_download_are_streaming() {
        let src = include_str!("models.rs");
        let ready = src
            .split("fn spec_ready")
            .nth(1)
            .and_then(|s| s.split("\n}\n").next())
            .expect("spec_ready 必须存在");
        assert!(
            !ready.contains(concat!("std::fs::re", "ad(")),
            "spec_ready 不得整份读盘进内存"
        );
        assert!(ready.contains("sha256_file"), "必须用流式文件哈希");
        let download = src
            .split("async fn download_async")
            .nth(1)
            .and_then(|s| s.split("/// 单源流式下载").next())
            .expect("download_async 必须存在");
        assert!(
            !download.contains("Vec<u8>"),
            "下载不得把整份模型缓存进内存"
        );
        assert!(
            !download.contains("write_flag_file"),
            "不得等下载完才一次性写盘"
        );
        assert!(
            download.contains("remove_file(&part)"),
            "失败必须清理半份 .part"
        );
        let fetch = src
            .split("async fn fetch_model_to_part")
            .nth(1)
            .and_then(|s| s.split("\n}\n").next())
            .expect("fetch_model_to_part 必须存在");
        assert!(fetch.contains("write_all(&chunk)"), "必须边收边写盘");
        assert!(fetch.contains("hasher.update(&chunk)"), "必须增量算哈希");
        assert!(fetch.contains("File::create(part)"), "临时文件名固定 .part");
        let entry = src
            .split("pub async fn vc_model_download")
            .nth(1)
            .and_then(|s| s.split("/// 下载进行中的模型 key").next())
            .expect("vc_model_download 必须存在");
        assert!(
            entry.contains("DownloadGuard") && src.contains("impl Drop for DownloadGuard"),
            "下载中标记必须 RAII 清理（panic / 提前返回不残留）"
        );
        assert!(
            !entry.contains("expect(\"模型下载锁\")"),
            "下载锁不得用 expect 绕错"
        );
    }

    /// 模型目录解析：环境变量非空时优先，否则落在数据目录 voice-models
    #[test]
    fn models_dir_env_override_wins_over_data_dir() {
        let data = std::path::PathBuf::from("/tmp/wm-data");
        assert_eq!(
            resolve_models_dir(data.clone(), None),
            data.join("voice-models")
        );
        assert_eq!(
            resolve_models_dir(data.clone(), Some(std::ffi::OsString::new())),
            data.join("voice-models"),
            "空环境变量按未设置处理"
        );
        assert_eq!(
            resolve_models_dir(data, Some("/opt/voice-models".into())),
            std::path::PathBuf::from("/opt/voice-models")
        );
    }

    /// 接线守卫：模型命令必须注册进 invoke_handler
    #[test]
    fn vc_model_commands_are_registered() {
        let src = include_str!("../startup/commands.rs");
        assert!(
            src.contains("crate::voice::models::vc_model_status"),
            "vc_model_status 必须注册进 invoke_handler"
        );
        assert!(
            src.contains("crate::voice::models::vc_model_download"),
            "vc_model_download 必须注册进 invoke_handler"
        );
    }
}
