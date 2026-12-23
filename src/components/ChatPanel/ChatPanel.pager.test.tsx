// 「加载更早」分页专测：按游标翻页、预插顺序、按钮显隐、失败复位与切会话
// 后过期页丢弃。这些分支在 useChatHistory.loadOlder 里，只靠首屏用例覆盖不到。
import { describe, it, expect, vi, beforeEach } from "vitest";
import { chatDefaultInvoke } from "../../test/chatTestMocks";
import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { ChatPanel } from "./ChatPanel";
import { getPagerState, PAGE_SIZE, setPagerState } from "./historyPager";
import { stubScrollNoop } from "../../test/scrollNoop";

stubScrollNoop();

const mocks = vi.hoisted(() => ({
  invokeMock: vi.fn(),
  listenMock: vi.fn(),
  emitMock: vi.fn(),
  listeners: {} as Record<
    string,
    Array<(e: { payload: Record<string, unknown> }) => void>
  >,
}));
mocks.listenMock.mockImplementation(
  async (event: string, cb: (e: { payload: Record<string, unknown> }) => void) => {
    (mocks.listeners[event] ??= []).push(cb);
    return () => {};
  },
);
mocks.emitMock.mockImplementation(async () => {});

vi.mock("@tauri-apps/api/core", () => ({
  invoke: mocks.invokeMock,
  convertFileSrc: vi.fn((p: string) => `tauri://localhost/${p}`),
}));
vi.mock("@tauri-apps/api/event", () => ({
  emit: mocks.emitMock,
  listen: mocks.listenMock,
}));
vi.mock("@tauri-apps/api/window", () => ({
  getCurrentWindow: () => ({
    onDragDropEvent: async () => () => {},
    scaleFactor: async () => 1,
  }),
}));
vi.mock("@tauri-apps/plugin-opener", () => ({
  openUrl: vi.fn(async () => {}),
}));
vi.mock("@tauri-apps/plugin-dialog", () => ({
  ask: vi.fn(async () => true),
}));

const defaultProps = { enabled: true, tasks: [], onUpdateTask: () => {} };

function row(msgId: string, role: string, content: string) {
  return {
    msgId,
    role,
    content,
    refsJson: null,
    thinking: null,
    toolsJson: null,
    turnStatus: role === "assistant" ? "completed" : null,
    fileChangesJson: null,
    traceId: null,
  };
}

beforeEach(() => {
  mocks.invokeMock.mockReset();
  mocks.listenMock.mockClear();
  mocks.emitMock.mockClear();
  for (const k of Object.keys(mocks.listeners)) delete mocks.listeners[k];
  localStorage.clear();
  setPagerState({ sid: null, oldestOrd: null, hasMore: false, loading: false });
});

describe("聊天历史加载更早", () => {
  it("点击加载更早：带游标翻页并把旧消息预插到首屏前面", async () => {
    mocks.invokeMock.mockImplementation(
      async (cmd: string, args?: Record<string, unknown>) => {
        if (cmd === "bot_sessions_load")
          return [{ id: "s1", title: "长会话" }];
        if (cmd === "bot_history_load_page") {
          if ((args?.beforeOrd ?? null) === null)
            return {
              rows: [
                row("m3", "user", "最新问题"),
                row("m4", "assistant", "最新回答"),
              ],
              hasMore: true,
              oldestOrd: 5,
            };
          return {
            rows: [
              row("m1", "user", "更早的问题"),
              row("m2", "assistant", "更早的回答"),
            ],
            hasMore: false,
            oldestOrd: 1,
          };
        }
        void args;
        return chatDefaultInvoke(cmd);
      },
    );
    const { container } = render(<ChatPanel {...defaultProps} />);
    expect(await screen.findByText("最新回答")).toBeInTheDocument();
    const btn = await screen.findByRole("button", { name: "加载更早的消息" });
    fireEvent.click(btn);

    await waitFor(() =>
      expect(mocks.invokeMock).toHaveBeenCalledWith("bot_history_load_page", {
        sessionId: "s1",
        limit: PAGE_SIZE,
        beforeOrd: 5,
      }),
    );
    expect(await screen.findByText("更早的回答")).toBeInTheDocument();
    await waitFor(() => {
      const bubbles = Array.from(container.querySelectorAll(".chat-bubble")).map(
        (el) => el.textContent?.trim(),
      );
      expect(bubbles).toEqual(["更早的问题", "更早的回答", "最新问题", "最新回答"]);
    });
    expect(screen.queryByRole("button", { name: "加载更早的消息" })).toBeNull();
    expect(getPagerState()).toEqual({
      sid: "s1",
      oldestOrd: 1,
      hasMore: false,
      loading: false,
    });
  });

  it("翻页失败：loading 复位、按钮恢复可点，游标保留", async () => {
    let pageCalls = 0;
    let rejectOlder: ((e: unknown) => void) | undefined;
    mocks.invokeMock.mockImplementation(
      (cmd: string, args?: Record<string, unknown>) => {
        if (cmd === "bot_sessions_load")
          return Promise.resolve([{ id: "s1", title: "长会话" }]);
        if (cmd === "bot_history_load_page") {
          pageCalls += 1;
          if (pageCalls === 1)
            return Promise.resolve({
              rows: [row("m1", "assistant", "首屏回答")],
              hasMore: true,
              oldestOrd: 5,
            });
          return new Promise((_resolve, reject) => {
            rejectOlder = reject;
          });
        }
        void args;
        return chatDefaultInvoke(cmd);
      },
    );
    const errSpy = vi.spyOn(console, "error").mockImplementation(() => {});
    try {
      render(<ChatPanel {...defaultProps} />);
      expect(await screen.findByText("首屏回答")).toBeInTheDocument();
      fireEvent.click(
        await screen.findByRole("button", { name: "加载更早的消息" }),
      );
      await waitFor(() =>
        expect(screen.getByRole("button", { name: "加载中…" })).toBeDisabled(),
      );
      expect(getPagerState().loading).toBe(true);

      await act(async () => {
        rejectOlder?.(new Error("库读不了"));
        await Promise.resolve();
      });
      await waitFor(() => {
        const again = screen.getByRole("button", { name: "加载更早的消息" });
        expect(again).not.toBeDisabled();
      });
      expect(getPagerState()).toEqual({
        sid: "s1",
        oldestOrd: 5,
        hasMore: true,
        loading: false,
      });
    } finally {
      errSpy.mockRestore();
    }
  });

  it("翻页途中切走会话：过期页丢弃，不灌进新会话视图", async () => {
    let olderResolve: ((v: unknown) => void) | undefined;
    mocks.invokeMock.mockImplementation(
      (cmd: string, args?: Record<string, unknown>) => {
        if (cmd === "bot_sessions_load")
          return Promise.resolve([
            { id: "s1", title: "会话一" },
            { id: "s2", title: "会话二" },
          ]);
        if (cmd === "bot_history_load_page") {
          if (args?.sessionId === "s1" && (args?.beforeOrd ?? null) === null)
            return Promise.resolve({
              rows: [row("a1", "assistant", "会话一首屏")],
              hasMore: true,
              oldestOrd: 5,
            });
          if (args?.sessionId === "s1")
            return new Promise((resolve) => {
              olderResolve = resolve;
            });
          if (args?.sessionId === "s2")
            return Promise.resolve({
              rows: [row("b1", "assistant", "会话二内容")],
              hasMore: false,
              oldestOrd: 9,
            });
        }
        void args;
        return chatDefaultInvoke(cmd);
      },
    );
    render(<ChatPanel {...defaultProps} />);
    expect(await screen.findByText("会话一首屏")).toBeInTheDocument();
    fireEvent.click(
      await screen.findByRole("button", { name: "加载更早的消息" }),
    );
    await waitFor(() => expect(olderResolve).toBeDefined());
    await waitFor(() =>
      expect(mocks.listeners["chat-focus-session"]?.length ?? 0).toBeGreaterThan(0),
    );

    await act(async () => {
      for (const cb of mocks.listeners["chat-focus-session"] ?? []) {
        cb({ payload: { sessionId: "s2" } });
      }
    });
    expect(await screen.findByText("会话二内容")).toBeInTheDocument();

    await act(async () => {
      olderResolve?.({
        rows: [row("old1", "assistant", "会话一更早内容")],
        hasMore: false,
        oldestOrd: 1,
      });
      await Promise.resolve();
    });
    await waitFor(() =>
      expect(screen.queryByText("会话一更早内容")).toBeNull(),
    );
    expect(screen.getByText("会话二内容")).toBeInTheDocument();
    expect(getPagerState()).toEqual({
      sid: "s2",
      oldestOrd: 9,
      hasMore: false,
      loading: false,
    });
  });
});
