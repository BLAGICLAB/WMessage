import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { emit, listen } from "@tauri-apps/api/event";
import {
  Activity as ActivityIcon,
  AlarmClock,
  Archive,
  Bell,
  FolderOpen,
  LayoutDashboard,
  MessageSquare,
  Mic,
  Package,
  Plus,
  Search,
  Settings as SettingsIcon,
  SquareKanban,
  Trash2,
  Waypoints,
} from "lucide-react";
import { TaskTimelinePage } from "./components/TaskTimeline/TaskTimelinePage";
import {
  TaskEditorOverlay,
  EDITOR_EXIT_MS,
} from "./components/TaskTimeline/TaskEditorOverlay";
import { sortPoolTasks } from "./components/TaskTimeline/week";
import { isActiveTask } from "./lib/taskScope";
import { HomePage } from "./components/HomePage/HomePage";
import { CommandPalette } from "./components/CommandPalette";
import { ErrorBoundary } from "./ui/ErrorBoundary";
import { ErrorDialogHost } from "./ui/ErrorDialogHost";
import mainLogo from "./assets/main-logo.png";
import { ArchivePage } from "./components/ArchivePage";
import { AppsPage } from "./components/AppsPage/AppsPage";
import { AppsSessionProvider } from "./components/AppsPage/AppsSessionContext";
import { AppPipWindow } from "./components/AppsPage/AppPipWindow";
import { TrashPage } from "./components/TrashPage";
import { WorkspacePage } from "./components/WorkspacePage";
import { SettingsPage } from "./components/SettingsPage";
import type { SectionKey } from "./components/SettingsPage/types";
import { SchedulePage } from "./components/SchedulePage/SchedulePage";
import { ActivityPage } from "./components/ActivityPage";
import GraphPage from "./components/GraphPage/GraphPage";
import { NotificationsPage } from "./components/NotificationsPage/NotificationsPage";
import ConfirmMap from "./components/ConfirmMap";
import { ChatPanel } from "./components/ChatPanel";
import { VoiceRecordsPage } from "./components/VoiceControl/VoiceRecordsPage";
import { NAV_W } from "./lib/navWidth";
import { unlistenSafe } from "./lib/useTauriListen";
import { revertPatch } from "./lib/taskRevert";
import { applyArchiveRule, setArchiveAfterDays } from "./lib/archiveRule";

import { useAppNotifications } from "./components/App/useAppNotifications";
import { useAppTheme } from "./components/App/useAppTheme";
import { useAppStartup } from "./components/App/useAppStartup";
import { useTaskActions } from "./components/App/useTaskActions";
import { useAppShortcuts } from "./components/App/useAppShortcuts";
import { applyTodayRule } from "./components/App/taskRules";
import type { EditorState } from "./components/App/types";
import type { Task } from "./types";

// 修：mutate 串行化队列必须在**模块作用域**（App() 内会被每
//   次 render 重建 → 跨 render 的并发 mutate 落到不同链 → 串行化失效）。
//   抬到此处后全 App 实例共享同一链，跨 render 与 unmount/remount 都能衔接。
const mutating: { chain: Promise<void> } = { chain: Promise.resolve() };

// 左侧导航栏条目：视图切换职能自顶部工具条迁入；设置单独走底部入口。
// 分区结构：「任务卡」组（任务/图谱/归档/工作区/回收站）+ 「Agent能力」组（聊天/定时/通知）
type RailView =
  | "home"
  | "board"
  | "schedule"
  | "chat"
  | "voice-records"
  | "activity"
  | "graph"
  | "archive"
  | "workspace"
  | "trash"
  | "apps"
  | "notifications";
const NAV_ITEMS: { key: RailView; label: string; icon: typeof SquareKanban }[] =
  [
    { key: "home", label: "首页", icon: LayoutDashboard },
    { key: "board", label: "任务", icon: SquareKanban },
    { key: "graph", label: "图谱", icon: Waypoints },
    { key: "archive", label: "归档", icon: Archive },
    { key: "workspace", label: "工作区", icon: FolderOpen },
    { key: "trash", label: "回收站", icon: Trash2 },
  ];
const AGENT_ITEMS: {
  key: RailView;
  label: string;
  icon: typeof SquareKanban;
  badge?: boolean;
}[] = [
  // 机器人聊天（挂件退役后收进主窗口）
  { key: "chat", label: "聊天", icon: MessageSquare },
  // 语音记录：独立语音会话（不进聊天列表）的指令与回复回看
  { key: "voice-records", label: "语音记录", icon: Mic },
  // 定时任务模块：任务卡到点自动执行的集中管理（列表=状态面板）
  { key: "schedule", label: "定时", icon: AlarmClock },
  // 程序模块（M1 起新增，apps 工具箱；详见 docs/APPS-DESIGN-2026-10-15.md）
  { key: "apps", label: "程序", icon: Package },
  //  执行活动聚合页：最近全部执行痕迹列表（Agent 透明化设计 §5.6）
  { key: "activity", label: "活动", icon: ActivityIcon },
  // 通知中心（Agent 通知模块）：badge=true 渲染待处理数角标
  { key: "notifications", label: "通知", icon: Bell, badge: true },
];

/** 快捷键提示文案：mac ⌘ / 其他平台 Ctrl（纯前端 keydown，两平台同实现）。
 *  userAgent 而非已废弃的 navigator.platform（后者在现代浏览器可能返回空串） */
const IS_MAC =
  typeof navigator !== "undefined" &&
  /Mac|iP(hone|ad|od)/.test(navigator.userAgent);
const KBD_NEW = IS_MAC ? "⌘N" : "Ctrl+N";
const KBD_SEARCH = IS_MAC ? "⌘K" : "Ctrl+K";

/** 导航栏按钮：action=带边框动作钮（新建/搜索，可挂快捷键提示）；
 *  item=导航项（hover 淡底，选中走 nm-inset 凹陷语义） */
function RailButton({
  icon: Icon,
  label,
  kbd,
  active = false,
  onClick,
  variant = "item",
  badge = 0,
}: {
  icon: typeof SquareKanban;
  label: string;
  kbd?: string;
  active?: boolean;
  onClick: () => void;
  variant?: "action" | "item";
  /** 待处理数角标（0 不显示；通知中心入口用） */
  badge?: number;
}) {
  const base =
    "flex h-8 w-full items-center gap-2 px-2.5 text-sm transition-colors duration-[var(--dur-chip)] ease-[var(--ease-out)]";
  let skin: string;
  if (variant === "action") {
    skin = "nm-btn text-[var(--t3)]";
  } else if (active) {
    skin = "nm-inset rounded-[var(--r-sm)] text-[var(--t1)]";
  } else {
    skin = "rounded-[var(--r-sm)] text-[var(--t3)] hover:bg-[var(--hover-bg)]";
  }
  return (
    <button
      aria-current={active || undefined}
      onClick={onClick}
      className={`${base} ${skin}`}
    >
      <Icon size={15} aria-hidden />
      {/* truncate（含 nowrap）：系统字号放大时标题宁可省略也不换行——换行会把
          整条导航撑成两行高度，⌘K 提示条与角标也被挤到下一行。min-w-0 是前提，
          没有它 flex 项的 auto 最小尺寸会顶着内容宽度不肯收缩 */}
      <span className="min-w-0 flex-1 truncate text-left">{label}</span>
      {badge > 0 && (
        <span
          aria-label={`${badge} 条待处理`}
          className="shrink-0 rounded-full bg-[var(--t1)] px-1.5 py-0.5 text-[10px] font-medium leading-none text-[var(--bg)]"
        >
          {badge > 99 ? "99+" : badge}
        </span>
      )}
      {kbd && (
        <kbd className="shrink-0 rounded border border-[var(--edge)] px-1 py-0.5 text-[10px] font-medium text-[var(--t5)]">
          {kbd}
        </kbd>
      )}
    </button>
  );
}

/** 导航栏分区标题：小标题在上、横线在下，分隔栏目组（任务卡 / Agent能力） */
function RailSection({ label }: { label: string }) {
  return (
    <div className="mt-3 mb-1 px-2.5">
      <span className="block truncate text-[11px] font-medium text-[var(--t5)]">
        {label}
      </span>
      <div role="separator" className="mt-1 border-t border-[var(--edge)]" />
    </div>
  );
}

// 归档规则（applyArchiveRule + 归档天数配置）在 lib/archiveRule.ts：
// 天数存 bot-config.json，后端 migration 兜底归档同源读取（设置页数据管理可改）

function App() {
  const [tasks, setTasks] = useState<Task[]>([]);
  const tasksRef = useRef<Task[]>([]);
  const [editor, setEditor] = useState<EditorState | null>(null);
  // 打开浮窗那一刻的任务行快照：不保存关闭时按它回滚本次改动
  const editorSnapRef = useRef<{ id: string; task: Task } | null>(null);
  const [view, setView] = useState<RailView | "settings">("home");
  // 设置页深链目标（语音胶囊点按用）；普通入口置 undefined 从「基础设置」起
  const [settingsSection, setSettingsSection] = useState<SectionKey | undefined>(undefined);
  // 归档定位目标（时间泳道双击归档卡 → 归档区滚动定位 + 紫边框）。
  // 切出归档视图即清（定位态只活在当下这次跳转）。
  const [archiveFocus, setArchiveFocus] = useState<string | null>(null);
  useEffect(() => {
    if (view !== "archive") setArchiveFocus(null);
  }, [view]);
  // 画中画「返回工作台」聚焦：nonce 变化让程序页重新挂载并直接打开目标程序；
  // 离开程序页即清空，之后从导航进程序页回到程序库
  const [appsFocus, setAppsFocus] = useState<{
    appId: string;
    nonce: number;
  } | null>(null);
  useEffect(() => {
    if (view !== "apps") setAppsFocus(null);
  }, [view]);
  // 语音记录定位目标：胶囊「在主窗口查看」发 vc-open-record 带 sessionId，
  // 切到语音记录页并选中该语音会话；离开视图即清（同归档/程序定位口径）
  const [voiceRecordsFocus, setVoiceRecordsFocus] = useState<{
    sessionId: string;
    nonce: number;
  } | null>(null);
  useEffect(() => {
    if (view !== "voice-records") setVoiceRecordsFocus(null);
  }, [view]);

  /** 打开浮窗统一入口：留快照（不保存关闭时按它回滚）+ 标记是否新建卡 */
  const openEditor = useCallback(
    (id: string, autoFocus: boolean, isNew = false) => {
      const t = tasksRef.current.find((x) => x.id === id);
      editorSnapRef.current = t ? { id, task: { ...t } } : null;
      setEditor({ id, autoFocus, closing: false, isNew });
    },
    [setEditor],
  );

  // main 滚动容器 ref：首页吸顶头部的滚动进度源（useScroll container）
  const mainRef = useRef<HTMLElement>(null);
  // 切到聊天页：托盘「打开聊天」、任务 🤖 按钮、命令行板 ⌘K 都走这条。
  // chat-focus-session 带 sessionId 时由 ChatPanel 自己切会话，这里只管视图。
  const openChat = useCallback(() => setView("chat"), []);
  useEffect(() => {
    const un = listen("chat-focus-session", () => setView("chat"));
    return () => {
      unlistenSafe(un);
    };
  }, []);
  // 桌面语音胶囊点按：主窗口被唤回后打开「设置 › 语音操控」深链
  useEffect(() => {
    const un = listen("vc-open-settings", () => {
      setSettingsSection("voiceControl");
      setView("settings");
    });
    return () => {
      unlistenSafe(un);
    };
  }, []);
  // 桌面语音胶囊「在主窗口查看」：先切视图再落定位（非批处理场景下
  // 离开视图的清理 effect 也不会把同一次跳转的定位清掉）
  useEffect(() => {
    const un = listen<{ sessionId?: string }>("vc-open-record", (e) => {
      setView("voice-records");
      const sid = e.payload?.sessionId;
      if (sid) {
        setVoiceRecordsFocus((prev) => ({
          sessionId: sid,
          nonce: (prev?.nonce ?? 0) + 1,
        }));
      }
    });
    return () => {
      unlistenSafe(un);
    };
  }, []);
  const notifCount = useAppNotifications();
  const {
    mutateFire,
    addTask,
    deleteSubtaskRow,
    createSubtaskCard,
    exportTasks,
    importTasks,
    exportWorkspace,
    importWorkspace,
    setTaskColumn,
    patchTask,
    updateTask,
    deleteTask,
    hardDeleteTask,
  } = useTaskActions({ mutating, tasksRef, setTasks, setEditor, openEditor });
  const { paletteOpen, setPaletteOpen } = useAppShortcuts(addTask);
  const { theme, setTheme } = useAppTheme((archiveAfterDays) => {
    setArchiveAfterDays(archiveAfterDays);
    mutateFire((prev) => applyArchiveRule(applyTodayRule(prev)));
  });
  const { botOn } = useAppStartup({ tasks, tasksRef, setTasks });
  // 可见任务选择器。
  // tasks 已套今日/归档规则，这里只做归属过滤。
  // 任务图谱（设计 §1.5）：ownerId 非空 = 导入的外来任务，默认同样不混入（只看自己的）；
  // 图谱页拿全量 tasks 自行过滤
  const visibleTasks = useMemo(() => tasks.filter((t) => !t.ownerId), [tasks]);
  // 聊天右侧栏「任务池」：未完成的自己的任务（已排期/未排期都列，排序直接复用
  // 任务页任务池的 sortPoolTasks，避免同一批任务在两处顺序不同）。
  // 过滤口径与任务页任务池同源 isActiveTask——回收站软删卡不再混进聊天任务池
  const openTasks = useMemo(
    () => sortPoolTasks(visibleTasks.filter(isActiveTask)),
    [visibleTasks],
  );

  // 聊天区点任务引用 → 打开该任务的全局编辑浮窗（覆盖当前页滑出，不切视图）
  useEffect(() => {
    const unlisten = listen<{ id?: string }>("edit-task", (e) => {
      const id = e.payload?.id;
      if (id) openEditor(id, false);
    });
    return () => {
      unlistenSafe(unlisten);
    };
  }, [openEditor]);

  // ⌘K 跳转 / 图谱与首页点卡：当前页上层滑出该任务的编辑浮窗（不切视图）；
  // 找不到（已被彻底删除）静默不动
  const jumpToTask = (t: Task) => {
    openEditor(t.id, false);
  };
  // 子任务行 ↗ 跳转：按 id 定位
  const jumpToTaskId = (id: string) => {
    const t = tasksRef.current.find((x) => x.id === id);
    if (t) jumpToTask(t);
  };
  // 时间泳道双击已归档卡：切到归档区并定位该卡（ArchivePage 滚动 + 紫边框）
  const jumpToArchive = (id: string) => {
    setArchiveFocus(id);
    setView("archive");
  };

  const jumpToSession = (sessionId: string) => {
    setView("chat");
    emit("chat-focus-session", { sessionId }).catch((e) => {
      console.error("emit chat-focus-session failed", e);
    });
  };

  // 编辑中的任务被彻底删除（如回收站硬删）→ 浮窗无内容可显，直接收起；
  // 软删走 deleteTask 的 closing 路径（带退场动画），这里只兜硬删的「任务消失」
  useEffect(() => {
    if (
      editor &&
      !editor.closing &&
      !tasks.some((t) => t.id === editor.id)
    ) {
      setEditor(null);
    }
  }, [editor, tasks]);
  const editorTask = editor
    ? (tasks.find((t) => t.id === editor.id) ?? null)
    : null;
  // 关浮窗 = 进退场动画（结束后 overlay 回调 dismiss 才真正卸载）
  const closeEditor = () =>
    setEditor((cur) => (cur && !cur.closing ? { ...cur, closing: true } : cur));
  // 只清退场态：退场途中若已切换/重开任务（closing=false），本次 dismiss 是陈旧定时器，不吞
  const dismissEditor = () => setEditor((cur) => (cur?.closing ? null : cur));

  /* 「不保存关闭」（浮窗里的拨杆关掉时）两条路：
   *  编辑已有卡 = 回滚到打开浮窗时的状态——按快照与当前行的差异回写，
   *    只有与打开时不同的字段才回写（整行回写会抹掉期间机器人的写入）；
   *  新建卡 = 取消新建——这张卡从没用过，直接抹掉，不进回收站。 */
  const discardEditor = () => {
    const cur = editor;
    if (!cur) return;
    if (cur.isNew) {
      closeEditor();
      // 等退场动画走完再删任务行：行先没 → 浮窗无内容可渲染，会瞬间消失
      setTimeout(() => {
        mutateFire((prev) => prev.filter((t) => t.id !== cur.id));
      }, EDITOR_EXIT_MS);
      return;
    }
    const snap = editorSnapRef.current;
    const now = tasksRef.current.find((t) => t.id === cur.id);
    if (snap && snap.id === cur.id && now) {
      const patch = revertPatch(snap.task, now);
      if (Object.keys(patch).length > 0) void patchTask(cur.id, patch);
    }
    closeEditor();
  };

  // 记录进入设置前的视图（ 设置壳）：「返回」跳回进入前的界面
  const lastViewRef = useRef<RailView>("home");
  useEffect(() => {
    if (view !== "settings") lastViewRef.current = view;
  }, [view]);

  // 设置视图全屏接管：**叠在主树之上，不卸载主树**。
  //
  // 曾经这里是提前 return（整棵主树被替换掉）——代价是聊天面板随之卸载，
  // 它的 11 路 bot-* 订阅一起注销：回复进行中切设置，那段时间后端广播的
  // 增量事件没有任何接收者（广播即焚、没有游标也没有回放），在途回复的
  // 流式过程就没了；execute-task / chat-open-session 这几路同理。
  // 主树活着 → 面板活着 → 订阅活着 → 流式不断。
  //
  // 叠层而不是「换掉」还顺带保住了主树的滚动位置与在途浮窗（任务编辑）。
  // inert：设置壳是模态，盖住期间主树不可聚焦/不可点（防串焦点）；
  // 它不暂停 JS 监听器——这正是我们要的（在途流式得继续收）。
  return (
    <AppsSessionProvider>
      <ErrorBoundary>
        <div
          className="flex h-screen overflow-hidden bg-[var(--bg)]"
          inert={view === "settings"}
        >
          {/* 左侧导航栏：新建(⌘N)/搜索(⌘K)/视图切换/底部设置——职能自顶部工具条迁入。
              宽度 import 自 navWidth（浮窗左缘要越过它，口径必须单源），
              省下的宽度原样转给聊天会话栏 */}
          <nav
            aria-label="主导航"
            style={{ width: NAV_W }}
            className="flex shrink-0 flex-col gap-1 border-r border-[var(--edge)] p-3"
          >
            <div className="mb-2 flex items-center gap-2 px-1 pt-1">
              <img
                src={mainLogo}
                alt="WMessage"
                className="h-6 w-6 shrink-0"
                draggable={false}
              />
              <h1 className="text-sm font-semibold text-[var(--t2)]">WMessage</h1>
            </div>
            <RailButton
              variant="action"
              icon={Plus}
              label="新建任务"
              kbd={KBD_NEW}
              onClick={addTask}
            />
            <RailButton
              variant="action"
              icon={Search}
              label="搜索"
              kbd={KBD_SEARCH}
              onClick={() => setPaletteOpen(true)}
            />
            <RailSection label="任务卡" />
            {NAV_ITEMS.map((item) => (
              <RailButton
                key={item.key}
                icon={item.icon}
                label={item.label}
                active={view === item.key}
                onClick={() => setView(item.key)}
              />
            ))}
            <RailSection label="Agent能力" />
            {AGENT_ITEMS.map((item) => (
              <RailButton
                key={item.key}
                icon={item.icon}
                label={item.label}
                active={view === item.key}
                onClick={() => setView(item.key)}
                badge={item.badge ? notifCount : 0}
              />
            ))}
            <div className="flex-1" />
            <RailButton
              icon={SettingsIcon}
              label="设置"
              onClick={() => {
                setSettingsSection(undefined);
                setView("settings");
              }}
            />
          </nav>
          <main ref={mainRef} className="app-scroll min-w-0 flex-1 overflow-y-auto p-6">
            {view === "home" ? (
              <HomePage
                tasks={visibleTasks}
                scrollRef={mainRef}
                onNavigate={setView}
                onOpenTask={jumpToTask}
              />
            ) : view === "board" ? (
              <TaskTimelinePage
                tasks={visibleTasks}
                onNewTask={addTask}
                onUpdate={updateTask}
                onSetColumn={setTaskColumn}
                onOpenTask={jumpToTaskId}
                onOpenArchived={jumpToArchive}
              />
            ) : view === "schedule" ? (
              <SchedulePage onOpenChat={openChat} />
            ) : view === "activity" ? (
              <ActivityPage onOpenChat={openChat} />
            ) : view === "graph" ? (
              <GraphPage
                tasks={tasks}
                onOpenTask={jumpToTask}
                onPatchTask={updateTask}
              />
            ) : view === "archive" ? (
              <ArchivePage
                tasks={visibleTasks}
                onUpdate={updateTask}
                onDelete={deleteTask}
                onOpenSubtaskCard={jumpToTaskId}
                highlightTaskId={archiveFocus}
                onClearHighlight={() => setArchiveFocus(null)}
              />
            ) : view === "workspace" ? (
              <WorkspacePage />
            ) : view === "apps" ? (
              <AppsPage
                key={appsFocus?.nonce ?? 0}
                initialAppId={appsFocus?.appId ?? null}
              />
            ) : view === "trash" ? (
              <TrashPage
                tasks={visibleTasks}
                onUpdate={updateTask}
                onDelete={hardDeleteTask}
                onOpenSubtaskCard={jumpToTaskId}
              />
            ) : view === "voice-records" ? (
              <VoiceRecordsPage
                focusSessionId={voiceRecordsFocus?.sessionId ?? null}
                focusNonce={voiceRecordsFocus?.nonce ?? 0}
              />
            ) : view === "notifications" ? (
              <NotificationsPage />
            ) : null}
            {/* 聊天常挂载：execute-task / chat-open-session / chat-focus-session /
                subagent-finished 全靠组件内监听器驱动，条件挂载会让切走页面期间的
                事件无处可去（挂件时代的「折叠不丢聊天」诉求，同解）。
                切视图只切可见性，messages 与监听器全程存活。 */}
            <div className={view === "chat" ? "h-full" : "hidden"}>
              <ChatPanel
                enabled={botOn}
                tasks={openTasks}
                onUpdateTask={updateTask}
                escBlocked={paletteOpen}
              />
            </div>
            {/* 全局确认弹窗 */}
            <ConfirmMap />
            {/* 应用内错误弹窗宿主（批 4：接管 errorHandler，替代原生 alert/confirm） */}
            <ErrorDialogHost />
          </main>
          {/* 画中画小窗：常驻会话浮在任意页面右下角（会话事件由 Provider 跨页维持） */}
          <AppPipWindow
            onOpenApp={(appId) => {
              setView("apps");
              setAppsFocus((prev) => ({
                appId,
                nonce: (prev?.nonce ?? 0) + 1,
              }));
            }}
          />
          {/* 全局任务编辑浮窗：任何页面上层滑出（新建/编辑统一入口） */}
          {editor && editorTask && (
            <TaskEditorOverlay
              task={editorTask}
              autoFocusTitle={editor.autoFocus}
              closing={editor.closing}
              onClosed={dismissEditor}
              onClose={closeEditor}
              onDiscard={discardEditor}
              onUpdate={(patch) => updateTask(editorTask.id, patch)}
              onSetColumn={(col) => setTaskColumn(editorTask.id, col)}
              onDelete={() => {
                closeEditor();
                deleteTask(editorTask.id);
              }}
              onCreateSubtaskCard={(subId, title) =>
                createSubtaskCard(editorTask.id, subId, title)
              }
              onOpenTask={jumpToTaskId}
              onDeleteSubtask={(subId) => deleteSubtaskRow(editorTask.id, subId)}
              escBlocked={paletteOpen}
            />
          )}
          {paletteOpen && view !== "settings" && (
            <CommandPalette
              onClose={() => setPaletteOpen(false)}
              tasks={visibleTasks}
              onJumpTask={jumpToTask}
              onJumpSession={jumpToSession}
            />
          )}
        </div>
      </ErrorBoundary>
      {/* 设置壳：叠在主树之上（z-[60] > 任务浮窗 z-40）。自带返回与分类导航，
          外观与「全屏接管」一致；差别只是主树没被卸载。 */}
      {view === "settings" && (
        <ErrorBoundary>
          <div className="fixed inset-0 z-[60] overflow-hidden bg-[var(--bg)]">
            <SettingsPage
              key={settingsSection ?? "default"}
              initialSection={settingsSection}
              theme={theme}
              onThemeChange={setTheme}
              onExportTasks={exportTasks}
              onImportTasks={importTasks}
              onExportWorkspace={exportWorkspace}
              onImportWorkspace={importWorkspace}
              onBack={() => setView(lastViewRef.current)}
            />
            {/* 命令面板在设置壳内渲染（z-50 在本层上下文里，压得住设置页）；
                主树那一份此时不渲染，避免同开两个面板 */}
            {paletteOpen && (
              <CommandPalette
                onClose={() => setPaletteOpen(false)}
                tasks={visibleTasks}
                onJumpTask={jumpToTask}
                onJumpSession={jumpToSession}
              />
            )}
          </div>
        </ErrorBoundary>
      )}
    </AppsSessionProvider>
  );
}

export default App;
