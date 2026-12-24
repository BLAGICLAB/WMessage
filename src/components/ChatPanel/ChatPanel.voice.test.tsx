// 语音转录直发：vc-transcript-ready 事件在组件挂载时订阅一次，handler 若
// 捕获首次渲染的 sendText 闭包，sessionId 恒为空 → 只弹「先打开一个聊天会话」
// 不发送。回归：挂载后选好会话再收到转录事件，必须按当前会话发出 bot_chat，
// 并把 accepted / rejected / failed 回执发给浮窗完成握手。
import { describe, it, expect, vi, beforeEach } from "vitest";
import { chatDefaultInvoke } from "../../test/chatTestMocks";
import { render, screen, waitFor } from "@testing-library/react";
import { ChatPanel } from "./ChatPanel";
import { stubScrollNoop } from "../../test/scrollNoop";
import * as streamState from "./streamState";

stubScrollNoop();

const mocks = vi.hoisted(() => ({
  invokeMock: vi.fn(),
  listenMock: vi.fn(),
  emitMock: vi.fn(),
  emitToMock: vi.fn(),
  handlers: new Map<string, (e: { payload: unknown }) => void>(),
}));
mocks.listenMock.mockImplementation(
  async (event: string, cb: (e: { payload: unknown }) => void) => {
    mocks.handlers.set(event, cb);
    return () => {
      mocks.handlers.delete(event);
    };
  },
);
mocks.emitMock.mockImplementation(async () => {});
mocks.emitToMock.mockImplementation(async () => {});

vi.mock("@tauri-apps/api/core", () => ({
  invoke: mocks.invokeMock,
  convertFileSrc: vi.fn((p: string) => `tauri://localhost/${p}`),
}));
vi.mock("@tauri-apps/api/event", () => ({
  emit: mocks.emitMock,
  emitTo: mocks.emitToMock,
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

beforeEach(() => {
  mocks.handlers.clear();
  mocks.invokeMock.mockClear();
  mocks.emitToMock.mockClear();
  streamState.dropSession("s1");
  localStorage.clear();
});

async function renderReady() {
  render(<ChatPanel enabled tasks={[]} onUpdateTask={() => {}} />);
  await screen.findAllByText("默认会话");
  await waitFor(() => {
    expect(mocks.invokeMock).toHaveBeenCalledWith(
      "bot_history_load_page",
      expect.objectContaining({ sessionId: "s1" }),
    );
  });
  const handler = mocks.handlers.get("vc-transcript-ready");
  expect(handler, "必须订阅 vc-transcript-ready").toBeDefined();
  return handler!;
}

describe("ChatPanel 语音转录发送", () => {
  it("挂载并选中会话后收到 vc-transcript-ready：按当前会话发送并回执 accepted", async () => {
    mocks.invokeMock.mockImplementation(async (cmd: string) =>
      chatDefaultInvoke(cmd),
    );
    const handler = await renderReady();
    handler({ payload: { turnId: "t1", text: "帮我打开计算器" } });

    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith(
        "bot_chat",
        expect.objectContaining({
          sessionId: "s1",
          content: "帮我打开计算器",
          voiceTurnId: "t1",
        }),
      );
    });
    expect(mocks.emitToMock).toHaveBeenCalledWith("vc-pill", "vc-turn-accepted", {
      turnId: "t1",
      sessionId: "s1",
      text: "帮我打开计算器",
    });
    expect(mocks.invokeMock).toHaveBeenCalledWith("vc_turn_bind", {
      turnId: "t1",
      sessionId: "s1",
    });
    await waitFor(() => {
      expect(streamState.isInflight("s1")).toBe(false);
    });
  });

  it("没有会话时回执 no_session 拒绝", async () => {
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "bot_chat") throw new Error("不应发送");
      return chatDefaultInvoke(cmd);
    });
    render(<ChatPanel enabled={false} tasks={[]} onUpdateTask={() => {}} />);
    await waitFor(() => {
      expect(mocks.handlers.get("vc-transcript-ready")).toBeDefined();
    });
    mocks.handlers.get("vc-transcript-ready")!({
      payload: { turnId: "t0", text: "打开设置" },
    });
    await waitFor(() => {
      expect(mocks.emitToMock).toHaveBeenCalledWith(
        "vc-pill",
        "vc-turn-rejected",
        {
          turnId: "t0",
          reason: "no_session",
          message: "先打开一个聊天会话，再使用语音操控",
          sessionId: null,
        },
      );
    });
    expect(mocks.invokeMock).not.toHaveBeenCalledWith(
      "bot_chat",
      expect.anything(),
    );
    expect(mocks.invokeMock).toHaveBeenCalledWith("vc_turn_end", {
      turnId: "t0",
    });
  });

  it("本会话在途时再次触发：回执 busy 拒绝", async () => {
    let resolveChat: ((v: unknown) => void) | undefined;
    mocks.invokeMock.mockImplementation((cmd: string) => {
      if (cmd === "bot_chat") {
        return new Promise((resolve) => {
          resolveChat = resolve;
        });
      }
      return chatDefaultInvoke(cmd);
    });
    const handler = await renderReady();
    handler({ payload: { turnId: "t1", text: "第一条" } });
    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith(
        "bot_chat",
        expect.objectContaining({ content: "第一条" }),
      );
    });
    handler({ payload: { turnId: "t2", text: "第二条" } });

    await waitFor(() => {
      expect(mocks.emitToMock).toHaveBeenCalledWith(
        "vc-pill",
        "vc-turn-rejected",
        {
          turnId: "t2",
          reason: "busy",
          message: "本对话正在回复中，可先停止本条或切换对话",
          sessionId: "s1",
        },
      );
    });
    expect(
      mocks.invokeMock.mock.calls.filter(([cmd]) => cmd === "bot_chat"),
    ).toHaveLength(1);
    resolveChat?.({ text: "第一条答复", taskRefs: [] });
    await waitFor(() => {
      expect(streamState.isInflight("s1")).toBe(false);
    });
  });

  it("后端 busy 拒答：回执 rejected（busy）", async () => {
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "bot_chat") return { text: "模型正忙", busy: true };
      return chatDefaultInvoke(cmd);
    });
    const handler = await renderReady();
    handler({ payload: { turnId: "t3", text: "帮忙整理文件" } });
    await waitFor(() => {
      expect(mocks.emitToMock).toHaveBeenCalledWith(
        "vc-pill",
        "vc-turn-rejected",
        {
          turnId: "t3",
          reason: "busy",
          message: "当前对话正在回复中",
          sessionId: "s1",
        },
      );
    });
    expect(mocks.emitToMock).toHaveBeenCalledWith("vc-pill", "vc-turn-accepted", {
      turnId: "t3",
      sessionId: "s1",
      text: "帮忙整理文件",
    });
  });

  it("bot_chat 抛错：回执 failed 并带上错误文案", async () => {
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "bot_chat") throw new Error("网络断开");
      return chatDefaultInvoke(cmd);
    });
    const handler = await renderReady();
    handler({ payload: { turnId: "t4", text: "查一下天气" } });
    await waitFor(() => {
      expect(mocks.emitToMock).toHaveBeenCalledWith("vc-pill", "vc-turn-failed", {
        turnId: "t4",
        message: "网络断开",
      });
    });
    expect(mocks.invokeMock).toHaveBeenCalledWith("vc_turn_end", {
      turnId: "t4",
    });
  });

  it("缺 turnId 的旧格式载荷忽略（不发消息也不回执）", async () => {
    mocks.invokeMock.mockImplementation(async (cmd: string) =>
      chatDefaultInvoke(cmd),
    );
    const handler = await renderReady();
    handler({ payload: "帮我打开计算器" });
    handler({ payload: { text: "没有 turnId" } });
    await new Promise((r) => setTimeout(r, 20));
    expect(
      mocks.invokeMock.mock.calls.filter(([cmd]) => cmd === "bot_chat"),
    ).toHaveLength(0);
    expect(mocks.emitToMock).not.toHaveBeenCalled();
  });
});
