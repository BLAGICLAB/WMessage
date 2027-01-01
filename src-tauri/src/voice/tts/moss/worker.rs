//! 自然音色合成线程：懒加载模型、取消检查与失败回退。
//!
//! 线程串行处理合成请求（ONNX 会话不可重入），模型加载失败或合成失败/过慢
//! 时记录降级原因并把原因交给任务携带的回退闭包（改走系统引擎）；停播通过
//! 全局停止代数在每个生成帧之间生效，不依赖本线程即时读命令，因此 `Stop`
//! 不会被正在进行的合成卡住。`Unload` 会释放模型会话并确认。

use std::path::Path;
use std::sync::mpsc::{self, Sender};
use std::sync::OnceLock;
use std::time::Duration;

use super::player::{self, PlayRequest};
use super::runtime::{Runtime, SynthError};
use super::{current_epoch, note_degraded, reset_degraded, SpeakJob};

use crate::voice::tts::TtsStateEvent;

pub(super) enum WorkerCommand {
    Speak(SpeakJob),
    Unload {
        ack: tokio::sync::oneshot::Sender<()>,
    },
    Shutdown,
}

static WORKER: OnceLock<Result<Sender<WorkerCommand>, String>> = OnceLock::new();

/// 降级回退前停掉自然音色已排队/在播音频的确认上限（避免与系统朗读重叠）
const FALLBACK_STOP_TIMEOUT: Duration = Duration::from_millis(200);

fn sender() -> Result<&'static Sender<WorkerCommand>, String> {
    match WORKER.get_or_init(|| {
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("wmessage-tts-moss".to_string())
            .spawn(move || run_worker(rx))
            .map(|_| tx)
            .map_err(|e| format!("启动自然音色合成线程失败：{e}"))
    }) {
        Ok(tx) => Ok(tx),
        Err(e) => Err(e.clone()),
    }
}

pub(super) fn send(command: WorkerCommand) -> Result<(), String> {
    let tx = sender()?;
    tx.send(command)
        .map_err(|_| "自然音色合成线程已退出".to_string())
}

/// 请求卸载模型并返回确认通道；线程未启动时无需卸载
pub(super) fn unload() -> Option<tokio::sync::oneshot::Receiver<()>> {
    let tx = match WORKER.get() {
        Some(Ok(tx)) => tx,
        Some(Err(_)) => return None,
        None => return None,
    };
    let (ack_tx, ack_rx) = tokio::sync::oneshot::channel();
    match tx.send(WorkerCommand::Unload { ack: ack_tx }) {
        Ok(()) => Some(ack_rx),
        Err(_) => None,
    }
}

pub(super) fn shutdown() {
    if let Some(Ok(tx)) = WORKER.get() {
        let _ = tx.send(WorkerCommand::Shutdown);
    }
}

fn run_worker(rx: mpsc::Receiver<WorkerCommand>) {
    let mut runtime: Option<Runtime> = None;
    loop {
        match rx.recv() {
            Ok(WorkerCommand::Speak(job)) => handle_speak(&mut runtime, job),
            Ok(WorkerCommand::Unload { ack }) => {
                runtime = None;
                let _ = ack.send(());
            }
            Ok(WorkerCommand::Shutdown) => break,
            Err(_) => break,
        }
    }
}

fn handle_speak(runtime: &mut Option<Runtime>, job: SpeakJob) {
    if job.epoch != current_epoch() {
        return;
    }
    let needs_load = match runtime.as_ref() {
        Some(loaded) => {
            loaded.model_dir() != job.model_dir || loaded.voice_id() != job.voice.as_str()
        }
        None => true,
    };
    if needs_load {
        *runtime = None;
        match load_runtime(&job.model_dir, &job.voice) {
            Ok(loaded) => *runtime = Some(loaded),
            Err(reason) => {
                fail_and_fallback(&job, reason);
                return;
            }
        }
    }
    if job.epoch != current_epoch() {
        return;
    }
    let Some(loaded) = runtime.as_mut() else {
        return;
    };
    let epoch = job.epoch;
    let cancel = || current_epoch() != epoch;
    match loaded.synthesize(&job.text, &cancel) {
        Ok(pcm) => {
            if job.epoch != current_epoch() {
                return;
            }
            reset_degraded();
            if pcm.is_empty() {
                (job.sink)(TtsStateEvent::idle(&job.meta));
                return;
            }
            let request = PlayRequest {
                epoch: job.epoch,
                pcm,
                meta: job.meta.clone(),
                sink: job.sink.clone(),
                fallback: job.fallback.clone(),
            };
            if let Err(reason) = player::play(request) {
                fail_and_fallback(&job, reason);
            }
        }
        Err(SynthError::Cancelled) => {}
        Err(SynthError::Failed(reason)) | Err(SynthError::TooSlow(reason)) => {
            fail_and_fallback(&job, reason);
        }
    }
}

fn fail_and_fallback(job: &SpeakJob, reason: String) {
    if job.epoch != current_epoch() {
        return;
    }
    player::stop_blocking(FALLBACK_STOP_TIMEOUT);
    note_degraded(&reason);
    (job.fallback)(&reason);
}

fn load_runtime(model_dir: &Path, voice: &str) -> Result<Runtime, String> {
    crate::ort_env::preflight()?;
    let threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(2)
        .clamp(1, 4);
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        Runtime::load(model_dir, threads, voice)
    })) {
        Ok(result) => result,
        Err(payload) => {
            let reason = crate::ort_env::panic_to_reason(&payload);
            crate::ort_env::mark_env_failed();
            Err(reason)
        }
    }
}
