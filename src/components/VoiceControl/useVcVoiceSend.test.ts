import { act, renderHook } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { useVcVoiceSend } from "./useVcVoiceSend";

/** 主窗口语音转录发送：免提打断单槽排队（latest-wins / 超时 / 结束清理），PTT 保持 busy 拒绝 */
const mocks = vi.hoisted(() => ({
  invokeMock: vi.fn(),
  emitToMock: vi.fn(),
  handlers: new Map<string, (e: { payload: unknown }) => void>(),
}));

mocks.emitToMock.mockImplementation(async () => {});

vi.mock("@tauri-apps/api/core", () => ({
  invoke: mocks.invokeMock,
}));
vi.mock("@tauri-apps/api/event", () => ({
  emitTo: mocks.emitToMock,
  listen: vi.fn(
    async (event: string, cb: (e: { payload: unknown }) => void) => {
      mocks.handlers.set(event, cb);
      return () => {
        mocks.handlers.delete(event);
      };
    },
  ),
}));

function emit(event: string, payload: unknown) {
  mocks.handlers.get(event)?.({ payload });
}

function flushMicrotasks(rounds = 6): Promise<void> {
  if (rounds <= 0) return Promise.resolve();
  return Promise.resolve().then(() => flushMicrotasks(rounds - 1));
}

function botChatCalls() {
  return mocks.invokeMock.mock.calls.filter(([cmd]) => cmd === "bot_chat");
}

beforeEach(() => {
  mocks.handlers.clear();
  mocks.invokeMock.mockReset();
  mocks.emitToMock.mockClear();
});

describe("useVcVoiceSend 免提待发槽", () => {
  it("免提中断时新终稿排队不拒绝，旧回合 settle 后自动发送", async () => {
    const resolvers: Array<(v: unknown) => void> = [];
    mocks.invokeMock.mockImplementation((cmd: string) => {
      if (cmd === "vc_voice_session") return Promise.resolve("vs1");
      if (cmd === "bot_chat") {
        return new Promise((resolve) => {
          resolvers.push(resolve);
        });
      }
      return Promise.resolve(null);
    });
    renderHook(() => useVcVoiceSend());
    act(() => emit("vc-session", { active: true, handsFree: true }));
    act(() => emit("vc-transcript-ready", { turnId: "t1", text: "第一句" }));
    await act(async () => {
      await flushMicrotasks();
    });
    expect(resolvers).toHaveLength(1);
    expect(botChatCalls()).toHaveLength(1);

    act(() => emit("vc-transcript-ready", { turnId: "t2", text: "第二句" }));
    expect(mocks.emitToMock).not.toHaveBeenCalledWith(
      "vc-pill",
      "vc-turn-rejected",
      expect.objectContaining({ turnId: "t2" }),
    );
    expect(botChatCalls()).toHaveLength(1);

    await act(async () => {
      resolvers[0]({ text: "答复一", taskRefs: [] });
      await flushMicrotasks();
    });
    expect(resolvers).toHaveLength(2);
    expect(mocks.emitToMock).toHaveBeenCalledWith(
      "vc-pill",
      "vc-turn-accepted",
      { turnId: "t2", sessionId: "vs1", text: "第二句" },
    );
    expect(botChatCalls()).toHaveLength(2);
    expect(mocks.invokeMock).toHaveBeenCalledWith(
      "bot_chat",
      expect.objectContaining({
        sessionId: "vs1",
        content: "第二句",
        voiceTurnId: "t2",
      }),
    );
    await act(async () => {
      resolvers[1]({ text: "答复二", taskRefs: [] });
      await flushMicrotasks();
    });
  });

  it("待发槽 latest-wins：新终稿替换旧待发并拒绝旧句", async () => {
    const resolvers: Array<(v: unknown) => void> = [];
    mocks.invokeMock.mockImplementation((cmd: string) => {
      if (cmd === "vc_voice_session") return Promise.resolve("vs1");
      if (cmd === "bot_chat") {
        return new Promise((resolve) => {
          resolvers.push(resolve);
        });
      }
      return Promise.resolve(null);
    });
    renderHook(() => useVcVoiceSend());
    act(() => emit("vc-session", { active: true, handsFree: true }));
    act(() => emit("vc-transcript-ready", { turnId: "t1", text: "第一句" }));
    await act(async () => {
      await flushMicrotasks();
    });
    expect(resolvers).toHaveLength(1);

    act(() => emit("vc-transcript-ready", { turnId: "t2", text: "第二句" }));
    act(() => emit("vc-transcript-ready", { turnId: "t3", text: "第三句" }));
    expect(mocks.emitToMock).toHaveBeenCalledWith(
      "vc-pill",
      "vc-turn-rejected",
      {
        turnId: "t2",
        reason: "busy",
        message: "已由新语音指令替换，请稍候",
        sessionId: "vs1",
      },
    );
    expect(mocks.invokeMock).toHaveBeenCalledWith("vc_turn_end", { turnId: "t2" });

    await act(async () => {
      resolvers[0]({ text: "答复一", taskRefs: [] });
      await flushMicrotasks();
    });
    expect(resolvers).toHaveLength(2);
    expect(mocks.emitToMock).toHaveBeenCalledWith(
      "vc-pill",
      "vc-turn-accepted",
      { turnId: "t3", sessionId: "vs1", text: "第三句" },
    );
    expect(mocks.emitToMock).not.toHaveBeenCalledWith(
      "vc-pill",
      "vc-turn-accepted",
      expect.objectContaining({ turnId: "t2" }),
    );
    await act(async () => {
      resolvers[1]({ text: "答复三", taskRefs: [] });
      await flushMicrotasks();
    });
  });

  it("待发槽等待超过 10 秒超时拒绝并提示再说一次", async () => {
    vi.useFakeTimers();
    try {
      let resolveChat: ((v: unknown) => void) | undefined;
      mocks.invokeMock.mockImplementation((cmd: string) => {
        if (cmd === "vc_voice_session") return Promise.resolve("vs1");
        if (cmd === "bot_chat") {
          return new Promise((resolve) => {
            resolveChat = resolve;
          });
        }
        return Promise.resolve(null);
      });
      renderHook(() => useVcVoiceSend());
      act(() => emit("vc-session", { active: true, handsFree: true }));
      act(() => emit("vc-transcript-ready", { turnId: "t1", text: "第一句" }));
      await act(async () => {
        await flushMicrotasks();
      });
      expect(resolveChat).toBeDefined();

      act(() => emit("vc-transcript-ready", { turnId: "t2", text: "第二句" }));
      await act(async () => {
        vi.advanceTimersByTime(10_000);
        await flushMicrotasks();
      });
      expect(mocks.emitToMock).toHaveBeenCalledWith(
        "vc-pill",
        "vc-turn-rejected",
        {
          turnId: "t2",
          reason: "busy",
          message: "上一轮还在停止中，请再说一次",
          sessionId: "vs1",
        },
      );
      expect(mocks.invokeMock).toHaveBeenCalledWith("vc_turn_end", {
        turnId: "t2",
      });

      await act(async () => {
        resolveChat?.({ text: "答复一", taskRefs: [] });
        await flushMicrotasks();
      });
      expect(botChatCalls()).toHaveLength(1);
    } finally {
      vi.useRealTimers();
    }
  });

  it("挂载时从 vc_session_state 恢复免提态，新终稿可排队而不忙拒", async () => {
    const resolvers: Array<(v: unknown) => void> = [];
    mocks.invokeMock.mockImplementation((cmd: string) => {
      if (cmd === "vc_session_state") {
        return Promise.resolve({ phase: "idle", handsFree: true });
      }
      if (cmd === "vc_voice_session") return Promise.resolve("vs1");
      if (cmd === "bot_chat") {
        return new Promise((resolve) => {
          resolvers.push(resolve);
        });
      }
      return Promise.resolve(null);
    });
    renderHook(() => useVcVoiceSend());
    await act(async () => {
      await flushMicrotasks();
    });
    act(() => emit("vc-transcript-ready", { turnId: "t1", text: "第一句" }));
    await act(async () => {
      await flushMicrotasks();
    });
    expect(resolvers).toHaveLength(1);

    act(() => emit("vc-transcript-ready", { turnId: "t2", text: "第二句" }));
    expect(mocks.emitToMock).not.toHaveBeenCalledWith(
      "vc-pill",
      "vc-turn-rejected",
      expect.objectContaining({ turnId: "t2" }),
    );
    await act(async () => {
      resolvers[0]({ text: "答复一", taskRefs: [] });
      await flushMicrotasks();
    });
    expect(resolvers).toHaveLength(2);
    await act(async () => {
      resolvers[1]({ text: "答复二", taskRefs: [] });
      await flushMicrotasks();
    });
  });

  it("未开免提时同一回合未结束仍按 busy 当场拒绝", async () => {
    let resolveChat: ((v: unknown) => void) | undefined;
    mocks.invokeMock.mockImplementation((cmd: string) => {
      if (cmd === "vc_voice_session") return Promise.resolve("vs1");
      if (cmd === "bot_chat") {
        return new Promise((resolve) => {
          resolveChat = resolve;
        });
      }
      return Promise.resolve(null);
    });
    renderHook(() => useVcVoiceSend());
    act(() => emit("vc-transcript-ready", { turnId: "t1", text: "第一句" }));
    await act(async () => {
      await flushMicrotasks();
    });
    expect(resolveChat).toBeDefined();

    act(() => emit("vc-transcript-ready", { turnId: "t2", text: "第二句" }));
    await act(async () => {
      await flushMicrotasks();
    });
    expect(mocks.emitToMock).toHaveBeenCalledWith(
      "vc-pill",
      "vc-turn-rejected",
      {
        turnId: "t2",
        reason: "busy",
        message: "当前语音回合尚未结束，可先停止本条或等待完成",
        sessionId: "vs1",
      },
    );
    expect(botChatCalls()).toHaveLength(1);
    await act(async () => {
      resolveChat?.({ text: "答复一", taskRefs: [] });
      await flushMicrotasks();
    });
  });

  it("免提结束清掉待发槽并拒绝待发句，在途回合收尾后不再发送", async () => {
    const resolvers: Array<(v: unknown) => void> = [];
    mocks.invokeMock.mockImplementation((cmd: string) => {
      if (cmd === "vc_voice_session") return Promise.resolve("vs1");
      if (cmd === "bot_chat") {
        return new Promise((resolve) => {
          resolvers.push(resolve);
        });
      }
      return Promise.resolve(null);
    });
    renderHook(() => useVcVoiceSend());
    act(() => emit("vc-session", { active: true, handsFree: true }));
    act(() => emit("vc-transcript-ready", { turnId: "t1", text: "第一句" }));
    await act(async () => {
      await flushMicrotasks();
    });
    expect(resolvers).toHaveLength(1);
    act(() => emit("vc-transcript-ready", { turnId: "t2", text: "第二句" }));

    act(() =>
      emit("vc-session", { active: false, handsFree: false }),
    );
    expect(mocks.emitToMock).toHaveBeenCalledWith(
      "vc-pill",
      "vc-turn-rejected",
      {
        turnId: "t2",
        reason: "busy",
        message: "免提已结束，待发送的语音指令已取消",
        sessionId: "vs1",
      },
    );
    expect(mocks.invokeMock).toHaveBeenCalledWith("vc_turn_end", {
      turnId: "t2",
    });

    await act(async () => {
      resolvers[0]({ text: "答复一", taskRefs: [] });
      await flushMicrotasks();
    });
    expect(botChatCalls()).toHaveLength(1);
    expect(resolvers).toHaveLength(1);
  });
});
