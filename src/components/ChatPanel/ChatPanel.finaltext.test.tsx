// 回灌轮次的终稿兜底：后端终稿落库恒在终态事件之后，前端读历史可能先读到
// 「只有用户消息、没有 assistant 终稿」的半截状态。
//
// 本文件钉两件事：
// ①终态事件消费后，终稿行的 bot-msg-upserted 事件仍能把终稿补上
//   （整段 reload 兜底路径）——终稿不会「永久缺失」；
// ②补不上时（事件没来 / 来得更晚），前端的重试窗口必须够长，
//   不该在 1.8s 就放弃。
import { describe, it, expect, vi, beforeEach } from "vitest";
import { chatDefaultInvoke } from "../../test/chatTestMocks";
import { render, screen, waitFor, act } from "@testing-library/react";
import { ChatPanel } from "./ChatPanel";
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

/** 用户消息行（终稿未落库时历史里只有它） */
const USER_ROW = {
  msgId: "u1",
  role: "user",
  content: "我刚问的那句话",
  refsJson: null,
  thinking: null,
  toolsJson: null,
  turnStatus: null,
  fileChangesJson: null,
  traceId: null,
};
/** 终稿行（后端落库后广播 upsert） */
const FINAL_ROW = {
  msgId: "a1",
  role: "assistant",
  content: "机器人答的内容",
  refsJson: null,
  thinking: null,
  toolsJson: null,
  turnStatus: "completed",
  fileChangesJson: null,
  traceId: null,
};

beforeEach(() => {
  mocks.invokeMock.mockClear();
  mocks.listenMock.mockClear();
  for (const k of Object.keys(mocks.listeners)) delete mocks.listeners[k];
  localStorage.clear();
});

describe("回灌轮次的终稿兜底", () => {
  it("终态事件消费后，终稿行的 upsert 事件仍能把终稿补上", async () => {
    // 库里还没终稿（后端正在写）→ 先只返回用户行
    let finalWritten = false;
    mocks.invokeMock.mockImplementation(
      async (cmd: string, args?: Record<string, unknown>) => {
        if (cmd === "bot_sessions_load") return [{ id: "s1", title: "默认会话" }];
        if (cmd === "bot_history_load") {
          return finalWritten ? [USER_ROW, FINAL_ROW] : [USER_ROW];
        }
        if (cmd === "bot_history_load_page") {
          const rows = finalWritten ? [USER_ROW, FINAL_ROW] : [USER_ROW];
          return {
            rows,
            hasMore: false,
            oldestOrd: rows.length,
          };
        }
        void args;
        return chatDefaultInvoke(cmd);
      },
    );
    render(<ChatPanel {...defaultProps} />);
    // 先只看到用户消息
    expect(await screen.findByText("我刚问的那句话")).toBeInTheDocument();
    expect(screen.queryByText("机器人答的内容")).toBeNull();
    // 后端落库后广播终稿行 → 前端补上（终态事件已消费，全靠这条事件兜底）
    finalWritten = true;
    await act(async () => {
      for (const cb of mocks.listeners["bot-msg-upserted"] ?? []) {
        cb({ payload: { sessionId: "s1", ...FINAL_ROW } });
      }
    });
    await waitFor(() => {
      expect(screen.getByText("机器人答的内容")).toBeInTheDocument();
    });
  });

  it("终稿迟迟不来时重试窗口够长（不得 1.8s 就放弃）", async () => {
    // 库里的终稿在 4s 后才出现——超出旧的 1.8s 窗口，
    // 但前端仍应自己补上（不依赖 upsert 事件）
    const t0 = Date.now();
    let finalWritten = false;
    mocks.invokeMock.mockImplementation(
      async (cmd: string, args?: Record<string, unknown>) => {
        if (cmd === "bot_sessions_load") return [{ id: "s1", title: "默认会话" }];
        if (cmd === "bot_history_load") {
          if (!finalWritten && Date.now() - t0 > 4000) finalWritten = true;
          return finalWritten ? [USER_ROW, FINAL_ROW] : [USER_ROW];
        }
        if (cmd === "bot_history_load_page") {
          if (!finalWritten && Date.now() - t0 > 4000) finalWritten = true;
          const rows = finalWritten ? [USER_ROW, FINAL_ROW] : [USER_ROW];
          return {
            rows,
            hasMore: false,
            oldestOrd: rows.length,
          };
        }
        void args;
        return chatDefaultInvoke(cmd);
      },
    );
    render(<ChatPanel {...defaultProps} />);
    expect(await screen.findByText("我刚问的那句话")).toBeInTheDocument();
    // 前端自己重试到终稿落库为止（4s > 旧的 1.8s 窗口）
    await waitFor(
      () => {
        expect(screen.getByText("机器人答的内容")).toBeInTheDocument();
      },
      { timeout: 8000 },
    );
  });
});
