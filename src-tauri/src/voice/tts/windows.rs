//! Windows 系统朗读后端：SAPI 5 `SpVoice`（专用 COM 线程排队 + 轮询状态）。
//!
//! SpVoice 的异步播放与状态轮询固定在一条 STA 线程上（`CoInitializeEx` /
//! `CoUninitialize` 同线程成对）；命令经通道投递，朗读完成由 worker 轮询
//! `GetStatus` 判定后经事件出口广播空闲。录音停播需要同步确认，因此 Stop
//! 带可选 ack 回调。

use std::sync::{mpsc, OnceLock};
use std::time::{Duration, Instant};

use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Globalization::LCIDToLocaleName;
use windows::Win32::Media::Speech::{
    IEnumSpObjectTokens, ISpObjectToken, ISpObjectTokenCategory, ISpVoice, SpObjectTokenCategory,
    SpVoice, SPF_ASYNC, SPF_IS_NOT_XML, SPF_PURGEBEFORESPEAK, SPRS_DONE, SPVOICESTATUS,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
    COINIT_APARTMENTTHREADED,
};

use super::{EventSink, SpeakRequest, TtsMeta, TtsStateEvent, TtsVoiceInfo};

/// SAPI 音色类别的注册表根路径
const VOICE_CATEGORY_ID: &str = "HKEY_LOCAL_MACHINE\\SOFTWARE\\Microsoft\\Speech\\Voices";
/// 播放中轮询 `GetStatus` 的间隔
const POLL_INTERVAL: Duration = Duration::from_millis(60);
/// 入队后判定「已播完」的最短等待：避免异步 Speak 刚返回时的 DONE 误判
const DONE_GRACE: Duration = Duration::from_millis(250);
/// `LCIDToLocaleName` 输出缓冲上限（Windows 固定值 LOCALE_NAME_MAX_LENGTH）
const LOCALE_BUF_LEN: usize = 85;

/// COM 生命周期守卫：同线程成对初始化 / 释放
struct ComGuard;

impl ComGuard {
    fn new() -> Result<Self, String> {
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        if hr.is_ok() {
            Ok(ComGuard)
        } else {
            Err(format!("COM 初始化失败：{hr:?}"))
        }
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        unsafe { CoUninitialize() };
    }
}

enum WorkerCommand {
    Voices {
        reply: tokio::sync::oneshot::Sender<Result<Vec<TtsVoiceInfo>, String>>,
    },
    Speak {
        req: SpeakRequest,
        ack: tokio::sync::oneshot::Sender<Result<(), String>>,
    },
    Stop {
        sink: Option<EventSink>,
        ack: Option<Box<dyn FnOnce() + Send>>,
    },
    Shutdown,
}

struct ActiveSpeech {
    meta: TtsMeta,
    sink: EventSink,
    last_enqueue: Instant,
}

struct WorkerState {
    voice: ISpVoice,
    tokens: Option<Vec<(ISpObjectToken, TtsVoiceInfo)>>,
    current_voice_id: Option<String>,
    active: Option<ActiveSpeech>,
}

static WORKER: OnceLock<Result<mpsc::Sender<WorkerCommand>, String>> = OnceLock::new();

fn wide_null(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

/// 读 PWSTR 并释放 COM 分配的内存；编码异常记日志后按空串处理
unsafe fn take_pwstr(ptr: PWSTR) -> String {
    if ptr.0.is_null() {
        return String::new();
    }
    let text = match unsafe { ptr.to_string() } {
        Ok(text) => text,
        Err(e) => {
            log::warn!(target: "voice::tts", "系统音色字符串解码失败：{e}");
            String::new()
        }
    };
    unsafe { CoTaskMemFree(Some(ptr.0 as *const std::ffi::c_void)) };
    text
}

unsafe fn token_string(token: &ISpObjectToken, key: &str) -> windows::core::Result<String> {
    let wide = wide_null(key);
    let ptr = unsafe { token.GetStringValue(PCWSTR(wide.as_ptr())) }?;
    Ok(unsafe { take_pwstr(ptr) })
}

/// SAPI `Language` 值形如 `"804;409"`（十六进制 LCID 列表）；取首个转 BCP-47
fn parse_locale(language: &str) -> String {
    let Some(first) = language
        .split(';')
        .map(str::trim)
        .find(|segment| !segment.is_empty())
    else {
        return String::new();
    };
    let Ok(lcid) = u32::from_str_radix(first.trim_start_matches("0x"), 16) else {
        return String::new();
    };
    let mut buf = [0u16; LOCALE_BUF_LEN];
    let len = unsafe { LCIDToLocaleName(lcid, Some(&mut buf), 0) };
    if len <= 0 {
        return String::new();
    }
    let end = (len as usize - 1).min(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

unsafe fn voice_info_from_token(token: &ISpObjectToken) -> TtsVoiceInfo {
    let id = match unsafe { token.GetId() } {
        Ok(ptr) => unsafe { take_pwstr(ptr) },
        Err(e) => {
            log::warn!(target: "voice::tts", "读取系统音色标识失败：{e}");
            String::new()
        }
    };
    let name = match unsafe { token_string(token, "Name") } {
        Ok(name) if !name.trim().is_empty() => name,
        Ok(_) => id.clone(),
        Err(e) => {
            log::debug!(target: "voice::tts", "读取系统音色名称失败，回落标识：{e}");
            id.clone()
        }
    };
    let locale = match unsafe { token_string(token, "Language") } {
        Ok(language) => parse_locale(&language),
        Err(e) => {
            log::debug!(target: "voice::tts", "读取系统音色语言失败：{e}");
            String::new()
        }
    };
    TtsVoiceInfo {
        id,
        name,
        locale,
        quality: "default".to_string(),
    }
}

unsafe fn enumerate_voice_tokens() -> Result<Vec<(ISpObjectToken, TtsVoiceInfo)>, String> {
    let category: ISpObjectTokenCategory =
        unsafe { CoCreateInstance(&SpObjectTokenCategory, None, CLSCTX_ALL) }
            .map_err(|e| format!("创建系统音色分类失败：{e}"))?;
    let category_id = wide_null(VOICE_CATEGORY_ID);
    unsafe { category.SetId(PCWSTR(category_id.as_ptr()), false) }
        .map_err(|e| format!("打开系统音色目录失败：{e}"))?;
    let tokens: IEnumSpObjectTokens =
        unsafe { category.EnumTokens(PCWSTR::null(), PCWSTR::null()) }
            .map_err(|e| format!("枚举系统音色失败：{e}"))?;
    let mut count = 0u32;
    unsafe { tokens.GetCount(&mut count) }.map_err(|e| format!("读取系统音色数量失败：{e}"))?;
    let mut out = Vec::with_capacity(count as usize);
    for index in 0..count {
        let token = match unsafe { tokens.Item(index) } {
            Ok(token) => token,
            Err(e) => {
                log::warn!(target: "voice::tts", "读取第 {index} 个系统音色失败：{e}");
                continue;
            }
        };
        let info = unsafe { voice_info_from_token(&token) };
        if info.id.is_empty() {
            continue;
        }
        out.push((token, info));
    }
    Ok(out)
}

fn voices_impl(state: &mut WorkerState) -> Result<Vec<TtsVoiceInfo>, String> {
    let entries = unsafe { enumerate_voice_tokens() }?;
    let infos = entries.iter().map(|(_, info)| info.clone()).collect();
    state.tokens = Some(entries);
    Ok(infos)
}

/// 按设置选中音色：指定 id 必须存在；空串选排序后的最佳中文音色
fn apply_voice(state: &mut WorkerState, requested: &str) -> Result<(), String> {
    let requested = requested.trim();
    if !requested.is_empty() {
        if state.current_voice_id.as_deref() == Some(requested) {
            return Ok(());
        }
        let cached = state.tokens.as_ref().and_then(|entries| {
            entries
                .iter()
                .find(|(_, info)| info.id == requested)
                .map(|(token, _)| token.clone())
        });
        let token = match cached {
            Some(token) => token,
            None => {
                let entries = unsafe { enumerate_voice_tokens() }?;
                let found = entries
                    .iter()
                    .find(|(_, info)| info.id == requested)
                    .map(|(token, _)| token.clone());
                state.tokens = Some(entries);
                found.ok_or_else(|| format!("所选系统音色不可用：{requested}"))?
            }
        };
        unsafe { state.voice.SetVoice(Some(&token)) }
            .map_err(|e| format!("切换系统音色失败：{e}"))?;
        state.current_voice_id = Some(requested.to_string());
        return Ok(());
    }
    if state.tokens.is_none() {
        match unsafe { enumerate_voice_tokens() } {
            Ok(entries) => state.tokens = Some(entries),
            Err(e) => {
                log::warn!(target: "voice::tts", "枚举系统音色失败，沿用系统默认音色：{e}");
                return Ok(());
            }
        }
    }
    let best = {
        let infos: Vec<TtsVoiceInfo> = state
            .tokens
            .as_ref()
            .map(|entries| entries.iter().map(|(_, info)| info.clone()).collect())
            .unwrap_or_default();
        super::filter_and_sort_voices(infos, "zh")
            .into_iter()
            .next()
    };
    match best {
        Some(info) => {
            if state.current_voice_id.as_deref() == Some(info.id.as_str()) {
                return Ok(());
            }
            let token = state.tokens.as_ref().and_then(|entries| {
                entries
                    .iter()
                    .find(|(_, entry)| entry.id == info.id)
                    .map(|(token, _)| token.clone())
            });
            if let Some(token) = token {
                unsafe { state.voice.SetVoice(Some(&token)) }
                    .map_err(|e| format!("切换系统音色失败：{e}"))?;
                state.current_voice_id = Some(info.id);
            }
        }
        None => {
            if state.current_voice_id.is_some() {
                match unsafe { state.voice.SetVoice(None::<&ISpObjectToken>) } {
                    Ok(()) => state.current_voice_id = None,
                    Err(e) => log::warn!(
                        target: "voice::tts",
                        "恢复系统默认音色失败：{e}"
                    ),
                }
            }
        }
    }
    Ok(())
}

fn speak_impl(state: &mut WorkerState, req: SpeakRequest) -> Result<(), String> {
    if req.epoch != super::system_epoch() {
        return Ok(());
    }
    if crate::voice::capture_in_progress() {
        (req.sink)(TtsStateEvent::idle(&req.meta));
        return Ok(());
    }
    apply_voice(state, &req.voice_id)?;
    let rate_adjust = ((req.rate - 1.0) * 10.0).round().clamp(-10.0, 10.0) as i32;
    unsafe { state.voice.SetRate(rate_adjust) }.map_err(|e| format!("设置朗读语速失败：{e}"))?;
    let wide = wide_null(&req.text);
    let flags = (SPF_ASYNC.0 | SPF_IS_NOT_XML.0) as u32;
    unsafe { state.voice.Speak(PCWSTR(wide.as_ptr()), flags, None) }
        .map_err(|e| format!("提交朗读失败：{e}"))?;
    let meta = req.meta;
    let sink = req.sink;
    state.active = Some(ActiveSpeech {
        meta: meta.clone(),
        sink: sink.clone(),
        last_enqueue: Instant::now(),
    });
    sink(TtsStateEvent::speaking(&meta));
    Ok(())
}

fn stop_impl(state: &mut WorkerState, sink: Option<EventSink>) {
    if let Err(e) = unsafe {
        state
            .voice
            .Speak(PCWSTR::null(), SPF_PURGEBEFORESPEAK.0 as u32, None)
    } {
        log::warn!(target: "voice::tts", "清空系统朗读队列失败：{e}");
    }
    let active = state.active.take();
    let meta = active
        .as_ref()
        .map(|item| item.meta.clone())
        .unwrap_or_default();
    let target = sink.or_else(|| active.as_ref().map(|item| item.sink.clone()));
    if let Some(target) = target {
        target(TtsStateEvent::idle(&meta));
    }
}

fn poll_finished(state: &mut WorkerState) {
    let Some(active) = state.active.as_ref() else {
        return;
    };
    if active.last_enqueue.elapsed() < DONE_GRACE {
        return;
    }
    let mut status = SPVOICESTATUS::default();
    if let Err(e) = unsafe { state.voice.GetStatus(&mut status, std::ptr::null_mut()) } {
        log::warn!(target: "voice::tts", "读取朗读状态失败：{e}");
        if let Some(active) = state.active.take() {
            (active.sink)(TtsStateEvent::idle(&active.meta));
        }
        return;
    }
    if status.dwRunningState == SPRS_DONE.0 as u32 {
        if let Some(active) = state.active.take() {
            (active.sink)(TtsStateEvent::idle(&active.meta));
        }
    }
}

fn handle_command(state: &mut WorkerState, cmd: WorkerCommand) -> bool {
    match cmd {
        WorkerCommand::Voices { reply } => {
            let _ = reply.send(voices_impl(state));
        }
        WorkerCommand::Speak { req, ack } => {
            let _ = ack.send(speak_impl(state, req));
        }
        WorkerCommand::Stop { sink, ack } => {
            stop_impl(state, sink);
            if let Some(ack) = ack {
                ack();
            }
        }
        WorkerCommand::Shutdown => return false,
    }
    true
}

fn serve_init_error(rx: mpsc::Receiver<WorkerCommand>, message: String) {
    while let Ok(cmd) = rx.recv() {
        match cmd {
            WorkerCommand::Voices { reply } => {
                let _ = reply.send(Err(message.clone()));
            }
            WorkerCommand::Speak { ack, .. } => {
                let _ = ack.send(Err(message.clone()));
            }
            WorkerCommand::Stop { sink, ack } => {
                if let Some(sink) = sink {
                    sink(TtsStateEvent::idle(&TtsMeta::default()));
                }
                if let Some(ack) = ack {
                    ack();
                }
            }
            WorkerCommand::Shutdown => break,
        }
    }
}

fn run_worker(rx: mpsc::Receiver<WorkerCommand>) {
    let com = match ComGuard::new() {
        Ok(guard) => guard,
        Err(e) => {
            serve_init_error(rx, e);
            return;
        }
    };
    let voice: ISpVoice = match unsafe { CoCreateInstance(&SpVoice, None, CLSCTX_ALL) } {
        Ok(voice) => voice,
        Err(e) => {
            serve_init_error(rx, format!("创建系统语音引擎失败：{e}"));
            return;
        }
    };
    if let Err(e) = unsafe { voice.SetVolume(100) } {
        log::warn!(target: "voice::tts", "设置系统朗读音量失败：{e}");
    }
    let mut state = WorkerState {
        voice,
        tokens: None,
        current_voice_id: None,
        active: None,
    };
    loop {
        let received = if state.active.is_some() {
            match rx.recv_timeout(POLL_INTERVAL) {
                Ok(cmd) => Some(cmd),
                Err(mpsc::RecvTimeoutError::Timeout) => None,
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        } else {
            match rx.recv() {
                Ok(cmd) => Some(cmd),
                Err(_) => break,
            }
        };
        match received {
            Some(cmd) => {
                if !handle_command(&mut state, cmd) {
                    break;
                }
            }
            None => poll_finished(&mut state),
        }
    }
    if let Err(e) = unsafe {
        state
            .voice
            .Speak(PCWSTR::null(), SPF_PURGEBEFORESPEAK.0 as u32, None)
    } {
        log::warn!(target: "voice::tts", "退出清空系统朗读队列失败：{e}");
    }
    drop(state);
    drop(com);
}

fn sender() -> Result<&'static mpsc::Sender<WorkerCommand>, String> {
    match WORKER.get_or_init(|| {
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("wmessage-tts".to_string())
            .spawn(move || run_worker(rx))
            .map(|_| tx)
            .map_err(|e| format!("启动朗读线程失败：{e}"))
    }) {
        Ok(tx) => Ok(tx),
        Err(e) => Err(e.clone()),
    }
}

pub(super) async fn voices<R: tauri::Runtime>(
    _app: &tauri::AppHandle<R>,
) -> Result<Vec<TtsVoiceInfo>, String> {
    let tx = sender()?;
    let (reply, rx) = tokio::sync::oneshot::channel();
    tx.send(WorkerCommand::Voices { reply })
        .map_err(|_| "朗读线程已退出".to_string())?;
    rx.await.map_err(|_| "朗读线程未返回音色列表".to_string())?
}

pub(super) async fn speak<R: tauri::Runtime>(
    _app: &tauri::AppHandle<R>,
    req: SpeakRequest,
) -> Result<(), String> {
    let tx = sender()?;
    let (ack, rx) = tokio::sync::oneshot::channel();
    tx.send(WorkerCommand::Speak { req, ack })
        .map_err(|_| "朗读线程已退出".to_string())?;
    rx.await.map_err(|_| "朗读线程未确认入队".to_string())?
}

pub(super) async fn stop<R: tauri::Runtime>(
    _app: &tauri::AppHandle<R>,
    sink: Option<EventSink>,
) -> Result<(), String> {
    let Some(entry) = WORKER.get() else {
        if let Some(sink) = sink {
            sink(TtsStateEvent::idle(&TtsMeta::default()));
        }
        return Ok(());
    };
    let tx = match entry {
        Ok(tx) => tx,
        Err(e) => {
            if let Some(sink) = sink {
                sink(TtsStateEvent::idle(&TtsMeta::default()));
            }
            return Err(e.clone());
        }
    };
    let (ack_tx, ack_rx) = tokio::sync::oneshot::channel();
    let ack: Option<Box<dyn FnOnce() + Send>> = Some(Box::new(move || {
        let _ = ack_tx.send(());
    }));
    let fallback_sink = sink.clone();
    if tx.send(WorkerCommand::Stop { sink, ack }).is_err() {
        log::warn!(target: "voice::tts", "朗读线程已退出，无需停播");
        if let Some(sink) = fallback_sink {
            sink(TtsStateEvent::idle(&TtsMeta::default()));
        }
        return Ok(());
    }
    let _ = ack_rx.await;
    Ok(())
}

pub(super) fn stop_blocking<R: tauri::Runtime>(
    _app: &tauri::AppHandle<R>,
    sink: Option<EventSink>,
    timeout: Duration,
) {
    let Some(entry) = WORKER.get() else {
        if let Some(sink) = sink {
            sink(TtsStateEvent::idle(&TtsMeta::default()));
        }
        return;
    };
    let tx = match entry {
        Ok(tx) => tx,
        Err(e) => {
            log::warn!(target: "voice::tts", "停播不可用：{e}");
            if let Some(sink) = sink {
                sink(TtsStateEvent::idle(&TtsMeta::default()));
            }
            return;
        }
    };
    let (ack_tx, ack_rx) = mpsc::channel();
    let ack: Option<Box<dyn FnOnce() + Send>> = Some(Box::new(move || {
        let _ = ack_tx.send(());
    }));
    let fallback_sink = sink.clone();
    if tx.send(WorkerCommand::Stop { sink, ack }).is_err() {
        log::warn!(target: "voice::tts", "朗读线程已退出，无需停播");
        if let Some(sink) = fallback_sink {
            sink(TtsStateEvent::idle(&TtsMeta::default()));
        }
        return;
    }
    if ack_rx.recv_timeout(timeout).is_err() {
        log::warn!(target: "voice::tts", "等待停播确认超时");
    }
}

pub(super) fn shutdown<R: tauri::Runtime>(_app: &tauri::AppHandle<R>) {
    if let Some(Ok(tx)) = WORKER.get() {
        let _ = tx.send(WorkerCommand::Shutdown);
    }
}
