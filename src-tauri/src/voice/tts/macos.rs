//! macOS 系统朗读后端：`AVSpeechSynthesizer`（主线程调用 + delegate 收尾）。
//!
//! 引擎对象与 delegate 只在主线程访问：命令经 `AppHandle::run_on_main_thread`
//! 下派，delegate 回调只更新全局状态并经事件出口广播；句柄用 Mutex 包裹并
//! 标记 Send，安全性由「只在主线程闭包内取用」保证。

use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::Duration;

use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, ClassBuilder, Sel};
use objc2::{msg_send, sel, ClassType};
use objc2_avf_audio::{
    AVSpeechBoundary, AVSpeechSynthesisVoice, AVSpeechSynthesisVoiceQuality, AVSpeechSynthesizer,
    AVSpeechUtterance, AVSpeechUtteranceDefaultSpeechRate, AVSpeechUtteranceMaximumSpeechRate,
    AVSpeechUtteranceMinimumSpeechRate,
};
use objc2_foundation::{NSObject, NSString};

use super::{EventSink, SpeakRequest, TtsMeta, TtsStateEvent, TtsVoiceInfo};

struct SynthHolder {
    synth: Retained<AVSpeechSynthesizer>,
    /// delegate 属性是 weak，必须由我们持有引用防止被释放
    _delegate: Retained<AnyObject>,
}

// SAFETY: 句柄只在主线程闭包（run_on_main_thread）内访问，主线程串行执行
// 保证不会跨线程并发使用。
unsafe impl Send for SynthHolder {}

static SYNTH: Mutex<Option<SynthHolder>> = Mutex::new(None);

struct DelegateState {
    pending: usize,
    meta: TtsMeta,
    sink: Option<EventSink>,
}

static DELEGATE_STATE: Mutex<DelegateState> = Mutex::new(DelegateState {
    pending: 0,
    meta: TtsMeta {
        turn_id: None,
        seq: None,
    },
    sink: None,
});

fn lock_synth() -> MutexGuard<'static, Option<SynthHolder>> {
    SYNTH.lock().unwrap_or_else(|e| e.into_inner())
}

fn lock_delegate() -> MutexGuard<'static, DelegateState> {
    DELEGATE_STATE.lock().unwrap_or_else(|e| e.into_inner())
}

extern "C" fn did_finish_utterance(
    _this: *mut AnyObject,
    _cmd: Sel,
    _synth: *mut AnyObject,
    _utterance: *mut AnyObject,
) {
    on_utterance_finished();
}

fn delegate_class() -> Option<&'static AnyClass> {
    static CLASS: OnceLock<Option<&'static AnyClass>> = OnceLock::new();
    *CLASS.get_or_init(|| {
        let mut builder = ClassBuilder::new(c"WMessageTtsDelegate", NSObject::class())?;
        // SAFETY: 方法签名与 AVSpeechSynthesizerDelegate 的可选方法一致（无返回值）
        unsafe {
            builder.add_method(
                sel!(speechSynthesizer:didFinishSpeechUtterance:),
                did_finish_utterance
                    as extern "C" fn(*mut AnyObject, Sel, *mut AnyObject, *mut AnyObject),
            );
        }
        Some(builder.register())
    })
}

fn create_holder() -> Result<SynthHolder, String> {
    let cls = delegate_class().ok_or_else(|| "创建朗读代理类失败".to_string())?;
    // SAFETY: 仅在主线程闭包内调用；delegate 由本结构体持有
    let synth = unsafe { AVSpeechSynthesizer::new() };
    let delegate: Retained<AnyObject> = unsafe { msg_send![cls, new] };
    let _: () = unsafe { msg_send![&*synth, setDelegate: &*delegate] };
    Ok(SynthHolder {
        synth,
        _delegate: delegate,
    })
}

fn on_utterance_finished() {
    let dispatch = {
        let mut st = lock_delegate();
        if st.pending == 0 {
            None
        } else {
            st.pending -= 1;
            if st.pending == 0 {
                let meta = std::mem::take(&mut st.meta);
                st.sink
                    .clone()
                    .map(|sink| (sink, TtsStateEvent::idle(&meta)))
            } else {
                None
            }
        }
    };
    if let Some((sink, event)) = dispatch {
        sink(event);
    }
}

fn voice_info(voice: &AVSpeechSynthesisVoice) -> TtsVoiceInfo {
    // SAFETY: 读属性为普通 ObjC 消息发送，voice 来自系统枚举且在调用期存活
    unsafe {
        let quality = voice.quality();
        let label = if quality == AVSpeechSynthesisVoiceQuality::Premium {
            "premium"
        } else if quality == AVSpeechSynthesisVoiceQuality::Enhanced {
            "enhanced"
        } else {
            "default"
        };
        TtsVoiceInfo {
            id: voice.identifier().to_string(),
            name: voice.name().to_string(),
            locale: voice.language().to_string(),
            quality: label.to_string(),
        }
    }
}

fn voice_list() -> Vec<(TtsVoiceInfo, Retained<AVSpeechSynthesisVoice>)> {
    // SAFETY: 系统音色枚举，不涉及线程归属状态；返回对象由 Retained 持有
    unsafe {
        let voices = AVSpeechSynthesisVoice::speechVoices();
        let count = voices.count();
        let mut out = Vec::with_capacity(count);
        for index in 0..count {
            let voice = voices.objectAtIndex(index);
            let info = voice_info(&voice);
            out.push((info, voice));
        }
        out
    }
}

fn resolve_voice(voice_id: &str) -> Option<Retained<AVSpeechSynthesisVoice>> {
    let trimmed = voice_id.trim();
    if !trimmed.is_empty() {
        let identifier = NSString::from_str(trimmed);
        // SAFETY: voiceWithIdentifier 返回已安装音色，不存在时返回 nil
        if let Some(voice) = unsafe { AVSpeechSynthesisVoice::voiceWithIdentifier(&identifier) } {
            return Some(voice);
        }
    }
    let entries = voice_list();
    let infos: Vec<TtsVoiceInfo> = entries.iter().map(|(info, _)| info.clone()).collect();
    let sorted = super::filter_and_sort_voices(infos, "zh");
    for info in sorted {
        if let Some((_, voice)) = entries.iter().find(|(entry, _)| entry.id == info.id) {
            return Some(voice.clone());
        }
    }
    let fallback = NSString::from_str("zh-CN");
    // SAFETY: 无中文音色时返回 nil，交给系统默认音色
    unsafe { AVSpeechSynthesisVoice::voiceWithLanguage(Some(&fallback)) }
}

unsafe fn mapped_rate(multiplier: f32) -> f32 {
    let base = AVSpeechUtteranceDefaultSpeechRate;
    let min = AVSpeechUtteranceMinimumSpeechRate;
    let max = AVSpeechUtteranceMaximumSpeechRate;
    (base * multiplier).clamp(min, max)
}

fn speak_inner(req: SpeakRequest) -> Result<(), String> {
    if req.epoch != super::system_epoch() {
        return Ok(());
    }
    if crate::voice::capture_in_progress() {
        (req.sink)(TtsStateEvent::idle(&req.meta));
        return Ok(());
    }
    {
        let mut guard = lock_synth();
        if guard.is_none() {
            *guard = Some(create_holder()?);
        }
        let holder = guard
            .as_ref()
            .ok_or_else(|| "朗读引擎初始化失败".to_string())?;
        let voice = resolve_voice(&req.voice_id);
        let text = NSString::from_str(&req.text);
        // SAFETY: 主线程内创建/配置/提交朗读，对象在本次调用内有效
        unsafe {
            let utterance = AVSpeechUtterance::speechUtteranceWithString(&text);
            if let Some(voice) = voice.as_ref() {
                utterance.setVoice(Some(voice));
            }
            utterance.setRate(mapped_rate(req.rate));
            {
                let mut st = lock_delegate();
                st.pending = st.pending.saturating_add(1);
                st.meta = req.meta.clone();
                st.sink = Some(req.sink.clone());
            }
            holder.synth.speakUtterance(&utterance);
        }
    }
    (req.sink)(TtsStateEvent::speaking(&req.meta));
    Ok(())
}

fn stop_inner(sink: Option<EventSink>) {
    {
        let guard = lock_synth();
        if let Some(holder) = guard.as_ref() {
            // SAFETY: 主线程内调用停止，立即清空队列
            unsafe {
                holder
                    .synth
                    .stopSpeakingAtBoundary(AVSpeechBoundary::Immediate);
            }
        }
    }
    let dispatch = {
        let mut st = lock_delegate();
        st.pending = 0;
        let meta = std::mem::take(&mut st.meta);
        let chosen = sink.or_else(|| st.sink.clone());
        chosen.map(|sink| (sink, TtsStateEvent::idle(&meta)))
    };
    if let Some((sink, event)) = dispatch {
        sink(event);
    }
}

fn shutdown_inner() {
    let mut guard = lock_synth();
    if let Some(holder) = guard.take() {
        // SAFETY: 主线程内调用停止；释放句柄前先停播
        unsafe {
            holder
                .synth
                .stopSpeakingAtBoundary(AVSpeechBoundary::Immediate);
        }
    }
    drop(guard);
    let mut st = lock_delegate();
    st.pending = 0;
    st.meta = TtsMeta::default();
    st.sink = None;
}

async fn on_main<T, R>(
    app: &tauri::AppHandle<R>,
    f: impl FnOnce() -> T + Send + 'static,
) -> Result<T, String>
where
    T: Send + 'static,
    R: tauri::Runtime,
{
    let (tx, rx) = tokio::sync::oneshot::channel();
    app.run_on_main_thread(move || {
        let _ = tx.send(f());
    })
    .map_err(|e| format!("主线程调度失败：{e}"))?;
    rx.await.map_err(|_| "主线程任务未完成".to_string())
}

pub(super) async fn voices<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
) -> Result<Vec<TtsVoiceInfo>, String> {
    on_main(app, || {
        voice_list()
            .into_iter()
            .map(|(info, _)| info)
            .collect::<Vec<_>>()
    })
    .await
}

pub(super) async fn speak<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    req: SpeakRequest,
) -> Result<(), String> {
    on_main(app, move || speak_inner(req)).await?
}

pub(super) async fn stop<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    sink: Option<EventSink>,
) -> Result<(), String> {
    let fallback_sink = sink.clone();
    match on_main(app, move || stop_inner(sink)).await {
        Ok(()) => Ok(()),
        Err(e) => {
            if let Some(sink) = fallback_sink {
                sink(TtsStateEvent::idle(&TtsMeta::default()));
            }
            Err(e)
        }
    }
}

pub(super) fn stop_blocking<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    sink: Option<EventSink>,
    timeout: Duration,
) {
    let fallback_sink = sink.clone();
    let (tx, rx) = std::sync::mpsc::channel();
    if let Err(e) = app.run_on_main_thread(move || {
        stop_inner(sink);
        let _ = tx.send(());
    }) {
        log::warn!(target: "voice::tts", "主线程停播调度失败：{e}");
        if let Some(sink) = fallback_sink {
            sink(TtsStateEvent::idle(&TtsMeta::default()));
        }
        return;
    }
    if rx.recv_timeout(timeout).is_err() {
        log::warn!(target: "voice::tts", "等待停播确认超时");
    }
}

pub(super) fn shutdown<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    if let Err(e) = app.run_on_main_thread(shutdown_inner) {
        log::warn!(target: "voice::tts", "退出停播调度失败：{e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn stale_epoch_speak_returns_without_events() {
        let _guard = crate::voice::tracker_test_lock();
        let seen: Arc<Mutex<Vec<TtsStateEvent>>> = Arc::new(Mutex::new(Vec::new()));
        let captured = seen.clone();
        let sink: EventSink = Arc::new(move |event| {
            captured
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push(event);
        });
        let meta = TtsMeta {
            turn_id: Some("t-stale".into()),
            seq: Some(1),
        };
        let req = SpeakRequest {
            epoch: super::super::system_epoch().wrapping_sub(1),
            text: "你好。".into(),
            voice_id: String::new(),
            rate: 1.0,
            meta,
            sink,
        };
        speak_inner(req).expect("过期代数的系统朗读应静默丢弃");
        assert!(
            seen.lock().unwrap_or_else(|e| e.into_inner()).is_empty(),
            "过期代数不得广播 speaking/idle"
        );
    }
}
