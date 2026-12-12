/** 设置页「通用」分区的首启检查卡：权限/模型/API Key 五项状态 + 授权路径。
 *
 *  挂载即拉 onboarding_probe（后端三项：辅助功能/屏幕录制/模型目录）+ 前端
 *  插件自查通知授权；API Key 状态来自 bot_get_config 的 hasApiKey（keyring
 *  探测已在配置读取链做过，这里不重复碰钥匙串）。
 *  「知道了」落 localStorage（一次性引导，不反复打扰）。
 */
import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { isPermissionGranted, requestPermission } from "@tauri-apps/plugin-notification";
import { Check, CircleAlert } from "lucide-react";

const DISMISSED_KEY = "wmessage-onboarding-dismissed";

type Probe = {
  accessibility: boolean;
  screenRecording: boolean;
  modelDir: boolean;
};

function Row({ label, ok, hint }: { label: string; ok: boolean; hint?: string }) {
  return (
    <div className="flex items-start gap-2 py-1">
      {ok ? (
        <Check size={14} className="mt-0.5 shrink-0 text-[var(--ok, #3a9)]" aria-hidden />
      ) : (
        <CircleAlert size={14} className="mt-0.5 shrink-0 text-[var(--danger)]" aria-hidden />
      )}
      <div className="min-w-0">
        <p className="text-xs text-[var(--t2)]">
          {label}
          {ok ? "（就绪）" : "（未就绪）"}
        </p>
        {!ok && hint && <p className="mt-0.5 text-[11px] text-[var(--t5)]">{hint}</p>}
      </div>
    </div>
  );
}

export function OnboardingCard({ hasApiKey }: { hasApiKey: boolean }) {
  const [dismissed, setDismissed] = useState(
    () => localStorage.getItem(DISMISSED_KEY) === "1",
  );
  const [probe, setProbe] = useState<Probe | null>(null);
  const [notifyOk, setNotifyOk] = useState(true);

  useEffect(() => {
    let alive = true;
    Promise.resolve(invoke<Probe>("onboarding_probe"))
      .then((p) => {
        if (alive) setProbe(p);
      })
      .catch(() => {});
    (async () => {
      try {
        if (!(await isPermissionGranted())) {
          const perm = await requestPermission();
          if (alive) setNotifyOk(perm === "granted");
        } else if (alive) {
          setNotifyOk(true);
        }
      } catch {
        if (alive) setNotifyOk(false);
      }
    })();
    return () => {
      alive = false;
    };
  }, []);

  if (dismissed) return null;
  const allOk =
    !!probe &&
    probe.accessibility &&
    probe.screenRecording &&
    probe.modelDir &&
    notifyOk &&
    hasApiKey;

  return (
    <div className="nm-card p-5" aria-label="首次使用检查">
      <div className="flex items-center justify-between">
        <h2 className="text-lg font-semibold text-[var(--t1)]">首次使用检查</h2>
        <button
          className="nm-icon-btn h-6 w-6"
          aria-label="关闭首次使用检查"
          onClick={() => {
            localStorage.setItem(DISMISSED_KEY, "1");
            setDismissed(true);
          }}
        >
          知道了
        </button>
      </div>
      <p className="mt-1 text-xs text-[var(--t5)]">
        {allOk
          ? "全部就绪。这张卡不会再出现。"
          : "以下几项未就绪的功能会静默失效——按提示授权或配置后重进设置页看状态。"}
      </p>
      <div className="mt-2">
        <Row
          label="系统通知"
          ok={notifyOk}
          hint="系统设置 → 通知里允许本应用；未授权时提醒与截止通知静默失败"
        />
        <Row
          label="辅助功能权限"
          ok={!!probe?.accessibility}
          hint="系统设置 → 隐私与安全性 → 辅助功能里勾选本应用；未授权时桌面 UI 自动化不可用"
        />
        <Row
          label="屏幕录制权限"
          ok={!!probe?.screenRecording}
          hint="同在隐私与安全性里勾选；未授权时截图工具拿到的是壁纸而非屏幕内容"
        />
        <Row
          label="模型 API Key"
          ok={hasApiKey}
          hint="设置页 → 机器人 → API 设置里填入模型厂商的 API Key"
        />
        <Row
          label="语义记忆模型目录"
          ok={!!probe?.modelDir}
          hint="模型目录缺失时语义检索自动降级为关键词匹配（通知中心会有一条告警）"
        />
      </div>
    </div>
  );
}
