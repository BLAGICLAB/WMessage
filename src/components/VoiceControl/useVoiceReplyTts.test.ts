import { act, renderHook } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { useVoiceReplyTts } from "./useVoiceReplyTts";
import {
  DEFAULT_VOICE_TTS_SETTINGS,
  setVoiceTtsSettings,
  type VoiceTtsSettings,
} from "./voiceTtsStore";

const mocks = vi.hoisted(() => ({
  invokeMock: vi.fn(),
  handlers: new Map<string, (e: { payload: unknown }) => void>(),
}));

vi.mock("@tauri-apps/api/core", () => ({
  invoke: mocks.invokeMock,
}));
vi.mock("@tauri-apps/api/event", () => ({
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

function flushMicrotasks(rounds = 8): Promise<void> {
  if (rounds <= 0) return Promise.resolve();
  return Promise.resolve().then(() => flushMicrotasks(rounds - 1));
}

function speakCalls() {
  return mocks.invokeMock.mock.calls.filter(([cmd]) => cmd === "tts_speak");
}

function stopCalls() {
  return mocks.invokeMock.mock.calls.filter(([cmd]) => cmd === "tts_stop");
}

let stored: VoiceTtsSettings;

function setup(initial: Partial<VoiceTtsSettings> = {}) {
  stored = { ...DEFAULT_VOICE_TTS_SETTINGS, enabled: true, ...initial };
  setVoiceTtsSettings({ ...DEFAULT_VOICE_TTS_SETTINGS });
  mocks.handlers.clear();
  mocks.invokeMock.mockReset();
  mocks.invokeMock.mockImplementation(async (cmd: string) => {
    if (cmd === "tts_get_settings") return stored;
    return null;
  });
}

async function mount(initialSession = "s1") {
  const sessionIdRef = { current: initialSession as string | null };
  const hook = renderHook(
    ({ sid }: { sid: string | null }) => useVoiceReplyTts(sid, sessionIdRef),
    { initialProps: { sid: initialSession } },
  );
  await act(async () => {
    await flushMicrotasks();
  });
  return { hook, sessionIdRef };
}

beforeEach(() => {
  setup();
});

describe("useVoiceReplyTts", () => {
  it("当前会话流式正文按句清洗后入队朗读", async () => {
    await mount();
    await act(async () => {
      emit("bot-chat-delta", {
        sessionId: "s1",
        seq: 1,
        text: "**你好**。世界",
      });
      await flushMicrotasks();
    });
    expect(speakCalls()).toHaveLength(1);
    expect(speakCalls()[0][1]).toMatchObject({
      turnId: "s1",
      text: "你好。",
      preview: false,
    });

    await act(async () => {
      emit("bot-chat-delta", { sessionId: "s1", seq: 2, text: "！" });
      await flushMicrotasks();
    });
    expect(speakCalls()).toHaveLength(2);
    expect(speakCalls()[1][1]).toMatchObject({ turnId: "s1", text: "世界！" });
  });

  it("首句在逗号处短切入队，后续片段紧接入队保序（预合成）", async () => {
    await mount();
    await act(async () => {
      emit("bot-chat-delta", {
        sessionId: "s1",
        seq: 1,
        text: "我们可以先检查配置文件，",
      });
      await flushMicrotasks();
    });
    expect(speakCalls()).toHaveLength(1);
    expect(speakCalls()[0][1]).toMatchObject({
      turnId: "s1",
      text: "我们可以先检查配置文件。",
    });

    await act(async () => {
      emit("bot-chat-delta", {
        sessionId: "s1",
        seq: 2,
        text: "然后重启应用看看效果。",
      });
      await flushMicrotasks();
    });
    expect(speakCalls()).toHaveLength(2);
    expect(speakCalls()[1][1]).toMatchObject({
      turnId: "s1",
      text: "然后重启应用看看效果。",
    });
    const firstSeq = (speakCalls()[0][1] as { seq: number }).seq;
    const secondSeq = (speakCalls()[1][1] as { seq: number }).seq;
    expect(secondSeq).toBeGreaterThan(firstSeq);
  });

  it("seq 去重不重复朗读同一增量", async () => {
    await mount();
    await act(async () => {
      emit("bot-chat-delta", { sessionId: "s1", seq: 5, text: "一。" });
      emit("bot-chat-delta", { sessionId: "s1", seq: 5, text: "一。" });
      await flushMicrotasks();
    });
    expect(speakCalls()).toHaveLength(1);
  });

  it("scope=voice 忽略聊天会话，仅朗读带 voiceTurnId 的语音会话", async () => {
    setup({ scope: "voice" });
    await mount();
    await act(async () => {
      emit("bot-chat-delta", { sessionId: "s1", seq: 1, text: "聊天回答。" });
      await flushMicrotasks();
    });
    expect(speakCalls()).toHaveLength(0);

    await act(async () => {
      emit("bot-chat-delta", {
        sessionId: "vs1",
        voiceTurnId: "vt1",
        seq: 1,
        text: "语音回答。",
      });
      await flushMicrotasks();
    });
    expect(speakCalls()).toHaveLength(1);
    expect(speakCalls()[0][1]).toMatchObject({
      turnId: "vt1",
      text: "语音回答。",
    });
  });

  it("scope=all 允许非当前会话的语音回合，忽略其它聊天会话", async () => {
    await mount();
    await act(async () => {
      emit("bot-chat-delta", { sessionId: "s2", seq: 1, text: "别的会话。" });
      await flushMicrotasks();
    });
    expect(speakCalls()).toHaveLength(0);
    await act(async () => {
      emit("bot-chat-delta", {
        sessionId: "vs1",
        voiceTurnId: "vt9",
        seq: 1,
        text: "语音回答。",
      });
      await flushMicrotasks();
    });
    expect(speakCalls()).toHaveLength(1);
    expect(speakCalls()[0][1]).toMatchObject({ turnId: "vt9" });
  });

  it("completed 冲刷尾句；interrupted 清缓冲并停播", async () => {
    await mount();
    await act(async () => {
      emit("bot-chat-delta", { sessionId: "s1", seq: 1, text: "开头半句" });
      await flushMicrotasks();
    });
    expect(speakCalls()).toHaveLength(0);
    await act(async () => {
      emit("bot-turn-status", { sessionId: "s1", status: "completed" });
      await flushMicrotasks();
    });
    expect(speakCalls()).toHaveLength(1);
    expect(speakCalls()[0][1]).toMatchObject({ text: "开头半句" });

    await act(async () => {
      emit("bot-turn-status", { sessionId: "s1", status: "interrupted" });
      await flushMicrotasks();
    });
    expect(stopCalls()).toHaveLength(1);

    await act(async () => {
      emit("bot-chat-delta", { sessionId: "s1", seq: 2, text: "未读完" });
      emit("bot-turn-status", { sessionId: "s1", status: "failed" });
      emit("bot-turn-status", { sessionId: "s1", status: "completed" });
      await flushMicrotasks();
    });
    expect(speakCalls()).toHaveLength(1);
  });

  it("done→running 视作下一轮：清旧缓冲并停旧朗读；running 重复不算新轮", async () => {
    await mount();
    await act(async () => {
      emit("bot-chat-delta", { sessionId: "s1", seq: 1, text: "旧回合。" });
      await flushMicrotasks();
    });
    expect(speakCalls()).toHaveLength(1);
    await act(async () => {
      emit("bot-turn-status", { sessionId: "s1", status: "completed" });
      emit("bot-turn-status", { sessionId: "s1", status: "running" });
      await flushMicrotasks();
    });
    expect(stopCalls()).toHaveLength(1);

    await act(async () => {
      emit("bot-chat-delta", { sessionId: "s1", seq: 2, text: "新回合半句" });
      emit("bot-turn-status", { sessionId: "s1", status: "running" });
      emit("bot-turn-status", { sessionId: "s1", status: "completed" });
      await flushMicrotasks();
    });
    expect(speakCalls()).toHaveLength(2);
    expect(speakCalls()[1][1]).toMatchObject({ text: "新回合半句" });
  });

  it("bot-turn-restart 清缓冲并停当前会话朗读", async () => {
    await mount();
    await act(async () => {
      emit("bot-chat-delta", { sessionId: "s1", seq: 1, text: "第一句。" });
      emit("bot-chat-delta", { sessionId: "s1", seq: 2, text: "残句" });
      await flushMicrotasks();
    });
    expect(speakCalls()).toHaveLength(1);
    await act(async () => {
      emit("bot-turn-restart", { sessionId: "s1" });
      emit("bot-turn-status", { sessionId: "s1", status: "completed" });
      await flushMicrotasks();
    });
    expect(stopCalls()).toHaveLength(1);
    expect(speakCalls()).toHaveLength(1);
  });

  it("vc-state 进入 recording/finalizing：清缓冲并停播防回声", async () => {
    await mount();
    await act(async () => {
      emit("bot-chat-delta", { sessionId: "s1", seq: 1, text: "正在朗读。" });
      emit("bot-chat-delta", { sessionId: "s1", seq: 2, text: "未说完" });
      await flushMicrotasks();
    });
    expect(speakCalls()).toHaveLength(1);
    await act(async () => {
      emit("vc-state", { phase: "recording" });
      await flushMicrotasks();
    });
    expect(stopCalls()).toHaveLength(1);
    await act(async () => {
      emit("bot-turn-status", { sessionId: "s1", status: "completed" });
      await flushMicrotasks();
    });
    expect(speakCalls()).toHaveLength(1);
  });

  it("vc-session 进入免提常听：清缓冲并停播防回声", async () => {
    await mount();
    await act(async () => {
      emit("bot-chat-delta", { sessionId: "s1", seq: 1, text: "正在朗读。" });
      emit("bot-chat-delta", { sessionId: "s1", seq: 2, text: "未说完" });
      await flushMicrotasks();
    });
    expect(speakCalls()).toHaveLength(1);
    await act(async () => {
      emit("vc-session", { active: true, handsFree: true });
      await flushMicrotasks();
    });
    expect(stopCalls()).toHaveLength(1);
    await act(async () => {
      emit("bot-turn-status", { sessionId: "s1", status: "completed" });
      emit("vc-session", { active: false, handsFree: false });
      await flushMicrotasks();
    });
    expect(speakCalls()).toHaveLength(1);
    expect(stopCalls()).toHaveLength(1);
  });

  it("关闭设置后清缓冲并停播，后续流式不再朗读", async () => {
    await mount();
    await act(async () => {
      emit("bot-chat-delta", { sessionId: "s1", seq: 1, text: "先读一句。" });
      await flushMicrotasks();
    });
    expect(speakCalls()).toHaveLength(1);
    await act(async () => {
      setVoiceTtsSettings({ ...stored, enabled: false });
      await flushMicrotasks();
    });
    expect(stopCalls()).toHaveLength(1);
    await act(async () => {
      emit("bot-chat-delta", { sessionId: "s1", seq: 2, text: "关了以后。" });
      await flushMicrotasks();
    });
    expect(speakCalls()).toHaveLength(1);
  });

  it("切换聊天会话清理旧会话缓冲并停旧会话朗读", async () => {
    const { hook } = await mount("s1");
    await act(async () => {
      emit("bot-chat-delta", { sessionId: "s1", seq: 1, text: "旧会话。" });
      await flushMicrotasks();
    });
    expect(speakCalls()).toHaveLength(1);
    await act(async () => {
      hook.rerender({ sid: "s2" });
      await flushMicrotasks();
    });
    expect(stopCalls()).toHaveLength(1);
  });

  it("vc-tts-state 空闲/报错清掉活跃朗读标记，之后打断不再误发停播", async () => {
    await mount();
    await act(async () => {
      emit("bot-chat-delta", { sessionId: "s1", seq: 1, text: "播完。" });
      await flushMicrotasks();
    });
    const call = speakCalls()[0][1] as { turnId: string; seq: number };
    await act(async () => {
      emit("vc-tts-state", { phase: "idle", turnId: call.turnId, seq: call.seq });
      emit("bot-turn-status", { sessionId: "s1", status: "interrupted" });
      await flushMicrotasks();
    });
    expect(stopCalls()).toHaveLength(0);
  });

  it("多会话并发朗读：被覆盖后仍按会话触发全局停播且只发一次", async () => {
    await mount();
    await act(async () => {
      emit("bot-chat-delta", { sessionId: "s1", seq: 1, text: "会话一。" });
      emit("bot-chat-delta", {
        sessionId: "vs1",
        voiceTurnId: "vt1",
        seq: 1,
        text: "语音会话。",
      });
      await flushMicrotasks();
    });
    expect(speakCalls()).toHaveLength(2);

    // 较早的 s1 会话仍有活跃朗读标记，重启它必须停播
    await act(async () => {
      emit("bot-turn-restart", { sessionId: "s1" });
      await flushMicrotasks();
    });
    expect(stopCalls()).toHaveLength(1);

    // 全局停播后所有会话标记已清，另一个会话不再重复发停播
    await act(async () => {
      emit("bot-turn-restart", { sessionId: "vs1" });
      await flushMicrotasks();
    });
    expect(stopCalls()).toHaveLength(1);
  });

  it("vc-tts-state 只清匹配会话标记，其它会话仍可独立触发停播", async () => {
    await mount();
    await act(async () => {
      emit("bot-chat-delta", { sessionId: "s1", seq: 1, text: "会话一。" });
      emit("bot-chat-delta", {
        sessionId: "vs1",
        voiceTurnId: "vt1",
        seq: 1,
        text: "语音会话。",
      });
      await flushMicrotasks();
    });
    expect(speakCalls()).toHaveLength(2);
    const first = speakCalls()[0][1] as { turnId: string; seq: number };

    await act(async () => {
      emit("vc-tts-state", {
        phase: "idle",
        turnId: first.turnId,
        seq: first.seq,
      });
      emit("bot-turn-restart", { sessionId: "s1" });
      await flushMicrotasks();
    });
    expect(stopCalls()).toHaveLength(0);

    await act(async () => {
      emit("bot-turn-restart", { sessionId: "vs1" });
      await flushMicrotasks();
    });
    expect(stopCalls()).toHaveLength(1);
  });

  it("切换音色档位清缓冲并停播", async () => {
    await mount();
    await act(async () => {
      emit("bot-chat-delta", { sessionId: "s1", seq: 1, text: "先读一句。" });
      emit("bot-chat-delta", { sessionId: "s1", seq: 2, text: "残句" });
      await flushMicrotasks();
    });
    expect(speakCalls()).toHaveLength(1);
    await act(async () => {
      setVoiceTtsSettings({ ...stored, enabled: true, engine: "natural" });
      await flushMicrotasks();
    });
    expect(stopCalls()).toHaveLength(1);
    await act(async () => {
      emit("bot-turn-status", { sessionId: "s1", status: "completed" });
      await flushMicrotasks();
    });
    expect(speakCalls()).toHaveLength(1);
  });

  it("设置读取返回前到达的流式事件排队，返回后按设置回放", async () => {
    let resolveSettings: (value: unknown) => void = () => {};
    mocks.invokeMock.mockImplementation((cmd: string) => {
      if (cmd === "tts_get_settings") {
        return new Promise((resolve) => {
          resolveSettings = resolve;
        });
      }
      return Promise.resolve(null);
    });
    const sessionIdRef = { current: "s1" as string | null };
    const hook = renderHook(
      ({ sid }: { sid: string | null }) => useVoiceReplyTts(sid, sessionIdRef),
      { initialProps: { sid: "s1" } },
    );
    await act(async () => {
      await flushMicrotasks();
    });
    await act(async () => {
      emit("bot-chat-delta", { sessionId: "s1", seq: 1, text: "先到的句子。" });
      await flushMicrotasks();
    });
    expect(speakCalls()).toHaveLength(0);
    await act(async () => {
      resolveSettings({ ...DEFAULT_VOICE_TTS_SETTINGS, enabled: true });
      await flushMicrotasks();
    });
    expect(speakCalls()).toHaveLength(1);
    expect(speakCalls()[0][1]).toMatchObject({ text: "先到的句子。" });
    hook.unmount();
  });

  it("设置读取返回关闭时，排队的流式事件不朗读", async () => {
    let resolveSettings: (value: unknown) => void = () => {};
    mocks.invokeMock.mockImplementation((cmd: string) => {
      if (cmd === "tts_get_settings") {
        return new Promise((resolve) => {
          resolveSettings = resolve;
        });
      }
      return Promise.resolve(null);
    });
    const sessionIdRef = { current: "s1" as string | null };
    const hook = renderHook(
      ({ sid }: { sid: string | null }) => useVoiceReplyTts(sid, sessionIdRef),
      { initialProps: { sid: "s1" } },
    );
    await act(async () => {
      await flushMicrotasks();
    });
    await act(async () => {
      emit("bot-chat-delta", { sessionId: "s1", seq: 1, text: "不该读。" });
      await flushMicrotasks();
    });
    await act(async () => {
      resolveSettings({ ...DEFAULT_VOICE_TTS_SETTINGS, enabled: false });
      await flushMicrotasks();
    });
    expect(speakCalls()).toHaveLength(0);
    hook.unmount();
  });

  it("设置读取失败也放行排队事件", async () => {
    setVoiceTtsSettings({ ...DEFAULT_VOICE_TTS_SETTINGS, enabled: true });
    let rejectSettings: (error: Error) => void = () => {};
    mocks.invokeMock.mockImplementation((cmd: string) => {
      if (cmd === "tts_get_settings") {
        return new Promise((_, reject) => {
          rejectSettings = reject;
        });
      }
      return Promise.resolve(null);
    });
    const sessionIdRef = { current: "s1" as string | null };
    const hook = renderHook(
      ({ sid }: { sid: string | null }) => useVoiceReplyTts(sid, sessionIdRef),
      { initialProps: { sid: "s1" } },
    );
    await act(async () => {
      await flushMicrotasks();
    });
    await act(async () => {
      emit("bot-chat-delta", { sessionId: "s1", seq: 1, text: "失败后仍读。" });
      await flushMicrotasks();
    });
    expect(speakCalls()).toHaveLength(0);
    await act(async () => {
      rejectSettings(new Error("读取失败"));
      await flushMicrotasks();
    });
    expect(speakCalls()).toHaveLength(1);
    expect(speakCalls()[0][1]).toMatchObject({ text: "失败后仍读。" });
    hook.unmount();
  });

  it("卸载后设置才返回时不朗读已排队事件", async () => {
    let resolveSettings: (value: unknown) => void = () => {};
    mocks.invokeMock.mockImplementation((cmd: string) => {
      if (cmd === "tts_get_settings") {
        return new Promise((resolve) => {
          resolveSettings = resolve;
        });
      }
      return Promise.resolve(null);
    });
    const sessionIdRef = { current: "s1" as string | null };
    const hook = renderHook(
      ({ sid }: { sid: string | null }) => useVoiceReplyTts(sid, sessionIdRef),
      { initialProps: { sid: "s1" } },
    );
    await act(async () => {
      await flushMicrotasks();
    });
    await act(async () => {
      emit("bot-chat-delta", { sessionId: "s1", seq: 1, text: "卸载后。" });
      await flushMicrotasks();
    });
    hook.unmount();
    await act(async () => {
      resolveSettings({ ...DEFAULT_VOICE_TTS_SETTINGS, enabled: true });
      await flushMicrotasks();
    });
    expect(speakCalls()).toHaveLength(0);
  });

  it("切换自然音色清缓冲并停播", async () => {
    setup({ engine: "natural" });
    await mount();
    await act(async () => {
      emit("bot-chat-delta", { sessionId: "s1", seq: 1, text: "先读一句。" });
      emit("bot-chat-delta", { sessionId: "s1", seq: 2, text: "残句" });
      await flushMicrotasks();
    });
    expect(speakCalls()).toHaveLength(1);
    await act(async () => {
      setVoiceTtsSettings({ ...stored, naturalVoice: "Xiaoyu" });
      await flushMicrotasks();
    });
    expect(stopCalls()).toHaveLength(1);
    await act(async () => {
      emit("bot-turn-status", { sessionId: "s1", status: "completed" });
      await flushMicrotasks();
    });
    expect(speakCalls()).toHaveLength(1);
  });
});
