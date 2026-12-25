// 语音记录页：列出独立语音会话（session_kind='voice'）并查看历史。
// 语音会话不进聊天列表（bot_sessions_load 只返回 chat），只能从这里回看；
// 桌面胶囊「在主窗口查看」走 vc-open-record 事件定位到具体语音会话。
import { useCallback, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Mic } from "lucide-react";
import { EmptyState } from "../EmptyState";
import { formatMonthDayTime } from "../../format";
import { formatCommandError } from "../../lib/errorHandler";
import { useRaceSeq } from "../../lib/useRaceSeq";
import { useTauriListen } from "../../lib/useTauriListen";
import { useConfirm } from "../../lib/useConfirm";
import type { BotHistoryRow } from "../../lib/botHistory";

type VoiceSession = {
  id: string;
  title: string;
  createdAt?: number;
  updatedAt?: number;
};

type Props = {
  /** 胶囊定位目标：App 收到 vc-open-record 后传入 */
  focusSessionId?: string | null;
  /** 同一会话再次定位也要重新触发（按次递增） */
  focusNonce?: number;
};

/** 详情区只展示有正文的用户/助手行（空占位与工具行不占气泡） */
function visibleRows(rows: BotHistoryRow[]): BotHistoryRow[] {
  return rows.filter(
    (r) =>
      (r.role === "user" || r.role === "assistant") &&
      typeof r.content === "string" &&
      r.content.trim().length > 0,
  );
}

export function VoiceRecordsPage({
  focusSessionId = null,
  focusNonce = 0,
}: Props) {
  const [sessions, setSessions] = useState<VoiceSession[]>([]);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [rows, setRows] = useState<BotHistoryRow[]>([]);
  const [loaded, setLoaded] = useState(false);
  const [loadError, setLoadError] = useState("");
  const [historyLoaded, setHistoryLoaded] = useState(false);
  const [historyError, setHistoryError] = useState("");
  const [busy, setBusy] = useState(false);
  const [actionError, setActionError] = useState("");
  const confirm = useConfirm();

  // 会话列表与历史各用独立竞态令牌：一次事件同时刷新两处时互不作废
  const sessionsRace = useRaceSeq();
  const historyRace = useRaceSeq();
  const selectedIdRef = useRef<string | null>(null);
  const focusRef = useRef<string | null>(focusSessionId);
  useEffect(() => {
    selectedIdRef.current = selectedId;
  }, [selectedId]);
  useEffect(() => {
    focusRef.current = focusSessionId;
  }, [focusSessionId]);

  const loadSessions = useCallback(() => {
    const reqId = sessionsRace.next();
    invoke<VoiceSession[]>("vc_voice_sessions_load")
      .then((res) => {
        if (!sessionsRace.isCurrent(reqId)) return;
        const list = Array.isArray(res) ? res : [];
        setSessions(list);
        setLoadError("");
        setSelectedId((cur) => {
          if (cur && list.some((s) => s.id === cur)) return cur;
          const focus = focusRef.current;
          if (focus && list.some((s) => s.id === focus)) return focus;
          return list[0]?.id ?? null;
        });
      })
      .catch((e) => {
        if (!sessionsRace.isCurrent(reqId)) return;
        // 失败必须可见：静默吞掉会让首屏落进空态误导用户
        setLoadError(formatCommandError(e));
      })
      .finally(() => {
        if (sessionsRace.isCurrent(reqId)) setLoaded(true);
      });
  }, [sessionsRace]);

  const loadHistory = useCallback(
    (sid: string) => {
      const reqId = historyRace.next();
      setHistoryLoaded(false);
      setHistoryError("");
      invoke<BotHistoryRow[]>("bot_history_load", { sessionId: sid })
        .then((res) => {
          if (!historyRace.isCurrent(reqId)) return;
          setRows(Array.isArray(res) ? res : []);
        })
        .catch((e) => {
          if (!historyRace.isCurrent(reqId)) return;
          setRows([]);
          setHistoryError(formatCommandError(e));
        })
        .finally(() => {
          if (historyRace.isCurrent(reqId)) setHistoryLoaded(true);
        });
    },
    [historyRace],
  );

  useEffect(() => {
    loadSessions();
  }, [loadSessions]);

  // 胶囊定位：每次 focusNonce 变化都切到目标会话
  useEffect(() => {
    if (focusSessionId) setSelectedId(focusSessionId);
  }, [focusSessionId, focusNonce]);

  useEffect(() => {
    if (!selectedId) {
      historyRace.next();
      setRows([]);
      setHistoryLoaded(false);
      setHistoryError("");
      return;
    }
    loadHistory(selectedId);
  }, [selectedId, loadHistory, historyRace]);

  // 语音在途落库 / 新会话首条消息都靠 bot-msg-upserted 驱动刷新；
  // 只认 sessionKind='voice' 的事件，聊天消息不触发本页无效刷新
  useTauriListen<{ sessionId?: string; sessionKind?: string }>(
    "bot-msg-upserted",
    (payload) => {
      if (payload?.sessionKind !== "voice") return;
      loadSessions();
      const sid = payload?.sessionId;
      if (sid && sid === selectedIdRef.current) loadHistory(sid);
    },
  );

  const selected = sessions.find((s) => s.id === selectedId) ?? null;
  const messages = visibleRows(rows);

  const deleteSelected = async () => {
    if (!selected || busy) return;
    setActionError("");
    const ok = await confirm(`删除这条语音记录？\n\n${selected.title}`);
    if (!ok) return;
    setBusy(true);
    try {
      await invoke("vc_voice_record_delete", { id: selected.id });
      setSessions((prev) => prev.filter((s) => s.id !== selected.id));
      setSelectedId((cur) => (cur === selected.id ? null : cur));
      setRows([]);
      setHistoryLoaded(false);
      setHistoryError("");
      loadSessions();
    } catch (e) {
      setActionError(formatCommandError(e));
    } finally {
      setBusy(false);
    }
  };

  const clearAll = async () => {
    if (sessions.length === 0 || busy) return;
    setActionError("");
    const ok = await confirm(
      `清空全部语音记录？共 ${sessions.length} 条，删除后不可恢复。`,
    );
    if (!ok) return;
    setBusy(true);
    try {
      await invoke<number>("vc_voice_records_clear");
      setSessions([]);
      setSelectedId(null);
      setRows([]);
      setHistoryLoaded(false);
      setHistoryError("");
      loadSessions();
    } catch (e) {
      setActionError(formatCommandError(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="flex h-full min-h-0 flex-col gap-4">
      <div className="flex items-start justify-between gap-3">
        <div>
          <h2 className="text-lg font-semibold text-[var(--t1)]">语音记录</h2>
          <p className="mt-1 text-xs text-[var(--t5)]">
            语音操控的指令与回复；复杂任务转交给聊天助手后会在聊天里继续执行
          </p>
        </div>
        {sessions.length > 0 && (
          <button
            type="button"
            className="btn-sm-action shrink-0 nm-outset"
            onClick={() => void clearAll()}
            disabled={busy}
          >
            {busy ? "…" : "清空全部"}
          </button>
        )}
      </div>
      {loadError && (
        <div className="flex items-center gap-2">
          <p role="alert" className="min-w-0 text-xs text-[var(--danger)]">
            语音记录加载失败：{loadError}
          </p>
          <button
            type="button"
            className="btn-sm-action shrink-0 nm-outset"
            onClick={() => loadSessions()}
          >
            重试
          </button>
        </div>
      )}
      {actionError && (
        <p role="alert" className="text-xs text-[var(--danger)]">
          语音记录删除失败：{actionError}
        </p>
      )}
      {!loaded ? (
        <p className="mt-6 text-center text-xs text-[var(--t5)]">加载中…</p>
      ) : sessions.length === 0 ? (
        loadError ? null : (
          <div className="nm-card p-5">
            <EmptyState
              icon={<Mic size={18} />}
              title="暂无语音记录"
              description="按住语音热键说出指令，识别完成后的对话会记录在这里。"
            />
          </div>
        )
      ) : (
        <div className="flex min-h-0 flex-1 gap-4">
          <aside
            aria-label="语音会话列表"
            className="nm-card flex w-60 shrink-0 flex-col gap-1 overflow-y-auto p-2"
          >
            {sessions.map((s) => {
              const active = s.id === selectedId;
              return (
                <button
                  key={s.id}
                  type="button"
                  aria-current={active || undefined}
                  title={s.title}
                  onClick={() => setSelectedId(s.id)}
                  className={`flex min-w-0 flex-col items-stretch gap-0.5 rounded-lg px-2.5 py-1.5 text-left ${
                    active
                      ? "nm-inset text-[var(--t1)]"
                      : "text-[var(--t3)] hover:bg-[var(--hover-bg)]"
                  }`}
                >
                  <span className="flex min-w-0 items-center gap-1.5">
                    <Mic
                      size={12}
                      aria-hidden
                      className={`shrink-0 ${active ? "text-[var(--brand)]" : ""}`}
                    />
                    <span className="min-w-0 flex-1 truncate text-xs">
                      {s.title}
                    </span>
                  </span>
                  {s.updatedAt != null && (
                    <span className="pl-[18px] text-[10px] tabular-nums text-[var(--t5)]">
                      {formatMonthDayTime(s.updatedAt)}
                    </span>
                  )}
                </button>
              );
            })}
          </aside>
          <section
            aria-label="语音记录详情"
            className="nm-card flex min-w-0 flex-1 flex-col p-4"
          >
            {selected && (
              <div className="flex shrink-0 items-center justify-between gap-2 border-b border-[var(--edge)] pb-2">
                <p
                  className="min-w-0 truncate text-sm font-medium text-[var(--t1)]"
                  title={selected.title}
                >
                  {selected.title}
                </p>
                <button
                  type="button"
                  className="btn-sm-action shrink-0 nm-outset"
                  onClick={() => void deleteSelected()}
                  disabled={busy}
                >
                  {busy ? "…" : "删除这条"}
                </button>
              </div>
            )}
            {historyError ? (
              <div className="mt-4 flex items-center gap-2">
                <p role="alert" className="min-w-0 text-xs text-[var(--danger)]">
                  语音记录详情加载失败：{historyError}
                </p>
                <button
                  type="button"
                  className="btn-sm-action shrink-0 nm-outset"
                  onClick={() => selectedId && loadHistory(selectedId)}
                >
                  重试
                </button>
              </div>
            ) : !historyLoaded ? (
              <p className="mt-6 text-center text-xs text-[var(--t5)]">
                加载中…
              </p>
            ) : messages.length === 0 ? (
              <p className="mt-6 text-center text-xs text-[var(--t5)]">
                这条语音记录还没有对话内容。
              </p>
            ) : (
              <div className="min-h-0 flex-1 space-y-2 overflow-y-auto pt-3">
                {messages.map((row, i) => (
                  <div
                    key={row.msgId ?? `${i}-${row.role}`}
                    className={`flex ${
                      row.role === "user" ? "justify-end" : "justify-start"
                    }`}
                  >
                    <div
                      className={`max-w-[80%] whitespace-pre-wrap break-words rounded-[var(--r-md)] px-3 py-2 text-xs leading-5 ${
                        row.role === "user"
                          ? "nm-outset text-[var(--t1)]"
                          : "nm-inset text-[var(--t2)]"
                      }`}
                    >
                      {row.content}
                    </div>
                  </div>
                ))}
              </div>
            )}
          </section>
        </div>
      )}
    </div>
  );
}
