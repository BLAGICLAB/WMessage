import { describe, it, expect, vi } from "vitest";
import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { TrashPage } from "./TrashPage";
import type { Task } from "../types";

// —— Tauri mocks（同 TodoCard.test：TodoCard → ActorAvatar 会走 profile/invoke）——
vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn(async () => null),
  convertFileSrc: vi.fn((p: string) => `tauri://localhost/${p}`),
}));

vi.mock("@tauri-apps/api/event", () => ({
  emit: vi.fn(async () => {}),
  listen: vi.fn(async () => () => {}),
}));

vi.mock("@tauri-apps/plugin-dialog", () => ({
  open: vi.fn(async () => null),
}));

vi.mock("@tauri-apps/plugin-opener", () => ({
  openPath: vi.fn(async () => {}),
}));

vi.mock("@tauri-apps/api/webviewWindow", () => ({
  WebviewWindow: { getByLabel: vi.fn(async () => null) },
}));

vi.mock("../profile", () => ({
  getProfileCache: vi.fn(() => ({
    user: { name: "Test", avatarId: null },
    bot: { name: "Bot", avatarId: null },
  })),
  loadProfile: vi.fn(async () => ({
    user: { name: "Test", avatarId: null },
    bot: { name: "Bot", avatarId: null },
  })),
  subscribeProfile: vi.fn(() => () => {}),
}));

// 回收站列表按 updatedAt 倒序（新删的在前）——
// 修复前不排序，展示顺序依赖任务数组原始 order，删除时间与位置对不上
describe("TrashPage 按 updatedAt 倒序", () => {
  it("3 个回收站任务按 updatedAt 倒序渲染", () => {
    const tasks: Task[] = [
      {
        id: "a",
        title: "最老删除",
        column: "todo",
        deletedAt: 1,
        updatedAt: 100,
        order: 0,
      },
      {
        id: "b",
        title: "最新删除",
        column: "todo",
        deletedAt: 3,
        updatedAt: 300,
        order: 1,
      },
      {
        id: "c",
        title: "中间删除",
        column: "todo",
        deletedAt: 2,
        updatedAt: 200,
        order: 2,
      },
    ];
    const { container } = render(
      <TrashPage tasks={tasks} onUpdate={vi.fn()} onDelete={vi.fn()} />,
    );
    const titles = [...container.querySelectorAll("h3")].map(
      (h) => h.textContent,
    );
    expect(titles).toEqual(["最新删除", "中间删除", "最老删除"]);
  });

  it("updatedAt 缺失按 0 处理（排最后），不崩溃", () => {
    const tasks: Task[] = [
      { id: "a", title: "无时间戳", column: "todo", deletedAt: 1, order: 0 },
      {
        id: "b",
        title: "有时间戳",
        column: "todo",
        deletedAt: 2,
        updatedAt: 50,
        order: 1,
      },
    ];
    const { container } = render(
      <TrashPage tasks={tasks} onUpdate={vi.fn()} onDelete={vi.fn()} />,
    );
    const titles = [...container.querySelectorAll("h3")].map(
      (h) => h.textContent,
    );
    expect(titles).toEqual(["有时间戳", "无时间戳"]);
  });
});

// 回收站卡默认展开：按钮初始显示「全部折叠」，全折叠后翻转成「全部展开」
describe("TrashPage 全部折叠/展开", () => {
  const trashedTasks = (over: Partial<Task>[] = []): Task[] => [
    { id: "a", title: "卡一", column: "todo", deletedAt: 2, order: 0 },
    { id: "b", title: "卡二", column: "todo", deletedAt: 1, order: 1, ...over[0] },
  ];

  it("默认展开 → 按钮显示「全部折叠」，点击给每张卡发 collapsed:true", async () => {
    const user = userEvent.setup();
    const onUpdate = vi.fn();
    render(<TrashPage tasks={trashedTasks()} onUpdate={onUpdate} onDelete={vi.fn()} />);
    await user.click(screen.getByRole("button", { name: "全部折叠" }));
    expect(onUpdate).toHaveBeenCalledTimes(2);
    expect(onUpdate).toHaveBeenCalledWith("a", { collapsed: true });
    expect(onUpdate).toHaveBeenCalledWith("b", { collapsed: true });
  });

  it("全折叠 → 按钮显示「全部展开」，点击给每张卡发 collapsed:false", async () => {
    const user = userEvent.setup();
    const onUpdate = vi.fn();
    const folded = trashedTasks([{ collapsed: true }]).map((t) => ({
      ...t,
      collapsed: true,
    }));
    render(<TrashPage tasks={folded} onUpdate={onUpdate} onDelete={vi.fn()} />);
    await user.click(screen.getByRole("button", { name: "全部展开" }));
    expect(onUpdate).toHaveBeenCalledTimes(2);
    expect(onUpdate).toHaveBeenCalledWith("a", { collapsed: false });
    expect(onUpdate).toHaveBeenCalledWith("b", { collapsed: false });
  });

  it("混合态时点「全部折叠」只给展开的卡发补丁", async () => {
    const user = userEvent.setup();
    const onUpdate = vi.fn();
    const mixed = trashedTasks([{ collapsed: true }]);
    render(<TrashPage tasks={mixed} onUpdate={onUpdate} onDelete={vi.fn()} />);
    await user.click(screen.getByRole("button", { name: "全部折叠" }));
    expect(onUpdate).toHaveBeenCalledTimes(1);
    expect(onUpdate).toHaveBeenCalledWith("a", { collapsed: true });
  });

  it("回收站为空：不渲染按钮", () => {
    render(
      <TrashPage
        tasks={[{ id: "x", title: "未删除", column: "todo" }]}
        onUpdate={vi.fn()}
        onDelete={vi.fn()}
      />,
    );
    expect(screen.queryByRole("button", { name: /全部/ })).not.toBeInTheDocument();
  });
});
