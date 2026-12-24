import { render, screen, waitFor } from "@testing-library/react";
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
  mocks.invokeMock.mockImplementation(async (cmd: string) =>
    cmd === "vc_state" ? { phase: "idle" } : null,
  );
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

  it("执行中停止调 bot_stop，在主窗口查看调 vc_pill_open_main 并带会话号", async () => {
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
    expect(mocks.invokeMock).toHaveBeenCalledWith("bot_stop", {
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
