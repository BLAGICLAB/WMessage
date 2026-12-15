import { describe, it, expect, vi, beforeEach } from "vitest";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { SessionUiView } from "./SessionUiView";
import type { SessionUiNode } from "../../lib/apps";

const invokeMock = vi.fn();
vi.mock("@tauri-apps/api/core", () => ({
  invoke: (...args: unknown[]) => invokeMock(...args),
}));

beforeEach(() => {
  invokeMock.mockReset();
  invokeMock.mockResolvedValue(null);
});

const ALL_NODES: SessionUiNode[] = [
  { type: "text", text: "纯文本 <script>alert(1)</script>" },
  {
    type: "card",
    title: "分组",
    children: [
      { type: "text", text: "卡片正文" },
      { type: "input", id: "name", label: "姓名", kind: "text", value: "张三" },
    ],
  },
  {
    type: "input",
    id: "count",
    label: "数量",
    kind: "number",
    value: 2,
    placeholder: "填数字",
  },
  {
    type: "input",
    id: "choice",
    label: "选项",
    kind: "select",
    options: ["A", "B"],
    value: "B",
  },
  { type: "button", id: "go", label: "提交", action: "submit", primary: true },
  {
    type: "table",
    columns: [
      { key: "k", label: "名称" },
      { key: "v", label: "数量" },
    ],
    rows: [
      { k: "甲", v: 1 },
      { k: "乙", v: 2 },
    ],
  },
  { type: "list", items: ["第一项", "第二项"] },
  { type: "progress", value: 0.5, label: "进度" },
  { type: "file", path: "report.txt", label: "查看报告" },
];

describe("SessionUiView", () => {
  it("8 种白名单节点都能渲染；文本不解析 HTML", () => {
    render(
      <SessionUiView
        appId="quiz"
        runId={7}
        nodes={ALL_NODES}
        ended={false}
        onAction={vi.fn(async () => {})}
      />,
    );
    // text / card
    expect(
      screen.getByText("纯文本 <script>alert(1)</script>"),
    ).toBeInTheDocument();
    expect(screen.getByText("分组")).toBeInTheDocument();
    expect(screen.getByText("卡片正文")).toBeInTheDocument();
    expect(document.querySelector("script")).toBeNull();
    // input / select
    expect(screen.getByLabelText("姓名")).toHaveValue("张三");
    const count = screen.getByLabelText("数量");
    expect(count).toHaveValue(2);
    expect(screen.getByLabelText("选项")).toHaveValue("B");
    // button
    expect(screen.getByRole("button", { name: "提交" })).toBeEnabled();
    // table
    expect(screen.getByText("名称")).toBeInTheDocument();
    expect(screen.getByText("甲")).toBeInTheDocument();
    expect(screen.getByText("2")).toBeInTheDocument();
    // list
    expect(screen.getByText("第一项")).toBeInTheDocument();
    expect(screen.getByText("第二项")).toBeInTheDocument();
    // progress
    const bar = screen.getByRole("progressbar");
    expect(bar).toHaveAttribute("aria-valuenow", "50");
    expect(screen.getByText("进度")).toBeInTheDocument();
    // file
    expect(screen.getByRole("button", { name: "查看报告" })).toBeInTheDocument();
  });

  it("未知节点类型降级为文本提示，不影响其余节点", () => {
    render(
      <SessionUiView
        appId="quiz"
        runId={7}
        nodes={
          [
            { type: "sparkles", text: "新玩法" },
            { type: "text", text: "正常文本" },
            { foo: "missing type" },
            "not-an-object",
          ] as unknown as SessionUiNode[]
        }
        ended={false}
        onAction={vi.fn(async () => {})}
      />,
    );
    expect(
      screen.getByText("[不支持的节点类型：sparkles]"),
    ).toBeInTheDocument();
    expect(screen.getByText("正常文本")).toBeInTheDocument();
    expect(screen.getAllByText(/不支持的节点类型/)).toHaveLength(3);
  });

  it("按钮点击回传 payload=所有输入当前值（number 转数字），action 优先用 action 字段", async () => {
    const user = userEvent.setup();
    const onAction = vi.fn(async () => {});
    render(
      <SessionUiView
        appId="quiz"
        runId={7}
        nodes={[
          { type: "input", id: "name", label: "姓名", kind: "text", value: "旧" },
          { type: "input", id: "count", label: "数量", kind: "number", value: "1" },
          {
            type: "input",
            id: "choice",
            label: "选项",
            kind: "select",
            options: ["A", "B"],
            value: "A",
          },
          { type: "button", id: "go", label: "提交", action: "  submit  " },
        ]}
        ended={false}
        onAction={onAction}
      />,
    );
    const name = screen.getByLabelText("姓名");
    await user.clear(name);
    await user.type(name, "李四");
    fireEvent.change(screen.getByLabelText("数量"), { target: { value: "3" } });
    await user.selectOptions(screen.getByLabelText("选项"), "B");
    onAction.mockClear();
    await user.click(screen.getByRole("button", { name: "提交" }));
    expect(onAction).toHaveBeenCalledWith("submit", {
      name: "李四",
      count: 3,
      choice: "B",
    });
  });

  it("input 动作缺省用 id：回车/选择变更触发，action 字段可覆盖", async () => {
    const user = userEvent.setup();
    const onAction = vi.fn(async () => {});
    render(
      <SessionUiView
        appId="quiz"
        runId={7}
        nodes={[
          { type: "input", id: "answer", label: "答案", kind: "text", value: "B" },
          {
            type: "input",
            id: "q",
            action: "pick",
            label: "选择",
            kind: "select",
            options: ["X", "Y"],
            value: "X",
          },
        ]}
        ended={false}
        onAction={onAction}
      />,
    );
    // 文本回车：动作名 = id
    const answer = screen.getByLabelText("答案");
    await user.clear(answer);
    await user.type(answer, "C{Enter}");
    expect(onAction).toHaveBeenCalledWith("answer", { answer: "C", q: "X" });
    onAction.mockClear();
    // select change：动作名 = action 字段，payload 带刚选的新值
    await user.selectOptions(screen.getByLabelText("选择"), "Y");
    expect(onAction).toHaveBeenCalledWith("pick", { answer: "C", q: "Y" });
  });

  it("动作发送失败时在界面内提示错误（role=alert）", async () => {
    const user = userEvent.setup();
    const onAction = vi.fn(async () => {
      throw new Error("动作未在当前界面声明");
    });
    render(
      <SessionUiView
        appId="quiz"
        runId={7}
        nodes={[
          { type: "button", id: "go", label: "提交" },
        ]}
        ended={false}
        onAction={onAction}
      />,
    );
    await user.click(screen.getByRole("button", { name: "提交" }));
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "动作未在当前界面声明",
    );
  });

  it("file 节点点击调 apps_session_open_file；失败时界面内提示", async () => {
    const user = userEvent.setup();
    invokeMock.mockImplementation((cmd: string) => {
      if (cmd === "apps_session_open_file") {
        return Promise.reject(new Error("文件路径越界（不在本次产物目录内）"));
      }
      return Promise.resolve(null);
    });
    render(
      <SessionUiView
        appId="quiz"
        runId={7}
        nodes={[{ type: "file", path: "report.txt", label: "查看报告" }]}
        ended={false}
        onAction={vi.fn(async () => {})}
      />,
    );
    await user.click(screen.getByRole("button", { name: "查看报告" }));
    expect(invokeMock).toHaveBeenCalledWith("apps_session_open_file", {
      appId: "quiz",
      runId: 7,
      path: "report.txt",
    });
    await waitFor(() =>
      expect(screen.getByRole("alert")).toHaveTextContent("文件路径越界"),
    );
  });

  it("会话结束后输入与动作按钮全部禁用，file 仍可打开", async () => {
    const user = userEvent.setup();
    const onAction = vi.fn(async () => {});
    render(
      <SessionUiView
        appId="quiz"
        runId={7}
        nodes={[
          { type: "input", id: "name", label: "姓名", kind: "text", value: "张三" },
          {
            type: "input",
            id: "choice",
            label: "选项",
            kind: "select",
            options: ["A"],
            value: "A",
          },
          { type: "button", id: "go", label: "提交" },
          { type: "file", path: "report.txt", label: "查看报告" },
        ]}
        ended={true}
        onAction={onAction}
      />,
    );
    expect(screen.getByLabelText("姓名")).toBeDisabled();
    expect(screen.getByLabelText("选项")).toBeDisabled();
    const submit = screen.getByRole("button", { name: "提交" });
    expect(submit).toBeDisabled();
    await user.click(submit);
    expect(onAction).not.toHaveBeenCalled();
    expect(screen.getByRole("button", { name: "查看报告" })).toBeEnabled();
  });
});
