import { act, render, screen, waitFor, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { VcPill } from "./VcPill";

/** 确认卡语音答复反馈：PTT 录音/收口期在卡面显示正在听与临时字，不冲掉确认卡 */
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
      mocks.eventHandlers.set(event, (payload: unknown) => cb({ payload }));
      return Promise.resolve(() => {
        mocks.eventHandlers.delete(event);
      });
    },
  ),
}));

function emit(event: string, payload: unknown) {
  mocks.eventHandlers.get(event)?.(payload);
}

describe("VcPill 确认卡语音答复反馈", () => {
  beforeEach(() => {
    mocks.eventHandlers.clear();
    mocks.invokeMock.mockReset();
    mocks.invokeMock.mockImplementation(async (cmd: string) =>
      cmd === "vc_state" ? { phase: "idle" } : null,
    );
  });

  it("PTT 录音/收口期显示正在听与临时字，idle 清除提示，确认卡保持待确认", async () => {
    const onConfirmRespond = vi.fn().mockResolvedValue(undefined);
    render(
      <VcPill onOpenSettings={() => {}} onConfirmRespond={onConfirmRespond} />,
    );
    await screen.findByRole("button", { name: "语音操控：待命中" });
    act(() => {
      emit("vc-transcript-ready", { turnId: "t1", text: "帮我点发送" });
      emit("vc-turn-accepted", { turnId: "t1", sessionId: "s1", text: "帮我点发送" });
    });
    await screen.findByRole("region", { name: "语音操控：处理中" });
    act(() =>
      emit("vc-confirm", {
        id: "c-listen",
        tool: "ui_click",
        detail: "点击「发送」",
        kind: "danger",
        reason: "untrusted_app",
        severity: "normal",
        sessionId: "s1",
        turnId: "t1",
      }),
    );
    const card = await screen.findByRole("region", {
      name: "语音操控：待确认",
    });
    expect(within(card).queryByTestId("vc-pill-confirm-listening")).toBeNull();

    act(() => emit("vc-state", { phase: "recording" }));
    const listening = await within(card).findByRole("status", {
      name: "正在听你答复",
    });
    expect(listening.textContent).toContain("正在听你答复…");
    expect(within(card).getByText("待确认：ui_click")).toBeInTheDocument();
    act(() => emit("vc-level", { level: 0.8 }));
    act(() =>
      emit("vc-partial", { utteranceId: "u-answer", seq: 1, text: "确认" }),
    );
    expect(
      await within(card).findByTestId("vc-pill-confirm-partial"),
    ).toHaveTextContent("确认");

    act(() => emit("vc-state", { phase: "finalizing" }));
    expect(
      await within(card).findByRole("status", { name: "正在识别答复" }),
    ).toBeInTheDocument();
    expect(within(card).queryByTestId("vc-pill-confirm-listening")).toBeNull();

    act(() => emit("vc-state", { phase: "idle" }));
    expect(within(card).queryByRole("status", { name: "正在识别答复" })).toBeNull();
    expect(within(card).queryByTestId("vc-pill-confirm-partial")).toBeNull();
    expect(within(card).getByText("待确认：ui_click")).toBeInTheDocument();

    act(() => emit("vc-confirm-resolved", { id: "c-listen" }));
    await waitFor(() =>
      expect(screen.queryByRole("region", { name: "语音操控：待确认" })).toBeNull(),
    );
    expect(screen.queryByRole("status", { name: "正在听你答复" })).toBeNull();
  });
});
