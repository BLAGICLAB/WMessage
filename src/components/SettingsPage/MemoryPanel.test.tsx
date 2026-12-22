// MemoryPanel 测试：列表渲染 / 统计与降级横幅 / 搜索防抖 /
// 编辑保存 / 删除确认 / 取消删除。

import { describe, it, expect, vi, beforeEach } from "vitest";
import {
  render,
  screen,
  act,
  cleanup,
  fireEvent,
  waitFor,
  within,
} from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import {
  MemoryPanel,
  type MemItemView,
  type MemStats,
  type MemPendingView,
} from "./MemoryPanel";

const mocks = vi.hoisted(() => ({
  invokeMock: vi.fn(),
  saveMock: vi.fn(),
  openMock: vi.fn(),
  askMock: vi.fn(),
}));

vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.invokeMock }));
vi.mock("@tauri-apps/plugin-dialog", () => ({
  save: mocks.saveMock,
  open: mocks.openMock,
  ask: mocks.askMock,
}));

beforeEach(() => {
  mocks.invokeMock.mockClear();
  mocks.invokeMock.mockImplementation(async () => null);
  // mockReset（而非 mockClear）：清掉上个用例 mockResolvedValue 残留的实现
  mocks.saveMock.mockReset();
  mocks.openMock.mockReset();
  mocks.askMock.mockReset();
  mocks.saveMock.mockImplementation(async () => null);
  mocks.openMock.mockImplementation(async () => null);
  mocks.askMock.mockResolvedValue(true);
});
async function flush() {
  await act(async () => {});
}

function sampleItem(over: Partial<MemItemView> = {}): MemItemView {
  return {
    id: "m1",
    kind: "preference",
    content: "喜欢简洁的回复风格",
    tags: ["style"],
    importance: 4,
    source: "user_stated",
    createdAt: 1_760_000_000_000,
    updatedAt: 1_760_000_000_000,
    accessCount: 2,
    lastAccessedAt: null,
    hasEmbedding: true,
    ...over,
  };
}

function sampleStats(over: Partial<MemStats> = {}): MemStats {
  return {
    total: 3,
    byKind: [
      ["preference", 2],
      ["lesson", 1],
    ],
    bySource: [["user_stated", 3]],
    withEmbedding: 1,
    capacity: 500,
    embedOk: true,
    embedError: null,
    ...over,
  };
}

/** 默认数据源：列表两条 + 统计 */
function stubData(
  items: MemItemView[] = [sampleItem()],
  stats: MemStats = sampleStats(),
) {
  mocks.invokeMock.mockImplementation(
    async (cmd: string, args?: Record<string, unknown>) => {
      if (cmd === "mem_list") return items;
      if (cmd === "mem_stats") return stats;
      if (cmd === "mem_update" || cmd === "mem_delete") return null;
      void args;
      return null;
    },
  );
}

describe("MemoryPanel", () => {
  it("空列表：显示空态引导", async () => {
    stubData(
      [],
      sampleStats({ total: 0, withEmbedding: 0, byKind: [], bySource: [] }),
    );
    render(<MemoryPanel />);
    expect(await screen.findByText(/还没有匹配的记忆/)).toBeInTheDocument();
  });

  it("列表渲染：内容截断 title / 类型与来源徽标 / 重要度 / 时间与访问次数", async () => {
    stubData([
      sampleItem(),
      sampleItem({
        id: "m2",
        kind: "lesson",
        content: "执行任务前先检查文件是否存在",
        source: "model_inferred",
        importance: 3,
        hasEmbedding: false,
        accessCount: 0,
      }),
    ]);
    render(<MemoryPanel />);
    expect(await screen.findByText("喜欢简洁的回复风格")).toBeInTheDocument();
    expect(
      screen.getByText("执行任务前先检查文件是否存在"),
    ).toBeInTheDocument();
    // 类型徽标 + 来源徽标 + 重要度
    expect(screen.getAllByText("偏好").length).toBeGreaterThan(0);
    expect(screen.getAllByText("教训").length).toBeGreaterThan(0);
    expect(screen.getByText("推断")).toBeInTheDocument();
    expect(screen.getByTitle("重要度 4/5").textContent).toContain("4");
    // 无向量条目徽标半透明 + title 标注（「教训」与筛选 chip 重名，走 title 定位）
    const lessonBadge = screen.getByTitle("无向量（关键词模式检索）");
    expect(lessonBadge.className).toContain("opacity-50");
    // 被想起次数行内直显；0 次不显示
    expect(screen.getByText("想起 2")).toBeInTheDocument();
    expect(screen.queryByText("想起 0")).toBeNull();
  });

  it("统计行与嵌入降级横幅：embedOk=false 显示原因；正常态不显示", async () => {
    stubData(
      [sampleItem()],
      sampleStats({ embedOk: false, embedError: "模型目录缺失" }),
    );
    render(<MemoryPanel />);
    expect(
      await screen.findByText(/3\/500 条 · 向量覆盖 1\/3/),
    ).toBeInTheDocument();
    expect(
      screen.getByText(/语义嵌入不可用，已降级为关键词检索：模型目录缺失/),
    ).toBeInTheDocument();
  });

  it("搜索防抖：停顿 300ms 后才带 query 打 mem_list", async () => {
    const user = userEvent.setup();
    stubData();
    render(<MemoryPanel />);
    await screen.findByText("喜欢简洁的回复风格");
    const listCallsBefore = mocks.invokeMock.mock.calls.filter(
      (c) => c[0] === "mem_list" && c[1]?.query,
    ).length;
    await user.type(screen.getByLabelText("搜索记忆"), "风格");
    // 防抖窗口内不触发
    await act(async () => {
      await new Promise((r) => setTimeout(r, 100));
    });
    expect(
      mocks.invokeMock.mock.calls.filter(
        (c) => c[0] === "mem_list" && c[1]?.query,
      ).length,
    ).toBe(listCallsBefore);
    // 停顿超过 300ms → 带 query 重查
    await act(async () => {
      await new Promise((r) => setTimeout(r, 400));
    });
    const last = mocks.invokeMock.mock.calls
      .filter((c) => c[0] === "mem_list")
      .pop();
    expect(last?.[1]?.query).toBe("风格");
  });

  it("编辑保存：铅笔进编辑态 → 改内容/重要度/类型 → mem_update 参数断言 + 刷新", async () => {
    const user = userEvent.setup();
    stubData();
    render(<MemoryPanel />);
    await screen.findByText("喜欢简洁的回复风格");
    await user.click(screen.getByRole("button", { name: "编辑记忆" }));
    const content = screen.getByLabelText("编辑记忆内容");
    // textarea 受控编辑
    await user.clear(content);
    await user.type(content, "喜欢极简的回复风格");
    await user.selectOptions(screen.getByLabelText("记忆重要度"), "5");
    await user.selectOptions(screen.getByLabelText("记忆类型"), "preference");
    await user.click(screen.getByRole("button", { name: "保存" }));
    await flush();
    const call = mocks.invokeMock.mock.calls.find((c) => c[0] === "mem_update");
    expect(call?.[1]).toMatchObject({
      id: "m1",
      content: "喜欢极简的回复风格",
      importance: 5,
      kind: "preference",
    });
    // 保存后退出编辑态
    expect(screen.queryByLabelText("编辑记忆内容")).toBeNull();
  });

  it("删除：确认后调 mem_delete", async () => {
    const user = userEvent.setup();
    const confirmMock = mocks.askMock;
    stubData([
      sampleItem(),
      sampleItem({ id: "m2", content: "另一条教训" }),
    ]);
    render(<MemoryPanel />);
    await screen.findByText("喜欢简洁的回复风格");
    const delBtns = screen.getAllByRole("button", { name: "删除记忆" });
    await user.click(delBtns[0]);
    expect(confirmMock.mock.calls[0]?.[0]).toContain("喜欢简洁的回复风格");
    await flush();
    expect(
      mocks.invokeMock.mock.calls.some(
        (c) => c[0] === "mem_delete" && c[1]?.id === "m1",
      ),
    ).toBe(true);
  });

  it("取消删除：confirm 返回 false 不调 mem_delete", async () => {
    const user = userEvent.setup();
    mocks.askMock.mockResolvedValueOnce(false);
    stubData();
    render(<MemoryPanel />);
    await screen.findByText("喜欢简洁的回复风格");
    await user.click(screen.getByRole("button", { name: "删除记忆" }));
    await flush();
    expect(mocks.invokeMock.mock.calls.some((c) => c[0] === "mem_delete")).toBe(
      false,
    );
  });

  it("导出：save 对话框取路径 → mem_export 带路径调用 → 显示条数", async () => {
    const user = userEvent.setup();
    stubData();
    mocks.saveMock.mockResolvedValue("/tmp/wmessage-memories.json");
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "mem_list") return [sampleItem()];
      if (cmd === "mem_stats") return sampleStats();
      if (cmd === "mem_export") return { count: 3 };
      return null;
    });
    render(<MemoryPanel />);
    await screen.findByText("喜欢简洁的回复风格");
    await user.click(screen.getByRole("button", { name: "导出记忆" }));
    expect(await screen.findByText("已导出 3 条记忆")).toBeInTheDocument();
    const call = mocks.invokeMock.mock.calls.find((c) => c[0] === "mem_export");
    expect(call?.[1]).toEqual({ path: "/tmp/wmessage-memories.json" });
  });

  it("导出：save 取消（null）不调 mem_export", async () => {
    const user = userEvent.setup();
    stubData();
    render(<MemoryPanel />);
    await screen.findByText("喜欢简洁的回复风格");
    await user.click(screen.getByRole("button", { name: "导出记忆" }));
    await flush();
    expect(mocks.invokeMock.mock.calls.some((c) => c[0] === "mem_export")).toBe(
      false,
    );
  });

  it("导入：open 取路径 → mem_import → 显示报告并刷新列表", async () => {
    const user = userEvent.setup();
    stubData();
    mocks.openMock.mockResolvedValue("/tmp/import.json");
    let importCalled = false;
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "mem_list") return [sampleItem()];
      if (cmd === "mem_stats") return sampleStats();
      if (cmd === "mem_import") {
        importCalled = true;
        return { inserted: 2, merged: 1, skipped: 0 };
      }
      return null;
    });
    render(<MemoryPanel />);
    await screen.findByText("喜欢简洁的回复风格");
    await user.click(screen.getByRole("button", { name: "导入记忆" }));
    expect(
      await screen.findByText("导入完成：新增 2 条、合并 1 条、跳过 0 条"),
    ).toBeInTheDocument();
    expect(importCalled).toBe(true);
  });

  it("导入失败：显示错误提示不误报成功", async () => {
    const user = userEvent.setup();
    stubData();
    mocks.openMock.mockResolvedValue("/tmp/bad.json");
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "mem_list") return [sampleItem()];
      if (cmd === "mem_stats") return sampleStats();
      if (cmd === "mem_import") throw "导入文件解析失败：坏 JSON";
      return null;
    });
    render(<MemoryPanel />);
    await screen.findByText("喜欢简洁的回复风格");
    await user.click(screen.getByRole("button", { name: "导入记忆" }));
    expect(
      await screen.findByText(/导入失败：导入文件解析失败/),
    ).toBeInTheDocument();
  });

  //  待确认队列（confirm 档自动抽取）

  function samplePending(over: Partial<MemPendingView> = {}): MemPendingView {
    return {
      id: 1,
      content: "用户在做后端开发，偏好 Rust",
      kind: "profile",
      importance: 3,
      sessionId: "s1",
      createdAt: 1_760_000_000_000,
      ...over,
    };
  }

  it("待确认队列：非空渲染条目与操作按钮；空队列不显示区块", async () => {
    stubData();
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "mem_list") return [sampleItem()];
      if (cmd === "mem_stats") return sampleStats();
      if (cmd === "mem_pending_list")
        return [
          samplePending(),
          samplePending({ id: 2, content: "每周三固定复盘", kind: "fact" }),
        ];
      return null;
    });
    render(<MemoryPanel />);
    expect(await screen.findByText(/待确认记忆（2）/)).toBeInTheDocument();
    expect(screen.getByText("用户在做后端开发，偏好 Rust")).toBeInTheDocument();
    // 空队列：mem_pending_list 返回空 → 区块不渲染
    cleanup();
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "mem_list") return [sampleItem()];
      if (cmd === "mem_stats") return sampleStats();
      if (cmd === "mem_pending_list") return [];
      return null;
    });
    render(<MemoryPanel />);
    await screen.findByText("喜欢简洁的回复风格");
    expect(screen.queryByText(/待确认记忆/)).toBeNull();
  });

  it("单条收下：mem_pending_approve 带 [id] 调用 + 显示入库提示 + 刷新列表", async () => {
    const user = userEvent.setup();
    stubData();
    mocks.invokeMock.mockImplementation(
      async (cmd: string, args?: Record<string, unknown>) => {
        if (cmd === "mem_list") return [sampleItem()];
        if (cmd === "mem_stats") return sampleStats();
        if (cmd === "mem_pending_list")
          return args?.ids ? [] : [samplePending()];
        if (cmd === "mem_pending_approve")
          return { inserted: 1, merged: 0, skipped: 0 };
        return null;
      },
    );
    render(<MemoryPanel />);
    await screen.findByText(/待确认记忆（1）/);
    await user.click(
      screen.getByRole("button", { name: /收下：用户在做后端开发/ }),
    );
    expect(await screen.findByText("已收下 1 条记忆入库")).toBeInTheDocument();
    const call = mocks.invokeMock.mock.calls.find(
      (c) => c[0] === "mem_pending_approve",
    );
    expect(call?.[1]).toEqual({ ids: [1] });
  });

  it("全部忽略：mem_pending_reject 带全部 id 调用", async () => {
    const user = userEvent.setup();
    stubData();
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "mem_list") return [sampleItem()];
      if (cmd === "mem_stats") return sampleStats();
      if (cmd === "mem_pending_list")
        return [
          samplePending(),
          samplePending({ id: 2, content: "每周三固定复盘", kind: "fact" }),
        ];
      return null;
    });
    render(<MemoryPanel />);
    await screen.findByText(/待确认记忆（2）/);
    await user.click(screen.getByRole("button", { name: "全部忽略" }));
    await flush();
    const call = mocks.invokeMock.mock.calls.find(
      (c) => c[0] === "mem_pending_reject",
    );
    expect(call?.[1]).toEqual({ ids: [1, 2] });
  });

  it("检索参数卡：回填当前值，保存只带非空字段", async () => {
    const user = userEvent.setup();
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "mem_list") return [];
      if (cmd === "mem_stats")
        return { total: 0, capacity: 500, withEmbedding: 0 };
      if (cmd === "memory_tuning_get")
        return { topN: 7, injectionBudgetChars: 4000, capacity: 500 };
      return null;
    });
    render(<MemoryPanel />);
    const topN = await screen.findByTestId("tuning-topN");
    // loaded 闸：GET 落地后保存才可用
    await waitFor(() =>
      expect(screen.getByTestId("btn-tuning-save")).toBeEnabled(),
    );
    expect(topN).toHaveValue("7");
    // 改一个字段、清一个字段：只提交非空合法项
    await user.clear(topN);
    await user.type(topN, "9");
    await user.click(screen.getByTestId("btn-tuning-save"));
    await flush();
    const call = mocks.invokeMock.mock.calls.find(
      (c) => c[0] === "memory_tuning_set",
    );
    expect(call?.[1]?.tuning).toMatchObject({
      topN: 9,
      injectionBudgetChars: 4000,
      capacity: 500,
    });
  });

  it("检索参数卡：全空保存 = null（回落默认）", async () => {
    const user = userEvent.setup();
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "mem_list") return [];
      if (cmd === "mem_stats")
        return { total: 0, capacity: 500, withEmbedding: 0 };
      if (cmd === "memory_tuning_get") return {};
      return null;
    });
    render(<MemoryPanel />);
    await screen.findByTestId("memory-tuning-card");
    await waitFor(() =>
      expect(screen.getByTestId("btn-tuning-save")).toBeEnabled(),
    );
    await user.click(screen.getByTestId("btn-tuning-save"));
    await flush();
    const call = mocks.invokeMock.mock.calls.find(
      (c) => c[0] === "memory_tuning_set",
    );
    expect(call?.[1]).toEqual({ tuning: null });
  });

  it("检索参数卡：GET 失败 → 输入与保存禁用、失败写进提示（不再纯静默）", async () => {
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "mem_list") return [];
      if (cmd === "mem_stats")
        return { total: 0, capacity: 500, withEmbedding: 0 };
      if (cmd === "memory_tuning_get") throw "后端命令失败";
      return null;
    });
    render(<MemoryPanel />);
    await screen.findByTestId("memory-tuning-card");
    expect(await screen.findByText(/检索参数读取失败/)).toBeInTheDocument();
    expect(screen.getByTestId("tuning-topN")).toBeDisabled();
    const save = screen.getByTestId("btn-tuning-save");
    expect(save).toBeDisabled();
    // 禁用态点击（含事件级触发）也不得发出保存调用：空表 Save 会抹掉已调参数
    fireEvent.click(save);
    await flush();
    expect(
      mocks.invokeMock.mock.calls.some((c) => c[0] === "memory_tuning_set"),
    ).toBe(false);
  });

  it("检索参数卡：同帧双击保存只 invoke 一次（ref 闸）", async () => {
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "mem_list") return [];
      if (cmd === "mem_stats")
        return { total: 0, capacity: 500, withEmbedding: 0 };
      if (cmd === "memory_tuning_get") return { topN: 5 };
      return null;
    });
    render(<MemoryPanel />);
    const save = await screen.findByTestId("btn-tuning-save");
    await waitFor(() => expect(save).toBeEnabled());
    // 同帧两次点击：busy state 尚未提交到 disabled，靠 ref 闸拦第二次
    fireEvent.click(save);
    fireEvent.click(save);
    await flush();
    const calls = mocks.invokeMock.mock.calls.filter(
      (c) => c[0] === "memory_tuning_set",
    );
    expect(calls).toHaveLength(1);
  });

  it("检索参数卡：8 个输入框齐全，占位符为各自默认值", async () => {
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "mem_list") return [];
      if (cmd === "mem_stats")
        return { total: 0, capacity: 500, withEmbedding: 0 };
      if (cmd === "memory_tuning_get") return {};
      return null;
    });
    render(<MemoryPanel />);
    const card = await screen.findByTestId("memory-tuning-card");
    expect(card.querySelectorAll("input")).toHaveLength(8);
    const fields: Array<[string, string, string]> = [
      ["injectionBudgetChars", "注入字符预算", "默认 4000"],
      ["topN", "相关记忆条数", "默认 5"],
      ["recentN", "近期摘要条数", "默认 3"],
      ["lessonN", "经验教训条数", "默认 3"],
      ["capacity", "库容量上限", "默认 500"],
      ["decayDays", "新近衰减天数", "默认 30"],
      ["dedupMergeCosine", "去重合并阈值", "默认 0.92"],
      ["dedupHintCosine", "冲突提示阈值", "默认 0.75"],
    ];
    for (const [key, label, placeholder] of fields) {
      expect(screen.getByTestId(`tuning-${key}`)).toHaveAttribute(
        "placeholder",
        placeholder,
      );
      expect(within(card).getByText(label)).toBeInTheDocument();
    }
  });

  it("检索参数卡：改值保存后重挂载回填新值，清空保存后回落默认", async () => {
    const user = userEvent.setup();
    const defaults = {
      injectionBudgetChars: 4000,
      topN: 5,
      recentN: 3,
      lessonN: 3,
      capacity: 500,
      decayDays: 30,
      dedupMergeCosine: 0.92,
      dedupHintCosine: 0.75,
    };
    // 有状态 mock 模拟后端 memory_tuning_set/get：null 存的是「无配置块」，
    // get 回落默认（与 read_memory_tuning 同口径）
    let stored: Record<string, number> | null = null;
    mocks.invokeMock.mockImplementation(
      async (cmd: string, args?: Record<string, unknown>) => {
        if (cmd === "mem_list") return [];
        if (cmd === "mem_stats")
          return { total: 0, capacity: 500, withEmbedding: 0 };
        if (cmd === "memory_tuning_get") return stored ?? defaults;
        if (cmd === "memory_tuning_set") {
          const t = (args?.tuning as Record<string, number> | null) ?? null;
          stored = t;
          return null;
        }
        return null;
      },
    );
    const first = render(<MemoryPanel />);
    const topN = await screen.findByTestId("tuning-topN");
    await waitFor(() =>
      expect(screen.getByTestId("btn-tuning-save")).toBeEnabled(),
    );
    expect(topN).toHaveValue("5");
    expect(screen.getByTestId("tuning-injectionBudgetChars")).toHaveValue(
      "4000",
    );
    await user.clear(topN);
    await user.type(topN, "2");
    await user.click(screen.getByTestId("btn-tuning-save"));
    await waitFor(() =>
      expect(
        mocks.invokeMock.mock.calls.some(
          (c) =>
            c[0] === "memory_tuning_set" &&
            (c[1]?.tuning as Record<string, number> | null)?.topN === 2,
        ),
      ).toBe(true),
    );
    // 重新打开面板：回填改动后的值
    first.unmount();
    const second = render(<MemoryPanel />);
    const topN2 = await screen.findByTestId("tuning-topN");
    await waitFor(() =>
      expect(screen.getByTestId("btn-tuning-save")).toBeEnabled(),
    );
    expect(topN2).toHaveValue("2");

    // 全部清空 → 保存发 null → 重挂载回落默认值
    for (const key of Object.keys(defaults)) {
      await user.clear(screen.getByTestId(`tuning-${key}`));
    }
    await user.click(screen.getByTestId("btn-tuning-save"));
    await waitFor(() =>
      expect(
        mocks.invokeMock.mock.calls.some(
          (c) => c[0] === "memory_tuning_set" && c[1]?.tuning === null,
        ),
      ).toBe(true),
    );
    second.unmount();
    render(<MemoryPanel />);
    const topN3 = await screen.findByTestId("tuning-topN");
    await waitFor(() =>
      expect(screen.getByTestId("btn-tuning-save")).toBeEnabled(),
    );
    expect(topN3).toHaveValue("5");
    expect(screen.getByTestId("tuning-capacity")).toHaveValue("500");
    expect(screen.getByTestId("tuning-dedupMergeCosine")).toHaveValue("0.92");
    expect(screen.getByTestId("tuning-dedupHintCosine")).toHaveValue("0.75");
  });
});
