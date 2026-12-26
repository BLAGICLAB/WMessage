import { render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { VcCursorWindow } from "./VcCursorWindow";

/** 光标浮窗壳：后端经 vc-cursor-visual 广播状态，前端按状态显示光标与涟漪 */
const mocks = vi.hoisted(() => ({
  handlers: new Map<string, (e: { payload: unknown }) => void>(),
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

beforeEach(() => {
  mocks.handlers.clear();
});

function emit(state: string) {
  mocks.handlers.get("vc-cursor-visual")?.({ payload: { state } });
}

async function ready() {
  await waitFor(() =>
    expect(mocks.handlers.has("vc-cursor-visual")).toBe(true),
  );
}

describe("VcCursorWindow", () => {
  it("默认显示 active 光标且无涟漪", async () => {
    render(<VcCursorWindow />);
    await ready();
    const cursor = screen.getByTestId("vc-agent-cursor");
    expect(cursor).toHaveClass("vc-agent-cursor--active");
    expect(cursor.querySelector(".vc-agent-cursor-ring")).toBeNull();
  });

  it("收到 click 状态显示点击涟漪", async () => {
    render(<VcCursorWindow />);
    await ready();
    emit("click");
    const cursor = screen.getByTestId("vc-agent-cursor");
    await waitFor(() =>
      expect(cursor).toHaveClass("vc-agent-cursor--click"),
    );
    expect(cursor.querySelector(".vc-agent-cursor-ring")).not.toBeNull();
  });

  it("拖拽期间保持 drag 涟漪，idle 只清涟漪且保留箭头", async () => {
    render(<VcCursorWindow />);
    await ready();
    emit("drag-start");
    await waitFor(() =>
      expect(screen.getByTestId("vc-agent-cursor")).toHaveClass(
        "vc-agent-cursor--drag-start",
      ),
    );
    emit("drag");
    await waitFor(() =>
      expect(screen.getByTestId("vc-agent-cursor")).toHaveClass(
        "vc-agent-cursor--drag",
      ),
    );
    expect(
      screen
        .getByTestId("vc-agent-cursor")
        .querySelector(".vc-agent-cursor-ring"),
    ).not.toBeNull();
    emit("idle");
    await waitFor(() =>
      expect(screen.getByTestId("vc-agent-cursor")).toHaveClass(
        "vc-agent-cursor--idle",
      ),
    );
    const idleCursor = screen.getByTestId("vc-agent-cursor");
    expect(idleCursor.querySelector(".vc-agent-cursor-ring")).toBeNull();
    expect(idleCursor.querySelector(".vc-agent-cursor-arrow")).not.toBeNull();
  });

  it("右键 / 中键 / 滚轮状态显示对应涟漪", async () => {
    render(<VcCursorWindow />);
    await ready();
    const expectState = async (state: string) => {
      emit(state);
      const cursor = screen.getByTestId("vc-agent-cursor");
      await waitFor(() =>
        expect(cursor).toHaveClass(`vc-agent-cursor--${state}`),
      );
      expect(cursor.querySelector(".vc-agent-cursor-ring")).not.toBeNull();
    };
    await expectState("right-click");
    await expectState("middle-click");
    await expectState("scroll-up");
    await expectState("scroll-down");
  });

  it("未知状态忽略", async () => {
    render(<VcCursorWindow />);
    await ready();
    emit("bogus");
    await waitFor(() =>
      expect(screen.getByTestId("vc-agent-cursor")).toHaveClass(
        "vc-agent-cursor--active",
      ),
    );
    expect(
      screen
        .getByTestId("vc-agent-cursor")
        .querySelector(".vc-agent-cursor-ring"),
    ).toBeNull();
  });
});
