import { describe, it, expect, vi } from "vitest";
import { fireEvent, render, screen } from "@testing-library/react";
import { MessageList } from "./MessageList";
import { BUBBLE_MAX_W_PCT } from "./constants";
import type { Msg } from "./types";

// 头像本体（资料加载 / 兜底首字母）由 ActorAvatar.test 覆盖，这里只看
// 「每条消息带谁的头像、在哪一侧」——即消息行自己的布局决策。
vi.mock("../ActorAvatar", () => ({
  ActorAvatar: ({ bot, size }: { bot: boolean; size?: number }) => (
    <span data-testid="avatar" data-bot={String(bot)} data-size={String(size)} />
  ),
}));

const stableCallbacks = {
  onCopy: () => {},
  onRemove: () => {},
  onOpenTask: () => {},
  onOpenExecSession: () => {},
  onPickStarter: () => {},
};

const baseProps = {
  scrollRef: { current: null },
  viewedBusy: false,
  copiedIdx: null,
  ...stableCallbacks,
};

/** 消息行：头像挂在行首（DOM 首位），故头像是行的直接子节点 */
function rowOf(avatar: Element): HTMLElement {
  return avatar.parentElement as HTMLElement;
}

/** 行内的列容器：气泡与操作行同属它，头像不属于 */
function colOf(avatar: Element): HTMLElement {
  return rowOf(avatar).children[1] as HTMLElement;
}

describe("消息列表归属头像", () => {
  it("每条消息都带头像：用户头像在右、机器人头像在左", () => {
    const messages: Msg[] = [
      { role: "user", content: "在吗" },
      { role: "assistant", content: "在的" },
    ];
    const { container } = render(
      <MessageList messages={messages} {...baseProps} />,
    );
    const avatars = screen.getAllByTestId("avatar");
    expect(avatars).toHaveLength(2);
    expect(avatars[0]).toHaveAttribute("data-bot", "false");
    expect(avatars[1]).toHaveAttribute("data-bot", "true");

    // 头像是行的首个子元素，左右由行方向决定：row-reverse → 甩到最右
    expect(rowOf(avatars[0]).firstElementChild).toBe(avatars[0]);
    expect(rowOf(avatars[0]).className).toContain("flex-row-reverse");
    expect(rowOf(avatars[1]).firstElementChild).toBe(avatars[1]);
    expect(rowOf(avatars[1]).className).not.toContain("flex-row-reverse");
    expect(container.querySelectorAll(".chat-bubble")).toHaveLength(2);
  });

  it("头像不挤正文：气泡与操作行仍同列", () => {
    const messages: Msg[] = [
      { role: "user", content: "整理周报" },
      { role: "assistant", content: "已完成" },
    ];
    render(<MessageList messages={messages} {...baseProps} />);
    const [, botAvatar] = screen.getAllByTestId("avatar");

    // 操作行（复制/移除）与气泡同属列容器，否则会被排到头像那一列
    expect(colOf(botAvatar)).toContainElement(
      rowOf(botAvatar).querySelector(".chat-bubble") as HTMLElement,
    );
  });

  it("机器人气泡与用户气泡同一条限宽上限：不再通栏伸到头像底下", () => {
    // 回归：机器人列原先满宽（max-w-full），长回复一路伸到用户头像底下，
    // 两边不等宽——用户与机器人的气泡上限必须是同一条
    const messages: Msg[] = [
      { role: "user", content: "整理周报" },
      { role: "assistant", content: "已完成" },
    ];
    render(<MessageList messages={messages} {...baseProps} />);
    const [userAvatar, botAvatar] = screen.getAllByTestId("avatar");

    expect(colOf(botAvatar).style.maxWidth).toBe(colOf(userAvatar).style.maxWidth);
    // 上限挂在列容器上（不是气泡上）：头像不占正文宽度
    expect(colOf(botAvatar).style.maxWidth).toBe(`${BUBBLE_MAX_W_PCT}%`);
    expect(colOf(userAvatar).style.maxWidth).toBe(`${BUBBLE_MAX_W_PCT}%`);
  });
});

// 详细度三档（简洁/详细/调试）收敛为单档后的呈现契约：全部信息保留在一个
// 折叠块里，靠「默认收起 + 点开」分层（渐进披露），不再有档位设置
describe("工具折叠单档呈现", () => {
  const toolsMsg: Msg = {
    role: "assistant",
    content: "跑完了",
    tools: [
      {
        id: "t1",
        name: "read_file",
        done: true,
        ok: true,
        ms: 1200,
        args: '{"path":"SPEC.md"}',
        result: "共 114 条功能",
      },
      { id: "t2", name: "run_python", done: true, ok: false, ms: 300 },
    ],
  };

  it("默认收起：标题带进度/失败数/Σ 总耗时，入参与结果不进 DOM", () => {
    render(<MessageList messages={[toolsMsg]} {...baseProps} />);
    const title = screen.getByRole("button", { name: /调用工具 2\/2/ });
    expect(title.textContent).toContain("1 失败");
    expect(title.textContent).toContain("Σ 1.5s");
    expect(screen.queryByText(/"path"/)).toBeNull();
    expect(screen.queryByText("共 114 条功能")).toBeNull();
  });

  it("标题按段成块：失败数 / Σ 总耗时 / 正在跑的工具各占一块，窄栏下整块换行而不是被单行截断吞掉", () => {
    // 回归：Σ 总耗时原先与「调用工具 N/M」挤在同一个文本串里，中栏最窄时被
    // Fold 的单行截断直接裁掉。jsdom 不排版，这里钉住「能整块换行」的结构
    const msg: Msg = {
      ...toolsMsg,
      tools: [...(toolsMsg.tools ?? []), { id: "t3", name: "check_subagent" }],
    };
    render(<MessageList messages={[msg]} {...baseProps} />);
    const count = screen.getByText(/调用工具 2\/3/);
    const failed = screen.getByText("1 失败");
    const sigma = screen.getByText("Σ 1.5s");
    const running = screen.getByText("正在跑 check_subagent");
    const row = sigma.parentElement as HTMLElement;
    expect(row.className).toContain("flex-wrap");
    expect([...row.children]).toEqual([
      count.parentElement,
      failed,
      sigma,
      running.parentElement,
    ]);
    // 次段的分隔点挂在段首：同一行时落在两段之间，折到行首时被裁掉
    expect(sigma.className).toContain("before:content-['·']");
    // 工具名过长时只截断自己这一段，不把整行顶出气泡
    expect(running.className).toContain("truncate");
  });

  it("点开即全量：徽章行与每工具入参/结果同时可见，没有档位闸", () => {
    render(<MessageList messages={[toolsMsg]} {...baseProps} />);
    // fireEvent 而非 userEvent：点折叠标题展开（与 LiveIndicator 用例同模式）
    fireEvent.click(screen.getByText(/调用工具 2\/2/));
    expect(screen.getByText('{"path":"SPEC.md"}')).not.toBeNull();
    expect(screen.getByText("共 114 条功能")).not.toBeNull();
    // 徽章行与明细行各有一枚工具名（单档下明细恒渲染，不再被档位闸掉）
    expect(screen.getAllByText(/run_python/).length).toBeGreaterThanOrEqual(1);
  });
});

describe("失败气泡的重试入口", () => {
  const failedMsg: Msg = {
    role: "assistant",
    content:
      "半截正文\n\n⚠️ 请求大模型失败：网络连接中断（响应传输被截断），本轮未完成，可点气泡下方的「重试」重新发起这一轮",
    turnStatus: "failed",
  };

  it("失败气泡（末条）渲染「重试」，点击走既有发送路径（不新造）", () => {
    const onRetryTurn = vi.fn();
    render(
      <MessageList
        messages={[{ role: "user", content: "查一下" }, failedMsg]}
        {...baseProps}
        onRetryTurn={onRetryTurn}
      />,
    );
    const btn = screen.getByRole("button", { name: /重试/ });
    expect(btn).not.toBeDisabled();
    fireEvent.click(btn);
    expect(onRetryTurn).toHaveBeenCalledTimes(1);
  });

  it("失败行不在末位（后面已有新消息）→ 不渲染：重试 = 截尾重放，不能截掉更新的轮次", () => {
    render(
      <MessageList
        messages={[
          { role: "user", content: "查一下" },
          failedMsg,
          { role: "user", content: "新问题" },
        ]}
        {...baseProps}
        onRetryTurn={vi.fn()}
      />,
    );
    expect(screen.queryByRole("button", { name: /重试/ })).not.toBeInTheDocument();
  });

  it("没有前置用户消息 → 不渲染（无处重放）", () => {
    render(
      <MessageList
        messages={[failedMsg]}
        {...baseProps}
        onRetryTurn={vi.fn()}
      />,
    );
    expect(screen.queryByRole("button", { name: /重试/ })).not.toBeInTheDocument();
  });
});

// 一条助手气泡承载本轮全部执行态：流式期间活体指示、思考过程、工具调用、
// 子 agent 条带、正文按固定次序自上而下排在同一气泡内
describe("助手气泡承载本轮执行态", () => {
  it("气泡内四段次序：活体指示 → 思考过程 → 工具调用 → 子 agent 条带 → 正文", () => {
    const now = Date.now();
    const msg: Msg = {
      role: "assistant",
      content: "最终正文在这里",
      streaming: true,
      turnStatus: "running",
      turnDetail: "正在思考",
      turnStartedAt: now,
      thinking: "先想一下再动手",
      tools: [{ id: "t1", name: "run_python", done: false, startedAt: now }],
    };
    const subagentSlot = {
      runs: [
        {
          id: "sa_1",
          title: "子任务甲",
          status: "running" as const,
          running: true,
          startedAt: now,
        },
      ],
      expanded: true,
      onOpen: vi.fn(),
      onCancel: vi.fn(),
      onToggleExpanded: vi.fn(),
    };
    render(
      <MessageList messages={[msg]} {...baseProps} subagentSlot={subagentSlot} />,
    );
    const bubble = document.querySelector(".chat-bubble-bot") as HTMLElement;
    expect(bubble).not.toBeNull();

    const live = screen.getByText("正在思考");
    const thinking = screen.getByText(/思考过程/);
    const tools = screen.getByText(/调用工具 0\/1/);
    const strip = screen.getByRole("button", { name: /子 Agent/ });
    const body = screen.getByText("最终正文在这里");
    for (const el of [live, thinking, tools, strip, body]) {
      expect(bubble.contains(el)).toBe(true);
    }
    const precedes = (a: Node, b: Node) =>
      (a.compareDocumentPosition(b) & Node.DOCUMENT_POSITION_FOLLOWING) !== 0;
    expect(precedes(live, thinking)).toBe(true);
    expect(precedes(thinking, tools)).toBe(true);
    expect(precedes(tools, strip)).toBe(true);
    expect(precedes(strip, body)).toBe(true);
  });
});

describe("程序运行结果卡内嵌", () => {
  it("工具调用带 app-result 卡片 → 气泡内渲染内嵌卡；无卡片的工具不渲染", () => {
    const msg: Msg = {
      role: "assistant",
      content: "已运行程序",
      tools: [
        {
          id: "t1",
          name: "apps_invoke",
          done: true,
          ok: true,
          result: "完成",
          card: {
            kind: "app-result",
            appId: "daily",
            name: "日报生成",
            icon: "📊",
            runId: 3,
            status: "ok",
            summary: "共 3 条",
            result: null,
            resultTruncated: false,
            durationMs: 900,
            truncated: false,
          },
        },
        { id: "t2", name: "apps_list", done: true, ok: true, result: "[]" },
      ],
    };
    render(<MessageList messages={[msg]} {...baseProps} />);
    expect(screen.getByLabelText("程序结果：日报生成")).not.toBeNull();
    expect(screen.getAllByRole("button", { name: /打开产物目录/ })).toHaveLength(1);
  });

  it("工具调用无卡片 → 不渲染内嵌卡", () => {
    const msg: Msg = {
      role: "assistant",
      content: "已查询",
      tools: [{ id: "t1", name: "apps_list", done: true, ok: true, result: "[]" }],
    };
    render(<MessageList messages={[msg]} {...baseProps} />);
    expect(screen.queryByLabelText(/程序结果：/)).toBeNull();
  });
});
