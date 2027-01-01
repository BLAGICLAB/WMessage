//! 语音回复（本地朗读）：系统 TTS 引擎、本地自然音色档与配置持久化。
//!
//! macOS 走 `AVSpeechSynthesizer`（主线程调用/收 delegate 事件，天然队列播放），
//! Windows 走 SAPI 5 `SpVoice`（独立 COM 线程，异步排队 + 轮询状态）；自然音色档
//! 走 `moss`（按需下载模型、懒加载 ONNX 推理与 cpal 播放，失败自动回退系统引擎）。
//! 配置落 `{data_dir}/voice-tts.json`。前端按句调用 `tts_speak` 入队、`tts_stop`
//! 清空队列；录音开始前语音内核调用 [`stop_for_capture`] 停播，避免朗读被麦克风
//! 拾回触发 VAD。引擎只负责播放与状态事件，句子切分与 Markdown 清洗在前端。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter};

use crate::error::{CommandError, CommandResult};

#[cfg(target_os = "macos")]
mod macos;
pub(crate) mod moss;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "macos")]
use self::macos as engine;
#[cfg(windows)]
use self::windows as engine;

#[cfg(not(any(target_os = "macos", windows)))]
mod engine {
    use super::*;

    pub(super) async fn voices<R: tauri::Runtime>(
        _app: &AppHandle<R>,
    ) -> Result<Vec<TtsVoiceInfo>, String> {
        Ok(Vec::new())
    }

    pub(super) async fn speak<R: tauri::Runtime>(
        _app: &AppHandle<R>,
        _req: SpeakRequest,
    ) -> Result<(), String> {
        Err("当前平台不支持系统朗读".to_string())
    }

    pub(super) async fn stop<R: tauri::Runtime>(
        _app: &AppHandle<R>,
        _sink: Option<EventSink>,
    ) -> Result<(), String> {
        Ok(())
    }

    pub(super) fn stop_blocking<R: tauri::Runtime>(
        _app: &AppHandle<R>,
        _sink: Option<EventSink>,
        _timeout: Duration,
    ) {
    }

    pub(super) fn shutdown<R: tauri::Runtime>(_app: &AppHandle<R>) {}
}

const SETTINGS_FILE: &str = "voice-tts.json";
const SETTINGS_VERSION: u32 = 1;
/// 单句朗读文本上限（UTF-8 字节）：与系统引擎单次合成上限同量级，超限拒收不截断
const MAX_SPEAK_BYTES: usize = 10_000;
const RATE_MIN: f32 = 0.5;
const RATE_MAX: f32 = 2.0;
const RATE_DEFAULT: f32 = 1.0;
/// 录音开始前等待停播确认的上限
const STOP_CONFIRM_TIMEOUT: Duration = Duration::from_millis(400);

/// 系统引擎停止代数：与自然档 STOP_EPOCH 对应，停播后迟到的系统朗读请求作废
static SYSTEM_STOP_EPOCH: AtomicU64 = AtomicU64::new(1);

pub(super) fn system_epoch() -> u64 {
    SYSTEM_STOP_EPOCH.load(Ordering::SeqCst)
}

fn bump_system_epoch() -> u64 {
    SYSTEM_STOP_EPOCH.fetch_add(1, Ordering::SeqCst) + 1
}

/// 朗读范围：所有回答（当前聊天 + 语音会话）或仅语音会话
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TtsScope {
    #[default]
    All,
    Voice,
}

impl TtsScope {
    fn as_str(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Voice => "voice",
        }
    }
}

/// 音色档位：系统引擎（默认）或本地自然音色模型（按需下载、失败回退系统引擎）
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TtsEngine {
    #[default]
    System,
    Natural,
}

impl TtsEngine {
    fn as_str(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Natural => "natural",
        }
    }
}

/// 朗读设置（落 `{data_dir}/voice-tts.json`）
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct VoiceTtsSettings {
    /// 总开关（默认关：不突然出声）
    pub enabled: bool,
    /// 音色档位：system / natural
    pub engine: TtsEngine,
    /// 系统档音色标识；空串 = 自动挑选最佳中文音色
    pub voice_id: String,
    /// 自然档内置参考音色 id（默认 Junhao；非法值规范化时回退默认）
    pub natural_voice: String,
    /// 语速倍率，1.0 = 系统默认语速（仅系统档使用）
    pub rate: f32,
    pub scope: TtsScope,
}

fn default_natural_voice() -> String {
    moss::default_natural_voice().to_string()
}

fn normalize_natural_voice(raw: &str) -> String {
    let trimmed = raw.trim();
    if moss::is_builtin_natural_voice(trimmed) {
        trimmed.to_string()
    } else {
        default_natural_voice()
    }
}

impl Default for VoiceTtsSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            engine: TtsEngine::System,
            voice_id: String::new(),
            natural_voice: default_natural_voice(),
            rate: RATE_DEFAULT,
            scope: TtsScope::All,
        }
    }
}

impl VoiceTtsSettings {
    /// 规范化写入值：语速钳制到 0.5–2.0 并按 0.1 取整，自然音色非法值回落默认
    fn normalized(mut self) -> Self {
        self.voice_id = self.voice_id.trim().to_string();
        self.natural_voice = normalize_natural_voice(&self.natural_voice);
        if !self.rate.is_finite() {
            self.rate = RATE_DEFAULT;
        }
        let clamped = self.rate.clamp(RATE_MIN, RATE_MAX);
        self.rate = (clamped * 10.0).round() / 10.0;
        self
    }
}

/// 落盘文档：带版本号，字段缺失按默认值补齐（旧/手改配置不炸）
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SettingsFile {
    #[serde(default = "default_version")]
    version: u32,
    #[serde(default)]
    enabled: bool,
    #[serde(default)]
    engine: TtsEngine,
    #[serde(default)]
    voice_id: String,
    #[serde(default = "default_natural_voice")]
    natural_voice: String,
    #[serde(default = "default_rate")]
    rate: f32,
    #[serde(default)]
    scope: TtsScope,
}

fn default_version() -> u32 {
    SETTINGS_VERSION
}

fn default_rate() -> f32 {
    RATE_DEFAULT
}

/// 枚举返回的系统音色
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TtsVoiceInfo {
    pub id: String,
    pub name: String,
    pub locale: String,
    /// `default` / `enhanced` / `premium`
    pub quality: String,
}

/// 朗读状态事件的回合标识（前端按 turnId/seq 过滤迟到事件）
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct TtsMeta {
    pub(super) turn_id: Option<String>,
    pub(super) seq: Option<u64>,
}

/// `vc-tts-state` 事件载荷
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TtsStateEvent {
    pub phase: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub turn_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seq: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

impl TtsStateEvent {
    pub(super) fn speaking(meta: &TtsMeta) -> Self {
        Self {
            phase: "speaking".to_string(),
            turn_id: meta.turn_id.clone(),
            seq: meta.seq,
            code: None,
            message: None,
        }
    }

    pub(super) fn idle(meta: &TtsMeta) -> Self {
        Self {
            phase: "idle".to_string(),
            turn_id: meta.turn_id.clone(),
            seq: meta.seq,
            code: None,
            message: None,
        }
    }

    pub(super) fn error(meta: &TtsMeta, code: &str, message: String) -> Self {
        Self {
            phase: "error".to_string(),
            turn_id: meta.turn_id.clone(),
            seq: meta.seq,
            code: Some(code.to_string()),
            message: Some(message),
        }
    }
}

/// 平台引擎统一的事件出口（AppHandle 类型擦除，便于引擎线程持有）
pub(super) type EventSink = Arc<dyn Fn(TtsStateEvent) + Send + Sync>;

/// 入队朗读请求
pub(super) struct SpeakRequest {
    pub(super) epoch: u64,
    pub(super) text: String,
    pub(super) voice_id: String,
    pub(super) rate: f32,
    pub(super) meta: TtsMeta,
    pub(super) sink: EventSink,
}

fn settings_path<R: tauri::Runtime>(app: &AppHandle<R>) -> PathBuf {
    crate::db::data_dir(app).join(SETTINGS_FILE)
}

fn load_settings_from(path: &Path) -> VoiceTtsSettings {
    let raw = match std::fs::read_to_string(path) {
        Ok(raw) => raw,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return VoiceTtsSettings::default(),
        Err(e) => {
            log::warn!(target: "voice::tts", "读取朗读设置失败，按默认处理：{e}");
            return VoiceTtsSettings::default();
        }
    };
    match serde_json::from_str::<SettingsFile>(&raw) {
        Ok(doc) => VoiceTtsSettings {
            enabled: doc.enabled,
            engine: doc.engine,
            voice_id: doc.voice_id,
            natural_voice: doc.natural_voice,
            rate: doc.rate,
            scope: doc.scope,
        }
        .normalized(),
        Err(e) => {
            log::warn!(target: "voice::tts", "朗读设置解析失败，按默认处理：{e}");
            VoiceTtsSettings::default()
        }
    }
}

fn save_settings_to(path: &Path, settings: &VoiceTtsSettings) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("创建朗读设置目录失败：{e}"))?;
    }
    let body = serde_json::to_string_pretty(&SettingsFile {
        version: SETTINGS_VERSION,
        enabled: settings.enabled,
        engine: settings.engine,
        voice_id: settings.voice_id.clone(),
        natural_voice: settings.natural_voice.clone(),
        rate: settings.rate,
        scope: settings.scope,
    })
    .map_err(|e| format!("序列化朗读设置失败：{e}"))?;
    crate::db::atomic_write(path, &body)
}

fn event_sink<R: tauri::Runtime>(app: &AppHandle<R>) -> EventSink {
    let app = app.clone();
    Arc::new(move |event: TtsStateEvent| {
        if let Err(e) = app.emit("vc-tts-state", event) {
            log::warn!(target: "voice::tts", "广播朗读状态失败：{e}");
        }
    })
}

/// 校验并整理待朗读文本：空串视为无内容（Ok(None)），超限拒收
fn prepare_speak_text(raw: &str) -> Result<Option<String>, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.len() > MAX_SPEAK_BYTES {
        return Err(format!(
            "单句朗读文本 {} 字节，超过 {MAX_SPEAK_BYTES} 字节上限",
            trimmed.len()
        ));
    }
    Ok(Some(trimmed.to_string()))
}

fn quality_rank(quality: &str) -> u8 {
    match quality {
        "premium" => 3,
        "enhanced" => 2,
        _ => 1,
    }
}

fn locale_rank(locale: &str) -> u8 {
    let normalized = locale.to_ascii_lowercase().replace('_', "-");
    if normalized == "zh-cn" {
        0
    } else if normalized.starts_with("zh-hans") {
        1
    } else if normalized.starts_with("zh") {
        2
    } else {
        3
    }
}

/// 按语言前缀过滤并排序：质量优先（premium → enhanced → default），同质量
/// 下简体优先、其余按名称；首项即「自动」音色的目标
fn filter_and_sort_voices(mut voices: Vec<TtsVoiceInfo>, prefix: &str) -> Vec<TtsVoiceInfo> {
    let needle = prefix.trim().to_ascii_lowercase().replace('_', "-");
    if !needle.is_empty() {
        voices.retain(|v| {
            v.locale
                .to_ascii_lowercase()
                .replace('_', "-")
                .starts_with(&needle)
        });
    }
    voices.sort_by(|a, b| {
        quality_rank(&b.quality)
            .cmp(&quality_rank(&a.quality))
            .then_with(|| locale_rank(&a.locale).cmp(&locale_rank(&b.locale)))
            .then_with(|| a.name.cmp(&b.name))
            .then_with(|| a.id.cmp(&b.id))
    });
    voices
}

/// 当前朗读设置（供命令与后续扩展读取）
fn load_settings<R: tauri::Runtime>(app: &AppHandle<R>) -> VoiceTtsSettings {
    load_settings_from(&settings_path(app))
}

/// 读取朗读设置
#[tauri::command]
pub async fn tts_get_settings<R: tauri::Runtime>(
    app: AppHandle<R>,
) -> CommandResult<VoiceTtsSettings> {
    Ok(load_settings(&app))
}

/// 保存朗读设置：语速钳制/取整后原子落盘；关闭开关或切换音色档时停播，
/// 切回系统档或关闭时卸载自然音色模型释放内存
#[tauri::command]
pub async fn tts_set_settings<R: tauri::Runtime>(
    app: AppHandle<R>,
    settings: VoiceTtsSettings,
) -> CommandResult<VoiceTtsSettings> {
    let previous = load_settings(&app);
    let normalized = settings.normalized();
    let path = settings_path(&app);
    save_settings_to(&path, &normalized)
        .map_err(|e| CommandError::IoError(format!("写入朗读设置失败：{e}")))?;
    crate::audit::write_event(
        &app,
        crate::audit::AuditLevel::Info,
        "vc.tts_settings",
        &[
            ("enabled", normalized.enabled.to_string()),
            ("engine", normalized.engine.as_str().to_string()),
            ("voice_id", {
                if normalized.voice_id.is_empty() {
                    "auto".to_string()
                } else {
                    normalized.voice_id.clone()
                }
            }),
            ("natural_voice", normalized.natural_voice.clone()),
            ("rate", format!("{:.1}", normalized.rate)),
            ("scope", normalized.scope.as_str().to_string()),
            ("user", crate::ui::os_user()),
        ],
    );
    moss::reset_degraded();
    let natural_voice_changed = previous.engine == TtsEngine::Natural
        && normalized.engine == TtsEngine::Natural
        && previous.natural_voice != normalized.natural_voice;
    let should_stop =
        !normalized.enabled || previous.engine != normalized.engine || natural_voice_changed;
    if should_stop {
        bump_system_epoch();
        let context = if normalized.enabled {
            "切换音色档或自然音色时"
        } else {
            "关闭朗读时"
        };
        let sink = event_sink(&app);
        if let Err(e) = moss::stop(Some(sink.clone()), STOP_CONFIRM_TIMEOUT).await {
            log::warn!(target: "voice::tts", "{context}停止自然音色播放失败：{e}");
        }
        if let Err(e) = engine::stop(&app, Some(sink)).await {
            log::warn!(target: "voice::tts", "{context}停止系统朗读失败：{e}");
        }
        if !normalized.enabled || normalized.engine == TtsEngine::System {
            moss::unload().await;
        }
    }
    Ok(normalized)
}

/// 枚举系统音色（按语言前缀过滤并排序；空 lang 默认中文 `zh`）
#[tauri::command]
pub async fn tts_voices<R: tauri::Runtime>(
    app: AppHandle<R>,
    lang: Option<String>,
) -> CommandResult<Vec<TtsVoiceInfo>> {
    let prefix = lang
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "zh".to_string());
    let voices = engine::voices(&app)
        .await
        .map_err(|e| CommandError::Internal(format!("枚举系统音色失败：{e}")))?;
    Ok(filter_and_sort_voices(voices, &prefix))
}

/// 系统引擎回退的包装出口：系统引擎播完（匹配 meta 的 idle）且期间未停播时，
/// 在 idle 之后补发一条 `natural_fallback` error 说明回退原因
fn fallback_sink(base: EventSink, meta: TtsMeta, reason: String, epoch: u64) -> EventSink {
    Arc::new(move |event: TtsStateEvent| {
        let finishes =
            event.phase == "idle" && event.turn_id == meta.turn_id && event.seq == meta.seq;
        base(event);
        if finishes && moss::current_epoch() == epoch {
            base(TtsStateEvent::error(
                &meta,
                "natural_fallback",
                format!("自然音色不可用，已自动改用系统音色：{reason}"),
            ));
        }
    })
}

/// 构造自然音色失败时的系统引擎回退闭包：任何线程调用都异步调度系统朗读
fn natural_fallback<R: tauri::Runtime>(
    app: &AppHandle<R>,
    settings: &VoiceTtsSettings,
    text: &str,
    meta: &TtsMeta,
    sink: &EventSink,
    epoch: u64,
) -> moss::FallbackFn {
    let app = app.clone();
    let settings = settings.clone();
    let text = text.to_string();
    let meta = meta.clone();
    let base_sink = sink.clone();
    let sys_epoch = system_epoch();
    Arc::new(move |reason: &str| {
        if moss::current_epoch() != epoch || system_epoch() != sys_epoch {
            return;
        }
        let app = app.clone();
        let settings = settings.clone();
        let text = text.clone();
        let meta = meta.clone();
        let base_sink = base_sink.clone();
        let reason = reason.to_string();
        tauri::async_runtime::spawn(async move {
            if moss::current_epoch() != epoch || system_epoch() != sys_epoch {
                return;
            }
            let wrapped = fallback_sink(base_sink, meta.clone(), reason, epoch);
            let req = SpeakRequest {
                epoch: sys_epoch,
                text,
                voice_id: settings.voice_id,
                rate: settings.rate,
                meta: meta.clone(),
                sink: wrapped.clone(),
            };
            if let Err(e) = engine::speak(&app, req).await {
                wrapped(TtsStateEvent::error(&meta, "speak_failed", e));
            }
        });
    })
}

/// 入队朗读一句文本；`preview` = 设置页试听（不受总开关关闭影响，也不受降级短路）
#[tauri::command]
pub async fn tts_speak<R: tauri::Runtime>(
    app: AppHandle<R>,
    turn_id: String,
    seq: u64,
    text: String,
    preview: bool,
) -> CommandResult<()> {
    let text = prepare_speak_text(&text).map_err(|reason| CommandError::InvalidArgument {
        field: "text".to_string(),
        value: format!("{} bytes", text.len()),
        reason,
    })?;
    let Some(text) = text else {
        return Ok(());
    };
    let settings = load_settings(&app);
    if !settings.enabled && !preview {
        return Ok(());
    }
    let sink = event_sink(&app);
    let meta = TtsMeta {
        turn_id: Some(turn_id),
        seq: Some(seq),
    };
    if super::capture_in_progress() {
        if preview {
            return Err(CommandError::VcBusy(
                "正在录音或聆听，暂时无法试听".to_string(),
            ));
        }
        sink(TtsStateEvent::idle(&meta));
        return Ok(());
    }
    if settings.engine == TtsEngine::Natural {
        let epoch = moss::current_epoch();
        let natural_sink = moss::scheduled_sink(sink.clone(), &meta);
        let fallback = natural_fallback(&app, &settings, &text, &meta, &natural_sink, epoch);
        if !preview {
            if let Some(reason) = moss::degraded_reason() {
                fallback(&reason);
                return Ok(());
            }
        }
        let root = moss::model_root(&app);
        if !moss::fast_ready(&root) {
            let reason = "自然音色模型未下载或文件不完整";
            moss::note_degraded(reason);
            fallback(reason);
            return Ok(());
        }
        let job = moss::SpeakJob {
            epoch,
            model_dir: root,
            voice: settings.natural_voice.clone(),
            text,
            meta,
            sink: natural_sink,
            fallback: fallback.clone(),
        };
        if let Err(reason) = moss::speak(job) {
            moss::note_degraded(&reason);
            fallback(&reason);
        }
        return Ok(());
    }
    if super::capture_in_progress() {
        if preview {
            return Err(CommandError::VcBusy(
                "正在录音或聆听，暂时无法试听".to_string(),
            ));
        }
        sink(TtsStateEvent::idle(&meta));
        return Ok(());
    }
    let error_meta = meta.clone();
    let req = SpeakRequest {
        epoch: system_epoch(),
        text,
        voice_id: settings.voice_id,
        rate: settings.rate,
        meta,
        sink: sink.clone(),
    };
    if let Err(e) = engine::speak(&app, req).await {
        sink(TtsStateEvent::error(&error_meta, "speak_failed", e.clone()));
        return Err(CommandError::Internal(format!("朗读失败：{e}")));
    }
    Ok(())
}

/// 立即停播并清空队列（自然音色与系统引擎都停）
#[tauri::command]
pub async fn tts_stop<R: tauri::Runtime>(app: AppHandle<R>) -> CommandResult<()> {
    bump_system_epoch();
    let sink = event_sink(&app);
    let natural = moss::stop(Some(sink.clone()), STOP_CONFIRM_TIMEOUT).await;
    let system = engine::stop(&app, Some(sink)).await;
    if let Err(e) = natural {
        return Err(CommandError::Internal(format!("停止朗读失败：{e}")));
    }
    if let Err(e) = system {
        return Err(CommandError::Internal(format!("停止朗读失败：{e}")));
    }
    Ok(())
}

/// 录音/免提开始前停播并等待确认：防止朗读被麦克风拾回触发 VAD
pub(super) fn stop_for_capture<R: tauri::Runtime>(app: &AppHandle<R>) {
    bump_system_epoch();
    let sink = event_sink(app);
    moss::stop_blocking(Some(sink.clone()), STOP_CONFIRM_TIMEOUT);
    engine::stop_blocking(app, Some(sink), STOP_CONFIRM_TIMEOUT);
}

/// 应用退出清理：停播并释放引擎（不阻塞退出主线程）
pub(super) fn shutdown<R: tauri::Runtime>(app: &AppHandle<R>) {
    bump_system_epoch();
    engine::shutdown(app);
    moss::shutdown();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn voice(id: &str, name: &str, locale: &str, quality: &str) -> TtsVoiceInfo {
        TtsVoiceInfo {
            id: id.to_string(),
            name: name.to_string(),
            locale: locale.to_string(),
            quality: quality.to_string(),
        }
    }

    #[test]
    fn settings_default_and_normalize_clamp_rate() {
        let d = VoiceTtsSettings::default();
        assert!(!d.enabled);
        assert!(d.voice_id.is_empty());
        assert_eq!(d.natural_voice, "Junhao");
        assert_eq!(d.rate, 1.0);
        assert_eq!(d.scope, TtsScope::All);

        let low = VoiceTtsSettings {
            enabled: true,
            engine: TtsEngine::Natural,
            voice_id: "  com.example.voice  ".into(),
            natural_voice: "  Xiaoyu  ".into(),
            rate: 0.1,
            scope: TtsScope::Voice,
        }
        .normalized();
        assert_eq!(low.engine, TtsEngine::Natural, "规范化不得改动音色档位");
        assert_eq!(low.voice_id, "com.example.voice");
        assert_eq!(low.natural_voice, "Xiaoyu");
        assert_eq!(low.rate, 0.5);

        let fallback = VoiceTtsSettings {
            natural_voice: "  不是内置音色  ".into(),
            ..VoiceTtsSettings::default()
        }
        .normalized();
        assert_eq!(fallback.natural_voice, "Junhao");

        let high = VoiceTtsSettings {
            rate: 9.0,
            ..VoiceTtsSettings::default()
        }
        .normalized();
        assert_eq!(high.rate, 2.0);

        let nan = VoiceTtsSettings {
            rate: f32::NAN,
            ..VoiceTtsSettings::default()
        }
        .normalized();
        assert_eq!(nan.rate, 1.0);

        let rounded = VoiceTtsSettings {
            rate: 1.26,
            ..VoiceTtsSettings::default()
        }
        .normalized();
        assert_eq!(rounded.rate, 1.3);
    }

    #[test]
    fn settings_file_round_trips_with_camel_case() {
        let dir = tempfile::tempdir().expect("临时目录");
        let path = dir.path().join(SETTINGS_FILE);
        let saved = VoiceTtsSettings {
            enabled: true,
            engine: TtsEngine::Natural,
            voice_id: "com.apple.voice.compact.zh-CN.Tingting".into(),
            natural_voice: "Xiaoyu".into(),
            rate: 1.4,
            scope: TtsScope::Voice,
        }
        .normalized();
        save_settings_to(&path, &saved).expect("保存设置");
        let raw = std::fs::read_to_string(&path).expect("读取配置");
        assert!(raw.contains("\"voiceId\""));
        assert!(raw.contains("\"engine\": \"natural\""));
        assert!(raw.contains("\"naturalVoice\": \"Xiaoyu\""));
        assert!(raw.contains("\"version\": 1"));
        assert_eq!(load_settings_from(&path), saved);
    }

    #[test]
    fn settings_file_missing_or_broken_falls_back_to_default() {
        let dir = tempfile::tempdir().expect("临时目录");
        let missing = dir.path().join("absent.json");
        assert_eq!(load_settings_from(&missing), VoiceTtsSettings::default());

        let broken = dir.path().join("broken.json");
        std::fs::write(&broken, "{ not json").expect("写坏配置");
        assert_eq!(load_settings_from(&broken), VoiceTtsSettings::default());

        let partial = dir.path().join("partial.json");
        std::fs::write(&partial, r#"{"version":1,"enabled":true,"voiceId":"v1"}"#)
            .expect("写部分配置");
        let parsed = load_settings_from(&partial);
        assert!(parsed.enabled);
        assert_eq!(parsed.engine, TtsEngine::System);
        assert_eq!(parsed.voice_id, "v1");
        assert_eq!(parsed.natural_voice, "Junhao");
        assert_eq!(parsed.rate, 1.0);
        assert_eq!(parsed.scope, TtsScope::All);
    }

    #[test]
    fn voices_filter_by_prefix_and_sort_quality_then_locale() {
        let list = vec![
            voice("en-1", "Zira", "en-US", "premium"),
            voice("zh-cn-default", "婷婷", "zh-CN", "default"),
            voice("zh-cn-enhanced", "美佳", "zh_CN", "enhanced"),
            voice("zh-tw-premium", "婷婷（台湾）", "zh-TW", "premium"),
            voice("zh-cn-premium-b", "晓晓", "zh-CN", "premium"),
            voice("zh-cn-premium-a", "云希", "zh-CN", "premium"),
        ];
        let sorted = filter_and_sort_voices(list, "zh");
        let ids: Vec<&str> = sorted.iter().map(|v| v.id.as_str()).collect();
        assert_eq!(
            ids,
            vec![
                "zh-cn-premium-a",
                "zh-cn-premium-b",
                "zh-tw-premium",
                "zh-cn-enhanced",
                "zh-cn-default",
            ]
        );
        assert!(filter_and_sort_voices(Vec::new(), "zh").is_empty());
    }

    #[test]
    fn prepare_speak_text_trims_rejects_empty_and_oversize() {
        assert_eq!(prepare_speak_text("  \n ").expect("空串合法"), None);
        assert_eq!(
            prepare_speak_text("  你好。 ").expect("正常文本"),
            Some("你好。".to_string())
        );
        let too_long = "汉".repeat(MAX_SPEAK_BYTES / 3 + 1);
        let err = prepare_speak_text(&too_long).expect_err("超限必须拒绝");
        assert!(err.contains("上限"));
    }

    #[test]
    fn state_event_serializes_camel_case_and_omits_absent_fields() {
        let meta = TtsMeta {
            turn_id: Some("t1".into()),
            seq: Some(3),
        };
        let speaking = serde_json::to_value(TtsStateEvent::speaking(&meta)).expect("序列化");
        assert_eq!(speaking["phase"], "speaking");
        assert_eq!(speaking["turnId"], "t1");
        assert_eq!(speaking["seq"], 3);
        assert!(speaking.get("code").is_none());

        let idle = serde_json::to_value(TtsStateEvent::idle(&TtsMeta::default())).expect("序列化");
        assert_eq!(idle["phase"], "idle");
        assert!(idle.get("turnId").is_none());
        assert!(idle.get("message").is_none());

        let err = serde_json::to_value(TtsStateEvent::error(
            &meta,
            "speak_failed",
            "引擎失败".to_string(),
        ))
        .expect("序列化");
        assert_eq!(err["phase"], "error");
        assert_eq!(err["code"], "speak_failed");
        assert_eq!(err["message"], "引擎失败");
    }

    /// 采集/免提常听期间朗读必须被门控：试听明确拒绝，非试听静默不播
    #[tokio::test]
    #[allow(clippy::await_holding_lock)]
    // 持锁串行化全局采集状态；门控分支在 await 之前返回
    async fn speak_is_gated_while_capture_in_progress() {
        use tauri::Manager;
        let _guard = crate::voice::tracker_test_lock();
        let app = tauri::test::mock_app();
        app.manage(crate::app_state::AppState::default());
        let handle = app.handle().clone();
        crate::voice::install_active_for_test();
        assert!(crate::voice::capture_in_progress());
        let preview_err = tts_speak(handle.clone(), "preview".into(), 0, "你好。".into(), true)
            .await
            .expect_err("采集期间试听必须明确拒绝");
        assert!(
            matches!(preview_err, CommandError::VcBusy(_)),
            "试听被采集门控拒绝时错误码应为 VC_BUSY"
        );
        assert!(
            tts_speak(handle, "t1".into(), 1, "你好。".into(), false)
                .await
                .is_ok(),
            "非试听请求在采集期间静默返回 Ok（不朗读）"
        );
        crate::voice::capture_state().active = None;
        assert!(!crate::voice::capture_in_progress());
    }

    /// 自然档模型未就绪走系统回退时必须先记降级原因（下次非试听直接短路）
    #[tokio::test]
    #[allow(clippy::await_holding_lock)]
    // 持锁串行化全局降级/设置文件；自然档未就绪分支在 await 之前返回
    async fn natural_fast_ready_failure_records_degraded_reason() {
        use tauri::Manager;
        let _guard = crate::voice::tracker_test_lock();
        let app = tauri::test::mock_app();
        app.manage(crate::app_state::AppState::default());
        let handle = app.handle().clone();
        let path = settings_path(&handle);
        let backup = std::fs::read_to_string(&path).ok();
        let settings = VoiceTtsSettings {
            enabled: true,
            engine: TtsEngine::Natural,
            ..VoiceTtsSettings::default()
        }
        .normalized();
        save_settings_to(&path, &settings).expect("写朗读设置");
        moss::reset_degraded();
        let result = tts_speak(
            handle.clone(),
            "t-degraded".into(),
            1,
            "你好。".into(),
            false,
        )
        .await;
        let degraded = moss::degraded_reason();
        moss::reset_degraded();
        match backup {
            Some(content) => {
                let _ = std::fs::write(&path, content);
            }
            None => {
                let _ = std::fs::remove_file(&path);
            }
        }
        assert!(result.is_ok(), "模型未就绪应静默回退系统引擎");
        let reason = degraded.expect("回退前必须记录降级原因");
        assert!(
            reason.contains("未下载") || reason.contains("不完整"),
            "降级原因需说明模型未就绪：{reason}"
        );
    }

    #[test]
    fn fallback_sink_appends_error_after_matching_idle_only() {
        let meta = TtsMeta {
            turn_id: Some("t1".into()),
            seq: Some(3),
        };
        let epoch = moss::current_epoch();
        let seen: Arc<std::sync::Mutex<Vec<TtsStateEvent>>> =
            Arc::new(std::sync::Mutex::new(Vec::new()));
        let captured = seen.clone();
        let base: EventSink = Arc::new(move |event| {
            captured.lock().expect("锁").push(event);
        });
        let wrapped = fallback_sink(base, meta.clone(), "模型未下载".to_string(), epoch);

        wrapped(TtsStateEvent::speaking(&meta));
        wrapped(TtsStateEvent::idle(&TtsMeta {
            turn_id: Some("t1".into()),
            seq: Some(4),
        }));
        wrapped(TtsStateEvent::idle(&meta));

        let events = seen.lock().expect("锁");
        assert_eq!(events.len(), 4);
        assert_eq!(events[2].phase, "idle");
        assert_eq!(events[3].phase, "error");
        assert_eq!(events[3].code.as_deref(), Some("natural_fallback"));
        assert!(events[3]
            .message
            .as_deref()
            .is_some_and(|m| m.contains("模型未下载")));

        let stale_seen: Arc<std::sync::Mutex<Vec<TtsStateEvent>>> =
            Arc::new(std::sync::Mutex::new(Vec::new()));
        let stale_captured = stale_seen.clone();
        let stale_base: EventSink = Arc::new(move |event| {
            stale_captured.lock().expect("锁").push(event);
        });
        let stale = fallback_sink(
            stale_base,
            meta.clone(),
            "模型未下载".to_string(),
            epoch.wrapping_add(1),
        );
        stale(TtsStateEvent::idle(&meta));
        assert_eq!(stale_seen.lock().expect("锁").len(), 1);
    }
}
