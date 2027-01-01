import { useEffect, useState } from "react";
import { Check, Mic, Monitor, TriangleAlert } from "lucide-react";
import { invoke } from "@tauri-apps/api/core";
import { useTauriListen } from "../../lib/useTauriListen";
import { handleCommandError } from "../../lib/errorHandler";
import { formatBytes } from "../../format";

import {
  MODEL_ROWS,
  MIC_TAGS,
  isShotsInfo,
  normalizeVoiceModelInfo,
  isProbeResult,
  isVcDiagnostics,
  formatDiagnostics,
  errorText,
  comboFromKeyboardEvent,
  isHotkeyInfo,
  STATUS_SLOT,
  STATUS_SLOT_OK,
} from "./voiceControlModel";
import type {
  ModelStatus,
  ModelKey,
  MicPermission,
  ModelRow,
  Progress,
  ShotsInfo,
  VoiceModelInfo,
  ProbeResult,
  HotkeyInfo,
  VcDiagnostics,
} from "./voiceControlModel";
import { TtsSettingsCard } from "./TtsSettingsCard";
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
  const [statusError, setStatusError] = useState("");
  const [progress, setProgress] = useState<Progress | null>(null);
  const [downloading, setDownloading] = useState<ModelKey | null>(null);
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
  const [mouseAutoApprove, setMouseAutoApprove] = useState<boolean | null>(null);
  const [mouseAutoApproveBusy, setMouseAutoApproveBusy] = useState(false);
  const [mouseAutoApproveError, setMouseAutoApproveError] = useState("");
  const [blocklist, setBlocklist] = useState<string[]>([]);
  const [blocklistText, setBlocklistText] = useState("");
  const [blocklistBusy, setBlocklistBusy] = useState(false);
  const [blocklistMsg, setBlocklistMsg] = useState("");
  const [blocklistError, setBlocklistError] = useState("");
  const [blocklistLoaded, setBlocklistLoaded] = useState(false);
  const [shotsInfo, setShotsInfo] = useState<ShotsInfo | null>(null);
  const [shotsBusy, setShotsBusy] = useState(false);
  const [shotsMsg, setShotsMsg] = useState("");
  const [shotsError, setShotsError] = useState("");
  const [modelInfo, setModelInfo] = useState<VoiceModelInfo | null>(null);
  const [modelBusy, setModelBusy] = useState(false);
  const [modelError, setModelError] = useState("");
  const [probeBusy, setProbeBusy] = useState(false);
  const [probeError, setProbeError] = useState("");
  const [probeResult, setProbeResult] = useState<ProbeResult | null>(null);
  const [diagnostics, setDiagnostics] = useState<VcDiagnostics | null>(null);
  const [diagnosticsError, setDiagnosticsError] = useState("");

  const refreshBlocklist = async (): Promise<boolean> => {
    try {
      const apps = await invoke<unknown>("vc_blocklist_get");
      if (!Array.isArray(apps)) {
        setBlocklistLoaded(false);
        setBlocklistError("读取遮蔽名单失败：返回格式异常，请重试");
        return false;
      }
      const list = apps.filter((x): x is string => typeof x === "string");
      setBlocklist(list);
      setBlocklistText(list.join("\n"));
      setBlocklistError("");
      setBlocklistLoaded(true);
      return true;
    } catch (e) {
      setBlocklistLoaded(false);
      setBlocklistError(errorText(e, "读取遮蔽名单失败，请重试"));
      return false;
    }
  };

  const saveBlocklist = async () => {
    setBlocklistBusy(true);
    setBlocklistError("");
    setBlocklistMsg("");
    try {
      const apps = blocklistText
        .split(/\r?\n/)
        .map((name) => name.trim())
        .filter((name) => name.length > 0);
      const saved = await invoke<unknown>("vc_blocklist_set", { apps });
      const list = Array.isArray(saved)
        ? saved.filter((x): x is string => typeof x === "string")
        : apps;
      setBlocklist(list);
      setBlocklistText(list.join("\n"));
      setBlocklistError("");
      setBlocklistLoaded(true);
      setBlocklistMsg("已保存");
    } catch (e) {
      setBlocklistError(errorText(e, "保存遮蔽名单失败，请重试"));
    } finally {
      setBlocklistBusy(false);
    }
  };

  const refreshShots = async (): Promise<boolean> => {
    try {
      const info = await invoke<unknown>("vc_trace_shots_info");
      if (!isShotsInfo(info)) {
        setShotsError("统计留痕截图失败：返回格式异常，请重试");
        return false;
      }
      setShotsInfo(info);
      setShotsError("");
      return true;
    } catch (e) {
      setShotsError(errorText(e, "统计留痕截图失败，请重试"));
      return false;
    }
  };

  const clearShots = async () => {
    setShotsBusy(true);
    setShotsError("");
    setShotsMsg("");
    try {
      const removed = await invoke<unknown>("vc_trace_shots_clear");
      const count = typeof removed === "number" ? removed : null;
      const refreshed = await refreshShots();
      if (count === null) {
        setShotsError("清除结果未知，请重试刷新统计");
      } else if (!refreshed) {
        setShotsError(`已清除 ${count} 张，但刷新统计失败，请重试`);
      } else {
        setShotsMsg(`已清除 ${count} 张留痕截图`);
      }
    } catch (e) {
      setShotsError(errorText(e, "清除留痕截图失败，请重试"));
    } finally {
      setShotsBusy(false);
    }
  };

  const refreshVoiceModel = async (): Promise<boolean> => {
    try {
      const raw = await invoke<unknown>("vc_voice_model_get");
      const info = normalizeVoiceModelInfo(raw);
      if (info) {
        setModelInfo(info);
      } else {
        // 返回形状异常时按空选项兜底，避免单卡异常拖垮整个设置分区
        setModelInfo({ current: null, options: [] });
      }
      setModelError("");
      return true;
    } catch (e) {
      setModelInfo(null);
      setModelError(errorText(e, "读取操控模型设置失败，请重试"));
      return false;
    }
  };

  const changeVoiceModel = async (entryId: string) => {
    setModelBusy(true);
    setModelError("");
    setProbeResult(null);
    setProbeError("");
    try {
      const next = await invoke<unknown>("vc_voice_model_set", {
        entryId: entryId || null,
      });
      const current =
        typeof next === "string" && next.trim().length > 0 ? next : null;
      setModelInfo((prev) =>
        prev ? { ...prev, current } : { current, options: [] },
      );
    } catch (e) {
      setModelError(errorText(e, "保存操控模型失败，请重试"));
    } finally {
      setModelBusy(false);
    }
  };

  const runProbe = async () => {
    if (!modelInfo) return;
    setProbeBusy(true);
    setProbeError("");
    setProbeResult(null);
    try {
      const raw = await invoke<unknown>("vc_probe_model", {
        modelId: modelInfo.current ?? null,
        force: true,
      });
      if (isProbeResult(raw)) {
        setProbeResult(raw);
      } else {
        setProbeError("视觉探针返回格式异常，请重试");
      }
    } catch (e) {
      setProbeError(errorText(e, "视觉探针失败，请检查模型配置与网络后重试"));
    } finally {
      setProbeBusy(false);
    }
  };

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
      setAutoCollapseError(errorText(e, "保存失败，请重试"));
    } finally {
      setAutoCollapseBusy(false);
    }
  };

  const refreshMouseAutoApprove = async () => {
    try {
      const enabled = await invoke<unknown>("vc_mouse_auto_approve_get");
      if (typeof enabled === "boolean") setMouseAutoApprove(enabled);
    } catch (e) {
      handleCommandError(e, "vc_mouse_auto_approve_get", { silent: true });
    }
  };

  const toggleMouseAutoApprove = async () => {
    if (mouseAutoApprove === null) return;
    setMouseAutoApproveBusy(true);
    setMouseAutoApproveError("");
    try {
      const next = await invoke<unknown>("vc_mouse_auto_approve_set", {
        enabled: !mouseAutoApprove,
      });
      if (typeof next === "boolean") setMouseAutoApprove(next);
    } catch (e) {
      setMouseAutoApproveError(errorText(e, "保存失败，请重试"));
    } finally {
      setMouseAutoApproveBusy(false);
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
      setHotkeyError(errorText(e, "热键设置失败，请重试"));
    } finally {
      setHotkeyBusy(false);
    }
  };

  const refreshDiagnostics = async () => {
    try {
      const raw = await invoke<unknown>("vc_diagnostics_get");
      if (!isVcDiagnostics(raw)) {
        setDiagnostics(null);
        setDiagnosticsError("读取语音诊断失败：返回格式异常，请重试");
        return;
      }
      setDiagnostics(raw);
      setDiagnosticsError("");
    } catch (e) {
      setDiagnostics(null);
      setDiagnosticsError(errorText(e, "读取语音诊断失败，请重试"));
    }
  };

  const refreshStatus = async () => {
    try {
      setStatus(await invoke<ModelStatus>("vc_model_status"));
      setStatusError("");
    } catch (e) {
      setStatusError(errorText(e, "读取模型状态失败"));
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
      setMicError(errorText(e, "请求麦克风权限失败，请重试"));
    } finally {
      setMicBusy(false);
    }
  };

  const openMicSettings = async () => {
    setMicError("");
    try {
      await invoke("vc_open_mic_settings");
    } catch (e) {
      setMicError(errorText(e, "打开系统设置失败，请手动前往"));
    }
  };

  useEffect(() => {
    void refreshStatus();
    void refreshMic();
    void refreshAutoCollapse();
    void refreshMouseAutoApprove();
    void refreshBlocklist();
    void refreshShots();
    void refreshVoiceModel();
    void refreshDiagnostics();
    // 去系统设置勾选后切回本窗口即刷新授权态，不用重进设置页
    const onFocus = () => {
      void refreshMic();
      void refreshDiagnostics();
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
    void refreshDiagnostics();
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

  const download = async (row: ModelRow) => {
    setDownloading(row.key);
    setProgress(null);
    setError("");
    try {
      setStatus(await invoke<ModelStatus>("vc_model_download", { key: row.downloadKey }));
    } catch (e) {
      setError(errorText(e, "模型下载失败，请检查网络后重试"));
    } finally {
      setDownloading(null);
      setProgress(null);
      void refreshStatus();
    }
  };

  const downloadingRow = MODEL_ROWS.find((row) => row.key === downloading) ?? null;
  const readyCount = status
    ? MODEL_ROWS.filter((row) => status[row.key]).length
    : 0;
  const pct =
    progress && progress.total > 0
      ? Math.min(100, Math.round((progress.got / progress.total) * 100))
      : null;

  return (
    <div className="space-y-4">
      <div className="nm-card p-5">
        <h2 className="text-lg font-semibold text-[var(--t1)]">语音操控</h2>
        <p className="mt-1 text-xs leading-5 text-[var(--t5)]">
          按住热键{hotkey ? `（当前 ${hotkey.display}）` : ""}对前台应用说话，
          机器人读取该窗口的界面内容并替你点击、输入。发送、支付、删除类动作
          默认会弹窗确认；屏幕右侧中间会出现语音胶囊浮窗，关闭本开关胶囊即退出。
          默认关闭。
        </p>

        <div className="mt-4 flex items-center justify-between gap-4">
          <p className="text-sm font-medium text-[var(--t2)]">开启语音操控</p>
          <button
            type="button"
            aria-pressed={vcEnabled}
            className={`btn-sm-action ${vcEnabled ? "nm-inset" : "nm-outset"}`}
            onClick={onToggle}
            disabled={vcBusy}
          >
            {vcBusy ? "…" : vcEnabled ? "已开启" : "已关闭"}
          </button>
        </div>

        <div className="mt-4 space-y-2.5 border-t border-[var(--edge)] pt-3">
          <div className="space-y-1">
            <div className="flex items-center justify-between gap-3">
              <span className="flex min-w-0 items-center gap-2 text-sm text-[var(--t4)]">
                <Monitor
                  size={15}
                  aria-hidden
                  className="shrink-0 text-[var(--t5)]"
                />
                <span className="min-w-0">允许机器人操作桌面界面</span>
              </span>
              <span
                className={
                  uiEnabled
                    ? STATUS_SLOT_OK
                    : `${STATUS_SLOT} text-[var(--t5)]`
                }
              >
                {uiEnabled ? "已开启" : "未开启"}
              </span>
            </div>
            {!uiEnabled && (
              <p className="pl-[23px] text-[11px] leading-5 text-[var(--t5)]">
                未开启——先到「机器人」分类开启「允许机器人操作桌面界面」，语音操控才有可用的操作面。
              </p>
            )}
          </div>

          <div className="space-y-1">
            <div className="flex items-center justify-between gap-3">
              <span className="flex min-w-0 items-center gap-2 text-sm text-[var(--t4)]">
                <Mic
                  size={15}
                  aria-hidden
                  className="shrink-0 text-[var(--t5)]"
                />
                <span className="min-w-0">麦克风权限</span>
                {mic && mic !== "granted" && (
                  <span className="nm-tag shrink-0 text-xs">
                    {MIC_TAGS[mic]}
                  </span>
                )}
              </span>
              {mic === null ? (
                <span className="min-w-[76px] shrink-0 text-right text-xs text-[var(--t5)]">
                  检查中…
                </span>
              ) : mic === "granted" ? (
                <span className={STATUS_SLOT_OK}>已授权</span>
              ) : mic === "not_determined" ? (
                <button
                  type="button"
                  className="btn-sm-action nm-outset"
                  onClick={() => void requestMic()}
                  disabled={micBusy}
                >
                  {micBusy ? "等待系统弹窗…" : "授权麦克风"}
                </button>
              ) : (
                <button
                  type="button"
                  className="btn-sm-action nm-outset"
                  onClick={() => void openMicSettings()}
                >
                  去系统设置
                </button>
              )}
            </div>
            {mic === "denied" && (
              <p className="pl-[23px] text-[11px] leading-5 text-[var(--t5)]">
                到 系统设置 › 隐私与安全性 › 麦克风 重新勾选本应用；开发模式从终端
                或宿主应用启动时，权限记在启动它的应用名下。
              </p>
            )}
            {mic === "restricted" && (
              <p className="pl-[23px] text-[11px] leading-5 text-[var(--t5)]">
                受系统策略限制，请检查 屏幕使用时间 › 内容与隐私访问限制 › 麦克风。
              </p>
            )}
            {micError && (
              <p
                className="pl-[23px] text-xs leading-5 text-[var(--danger)]"
                role="alert"
              >
                {micError}
              </p>
            )}
          </div>

          <p
            role="status"
            data-testid="vc-diagnostics-line"
            className={`border-t border-[var(--edge)] pt-2.5 text-[11px] leading-5 ${
              diagnosticsError ? "text-[var(--danger)]" : "text-[var(--t5)]"
            }`}
          >
            {diagnosticsError
              ? `诊断不可用：${diagnosticsError}`
              : diagnostics
                ? `诊断：${formatDiagnostics(diagnostics)}`
                : "正在读取语音诊断…"}
          </p>
        </div>
      </div>

      <div className="nm-card p-5">
        <div className="flex items-start justify-between gap-4">
          <div className="min-w-0">
            <h2 className="text-lg font-semibold text-[var(--t1)]">
              按住说话热键
            </h2>
            <p className="mt-1 text-xs leading-5 text-[var(--t5)]">
              两键组合：一个修饰键 + 一个主键；旧三键保留为兼容预设。默认键位避开
              macOS / Windows 系统快捷键；应用级冲突无法穷举，注册失败会保留旧键位。
            </p>
          </div>
          <div className="flex shrink-0 items-center gap-2">
            {hotkey && (
              <kbd className="nm-inset inline-flex items-center rounded px-2.5 py-1.5 text-sm font-medium text-[var(--t1)]">
                {hotkey.display}
              </kbd>
            )}
            <button
              type="button"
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
          <p className="mt-3 text-xs leading-5 text-[var(--t4)]" role="status">
            请直接按下新的组合键（例如 Ctrl/⌘ + 字母）；只按修饰键会继续等待，
            Esc 取消录入。
          </p>
        )}

        {hotkey ? (
          <>
            <div className="mt-4 flex flex-wrap items-center gap-1.5">
              {hotkey.presets.map((p) => {
                const active = p.shortcut === hotkey.shortcut;
                return (
                  <button
                    key={p.shortcut}
                    type="button"
                    aria-pressed={active}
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
                type="button"
                className="btn-sm-action nm-outset"
                onClick={() => void applyHotkey(hotkey.defaultShortcut)}
                disabled={hotkeyBusy || hotkey.isDefault}
              >
                恢复默认（{hotkey.defaultDisplay}）
              </button>
            </div>
            <div className="mt-3 space-y-1 text-xs leading-5">
              {vcEnabled && hotkey.registered && !hotkey.error && (
                <p className="text-[var(--t5)]">
                  状态：已注册（按住说话、松开识别并在独立语音会话里执行）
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
                <p
                  key={w}
                  className="flex items-start gap-1 text-[var(--t5)]"
                >
                  <TriangleAlert
                    size={12}
                    aria-hidden
                    className="mt-1 shrink-0 text-amber-600"
                  />
                  <span>{w}</span>
                </p>
              ))}
            </div>
          </>
        ) : (
          <p className="mt-3 text-xs text-[var(--t5)]">读取热键设置中…</p>
        )}

        {hotkey?.error && (
          <p
            className="mt-2 text-xs leading-5 text-[var(--danger)]"
            role="alert"
          >
            热键被占用或注册失败：{hotkey.error}
          </p>
        )}
        {hotkeyError && (
          <p
            className="mt-2 text-xs leading-5 text-[var(--danger)]"
            role="alert"
          >
            {hotkeyError}
          </p>
        )}
      </div>

      <div className="nm-card p-5">
        <div className="flex items-start justify-between gap-4">
          <div className="min-w-0">
            <h2 className="text-lg font-semibold text-[var(--t1)]">
              完成后自动收起
            </h2>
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
          <p
            className="mt-3 text-xs leading-5 text-[var(--danger)]"
            role="alert"
          >
            {autoCollapseError}
          </p>
        )}
      </div>

      <div className="nm-card p-5">
        <div className="flex items-start justify-between gap-4">
          <div className="min-w-0">
            <h2 className="text-lg font-semibold text-[var(--t1)]">
              鼠标操作免确认
            </h2>
            <p className="mt-1 text-xs leading-5 text-[var(--t5)]">
              默认只在应用不在信任名单、或点到发送 / 支付 / 删除等不可逆控件时确认；
              开启后语音会话里的鼠标操作（ui_mouse）全部不再弹确认（含不可逆控件、
              整屏点击与拖拽）。请只在信任操控模型时开启。
            </p>
          </div>
          <button
            type="button"
            aria-label="鼠标操作免确认"
            aria-pressed={mouseAutoApprove === true}
            className={`btn-sm-action shrink-0 ${
              mouseAutoApprove ? "nm-inset" : "nm-outset"
            }`}
            onClick={() => void toggleMouseAutoApprove()}
            disabled={mouseAutoApprove === null || mouseAutoApproveBusy}
          >
            {mouseAutoApprove === null
              ? "…"
              : mouseAutoApproveBusy
                ? "…"
                : mouseAutoApprove
                  ? "已开启"
                  : "已关闭"}
          </button>
        </div>
        {mouseAutoApproveError && (
          <p
            className="mt-3 text-xs leading-5 text-[var(--danger)]"
            role="alert"
          >
            {mouseAutoApproveError}
          </p>
        )}
      </div>

      <div className="nm-card p-5">
        <h2 className="text-lg font-semibold text-[var(--t1)]">
          操控模型与视觉探针
        </h2>
        <p className="mt-1 text-xs leading-5 text-[var(--t5)]">
          语音操控可指定独立模型（默认跟随聊天当前模型），仅对语音回合生效。
          首次用某个模型看图前会自动做视觉探针并缓存判定；点「测试视觉能力」会忽略缓存重新探测。
          不能看图的模型自动降级为只用控件树文本，并在浮窗胶囊里说明。
        </p>

        {modelInfo ? (
          <>
            <label
              htmlFor="vc-model-select"
              className="mt-4 block text-sm font-medium text-[var(--t2)]"
            >
              操控模型
            </label>
            <select
              id="vc-model-select"
              className="nm-inset mt-1.5 w-full rounded-md px-2.5 py-1.5 text-sm text-[var(--t1)]"
              value={modelInfo.current ?? ""}
              onChange={(e) => void changeVoiceModel(e.target.value)}
              disabled={modelBusy}
            >
              <option value="">跟随主模型</option>
              {modelInfo.current &&
                !modelInfo.options.some((o) => o.id === modelInfo.current) && (
                  <option value={modelInfo.current}>
                    当前条目已不存在（{modelInfo.current}）
                  </option>
                )}
              {modelInfo.options.map((opt) => (
                <option
                  key={`${opt.provider}:${opt.id}`}
                  value={opt.id}
                  disabled={!opt.enabled}
                >
                  {opt.label}（{opt.model} · {opt.provider}）
                  {opt.enabled ? "" : " · 已停用"}
                </option>
              ))}
            </select>
            {modelError && (
              <p
                className="mt-2 text-xs leading-5 text-[var(--danger)]"
                role="alert"
              >
                {modelError}
              </p>
            )}

            <div className="mt-4 flex flex-wrap items-center gap-2">
              <button
                type="button"
                className="btn-sm-action nm-outset"
                onClick={() => void runProbe()}
                disabled={probeBusy}
              >
                {probeBusy ? "测试中…" : "测试视觉能力"}
              </button>
              {probeResult && (
                <span
                  className={`text-xs leading-5 ${
                    probeResult.seesImage
                      ? "text-[var(--success)]"
                      : "text-[var(--danger)]"
                  }`}
                  role="status"
                >
                  {probeResult.seesImage ? "能看图" : "不能看图"}：
                  {probeResult.detail}
                  {probeResult.cached ? "（缓存）" : ""}
                </span>
              )}
            </div>
            {probeError && (
              <p
                className="mt-2 text-xs leading-5 text-[var(--danger)]"
                role="alert"
              >
                {probeError}
              </p>
            )}
          </>
        ) : modelError ? (
          <div className="mt-3 flex items-center justify-between gap-3">
            <p
              className="min-w-0 text-xs leading-5 text-[var(--danger)]"
              role="alert"
            >
              {modelError}
            </p>
            <button
              type="button"
              className="btn-sm-action nm-outset"
              onClick={() => void refreshVoiceModel()}
            >
              重试
            </button>
          </div>
        ) : (
          <p className="mt-3 text-xs text-[var(--t5)]" role="status">
            读取操控模型设置中…
          </p>
        )}
      </div>

      <div className="nm-card p-5">
        <h2 className="text-lg font-semibold text-[var(--t1)]">隐私与留痕</h2>
        <p className="mt-1 text-xs leading-5 text-[var(--t5)]">
          遮蔽名单：名单内的应用在前台时，按下热键不会打开麦克风；名单内应用的窗口仍可见时，
          窗口清单会隐藏它、窗口操作被拒，整屏截图也会被拒。
          每行填一个应用名（整名匹配、大小写不敏感）。
        </p>
        <label
          htmlFor="vc-blocklist"
          className="mt-3 block text-sm font-medium text-[var(--t2)]"
        >
          遮蔽名单
        </label>
        <textarea
          id="vc-blocklist"
          rows={3}
          value={blocklistText}
          onChange={(e) => {
            setBlocklistText(e.target.value);
            setBlocklistMsg("");
          }}
          placeholder={"例如：微信\nFinder"}
          className="nm-inset mt-1.5 w-full rounded-md px-2.5 py-1.5 text-sm text-[var(--t1)]"
        />
        <div className="mt-2 flex flex-wrap items-center gap-2">
          <button
            type="button"
            className="btn-sm-action nm-outset"
            onClick={() => void saveBlocklist()}
            disabled={
              blocklistBusy ||
              (!blocklistLoaded && blocklistText.trim().length === 0)
            }
            title={
              blocklistLoaded
                ? undefined
                : "读取失败：输入完整名单后可覆盖保存修复"
            }
          >
            {blocklistBusy ? "…" : "保存名单"}
          </button>
          {blocklistError && (
            <button
              type="button"
              className="btn-sm-action nm-outset"
              onClick={() => void refreshBlocklist()}
            >
              重试
            </button>
          )}
          {blocklist.length > 0 && (
            <span className="text-xs text-[var(--t5)]">
              生效 {blocklist.length} 个应用
            </span>
          )}
          {blocklistMsg && (
            <span className="text-xs text-[var(--success)]" role="status">
              {blocklistMsg}
            </span>
          )}
        </div>
        {blocklistError && (
          <p className="mt-2 text-xs leading-5 text-[var(--danger)]" role="alert">
            {blocklistError}
          </p>
        )}

        <div className="mt-4 space-y-2 border-t border-[var(--edge)] pt-3">
          <div className="flex items-center justify-between gap-3">
            <p className="min-w-0 text-sm text-[var(--t4)]">
              动作留痕与截图产物（AI_Gen_Files/wm-ui-*.png、wm-screen-*.png）
              {shotsInfo && (
                <span className="ml-1.5 text-xs text-[var(--t5)]">
                  {shotsInfo.count} 张 · {formatBytes(shotsInfo.bytes)}
                </span>
              )}
            </p>
            <button
              type="button"
              className="btn-sm-action shrink-0 nm-outset"
              onClick={() => void clearShots()}
              disabled={shotsBusy || !shotsInfo || shotsInfo.count === 0}
            >
              {shotsBusy ? "…" : "清除留痕截图"}
            </button>
          </div>
          {shotsMsg && (
            <p className="text-xs text-[var(--success)]" role="status">
              {shotsMsg}
            </p>
          )}
          {shotsError && (
            <p className="text-xs leading-5 text-[var(--danger)]" role="alert">
              {shotsError}
            </p>
          )}
        </div>
      </div>

      <div className="nm-card p-5">
        <div className="flex items-center justify-between gap-4">
          <h2 className="text-lg font-semibold text-[var(--t1)]">
            语音内核（本地模型）
          </h2>
          {status && (
            <span
              className={`shrink-0 text-xs ${
                status.ready ? "text-[var(--success)]" : "text-[var(--t5)]"
              }`}
            >
              {status.ready
                ? "全部就绪"
                : `已就绪 ${readyCount}/${MODEL_ROWS.length}`}
            </span>
          )}
        </div>

        {!status ? (
          statusError ? (
            <div className="mt-3 flex items-center justify-between gap-3">
              <p
                className="min-w-0 text-xs leading-5 text-[var(--danger)]"
                role="alert"
              >
                读取模型状态失败：{statusError}
              </p>
              <button
                type="button"
                className="btn-sm-action nm-outset"
                onClick={() => void refreshStatus()}
              >
                重试
              </button>
            </div>
          ) : (
            <p className="mt-3 text-xs text-[var(--t5)]" role="status">
              读取模型状态中…
            </p>
          )
        ) : (
          <div className="mt-3 space-y-3">
            <div className="space-y-2">
              {MODEL_ROWS.map((row) => {
                const ready = status[row.key];
                const isDownloading = downloading === row.key;
                return (
                  <div
                    key={row.key}
                    className="flex items-center justify-between gap-3"
                  >
                    <p className="min-w-0 text-sm text-[var(--t3)]">
                      {row.label}
                      <span className="ml-1.5 whitespace-nowrap text-xs text-[var(--t6)]">
                        （{row.size}）
                      </span>
                    </p>
                    {ready ? (
                      <span className={STATUS_SLOT_OK}>已就绪</span>
                    ) : (
                      <button
                        type="button"
                        aria-busy={isDownloading}
                        className={`btn-sm-action nm-outset ${
                          isDownloading ? "disabled:opacity-100" : ""
                        }`}
                        onClick={() => void download(row)}
                        disabled={downloading !== null}
                      >
                        {isDownloading ? "下载中" : "下载"}
                      </button>
                    )}
                  </div>
                );
              })}
            </div>

            {downloadingRow && (
              <div className="space-y-1.5">
                <p className="text-xs tabular-nums text-[var(--t5)]">
                  {progress && pct !== null
                    ? `下载中 ${pct}%（${(progress.got / 1024 / 1024).toFixed(1)}M / ${(progress.total / 1024 / 1024).toFixed(1)}M）`
                    : `正在连接下载源（${downloadingRow.label}）…`}
                </p>
                <div
                  role="progressbar"
                  aria-label={`${downloadingRow.label}下载进度`}
                  aria-valuenow={pct ?? 0}
                  aria-valuemin={0}
                  aria-valuemax={100}
                  className="h-1.5 w-full overflow-hidden rounded-full bg-[var(--inset-bg)]"
                >
                  <div
                    className="h-full bg-[var(--brand)] transition-all duration-[var(--dur-card)] ease-[var(--ease-out)]"
                    style={{ width: `${pct ?? 0}%` }}
                  />
                </div>
              </div>
            )}

            {status.ready && (
              <p className="flex items-start gap-1.5 text-xs leading-5 text-[var(--t5)]">
                <Check
                  size={14}
                  aria-hidden
                  className="mt-0.5 shrink-0 text-[var(--success)]"
                />
                <span>
                  模型就绪。开启语音操控并授予麦克风权限后，按住热键即可说话。
                </span>
              </p>
            )}
            {statusError && (
              <p
                className="text-xs leading-5 text-[var(--danger)]"
                role="alert"
              >
                读取模型状态失败：{statusError}
              </p>
            )}
            {error && (
              <p
                className="text-xs leading-5 text-[var(--danger)]"
                role="alert"
              >
                {error}
              </p>
            )}
          </div>
        )}
      </div>

      <TtsSettingsCard />

      <div className="nm-card p-5">
        <h2 className="text-lg font-semibold text-[var(--t1)]">口径说明</h2>
        <p className="mt-2 text-xs leading-5 text-[var(--t5)]">
          识别全程本地推理、不出本机（模型经镜像源下载一次）。屏幕上下文只读前台应用窗口的控件树与窗口截图；
          执行中模型可按需调用 list_windows（列出其它窗口标题，遮蔽名单内的应用会隐藏）与 screenshot（截取主显示器全屏，
          屏幕上有遮蔽名单内应用的窗口时拒绝）。名单内的应用在前台时不开麦克风、不读界面也不截图；
          操控模型与视觉探针可在上方设置并测试，语音诊断状态在顶部只读展示。
          识别文本保存在独立的语音会话里（与打字消息同等对待，可在语音页按条或全部删除）；发给模型的窗口截图只在内存，
          动作留痕与 screenshot 产物（wm-ui-*.png、wm-screen-*.png）落在 AI_Gen_Files，可在上方查看占用并一键清除。
          审计与工具调用记录记工具名、耗时与结果摘要，不记完整转录文本；语音会话里 ui_type / ui_batch 的输入文本与转交聊天助手的任务正文会脱敏。
        </p>
      </div>
    </div>
  );
}
