// 刷新后的落点：回到「上次停留的会话」，而不是「最近更新的会话」。
//
// 场景：用户在会话 A 里工作，会话 B 因另一条链路（子 agent 汇报轮 / 定时
// 作业 / API 写入）被更新过 → 刷新 → 旧实现落点跳到 B，A 里的上下文全不对。
import { describe, it, expect, vi, beforeEach } from "vitest";
import { chatDefaultInvoke } from "../../test/chatTestMocks";
import { render, screen, waitFor } from "@testing-library/react";
import { ChatPanel } from "./ChatPanel";
import { PAGE_SIZE } from "./historyPager";
import { LAST_SESSION_KEY } from "./lastSession";
import { stubScrollNoop } from "../../test/scrollNoop";

// ChatPanel 自动滚动依赖 jsdom 未实现的 scrollTo/scrollIntoView（scoped noop）
stubScrollNoop();

const mocks = vi.hoisted(() => ({
  invokeMock: vi.fn(),
  listenMock: vi.fn(),
  emitMock: vi.fn(),
}));
mocks.listenMock.mockImplementation(async () => () => {});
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

/** 列表按 updated_at 倒序（后端口径）：s2 最近更新、s1 较早 */
function mockTwoSessions() {
  mocks.invokeMock.mockImplementation(
    async (cmd: string, args?: Record<string, unknown>) => {
      if (cmd === "bot_sessions_load")
        return [
          { id: "s2", title: "最近更新" },
          { id: "s1", title: "上次停留" },
        ];
      if (cmd === "bot_history_load") return [];
      if (cmd === "bot_history_load_page")
        return { rows: [], hasMore: false, oldestOrd: null };
      void args;
      return chatDefaultInvoke(cmd);
    },
  );
}

beforeEach(() => {
  mocks.invokeMock.mockClear();
  localStorage.clear();
});

describe("刷新后的落点", () => {
  it("回到上次停留的会话（不是最近更新的那个）", async () => {
    mockTwoSessions();
    // 上次停在 s1（用户离开时所在的会话）
    localStorage.setItem(LAST_SESSION_KEY, "s1");
    render(<ChatPanel {...defaultProps} />);
    await screen.findAllByText("最近更新");
    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith("bot_history_load_page", {
        sessionId: "s1",
        limit: PAGE_SIZE,
        beforeOrd: null,
      });
    });
  });

  it("上次停留的会话已不在列表里（删过 / 换设备）→ 回退最近更新的", async () => {
    mockTwoSessions();
    localStorage.setItem(LAST_SESSION_KEY, "s-deleted");
    render(<ChatPanel {...defaultProps} />);
    await screen.findAllByText("最近更新");
    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith("bot_history_load_page", {
        sessionId: "s2",
        limit: PAGE_SIZE,
        beforeOrd: null,
      });
    });
  });

  it("落点 id 落进 localStorage（下次刷新据此回到同一处）", async () => {
    mockTwoSessions();
    localStorage.setItem(LAST_SESSION_KEY, "s1");
    render(<ChatPanel {...defaultProps} />);
    await screen.findAllByText("最近更新");
    await waitFor(() => {
      expect(localStorage.getItem(LAST_SESSION_KEY)).toBe("s1");
    });
  });
});
