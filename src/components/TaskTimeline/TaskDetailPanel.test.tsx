import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { useState } from "react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { emit } from "@tauri-apps/api/event";
import { invoke } from "@tauri-apps/api/core";
import { TaskDetailPanel } from "./TaskDetailPanel";
import type { Task } from "../../types";

vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn().mockResolvedValue(undefined),
}));
vi.mock("@tauri-apps/api/event", () => ({
  emit: vi.fn().mockResolvedValue(undefined),
}));
vi.mock("@tauri-apps/api/webviewWindow", () => ({
  WebviewWindow: { getByLabel: vi.fn().mockResolvedValue(null) },
}));

const base: Task = {
  id: "p1",
  title: "排期任务",
  column: "todo",
  planStart: "2026-10-07T10:00",
  planEnd: "2026-10-07T11:00",
  subtasks: [
    { id: "s1", text: "子任务甲", done: false },
    { id: "s2", text: "子任务乙", done: true },
  ],
};

const setup = (
  over: Partial<Task> = {},
  extra: {
    onCreateSubtaskCard?: (subId: string, title: string) => void;
    onOpenTask?: (id: string) => void;
    onDeleteSubtask?: (subId: string) => void;
  } = {},
) => {
  const onUpdate = vi.fn();
  const onSetColumn = vi.fn();
  const onDelete = vi.fn();
  const onClose = vi.fn();
  const onDiscard = vi.fn();
  render(
    <TaskDetailPanel
      task={{ ...base, ...over }}
      onUpdate={onUpdate}
      onSetColumn={onSetColumn}
      onDelete={onDelete}
      onClose={onClose}
      onDiscard={onDiscard}
      onCreateSubtaskCard={extra.onCreateSubtaskCard}
      onOpenTask={extra.onOpenTask}
      onDeleteSubtask={extra.onDeleteSubtask}
    />,
  );
  return { onUpdate, onSetColumn, onDelete, onClose, onDiscard };
};

describe("TaskDetailPanel", () => {
  it("渲染字段：标题/计划开始/备注/标签/子任务/截止时间", () => {
    setup({ note: "备注内容", tags: ["设计"], due: "2026-10-09T18:00" });
    expect(screen.getByDisplayValue("排期任务")).toBeInTheDocument();
    expect(screen.getByDisplayValue("2026-10-07T10:00")).toBeInTheDocument();
    expect(screen.getByDisplayValue("备注内容")).toBeInTheDocument();
    expect(screen.getByDisplayValue("设计")).toBeInTheDocument();
    expect(screen.getByText("子任务甲")).toBeInTheDocument();
    expect(screen.getByDisplayValue("2026-10-09T18:00")).toBeInTheDocument();
    // 时长与结束角标
    expect(screen.getByText("60 分钟")).toBeInTheDocument();
    expect(screen.getByText("至 三 11:00")).toBeInTheDocument();
  });

  it("标题 blur 提交 patch；Esc 还原不提交", async () => {
    const user = userEvent.setup();
    const { onUpdate } = setup();
    const input = screen.getByLabelText("任务标题");
    await user.clear(input);
    await user.type(input, "新标题");
    await user.tab();
    expect(onUpdate).toHaveBeenCalledWith({ title: "新标题" });
    // Esc 还原
    await user.clear(input);
    await user.type(input, "草稿");
    fireEvent.keyDown(input, { key: "Escape" });
    expect(onUpdate).not.toHaveBeenCalledWith({ title: "草稿" });
  });

  it("时长快捷 30：以现起点重算 planEnd（窗口分钟）", async () => {
    const user = userEvent.setup();
    const { onUpdate } = setup();
    await user.click(screen.getByRole("button", { name: "30" }));
    expect(onUpdate).toHaveBeenCalledWith({
      planStart: "2026-10-07T10:00",
      planEnd: "2026-10-07T10:30",
    });
  });

  it("步进器 +30：跨 18:00 折入次日物理时间", async () => {
    const user = userEvent.setup();
    const { onUpdate } = setup({
      planStart: "2026-10-07T17:30",
      planEnd: "2026-10-07T18:00",
    });
    await user.click(screen.getByRole("button", { name: "时长加 30 分钟" }));
    expect(onUpdate).toHaveBeenCalledWith({
      planStart: "2026-10-07T17:30",
      planEnd: "2026-10-08T08:30",
    });
  });

  it("清除计划：双 null patch", async () => {
    const user = userEvent.setup();
    const { onUpdate } = setup();
    await user.click(screen.getByRole("button", { name: "清除计划" }));
    expect(onUpdate).toHaveBeenCalledWith({ planStart: null, planEnd: null });
  });

  it("改开始时间：保持时长重算结束", () => {
    const { onUpdate } = setup();
    fireEvent.change(screen.getByLabelText("计划开始"), {
      target: { value: "2026-10-08T14:00" },
    });
    expect(onUpdate).toHaveBeenCalledWith({
      planStart: "2026-10-08T14:00",
      planEnd: "2026-10-08T15:00",
    });
  });

  it("标记完成/恢复待办走 onSetColumn；删除走 onDelete", async () => {
    const user = userEvent.setup();
    const h = setup();
    await user.click(screen.getByRole("button", { name: "✓ 标记完成" }));
    expect(h.onSetColumn).toHaveBeenCalledWith("done");
    h.onSetColumn.mockClear();
    cleanup();
    render(
      <TaskDetailPanel
        task={{ ...base, column: "done", completedAt: 1 }}
        onUpdate={h.onUpdate}
        onSetColumn={h.onSetColumn}
        onDelete={h.onDelete}
        onClose={h.onClose}
        onDiscard={vi.fn()}
      />,
    );
    await user.click(screen.getByRole("button", { name: "✓ 恢复待办" }));
    expect(h.onSetColumn).toHaveBeenCalledWith("todo");
    await user.click(screen.getByTitle("删除任务"));
    expect(h.onDelete).toHaveBeenCalled();
  });

  it("子任务区标题行显示进度 · 已完成/总数，勾选一条后递增", async () => {
    const user = userEvent.setup();
    function Wrapper() {
      const [task, setTask] = useState<Task>(base);
      return (
        <TaskDetailPanel
          task={task}
          onUpdate={(patch) => setTask((prev) => ({ ...prev, ...patch }))}
          onSetColumn={vi.fn()}
          onDelete={vi.fn()}
          onClose={vi.fn()}
          onDiscard={vi.fn()}
        />
      );
    }
    render(<Wrapper />);
    expect(screen.getByText("子任务 · 1/2")).toBeInTheDocument();
    await user.click(screen.getByText("子任务甲"));
    expect(screen.getByText("子任务 · 2/2")).toBeInTheDocument();
  });

  it("子任务勾选切换 + 回车添加", async () => {
    const user = userEvent.setup();
    const { onUpdate } = setup();
    await user.click(screen.getByText("子任务甲"));
    expect(onUpdate).toHaveBeenCalledWith({
      subtasks: [
        { id: "s1", text: "子任务甲", done: true },
        { id: "s2", text: "子任务乙", done: true },
      ],
    });
    const add = screen.getByLabelText("添加子任务");
    await user.type(add, "新子任务{Enter}");
    expect(onUpdate).toHaveBeenCalledWith({
      subtasks: [
        { id: "s1", text: "子任务甲", done: false },
        { id: "s2", text: "子任务乙", done: true },
        expect.objectContaining({ text: "新子任务", done: false }),
      ],
    });
  });

  it("Esc 关面板（window 级）", () => {
    const { onClose } = setup();
    fireEvent.keyDown(window, { key: "Escape" });
    expect(onClose).toHaveBeenCalled();
  });

  it("子任务行一键生成任务卡：悬停 ＋ 点击回传 (subId, text)；行不消失", async () => {
    const user = userEvent.setup();
    const onCreateSubtaskCard = vi.fn();
    setup(
      { subtasks: [{ id: "s1", text: "子任务甲", done: false }] },
      { onCreateSubtaskCard },
    );
    await user.click(screen.getByTitle("生成为任务卡"));
    expect(onCreateSubtaskCard).toHaveBeenCalledTimes(1);
    expect(onCreateSubtaskCard).toHaveBeenCalledWith("s1", "子任务甲");
    expect(screen.getByText("子任务甲")).toBeInTheDocument();
  });

  it("已生成的子任务行：＋ 换成 ↗，点击跳转到生成卡", async () => {
    const user = userEvent.setup();
    const onCreateSubtaskCard = vi.fn();
    const onOpenTask = vi.fn();
    setup(
      { subtasks: [{ id: "s1", text: "已生成行", done: false, taskId: "child-1" }] },
      { onCreateSubtaskCard, onOpenTask },
    );
    expect(screen.queryByTitle("生成为任务卡")).not.toBeInTheDocument();
    await user.click(screen.getByTitle("打开生成的任务卡"));
    expect(onOpenTask).toHaveBeenCalledWith("child-1");
    expect(onCreateSubtaskCard).not.toHaveBeenCalled();
  });

  it("未接生成回调时行尾无动作按钮", () => {
    setup();
    expect(screen.queryByTitle("生成为任务卡")).not.toBeInTheDocument();
    expect(screen.queryByTitle("打开生成的任务卡")).not.toBeInTheDocument();
  });

  it("子任务行 ×：未生成行删除该行；已生成行也有 ×（解关联语义在 App 侧）", async () => {
    const user = userEvent.setup();
    const onDeleteSubtask = vi.fn();
    setup(
      {
        subtasks: [
          { id: "s1", text: "普通行", done: false },
          { id: "s2", text: "已生成行", done: false, taskId: "child-1" },
        ],
      },
      { onDeleteSubtask },
    );
    // × 在 ＋ / ↗ 右侧（DOM 序），且已生成行同样有 ×（aria-label 带行文本）
    await user.click(screen.getByLabelText('删除子任务「普通行」'));
    expect(onDeleteSubtask).toHaveBeenCalledWith("s1");
    await user.click(screen.getByLabelText('删除子任务「已生成行」'));
    expect(onDeleteSubtask).toHaveBeenLastCalledWith("s2");
    // 未接删除回调时不显示 ×（与 ＋ 同门控）
    cleanup();
    setup();
    expect(screen.queryByTitle("删除子任务")).not.toBeInTheDocument();
  });

  it("autoFocusTitle：新建路径聚焦标题并全选", () => {
    render(
      <TaskDetailPanel
        task={{ ...base, title: "新任务" }}
        autoFocusTitle
        onUpdate={vi.fn()}
        onSetColumn={vi.fn()}
        onDelete={vi.fn()}
        onClose={vi.fn()}
        onDiscard={vi.fn()}
      />,
    );
    const input = screen.getByLabelText("任务标题") as HTMLInputElement;
    expect(document.activeElement).toBe(input);
    expect(input.selectionStart).toBe(0);
    expect(input.selectionEnd).toBe("新任务".length);
  });

  it("文件绑定：chip 显示、移除发 filesPatch([])、无文件时显示绑定按钮", async () => {
    const user = userEvent.setup();
    const { onUpdate } = setup({
      files: [{ path: "/Users/me/桌面/报告.docx", isDir: false }],
    });
    expect(screen.getByText(/报告\.docx/)).toBeInTheDocument();
    await user.click(screen.getByLabelText("移除 报告.docx"));
    expect(onUpdate).toHaveBeenCalledWith({
      files: [],
    });
    // 清空后出现绑定入口
    cleanup();
    render(
      <TaskDetailPanel
        task={base}
        onUpdate={onUpdate}
        onSetColumn={vi.fn()}
        onDelete={vi.fn()}
        onClose={vi.fn()}
        onDiscard={vi.fn()}
      />,
    );
    expect(screen.getByText("绑定文件")).toBeInTheDocument();
    expect(screen.getByText("绑定文件夹")).toBeInTheDocument();
  });

  // 复现：详情面板此前用渲染期快照 taskFiles(task) 当合并基线，而卡片侧早已
  // 改成「对话框返回后的现值」——面板开着时另一路径绑的文件会被整列覆盖掉。
  it("绑定对话框挂起期间 task.files 被并发改动：合并基线取最新，两批文件都不丢", async () => {
    const user = userEvent.setup();
    const onUpdate = vi.fn();
    let releaseOpen!: (v: string[]) => void;
    vi.mocked(invoke).mockImplementation(async (cmd: string) => {
      if (cmd === "pick_files_dialog")
        return new Promise<string[]>((resolve) => {
          releaseOpen = resolve;
        });
      if (cmd === "bind_files") return [{ path: "/docs/new.txt", isDir: false }];
      return undefined;
    });
    const before: Task = {
      ...base,
      files: [{ path: "/docs/a.pdf", isDir: false }],
    };
    const { rerender } = render(
      <TaskDetailPanel
        task={before}
        onUpdate={onUpdate}
        onSetColumn={vi.fn()}
        onDelete={vi.fn()}
        onClose={vi.fn()}
        onDiscard={vi.fn()}
      />,
    );
    await user.click(screen.getByTitle("继续绑定文件"));
    // 对话框挂起期间：并发进来一个绑定（task.files 多了 concurrent.txt）
    rerender(
      <TaskDetailPanel
        task={{
          ...before,
          files: [
            { path: "/docs/a.pdf", isDir: false },
            { path: "/docs/concurrent.txt", isDir: false },
          ],
        }}
        onUpdate={onUpdate}
        onSetColumn={vi.fn()}
        onDelete={vi.fn()}
        onClose={vi.fn()}
        onDiscard={vi.fn()}
      />,
    );
    await act(async () => {
      releaseOpen(["/docs/new.txt"]);
    });
    // 陈旧基线（只有 a.pdf）会丢掉 concurrent.txt
    expect(onUpdate).toHaveBeenCalledWith({
      files: [
        { path: "/docs/a.pdf", isDir: false },
        { path: "/docs/concurrent.txt", isDir: false },
        { path: "/docs/new.txt", isDir: false },
      ],
    });
  });

  it("交给机器人：发 execute-task 事件（id + 标题）", async () => {
    const user = userEvent.setup();
    setup();
    await user.click(screen.getByRole("button", { name: "交给机器人" }));
    expect(emit).toHaveBeenCalledWith("execute-task", {
      id: base.id,
      title: base.title,
    });
  });

  it("状态行：完成卡显示完成时间；机器人执行中显示对应文案", () => {
    const h = setup({ column: "done", completedAt: 1760000000000 });
    cleanup();
    render(
      <TaskDetailPanel
        task={{ ...base, column: "done", completedAt: 1760000000000 }}
        onUpdate={h.onUpdate}
        onSetColumn={h.onSetColumn}
        onDelete={h.onDelete}
        onClose={h.onClose}
        onDiscard={vi.fn()}
      />,
    );
    expect(screen.getByText(/完成 \d{4}-\d{2}-\d{2} \d{2}:\d{2}/)).toBeInTheDocument();
    cleanup();
    render(
      <TaskDetailPanel
        task={{ ...base, botAssigned: true }}
        onUpdate={h.onUpdate}
        onSetColumn={h.onSetColumn}
        onDelete={h.onDelete}
        onClose={h.onClose}
        onDiscard={vi.fn()}
      />,
    );
    expect(screen.getByText("机器人执行中…")).toBeInTheDocument();
  });

  it("标题自适应高度：textarea 承载全值不截断（长标题换行展示）", () => {
    const long = "这是一个特别特别特别长的任务标题用来验证换行展示而不被截断的用例";
    setup({ title: long });
    const el = screen.getByLabelText("任务标题") as HTMLTextAreaElement;
    expect(el.tagName).toBe("TEXTAREA");
    expect(el.value).toBe(long);
  });

  it("复制反馈：成功换「✓ 已复制」1.6s 还原；失败换「复制失败」", async () => {
    const path = "/Users/me/桌面/报告.docx";
    vi.mocked(invoke).mockResolvedValueOnce(undefined);
    setup({ files: [{ path, isDir: false }] });
    fireEvent.click(screen.getByTitle("复制到剪贴板"));
    expect(await screen.findByText("✓ 已复制")).toBeInTheDocument();
    // ~1.6s 后还原为「复制」
    await vi.waitFor(
      () => expect(screen.getByTitle("复制到剪贴板")).toBeInTheDocument(),
      { timeout: 3000 },
    );
    // 失败态
    vi.mocked(invoke).mockRejectedValueOnce(new Error("denied"));
    fireEvent.click(screen.getByTitle("复制到剪贴板"));
    expect(await screen.findByText("复制失败")).toBeInTheDocument();
  });
});

// 关闭拨杆：开 = 保存关闭，关 = 不保存关闭；每次打开都是「开」，不记上次状态
describe("TaskDetailPanel 关闭拨杆", () => {
  it("拨杆与关闭键缩小并上移到标题上方一行：标题行独占宽度", () => {
    setup();
    const title = screen.getByLabelText("任务标题");
    const toggle = screen.getByRole("switch");
    const closeBtn = screen.getByText("保存关闭");
    // 控件行排在标题之前（DOM 序），且不在标题那一行的容器里
    expect(
      title.compareDocumentPosition(closeBtn) &
        Node.DOCUMENT_POSITION_PRECEDING,
    ).toBeTruthy();
    expect(title.parentElement).not.toContain(closeBtn);
    expect(title.parentElement).not.toContain(toggle);
    // 缩小版拨杆（xs 档）
    expect(toggle.className).toContain("w-7 h-4");
  });

  it("默认拨杆是开的：关闭键读「保存关闭」", () => {
    setup();
    expect(screen.getByRole("switch")).toHaveAttribute("aria-checked", "true");
    expect(screen.getByText("保存关闭")).toBeInTheDocument();
  });

  it("拨杆关掉：关闭键改读「不保存关闭」", () => {
    setup();
    fireEvent.click(screen.getByRole("switch"));
    expect(screen.getByRole("switch")).toHaveAttribute("aria-checked", "false");
    expect(screen.getByText("不保存关闭")).toBeInTheDocument();
    expect(screen.queryByText("保存关闭")).not.toBeInTheDocument();
  });

  it("保存关闭：关闭动作自己提交草稿（不等失焦触发）", () => {
    const { onUpdate, onClose, onDiscard } = setup();
    // 用 fireEvent.change：只改值不聚焦 → 不会先走一遍 blur 提交
    fireEvent.change(screen.getByLabelText("任务标题"), {
      target: { value: "草稿标题" },
    });
    fireEvent.change(screen.getByLabelText("标签"), {
      target: { value: "设计" },
    });
    fireEvent.click(screen.getByText("保存关闭"));
    expect(onUpdate).toHaveBeenCalledWith({ title: "草稿标题" });
    expect(onUpdate).toHaveBeenCalledWith({ tags: ["设计"] });
    expect(onClose).toHaveBeenCalledTimes(1);
    expect(onDiscard).not.toHaveBeenCalled();
  });

  it("不保存关闭：草稿不提交，回调 onDiscard 让宿主回滚", () => {
    const { onUpdate, onClose, onDiscard } = setup();
    fireEvent.change(screen.getByLabelText("任务标题"), {
      target: { value: "草稿标题" },
    });
    fireEvent.click(screen.getByRole("switch"));
    fireEvent.click(screen.getByText("不保存关闭"));
    expect(onDiscard).toHaveBeenCalledTimes(1);
    expect(onClose).toHaveBeenCalledTimes(1);
    expect(onUpdate).not.toHaveBeenCalled();
  });

  it("Esc 与关闭键同一条路（拨杆开 = 保存关闭）", () => {
    const { onUpdate, onClose, onDiscard } = setup();
    fireEvent.change(screen.getByLabelText("任务标题"), {
      target: { value: "草稿标题" },
    });
    fireEvent.keyDown(window, { key: "Escape" });
    expect(onUpdate).toHaveBeenCalledWith({ title: "草稿标题" });
    expect(onClose).toHaveBeenCalledTimes(1);
    expect(onDiscard).not.toHaveBeenCalled();
  });

  it("Esc 拨杆关：不保存关闭（走 onDiscard）", () => {
    const { onClose, onDiscard } = setup();
    fireEvent.click(screen.getByRole("switch"));
    fireEvent.keyDown(window, { key: "Escape" });
    expect(onDiscard).toHaveBeenCalledTimes(1);
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it("拨杆不持久化：换一张卡（换 id）回到「保存关闭」", () => {
    const { rerender } = render(
      <TaskDetailPanel
        task={base}
        onUpdate={vi.fn()}
        onSetColumn={vi.fn()}
        onDelete={vi.fn()}
        onClose={vi.fn()}
        onDiscard={vi.fn()}
      />,
    );
    fireEvent.click(screen.getByRole("switch"));
    expect(screen.getByText("不保存关闭")).toBeInTheDocument();
    rerender(
      <TaskDetailPanel
        task={{ ...base, id: "p2", title: "另一张卡" }}
        onUpdate={vi.fn()}
        onSetColumn={vi.fn()}
        onDelete={vi.fn()}
        onClose={vi.fn()}
        onDiscard={vi.fn()}
      />,
    );
    expect(screen.getByRole("switch")).toHaveAttribute("aria-checked", "true");
    expect(screen.getByText("保存关闭")).toBeInTheDocument();
  });

  // 截止时间必须与任务卡的截止输入同一守卫：不合规的值不写库——
  // due_notify 解析失败是「视为无截止」，任务会无声地过期。
  it("截止时间：不合规的值不写库，合法值才写", () => {
    const { onUpdate } = setup({ due: "2026-10-09T18:00" });
    const input = screen.getByLabelText("截止时间") as HTMLInputElement;

    // 带秒的 datetime-local 值：HTML 合法、但不是本仓约定的定长格式
    fireEvent.change(input, { target: { value: "2026-10-09T18:00:30" } });
    expect(onUpdate).not.toHaveBeenCalled();

    fireEvent.change(input, { target: { value: "2026-10-09T20:30" } });
    expect(onUpdate).toHaveBeenCalledWith({ due: "2026-10-09T20:30" });
  });

  it("截止时间：清空写 undefined", () => {
    const { onUpdate } = setup({ due: "2026-10-09T18:00" });
    const input = screen.getByLabelText("截止时间") as HTMLInputElement;
    fireEvent.change(input, { target: { value: "" } });
    expect(onUpdate).toHaveBeenCalledWith({ due: undefined });
  });

  it("截止时间纯日期形态：面板回填显示当天 23:59", () => {
    setup({ due: "2026-11-20" });
    const input = screen.getByLabelText("截止时间") as HTMLInputElement;
    expect(input.value).toBe("2026-11-20T23:59");
  });

  it("截止时间：半截/越界输入（validity.badInput）不写库也不静默清空", () => {
    const { onUpdate } = setup({ due: "2026-10-09T18:00" });
    const input = screen.getByLabelText("截止时间") as HTMLInputElement;
    Object.defineProperty(input, "validity", {
      configurable: true,
      get: () => ({ badInput: true, valid: false }),
    });
    for (const raw of ["2026-10", "2026-02-31", "25:00"]) {
      fireEvent.change(input, { target: { value: raw } });
    }
    expect(onUpdate).not.toHaveBeenCalled();
    expect(input.value).toBe("2026-10-09T18:00");
  });
});
