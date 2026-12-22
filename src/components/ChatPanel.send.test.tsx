import { describe, it, expect, vi, beforeEach } from "vitest";
import { chatDefaultInvoke } from "../test/chatTestMocks";
import { render, screen, waitFor, act, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { ChatPanel } from "./ChatPanel";
import * as streamState from "./ChatPanel/streamState";
import { stubScrollNoop } from "../test/scrollNoop";

// ChatPanel 自动滚动依赖 jsdom 未实现的 scrollTo/scrollIntoView（scoped noop）
stubScrollNoop();

/** 会话标题在两处渲染：常驻侧栏（导航）与聊天头部（上下文指示）。
 *  用例要定位时按所在区域限定作用域，否则 findByText 会命中两处报歧义。 */
const rail = () =>
  within(screen.getByRole("complementary", { name: "会话列表" }));
/** 侧栏内按标题找会话行（切会话的点击目标） */
const railSession = (title: string | RegExp) => rail().getByText(title);

// vi.mock 工厂会被提升到顶部，因此共享 mock 变量必须用 vi.hoisted 包裹
const mocks = vi.hoisted(() => {
  const invokeMock = vi.fn();
  const listenMock = vi.fn();
  const emitMock = vi.fn();
  // 捕获 ChatPanel 注册的窗口拖放回调（拖文件进聊天区 → 附件），供用例手动触发
  const dragDropHandlers: Array<
    (e: { payload: Record<string, unknown> }) => unknown
  > = [];
  // 按事件名捕获 listen 回调（chat-open-session 手动触发用）
  const listeners: Record<
    string,
    Array<(e: { payload: Record<string, unknown> }) => void>
  > = {};
  const askMock = vi.fn();
  return { invokeMock, listenMock, emitMock, dragDropHandlers, listeners, askMock };
});

mocks.invokeMock.mockImplementation(chatDefaultInvoke);
mocks.listenMock.mockImplementation(async (event: string, cb: unknown) => {
  ((mocks.listeners[event] ??= []) as Array<typeof cb>).push(
    cb as (e: { payload: Record<string, unknown> }) => void,
  );
  return () => {};
});
mocks.emitMock.mockImplementation(async () => {});

vi.mock("@tauri-apps/api/core", () => ({
  invoke: mocks.invokeMock,
  convertFileSrc: vi.fn((p: string) => `tauri://localhost/${p}`),
}));

vi.mock("@tauri-apps/api/event", () => ({
  emit: mocks.emitMock,
  listen: mocks.listenMock,
}));

vi.mock("@tauri-apps/api/window", () => ({
  getCurrentWindow: () => ({
    onDragDropEvent: async (
      cb: (e: { payload: Record<string, unknown> }) => unknown,
    ) => {
      mocks.dragDropHandlers.push(cb);
      return () => {};
    },
    scaleFactor: async () => 1,
  }),
}));

vi.mock("@tauri-apps/plugin-opener", () => ({
  openUrl: vi.fn(async () => {}),
}));

vi.mock("@tauri-apps/plugin-dialog", () => ({
  ask: (...args: unknown[]) => mocks.askMock(...args),
}));

// navigator.clipboard.writeText
const writeTextMock = vi.fn(async () => {});
Object.defineProperty(navigator, "clipboard", {
  configurable: true,
  value: { writeText: writeTextMock },
});

const defaultProps = {
  enabled: true,
  // 右侧上下文栏的任务数据与改写回调（App 侧接 updateTask），
  // 这里只验 ChatPanel 内部的传递，不复现 App 的接线
  tasks: [],
  onUpdateTask: () => {},
};

beforeEach(() => {
  mocks.invokeMock.mockClear();
  // 实现也重置：mockClear 只清调用历史，个别用例的 mockImplementation 覆盖
  // （如 /stop 后端裁决用例）会泄漏进后续用例
  mocks.invokeMock.mockImplementation(chatDefaultInvoke);
  mocks.listenMock.mockClear();
  // 个别用例会替换 listenMock 实现（如确认弹窗监听者断言），不清掉会泄漏进
  // 后续用例——这里恢复「按事件名捕获回调」的基线实现
  mocks.listenMock.mockImplementation(async (event: string, cb: unknown) => {
    ((mocks.listeners[event] ??= []) as Array<typeof cb>).push(
      cb as (e: { payload: Record<string, unknown> }) => void,
    );
    return () => {};
  });
  mocks.askMock.mockReset();
  mocks.askMock.mockResolvedValue(true);
  writeTextMock.mockClear();
  mocks.dragDropHandlers.length = 0;
  for (const k of Object.keys(mocks.listeners)) delete mocks.listeners[k];
  // 侧栏/水位档位等视图态持久化在 localStorage，jsdom 同一文件内跨用例共享——
  // 不清会让「默认收起」这类用例被前一个用例写下的展开态污染
  localStorage.clear();
  // 流式在途态在模块 store 里（跨面板挂载存活），同样跨用例共享——
  // 不复位会让上一例的「在途」改写这一例的渲染（占位文案 / 停止键）
  streamState.resetAll();
});
describe("ChatPanel", () => {
  it("空消息时输入框可以打字，回车后调用 bot_chat 并展示用户消息", async () => {
    const user = userEvent.setup();
    render(<ChatPanel {...defaultProps} />);
    // 等待初始加载完成
    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith("bot_sessions_load");
    });
    const input = screen.getByPlaceholderText(/和机器人说点什么/);
    await user.type(input, "你好");
    expect(input).toHaveValue("你好");
    await user.keyboard("{Enter}");
    // 消息气泡出现
    expect(await screen.findByText("你好")).toBeInTheDocument();
    // 触发 bot_chat RPC（真源化契约：只发本轮意图 + 预生成 clientMsgId）
    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith(
        "bot_chat",
        expect.objectContaining({
          sessionId: "s1",
          content: "你好",
          clientMsgId: expect.any(String),
        }),
      );
    });
    // 真源化：终稿行经 bot-msg-upserted 事件回显（后端落行，前端投影）
    await act(async () => {
      for (const cb of mocks.listeners["bot-msg-upserted"] ?? []) {
        cb({
          payload: {
            sessionId: "s1",
            msgId: "m1",
            role: "assistant",
            content: "机器人回复",
            turnStatus: "completed",
          },
        });
      }
    });
    expect(await screen.findByText("机器人回复")).toBeInTheDocument();
  });

  it("输入 /stop 后按发送：本会话无在途回复 → 提示「当前对话没有进行中的回复」", async () => {
    const user = userEvent.setup();
    render(<ChatPanel {...defaultProps} />);
    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith("bot_sessions_load");
    });
    const input = screen.getByPlaceholderText(/和机器人说点什么/);
    // 直接以带空格的形式输入（picker 不会因含空格弹出，send 路径走 runSlashCommand）
    await user.type(input, "/stop ");
    // 点击「发送」按钮触发 send → runSlashCommand → /stop
    // （UI-1 圆形发送键：图标按钮以 aria-label 定位）
    await user.click(screen.getByRole("button", { name: "发送" }));
    // /stop 无条件走后端裁决（前端 streamState 不含任务卡执行等后端在途）：
    // 后端回 0 条 = 本会话无可停实例 → addHint 人话
    await waitFor(() => {
      expect(screen.getByText(/当前对话没有进行中的回复/)).toBeInTheDocument();
    });
    expect(mocks.invokeMock).toHaveBeenCalledWith("bot_stop", {
      sessionId: "s1",
    });
  });

  it("输入 /stop：后端有可停实例（如任务卡执行在途）→ 停止反馈，不误报「没有进行中的回复」", async () => {
    const user = userEvent.setup();
    // 前端 streamState 不知道后端在途（exec_traces running 不在主聊流式态）：
    // mock bot_stop 回 2 条，验证裁决权在后端
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "bot_stop") return 2;
      return chatDefaultInvoke(cmd);
    });
    render(<ChatPanel {...defaultProps} />);
    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith("bot_sessions_load");
    });
    const input = screen.getByPlaceholderText(/和机器人说点什么/);
    await user.type(input, "/stop ");
    await user.click(screen.getByRole("button", { name: "发送" }));
    await waitFor(() => {
      expect(screen.getByText(/⏹ 已停 2 条/)).toBeInTheDocument();
    });
    expect(screen.queryByText(/当前对话没有进行中的回复/)).toBeNull();
  });

  it("/compact 失败：保留原消息列表，只追加一条错误提示（不整屏替换）", async () => {
    const user = userEvent.setup();
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "bot_history_load_page") {
        return {
          rows: [
            { msgId: "h1", role: "user", content: "第一问" },
            { msgId: "h2", role: "assistant", content: "第一答" },
          ],
          hasMore: false,
          oldestOrd: 0,
        };
      }
      if (cmd === "bot_compact") throw new Error("摘要模型不可用");
      return chatDefaultInvoke(cmd);
    });
    render(<ChatPanel {...defaultProps} />);
    expect(await screen.findByText("第一问")).toBeInTheDocument();
    expect(screen.getByText("第一答")).toBeInTheDocument();
    const input = screen.getByPlaceholderText(/和机器人说点什么/);
    await user.type(input, "/compact ");
    await user.click(screen.getByRole("button", { name: "发送" }));
    await waitFor(() => {
      expect(screen.getByText(/压缩失败/)).toBeInTheDocument();
    });
    // 回归锁：压缩失败只追加本地提示，原消息不得被整屏替换
    expect(screen.getByText("第一问")).toBeInTheDocument();
    expect(screen.getByText("第一答")).toBeInTheDocument();
    // 进度占位必须随失败一并摘除：残留的 streaming 气泡会让活体指示一直亮
    expect(screen.queryByText(/压缩上下文中/)).toBeNull();
  });

  it("撤回失败：提示显示真实错误文本，不显示 undefined", async () => {
    const user = userEvent.setup();
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "bot_history_load_page") {
        return {
          rows: [
            { msgId: "h1", role: "user", content: "原始提问" },
            { msgId: "h2", role: "assistant", content: "可撤回回复" },
          ],
          hasMore: false,
          oldestOrd: 0,
        };
      }
      if (cmd === "bot_turn_rollback") throw new Error("磁盘只读");
      return chatDefaultInvoke(cmd);
    });
    render(<ChatPanel {...defaultProps} />);
    expect(await screen.findByText("可撤回回复")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: /撤回到此/ }));
    expect(await screen.findByText("撤回到这条消息发出时？")).toBeInTheDocument();
    await user.click(screen.getByText("只撤文件改动（对话不动）"));
    await waitFor(() => {
      expect(screen.getByText(/撤回失败：磁盘只读/)).toBeInTheDocument();
    });
    expect(screen.queryByText(/撤回失败：undefined/)).toBeNull();
  });

  it("撤回失败：弹层自动关闭、撤回入口恢复可再次打开", async () => {
    const user = userEvent.setup();
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "bot_history_load_page") {
        return {
          rows: [
            { msgId: "h1", role: "user", content: "原始提问" },
            { msgId: "h2", role: "assistant", content: "可撤回回复" },
          ],
          hasMore: false,
          oldestOrd: 0,
        };
      }
      if (cmd === "bot_turn_rollback") throw new Error("磁盘只读");
      return chatDefaultInvoke(cmd);
    });
    render(<ChatPanel {...defaultProps} />);
    expect(await screen.findByText("可撤回回复")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: /撤回到此/ }));
    expect(await screen.findByText("撤回到这条消息发出时？")).toBeInTheDocument();
    await user.click(screen.getByText("只撤文件改动（对话不动）"));
    await waitFor(() => {
      expect(screen.getByText(/撤回失败：磁盘只读/)).toBeInTheDocument();
    });
    // 失败后弹层必须自动关闭：留下的遮罩会挡住内联错误并强迫用户手动取消
    expect(screen.queryByText("撤回到这条消息发出时？")).toBeNull();
    // 失败提示也会渲染一条助手气泡，撤回入口按原回复（首个）定位
    const again = screen.getAllByRole("button", { name: /撤回到此/ })[0];
    expect(again).toBeEnabled();
    await user.click(again);
    expect(await screen.findByText("撤回到这条消息发出时？")).toBeInTheDocument();
  });

  it("撤回回包前切走会话：不向新会话写撤回提示，弹层随切换关闭", async () => {
    const user = userEvent.setup();
    let releaseRollback!: (v: {
      restored: number;
      skippedDrift: number;
      failed: string[];
      droppedMessages: number;
    }) => void;
    const rollbackGate = new Promise<{
      restored: number;
      skippedDrift: number;
      failed: string[];
      droppedMessages: number;
    }>((r) => {
      releaseRollback = r;
    });
    mocks.invokeMock.mockImplementation(
      async (cmd: string, args?: Record<string, unknown>) => {
        if (cmd === "bot_sessions_load")
          return [
            { id: "s1", title: "默认会话" },
            { id: "s2", title: "另一个" },
          ];
        if (cmd === "bot_history_load_page") {
          if (args?.sessionId === "s1")
            return {
              rows: [
                { msgId: "h1", role: "user", content: "原始提问" },
                { msgId: "h2", role: "assistant", content: "可撤回回复" },
              ],
              hasMore: false,
              oldestOrd: 0,
            };
          if (args?.sessionId === "s2")
            return {
              rows: [{ msgId: "b1", role: "user", content: "第二会话历史" }],
              hasMore: false,
              oldestOrd: 0,
            };
          return { rows: [], hasMore: false, oldestOrd: null };
        }
        if (cmd === "bot_turn_rollback") return rollbackGate;
        return chatDefaultInvoke(cmd);
      },
    );
    render(<ChatPanel {...defaultProps} />);
    expect(await screen.findByText("可撤回回复")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: /撤回到此/ }));
    expect(await screen.findByText("撤回到这条消息发出时？")).toBeInTheDocument();
    await user.click(screen.getByText("只撤文件改动（对话不动）"));
    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith(
        "bot_turn_rollback",
        expect.objectContaining({ sessionId: "s1", anchorMsgId: "h1" }),
      );
    });
    await act(async () => {
      for (const cb of mocks.listeners["chat-focus-session"] ?? []) {
        cb({ payload: { sessionId: "s2" } });
      }
    });
    expect(await screen.findByText("第二会话历史")).toBeInTheDocument();
    // 切走即作废撤回上下文：旧会话的弹层不得留在新会话上
    expect(screen.queryByText("撤回到这条消息发出时？")).toBeNull();
    await act(async () => {
      releaseRollback({
        restored: 1,
        skippedDrift: 0,
        failed: [],
        droppedMessages: 1,
      });
    });
    await act(async () => {});
    expect(screen.queryByText(/已撤回/)).toBeNull();
    expect(screen.getByText("第二会话历史")).toBeInTheDocument();
  });

  it("本地提示不进历史库、不进模型上下文（/stop 无在途 → 提示 → 再发一条）", async () => {
    const user = userEvent.setup();
    render(<ChatPanel {...defaultProps} />);
    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith("bot_sessions_load");
    });
    const input = screen.getByPlaceholderText(/和机器人说点什么/);
    // 触发提示：/stop 且本会话无在途回复
    await user.type(input, "/stop ");
    await user.click(screen.getByRole("button", { name: "发送" }));
    await waitFor(() => {
      expect(screen.getByText(/当前对话没有进行中的回复/)).toBeInTheDocument();
    });
    // 再发一条正常消息：提示不得进入落库载荷与模型载荷
    await user.type(input, "第二个问题");
    await user.keyboard("{Enter}");
    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith(
        "bot_chat",
        expect.objectContaining({
          content: "第二个问题",
          clientMsgId: expect.any(String),
        }),
      );
    });
    // 正常回合前端零落库（终稿行归后端）：提示无从混进落库载荷
    const saveCalls = mocks.invokeMock.mock.calls.filter(
      (c) => c[0] === "bot_history_save",
    );
    expect(saveCalls.length).toBe(0);
    const chatCalls = mocks.invokeMock.mock.calls.filter(
      (c) => c[0] === "bot_chat",
    );
    const chatCall = chatCalls[chatCalls.length - 1];
    expect(JSON.stringify(chatCall?.[1])).not.toContain("当前对话没有进行中的回复");
  });

  it("移除一条回复：按行删（bot_history_drop），提示不混进任何载荷", async () => {
    const user = userEvent.setup();
    render(<ChatPanel {...defaultProps} />);
    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith("bot_sessions_load");
    });
    const input = screen.getByPlaceholderText(/和机器人说点什么/);
    // 先跑完一轮，让列表里有一条可移除的助手回复
    await user.type(input, "你好");
    await user.keyboard("{Enter}");
    await act(async () => {
      for (const cb of mocks.listeners["bot-msg-upserted"] ?? []) {
        cb({
          payload: {
            sessionId: "s1",
            msgId: "m1",
            role: "assistant",
            content: "机器人回复",
            turnStatus: "completed",
          },
        });
      }
    });
    expect(await screen.findByText("机器人回复")).toBeInTheDocument();
    // 再造一条本地提示（/stop 且本会话无在途回复）
    await user.type(input, "/stop ");
    await user.click(screen.getByRole("button", { name: "发送" }));
    await waitFor(() => {
      expect(screen.getByText(/当前对话没有进行中的回复/)).toBeInTheDocument();
    });
    // 移除助手回复 → 按行删（真源化批 4：全量快照写权已断代）
    const bubbleRow = screen
      .getByText("机器人回复")
      .closest("div.chat-bubble")?.parentElement;
    expect(bubbleRow).not.toBeNull();
    await user.click(
      within(bubbleRow as HTMLElement).getByTitle(
        "移除这条回复（不满意时删除，不再作为上下文）",
      ),
    );
    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith("bot_history_drop", {
        sessionId: "s1",
        msgId: "m1",
      });
    });
    // 全量保存通道已退役：提示无从混进任何落库载荷
    const saveCalls = mocks.invokeMock.mock.calls.filter(
      (c) => c[0] === "bot_history_save",
    );
    expect(saveCalls.length).toBe(0);
    expect(screen.queryByText("机器人回复")).not.toBeInTheDocument();
  });

  it("bot_chat 回传 traceId：答复照常呈现（trace 归属跟着消息走）", async () => {
    const user = userEvent.setup();
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "bot_chat") {
        return { text: "带 trace 的答复", taskRefs: [], traceId: 123 };
      }
      return chatDefaultInvoke(cmd);
    });
    render(<ChatPanel {...defaultProps} />);
    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith("bot_sessions_load");
    });
    const input = screen.getByPlaceholderText(/和机器人说点什么/);
    await user.type(input, "你好");
    await user.keyboard("{Enter}");
    await act(async () => {
      for (const cb of mocks.listeners["bot-msg-upserted"] ?? []) {
        cb({
          payload: {
            sessionId: "s1",
            msgId: "m1",
            role: "assistant",
            content: "带 trace 的答复",
            turnStatus: "completed",
            traceId: 123,
          },
        });
      }
    });
    expect(await screen.findByText("带 trace 的答复")).toBeInTheDocument();
  });

  it("回合带 traceId：气泡上有「执行轨迹」入口，点开按会话查执行历史", async () => {
    const user = userEvent.setup();
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "bot_chat") {
        return { text: "带 trace 的答复", taskRefs: [], traceId: 123 };
      }
      if (cmd === "trace_list") return [];
      if (cmd === "trace_detail") return null;
      return chatDefaultInvoke(cmd);
    });
    render(<ChatPanel {...defaultProps} />);
    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith("bot_sessions_load");
    });
    const input = screen.getByPlaceholderText(/和机器人说点什么/);
    await user.type(input, "你好");
    await user.keyboard("{Enter}");
    await act(async () => {
      for (const cb of mocks.listeners["bot-msg-upserted"] ?? []) {
        cb({
          payload: {
            sessionId: "s1",
            msgId: "m1",
            role: "assistant",
            content: "带 trace 的答复",
            turnStatus: "completed",
            traceId: 123,
          },
        });
      }
    });
    const btn = await screen.findByRole("button", { name: /执行轨迹/ });
    await user.click(btn);
    // 按会话维度查（同会话的多次执行列出来），并预选这一轮那条
    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith("trace_list", {
        sessionId: "s1",
        limit: 20,
      });
    });
    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith("trace_detail", {
        traceId: 123,
      });
    });
  });

  it("回合终态跟着消息走：历史行带的 turnStatus 在保存回程原样带出", async () => {
    const user = userEvent.setup();
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "bot_history_load") {
        return [
          {
            role: "user",
            content: "问",
            refsJson: null,
            thinking: null,
            toolsJson: null,
            turnStatus: null,
          },
          {
            role: "assistant",
            content: "被打断的答复",
            refsJson: null,
            thinking: null,
            toolsJson: null,
            turnStatus: "interrupted",
          },
        ];
      }
      if (cmd === "bot_history_load_page") {
        return { rows: [
          {
            role: "user",
            content: "问",
            refsJson: null,
            thinking: null,
            toolsJson: null,
            turnStatus: null,
          },
          {
            role: "assistant",
            content: "被打断的答复",
            refsJson: null,
            thinking: null,
            toolsJson: null,
            turnStatus: "interrupted",
          },
        ], hasMore: false, oldestOrd: 0 };
      }
      return chatDefaultInvoke(cmd);
    });
    render(<ChatPanel {...defaultProps} />);
    // 读进来的终态行渲染成终态（不亮假活体指示）
    expect(await screen.findByText("被打断的答复")).toBeInTheDocument();
    expect(screen.queryByText("正在思考")).not.toBeInTheDocument();
    // 再发一条 → 终稿行事件回显 → 移除该回复触发整段保存：读进来的
    // interrupted 终态必须原样带出（persistHistory 全字段回程）
    const input = screen.getByPlaceholderText(/和机器人说点什么/);
    await user.type(input, "再问一句");
    await user.keyboard("{Enter}");
    await act(async () => {
      for (const cb of mocks.listeners["bot-msg-upserted"] ?? []) {
        cb({
          payload: {
            sessionId: "s1",
            msgId: "m2",
            role: "assistant",
            content: "新的答复",
            turnStatus: "completed",
          },
        });
      }
    });
    expect(await screen.findByText("新的答复")).toBeInTheDocument();
    // 读回的终态行随事件回显的行一样是可删实体：按行删（全量重写已断代，
    // interrupted 的库级往返由后端锚点⑰钉住）
    const bubbleRow = screen
      .getByText("新的答复")
      .closest("div.chat-bubble")?.parentElement;
    expect(bubbleRow).not.toBeNull();
    await user.click(
      within(bubbleRow as HTMLElement).getByTitle(
        "移除这条回复（不满意时删除，不再作为上下文）",
      ),
    );
    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith("bot_history_drop", {
        sessionId: "s1",
        msgId: "m2",
      });
    });
  });

  it("会话锁被占：拒答不当成模型答复——只显示本地提示，不落库", async () => {
    const user = userEvent.setup();
    // 后端回 busy=true：本轮压根没跑，text 是拒答文案不是模型答复
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "bot_chat") {
        return {
          text: "这条会话正在处理上一条消息，请稍候再发。",
          taskRefs: [],
          busy: true,
        };
      }
      return chatDefaultInvoke(cmd);
    });
    render(<ChatPanel {...defaultProps} />);
    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith("bot_sessions_load");
    });
    const input = screen.getByPlaceholderText(/和机器人说点什么/);
    await user.type(input, "你好");
    await user.keyboard("{Enter}");
    // ① 本地提示可见（末条是提示，不是模型答复）
    await waitFor(() => {
      expect(screen.getByText(/模型正忙/)).toBeInTheDocument();
    });
    // ② 拒答文案不当成答复展示；占位气泡已摘除（活体指示不再亮）
    expect(
      screen.queryByText(/这条会话正在处理上一条消息/),
    ).not.toBeInTheDocument();
    expect(screen.queryByText("正在思考")).not.toBeInTheDocument();
    // ③ 零落库（真源化）：用户行落库权归后端且 busy 判定在前——拒答路径
    // 连用户行都不写（后端锚点⑨），前端不再回合开始存快照，全程零 save
    const saveCalls = mocks.invokeMock.mock.calls.filter(
      (c) => c[0] === "bot_history_save",
    );
    expect(saveCalls.length).toBe(0);
  });

  it("回复中发送键变为红框停止键：点击调 bot_stop", async () => {
    const user = userEvent.setup();
    // bot_chat 挂起不返回 → busy 保持 true
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "bot_sessions_load") return [{ id: "s1", title: "默认会话" }];
      if (cmd === "bot_history_load") return [];
      if (cmd === "bot_history_load_page")
        return { rows: [], hasMore: false, oldestOrd: null };
      if (cmd === "bot_chat") return new Promise(() => {});
      if (cmd === "bot_stop") return null;
      return null;
    });
    render(<ChatPanel {...defaultProps} />);
    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith("bot_sessions_load");
    });
    const input = screen.getByPlaceholderText(/和机器人说点什么/);
    await user.type(input, "你好");
    await user.keyboard("{Enter}");
    // busy=true：发送键消失，红描边圆形停止键出现
    const stopBtn = await screen.findByTitle("停止当前回复");
    expect(
      screen.queryByRole("button", { name: "发送" }),
    ).not.toBeInTheDocument();
    await user.click(stopBtn);
    // /stop 按会话停止——携带当前会话 id
    expect(mocks.invokeMock).toHaveBeenCalledWith("bot_stop", {
      sessionId: "s1",
    });
  });

  it("回复中输入 /stop 回车：调 bot_stop（输入框不得在回复中被禁用）", async () => {
    const user = userEvent.setup();
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "bot_sessions_load") return [{ id: "s1", title: "默认会话" }];
      if (cmd === "bot_history_load") return [];
      if (cmd === "bot_history_load_page")
        return { rows: [], hasMore: false, oldestOrd: null };
      if (cmd === "bot_chat") return new Promise(() => {});
      if (cmd === "bot_stop") return null;
      return null;
    });
    render(<ChatPanel {...defaultProps} />);
    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith("bot_sessions_load");
    });
    const input = screen.getByPlaceholderText(/和机器人说点什么/);
    await user.type(input, "你好");
    await user.keyboard("{Enter}");
    await screen.findByTitle("停止当前回复");
    const busyInput = screen.getByPlaceholderText(/回复中…/);
    expect(busyInput).not.toBeDisabled();
    await user.type(busyInput, "/stop ");
    await user.keyboard("{Enter}");
    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith("bot_stop", {
        sessionId: "s1",
      });
    });
  });

  it("停止后回显置位条数：bot_stop 返回几条就显示「已停 N 条」", async () => {
    const user = userEvent.setup();
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "bot_sessions_load") return [{ id: "s1", title: "默认会话" }];
      if (cmd === "bot_history_load") return [];
      if (cmd === "bot_history_load_page")
        return { rows: [], hasMore: false, oldestOrd: null };
      if (cmd === "bot_chat") return new Promise(() => {});
      if (cmd === "bot_stop") return 2;
      return null;
    });
    render(<ChatPanel {...defaultProps} />);
    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith("bot_sessions_load");
    });
    const input = screen.getByPlaceholderText(/和机器人说点什么/);
    await user.type(input, "你好");
    await user.keyboard("{Enter}");
    const stopBtn = await screen.findByTitle("停止当前回复");
    await user.click(stopBtn);
    expect(await screen.findByText(/已停 2 条/)).toBeInTheDocument();
  });

  it("一条都没停到时不报数（点了停止却什么都没发生，报「已停 0 条」更让人困惑）", async () => {
    const user = userEvent.setup();
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "bot_sessions_load") return [{ id: "s1", title: "默认会话" }];
      if (cmd === "bot_history_load") return [];
      if (cmd === "bot_history_load_page")
        return { rows: [], hasMore: false, oldestOrd: null };
      if (cmd === "bot_chat") return new Promise(() => {});
      if (cmd === "bot_stop") return 0;
      return null;
    });
    render(<ChatPanel {...defaultProps} />);
    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith("bot_sessions_load");
    });
    const input = screen.getByPlaceholderText(/和机器人说点什么/);
    await user.type(input, "你好");
    await user.keyboard("{Enter}");
    const stopBtn = await screen.findByTitle("停止当前回复");
    await user.click(stopBtn);
    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith("bot_stop", {
        sessionId: "s1",
      });
    });
    expect(screen.queryByText(/已停/)).not.toBeInTheDocument();
  });

  it("推理强度：未覆盖按钮叫「默认」且发送带基线档位；会话覆盖只影响本会话且不回写（RE-1）", async () => {
    const user = userEvent.setup();
    // 上一个用例把 bot_chat 换成挂起 Promise，这里恢复默认实现（chatDefaultInvoke）
    mocks.invokeMock.mockImplementation(chatDefaultInvoke);
    render(<ChatPanel {...defaultProps} />);
    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith("bot_sessions_load");
    });
    // bot_get_config 未带 reasoningEffort → 基线 medium；未覆盖时按钮就叫「默认」
    expect(await screen.findByText("默认")).toBeInTheDocument();

    // 发送第一条：生效档位 medium 随 bot_chat 传出；等回复落盘（busy 清除）
    const input = screen.getByPlaceholderText(/和机器人说点什么/);
    await user.type(input, "你好");
    await user.keyboard("{Enter}");
    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith(
        "bot_chat",
        expect.objectContaining({ reasoningEffort: "medium" }),
      );
    });
    await act(async () => {
      for (const cb of mocks.listeners["bot-msg-upserted"] ?? []) {
        cb({
          payload: {
            sessionId: "s1",
            msgId: "m1",
            role: "assistant",
            content: "机器人回复",
            turnStatus: "completed",
          },
        });
      }
    });
    expect(await screen.findByText("机器人回复")).toBeInTheDocument();

    // 打开覆盖下拉选「高」→ 按钮改显所选档位
    await user.click(
      screen.getByTitle("推理强度：只影响当前会话的发送，不写入设置"),
    );
    await user.click(await screen.findByText("高"));
    expect(screen.getByText("高")).toBeInTheDocument();

    // 第二条发送：reasoningEffort 变为 high
    await user.type(
      screen.getByPlaceholderText(/和机器人说点什么/),
      "再来一条",
    );
    await user.keyboard("{Enter}");
    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith(
        "bot_chat",
        expect.objectContaining({ reasoningEffort: "high" }),
      );
    });
    await act(async () => {
      for (const cb of mocks.listeners["bot-msg-upserted"] ?? []) {
        cb({
          payload: {
            sessionId: "s1",
            msgId: "m1",
            role: "assistant",
            content: "机器人回复",
            turnStatus: "completed",
          },
        });
      }
    });


    // 覆盖不回写后台：全程不应出现 bot_set_config
    expect(mocks.invokeMock).not.toHaveBeenCalledWith(
      "bot_set_config",
      expect.anything(),
    );
  });

  it("输入窗口锁定对话：草稿按会话隔离，切走再切回各自保留、发送不串台（DRAFT-1）", async () => {
    const user = userEvent.setup();
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "bot_sessions_load")
        return [
          { id: "s1", title: "默认会话" },
          { id: "s2", title: "另一个" },
        ];
      return chatDefaultInvoke(cmd);
    });
    render(<ChatPanel {...defaultProps} />);
    await screen.findAllByText("默认会话");

    // S1 打草稿 → 切到 S2：输入框清空（不带走 S1 的内容）
    const input = screen.getByPlaceholderText(/和机器人说点什么/);
    await user.type(input, "给一会的草稿");
    await user.click(railSession("另一个"));
    const input2 = screen.getByPlaceholderText(/和机器人说点什么/);
    expect(input2).toHaveValue("");

    // S2 打自己的草稿 → 切回 S1：草稿原样恢复
    await user.type(input2, "给二会的草稿");
    await user.click(railSession("默认会话"));
    const input3 = screen.getByPlaceholderText(/和机器人说点什么/);
    expect(input3).toHaveValue("给一会的草稿");

    // 直接回车发送：进的是 S1、内容是 S1 的草稿（A 的字不会误发给 B）
    await user.click(input3);
    await user.keyboard("{Enter}");
    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith(
        "bot_chat",
        expect.objectContaining({
          sessionId: "s1",
          content: "给一会的草稿",
          clientMsgId: expect.any(String),
        }),
      );
    });
  });

  // 设置页在 App 里是提前 return（整棵主树被替换掉），聊天面板随之卸载——
  // 草稿放组件 state 里的话，切一次设置输入框就空了（用户报的「输入不持久」）。
  // 这里用「卸载 → 重挂载」等效复现那条路径。
  it("草稿跨挂载存活：面板卸载再挂载（切设置的等效动作），输入框内容还在", async () => {
    const user = userEvent.setup();
    const { unmount } = render(<ChatPanel {...defaultProps} />);
    await screen.findAllByText("默认会话");

    const input = screen.getByPlaceholderText(/和机器人说点什么/);
    await user.type(input, "没发出去的半句话");
    expect(input).toHaveValue("没发出去的半句话");

    // 卸载 = 设置页接管主树；重挂载 = 点「返回」
    unmount();
    render(<ChatPanel {...defaultProps} />);
    await screen.findAllByText("默认会话");
    expect(screen.getByPlaceholderText(/和机器人说点什么/)).toHaveValue(
      "没发出去的半句话",
    );
  });

  it("草稿落盘：写进 localStorage（换窗口 / 应用重启后回来还在）", async () => {
    const user = userEvent.setup();
    render(<ChatPanel {...defaultProps} />);
    await screen.findAllByText("默认会话");

    await user.type(
      screen.getByPlaceholderText(/和机器人说点什么/),
      "留着下次接着写",
    );
    await waitFor(() => {
      expect(localStorage.getItem("wmessage-chat-drafts")).toContain(
        "留着下次接着写",
      );
    });
    // 发出去即清空：空草稿不落盘（不堆垃圾条目）
    await user.keyboard("{Enter}");
    await waitFor(() => {
      const raw = localStorage.getItem("wmessage-chat-drafts") ?? "";
      expect(raw).not.toContain("留着下次接着写");
    });
  });

  it("确认弹窗不再由聊天窗呈现：bot-confirm 只有 ConfirmMap 一个监听者", async () => {
    // 两个呈现者同窗挂载时同一请求会弹两次：ConfirmMap 答完，
    // 聊天窗那份 z-50 残影还在，点它只会静默失败
    const events: string[] = [];
    mocks.listenMock.mockImplementation(async (event: string) => {
      events.push(event);
      return () => {};
    });
    render(<ChatPanel {...defaultProps} />);
    expect(await screen.findAllByText("默认会话")).not.toHaveLength(0);
    await act(async () => {});
    expect(events).not.toContain("bot-confirm");
    expect(events).toContain("bot-chat-delta");
  });

  // ── 多会话 / 本地提示瞬态 / 停止回显 / 草稿隔离（I 族四卡缺口补测） ──

  it("/compact 消息少于 2 条：只提示「消息太少，暂无需压缩」，不调压缩与落库", async () => {
    const user = userEvent.setup();
    render(<ChatPanel {...defaultProps} />);
    await screen.findAllByText("默认会话");
    const input = screen.getByPlaceholderText(/和机器人说点什么/);
    await user.type(input, "/compact ");
    await user.click(screen.getByRole("button", { name: "发送" }));
    expect(
      await screen.findByText("消息太少，暂无需压缩"),
    ).toBeInTheDocument();
    // 提示行不是模型答复形态：没有活体指示与工具折叠行
    expect(screen.queryByText(/正在思考/)).toBeNull();
    expect(screen.queryByText(/调用工具/)).toBeNull();
    expect(
      mocks.invokeMock.mock.calls.some((c) => c[0] === "bot_compact"),
    ).toBe(false);
    expect(
      mocks.invokeMock.mock.calls.some(
        (c) =>
          c[0] === "bot_history_replace_summary" || c[0] === "bot_history_save",
      ),
    ).toBe(false);
    expect(input).toHaveValue("");
  });

  it("/retry 没有用户消息：只提示「没有可重试的消息」，不调截尾与重放", async () => {
    const user = userEvent.setup();
    render(<ChatPanel {...defaultProps} />);
    await screen.findAllByText("默认会话");
    const input = screen.getByPlaceholderText(/和机器人说点什么/);
    await user.type(input, "/retry ");
    await user.click(screen.getByRole("button", { name: "发送" }));
    expect(await screen.findByText("没有可重试的消息")).toBeInTheDocument();
    expect(screen.queryByText(/正在思考/)).toBeNull();
    expect(
      mocks.invokeMock.mock.calls.some(
        (c) =>
          c[0] === "bot_history_drop_after" || c[0] === "bot_chat",
      ),
    ).toBe(false);
  });

  it("本地提示纯瞬态：/compact 与 /retry 提示重挂载即消失并回引导卡，不进载荷", async () => {
    const user = userEvent.setup();
    const { unmount } = render(<ChatPanel {...defaultProps} />);
    await screen.findAllByText("默认会话");
    const input = screen.getByPlaceholderText(/和机器人说点什么/);
    await user.type(input, "/compact ");
    await user.click(screen.getByRole("button", { name: "发送" }));
    await screen.findByText("消息太少，暂无需压缩");
    await user.type(input, "/retry ");
    await user.click(screen.getByRole("button", { name: "发送" }));
    expect(await screen.findByText("没有可重试的消息")).toBeInTheDocument();
    // 提示行没有活体指示、没有工具折叠行、没有「正在思考」字样
    expect(screen.queryByText(/正在思考/)).toBeNull();
    expect(screen.queryByText(/调用工具/)).toBeNull();

    // 重挂载（聊天页重载的等效动作）→ 提示消失，空会话回到引导卡
    unmount();
    render(<ChatPanel {...defaultProps} />);
    await screen.findAllByText("默认会话");
    expect(screen.queryByText("消息太少，暂无需压缩")).toBeNull();
    expect(screen.queryByText("没有可重试的消息")).toBeNull();
    expect(
      await screen.findByRole("button", { name: "列出我当前的任务" }),
    ).toBeInTheDocument();
    expect(screen.getByText(/问我任务、进度、安排/)).toBeInTheDocument();

    // 再发一条正常消息：提示原文不得进入 bot_chat 载荷，正常回合零落库
    const input2 = screen.getByPlaceholderText(/和机器人说点什么/);
    await user.type(input2, "刚才那条提示写的是什么？");
    await user.keyboard("{Enter}");
    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith(
        "bot_chat",
        expect.objectContaining({ content: "刚才那条提示写的是什么？" }),
      );
    });
    const chatCalls = mocks.invokeMock.mock.calls.filter(
      (c) => c[0] === "bot_chat",
    );
    const payload = JSON.stringify(chatCalls[chatCalls.length - 1]?.[1]);
    expect(payload).not.toContain("消息太少，暂无需压缩");
    expect(payload).not.toContain("没有可重试的消息");
    expect(
      mocks.invokeMock.mock.calls.some((c) => c[0] === "bot_history_save"),
    ).toBe(false);
  });

  it("/clean 成功：调 bot_history_clear，消息区清空露出引导卡，左栏条目仍在", async () => {
    const user = userEvent.setup();
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "bot_history_load_page")
        return {
          rows: [
            { msgId: "h1", role: "user", content: "第一问" },
            { msgId: "h2", role: "assistant", content: "第一答" },
          ],
          hasMore: false,
          oldestOrd: 0,
        };
      return chatDefaultInvoke(cmd);
    });
    render(<ChatPanel {...defaultProps} />);
    expect(await screen.findByText("第一问")).toBeInTheDocument();
    expect(screen.getByText("第一答")).toBeInTheDocument();
    const input = screen.getByPlaceholderText(/和机器人说点什么/);
    await user.type(input, "/clean ");
    await user.click(screen.getByRole("button", { name: "发送" }));
    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith("bot_history_clear", {
        sessionId: "s1",
      });
    });
    await waitFor(() => {
      expect(screen.queryByText("第一问")).toBeNull();
    });
    expect(screen.queryByText("第一答")).toBeNull();
    expect(
      await screen.findByRole("button", { name: "列出我当前的任务" }),
    ).toBeInTheDocument();
    expect(railSession("默认会话")).toBeInTheDocument();
  });

  it("/compact 成功：摘要行替换原历史，以「📦 上下文已压缩（原 N 条消息）：」开头", async () => {
    const user = userEvent.setup();
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "bot_history_load_page")
        return {
          rows: [
            { msgId: "h1", role: "user", content: "第一问" },
            { msgId: "h2", role: "assistant", content: "第一答" },
          ],
          hasMore: false,
          oldestOrd: 0,
        };
      if (cmd === "bot_history_replace_summary") return { msgId: "sum1" };
      return chatDefaultInvoke(cmd);
    });
    render(<ChatPanel {...defaultProps} />);
    expect(await screen.findByText("第一问")).toBeInTheDocument();
    const input = screen.getByPlaceholderText(/和机器人说点什么/);
    await user.type(input, "/compact ");
    await user.click(screen.getByRole("button", { name: "发送" }));
    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith("bot_compact", {
        sessionId: "s1",
      });
    });
    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith(
        "bot_history_replace_summary",
        {
          sessionId: "s1",
          msgIds: ["h1", "h2"],
          content: "📦 上下文已压缩（原 2 条消息）：\n压缩后的摘要",
        },
      );
    });
    await waitFor(() => {
      expect(document.body.textContent).toContain(
        "📦 上下文已压缩（原 2 条消息）：",
      );
    });
    expect(document.body.textContent).toContain("压缩后的摘要");
    expect(screen.queryByText("第一问")).toBeNull();
    expect(screen.queryByText("第一答")).toBeNull();
    expect(screen.queryByText(/压缩上下文中/)).toBeNull();
    expect(input).toHaveValue("");
  });

  it("/retry 成功：先截尾到最近用户行，再以同 clientMsgId 重放这一轮", async () => {
    const user = userEvent.setup();
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "bot_history_load_page")
        return {
          rows: [
            { msgId: "h1", role: "user", content: "第一问" },
            { msgId: "h2", role: "assistant", content: "第一答" },
          ],
          hasMore: false,
          oldestOrd: 0,
        };
      if (cmd === "bot_chat")
        return { text: "重新生成的答复", taskRefs: [] };
      return chatDefaultInvoke(cmd);
    });
    render(<ChatPanel {...defaultProps} />);
    expect(await screen.findByText("第一答")).toBeInTheDocument();
    const input = screen.getByPlaceholderText(/和机器人说点什么/);
    await user.type(input, "/retry ");
    await user.click(screen.getByRole("button", { name: "发送" }));
    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith("bot_history_drop_after", {
        sessionId: "s1",
        msgId: "h1",
      });
    });
    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith(
        "bot_chat",
        expect.objectContaining({
          sessionId: "s1",
          content: "第一问",
          clientMsgId: "h1",
        }),
      );
    });
    const calls = mocks.invokeMock.mock.calls;
    const dropIdx = calls.findIndex((c) => c[0] === "bot_history_drop_after");
    const chatIdx = calls.findIndex((c) => c[0] === "bot_chat");
    expect(dropIdx).toBeGreaterThanOrEqual(0);
    expect(chatIdx).toBeGreaterThan(dropIdx);
    await act(async () => {
      for (const cb of mocks.listeners["bot-msg-upserted"] ?? []) {
        cb({
          payload: {
            sessionId: "s1",
            msgId: "h3",
            role: "assistant",
            content: "重新生成的答复",
            turnStatus: "completed",
          },
        });
      }
    });
    expect(await screen.findByText("重新生成的答复")).toBeInTheDocument();
  });

  it("首轮自动改名：新对话发首条消息后改成前 20 字，没发过的仍是「新对话」", async () => {
    const user = userEvent.setup();
    let created = 0;
    mocks.invokeMock.mockImplementation(
      async (cmd: string, args?: Record<string, unknown>) => {
        void args;
        if (cmd === "bot_session_create") {
          created += 1;
          return created === 1
            ? { id: "s-new", title: "新对话" }
            : { id: "s-new2", title: "新对话" };
        }
        return chatDefaultInvoke(cmd);
      },
    );
    render(<ChatPanel {...defaultProps} />);
    await screen.findAllByText("默认会话");
    await user.click(screen.getByText("新建对话"));
    await waitFor(() => {
      expect(screen.getByRole("heading", { level: 2 })).toHaveTextContent(
        "新对话",
      );
    });
    const longText = "第一句用来触发自动改名的超长消息一二三四五六七八九十";
    const input = screen.getByPlaceholderText(/和机器人说点什么/);
    await user.type(input, longText);
    await user.keyboard("{Enter}");
    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith("bot_session_rename", {
        id: "s-new",
        title: longText.slice(0, 20),
      });
    });
    const short = longText.slice(0, 20);
    expect(short.length).toBe(20);
    await waitFor(() => {
      expect(screen.getByRole("heading", { level: 2 })).toHaveTextContent(
        short,
      );
    });
    expect(rail().getByText(short)).toBeInTheDocument();
    expect(railSession("默认会话")).toBeInTheDocument();

    // 再建一条不发消息：它仍是「新对话」，发过的条目保持改名后的标题
    await user.click(screen.getByText("新建对话"));
    await waitFor(() => {
      expect(created).toBe(2);
    });
    await waitFor(() => {
      expect(screen.getByRole("heading", { level: 2 })).toHaveTextContent(
        "新对话",
      );
    });
    expect(rail().getByText("新对话")).toBeInTheDocument();
    expect(rail().getByText(short)).toBeInTheDocument();

    // 点回旧会话：头部标题跟着切
    await user.click(railSession("默认会话"));
    await waitFor(() => {
      expect(screen.getByRole("heading", { level: 2 })).toHaveTextContent(
        "默认会话",
      );
    });
  });

  it("删除会话：先弹系统原生确认，取消保留条目与草稿，确定后删会话并清草稿", async () => {
    const user = userEvent.setup();
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "bot_sessions_load")
        return [
          { id: "s1", title: "默认会话" },
          { id: "s2", title: "另一个" },
        ];
      return chatDefaultInvoke(cmd);
    });
    render(<ChatPanel {...defaultProps} />);
    await screen.findAllByText("默认会话");
    // 给 s2 留一份草稿再切回 s1
    await user.click(railSession("另一个"));
    const input = screen.getByPlaceholderText(/和机器人说点什么/);
    await waitFor(() => expect(input).toHaveValue(""));
    await user.type(input, "BBB 未发送");
    await waitFor(() => {
      expect(localStorage.getItem("wmessage-chat-drafts") ?? "").toContain(
        "BBB 未发送",
      );
    });
    await user.click(railSession("默认会话"));
    await waitFor(() => expect(input).toHaveValue(""));
    const s2Row = railSession("另一个").closest("div");
    expect(s2Row).not.toBeNull();

    // 取消：确认框文案 + 原生选项，条目与草稿都保留
    mocks.askMock.mockResolvedValueOnce(false);
    await user.hover(s2Row as HTMLElement);
    await user.click(within(s2Row as HTMLElement).getByTitle("删除此对话"));
    await waitFor(() => {
      expect(mocks.askMock).toHaveBeenCalledWith(
        "删除对话「另一个」？消息记录一并删除。",
        {
          title: "确认操作",
          kind: "warning",
          okLabel: "确定",
          cancelLabel: "取消",
        },
      );
    });
    expect(
      mocks.invokeMock.mock.calls.some((c) => c[0] === "bot_session_delete"),
    ).toBe(false);
    expect(rail().queryByText("另一个")).toBeInTheDocument();
    expect(localStorage.getItem("wmessage-chat-drafts") ?? "").toContain(
      "BBB 未发送",
    );

    // 确定：删会话，条目消失，被删会话的草稿一并清掉
    mocks.askMock.mockResolvedValueOnce(true);
    await user.click(within(s2Row as HTMLElement).getByTitle("删除此对话"));
    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith("bot_session_delete", {
        id: "s2",
      });
    });
    await waitFor(() => {
      expect(rail().queryByText("另一个")).toBeNull();
    });
    await waitFor(() => {
      const drafts = JSON.parse(
        localStorage.getItem("wmessage-chat-drafts") ?? "{}",
      ) as Record<string, unknown>;
      expect(drafts).not.toHaveProperty("s2");
      expect(JSON.stringify(drafts)).not.toContain("BBB 未发送");
    });
  });

  it("草稿含附件与任务引用：按会话隔离并随草稿落盘，重挂载后各自恢复", async () => {
    const user = userEvent.setup();
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "bot_sessions_load")
        return [
          { id: "s1", title: "默认会话" },
          { id: "s2", title: "另一个" },
        ];
      return chatDefaultInvoke(cmd);
    });
    const props = {
      ...defaultProps,
      tasks: [
        { id: "t1", title: "写周报", column: "todo" as const },
        { id: "t2", title: "改文档", column: "todo" as const },
      ],
    };
    const readDrafts = () =>
      JSON.parse(localStorage.getItem("wmessage-chat-drafts") ?? "{}") as Record<
        string,
        { text: string; files: string[]; refs: { id: string; title: string }[] }
      >;
    const { unmount } = render(<ChatPanel {...props} />);
    await screen.findAllByText("默认会话");
    // s1：拖入附件 + 右侧栏引用任务
    const handler = mocks.dragDropHandlers[mocks.dragDropHandlers.length - 1];
    expect(handler).toBeDefined();
    await act(async () => {
      await handler({
        payload: {
          type: "drop",
          paths: ["/tmp/a.docx"],
          position: { x: 0, y: 0 },
        },
      });
    });
    expect(await screen.findByTitle("/tmp/a.docx")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "展开右侧栏" }));
    const ctxRail = within(
      screen.getByRole("complementary", { name: "上下文侧栏" }),
    );
    await user.click(ctxRail.getByRole("button", { name: "引用任务：改文档" }));
    expect(screen.getByTitle("改文档")).toBeInTheDocument();
    const s1Draft = {
      text: "",
      files: ["/tmp/a.docx"],
      refs: [{ id: "t2", title: "改文档" }],
    };
    await waitFor(() => {
      expect(readDrafts()).toEqual({ s1: s1Draft });
    });

    // 切到 s2：看不到 s1 的附件与引用；s2 草稿独立落盘
    await user.click(railSession("另一个"));
    const input2 = screen.getByPlaceholderText(/和机器人说点什么/);
    await waitFor(() => expect(input2).toHaveValue(""));
    expect(screen.queryByText(/a\.docx/)).toBeNull();
    expect(screen.queryByTitle("改文档")).toBeNull();
    await user.type(input2, "BBB 未发送");
    await waitFor(() => {
      expect(readDrafts()).toEqual({
        s1: s1Draft,
        s2: { text: "BBB 未发送", files: [], refs: [] },
      });
    });

    // 卸载重挂载：上次停在 s2 → s2 草稿恢复；切回 s1 → 附件与引用都还在
    unmount();
    render(<ChatPanel {...props} />);
    await screen.findAllByText("默认会话");
    await waitFor(() => {
      expect(
        screen.getByPlaceholderText(/和机器人说点什么/),
      ).toHaveValue("BBB 未发送");
    });
    expect(screen.queryByTitle("/tmp/a.docx")).toBeNull();
    expect(screen.queryByTitle("改文档")).toBeNull();
    await user.click(railSession("默认会话"));
    await waitFor(() => {
      expect(screen.getByTitle("/tmp/a.docx")).toBeInTheDocument();
    });
    expect(screen.getByTitle("改文档")).toBeInTheDocument();
  });

  it("停止回显：⏹ 已停 N 条贴在输入区上方不在消息流，已流出正文保留，下一轮即消失", async () => {
    const user = userEvent.setup();
    let releaseChat!: (v: { text: string; taskRefs: [] }) => void;
    const chatGate = new Promise<{ text: string; taskRefs: [] }>((r) => {
      releaseChat = r;
    });
    let chatCount = 0;
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "bot_chat") {
        chatCount += 1;
        if (chatCount === 1) return chatGate;
        return { text: "第二轮回复", taskRefs: [] };
      }
      if (cmd === "bot_stop") return 2;
      return chatDefaultInvoke(cmd);
    });
    render(<ChatPanel {...defaultProps} />);
    await screen.findAllByText("默认会话");
    const input = screen.getByPlaceholderText(/和机器人说点什么/);
    await user.type(input, "长时间任务");
    await user.keyboard("{Enter}");
    await screen.findByTitle("停止当前回复");
    // 流式正文先流出来
    await act(async () => {
      for (const cb of mocks.listeners["bot-chat-delta"] ?? []) {
        cb({ payload: { sessionId: "s1", text: "已流出的半截正文" } });
      }
    });
    expect(await screen.findByText(/已流出的半截正文/)).toBeInTheDocument();
    await user.click(screen.getByTitle("停止当前回复"));
    const notice = await screen.findByTitle("本会话被置停止标志的执行条数");
    expect(notice.textContent).toContain("⏹ 已停 2 条");
    expect(mocks.invokeMock).toHaveBeenCalledWith("bot_stop", {
      sessionId: "s1",
    });
    // 不在消息流里：在 chat-scroll 之外、输入框之前
    expect(screen.getByTestId("chat-scroll").contains(notice)).toBe(false);
    const ta = screen.getByPlaceholderText(/回复中…/);
    expect(
      notice.compareDocumentPosition(ta) & Node.DOCUMENT_POSITION_FOLLOWING,
    ).not.toBe(0);
    // 已流出的正文保留在原助手气泡里
    expect(screen.getByText(/已流出的半截正文/)).toBeInTheDocument();

    // 收尾这一轮后在途结束；开始下一轮后停止反馈行消失
    await act(async () => {
      releaseChat({ text: "第一轮回复", taskRefs: [] });
    });
    await waitFor(() => {
      expect(
        screen.getByPlaceholderText(/和机器人说点什么/),
      ).toBeInTheDocument();
    });
    expect(
      screen.getByTitle("本会话被置停止标志的执行条数"),
    ).toBeInTheDocument();
    const input2 = screen.getByPlaceholderText(/和机器人说点什么/);
    await user.type(input2, "下一轮");
    await user.keyboard("{Enter}");
    await waitFor(() => {
      expect(chatCount).toBe(2);
    });
    await waitFor(() => {
      expect(
        screen.queryByTitle("本会话被置停止标志的执行条数"),
      ).toBeNull();
    });
  });
});
