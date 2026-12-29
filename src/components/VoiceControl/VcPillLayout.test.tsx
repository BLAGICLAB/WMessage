import { act, render, screen, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { VcPill } from "./VcPill";

/** 浮窗展开布局：转录完整显示与确认卡操作行单行不换行 */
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
  act(() => {
    mocks.eventHandlers.get(event)?.(payload);
  });
}

function enterWorking(sessionId: string, text: string) {
  emit("vc-transcript-ready", { turnId: "t1", text });
  emit("vc-turn-accepted", { turnId: "t1", sessionId, text });
}

describe("VcPill 展开布局", () => {
  beforeEach(() => {
    mocks.eventHandlers.clear();
    mocks.invokeMock.mockReset();
    mocks.invokeMock.mockImplementation(async (cmd: string) =>
      cmd === "vc_state" ? { phase: "idle" } : null,
    );
  });

  it("录音结束展开后「你说」完整显示不截断，长文可滚动", async () => {
    const longText =
      "帮我把桌面上的所有截图整理到按日期命名的文件夹里并删除重复文件";
    render(<VcPill onOpenSettings={() => {}} />);
    await screen.findByRole("button", { name: "语音操控：待命中" });
    emit("vc-transcript-ready", { turnId: "t-long", text: longText });
    const sending = await screen.findByRole("region", {
      name: "语音操控：发送中",
    });
    const sendingText = within(sending).getByText(longText);
    expect(sendingText).not.toHaveClass("truncate");
    expect(sendingText).not.toHaveClass("vc-pill-clamp");
    expect(sendingText).toHaveClass("whitespace-pre-wrap");

    emit("vc-turn-accepted", {
      turnId: "t-long",
      sessionId: "s-long",
      text: longText,
    });
    const working = await screen.findByRole("region", {
      name: "语音操控：处理中",
    });
    expect(within(working).getByText(longText)).not.toHaveClass("truncate");

    emit("bot-turn-status", {
      sessionId: "s-long",
      status: "completed",
      detail: "",
    });
    const done = await screen.findByRole("region", {
      name: "语音操控：完成",
    });
    expect(within(done).getByText(longText)).not.toHaveClass("truncate");
  });

  it("待确认卡操作行不换行，文件访问三选一保持单行", async () => {
    render(<VcPill onOpenSettings={() => {}} />);
    await screen.findByRole("button", { name: "语音操控：待命中" });
    enterWorking("s-confirm", "点击删除按钮");
    await screen.findByRole("region", { name: "语音操控：处理中" });
    emit("vc-confirm", {
      id: "c-file",
      kind: "file_access",
      tool: "fs_delete",
      detail: "删除目录 /Users/demo/Downloads/tmp",
    });
    const card = await screen.findByRole("region", {
      name: "语音操控：待确认",
    });
    const actions = within(card).getByTestId("vc-pill-confirm-actions");
    expect(actions).toHaveClass("flex-nowrap");
    expect(actions).not.toHaveClass("flex-wrap");
    for (const id of [
      "vc-pill-confirm-deny",
      "vc-pill-confirm-always",
      "vc-pill-confirm-approve",
    ]) {
      expect(within(card).getByTestId(id)).toBeInTheDocument();
    }
  });
});
