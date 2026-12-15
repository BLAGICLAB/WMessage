import { useState } from "react";
import { Loader2, Play } from "lucide-react";
import { App, parseInputSchema } from "../../lib/apps";

function initialValues(rawSchema: string): Record<string, string> {
  const s = parseInputSchema(rawSchema);
  const out: Record<string, string> = {};
  if (s?.kind === "form") {
    for (const f of s.fields) out[f.key] = "";
  }
  return out;
}

/** 工作台左侧输入区：文件夹模式走「清空 input/ → 选文件 → 导入 → 运行」，表单模式按 schema 收集字段 */
export function AppInputPanel({
  app,
  running,
  onRun,
}: {
  app: App;
  running: boolean;
  /** 文件夹模式传 null；表单模式传已校验的字段对象 */
  onRun: (params: Record<string, unknown> | null) => void;
}) {
  const schema = parseInputSchema(app.inputSchema);
  const fields = schema?.kind === "form" ? schema.fields : null;
  const [values, setValues] = useState<Record<string, string>>(() =>
    initialValues(app.inputSchema),
  );
  const [err, setErr] = useState<string | null>(null);

  if (!fields) {
    return (
      <section className="nm-card flex flex-col gap-3 p-4">
        <h3 className="text-xs font-semibold text-[var(--t1)]">输入</h3>
        <div className="nm-inset rounded-[var(--r-sm)] p-2.5 text-[11px] leading-relaxed text-[var(--t4)]">
          文件夹模式：点「运行」会先清空 <code>input/</code>，再选择本次输入文件（复制进
          <code>input/</code>，原件不动），然后启动脚本。约定目录：
          <code>data/</code> <code>input/</code> <code>output/</code>。
        </div>
        <form
          onSubmit={(e) => {
            e.preventDefault();
            onRun(null);
          }}
        >
          <button
            type="submit"
            disabled={running}
            className="nm-btn-brand flex h-8 w-full items-center justify-center gap-1.5 rounded-[var(--r-sm)] px-3 text-xs font-medium disabled:opacity-60"
          >
            {running ? (
              <Loader2 size={13} aria-hidden className="wmsg-activity" />
            ) : (
              <Play size={13} aria-hidden />
            )}
            {running ? "运行中…" : "运行"}
          </button>
        </form>
        <ManualDetails manual={app.manual} />
      </section>
    );
  }

  const submit = () => {
    const params: Record<string, unknown> = {};
    for (const f of fields) {
      const raw = (values[f.key] ?? "").trim();
      if (!raw) {
        if (f.required) {
          setErr(`请填写「${f.label}」`);
          return;
        }
        continue;
      }
      if (f.type === "number") {
        const n = Number(raw);
        if (!Number.isFinite(n)) {
          setErr(`「${f.label}」必须是数字`);
          return;
        }
        params[f.key] = n;
      } else {
        params[f.key] = raw;
      }
    }
    setErr(null);
    onRun(params);
  };

  return (
    <section className="nm-card flex flex-col gap-3 p-4">
      <h3 className="text-xs font-semibold text-[var(--t1)]">输入</h3>
      <form
        className="flex flex-col gap-2.5"
        onSubmit={(e) => {
          e.preventDefault();
          submit();
        }}
      >
        {fields.length === 0 && (
          <p className="text-[11px] text-[var(--t5)]">
            该程序没有输入字段，直接点「运行」即可。
          </p>
        )}
        {fields.map((f) => (
          <label key={f.key} className="flex flex-col gap-1">
            <span className="text-[11px] text-[var(--t5)]">
              {f.label}
              {f.required ? " *" : ""}
            </span>
            <input
              aria-label={f.label}
              type={f.type === "number" ? "number" : f.type === "date" ? "date" : "text"}
              step={f.type === "number" ? "any" : undefined}
              value={values[f.key] ?? ""}
              onChange={(e) =>
                setValues((prev) => ({ ...prev, [f.key]: e.target.value }))
              }
              placeholder={f.placeholder}
              className="nm-input w-full px-2 py-1.5 text-xs"
            />
          </label>
        ))}
        {err && (
          <p role="alert" className="text-xs text-[var(--danger)]">
            {err}
          </p>
        )}
        <button
          type="submit"
          disabled={running}
          className="nm-btn-brand flex h-8 w-full items-center justify-center gap-1.5 rounded-[var(--r-sm)] px-3 text-xs font-medium disabled:opacity-60"
        >
          {running ? (
            <Loader2 size={13} aria-hidden className="wmsg-activity" />
          ) : (
            <Play size={13} aria-hidden />
          )}
          {running ? "运行中…" : "运行"}
        </button>
      </form>
      <ManualDetails manual={app.manual} />
    </section>
  );
}

function ManualDetails({ manual }: { manual: string }) {
  if (!manual.trim()) return null;
  return (
    <details className="rounded-[var(--r-sm)] border border-[var(--edge)] bg-[var(--surface)] px-2.5 py-1.5">
      <summary className="cursor-pointer text-[11px] text-[var(--t4)]">
        使用说明
      </summary>
      <div className="mt-1 whitespace-pre-wrap text-[11px] leading-relaxed text-[var(--t3)]">
        {manual}
      </div>
    </details>
  );
}
