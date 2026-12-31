import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { VcPillWindow } from "./VcPillWindow";

/** 浮窗壳：量内容尺寸上报给后端收拢窗口；点按胶囊调 vc_pill_open_settings */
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

class ResizeObserverStub {
  private cb: ResizeObserverCallback;
  constructor(cb: ResizeObserverCallback) {
    this.cb = cb;
  }
  observe(target: Element) {
    this.cb(
      [{ target } as ResizeObserverEntry],
      this as unknown as ResizeObserver,
    );
  }
  unobserve() {}
  disconnect() {}
}

const originalRO = globalThis.ResizeObserver;
let rectSpy: ReturnType<typeof vi.spyOn>;

beforeEach(() => {
  mocks.handlers.clear();
  mocks.invokeMock.mockReset();
  mocks.invokeMock.mockImplementation(async (cmd: string) => {
    if (cmd === "vc_state") return { phase: "idle" };
    if (cmd === "vc_stop") return 1;
    return null;
  });
  rectSpy = vi
    .spyOn(HTMLElement.prototype, "getBoundingClientRect")
    .mockReturnValue({
      width: 56.2,
      height: 56.1,
      top: 0,
      left: 0,
      right: 56.2,
      bottom: 56.1,
      x: 0,
      y: 0,
      toJSON: () => ({}),
    });
  globalThis.ResizeObserver = ResizeObserverStub as never;
});

afterEach(() => {
  globalThis.ResizeObserver = originalRO;
  rectSpy.mockRestore();
});

function emit(event: string, payload: unknown) {
  mocks.handlers.get(event)?.({ payload });
}

describe("VcPillWindow", () => {
  it("挂载后把内容尺寸上报给 vc_pill_resize（向上取整）", async () => {
    render(<VcPillWindow />);
    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith("vc_pill_resize", {
        width: 57,
        height: 57,
      });
    });
  });

  it("外壳按内容最大宽度量尺寸，不随当前窄窗口折行", () => {
    const { container } = render(<VcPillWindow />);
    expect(container.querySelector(".vc-pill-root")).toHaveClass("w-max");
  });

  it("点按胶囊调 vc_pill_open_settings（唤回主窗口并深链设置）", async () => {
    render(<VcPillWindow />);
    const user = userEvent.setup();
    await user.click(
      await screen.findByRole("button", { name: "语音操控：待命中" }),
    );
    expect(mocks.invokeMock).toHaveBeenCalledWith("vc_pill_open_settings");
  });

  it("录音中取消调 vc_cancel", async () => {
    render(<VcPillWindow />);
    await screen.findByRole("button", { name: "语音操控：待命中" });
    emit("vc-state", { phase: "recording" });
    const user = userEvent.setup();
    await user.click(
      await screen.findByRole("button", { name: "取消录音" }),
    );
    expect(mocks.invokeMock).toHaveBeenCalledWith("vc_cancel");
  });

  it("执行中停止调 vc_stop，在主窗口查看调 vc_pill_open_main 并带会话号", async () => {
    render(<VcPillWindow />);
    await screen.findByRole("button", { name: "语音操控：待命中" });
    emit("vc-transcript-ready", { turnId: "t1", text: "帮我整理桌面" });
    emit("vc-turn-accepted", {
      turnId: "t1",
      sessionId: "s1",
      text: "帮我整理桌面",
    });
    const user = userEvent.setup();
    await user.click(
      await screen.findByRole("button", { name: "停止生成" }),
    );
    expect(mocks.invokeMock).toHaveBeenCalledWith("vc_stop", {
      sessionId: "s1",
    });

    await user.click(
      await screen.findByRole("button", { name: "在主窗口查看" }),
    );
    expect(mocks.invokeMock).toHaveBeenCalledWith("vc_pill_open_main", {
      sessionId: "s1",
    });
    expect(
      await screen.findByRole("region", { name: "语音操控：处理中" }),
    ).toBeInTheDocument();
  });

  it("浮窗提问卡点选项调 ask_respond（带选项文本）", async () => {
    render(<VcPillWindow />);
    await screen.findByRole("button", { name: "语音操控：待命中" });
    emit("vc-transcript-ready", { turnId: "t1", text: "帮我选方案" });
    emit("vc-turn-accepted", {
      turnId: "t1",
      sessionId: "s1",
      text: "帮我选方案",
    });
    emit("bot-ask", {
      sessionId: "s1",
      questionId: "q1",
      question: "用哪个方案？",
      options: ["甲方案", "乙方案"],
      assumption: "甲方案",
    });
    const user = userEvent.setup();
    const card = await screen.findByRole("region", {
      name: "语音操控：需要你决定",
    });
    await user.click(within(card).getByRole("button", { name: "选项 B：乙方案" }));
    expect(mocks.invokeMock).toHaveBeenCalledWith("ask_respond", {
      questionId: "q1",
      action: "answer",
      answer: "乙方案",
    });
  });

  it("浮窗提问卡按假设继续调 ask_respond（answer 传 null）", async () => {
    render(<VcPillWindow />);
    await screen.findByRole("button", { name: "语音操控：待命中" });
    emit("vc-transcript-ready", { turnId: "t1", text: "帮我选方案" });
    emit("vc-turn-accepted", {
      turnId: "t1",
      sessionId: "s1",
      text: "帮我选方案",
    });
    emit("bot-ask", {
      sessionId: "s1",
      questionId: "q1",
      question: "用哪个方案？",
      options: ["甲方案", "乙方案"],
      assumption: "甲方案",
    });
    const user = userEvent.setup();
    const card = await screen.findByRole("region", {
      name: "语音操控：需要你决定",
    });
    await user.click(within(card).getByRole("button", { name: "按假设继续" }));
    expect(mocks.invokeMock).toHaveBeenCalledWith("ask_respond", {
      questionId: "q1",
      action: "assume",
      answer: null,
    });
  });

  it("MCP 输入请求的选项与忽略调 elicit_respond（忽略传空串）", async () => {
    render(<VcPillWindow />);
    await screen.findByRole("button", { name: "语音操控：待命中" });
    emit("vc-transcript-ready", { turnId: "t1", text: "查日程" });
    emit("vc-turn-accepted", {
      turnId: "t1",
      sessionId: "s1",
      text: "查日程",
    });
    emit("bot-ask", {
      sessionId: "s1",
      questionId: "elicit:1",
      question: "[MCP 服务器「日历」请求输入] 允许访问吗？",
      options: ["允许", "不允许"],
      source: "mcp_elicit",
    });
    const user = userEvent.setup();
    const card = await screen.findByRole("region", {
      name: "语音操控：MCP 输入请求",
    });
    await user.click(within(card).getByRole("button", { name: "选项 A：允许" }));
    expect(mocks.invokeMock).toHaveBeenCalledWith("elicit_respond", {
      qid: "elicit:1",
      text: "允许",
    });
    await waitFor(() => {
      expect(
        within(card).getByRole("button", { name: "忽略" }),
      ).toBeEnabled();
    });
    await user.click(within(card).getByRole("button", { name: "忽略" }));
    expect(mocks.invokeMock).toHaveBeenCalledWith("elicit_respond", {
      qid: "elicit:1",
      text: "",
    });
  });

  it("浮窗确认卡点确认调 bot_confirm_response（approved=true, always=null）", async () => {
    render(<VcPillWindow />);
    await screen.findByRole("button", { name: "语音操控：待命中" });
    emit("vc-transcript-ready", { turnId: "t1", text: "帮我点删除" });
    emit("vc-turn-accepted", {
      turnId: "t1",
      sessionId: "s1",
      text: "帮我点删除",
    });
    emit("vc-confirm", {
      id: "c1",
      tool: "ui_click",
      detail: "点击「删除」",
      kind: "danger",
      reason: "untrusted_app",
      severity: "normal",
      trustApp: "Google Chrome",
      sessionId: "s1",
      turnId: "t1",
    });
    const user = userEvent.setup();
    const card = await screen.findByRole("region", {
      name: "语音操控：待确认",
    });
    await user.click(within(card).getByRole("button", { name: "确认" }));
    expect(mocks.invokeMock).toHaveBeenCalledWith("bot_confirm_response", {
      requestId: "c1",
      approved: true,
      always: null,
    });
    await screen.findByRole("region", { name: "语音操控：处理中" });
  });

  it("浮窗确认卡点始终信任调 bot_confirm_response（approved=true, always=true）", async () => {
    render(<VcPillWindow />);
    await screen.findByRole("button", { name: "语音操控：待命中" });
    emit("vc-transcript-ready", { turnId: "t1", text: "帮我点购买" });
    emit("vc-turn-accepted", {
      turnId: "t1",
      sessionId: "s1",
      text: "帮我点购买",
    });
    emit("vc-confirm", {
      id: "c2",
      tool: "ui_click",
      detail: "点击「购买」",
      kind: "danger",
      reason: "untrusted_app",
      severity: "normal",
      trustApp: "Google Chrome",
      sessionId: "s1",
      turnId: "t1",
    });
    const user = userEvent.setup();
    const card = await screen.findByRole("region", {
      name: "语音操控：待确认",
    });
    await user.click(
      within(card).getByRole("button", { name: "始终信任「Google Chrome」" }),
    );
    expect(mocks.invokeMock).toHaveBeenCalledWith("bot_confirm_response", {
      requestId: "c2",
      approved: true,
      always: true,
    });
  });

  it("vc_stop 返回 0 时恢复停止按钮可再次点击，不卡在正在停止…", async () => {
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "vc_state") return { phase: "idle" };
      if (cmd === "vc_stop") return 0;
      return null;
    });
    render(<VcPillWindow />);
    await screen.findByRole("button", { name: "语音操控：待命中" });
    emit("vc-transcript-ready", { turnId: "t1", text: "帮我整理桌面" });
    emit("vc-turn-accepted", {
      turnId: "t1",
      sessionId: "s1",
      text: "帮我整理桌面",
    });
    const user = userEvent.setup();
    const stop = await screen.findByRole("button", { name: "停止生成" });
    await user.click(stop);
    await waitFor(() => {
      expect(stop).toBeEnabled();
    });
    expect(screen.queryByText("正在停止…")).toBeNull();
  });

  it("待命免提入口调 vc_handsfree_start，结束免提调 vc_handsfree_stop", async () => {
    render(<VcPillWindow />);
    await screen.findByRole("button", { name: "语音操控：待命中" });
    const user = userEvent.setup();
    await user.click(screen.getByRole("button", { name: "开启免提" }));
    expect(mocks.invokeMock).toHaveBeenCalledWith("vc_handsfree_start");

    emit("vc-session", { active: true, handsFree: true });
    const bar = await screen.findByRole("status", {
      name: "语音操控：免提中",
    });
    await user.click(within(bar).getByRole("button", { name: "结束免提" }));
    expect(mocks.invokeMock).toHaveBeenCalledWith("vc_handsfree_stop");
  });

  it("挂载从 vc_session_state 恢复免提中状态", async () => {
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "vc_state") return { phase: "idle" };
      if (cmd === "vc_session_state") {
        return { phase: "idle", handsFree: true };
      }
      if (cmd === "vc_stop") return 1;
      return null;
    });
    render(<VcPillWindow />);
    expect(
      await screen.findByRole("status", { name: "语音操控：免提中" }),
    ).toBeInTheDocument();
  });

  it("流式增量与工具字幕不直接触发 vc_pill_resize（回复区固定高度内部滚动）", async () => {
    render(<VcPillWindow />);
    await screen.findByRole("button", { name: "语音操控：待命中" });
    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith("vc_pill_resize", {
        width: 57,
        height: 57,
      });
    });
    const resizeCalls = () =>
      mocks.invokeMock.mock.calls.filter(([cmd]) => cmd === "vc_pill_resize")
        .length;
    const before = resizeCalls();

    emit("vc-transcript-ready", { turnId: "t1", text: "帮我查天气" });
    emit("vc-turn-accepted", {
      turnId: "t1",
      sessionId: "s1",
      text: "帮我查天气",
    });
    emit("bot-tool-running", { sessionId: "s1", id: "c1", name: "web_search" });
    emit("bot-chat-delta", { sessionId: "s1", seq: 1, text: "今天晴，" });
    emit("bot-chat-delta", { sessionId: "s1", seq: 2, text: "气温 20 度" });
    expect(await screen.findByText("今天晴，气温 20 度")).toBeInTheDocument();
    expect(screen.getByText("正在查询网络…")).toBeInTheDocument();
    expect(resizeCalls()).toBe(before);
  });
});
