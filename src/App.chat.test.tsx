import { describe, it, expect, vi, beforeEach } from "vitest";
import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import App from "./App";
import { stubScrollNoop } from "./test/scrollNoop";
import * as streamState from "./components/ChatPanel/streamState";
import { COMPOSER_MIN_W, SESSION_RAIL_W } from "./components/ChatPanel/chatLayout";
import type { Task } from "./types";

stubScrollNoop();

const mocks = vi.hoisted(() => {
  const invokeMock = vi.fn();
  const listenMock = vi.fn();
  const askMock = vi.fn();
  const messageMock = vi.fn();
  return { invokeMock, listenMock, askMock, messageMock };
});

const FIXTURE: Task = {
  id: "fx1",
  title: "夹具任务·甲",
  column: "todo",
  order: 0,
  updatedAt: 1,
};

const defaultInvokeImpl = async (cmd: string) => {
  if (cmd === "db_load") return [FIXTURE];
  if (cmd === "db_upsert") return null;
  if (cmd === "db_delete") return null;
  if (cmd === "workspace_load") return [];
  if (cmd === "workspace_upsert") return null;
  if (cmd === "workspace_delete") return null;
  return null;
};
mocks.invokeMock.mockImplementation(defaultInvokeImpl);
mocks.listenMock.mockImplementation(async () => () => {});
mocks.askMock.mockResolvedValue(true);

vi.mock("@tauri-apps/api/core", () => ({
  invoke: mocks.invokeMock,
  convertFileSrc: vi.fn((p: string) => `tauri://localhost/${p}`),
}));
vi.mock("@tauri-apps/api/event", () => ({
  emit: vi.fn(async () => {}),
  listen: mocks.listenMock,
}));
vi.mock("@tauri-apps/plugin-dialog", () => ({
  open: vi.fn(async () => null),
  save: vi.fn(async () => null),
  ask: mocks.askMock,
  message: mocks.messageMock,
}));
vi.mock("@tauri-apps/plugin-opener", () => ({
  openPath: vi.fn(async () => {}),
  openUrl: vi.fn(async () => {}),
}));

beforeEach(() => {
  mocks.invokeMock.mockClear();
  mocks.invokeMock.mockImplementation(defaultInvokeImpl);
  mocks.listenMock.mockClear();
  mocks.listenMock.mockImplementation(async () => () => {});
  mocks.askMock.mockReset();
  mocks.askMock.mockResolvedValue(true);
  mocks.messageMock.mockClear();
  window.alert = vi.fn();
  streamState.resetAll();
  localStorage.clear();
});

/** 主导航里的按钮（按无障碍名定位，避免与页面内同名按钮撞车） */
const navButton = (name: string) =>
  within(screen.getByRole("navigation", { name: "主导航" })).getByRole(
    "button",
    { name },
  );

/** 聊天开启态的基础 invoke 表：会话/历史/配置就绪，右侧其他页有最小返回 */
const installChatInvoke = () => {
  const impl = async (cmd: string, _args?: unknown) => {
    if (cmd === "bot_get_enabled") return true;
    if (cmd === "bot_sessions_load")
      return [{ id: "s1", title: "默认会话", updatedAt: Date.now() }];
    if (cmd === "bot_history_load") return [];
    if (cmd === "bot_history_load_page")
      return { rows: [], hasMore: false, oldestOrd: null };
    if (cmd === "bot_get_config")
      return {
        baseUrl: "https://api.example.com/v1",
        model: "MiniMax-M3",
        apiProvider: "openai",
        modelsByProvider: { openai: [], anthropic: [] },
        activeModelId: { openai: null, anthropic: null },
      };
    if (cmd === "bot_chat") return { text: "机器人回复", taskRefs: [] };
    if (cmd === "schedule_overview" || cmd === "scheduled_job_finished")
      return [];
    if (cmd === "apps_list_active" || cmd === "apps_list_archived") return [];
    if (cmd === "trace_list") return [];
    if (cmd === "notifications_list" || cmd === "needs_attention_list")
      return [];
    if (cmd === "notifications_pending_count") return 0;
    return defaultInvokeImpl(cmd);
  };
  mocks.invokeMock.mockImplementation(impl);
  return impl;
};

describe("App 聊天入口与常挂载", () => {
  // 左导航分组：任务卡组（六项）在上，Agent能力组（聊天首位）在下，设置常驻底部。
  // 聊天与语音记录/定时/程序/活动/通知同级，不再挂在顶部工具条或独立挂件里。
  it("左导航分组：Agent能力组首项是聊天，与语音记录/定时/程序/活动/通知同级", async () => {
    render(<App />);
    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith("db_load");
    });
    const nav = screen.getByRole("navigation", { name: "主导航" });
    const labels = Array.from(nav.querySelectorAll("button")).map(
      (btn) =>
        btn.querySelector("span.min-w-0.flex-1")?.textContent?.trim() ?? "",
    );
    expect(labels).toEqual([
      "新建任务",
      "搜索",
      "首页",
      "任务",
      "图谱",
      "归档",
      "工作区",
      "回收站",
      "聊天",
      "语音记录",
      "定时",
      "程序",
      "活动",
      "通知",
      "设置",
    ]);
    const order = Array.from(nav.querySelectorAll("*"));
    const at = (el: Element) => order.indexOf(el);
    const taskGroup = within(nav).getByText("任务卡");
    const agentGroup = within(nav).getByText("Agent能力");
    expect(at(taskGroup)).toBeLessThan(
      at(within(nav).getByRole("button", { name: "首页" })),
    );
    expect(at(agentGroup)).toBeGreaterThan(
      at(within(nav).getByRole("button", { name: "回收站" })),
    );
    const chatBtn = within(nav).getByRole("button", { name: "聊天" });
    expect(at(agentGroup)).toBeLessThan(at(chatBtn));
    // 聊天图标是消息气泡（lucide MessageSquare）
    expect(chatBtn.querySelector("svg")).not.toBeNull();
    expect(chatBtn.querySelector("svg")?.getAttribute("class") ?? "").toContain(
      "message-square",
    );
    // Agent能力组六项同级且以聊天为首
    expect(labels.slice(labels.indexOf("聊天"), labels.indexOf("聊天") + 6)).toEqual(
      ["聊天", "语音记录", "定时", "程序", "活动", "通知"],
    );
  });

  // 点开聊天后它占满主内容区；切到定时/程序/活动/通知只切可见性，切回不留别页标题。
  it("点开聊天占满主内容区；切「定时/程序/活动/通知」再切回不残留别页内容", async () => {
    const user = userEvent.setup();
    installChatInvoke();
    render(<App />);
    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith("db_load");
    });
    const main = document.querySelector("main") as HTMLElement;
    const chatWrap = () =>
      screen
        .getByPlaceholderText(/和机器人说点什么/)
        .closest("main > div") as HTMLElement;
    // 启动默认首页：聊天常挂载但不可见
    expect(chatWrap().className).toBe("hidden");
    expect(screen.getByTestId("home-page")).toBeInTheDocument();

    await user.click(navButton("聊天"));
    await waitFor(() => expect(chatWrap().className).toBe("h-full"));
    // 聊天 wrapper 直接占满主内容区：首页等条件页已卸下，没有第二个页面容器
    expect(chatWrap().parentElement).toBe(main);
    expect(screen.queryByTestId("home-page")).toBeNull();
    expect(main.className).toContain("min-w-0");
    expect(main.className).toContain("flex-1");
    expect(
      Array.from(main.children).filter((el) => !el.classList.contains("hidden")),
    ).toHaveLength(1);
    // 主内容区外只有左导航一条常驻栏
    expect(main.parentElement?.querySelectorAll(":scope > nav")).toHaveLength(1);

    const pages: Array<[string, string]> = [
      ["定时", "定时"],
      ["程序", "程序"],
      ["活动", "执行活动"],
      ["通知", "通知"],
    ];
    for (const [navLabel, heading] of pages) {
      await user.click(navButton(navLabel));
      expect(
        await screen.findByRole("heading", { name: heading }),
      ).toBeInTheDocument();
      expect(chatWrap().className).toBe("hidden");
      await user.click(navButton("聊天"));
      await waitFor(() => expect(chatWrap().className).toBe("h-full"));
      // 切回后别页标题不残留，聊天仍占满主内容区
      expect(
        screen.queryByRole("heading", { name: heading }),
      ).not.toBeInTheDocument();
      expect(screen.queryByTestId("home-page")).toBeNull();
      expect(chatWrap().parentElement).toBe(main);
    }
  });

  // 最窄窗口不换行堆叠：jsdom 不做像素布局，这里钉结构与宽度来源；
  // 真实像素（会话栏 224px / 不堆叠）由实机截图量取。
  it("最窄窗口不堆叠：聊天根容器单行 flex、会话栏定宽 224，中栏保留最小宽度", async () => {
    const user = userEvent.setup();
    installChatInvoke();
    render(<App />);
    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith("db_load");
    });
    await user.click(navButton("聊天"));
    await screen.findByPlaceholderText(/和机器人说点什么/);
    window.innerWidth = 480;
    window.dispatchEvent(new Event("resize"));
    const aside = screen.getByRole("complementary", { name: "会话列表" });
    expect(SESSION_RAIL_W).toBe(224);
    expect(aside.style.width).toBe("224px");
    const wrapper = screen
      .getByPlaceholderText(/和机器人说点什么/)
      .closest("main > div") as HTMLElement;
    const root = wrapper.firstElementChild as HTMLElement;
    expect(root.className).toContain("flex");
    expect(root.className).not.toContain("flex-col");
    expect(root.className).not.toContain("flex-wrap");
    const middle = Array.from(root.children).find(
      (el) =>
        typeof el.className === "string" && el.className.includes("flex-[2]"),
    ) as HTMLElement | undefined;
    expect(middle).toBeTruthy();
    expect(middle?.style.minWidth).toBe(`${COMPOSER_MIN_W}px`);
    const main = document.querySelector("main") as HTMLElement;
    expect(main.className).toContain("min-w-0");
    expect(main.className).toContain("overflow-y-auto");
  });

  // 聊天常挂载：切走视图仅切换可见性（hidden ↔ h-full），不卸载面板、不注销监听、
  // 不丢输入草稿。否则切走期间的后端事件（execute-task / chat-open-session /
  // chat-focus-session / subagent-finished）会无处可去。
  it("聊天常挂载：切走只切可见性不卸载（节点与草稿存活、监听不注销）", async () => {
    const user = userEvent.setup();
    installChatInvoke();
    const unregistered: string[] = [];
    mocks.listenMock.mockImplementation(async (event: string) => () => {
      unregistered.push(event);
    });
    render(<App />);
    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith("db_load");
    });
    await user.click(navButton("聊天"));
    const input = await screen.findByPlaceholderText(/和机器人说点什么/);
    await user.type(input, "切走前写了一半");
    const chatWrap = () =>
      screen
        .getByPlaceholderText(/和机器人说点什么/)
        .closest("main > div") as HTMLElement;
    const rootBefore = chatWrap().firstElementChild as HTMLElement;
    const wrapBefore = chatWrap();

    await user.click(navButton("任务"));
    expect(chatWrap().className).toBe("hidden");
    // 同一 DOM 节点仍在：不是条件渲染重建
    expect(chatWrap()).toBe(wrapBefore);
    expect(chatWrap().firstElementChild).toBe(rootBefore);
    expect(screen.getByPlaceholderText(/和机器人说点什么/)).toBe(input);
    expect(input).toHaveValue("切走前写了一半");
    // 聊天面板的监听（11 路 bot-* + 子 agent 事件）全活着；其他页面自己的监听随页卸下无妨
    const chatEvents = (ev: string) =>
      ev.startsWith("bot-") ||
      ev === "subagent-finished" ||
      ev === "subagent-activity";
    expect(unregistered.filter(chatEvents)).toHaveLength(0);

    await user.click(navButton("聊天"));
    expect(chatWrap().className).toBe("h-full");
    expect(input).toHaveValue("切走前写了一半");
    expect(unregistered.filter(chatEvents)).toHaveLength(0);
  });

  // 切走期间子 agent 收尾（ChatPanel 隐藏但监听活着）→ 切回聊天展开右侧栏
  // 「子 Agent」工作面能看到终态行（不空、不永远转圈）。
  it("切走期间子 agent 收尾：切回聊天右侧栏「子 Agent」工作面见终态行", async () => {
    const user = userEvent.setup();
    const listeners: Record<
      string,
      Array<(e: { payload: unknown }) => void>
    > = {};
    mocks.listenMock.mockImplementation(async (event: string, cb: unknown) => {
      (listeners[event] ??= []).push(cb as (e: { payload: unknown }) => void);
      return () => {};
    });
    const base = installChatInvoke();
    let finished = false;
    mocks.invokeMock.mockImplementation(async (cmd: string, args?: unknown) => {
      if (cmd === "bot_history_load")
        return [
          { msgId: "m1", role: "assistant", content: "已派发", refsJson: null },
        ];
      if (cmd === "bot_history_load_page")
        return {
          rows: [
            { msgId: "m1", role: "assistant", content: "已派发", refsJson: null },
          ],
          hasMore: false,
          oldestOrd: 0,
        };
      if (cmd === "list_subagents")
        return finished
          ? [
              {
                id: "sa_1",
                status: "succeeded",
                objective: "整理周报",
                startedAt: 1_700_000_000_000,
                finishedAt: 1_700_000_010_000,
              },
            ]
          : [{ id: "sa_1", status: "running", objective: "整理周报" }];
      return base(cmd, args);
    });
    render(<App />);
    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith("db_load");
    });
    await user.click(navButton("聊天"));
    await screen.findByPlaceholderText(/和机器人说点什么/);
    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith("list_subagents", {
        sessionId: "s1",
        limit: 20,
      });
    });
    expect(await screen.findByText("1 个执行中")).toBeInTheDocument();

    // 切走：聊天区隐藏，监听仍在
    await user.click(navButton("任务"));
    const chatWrap = screen
      .getByPlaceholderText(/和机器人说点什么/)
      .closest("main > div") as HTMLElement;
    expect(chatWrap.className).toBe("hidden");
    const callsBefore = mocks.invokeMock.mock.calls.filter(
      (c) => c[0] === "list_subagents",
    ).length;
    finished = true;
    await act(async () => {
      for (const cb of listeners["subagent-finished"] ?? []) {
        cb({
          payload: {
            subagentId: "sa_1",
            parentSessionId: "s1",
            status: "succeeded",
            summary: "周报已出",
          },
        });
      }
    });
    await waitFor(() => {
      const callsAfter = mocks.invokeMock.mock.calls.filter(
        (c) => c[0] === "list_subagents",
      ).length;
      expect(callsAfter).toBeGreaterThan(callsBefore);
    });

    // 切回并打开右侧栏的子 Agent 工作面
    await user.click(navButton("聊天"));
    await user.click(screen.getByRole("button", { name: "展开右侧栏" }));
    const ctx = within(
      await screen.findByRole("complementary", { name: "上下文侧栏" }),
    );
    await user.click(ctx.getByRole("button", { name: /子 Agent/ }));
    const row = await waitFor(() => ctx.getByTitle("整理周报"));
    expect(row.querySelector("svg")).not.toBeNull();
    // 终态用 Bot 图标而不是转圈 Loader2（wmsg-activity），也没有「N 个执行中」
    expect(row.querySelector("svg.wmsg-activity")).toBeNull();
    expect(ctx.queryByText(/个执行中/)).toBeNull();
    expect(screen.queryByText("1 个执行中")).toBeNull();
  });

  // 机器人总开关关闭时聊天页不发可用交互，也不发任何会话/历史/发送命令；
  // bot-changed 广播打开后无需重启即恢复会话加载与发送能力。
  it("机器人总开关：关闭时不发对外命令，bot-changed 广播开启后无需重启即恢复", async () => {
    const user = userEvent.setup();
    const listeners: Record<
      string,
      Array<(e: { payload: unknown }) => void>
    > = {};
    mocks.listenMock.mockImplementation(async (event: string, cb: unknown) => {
      (listeners[event] ??= []).push(cb as (e: { payload: unknown }) => void);
      return () => {};
    });
    const base = installChatInvoke();
    mocks.invokeMock.mockImplementation(async (cmd: string, args?: unknown) => {
      if (cmd === "bot_get_enabled") return false;
      return base(cmd, args);
    });
    render(<App />);
    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith("db_load");
    });
    await user.click(navButton("聊天"));
    const disabledInput = await screen.findByPlaceholderText(
      "机器人已关闭，到设置页开启后才能对话",
    );
    expect(disabledInput).toBeDisabled();
    expect(screen.getByText(/机器人已关闭：输入与发送不可用/)).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "发送" })).toBeDisabled();
    expect(
      screen.getByRole("button", { name: "添加文件或图片" }),
    ).toBeDisabled();
    await user.click(screen.getByRole("button", { name: "发送" }));
    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith("bot_get_enabled");
    });
    const forbidden = [
      "bot_sessions_load",
      "bot_history_load",
      "bot_history_load_page",
      "bot_chat",
      "bot_history_save",
      "bot_history_clear",
      "bot_session_create",
    ];
    expect(
      mocks.invokeMock.mock.calls.filter((c) =>
        forbidden.includes(c[0] as string),
      ),
    ).toHaveLength(0);

    await act(async () => {
      for (const cb of listeners["bot-changed"] ?? []) {
        cb({ payload: true });
      }
    });
    const input = await screen.findByPlaceholderText(/和机器人说点什么/);
    expect(input).toBeEnabled();
    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith("bot_sessions_load");
    });
    expect(screen.getAllByText("默认会话").length).toBeGreaterThan(0);
    await user.type(input, "开关开了吗");
    await user.keyboard("{Enter}");
    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith(
        "bot_chat",
        expect.objectContaining({ sessionId: "s1", content: "开关开了吗" }),
      );
    });
  });
});
