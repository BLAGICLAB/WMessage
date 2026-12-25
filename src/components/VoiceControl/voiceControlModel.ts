import { formatCommandError } from "../../lib/errorHandler";

/** 后端 vc_model_status 的返回（camelCase 对齐） */
type ModelStatus = {
  silero: boolean;
  sensevoice: boolean;
  sensevoiceTokens: boolean;
  ready: boolean;
};

/** 模型行的状态字段（排除汇总 ready，避免下表和类型漂移） */
type ModelKey = Exclude<keyof ModelStatus, "ready">;

/** 后端 MicPermission 的线协议（snake_case） */
type MicPermission = "granted" | "denied" | "restricted" | "not_determined";

type ModelRow = {
  /** 读取 vc_model_status 的字段（camelCase） */
  key: ModelKey;
  /** vc_model_download 的 wire key（与后端 MODELS 一致） */
  downloadKey: string;
  label: string;
  size: string;
};

const MODEL_ROWS: ModelRow[] = [
  {
    key: "silero",
    downloadKey: "silero",
    label: "语音活动检测（Silero VAD）",
    size: "约 1.2MB",
  },
  {
    key: "sensevoice",
    downloadKey: "sensevoice",
    label: "语音识别（SenseVoice-Small int8）",
    size: "约 239MB",
  },
  {
    key: "sensevoiceTokens",
    downloadKey: "sensevoice_tokens",
    label: "识别词表（tokens.txt）",
    size: "约 0.3MB",
  },
];

const MIC_TAGS: Record<Exclude<MicPermission, "granted">, string> = {
  not_determined: "未授权",
  denied: "已拒绝",
  restricted: "受限",
};

type Progress = { file: string; got: number; total: number };

type ShotsInfo = { count: number; bytes: number };

function isShotsInfo(v: unknown): v is ShotsInfo {
  if (!v || typeof v !== "object") return false;
  const info = v as { count?: unknown; bytes?: unknown };
  return typeof info.count === "number" && typeof info.bytes === "number";
}

type VoiceModelOption = {
  id: string;
  label: string;
  model: string;
  provider: string;
  enabled: boolean;
  vendor: string | null;
};

type VoiceModelInfo = { current: string | null; options: VoiceModelOption[] };

type ProbeResult = {
  seesImage: boolean;
  detail: string;
  model: string;
  cached: boolean;
};

function normalizeVoiceModelOption(v: unknown): VoiceModelOption | null {
  if (!v || typeof v !== "object") return null;
  const o = v as Record<string, unknown>;
  if (
    typeof o.id !== "string" ||
    typeof o.label !== "string" ||
    typeof o.model !== "string" ||
    typeof o.provider !== "string" ||
    typeof o.enabled !== "boolean"
  ) {
    return null;
  }
  return {
    id: o.id,
    label: o.label,
    model: o.model,
    provider: o.provider,
    enabled: o.enabled,
    vendor: typeof o.vendor === "string" ? o.vendor : null,
  };
}

function normalizeVoiceModelInfo(v: unknown): VoiceModelInfo | null {
  if (!v || typeof v !== "object") return null;
  const o = v as { current?: unknown; options?: unknown };
  if (!(o.current === null || typeof o.current === "string")) return null;
  if (!Array.isArray(o.options)) return null;
  const options: VoiceModelOption[] = [];
  for (const item of o.options) {
    const opt = normalizeVoiceModelOption(item);
    if (opt) options.push(opt);
  }
  return {
    current:
      typeof o.current === "string" && o.current.trim().length > 0
        ? o.current
        : null,
    options,
  };
}

function isProbeResult(v: unknown): v is ProbeResult {
  if (!v || typeof v !== "object") return false;
  const o = v as Record<string, unknown>;
  return (
    typeof o.seesImage === "boolean" &&
    typeof o.detail === "string" &&
    typeof o.model === "string" &&
    typeof o.cached === "boolean"
  );
}

function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return "0 B";
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / 1024 / 1024).toFixed(1)} MB`;
}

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

function errorText(e: unknown, fallback: string): string {
  return formatCommandError(e) || fallback;
}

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

/** 只有按钮尺寸槽位与内联状态共用同一套字体/高度，避免状态切换时字号跳动 */
const STATUS_SLOT = "btn-sm-action nm-inset";
const STATUS_SLOT_OK = `${STATUS_SLOT} text-[var(--success)]`;

export type {
  ModelStatus,
  ModelKey,
  MicPermission,
  ModelRow,
  Progress,
  ShotsInfo,
  VoiceModelInfo,
  ProbeResult,
  HotkeyInfo,
};
export {
  MODEL_ROWS,
  MIC_TAGS,
  isShotsInfo,
  normalizeVoiceModelInfo,
  isProbeResult,
  formatBytes,
  errorText,
  comboFromKeyboardEvent,
  isHotkeyInfo,
  STATUS_SLOT,
  STATUS_SLOT_OK,
};
