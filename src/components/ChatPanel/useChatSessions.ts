/** 聊天面板的「sessions」逻辑块（从 ChatPanel 主组件搬出）。
 *
 *  会话 / 消息 / 草稿：state、派生值与草稿落盘。
 *
 *  搬移是逐字的：语句原样保留、顺序不变；对外接口只有 params 与返回值。
 */
import { useEffect, useRef, useState } from "react";
import type { Msg, Session, TaskRef } from "./types";
import { EMPTY_DRAFT, readChatDrafts, writeChatDrafts, type ChatDraft } from "./chatDrafts";
import { rememberLastSessionId } from "./lastSession";

/** 会话活跃时间推进：该会话成为最新一条并置顶，其余条目相对次序不变——
 *  与后端 bot_sessions_load 的 updated_at 倒序同口径。列表里没有它时原样返回。 */
export function touchSession(
  sessions: Session[],
  sid: string,
  at: number,
): Session[] {
  const target = sessions.find((s) => s.id === sid);
  if (!target) return sessions;
  return [{ ...target, updatedAt: at }, ...sessions.filter((s) => s.id !== sid)];
}

export function useChatSessions() {
  const [sessions, setSessions] = useState<Session[]>([]);
  const [sessionId, setSessionId] = useState<string | null>(null);
  const [messages, setMessages] = useState<Msg[]>([]);
  const [drafts, setDrafts] = useState<Map<string, ChatDraft>>(() =>
    readChatDrafts(),
  );
  const draftKey = sessionId ?? "";
  const draft = drafts.get(draftKey) ?? EMPTY_DRAFT;
  const patchDraft = (key: string, updater: (cur: ChatDraft) => ChatDraft) =>
    setDrafts((prev) => {
      const next = new Map(prev);
      next.set(key, updater(prev.get(key) ?? EMPTY_DRAFT));
      return next;
    });
  const input = draft.text;
  const setInput = (v: string) =>
    patchDraft(draftKey, (d) => ({ ...d, text: v }));
  const files = draft.files;
  const setFiles = (v: string[] | ((prev: string[]) => string[])) =>
    patchDraft(draftKey, (d) => ({
      ...d,
      files: typeof v === "function" ? v(d.files) : v,
    }));
  const refs = draft.refs;
  const setRefs = (v: TaskRef[] | ((prev: TaskRef[]) => TaskRef[])) =>
    patchDraft(draftKey, (d) => ({
      ...d,
      refs: typeof v === "function" ? v(d.refs) : v,
    }));
  useEffect(() => {
    writeChatDrafts(drafts);
  }, [drafts]);
  // 会话落点持久化：刷新后回到上次停留的会话（而不是「最近更新的会话」——
  // 另一条链路更新了别的会话时，落点会跳走，把用户丢进陌生上下文）。
  // 写在这里 = 单一入口：所有 setSessionId 的路径（切换 / 新建 / 删除后
  // 切换 / 落点 / 执行会话聚焦）都经过这个 state，effect 一次不漏。
  useEffect(() => {
    // null = 还没选定会话（挂载初值），不是「忘掉上次那一个」——
    // 这个区分要紧：挂载时若无脑写 null，落点持久化会被自己抹掉
    if (sessionId) rememberLastSessionId(sessionId);
  }, [sessionId]);
  const sessionIdRef = useRef<string | null>(null);
  const streamHandlersRef = useRef<Record<string, (p: unknown) => void>>({});
  const messagesRef = useRef<Msg[]>([]);

  return {
    files,
    input,
    messages,
    messagesRef,
    refs,
    sessionId,
    sessionIdRef,
    sessions,
    setDrafts,
    setFiles,
    setInput,
    setMessages,
    setRefs,
    setSessionId,
    setSessions,
    streamHandlersRef,
  };
}
