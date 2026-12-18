// 记忆检索参数卡：读写 memoryTuning（8 个可调参数；留空 = 回落默认）。

import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { useFlashMsg } from "../../lib/useFlashMsg";
import { formatCommandError } from "../../lib/errorHandler";

// 检索参数卡（memoryTuning， 参数化的设置面）

interface MemoryTuningField {
  key: string;
  label: string;
  def: number;
  step: number;
  int: boolean;
}

/** 8 个可调参数（默认值与后端 MemoryTuning::default / clamped 区间对齐； *  留空 = 该字段回落默认——serde 容器 default 兜底，服务端 clamped 二次钳制） */
const MEMORY_TUNING_FIELDS: MemoryTuningField[] = [
  {
    key: "injectionBudgetChars",
    label: "注入字符预算",
    def: 4000,
    step: 100,
    int: true,
  },
  { key: "topN", label: "相关记忆条数", def: 5, step: 1, int: true },
  { key: "recentN", label: "近期摘要条数", def: 3, step: 1, int: true },
  { key: "lessonN", label: "经验教训条数", def: 3, step: 1, int: true },
  { key: "capacity", label: "库容量上限", def: 500, step: 10, int: true },
  { key: "decayDays", label: "新近衰减天数", def: 30, step: 1, int: false },
  {
    key: "dedupMergeCosine",
    label: "去重合并阈值",
    def: 0.92,
    step: 0.01,
    int: false,
  },
  {
    key: "dedupHintCosine",
    label: "冲突提示阈值",
    def: 0.75,
    step: 0.01,
    int: false,
  },
];

/** 表单字符串 → 后端 payload：只带非空合法字段；全空 = null（回落默认）。 */
function parseMemoryTuningInput(
  raw: Record<string, string>,
): Record<string, number> | null {
  const out: Record<string, number> = {};
  for (const f of MEMORY_TUNING_FIELDS) {
    const v = raw[f.key]?.trim();
    if (!v) continue;
    const n = f.int ? parseInt(v, 10) : parseFloat(v);
    if (Number.isFinite(n)) out[f.key] = n;
  }
  return Object.keys(out).length > 0 ? out : null;
}

/** 检索参数卡：读 memory_tuning_get / 存 memory_tuning_set（None = 回默认）。 */
export function MemoryTuningCard() {
  const [tuning, setTuning] = useState<Record<string, string>>({});
  /** GET 成功前禁存：空表 Save 会把 memoryTuning 块抹成默认还误报「已保存」 */
  const [loaded, setLoaded] = useState(false);
  const [busy, setBusy] = useState(false);
  const [msg, flashMsg] = useFlashMsg(4000);
  /** 同帧双击闸（同 busyRef 先例）：state 要等重渲染提交，同帧两次点击都过不了 disabled 检查 */
  const saveBusyRef = useRef(false);

  useEffect(() => {
    void (async () => {
      try {
        const t = await invoke<Record<string, number>>("memory_tuning_get");
        const next: Record<string, string> = {};
        for (const f of MEMORY_TUNING_FIELDS) {
          next[f.key] = t?.[f.key] != null ? String(t[f.key]) : "";
        }
        setTuning(next);
        setLoaded(true);
      } catch (e) {
        // 读失败保持空表（后端同口径默认），但保存必须禁用 + 提示可见：
        // 纯静默会让用户对着空表点保存，抹掉全部已调参数
        flashMsg(`检索参数读取失败：${formatCommandError(e)}`, 0);
      }
    })();
  }, [flashMsg]);

  const save = async () => {
    if (saveBusyRef.current) return;
    saveBusyRef.current = true;
    setBusy(true);
    flashMsg("", 0);
    try {
      const parsed = parseMemoryTuningInput(tuning);
      await invoke("memory_tuning_set", { tuning: parsed });
      flashMsg("已保存");
    } catch (e) {
      flashMsg(formatCommandError(e));
    } finally {
      saveBusyRef.current = false;
      setBusy(false);
    }
  };

  return (
    <div className="nm-card p-5" data-testid="memory-tuning-card">
      <p className="text-sm font-medium text-[var(--t2)]">检索参数（高级）</p>
      <p className="mt-1 text-xs text-[var(--t6)]">
        记忆注入的混合打分与容量口径。留空 = 用默认值；保存后下一条消息即生效。
      </p>
      <div className="mt-3 grid grid-cols-2 gap-2 sm:grid-cols-4">
        {MEMORY_TUNING_FIELDS.map((f) => (
          <label key={f.key} className="block">
            <span className="text-xs text-[var(--t5)]">{f.label}</span>
            <input
              value={tuning[f.key] ?? ""}
              placeholder={`默认 ${f.def}`}
              inputMode={f.int ? "numeric" : "decimal"}
              step={f.step}
              disabled={!loaded}
              onChange={(e) =>
                setTuning((t) => ({ ...t, [f.key]: e.target.value }))
              }
              data-testid={`tuning-${f.key}`}
              className="nm-inset mt-0.5 w-full px-2 py-1 text-xs text-[var(--t2)]"
            />
          </label>
        ))}
      </div>
      <div className="mt-3 flex items-center gap-2">
        <button
          className="nm-btn px-3 py-1.5 text-xs text-[var(--t3)] disabled:opacity-50"
          onClick={() => void save()}
          disabled={busy || !loaded}
          data-testid="btn-tuning-save"
        >
          保存检索参数
        </button>
        {msg && <span className="text-xs text-[var(--t5)]">{msg}</span>}
      </div>
    </div>
  );
}
