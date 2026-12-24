//! 麦克风权限（macOS TCC）：查询授权态、拉起系统授权弹窗、跳转系统设置。
//!
//! 显式走 AVFoundation 而不是等 cpal 建流时隐式触发：隐式触发只在真正
//! 建输入流那一刻才弹窗，被拒后调用方只拿到一句底层建流错误，设置页没有
//! 状态可看也没有重试入口。设计 §7.3 要求「首次开启：打开开关 → 二次确认 →
//! 权限引导」，所以授权态与请求都要能单独查询与触发。
//!
//! 非 macOS 没有 TCC 式单列麦克风权限：状态按已授权处理，采集失败由建流
//! 错误如实上报（不在这里假装未授权）。

use crate::error::{CommandError, CommandResult};

/// 麦克风授权态（线协议 snake_case：granted / denied / restricted / not_determined）
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MicPermission {
    Granted,
    Denied,
    Restricted,
    NotDetermined,
}

/// 等待用户在系统授权框上做选择的上限（秒）：超时按当前态返回，
/// 不把阻塞线程永久挂在一个可能被用户晾着的弹窗上。
const REQUEST_TIMEOUT_SECS: u64 = 120;

#[cfg(target_os = "macos")]
fn from_av_status(status: objc2_av_foundation::AVAuthorizationStatus) -> MicPermission {
    use objc2_av_foundation::AVAuthorizationStatus as S;
    if status == S::Authorized {
        MicPermission::Granted
    } else if status == S::Denied {
        MicPermission::Denied
    } else if status == S::Restricted {
        MicPermission::Restricted
    } else {
        MicPermission::NotDetermined
    }
}

/// 当前授权态（纯查询，不弹窗）
pub(crate) fn current() -> MicPermission {
    #[cfg(target_os = "macos")]
    {
        use objc2_av_foundation::{AVCaptureDevice, AVMediaTypeAudio};
        // SAFETY: 读系统提供的静态常量；类方法纯查询，无对象所有权转移。
        let status = unsafe {
            let media = AVMediaTypeAudio.expect("AVMediaTypeAudio 为系统常量");
            AVCaptureDevice::authorizationStatusForMediaType(media)
        };
        from_av_status(status)
    }
    #[cfg(not(target_os = "macos"))]
    {
        MicPermission::Granted
    }
}

/// 请求麦克风授权：仅未决定态会弹系统框；已授权 / 已拒绝 / 受限直接返回
/// 当前态（系统不会二次弹窗）。阻塞等待用户选择（最长 REQUEST_TIMEOUT_SECS），
/// 调用方必须放在阻塞线程里。
pub(crate) fn request() -> MicPermission {
    let before = current();
    if before != MicPermission::NotDetermined {
        return before;
    }
    #[cfg(target_os = "macos")]
    {
        use objc2_av_foundation::{AVCaptureDevice, AVMediaTypeAudio};
        let (tx, rx) = std::sync::mpsc::channel::<bool>();
        let block: block2::RcBlock<dyn Fn(objc2::runtime::Bool)> =
            block2::RcBlock::new(move |granted: objc2::runtime::Bool| {
                let _ = tx.send(granted.as_bool());
            });
        // SAFETY: 读系统提供的静态常量；block 在调用期间存活（框架拷贝持有），
        // 完成回调在任意队列上经 channel 回传。
        unsafe {
            let media = AVMediaTypeAudio.expect("AVMediaTypeAudio 为系统常量");
            AVCaptureDevice::requestAccessForMediaType_completionHandler(media, &block);
        }
        match rx.recv_timeout(std::time::Duration::from_secs(REQUEST_TIMEOUT_SECS)) {
            Ok(true) => MicPermission::Granted,
            Ok(false) => current(),
            Err(_) => {
                log::warn!(
                    target: "voice::permission",
                    "等待麦克风授权结果超过 {REQUEST_TIMEOUT_SECS}s，按当前态返回"
                );
                current()
            }
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        before
    }
}

/// 可执行文件是否在 .app 包内：决定 TCC 权限归属——打包版归本应用，
/// `tauri dev` 从终端拉起时归终端，系统设置里要勾选的名字不同。
pub(crate) fn is_bundled_path(exe: &std::path::Path) -> bool {
    exe.to_string_lossy().contains(".app/Contents/MacOS/")
}

pub(crate) fn is_bundled() -> bool {
    std::env::current_exe()
        .map(|p| is_bundled_path(&p))
        .unwrap_or(false)
}

/// 前置失败 / 状态提示文案（胶囊错误态与设置页共用口径）
pub(crate) fn hint_for(perm: MicPermission, bundled: bool) -> String {
    match perm {
        MicPermission::Granted => String::new(),
        MicPermission::NotDetermined => {
            "尚未授予麦克风权限：请到 设置 › 语音操控 点「授权麦克风」".into()
        }
        MicPermission::Denied => {
            let target = if bundled {
                "wmessage"
            } else {
                "启动本应用的终端/宿主应用（如 zcode / Terminal）"
            };
            format!(
                "麦克风权限被拒绝：请到 系统设置 › 隐私与安全性 › 麦克风 勾选「{target}」后重试"
            )
        }
        MicPermission::Restricted => {
            "麦克风权限受系统策略限制：请检查 屏幕使用时间 › 内容与隐私访问限制 › 麦克风".into()
        }
    }
}

/// 麦克风授权态（设置页状态行与按下热键的前置）
#[tauri::command]
pub async fn vc_mic_permission() -> MicPermission {
    current()
}

/// 拉起系统麦克风授权弹窗（未决定态才弹；已决定直接回当前态）
#[tauri::command]
pub async fn vc_request_mic_permission() -> CommandResult<MicPermission> {
    tauri::async_runtime::spawn_blocking(request)
        .await
        .map_err(|e| CommandError::Internal(format!("麦克风授权请求任务失败：{e}")))
}

/// 跳转系统麦克风权限设置页
#[tauri::command]
pub async fn vc_open_mic_settings() -> CommandResult<()> {
    tauri::async_runtime::spawn_blocking(open_system_settings)
        .await
        .map_err(|e| CommandError::Internal(format!("打开麦克风设置任务失败：{e}")))?
}

fn open_system_settings() -> CommandResult<()> {
    #[cfg(target_os = "macos")]
    let status = std::process::Command::new("open")
        .arg("x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone")
        .status();
    #[cfg(target_os = "windows")]
    let status = crate::bot::procs::silent_cmd("cmd")
        .args(["/C", "start", "", "ms-settings:privacy-microphone"])
        .status();
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        return Err(CommandError::Internal(
            "当前系统不支持跳转麦克风权限设置".into(),
        ));
    }
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    {
        let status = status
            .map_err(|e| CommandError::IoError(format!("打开系统麦克风权限设置失败：{e}")))?;
        if !status.success() {
            return Err(CommandError::IoError(format!(
                "打开系统麦克风权限设置失败（退出码 {status}）"
            )));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn permission_serializes_as_snake_case() {
        assert_eq!(
            serde_json::to_string(&MicPermission::Granted).expect("序列化"),
            "\"granted\""
        );
        assert_eq!(
            serde_json::to_string(&MicPermission::Denied).expect("序列化"),
            "\"denied\""
        );
        assert_eq!(
            serde_json::to_string(&MicPermission::Restricted).expect("序列化"),
            "\"restricted\""
        );
        assert_eq!(
            serde_json::to_string(&MicPermission::NotDetermined).expect("序列化"),
            "\"not_determined\""
        );
    }

    #[test]
    fn bundled_detection_follows_app_bundle_layout() {
        assert!(is_bundled_path(std::path::Path::new(
            "/Applications/wmessage.app/Contents/MacOS/wmessage"
        )));
        assert!(!is_bundled_path(std::path::Path::new(
            "/Users/someone/Projects/wmessage/src-tauri/target/debug/wmessage"
        )));
    }

    #[test]
    fn hint_texts_give_actionable_paths() {
        assert!(hint_for(MicPermission::Granted, true).is_empty());
        let not_determined = hint_for(MicPermission::NotDetermined, true);
        assert!(not_determined.contains("授权麦克风"), "{not_determined}");
        let bundled_denied = hint_for(MicPermission::Denied, true);
        assert!(bundled_denied.contains("「wmessage」"), "{bundled_denied}");
        assert!(bundled_denied.contains("隐私与安全性"));
        let dev_denied = hint_for(MicPermission::Denied, false);
        assert!(dev_denied.contains("终端"), "{dev_denied}");
        let restricted = hint_for(MicPermission::Restricted, true);
        assert!(restricted.contains("屏幕使用时间"), "{restricted}");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn av_authorization_status_maps_all_four_states() {
        use objc2_av_foundation::AVAuthorizationStatus as S;
        assert_eq!(from_av_status(S::Authorized), MicPermission::Granted);
        assert_eq!(from_av_status(S::Denied), MicPermission::Denied);
        assert_eq!(from_av_status(S::Restricted), MicPermission::Restricted);
        assert_eq!(
            from_av_status(S::NotDetermined),
            MicPermission::NotDetermined
        );
        assert_eq!(
            from_av_status(S(99)),
            MicPermission::NotDetermined,
            "未知状态按未决定处理：宁可多给一次授权入口，不误报已授权"
        );
    }
}
