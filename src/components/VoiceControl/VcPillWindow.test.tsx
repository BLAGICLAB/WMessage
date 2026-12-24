import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { VcPillWindow } from "./VcPillWindow";

/** 浮窗壳：量内容尺寸上报给后端收拢窗口；点按胶囊调 vc_pill_open_settings */
const mocks = vi.hoisted(() => ({
  invokeMock: vi.fn(),
}));

vi.mock("@tauri-apps/api/core", () => ({
  invoke: mocks.invokeMock,
}));
vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn(async () => () => {}),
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
const rectSpy = vi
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

beforeEach(() => {
  mocks.invokeMock.mockReset();
  mocks.invokeMock.mockImplementation(async (cmd: string) =>
    cmd === "vc_state" ? { phase: "idle" } : null,
  );
  globalThis.ResizeObserver = ResizeObserverStub as never;
});

afterEach(() => {
  globalThis.ResizeObserver = originalRO;
  rectSpy.mockClear();
});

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
});
