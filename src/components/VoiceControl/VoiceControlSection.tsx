import { useEffect, useState } from "react";
import { Mic, TriangleAlert } from "lucide-react";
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

type HotkeyPreset = { shortcut: string; display: string; label: string };

/** 后端 vc_hotkey_get / vc_hotkey_set 的返回（camelCase 对齐） */
type HotkeyInfo = {
  shortcut: string;
  display: string;
  defaultShortcut: string;
  defaultDisplay: string;
  legacyShortcut: string;
  legacyDisplay: string;
  presets: HotkeyPreset[];
  isDefault: boolean;
  registered: boolean;
  error: string | null;
  warnings: string[];
};

/** 把键盘事件拼成与后端 Shortcut::from_str 兼容的组合字符串；
 *  纯修饰键按键返回 null（继续等主键），主键名用 KeyboardEvent.code
 *  （KeyQ / Digit1 / F5 / Space 等与后端 Code 名称一致）。 */
function comboFromKeyboardEvent(e: KeyboardEvent): string | null {
  if (["Control", "Alt", "Shift", "Meta", "OS", "AltGraph"].includes(e.key)) {
    return null;
  }
  if (!e.code) return null;
  const mods: string[] = [];
  if (e.shiftKey) mods.push("shift");
  if (e.ctrlKey) mods.push("control");
  if (e.altKey) mods.push("alt");
  if (e.metaKey) mods.push("super");
  return [...mods, e.code].join("+");
}

function isHotkeyInfo(v: unknown): v is HotkeyInfo {
  return (
    !!v &&
    typeof v === "object" &&
    "shortcut" in v &&
    "display" in v &&
    Array.isArray((v as { presets?: unknown }).presets)
  );
}

/** 设置页「语音操控」分区：功能开关（关掉胶囊即退出）+ 按住说话热键 +
 *  语音内核（模型下载）+ 前置状态（UI 总开关 / 麦克风权限）+ 口径说明。 */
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
  const [hotkey, setHotkey] = useState<HotkeyInfo | null>(null);
  const [hotkeyBusy, setHotkeyBusy] = useState(false);
  const [hotkeyError, setHotkeyError] = useState("");
  const [recordingHotkey, setRecordingHotkey] = useState(false);
  const [autoCollapse, setAutoCollapse] = useState<boolean | null>(null);
  const [autoCollapseBusy, setAutoCollapseBusy] = useState(false);
  const [autoCollapseError, setAutoCollapseError] = useState("");

  const refreshHotkey = async () => {
    try {
      const info = await invoke<HotkeyInfo>("vc_hotkey_get");
      if (isHotkeyInfo(info)) setHotkey(info);
    } catch (e) {
      handleCommandError(e, "vc_hotkey_get", { silent: true });
    }
  };

  const refreshAutoCollapse = async () => {
    try {
      const enabled = await invoke<unknown>("vc_auto_collapse_get");
      if (typeof enabled === "boolean") setAutoCollapse(enabled);
    } catch (e) {
      handleCommandError(e, "vc_auto_collapse_get", { silent: true });
    }
  };

  const toggleAutoCollapse = async () => {
    if (autoCollapse === null) return;
    setAutoCollapseBusy(true);
    setAutoCollapseError("");
    try {
      const next = await invoke<unknown>("vc_auto_collapse_set", {
        enabled: !autoCollapse,
      });
      if (typeof next === "boolean") setAutoCollapse(next);
    } catch (e) {
      setAutoCollapseError(formatCommandError(e));
    } finally {
      setAutoCollapseBusy(false);
    }
  };

  const applyHotkey = async (shortcut: string) => {
    setHotkeyBusy(true);
    setHotkeyError("");
    try {
      const next = await invoke<HotkeyInfo>("vc_hotkey_set", { shortcut });
      if (isHotkeyInfo(next)) setHotkey(next);
      setRecordingHotkey(false);
    } catch (e) {
      setHotkeyError(formatCommandError(e));
    } finally {
      setHotkeyBusy(false);
    }
  };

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
    void refreshAutoCollapse();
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

  // 热键状态随开关变化刷新（开启后后端注册热键；注册失败时 error 可见）
  useEffect(() => {
    void refreshHotkey();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [vcEnabled]);

  // 录制态：捕获窗口级按键组合交给后端校验，Esc 退出录制
  useEffect(() => {
    if (!recordingHotkey) return;
    const onKeyDown = (e: KeyboardEvent) => {
      e.preventDefault();
      e.stopPropagation();
      if (e.key === "Escape" && !e.ctrlKey && !e.altKey && !e.metaKey && !e.shiftKey) {
        setRecordingHotkey(false);
        return;
      }
      if (e.repeat || hotkeyBusy) return;
      const combo = comboFromKeyboardEvent(e);
      if (!combo) return;
      void applyHotkey(combo);
    };
    const onBlur = () => setRecordingHotkey(false);
    window.addEventListener("keydown", onKeyDown, true);
    window.addEventListener("blur", onBlur);
    return () => {
      window.removeEventListener("keydown", onKeyDown, true);
      window.removeEventListener("blur", onBlur);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [recordingHotkey, hotkeyBusy]);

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
              按住热键（当前{" "}
              {hotkey ? hotkey.display : "键位见下方热键卡片"}）对前台应用说话，
              机器人读取该窗口的界面内容并替你点击、输入。发送、支付、删除类动作
              每次都会弹窗确认；桌面右下角会出现语音胶囊浮窗，关闭本开关胶囊即退出。
              默认关闭。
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
        <div className="flex items-start justify-between gap-4">
          <div>
            <p className="text-sm font-medium text-[var(--t2)]">
              按住说话热键
            </p>
            <p className="mt-1 text-xs leading-5 text-[var(--t5)]">
              两键组合：一个修饰键 + 一个主键；旧三键保留为兼容预设。默认键位避开
              macOS / Windows 系统快捷键；应用级冲突无法穷举，注册失败会保留旧键位。
            </p>
          </div>
          <div className="flex shrink-0 items-center gap-2">
            {hotkey && (
              <kbd className="nm-inset rounded px-2 py-1 text-sm font-medium text-[var(--t1)]">
                {hotkey.display}
              </kbd>
            )}
            <button
              className="btn-sm-action nm-outset"
              onClick={() => {
                setHotkeyError("");
                setRecordingHotkey((r) => !r);
              }}
              disabled={hotkeyBusy}
            >
              {recordingHotkey ? "取消" : "修改"}
            </button>
          </div>
        </div>

        {recordingHotkey && (
          <p className="text-xs leading-5 text-[var(--t4)]" role="status">
            请直接按下新的组合键（例如 Ctrl/⌘ + 字母）；只按修饰键会继续等待，
            Esc 取消录入。
          </p>
        )}

        {hotkey ? (
          <>
            <div className="flex flex-wrap items-center gap-1.5">
              {hotkey.presets.map((p) => {
                const active = p.shortcut === hotkey.shortcut;
                return (
                  <button
                    key={p.shortcut}
                    className={`btn-sm-action ${active ? "nm-inset" : "nm-outset"}`}
                    onClick={() => void applyHotkey(p.shortcut)}
                    disabled={hotkeyBusy || active}
                    title={p.label}
                  >
                    {p.display}
                    {active ? " · 当前" : ""}
                  </button>
                );
              })}
              <button
                className="btn-sm-action nm-outset"
                onClick={() => void applyHotkey(hotkey.defaultShortcut)}
                disabled={hotkeyBusy || hotkey.isDefault}
              >
                恢复默认（{hotkey.defaultDisplay}）
              </button>
            </div>
            <div className="space-y-1 text-xs">
              {vcEnabled && hotkey.registered && !hotkey.error && (
                <p className="text-[var(--t5)]">
                  状态：已注册（按住说话、松开识别并发送到当前会话）
                </p>
              )}
              {!vcEnabled && (
                <p className="text-[var(--t5)]">
                  状态：功能关闭时不占用热键，开启后自动注册
                </p>
              )}
              {vcEnabled && !hotkey.registered && !hotkey.error && (
                <p className="text-[var(--t5)]">
                  状态：尚未注册（可改键重试，或关闭后重新开启）
                </p>
              )}
              {hotkey.warnings.map((w) => (
                <p key={w} className="flex items-start gap-1 leading-5 text-[var(--t5)]">
                  <TriangleAlert size={12} aria-hidden className="mt-1 shrink-0" />
                  <span>{w}</span>
                </p>
              ))}
            </div>
          </>
        ) : (
          <p className="text-xs text-[var(--t5)]">读取热键设置中…</p>
        )}

        {hotkey?.error && (
          <p className="text-xs leading-5 text-[var(--t5)]" role="alert">
            热键被占用或注册失败：{hotkey.error}
          </p>
        )}
        {hotkeyError && (
          <p className="text-xs leading-5 text-[var(--t5)]" role="alert">
            {hotkeyError}
          </p>
        )}
      </div>

      <div className="nm-card space-y-3 p-4">
        <div className="flex items-start justify-between gap-4">
          <div>
            <p className="text-sm font-medium text-[var(--t2)]">
              完成后自动收起
            </p>
            <p className="mt-1 text-xs leading-5 text-[var(--t5)]">
              语音回复完成后，浮窗在 3 秒后自动收起回待命圆钮；默认关闭。
              错误提示卡片不会自动收起。
            </p>
          </div>
          <button
            type="button"
            aria-label="完成后自动收起"
            aria-pressed={autoCollapse === true}
            className={`btn-sm-action shrink-0 ${
              autoCollapse ? "nm-inset" : "nm-outset"
            }`}
            onClick={() => void toggleAutoCollapse()}
            disabled={autoCollapse === null || autoCollapseBusy}
          >
            {autoCollapse === null
              ? "…"
              : autoCollapseBusy
                ? "…"
                : autoCollapse
                  ? "已开启"
                  : "已关闭"}
          </button>
        </div>
        {autoCollapseError && (
          <p className="text-xs leading-5 text-[var(--t5)]" role="alert">
            {autoCollapseError}
          </p>
        )}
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
