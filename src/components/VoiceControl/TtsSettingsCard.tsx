import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { useTauriListen } from "../../lib/useTauriListen";
import { errorText } from "./voiceControlModel";
import {
  getVoiceTtsSettings,
  normalizeNaturalVoices,
  normalizeTtsVoices,
  normalizeVoiceTtsSettings,
  setVoiceTtsSettings,
  subscribeVoiceTtsSettings,
  type NaturalVoiceInfo,
  type TtsVoiceInfo,
  type VoiceTtsSettings,
} from "./voiceTtsStore";

type TtsStatePayload = {
  phase?: string;
  code?: string;
  message?: string;
};

type NaturalModelStatus = {
  ready: boolean;
  downloading: boolean;
  totalBytes: number;
  receivedBytes: number;
  currentFile: string;
  degradedReason?: string;
};

type NaturalProgressPayload = {
  file?: string;
  overallGot?: number;
  overallTotal?: number;
};

const SYSTEM_PREVIEW_TEXT = "你好，这是系统音色朗读测试。";
const NATURAL_PREVIEW_TEXT = "你好，这是自然音色朗读测试。";
const RATE_SAVE_DELAY_MS = 300;
const MODEL_SIZE_TEXT = "约 717 MB";

function qualityLabel(quality: string): string {
  if (quality === "premium") return "高级";
  if (quality === "enhanced") return "增强";
  return "标准";
}

function voiceLabel(voice: TtsVoiceInfo): string {
  const parts = [voice.locale || "未知区域", qualityLabel(voice.quality)];
  return `${voice.name}（${parts.join(" · ")}）`;
}

function naturalVoiceLabel(voice: NaturalVoiceInfo): string {
  const parts = [voice.group, voice.description].filter(Boolean);
  return parts.length > 0 ? `${voice.id}（${parts.join(" · ")}）` : voice.id;
}

function normalizeNaturalStatus(raw: unknown): NaturalModelStatus | null {
  if (!raw || typeof raw !== "object") return null;
  const obj = raw as Record<string, unknown>;
  const numberOrZero = (value: unknown): number =>
    typeof value === "number" && Number.isFinite(value) && value > 0
      ? value
      : 0;
  return {
    ready: obj.ready === true,
    downloading: obj.downloading === true,
    totalBytes: numberOrZero(obj.totalBytes),
    receivedBytes: numberOrZero(obj.receivedBytes),
    currentFile: typeof obj.currentFile === "string" ? obj.currentFile : "",
    degradedReason:
      typeof obj.degradedReason === "string" && obj.degradedReason
        ? obj.degradedReason
        : undefined,
  };
}

/** 设置页「语音回复（本地朗读）」卡：总开关、音色档位、系统音色/语速、
 *  自然音色模型下载与删除、朗读范围与试听。 */
export function TtsSettingsCard() {
  const [settings, setSettings] = useState<VoiceTtsSettings>(() =>
    getVoiceTtsSettings(),
  );
  const [voices, setVoices] = useState<TtsVoiceInfo[]>([]);
  const [voicesLoaded, setVoicesLoaded] = useState(false);
  const [voicesError, setVoicesError] = useState("");
  const [naturalVoices, setNaturalVoices] = useState<NaturalVoiceInfo[]>([]);
  const [naturalStatus, setNaturalStatus] = useState<NaturalModelStatus | null>(
    null,
  );
  const [busy, setBusy] = useState(false);
  const [modelBusy, setModelBusy] = useState(false);
  const [error, setError] = useState("");
  const [speaking, setSpeaking] = useState(false);
  const rateTimerRef = useRef<number | null>(null);
  const pendingRateRef = useRef<VoiceTtsSettings | null>(null);

  useEffect(() => {
    return subscribeVoiceTtsSettings((next) => setSettings(next));
  }, []);

  const refreshNaturalStatus = async (): Promise<NaturalModelStatus | null> => {
    try {
      const raw = await invoke<unknown>("tts_natural_status");
      const status = normalizeNaturalStatus(raw);
      setNaturalStatus(status);
      return status;
    } catch (e) {
      console.warn("[tts] 读取自然音色模型状态失败", e);
      setNaturalStatus(null);
      return null;
    }
  };

  useEffect(() => {
    let alive = true;
    void (async () => {
      try {
        const raw = await invoke<unknown>("tts_get_settings");
        if (!alive) return;
        const next = normalizeVoiceTtsSettings(raw);
        setSettings(next);
        setVoiceTtsSettings(next);
      } catch (e) {
        if (alive) setError(errorText(e, "读取朗读设置失败，请重试"));
      }
      try {
        const rawVoices = await invoke<unknown>("tts_voices", { lang: "zh" });
        if (!alive) return;
        setVoices(normalizeTtsVoices(rawVoices));
        setVoicesLoaded(true);
        setVoicesError("");
      } catch (e) {
        if (!alive) return;
        setVoicesLoaded(true);
        setVoicesError(errorText(e, "读取系统音色失败，请重试"));
      }
      try {
        const rawNaturalVoices = await invoke<unknown>("tts_natural_voices");
        if (!alive) return;
        setNaturalVoices(normalizeNaturalVoices(rawNaturalVoices));
      } catch (e) {
        if (!alive) return;
        console.warn("[tts] 读取自然音色列表失败", e);
      }
      if (alive) await refreshNaturalStatus();
    })();
    return () => {
      alive = false;
    };
  }, []);

  useEffect(() => {
    return () => {
      if (rateTimerRef.current !== null) {
        window.clearTimeout(rateTimerRef.current);
        rateTimerRef.current = null;
      }
      const pending = pendingRateRef.current;
      pendingRateRef.current = null;
      if (pending) {
        void invoke("tts_set_settings", { settings: pending }).catch((e) => {
          console.warn("[tts] 保存语速设置失败", e);
        });
      }
    };
  }, []);

  useTauriListen<TtsStatePayload>("vc-tts-state", (payload) => {
    const phase = payload?.phase;
    if (phase === "speaking") {
      setSpeaking(true);
      setError("");
    } else if (phase === "idle") {
      setSpeaking(false);
    } else if (phase === "error") {
      setSpeaking(false);
      if (payload?.code === "natural_fallback") {
        void refreshNaturalStatus();
        return;
      }
      setError(payload?.message || "朗读失败");
    }
  });

  useTauriListen<NaturalProgressPayload>("tts-natural-progress", (payload) => {
    if (!payload) return;
    setNaturalStatus((prev) => {
      const base: NaturalModelStatus = prev ?? {
        ready: false,
        downloading: true,
        totalBytes: 0,
        receivedBytes: 0,
        currentFile: "",
      };
      const overallGot =
        typeof payload.overallGot === "number" && payload.overallGot >= 0
          ? payload.overallGot
          : base.receivedBytes;
      const overallTotal =
        typeof payload.overallTotal === "number" && payload.overallTotal > 0
          ? payload.overallTotal
          : base.totalBytes;
      return {
        ...base,
        ready: false,
        downloading: true,
        receivedBytes: overallGot,
        totalBytes: overallTotal,
        currentFile:
          typeof payload.file === "string" ? payload.file : base.currentFile,
      };
    });
  });

  const isNatural = settings.engine === "natural";
  const naturalReady = naturalStatus?.ready === true;
  const naturalDownloading = naturalStatus?.downloading === true;
  const degradedReason = naturalStatus?.degradedReason ?? "";
  const noSystemVoices = voicesLoaded && voices.length === 0;
  const engineUnavailable = isNatural ? !naturalReady : noSystemVoices;
  const toggleDisabled = busy || (engineUnavailable && !settings.enabled);
  const previewDisabled = busy || engineUnavailable;
  const voiceMissing =
    settings.voiceId !== "" &&
    voicesLoaded &&
    !voices.some((voice) => voice.id === settings.voiceId);
  const modelPct =
    naturalStatus && naturalStatus.totalBytes > 0
      ? Math.max(
          0,
          Math.min(
            100,
            Math.round(
              (naturalStatus.receivedBytes / naturalStatus.totalBytes) * 100,
            ),
          ),
        )
      : null;

  const persistSettings = async (next: VoiceTtsSettings) => {
    if (rateTimerRef.current !== null) {
      window.clearTimeout(rateTimerRef.current);
      rateTimerRef.current = null;
    }
    pendingRateRef.current = null;
    setBusy(true);
    setError("");
    try {
      const saved = await invoke<unknown>("tts_set_settings", { settings: next });
      const normalized = normalizeVoiceTtsSettings(saved ?? next);
      setSettings(normalized);
      setVoiceTtsSettings(normalized);
    } catch (e) {
      setError(errorText(e, "保存朗读设置失败，请重试"));
    } finally {
      setBusy(false);
    }
  };

  const changeRate = (value: number) => {
    const next: VoiceTtsSettings = {
      ...settings,
      rate: Number(value.toFixed(1)),
    };
    setSettings(next);
    pendingRateRef.current = next;
    if (rateTimerRef.current !== null) {
      window.clearTimeout(rateTimerRef.current);
    }
    rateTimerRef.current = window.setTimeout(() => {
      rateTimerRef.current = null;
      const pending = pendingRateRef.current;
      pendingRateRef.current = null;
      if (pending) void persistSettings(pending);
    }, RATE_SAVE_DELAY_MS);
  };

  const downloadModel = async () => {
    setModelBusy(true);
    setError("");
    try {
      const raw = await invoke<unknown>("tts_natural_download");
      const status = normalizeNaturalStatus(raw);
      if (status) {
        setNaturalStatus(status);
      } else {
        await refreshNaturalStatus();
      }
    } catch (e) {
      setError(errorText(e, "下载自然音色模型失败，请检查网络后重试"));
      await refreshNaturalStatus();
    } finally {
      setModelBusy(false);
    }
  };

  const removeModel = async () => {
    setModelBusy(true);
    setError("");
    try {
      const raw = await invoke<unknown>("tts_natural_remove");
      const status = normalizeNaturalStatus(raw);
      setNaturalStatus(
        status ?? {
          ready: false,
          downloading: false,
          totalBytes: 0,
          receivedBytes: 0,
          currentFile: "",
        },
      );
    } catch (e) {
      setError(errorText(e, "删除自然音色模型失败，请重试"));
    } finally {
      setModelBusy(false);
    }
  };

  const playPreview = async () => {
    setError("");
    setSpeaking(true);
    try {
      await invoke("tts_speak", {
        turnId: "preview",
        seq: 0,
        text: isNatural ? NATURAL_PREVIEW_TEXT : SYSTEM_PREVIEW_TEXT,
        preview: true,
      });
    } catch (e) {
      setSpeaking(false);
      setError(errorText(e, "试听失败，请检查朗读音色是否可用"));
    }
  };

  const stopPlayback = async () => {
    setError("");
    try {
      await invoke("tts_stop");
      setSpeaking(false);
    } catch (e) {
      setError(errorText(e, "停止朗读失败，请重试"));
    }
  };

  return (
    <div className="nm-card p-5">
      <h2 className="text-lg font-semibold text-[var(--t1)]">
        语音回复（本地朗读）
      </h2>
      <p className="mt-1 text-xs leading-5 text-[var(--t5)]">
        把助手的回答在本机朗读出来：标准档用系统自带语音引擎，不下载模型；
        自然档用本地 MOSS-TTS-Nano 模型，需按需下载模型并占用更多内存与首句合成时间。
        两种档位都不出本机。默认关闭。代码块不朗读；开始录音前会自动停播，避免被麦克风拾回。
      </p>

      <div className="mt-4 flex items-center justify-between gap-4">
        <p className="text-sm font-medium text-[var(--t2)]">开启语音回复朗读</p>
        <button
          type="button"
          role="switch"
          aria-checked={settings.enabled}
          aria-label="开启语音回复朗读"
          className={`btn-sm-action ${settings.enabled ? "nm-inset" : "nm-outset"}`}
          onClick={() => void persistSettings({ ...settings, enabled: !settings.enabled })}
          disabled={toggleDisabled}
        >
          {busy ? "…" : settings.enabled ? "已开启" : "已关闭"}
        </button>
      </div>

      <div className="mt-4 space-y-3 border-t border-[var(--edge)] pt-3">
        <div>
          <label
            htmlFor="tts-engine-select"
            className="block text-sm font-medium text-[var(--t2)]"
          >
            音色档位
          </label>
          <select
            id="tts-engine-select"
            className="nm-inset mt-1.5 w-full rounded-md px-2.5 py-1.5 text-sm text-[var(--t1)]"
            value={settings.engine}
            onChange={(e) =>
              void persistSettings({
                ...settings,
                engine: e.target.value === "natural" ? "natural" : "system",
              })
            }
            disabled={busy}
          >
            <option value="system">标准（系统音色）</option>
            <option value="natural">自然（本地模型，{MODEL_SIZE_TEXT}）</option>
          </select>
        </div>

        {isNatural ? (
          <div>
            <label
              htmlFor="tts-natural-voice-select"
              className="block text-sm font-medium text-[var(--t2)]"
            >
              自然音色
            </label>
            <select
              id="tts-natural-voice-select"
              className="nm-inset mt-1.5 w-full rounded-md px-2.5 py-1.5 text-sm text-[var(--t1)]"
              value={settings.naturalVoice}
              onChange={(e) =>
                void persistSettings({
                  ...settings,
                  naturalVoice: e.target.value,
                })
              }
              disabled={busy}
            >
              {!naturalVoices.some(
                (voice) => voice.id === settings.naturalVoice,
              ) && (
                <option value={settings.naturalVoice}>
                  {settings.naturalVoice}
                </option>
              )}
              {naturalVoices.map((voice) => (
                <option key={voice.id} value={voice.id}>
                  {naturalVoiceLabel(voice)}
                </option>
              ))}
            </select>
            <p className="mt-1 text-xs leading-5 text-[var(--t5)]">
              内置 18 个参考音色（中文 6 个、英文 5 个、日文 7 个，默认
              Junhao）；切换音色后下次朗读会重新加载模型。自然档不支持调节语速。
            </p>
          </div>
        ) : (
          <>
            <div>
              <label
                htmlFor="tts-voice-select"
                className="block text-sm font-medium text-[var(--t2)]"
              >
                系统音色
              </label>
              <select
                id="tts-voice-select"
                className="nm-inset mt-1.5 w-full rounded-md px-2.5 py-1.5 text-sm text-[var(--t1)]"
                value={settings.voiceId}
                onChange={(e) =>
                  void persistSettings({ ...settings, voiceId: e.target.value })
                }
                disabled={busy}
              >
                <option value="">自动（系统最佳中文音色）</option>
                {voiceMissing && (
                  <option value={settings.voiceId}>
                    当前音色已不可用（{settings.voiceId}）
                  </option>
                )}
                {voices.map((voice) => (
                  <option key={voice.id} value={voice.id}>
                    {voiceLabel(voice)}
                  </option>
                ))}
              </select>
            </div>

            <div>
              <label
                htmlFor="tts-rate-range"
                className="block text-sm font-medium text-[var(--t2)]"
              >
                语速（{settings.rate.toFixed(1)}×）
              </label>
              <input
                id="tts-rate-range"
                type="range"
                min={0.5}
                max={2}
                step={0.1}
                value={settings.rate}
                onChange={(e) => changeRate(Number(e.target.value))}
                disabled={busy}
                className="mt-1.5 w-full accent-[var(--brand)]"
              />
            </div>
          </>
        )}

        <div>
          <label
            htmlFor="tts-scope-select"
            className="block text-sm font-medium text-[var(--t2)]"
          >
            朗读范围
          </label>
          <select
            id="tts-scope-select"
            className="nm-inset mt-1.5 w-full rounded-md px-2.5 py-1.5 text-sm text-[var(--t1)]"
            value={settings.scope}
            onChange={(e) =>
              void persistSettings({
                ...settings,
                scope: e.target.value === "voice" ? "voice" : "all",
              })
            }
            disabled={busy}
          >
            <option value="all">所有回答（当前聊天 + 语音会话）</option>
            <option value="voice">仅语音会话（语音指令的回复）</option>
          </select>
        </div>

        <div className="flex flex-wrap items-center gap-2">
          <button
            type="button"
            className="btn-sm-action nm-outset"
            onClick={() => void playPreview()}
            disabled={previewDisabled}
          >
            试听
          </button>
          <button
            type="button"
            className="btn-sm-action nm-outset"
            onClick={() => void stopPlayback()}
            disabled={busy || !speaking}
          >
            停止朗读
          </button>
          {speaking && (
            <span role="status" className="text-xs text-[var(--t5)]">
              正在朗读…
            </span>
          )}
        </div>
      </div>

      {isNatural && (
        <div className="mt-4 space-y-2 border-t border-[var(--edge)] pt-3">
          <p className="text-sm font-medium text-[var(--t2)]">自然音色模型</p>
          <p className="text-xs leading-5 text-[var(--t5)]">
            {MODEL_SIZE_TEXT}（8 个文件，按需下载并逐份校验）；加载后内存占用约
            1 GB 级、合成峰值约 1.4 GB（本机实测），首句需先生成，比系统档慢
            （本机实测约 1～2 秒，低配 CPU 可能更慢）。加载失败、合成跟不上或音频设备
            不可用时会自动回退系统音色，并在朗读状态里说明原因；切回标准档或关闭朗读
            会释放模型内存。
          </p>
          {naturalReady ? (
            <div className="flex flex-wrap items-center gap-2">
              <span className="btn-sm-action nm-inset text-xs text-[var(--t2)]">
                已下载
              </span>
              <button
                type="button"
                className="btn-sm-action nm-outset"
                onClick={() => void removeModel()}
                disabled={busy || modelBusy}
              >
                删除模型
              </button>
            </div>
          ) : naturalDownloading ? (
            <div className="space-y-1.5">
              <p className="text-xs tabular-nums text-[var(--t5)]">
                {modelPct !== null && naturalStatus
                  ? `下载中 ${modelPct}%（${(naturalStatus.receivedBytes / 1024 / 1024).toFixed(1)} MB / ${(naturalStatus.totalBytes / 1024 / 1024).toFixed(0)} MB${naturalStatus.currentFile ? ` · ${naturalStatus.currentFile}` : ""}）`
                  : "正在下载模型…"}
              </p>
              <div
                role="progressbar"
                aria-label="自然音色模型下载进度"
                aria-valuenow={modelPct ?? 0}
                aria-valuemin={0}
                aria-valuemax={100}
                className="h-1.5 w-full overflow-hidden rounded-full bg-[var(--inset-bg)]"
              >
                <div
                  className="h-full bg-[var(--brand)] transition-all duration-[var(--dur-card)] ease-[var(--ease-out)]"
                  style={{ width: `${modelPct ?? 0}%` }}
                />
              </div>
            </div>
          ) : (
            <div className="flex flex-wrap items-center gap-2">
              <button
                type="button"
                className="btn-sm-action nm-outset"
                onClick={() => void downloadModel()}
                disabled={busy || modelBusy}
              >
                下载模型
              </button>
              <span className="text-xs text-[var(--t5)]">
                下载后仅保存在本机，可随时删除
              </span>
            </div>
          )}
          {degradedReason && (
            <p role="status" className="text-xs leading-5 text-[var(--t4)]">
              上次自然音色朗读失败，已自动回退系统音色：{degradedReason}
              。点「试听」会强制重试自然音色。
            </p>
          )}
        </div>
      )}

      {isNatural && !naturalReady && !naturalDownloading && (
        <p className="mt-3 text-xs leading-5 text-[var(--t5)]">
          自然音色模型尚未下载：先点「下载模型」，或切换回「标准（系统音色）」；
          下载完成前朗读会自动回退系统音色。
        </p>
      )}
      {!isNatural && noSystemVoices && !voicesError && (
        <p className="mt-3 text-xs leading-5 text-[var(--t5)]">
          未检测到中文系统音色。macOS 可在 系统设置 › 辅助功能 › 朗读内容 ›
          系统声音 › 中文 安装；Windows 可在 设置 › 时间和语言 › 语言和区域 ›
          中文 › 语言选项 › 语音 添加中文语音包。
        </p>
      )}
      {voicesError && (
        <p className="mt-2 text-xs leading-5 text-[var(--danger)]" role="alert">
          {voicesError}
        </p>
      )}
      {error && (
        <p className="mt-2 text-xs leading-5 text-[var(--danger)]" role="alert">
          {error}
        </p>
      )}
    </div>
  );
}
