import { useEffect, useState } from "react";
import { Mic } from "lucide-react";
import { invoke } from "@tauri-apps/api/core";
import { useTauriListen } from "../../lib/useTauriListen";
import { handleCommandError, formatCommandError } from "../../lib/errorHandler";

/** 后端 vc_model_status 的返回（camelCase 对齐） */
type ModelStatus = {
  silero: boolean;
  sensevoice: boolean;
  sensevoiceTokens: boolean;
  ready: boolean;
};

/** 后端 MicPermission 的线协议（snake_case） */
type MicPermission = "granted" | "denied" | "restricted" | "not_determined";

const MODEL_ROWS: { key: string; label: string; size: string }[] = [
  { key: "silero", label: "语音活动检测（Silero VAD）", size: "约 1.2MB" },
  { key: "sensevoice", label: "语音识别（SenseVoice-Small int8）", size: "约 239MB" },
  { key: "sensevoice_tokens", label: "识别词表（tokens.txt）", size: "约 0.3MB" },
];

const MIC_TAGS: Record<Exclude<MicPermission, "granted">, string> = {
  not_determined: "未授权",
  denied: "已拒绝",
  restricted: "受限",
};

type Progress = { file: string; got: number; total: number };

/** 设置页「语音操控」分区：功能开关（关掉胶囊即退出）+ 语音内核（模型下载）+
 *  前置状态（UI 总开关 / 麦克风权限）+ 口径说明。热键 / 遮蔽名单 / 操控模型 /
 *  诊断随内核收尾批次补全。 */
export function VoiceControlSection({
  vcEnabled,
  vcBusy,
  uiEnabled,
  onToggle,
}: {
  vcEnabled: boolean;
  vcBusy: boolean;
  /** UI 自动化总开关（语音操控的执行前置；这里只展示状态与指引） */
  uiEnabled: boolean;
  onToggle: () => void;
}) {
  const [status, setStatus] = useState<ModelStatus | null>(null);
  const [progress, setProgress] = useState<Progress | null>(null);
  const [downloading, setDownloading] = useState<string | null>(null);
  const [error, setError] = useState("");
  const [mic, setMic] = useState<MicPermission | null>(null);
  const [micBusy, setMicBusy] = useState(false);
  const [micError, setMicError] = useState("");

  const refresh = async () => {
    try {
      setStatus(await invoke<ModelStatus>("vc_model_status"));
    } catch (e) {
      handleCommandError(e, "vc_model_status", { silent: true });
    }
  };

  const refreshMic = async () => {
    try {
      setMic(await invoke<MicPermission>("vc_mic_permission"));
    } catch (e) {
      handleCommandError(e, "vc_mic_permission", { silent: true });
    }
  };

  const requestMic = async () => {
    setMicBusy(true);
    setMicError("");
    try {
      setMic(await invoke<MicPermission>("vc_request_mic_permission"));
    } catch (e) {
      setMicError(formatCommandError(e));
    } finally {
      setMicBusy(false);
    }
  };

  const openMicSettings = async () => {
    setMicError("");
    try {
      await invoke("vc_open_mic_settings");
    } catch (e) {
      setMicError(formatCommandError(e));
    }
  };

  useEffect(() => {
    void refresh();
    void refreshMic();
    // 去系统设置勾选后切回本窗口即刷新授权态，不用重进设置页
    const onFocus = () => {
      void refreshMic();
    };
    window.addEventListener("focus", onFocus);
    return () => window.removeEventListener("focus", onFocus);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // 开关从关到开且尚未决定：立即拉起系统授权弹窗（已决定态后端直接回当前值，不弹）
  useEffect(() => {
    if (vcEnabled && mic === "not_determined") void requestMic();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [vcEnabled, mic]);

  useTauriListen<Progress>("vc-model-progress", (p) => setProgress(p));

  const download = async (key: string) => {
    setDownloading(key);
    setError("");
    try {
      setStatus(await invoke<ModelStatus>("vc_model_download", { key }));
    } catch (e) {
      setError(formatCommandError(e));
    } finally {
      setDownloading(null);
      setProgress(null);
      void refresh();
    }
  };

  const pct =
    progress && progress.total > 0
      ? Math.min(100, Math.round((progress.got / progress.total) * 100))
      : null;

  return (
    <div className="space-y-4">
      <h2 className="text-lg font-semibold text-[var(--t1)]">语音操控</h2>

      <div className="nm-card space-y-4 p-4">
        <div className="flex items-start justify-between gap-4">
          <div>
            <p className="text-sm font-medium text-[var(--t2)]">
              开启语音操控
            </p>
            <p className="mt-1 text-xs leading-5 text-[var(--t5)]">
              按住热键（默认 ⌘/Ctrl+Alt+V）对前台应用说话，机器人读取该窗口的
              界面内容并替你点击、输入。发送、支付、删除类动作每次都会弹窗确认；
              桌面右下角会出现语音胶囊浮窗，关闭本开关胶囊即退出。默认关闭。
            </p>
          </div>
          <button
            className={`btn-sm-action shrink-0 ${
              vcEnabled ? "nm-inset" : "nm-outset"
            }`}
            onClick={onToggle}
            disabled={vcBusy}
          >
            {vcBusy ? "…" : vcEnabled ? "已开启" : "已关闭"}
          </button>
        </div>

        <div className="space-y-2 border-t border-[var(--edge)] pt-3">
          <div className="flex items-center gap-2 text-xs">
            <Mic size={14} aria-hidden className="text-[var(--t5)]" />
            <span className="text-[var(--t4)]">前置：允许机器人操作桌面界面</span>
            {uiEnabled ? (
              <span className="nm-tag">已开启</span>
            ) : (
              <span className="nm-tag" title="机器人分类里先开启它，语音操控才有可用的操作面">
                未开启——先到「机器人」分类开启
              </span>
            )}
          </div>

          <div className="flex flex-wrap items-center gap-2 text-xs">
            <Mic size={14} aria-hidden className="text-[var(--t5)]" />
            <span className="text-[var(--t4)]">麦克风权限</span>
            {mic === null ? (
              <span className="text-[var(--t5)]">检查中…</span>
            ) : mic === "granted" ? (
              <span className="nm-tag">已授权</span>
            ) : (
              <>
                <span className="nm-tag">{MIC_TAGS[mic]}</span>
                {mic === "not_determined" ? (
                  <button
                    className="btn-sm-action nm-outset"
                    onClick={() => void requestMic()}
                    disabled={micBusy}
                  >
                    {micBusy ? "等待系统弹窗…" : "授权麦克风"}
                  </button>
                ) : (
                  <button
                    className="btn-sm-action nm-outset"
                    onClick={() => void openMicSettings()}
                  >
                    去系统设置
                  </button>
                )}
              </>
            )}
          </div>
          {mic === "denied" && (
            <p className="text-[11px] leading-5 text-[var(--t5)]">
              到 系统设置 › 隐私与安全性 › 麦克风 重新勾选本应用；开发模式从终端
              或宿主应用启动时，权限记在启动它的应用名下。
            </p>
          )}
          {mic === "restricted" && (
            <p className="text-[11px] leading-5 text-[var(--t5)]">
              受系统策略限制，请检查 屏幕使用时间 › 内容与隐私访问限制 › 麦克风。
            </p>
          )}
          {micError && (
            <p className="text-xs text-[var(--t5)]" role="alert">
              {micError}
            </p>
          )}
        </div>
      </div>

      <div className="nm-card space-y-3 p-4">
        <p className="text-sm font-medium text-[var(--t2)]">语音内核（本地模型）</p>
        {!status && (
          <p className="text-xs text-[var(--t5)]" role="status">
            读取模型状态中…
          </p>
        )}
        {status && (
          <div className="space-y-2">
            {MODEL_ROWS.map(({ key, label, size }) => {
              const ready = status[key as keyof ModelStatus] === true;
              const isDownloading = downloading === key;
              return (
                <div
                  key={key}
                  className="flex items-center justify-between gap-3 text-xs"
                >
                  <span className="text-[var(--t4)]">
                    {label}
                    <span className="ml-1 text-[var(--t6)]">（{size}）</span>
                  </span>
                  {ready ? (
                    <span className="nm-tag">已就绪</span>
                  ) : (
                    <button
                      className="btn-sm-action nm-outset"
                      onClick={() => void download(key)}
                      disabled={downloading !== null}
                    >
                      {isDownloading ? "下载中" : "下载"}
                    </button>
                  )}
                </div>
              );
            })}
            {downloading !== null && progress && (
              <div
                className="space-y-1"
                role="progressbar"
                aria-valuenow={pct ?? 0}
                aria-valuemin={0}
                aria-valuemax={100}
              >
                <div className="flex items-center gap-2 text-[var(--t5)]">
                  <span>
                    下载中 {pct}%（
                    {(progress.got / 1024 / 1024).toFixed(1)}M/
                    {(progress.total / 1024 / 1024).toFixed(1)}M）
                  </span>
                </div>
                <div className="h-1.5 w-full overflow-hidden rounded-full bg-[var(--inset-bg)]">
                  <div
                    className="h-full bg-[var(--brand)] transition-all duration-[var(--dur-card)] ease-[var(--ease-out)]"
                    style={{ width: `${pct ?? 0}%` }}
                  />
                </div>
              </div>
            )}
            {status.ready && (
              <p className="text-xs text-[var(--t5)]">
                模型就绪。开启语音操控并授予麦克风权限后，按住热键即可说话。
              </p>
            )}
            {error && (
              <p className="text-xs text-[var(--t5)]" role="alert">
                {error}
              </p>
            )}
          </div>
        )}
      </div>

      <div className="nm-card p-4 text-xs leading-5 text-[var(--t5)]">
        <p className="font-medium text-[var(--t4)]">口径说明</p>
        <p className="mt-1">
          识别全程本地推理、不出本机（模型经镜像源下载一次）。只看前台应用窗口；
          遮蔽名单、操控模型与诊断随内核收尾批次提供。识别文本落在聊天会话里
          （与打字消息同等对待），发给模型的窗口截图只在内存；动作留痕截图可一键清除。
          审计只记动作元数据，不记识别文本。
        </p>
      </div>
    </div>
  );
}
