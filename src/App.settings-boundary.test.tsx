// 设置壳的独立 ErrorBoundary：设置页渲染崩溃只塌设置叠层，不带走主树。
// 主树与设置壳各有一层 ErrorBoundary（App.tsx），这里把设置页替身设为必抛，
// 锁住「崩溃不外溢、主树仍在 DOM 且保持 inert」。
import { describe, it, expect, vi, beforeEach } from "vitest";
import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import App from "./App";
import { stubScrollNoop } from "./test/scrollNoop";
import * as streamState from "./components/ChatPanel/streamState";
import type { Task } from "./types";

stubScrollNoop();

const mocks = vi.hoisted(() => ({
  invokeMock: vi.fn(),
  listenMock: vi.fn(),
}));

vi.mock("./components/SettingsPage", () => ({
  SettingsPage: () => {
    throw new Error("设置页崩了");
  },
}));

vi.mock("@tauri-apps/api/core", () => ({
  invoke: mocks.invokeMock,
  convertFileSrc: vi.fn((p: string) => `tauri://localhost/${p}`),
}));

vi.mock("@tauri-apps/api/event", () => ({
  emit: vi.fn(async () => {}),
  listen: mocks.listenMock,
}));

vi.mock("@tauri-apps/plugin-dialog", () => ({
  open: vi.fn(async () => null),
  save: vi.fn(async () => null),
  ask: vi.fn(async () => true),
  message: vi.fn(async () => null),
}));

vi.mock("@tauri-apps/plugin-opener", () => ({
  openPath: vi.fn(async () => {}),
  openUrl: vi.fn(async () => {}),
}));

vi.mock("./components/GraphPage/GraphCanvas", () => ({
  default: () => <div data-testid="graph-canvas" />,
}));

const FIXTURE: Task = {
  id: "fx1",
  title: "夹具任务·甲",
  column: "todo",
  order: 0,
  updatedAt: 1,
};

beforeEach(() => {
  localStorage.clear();
  streamState.resetAll();
  mocks.listenMock.mockReset();
  mocks.listenMock.mockImplementation(async () => () => {});
  mocks.invokeMock.mockReset();
  mocks.invokeMock.mockImplementation(async (cmd: string) => {
    if (cmd === "db_load") return [FIXTURE];
    if (cmd === "workspace_load") return [];
    if (cmd === "trace_list") return [];
    if (cmd === "notifications_list") return [];
    if (cmd === "notifications_pending_count") return 0;
    if (cmd === "needs_attention_list") return [];
    return null;
  });
});

describe("设置页独立 ErrorBoundary", () => {
  it("设置页崩溃只塌设置壳：错误边界兜住，主树仍在 DOM 且保持 inert", async () => {
    const user = userEvent.setup();
    const errSpy = vi.spyOn(console, "error").mockImplementation(() => {});
    try {
      render(<App />);
      await waitFor(() => {
        expect(mocks.invokeMock).toHaveBeenCalledWith("db_load");
      });
      expect(screen.getByRole("navigation", { name: "主导航" })).toBeInTheDocument();

      await user.click(screen.getByRole("button", { name: "设置" }));
      expect(await screen.findByText("窗口发生错误")).toBeInTheDocument();
      expect(screen.getByText("设置页崩了")).toBeInTheDocument();
      expect(screen.getByRole("button", { name: /重试/ })).toBeInTheDocument();
      // 错误卡必须是覆盖整窗的浮层：普通流布局会被主树（h-screen）挤到视口
      // 外，只看到被 inert 的主树，表现成「程序死住不动」
      const fallback = screen.getByText("窗口发生错误").closest(".fixed");
      expect(fallback).not.toBeNull();
      expect(fallback).toHaveClass("inset-0");
      // 错误边界在 inert 主树之外（独立一层），主树本身没被替换掉
      expect(screen.getByText("窗口发生错误").closest("[inert]")).toBeNull();
      // 主树壳没被卸载：主导航与常挂载的聊天面板都还在 DOM 里
      expect(screen.getByRole("navigation", { name: "主导航" })).toBeInTheDocument();
      expect(
        screen.getByPlaceholderText(/和机器人说点什么|机器人已关闭/),
      ).toBeInTheDocument();
      const shell = document.querySelector("main")?.parentElement;
      expect(shell?.hasAttribute("inert")).toBe(true);
    } finally {
      errSpy.mockRestore();
    }
  });
});
