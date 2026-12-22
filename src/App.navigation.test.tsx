// 主窗口导航与命令面板的 App 级集成：11 个入口逐个切换（整页替换不残页）
// 与 ⌘K 过滤后回车跳转目标页。组件级细节分别在 CommandPalette.test 与各页测试里。
import { describe, it, expect, vi, beforeEach } from "vitest";
import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import App from "./App";
import { stubScrollNoop } from "./test/scrollNoop";
import * as streamState from "./components/ChatPanel/streamState";
import type { Task } from "./types";

stubScrollNoop();

const mocks = vi.hoisted(() => ({
  invokeMock: vi.fn(),
  listenMock: vi.fn(),
  emitMock: vi.fn(),
}));

vi.mock("@tauri-apps/api/core", () => ({
  invoke: mocks.invokeMock,
  convertFileSrc: vi.fn((p: string) => `tauri://localhost/${p}`),
}));

vi.mock("@tauri-apps/api/event", () => ({
  emit: mocks.emitMock,
  listen: mocks.listenMock,
}));

vi.mock("@tauri-apps/plugin-dialog", () => ({
  open: vi.fn(async () => null),
  save: vi.fn(async () => null),
  ask: vi.fn(async () => true),
  message: vi.fn(async () => null),
}));

vi.mock("@tauri-apps/plugin-opener", () => ({
  openPath: vi.fn(async () => {}),
  openUrl: vi.fn(async () => {}),
}));

vi.mock("./components/GraphPage/GraphCanvas", () => ({
  default: () => <div data-testid="graph-canvas" />,
}));

const FIXTURE_TITLE = "夹具任务·甲";
const FIXTURE: Task = {
  id: "fx1",
  title: FIXTURE_TITLE,
  column: "todo",
  order: 0,
  updatedAt: 1,
};

const defaultInvoke = async (cmd: string) => {
  if (cmd === "db_load") return [FIXTURE];
  if (cmd === "db_upsert") return null;
  if (cmd === "db_delete") return null;
  if (cmd === "workspace_load") return [];
  if (cmd === "workspace_upsert") return null;
  if (cmd === "workspace_delete") return null;
  if (cmd === "tasks_export") return 3;
  return null;
};

beforeEach(() => {
  localStorage.clear();
  streamState.resetAll();
  mocks.listenMock.mockReset();
  mocks.listenMock.mockImplementation(async () => () => {});
  mocks.emitMock.mockReset();
  mocks.emitMock.mockImplementation(async () => {});
  mocks.invokeMock.mockReset();
  mocks.invokeMock.mockImplementation(defaultInvoke);
});

describe("主窗口导航", () => {
  it("十一个导航入口逐个可切：主内容区整体换成该页，无半屏残留或两页叠放", async () => {
    const user = userEvent.setup();
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "trace_list") return [];
      if (cmd === "notifications_list") return [];
      if (cmd === "notifications_pending_count") return 0;
      if (cmd === "needs_attention_list") return [];
      if (cmd === "apps_list_active") return [];
      if (cmd === "apps_list_archived") return [];
      if (cmd === "schedule_overview") return [];
      if (cmd === "scheduled_job_finished") return [];
      if (cmd === "tag_similar_pairs") return [];
      if (cmd === "people_list") return [];
      if (cmd === "bot_sessions_load")
        return [{ id: "s1", title: "默认会话" }];
      if (cmd === "bot_history_load") return [];
      if (cmd === "bot_history_load_page")
        return { rows: [], hasMore: false, oldestOrd: null };
      if (cmd === "bot_stream_replay")
        return { events: [], lastSeq: 0, truncated: false, inflight: false };
      if (cmd === "bot_inflight_list") return [];
      if (cmd === "bot_get_enabled") return true;
      if (cmd === "bot_get_config")
        return { baseUrl: "", model: "", hasApiKey: false };
      return defaultInvoke(cmd);
    });
    render(<App />);
    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith("db_load");
    });
    const nav = screen.getByRole("navigation", { name: "主导航" });
    const chatWrapper = () =>
      screen
        .getByPlaceholderText(/和机器人说点什么|机器人已关闭/)
        .closest("main > div") as HTMLElement | null;
    const markers = () => ({
      home: screen.queryByTestId("home-page"),
      board: screen.queryByLabelText("任务池"),
      graph: screen.queryByTestId("graph-page"),
      archive: screen.queryByText("暂无归档内容"),
      workspace: screen.queryByText("+ 新建工作区"),
      trash: screen.queryByText(/暂无回收站内容|回收站是空的/),
      schedule: screen.queryByRole("heading", { name: "定时" }),
      apps: screen.queryByRole("heading", { name: "程序" }),
      activity: screen.queryByRole("heading", { name: "执行活动" }),
      notifications: screen.queryByRole("heading", { level: 1, name: "通知" }),
    });
    type Key = keyof ReturnType<typeof markers>;
    const entries: Array<{ label: string; key: Key | "chat" }> = [
      { label: "首页", key: "home" },
      { label: "任务", key: "board" },
      { label: "图谱", key: "graph" },
      { label: "归档", key: "archive" },
      { label: "工作区", key: "workspace" },
      { label: "回收站", key: "trash" },
      { label: "聊天", key: "chat" },
      { label: "定时", key: "schedule" },
      { label: "程序", key: "apps" },
      { label: "活动", key: "activity" },
      { label: "通知", key: "notifications" },
    ];
    for (const { label, key } of entries) {
      // 逐个入口顺序点击（每次切换依赖上一次的 DOM 落定）
      // oxlint-disable-next-line eslint/no-await-in-loop
      await user.click(within(nav).getByRole("button", { name: label }));
      // oxlint-disable-next-line eslint/no-await-in-loop
      await waitFor(() => {
        expect(within(nav).getByRole("button", { name: label })).toHaveAttribute(
          "aria-current",
          "true",
        );
      });
      const present = markers();
      for (const [k, el] of Object.entries(present)) {
        if (k === key) expect(el, `${label} 页应有自身标记`).not.toBeNull();
        else expect(el, `${label} 页不应残留 ${k} 页`).toBeNull();
      }
      // 聊天面板常挂载但按视图切换可见性：只有聊天页显形
      expect(chatWrapper()?.className).toBe(key === "chat" ? "h-full" : "hidden");
    }
  });

  it("⌘K 命令面板：输入关键字只留匹配项，回车关闭面板并跳到目标页", async () => {
    const user = userEvent.setup();
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "bot_sessions_load")
        return [{ id: "s1", title: "机器人闲聊" }];
      if (cmd === "bot_history_load") return [];
      if (cmd === "bot_history_load_page")
        return { rows: [], hasMore: false, oldestOrd: null };
      if (cmd === "bot_stream_replay")
        return { events: [], lastSeq: 0, truncated: false, inflight: false };
      if (cmd === "bot_inflight_list") return [];
      if (cmd === "bot_get_enabled") return true;
      if (cmd === "bot_get_config")
        return { baseUrl: "", model: "", hasApiKey: false };
      return defaultInvoke(cmd);
    });
    render(<App />);
    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith("db_load");
    });
    await user.keyboard("{Meta>}k{/Meta}");
    const palette = await screen.findByRole("dialog", {
      name: "搜索任务与会话",
    });
    const input = within(palette).getByLabelText("搜索关键词");
    await user.type(input, "机器人");
    const sessionRow = await within(palette).findByText("机器人闲聊");
    expect(sessionRow).toBeInTheDocument();
    expect(within(palette).queryByText(FIXTURE_TITLE)).not.toBeInTheDocument();
    await user.keyboard("{Enter}");
    await waitFor(() => {
      expect(
        screen.queryByRole("dialog", { name: "搜索任务与会话" }),
      ).not.toBeInTheDocument();
    });
    expect(screen.getByRole("button", { name: "聊天" })).toHaveAttribute(
      "aria-current",
      "true",
    );
    expect(
      screen
        .getByPlaceholderText(/和机器人说点什么|机器人已关闭/)
        .closest("main > div")
        ?.className,
    ).toBe("h-full");
    expect(mocks.emitMock).toHaveBeenCalledWith("chat-focus-session", {
      sessionId: "s1",
    });
  });
});
