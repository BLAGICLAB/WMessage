import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { VcPill } from "./VcPill";

/** 胶囊状态契约：挂载对齐 vc_state、事件驱动六态、点按深链设置页 */
const mocks = vi.hoisted(() => {
  return {
    invokeMock: vi.fn(),
    eventHandlers: new Map<string, (payload: unknown) => void>(),
  };
});

vi.mock("@tauri-apps/api/core", () => ({
  invoke: mocks.invokeMock,
}));
vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn(
    (event: string, cb: (e: { payload: unknown }) => void) => {
      mocks.eventHandlers.set(event, (payload: unknown) =>
        cb({ payload }),
      );
      return Promise.resolve(() => {
        mocks.eventHandlers.delete(event);
      });
    },
  ),
}));

function emitState(payload: unknown) {
  const h = mocks.eventHandlers.get("vc-state");
  if (h) h(payload);
}

function emit(event: string, payload: unknown) {
  const h = mocks.eventHandlers.get(event);
  if (h) h(payload);
}

describe("VcPill", () => {
  beforeEach(() => {
    mocks.eventHandlers.clear();
    mocks.invokeMock.mockReset();
    mocks.invokeMock.mockImplementation(async (cmd: string) =>
      cmd === "vc_state" ? { phase: "idle" } : null,
    );
  });

  it("挂载时对齐内核状态并显示待命胶囊", async () => {
    render(<VcPill onOpenSettings={() => {}} />);
    expect(
      await screen.findByRole("button", { name: "语音操控：待命中" }),
    ).toBeInTheDocument();
    expect(mocks.invokeMock).toHaveBeenCalledWith("vc_state");
  });

  it("vc-state 事件驱动六态：录音中 / 识别中 / 出错", async () => {
    render(<VcPill onOpenSettings={() => {}} />);
    await screen.findByRole("button", { name: "语音操控：待命中" });

    emitState({ phase: "recording" });
    expect(
      await screen.findByRole("status", {
        name: "语音操控：录音中，松开热键结束",
      }),
    ).toBeInTheDocument();

    emitState({ phase: "finalizing" });
    expect(
      await screen.findByRole("status", { name: "语音操控：识别中" }),
    ).toBeInTheDocument();

    emitState({
      phase: "error",
      code: "no_speech",
      message: "没有识别到语音",
    });
    expect(
      await screen.findByRole("button", {
        name: "语音操控出错：没有识别到语音",
      }),
    ).toBeInTheDocument();

    emitState({ phase: "cancelled" });
    expect(
      await screen.findByRole("button", { name: "语音操控：待命中" }),
    ).toBeInTheDocument();
  });

  it("点按胶囊深链设置页", async () => {
    const onOpenSettings = vi.fn();
    render(<VcPill onOpenSettings={onOpenSettings} />);
    const user = userEvent.setup();
    await user.click(
      await screen.findByRole("button", { name: "语音操控：待命中" }),
    );
    expect(onOpenSettings).toHaveBeenCalledTimes(1);
  });

  it("出错态点按也打开设置页", async () => {
    const onOpenSettings = vi.fn();
    render(<VcPill onOpenSettings={onOpenSettings} />);
    await screen.findByRole("button", { name: "语音操控：待命中" });
    emitState({
      phase: "error",
      code: "mic_permission",
      message: "需要麦克风权限",
    });
    const user = userEvent.setup();
    await user.click(
      await screen.findByRole("button", {
        name: "语音操控出错：需要麦克风权限",
      }),
    );
    expect(onOpenSettings).toHaveBeenCalledTimes(1);
  });

  it("vc_state 返回失败时仍按待命渲染（不崩）", async () => {
    mocks.invokeMock.mockRejectedValue(new Error("boom"));
    render(<VcPill onOpenSettings={() => {}} />);
    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith("vc_state");
    });
    expect(
      screen.getByRole("button", { name: "语音操控：待命中" }),
    ).toBeInTheDocument();
  });

  it("识别文字（发送中）→ 执行字幕与流式回复 → 停止 → 终稿替换", async () => {
    const onStop = vi.fn();
    const onOpenMain = vi.fn();
    render(
      <VcPill
        onOpenSettings={() => {}}
        onStop={onStop}
        onOpenMain={onOpenMain}
      />,
    );
    await screen.findByRole("button", { name: "语音操控：待命中" });
    const user = userEvent.setup();

    emit("vc-transcript-ready", { turnId: "t1", text: "帮我打开计算器" });
    const sending = await screen.findByRole("region", {
      name: "语音操控：发送中",
    });
    expect(within(sending).getByText("帮我打开计算器")).toBeInTheDocument();
    expect(within(sending).getByText("发送中…")).toBeInTheDocument();

    emit("vc-turn-accepted", {
      turnId: "t1",
      sessionId: "s1",
      text: "帮我打开计算器",
    });
    const working = await screen.findByRole("region", {
      name: "语音操控：处理中",
    });
    expect(within(working).getByText("正在思考…")).toBeInTheDocument();
    expect(within(working).getByText("帮我打开计算器")).toBeInTheDocument();

    emit("bot-tool-running", { sessionId: "s1", id: "c1", name: "ui_click" });
    expect(await screen.findByText("正在点击控件…")).toBeInTheDocument();

    emit("bot-chat-delta", { sessionId: "s1", seq: 1, text: "好的，马上打开。" });
    expect(await screen.findByText("好的，马上打开。")).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "停止生成" }));
    expect(onStop).toHaveBeenCalledWith("s1");
    expect(await screen.findByText("正在停止…")).toBeInTheDocument();

    emit("bot-turn-status", {
      sessionId: "s1",
      status: "interrupted",
      detail: "",
    });
    const done = await screen.findByRole("region", {
      name: "语音操控：已停止",
    });
    expect(within(done).getByText("好的，马上打开。")).toBeInTheDocument();
    expect(within(done).getByText("已停止")).toBeInTheDocument();

    emit("bot-msg-upserted", {
      sessionId: "s1",
      role: "assistant",
      content: "完整终稿已写入",
    });
    expect(await screen.findByText("完整终稿已写入")).toBeInTheDocument();

    await user.click(
      within(done).getByRole("button", { name: "在主窗口查看" }),
    );
    expect(onOpenMain).toHaveBeenCalledWith("s1");
  });

  it("发送被拒（busy）：错误卡片可停止、可收起", async () => {
    const onStop = vi.fn();
    render(<VcPill onOpenSettings={() => {}} onStop={onStop} />);
    await screen.findByRole("button", { name: "语音操控：待命中" });
    const user = userEvent.setup();

    emit("vc-transcript-ready", { turnId: "t2", text: "帮我整理文件" });
    emit("vc-turn-rejected", {
      turnId: "t2",
      reason: "busy",
      message: "当前对话正在回复中",
      sessionId: "s1",
    });
    const alert = await screen.findByRole("alert");
    expect(within(alert).getByText("当前对话正在回复中")).toBeInTheDocument();
    expect(within(alert).getByText("你说：帮我整理文件")).toBeInTheDocument();

    await user.click(within(alert).getByRole("button", { name: "停止" }));
    expect(onStop).toHaveBeenCalledWith("s1");

    await user.click(within(alert).getByRole("button", { name: "收起" }));
    expect(
      await screen.findByRole("button", { name: "语音操控：待命中" }),
    ).toBeInTheDocument();
  });

  it("录音态波形按 vc-level 实时电平更新，非法载荷忽略", async () => {
    render(<VcPill onOpenSettings={() => {}} />);
    await screen.findByRole("button", { name: "语音操控：待命中" });
    vi.useFakeTimers();
    try {
      act(() => emitState({ phase: "recording" }));
      const bars = () =>
        Array.from(
          document.querySelectorAll<HTMLElement>(".vc-pill-wave-bar"),
        );
      expect(bars()).toHaveLength(9);
      act(() => emit("vc-level", { level: 0.8 }));
      act(() => {
        vi.advanceTimersByTime(80);
      });
      expect(bars()[bars().length - 1].style.height).toBe("80%");

      act(() => emit("vc-level", { level: 0.2 }));
      act(() => {
        vi.advanceTimersByTime(80);
      });
      expect(bars()[bars().length - 1].style.height).toBe("20%");

      act(() => emit("vc-level", { level: "bad" }));
      act(() => {
        vi.advanceTimersByTime(80);
      });
      expect(bars()[bars().length - 1].style.height).toBe("20%");
    } finally {
      vi.useRealTimers();
    }
  });

  it("vc-stop-requested 事件把处理中卡片切到正在停止…", async () => {
    render(<VcPill onOpenSettings={() => {}} />);
    await screen.findByRole("button", { name: "语音操控：待命中" });
    emit("vc-transcript-ready", { turnId: "t3", text: "打开设置" });
    emit("vc-turn-accepted", {
      turnId: "t3",
      sessionId: "s3",
      text: "打开设置",
    });
    await screen.findByRole("region", { name: "语音操控：处理中" });
    act(() => emit("vc-stop-requested", null));
    expect(await screen.findByText("正在停止…")).toBeInTheDocument();
  });

  it("开启自动收起：完成卡片 3 秒后回待命", async () => {
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "vc_state") return { phase: "idle" };
      if (cmd === "vc_auto_collapse_get") return true;
      return null;
    });
    render(<VcPill onOpenSettings={() => {}} />);
    await screen.findByRole("button", { name: "语音操控：待命中" });
    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith("vc_auto_collapse_get");
    });
    // 等自动收起设置读取回填后再切假时钟
    await act(async () => {
      await Promise.resolve();
    });
    vi.useFakeTimers();
    try {
      act(() => {
        emit("vc-transcript-ready", { turnId: "t9", text: "帮我查天气" });
        emit("vc-turn-accepted", {
          turnId: "t9",
          sessionId: "s9",
          text: "帮我查天气",
        });
        emit("bot-turn-status", {
          sessionId: "s9",
          status: "completed",
          detail: "",
        });
      });
      expect(
        screen.getByRole("region", { name: "语音操控：完成" }),
      ).toBeInTheDocument();
      act(() => {
        vi.advanceTimersByTime(2999);
      });
      expect(
        screen.getByRole("region", { name: "语音操控：完成" }),
      ).toBeInTheDocument();
      act(() => {
        vi.advanceTimersByTime(1);
      });
      expect(
        screen.getByRole("button", { name: "语音操控：待命中" }),
      ).toBeInTheDocument();
    } finally {
      vi.useRealTimers();
    }
  });

  it("自动收起默认关闭：完成卡片保持，vc-auto-collapse 广播可即时打开", async () => {
    render(<VcPill onOpenSettings={() => {}} />);
    await screen.findByRole("button", { name: "语音操控：待命中" });
    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith("vc_auto_collapse_get");
    });
    await act(async () => {
      await Promise.resolve();
    });
    vi.useFakeTimers();
    try {
      act(() => {
        emit("vc-transcript-ready", { turnId: "t8", text: "整理桌面" });
        emit("vc-turn-accepted", {
          turnId: "t8",
          sessionId: "s8",
          text: "整理桌面",
        });
        emit("bot-turn-status", {
          sessionId: "s8",
          status: "completed",
          detail: "",
        });
      });
      expect(
        screen.getByRole("region", { name: "语音操控：完成" }),
      ).toBeInTheDocument();
      act(() => {
        vi.advanceTimersByTime(5000);
      });
      expect(
        screen.getByRole("region", { name: "语音操控：完成" }),
      ).toBeInTheDocument();

      act(() => emit("vc-auto-collapse", { enabled: true }));
      act(() => {
        vi.advanceTimersByTime(2999);
      });
      expect(
        screen.getByRole("region", { name: "语音操控：完成" }),
      ).toBeInTheDocument();
      act(() => {
        vi.advanceTimersByTime(1);
      });
      expect(
        screen.getByRole("button", { name: "语音操控：待命中" }),
      ).toBeInTheDocument();
    } finally {
      vi.useRealTimers();
    }
  });

  it("录音条取消按钮触发 onCancel", async () => {
    const onCancel = vi.fn();
    render(<VcPill onOpenSettings={() => {}} onCancel={onCancel} />);
    await screen.findByRole("button", { name: "语音操控：待命中" });
    emitState({ phase: "recording" });
    const user = userEvent.setup();
    await user.click(
      await screen.findByRole("button", { name: "取消录音" }),
    );
    expect(onCancel).toHaveBeenCalledTimes(1);
  });

  it("热键未注册时待命胶囊给出提示", async () => {
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "vc_state") return { phase: "idle" };
      if (cmd === "vc_hotkey_get") {
        return {
          display: "⌘V",
          registered: false,
          error: "快捷键已被占用",
        };
      }
      return null;
    });
    render(<VcPill onOpenSettings={() => {}} />);
    const idle = await screen.findByRole("button", {
      name: "语音操控：待命中",
    });
    await waitFor(() => {
      expect(idle.getAttribute("title")).toContain("未注册");
    });
    expect(idle.getAttribute("title")).toContain("⌘V");
    expect(idle.getAttribute("title")).toContain("快捷键已被占用");
  });
});
