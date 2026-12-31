import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { VcPill } from "./VcPill";

/** 提问卡字母徽标与语音作答反馈（独立文件，避免主测试文件超过行数上限） */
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

describe("VcPill 提问卡语音作答", () => {
  beforeEach(() => {
    mocks.eventHandlers.clear();
    mocks.invokeMock.mockReset();
    mocks.invokeMock.mockImplementation(async (cmd: string) =>
      cmd === "vc_state" ? { phase: "idle" } : null,
    );
  });

  it("提问选项按顺序显示 A/B/C/D 徽标与语音提示，点选仍提交选项原文", async () => {
    const onAskRespond = vi.fn().mockResolvedValue(undefined);
    render(<VcPill onOpenSettings={() => {}} onAskRespond={onAskRespond} />);
    await screen.findByRole("button", { name: "语音操控：待命中" });
    const user = userEvent.setup();
    enterWorking();
    emit("bot-ask", {
      sessionId: "s1",
      questionId: "q-four",
      question: "选哪个方案？",
      options: ["甲", "乙", "丙", "丁"],
      assumption: "甲",
    });
    const card = await screen.findByRole("region", {
      name: "语音操控：需要你决定",
    });
    const labels = ["A", "B", "C", "D"];
    labels.forEach((label, i) => {
      const opt = ["甲", "乙", "丙", "丁"][i];
      const btn = within(card).getByRole("button", {
        name: `选项 ${label}：${opt}`,
      });
      expect(within(btn).getByText(label)).toBeInTheDocument();
    });
    const hint = within(card).getByTestId("vc-pill-ask-hint");
    expect(hint).toHaveTextContent("可直接说：A / B / C / D");
    expect(hint).toHaveTextContent("说「取消」停止");
    await user.click(within(card).getByRole("button", { name: "选项 C：丙" }));
    expect(onAskRespond).toHaveBeenCalledWith(
      expect.objectContaining({ questionId: "q-four" }),
      "answer",
      "丙",
    );
  });

  it("待答提问下 PTT 语音作答：保留提问卡并显示录音条/电平/临时字与识别中文案", async () => {
    render(<VcPill onOpenSettings={() => {}} onAskRespond={vi.fn()} />);
    await screen.findByRole("button", { name: "语音操控：待命中" });
    enterWorking();
    emit("bot-ask", {
      sessionId: "s1",
      questionId: "q1",
      question: "选哪个方案？",
      options: ["甲方案", "乙方案"],
      assumption: "甲方案",
    });
    const card = await screen.findByRole("region", {
      name: "语音操控：需要你决定",
    });

    emitState({ phase: "recording" });
    const listening = await within(card).findByRole("status", {
      name: "正在听你回答",
    });
    expect(listening).toHaveAttribute("data-testid", "vc-pill-ask-listening");
    expect(listening).toHaveTextContent("说 A / B / C / D 或选项内容");
    expect(within(card).getByText("选哪个方案？")).toBeInTheDocument();
    act(() => emit("vc-level", { level: 0.8 }));
    const bars = Array.from(
      listening.querySelectorAll<HTMLElement>(".vc-pill-wave-bar"),
    );
    expect(bars).toHaveLength(5);
    expect(bars[bars.length - 1].style.height).toBe("68%");

    act(() =>
      emit("vc-partial", {
        utteranceId: "u-answer",
        seq: 1,
        text: "选乙",
      }),
    );
    const partial = await within(card).findByLabelText("识别中的临时文字");
    expect(partial).toHaveTextContent("选乙");

    emitState({ phase: "finalizing" });
    const transcribing = await within(card).findByRole("status", {
      name: "正在识别回答",
    });
    expect(transcribing).toHaveTextContent("正在识别回答…");
    expect(within(card).queryByTestId("vc-pill-ask-listening")).toBeNull();
    expect(within(card).queryByLabelText("识别中的临时文字")).toBeNull();

    emitState({ phase: "idle" });
    await waitFor(() =>
      expect(within(card).queryByTestId("vc-pill-ask-transcribing")).toBeNull(),
    );
    expect(
      screen.getByRole("region", { name: "语音操控：需要你决定" }),
    ).toBeInTheDocument();
  });
});
