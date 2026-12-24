import { render, screen, waitFor } from "@testing-library/react";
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
});
