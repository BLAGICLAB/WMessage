import { describe, it, expect, vi, beforeEach } from "vitest";
import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import App from "./App";
import { stubScrollNoop } from "./test/scrollNoop";
import * as streamState from "./components/ChatPanel/streamState";
import { NAV_W } from "./lib/navWidth";
import type { Task } from "./types";

// 聊天区常挂载在主窗口，自动滚动依赖 jsdom 未实现的 scrollTo/scrollIntoView
stubScrollNoop();

// vi.mock 工厂会被提升到顶部，因此共享 mock 变量必须用 vi.hoisted 包裹
const mocks = vi.hoisted(() => {
  const invokeMock = vi.fn();
  const listenMock = vi.fn();
  const openMock = vi.fn();
  const saveMock = vi.fn();
  const askMock = vi.fn();
  const messageMock = vi.fn();
  return { invokeMock, listenMock, openMock, saveMock, askMock, messageMock };
});

// 夹具任务：多数用例拿它当「首屏已加载」的信号。用它而不是演示数据，是因为
// 演示数据曾经既是 UI 的假卡来源、又是测试的同步信号——耦合一处，删假卡就断一片。
const FIXTURE_TITLE = "夹具任务·甲";
const FIXTURE: Task = {
  id: "fx1",
  title: FIXTURE_TITLE,
  column: "todo",
  order: 0,
  updatedAt: 1,
};

const defaultInvokeImpl = async (cmd: string) => {
  if (cmd === "db_load") return [FIXTURE]; // 空库由「不注入假卡」用例专门覆盖
  if (cmd === "db_upsert") return null;
  if (cmd === "db_delete") return null;
  if (cmd === "workspace_load") return []; // 工作区空列表
  if (cmd === "workspace_upsert") return null;
  if (cmd === "workspace_delete") return null;
  if (cmd === "tasks_export") return 3;
  return null;
};
mocks.invokeMock.mockImplementation(defaultInvokeImpl);
mocks.listenMock.mockImplementation(async () => () => {});
mocks.openMock.mockImplementation(async () => null);
mocks.saveMock.mockImplementation(async () => null);
mocks.askMock.mockResolvedValue(true);

vi.mock("@tauri-apps/api/core", () => ({
  invoke: mocks.invokeMock,
  convertFileSrc: vi.fn((p: string) => `tauri://localhost/${p}`),
}));

vi.mock("@tauri-apps/api/event", () => ({
  emit: vi.fn(async () => {}),
  listen: mocks.listenMock,
}));

vi.mock("@tauri-apps/plugin-dialog", () => ({
  open: mocks.openMock,
  save: mocks.saveMock,
  ask: mocks.askMock,
  message: mocks.messageMock,
}));

vi.mock("@tauri-apps/plugin-opener", () => ({
  openPath: vi.fn(async () => {}),
  openUrl: vi.fn(async () => {}),
}));

// Three.js 画布在 jsdom 无 WebGL2 上下文：App 级图谱用例只验证 GraphPage 壳
vi.mock("./components/GraphPage/GraphCanvas", () => ({
  default: () => <div data-testid="graph-canvas" />,
}));

// alert：vitest 用 spy 替身，避免 jsdom 弹原生弹框卡住测试
const alertMock = vi.fn();
beforeEach(() => {
  mocks.invokeMock.mockClear();
  mocks.invokeMock.mockImplementation(defaultInvokeImpl); // 恢复默认实现（个别用例会覆盖）
  mocks.listenMock.mockClear();
  // 恢复默认实现（个别用例会覆盖 listen 实现去捕获事件回调）
  mocks.listenMock.mockImplementation(async () => () => {});
  mocks.openMock.mockClear();
  mocks.saveMock.mockClear();
  mocks.askMock.mockReset();
  mocks.askMock.mockResolvedValue(true);
  alertMock.mockClear();
  mocks.messageMock.mockClear();
  window.alert = alertMock;
  // 流式在途态在模块 store 里（跨面板挂载存活），跨用例共享——不复位会让
  // 上一例的「在途」改写这一例的渲染
  streamState.resetAll();
  // 聊天视图态（会话栏/右侧栏开合）与草稿落 localStorage，跨用例共享
  localStorage.clear();
});

describe("App", () => {
  // 导航栏宽度被两处依赖：浮窗左缘要越过它（TaskEditorOverlay import
  // navWidth），省下的宽度还要转给聊天会话栏。宽度一改这两处都得跟着动，
  // 用测试钉住「渲染出来的就是那个常量」而不是钉死某个像素值。
  it("主导航宽度取自 navWidth 单一真相源，且标题不换行", async () => {
    render(<App />);
    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith("db_load");
    });
    const nav = screen.getByRole("navigation", { name: "主导航" });
    expect(nav.style.width).toBe(`${NAV_W}px`);
    // 特大系统字号时标题省略而不是换行——换行会把导航撑成两行高度
    const label = within(nav).getByText("回收站");
    expect(label.className).toContain("truncate");
    expect(label.className).toContain("min-w-0");
  });

  // 主滚动容器必须关掉滚动锚定：吸顶头部高度每帧变化会与锚定补偿形成反馈环（头部抖动）
  it("主滚动容器带 app-scroll（关掉滚动锚定，避免吸顶头部高度变化形成反馈环）", async () => {
    render(<App />);
    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith("db_load");
    });
    const main = document.querySelector("main");
    expect(main).not.toBeNull();
    expect(main?.className).toContain("app-scroll");
  });

  // 设置页是叠层（不是替换）：主导航仍在 DOM 里，只是 inert 不可交互。
  // 两栏宽度各自取自 navWidth：同一个壳、同一套字号，各自定宽就会出现
  // 「一边刚好够、一边被截」的不一致
  it("设置页左栏宽度同样取自 navWidth，分类项不换行", async () => {
    render(<App />);
    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith("db_load");
    });
    fireEvent.click(screen.getByRole("button", { name: "设置" }));
    const aside = screen.getByRole("complementary", { name: "设置分类" });
    expect(aside.style.width).toBe(`${NAV_W}px`);
    const label = within(aside).getByText("文件整理");
    expect(label.className).toContain("truncate");
    // 叠层而非替换：主导航还在（inert 不可交互，但没被卸载）
    expect(screen.getByRole("navigation", { name: "主导航" })).toBeInTheDocument();
  });

  // 用户报的原始路径：聊天里打了字 → 切设置 → 点「返回」回来。草稿必须还在。
  // （草稿按会话落 localStorage，不依赖壳层结构；这里守的是「切视图不丢草稿」）
  it("聊天草稿跨「切设置 → 返回」存活", async () => {
    const user = userEvent.setup();
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "bot_get_enabled") return true;
      if (cmd === "bot_sessions_load")
        return [{ id: "s1", title: "默认会话" }];
      if (cmd === "bot_history_load") return [];
      if (cmd === "bot_history_load_page")
        return { rows: [], hasMore: false, oldestOrd: null };
      if (cmd === "bot_get_config")
        return { baseUrl: "", model: "", hasApiKey: false };
      return defaultInvokeImpl(cmd);
    });
    render(<App />);
    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith("db_load");
    });

    await user.click(screen.getByRole("button", { name: "聊天" }));
    const input = await screen.findByPlaceholderText(/和机器人说点什么/);
    await user.type(input, "还没发出去的半句话");

    // 切设置：设置页接管主树，聊天面板随之卸载
    await user.click(screen.getByRole("button", { name: "设置" }));
    await screen.findByRole("complementary", { name: "设置分类" });
    // 返回：聊天面板重新挂载，草稿要还在
    await user.click(screen.getByRole("button", { name: "返回" }));
    expect(await screen.findByPlaceholderText(/和机器人说点什么/)).toHaveValue(
      "还没发出去的半句话",
    );
  });

  // 用户报的原始路径：回复进行中 → 切设置 → 那段时间后端广播的增量没人接。
  // 根因是设置页曾把主树整棵换掉（提前 return），聊天面板随之卸载，
  // 11 路 bot-* 订阅一起注销——广播即焚、没有回放，错过就是错过。
  // 改成叠层后主树不卸载 → 订阅活着 → 流式不断。
  it("在途回复切设置：流式订阅仍在（设置页叠层，主树不卸载）", async () => {
    const user = userEvent.setup();
    let deltaHandler:
      | ((e: { payload: Record<string, unknown> }) => void)
      | null = null;
    const unregistered: string[] = [];
    mocks.listenMock.mockImplementation(async (event: string, cb: unknown) => {
      if (event === "bot-chat-delta") deltaHandler = cb as typeof deltaHandler;
      return () => {
        unregistered.push(event);
      };
    });
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "bot_get_enabled") return true;
      if (cmd === "bot_sessions_load")
        return [{ id: "s1", title: "默认会话" }];
      if (cmd === "bot_history_load") return [];
      if (cmd === "bot_history_load_page")
        return { rows: [], hasMore: false, oldestOrd: null };
      if (cmd === "bot_get_config")
        return { baseUrl: "", model: "", hasApiKey: false };
      // 挂起不返回 → 这一轮一直在途，便于观察切设置期间的增量
      if (cmd === "bot_chat") return new Promise(() => {});
      return defaultInvokeImpl(cmd);
    });
    render(<App />);
    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith("db_load");
    });
    await user.click(screen.getByRole("button", { name: "聊天" }));
    const input = await screen.findByPlaceholderText(/和机器人说点什么/);
    await user.type(input, "在途的问题");
    await user.keyboard("{Enter}");
    await waitFor(() => {
      expect(deltaHandler).not.toBeNull();
    });

    // 切设置
    await user.click(screen.getByRole("button", { name: "设置" }));
    await screen.findByRole("complementary", { name: "设置分类" });

    // ① 主树没被卸载：聊天输入框仍在 DOM 里
    //    （占位文案随状态变：默认「和机器人说点什么」/ 在途「回复中…」）
    expect(
      screen.getByPlaceholderText(/和机器人说点什么|回复中/),
    ).toBeInTheDocument();
    // ② 订阅没被注销（面板活着才谈得上「还在听」）
    expect(unregistered).not.toContain("bot-chat-delta");
    // ③ 设置期间主树是 inert：盖住期间不可聚焦/不可点（防串焦点与误点）
    const shell = document.querySelector("main")?.parentElement;
    expect(shell?.hasAttribute("inert")).toBe(true);

    // ④ 设置页期间后端广播的增量照样被接住并渲染（流式气泡在长）
    await act(async () => {
      (
        deltaHandler as unknown as (e: {
          payload: Record<string, unknown>;
        }) => void
      )({ payload: { text: "设置页期间也在流", sessionId: "s1" } });
    });
    expect(await screen.findByText("设置页期间也在流")).toBeInTheDocument();
  });

  // 设置页盖住主树时，主树整棵是 inert（不可点不可聚焦）。全局弹窗若留在
  // 主树里就跟着不可点——用户看见弹窗却按不动。所以弹层走 portal 到 body。
  it("设置页盖住主树时：全局弹窗逃出 inert 子树（还能点）", async () => {
    const user = userEvent.setup();
    const handlers: Record<string, (e: unknown) => void> = {};
    mocks.listenMock.mockImplementation(async (event: string, cb: unknown) => {
      handlers[event] = cb as (e: unknown) => void;
      return () => {};
    });
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      // 读库失败 → errorHandler 弹应用内错误弹窗（宿主挂主树里）
      if (cmd === "db_load") throw new Error("database is locked");
      return defaultInvokeImpl(cmd);
    });
    render(<App />);
    const errOverlay = await screen.findByTestId("error-dialog-overlay");
    // 后端广播确认请求 → 全局确认弹窗
    await act(async () => {
      handlers["bot-confirm"]?.({
        payload: {
          id: "c1",
          tool: "删除文件",
          detail: "rm -rf /tmp/x",
          kind: "danger",
          sessionId: null,
        },
      });
    });
    const confirmModal = screen.getByTestId("confirm-map-modal");

    await user.click(screen.getByRole("button", { name: "设置" }));
    await screen.findByRole("complementary", { name: "设置分类" });

    // 两个弹层都不在 inert 子树里（inert 的后代按不动）
    expect(errOverlay.closest("[inert]")).toBeNull();
    expect(confirmModal.closest("[inert]")).toBeNull();
  });

  // 命令面板在设置期间只能有一份：主树那份用 view 守卫让位，设置壳里渲染一份
  it("设置页期间命令面板只渲染一份（不双挂）", async () => {
    const user = userEvent.setup();
    render(<App />);
    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith("db_load");
    });
    await user.click(screen.getByRole("button", { name: "设置" }));
    await screen.findByRole("complementary", { name: "设置分类" });
    // ⌘K 是 window 级快捷键：主树 inert 也不影响（键盘事件不进 inert 判定）
    await user.keyboard("{Meta>}k{/Meta}");
    const palettes = await screen.findAllByRole("dialog", {
      name: "搜索任务与会话",
    });
    expect(palettes).toHaveLength(1);
    // 挂在设置壳里，不在 inert 主树里
    expect(palettes[0].closest("[inert]")).toBeNull();
  });

  it("初始渲染：首页视图 + 库内任务上任务池", async () => {
    render(<App />);
    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith("db_load");
    });
    // 启动默认定位首页
    expect(screen.getByTestId("home-page")).toBeInTheDocument();
    // 任务页 = 周时间网格：列头 + 时刻刻度 + 任务池（批 2 只读渲染）——点导航切换过去
    fireEvent.click(screen.getByRole("button", { name: "任务" }));
    expect(screen.getByText("周一")).toBeInTheDocument();
    expect(screen.getByText("08:00")).toBeInTheDocument();
    expect(screen.getByLabelText("任务池")).toBeInTheDocument();
    // 库内任务上池（UI 只渲染 db_load 给的数据，没有任何自带数据源）
    expect(screen.getByText(FIXTURE_TITLE)).toBeInTheDocument();
    // 顶栏：任务 / 归档 / 工作区 / 回收站
    expect(screen.getByText("任务")).toBeInTheDocument();
    expect(screen.getByText("归档")).toBeInTheDocument();
    expect(screen.getByText("工作区")).toBeInTheDocument();
    expect(screen.getByText("回收站")).toBeInTheDocument();
  });

  // 回归锁：空库不得注入任何数据。
  // 事故复现——数据目录被解析到另一个库（便携/隔离目录漂移）时 db_load 同样返回
  // []，曾经的 SEED 分支会往那个库里写 3 张演示卡，用户看到「只剩 3 个任务」，
  // 且真库里的数据一条没少却无从解释。空 = 空，写入只允许来自用户操作。
  it("空库（db_load = []）：不写库、不注入任何任务卡", async () => {
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "db_load") return [];
      return defaultInvokeImpl(cmd);
    });
    render(<App />);
    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith("db_load");
    });
    fireEvent.click(screen.getByRole("button", { name: "任务" }));
    expect(screen.getByLabelText("任务池")).toBeInTheDocument();
    expect(screen.queryByText(FIXTURE_TITLE)).not.toBeInTheDocument();
    // 关键断言：一次 db_upsert 都不该发生（空库没有可写的东西）
    expect(
      mocks.invokeMock.mock.calls.filter((c) => c[0] === "db_upsert"),
    ).toHaveLength(0);
  });

  it("点击「归档」按钮：视图切到 ArchivePage（搜索框出现 / 列头消失）", async () => {
    const user = userEvent.setup();
    render(<App />);
    await waitFor(() => {
      expect(screen.getByText(FIXTURE_TITLE)).toBeInTheDocument();
    });
    await user.click(screen.getByRole("button", { name: "归档" }));
    // 归档页：暂无归档内容（seed 任务都没 archived 标记）
    expect(await screen.findByText("暂无归档内容")).toBeInTheDocument();
    // 首页骨架不再显示
    expect(screen.queryByTestId("home-page")).not.toBeInTheDocument();
  });

  it("点击「工作区」：视图切到 WorkspacePage（显示「+ 新建工作区」）", async () => {
    const user = userEvent.setup();
    render(<App />);
    await waitFor(() => {
      expect(screen.getByText(FIXTURE_TITLE)).toBeInTheDocument();
    });
    await user.click(screen.getByText("工作区"));
    expect(await screen.findByText("+ 新建工作区")).toBeInTheDocument();
    // 任务页骨架消失
    expect(screen.queryByLabelText("任务池")).not.toBeInTheDocument();
  });

  it("mutate 流程：点击「新建任务」→ db_upsert 收到新任务 + 标题进入编辑态", async () => {
    const user = userEvent.setup();
    render(<App />);
    await waitFor(() => {
      expect(screen.getByText(FIXTURE_TITLE)).toBeInTheDocument();
    });
    const callsBefore = mocks.invokeMock.mock.calls.filter(
      (c) => c[0] === "db_upsert",
    ).length;
    // 新建任务按钮迁入左侧导航栏（文案从「+ 新建任务」改为图标 + 「新建任务」）
    await user.click(screen.getByText("新建任务"));
    // 不切视图：浮窗覆盖当前页（首页骨架仍在场），从左滑出新建编辑浮窗
    expect(screen.getByTestId("home-page")).toBeInTheDocument();
    // 新建后详情浮窗打开，标题自动聚焦进入编辑态
    const input = await screen.findByDisplayValue("新任务");
    expect(input).toBeInTheDocument();
    // mutate → upsertTasks → db_upsert 被多调用至少一次
    await waitFor(() => {
      const calls = mocks.invokeMock.mock.calls.filter(
        (c) => c[0] === "db_upsert",
      );
      expect(calls.length).toBeGreaterThan(callsBefore);
    });
  });

  it("点击「回收站」：视图切到 TrashPage（默认显示「暂无回收站内容」）", async () => {
    const user = userEvent.setup();
    render(<App />);
    await waitFor(() => {
      expect(screen.getByText(FIXTURE_TITLE)).toBeInTheDocument();
    });
    await user.click(screen.getByText("回收站"));
    expect(
      await screen.findByText(/暂无回收站内容|回收站是空的/),
    ).toBeInTheDocument();
    expect(screen.queryByLabelText("任务池")).not.toBeInTheDocument();
  });

  it("db_load 读失败：不走迁移分支、不写库、弹告警（error ≠ empty）", async () => {
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "db_load") throw new Error("database is locked");
      return defaultInvokeImpl(cmd);
    });
    render(<App />);
    // 明确告警（批 4 起走应用内错误弹窗，ErrorDialogHost 随 App 挂载）
    const errDialog = await screen.findByRole("alertdialog");
    expect(errDialog.textContent).toContain("database is locked");
    // 不触发迁移写入，也不删除任何行
    expect(
      mocks.invokeMock.mock.calls.filter((c) => c[0] === "db_upsert"),
    ).toHaveLength(0);
    expect(
      mocks.invokeMock.mock.calls.filter((c) => c[0] === "db_delete"),
    ).toHaveLength(0);
    // 启动默认在首页：切到任务页再验证空池
    fireEvent.click(screen.getByRole("button", { name: "任务" }));
    // 任务页仍渲染（内存空数组）：网格骨架 + 空池，库内任务不出现
    expect(screen.getByLabelText("任务池")).toBeInTheDocument();
    expect(
      screen.queryByText(FIXTURE_TITLE),
    ).not.toBeInTheDocument();
  });

  // mutate 落盘失败必须抛错、tasksRef/state 不得先行更新——
  // 修复前 tasksRef.current = next 在 await 落盘之前，失败时 UI 已更新但磁盘没动
  it("SYNC-1：tasks-updated 合并与 UI mutate 共串行链（merge await 期间 UI 写排队，写冲突回归钉）", async () => {
    render(<App />);
    await waitFor(() => {
      expect(screen.getByText(FIXTURE_TITLE)).toBeInTheDocument();
    });
    // 排掉初始装载尾巴（规则回写等），避免占用 db_upsert 门闩
    await act(async () => {});
    const upsertCalls = () =>
      mocks.invokeMock.mock.calls.filter((c) => c[0] === "db_upsert").length;
    const callsBefore = upsertCalls();
    // 捕获 tasks-updated 监听器回调
    const lu = mocks.listenMock.mock.calls.find(
      ([ev]) => ev === "tasks-updated",
    );
    expect(lu).toBeTruthy();
    const onTasksUpdated = lu![1] as (e: { payload: unknown }) => void;
    // 第一次 db_upsert（事件合并回写）挂起在门闩上
    let release!: () => void;
    const gate = new Promise<void>((r) => {
      release = r;
    });
    mocks.invokeMock.mockImplementationOnce(async (cmd: string) => {
      if (cmd === "db_upsert") {
        await gate;
        return null;
      }
      return defaultInvokeImpl(cmd);
    });
    // 无 source 的协议外上报（→ 主窗回写路径）
    await act(async () => {
      onTasksUpdated({
        payload: {
          upserts: [
            {
              id: "evt-1",
              title: "事件合并任务",
              column: "todo",
              order: 99,
              updatedAt: 1234000,
              expectedUpdatedAt: 1234000,
            },
          ],
          deletes: [],
        },
      });
    });
    await waitFor(() => {
      expect(upsertCalls()).toBe(callsBefore + 1);
    });
    // 核心断言：merge 的落盘还挂在门闩上时，UI 写（新建任务）不得出队——
    // 修复前两条独立链会让它立即落盘（基线跨链失效 → 写冲突弹窗的根因）
    await userEvent.setup().click(screen.getByText("新建任务"));
    expect(upsertCalls()).toBe(callsBefore + 1);
    // 放行 merge → UI 写才落盘
    release();
    await waitFor(() => {
      expect(upsertCalls()).toBe(callsBefore + 2);
    });
  });

  it("mutate 落盘失败：抛错 + UI 不更新（tasksRef 未先行赋值）", async () => {
    const user = userEvent.setup();
    const dbErr = {
      code: "DB_ERROR",
      message: "disk full",
      recoverable: false,
    };
    let failUpsert = false;
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "db_upsert" && failUpsert) throw dbErr;
      return defaultInvokeImpl(cmd);
    });
    // mutate 抛错 → fire-and-forget 入口（mutateFire）catch 后 console 留痕
    const errSpy = vi.spyOn(console, "error").mockImplementation(() => {});
    try {
      render(<App />);
      await waitFor(() => {
        expect(screen.getByText(FIXTURE_TITLE)).toBeInTheDocument();
      });
      failUpsert = true; // 初始化完成后，后续写入全部失败
      alertMock.mockClear();
  mocks.messageMock.mockClear();
      // emit mock 跨用例共享（beforeEach 不清），先清零再断言「失败不广播」
      const { emit } = await import("@tauri-apps/api/event");
      (emit as ReturnType<typeof vi.fn>).mockClear();
      await user.click(screen.getByText("新建任务"));
      // storage 层错误弹窗已弹（upsertTasks → handleCommandError → ErrorDialogHost）
      await waitFor(() => expect(screen.getByRole("alertdialog")).toBeTruthy());
      // mutate 抛错（错误从 upsertTasks 一路抛到 call site 的 catch）
      await waitFor(() =>
        expect(errSpy).toHaveBeenCalledWith("[mutate] persist failed", dbErr),
      );
      // tasksRef 未先行赋值 → 新任务不进 UI（不会出现标题编辑 input）
      expect(screen.queryByDisplayValue("新任务")).not.toBeInTheDocument();
      // 失败不广播（不得让别处读到未落盘的中间态）
      expect(emit).not.toHaveBeenCalledWith("tasks-changed");
    } finally {
      errSpy.mockRestore();
    }
  });

  // 软删只写 deletedAt：旧的 tasks.schedule / sched_last（到点触发器）两列早已退役，
  // 定时作业走独立的 scheduled_jobs 表——回收站里的卡不会被定时器读到。
  // 排期（planStart/planEnd）是周网格里的位置，软删是可逆的，恢复时该原样回来。
  // 入口：任务页池项 → 详情面板删除键（批 4 起替代旧看板卡删除键）
  it("软删除进回收站：task_patch 只带 deletedAt", async () => {
    const user = userEvent.setup();
    const withSched: Task[] = [
      {
        id: "s1",
        title: "定时任务",
        column: "todo",
        order: 0,
        updatedAt: 1,
        planStart: "2026-12-21T09:00",
        planEnd: "2026-12-21T10:00",
      },
    ];
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "db_load") return withSched;
      return defaultInvokeImpl(cmd);
    });
    render(<App />);
    // 启动默认在首页：切到任务页再操作池块
    fireEvent.click(screen.getByRole("button", { name: "任务" }));
    // 池块单击纯拖拽（防误触）→ 双击池项开详情面板
    // （带排期的卡同时出现在周网格与池里，取首个入口即可）
    await user.dblClick((await screen.findAllByText("定时任务"))[0]);
    await user.click(await screen.findByTitle("删除任务"));
    // TP-2：软删走 task_patch 定向补丁
    await waitFor(() => {
      const calls = mocks.invokeMock.mock.calls.filter(
        (c) => c[0] === "task_patch",
      );
      expect(calls.length).toBeGreaterThan(0);
      const args = calls[0][1] as {
        id: string;
        patch: Record<string, unknown>;
      };
      expect(args.id).toBe("s1");
      expect(args.patch.deletedAt).toBeTruthy();
      // 软删只写 deletedAt：排期（planStart/planEnd）原样留在库里，恢复时回原时间格
      expect(Object.keys(args.patch)).toEqual(["deletedAt"]);
    });
  });

  // 子任务卡：删除有子卡的母卡时先询问是否连带（okLabel=一并删除）
  const motherWithChildren: Task[] = [
    { id: "m1", title: "母卡", column: "todo", order: 0, updatedAt: 1 },
    // 子卡放完成列：不上任务池（已完成区折叠），池内只有母卡一个双击入口
    {
      id: "c1",
      title: "子卡一",
      column: "done",
      order: 1,
      updatedAt: 1,
      parentId: "m1",
    },
    {
      id: "c2",
      title: "子卡二",
      column: "done",
      order: 2,
      updatedAt: 1,
      parentId: "m1",
    },
  ];
  const patchedIds = () =>
    mocks.invokeMock.mock.calls
      .filter((c) => c[0] === "task_patch")
      .map((c) => (c[1] as { id: string }).id);

  it("删除母卡询问子卡：选「一并删除」→ 母卡与全部子卡都收 task_patch", async () => {
    const user = userEvent.setup();
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "db_load") return motherWithChildren;
      return defaultInvokeImpl(cmd);
    });
    render(<App />);
    fireEvent.click(screen.getByRole("button", { name: "任务" }));
    await user.dblClick(await screen.findByText("母卡"));
    await user.click(await screen.findByTitle("删除任务"));
    expect(mocks.askMock).toHaveBeenCalledTimes(1);
    expect(mocks.askMock).toHaveBeenCalledWith(
      expect.stringContaining("有 2 张子任务卡"),
      expect.objectContaining({ okLabel: "一并删除子卡", cancelLabel: "仅删母卡" }),
    );
    await waitFor(() => {
      expect(patchedIds().sort()).toEqual(["c1", "c2", "m1"]);
    });
    // 三张卡都带 deletedAt 软删进回收站（不是硬删）
    const deletePatches = mocks.invokeMock.mock.calls
      .filter((c) => c[0] === "task_patch")
      .map((c) => (c[1] as { patch: Record<string, unknown> }).patch);
    for (const patch of deletePatches) {
      expect(patch.deletedAt).toBeTruthy();
      expect(Object.keys(patch)).toEqual(["deletedAt"]);
    }
  });

  it("删除母卡询问子卡：选「仅删母卡」→ 子卡不动", async () => {
    const user = userEvent.setup();
    mocks.askMock.mockResolvedValue(false);
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "db_load") return motherWithChildren;
      return defaultInvokeImpl(cmd);
    });
    render(<App />);
    fireEvent.click(screen.getByRole("button", { name: "任务" }));
    await user.dblClick(await screen.findByText("母卡"));
    await user.click(await screen.findByTitle("删除任务"));
    await waitFor(() => {
      expect(patchedIds()).toEqual(["m1"]);
    });
  });

  it("子任务行一键生成任务卡：新卡带 parentId 进待办，原行回写 taskId", async () => {
    const user = userEvent.setup();
    const mother: Task = {
      id: "m1",
      title: "母卡",
      column: "todo",
      order: 0,
      updatedAt: 1,
      subtasks: [{ id: "s1", text: "待生成", done: false }],
    };
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "db_load") return [mother];
      return defaultInvokeImpl(cmd);
    });
    render(<App />);
    fireEvent.click(screen.getByRole("button", { name: "任务" }));
    await user.dblClick(await screen.findByText("母卡"));
    await user.click(await screen.findByTitle("生成为任务卡"));
    await waitFor(() => {
      const calls = mocks.invokeMock.mock.calls.filter(
        (c) => c[0] === "db_upsert",
      );
      expect(calls.length).toBeGreaterThan(0);
      const { tasks } = calls[calls.length - 1][1] as { tasks: Task[] };
      const child = tasks.find((t) => t.parentId === "m1");
      expect(child?.column).toBe("todo");
      expect(child?.title).toBe("待生成");
      const motherRow = tasks.find((t) => t.id === "m1");
      expect(motherRow?.subtasks?.[0]?.taskId).toBe(child?.id);
      // 母卡自身没有出身（parent_id 为空）；只有生成卡指回母卡
      expect(motherRow?.parentId ?? null).toBeNull();
    });
    // 原行换成 ↗ 标记（生成卡可跳转）
    await waitFor(() => {
      expect(screen.getByTitle("打开生成的任务卡")).toBeInTheDocument();
    });
  });

  it("子任务行 ↗ 打开生成卡浮窗；生成卡彻底删除后点 ↗ 静默不动", async () => {
    const user = userEvent.setup();
    const handlers: Record<string, (e: unknown) => Promise<void>> = {};
    mocks.listenMock.mockImplementation(
      async (event: string, cb: (e: unknown) => Promise<void>) => {
        handlers[event] = cb;
        return () => {};
      },
    );
    const mother: Task = {
      id: "m1",
      title: "母卡",
      column: "todo",
      order: 0,
      updatedAt: 1,
      subtasks: [{ id: "s1", text: "子任务甲", done: false, taskId: "c1" }],
    };
    const child: Task = {
      id: "c1",
      title: "生成卡甲的标题",
      column: "todo",
      order: 1,
      updatedAt: 1,
      parentId: "m1",
    };
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "db_load") return [mother, child];
      return defaultInvokeImpl(cmd);
    });
    render(<App />);
    await waitFor(() => {
      expect(handlers["tasks-updated"]).toBeDefined();
    });
    fireEvent.click(screen.getByRole("button", { name: "任务" }));
    await user.dblClick(await screen.findByText("母卡"));
    await user.click(await screen.findByTitle("打开生成的任务卡"));
    // 浮窗标题是生成卡的标题
    const titleInput = (await screen.findByLabelText(
      "任务标题",
    )) as HTMLTextAreaElement;
    expect(titleInput.value).toBe("生成卡甲的标题");

    // 生成卡被彻底删除（后端行级删除广播，source=main）
    await act(async () => {
      await handlers["tasks-updated"]({
        payload: { upserts: [], deletes: ["c1"], source: "main" },
      });
    });
    await waitFor(() => {
      expect(screen.queryByLabelText("任务详情")).toBeNull();
    });

    // 母卡行仍留着指向已删卡的 taskId；再点 ↗ 静默不动（不弹错、不跳到别的卡）
    alertMock.mockClear();
    mocks.messageMock.mockClear();
    await user.dblClick(await screen.findByText("母卡"));
    await user.click(await screen.findByTitle("打开生成的任务卡"));
    // 浮窗仍是母卡（未切走），无报错弹窗
    const stillMother = (await screen.findByLabelText(
      "任务标题",
    )) as HTMLTextAreaElement;
    expect(stillMother.value).toBe("母卡");
    expect(alertMock).not.toHaveBeenCalled();
    expect(mocks.messageMock).not.toHaveBeenCalled();
  });

  it("子任务行 ×：删行 + 子卡解除关联保留（parentId 清空，卡不删）", async () => {
    const user = userEvent.setup();
    const mother: Task = {
      id: "m1",
      title: "母卡",
      column: "todo",
      order: 0,
      updatedAt: 1,
      subtasks: [{ id: "s1", text: "已生成", done: false, taskId: "c1" }],
    };
    const child: Task = {
      id: "c1",
      title: "已生成",
      column: "todo",
      order: 1,
      updatedAt: 1,
      parentId: "m1",
    };
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "db_load") return [mother, child];
      return defaultInvokeImpl(cmd);
    });
    render(<App />);
    fireEvent.click(screen.getByRole("button", { name: "任务" }));
    await user.dblClick(await screen.findByText("母卡"));
    await user.click(await screen.findByTitle("删除子任务"));
    await waitFor(() => {
      const calls = mocks.invokeMock.mock.calls.filter(
        (c) => c[0] === "db_upsert",
      );
      expect(calls.length).toBeGreaterThan(0);
      const { tasks } = calls[calls.length - 1][1] as { tasks: Task[] };
      // 行删除：母卡 subtasks 清空
      const motherRow = tasks.find((t) => t.id === "m1");
      expect(motherRow?.subtasks ?? []).toHaveLength(0);
      // 子卡保留但解除关联
      const childRow = tasks.find((t) => t.id === "c1");
      expect(childRow).toBeDefined();
      expect(childRow?.parentId).toBeNull();
    });
  });

  // 写冲突回归钉（真机复现：＋ 生成子卡后点 × 拒写）：
  // mutate 落盘后 tasksRef 必须换成已打戳的行，否则同一行第二次整行写
  // 的基线落后于库，RMW 守卫拒写
  it("同一母卡连续整行写（＋ 生成子卡 → × 删行）不触发 RMW 写冲突", async () => {
    const user = userEvent.setup();
    const errSpy = vi.spyOn(console, "error").mockImplementation(() => {});
    // 模拟后端 RMW 守卫：expected 与库内现行 updated_at 不符即拒写
    const dbUpdatedAt = new Map<string, number>();
    mocks.invokeMock.mockImplementation(async (cmd: string, args?: unknown) => {
      if (cmd === "db_load") {
        return [
          {
            id: "m1",
            title: "母卡",
            column: "todo",
            order: 0,
            updatedAt: 1,
            subtasks: [{ id: "s1", text: "待生成", done: false }],
          } as Task,
        ];
      }
      if (cmd === "db_upsert") {
        for (const t of (args as { tasks: Task[] }).tasks) {
          const cur = dbUpdatedAt.get(t.id);
          if (
            t.expectedUpdatedAt !== undefined &&
            cur !== undefined &&
            cur !== t.expectedUpdatedAt
          ) {
            throw new Error(`写冲突：任务 ${t.id} 基线过期`);
          }
          dbUpdatedAt.set(t.id, t.updatedAt ?? 0);
        }
        return null;
      }
      return defaultInvokeImpl(cmd);
    });
    render(<App />);
    fireEvent.click(screen.getByRole("button", { name: "任务" }));
    await user.dblClick(await screen.findByText("母卡"));
    await user.click(await screen.findByTitle("生成为任务卡"));
    await waitFor(() => expect(dbUpdatedAt.has("m1")).toBe(true));
    await user.click(await screen.findByTitle("删除子任务"));
    // 第二批整行写（子卡 id 运行时生成，按批次断言）：母卡行已删 + 某行 parentId 清空
    await waitFor(() => {
      const calls = mocks.invokeMock.mock.calls.filter(
        (c) => c[0] === "db_upsert",
      );
      expect(calls.length).toBe(2);
      const { tasks } = calls[1][1] as { tasks: Task[] };
      const motherRow = tasks.find((t) => t.id === "m1");
      expect(motherRow?.subtasks ?? []).toHaveLength(0);
      expect(tasks.some((t) => t.parentId === null)).toBe(true);
    });
    // 写冲突会走 mutateFire 的 console.error("[mutate] persist failed") 兜底——不应出现
    expect(errSpy).not.toHaveBeenCalledWith(
      "[mutate] persist failed",
      expect.anything(),
    );
    errSpy.mockRestore();
  });

  // tasks-updated 事件合并后，规则改动（今日归位/超时归档）
  // 必须落盘，否则只改内存 → 重启读 db 回到原始数据
  it("tasks-updated 合并：超时归档的规则改动落盘 db_upsert + console 观测行", async () => {
    const handlers: Record<string, (e: unknown) => Promise<void>> = {};
    mocks.listenMock.mockImplementation(
      async (event: string, cb: (e: unknown) => Promise<void>) => {
        handlers[event] = cb;
        return () => {};
      },
    );
    render(<App />);
    await waitFor(() => {
      expect(screen.getByText(FIXTURE_TITLE)).toBeInTheDocument();
    });
    expect(handlers["tasks-updated"]).toBeDefined();
    const infoSpy = vi.spyOn(console, "info").mockImplementation(() => {});
    mocks.invokeMock.mockClear();
    // 完成超过 7 天、未归档的任务 → applyArchiveRule 应标记 archived
    const staleDone: Task = {
      id: "w1",
      title: "早已完成的老任务",
      column: "done",
      completedAt: Date.now() - 8 * 24 * 60 * 60 * 1000,
      order: 99,
    };
    await act(async () => {
      await handlers["tasks-updated"]({
        payload: { upserts: [staleDone], deletes: [] },
      });
    });
    const upsertCalls = mocks.invokeMock.mock.calls.filter(
      (c) => c[0] === "db_upsert",
    );
    // 第 1 次：事件原始行落盘；第 2 次：归档规则改动落盘（修复点）
    expect(upsertCalls.length).toBe(2);
    const ruleWrite = upsertCalls[1][1] as { tasks: Task[] };
    expect(ruleWrite.tasks).toHaveLength(1);
    expect(ruleWrite.tasks[0].id).toBe("w1");
    expect(ruleWrite.tasks[0].archived).toBe(true);
    // 观测行：merge_tasks | N changed
    expect(infoSpy).toHaveBeenCalledWith(
      "[tasks-updated] merge_tasks | 1 changed",
    );
    infoSpy.mockRestore();
  });

  // delete 失败不阻断合并广播：失败行暂留 UI，
  // 后续 tasks-updated/tasks-changed 事件自愈
  it("tasks-updated delete 失败仍合并广播", async () => {
    const handlers: Record<string, (e: unknown) => Promise<void>> = {};
    mocks.listenMock.mockImplementation(
      async (event: string, cb: (e: unknown) => Promise<void>) => {
        handlers[event] = cb;
        return () => {};
      },
    );
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "db_load") return [];
      if (cmd === "db_delete") throw new Error("delete boom");
      return null;
    });
    const errSpy = vi.spyOn(console, "error").mockImplementation(() => {});
    render(<App />);
    await waitFor(() => {
      expect(handlers["tasks-updated"]).toBeDefined();
    });
    await act(async () => {
      await handlers["tasks-updated"]({
        payload: {
          upserts: [
            { id: "d1", title: "删失败仍上屏", column: "todo", order: 50 },
          ],
          deletes: ["gone-1"],
        },
      });
    });
    expect(screen.getByText("删失败仍上屏")).toBeInTheDocument();
    expect(errSpy).toHaveBeenCalledWith(
      "[tasks-updated] deleteTaskRows failed",
      expect.any(Error),
    );
    errSpy.mockRestore();
  });

  // mutate 路径 delete 失败同治（ 采纳）：彻底删除走 mutate 的
  // deleteTaskRows，失败不阻断 UI 更新与后续链（失败行留库，下次 db_load 自愈回来）
  it("彻底删除 db_delete 失败 → mutate 不阻断，行从 UI 消失 + console 留痕", async () => {
    const user = userEvent.setup();
    const trashed: Task[] = [
      {
        id: "t9",
        title: "回收站里的任务",
        column: "todo",
        order: 0,
        updatedAt: 1,
        deletedAt: 123,
      },
    ];
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "db_load") return trashed;
      if (cmd === "db_delete") throw new Error("delete boom");
      return null;
    });
    render(<App />);
    // 切到回收站视图（trash 态卡片不在看板渲染）
    await waitFor(() => {
      expect(screen.getByText("回收站")).toBeInTheDocument();
    });
    await user.click(screen.getByText("回收站"));
    await waitFor(() => {
      expect(screen.getByText("回收站里的任务")).toBeInTheDocument();
    });
    const errSpy = vi.spyOn(console, "error").mockImplementation(() => {});
    await user.click(screen.getByText(/彻底删除/));
    await waitFor(() => {
      expect(errSpy).toHaveBeenCalledWith(
        "[mutate] deleteTaskRows failed",
        expect.any(Error),
      );
    });
    // UI 照常更新（mutate 未被 delete 失败阻断）：行从看板消失
    expect(screen.queryByText("回收站里的任务")).not.toBeInTheDocument();
    errSpy.mockRestore();
  });

  // tasks-updated source 守卫（mutation.rs 协议）：bot/api/migration 已由后端落盘，
  // 主窗口只合并 UI 不回写——否则异步回写用旧事件快照覆盖后端新写入（归档/软删被回滚）。
  // 回归锚：BACKEND_PERSISTED_SOURCES 若被改窄，这里立刻红。
  describe("tasks-updated source 守卫", () => {
    const setupHandler = async () => {
      const handlers: Record<string, (e: unknown) => Promise<void>> = {};
      mocks.listenMock.mockImplementation(
        async (event: string, cb: (e: unknown) => Promise<void>) => {
          handlers[event] = cb;
          return () => {};
        },
      );
      render(<App />);
      await waitFor(() => {
        expect(screen.getByText(FIXTURE_TITLE)).toBeInTheDocument();
      });
      mocks.invokeMock.mockClear();
      return handlers;
    };
    // 不触发归档/今日规则的普通 todo 行（规则改动落盘是独立路径，不在断言范围）
    const mkTask = (id: string): Task => ({
      id,
      title: `后端写入 ${id}`,
      column: "todo",
      order: 100,
    });
    const dbWriteCalls = () =>
      mocks.invokeMock.mock.calls.filter(
        (c) => c[0] === "db_upsert" || c[0] === "db_delete",
      );

    it.each(["bot", "api", "migration"])(
      "source=%s（后端已落盘）→ 主窗口不回写 db",
      async (source) => {
        const handlers = await setupHandler();
        await act(async () => {
          await handlers["tasks-updated"]({
            payload: { upserts: [mkTask(`${source}1`)], deletes: [], source },
          });
        });
        expect(dbWriteCalls()).toHaveLength(0);
        // UI 仍合并：新行出现在看板
        expect(screen.getByText(`后端写入 ${source}1`)).toBeInTheDocument();
      },
    );

    it("未知 source（协议外字符串）→ WARN + 按未落盘处理仍回写", async () => {
      const warnSpy = vi.spyOn(console, "warn").mockImplementation(() => {});
      const handlers = await setupHandler();
      await act(async () => {
        await handlers["tasks-updated"]({
          payload: { upserts: [mkTask("u1")], deletes: [], source: "cron" },
        });
      });
      expect(warnSpy).toHaveBeenCalledWith(
        expect.stringContaining("unknown source: cron"),
      );
      expect(dbWriteCalls().length).toBeGreaterThan(0);
      warnSpy.mockRestore();
    });
  });

  // 导入后必须以 DB 为单一真源——importTasksFromFile 成功后
  // 重新 db_load 全量 → setTasks(fresh) → 再广播，而不是清空 UI 直接广播
  // （避免其他窗口读到中间态，制造"数据全丢"假象）。实现已符合，本例为回归测试。
  it("导入任务：tasks_import 成功后重新 db_load，UI 显示 fresh 数据", async () => {
    const user = userEvent.setup();
    const fresh: Task[] = [
      {
        id: "imp1",
        title: "导入的 fresh 任务",
        column: "todo",
        order: 0,
        updatedAt: 1,
      },
    ];
    let dbLoadCount = 0;
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "db_load") {
        dbLoadCount++;
        // 首次：空库（不注入任何数据）；导入后：返回合并后的 fresh 数据
        return dbLoadCount === 1 ? [] : fresh;
      }
      if (cmd === "tasks_import") return 2;
      if (cmd === "api_status")
        return { enabled: false, port: 4763, token: "" };
      if (cmd === "bot_get_config")
        return { baseUrl: "", model: "", hasApiKey: false };
      if (cmd === "bot_get_enabled" || cmd === "py_get_enabled" || cmd === "service_get_enabled")
        return false;
      if (cmd === "skills_list") return [];
      if (cmd === "migration_rules_load") return { version: 1, rules: [] };
      return defaultInvokeImpl(cmd);
    });
    mocks.openMock.mockResolvedValue("/tmp/import.json");
    render(<App />);
    // 首屏是空库：等首次 db_load 落地即可（无注入数据可等）
    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith("db_load");
    });
    // 进设置页点「导入」（eefa78f 起有任务导入 + 工作区导入两个，取第一个 = 任务导入；U20B 图标化后 name 为纯文字）
    // 设置入口迁入左侧导航栏（icon + 文字「设置」，旧 ⚙️ 的 title 属性取消）
    await user.click(screen.getByText("设置"));
    //  设置壳：任务数据面板在「任务与工作区」分类下（hidden 查不到 role，先导航）
    await user.click(screen.getByRole("button", { name: "数据管理" }));
    const importBtn = (
      await screen.findAllByRole("button", { name: "导入" })
    )[0];
    await user.click(importBtn);
    // 导入完成 alert（证明 importTasks 全流程走完）
    await waitFor(() => {
      expect(mocks.messageMock).toHaveBeenCalledWith(
        "导入完成：本次写入 2 条任务卡",
        expect.objectContaining({ kind: "info" }),
      );
    });
    // db_load 第二次调用必须发生在 tasks_import 之后（DB 是单一真源）
    const calls = mocks.invokeMock.mock.calls;
    const importOrder =
      mocks.invokeMock.mock.invocationCallOrder[
        calls.findIndex((c) => c[0] === "tasks_import")
      ];
    const secondLoadIdx = calls.reduce(
      (idx, c, i) => (c[0] === "db_load" && i > 0 ? i : idx),
      -1,
    );
    expect(secondLoadIdx).toBeGreaterThan(-1);
    expect(
      mocks.invokeMock.mock.invocationCallOrder[secondLoadIdx],
    ).toBeGreaterThan(importOrder);
    // setTasks 收到 fresh 数据：点设置壳「返回」回看板（fresh 任务在、导入前的库内任务已被 DB 真值取代）
    await user.click(screen.getByRole("button", { name: /返回/ }));
    expect(await screen.findByText("导入的 fresh 任务")).toBeInTheDocument();
    expect(
      screen.queryByText(FIXTURE_TITLE),
    ).not.toBeInTheDocument();
  });

  /* 浮窗关闭拨杆（关 = 不保存关闭）：
   *  编辑已有卡 → 把本次改动回滚到打开浮窗时的值（只回写被动过的字段）；
   *  新建卡   → 取消新建，卡片直接抹掉（不进回收站）。 */
  describe("浮窗关闭拨杆：不保存关闭", () => {
    const patchCalls = () =>
      mocks.invokeMock.mock.calls.filter((c) => c[0] === "task_patch");

    it("编辑已有卡：标题改动回滚到打开浮窗时的值", async () => {
      const user = userEvent.setup();
      const handlers: Record<string, (e: unknown) => Promise<void>> = {};
      mocks.listenMock.mockImplementation(
        async (event: string, cb: (e: unknown) => Promise<void>) => {
          handlers[event] = cb;
          return () => {};
        },
      );
      // task_patch 模拟真后端：回带改后的行（前端据此刷新快照）
      let db: Task[] = [
        {
          id: FIXTURE.id,
          title: FIXTURE_TITLE,
          column: "todo",
          order: 0,
          updatedAt: 1,
        },
      ];
      mocks.invokeMock.mockImplementation(
        async (cmd: string, args?: unknown) => {
          if (cmd === "db_load") return db;
          if (cmd === "task_patch") {
            const { id, patch } = args as { id: string; patch: Partial<Task> };
            const row = { ...db.find((t) => t.id === id)!, ...patch, id } as Task;
            db = db.map((t) => (t.id === id ? row : t));
            return row;
          }
          return defaultInvokeImpl(cmd);
        },
      );
      render(<App />);
      await waitFor(() => {
        expect(screen.getByText(FIXTURE_TITLE)).toBeInTheDocument();
      });
      // 聊天区点任务引用 → 打开该卡的编辑浮窗
      await act(async () => {
        await handlers["edit-task"]({ payload: { id: FIXTURE.id } });
      });
      expect(await screen.findByLabelText("任务详情")).toBeInTheDocument();
      // 改标题（失焦提交 → 落库）
      const title = screen.getByLabelText("任务标题");
      await user.clear(title);
      await user.type(title, "改过的标题");
      await user.tab();
      await waitFor(() => {
        expect(
          patchCalls().some(
            (c) => (c[1] as { patch: Record<string, unknown> }).patch.title ===
              "改过的标题",
          ),
        ).toBe(true);
      });
      // 拨杆关掉 → 不保存关闭 → 回滚补丁写回打开时的标题
      fireEvent.click(screen.getByRole("switch"));
      fireEvent.click(screen.getByText("不保存关闭"));
      await waitFor(() => {
        const calls = patchCalls();
        const last = calls[calls.length - 1][1] as {
          id: string;
          patch: Record<string, unknown>;
        };
        expect(last.id).toBe(FIXTURE.id);
        expect(last.patch.title).toBe(FIXTURE_TITLE);
      });
    });

    it("新建卡：取消新建——卡片被抹掉，不进回收站", async () => {
      const user = userEvent.setup();
      render(<App />);
      await waitFor(() => {
        expect(screen.getByText(FIXTURE_TITLE)).toBeInTheDocument();
      });
      await user.click(screen.getByText("新建任务"));
      expect(await screen.findByDisplayValue("新任务")).toBeInTheDocument();
      // 拨杆关掉 → 不保存关闭 → 退场动画走完后任务行被删
      fireEvent.click(screen.getByRole("switch"));
      fireEvent.click(screen.getByText("不保存关闭"));
      await waitFor(
        () => {
          const calls = mocks.invokeMock.mock.calls.filter(
            (c) => c[0] === "db_delete",
          );
          expect(calls.length).toBeGreaterThan(0);
          const ids = (calls[0][1] as { ids: string[] }).ids;
          expect(ids).toHaveLength(1);
          // 删的是刚建的那张新卡，不是库里的旧卡
          expect(ids[0]).not.toBe(FIXTURE.id);
        },
        { timeout: 3000 },
      );
      // 不进回收站：没有 deletedAt 软删补丁
      expect(
        patchCalls().filter(
          (c) =>
            (c[1] as { patch: Record<string, unknown> }).patch.deletedAt !==
            undefined,
        ),
      ).toHaveLength(0);
    });

    it("编辑已有卡：只回滚本次改动的标题与备注，未改动字段不进回滚补丁", async () => {
      const user = userEvent.setup();
      const handlers: Record<string, (e: unknown) => Promise<void>> = {};
      mocks.listenMock.mockImplementation(
        async (event: string, cb: (e: unknown) => Promise<void>) => {
          handlers[event] = cb;
          return () => {};
        },
      );
      let db: Task[] = [
        {
          id: FIXTURE.id,
          title: FIXTURE_TITLE,
          note: "原备注",
          tags: ["设计"],
          column: "todo",
          order: 0,
          updatedAt: 1,
        },
      ];
      mocks.invokeMock.mockImplementation(
        async (cmd: string, args?: unknown) => {
          if (cmd === "db_load") return db;
          if (cmd === "task_patch") {
            const { id, patch } = args as { id: string; patch: Partial<Task> };
            const row = { ...db.find((t) => t.id === id)!, ...patch, id } as Task;
            db = db.map((t) => (t.id === id ? row : t));
            return row;
          }
          return defaultInvokeImpl(cmd);
        },
      );
      render(<App />);
      await waitFor(() => {
        expect(screen.getByText(FIXTURE_TITLE)).toBeInTheDocument();
      });
      await act(async () => {
        await handlers["edit-task"]({ payload: { id: FIXTURE.id } });
      });
      expect(await screen.findByLabelText("任务详情")).toBeInTheDocument();
      // 改标题与备注（失焦提交落库）
      const title = screen.getByLabelText("任务标题");
      await user.clear(title);
      await user.type(title, "改过的标题");
      await user.tab();
      const note = screen.getByPlaceholderText("补充说明…");
      await user.clear(note);
      await user.type(note, "改过的备注");
      await user.tab();
      await waitFor(() => {
        const patches = patchCalls().map(
          (c) => (c[1] as { patch: Record<string, unknown> }).patch,
        );
        expect(patches.some((p) => p.title === "改过的标题")).toBe(true);
        expect(patches.some((p) => p.note === "改过的备注")).toBe(true);
      });
      // 拨杆关掉 → 不保存关闭 → 只回滚被动过的 title/note，未改动字段不进补丁
      fireEvent.click(screen.getByRole("switch"));
      fireEvent.click(screen.getByText("不保存关闭"));
      await waitFor(() => {
        const calls = patchCalls();
        const last = calls[calls.length - 1][1] as {
          id: string;
          patch: Record<string, unknown>;
        };
        expect(last.id).toBe(FIXTURE.id);
        expect(Object.keys(last.patch).sort()).toEqual(["note", "title"]);
        expect(last.patch.title).toBe(FIXTURE_TITLE);
        expect(last.patch.note).toBe("原备注");
      });
    });
  });

  // 标签合并/撤销广播 tasks-updated(source=main)：归档页标签与图谱图例当场刷新
  // （后端 tags_consolidate_merge / rollback 落库后广播，主窗只合并 UI 不回写）
  it("标签合并 tasks-updated(source=main)：归档页标签与图谱标签同步刷新，撤销还原", async () => {
    const user = userEvent.setup();
    const handlers: Record<string, (e: unknown) => Promise<void>> = {};
    mocks.listenMock.mockImplementation(
      async (event: string, cb: (e: unknown) => Promise<void>) => {
        handlers[event] = cb;
        return () => {};
      },
    );
    const archivedTask: Task = {
      id: "a1",
      title: "带标签归档卡",
      column: "done",
      archived: true,
      order: 0,
      updatedAt: 1,
      tags: ["集成测试", "测试"],
    };
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "db_load") return [archivedTask];
      if (cmd === "people_list") return [{ id: "", name: "我", isSelf: true }];
      if (cmd === "tag_similar_pairs") return [];
      return defaultInvokeImpl(cmd);
    });
    render(<App />);
    await waitFor(() => {
      expect(handlers["tasks-updated"]).toBeDefined();
      expect(mocks.invokeMock).toHaveBeenCalledWith("db_load");
    });
    const nav = screen.getByRole("navigation", { name: "主导航" });
    await user.click(within(nav).getByRole("button", { name: "归档" }));
    expect(
      await screen.findByRole("button", { name: /# 集成测试/ }),
    ).toBeInTheDocument();
    expect(screen.getByRole("button", { name: /# 测试/ })).toBeInTheDocument();

    mocks.invokeMock.mockClear();
    const merged: Task = { ...archivedTask, tags: ["测试"], updatedAt: 2 };
    await act(async () => {
      await handlers["tasks-updated"]({
        payload: { upserts: [merged], deletes: [], source: "main" },
      });
    });
    await waitFor(() => {
      expect(
        screen.queryByRole("button", { name: /# 集成测试/ }),
      ).toBeNull();
    });
    expect(screen.getByRole("button", { name: /# 测试/ })).toBeInTheDocument();
    expect(
      mocks.invokeMock.mock.calls.filter(
        (c) => c[0] === "db_upsert" || c[0] === "db_delete",
      ),
    ).toHaveLength(0);

    // 图谱拿全量 tasks：图例默认按标签，合并后立即只剩「测试」
    await user.click(within(nav).getByRole("button", { name: "图谱" }));
    await screen.findByTestId("graph-stats");
    await waitFor(() => {
      const legend = screen.getByTestId("graph-legend");
      expect(within(legend).getByText("测试")).toBeInTheDocument();
      expect(within(legend).queryByText("集成测试")).toBeNull();
    });

    // 撤销合并（tags_consolidate_rollback 广播原标签）→ 图谱图例还原
    const rolledBack: Task = { ...archivedTask, updatedAt: 3 };
    await act(async () => {
      await handlers["tasks-updated"]({
        payload: { upserts: [rolledBack], deletes: [], source: "main" },
      });
    });
    await waitFor(() => {
      const legend = screen.getByTestId("graph-legend");
      expect(within(legend).getByText("集成测试")).toBeInTheDocument();
      expect(within(legend).getByText("测试")).toBeInTheDocument();
    });

    // 切回归档页：标签 chip 也同步还原
    await user.click(within(nav).getByRole("button", { name: "归档" }));
    expect(
      await screen.findByRole("button", { name: /# 集成测试/ }),
    ).toBeInTheDocument();
    expect(screen.getByRole("button", { name: /# 测试/ })).toBeInTheDocument();
  });

  // 多人汇总：任务页默认只显示自己的任务（visibleTasks 过滤 ownerId）；
  // 图谱拿全量 tasks（含外来任务节点与归属成员）
  it("多人汇总：任务页只显自己的任务，图谱节点含外来任务", async () => {
    const user = userEvent.setup();
    const own: Task = {
      id: "own1",
      title: "我的任务",
      column: "todo",
      order: 0,
      updatedAt: 1,
    };
    const foreign: Task = {
      id: "foreign1",
      title: "他人任务",
      column: "todo",
      order: 1,
      updatedAt: 1,
      ownerId: "p-1",
    };
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "db_load") return [own, foreign];
      if (cmd === "people_list")
        return [
          { id: "", name: "我", isSelf: true },
          { id: "p-1", name: "张三", isSelf: false },
        ];
      if (cmd === "tag_similar_pairs") return [];
      return defaultInvokeImpl(cmd);
    });
    render(<App />);
    const nav = screen.getByRole("navigation", { name: "主导航" });
    await user.click(within(nav).getByRole("button", { name: "任务" }));
    expect(await screen.findByText("我的任务")).toBeInTheDocument();
    expect(screen.queryByText("他人任务")).toBeNull();

    await user.click(within(nav).getByRole("button", { name: "图谱" }));
    const stats = await screen.findByTestId("graph-stats");
    await waitFor(() => {
      expect(stats.textContent).toContain("2 任务");
      expect(stats.textContent).toContain("2 成员");
    });
    fireEvent.click(screen.getByText("按成员"));
    await waitFor(() => {
      const legend = screen.getByTestId("graph-legend");
      expect(within(legend).getByText("张三")).toBeInTheDocument();
    });
  });
});
