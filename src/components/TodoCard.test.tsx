import { describe, it, expect, vi } from "vitest";
import { useState } from "react";
import {
  act,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { invoke } from "@tauri-apps/api/core";
import { TodoCard, TodoCardView } from "./TodoCard";
import type { CardDrag } from "./TodoCard/types";
import type { Task } from "../types";

// —— Tauri mocks ——
// 任务卡虽然本身不直接调 invoke（除复制/删绑定文件外），但子组件 ActorAvatar 会调用
// profile API + listen；mock 掉避免 Profile 初始化抛错。
vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn(async () => null),
  convertFileSrc: vi.fn((p: string) => `tauri://localhost/${p}`),
}));
const invokeMock = vi.mocked(invoke);

vi.mock("@tauri-apps/api/event", () => ({
  emit: vi.fn(async () => {}),
  listen: vi.fn(async () => () => {}),
}));

vi.mock("@tauri-apps/plugin-dialog", () => ({
  open: vi.fn(async () => null),
  message: vi.fn(async () => {}),
}));
import { message as messageDialogMock } from "@tauri-apps/plugin-dialog";

vi.mock("@tauri-apps/plugin-opener", () => ({
  openPath: vi.fn(async () => {}),
}));

vi.mock("@tauri-apps/api/webviewWindow", () => ({
  WebviewWindow: { getByLabel: vi.fn(async () => null) },
}));

// profile 子模块：返回基本用户/机器人资料即可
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

const baseTask: Task = {
  id: "t1",
  title: "默认任务",
  column: "todo",
  order: 0,
};

const dueTask: Task = {
  ...baseTask,
  id: "t2",
  title: "有截止时间",
  due: "2026-08-18T15:30",
};

const completedTask: Task = {
  ...baseTask,
  id: "t3",
  title: "已完成",
  column: "done",
  completedAt: Date.now(),
};

describe("TodoCardView", () => {
  /* 子任务进度「· N/M」（ACC-K-07 判据）：完成数与总数都写在「+ 添加子任务」
   * 那一行上——此前没有任何用例断言它，进度显示回退（比如 done 恒为 0）没人拦。 */
  it("子任务进度：已完成数与总数都写在「+ 添加子任务」行上", () => {
    const withSubtasks: Task = {
      ...baseTask,
      subtasks: [
        { id: "s1", text: "第一步", done: true },
        { id: "s2", text: "第二步", done: false },
        { id: "s3", text: "第三步", done: true },
      ],
    };
    render(
      <TodoCardView task={withSubtasks} onUpdate={vi.fn()} onDelete={vi.fn()} />,
    );
    expect(screen.getByText(/\+ 添加子任务/)).toHaveTextContent("2/3");
  });

  it("子任务全未完成：进度是 0/N（不是空、也不是 N/N）", () => {
    const withSubtasks: Task = {
      ...baseTask,
      subtasks: [
        { id: "s1", text: "第一步", done: false },
        { id: "s2", text: "第二步", done: false },
      ],
    };
    render(
      <TodoCardView task={withSubtasks} onUpdate={vi.fn()} onDelete={vi.fn()} />,
    );
    expect(screen.getByText(/\+ 添加子任务/)).toHaveTextContent("0/2");
  });

  it("没有子任务时不显示进度（不出现「· 0/0」）", () => {
    render(
      <TodoCardView task={baseTask} onUpdate={vi.fn()} onDelete={vi.fn()} />,
    );
    expect(screen.getByText(/\+ 添加子任务/)).not.toHaveTextContent("0/0");
  });

  it("默认渲染：标题、DoneCircle、FoldToggle 都可见", () => {
    render(
      <TodoCardView task={baseTask} onUpdate={vi.fn()} onDelete={vi.fn()} />,
    );
    expect(screen.getByText("默认任务")).toBeInTheDocument();
    expect(screen.getByTitle("标记完成")).toBeInTheDocument();
    expect(screen.getByTitle("收起")).toBeInTheDocument();
  });

  it("点击标题进入编辑态：input 显示当前 title，按 Esc 取消恢复", async () => {
    const user = userEvent.setup();
    const onUpdate = vi.fn();
    render(
      <TodoCardView task={baseTask} onUpdate={onUpdate} onDelete={vi.fn()} />,
    );
    await user.click(screen.getByText("默认任务"));
    const input = screen.getByDisplayValue("默认任务");
    expect(input).toBeInTheDocument();
    // Esc 取消：保留旧 title，关闭编辑态
    await user.keyboard("{Escape}");
    expect(screen.getByText("默认任务")).toBeInTheDocument();
    expect(onUpdate).not.toHaveBeenCalled();
  });

  it("编辑态输入新标题按 Enter 提交，trim 后非空才回调 onUpdate", async () => {
    const user = userEvent.setup();
    const onUpdate = vi.fn();
    render(
      <TodoCardView task={baseTask} onUpdate={onUpdate} onDelete={vi.fn()} />,
    );
    await user.click(screen.getByText("默认任务"));
    const input = screen.getByDisplayValue("默认任务");
    await user.clear(input);
    await user.type(input, "  新标题  ");
    await user.keyboard("{Enter}");
    expect(onUpdate).toHaveBeenCalledWith("t1", { title: "新标题" });
  });

  it("点击 FoldToggle 触发折叠回调：传入 collapsed: true", async () => {
    const user = userEvent.setup();
    const onUpdate = vi.fn();
    render(
      <TodoCardView task={baseTask} onUpdate={onUpdate} onDelete={vi.fn()} />,
    );
    await user.click(screen.getByTitle("收起"));
    expect(onUpdate).toHaveBeenCalledWith("t1", { collapsed: true });
  });

  it("点击 DoneCircle 触发完成回调：未完成 → column=done + completedAt + 清 botAssigned", async () => {
    const user = userEvent.setup();
    const onUpdate = vi.fn();
    const taskWithBot: Task = { ...baseTask, botAssigned: true };
    render(
      <TodoCardView
        task={taskWithBot}
        onUpdate={onUpdate}
        onDelete={vi.fn()}
      />,
    );
    await user.click(screen.getByTitle("标记完成"));
    const call = onUpdate.mock.calls[0];
    expect(call[0]).toBe("t1");
    expect(call[1].column).toBe("done");
    expect(typeof call[1].completedAt).toBe("number");
    expect(call[1].botAssigned).toBeUndefined();
  });

  it("截止日期显示：formatDue 输出「截止 YYYY-MM-DD HH:mm」（2026-09-08 老板加年份）", () => {
    render(
      <TodoCardView task={dueTask} onUpdate={vi.fn()} onDelete={vi.fn()} />,
    );
    expect(screen.getByText(/截止 2026-08-18 15:30/)).toBeInTheDocument();
  });
});

describe("TodoCard (归档/回收站版)", () => {
  it("归档态：渲染「恢复」按钮，隐藏 DoneCircle 与删除按钮", () => {
    const onUpdate = vi.fn();
    const onDelete = vi.fn();
    render(
      <TodoCard
        task={baseTask}
        archived
        onUpdate={onUpdate}
        onDelete={onDelete}
      />,
    );
    expect(screen.getByText("恢复")).toBeInTheDocument();
    expect(screen.queryByTitle("标记完成")).not.toBeInTheDocument();
    // 标题行右侧的删除按钮（🗑️）在归档态不渲染
    expect(screen.queryByTitle("删除任务")).not.toBeInTheDocument();
  });

  it("回收站态：渲染「恢复」+「彻底删除」按钮", () => {
    const onUpdate = vi.fn();
    const onDelete = vi.fn();
    render(
      <TodoCard
        task={baseTask}
        trashed
        onUpdate={onUpdate}
        onDelete={onDelete}
      />,
    );
    expect(screen.getByText("恢复")).toBeInTheDocument();
    expect(screen.getByText(/彻底删除/)).toBeInTheDocument();
  });

  it("封存卡折叠键可用：归档/回收站态点 FoldToggle 照常回调 collapsed（视图状态闸已放行）", async () => {
    const user = userEvent.setup();
    for (const seal of [{ archived: true }, { trashed: true }]) {
      const onUpdate = vi.fn();
      const { unmount } = render(
        <TodoCard
          task={baseTask}
          onUpdate={onUpdate}
          onDelete={vi.fn()}
          {...seal}
        />,
      );
      await user.click(screen.getByTitle("收起"));
      expect(onUpdate).toHaveBeenCalledWith("t1", { collapsed: true });
      unmount();
    }
  });

  it("封存卡展开后绑定文件可打开/复制：点文件名走 open_file_path、点「复制」走 copy_file_with_title；× 移除与绑定按钮不渲染", async () => {
    const user = userEvent.setup();
    const sealedTask: Task = {
      ...baseTask,
      files: [
        { path: "/docs/a.pdf", isDir: false },
        { path: "/docs/项目资料", isDir: true },
      ],
    };
    for (const seal of [{ archived: true }, { trashed: true }]) {
      const { unmount } = render(
        <TodoCard
          task={sealedTask}
          onUpdate={vi.fn()}
          onDelete={vi.fn()}
          {...seal}
        />,
      );
      // 点文件名打开（精确名：卡根是 dnd-kit 的 role=button，子树名会含 a.pdf）
      await user.click(screen.getByRole("button", { name: "a.pdf" }));
      expect(invokeMock).toHaveBeenCalledWith("open_file_path", {
        path: "/docs/a.pdf",
      });
      // 点「复制」：文件 → copy_file_with_title（带卡标题）
      await user.click(screen.getAllByText("复制")[0]);
      expect(invokeMock).toHaveBeenCalledWith("copy_file_with_title", {
        path: "/docs/a.pdf",
        title: "默认任务",
      });
      // 只读面：无 × 移除、无绑定文件/文件夹按钮
      expect(screen.queryByTitle("移除该文件")).not.toBeInTheDocument();
      expect(screen.queryByText("绑定文件")).not.toBeInTheDocument();
      expect(screen.queryByText("绑定文件夹")).not.toBeInTheDocument();
      unmount();
    }
  });

  it("完成态：归档态显示完成时间（formatCompletedAt 在 due 区域下方，2026-09-08 老板）", () => {
    render(
      <TodoCard
        task={completedTask}
        archived
        onUpdate={vi.fn()}
        onDelete={vi.fn()}
      />,
    );
    expect(
      screen.getByText(/完成 \d{4}-\d{2}-\d{2} \d{2}:\d{2}/),
    ).toBeInTheDocument();
  });
});

// 让 dnd-kit useDraggable 在 jsdom 下不报错；TodoCard 直接调用 useDraggable 但不影响按钮交互
describe("TodoCard useDraggable 集成", () => {
  it("渲染 TodoCard 不会抛错（useDraggable 在 jsdom 中可工作）", () => {
    expect(() =>
      render(
        <TodoCard task={baseTask} onUpdate={vi.fn()} onDelete={vi.fn()} />,
      ),
    ).not.toThrow();
    // 验证整体结构存在
    expect(screen.getByText("默认任务")).toBeInTheDocument();
  });
});

// 兜底：测试用具，sanity check jsdom + @testing-library/jest-dom
describe("TodoCard 测试环境", () => {
  it("toBeInTheDocument matcher 可用", () => {
    const { container } = render(
      <TodoCardView task={baseTask} onUpdate={vi.fn()} onDelete={vi.fn()} />,
    );
    expect(within(container).getByText("默认任务")).toBeInTheDocument();
  });
});

// —— 多文件绑定：chip 列表 / 单独移除 / 超 5 折叠 / 上限 / 文件与文件夹不互斥 ——
describe("TodoCardView 多文件绑定", () => {
  const multiTask: Task = {
    ...baseTask,
    files: [
      { path: "/docs/a.pdf", isDir: false },
      { path: "/docs/b.docx", isDir: false },
      { path: "/docs/c.txt", isDir: false },
    ],
  };

  it("多 chip 列表渲染：每个文件一行（图标 + basename + 移除按钮）", () => {
    render(
      <TodoCardView task={multiTask} onUpdate={vi.fn()} onDelete={vi.fn()} />,
    );
    expect(screen.getByText("a.pdf")).toBeInTheDocument();
    expect(screen.getByText("b.docx")).toBeInTheDocument();
    expect(screen.getByText("c.txt")).toBeInTheDocument();
    expect(screen.getAllByTitle("移除该文件")).toHaveLength(3);
  });

  it("chip × 单独移除：files 去掉该条", async () => {
    const user = userEvent.setup();
    const onUpdate = vi.fn();
    render(
      <TodoCardView task={multiTask} onUpdate={onUpdate} onDelete={vi.fn()} />,
    );
    await user.click(screen.getAllByTitle("移除该文件")[0]);
    const call = onUpdate.mock.calls[0];
    expect(call[0]).toBe("t1");
    expect(call[1].files).toEqual([
      { path: "/docs/b.docx", isDir: false },
      { path: "/docs/c.txt", isDir: false },
    ]);
  });

  it("超过 5 个折叠为「还有 N 个」，点击展开/收起", async () => {
    const user = userEvent.setup();
    const seven: Task = {
      ...baseTask,
      files: Array.from({ length: 7 }, (_, i) => ({
        path: `/f/${i}.txt`,
        isDir: false,
      })),
    };
    render(<TodoCardView task={seven} onUpdate={vi.fn()} onDelete={vi.fn()} />);
    // 默认只显示前 5 个
    expect(screen.getByText("4.txt")).toBeInTheDocument();
    expect(screen.queryByText("5.txt")).not.toBeInTheDocument();
    expect(screen.getByText("还有 2 个")).toBeInTheDocument();
    await user.click(screen.getByText("还有 2 个"));
    expect(screen.getByText("6.txt")).toBeInTheDocument();
    expect(screen.getByText("收起")).toBeInTheDocument();
  });

  it("文件与文件夹不互斥：已绑文件夹时「＋」和「绑定文件夹」都常驻（点文件夹即替换）", () => {
    const dirTask: Task = {
      ...baseTask,
      files: [{ path: "/some/dir", isDir: true }],
    };
    render(
      <TodoCardView task={dirTask} onUpdate={vi.fn()} onDelete={vi.fn()} />,
    );
    expect(screen.getByText("dir")).toBeInTheDocument();
    expect(screen.getByTitle("继续绑定文件")).toBeInTheDocument();
    expect(screen.getByTitle("绑定文件夹")).toBeInTheDocument();
  });

  it("已绑文件时显示「绑定文件夹」，pickFolder 追加文件夹而不是替换文件", async () => {
    const user = userEvent.setup();
    const onUpdate = vi.fn();
    const oneFile: Task = {
      ...baseTask,
      files: [{ path: "/docs/a.pdf", isDir: false }],
    };
    invokeMock.mockResolvedValueOnce(["/some/dir"]);
    render(
      <TodoCardView task={oneFile} onUpdate={onUpdate} onDelete={vi.fn()} />,
    );
    await user.click(screen.getByTitle("绑定文件夹"));
    expect(invokeMock).toHaveBeenCalledWith("pick_files_dialog", {
      directory: true,
    });
    const call = onUpdate.mock.calls[0];
    // 文件夹追加在后，已绑文件保留
    expect(call[1].files).toEqual([
      { path: "/docs/a.pdf", isDir: false },
      { path: "/some/dir", isDir: true },
    ]);
  });

  it("已绑文件夹时再绑新文件夹：替换旧文件夹（占原位），文件条目保留", async () => {
    const user = userEvent.setup();
    const onUpdate = vi.fn();
    const withDir: Task = {
      ...baseTask,
      files: [
        { path: "/docs/a.pdf", isDir: false },
        { path: "/old/dir", isDir: true },
        { path: "/docs/b.pdf", isDir: false },
      ],
    };
    invokeMock.mockResolvedValueOnce(["/new/dir"]);
    render(<TodoCardView task={withDir} onUpdate={onUpdate} onDelete={vi.fn()} />);
    await user.click(screen.getByTitle("绑定文件夹"));
    expect(invokeMock).toHaveBeenCalledWith("pick_files_dialog", {
      directory: true,
    });
    const call = onUpdate.mock.calls[0];
    // 新文件夹占旧文件夹原位，文件条目不动
    expect(call[1].files).toEqual([
      { path: "/docs/a.pdf", isDir: false },
      { path: "/new/dir", isDir: true },
      { path: "/docs/b.pdf", isDir: false },
    ]);
  });

  it("pickFile 多选追加：merge 去重保序 + bind_files 取 isDir", async () => {
    const user = userEvent.setup();
    const onUpdate = vi.fn();
    const oneFile: Task = {
      ...baseTask,
      files: [{ path: "/docs/a.pdf", isDir: false }],
    };
    invokeMock.mockResolvedValueOnce(["/docs/a.pdf", "/docs/new.txt"]);
    invokeMock.mockResolvedValueOnce([
      { path: "/docs/a.pdf", isDir: false },
      { path: "/docs/new.txt", isDir: false },
    ] as never);
    render(
      <TodoCardView task={oneFile} onUpdate={onUpdate} onDelete={vi.fn()} />,
    );
    await user.click(screen.getByTitle("继续绑定文件"));
    expect(vi.mocked(invoke)).toHaveBeenCalledWith("bind_files", {
      paths: ["/docs/a.pdf", "/docs/new.txt"],
    });
    const call = onUpdate.mock.calls[0];
    // 重复的 a.pdf 不叠加，new.txt 追加在后
    expect(call[1].files).toEqual([
      { path: "/docs/a.pdf", isDir: false },
      { path: "/docs/new.txt", isDir: false },
    ]);
  });

  it("pickFile 超上限：截断到 10 并弹提示", async () => {
    const alertSpy = vi.spyOn(window, "alert").mockImplementation(() => {});
    const user = userEvent.setup();
    const onUpdate = vi.fn();
    const nine: Task = {
      ...baseTask,
      files: Array.from({ length: 9 }, (_, i) => ({
        path: `/f/${i}.txt`,
        isDir: false,
      })),
    };
    const added = [
      { path: "/f/9.txt", isDir: false },
      { path: "/f/10.txt", isDir: false },
    ];
    invokeMock.mockResolvedValueOnce(added.map((f) => f.path));
    invokeMock.mockResolvedValueOnce(added as never);
    render(<TodoCardView task={nine} onUpdate={onUpdate} onDelete={vi.fn()} />);
    // 9 个文件时仍有「＋」（< 10）
    await user.click(screen.getByTitle("继续绑定文件"));
    const call = onUpdate.mock.calls[0];
    expect(call[1].files).toHaveLength(10);
    expect(alertSpy).toHaveBeenCalled();
    alertSpy.mockRestore();
  });

  it("pickFile 对话框挂起期间 task.files 被并发改动：合并基线取最新，两批文件都不丢", async () => {
    const user = userEvent.setup();
    const onUpdate = vi.fn();
    // 挂起选取：点击「＋」后停在对话框，模拟用户选文件期间别处（另一窗口/机器人）动了绑定
    let releaseOpen!: (v: string[]) => void;
    invokeMock.mockImplementationOnce(
      (cmd: string) => {
        if (cmd !== "pick_files_dialog") {
          return Promise.reject(new Error(`unexpected invoke: ${cmd}`));
        }
        return new Promise<string[]>((resolve) => {
          releaseOpen = resolve;
        });
      },
    );
    invokeMock.mockResolvedValueOnce([
      { path: "/docs/new.txt", isDir: false },
    ] as never);
    const before: Task = {
      ...baseTask,
      files: [{ path: "/docs/a.pdf", isDir: false }],
    };
    const { rerender } = render(
      <TodoCardView task={before} onUpdate={onUpdate} onDelete={vi.fn()} />,
    );
    await user.click(screen.getByTitle("继续绑定文件"));
    // 对话框挂起期间：并发进来一个绑定（task.files 多了 concurrent.txt）
    rerender(
      <TodoCardView
        task={{
          ...before,
          files: [
            { path: "/docs/a.pdf", isDir: false },
            { path: "/docs/concurrent.txt", isDir: false },
          ],
        }}
        onUpdate={onUpdate}
        onDelete={vi.fn()}
      />,
    );
    // 放行对话框 → bind_files → 合并
    await act(async () => {
      releaseOpen(["/docs/new.txt"]);
    });
    const call = onUpdate.mock.calls[0];
    expect(call[0]).toBe("t1");
    // 点击时的快照（只有 a.pdf）不得当基线：并发批 concurrent.txt 必须保留
    expect(call[1].files).toEqual([
      { path: "/docs/a.pdf", isDir: false },
      { path: "/docs/concurrent.txt", isDir: false },
      { path: "/docs/new.txt", isDir: false },
    ]);
  });

  it("pickFolder 对话框挂起期间 task.files 被并发改动：isDir 复查与合并都取最新，两批文件都不丢", async () => {
    const user = userEvent.setup();
    const onUpdate = vi.fn();
    let releaseOpen!: (v: string[]) => void;
    invokeMock.mockImplementationOnce(() => {
      return new Promise<string[]>((resolve) => {
        releaseOpen = resolve;
      });
    });
    const before: Task = {
      ...baseTask,
      files: [{ path: "/docs/a.pdf", isDir: false }],
    };
    const { rerender } = render(
      <TodoCardView task={before} onUpdate={onUpdate} onDelete={vi.fn()} />,
    );
    await user.click(screen.getByTitle("绑定文件夹"));
    // 对话框挂起期间：并发绑进一个文件（文件夹与文件不互斥，不拦）
    rerender(
      <TodoCardView
        task={{
          ...before,
          files: [
            { path: "/docs/a.pdf", isDir: false },
            { path: "/docs/concurrent.txt", isDir: false },
          ],
        }}
        onUpdate={onUpdate}
        onDelete={vi.fn()}
      />,
    );
    await act(async () => {
      releaseOpen(["/some/dir"]);
    });
    const call = onUpdate.mock.calls[0];
    // 陈旧基线（只有 a.pdf）会丢掉 concurrent.txt；文件夹追加在后
    expect(call[1].files).toEqual([
      { path: "/docs/a.pdf", isDir: false },
      { path: "/docs/concurrent.txt", isDir: false },
      { path: "/some/dir", isDir: true },
    ]);
  });

  it("chip 内「复制」字样：逐文件调 copy_file_with_title（2026-08-26 起替代 📋 按钮）", async () => {
    const { invoke } = await import("@tauri-apps/api/core");
    const user = userEvent.setup();
    render(
      <TodoCardView task={multiTask} onUpdate={vi.fn()} onDelete={vi.fn()} />,
    );
    const copies = screen.getAllByTitle("复制文件+标题");
    expect(copies).toHaveLength(3);
    await user.click(copies[1]);
    expect(vi.mocked(invoke)).toHaveBeenCalledWith("copy_file_with_title", {
      path: "/docs/b.docx",
      title: "默认任务",
    });
  });

  it("点绑定文件名直接打开对应文件（2026-08-26 起不再有 📂 多选列表；走 Rust open_file_path，绕 opener scope 限 $HOME 导致的 Windows 静默失败）", async () => {
    const { invoke } = await import("@tauri-apps/api/core");
    const user = userEvent.setup();
    render(
      <TodoCardView task={multiTask} onUpdate={vi.fn()} onDelete={vi.fn()} />,
    );
    await user.click(screen.getByText("b.docx"));
    expect(vi.mocked(invoke)).toHaveBeenCalledWith("open_file_path", {
      path: "/docs/b.docx",
    });
  });
});

// —— 归属头像规则：定时设置后一直机器人头像；执行中机器人头像；执行完恢复用户头像 ——
describe("TodoCardView 归属头像", () => {
  it("无定时未交机器人 → 用户头像（profile mock 无图时显示姓名首字）", () => {
    render(
      <TodoCardView task={baseTask} onUpdate={vi.fn()} onDelete={vi.fn()} />,
    );
    expect(screen.queryByAltText("Bot")).not.toBeInTheDocument();
    expect(screen.getByTitle("Test")).toBeInTheDocument();
  });

  it("botAssigned=true（机器人干活中）→ 机器人头像", () => {
    render(
      <TodoCardView
        task={{ ...baseTask, botAssigned: true }}
        onUpdate={vi.fn()}
        onDelete={vi.fn()}
      />,
    );
    expect(screen.getByAltText("Bot")).toBeInTheDocument();
    expect(screen.queryByTitle("Test")).not.toBeInTheDocument();
  });

  it("机器人干完活（botAssigned 清除）→ 恢复用户头像", () => {
    // botAssigned: undefined 模拟执行结束后的落库状态（后端 set_bot_assigned(false)）
    render(
      <TodoCardView
        task={{ ...baseTask, botAssigned: undefined }}
        onUpdate={vi.fn()}
        onDelete={vi.fn()}
      />,
    );
    expect(screen.queryByAltText("Bot")).not.toBeInTheDocument();
    expect(screen.getByTitle("Test")).toBeInTheDocument();
  });
});

// —— 子任务：点击文本内联编辑 + 全文显示不截断 ——
describe("TodoCardView 子任务", () => {
  const subTask: Task = {
    ...baseTask,
    subtasks: [
      { id: "s1", text: "第一步子任务", done: false },
      { id: "s2", text: "第二步子任务", done: true },
    ],
  };

  it("子任务文本完整显示：不带 truncate 单行截断", () => {
    render(
      <TodoCardView task={subTask} onUpdate={vi.fn()} onDelete={vi.fn()} />,
    );
    const el = screen.getByText("第一步子任务");
    expect(el.className).not.toContain("truncate");
    expect(el.className).toContain("whitespace-pre-wrap");
  });

  it("点击子任务文本进入编辑，Enter 提交更新该条", async () => {
    const user = userEvent.setup();
    const onUpdate = vi.fn();
    render(
      <TodoCardView task={subTask} onUpdate={onUpdate} onDelete={vi.fn()} />,
    );
    await user.click(screen.getByText("第一步子任务"));
    const input = screen.getByDisplayValue("第一步子任务");
    await user.clear(input);
    await user.type(input, "改后的子任务{Enter}");
    const call = onUpdate.mock.calls[0];
    expect(call[0]).toBe("t1");
    expect(call[1].subtasks).toEqual([
      { id: "s1", text: "改后的子任务", done: false },
      { id: "s2", text: "第二步子任务", done: true },
    ]);
  });

  it("子任务编辑：Escape 取消不写库；空提交保留原文", async () => {
    const user = userEvent.setup();
    const onUpdate = vi.fn();
    render(
      <TodoCardView task={subTask} onUpdate={onUpdate} onDelete={vi.fn()} />,
    );
    // Escape 取消
    await user.click(screen.getByText("第一步子任务"));
    await user.keyboard("改成别的{Escape}");
    expect(onUpdate).not.toHaveBeenCalled();
    // 空提交保留原文
    await user.click(screen.getByText("第一步子任务"));
    const input = screen.getByDisplayValue("第一步子任务");
    await user.clear(input);
    await user.keyboard("{Enter}");
    expect(onUpdate).not.toHaveBeenCalled();
  });

  it("归档态子任务只读：点击不进入编辑", async () => {
    const user = userEvent.setup();
    render(
      <TodoCard
        task={subTask}
        archived
        onUpdate={vi.fn()}
        onDelete={vi.fn()}
      />,
    );
    await user.click(screen.getByText("第一步子任务"));
    expect(screen.queryByDisplayValue("第一步子任务")).not.toBeInTheDocument();
  });
  it("永久删除带绑定文件时逐个删文件并传本卡 id（后端据此判归属、拒删他人引用的文件）", async () => {
    const user = userEvent.setup();
    invokeMock.mockClear();
    const onDelete = vi.fn();
    render(
      <TodoCard
        task={{
          ...baseTask,
          files: [{ path: "/tmp/a.pdf", isDir: false }],
        }}
        trashed
        onUpdate={vi.fn()}
        onDelete={onDelete}
      />,
    );
    await user.click(screen.getByText("彻底删除"));
    await user.click(screen.getByText("全部删除").closest("button")!);
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("delete_bound_file", {
        path: "/tmp/a.pdf",
        taskId: "t1",
      }),
    );
    expect(onDelete).toHaveBeenCalledWith("t1");
  });

  it("彻底删除：某个文件被拒（他人引用）不中断整批，卡片保留且报出每个失败项", async () => {
    const user = userEvent.setup();
    invokeMock.mockReset();
    invokeMock.mockImplementation(async (cmd: string, args?: unknown) => {
      const p = (args as { path?: string } | undefined)?.path ?? "";
      if (cmd === "delete_bound_file" && p.includes("b.pdf")) {
        throw new Error("该文件仍被 任务「另一张卡」引用");
      }
      return null;
    });
    const onDelete = vi.fn();
    const messageMock = vi.mocked(messageDialogMock);
    messageMock.mockClear();
    render(
      <TodoCard
        task={{
          ...baseTask,
          files: [
            { path: "/tmp/a.pdf", isDir: false },
            { path: "/tmp/b.pdf", isDir: false },
          ],
        }}
        trashed
        onUpdate={vi.fn()}
        onDelete={onDelete}
      />,
    );
    await user.click(screen.getByText("彻底删除"));
    await user.click(screen.getByText("全部删除").closest("button")!);
    await waitFor(() => expect(messageMock).toHaveBeenCalledTimes(1));
    const notice = messageMock.mock.calls[0][0] as string;
    // 两个文件都尝试过（不因第一个失败就跳过第二个）
    const deleteCalls = invokeMock.mock.calls.filter(
      (c) => c[0] === "delete_bound_file",
    );
    expect(deleteCalls).toHaveLength(2);
    expect(notice).toContain("已移入回收站 1/2");
    expect(notice).toContain("b.pdf");
    // 拒绝提示指名持有者（不静默跳过、不只报「失败」）
    expect(notice).toContain("另一张卡");
    expect(notice).toContain("引用");
    // 卡不删：还有文件没处理完
    expect(onDelete).not.toHaveBeenCalled();
  });

  it("彻底删除带绑定文件：弹三选项弹窗（全部删除 / 保留文件删除 / 取消）", async () => {
    const user = userEvent.setup();
    render(
      <TodoCard
        task={{
          ...baseTask,
          files: [{ path: "/tmp/a.pdf", isDir: false }],
        }}
        trashed
        onUpdate={vi.fn()}
        onDelete={vi.fn()}
      />,
    );
    await user.click(screen.getByText("彻底删除"));
    expect(screen.getByText("彻底删除任务卡")).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: /全部删除/ }),
    ).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: /保留文件删除/ }),
    ).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "取消" })).toBeInTheDocument();
  });

  it("彻底删除选「保留文件删除」：只删任务卡，不调 delete_bound_file", async () => {
    const user = userEvent.setup();
    invokeMock.mockClear();
    const onDelete = vi.fn();
    render(
      <TodoCard
        task={{
          ...baseTask,
          files: [{ path: "/tmp/a.pdf", isDir: false }],
        }}
        trashed
        onUpdate={vi.fn()}
        onDelete={onDelete}
      />,
    );
    await user.click(screen.getByText("彻底删除"));
    await user.click(
      await screen.findByRole("button", { name: /保留文件删除/ }),
    );
    expect(onDelete).toHaveBeenCalledWith("t1");
    expect(onDelete).toHaveBeenCalledTimes(1);
    expect(
      invokeMock.mock.calls.filter((c) => c[0] === "delete_bound_file"),
    ).toHaveLength(0);
    expect(screen.queryByText("彻底删除任务卡")).not.toBeInTheDocument();
  });

  it("彻底删除选「取消」：关闭弹窗，不删卡也不删文件", async () => {
    const user = userEvent.setup();
    invokeMock.mockClear();
    const onDelete = vi.fn();
    render(
      <TodoCard
        task={{
          ...baseTask,
          files: [{ path: "/tmp/a.pdf", isDir: false }],
        }}
        trashed
        onUpdate={vi.fn()}
        onDelete={onDelete}
      />,
    );
    await user.click(screen.getByText("彻底删除"));
    await screen.findByText("彻底删除任务卡");
    await user.click(screen.getByRole("button", { name: "取消" }));
    expect(screen.queryByText("彻底删除任务卡")).not.toBeInTheDocument();
    expect(onDelete).not.toHaveBeenCalled();
    expect(
      invokeMock.mock.calls.filter((c) => c[0] === "delete_bound_file"),
    ).toHaveLength(0);
  });
});

function StatefulTodoCard({
  initial,
  archived = false,
  trashed = false,
  drag,
}: {
  initial: Task;
  archived?: boolean;
  trashed?: boolean;
  drag?: CardDrag;
}) {
  const [task, setTask] = useState(initial);
  return (
    <TodoCardView
      task={task}
      onUpdate={(_, patch) => setTask((t) => ({ ...t, ...patch }))}
      onDelete={vi.fn()}
      archived={archived}
      trashed={trashed}
      drag={drag}
    />
  );
}

describe("TodoCardView 折叠往返 / 封存只读 / 归属头像切换", () => {
  it("折叠往返：收起后子任务清单隐藏，再展开内容原样还在", async () => {
    const user = userEvent.setup();
    const t: Task = {
      ...baseTask,
      subtasks: [
        { id: "s1", text: "折叠子任务甲", done: false },
        { id: "s2", text: "折叠子任务乙", done: true },
      ],
    };
    render(<StatefulTodoCard initial={t} />);
    expect(screen.getByText("折叠子任务甲")).toBeInTheDocument();
    const fold = screen.getByRole("button", { name: "收起" });
    expect(fold).toHaveAttribute("aria-expanded", "true");
    await user.click(fold);
    expect(screen.queryByText("折叠子任务甲")).not.toBeInTheDocument();
    expect(screen.queryByText("折叠子任务乙")).not.toBeInTheDocument();
    const expand = screen.getByRole("button", { name: "展开" });
    expect(expand).toHaveAttribute("aria-expanded", "false");
    await user.click(expand);
    expect(screen.getByText("折叠子任务甲")).toBeInTheDocument();
    expect(screen.getByText("折叠子任务乙")).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: "收起" }),
    ).toHaveAttribute("aria-expanded", "true");
  });

  it("归档/回收站卡只读：点标题不弹编辑也不写库，不渲染拖拽手柄（普通卡对照有手柄）", async () => {
    const user = userEvent.setup();
    const onUpdate = vi.fn();
    const drag: CardDrag = {
      attributes: {} as CardDrag["attributes"],
      listeners: { onPointerDown: vi.fn() },
      setNodeRef: vi.fn(),
      isDragging: false,
    };
    for (const flags of [{ archived: true }, { trashed: true }]) {
      const { unmount } = render(
        <TodoCardView
          task={baseTask}
          onUpdate={onUpdate}
          onDelete={vi.fn()}
          drag={drag}
          {...flags}
        />,
      );
      await user.click(screen.getByText(baseTask.title));
      expect(
        screen.queryByDisplayValue(baseTask.title),
      ).not.toBeInTheDocument();
      expect(onUpdate).not.toHaveBeenCalled();
      expect(screen.queryByTitle("拖拽移动")).not.toBeInTheDocument();
      unmount();
    }
    render(
      <TodoCardView
        task={baseTask}
        onUpdate={vi.fn()}
        onDelete={vi.fn()}
        drag={drag}
      />,
    );
    expect(screen.getByTitle("拖拽移动")).toBeInTheDocument();
  });

  it("归属头像切换：botAssigned 在场是机器人头像，点完成后清 botAssigned 回到用户头像（两种图形可区分）", async () => {
    const user = userEvent.setup();
    render(<StatefulTodoCard initial={{ ...baseTask, botAssigned: true }} />);
    expect(screen.getByAltText("Bot")).toBeInTheDocument();
    expect(screen.queryByTitle("Test")).not.toBeInTheDocument();
    await user.click(screen.getByTitle("标记完成"));
    await waitFor(() => {
      expect(screen.queryByAltText("Bot")).not.toBeInTheDocument();
    });
    expect(screen.getByTitle("Test")).toBeInTheDocument();
  });
});

describe("TodoCardView 截止时间输入（L1）", () => {
  it("纯日期形态回填 23:59：编辑框显示当天 23:59 截止", async () => {
    const user = userEvent.setup();
    render(
      <TodoCardView
        task={{ ...baseTask, due: "2026-11-20" }}
        onUpdate={vi.fn()}
        onDelete={vi.fn()}
      />,
    );
    await user.click(screen.getByText("截止 2026-11-20"));
    const input = screen.getByDisplayValue(
      "2026-11-20T23:59",
    ) as HTMLInputElement;
    expect(input.type).toBe("datetime-local");
  });

  it("归档/回收站卡显示只读子任务进度「子任务 · 1/2」且无添加按钮", () => {
    const t: Task = {
      ...baseTask,
      subtasks: [
        { id: "s1", text: "一步", done: true },
        { id: "s2", text: "二步", done: false },
      ],
    };
    render(
      <TodoCardView task={t} archived onUpdate={vi.fn()} onDelete={vi.fn()} />,
    );
    expect(screen.getByText("子任务 · 1/2")).toBeInTheDocument();
    expect(screen.queryByText(/添加子任务/)).not.toBeInTheDocument();
  });

  it("半截/越界输入（validity.badInput）不写库，已有截止保持", () => {
    const onUpdate = vi.fn();
    render(
      <TodoCardView
        task={dueTask}
        onUpdate={onUpdate}
        onDelete={vi.fn()}
      />,
    );
    fireEvent.click(screen.getByText("截止 2026-08-18 15:30"));
    const input = screen.getByDisplayValue(
      "2026-08-18T15:30",
    ) as HTMLInputElement;
    Object.defineProperty(input, "validity", {
      configurable: true,
      get: () => ({ badInput: true, valid: false }),
    });
    fireEvent.change(input, { target: { value: "2026-10" } });
    expect(onUpdate).not.toHaveBeenCalled();
  });
});
