// ChatPanel 子模块：聊天内嵌的程序运行结果卡（apps_invoke 的结构化回执）。
//
// 只按数据渲染，不解析 HTML，不落绝对路径：主操作「打开产物目录」走
// apps_open_output 命令（带 runId 直达本次运行目录，runId 为空开 output/ 根），
// 失败就地提示。

import { useState } from "react";
import { Check, CircleX, FolderOpen } from "lucide-react";
import { openAppOutput } from "../../lib/apps";
import { formatCommandError } from "../../lib/errorHandler";
import type { AppResultCardData } from "./types";

/** 结果字段最多展示的条数：超出部分提示「另有 N 项」 */
const MAX_EXTRA_FIELDS = 6;
/** 单个字段值的展示上限（字符） */
const FIELD_VALUE_MAX = 200;

function formatValue(v: unknown): string {
  let s: string;
  if (v === null || v === undefined) {
    s = "—";
  } else if (typeof v === "string") {
    s = v;
  } else if (typeof v === "number" || typeof v === "boolean") {
    s = String(v);
  } else {
    try {
      s = JSON.stringify(v) ?? String(v);
    } catch {
      s = String(v);
    }
  }
  return s.length > FIELD_VALUE_MAX ? `${s.slice(0, FIELD_VALUE_MAX)}…` : s;
}

export function AppResultCard({ card }: { card: AppResultCardData }) {
  const [opening, setOpening] = useState(false);
  const [openError, setOpenError] = useState<string | null>(null);
  const failed = card.status !== "ok";
  const extras = card.result
    ? Object.entries(card.result).filter(([k]) => k !== "summary")
    : [];
  const shown = extras.slice(0, MAX_EXTRA_FIELDS);

  const handleOpen = async () => {
    setOpenError(null);
    setOpening(true);
    try {
      await openAppOutput(card.appId, card.runId);
    } catch (e) {
      setOpenError(formatCommandError(e));
    } finally {
      setOpening(false);
    }
  };

  return (
    <section
      aria-label={`程序结果：${card.name}`}
      className={`nm-card mt-2 flex min-w-0 flex-col gap-2 rounded-xl p-3 ${
        failed
          ? "border-[color-mix(in_srgb,var(--danger)_35%,transparent)]"
          : ""
      }`}
    >
      <div className="flex flex-wrap items-center gap-2">
        {failed ? (
          <CircleX
            size={14}
            aria-hidden
            className="shrink-0 text-[var(--danger)]"
          />
        ) : (
          <Check
            size={14}
            aria-hidden
            className="shrink-0 text-[var(--success)]"
          />
        )}
        <span aria-hidden className="text-sm leading-none">
          {card.icon}
        </span>
        <p className="text-xs font-semibold text-[var(--t1)]">{card.name}</p>
        <span className="nm-tag text-[10px]">{failed ? "失败" : "完成"}</span>
        <span className="text-[10px] tabular-nums text-[var(--t4)]">
          {(card.durationMs / 1000).toFixed(1)}s
        </span>
        {card.runId !== null && (
          <span className="text-[10px] tabular-nums text-[var(--t5)]">
            #{card.runId}
          </span>
        )}
      </div>

      {card.summary && (
        <p className="whitespace-pre-wrap break-words text-xs leading-relaxed text-[var(--t2)]">
          {card.summary}
        </p>
      )}

      {shown.length > 0 && (
        <dl className="grid grid-cols-[minmax(80px,auto)_minmax(0,1fr)] gap-x-3 gap-y-1 rounded-[var(--r-sm)] border border-[var(--edge)] bg-[var(--surface)] p-2 text-[11px]">
          {shown.map(([k, v]) => (
            <div key={k} className="contents">
              <dt className="truncate text-[var(--t5)]" title={k}>
                {k}
              </dt>
              <dd className="min-w-0 break-words text-[var(--t2)]">
                {formatValue(v)}
              </dd>
            </div>
          ))}
        </dl>
      )}

      {extras.length > shown.length && (
        <p className="text-[10px] text-[var(--t5)]">
          另有 {extras.length - shown.length} 项结果字段未展示
        </p>
      )}

      {card.resultTruncated && (
        <p className="text-[11px] text-[var(--plan-amber)]">
          结果较长，本卡未完整展示
        </p>
      )}

      {card.truncated && (
        <p className="text-[11px] text-[var(--plan-amber)]">
          输出超过 64KB 上限，仅保留开头部分
        </p>
      )}

      {openError && (
        <p role="alert" className="text-[11px] text-[var(--danger)]">
          {openError}
        </p>
      )}

      <div className="flex justify-end">
        <button
          type="button"
          className="nm-btn flex h-7 items-center gap-1.5 rounded-[var(--r-sm)] px-2.5 text-[11px] text-[var(--t3)]"
          disabled={opening}
          onClick={() => void handleOpen()}
        >
          <FolderOpen size={12} aria-hidden />
          {opening ? "打开中…" : "打开产物目录"}
        </button>
      </div>
    </section>
  );
}
