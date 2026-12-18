// SettingsPage 子模块：记忆库管理面板。
// 列表 / 搜索（后端混合检索，纯读不刷访问计数）/ 类型筛选 /
// 编辑（内容 + 重要度 + 类型；tags 与来源不可改）/ 删除；
// 统计行 + 嵌入引擎状态横幅（降级时显眼提示，界面仍可用 = 关键词模式）。
// 命令：mem_list / mem_update / mem_delete / mem_stats（后端薄层，复用 store/rank）。

import { useCallback, useEffect, useRef, useState } from "react";
import { useRaceSeq } from "../../lib/useRaceSeq";
import { invoke } from "@tauri-apps/api/core";
import { open, save } from "@tauri-apps/plugin-dialog";
import { Brain, Info } from "lucide-react";
import { formatCommandError } from "../../lib/errorHandler";
import { dayKey } from "../HomePage/homeData";
import { useConfirm } from "../../lib/useConfirm";
import { EmptyState } from "../EmptyState";
import {
  KIND_FILTERS,
  KIND_LABELS,
  type MemItemView,
  type MemPendingView,
  type MemStats,
} from "./memoryPanelShared";
import { MemoryIoHeader } from "./MemoryIoHeader";
import { MemoryItemRow } from "./MemoryItemRow";
import { MemoryPendingSection } from "./MemoryPendingSection";
import { MemoryTuningCard } from "./MemoryTuningCard";

export type {
  MemItemView,
  MemPendingView,
  MemStats,
} from "./memoryPanelShared";
export function MemoryPanel() {
  const confirm = useConfirm();
  const [items, setItems] = useState<MemItemView[] | null>(null);
  const [stats, setStats] = useState<MemStats | null>(null);
  const [loadError, setLoadError] = useState("");
  const [query, setQuery] = useState("");
  const [debouncedQuery, setDebouncedQuery] = useState("");
  const [kindFilter, setKindFilter] = useState<string>("all");
  const [editingId, setEditingId] = useState<string | null>(null);
  const [editContent, setEditContent] = useState("");
  const [editImportance, setEditImportance] = useState(3);
  const [editKind, setEditKind] = useState("fact");
  const [busy, setBusy] = useState(false);
  const [rowError, setRowError] = useState("");
  /** 导出/导入结果提示（4s 自动清除，同 consolidateMsg 的 toast 模式） */
  const [ioMsg, setIoMsg] = useState("");
  /**  待确认队列（confirm 档抽取产物） */
  const [pending, setPending] = useState<MemPendingView[]>([]);
  const [pendingBusy, setPendingBusy] = useState(false);
  const ioMsgTimer = useRef<ReturnType<typeof setTimeout> | null>(null);
  /** 对话框期互斥：plugin-dialog 弹原生框期间 busy 仍为 false，state 挡不住   *  连点/串台开框——用 ref 在 await save/open 之前同步占住（导出/导入共用） */
  const dialogGateRef = useRef(false);
  /** 同帧双击闸：state（busy/pendingBusy）要等重渲染提交才生效，同一渲染帧内   *  的两次点击都能穿过 disabled 检查——编辑/删除、待确认操作用 ref 在函数入口
   *  同步占住（导出/导入已由 dialogGateRef 全程覆盖，不重复加） */
  const busyRef = useRef(false);
  const pendingBusyRef = useRef(false);
  /** 设置提示并重置自动清除计时器（重设前清旧，卸载时清尾） */
  const showIoMsg = useCallback((msg: string) => {
    if (ioMsgTimer.current) clearTimeout(ioMsgTimer.current);
    ioMsgTimer.current = setTimeout(() => setIoMsg(""), 4000);
    setIoMsg(msg);
  }, []);
  useEffect(
    () => () => {
      if (ioMsgTimer.current) clearTimeout(ioMsgTimer.current);
    },
    [],
  );

  /** 导出记忆：plugin-dialog save 取路径 → 后端写 JSON（含向量，跨机不丢语义检索）。   *  对话框取消不清上一条提示（清提示时机在拿到 path 之后） */
  const exportMemories = async () => {
    if (busy || dialogGateRef.current) return;
    dialogGateRef.current = true;
    try {
      const path = await save({
        // 本地日期（dayKey 单源）：UTC 的 toISOString 在 UTC+8 晚 8 点后
        // 文件名日期比实际大一天
        defaultPath: `wmessage-memories-${dayKey(new Date()).replace(/-/g, "")}.json`,
        filters: [{ name: "JSON", extensions: ["json"] }],
      });
      if (!path) return;
      setBusy(true);
      const f = await invoke<{ count: number }>("mem_export", { path });
      showIoMsg(`已导出 ${f.count} 条记忆`);
    } catch (e) {
      showIoMsg(`导出失败：${formatCommandError(e)}`);
    } finally {
      dialogGateRef.current = false;
      setBusy(false);
    }
  };

  /** 导入记忆：plugin-dialog open 取路径 → 后端走既有语义去重只增不删 → 刷新列表 */
  const importMemories = async () => {
    if (busy || dialogGateRef.current) return;
    dialogGateRef.current = true;
    try {
      // open(multiple:false) 返回 string | null
      const path = await open({
        multiple: false,
        filters: [{ name: "JSON", extensions: ["json"] }],
      });
      if (typeof path !== "string" || !path) return;
      setBusy(true);
      const r = await invoke<{
        inserted: number;
        merged: number;
        skipped: number;
      }>("mem_import", { path });
      showIoMsg(
        `导入完成：新增 ${r.inserted} 条、合并 ${r.merged} 条、跳过 ${r.skipped} 条`,
      );
      await reload(debouncedQuery, kindFilter);
    } catch (e) {
      showIoMsg(`导入失败：${formatCommandError(e)}`);
    } finally {
      dialogGateRef.current = false;
      setBusy(false);
    }
  };

  // 搜索防抖 300ms（输入不中断，停顿后才打后端）
  useEffect(() => {
    const t = setTimeout(() => setDebouncedQuery(query.trim()), 300);
    return () => clearTimeout(t);
  }, [query]);

  /** 竞态令牌：慢的旧响应（查询 A）不得覆盖新的（查询 B） */
  const race = useRaceSeq();

  const reload = useCallback(async (q: string, kind: string) => {
    const reqId = race.next();
    // allSettled：统计失败（横幅数据）不拖垮列表刷新
    const [listRes, stRes] = await Promise.allSettled([
      invoke<MemItemView[]>("mem_list", {
        query: q || null,
        kind: kind === "all" ? null : kind,
      }),
      invoke<MemStats | null>("mem_stats"),
    ]);
    if (!race.isCurrent(reqId)) return; // 已有更新请求，丢弃过期结果
    if (listRes.status === "fulfilled") {
      const list = listRes.value;
      setItems(Array.isArray(list) ? list : []);
      setLoadError("");
    } else {
      setLoadError(formatCommandError(listRes.reason));
    }
    if (stRes.status === "fulfilled") {
      const st = stRes.value;
      if (st && typeof st === "object" && "total" in st) setStats(st);
    }
    setRowError("");
  }, [race]);

  useEffect(() => {
    reload(debouncedQuery, kindFilter);
  }, [debouncedQuery, kindFilter, reload]);

  /**  待确认队列：加载（静默失败 = 无队列，不打扰）。   *  竞态令牌同 reload：approve 在途时的 reloadPending 与挂载期加载并发时，
   *  先发的慢响应不得用变更前的旧队列盖掉新结果 */
  const pendingRace = useRaceSeq();
  const reloadPending = useCallback(async () => {
    const reqId = pendingRace.next();
    try {
      const list = await invoke<MemPendingView[]>("mem_pending_list");
      if (!pendingRace.isCurrent(reqId)) return; // 已有更新请求，丢弃过期结果
      setPending(Array.isArray(list) ? list : []);
    } catch (e) {
      if (!pendingRace.isCurrent(reqId)) return;
      // 静默降级为空队列，但留 console 痕迹（命令消失/DB 锁死等回归可查）
      console.warn("[MemoryPanel] mem_pending_list 失败，按空队列处理：", e);
      setPending([]);
    }
  }, [pendingRace]);

  useEffect(() => {
    reloadPending();
  }, [reloadPending]);

  /** 收下 / 忽略待确认条目（支持单条与全批）。   *  reject 只动队列（不进库）→ 不刷主列表；approve 才双刷 */
  const actOnPending = useCallback(
    async (ids: number[], action: "approve" | "reject") => {
      if (ids.length === 0 || pendingBusyRef.current) return;
      pendingBusyRef.current = true;
      setPendingBusy(true);
      try {
        if (action === "approve") {
          const r = await invoke<{ inserted: number; merged: number }>(
            "mem_pending_approve",
            { ids },
          );
          showIoMsg(`已收下 ${r.inserted + r.merged} 条记忆入库`);
          await Promise.all([
            reloadPending(),
            reload(debouncedQuery, kindFilter),
          ]);
        } else {
          await invoke("mem_pending_reject", { ids });
          showIoMsg(`已忽略 ${ids.length} 条`);
          await reloadPending();
        }
      } catch (e) {
        showIoMsg(`操作失败：${formatCommandError(e)}`);
      } finally {
        pendingBusyRef.current = false;
        setPendingBusy(false);
      }
    },
    [debouncedQuery, kindFilter, reload, reloadPending, showIoMsg],
  );

  const startEdit = (m: MemItemView) => {
    setEditingId(m.id);
    setEditContent(m.content);
    setEditImportance(m.importance);
    setEditKind(m.kind);
    setRowError("");
  };

  const saveEdit = async () => {
    if (!editingId || busyRef.current) return;
    // 预检：空内容免一次后端往返（后端同样校验，双保险）
    if (!editContent.trim()) {
      setRowError("记忆内容不能为空（要删除请用删除按钮）");
      return;
    }
    busyRef.current = true;
    setBusy(true);
    setRowError("");
    try {
      await invoke("mem_update", {
        id: editingId,
        content: editContent,
        importance: editImportance,
        kind: editKind,
      });
      setEditingId(null);
      await reload(debouncedQuery, kindFilter);
    } catch (e) {
      setRowError(formatCommandError(e));
    } finally {
      busyRef.current = false;
      setBusy(false);
    }
  };

  const removeItem = async (m: MemItemView) => {
    if (busyRef.current) return;
    const ok = await confirm(`删除这条记忆？\n\n${m.content.slice(0, 80)}`);
    if (!ok) return;
    busyRef.current = true;
    setBusy(true);
    setRowError("");
    try {
      await invoke("mem_delete", { id: m.id });
      await reload(debouncedQuery, kindFilter);
    } catch (e) {
      setRowError(formatCommandError(e));
    } finally {
      busyRef.current = false;
      setBusy(false);
    }
  };

  return (
    <>
      <MemoryTuningCard />
      <div className="nm-card p-5">
        <div className="space-y-2">
          <MemoryIoHeader
            stats={stats}
            busy={busy}
            ioMsg={ioMsg}
            onExport={exportMemories}
            onImport={importMemories}
            onRefresh={() => reload(debouncedQuery, kindFilter)}
          />
          <MemoryPendingSection
            pending={pending}
            pendingBusy={pendingBusy}
            actOnPending={actOnPending}
            confirm={confirm}
          />
          {/* 嵌入引擎降级横幅：界面照常可用（关键词检索），但语义相似度缺位 */}
          {stats && !stats.embedOk && (
            <p
              className="flex items-start gap-1.5 text-xs text-[var(--t3)]"
              role="note"
              aria-label="嵌入引擎状态"
            >
              <Info
                size={13}
                className="mt-0.5 shrink-0 text-[var(--brand)]"
                aria-hidden
              />
              <span>
                语义嵌入不可用，已降级为关键词检索
                {stats.embedError ? `：${stats.embedError}` : ""}
              </span>
            </p>
          )}
          <div className="flex items-center gap-2">
            <input
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              placeholder="搜索记忆…"
              aria-label="搜索记忆"
              className="nm-inset min-w-0 flex-1 rounded-lg px-2.5 py-1.5 text-xs text-[var(--t3)] outline-none"
            />
          </div>
          <div className="flex flex-wrap gap-1.5">
            {KIND_FILTERS.map((k) => (
              <button
                key={k}
                type="button"
                className={`rounded-full px-2.5 py-1 text-xs text-[var(--t3)] ${
                  kindFilter === k ? "nm-inset" : "nm-outset"
                }`}
                onClick={() => setKindFilter(k)}
              >
                {k === "all" ? "全部" : KIND_LABELS[k]}
              </button>
            ))}
          </div>
          {loadError && (
            <p className="text-xs text-[var(--danger)]">{loadError}</p>
          )}
          {rowError && (
            <p className="text-xs text-[var(--danger)]">{rowError}</p>
          )}
          {items !== null && items.length === 0 && (
            <EmptyState
              icon={<Brain size={18} aria-hidden />}
              title="还没有匹配的记忆"
              description="在聊天里让机器人「记住…」，它会把偏好和事实存进这里；记忆整理也会定期归纳。"
            />
          )}
          <div className="space-y-1">
            {(items ?? []).map((m) => (
              <MemoryItemRow
                key={m.id}
                m={m}
                editingId={editingId}
                setEditingId={setEditingId}
                editContent={editContent}
                setEditContent={setEditContent}
                editImportance={editImportance}
                setEditImportance={setEditImportance}
                editKind={editKind}
                setEditKind={setEditKind}
                busy={busy}
                startEdit={startEdit}
                saveEdit={saveEdit}
                removeItem={removeItem}
              />
            ))}
          </div>
        </div>
      </div>
    </>
  );
}
