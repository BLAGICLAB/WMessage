// 设置页叠层（K-20）的收尾路径：流式中切设置，回复在叠层背后跑完，
// 返回聊天页后过程（思考/工具）与最终正文完整留在原会话。
import { describe, it, expect, vi, beforeEach } from "vitest";
import { act, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import App from "./App";
import { stubScrollNoop } from "./test/scrollNoop";
import * as streamState from "./components/ChatPanel/streamState";
import type { Task } from "./types";

stubScrollNoop();

const mocks = vi.hoisted(() => ({
  invokeMock: vi.fn(),
  listenMock: vi.fn(),
}));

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

const FIXTURE: Task = {
  id: "fx1",
  title: "夹具任务·甲",
  column: "todo",
  order: 0,
  updatedAt: 1,
};

const defaultInvoke = async (cmd: string) => {
  if (cmd === "db_load") return [FIXTURE];
  if (cmd === "workspace_load") return [];
  if (cmd === "tasks_export") return 3;
  return null;
};

beforeEach(() => {
  localStorage.clear();
  streamState.resetAll();
  mocks.listenMock.mockReset();
  mocks.invokeMock.mockReset();
  mocks.invokeMock.mockImplementation(defaultInvoke);
});

describe("设置页叠层：流式收尾与返回", () => {
  it("流式中切设置：回复收尾后返回聊天页，过程与最终正文完整在原会话", async () => {
    const user = userEvent.setup();
    const handlers: Record<
      string,
      (e: { payload: Record<string, unknown> }) => void
    > = {};
    mocks.listenMock.mockImplementation(async (event: string, cb: unknown) => {
      handlers[event] = cb as (e: { payload: Record<string, unknown> }) => void;
      return () => {};
    });
    let resolveChat: ((v: { text: string }) => void) | null = null;
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "bot_get_enabled") return true;
      if (cmd === "bot_sessions_load")
        return [{ id: "s1", title: "默认会话" }];
      if (cmd === "bot_history_load") return [];
      if (cmd === "bot_history_load_page")
        return { rows: [], hasMore: false, oldestOrd: null };
      if (cmd === "bot_get_config")
        return { baseUrl: "", model: "", hasApiKey: false };
      if (cmd === "bot_chat")
        return new Promise<{ text: string }>((resolve) => {
          resolveChat = resolve;
        });
      return defaultInvoke(cmd);
    });
    const fire = async (event: string, payload: Record<string, unknown>) => {
      await act(async () => {
        handlers[event]?.({ payload: { sessionId: "s1", ...payload } });
      });
    };
    render(<App />);
    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith("db_load");
    });
    await user.click(screen.getByRole("button", { name: "聊天" }));
    const input = await screen.findByPlaceholderText(/和机器人说点什么/);
    await user.type(input, "生成完整回复");
    await user.keyboard("{Enter}");
    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith("bot_chat", expect.anything());
      expect(handlers["bot-chat-delta"]).toBeDefined();
    });
    await fire("bot-think-delta", { text: "先梳理步骤", seq: 1 });
    await fire("bot-tool", { id: "t1", name: "执行命令", seq: 2 });
    await fire("bot-tool-done", {
      id: "t1",
      name: "执行命令",
      args: "echo hi",
      result: "hi",
      ok: true,
      ms: 12,
      seq: 3,
    });
    await fire("bot-chat-delta", { text: "前半段", seq: 4 });
    await waitFor(() => {
      expect(screen.getByText("前半段")).toBeInTheDocument();
    });

    // 流式中切设置：主树仍在背后收流
    await user.click(screen.getByRole("button", { name: "设置" }));
    await screen.findByRole("complementary", { name: "设置分类" });
    await fire("bot-chat-delta", { text: "后半段", seq: 5 });
    await waitFor(() => {
      expect(screen.getByText("前半段后半段")).toBeInTheDocument();
    });
    // 终态 + 终稿行（后端聚合正文/思考/工具落库回显）
    await fire("bot-turn-status", { status: "completed", seq: 6 });
    await fire("bot-msg-upserted", {
      msgId: "a1",
      role: "assistant",
      content: "前半段后半段",
      refsJson: null,
      thinking: "先梳理步骤",
      toolsJson: JSON.stringify([
        {
          id: "t1",
          name: "执行命令",
          args: "echo hi",
          done: true,
          result: "hi",
          ok: true,
          ms: 12,
        },
      ]),
      fileChangesJson: null,
      turnStatus: "completed",
      traceId: null,
    });
    await act(async () => {
      resolveChat?.({ text: "前半段后半段" });
    });
    await waitFor(() => {
      expect(streamState.isInflight("s1")).toBe(false);
    });

    // 返回：回到聊天页，主树解除 inert
    await user.click(screen.getByRole("button", { name: "返回" }));
    expect(screen.getByRole("button", { name: "聊天" })).toHaveAttribute(
      "aria-current",
      "true",
    );
    const shell = document.querySelector("main")?.parentElement;
    expect(shell?.hasAttribute("inert")).toBe(false);
    // 最终正文完整在原会话里
    expect(screen.getByText("前半段后半段")).toBeInTheDocument();
    expect(
      screen.getByRole("heading", { level: 2, name: /默认会话/ }),
    ).toBeInTheDocument();
    // 过程没丢：思考过程与工具调用都在，可展开看明细
    await user.click(screen.getByRole("button", { name: /思考过程/ }));
    expect(screen.getByText("先梳理步骤")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: /调用工具 1\/1/ }));
    expect(screen.getAllByText(/执行命令/).length).toBeGreaterThan(0);
    expect(screen.queryByText(/正在思考/)).not.toBeInTheDocument();
  });

  it("vc-open-settings 事件：打开设置页并直接落到语音操控分区", async () => {
    const handlers: Record<string, (e: { payload: unknown }) => void> = {};
    mocks.listenMock.mockImplementation(
      async (event: string, cb: (e: { payload: unknown }) => void) => {
        handlers[event] = cb;
        return () => {};
      },
    );
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "bot_get_enabled") return false;
      if (cmd === "vc_get_enabled") return true;
      if (cmd === "vc_model_status")
        return {
          silero: true,
          sensevoice: true,
          sensevoiceTokens: true,
          ready: true,
        };
      if (cmd === "vc_mic_permission") return "granted";
      return defaultInvoke(cmd);
    });
    render(<App />);
    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith("db_load");
      expect(handlers["vc-open-settings"]).toBeDefined();
    });
    // 桌面胶囊点按：后端先 bring_main_to_front 再发事件
    await act(async () => {
      handlers["vc-open-settings"]({ payload: null });
    });
    await screen.findByRole("complementary", { name: "设置分类" });
    expect(await screen.findByText("开启语音操控")).toBeInTheDocument();
  });
});
