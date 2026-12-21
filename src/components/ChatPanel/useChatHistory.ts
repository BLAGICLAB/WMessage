/** 聊天面板的「history」逻辑块（从 ChatPanel 主组件搬出）。
 *
 *  历史落盘与读回：写盘、解析、断点续传。
 *
 *  搬移是逐字的：语句原样保留、顺序不变；对外接口只有 params 与返回值。
 */
import { useCallback, useEffect } from "react";
import { invoke } from "@tauri-apps/api/core";
import { handleCommandError } from "../../lib/errorHandler";
import type { BotHistoryRow } from "../../lib/botHistory";
import type { FileChangeLite, Msg, Session, TaskRef, ToolCall } from "./types";
import * as streamState from "./streamState";
import * as askStore from "./askStore";
import { parseTurnStatus } from "./parse";
import { readLastSessionId } from "./lastSession";
import * as pager from "./historyPager";
import type { Dispatch, RefObject, SetStateAction } from "react";

/** 终稿等待预算（毫秒）。
 *
 *  后端终稿落库恒在终态事件之后（bot_chat.rs 的落库顺序注释），前端读历史
 *  可能先读到「只有用户消息、没有 assistant 终稿」的半截。预算按时间而不是
 *  固定次数：旧的 6 次 × 300ms = 1.8s 在后端写锁被别的写者占用超过 1.8s
 *  时就放弃 → 用户看到「我刚问的那句话，机器人答的内容不见了」。
 *  事件兜底（bot-msg-upserted → 整段 reload）是另一层，两层都在。
 */
const FINAL_TEXT_WAIT_MS = 10_000;

export type ChatHistoryParams = {
  enabled: boolean;
  mergeInflight: (rows: Msg[], sid: string) => Msg[];
  sessionIdRef: RefObject<string | null>;
  setMessages: Dispatch<SetStateAction<Msg[]>>;
  setSessionId: Dispatch<SetStateAction<string | null>>;
  setSessions: Dispatch<SetStateAction<Session[]>>;
  streamHandlersRef: RefObject<Record<string, (p: unknown) => void>>;
};

const parseHistoryJson = <T>(
  raw: string | null | undefined,
  field: string,
  rowIdx: number,
  sid: string | null,
): T[] | undefined => {
  if (!raw) return undefined;
  try {
    const v = JSON.parse(raw) as T[];
    return Array.isArray(v) ? v : undefined;
  } catch (e) {
    console.error(
      `[chat] 历史行 ${field} 解析失败（会话 ${sid ?? "?"} 第 ${rowIdx + 1} 行），按缺失处理:`,
      e,
    );
    return undefined;
  }
};
const rowsToMsgs = (
  rows: BotHistoryRow[],
  sid?: string | null,
): Msg[] =>
  rows.map((r, i) => ({
    // 读回保留身份：下次保存带上同一 id，upsert 命中旧行不换身份
    id: r.msgId ?? undefined,
    role: r.role === "user" ? "user" : "assistant",
    content: r.content,
    refs: parseHistoryJson<TaskRef>(r.refsJson, "refsJson", i, sid ?? null),
    thinking: r.thinking ?? undefined,
    tools: parseHistoryJson<ToolCall>(
      r.toolsJson,
      "toolsJson",
      i,
      sid ?? null,
    ),
    turnStatus: parseTurnStatus(r.turnStatus),
    fileChanges: parseHistoryJson<FileChangeLite>(
      r.fileChangesJson,
      "fileChangesJson",
      i,
      sid ?? null,
    ),
    traceId: r.traceId ?? undefined,
  }));

export function useChatHistory(params: ChatHistoryParams) {
  const {
    enabled,
    mergeInflight,
    sessionIdRef,
    setMessages,
    setSessionId,
    setSessions,
    streamHandlersRef,
  } = params;

  const loadFinalText = useCallback(
    async function loadFinalTextImpl(sid: string, attempt = 0, startedAt = Date.now()) {
      try {
        const rows = await invoke<BotHistoryRow[]>("bot_history_load", {
          sessionId: sid,
        });
        const msgs = rowsToMsgs(rows ?? [], sid);
        const last = msgs[msgs.length - 1];
        if (
          last?.role === "user" &&
          Date.now() - startedAt < FINAL_TEXT_WAIT_MS
        ) {
          // 已切走：不必再等这个会话的终稿
          if (sessionIdRef.current !== sid) return;
          // 退避：头几拍快（终稿通常马上就落库），之后放慢
          const delay = attempt < 3 ? 300 : 1000;
          window.setTimeout(
            () => void loadFinalTextImpl(sid, attempt + 1, startedAt),
            delay,
          );
          return;
        }
        if (sessionIdRef.current === sid) {
          const onlyUserTail = last?.role === "user";
          setMessages((prev) => {
            const tail = prev[prev.length - 1];
            // 超时回退读到的历史尾部仍是用户行：视图里可能已由回放挂上
            // 在途气泡（后端正在流、终稿还没落库），保留它而不是用只有
            // 用户行的历史把流式正文整块冲掉
            if (onlyUserTail && tail?.streaming) return [...msgs, tail];
            return msgs;
          });
        }
      } catch (e) {
        handleCommandError(e, "bot_history_load", { silent: true });
      }
    },
    [sessionIdRef, setMessages],
  );
  const resumeInflight = useCallback(
    async (sid: string) => {
      if (!enabled) return;
      // 同一会话的两次回灌不能并发（会灌两遍）：判定与置位连着做，中间不能有 await
      if (streamState.isResuming(sid)) return;
      streamState.markResuming(sid);
      // 终态代际：fetch 往返期间若终态事件已处理（回合收尾），旧快照里
      // 的 inflight:true 就是过期的——不得把死轮重新标成在途（会卡 busy
      // 直到切回自愈或看门狗兜底）
      const epoch0 = streamState.termEpochOf(sid);
      try {
        const r = await streamState.fetchReplay(sid, 0);
        if (streamState.termEpochOf(sid) !== epoch0) {
          // 快照过期：回合已在往返期间收尾，按「没在跑」分支同款收口
          if (!streamState.isInvoked(sid)) {
            streamState.dropSession(sid);
            askStore.clearResolved(sid);
            if (sessionIdRef.current === sid) void loadFinalText(sid);
          }
          return;
        }
        if (!r.inflight) {
          // 后端没在跑 → 这一轮已经收尾，正文以库为准（历史已加载）。
          // 本地若还有上一轮的残迹（终态事件丢过才会走到这）一并清掉，
          // 当前视图按库刷一遍；invoke 驱动的轮例外，收尾权在 runChat。
          if (
            !streamState.isInvoked(sid) &&
            (streamState.seqOf(sid) > 0 || streamState.isInflight(sid))
          ) {
            streamState.dropSession(sid);
            askStore.clearResolved(sid);
            if (sessionIdRef.current === sid) void loadFinalText(sid);
          }
          return;
        }
        // 后端在跑。回放窗口装的是**本轮**缓冲的全部事件（开轮清空缓冲，
        // 序号跨轮连续）：本地游标落在窗口覆盖范围内（窗口头不晚于
        // local+1、窗口尾不早于 local）就接得上，按 seq 增量补、重叠段
        // 被去重闸挡掉。**不连续**（窗口头晚于 local+1 = 中间有洞；窗口尾
        // 早于 local = 游标是序号重置前的旧值）才清干净整轮重建——上一轮
        // 的残文混进这一轮比缺一段更糟。不能拿 truncated 判定：它对
        // afterSeq=0 只表示「本轮序号不是从 1 起」（上一轮占了号），窗口
        // 里并没有缺这一轮的东西；当成不连续会清掉已回放的正文并整轮重
        // 灌，同一段文字叠两遍。本地没有游标（= 0）时无可混的旧文，缓冲
        // 有多少灌多少（缺头是缓冲裁剪所致，终态以库为准收口）。
        const local = streamState.seqOf(sid);
        const first = r.events[0]?.seq;
        const continuous =
          local === 0 ||
          (first !== undefined && first <= local + 1 && r.lastSeq >= local);
        if (!continuous) {
          streamState.setMeta(sid, {});
          streamState.resetCursor(sid);
          // 视图里若还挂着旧内容的流式气泡（mergeInflight 按旧 meta 建的），
          // 正文清空等回放重灌——不清就是新旧两段拼一条
          if (sessionIdRef.current === sid) {
            setMessages((prev) => {
              const last = prev[prev.length - 1];
              if (!last?.streaming) return prev;
              const copy = [...prev];
              copy[copy.length - 1] = { ...last, content: "" };
              return copy;
            });
          }
        }
        // 补上在途标记：处理器按「非当前会话且不在途」过滤，不置位就接不住
        streamState.markInflight(sid);
        // 标记为「回灌接回」：这轮没有 invoke 结果可等，终态要自己取最终
        // 正文。invoke 驱动的轮（切走再切回）不标：收尾权在 runChat。
        if (!streamState.isInvoked(sid)) streamState.markResumed(sid);
        // 在途气泡先挂上（围观执行会话此前没被标过在途，本函数之前的
        // mergeInflight 接不住半截正文；已有流式气泡则不动）——**必须在
        // 回放之前**：回放出来的增量经队列 flush 往气泡上追加，先建快照
        // 再流增量恰好各计一次；先放增量再补快照就把同一段文字算两遍。
        // 快照值在 setState 之外取：函数式更新的 updater 渲染时才执行，
        // 在里面读 meta 会读到回放灌完之后的「未来」值。
        if (sessionIdRef.current === sid) {
          const m = streamState.metaOf(sid);
          const snapshot = m?.text ?? "";
          const startedAt = m?.turnStartedAt ?? Date.now();
          setMessages((prev) => {
            const last = prev[prev.length - 1];
            if (last?.streaming) return prev;
            return [
              ...prev,
              {
                role: "assistant" as const,
                content: snapshot,
                streaming: true,
                turnStatus: "running" as const,
                turnStartedAt: startedAt,
              },
            ];
          });
        }
        const handlers = streamHandlersRef.current;
        for (const ev of r.events) {
          handlers[ev.event]?.(ev.payload);
        }
      } catch (e) {
        handleCommandError(e, "bot_stream_replay", { silent: true });
      } finally {
        streamState.clearResuming(sid);
      }
    },
    [enabled, loadFinalText, sessionIdRef, setMessages, streamHandlersRef],
  );
  const resumeAllInflight = useCallback(
    async (skipSid?: string) => {
      try {
        const runs = await streamState.fetchInflightRuns();
        // 各会话的回灌互不依赖（各自的 meta 与游标），并行即可；
        // 调用方已单独接过的那一个跳过——同一会话回两遍时第二次拿到同一
        // 窗口，按不连续重建就会把已回放的正文再灌一遍
        await Promise.all(
          runs
            .filter((r) => r.sessionId !== skipSid)
            .map((r) => resumeInflight(r.sessionId)),
        );
      } catch {
        // 问不到在途列表就当没有（后端老版本没有这个命令时同理）
      }
    },
    [resumeInflight],
  );
  // 总开关关闭：清掉已加载的会话条目与消息。主树常挂载（设置页是叠层，回来
  // 不重新挂载），运行中关开关时不清的话，会话栏还列着旧会话、点一行还能加载
  // 历史——「会话不加载」只在冷挂载时成立。sessionId 保留：草稿按会话落盘，
  // 关着也要看得见（输入框禁用但有内容）。
  useEffect(() => {
    if (enabled) return;
    setSessions((prev) => (prev.length ? [] : prev));
    setMessages((prev) => (prev.length ? [] : prev));
  }, [enabled, setMessages, setSessions]);
  useEffect(() => {
    if (!enabled) return;
    (async () => {
      try {
        // 初始化在途期间外部可能已切会话（chat-focus-session /
        // chat-open-session）：记基线，迟到列表只合入不抢视图
        const sidBeforeLoad = sessionIdRef.current;
        let list = await invoke<Session[]>("bot_sessions_load");
        if (sessionIdRef.current !== sidBeforeLoad) {
          if (list.length) {
            setSessions((prev) => {
              const known = new Set(list.map((s) => s.id));
              return [...prev.filter((s) => !known.has(s.id)), ...list];
            });
          }
          return;
        }
        if (!list.length) {
          const s = await invoke<Session>("bot_session_create", {
            title: null,
          });
          if (sessionIdRef.current !== sidBeforeLoad) {
            setSessions((prev) =>
              prev.some((p) => p.id === s.id) ? prev : [s, ...prev],
            );
            return;
          }
          list = [s];
        }
        setSessions(list);
        // 落点：优先「上次停留的会话」（刷新后回到离开时的地方）；它已不在
        // 列表里（删过 / 换设备）才回退「最近更新的会话」（list[0]）
        const lastId = readLastSessionId();
        const cur =
          (lastId ? list.find((s) => s.id === lastId) : undefined) ?? list[0];
        setSessionId(cur.id);
        // 镜像同步落（同 openExecSession/switchSession/deleteSession）：
        // 流式事件过滤与过期守卫读的是 ref，不能等渲染后的 effect 补
        sessionIdRef.current = cur.id;
        // 首屏只取最近 PAGE_SIZE 条（长会话全量加载线性变慢是批 4 点名的面）；
        // 更早的走「加载更早」按游标翻页
        const page = await invoke<{
          rows: Parameters<typeof rowsToMsgs>[0];
          hasMore: boolean;
          oldestOrd: number | null;
        }>("bot_history_load_page", {
          sessionId: cur.id,
          limit: pager.PAGE_SIZE,
          beforeOrd: null,
        });
        // 历史加载期间用户已切走（如 ⌘K 跨窗口跳会话）：过期历史不得盖掉新会话视图
        if (sessionIdRef.current !== cur.id) return;
        const msgs = mergeInflight(rowsToMsgs(page.rows ?? [], cur.id), cur.id);
        if (page.rows?.length || msgs.length) {
          setMessages(msgs);
        }
        pager.setPagerState({
          sid: cur.id,
          oldestOrd: page.oldestOrd,
          hasMore: page.hasMore,
          loading: false,
        });
        // 尾行是用户消息 = 这一轮的终稿还没落库（后端终稿落库恒在终态事件
        // 之后，刷新完全可能读在落库之前）→ 继续等它，别把半截历史当最终
        // 结果摆在那里（这一轮没等，旧实现直接显示「有问无答」）
        if (msgs[msgs.length - 1]?.role === "user") {
          void loadFinalText(cur.id);
        }
        // 历史到位后再回灌：回放出来的气泡要接在历史后面（顺序反了会被历史盖掉）
        void resumeInflight(cur.id);
        // 后端在跑的其他会话也接回来（并行回复的半截内容别丢）
        void resumeAllInflight(cur.id);
      } catch (e) {
        handleCommandError(e, "chat init", { silent: true });
      }
    })();
  }, [
    enabled,
    loadFinalText,
    mergeInflight,
    resumeAllInflight,
    resumeInflight,
    sessionIdRef,
    setMessages,
    setSessionId,
    setSessions,
  ]);

  // 「加载更早」：按 pager 游标向前翻一页，行前插（不触碰在途气泡——它在尾部）
  const loadOlder = useCallback(async () => {
    const sid = sessionIdRef.current;
    const p = pager.getPagerState();
    if (!enabled || !sid || !p.hasMore || p.loading || p.sid !== sid) return;
    pager.setPagerState({ loading: true });
    try {
      const page = await invoke<{
        rows: Parameters<typeof rowsToMsgs>[0];
        hasMore: boolean;
        oldestOrd: number | null;
      }>("bot_history_load_page", {
        sessionId: sid,
        limit: pager.PAGE_SIZE,
        beforeOrd: p.oldestOrd,
      });
      // 翻页往返期间用户已切走：过期页不得灌进新会话视图
      if (sessionIdRef.current !== sid) return;
      const older = rowsToMsgs(page.rows ?? [], sid);
      if (older.length) {
        setMessages((prev) => [...older, ...prev]);
      }
      pager.setPagerState({
        oldestOrd: page.oldestOrd,
        hasMore: page.hasMore,
        loading: false,
      });
    } catch (e) {
      handleCommandError(e, "bot_history_load_page", { silent: true });
      pager.setPagerState({ loading: false });
    }
  }, [enabled, sessionIdRef, setMessages]);

  return {
    loadFinalText,
    resumeInflight,
    rowsToMsgs,
    loadOlder,
  };
}
