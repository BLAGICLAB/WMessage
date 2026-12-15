import { useState } from "react";
import { FileText } from "lucide-react";
import { openAppSessionFile, SessionUiNode } from "../../lib/apps";
import { formatCommandError, handleCommandError } from "../../lib/errorHandler";

type InputValues = Record<string, string>;

interface SessionUiViewProps {
  appId: string;
  runId: number;
  nodes: SessionUiNode[];
  ended: boolean;
  /** 发送动作给后端；失败时由本组件在界面内 inline 展示错误 */
  onAction: (action: string, payload: Record<string, unknown>) => Promise<void>;
}

function isRecord(v: unknown): v is Record<string, unknown> {
  return typeof v === "object" && v !== null && !Array.isArray(v);
}

function str(v: unknown): string {
  return typeof v === "string" ? v : "";
}

/** 动作名：`action` 非空取它，否则取节点 `id` */
function actionNameOf(node: Record<string, unknown>): string | null {
  const pick = (k: string) => str(node[k]).trim();
  const name = pick("action") || pick("id");
  return name || null;
}

function collectInitialValues(nodes: unknown, out: InputValues): void {
  if (!Array.isArray(nodes)) return;
  for (const raw of nodes) {
    if (!isRecord(raw)) continue;
    if (raw.type === "input") {
      const id = str(raw.id);
      if (!id) continue;
      const v = raw.value;
      out[id] = v == null ? "" : typeof v === "string" ? v : String(v);
    } else if (raw.type === "card") {
      collectInitialValues(raw.children, out);
    }
  }
}

/** 当前 UI 树所有 input 的扁平值对象 `{ [inputId]: value }`（number 合法数字转 number） */
function collectPayload(
  nodes: unknown,
  values: InputValues,
): Record<string, unknown> {
  const out: Record<string, unknown> = {};
  if (!Array.isArray(nodes)) return out;
  for (const raw of nodes) {
    if (!isRecord(raw)) continue;
    if (raw.type === "input") {
      const id = str(raw.id);
      if (!id) continue;
      const val = values[id] ?? "";
      if (raw.kind === "number" && val.trim() !== "") {
        const num = Number(val);
        out[id] = Number.isFinite(num) ? num : val;
      } else {
        out[id] = val;
      }
    } else if (raw.type === "card") {
      Object.assign(out, collectPayload(raw.children, values));
    }
  }
  return out;
}

function formatCell(v: unknown): string {
  if (v == null) return "—";
  if (typeof v === "string") return v;
  if (typeof v === "number" || typeof v === "boolean") return String(v);
  try {
    return JSON.stringify(v);
  } catch {
    return String(v);
  }
}

/** 稳定的序列 key（表格行/列表项没有业务 id 时用；规则禁直接在用索引做 key） */
function indexedKey(prefix: string, index: number): string {
  return `${prefix}-${index}`;
}

function optionPairs(raw: unknown): { value: string; label: string }[] {
  if (!Array.isArray(raw)) return [];
  const out: { value: string; label: string }[] = [];
  for (const item of raw) {
    if (typeof item === "string" || typeof item === "number") {
      out.push({ value: String(item), label: String(item) });
    } else if (isRecord(item)) {
      const val = item.value ?? item.label;
      if (val == null) continue;
      out.push({
        value: String(val),
        label: item.label != null ? String(item.label) : String(val),
      });
    }
  }
  return out;
}

/** 声明式会话 UI 渲染器：8 种白名单节点按数据渲染（无 HTML 注入、无任意 JS），
 *  未知节点降级为文本提示；动作 payload = 当前所有输入值。 */
export function SessionUiView({
  appId,
  runId,
  nodes,
  ended,
  onAction,
}: SessionUiViewProps) {
  const [values, setValues] = useState<InputValues>(() => {
    const init: InputValues = {};
    collectInitialValues(nodes, init);
    return init;
  });
  const [err, setErr] = useState<string | null>(null);

  const send = (name: string, payload: Record<string, unknown>) => {
    if (ended) return;
    setErr(null);
    void onAction(name, payload).catch((e) => {
      setErr(formatCommandError(e) || "发送动作失败");
    });
  };

  const trigger = (node: Record<string, unknown>, override?: InputValues) => {
    const name = actionNameOf(node);
    if (!name) return;
    send(name, collectPayload(nodes, override ?? values));
  };

  const openFile = (path: string) => {
    if (!path) return;
    setErr(null);
    void openAppSessionFile(appId, runId, path).catch((e) => {
      handleCommandError(e, "打开产物文件", { silent: true });
      setErr(formatCommandError(e) || "打开产物文件失败");
    });
  };

  const renderNode = (raw: unknown, key: string): React.ReactNode => {
    if (!isRecord(raw)) {
      return <UnknownNode key={key} typeName="未知" />;
    }
    const ty = str(raw.type);
    switch (ty) {
      case "text": {
        const text = raw.text == null ? "" : String(raw.text);
        return (
          <p
            key={key}
            className="whitespace-pre-wrap break-words text-xs leading-relaxed text-[var(--t2)]"
          >
            {text}
          </p>
        );
      }
      case "input": {
        const id = str(raw.id);
        const stateKey = id || key;
        const label = str(raw.label) || id || "输入";
        const kind =
          raw.kind === "number" || raw.kind === "select" ? raw.kind : "text";
        const cur = values[stateKey] ?? "";
        const placeholder = str(raw.placeholder) || undefined;
        const setVal = (v: string) =>
          setValues((prev) => ({ ...prev, [stateKey]: v }));
        if (kind === "select") {
          const opts = optionPairs(raw.options);
          const extra =
            cur !== "" && !opts.some((o) => o.value === cur)
              ? [{ value: cur, label: cur }]
              : [];
          return (
            <label key={key} className="flex flex-col gap-1">
              <span className="text-[11px] text-[var(--t5)]">{label}</span>
              <select
                aria-label={label}
                disabled={ended}
                value={cur}
                onChange={(e) => {
                  const v = e.target.value;
                  setVal(v);
                  const name = actionNameOf(raw);
                  if (name && !ended) {
                    const next = { ...values };
                    if (id) next[id] = v;
                    send(name, collectPayload(nodes, next));
                  }
                }}
                className="nm-input w-full px-2 py-1.5 text-xs"
              >
                {cur === "" && <option value="">请选择</option>}
                {[...opts, ...extra].map((o) => (
                  <option key={o.value} value={o.value}>
                    {o.label}
                  </option>
                ))}
              </select>
            </label>
          );
        }
        return (
          <label key={key} className="flex flex-col gap-1">
            <span className="text-[11px] text-[var(--t5)]">{label}</span>
            <input
              aria-label={label}
              type={kind === "number" ? "number" : "text"}
              step={kind === "number" ? "any" : undefined}
              disabled={ended}
              value={cur}
              placeholder={placeholder}
              onChange={(e) => setVal(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter") {
                  e.preventDefault();
                  trigger(raw);
                }
              }}
              className="nm-input w-full px-2 py-1.5 text-xs"
            />
          </label>
        );
      }
      case "button": {
        const label = str(raw.label) || str(raw.id) || "按钮";
        const primary = raw.primary === true;
        const disabled = ended || raw.disabled === true;
        return (
          <button
            key={key}
            type="button"
            disabled={disabled}
            onClick={() => trigger(raw)}
            className={
              primary
                ? "nm-btn-brand flex h-8 items-center justify-center gap-1.5 rounded-[var(--r-sm)] px-3 text-xs font-medium disabled:opacity-60"
                : "nm-btn flex h-8 items-center justify-center gap-1.5 rounded-[var(--r-sm)] px-3 text-xs disabled:opacity-60"
            }
          >
            {label}
          </button>
        );
      }
      case "card": {
        const title = str(raw.title);
        const children = Array.isArray(raw.children) ? raw.children : [];
        return (
          <section
            key={key}
            className="flex flex-col gap-2.5 rounded-[var(--r-md)] border border-[var(--edge)] bg-[var(--surface)] p-3"
          >
            {title && (
              <h4 className="text-xs font-semibold text-[var(--t1)]">
                {title}
              </h4>
            )}
            {children.map((c, i) => renderNode(c, `${key}:${i}`))}
          </section>
        );
      }
      case "table": {
        const colsRaw = Array.isArray(raw.columns) ? raw.columns : [];
        const columns = colsRaw.flatMap((c) => {
          if (!isRecord(c)) return [];
          const k = str(c.key);
          if (!k) return [];
          return [{ key: k, label: str(c.label) || k }];
        });
        const rows = Array.isArray(raw.rows) ? raw.rows : [];
        return (
          <div
            key={key}
            className="overflow-auto rounded-[var(--r-sm)] border border-[var(--edge)]"
          >
            <table className="w-full text-left text-[11px]">
              <thead>
                <tr className="border-b border-[var(--edge)]">
                  {columns.map((c) => (
                    <th
                      key={c.key}
                      className="px-2 py-1 font-medium text-[var(--t4)]"
                    >
                      {c.label}
                    </th>
                  ))}
                </tr>
              </thead>
              <tbody>
                {rows.map((row, ri) => (
                  <tr
                    key={indexedKey("row", ri)}
                    className="border-b border-[var(--edge)] last:border-0"
                  >
                    {columns.map((c, ci) => {
                      const cell = Array.isArray(row)
                        ? row[ci]
                        : isRecord(row)
                          ? row[c.key]
                          : undefined;
                      return (
                        <td key={c.key} className="px-2 py-1 text-[var(--t2)]">
                          {formatCell(cell)}
                        </td>
                      );
                    })}
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        );
      }
      case "list": {
        const items = Array.isArray(raw.items) ? raw.items : [];
        return (
          <ul
            key={key}
            className="list-disc space-y-1 pl-4 text-xs text-[var(--t2)]"
          >
            {items.map((item, i) => (
              <li key={indexedKey("item", i)} className="break-words">
                {formatCell(item)}
              </li>
            ))}
          </ul>
        );
      }
      case "progress": {
        const num =
          typeof raw.value === "number" ? raw.value : Number(raw.value);
        const value = Number.isFinite(num) ? Math.min(1, Math.max(0, num)) : 0;
        const pct = Math.round(value * 100);
        const label = str(raw.label);
        return (
          <div key={key} className="flex flex-col gap-1">
            {label && (
              <div className="flex items-center justify-between text-[11px] text-[var(--t4)]">
                <span>{label}</span>
                <span className="tabular-nums">{pct}%</span>
              </div>
            )}
            <div
              role="progressbar"
              aria-valuemin={0}
              aria-valuemax={100}
              aria-valuenow={pct}
              className="h-2 w-full overflow-hidden rounded-full bg-[var(--edge)]"
            >
              <div
                className="h-full rounded-full bg-[var(--brand)]"
                style={{ width: `${pct}%` }}
              />
            </div>
          </div>
        );
      }
      case "file": {
        const path = str(raw.path);
        const label = str(raw.label) || path || "文件";
        return (
          <button
            key={key}
            type="button"
            disabled={!path}
            onClick={() => openFile(path)}
            className="nm-btn flex h-8 w-fit items-center gap-1.5 rounded-[var(--r-sm)] px-2.5 text-xs text-[var(--t3)] disabled:opacity-60"
          >
            <FileText size={12} aria-hidden />
            {label}
          </button>
        );
      }
      default:
        return <UnknownNode key={key} typeName={ty || "未知"} />;
    }
  };

  return (
    <div className="flex flex-col gap-2.5">
      {nodes.length === 0 && (
        <p className="text-[11px] text-[var(--t5)]">当前界面为空</p>
      )}
      {nodes.map((node, i) => renderNode(node, String(i)))}
      {err && (
        <p role="alert" className="text-xs text-[var(--danger)]">
          {err}
        </p>
      )}
    </div>
  );
}

function UnknownNode({ typeName }: { typeName: string }) {
  return (
    <p className="rounded-[var(--r-sm)] border border-dashed border-[var(--edge)] px-2 py-1 text-[11px] text-[var(--t4)]">
      {`[不支持的节点类型：${typeName}]`}
    </p>
  );
}
