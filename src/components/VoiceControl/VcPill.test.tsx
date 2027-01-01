import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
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

function enterWorking(sessionId = "s1", text = "帮我选一个方案") {
  emit("vc-transcript-ready", { turnId: "t1", text });
  emit("vc-turn-accepted", { turnId: "t1", sessionId, text });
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
      code: "VC_MIC_DENIED",
      message: "需要麦克风权限",
    });
    expect(
      await screen.findByRole("button", {
        name: "语音操控出错：需要麦克风权限",
      }),
    ).toBeInTheDocument();

    emitState({ phase: "cancelled" });
    expect(
      await screen.findByRole("button", { name: "语音操控：待命中" }),
    ).toBeInTheDocument();
  });

  it("录音条单行不折行：窗口从待命宽度展开前不被挤压换行", async () => {
    render(<VcPill onOpenSettings={() => {}} />);
    await screen.findByRole("button", { name: "语音操控：待命中" });
    emitState({ phase: "recording" });
    const bar = await screen.findByRole("status", {
      name: "语音操控：录音中，松开热键结束",
    });
    expect(bar).toHaveClass("whitespace-nowrap");
    expect(bar.textContent).toContain("录音中 0:00");
    expect(bar.textContent).toContain("松开发送");
  });

  it("录音中显示临时文字（aria-live），终稿/离开录音态后清空", async () => {
    render(<VcPill onOpenSettings={() => {}} />);
    await screen.findByRole("button", { name: "语音操控：待命中" });
    emitState({ phase: "recording" });
    emit("vc-partial", {
      utteranceId: "u1",
      seq: 1,
      text: "帮我打开计算",
    });
    const live = await screen.findByLabelText("识别中的临时文字");
    expect(live).toHaveAttribute("aria-live", "polite");
    expect(live).toHaveTextContent("帮我打开计算");

    // 同句更高序号刷新；乱序/错句丢弃
    emit("vc-partial", { utteranceId: "u1", seq: 2, text: "帮我打开计算器" });
    await waitFor(() =>
      expect(live).toHaveTextContent("帮我打开计算器"),
    );
    emit("vc-partial", { utteranceId: "u1", seq: 1, text: "旧文字" });
    emit("vc-partial", { utteranceId: "u2", seq: 9, text: "错句" });
    expect(live).toHaveTextContent("帮我打开计算器");

    // 终稿到达：临时字清空，转入发送中卡片
    emit("vc-transcript-ready", { turnId: "t1", text: "帮我打开计算器" });
    await waitFor(() =>
      expect(screen.queryByLabelText("识别中的临时文字")).toBeNull(),
    );
    expect(screen.getByText("帮我打开计算器")).toBeInTheDocument();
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
      code: "VC_MIC_DENIED",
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

  it("无语音等非设置类错误展示普通错误卡片（可收起），不把用户往设置页推", async () => {
    const onOpenSettings = vi.fn();
    render(<VcPill onOpenSettings={onOpenSettings} />);
    await screen.findByRole("button", { name: "语音操控：待命中" });
    emitState({ phase: "error", code: "no_speech", message: "没有识别到语音" });
    expect(
      await screen.findByRole("alert"),
    ).toHaveTextContent("没有识别到语音");
    expect(
      screen.queryByRole("button", { name: /语音操控出错/ }),
    ).toBeNull();
    const user = userEvent.setup();
    await user.click(screen.getByRole("button", { name: "收起" }));
    expect(
      await screen.findByRole("button", { name: "语音操控：待命中" }),
    ).toBeInTheDocument();
    expect(onOpenSettings).not.toHaveBeenCalled();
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

  it("PTT 发送中/处理中收到 turn_pending 不翻错误卡，卡片内显示轻提示", async () => {
    render(<VcPill onOpenSettings={() => {}} />);
    await screen.findByRole("button", { name: "语音操控：待命中" });
    const note = "上一轮语音指令正在处理中，请稍候";

    emit("vc-transcript-ready", { turnId: "t1", text: "帮我打开计算器" });
    await screen.findByRole("region", { name: "语音操控：发送中" });
    emitState({ phase: "error", code: "turn_pending", message: note });
    await waitFor(() => {
      const sending = screen.getByRole("region", { name: "语音操控：发送中" });
      expect(within(sending).getByRole("note")).toHaveTextContent(note);
      expect(screen.queryByRole("alert")).toBeNull();
    });
    emit("vc-turn-accepted", {
      turnId: "t1",
      sessionId: "s1",
      text: "帮我打开计算器",
    });
    await screen.findByRole("region", { name: "语音操控：处理中" });
    emitState({ phase: "error", code: "turn_pending", message: note });
    await waitFor(() => {
      const working = screen.getByRole("region", { name: "语音操控：处理中" });
      expect(within(working).getByRole("note")).toHaveTextContent(note);
      expect(screen.queryByRole("alert")).toBeNull();
    });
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

  it("vc-confirm 事件把处理中卡片切到待确认，工具完成后恢复", async () => {
    render(<VcPill onOpenSettings={() => {}} />);
    await screen.findByRole("button", { name: "语音操控：待命中" });
    emit("vc-transcript-ready", { turnId: "tc", text: "点击删除按钮" });
    emit("vc-turn-accepted", {
      turnId: "tc",
      sessionId: "sc",
      text: "点击删除按钮",
    });
    await screen.findByRole("region", { name: "语音操控：处理中" });
    act(() =>
      emit("vc-confirm", {
        id: "c1",
        tool: "ui_click",
        detail: "点击「删除」",
      }),
    );
    const pending = await screen.findByRole("region", {
      name: "语音操控：待确认",
    });
    expect(pending.textContent).toContain("待确认：ui_click");
    act(() =>
      emit("bot-tool-done", { sessionId: "sc", id: "tool-1" }),
    );
    await screen.findByRole("region", { name: "语音操控：处理中" });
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

  it("bot-ask 在浮窗显示问题与选项，点选项直接提交；resolved 后收成结论行", async () => {
    const onAskRespond = vi.fn().mockResolvedValue(undefined);
    render(<VcPill onOpenSettings={() => {}} onAskRespond={onAskRespond} />);
    await screen.findByRole("button", { name: "语音操控：待命中" });
    const user = userEvent.setup();
    enterWorking();

    emit("bot-ask", {
      sessionId: "s1",
      questionId: "q1",
      question: "用哪个方案？\n第二行补充",
      why: "需要你定方向",
      options: ["甲方案", "乙方案"],
      assumption: "甲方案",
      source: null,
    });
    const card = await screen.findByRole("region", {
      name: "语音操控：需要你决定",
    });
    expect(within(card).getByText(/用哪个方案？/)).toBeInTheDocument();
    expect(within(card).getByText("问这个：需要你定方向")).toBeInTheDocument();
    expect(within(card).getByText("未回答时按：甲方案 继续")).toBeInTheDocument();
    expect(within(card).getByRole("button", { name: "选项 A：甲方案" })).toBeInTheDocument();
    expect(within(card).getByRole("button", { name: "选项 B：乙方案" })).toBeInTheDocument();
    expect(within(card).getByRole("button", { name: "按假设继续" })).toBeInTheDocument();
    expect(within(card).getByRole("button", { name: "在主窗口查看" })).toBeInTheDocument();

    await user.click(within(card).getByRole("button", { name: "选项 B：乙方案" }));
    expect(onAskRespond).toHaveBeenCalledTimes(1);
    expect(onAskRespond).toHaveBeenCalledWith(
      expect.objectContaining({
        questionId: "q1",
        source: null,
        options: ["甲方案", "乙方案"],
      }),
      "answer",
      "乙方案",
    );

    emit("bot-ask-resolved", {
      sessionId: "s1",
      questionId: "q1",
      action: "answer",
      answer: "乙方案",
    });
    const working = await screen.findByRole("region", {
      name: "语音操控：处理中",
    });
    expect(within(working).getByText("→ 乙方案")).toBeInTheDocument();
    expect(within(working).queryByRole("button", { name: "选项 B：乙方案" })).toBeNull();
    expect(within(working).getByLabelText("机器人回复")).toBeInTheDocument();
  });

  it("按假设继续提交 assume 动作，resolved 后显示已按假设继续", async () => {
    const onAskRespond = vi.fn().mockResolvedValue(undefined);
    render(<VcPill onOpenSettings={() => {}} onAskRespond={onAskRespond} />);
    await screen.findByRole("button", { name: "语音操控：待命中" });
    const user = userEvent.setup();
    enterWorking();

    emit("bot-ask", {
      sessionId: "s1",
      questionId: "q1",
      question: "选哪个？",
      options: ["甲", "乙"],
      assumption: "甲",
    });
    const card = await screen.findByRole("region", {
      name: "语音操控：需要你决定",
    });
    await user.click(within(card).getByRole("button", { name: "按假设继续" }));
    expect(onAskRespond).toHaveBeenCalledWith(
      expect.objectContaining({ questionId: "q1" }),
      "assume",
      undefined,
    );

    emit("bot-ask-resolved", {
      sessionId: "s1",
      questionId: "q1",
      action: "assume",
      answer: null,
    });
    const working = await screen.findByRole("region", {
      name: "语音操控：处理中",
    });
    expect(within(working).getByText("→ 已按假设继续：甲")).toBeInTheDocument();
  });

  it("MCP 输入请求显示选项与忽略按钮，应答后不回显应答值", async () => {
    const onAskRespond = vi.fn().mockResolvedValue(undefined);
    render(<VcPill onOpenSettings={() => {}} onAskRespond={onAskRespond} />);
    await screen.findByRole("button", { name: "语音操控：待命中" });
    const user = userEvent.setup();
    enterWorking();

    emit("bot-ask", {
      sessionId: "s1",
      questionId: "elicit:1",
      question: "[MCP 服务器「日历」请求输入] 允许访问吗？",
      why: "",
      options: ["允许", "不允许"],
      assumption: "",
      source: "mcp_elicit",
    });
    const card = await screen.findByRole("region", {
      name: "语音操控：MCP 输入请求",
    });
    expect(within(card).queryByText(/未回答时按/)).toBeNull();
    expect(within(card).getByTestId("vc-pill-ask-hint")).toHaveTextContent(
      "说「忽略」拒绝",
    );
    const ignore = within(card).getByRole("button", { name: "忽略" });
    expect(ignore).toBeInTheDocument();
    await user.click(within(card).getByRole("button", { name: "选项 A：允许" }));
    expect(onAskRespond).toHaveBeenCalledWith(
      expect.objectContaining({ questionId: "elicit:1", source: "mcp_elicit" }),
      "answer",
      "允许",
    );

    emit("bot-ask-resolved", {
      sessionId: "s1",
      questionId: "elicit:1",
      action: "answer",
      answer: "[MCP 应答，值不落日志]",
    });
    const working = await screen.findByRole("region", {
      name: "语音操控：处理中",
    });
    expect(
      within(working).getByText("→ 已提交（应答值不回显）"),
    ).toBeInTheDocument();
    expect(within(working).queryByText(/值不落日志/)).toBeNull();

    // 第二问：忽略（dismiss）→ 已拒绝该输入请求
    emit("bot-ask", {
      sessionId: "s1",
      questionId: "elicit:2",
      question: "[MCP 服务器「日历」请求输入] 填写备注",
      options: [],
      source: "mcp_elicit",
    });
    const second = await screen.findByRole("region", {
      name: "语音操控：MCP 输入请求",
    });
    expect(within(second).getByText(/需要填写文字/)).toBeInTheDocument();
    await user.click(within(second).getByRole("button", { name: "忽略" }));
    expect(onAskRespond).toHaveBeenLastCalledWith(
      expect.objectContaining({ questionId: "elicit:2" }),
      "assume",
      undefined,
    );
    emit("bot-ask-resolved", {
      sessionId: "s1",
      questionId: "elicit:2",
      action: "dismiss",
      answer: null,
    });
    const settled = await screen.findByRole("region", {
      name: "语音操控：处理中",
    });
    expect(within(settled).getByText("→ 已拒绝该输入请求")).toBeInTheDocument();
  });

  it("回答提交失败时卡片内提示错误并恢复可点", async () => {
    const onAskRespond = vi.fn().mockRejectedValue(new Error("应答失败：网络断开"));
    render(<VcPill onOpenSettings={() => {}} onAskRespond={onAskRespond} />);
    await screen.findByRole("button", { name: "语音操控：待命中" });
    const user = userEvent.setup();
    enterWorking();

    emit("bot-ask", {
      sessionId: "s1",
      questionId: "q1",
      question: "选哪个？",
      options: ["甲方案"],
      assumption: "甲方案",
    });
    const card = await screen.findByRole("region", {
      name: "语音操控：需要你决定",
    });
    const option = within(card).getByRole("button", { name: "选项 A：甲方案" });
    await user.click(option);
    const alert = await screen.findByRole("alert");
    expect(within(alert).getByText("应答失败：网络断开")).toBeInTheDocument();
    expect(option).toBeEnabled();
    await user.click(option);
    expect(onAskRespond).toHaveBeenCalledTimes(2);
  });

  it("无选项提问提示到主窗口输入；expired 终态展示未获回答已按假设继续", async () => {
    render(<VcPill onOpenSettings={() => {}} onAskRespond={vi.fn()} />);
    await screen.findByRole("button", { name: "语音操控：待命中" });
    enterWorking();

    emit("bot-ask", {
      sessionId: "s1",
      questionId: "q2",
      question: "叫什么名字？",
      options: [],
      assumption: "叫小助手",
    });
    const card = await screen.findByRole("region", {
      name: "语音操控：需要你决定",
    });
    expect(within(card).getByText(/这道题没有选项/)).toBeInTheDocument();
    expect(within(card).getByTestId("vc-pill-ask-hint")).toHaveTextContent(
      "可说「按假设继续」或「忽略」",
    );
    expect(within(card).queryByRole("group", { name: "回答选项" })).toBeNull();
    expect(
      within(card).getByRole("button", { name: "按假设继续" }),
    ).toBeInTheDocument();
    expect(
      within(card).getByRole("button", { name: "在主窗口查看" }),
    ).toBeInTheDocument();

    emit("bot-ask-resolved", {
      sessionId: "s1",
      questionId: "q2",
      action: "expired",
      answer: null,
    });
    const working = await screen.findByRole("region", {
      name: "语音操控：处理中",
    });
    expect(
      within(working).getByText("→ 未获回答，已按假设继续：叫小助手"),
    ).toBeInTheDocument();
  });

  it("提问卡上点停止：显示正在停止并禁用选项，避免停止竞态下误答", async () => {
    const onStop = vi.fn();
    const onAskRespond = vi.fn().mockResolvedValue(undefined);
    render(
      <VcPill
        onOpenSettings={() => {}}
        onStop={onStop}
        onAskRespond={onAskRespond}
      />,
    );
    await screen.findByRole("button", { name: "语音操控：待命中" });
    const user = userEvent.setup();
    enterWorking();

    emit("bot-ask", {
      sessionId: "s1",
      questionId: "q1",
      question: "选哪个？",
      options: ["甲方案", "乙方案"],
      assumption: "甲方案",
    });
    const card = await screen.findByRole("region", {
      name: "语音操控：需要你决定",
    });
    await user.click(within(card).getByRole("button", { name: "停止生成" }));
    expect(onStop).toHaveBeenCalledWith("s1");
    expect(within(card).getByText("正在停止…")).toBeInTheDocument();
    expect(
      within(card).getByRole("button", { name: "选项 A：甲方案" }),
    ).toBeDisabled();
    expect(
      within(card).getByRole("button", { name: "按假设继续" }),
    ).toBeDisabled();
    await user.click(within(card).getByRole("button", { name: "选项 A：甲方案" }));
    expect(onAskRespond).not.toHaveBeenCalled();
  });

  it("错会话 / 缺字段的 bot-ask 与未知终态不影响浮窗", async () => {
    render(<VcPill onOpenSettings={() => {}} onAskRespond={vi.fn()} />);
    await screen.findByRole("button", { name: "语音操控：待命中" });
    enterWorking();

    emit("bot-ask", {
      sessionId: "other",
      questionId: "q1",
      question: "别的会话的提问",
      options: ["甲"],
    });
    emit("bot-ask", { sessionId: "s1", questionId: "q2" });
    emit("bot-ask-resolved", {
      sessionId: "s1",
      questionId: "q1",
      action: "bogus",
    });
    const working = await screen.findByRole("region", {
      name: "语音操控：处理中",
    });
    expect(within(working).getByText("正在思考…")).toBeInTheDocument();
    expect(
      screen.queryByRole("region", { name: "语音操控：需要你决定" }),
    ).toBeNull();
  });

  it("停止失败（返回 0 / 命令拒绝）恢复可再次点击，不卡在正在停止…", async () => {
    const onStop = vi.fn().mockResolvedValue(0);
    render(<VcPill onOpenSettings={() => {}} onStop={onStop} />);
    await screen.findByRole("button", { name: "语音操控：待命中" });
    const user = userEvent.setup();
    enterWorking();
    await screen.findByRole("region", { name: "语音操控：处理中" });

    const stopBtn = screen.getByRole("button", { name: "停止生成" });
    await user.click(stopBtn);
    expect(onStop).toHaveBeenCalledTimes(1);
    await waitFor(() => {
      expect(stopBtn).toBeEnabled();
    });
    expect(screen.queryByText("正在停止…")).toBeNull();

    onStop.mockRejectedValueOnce(new Error("vc_stop 失败"));
    await user.click(stopBtn);
    expect(onStop).toHaveBeenCalledTimes(2);
    await waitFor(() => {
      expect(stopBtn).toBeEnabled();
    });
    expect(screen.queryByText("正在停止…")).toBeNull();
  });

  it("vc-confirm-resolved 按 id 清掉待确认回到处理中，错归属的 vc-confirm 不生效", async () => {
    render(<VcPill onOpenSettings={() => {}} />);
    await screen.findByRole("button", { name: "语音操控：待命中" });
    enterWorking();
    await screen.findByRole("region", { name: "语音操控：处理中" });

    act(() =>
      emit("vc-confirm", {
        id: "c-stale",
        tool: "ui_click",
        detail: "上一轮",
        sessionId: "s1",
        turnId: "t0",
      }),
    );
    expect(
      screen.queryByRole("region", { name: "语音操控：待确认" }),
    ).toBeNull();

    act(() =>
      emit("vc-confirm", {
        id: "c9",
        tool: "ui_click",
        detail: "点击删除",
        sessionId: "s1",
        turnId: "t1",
      }),
    );
    const pending = await screen.findByRole("region", {
      name: "语音操控：待确认",
    });
    expect(pending.textContent).toContain("待确认：ui_click");

    act(() => emit("vc-confirm-resolved", { id: "c-other" }));
    expect(
      screen.getByRole("region", { name: "语音操控：待确认" }),
    ).toBeInTheDocument();

    act(() => emit("vc-confirm-resolved", { id: "c9" }));
    await screen.findByRole("region", { name: "语音操控：处理中" });
    expect(
      screen.queryByRole("region", { name: "语音操控：待确认" }),
    ).toBeNull();
  });
  it("浮窗确认卡：按原因分级展示并可直接始终信任 / 拒绝 / 确认", async () => {
    const onConfirmRespond = vi.fn().mockResolvedValue(undefined);
    render(
      <VcPill
        onOpenSettings={() => {}}
        onConfirmRespond={onConfirmRespond}
      />,
    );
    await screen.findByRole("button", { name: "语音操控：待命中" });
    enterWorking("s1", "帮我点击购买按钮");
    await screen.findByRole("region", { name: "语音操控：处理中" });
    act(() =>
      emit("vc-confirm", {
        id: "c1",
        tool: "ui_click",
        detail: "在「Chrome」的「购买」按钮上点击",
        kind: "danger",
        reason: "untrusted_app",
        severity: "normal",
        trustApp: "Google Chrome",
        sessionId: "s1",
        turnId: "t1",
      }),
    );
    const card = await screen.findByRole("region", {
      name: "语音操控：待确认",
    });
    expect(card.textContent).toContain("待确认：ui_click");
    expect(
      within(card).getByTestId("vc-pill-confirm-badge").textContent,
    ).toBe("需确认");
    expect(
      within(card).getByTestId("vc-pill-confirm-reason").textContent,
    ).toContain("应用不在信任名单");
    expect(
      within(card).getByTestId("vc-pill-confirm-detail").textContent,
    ).toContain("购买");
    expect(
      within(card).getByTestId("vc-pill-confirm-hint").textContent,
    ).toContain("语音说「确认」或「取消」");
    const user = userEvent.setup();
    await user.click(
      within(card).getByRole("button", { name: "始终信任「Google Chrome」" }),
    );
    expect(onConfirmRespond).toHaveBeenCalledTimes(1);
    expect(onConfirmRespond).toHaveBeenCalledWith(
      expect.objectContaining({
        id: "c1",
        kind: "danger",
        reason: "untrusted_app",
        severity: "normal",
        trustApp: "Google Chrome",
      }),
      true,
      true,
    );
    await screen.findByRole("region", { name: "语音操控：处理中" });
  });

  it("浮窗确认卡：高危动作标高危且无始终信任，确认回传 approved", async () => {
    const onConfirmRespond = vi.fn().mockResolvedValue(undefined);
    render(
      <VcPill
        onOpenSettings={() => {}}
        onConfirmRespond={onConfirmRespond}
      />,
    );
    await screen.findByRole("button", { name: "语音操控：待命中" });
    enterWorking();
    await screen.findByRole("region", { name: "语音操控：处理中" });
    act(() =>
      emit("vc-confirm", {
        id: "c2",
        tool: "ui_click",
        detail: "点击「发送」",
        kind: "danger",
        reason: "irreversible_action",
        severity: "high",
        sessionId: "s1",
        turnId: "t1",
      }),
    );
    const card = await screen.findByRole("region", {
      name: "语音操控：待确认",
    });
    expect(
      within(card).getByTestId("vc-pill-confirm-badge").textContent,
    ).toBe("高危");
    expect(within(card).getByText("触发原因：不可逆动作")).toBeInTheDocument();
    expect(
      within(card).queryByRole("button", { name: /始终信任/ }),
    ).toBeNull();
    const user = userEvent.setup();
    await user.click(within(card).getByRole("button", { name: "确认" }));
    expect(onConfirmRespond).toHaveBeenCalledWith(
      expect.objectContaining({ id: "c2", severity: "high" }),
      true,
      null,
    );
    await screen.findByRole("region", { name: "语音操控：处理中" });
  });

  it("浮窗确认卡：整屏坐标目标展示触发原因且无始终信任", async () => {
    const onConfirmRespond = vi.fn().mockResolvedValue(undefined);
    render(
      <VcPill
        onOpenSettings={() => {}}
        onConfirmRespond={onConfirmRespond}
      />,
    );
    await screen.findByRole("button", { name: "语音操控：待命中" });
    enterWorking();
    await screen.findByRole("region", { name: "语音操控：处理中" });
    act(() =>
      emit("vc-confirm", {
        id: "c-screen",
        tool: "ui_mouse",
        detail: "在整屏坐标（窗口外目标）里点击坐标 (960, 30)",
        kind: "danger",
        reason: "screen_target",
        severity: "normal",
        sessionId: "s1",
        turnId: "t1",
      }),
    );
    const card = await screen.findByRole("region", {
      name: "语音操控：待确认",
    });
    expect(
      within(card).getByText("触发原因：整屏坐标（窗口外目标）操作"),
    ).toBeInTheDocument();
    expect(
      within(card).queryByRole("button", { name: /始终信任/ }),
    ).toBeNull();
  });

  it("浮窗确认卡：文件访问三选一（拒绝 / 始终允许该目录 / 允许一次）", async () => {
    const onConfirmRespond = vi.fn().mockResolvedValue(undefined);
    render(
      <VcPill
        onOpenSettings={() => {}}
        onConfirmRespond={onConfirmRespond}
      />,
    );
    await screen.findByRole("button", { name: "语音操控：待命中" });
    enterWorking();
    await screen.findByRole("region", { name: "语音操控：处理中" });
    act(() =>
      emit("vc-confirm", {
        id: "c-file",
        tool: "read_text_file",
        detail: "读取白名单外路径：/tmp/a.txt",
        kind: "file_access",
        reason: "file_access",
        severity: "normal",
        sessionId: "s1",
        turnId: "t1",
      }),
    );
    const card = await screen.findByRole("region", {
      name: "语音操控：待确认",
    });
    expect(
      within(card).getByTestId("vc-pill-confirm-badge").textContent,
    ).toBe("文件访问");
    const user = userEvent.setup();
    await user.click(
      within(card).getByRole("button", { name: "始终允许该目录" }),
    );
    expect(onConfirmRespond).toHaveBeenCalledWith(
      expect.objectContaining({ id: "c-file", kind: "file_access" }),
      true,
      true,
    );
    await screen.findByRole("region", { name: "语音操控：处理中" });
  });

  it("浮窗确认卡：提交失败保留卡面并显示错误，停止中禁用按钮", async () => {
    const onConfirmRespond = vi
      .fn()
      .mockRejectedValue(new Error("确认请求不存在或已超时"));
    render(
      <VcPill
        onOpenSettings={() => {}}
        onConfirmRespond={onConfirmRespond}
      />,
    );
    await screen.findByRole("button", { name: "语音操控：待命中" });
    enterWorking();
    await screen.findByRole("region", { name: "语音操控：处理中" });
    act(() =>
      emit("vc-confirm", {
        id: "c-err",
        tool: "ui_click",
        detail: "点击「删除」",
        kind: "danger",
        reason: "generic_danger",
        severity: "high",
        sessionId: "s1",
        turnId: "t1",
      }),
    );
    const card = await screen.findByRole("region", {
      name: "语音操控：待确认",
    });
    const user = userEvent.setup();
    await user.click(within(card).getByRole("button", { name: "拒绝" }));
    expect(onConfirmRespond).toHaveBeenCalledWith(
      expect.objectContaining({ id: "c-err" }),
      false,
      null,
    );
    expect(await within(card).findByRole("alert")).toBeInTheDocument();
    expect(within(card).getByRole("button", { name: "拒绝" })).toBeEnabled();

    act(() => emit("vc-stop-requested", null));
    expect(await screen.findByText("正在停止…")).toBeInTheDocument();
    expect(within(card).getByRole("button", { name: "拒绝" })).toBeDisabled();
  });

  it("浮窗确认卡：进入回合后从 vc_pending_confirms 还原在途确认，过期与错会话忽略", async () => {
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "vc_state") return { phase: "idle" };
      if (cmd === "vc_pending_confirms") {
        return [
          {
            id: "c-other",
            tool: "ui_click",
            detail: "别的会话",
            kind: "danger",
            reason: "generic_danger",
            severity: "high",
            sessionId: "s-other",
            remainingSecs: 30,
          },
          {
            id: "c-restore",
            tool: "ui_click",
            detail: "点击「删除」",
            kind: "danger",
            reason: "untrusted_app",
            severity: "normal",
            trustApp: "Google Chrome",
            sessionId: "s1",
            remainingSecs: 45,
          },
          {
            id: "c-expired",
            tool: "ui_click",
            detail: "已过期",
            kind: "danger",
            sessionId: "s1",
            remainingSecs: 0,
          },
        ];
      }
      return null;
    });
    render(<VcPill onOpenSettings={() => {}} />);
    await screen.findByRole("button", { name: "语音操控：待命中" });
    enterWorking();
    const card = await screen.findByRole("region", {
      name: "语音操控：待确认",
    });
    expect(card.textContent).toContain("待确认：ui_click");
    expect(
      within(card).getByTestId("vc-pill-confirm-badge").textContent,
    ).toBe("需确认");
    expect(card.textContent).not.toContain("已过期");
    expect(mocks.invokeMock).toHaveBeenCalledWith("vc_pending_confirms");
  });

  it("视觉降级事件在执行中与完成卡片都显示说明，错会话/旧回合忽略", async () => {
    render(<VcPill onOpenSettings={() => {}} />);
    await screen.findByRole("button", { name: "语音操控：待命中" });
    enterWorking();
    const working = await screen.findByRole("region", {
      name: "语音操控：处理中",
    });

    act(() =>
      emit("vc-vision-fallback", {
        sessionId: "s2",
        voiceTurnId: "t1",
        detail: "别的会话",
      }),
    );
    expect(within(working).queryByText("别的会话")).toBeNull();

    act(() =>
      emit("vc-vision-fallback", {
        sessionId: "s1",
        voiceTurnId: "t0",
        detail: "旧回合",
      }),
    );
    expect(within(working).queryByText("旧回合")).toBeNull();

    const note = "当前模型（x）不支持看图，本轮只用控件树文本";
    act(() =>
      emit("vc-vision-fallback", {
        sessionId: "s1",
        voiceTurnId: "t1",
        detail: note,
      }),
    );
    expect(await within(working).findByText(note)).toBeInTheDocument();

    act(() =>
      emit("bot-turn-status", {
        sessionId: "s1",
        status: "completed",
        detail: "",
      }),
    );
    const done = await screen.findByRole("region", {
      name: "语音操控：完成",
    });
    expect(within(done).getByText(note)).toBeInTheDocument();
  });

  it("待命胶囊旁有免提入口，点按触发 onHandsfreeStart", async () => {
    const onHandsfreeStart = vi.fn();
    render(
      <VcPill
        onOpenSettings={() => {}}
        onHandsfreeStart={onHandsfreeStart}
      />,
    );
    await screen.findByRole("button", { name: "语音操控：待命中" });
    const user = userEvent.setup();
    await user.click(screen.getByRole("button", { name: "开启免提" }));
    expect(onHandsfreeStart).toHaveBeenCalledTimes(1);
  });

  it("免提会话：常驻条显示与结束免提，停止只停当前回合保持免提", async () => {
    const onStop = vi.fn().mockResolvedValue(1);
    const onHandsfreeStop = vi.fn();
    render(
      <VcPill
        onOpenSettings={() => {}}
        onStop={onStop}
        onHandsfreeStop={onHandsfreeStop}
      />,
    );
    await screen.findByRole("button", { name: "语音操控：待命中" });
    const user = userEvent.setup();

    act(() => emit("vc-session", { active: true, handsFree: true }));
    const bar = await screen.findByRole("status", {
      name: "语音操控：免提中",
    });
    expect(within(bar).getByText("免提中")).toBeInTheDocument();
    expect(within(bar).getByRole("button", { name: "停止" })).toBeDisabled();

    enterWorking("s1", "帮我查天气");
    const working = await screen.findByRole("region", {
      name: "语音操控：处理中",
    });
    expect(
      within(working).getByText("免提中 · 可直接开口打断"),
    ).toBeInTheDocument();
    // 免提中停止统一走常驻条，卡片不再重复停止按钮
    expect(
      within(working).queryByRole("button", { name: "停止生成" }),
    ).toBeNull();
    await user.click(within(bar).getByRole("button", { name: "停止" }));
    expect(onStop).toHaveBeenCalledWith("s1");
    // 停止当前回合不退出免提
    expect(
      screen.getByRole("status", { name: "语音操控：免提中" }),
    ).toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: "语音操控：待命中" }),
    ).toBeNull();

    await user.click(within(bar).getByRole("button", { name: "结束免提" }));
    expect(onHandsfreeStop).toHaveBeenCalledTimes(1);
  });

  it("免提开口打断显示正在听你改口，临时字与提示在常驻条下展示", async () => {
    render(<VcPill onOpenSettings={() => {}} />);
    await screen.findByRole("button", { name: "语音操控：待命中" });
    act(() => emit("vc-session", { active: true, handsFree: true }));
    enterWorking("s1", "打开音乐");
    await screen.findByRole("region", { name: "语音操控：处理中" });

    act(() =>
      emit("vc-session", {
        active: true,
        handsFree: true,
        notice: "单句已达 30 秒上限，已截断发送",
      }),
    );
    expect(await screen.findByRole("note")).toHaveTextContent(
      "单句已达 30 秒上限，已截断发送",
    );

    act(() =>
      emit("vc-barge-in", { interruptedTurnId: "t1", utteranceId: "u2" }),
    );
    expect(await screen.findByText("正在听你改口…")).toBeInTheDocument();
    // 免提条停止按钮在打断收束前禁用，避免重复停止
    expect(screen.getByRole("button", { name: "停止" })).toBeDisabled();

    act(() => emit("vc-partial", { utteranceId: "u2", seq: 1, text: "换一首" }));
    expect(await screen.findByLabelText("识别中的临时文字")).toHaveTextContent(
      "换一首",
    );

    act(() => emit("vc-session", { active: false, handsFree: false }));
    await screen.findByRole("button", { name: "语音操控：待命中" });
    expect(
      screen.queryByRole("status", { name: "语音操控：免提中" }),
    ).toBeNull();
    expect(screen.queryByLabelText("识别中的临时文字")).toBeNull();
  });

  it("免提下提问卡与确认卡仍展示常驻条且可正常应答", async () => {
    const onAskRespond = vi.fn().mockResolvedValue(undefined);
    const onConfirmRespond = vi.fn().mockResolvedValue(undefined);
    render(
      <VcPill
        onOpenSettings={() => {}}
        onAskRespond={onAskRespond}
        onConfirmRespond={onConfirmRespond}
      />,
    );
    await screen.findByRole("button", { name: "语音操控：待命中" });
    const user = userEvent.setup();
    act(() => emit("vc-session", { active: true, handsFree: true }));
    enterWorking("s1", "帮我选方案");
    await screen.findByRole("region", { name: "语音操控：处理中" });

    act(() =>
      emit("bot-ask", {
        sessionId: "s1",
        questionId: "q1",
        question: "用哪个方案？",
        options: ["甲方案", "乙方案"],
        assumption: "甲方案",
      }),
    );
    const askCard = await screen.findByRole("region", {
      name: "语音操控：需要你决定",
    });
    expect(
      screen.getByRole("status", { name: "语音操控：免提中" }),
    ).toBeInTheDocument();
    expect(
      within(askCard).queryByRole("button", { name: "停止生成" }),
    ).toBeNull();
    await user.click(within(askCard).getByRole("button", { name: "选项 B：乙方案" }));
    expect(onAskRespond).toHaveBeenCalledWith(
      expect.objectContaining({ questionId: "q1" }),
      "answer",
      "乙方案",
    );
    act(() =>
      emit("bot-ask-resolved", {
        sessionId: "s1",
        questionId: "q1",
        action: "answer",
        answer: "乙方案",
      }),
    );
    await screen.findByRole("region", { name: "语音操控：处理中" });

    act(() =>
      emit("vc-confirm", {
        id: "c1",
        tool: "ui_click",
        detail: "点击「替换」",
        kind: "danger",
        reason: "untrusted_app",
        severity: "normal",
        sessionId: "s1",
        turnId: "t1",
      }),
    );
    const confirmCard = await screen.findByRole("region", {
      name: "语音操控：待确认",
    });
    expect(
      screen.getByRole("status", { name: "语音操控：免提中" }),
    ).toBeInTheDocument();
    expect(
      within(confirmCard).queryByRole("button", { name: "停止生成" }),
    ).toBeNull();
    await user.click(
      within(confirmCard).getByRole("button", { name: "拒绝" }),
    );
    expect(onConfirmRespond).toHaveBeenCalledWith(
      expect.objectContaining({ id: "c1" }),
      false,
      null,
    );
  });

  it("D-9 鼠标抢占：暂停卡覆盖处理中卡片，继续/收起回待命，30 秒自动收起", async () => {
    render(<VcPill onOpenSettings={() => {}} />);
    expect(
      await screen.findByRole("button", { name: "语音操控：待命中" }),
    ).toBeInTheDocument();
    vi.useFakeTimers();
    try {
      act(() => enterWorking("s1", "帮我查天气"));
      expect(
        screen.getByRole("region", { name: "语音操控：处理中" }),
      ).toBeInTheDocument();

      // 错回合的迟到暂停事件不得生效
      act(() => emit("vc-paused", { reason: "mouse", turnId: "t-other" }));
      expect(
        screen.queryByRole("region", { name: "语音操控：已暂停" }),
      ).toBeNull();

      act(() => emit("vc-paused", { reason: "mouse", turnId: "t1" }));
      const paused = screen.getByRole("region", { name: "语音操控：已暂停" });
      expect(paused).toHaveTextContent("已暂停：检测到你在操作鼠标");
      expect(
        screen.queryByRole("region", { name: "语音操控：处理中" }),
      ).toBeNull();
      // 旧轮迟到的终态不遮暂停卡
      act(() =>
        emit("bot-turn-status", {
          sessionId: "s1",
          status: "interrupted",
          detail: "已暂停",
        }),
      );
      expect(
        screen.getByRole("region", { name: "语音操控：已暂停" }),
      ).toBeInTheDocument();

      fireEvent.click(screen.getByRole("button", { name: "继续" }));
      expect(
        screen.getByRole("button", { name: "语音操控：待命中" }),
      ).toBeInTheDocument();
      expect(
        screen.queryByRole("region", { name: "语音操控：已暂停" }),
      ).toBeNull();

      // 再次暂停后点「收起」也回待命
      act(() => enterWorking("s2", "再来一次"));
      expect(
        screen.getByRole("region", { name: "语音操控：处理中" }),
      ).toBeInTheDocument();
      act(() => emit("vc-paused", { reason: "mouse", turnId: "t1" }));
      expect(
        screen.getByRole("region", { name: "语音操控：已暂停" }),
      ).toBeInTheDocument();
      fireEvent.click(screen.getByRole("button", { name: "收起" }));
      expect(
        screen.getByRole("button", { name: "语音操控：待命中" }),
      ).toBeInTheDocument();

      // 30 秒无操作自动回待命
      act(() => enterWorking("s3", "第三次"));
      expect(
        screen.getByRole("region", { name: "语音操控：处理中" }),
      ).toBeInTheDocument();
      act(() => emit("vc-paused", { reason: "mouse", turnId: "t1" }));
      expect(
        screen.getByRole("region", { name: "语音操控：已暂停" }),
      ).toBeInTheDocument();
      act(() => {
        vi.advanceTimersByTime(29999);
      });
      expect(
        screen.getByRole("region", { name: "语音操控：已暂停" }),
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

  it("D-9 免提暂停卡：常驻条保留，继续后保持免提聆听", async () => {
    render(<VcPill onOpenSettings={() => {}} />);
    await screen.findByRole("button", { name: "语音操控：待命中" });
    const user = userEvent.setup();
    act(() => emit("vc-session", { active: true, handsFree: true }));
    enterWorking("s1", "帮我查天气");
    await screen.findByRole("region", { name: "语音操控：处理中" });
    act(() => emit("vc-paused", { reason: "mouse", turnId: "t1" }));
    const paused = await screen.findByRole("region", {
      name: "语音操控：已暂停",
    });
    expect(paused).toHaveTextContent("已暂停：检测到你在操作鼠标");
    expect(
      screen.getByRole("status", { name: "语音操控：免提中" }),
    ).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "继续" }));
    await waitFor(() =>
      expect(
        screen.queryByRole("region", { name: "语音操控：已暂停" }),
      ).toBeNull(),
    );
    expect(
      screen.getByRole("status", { name: "语音操控：免提中" }),
    ).toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: "语音操控：待命中" }),
    ).toBeNull();
  });

});
