// 待确认记忆队列（confirm 档自动抽取产物）：全部/单条收下或忽略。

import { Star } from "lucide-react";
import { KIND_LABELS, type MemPendingView } from "./memoryPanelShared";

interface MemoryPendingSectionProps {
  pending: MemPendingView[];
  pendingBusy: boolean;
  actOnPending: (ids: number[], action: "approve" | "reject") => void;
  confirm: (message: string) => Promise<boolean>;
}

export function MemoryPendingSection({
  pending,
  pendingBusy,
  actOnPending,
  confirm,
}: MemoryPendingSectionProps) {
  if (pending.length === 0) return null;
  return (
    <div className="rounded-xl nm-inset px-3 py-2">
      <div className="flex items-center gap-2">
        <p className="min-w-0 flex-1 text-xs font-medium text-[var(--t3)]">
          待确认记忆（{pending.length}）——来自自动抽取，收下后进入记忆库
        </p>
        <button
          type="button"
          className="nm-btn shrink-0 px-2 py-1 text-xs text-[var(--t2)]"
          onClick={() =>
            actOnPending(
              pending.map((p) => p.id),
              "approve",
            )
          }
          disabled={pendingBusy}
        >
          全部收下
        </button>
        <button
          type="button"
          className="nm-btn shrink-0 px-2 py-1 text-xs text-[var(--t5)]"
          onClick={async () => {
            if (
              await confirm(
                `忽略全部 ${pending.length} 条待确认记忆？忽略后不会入库，无法恢复。`,
              )
            ) {
              actOnPending(
                pending.map((p) => p.id),
                "reject",
              );
            }
          }}
          disabled={pendingBusy}
        >
          全部忽略
        </button>
      </div>
      <div className="mt-1.5 max-h-60 space-y-1 overflow-y-auto">
        {pending.map((p) => (
          <div key={p.id} className="flex items-center gap-2">
            <span className="nm-tag shrink-0 text-xs">
              {KIND_LABELS[p.kind] ?? p.kind}
            </span>
            <span
              className="min-w-0 flex-1 truncate text-xs text-[var(--t2)]"
              title={p.content}
            >
              {p.content}
            </span>
            <span
              className="shrink-0 font-mono text-xs text-[var(--t5)]"
              title={`重要度 ${p.importance}/5`}
            >
              <Star
                size={10}
                aria-hidden
                className="inline-block align-[-1px]"
              />
              {p.importance}
            </span>
            <button
              type="button"
              aria-label={`收下：${p.content}`}
              title="收下入库"
              className="nm-btn shrink-0 px-2 py-0.5 text-xs text-[var(--t2)]"
              onClick={() => actOnPending([p.id], "approve")}
              disabled={pendingBusy}
            >
              收下
            </button>
            <button
              type="button"
              aria-label={`忽略：${p.content}`}
              title="忽略并丢弃"
              className="nm-btn shrink-0 px-2 py-0.5 text-xs text-[var(--t5)]"
              onClick={() => actOnPending([p.id], "reject")}
              disabled={pendingBusy}
            >
              忽略
            </button>
          </div>
        ))}
      </div>
    </div>
  );
}
