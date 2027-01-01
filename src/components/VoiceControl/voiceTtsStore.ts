/** 语音回复（本地朗读）的设置在窗口内的共享状态。
 *
 *  ChatPanel 常驻挂载、设置页按需挂载：两侧都要读同一份开关/音色档位/音色/自然音色/语速/范围，
 *  因此用模块级 store + 订阅，避免每次重读磁盘或跨组件传参。后端仍是持久化
 *  真相（`voice-tts.json`），这里只做已保存值的投影。
 */

type TtsScope = "all" | "voice";
type TtsEngine = "system" | "natural";

const DEFAULT_NATURAL_VOICE = "Junhao";

export type VoiceTtsSettings = {
  enabled: boolean;
  /** 音色档位：system=系统引擎，natural=本地自然音色模型 */
  engine: TtsEngine;
  /** 系统档音色标识；空串 = 自动挑选系统最佳中文音色 */
  voiceId: string;
  /** 自然档内置参考音色 id */
  naturalVoice: string;
  /** 系统档语速倍率 0.5–2.0，1.0 = 系统默认 */
  rate: number;
  scope: TtsScope;
};

export type TtsVoiceInfo = {
  id: string;
  name: string;
  locale: string;
  quality: string;
};

export type NaturalVoiceInfo = {
  id: string;
  group: string;
  description: string;
};

export const DEFAULT_VOICE_TTS_SETTINGS: VoiceTtsSettings = {
  enabled: false,
  engine: "system",
  voiceId: "",
  naturalVoice: DEFAULT_NATURAL_VOICE,
  rate: 1.0,
  scope: "all",
};

/** 容错归一化：字段缺失/类型不对回落默认，语速钳制到 0.5–2.0 并按 0.1 取整 */
export function normalizeVoiceTtsSettings(raw: unknown): VoiceTtsSettings {
  const obj =
    raw && typeof raw === "object" ? (raw as Record<string, unknown>) : {};
  const enabled = typeof obj.enabled === "boolean" ? obj.enabled : false;
  const voiceId =
    typeof obj.voiceId === "string" ? obj.voiceId.trim() : "";
  const naturalVoice =
    typeof obj.naturalVoice === "string" && obj.naturalVoice.trim()
      ? obj.naturalVoice.trim()
      : DEFAULT_NATURAL_VOICE;
  let rate =
    typeof obj.rate === "number" && Number.isFinite(obj.rate)
      ? obj.rate
      : DEFAULT_VOICE_TTS_SETTINGS.rate;
  rate = Math.min(2, Math.max(0.5, Math.round(rate * 10) / 10));
  const scope: TtsScope = obj.scope === "voice" ? "voice" : "all";
  const engine: TtsEngine = obj.engine === "natural" ? "natural" : "system";
  return { enabled, engine, voiceId, naturalVoice, rate, scope };
}

export function normalizeNaturalVoices(raw: unknown): NaturalVoiceInfo[] {
  if (!Array.isArray(raw)) return [];
  const out: NaturalVoiceInfo[] = [];
  for (const item of raw) {
    if (!item || typeof item !== "object") continue;
    const obj = item as Record<string, unknown>;
    if (typeof obj.id !== "string" || obj.id.length === 0) continue;
    out.push({
      id: obj.id,
      group: typeof obj.group === "string" ? obj.group : "",
      description: typeof obj.description === "string" ? obj.description : "",
    });
  }
  return out;
}

export function normalizeTtsVoices(raw: unknown): TtsVoiceInfo[] {
  if (!Array.isArray(raw)) return [];
  const out: TtsVoiceInfo[] = [];
  for (const item of raw) {
    if (!item || typeof item !== "object") continue;
    const obj = item as Record<string, unknown>;
    if (typeof obj.id !== "string" || obj.id.length === 0) continue;
    out.push({
      id: obj.id,
      name: typeof obj.name === "string" && obj.name ? obj.name : obj.id,
      locale: typeof obj.locale === "string" ? obj.locale : "",
      quality: typeof obj.quality === "string" ? obj.quality : "default",
    });
  }
  return out;
}

let current: VoiceTtsSettings = { ...DEFAULT_VOICE_TTS_SETTINGS };
const listeners = new Set<(settings: VoiceTtsSettings) => void>();

export function getVoiceTtsSettings(): VoiceTtsSettings {
  return current;
}

export function setVoiceTtsSettings(next: VoiceTtsSettings): void {
  if (
    current.enabled === next.enabled &&
    current.engine === next.engine &&
    current.voiceId === next.voiceId &&
    current.naturalVoice === next.naturalVoice &&
    current.rate === next.rate &&
    current.scope === next.scope
  ) {
    return;
  }
  current = { ...next };
  for (const listener of listeners) listener(current);
}

export function subscribeVoiceTtsSettings(
  listener: (settings: VoiceTtsSettings) => void,
): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}
