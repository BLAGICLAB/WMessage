import { describe, it, expect, vi, beforeEach, afterEach } from "vitest";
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
/** 头部标题：确认「当前在看哪一段对话」 */
const currentTitle = () => screen.getByRole("heading", { level: 2 });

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
mocks.listenMock.mockImplementation(async () => () => {});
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
  mocks.listenMock.mockClear();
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
/* 在途回合不丢：发出去的消息，切走再切回来必须还在。
 *
 * 根因：普通对话的历史只有前端在**回合收尾时**整段写库——回合进行中，
 * 用户消息只活在 React 内存里。任何一次「按会话重载历史」（切会话 /
 * 跨窗口跳会话 / 执行会话围观）都用库里旧历史整段替换视图，在途的用户
 * 消息当场消失；下一回合收尾再把这份残缺视图整段写回库，丢失就变永久。 */
describe("在途回合（切走再切回不丢消息）", () => {
  /** 仿库的存/取：bot_history_save 整段覆盖写，bot_history_load 原样读回 */
  const db = new Map<string, { role: string; content: string }[]>();
  const sessions = [
    { id: "s1", title: "会话一" },
    { id: "s2", title: "会话二" },
  ];
  /** 机器人一直不回复：回合保持在途，正好复现「消息发出去还没回来」的时刻 */
  const useDb = () => {
    mocks.invokeMock.mockImplementation(
      async (cmd: string, args?: Record<string, unknown>) => {
        if (cmd === "bot_sessions_load") return sessions;
        if (cmd === "bot_history_load")
          return db.get(String(args?.sessionId)) ?? [];
        if (cmd === "bot_history_load_page")
          return { rows: [], hasMore: false, oldestOrd: null };
        if (cmd === "bot_history_save") {
          db.set(
            String(args?.sessionId),
            (args?.messages ?? []) as { role: string; content: string }[],
          );
          return null;
        }
        if (cmd === "bot_chat") return new Promise(() => {});
        return chatDefaultInvoke(cmd);
      },
    );
  };

  beforeEach(() => {
    db.clear();
  });
  afterEach(() => {
    mocks.invokeMock.mockImplementation(chatDefaultInvoke);
    mocks.listenMock.mockImplementation(async () => () => {});
  });

  it("发出去的消息：切到别的会话再切回来，这条消息必须还在", async () => {
    const user = userEvent.setup();
    useDb();
    render(<ChatPanel {...defaultProps} />);
    expect(await screen.findAllByText("会话一")).not.toHaveLength(0);
    const input = screen.getByPlaceholderText(/和机器人说点什么/);
    await user.type(input, "是不是Python撞钟墙了？");
    await user.keyboard("{Enter}");
    expect(
      await screen.findByText("是不是Python撞钟墙了？"),
    ).toBeInTheDocument();
    // 切到另一个会话
    await user.click(railSession("会话二"));
    await waitFor(() => expect(currentTitle()).toHaveTextContent("会话二"));
    // 再切回来：这一轮还没回完，视图里不能凭空少掉用户发的那条
    await user.click(railSession("会话一"));
    await waitFor(() => expect(currentTitle()).toHaveTextContent("会话一"));
    expect(
      await screen.findByText("是不是Python撞钟墙了？"),
    ).toBeInTheDocument();
  });

  it("已流出的回复正文：切走再切回，占位气泡要接着这段文字", async () => {
    const user = userEvent.setup();
    let deltaHandler:
      | ((e: { payload: Record<string, unknown> }) => void)
      | null = null;
    mocks.listenMock.mockImplementation(async (event: string, cb: unknown) => {
      if (event === "bot-chat-delta")
        deltaHandler = cb as typeof deltaHandler;
      return () => {};
    });
    useDb();
    render(<ChatPanel {...defaultProps} />);
    expect(await screen.findAllByText("会话一")).not.toHaveLength(0);
    const input = screen.getByPlaceholderText(/和机器人说点什么/);
    await user.type(input, "继续");
    await user.keyboard("{Enter}");
    await act(async () => {
      (
        deltaHandler as unknown as (e: {
          payload: Record<string, unknown>;
        }) => void
      )({ payload: { text: "已经说了一半", sessionId: "s1" } });
    });
    expect(await screen.findByText("已经说了一半")).toBeInTheDocument();
    await user.click(railSession("会话二"));
    await waitFor(() => expect(currentTitle()).toHaveTextContent("会话二"));
    await user.click(railSession("会话一"));
    await waitFor(() => expect(currentTitle()).toHaveTextContent("会话一"));
    // 已读到的半截回复要接得上，不凭空少一半
    expect(await screen.findByText("已经说了一半")).toBeInTheDocument();
  });

  // 应用重启 / 面板重挂载后接回在途回复：后端说这一轮还在跑、本地没有它的
  // 状态 → 把这一轮的事件按序补齐（补齐走的是与实时订阅同一批处理器）。
  it("在途回灌：后端说还在跑 → 这一轮的事件补进气泡", async () => {
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "bot_stream_replay")
        return {
          events: [
            {
              seq: 1,
              event: "bot-chat-delta",
              payload: { text: "补齐的半截", sessionId: "s1", seq: 1 },
            },
          ],
          lastSeq: 1,
          truncated: false,
          inflight: true,
        };
      return chatDefaultInvoke(cmd);
    });
    render(<ChatPanel {...defaultProps} />);
    expect(await screen.findByText("补齐的半截")).toBeInTheDocument();
  });

  // 补齐与实时会重叠：同一条事件两边各来一次时，第二次必须被序号闸挡住——
  // 不挡就是「重说了一遍」（正文叠成两半）。
  it("在途回灌：同号事件再从实时通道来一次 → 不重复叠加", async () => {
    let delta: ((e: { payload: Record<string, unknown> }) => void) | null = null;
    mocks.listenMock.mockImplementation(async (event: string, cb: unknown) => {
      if (event === "bot-chat-delta")
        delta = cb as typeof delta;
      return () => {};
    });
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "bot_stream_replay")
        return {
          events: [
            {
              seq: 1,
              event: "bot-chat-delta",
              payload: { text: "只该有一遍", sessionId: "s1", seq: 1 },
            },
          ],
          lastSeq: 1,
          truncated: false,
          inflight: true,
        };
      return chatDefaultInvoke(cmd);
    });
    render(<ChatPanel {...defaultProps} />);
    expect(await screen.findByText("只该有一遍")).toBeInTheDocument();
    // 实时通道把同一条（seq=1）再送一次 → 序号闸挡住，正文不叠
    await act(async () => {
      (
        delta as unknown as (e: { payload: Record<string, unknown> }) => void
      )({
        payload: { text: "只该有一遍", sessionId: "s1", seq: 1 },
      });
    });
    await new Promise((r) => setTimeout(r, 50));
    const hits = screen.getAllByText("只该有一遍");
    expect(hits).toHaveLength(1);
  });

  // 后端说没在跑 → 不回灌（这一轮已经收尾，正文以库为准）
  it("在途回灌：后端说已收尾 → 不补任何东西", async () => {
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "bot_stream_replay")
        return { events: [], lastSeq: 0, truncated: false, inflight: false };
      return chatDefaultInvoke(cmd);
    });
    render(<ChatPanel {...defaultProps} />);
    await screen.findAllByText("默认会话");
    await waitFor(() => {
      expect(
        mocks.invokeMock.mock.calls.filter((c) => c[0] === "bot_stream_replay"),
      ).not.toHaveLength(0);
    });
    expect(screen.queryByText("补齐的半截")).not.toBeInTheDocument();
  });

  // 挂载时把后端在跑的那些会话都接回来——不止当前会话：并行回复（PAR-1）
  // 的那些会话的半截内容也在，别让它们只剩最终正文。
  it("挂载时接回在途列表里的其他会话", async () => {
    mocks.invokeMock.mockImplementation(async (cmd: string, args?: unknown) => {
      if (cmd === "bot_inflight_list")
        return [
          { sessionId: "s2", startedAt: 1, lastSeq: 1, eventCount: 1 },
        ];
      if (cmd === "bot_stream_replay" && (args as { sessionId?: string })?.sessionId === "s2")
        return {
          events: [
            {
              seq: 1,
              event: "bot-chat-delta",
              payload: { text: "另一会话的半截", sessionId: "s2", seq: 1 },
            },
          ],
          lastSeq: 1,
          truncated: false,
          inflight: true,
        };
      return chatDefaultInvoke(cmd);
    });
    render(<ChatPanel {...defaultProps} />);
    // s2 不在当前视图 → 内容进的是权威副本（切过去就能接上）
    await waitFor(() => {
      expect(streamState.metaOf("s2")?.text).toBe("另一会话的半截");
    });
    expect(streamState.isInflight("s2")).toBe(true);
  });

  // webview 重载（⌘R）后的整轮还原：重挂载时 streamState 为空，历史里只有用户行，
  // 在途回放先把已流出的正文逐字补齐；终态后终稿落库覆盖回放气泡，同一段正文
  // 只出现一次（残缺视图整段写回库的老问题不复现）。
  it("webview 重载整轮还原：回放逐字补齐，终稿覆盖后同一段正文只出现一次", async () => {
    const fire: Record<
      string,
      Array<(e: { payload: Record<string, unknown> }) => void>
    > = {};
    mocks.listenMock.mockImplementation(async (event: string, cb: unknown) => {
      (fire[event] ??= []).push(
        cb as (e: { payload: Record<string, unknown> }) => void,
      );
      return () => {};
    });
    const userRow = {
      msgId: "m1",
      role: "user",
      content: "慢流提问",
      refsJson: null,
      thinking: null,
      toolsJson: null,
    };
    const finalRow = {
      msgId: "m2",
      role: "assistant",
      content: "【01】【02】【03】",
      refsJson: null,
      thinking: null,
      toolsJson: null,
      turnStatus: "completed",
    };
    let finished = false;
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "bot_sessions_load") return [{ id: "s1", title: "会话一" }];
      if (cmd === "bot_history_load")
        return finished ? [userRow, finalRow] : [userRow];
      if (cmd === "bot_history_load_page")
        return {
          rows: finished ? [userRow, finalRow] : [userRow],
          hasMore: false,
          oldestOrd: 0,
        };
      if (cmd === "bot_inflight_list")
        return [{ sessionId: "s1", startedAt: 1, lastSeq: 3, eventCount: 3 }];
      if (cmd === "bot_stream_replay")
        return finished
          ? { events: [], lastSeq: 3, truncated: false, inflight: false }
          : {
              events: [
                {
                  seq: 1,
                  event: "bot-chat-delta",
                  payload: { text: "【01】", sessionId: "s1", seq: 1 },
                },
                {
                  seq: 2,
                  event: "bot-chat-delta",
                  payload: { text: "【02】", sessionId: "s1", seq: 2 },
                },
                {
                  seq: 3,
                  event: "bot-chat-delta",
                  payload: { text: "【03】", sessionId: "s1", seq: 3 },
                },
              ],
              lastSeq: 3,
              truncated: false,
              inflight: true,
            };
      return chatDefaultInvoke(cmd);
    });
    render(<ChatPanel {...defaultProps} />);
    const bodyText = () => document.body.textContent ?? "";
    const countOf = (text: string) =>
      bodyText().split(text).length - 1;
    // 回放补齐：三段按序逐字出现，各只一次
    await waitFor(() => {
      expect(bodyText()).toContain("【01】【02】【03】");
    });
    expect(countOf("【01】")).toBe(1);
    expect(countOf("【02】")).toBe(1);
    expect(countOf("【03】")).toBe(1);
    expect(bodyText().indexOf("【01】")).toBeLessThan(
      bodyText().indexOf("【02】"),
    );
    expect(bodyText().indexOf("【02】")).toBeLessThan(
      bodyText().indexOf("【03】"),
    );

    // 终态：后端落终稿行，前端重拉最终文本覆盖回放气泡
    const loadsBefore = mocks.invokeMock.mock.calls.filter(
      (c) => c[0] === "bot_history_load",
    ).length;
    finished = true;
    await act(async () => {
      for (const cb of fire["bot-turn-status"] ?? []) {
        cb({ payload: { status: "completed", sessionId: "s1" } });
      }
    });
    await waitFor(() => {
      expect(streamState.isInflight("s1")).toBe(false);
      expect(
        mocks.invokeMock.mock.calls.filter((c) => c[0] === "bot_history_load")
          .length,
      ).toBeGreaterThan(loadsBefore);
    });
    // 终稿到位后仍逐字一致，同一段正文每片只出现一次
    await waitFor(() => {
      expect(bodyText()).toContain("【01】【02】【03】");
    });
    expect(countOf("【01】")).toBe(1);
    expect(countOf("【02】")).toBe(1);
    expect(countOf("【03】")).toBe(1);
    expect(bodyText().indexOf("【01】")).toBeLessThan(
      bodyText().indexOf("【02】"),
    );
    expect(bodyText().indexOf("【02】")).toBeLessThan(
      bodyText().indexOf("【03】"),
    );
  });

  // 序号按会话跨轮连续（上一轮占过号）：本轮首个事件 seq 不从 1 起，回放
  // 对 afterSeq=0 会报 truncated。重挂载时「当前会话回灌」与「在途列表全量
  // 回灌」都会够到同一会话——第二次拿到这份窗口时不得当成「对不上」整轮
  // 重建，否则回放正文被再灌一遍（同一段文字叠两遍）。
  it("重挂载接回在途：回放窗口序号不从 1 起（truncated）→ 同轮正文只补一遍", async () => {
    let replays = 0;
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "bot_sessions_load") return [{ id: "s1", title: "会话一" }];
      if (cmd === "bot_inflight_list") {
        // 迟一拍返回：让当前会话的首轮回灌先跑完，模拟真实竞态
        await new Promise((r) => setTimeout(r, 0));
        return [{ sessionId: "s1", startedAt: 1, lastSeq: 6, eventCount: 3 }];
      }
      if (cmd === "bot_stream_replay") {
        replays += 1;
        return {
          events: [
            {
              seq: 4,
              event: "bot-chat-delta",
              payload: { text: "【04】", sessionId: "s1", seq: 4 },
            },
            {
              seq: 5,
              event: "bot-chat-delta",
              payload: { text: "【05】", sessionId: "s1", seq: 5 },
            },
            {
              seq: 6,
              event: "bot-chat-delta",
              payload: { text: "【06】", sessionId: "s1", seq: 6 },
            },
          ],
          lastSeq: 6,
          truncated: true,
          inflight: true,
        };
      }
      return chatDefaultInvoke(cmd);
    });
    render(<ChatPanel {...defaultProps} />);
    await waitFor(() =>
      expect(streamState.metaOf("s1")?.text).toBe("【04】【05】【06】"),
    );
    await act(async () => {
      await new Promise((r) => setTimeout(r, 60));
    });
    expect(replays, "当前会话只该回灌一次").toBe(1);
    const bodyText = document.body.textContent ?? "";
    expect(bodyText.split("【04】").length - 1).toBe(1);
    expect(bodyText.split("【05】").length - 1).toBe(1);
    expect(bodyText.split("【06】").length - 1).toBe(1);
  });

  it("回合开始不再前端落库：用户行落库权归后端（真源化批 2）", async () => {
    const user = userEvent.setup();
    useDb();
    render(<ChatPanel {...defaultProps} />);
    expect(await screen.findAllByText("会话一")).not.toHaveLength(0);
    const input = screen.getByPlaceholderText(/和机器人说点什么/);
    await user.type(input, "先记下来");
    await user.keyboard("{Enter}");
    // 「回合开始即落库」的 durability 由后端接替：guard 过了就落用户行
    // （busy 判定在前，拒答零落行），前端只发本轮意图
    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith(
        "bot_chat",
        expect.objectContaining({
          sessionId: "s1",
          content: "先记下来",
          clientMsgId: expect.any(String),
        }),
      );
    });
    // bot_chat 之前前端零落库：save 只发生在回合收尾（done 快照，批 3 退役）
    const chatAt = mocks.invokeMock.mock.calls.findIndex(
      (c) => c[0] === "bot_chat",
    );
    expect(chatAt).toBeGreaterThanOrEqual(0);
    const savedBeforeChat = mocks.invokeMock.mock.calls
      .slice(0, chatAt)
      .some((c) => c[0] === "bot_history_save");
    expect(savedBeforeChat).toBe(false);
  });
});

/* 后端发起的轮（围观执行会话 / 回灌接回）没有 invoke 收尾，终态事件就是
 * 唯一的清场时机：终态不清场，下一轮的正文会接在旧文本上、二次回灌被
 * 游标挡住（切走再切回丢正文的根）。 */
describe("后端发起轮：终态清场与回灌重建", () => {
  afterEach(() => {
    mocks.invokeMock.mockImplementation(chatDefaultInvoke);
    mocks.listenMock.mockImplementation(async () => () => {});
  });

  it("回灌轮收到终态 → 游标与权威副本一并清掉，下一轮从零累积", async () => {
    const fire: Record<
      string,
      (e: { payload: Record<string, unknown> }) => void
    > = {};
    mocks.listenMock.mockImplementation(async (event: string, cb: unknown) => {
      fire[event] = cb as (e: { payload: Record<string, unknown> }) => void;
      return () => {};
    });
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "bot_stream_replay")
        return {
          events: [
            {
              seq: 1,
              event: "bot-chat-delta",
              payload: { text: "上一轮的尾巴", sessionId: "s1", seq: 1 },
            },
          ],
          lastSeq: 1,
          truncated: false,
          inflight: true,
        };
      return chatDefaultInvoke(cmd);
    });
    render(<ChatPanel {...defaultProps} />);
    await screen.findByText("上一轮的尾巴");
    await act(async () => {
      fire["bot-turn-status"]?.({
        payload: { status: "completed", sessionId: "s1" },
      });
    });
    await act(async () => {});
    expect(streamState.seqOf("s1")).toBe(0);
    expect(streamState.metaOf("s1")).toBeUndefined();
    expect(streamState.isInflight("s1")).toBe(false);
    expect(streamState.isResumed("s1")).toBe(false);
    // 下一轮的增量从零累积，不接旧尾巴
    await act(async () => {
      fire["bot-chat-delta"]?.({
        payload: { text: "新一轮", sessionId: "s1", seq: 2 },
      });
    });
    expect(streamState.metaOf("s1")?.text).toBe("新一轮");
  });

  it("二次回灌窗口与本地游标不连续 → 清残迹整轮重建，旧文不混入", async () => {
    const user = userEvent.setup();
    let s1Calls = 0;
    mocks.invokeMock.mockImplementation(
      async (cmd: string, args?: Record<string, unknown>) => {
        if (cmd === "bot_sessions_load")
          return [
            { id: "s1", title: "会话一" },
            { id: "s2", title: "会话二" },
          ];
        if (cmd === "bot_stream_replay") {
          if ((args as { sessionId?: string })?.sessionId !== "s1")
            return { events: [], lastSeq: 0, truncated: false, inflight: false };
          s1Calls += 1;
          if (s1Calls === 1)
            return {
              events: [
                {
                  seq: 1,
                  event: "bot-chat-delta",
                  payload: { text: "上一轮", sessionId: "s1", seq: 1 },
                },
              ],
              lastSeq: 1,
              truncated: false,
              inflight: true,
            };
          // 缓冲头部已被裁（truncated）：新一轮事件从 seq 5 起，
          // 本地游标还停在 1——中间对不上，必须清掉重建
          return {
            events: [
              {
                seq: 5,
                event: "bot-chat-delta",
                payload: { text: "新一轮开头", sessionId: "s1", seq: 5 },
              },
            ],
            lastSeq: 5,
            truncated: true,
            inflight: true,
          };
        }
        return chatDefaultInvoke(cmd);
      },
    );
    render(<ChatPanel {...defaultProps} />);
    await screen.findByText("上一轮");
    // 切走再切回，触发第二次回灌
    await user.click(railSession("会话二"));
    await waitFor(() => expect(currentTitle()).toHaveTextContent("会话二"));
    await user.click(railSession("会话一"));
    await waitFor(() => expect(currentTitle()).toHaveTextContent("会话一"));
    await waitFor(() => {
      expect(streamState.metaOf("s1")?.text).toBe("新一轮开头");
    });
    expect(streamState.metaOf("s1")?.text).not.toContain("上一轮");
  });

  // 回放报 truncated 只说明窗口最老序号不是 1（序号跨轮连续，本轮从上一轮
  // 的号往后接着发），不代表本地游标与窗口之间有洞：游标紧邻窗口头时接得上，
  // 清掉重建会把已流出但窗口里没有的头部正文丢掉。
  it("二次回灌：窗口 truncated 但本地游标落在窗口内 → 不整轮重建，已流出正文不丢", async () => {
    const user = userEvent.setup();
    let s1Replays = 0;
    mocks.invokeMock.mockImplementation(
      async (cmd: string, args?: Record<string, unknown>) => {
        if (cmd === "bot_sessions_load")
          return [
            { id: "s1", title: "会话一" },
            { id: "s2", title: "会话二" },
          ];
        if (cmd === "bot_stream_replay") {
          if ((args as { sessionId?: string })?.sessionId !== "s1")
            return { events: [], lastSeq: 0, truncated: false, inflight: false };
          s1Replays += 1;
          if (s1Replays === 1)
            return {
              events: [
                {
                  seq: 1,
                  event: "bot-chat-delta",
                  payload: { text: "【01】", sessionId: "s1", seq: 1 },
                },
                {
                  seq: 2,
                  event: "bot-chat-delta",
                  payload: { text: "【02】", sessionId: "s1", seq: 2 },
                },
              ],
              lastSeq: 2,
              truncated: false,
              inflight: true,
            };
          return {
            events: [
              {
                seq: 3,
                event: "bot-chat-delta",
                payload: { text: "【03】", sessionId: "s1", seq: 3 },
              },
            ],
            lastSeq: 3,
            truncated: true,
            inflight: true,
          };
        }
        return chatDefaultInvoke(cmd);
      },
    );
    render(<ChatPanel {...defaultProps} />);
    await screen.findByText("【01】【02】");
    await user.click(railSession("会话二"));
    await waitFor(() => expect(currentTitle()).toHaveTextContent("会话二"));
    await user.click(railSession("会话一"));
    await waitFor(() => expect(currentTitle()).toHaveTextContent("会话一"));
    await waitFor(() =>
      expect(streamState.metaOf("s1")?.text).toBe("【01】【02】【03】"),
    );
    await act(async () => {
      await new Promise((r) => setTimeout(r, 60));
    });
    const bodyText = document.body.textContent ?? "";
    expect(bodyText.split("【01】").length - 1).toBe(1);
    expect(bodyText.split("【02】").length - 1).toBe(1);
    expect(bodyText.split("【03】").length - 1).toBe(1);
  });

  it("切会话卡在合并窗里：旧会话的增量不打进新会话的视图", async () => {
    const user = userEvent.setup();
    let delta: ((e: { payload: Record<string, unknown> }) => void) | null = null;
    mocks.listenMock.mockImplementation(async (event: string, cb: unknown) => {
      if (event === "bot-chat-delta")
        delta = cb as typeof delta;
      return () => {};
    });
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "bot_sessions_load")
        return [
          { id: "s1", title: "会话一" },
          { id: "s2", title: "会话二" },
        ];
      return chatDefaultInvoke(cmd);
    });
    render(<ChatPanel {...defaultProps} />);
    await waitFor(() => expect(currentTitle()).toHaveTextContent("会话一"));
    // 增量入队（rAF 合并窗挂着）后立刻切走
    await act(async () => {
      delta?.({ payload: { text: "旧会话的尾巴", sessionId: "s1", seq: 1 } });
    });
    await user.click(railSession("会话二"));
    await waitFor(() => expect(currentTitle()).toHaveTextContent("会话二"));
    // 放合并窗落地：这批增量属于 s1，不得进 s2 的视图
    await act(async () => {
      await new Promise((r) => setTimeout(r, 40));
    });
    expect(screen.queryByText("旧会话的尾巴")).not.toBeInTheDocument();
  });

  it("dead-man 看门狗：在途会话长时间无事件 → 判死回收并叫停后端", async () => {
    vi.useFakeTimers();
    try {
      render(<ChatPanel {...defaultProps} />);
      await act(async () => {});
      streamState.markInflight("s1");
      streamState.rewindActivityForTest("s1", 700_000);
      await act(async () => {
        await vi.advanceTimersByTimeAsync(16_000);
      });
      expect(streamState.isInflight("s1")).toBe(false);
      expect(
        mocks.invokeMock.mock.calls.filter((c) => c[0] === "bot_stop"),
      ).not.toHaveLength(0);
      expect(screen.getByText(/长时间无任何流式事件/)).toBeInTheDocument();
    } finally {
      vi.useRealTimers();
    }
  });

  it("check 等待心跳刷新活跃戳：阻塞工具的合法静默不触发 dead-man 判死", async () => {
    vi.useFakeTimers();
    try {
      let heartbeat:
        | ((e: { payload: Record<string, unknown> }) => void)
        | null = null;
      mocks.listenMock.mockImplementation(async (event: string, cb: unknown) => {
        if (event === "bot-check-heartbeat")
          heartbeat = cb as typeof heartbeat;
        return () => {};
      });
      render(<ChatPanel {...defaultProps} />);
      await act(async () => {});
      streamState.markInflight("s1");
      // check_subagent 阻塞 700s 后来了记心跳：活跃戳回到现在，看门狗放行
      await act(async () => {
        heartbeat?.({
          payload: {
            subagentId: "sa_x",
            waitedMs: 700_000,
            sessionId: "s1",
            seq: 1,
          },
        });
      });
      await act(async () => {
        await vi.advanceTimersByTimeAsync(16_000);
      });
      expect(streamState.isInflight("s1")).toBe(true);
      expect(
        mocks.invokeMock.mock.calls.filter((c) => c[0] === "bot_stop"),
      ).toHaveLength(0);
    } finally {
      vi.useRealTimers();
    }
  });
});

/* 终态清场权与赛跑防线：invoke 轮的终态事件不得代 runChat 清场（收尾要
 * 从权威副本并 thinking/tools）；回放快照过期不得把死轮复活；世代守卫
 * 防旧轮迟到的收尾误清新轮——三条都是「删掉守卫、现有别处不红」的关键闸。 */
describe("终态清场权与赛跑防线", () => {
  afterEach(() => {
    mocks.invokeMock.mockImplementation(chatDefaultInvoke);
    mocks.listenMock.mockImplementation(async () => () => {});
  });

  it("invoke 轮的终态不清场：meta 存活到 runChat 收尾才清", async () => {
    const user = userEvent.setup();
    const fire: Record<
      string,
      (e: { payload: Record<string, unknown> }) => void
    > = {};
    mocks.listenMock.mockImplementation(async (event: string, cb: unknown) => {
      fire[event] = cb as (e: { payload: Record<string, unknown> }) => void;
      return () => {};
    });
    const db = new Map<string, { role: string; content: string }[]>();
    let release: ((v: { text: string; taskRefs?: unknown[] }) => void) | null =
      null;
    mocks.invokeMock.mockImplementation(
      async (cmd: string, args?: Record<string, unknown>) => {
        if (cmd === "bot_sessions_load")
          return [{ id: "s1", title: "会话一" }];
        if (cmd === "bot_history_load")
          return db.get(String(args?.sessionId)) ?? [];
        if (cmd === "bot_history_load_page")
          return { rows: [], hasMore: false, oldestOrd: null };
        if (cmd === "bot_history_save") {
          db.set(
            String(args?.sessionId),
            (args?.messages ?? []) as { role: string; content: string }[],
          );
          return null;
        }
        if (cmd === "bot_chat")
          return new Promise<{ text: string; taskRefs?: unknown[] }>((res) => {
            release = res;
          });
        return chatDefaultInvoke(cmd);
      },
    );
    render(<ChatPanel {...defaultProps} />);
    await screen.findAllByText("会话一");
    const input = screen.getByPlaceholderText(/和机器人说点什么/);
    await user.type(input, "发一轮");
    await user.keyboard("{Enter}");
    await act(async () => {
      fire["bot-chat-delta"]?.({
        payload: { text: "流出的正文", sessionId: "s1", seq: 1 },
      });
    });
    // 终态事件先于 invoke 落地到达：不得清 invoke 轮的权威副本
    await act(async () => {
      fire["bot-turn-status"]?.({
        payload: { status: "completed", sessionId: "s1", seq: 2 },
      });
    });
    expect(streamState.metaOf("s1")?.text).toBe("流出的正文");
    expect(streamState.isInflight("s1")).toBe(true);
    expect(streamState.isResumed("s1")).toBe(false);
    // 放行 invoke：runChat 的 finally 才统一清场
    await act(async () => {
      release?.({ text: "最终答复", taskRefs: [] });
    });
    await waitFor(() =>
      expect(streamState.metaOf("s1")).toBeUndefined(),
    );
    expect(streamState.isInflight("s1")).toBe(false);
  });

  it("回放快照过期（fetch 期间终态已到）→ 不得把死轮重新标在途", async () => {
    const fire: Record<
      string,
      (e: { payload: Record<string, unknown> }) => void
    > = {};
    mocks.listenMock.mockImplementation(async (event: string, cb: unknown) => {
      fire[event] = cb as (e: { payload: Record<string, unknown> }) => void;
      return () => {};
    });
    let resolveReplay: ((v: unknown) => void) | null = null;
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "bot_stream_replay")
        return new Promise((res) => {
          resolveReplay = res;
        });
      if (cmd === "bot_history_load") return [];
      return chatDefaultInvoke(cmd);
    });
    render(<ChatPanel {...defaultProps} />);
    await screen.findAllByText("默认会话");
    await waitFor(() => expect(resolveReplay).toBeTruthy());
    // fetch 挂起期间终态事件先处理（代际 bump）
    await act(async () => {
      fire["bot-turn-status"]?.({
        payload: { status: "completed", sessionId: "s1" },
      });
    });
    // 旧快照随后返回：inflight=true、事件里没有终态（取自终态记录之前）
    await act(async () => {
      resolveReplay?.({
        events: [
          {
            seq: 1,
            event: "bot-chat-delta",
            payload: { text: "旧半截", sessionId: "s1", seq: 1 },
          },
        ],
        lastSeq: 1,
        truncated: false,
        inflight: true,
      });
    });
    await act(async () => {
      await new Promise((r) => setTimeout(r, 30));
    });
    expect(
      streamState.isInflight("s1"),
      "死轮不得复活（会卡 busy 到看门狗兜底）",
    ).toBe(false);
    expect(streamState.metaOf("s1")).toBeUndefined();
    // 首屏走分页命令、收尾刷库走全量——两个历史命令合计计次
    const loads = mocks.invokeMock.mock.calls.filter(
      (c) => c[0] === "bot_history_load" || c[0] === "bot_history_load_page",
    ).length;
    expect(loads, "过期快照按收尾收口（loadFinalText 刷库）").toBeGreaterThan(
      1,
    );
  });

  it("世代守卫：旧轮迟到的收尾不得清掉新轮状态", () => {
    streamState.markInflight("sx");
    const staleTurn = streamState.beginTurn("sx");
    // 看门狗判死 → 状态清空 → 用户开新轮
    streamState.dropSession("sx");
    streamState.markInflight("sx");
    const freshTurn = streamState.beginTurn("sx");
    expect(streamState.endTurn("sx", staleTurn)).toBe(false);
    expect(streamState.isInflight("sx")).toBe(true);
    expect(streamState.endTurn("sx", freshTurn)).toBe(true);
    streamState.dropSession("sx");
  });

  it("markInflight 刷新活动时刻：新轮不继承旧时间戳", () => {
    streamState.markInflight("sy");
    streamState.rewindActivityForTest("sy", 700_000);
    expect(Date.now() - streamState.lastActivityOf("sy")).toBeGreaterThan(
      660_000,
    );
    streamState.markInflight("sy");
    expect(Date.now() - streamState.lastActivityOf("sy")).toBeLessThan(1_000);
    streamState.dropSession("sy");
  });

  it("终态代际是墓碑：dropSession 之后仍可对出「已收尾」", () => {
    const e0 = streamState.termEpochOf("sz");
    streamState.bumpTermEpoch("sz");
    expect(streamState.termEpochOf("sz")).toBeGreaterThan(e0);
    streamState.dropSession("sz");
    expect(
      streamState.termEpochOf("sz"),
      "终态代际不随 dropSession 清除，否则过期快照重新对上号",
    ).toBeGreaterThan(e0);
  });
});

/* 流式回放期间终稿等待预算耗尽（浏览器刷新后回灌在途回合，后端终稿尚未
 * 落库的窗口）：视图里已挂着回放气泡，超时回退的历史只剩用户行，不得用它
 * 把流式气泡整块冲掉。 */
describe("终稿等待超时：回放气泡不被只有用户行的历史冲掉", () => {
  afterEach(() => {
    vi.restoreAllMocks();
    mocks.invokeMock.mockImplementation(chatDefaultInvoke);
    mocks.listenMock.mockImplementation(async () => () => {});
  });

  it("10s 等待超时后流式气泡仍在、正文不消失", async () => {
    let now = 1_000_000;
    vi.spyOn(Date, "now").mockImplementation(() => now);
    const userRow = { role: "user", content: "慢流提问" };
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "bot_history_load_page")
        return { rows: [userRow], hasMore: false, oldestOrd: 0 };
      if (cmd === "bot_history_load") return [userRow];
      if (cmd === "bot_stream_replay")
        return {
          events: [
            {
              seq: 1,
              event: "bot-chat-delta",
              payload: { text: "回放中的半截正文", sessionId: "s1", seq: 1 },
            },
          ],
          lastSeq: 1,
          truncated: false,
          inflight: true,
        };
      return chatDefaultInvoke(cmd);
    });
    render(<ChatPanel {...defaultProps} />);
    expect(await screen.findByText("回放中的半截正文")).toBeInTheDocument();
    const loadsBefore = mocks.invokeMock.mock.calls.filter(
      (c) => c[0] === "bot_history_load",
    ).length;
    // 跨过 10s 终稿等待预算；后端历史仍只有用户行（流式尚未落库）
    now += 11_000;
    await act(async () => {
      await new Promise((r) => setTimeout(r, 400));
    });
    const loadsAfter = mocks.invokeMock.mock.calls.filter(
      (c) => c[0] === "bot_history_load",
    ).length;
    expect(loadsAfter, "超时重试应已触发回退分支").toBeGreaterThan(loadsBefore);
    expect(screen.getByText("回放中的半截正文")).toBeInTheDocument();
  });
});

/* 在途回复中再发一条 → 本地提示不能把流式占位气泡从尾行顶掉：
 * 增量/工具/终态/终稿 upsert 全按尾行定位，提示若追加在气泡后面，
 * 后续增量会另起一只新气泡，旧气泡永远停在「正在思考」并留下残影。 */
describe("在途提示与流式气泡共存", () => {
  afterEach(() => {
    mocks.invokeMock.mockImplementation(chatDefaultInvoke);
    mocks.listenMock.mockImplementation(async () => () => {});
  });

  it("回复中再发一条得本地提示 → 流式气泡继续收增量、终稿只留一条且无残影", async () => {
    const user = userEvent.setup();
    const fire: Record<
      string,
      (e: { payload: Record<string, unknown> }) => void
    > = {};
    mocks.listenMock.mockImplementation(async (event: string, cb: unknown) => {
      fire[event] = cb as (e: { payload: Record<string, unknown> }) => void;
      return () => {};
    });
    let release: ((v: { text: string; taskRefs?: unknown[] }) => void) | null =
      null;
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "bot_sessions_load") return [{ id: "s1", title: "会话一" }];
      if (cmd === "bot_history_load") return [];
      if (cmd === "bot_history_load_page")
        return { rows: [], hasMore: false, oldestOrd: null };
      if (cmd === "bot_chat")
        return new Promise<{ text: string; taskRefs?: unknown[] }>((res) => {
          release = res;
        });
      return chatDefaultInvoke(cmd);
    });
    render(<ChatPanel {...defaultProps} />);
    await screen.findAllByText("会话一");
    const input = screen.getByPlaceholderText(/和机器人说点什么/);
    await user.type(input, "慢流提问");
    await user.keyboard("{Enter}");
    await screen.findByText("慢流提问");

    await act(async () => {
      fire["bot-chat-delta"]?.({
        payload: { text: "第一段", sessionId: "s1", seq: 1 },
      });
    });
    expect(await screen.findByText("第一段")).toBeInTheDocument();

    // 回复中再发一条 → 本地提示；流式气泡必须仍是尾行
    await user.type(input, "在途再发");
    await user.keyboard("{Enter}");
    expect(
      await screen.findByText(
        "⏳ 本对话正在回复中：可切换到其他对话发送，或输入 /stop 停止本条",
      ),
    ).toBeInTheDocument();

    await act(async () => {
      fire["bot-chat-delta"]?.({
        payload: { text: "第二段", sessionId: "s1", seq: 2 },
      });
    });
    await act(async () => {
      await new Promise((r) => setTimeout(r, 60));
    });
    expect(screen.getByText("第一段第二段")).toBeInTheDocument();
    expect(screen.queryByText("第一段")).not.toBeInTheDocument();

    await act(async () => {
      fire["bot-turn-status"]?.({
        payload: { status: "completed", sessionId: "s1", seq: 3 },
      });
      fire["bot-msg-upserted"]?.({
        payload: {
          sessionId: "s1",
          msgId: "m-final",
          role: "assistant",
          content: "第一段第二段",
          turnStatus: "completed",
        },
      });
    });
    await act(async () => {
      release?.({ text: "第一段第二段", taskRefs: [] });
    });
    await waitFor(() => expect(streamState.isInflight("s1")).toBe(false));
    expect(screen.getAllByText("第一段第二段")).toHaveLength(1);
    expect(screen.queryByText(/正在思考/)).not.toBeInTheDocument();
    expect(
      screen.getByText(
        "⏳ 本对话正在回复中：可切换到其他对话发送，或输入 /stop 停止本条",
      ),
    ).toBeInTheDocument();
  });
});
