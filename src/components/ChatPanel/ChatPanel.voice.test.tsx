// 语音转录直发：vc-transcript-ready 事件在组件挂载时订阅一次，handler 若
// 捕获首次渲染的 sendText 闭包，sessionId 恒为空 → 只弹「先打开一个聊天会话」
// 不发送。回归：挂载后选好会话再收到转录事件，必须按当前会话发出 bot_chat。
import { describe, it, expect, vi, beforeEach } from "vitest";
import { chatDefaultInvoke } from "../../test/chatTestMocks";
import { render, screen, waitFor } from "@testing-library/react";
import { ChatPanel } from "./ChatPanel";
import { stubScrollNoop } from "../../test/scrollNoop";

stubScrollNoop();

const mocks = vi.hoisted(() => ({
  invokeMock: vi.fn(),
  listenMock: vi.fn(),
  emitMock: vi.fn(),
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

beforeEach(() => {
  mocks.handlers.clear();
  mocks.invokeMock.mockClear();
  localStorage.clear();
});

describe("ChatPanel 语音转录发送", () => {
  it("挂载并选中会话后收到 vc-transcript-ready：按当前会话发送转录文本", async () => {
    mocks.invokeMock.mockImplementation(async (cmd: string) =>
      chatDefaultInvoke(cmd),
    );
    render(
      <ChatPanel enabled tasks={[]} onUpdateTask={() => {}} />,
    );
    await screen.findAllByText("默认会话");
    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith(
        "bot_history_load_page",
        expect.objectContaining({ sessionId: "s1" }),
      );
    });

    const handler = mocks.handlers.get("vc-transcript-ready");
    expect(handler, "必须订阅 vc-transcript-ready").toBeDefined();
    handler!({ payload: "帮我打开计算器" });

    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith(
        "bot_chat",
        expect.objectContaining({
          sessionId: "s1",
          content: "帮我打开计算器",
        }),
      );
    });
  });
});
