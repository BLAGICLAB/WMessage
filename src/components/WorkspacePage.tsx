import { useEffect, useRef, useState } from "react";
import { emit, listen } from "@tauri-apps/api/event";
import { open } from "@tauri-apps/plugin-dialog";
import { openTarget } from "../lib/openTarget";
import { useConfirm } from "../lib/useConfirm";
import { handleCommandError } from "../lib/errorHandler";
import { unlistenSafe } from "../lib/useTauriListen";
import {
  DndContext,
  DragEndEvent,
  PointerSensor,
  closestCenter,
  useSensor,
  useSensors,
} from "@dnd-kit/core";
import {
  SortableContext,
  arrayMove,
  verticalListSortingStrategy,
} from "@dnd-kit/sortable";
import { FolderOpen } from "lucide-react";
import type { WorkspaceItem, WorkspaceLink } from "../types";
import { basename } from "../format";
import { EmptyState } from "./EmptyState";
import {
  loadWorkspaceFromDb,
  upsertWorkspaceItems,
  deleteWorkspaceRows,
  assignInsertOrder,
} from "../storage";
import {
  WorkspaceItemCard,
  type WorkspaceEditingLink,
  type WorkspaceLinkDraft,
} from "./WorkspaceItemCard";
/** 目标地址是否像网址（scheme 至少两字符——
 *  旧正则单字符即匹配，「C:」被当成 URL scheme，Windows 路径被误存成网址链接） */
const looksLikeUrl = (s: string) =>
  /^https?:\/\//i.test(s) || /^[a-z][a-z0-9+.-]+:/i.test(s);

/** 工作区视图：类似任务卡的静态链接卡片（标题 + 右侧折叠开关 + 三列链接网格） */
export function WorkspacePage() {
  const confirm = useConfirm();
  const [items, setItems] = useState<WorkspaceItem[]>([]);
  const [editingId, setEditingId] = useState<string | null>(null);
  /** 编辑中的链接（显示名称 + 目标地址双字段） */
  const [editingLink, setEditingLink] = useState<WorkspaceEditingLink | null>(
    null,
  );
  /** 新增链接草稿（显示名称 + 目标地址） */
  const [draft, setDraft] = useState<WorkspaceLinkDraft>({
    displayName: "",
    targetUri: "",
    kind: "url",
  });
  const [draftFor, setDraftFor] = useState<string | null>(null);
  /** 写并发守卫：写在飞时 reload 不得落地（防冲乐观态）；错过的刷新写毕补一次 */
  const writeInFlight = useRef(0);
  const reloadQueued = useRef(false);

  const reload = () => {
    // 读失败保持旧数据（判别式契约：失败 ≠ 空库，不能用 [] 冲掉当前列表）；
    // resolve 时若已有新写在飞，同样改走排队（防陈旧 load 冲掉后续写的乐观态）
    loadWorkspaceFromDb().then((res) => {
      if (writeInFlight.current > 0) {
        reloadQueued.current = true;
        return;
      }
      if (res.ok) setItems(res.items);
    });
  };
  const guardedReload = () => {
    if (writeInFlight.current > 0) {
      reloadQueued.current = true;
      return;
    }
    reload();
  };
  const beginWrite = () => {
    writeInFlight.current += 1;
  };
  const endWrite = () => {
    if (writeInFlight.current <= 0) return; // 防不对称调用把计数扣成负数
    writeInFlight.current -= 1;
    if (writeInFlight.current === 0 && reloadQueued.current) {
      reloadQueued.current = false;
      reload();
    }
  };

  useEffect(() => {
    reload();
    // 工作区被别处改动（折叠/排序）后经 workspace-changed 同步刷新
    const unlisten = listen("workspace-changed", guardedReload);
    return () => {
      unlistenSafe(unlisten);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const persist = async (next: WorkspaceItem[]) => {
    setItems(next);
    beginWrite();
    try {
      await upsertWorkspaceItems(next);
      // emit 放在 endWrite 之前：listener 看到写在飞会排队，由 endWrite 统一补发 reload
      emit("workspace-changed").catch(() => {});
    } catch {
      // 失败提示已由 storage 层 alert 弹出；这里吞掉 rejection（调用方均不 await）
    } finally {
      endWrite();
    }
  };

  const sensors = useSensors(
    useSensor(PointerSensor, { activationConstraint: { distance: 5 } }),
  );

  /** 工作区上下排序：arrayMove 换位 → assignInsertOrder 分配 order → 行级落盘 + 广播变更 */
  const handleSortEnd = (e: DragEndEvent) => {
    const { active, over } = e;
    if (!over || active.id === over.id) return;
    const ids = items.map((it) => it.id);
    const from = ids.indexOf(String(active.id));
    const to = ids.indexOf(String(over.id));
    if (from < 0 || to < 0) return;
    const byId = new Map(items.map((it) => [it.id, it]));
    const next0 = assignInsertOrder(
      arrayMove(ids, from, to).map((id) => byId.get(id)!),
      String(active.id),
    );
    // 不可变更新：先按内容 diff 出变化 id，再产副本写 updatedAt——
    // 不就地突变共享 state 对象（React 引用相等假设）
    const changedIds = new Set(
      next0
        .filter((it) => JSON.stringify(it) !== JSON.stringify(byId.get(it.id)))
        .map((it) => it.id),
    );
    const now = Date.now();
    const next = next0.map((it) =>
      changedIds.has(it.id) ? { ...it, updatedAt: now } : it,
    );
    setItems(next);
    if (changedIds.size) {
      const changed = next.filter((it) => changedIds.has(it.id));
      beginWrite();
      // 仅写成功才广播（失败静默 = 既有 silent persistence 约定）；catch 防 unhandled
      void upsertWorkspaceItems(changed)
        .then(() => emit("workspace-changed").catch(() => {}))
        .catch(() => {})
        .finally(endWrite);
    }
  };

  const addItem = () => {
    const now = Date.now();
    const max = items.reduce((m, t) => Math.max(m, t.order ?? 0), 0);
    const item: WorkspaceItem = {
      id: crypto.randomUUID(),
      title: "新工作区",
      collapsed: false,
      links: [],
      order: max + 1,
      updatedAt: now,
    };
    persist([...items, item]);
    setEditingId(item.id); // 新建后自动进入标题编辑态
  };

  const commitTitle = (id: string, title: string) => {
    const t = title.trim();
    setEditingId(null);
    if (!t) return;
    persist(
      items.map((it) =>
        it.id === id ? { ...it, title: t, updatedAt: Date.now() } : it,
      ),
    );
  };

  const removeItem = async (id: string) => {
    if (!(await confirm("删除这个工作区？其中的链接也会被移除。"))) return;
    // 与 persist 同一道写闸：删除在飞时 workspace-changed 触发的 reload 会排队，
    // 避免「重读旧库 → setItems 盖掉乐观过滤 → 已删项闪回」的窗口
    beginWrite();
    try {
      await deleteWorkspaceRows([id]);
      setItems((prev) => prev.filter((it) => it.id !== id));
      // emit 放在 endWrite 之前：listener 看到写在飞会排队，由 endWrite 统一补发 reload
      emit("workspace-changed").catch(() => {});
    } catch {
      // 失败提示已由 storage 层 alert 弹出；这里吞掉 rejection
    } finally {
      endWrite();
    }
  };

  const toggleCollapsed = (id: string) => {
    persist(
      items.map((it) =>
        it.id === id
          ? { ...it, collapsed: !it.collapsed, updatedAt: Date.now() }
          : it,
      ),
    );
  };

  const updateLinks = (id: string, links: WorkspaceLink[]) => {
    persist(
      items.map((it) =>
        it.id === id ? { ...it, links, updatedAt: Date.now() } : it,
      ),
    );
  };

  /** 打开添加链接表单 */
  const openAddForm = (id: string) => {
    setDraftFor(id);
    setDraft({ displayName: "", targetUri: "", kind: "url" });
  };

  /** 对话框选文件/文件夹：targetUri 填路径，displayName 为空时自动预填文件名 */
  const pickLocal = async (directory: boolean) => {
    try {
      const selected = await open({ multiple: false, directory });
      if (typeof selected !== "string") return;
      const name = basename(selected);
      setDraft((prev) => ({
        displayName: prev.displayName.trim() ? prev.displayName : name,
        targetUri: selected,
        kind: directory ? "folder" : "file",
      }));
    } catch (e) {
      handleCommandError(e, "pick local");
    }
  };

  /** 提交新增链接：区分显示名称与真实目标 */
  const commitAddLink = (id: string) => {
    const it = items.find((x) => x.id === id);
    if (!it) return;
    const targetUri = draft.targetUri.trim();
    if (!targetUri) return;
    const displayName = draft.displayName.trim();
    const kind: WorkspaceLink["kind"] =
      draft.kind === "url" && !looksLikeUrl(targetUri) ? "file" : draft.kind;
    updateLinks(id, [
      ...it.links,
      { id: crypto.randomUUID(), displayName, targetUri, kind },
    ]);
    setDraft({ displayName: "", targetUri: "", kind: "url" });
    setDraftFor(null);
  };

  /** 提交编辑链接（别名随时可改） */
  const commitEditLink = () => {
    if (!editingLink) return;
    const it = items.find((x) => x.id === editingLink.itemId);
    if (!it) return;
    const targetUri = editingLink.targetUri.trim();
    if (!targetUri) {
      setEditingLink(null);
      return;
    }
    updateLinks(
      it.id,
      it.links.map((l) =>
        l.id === editingLink.linkId
          ? { ...l, displayName: editingLink.displayName.trim(), targetUri }
          : l,
      ),
    );
    setEditingLink(null);
  };

  // 统一走 openTarget——按内容判定 URL/路径（不信任存储的 kind，
  // 历史数据可能 kind 错配），失败弹错不静默；文件仍走 Rust open_file_path
  // （前端 openPath 受 opener scope 限仅 $HOME/$APPDATA，D:\ 等路径会被拒）
  const openLink = (link: WorkspaceLink) => {
    openTarget(link.targetUri);
  };

  const removeLink = (id: string, linkId: string) => {
    const it = items.find((x) => x.id === id);
    if (!it) return;
    updateLinks(
      id,
      it.links.filter((l) => l.id !== linkId),
    );
  };

  return (
    <div className="space-y-3">
      <button
        className="nm-btn w-full py-2 text-sm text-[var(--t3)]"
        onClick={addItem}
      >
        + 新建工作区
      </button>

      {items.length === 0 ? (
        <EmptyState
          icon={<FolderOpen size={18} aria-hidden />}
          title="暂无工作区"
          description="新建一个，把常用文件、文件夹、网址放进卡片里"
          action={{ label: "新建工作区", onClick: addItem }}
        />
      ) : (
        <DndContext
          sensors={sensors}
          collisionDetection={closestCenter}
          onDragEnd={handleSortEnd}
        >
          <SortableContext
            items={items.map((it) => it.id)}
            strategy={verticalListSortingStrategy}
          >
            {items.map((it) => (
              <WorkspaceItemCard
                key={it.id}
                it={it}
                editingId={editingId}
                setEditingId={setEditingId}
                commitTitle={commitTitle}
                toggleCollapsed={toggleCollapsed}
                removeItem={removeItem}
                editingLink={editingLink}
                setEditingLink={setEditingLink}
                commitEditLink={commitEditLink}
                draft={draft}
                setDraft={setDraft}
                draftFor={draftFor}
                pickLocal={pickLocal}
                commitAddLink={commitAddLink}
                openAddForm={openAddForm}
                setDraftFor={setDraftFor}
                openLink={openLink}
                removeLink={removeLink}
              />
            ))}
          </SortableContext>
        </DndContext>
      )}
    </div>
  );
}
