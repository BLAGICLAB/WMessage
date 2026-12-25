// 语音转录直发（独立语音会话执行档）：vc-transcript-ready 在组件挂载时订阅
// 一次，收到转录后先取语音会话（vc_voice_session），再以该会话发起 bot_chat
// （带 voiceTurnId）并把 accepted / rejected / failed 回执发给浮窗完成握手。
// 语音不借用当前聊天会话，也不动聊天面板的消息/会话状态。
import { describe, it, expect, vi, beforeEach } from "vitest";
import { chatDefaultInvoke } from "../../test/chatTestMocks";
import { render, screen, waitFor } from "@testing-library/react";
import { ChatPanel } from "./ChatPanel";
import { stubScrollNoop } from "../../test/scrollNoop";

stubScrollNoop();

const VOICE_SID = "vs1";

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
  localStorage.clear();
});

/** 默认实现 + 语音会话返回固定 id；可覆盖个别命令 */
function defaultWithVoice(
  override?: (cmd: string) => unknown | Promise<unknown> | undefined,
) {
  mocks.invokeMock.mockImplementation(async (cmd: string) => {
    if (cmd === "vc_voice_session") return VOICE_SID;
    const custom = override?.(cmd);
    if (custom !== undefined) return custom;
    return chatDefaultInvoke(cmd);
  });
}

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

describe("ChatPanel 语音转录发送（独立语音会话）", () => {
  it("挂载并选中会话后收到转录：走独立语音会话发送并回执 accepted", async () => {
    defaultWithVoice();
    const handler = await renderReady();
    handler({ payload: { turnId: "t1", text: "帮我打开计算器" } });

    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith(
        "vc_voice_session",
      );
      expect(mocks.invokeMock).toHaveBeenCalledWith(
        "bot_chat",
        expect.objectContaining({
          sessionId: VOICE_SID,
          content: "帮我打开计算器",
          voiceTurnId: "t1",
          refsJson: null,
          reasoningEffort: null,
        }),
      );
    });
    // 不借用当前聊天会话 s1 发送
    const chatCalls = mocks.invokeMock.mock.calls.filter(
      ([cmd]) => cmd === "bot_chat",
    );
    expect(
      chatCalls.some(([, args]) => (args as { sessionId?: string })?.sessionId === "s1"),
    ).toBe(false);
    expect(mocks.emitToMock).toHaveBeenCalledWith("vc-pill", "vc-turn-accepted", {
      turnId: "t1",
      sessionId: VOICE_SID,
      text: "帮我打开计算器",
    });
    expect(mocks.invokeMock).toHaveBeenCalledWith("vc_turn_bind", {
      turnId: "t1",
      sessionId: VOICE_SID,
    });
    // 语音指令不进聊天面板消息列表
    expect(screen.queryByText("帮我打开计算器")).toBeNull();
  });

  it("chat-session-added：语音转交新建的会话只入列，不切走当前会话", async () => {
    defaultWithVoice();
    render(<ChatPanel enabled tasks={[]} onUpdateTask={() => {}} />);
    await screen.findAllByText("默认会话");
    const handler = mocks.handlers.get("chat-session-added");
    expect(handler, "必须订阅 chat-session-added").toBeDefined();
    handler!({
      payload: {
        sessionId: "hs1",
        title: "语音转交：整理周报",
        createdAt: 10,
        updatedAt: 20,
      },
    });
    await waitFor(() => {
      expect(
        screen.getAllByText("语音转交：整理周报").length,
      ).toBeGreaterThan(0);
    });
    expect(
      screen.getByRole("heading", { level: 2, name: /默认会话/ }),
    ).toBeInTheDocument();
  });

  it("没有聊天会话时也能语音发送（不要求先打开会话）", async () => {
    defaultWithVoice();
    render(<ChatPanel enabled={false} tasks={[]} onUpdateTask={() => {}} />);
    await waitFor(() => {
      expect(mocks.handlers.get("vc-transcript-ready")).toBeDefined();
    });
    mocks.handlers.get("vc-transcript-ready")!({
      payload: { turnId: "t0", text: "打开设置" },
    });
    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith(
        "bot_chat",
        expect.objectContaining({
          sessionId: VOICE_SID,
          content: "打开设置",
          voiceTurnId: "t0",
        }),
      );
    });
    expect(mocks.emitToMock).toHaveBeenCalledWith("vc-pill", "vc-turn-accepted", {
      turnId: "t0",
      sessionId: VOICE_SID,
      text: "打开设置",
    });
  });

  it("语音会话准备失败：回执 no_session 拒绝且不发 bot_chat", async () => {
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "vc_voice_session") throw new Error("数据库不可用");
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
          message: "语音会话准备失败：数据库不可用",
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

  it("上一轮语音未结束时再次触发：回执 busy 拒绝", async () => {
    let resolveChat: ((v: unknown) => void) | undefined;
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "vc_voice_session") return VOICE_SID;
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
        expect.objectContaining({ content: "第一条", sessionId: VOICE_SID }),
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
          message: "当前语音回合尚未结束，可先停止本条或等待完成",
          sessionId: VOICE_SID,
        },
      );
    });
    expect(
      mocks.invokeMock.mock.calls.filter(([cmd]) => cmd === "bot_chat"),
    ).toHaveLength(1);
    resolveChat?.({ text: "第一条答复", taskRefs: [] });
  });

  it("后端 busy 拒答：回执 rejected（busy）", async () => {
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "vc_voice_session") return VOICE_SID;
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
          sessionId: VOICE_SID,
        },
      );
    });
    expect(mocks.emitToMock).toHaveBeenCalledWith("vc-pill", "vc-turn-accepted", {
      turnId: "t3",
      sessionId: VOICE_SID,
      text: "帮忙整理文件",
    });
  });

  it("bot_chat 抛错：回执 failed 并带上错误文案", async () => {
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "vc_voice_session") return VOICE_SID;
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
    defaultWithVoice();
    const handler = await renderReady();
    handler({ payload: "帮我打开计算器" });
    handler({ payload: { text: "没有 turnId" } });
    await new Promise((r) => setTimeout(r, 20));
    expect(
      mocks.invokeMock.mock.calls.filter(([cmd]) => cmd === "vc_voice_session"),
    ).toHaveLength(0);
    expect(
      mocks.invokeMock.mock.calls.filter(([cmd]) => cmd === "bot_chat"),
    ).toHaveLength(0);
    expect(mocks.emitToMock).not.toHaveBeenCalled();
  });
});
