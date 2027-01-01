// ChatPanel 主组件（orchestrator）。
// 1862 → 拆分：SessionList / MessageList / InputArea / useChatUi 到同目录子文件
// 行为等价拆分——消息数据流/斜杠命令语义/Tauri 命令调用零改动），
// 本文件保留所有 useState / useRef / useEffect / handlers / 数据流监听 / 装配 JSX。
// MsgBubble 的 React.memo 流式性能边界见 MessageList.tsx 头注释。
//
// 公开 import 路径保持稳定：外部仍 `import { ChatPanel } from "./components/ChatPanel"`，
// Vite 解析到 `./ChatPanel/index.tsx` → 透传 `./ChatPanel`。

import { useCallback, useEffect, useLayoutEffect, useRef, useState, useSyncExternalStore } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen, emit } from "@tauri-apps/api/event";
import { PanelLeftClose, PanelLeftOpen, PanelRightClose, PanelRightOpen, ListTodo } from "lucide-react";
import { unlistenSafe, useTauriListen } from "../../lib/useTauriListen";
import { getBotConfig } from "../../lib/botConfig";
import type { Task } from "../../types";
import { useConfirm } from "../../lib/useConfirm";
import { handleCommandError, formatCommandError, isCommandError } from "../../lib/errorHandler";
import type { BotHistoryRow } from "../../lib/botHistory";
import type { ChatModelEntry, Msg, PermMode, Session, SubagentRow } from "./types";
import { execTaskDedup, finishedExecTasks, SUBAGENT_STATUS } from "./constants";
import { useAutoGrow } from "./useChatUi";
import { useDismissable } from "../../lib/useDismissable";
import * as streamState from "./streamState";
import * as historyPager from "./historyPager";
import { SessionRail } from "./SessionRail";
import { ContextRail } from "./ContextRail";
import { MessageList } from "./MessageList";
import { PlanPanel } from "./PlanPanel";
import { AskCard, useAskCards } from "./AskCard";
import { UsageMeter } from "./UsageMeter";
import { InputArea } from "./InputArea";
import { COMPOSER_MIN_W } from "./chatLayout";
import { STICK_BOTTOM_PX } from "./constants";
import { TracePanel } from "../TracePanel";
import { useChatSessions } from "./useChatSessions";
import { useChatTrace } from "./useChatTrace";
import { useModelPicker } from "./useModelPicker";
import { useEffortMenu } from "./useEffortMenu";
import { usePermMenu } from "./usePermMenu";
import { useChatRail } from "./useChatRail";
import { useChatSubagents } from "./useChatSubagents";
import { useChatHistory } from "./useChatHistory";
import { useChatStream } from "./useChatStream";
import { useChatSessionActions } from "./useChatSessionActions";
import { useChatSend } from "./useChatSend";
import { useVcVoiceSend } from "../VoiceControl/useVcVoiceSend";
import { useVoiceReplyTts } from "../VoiceControl/useVoiceReplyTts";

/** 模型下拉条目集合协议：types.ModelItem 的来源协议收窄用 */
type Props = {
  /** 机器人是否开启（主窗口读 bot_get_enabled + bot-changed 广播）。   *  false 时跳过会话加载/历史恢复与所有对外 invoke，容器仍挂载——主窗口里
   *  聊天页与其它页面靠 hidden 切换可见性，卸载会连带丢掉 messages 与全部监听器 */
  enabled: boolean;
  /** 右侧上下文栏的任务池（App 侧已过滤归档/删除/他人任务） */
  tasks: Task[];
  /** 勾完成等任务改写（走 App 的 updateTask，后端广播 tasks-updated） */
  onUpdateTask: (taskId: string, patch: Partial<Task>) => void;
  /** 更上层浮层开着（命令面板等）：Esc 让位给它，计划面板不抢这个键 */
  escBlocked?: boolean;
};

/** 机器人聊天区：主窗口左导航「Agent 能力 → 聊天」整页；支持多会话 */
export function ChatPanel({ enabled, tasks, onUpdateTask, escBlocked }: Props) {
  const {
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
  } = useChatSessions();
  const taRef = useRef<HTMLTextAreaElement>(null);
  const confirm = useConfirm();
  const [slashIdx, setSlashIdx] = useState(0);
  const [slashDismissed, setSlashDismissed] = useState(false);
  const [inflightSids, setInflightSids] = useState<ReadonlySet<string>>(
    () => new Set(streamState.inflightSessions()),
  );
  useEffect(
    () => streamState.subscribeInflight((sids) => setInflightSids(new Set(sids))),
    [],
  );
  const {
    copiedIdx,
    openTrace,
    refTask,
    setCopiedIdx,
    setOpenTrace,
    setStopNotice,
    stopNotice,
  } = useChatTrace({
    setRefs,
  });
  const [dragHover, setDragHover] = useState(false);
  /** 执行计划浮层开合（右上角按钮切换；浮层不占右侧栏位置） */
  const [planOpen, setPlanOpen] = useState(false);
  // 提问卡（ask_user）：bot-ask 事件落 store，贴输入区上方呈现
  const askCards = useAskCards(sessionId);
  const scrollRef = useRef<HTMLDivElement>(null);
  const stickBottomRef = useRef(true);
  const lastSessionRef = useRef<string | null>(null);
  const rootRef = useRef<HTMLDivElement>(null);
  const {
    activeModelId,
    apiProvider,
    modelBtnRef,
    modelDropdownRef,
    modelLabel,
    modelMenuOpen,
    models,
    setActiveModelId,
    setApiProvider,
    setModelLabel,
    setModelMenuOpen,
    setModels,
  } = useModelPicker();
  const {
    effortBase,
    effortBtnRef,
    effortBySession,
    effortDropdownRef,
    effortMenuOpen,
    setEffortBySession,
    setEffortMenuOpen,
  } = useEffortMenu();
  const {
    permBtnRef,
    permDropdownRef,
    permMenuOpen,
    permMode,
    permModeRef,
    selectPermMode,
    setPermMenuOpen,
    setPermMode,
  } = usePermMenu();
  const [sessionUsage, setSessionUsage] = useState<
    Record<
      string,
      {
        input: number;
        output: number;
        cacheRead: number;
        cacheCreation: number;
        lastInput: number;
        lastCacheRead: number;
      }
    >
  >({});
  const {
    closeSubagentDetail,
    ctxOpen,
    ctxTab,
    fileSubTab,
    openSubagentDetail,
    railOpen,
    setCtxOpen,
    setCtxTab,
    setFileSubTab,
    setSubagentDetailId,
    setSubagentStripOpen,
    subagentDetailId,
    subagentStripOpen,
    toggleCtx,
    toggleRail,
  } = useChatRail();
  /**
   * 预览请求：打开哪个文件、看哪一面。
   *
   * 看哪一面由**点击来源**决定，不由「这个路径在不在改动清单里」决定——
   * 交付物也可能是本轮写出来的（配套说明文档就是），按在不在清单里判会把
   * 交付物打开成 diff，用户要看的是内容。
   *
   * 用一个对象而不是两个字段：每次打开都是新对象，栏内据此重置「看内容/
   * 看改动」；用两个字段时，同一个文件从不同入口再点一次就分不清是哪次
   * 请求的意图了。
   */
  const [previewReq, setPreviewReq] = useState<{
    path: string;
    mode: "content" | "diff";
  } | null>(null);
  const openFilePreview = useCallback((path: string) => {
    setCtxOpen(true);
    localStorage.setItem("chat-ctx-open", "1");
    setCtxTab("files");
    // 落点是交付物页：点进来的是交付物，清单就在这一页
    setFileSubTab("deliverables");
    setPreviewReq({ path, mode: "content" });
  }, [setCtxOpen, setCtxTab, setFileSubTab]);
  /** 去右侧栏看本轮改动过的文件（交付物区空态提示的跳转） */
  const openFileChanges = useCallback(() => {
    setCtxOpen(true);
    localStorage.setItem("chat-ctx-open", "1");
    setCtxTab("files");
    // 落点是改动页：那里才是改动文件的完整清单
    setFileSubTab("changes");
  }, [setCtxOpen, setCtxTab, setFileSubTab]);
  useAutoGrow(taRef, input);
  useEffect(() => {
    // 挂载式 mount-refresh：复位瞬时 UI 态（可改写为派生但会换执行时机，拆分批保行为）
    // oxlint-disable-next-line react/set-state-in-effect
    setSlashIdx(0);
    // oxlint-disable-next-line react/set-state-in-effect
    setSlashDismissed(false);
    // 子 agent 详情是按会话归属的：不复位的话，切到另一个会话侧栏还钉着
    // 上一世的条目，点「返回」才看得出列表已经换人了
    // oxlint-disable-next-line react/set-state-in-effect
    setSubagentDetailId(null);
  }, [sessionId, setSubagentDetailId]);
  const mergeInflight = useCallback((rows: Msg[], sid: string): Msg[] => {
    if (!streamState.isInflight(sid)) return rows;
    const meta = streamState.metaOf(sid);
    const userMsg = meta?.userMsg;
    const last = rows[rows.length - 1];
    // 库里已经有这条用户消息（后端 guard 过了就落行）就不再补，避免重复一条。
    // 有身份按身份认（真源化），老数据行没 id 退回内容比对
    const inDb =
      !!userMsg &&
      last?.role === "user" &&
      (userMsg.id ? last.id === userMsg.id : last.content === userMsg.content);
    const base = userMsg && !inDb ? [...rows, userMsg] : rows;
    return [
      ...base,
      {
        role: "assistant",
        content: meta?.text ?? "",
        streaming: true,
        turnStatus: "running",
        turnStartedAt: meta?.turnStartedAt ?? Date.now(),
      },
    ];
  }, []);
  const pendingExecRef = useRef<{ sid: string; title: string } | null>(null);
  const execSessionByTaskRef = useRef<Map<string, string>>(new Map());
  const addHint = useCallback(
    (content: string, actionSessionId?: string) => {
      setMessages((prev) => {
        const hint: Msg = { role: "assistant", content, actionSessionId, hint: true };
        const last = prev[prev.length - 1];
        // 流式占位气泡必须留在尾行：增量、工具行、终态与终稿 upsert 都按尾行定位。
        // 在途插提示时压到它前面，避免后续增量另起气泡、旧气泡停在「正在思考」。
        if (last?.streaming) return [...prev.slice(0, -1), hint, last];
        return [...prev, hint];
      });
    },
    [setMessages],
  );
  const enterChat = useCallback((sid: string) => {
    streamState.markInflight(sid);
  }, []);
  const exitChat = useCallback(
    (sid: string) => {
      streamState.markFinished(sid);
      // 全部会话回复结束 → 兑现排队中的执行会话跳转提示（不打断刚结束的对话）
      if (streamState.inflightSessions().size === 0) {
        const pending = pendingExecRef.current;
        if (pending) {
          pendingExecRef.current = null;
          addHint(
            `${pending.title || "任务"}已在新会话执行，点击查看执行对话`,
            pending.sid,
          );
        }
      }
    },
    [addHint],
  );
  const viewedBusy = sessionId !== null && inflightSids.has(sessionId);
  const {
    cancelSubagent,
    refreshSubagentsRef,
    subagentRuns,
    subagentSlot,
  } = useChatSubagents({
    enabled,
    openSubagentDetail,
    sessionId,
    sessionIdRef,
    setSubagentStripOpen,
    subagentStripOpen,
  });
  useEffect(() => {
    sessionIdRef.current = sessionId;
  }, [sessionId, sessionIdRef]);
  useTauriListen<{
    subagentId: string;
    parentSessionId: string | null;
    status: SubagentRow["status"];
    summary: string;
  }>("subagent-finished", (payload) => {
    // 有派发方主会话时不打这条提示：后端会在那一轮空闲时自己起一轮汇报，
    // 同一件事说两遍比不说更糟。没有任何派发方（后台/定时派发）时才靠提示告知。
    if (!payload.parentSessionId) {
      const label = SUBAGENT_STATUS[payload.status]?.label ?? payload.status;
      addHint(`子任务${label}：${payload.summary || payload.subagentId}`);
    }
    // 子 agent 行只有这里可见（不再有任务卡兜底）：不重拉就一直停在
    // running/queued——派发方会话里既看不到刚跑完的，也看不到刚派出的
    refreshSubagentsRef.current();
  });
  // 语音操控：内核识别完成 → 转录文本经独立语音会话发送（语音执行档），
  // 不借用当前聊天会话、不动聊天面板状态
  useVcVoiceSend();
  useVoiceReplyTts(sessionId, sessionIdRef);
  useTauriListen<{ sessionId: string; text: string }>("bot-chat-report", (payload) => {
    if (payload.sessionId !== sessionIdRef.current) return;
    setMessages((prev) => {
      const last = prev[prev.length - 1];
      if (last?.streaming) {
        return [
          ...prev.slice(0, -1),
          { ...last, content: payload.text, streaming: false, turnStatus: "completed" as const },
        ];
      }
      return [...prev, { role: "assistant" as const, content: payload.text, turnStatus: "completed" as const }];
    });
  });
  // 消息行投影（真源化）：库行变更事件按 id 对账。只听当前会话；同一 id 就地
  // 替换（同 id upsert = 同一条消息）；投影里没有这一行（切走错过/后端重建
  // 换血）→ 整段 reload 兜底——正确性永远以 load 为准，事件只是实时增量
  useTauriListen<
    BotHistoryRow & { sessionId: string; msgId: string | null }
  >("bot-msg-upserted", (payload) => {
    const sid = sessionIdRef.current;
    if (!sid || payload.sessionId !== sid) return;
    const rows = messagesRef.current;
    const idx = rows.findIndex((m) => m.id && m.id === payload.msgId);
    const [mapped] = rowsToMsgs(
      [
        {
          msgId: payload.msgId,
          role: payload.role,
          content: payload.content,
          refsJson: payload.refsJson ?? null,
          thinking: payload.thinking ?? null,
          toolsJson: payload.toolsJson ?? null,
          fileChangesJson: payload.fileChangesJson ?? null,
          turnStatus: payload.turnStatus ?? null,
          traceId: payload.traceId ?? null,
        },
      ],
      sid,
    );
    if (idx === -1) {
      // 无 id 匹配：终稿行替换本回合占位气泡（流式中 / 已到终态但还没身份的
      // 尾行——终态事件先行，占位的 streaming 旗要在这里落）；尾行不是本回合
      // 的（切走错过等）→ 整段 reload 兜底
      const last = rows[rows.length - 1];
      if (
        last &&
        last.role === "assistant" &&
        !last.id &&
        (last.streaming || last.turnStatus !== undefined)
      ) {
        const next = [...rows];
        next[next.length - 1] = { ...last, ...mapped, streaming: false };
        setMessages(next);
        return;
      }
      void loadFinalText(sid);
      return;
    }
    const next = [...rows];
    next[idx] = { ...next[idx], ...mapped };
    setMessages(next);
  });
  useTauriListen<{ sessionId: string; msgIds: string[] }>("bot-msg-dropped", (payload) => {
    const sid = sessionIdRef.current;
    if (!sid || payload.sessionId !== sid) return;
    const known = new Set(
      messagesRef.current.map((m) => m.id).filter((v): v is string => !!v),
    );
    const dropped = payload.msgIds.filter((id) => known.has(id));
    if (payload.msgIds.length !== dropped.length) {
      // 有本视图不认识的行被删（后端截尾碰到投影外行）：整段 reload 兜底
      void loadFinalText(sid);
      return;
    }
    if (dropped.length > 0) {
      const gone = new Set(dropped);
      setMessages(messagesRef.current.filter((m) => !m.id || !gone.has(m.id)));
    }
  });
  useTauriListen<{ subagentId: string }>("subagent-spawned", () => {
    refreshSubagentsRef.current();
  });
  const {
    loadFinalText,
    resumeInflight,
    rowsToMsgs,
    loadOlder,
  } = useChatHistory({
    enabled,
    mergeInflight,
    sessionIdRef,
    setMessages,
    setSessionId,
    setSessions,
    streamHandlersRef,
  });
  // 分页状态订阅（useSyncExternalStore：模块级 store 与组件渲染的既有接法）
  const pagerState = useSyncExternalStore(
    historyPager.subscribePager,
    historyPager.getPagerState,
  );
  useDismissable(modelMenuOpen, () => setModelMenuOpen(false), [
    modelBtnRef,
    modelDropdownRef,
  ]);
  useDismissable(effortMenuOpen, () => setEffortMenuOpen(false), [
    effortBtnRef,
    effortDropdownRef,
  ]);
  useDismissable(permMenuOpen, () => setPermMenuOpen(false), [
    permBtnRef,
    permDropdownRef,
  ]);
  useEffect(() => {
    const reload = () =>
      getBotConfig()
        .then((c) => {
          setModelLabel(c.model || "未配置");
          const isOpenai = (c.apiProvider ?? "openai") !== "anthropic";
          setApiProvider(isOpenai ? "openai" : "anthropic");
          const mbp = c.modelsByProvider ?? {};
          // 过滤：厂商总开关命中的厂商、启用开关关闭的模型、未通过连接测试的厂商
          // 都不进下拉；无 vendor 的老条目/自定义条目没有厂商验证概念，不受影响
          const disabled = new Set(c.disabledVendors ?? []);
          const verified = new Set(c.verifiedVendors ?? []);
          const visible = (m: ChatModelEntry) =>
            m.enabled !== false &&
            (!m.vendor || (!disabled.has(m.vendor) && verified.has(m.vendor)));
          // 双协议同列——两组模型都列出（带协议分组标签），
          // 跨协议选中由后端 apply_active_model_switch 连协议一起切
          setModels([
            ...(mbp.openai ?? [])
              .filter(visible)
              .map((m) => ({ ...m, provider: "openai" as const })),
            ...(mbp.anthropic ?? []).filter(visible).map((m) => ({
              ...m,
              provider: "anthropic" as const,
            })),
          ]);
          setActiveModelId(
            (c.activeModelId ?? { openai: null, anthropic: null })[
              isOpenai ? "openai" : "anthropic"
            ] ?? null,
          );
          // RE-1 推理强度后台默认已常量化（medium）：这里只把会话基线拉回
          // medium——已选过覆盖的会话保持覆盖（验收 3）。
          // 授权模式：退役值/非法/缺省回 ask（与后端 PermMode::from_cfg 一致）
          const pm = c.permMode;
          const next: PermMode = pm === "yolo" ? pm : "ask";
          permModeRef.current = next;
          setPermMode(next);
        })
        .catch(() => setModelLabel("未配置"));
    reload();
    const un = listen("bot-config-changed", reload);
    return () => {
      unlistenSafe(un);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  const switchModel = async (id: string) => {
    try {
      const c = await invoke<{
        model?: string;
        apiProvider?: string | null;
        activeModelId?: {
          openai: string | null;
          anthropic: string | null;
        } | null;
      }>("bot_set_active_model", { modelId: id });
      setModelLabel(c.model || "未配置");
      // 跨协议选中时后端已连协议一起切，这里同步本地协议态
      const isOpenai = (c.apiProvider ?? "openai") !== "anthropic";
      setApiProvider(isOpenai ? "openai" : "anthropic");
      setActiveModelId(
        (c.activeModelId ?? { openai: null, anthropic: null })[
          isOpenai ? "openai" : "anthropic"
        ] ?? null,
      );
      setModelMenuOpen(false);
      emit("bot-config-changed", null).catch(() => {});
    } catch (e) {
      handleCommandError(e, "切换模型");
    }
  };
  useChatStream({
    exitChat,
    loadFinalText,
    sessionIdRef,
    setMessages,
    setSessionUsage,
    streamHandlersRef,
  });
  const execWatchRef = useRef<string | null>(null);
  const openExecSession = async (sid: string, watch = true) => {
    setSessionId(sid);
    // 镜像同步落（effect 渲染后才补）：await 期间守卫读到的必须已是新会话，
    // 否则快响应会被「过期」守卫误丢
    sessionIdRef.current = sid;
    // 不清 meta：在途回合的权威副本是唯一的过程记录，清了切走再切回就
    // 没人重建（回灌有游标连续性判定兜着，残迹由它负责清）
    // 围观守卫：记录当前围观的执行会话——执行期间拦 Send
    //（防用户输入与执行响应交错 + 被收尾 history_load 冲掉）；切换会话自由。
    // watch=false 的迟到查看不挂守卫：执行已结束，没有需要隔离的响应流
    if (watch) execWatchRef.current = sid;
    try {
      const rows = await invoke<Parameters<typeof rowsToMsgs>[0]>(
        "bot_history_load",
        { sessionId: sid },
      );
      // 围观期间用户已切走：丢弃过期历史，防旧会话消息刷进当前视图
      if (sessionIdRef.current !== sid) return;
      setMessages(mergeInflight(rowsToMsgs(rows, sid), sid));
      // 全量视图没有游标：「加载更早」隐藏（执行会话本身短命，不欠翻页）
      historyPager.setPagerState({ sid, oldestOrd: null, hasMore: false, loading: false });
      // 历史到位后再回灌（顺序反了会被历史盖掉）
      void resumeInflight(sid);
    } catch (e) {
      handleCommandError(e, "bot_history_load", { silent: true });
    }
  };
  const openExecSessionRef = useRef<(sid: string, watch?: boolean) => void>(
    () => {},
  );
  openExecSessionRef.current = (sid, watch) => {
    openExecSession(sid, watch);
  };
  useEffect(() => {
    // 去重表在模块级 execTaskDedup（泄漏的监听器实例间共享才有效，见文件头注释）
    const unExec = listen<{ id?: string; title?: string }>(
      "execute-task",
      (e) => {
        const { id } = e.payload ?? {};
        if (!id) return;
        if (execTaskDedup.shouldSkip(id, Date.now())) return;
        invoke("bot_execute_task", { taskId: id, sessionId: null })
          .then(() => {
            // 收尾登记（迟到 chat-open-session 防复活用）
            finishedExecTasks.set(id, "success");
            // 执行收尾：刷新会话列表（新会话入列）；若正围观该执行会话，
            // 重载历史替换流式占位气泡为最终落库内容
            const sid = execSessionByTaskRef.current.get(id);
            execSessionByTaskRef.current.delete(id);
            invoke<Session[]>("bot_sessions_load")
              .then(setSessions)
              .catch(() => {});
            // 收尾 history_load 无条件发起：围观守卫的解除必须等它完成（早清会
            // 重新打开「输入被最终历史冲掉」的窗）；UI 更新仅当用户仍在该会话
            const load = sid
              ? invoke<Parameters<typeof rowsToMsgs>[0]>("bot_history_load", {
                  sessionId: sid,
                })
              : null;
            if (load) {
              load
                .then((rows) => {
                  if (sessionIdRef.current === sid) {
                    setMessages(rowsToMsgs(rows, sid ?? undefined));
                    // 全量视图没有游标：「加载更早」隐藏（同 openExecSession 口径）
                    historyPager.setPagerState({
                      sid,
                      oldestOrd: null,
                      hasMore: false,
                      loading: false,
                    });
                  }
                })
                .catch(() => {});
              // 独立订阅清守卫：先 catch 再 finally，避免 finally 链 unhandled rejection
              load
                .catch(() => {})
                .finally(() => {
                  // 围观守卫解除——不论用户当前是否仍在该会话（切换后回来不得被永久拦截）
                  if (execWatchRef.current === sid) execWatchRef.current = null;
                });
            }
          })
          .catch((err) => {
            // 收尾登记（含失败/业务拒）：失败任务的迟到跳转不自动切，停下让用户决定
            finishedExecTasks.set(id, "failed");
            // TASK_INVALID_STATE（执行中重复触发/已完成/已归档）按业务状态提示而非错误
            addHint(
              `${isCommandError(err) && err.code === "TASK_INVALID_STATE" ? "⏳" : "⚠️"} ${formatCommandError(err)}`,
            );
            // 执行失败同样解除围观守卫（chat-open-session 已置值、.then 不会跑，
            // 不清则该会话被永久拦 Send）
            const sid = execSessionByTaskRef.current.get(id);
            execSessionByTaskRef.current.delete(id);
            if (sid && execWatchRef.current === sid)
              execWatchRef.current = null;
          });
      },
    );
    return () => {
      unlistenSafe(unExec);
    };
  }, [addHint, rowsToMsgs, sessionIdRef, setMessages, setSessions]);
  useEffect(() => {
    const un = listen<{
      sessionId?: string;
      taskId?: string;
      title?: string;
      origin?: string;
    }>("chat-open-session", (e) => {
      const { sessionId: sid, taskId, title } = e.payload ?? {};
      if (!sid) return;
      if (taskId) execSessionByTaskRef.current.set(taskId, sid);
      // 新会话入列（后端已建库，前端列表补一行即可，不必整表重载）
      setSessions((prev) =>
        prev.some((s) => s.id === sid)
          ? prev
          : [{ id: sid, title: title ?? "执行" }, ...prev],
      );
      // 迟到防复活：execute-task 已收尾的任务不再以围观模式重开（重挂守卫会把
      // 已结束的会话永久拦输入）。成功 → 切过去只读查看；失败 → 不自动
      // 跳转，停下来让用户决定是否重试/查看（从会话列表点入不受拦）
      const outcome = taskId ? finishedExecTasks.get(taskId) : undefined;
      if (outcome) {
        if (outcome === "success") openExecSessionRef.current(sid, false);
        return;
      }
      if (streamState.isInflight(sessionIdRef.current ?? "")) {
        pendingExecRef.current = { sid, title: title ?? "" };
        return;
      }
      openExecSessionRef.current(sid);
    });
    return () => {
      unlistenSafe(un);
    };
  }, [sessionIdRef, setSessions]);
  // 语音转交新建的聊天会话：只入列，不切视图/当前会话（用户可能正在别处）
  useTauriListen<{
    sessionId?: string;
    title?: string;
    createdAt?: number;
    updatedAt?: number;
  }>("chat-session-added", (payload) => {
    const sid = payload?.sessionId;
    if (!sid) return;
    setSessions((prev) =>
      prev.some((s) => s.id === sid)
        ? prev
        : [
            {
              id: sid,
              title: payload.title ?? "新对话",
              createdAt: payload.createdAt,
              updatedAt: payload.updatedAt,
            },
            ...prev,
          ],
    );
  });
  useLayoutEffect(() => {
    const el = scrollRef.current;
    // 可选链只挡 ref 为空，挡不住方法缺失——缺 scrollTo 的环境里这行会抛，
    // 抛在 effect 里就变成随机某个用例的红
    if (!el || typeof el.scrollTo !== "function") return;
    // 换会话 = 换一段对话：上一段的滚动位置不跟着带过来
    if (lastSessionRef.current !== sessionId) {
      lastSessionRef.current = sessionId;
      stickBottomRef.current = true;
    }
    if (!stickBottomRef.current) return;
    el.scrollTo({ top: el.scrollHeight });
  }, [messages, sessionId]);
  useEffect(() => {
    const el = scrollRef.current;
    if (!el) return;
    const onScroll = () => {
      const gap = el.scrollHeight - el.scrollTop - el.clientHeight;
      stickBottomRef.current = gap <= STICK_BOTTOM_PX;
    };
    el.addEventListener("scroll", onScroll, { passive: true });
    return () => el.removeEventListener("scroll", onScroll);
  }, []);
  useEffect(() => {
    const el = scrollRef.current;
    // 能力守卫：jsdom 等环境没有 ResizeObserver，缺了只是不做自动复位
    if (!el || typeof ResizeObserver !== "function") return;
    let visible = el.clientHeight > 0;
    const ro = new ResizeObserver(() => {
      const nowVisible = el.clientHeight > 0;
      const becameVisible = nowVisible && !visible;
      visible = nowVisible;
      if (typeof el.scrollTo !== "function") return;
      if (becameVisible) {
        // 刚从隐藏态回来：滚动口被清零，视口必须复位到底部（不恢复离底位置）
        el.scrollTo({ top: el.scrollHeight });
        return;
      }
      if (stickBottomRef.current) el.scrollTo({ top: el.scrollHeight });
    });
    ro.observe(el);
    return () => ro.disconnect();
  }, []);
  const {
    currentTitle,
    deleteSession,
    newSession,
    runChat,
    stopCurrent,
    switchSession,
  } = useChatSessionActions({
    addHint,
    confirm,
    effortBase,
    loadFinalText,
    effortBySession,
    enterChat,
    exitChat,
    mergeInflight,
    messagesRef,
    resumeInflight,
    rowsToMsgs,
    sessionId,
    sessionIdRef,
    sessions,
    setDrafts,
    setEffortBySession,
    setMessages,
    setSessionId,
    setSessionUsage,
    setSessions,
    setStopNotice,
    stickBottomRef,
  });
  const {
    copyMessage,
    effectiveEffort,
    effortIsOverridden,
    openTaskInMain,
    openTraceFor,
    pickFiles,
    removeMessage,
    retryTurn,
    send,
    setEffortForSession,
  } = useChatSend({
    addHint,
    effortBase,
    effortBySession,
    enterChat,
    execWatchRef,
    exitChat,
    files,
    input,
    messages,
    messagesRef,
    refs,
    rootRef,
    runChat,
    sessionId,
    sessionIdRef,
    setCopiedIdx,
    setDragHover,
    setEffortBySession,
    setEffortMenuOpen,
    setFiles,
    setInput,
    setMessages,
    setOpenTrace,
    setRefs,
    setSessions,
    stopCurrent,
  });

  // 回合级回滚（D-1 三态恢复）：锚点 = 该回复向上最近的用户行；弹层三态由
  // 用户选，文件侧逐条漂移闸核对、消息侧走真源 drop（bot-msg-dropped 投影）
  const [turnRollbackAnchor, setTurnRollbackAnchor] = useState<string | null>(
    null,
  );
  const [turnRollbackBusy, setTurnRollbackBusy] = useState(false);
  useEffect(() => {
    // 切会话即作废撤回上下文：上一段对话的锚点与弹层不能带到新会话
    // oxlint-disable-next-line react/set-state-in-effect
    setTurnRollbackAnchor(null);
  }, [sessionId]);
  // retryTurn 同款 ref 间接：引用稳定是 MsgBubble memo 浅比较的前提
  //（失败气泡的「重试」按钮经 MessageList 下发）
  const retryTurnRef = useRef(retryTurn);
  retryTurnRef.current = retryTurn;
  const onRetryTurn = useCallback(() => {
    void retryTurnRef.current();
  }, [retryTurnRef]);
  const openTurnRollback = useCallback(
    (idx: number) => {
      const sid = sessionIdRef.current;
      if (!sid || streamState.isInflight(sid)) return;
      const list = messagesRef.current;
      let anchor: string | undefined;
      for (let i = Math.min(idx, list.length - 1); i >= 0; i--) {
        if (list[i].role === "user" && list[i].id) {
          anchor = list[i].id;
          break;
        }
      }
      if (!anchor) {
        addHint("找不到这条回复所属的用户消息（旧数据），先刷新对话再撤");
        return;
      }
      setTurnRollbackAnchor(anchor);
    },
    [addHint, messagesRef, sessionIdRef],
  );
  const runTurnRollback = useCallback(
    async (files: boolean, chat: boolean, includeAnchorMsg: boolean) => {
      const sid = sessionIdRef.current;
      if (!sid || !turnRollbackAnchor || turnRollbackBusy) return;
      setTurnRollbackBusy(true);
      try {
        const r = await invoke<{
          restored: number;
          skippedDrift: number;
          failed: string[];
          droppedMessages: number;
        }>("bot_turn_rollback", {
          sessionId: sid,
          anchorMsgId: turnRollbackAnchor,
          files,
          chat,
          includeAnchorMsg,
        });
        // 等待期已切走：旧会话的撤回结果不得写进新会话的提示流
        if (sessionIdRef.current !== sid) {
          setTurnRollbackAnchor(null);
          return;
        }
        const parts = [
          r.restored > 0 ? `恢复 ${r.restored} 个文件` : null,
          r.skippedDrift > 0
            ? `跳过 ${r.skippedDrift} 个手动改过的文件`
            : null,
          r.droppedMessages > 0 ? `删除 ${r.droppedMessages} 条消息` : null,
        ].filter(Boolean);
        addHint(
          `已撤回${parts.length ? `：${parts.join("、")}` : "（无变更）"}${
            r.failed.length
              ? `；失败 ${r.failed.length} 项，详见执行痕迹`
              : ""
          }`,
        );
        setTurnRollbackAnchor(null);
      } catch (e) {
        if (sessionIdRef.current === sid) {
          addHint(`撤回失败：${formatCommandError(e)}`);
        }
        // 失败也要关弹层：错误已内联在对话里，遮罩留着会挡住提示
        setTurnRollbackAnchor(null);
        // 失败文案已在气泡内联，静默记录即可，避免再弹一次错误对话框
        handleCommandError(e, "bot_turn_rollback", { silent: true });
      } finally {
        setTurnRollbackBusy(false);
      }
    },
    [addHint, sessionIdRef, turnRollbackAnchor, turnRollbackBusy],
  );
  return (
    <div
      ref={rootRef}
      className="relative flex h-full min-h-0 shrink-0 gap-4"
    >
      {railOpen && (
        <SessionRail
          sessions={sessions}
          sessionId={sessionId}
          onSelect={switchSession}
          onNew={newSession}
          onDelete={deleteSession}
        />
      )}
      {/* flex-[2]：与右侧栏的 flex-1 按 2:1 分剩余空间 —— 侧栏恰为聊天区的
          1/3。写百分比（w-[33.333%]）的基准是根容器（含左侧会话栏），
          与「聊天区的 1/3」不是一回事。最小宽度 = 输入卡底栏全图标行装得下
          （COMPOSER_MIN_W），显式 min-width 同时顶替 flex 默认的 min-width:auto，
          长串不可断内容撑不宽这一列 */}
      <div
        className="relative flex flex-[2] flex-col"
        style={{ minWidth: COMPOSER_MIN_W }}
      >
      {/* 拖放提示层：文件悬停在聊天区上时显示，松开即加入附件 */}
      {dragHover && (
        <div className="pointer-events-none absolute inset-0 z-40 flex items-center justify-center rounded-2xl border-2 border-dashed border-[var(--brand)] bg-black/20">
          <span className="text-xs text-[var(--brand)]">松开以添加文件</span>
        </div>
      )}
      {/* 聊天主体头部：当前会话标题常驻可见——切到历史会话后，用户靠这一行
          确认自己在哪一段对话里，而不是靠侧栏高亮反推。
          两端各一个折叠钮，是各自侧栏的唯一开关——侧栏内不再放第二个。
          头部块是 relative：计划浮层挂在它下面（top-full），
          贴着聊天区右上角展开，不去挤右侧栏。 */}
      <div className="relative mb-2 shrink-0 border-b border-[var(--edge)] pb-2">
        <header className="flex items-center gap-2">
          <button
            type="button"
            className="nm-icon-btn h-7 w-7"
            aria-expanded={railOpen}
            aria-controls="chat-session-rail"
            aria-label={railOpen ? "收起会话栏" : "展开会话栏"}
            title={railOpen ? "收起会话栏" : "展开会话栏"}
            onClick={toggleRail}
          >
            {railOpen ? (
              <PanelLeftClose size={15} aria-hidden />
            ) : (
              <PanelLeftOpen size={15} aria-hidden />
            )}
          </button>
          <h2 className="min-w-0 flex-1 truncate text-sm font-medium text-[var(--t1)]">
            <span className="sr-only">当前会话：</span>
            {currentTitle}
          </h2>
          <button
            type="button"
            className="nm-icon-btn h-7 w-7"
            aria-expanded={planOpen}
            aria-controls="chat-plan-panel"
            aria-label={planOpen ? "收起计划面板" : "展开计划面板"}
            title={planOpen ? "收起计划面板" : "展开计划面板"}
            onClick={() => setPlanOpen((v) => !v)}
          >
            <ListTodo size={15} aria-hidden />
          </button>
          <button
            type="button"
            className="nm-icon-btn h-7 w-7"
            aria-expanded={ctxOpen}
            aria-controls="chat-context-rail"
            title={ctxOpen ? "收起右侧栏" : "展开右侧栏"}
            aria-label={ctxOpen ? "收起右侧栏" : "展开右侧栏"}
            onClick={toggleCtx}
          >
            {ctxOpen ? (
              <PanelRightClose size={15} aria-hidden />
            ) : (
              <PanelRightOpen size={15} aria-hidden />
            )}
          </button>
        </header>
        {planOpen && (
          <div id="chat-plan-panel" className="absolute right-0 top-full mt-2 z-40">
            <PlanPanel
              sessionId={sessionId}
              subagents={subagentRuns}
              onClose={() => setPlanOpen(false)}
              escBlocked={escBlocked}
              onShowFileChanges={openFileChanges}
            />
          </div>
        )}
      </div>

      {/* 上下文水位条（Anthropic 协议回合级 usage 累计；contextK 来自 active 模型条目） */}
      <UsageMeter
        input={sessionUsage[sessionId ?? ""]?.input ?? 0}
        output={sessionUsage[sessionId ?? ""]?.output ?? 0}
        cacheRead={sessionUsage[sessionId ?? ""]?.cacheRead ?? 0}
        cacheCreation={sessionUsage[sessionId ?? ""]?.cacheCreation ?? 0}
        lastInput={sessionUsage[sessionId ?? ""]?.lastInput ?? 0}
        lastCacheRead={sessionUsage[sessionId ?? ""]?.lastCacheRead ?? 0}
        contextK={models.find((m) => m.id === activeModelId)?.contextK}
      />

      {/* 加载更早：分页游标还有更早消息时才出现（长会话首屏只取最近 200 条） */}
      {pagerState.sid === sessionId && pagerState.hasMore && (
        <div className="flex justify-center pb-1">
          <button
            type="button"
            className="btn-sm-action nm-outset text-[11px]"
            disabled={pagerState.loading}
            onClick={() => void loadOlder()}
          >
            {pagerState.loading ? "加载中…" : "加载更早的消息"}
          </button>
        </div>
      )}
      <MessageList
        scrollRef={scrollRef}
        messages={messages}
        viewedBusy={viewedBusy}
        copiedIdx={copiedIdx}
        subagentSlot={subagentSlot}
        onPreviewFile={openFilePreview}
        onShowFileChanges={openFileChanges}
        onPickStarter={setInput}
        onCopy={copyMessage}
        onRemove={removeMessage}
        onTurnRollback={openTurnRollback}
        onOpenTask={openTaskInMain}
        onOpenExecSession={switchSession}
        onOpenTrace={openTraceFor}
        onRetryTurn={onRetryTurn}
      />
      {/* 提问卡（ask_user）：贴输入区上方，答完收成两行留到回合收尾；一轮多问时标序号 */}
      {askCards.length > 0 && (
        <div className="shrink-0 space-y-2 px-1 pb-1">
          {askCards.map((a, i) => (
            <AskCard
              key={a.questionId}
              ask={a}
              order={askCards.length > 1 ? i + 1 : undefined}
            />
          ))}
        </div>
      )}
      {/* 停止反馈（bot_stop 回传置位条数）：贴在输入区上方，不进消息流 */}
      {stopNotice && stopNotice.sid === sessionId && (
        <p
          className="shrink-0 px-1 py-1 text-[11px] text-[var(--t4)]"
          title="本会话被置停止标志的执行条数"
        >
          ⏹ 已停 {stopNotice.n} 条
        </p>
      )}
      <InputArea
        input={input}
        setInput={setInput}
        botDisabled={!enabled}
        files={files}
        setFiles={setFiles}
        taskRefs={refs}
        setTaskRefs={setRefs}
        taRef={taRef}
        slashIdx={slashIdx}
        setSlashIdx={setSlashIdx}
        slashDismissed={slashDismissed}
        setSlashDismissed={setSlashDismissed}
        send={send}
        pickFiles={pickFiles}
        onStop={stopCurrent}
        viewedBusy={viewedBusy}
        perm={{
          mode: permMode,
          menuOpen: permMenuOpen,
          setMenuOpen: setPermMenuOpen,
          onSelect: selectPermMode,
        }}
        permBtnRef={permBtnRef}
        permDropdownRef={permDropdownRef}
        modelBtnRef={modelBtnRef}
        modelDropdownRef={modelDropdownRef}
        effortBtnRef={effortBtnRef}
        effortDropdownRef={effortDropdownRef}
        model={{
          models,
          provider: apiProvider,
          activeId: activeModelId,
          label: modelLabel,
          menuOpen: modelMenuOpen,
          setMenuOpen: setModelMenuOpen,
          onSwitch: switchModel,
        }}
        effort={{
          base: effortBase,
          effective: effectiveEffort,
          isOverridden: effortIsOverridden,
          menuOpen: effortMenuOpen,
          setMenuOpen: setEffortMenuOpen,
          setForSession: setEffortForSession,
        }}
      />
      </div>
      {/* 右侧上下文栏：聊天主体列的兄弟节点（不是 header 的子节点）——
          只有与主体列同级，w-[33.333%] 才参照整个聊天区宽度；塞进 header
          会变成 header 的 flex item，百分比参照 header 而把整行拉垮 */}
      {ctxOpen && (
        <ContextRail
          tasks={tasks}
          onUpdateTask={onUpdateTask}
          onRefTask={refTask}
          refIds={refs.map((r) => r.id)}
          sessionId={sessionId}
          subagents={subagentRuns}
          onOpenSubagent={openSubagentDetail}
          onCancelSubagent={cancelSubagent}
          subagentDetailId={subagentDetailId}
          onCloseSubagentDetail={closeSubagentDetail}
          tab={ctxTab}
          onTabChange={setCtxTab}
          fileSubTab={fileSubTab}
          onFileSubTabChange={setFileSubTab}
          sessionMessages={messages}
          previewReq={previewReq}
          onPreviewReq={setPreviewReq}
        />
      )}
      {/* 执行详情弹层：按回合的 trace 打开（TracePanel 自带 portal） */}
      {openTrace && (
        <TracePanel
          traceId={openTrace.traceId}
          sessionId={openTrace.sessionId ?? undefined}
          onClose={() => setOpenTrace(null)}
        />
      )}
      {/* 回合级回滚弹层：三态各是一颗按钮，全部含文件侧（逐条漂移闸核对） */}
      {turnRollbackAnchor && (
        <div
          className="fixed inset-0 z-50 flex items-center justify-center bg-black/30"
          onClick={() => {
            if (!turnRollbackBusy) setTurnRollbackAnchor(null);
          }}
        >
          <div
            className="nm-card w-[400px] p-5"
            onClick={(e) => e.stopPropagation()}
          >
            <p className="text-sm font-medium text-[var(--t1)]">
              撤回到这条消息发出时？
            </p>
            <p className="mt-1 text-xs leading-relaxed text-[var(--t5)]">
              文件回滚逐条核对：之后被你手动改过的文件自动跳过，不会吞掉你的修改。
            </p>
            <div className="mt-4 space-y-2">
              <button
                type="button"
                disabled={turnRollbackBusy}
                className="nm-btn w-full rounded-[var(--r-md)] px-3 py-2 text-left text-sm text-[var(--t1)] disabled:opacity-50"
                onClick={() => runTurnRollback(true, true, false)}
              >
                撤回复 + 撤文件改动（保留我的消息，可重新生成）
              </button>
              <button
                type="button"
                disabled={turnRollbackBusy}
                className="nm-btn w-full rounded-[var(--r-md)] px-3 py-2 text-left text-sm text-[var(--t1)] disabled:opacity-50"
                onClick={() => runTurnRollback(true, true, true)}
              >
                连我的消息一起撤（含文件改动，回到发出前）
              </button>
              <button
                type="button"
                disabled={turnRollbackBusy}
                className="nm-btn w-full rounded-[var(--r-md)] px-3 py-2 text-left text-sm text-[var(--t1)] disabled:opacity-50"
                onClick={() => runTurnRollback(true, false, false)}
              >
                只撤文件改动（对话不动）
              </button>
              <button
                type="button"
                disabled={turnRollbackBusy}
                className="nm-btn w-full rounded-[var(--r-md)] px-3 py-2 text-sm text-[var(--t3)] disabled:opacity-50"
                onClick={() => setTurnRollbackAnchor(null)}
              >
                {turnRollbackBusy ? "撤回中…" : "取消"}
              </button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
