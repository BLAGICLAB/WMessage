// 工作区卡片：标题行（拖拽手柄 / 标题编辑 / 折叠 / 删除）+ 链接网格与编辑表单。
// 可排序外壳（useSortable）与卡片视图同文件：拖拽 listeners 只挂在标题行手柄上。

import { useSortable } from "@dnd-kit/sortable";
import { CSS } from "@dnd-kit/utilities";
import {
  FileText,
  Folder,
  FolderOpen,
  GripVertical,
  Link2,
  Pencil,
  Trash2,
} from "lucide-react";
import type { WorkspaceItem, WorkspaceLink } from "../types";
import { basename } from "../format";
import { IconButton } from "../ui/IconButton";
import { FoldToggle } from "./FoldToggle";
import { stopPointer as stop } from "../lib/stopPointer";

export interface WorkspaceLinkDraft {
  displayName: string;
  targetUri: string;
  kind: WorkspaceLink["kind"];
}

export interface WorkspaceEditingLink {
  itemId: string;
  linkId: string;
  displayName: string;
  targetUri: string;
  kind: WorkspaceLink["kind"];
}

/** 链接展示名：displayName 为空时回退（文件/文件夹用文件名，网址用地址本身） */
function linkDisplayName(link: WorkspaceLink): string {
  const alias = link.displayName?.trim();
  if (alias) return alias;
  if (link.kind === "url") return link.targetUri;
  return basename(link.targetUri) || link.targetUri;
}

interface WorkspaceItemCardProps {
  it: WorkspaceItem;
  editingId: string | null;
  setEditingId: (id: string | null) => void;
  commitTitle: (id: string, title: string) => void;
  toggleCollapsed: (id: string) => void;
  removeItem: (id: string) => void;
  editingLink: WorkspaceEditingLink | null;
  setEditingLink: (next: WorkspaceEditingLink | null) => void;
  commitEditLink: () => void;
  draft: WorkspaceLinkDraft;
  setDraft: (next: WorkspaceLinkDraft) => void;
  draftFor: string | null;
  pickLocal: (directory: boolean) => void;
  commitAddLink: (id: string) => void;
  openAddForm: (id: string) => void;
  setDraftFor: (id: string | null) => void;
  openLink: (link: WorkspaceLink) => void;
  removeLink: (id: string, linkId: string) => void;
}

/** 工作区可排序卡片：useSortable 注入拖拽能力，☰ 手柄 listeners 交给标题行 */
export function WorkspaceItemCard(props: WorkspaceItemCardProps) {
  const {
    it,
    editingId,
    setEditingId,
    commitTitle,
    toggleCollapsed,
    removeItem,
    editingLink,
    setEditingLink,
    commitEditLink,
    draft,
    setDraft,
    draftFor,
    pickLocal,
    commitAddLink,
    openAddForm,
    setDraftFor,
    openLink,
    removeLink,
  } = props;
  const {
    attributes,
    listeners,
    setNodeRef,
    transform,
    transition,
    isDragging,
  } = useSortable({ id: it.id });
  const style = { transform: CSS.Transform.toString(transform), transition };
  return (
    <div
      ref={setNodeRef}
      style={style}
      {...attributes}
      className={`group nm-card p-4 ${isDragging ? "opacity-70" : ""}`}
    >
      <div>
        {/* 标题行：☰ 拖拽手柄 + 标题 + 折叠开关 + 删除 */}
        <div className="flex items-center gap-2">
          <span
            {...listeners}
            title="拖拽排序"
            className="shrink-0 w-4 h-4 flex items-center justify-center text-[12px] leading-none text-[var(--t5)] rounded hover:bg-[var(--hover-bg)] opacity-0 group-hover:opacity-100 transition-opacity duration-[var(--dur-chip)] ease-[var(--ease-out)] cursor-grab active:cursor-grabbing"
          >
            <GripVertical size={12} aria-hidden />
          </span>
          {editingId === it.id ? (
            <input
              autoFocus
              defaultValue={it.title}
              className="nm-inset min-w-0 flex-1 rounded-xl px-3 py-1.5 text-sm font-medium text-[var(--t1)] outline-none"
              onFocus={(e) => e.currentTarget.select()}
              onBlur={(e) =>
                commitTitle(it.id, e.currentTarget.value)
              }
              onKeyDown={(e) => {
                if (e.key === "Enter")
                  commitTitle(
                    it.id,
                    (e.target as HTMLInputElement).value,
                  );
                if (e.key === "Escape") setEditingId(null);
              }}
            />
          ) : (
            <button
              className="min-w-0 flex-1 truncate text-left text-sm font-medium text-[var(--t1)]"
              title="点击编辑标题"
              onClick={() => setEditingId(it.id)}
            >
              {it.title}
            </button>
          )}
          <FoldToggle
            collapsed={!!it.collapsed}
            onToggle={() => toggleCollapsed(it.id)}
          />
          <IconButton
            className="w-5 h-5 rounded-full text-xs hover:text-[var(--danger)]"
            title="删除工作区"
            onClick={() => removeItem(it.id)}
          >
            <Trash2 size={13} aria-hidden />
          </IconButton>
        </div>

        {/* 折叠展开内容：链接三列网格，从左到右 */}
        {!it.collapsed && (
          <div className="mt-3">
            {it.links.length === 0 && !editingLink && (
              <p className="text-xs text-[var(--t5)]">还没有链接</p>
            )}

            {it.links.length > 0 && (
              <div className="grid grid-cols-3 gap-2">
                {it.links.map((link) =>
                  editingLink?.linkId === link.id ? (
                    /* 编辑态：占满三列，双字段表单 */
                    <div
                      key={link.id}
                      className="nm-inset col-span-3 flex flex-wrap items-center gap-2 rounded-xl px-3 py-2"
                    >
                      <span className="text-[10px] text-[var(--t5)]">
                        显示名称
                      </span>
                      <input
                        autoFocus
                        value={editingLink.displayName}
                        placeholder="别名（可自由修改）"
                        className="nm-inset min-w-0 flex-1 rounded-lg px-2 py-1 text-xs text-[var(--t3)] outline-none"
                        onChange={(e) =>
                          setEditingLink({
                            ...editingLink,
                            displayName: e.target.value,
                          })
                        }
                        onKeyDown={(e) => {
                          if (
                            e.key === "Enter" &&
                            !e.nativeEvent.isComposing
                          )
                            commitEditLink();
                        }}
                        onPointerDown={stop}
                      />
                      <span className="text-[10px] text-[var(--t5)]">
                        目标地址
                      </span>
                      <input
                        value={editingLink.targetUri}
                        className="nm-inset min-w-0 flex-1 rounded-lg px-2 py-1 text-xs text-[var(--t3)] outline-none"
                        onChange={(e) =>
                          setEditingLink({
                            ...editingLink,
                            targetUri: e.target.value,
                          })
                        }
                        onKeyDown={(e) => {
                          if (
                            e.key === "Enter" &&
                            !e.nativeEvent.isComposing
                          )
                            commitEditLink();
                        }}
                        onPointerDown={stop}
                      />
                      <button
                        className="nm-btn shrink-0 px-3 py-1 text-xs text-[var(--t3)]"
                        onClick={commitEditLink}
                        onPointerDown={stop}
                      >
                        保存
                      </button>
                      <button
                        className="shrink-0 px-2 py-1 text-xs text-[var(--t5)]"
                        onClick={() => setEditingLink(null)}
                        onPointerDown={stop}
                      >
                        取消
                      </button>
                    </div>
                  ) : (
                    <div
                      key={link.id}
                      className="nm-inset group/link relative rounded-xl px-2.5 py-2 cursor-pointer"
                      onClick={() => openLink(link)}
                    >
                      <div className="flex items-center gap-1.5">
                        <span className="shrink-0 text-xs inline-flex">
                          {link.kind === "url" ? (
                            <Link2 size={11} aria-hidden />
                          ) : link.kind === "folder" ? (
                            <Folder size={11} aria-hidden />
                          ) : (
                            <FileText size={11} aria-hidden />
                          )}
                        </span>
                        <span
                          className="min-w-0 flex-1 truncate text-xs font-medium text-[var(--t2)]"
                          title={linkDisplayName(link)}
                        >
                          {linkDisplayName(link)}
                        </span>
                      </div>
                      <p
                        className="mt-1 truncate text-[10px] text-[var(--t5)]"
                        title={link.targetUri}
                      >
                        {link.targetUri}
                      </p>
                      {/* 悬停操作：编辑别名 / 删除 */}
                      <div
                        className="absolute right-1 top-1 hidden group-hover/link:flex gap-0.5"
                        onPointerDown={stop}
                        onClick={(e) => e.stopPropagation()}
                      >
                        <IconButton
                          className="w-5 h-5 rounded-full text-[10px] hover:text-[var(--brand)]"
                          title="编辑显示名称/目标地址"
                          onClick={() =>
                            setEditingLink({
                              itemId: it.id,
                              linkId: link.id,
                              displayName: link.displayName,
                              targetUri: link.targetUri,
                              kind: link.kind,
                            })
                          }
                        >
                          <Pencil size={12} aria-hidden />
                        </IconButton>
                        <IconButton
                          className="w-5 h-5 rounded-full text-[10px] hover:text-[var(--danger)]"
                          title="删除链接"
                          onClick={() => removeLink(it.id, link.id)}
                        >
                          <Trash2 size={12} aria-hidden />
                        </IconButton>
                      </div>
                    </div>
                  ),
                )}
              </div>
            )}

            {/* 添加链接区：显示名称 + 目标地址双字段 */}
            {draftFor === it.id ? (
              <div className="mt-2 flex flex-wrap items-center gap-2">
                <span className="text-[10px] text-[var(--t5)]">
                  显示名称
                </span>
                <input
                  autoFocus
                  value={draft.displayName}
                  placeholder="别名（选文件自动填文件名，可改）"
                  className="nm-inset min-w-0 flex-1 rounded-lg px-2 py-1 text-xs text-[var(--t3)] outline-none"
                  onChange={(e) =>
                    setDraft({
                      ...draft,
                      displayName: e.target.value,
                    })
                  }
                  onPointerDown={stop}
                />
                <span className="text-[10px] text-[var(--t5)]">
                  目标地址
                </span>
                <input
                  value={draft.targetUri}
                  placeholder="网址或路径"
                  className="nm-inset min-w-0 flex-1 rounded-lg px-2 py-1 text-xs text-[var(--t3)] outline-none"
                  onChange={(e) =>
                    setDraft({
                      ...draft,
                      targetUri: e.target.value,
                    })
                  }
                  onKeyDown={(e) => {
                    if (
                      e.key === "Enter" &&
                      !e.nativeEvent.isComposing
                    )
                      commitAddLink(it.id);
                  }}
                  onPointerDown={stop}
                />
                <button
                  className="nm-btn shrink-0 px-2.5 py-1 text-xs text-[var(--t3)]"
                  title="选择文件（自动预填文件名到显示名称）"
                  onClick={() => pickLocal(false)}
                  onPointerDown={stop}
                >
                  <FileText size={12} aria-hidden />
                </button>
                <button
                  className="nm-btn shrink-0 px-2.5 py-1 text-xs text-[var(--t3)]"
                  title="选择文件夹"
                  onClick={() => pickLocal(true)}
                  onPointerDown={stop}
                >
                  <FolderOpen size={12} aria-hidden />
                </button>
                <button
                  className="nm-btn shrink-0 px-3 py-1 text-xs text-[var(--t3)]"
                  onClick={() => commitAddLink(it.id)}
                  onPointerDown={stop}
                >
                  添加
                </button>
                <button
                  className="shrink-0 px-2 py-1 text-xs text-[var(--t5)]"
                  onClick={() => setDraftFor(null)}
                  onPointerDown={stop}
                >
                  取消
                </button>
              </div>
            ) : (
              <button
                className="mt-2 text-xs text-[var(--brand)] hover:text-[var(--brand-strong)]"
                onClick={() => openAddForm(it.id)}
              >
                ＋ 添加链接
              </button>
            )}
          </div>
        )}
      </div>
    </div>
  );
}
