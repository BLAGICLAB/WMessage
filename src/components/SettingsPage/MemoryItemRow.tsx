// 记忆列表单行：展示态（徽标/内容/重要度/来源/访问次数/时间）+ 编辑态表单。

import { Pencil, Star, Trash2 } from "lucide-react";
import { IconButton } from "../../ui/IconButton";
import { formatShortDateTime } from "../../format";
import { KIND_LABELS, SOURCE_LABELS, type MemItemView } from "./memoryPanelShared";

interface MemoryItemRowProps {
  m: MemItemView;
  editingId: string | null;
  setEditingId: (id: string | null) => void;
  editContent: string;
  setEditContent: (value: string) => void;
  editImportance: number;
  setEditImportance: (value: number) => void;
  editKind: string;
  setEditKind: (value: string) => void;
  busy: boolean;
  startEdit: (m: MemItemView) => void;
  saveEdit: () => void;
  removeItem: (m: MemItemView) => void;
}

export function MemoryItemRow(props: MemoryItemRowProps) {
  const {
    m,
    editingId,
    setEditingId,
    editContent,
    setEditContent,
    editImportance,
    setEditImportance,
    editKind,
    setEditKind,
    busy,
    startEdit,
    saveEdit,
    removeItem,
  } = props;
  return editingId === m.id ? (
      <div key={m.id} className="rounded-xl nm-inset px-3 py-2">
        <textarea
          value={editContent}
          onChange={(e) => setEditContent(e.target.value)}
          rows={3}
          aria-label="编辑记忆内容"
          className="nm-inset w-full rounded-lg px-2.5 py-1.5 text-xs text-[var(--t3)] outline-none"
        />
        <div className="mt-1.5 flex items-center gap-2">
          <label className="flex shrink-0 items-center gap-1 text-xs text-[var(--t3)]">
            重要度
            <select
              value={editImportance}
              onChange={(e) =>
                setEditImportance(Number(e.target.value))
              }
              aria-label="记忆重要度"
              className="nm-inset rounded-lg px-1.5 py-1 text-xs text-[var(--t3)] outline-none"
            >
              {[1, 2, 3, 4, 5].map((n) => (
                <option key={n} value={n}>
                  {n}
                </option>
              ))}
            </select>
          </label>
          <label className="flex shrink-0 items-center gap-1 text-xs text-[var(--t3)]">
            类型
            <select
              value={editKind}
              onChange={(e) => setEditKind(e.target.value)}
              aria-label="记忆类型"
              className="nm-inset rounded-lg px-1.5 py-1 text-xs text-[var(--t3)] outline-none"
            >
              {Object.entries(KIND_LABELS).map(([k, label]) => (
                <option key={k} value={k}>
                  {label}
                </option>
              ))}
            </select>
          </label>
          <span className="flex-1" />
          <button
            type="button"
            className="nm-btn shrink-0 px-2.5 py-1 text-xs text-[var(--t2)]"
            onClick={saveEdit}
            disabled={busy}
          >
            保存
          </button>
          <button
            type="button"
            className="nm-btn shrink-0 px-2.5 py-1 text-xs text-[var(--t5)]"
            onClick={() => setEditingId(null)}
            disabled={busy}
          >
            取消
          </button>
        </div>
      </div>
    ) : (
      <div
        key={m.id}
        className="flex items-center gap-2 rounded-xl px-3 py-2 nm-outset"
      >
        <span
          className={`nm-tag shrink-0 text-xs${m.hasEmbedding ? "" : " opacity-50"}`}
          title={
            m.hasEmbedding
              ? "语义向量可用"
              : "无向量（关键词模式检索）"
          }
        >
          {KIND_LABELS[m.kind] ?? m.kind}
        </span>
        <span
          className="min-w-0 flex-1 truncate text-xs text-[var(--t2)]"
          title={m.content}
        >
          {m.content}
        </span>
        <span
          className="shrink-0 font-mono text-xs text-[var(--t5)]"
          title={`重要度 ${m.importance}/5`}
        >
          <Star
            size={10}
            aria-hidden
            className="inline-block align-[-1px]"
          />
          {m.importance}
        </span>
        <span className="nm-tag shrink-0 text-xs">
          {SOURCE_LABELS[m.source] ?? m.source}
        </span>
        {/* 被想起次数：行内直显（= 聊天注入命中的累计次数；面板搜索不计入） */}
        {m.accessCount > 0 && (
          <span
            className="shrink-0 text-xs text-[var(--t6)]"
            title="被聊天注入命中的次数"
          >
            想起 {m.accessCount}
          </span>
        )}
        <span
          className="shrink-0 text-xs text-[var(--t6)]"
          title={`更新于 ${formatShortDateTime(m.updatedAt)}`}
        >
          {formatShortDateTime(m.updatedAt)}
        </span>
        <IconButton
          aria-label="编辑记忆"
          title="编辑记忆"
          className="shrink-0 text-[var(--t5)] hover:text-[var(--t2)]"
          onClick={() => startEdit(m)}
          disabled={busy}
        >
          <Pencil size={13} aria-hidden />
        </IconButton>
        <IconButton
          aria-label="删除记忆"
          title="删除记忆"
          className="shrink-0 text-[var(--t5)] hover:text-[var(--danger)]"
          onClick={() => removeItem(m)}
          disabled={busy}
        >
          <Trash2 size={13} aria-hidden />
        </IconButton>
      </div>
    );
}
