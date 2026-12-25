import { describe, it, expect, vi, beforeEach } from "vitest";
import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { VoiceRecordsPage } from "./VoiceRecordsPage";
import type { BotHistoryRow } from "../../lib/botHistory";

const mocks = vi.hoisted(() => ({
  invokeMock: vi.fn(),
  listenMock: vi.fn(),
  askMock: vi.fn(),
  handlers: new Map<string, (e: { payload: unknown }) => void>(),
}));

vi.mock("@tauri-apps/api/core", () => ({
  invoke: mocks.invokeMock,
  convertFileSrc: vi.fn((p: string) => p),
}));

vi.mock("@tauri-apps/api/event", () => ({
  listen: mocks.listenMock,
}));

vi.mock("@tauri-apps/plugin-dialog", () => ({
  ask: mocks.askMock,
  message: vi.fn(async () => {}),
}));

const SESSIONS = [
  { id: "v2", title: "打开计算器", createdAt: 1000, updatedAt: 2000 },
  { id: "v1", title: "语音操控", createdAt: 500, updatedAt: 1000 },
];

const HISTORY: Record<string, BotHistoryRow[]> = {
  v2: [
    { msgId: "m1", role: "user", content: "打开计算器" },
    { msgId: "m2", role: "assistant", content: "已打开计算器" },
  ],
  v1: [
    { msgId: "m3", role: "user", content: "现在几点" },
    { msgId: "m4", role: "assistant", content: "十点整" },
  ],
};

beforeEach(() => {
  mocks.handlers.clear();
  mocks.listenMock.mockReset();
  mocks.listenMock.mockImplementation(
    async (event: string, cb: (e: { payload: unknown }) => void) => {
      mocks.handlers.set(event, cb);
      return () => {};
    },
  );
  mocks.invokeMock.mockReset();
  mocks.askMock.mockReset();
  mocks.askMock.mockResolvedValue(true);
});

describe("VoiceRecordsPage", () => {
  it("列出语音会话、默认选中最新并加载历史；切换会话加载对应历史", async () => {
    mocks.invokeMock.mockImplementation(
      async (cmd: string, args?: { sessionId?: string }) => {
        if (cmd === "vc_voice_sessions_load") return SESSIONS;
        if (cmd === "bot_history_load")
          return HISTORY[args?.sessionId ?? ""] ?? [];
        return null;
      },
    );
    const user = userEvent.setup();
    render(<VoiceRecordsPage />);
    const list = await screen.findByRole("complementary", {
      name: "语音会话列表",
    });
    await waitFor(() => {
      expect(
        within(list).getByRole("button", { name: /打开计算器/ }),
      ).toHaveAttribute("aria-current", "true");
    });
    const detail = screen.getByRole("region", { name: "语音记录详情" });
    expect(await within(detail).findByText("已打开计算器")).toBeInTheDocument();
    expect(mocks.invokeMock).toHaveBeenCalledWith("bot_history_load", {
      sessionId: "v2",
    });

    await user.click(within(list).getByRole("button", { name: /语音操控/ }));
    expect(await within(detail).findByText("十点整")).toBeInTheDocument();
    expect(
      within(list).getByRole("button", { name: /语音操控/ }),
    ).toHaveAttribute("aria-current", "true");
    expect(mocks.invokeMock).toHaveBeenCalledWith("bot_history_load", {
      sessionId: "v1",
    });
  });

  it("focusSessionId：定位到目标语音会话，再次定位切换目标", async () => {
    mocks.invokeMock.mockImplementation(
      async (cmd: string, args?: { sessionId?: string }) => {
        if (cmd === "vc_voice_sessions_load") return SESSIONS;
        if (cmd === "bot_history_load")
          return HISTORY[args?.sessionId ?? ""] ?? [];
        return null;
      },
    );
    const { rerender } = render(
      <VoiceRecordsPage focusSessionId="v1" focusNonce={1} />,
    );
    const list = await screen.findByRole("complementary", {
      name: "语音会话列表",
    });
    await waitFor(() => {
      expect(
        within(list).getByRole("button", { name: /语音操控/ }),
      ).toHaveAttribute("aria-current", "true");
    });
    const detail = screen.getByRole("region", { name: "语音记录详情" });
    expect(await within(detail).findByText("十点整")).toBeInTheDocument();

    rerender(<VoiceRecordsPage focusSessionId="v2" focusNonce={2} />);
    await waitFor(() => {
      expect(
        within(list).getByRole("button", { name: /打开计算器/ }),
      ).toHaveAttribute("aria-current", "true");
    });
    expect(await within(detail).findByText("已打开计算器")).toBeInTheDocument();
  });

  it("没有语音会话时显示空态且不请求历史", async () => {
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "vc_voice_sessions_load") return [];
      return null;
    });
    render(<VoiceRecordsPage />);
    expect(await screen.findByText("暂无语音记录")).toBeInTheDocument();
    expect(mocks.invokeMock).not.toHaveBeenCalledWith(
      "bot_history_load",
      expect.anything(),
    );
  });

  it("会话列表加载失败显示错误提示而不是空态，可点重试恢复", async () => {
    let fail = true;
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "vc_voice_sessions_load") {
        if (fail) throw new Error("磁盘错误");
        return SESSIONS;
      }
      if (cmd === "bot_history_load") return [];
      return null;
    });
    const user = userEvent.setup();
    render(<VoiceRecordsPage />);
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "语音记录加载失败：磁盘错误",
    );
    expect(screen.queryByText("暂无语音记录")).toBeNull();
    fail = false;
    await user.click(screen.getByRole("button", { name: "重试" }));
    expect(
      await screen.findByRole("complementary", { name: "语音会话列表" }),
    ).toBeInTheDocument();
  });

  it("详情加载失败显示错误提示，可点重试恢复", async () => {
    let fail = true;
    mocks.invokeMock.mockImplementation(
      async (cmd: string, args?: { sessionId?: string }) => {
        if (cmd === "vc_voice_sessions_load") return SESSIONS;
        if (cmd === "bot_history_load") {
          if (fail) throw new Error("读库失败");
          return HISTORY[args?.sessionId ?? ""] ?? [];
        }
        return null;
      },
    );
    const user = userEvent.setup();
    render(<VoiceRecordsPage />);
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "语音记录详情加载失败：读库失败",
    );
    fail = false;
    await user.click(screen.getByRole("button", { name: "重试" }));
    const detail = screen.getByRole("region", { name: "语音记录详情" });
    expect(await within(detail).findByText("已打开计算器")).toBeInTheDocument();
  });

  it("删除单条语音记录：确认后调用删除命令并刷新列表", async () => {
    let sessions = [...SESSIONS];
    mocks.invokeMock.mockImplementation(
      async (cmd: string, args?: { sessionId?: string; id?: string }) => {
        if (cmd === "vc_voice_sessions_load") return sessions;
        if (cmd === "bot_history_load")
          return HISTORY[args?.sessionId ?? ""] ?? [];
        if (cmd === "vc_voice_record_delete") {
          sessions = sessions.filter((s) => s.id !== args?.id);
          return null;
        }
        return null;
      },
    );
    const user = userEvent.setup();
    render(<VoiceRecordsPage />);
    const detail = await screen.findByRole("region", {
      name: "语音记录详情",
    });
    expect(await within(detail).findByText("已打开计算器")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "删除这条" }));
    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith("vc_voice_record_delete", {
        id: "v2",
      });
    });
    expect(mocks.askMock).toHaveBeenCalledWith(
      expect.stringContaining("删除这条语音记录"),
      expect.objectContaining({ kind: "warning" }),
    );
    const list = screen.getByRole("complementary", { name: "语音会话列表" });
    await waitFor(() => {
      expect(within(list).queryByText("打开计算器")).toBeNull();
    });
    expect(await within(detail).findByText("十点整")).toBeInTheDocument();
  });

  it("取消删除确认：不调用删除命令", async () => {
    mocks.askMock.mockResolvedValue(false);
    mocks.invokeMock.mockImplementation(
      async (cmd: string, args?: { sessionId?: string }) => {
        if (cmd === "vc_voice_sessions_load") return SESSIONS;
        if (cmd === "bot_history_load")
          return HISTORY[args?.sessionId ?? ""] ?? [];
        return null;
      },
    );
    const user = userEvent.setup();
    render(<VoiceRecordsPage />);
    await screen.findByText("已打开计算器");
    await user.click(screen.getByRole("button", { name: "删除这条" }));
    await waitFor(() => expect(mocks.askMock).toHaveBeenCalled());
    expect(
      mocks.invokeMock.mock.calls.some(
        ([c]) => c === "vc_voice_record_delete",
      ),
    ).toBe(false);
  });

  it("删除失败显示错误提示", async () => {
    mocks.invokeMock.mockImplementation(
      async (cmd: string, args?: { sessionId?: string }) => {
        if (cmd === "vc_voice_sessions_load") return SESSIONS;
        if (cmd === "bot_history_load")
          return HISTORY[args?.sessionId ?? ""] ?? [];
        if (cmd === "vc_voice_record_delete") throw new Error("语音回合进行中");
        return null;
      },
    );
    const user = userEvent.setup();
    render(<VoiceRecordsPage />);
    await screen.findByText("已打开计算器");
    await user.click(screen.getByRole("button", { name: "删除这条" }));
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "语音记录删除失败：语音回合进行中",
    );
  });

  it("清空全部语音记录：确认后调用清空命令并回到空态", async () => {
    let sessions = [...SESSIONS];
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "vc_voice_sessions_load") return sessions;
      if (cmd === "bot_history_load") return HISTORY.v2;
      if (cmd === "vc_voice_records_clear") {
        sessions = [];
        return 2;
      }
      return null;
    });
    const user = userEvent.setup();
    render(<VoiceRecordsPage />);
    await screen.findByText("已打开计算器");
    await user.click(screen.getByRole("button", { name: "清空全部" }));
    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith("vc_voice_records_clear");
    });
    expect(mocks.askMock).toHaveBeenCalledWith(
      expect.stringContaining("共 2 条"),
      expect.objectContaining({ kind: "warning" }),
    );
    expect(await screen.findByText("暂无语音记录")).toBeInTheDocument();
  });

  it("bot-msg-upserted：只认语音会话事件，当前会话有新消息才重载历史", async () => {
    let v1Rows: BotHistoryRow[] = [
      { msgId: "m1", role: "user", content: "现在几点" },
    ];
    mocks.invokeMock.mockImplementation(
      async (cmd: string, args?: { sessionId?: string }) => {
        if (cmd === "vc_voice_sessions_load")
          return [
            { id: "v1", title: "语音操控", updatedAt: 1000 },
            { id: "v2", title: "另一条", updatedAt: 900 },
          ];
        if (cmd === "bot_history_load")
          return args?.sessionId === "v1" ? v1Rows : [];
        return null;
      },
    );
    render(<VoiceRecordsPage />);
    const detail = await screen.findByRole("region", {
      name: "语音记录详情",
    });
    expect(await within(detail).findByText("现在几点")).toBeInTheDocument();
    await waitFor(() => {
      expect(mocks.handlers.get("bot-msg-upserted")).toBeDefined();
    });
    const countCalls = (cmd: string) =>
      mocks.invokeMock.mock.calls.filter(([c]) => c === cmd).length;
    const historyBefore = countCalls("bot_history_load");
    const sessionsBefore = countCalls("vc_voice_sessions_load");

    // 聊天会话事件：不刷新语音记录页
    await act(async () => {
      mocks.handlers.get("bot-msg-upserted")!({
        payload: {
          sessionId: "c1",
          sessionKind: "chat",
          msgId: "y",
          role: "user",
          content: "聊天消息",
        },
      });
    });
    expect(countCalls("vc_voice_sessions_load")).toBe(sessionsBefore);
    expect(countCalls("bot_history_load")).toBe(historyBefore);

    // 非当前语音会话：只刷新列表
    await act(async () => {
      mocks.handlers.get("bot-msg-upserted")!({
        payload: {
          sessionId: "v2",
          sessionKind: "voice",
          msgId: "x",
          role: "user",
          content: "其他",
        },
      });
    });
    await waitFor(() => {
      expect(countCalls("vc_voice_sessions_load")).toBeGreaterThan(
        sessionsBefore,
      );
    });
    expect(countCalls("bot_history_load")).toBe(historyBefore);

    // 当前语音会话：重载历史
    v1Rows = [
      { msgId: "m1", role: "user", content: "现在几点" },
      {
        msgId: "m2",
        role: "assistant",
        content: "已交给聊天助手，完成后可在聊天里查看",
      },
    ];
    await act(async () => {
      mocks.handlers.get("bot-msg-upserted")!({
        payload: {
          sessionId: "v1",
          sessionKind: "voice",
          msgId: "m2",
          role: "assistant",
          content: "已交给聊天助手，完成后可在聊天里查看",
        },
      });
    });
    expect(
      await within(detail).findByText("已交给聊天助手，完成后可在聊天里查看"),
    ).toBeInTheDocument();
  });
});
