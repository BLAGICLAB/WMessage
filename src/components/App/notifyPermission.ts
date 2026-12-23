/** 启动时系统通知授权检查：未授权时通知会静默失败，转服务告警让用户知道原因。
 *
 *  平台差异：macOS 必须显式授权（UNUserNotificationCenter），未授权时通知静默失败，
 *  且未签名/开发构建可能不弹横幅（系统限制）；Windows 的 toast 无需此授权流程
 *  （requestPermission 直接 granted），但会被「专注助手/勿扰」抑制、数秒后自动收入
 *  通知中心——两平台系统行为差异，代码层面统一走插件 API。
 */
import { invoke } from "@tauri-apps/api/core";
import {
  isPermissionGranted,
  requestPermission,
} from "@tauri-apps/plugin-notification";

export async function ensureNotifyPermission(): Promise<void> {
  try {
    if (!(await isPermissionGranted())) {
      const perm = await requestPermission();
      // 未授权 = 提醒/截止通知会静默失败——转服务告警让用户知道为什么
      //（此前只留 console 痕迹，用户以为功能坏了）；告警失败再回退 console
      if (perm !== "granted") {
        await invoke("frontend_service_alert", {
          title: "系统通知未授权",
          body: "提醒与任务截止通知将静默失败。请在系统设置 → 通知里允许本应用，重启应用后生效。",
        });
      }
    }
  } catch (e) {
    // 授权流程失败只留 console 痕迹：通知是增强功能，不打扰主流程
    console.error("[notify] requestPermission failed", e);
  }
}
