//! 自然音色档（MOSS-TTS-Nano-100M-ONNX）：模型管理、事件与回退协调。
//!
//! 自然档是用户显式选择的第二档：模型按需下载并校验（`model`），首次朗读时
//! 懒加载（`worker`），合成结果由 `player` 经 cpal 播放；加载失败、合成失败、
//! 合成速度跟不上或播放设备不可用时记录降级原因并回退系统引擎，失败原因
//! 由调用方的回退闭包经 `vc-tts-state` 说明（不静默失败）。停播用全局停止
//! 代数取消正在进行的合成与播放；切回系统引擎或关闭朗读时卸载模型释放内存。

mod model;
mod player;
mod runtime;
mod worker;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tauri::AppHandle;

use crate::error::{CommandError, CommandResult};

use super::{event_sink, EventSink, TtsMeta, TtsStateEvent, STOP_CONFIRM_TIMEOUT};

pub(crate) use model::{ModelError, NaturalModelStatus};
pub(crate) use runtime::NaturalVoiceInfo;

pub(super) fn default_natural_voice() -> &'static str {
    runtime::DEFAULT_VOICE
}

pub(super) fn is_builtin_natural_voice(id: &str) -> bool {
    runtime::is_builtin_voice(id)
}

const UNLOAD_TIMEOUT: Duration = Duration::from_secs(2);

pub(super) type FallbackFn = Arc<dyn Fn(&str) + Send + Sync>;

/// 停止代数：每次停播/卸载自增，合成与播放任务携带启动时的值，不一致即作废
static STOP_EPOCH: AtomicU64 = AtomicU64::new(1);

/// 最近一次入队朗读的元数据与事件出口（停播时据此广播 idle）
static LAST_SCHEDULED: Mutex<Option<(TtsMeta, EventSink)>> = Mutex::new(None);

/// 最近一次降级原因：非空时非试听请求直接回退系统引擎，直到成功朗读/重置
static DEGRADED: Mutex<Option<String>> = Mutex::new(None);

pub(super) struct SpeakJob {
    pub(super) epoch: u64,
    pub(super) model_dir: PathBuf,
    pub(super) voice: String,
    pub(super) text: String,
    pub(super) meta: TtsMeta,
    pub(super) sink: EventSink,
    pub(super) fallback: FallbackFn,
}

pub(super) fn current_epoch() -> u64 {
    STOP_EPOCH.load(Ordering::SeqCst)
}

fn bump_epoch() -> u64 {
    STOP_EPOCH.fetch_add(1, Ordering::SeqCst) + 1
}

pub(super) fn model_root<R: tauri::Runtime>(app: &AppHandle<R>) -> PathBuf {
    crate::voice::models::models_dir(app)
}

pub(super) fn fast_ready(root: &Path) -> bool {
    model::fast_ready(root)
}

pub(super) fn degraded_reason() -> Option<String> {
    DEGRADED.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

pub(super) fn note_degraded(reason: &str) {
    *DEGRADED.lock().unwrap_or_else(|e| e.into_inner()) = Some(reason.to_string());
}

pub(super) fn reset_degraded() {
    *DEGRADED.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// 入队一句自然音色朗读；成功时广播 speaking，失败时把原因交回调用方回退
pub(super) fn speak(job: SpeakJob) -> Result<(), String> {
    let meta = job.meta.clone();
    let sink = job.sink.clone();
    worker::send(worker::WorkerCommand::Speak(job))?;
    *LAST_SCHEDULED.lock().unwrap_or_else(|e| e.into_inner()) = Some((meta.clone(), sink.clone()));
    sink(TtsStateEvent::speaking(&meta));
    Ok(())
}

/// 停止自然音色朗读：作废在途任务、清空播放队列并广播 idle（最多等 timeout）
pub(super) fn stop_blocking(sink: Option<EventSink>, timeout: Duration) {
    bump_epoch();
    player::stop_blocking(timeout);
    let pending = LAST_SCHEDULED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take();
    let (meta, stored_sink) = match pending {
        Some((meta, stored)) => (meta, Some(stored)),
        None => (TtsMeta::default(), None),
    };
    if let Some(sink) = sink.or(stored_sink) {
        sink(TtsStateEvent::idle(&meta));
    }
}

pub(super) async fn stop(sink: Option<EventSink>, timeout: Duration) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || stop_blocking(sink, timeout))
        .await
        .map_err(|e| format!("停播任务失败：{e}"))
}

/// 停止并卸载模型（释放 ONNX 会话内存）；同步任务由提取的 runtime 在合成线程释放
pub(super) async fn unload() {
    bump_epoch();
    let Some(ack) = worker::unload() else {
        return;
    };
    if tokio::time::timeout(UNLOAD_TIMEOUT, ack).await.is_err() {
        log::warn!(target: "voice::tts", "等待自然音色模型卸载超时");
    }
}

pub(super) fn shutdown() {
    bump_epoch();
    player::shutdown();
    worker::shutdown();
}

async fn status<R: tauri::Runtime>(app: &AppHandle<R>) -> NaturalModelStatus {
    let root = model_root(app);
    let degraded = degraded_reason();
    match tauri::async_runtime::spawn_blocking(move || model::status(&root, degraded)).await {
        Ok(status) => status,
        Err(e) => {
            log::warn!(target: "voice::tts", "读取自然音色模型状态失败：{e}");
            model::status(&model_root(app), degraded_reason())
        }
    }
}

async fn download<R: tauri::Runtime>(app: &AppHandle<R>) -> Result<NaturalModelStatus, ModelError> {
    let root = model_root(app);
    let status = model::download(&root, app).await?;
    reset_degraded();
    Ok(status)
}

async fn remove<R: tauri::Runtime>(app: &AppHandle<R>) -> Result<NaturalModelStatus, ModelError> {
    stop(Some(event_sink(app)), STOP_CONFIRM_TIMEOUT)
        .await
        .map_err(ModelError::Failed)?;
    unload().await;
    let root = model_root(app);
    let root_for_remove = root.clone();
    match tauri::async_runtime::spawn_blocking(move || {
        let _guard = model::begin_remove()?;
        model::remove_files(&root_for_remove).map_err(ModelError::Failed)
    })
    .await
    {
        Ok(result) => result?,
        Err(e) => return Err(ModelError::Failed(format!("删除模型文件失败：{e}"))),
    }
    reset_degraded();
    Ok(model::status(&root, None))
}

fn map_model_error(error: ModelError) -> CommandError {
    match error {
        ModelError::Busy(reason) => CommandError::VcBusy(reason),
        ModelError::Failed(reason) => CommandError::VcModelUnavailable(reason),
    }
}

/// 查询自然音色模型状态（含是否下载中与降级原因）
#[tauri::command]
pub async fn tts_natural_status<R: tauri::Runtime>(
    app: AppHandle<R>,
) -> CommandResult<NaturalModelStatus> {
    Ok(status(&app).await)
}

/// 列出自然音色档内置参考音色（模型清单内置 18 个，无需下载即可选择）
#[tauri::command]
pub async fn tts_natural_voices() -> CommandResult<Vec<NaturalVoiceInfo>> {
    Ok(runtime::builtin_voices())
}

/// 下载自然音色模型（已就绪文件跳过，逐份校验 sha256）
#[tauri::command]
pub async fn tts_natural_download<R: tauri::Runtime>(
    app: AppHandle<R>,
) -> CommandResult<NaturalModelStatus> {
    download(&app).await.map_err(map_model_error)
}

/// 删除自然音色模型文件并释放已加载内存
#[tauri::command]
pub async fn tts_natural_remove<R: tauri::Runtime>(
    app: AppHandle<R>,
) -> CommandResult<NaturalModelStatus> {
    remove(&app).await.map_err(map_model_error)
}
