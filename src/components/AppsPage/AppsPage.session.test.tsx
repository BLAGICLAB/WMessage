import { beforeEach, describe, expect, it, vi } from "vitest";
import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { App, AppRunResult } from "../../lib/apps";
import {
  APPS,
  ExternalPipHarness,
  PipHarness,
  RUN_RESULT,
  SESSION_APP,
  askMock,
  emitSession,
  invokeMock,
  listenMock,
  mockSessionBackend,
  openApp,
  renderAppsPage,
  resetAppsPageMocks,
  routeInvoke,
} from "./appsPageTestMocks";

vi.mock("@tauri-apps/api/core", () => ({
  invoke: (...args: unknown[]) => invokeMock(...args),
}));

vi.mock("@tauri-apps/api/event", () => ({
  listen: (...args: unknown[]) => listenMock(...args),
}));

vi.mock("@tauri-apps/plugin-dialog", () => ({
  ask: (...args: unknown[]) => askMock(...(args as [])),
}));

beforeEach(resetAppsPageMocks);

describe("AppsPage 会话与画中画", () => {
  it("会话程序：ui 事件渲染界面，action 回传 payload，closed 后 UI 置终态", async () => {
    const user = userEvent.setup();
    let resolveRun!: (r: AppRunResult) => void;
    const runPromise = new Promise<AppRunResult>((res) => {
      resolveRun = res;
    });
    mockSessionBackend(() => runPromise);
    renderAppsPage();
    await openApp(user, "答题小游戏");
    await waitFor(() =>
      expect(listenMock).toHaveBeenCalledWith(
        "apps-session",
        expect.any(Function),
      ),
    );
    await user.click(screen.getByRole("button", { name: "运行" }));
    expect(await screen.findByText("会话启动中…")).toBeInTheDocument();

    emitSession({
      kind: "ui",
      appId: "quiz",
      runId: 42,
      nodes: [
        { type: "text", text: "第 1 题：2+2=?" },
        { type: "input", id: "answer", label: "答案", kind: "text" },
        {
          type: "button",
          id: "submit",
          action: "submit",
          label: "提交",
          primary: true,
        },
      ],
    });
    expect(await screen.findByText("第 1 题：2+2=?")).toBeInTheDocument();
    await user.type(screen.getByLabelText("答案"), "4");
    await user.click(screen.getByRole("button", { name: "提交" }));
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("apps_session_action", {
        args: { runId: 42, action: "submit", payload: { answer: "4" } },
      }),
    );

    emitSession({
      kind: "closed",
      appId: "quiz",
      runId: 42,
      status: "ok",
    });
    expect(await screen.findByRole("status")).toHaveTextContent(
      "会话已结束（完成）",
    );
    expect(screen.getByLabelText("答案")).toBeDisabled();
    expect(screen.getByRole("button", { name: "提交" })).toBeDisabled();
    // 已结束的 run 再收到迟到的 ui 不改回进行中
    emitSession({
      kind: "ui",
      appId: "quiz",
      runId: 42,
      nodes: [{ type: "text", text: "迟到界面" }],
    });
    expect(screen.queryByText("迟到界面")).not.toBeInTheDocument();
    expect(screen.getByRole("status")).toHaveTextContent("会话已结束（完成）");

    await act(async () => {
      resolveRun({
        ...RUN_RESULT,
        runId: 42,
        appId: "quiz",
        resultJson: { summary: "答对 1 题", score: 1 },
        summary: "答对 1 题",
      });
    });
    expect(
      await screen.findByText("「答题小游戏」运行完成"),
    ).toBeInTheDocument();
  });

  it("会话中停止：调 apps_session_cancel，停止后界面置「已停止」终态", async () => {
    const user = userEvent.setup();
    let rejectRun!: (e: unknown) => void;
    const runPromise = new Promise<AppRunResult>((_res, rej) => {
      rejectRun = rej;
    });
    mockSessionBackend(() => runPromise);
    renderAppsPage();
    await openApp(user, "答题小游戏");
    await waitFor(() =>
      expect(listenMock).toHaveBeenCalledWith(
        "apps-session",
        expect.any(Function),
      ),
    );
    await user.click(screen.getByRole("button", { name: "运行" }));
    emitSession({
      kind: "ui",
      appId: "quiz",
      runId: 43,
      nodes: [{ type: "button", id: "next", label: "下一步" }],
    });
    expect(
      await screen.findByRole("button", { name: "下一步" }),
    ).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "停止会话" }));
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("apps_session_cancel", {
        appId: "quiz",
        runId: 43,
      }),
    );
    emitSession({
      kind: "closed",
      appId: "quiz",
      runId: 43,
      status: "stopped",
    });
    expect(await screen.findByRole("status")).toHaveTextContent(
      "会话已结束（已停止）",
    );
    expect(screen.getByRole("button", { name: "下一步" })).toBeDisabled();
    await act(async () => {
      rejectRun({
        code: "DOMAIN_RULE",
        message: "[apps] 已停止",
        recoverable: false,
      });
    });
    await waitFor(() =>
      expect(screen.queryByText("会话启动中…")).not.toBeInTheDocument(),
    );
  });

  it("离开工作台时取消在途会话（runId 为空取消该程序全部）", async () => {
    const user = userEvent.setup();
    let rejectRun!: (e: unknown) => void;
    const runPromise = new Promise<AppRunResult>((_res, rej) => {
      rejectRun = rej;
    });
    mockSessionBackend(() => runPromise);
    renderAppsPage();
    await openApp(user, "答题小游戏");
    await waitFor(() =>
      expect(listenMock).toHaveBeenCalledWith(
        "apps-session",
        expect.any(Function),
      ),
    );
    await user.click(screen.getByRole("button", { name: "运行" }));
    emitSession({
      kind: "ui",
      appId: "quiz",
      runId: 44,
      nodes: [{ type: "text", text: "会话进行中" }],
    });
    expect(await screen.findByText("会话进行中")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "返回程序库" }));
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("apps_session_cancel", {
        appId: "quiz",
        runId: null,
      }),
    );
    expect(await screen.findByText("工资单匹配")).toBeInTheDocument();
    await act(async () => {
      rejectRun({
        code: "DOMAIN_RULE",
        message: "[apps] 已停止",
        recoverable: false,
      });
    });
  });

  it("会话收进画中画：返回程序库、小窗可交互并随事件更新", async () => {
    const user = userEvent.setup();
    let resolveRun!: (r: AppRunResult) => void;
    const runPromise = new Promise<AppRunResult>((res) => {
      resolveRun = res;
    });
    mockSessionBackend(() => runPromise);
    renderAppsPage();
    await openApp(user, "答题小游戏");
    await user.click(screen.getByRole("button", { name: "运行" }));
    expect(await screen.findByText("会话启动中…")).toBeInTheDocument();
    emitSession({
      kind: "ui",
      appId: "quiz",
      runId: 42,
      nodes: [
        { type: "text", text: "第 1 题：2+2=?" },
        { type: "input", id: "answer", label: "答案", kind: "text" },
        {
          type: "button",
          id: "submit",
          action: "submit",
          label: "提交",
          primary: true,
        },
      ],
    });
    expect(await screen.findByText("第 1 题：2+2=?")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "画中画" }));

    expect(await screen.findByText("工资单匹配")).toBeInTheDocument();
    expect(screen.queryByText("返回程序库")).not.toBeInTheDocument();
    const pip = await screen.findByRole("complementary", {
      name: "画中画：答题小游戏",
    });
    expect(within(pip).getByText("第 1 题：2+2=?")).toBeInTheDocument();
    expect(within(pip).getByText("会话 #42")).toBeInTheDocument();

    await user.type(within(pip).getByLabelText("答案"), "4");
    await user.click(within(pip).getByRole("button", { name: "提交" }));
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("apps_session_action", {
        args: { runId: 42, action: "submit", payload: { answer: "4" } },
      }),
    );

    emitSession({
      kind: "ui",
      appId: "quiz",
      runId: 42,
      nodes: [{ type: "text", text: "第 2 题：3+3=?" }],
    });
    expect(
      await within(pip).findByText("第 2 题：3+3=?"),
    ).toBeInTheDocument();

    emitSession({ kind: "closed", appId: "quiz", runId: 42, status: "ok" });
    expect(await within(pip).findByRole("status")).toHaveTextContent(
      "会话已结束（完成）",
    );

    await act(async () => {
      resolveRun({ ...RUN_RESULT, runId: 42, appId: "quiz", resultJson: null });
    });
  });

  it("会话启动中也可收进画中画，首个 ui 到达后小窗渲染界面", async () => {
    const user = userEvent.setup();
    const runPromise = new Promise<AppRunResult>(() => {});
    mockSessionBackend(() => runPromise);
    renderAppsPage();
    await openApp(user, "答题小游戏");
    await user.click(screen.getByRole("button", { name: "运行" }));
    expect(await screen.findByText("会话启动中…")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "画中画" }));
    const pip = await screen.findByRole("complementary", {
      name: "画中画：答题小游戏",
    });
    expect(within(pip).getAllByText("会话启动中…").length).toBeGreaterThan(0);
    emitSession({
      kind: "ui",
      appId: "quiz",
      runId: 47,
      nodes: [{ type: "text", text: "第 1 题" }],
    });
    expect(await within(pip).findByText("第 1 题")).toBeInTheDocument();
    expect(within(pip).getByText("会话 #47")).toBeInTheDocument();
  });

  it("画中画跨页保活：程序页卸载不取消会话，关闭小窗时停止会话", async () => {
    const user = userEvent.setup();
    let rejectRun!: (e: unknown) => void;
    const runPromise = new Promise<AppRunResult>((_res, rej) => {
      rejectRun = rej;
    });
    mockSessionBackend(() => runPromise);
    const alertSpy = vi.spyOn(window, "alert").mockImplementation(() => {});
    const { rerender } = render(<PipHarness showPage />);
    await openApp(user, "答题小游戏");
    await user.click(screen.getByRole("button", { name: "运行" }));
    expect(await screen.findByText("会话启动中…")).toBeInTheDocument();
    emitSession({
      kind: "ui",
      appId: "quiz",
      runId: 45,
      nodes: [{ type: "text", text: "第 1 题" }],
    });
    expect(await screen.findByText("第 1 题")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "画中画" }));
    const pip = await screen.findByRole("complementary", {
      name: "画中画：答题小游戏",
    });

    // 切去别的页面：程序页卸载，但在途会话不取消
    rerender(<PipHarness showPage={false} />);
    expect(
      invokeMock.mock.calls.filter((c) => c[0] === "apps_session_cancel"),
    ).toHaveLength(0);
    emitSession({
      kind: "ui",
      appId: "quiz",
      runId: 45,
      nodes: [{ type: "text", text: "跨页更新" }],
    });
    expect(await within(pip).findByText("跨页更新")).toBeInTheDocument();

    await user.click(
      within(pip).getByRole("button", { name: "停止会话并关闭" }),
    );
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("apps_session_cancel", {
        appId: "quiz",
        runId: 45,
      }),
    );
    expect(screen.queryByRole("complementary", { name: /^画中画：/ })).not.toBeInTheDocument();
    await act(async () => {
      rejectRun({
        code: "DOMAIN_RULE",
        message: "[apps] 已停止",
        recoverable: false,
      });
    });
    expect(alertSpy).not.toHaveBeenCalled();
  });

  it("画中画「返回工作台」：收起小窗并打开原程序，不取消会话", async () => {
    const user = userEvent.setup();
    const onOpenApps = vi.fn();
    let resolveRun!: (r: AppRunResult) => void;
    const runPromise = new Promise<AppRunResult>((res) => {
      resolveRun = res;
    });
    mockSessionBackend(() => runPromise);
    renderAppsPage(onOpenApps);
    await openApp(user, "答题小游戏");
    await user.click(screen.getByRole("button", { name: "运行" }));
    expect(await screen.findByText("会话启动中…")).toBeInTheDocument();
    emitSession({
      kind: "ui",
      appId: "quiz",
      runId: 46,
      nodes: [{ type: "text", text: "进行中的一局" }],
    });
    expect(await screen.findByText("进行中的一局")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "画中画" }));
    const pip = await screen.findByRole("complementary", {
      name: "画中画：答题小游戏",
    });
    await user.click(within(pip).getByRole("button", { name: "返回工作台" }));

    expect(onOpenApps).toHaveBeenCalledWith("quiz");
    expect(screen.queryByRole("complementary", { name: /^画中画：/ })).not.toBeInTheDocument();
    expect(await screen.findByText("返回程序库")).toBeInTheDocument();
    expect(await screen.findByText("「答题小游戏」会话")).toBeInTheDocument();
    expect(screen.getByText("进行中的一局")).toBeInTheDocument();
    expect(screen.getByText("进行中")).toBeInTheDocument();
    expect(
      invokeMock.mock.calls.some((c) => c[0] === "apps_session_cancel"),
    ).toBe(false);
    await act(async () => {
      resolveRun({ ...RUN_RESULT, runId: 46, appId: "quiz", resultJson: null });
    });
    expect(
      await screen.findByText("「答题小游戏」运行完成"),
    ).toBeInTheDocument();
  });

  it("从程序库打开画中画中的程序：小窗收起由工作台接管，不取消会话", async () => {
    const user = userEvent.setup();
    const runPromise = new Promise<AppRunResult>(() => {});
    mockSessionBackend(() => runPromise);
    renderAppsPage();
    await openApp(user, "答题小游戏");
    await user.click(screen.getByRole("button", { name: "运行" }));
    expect(await screen.findByText("会话启动中…")).toBeInTheDocument();
    emitSession({
      kind: "ui",
      appId: "quiz",
      runId: 48,
      nodes: [{ type: "text", text: "对局中" }],
    });
    expect(await screen.findByText("对局中")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "画中画" }));
    await screen.findByRole("complementary", {
      name: "画中画：答题小游戏",
    });
    expect(await screen.findByText("工资单匹配")).toBeInTheDocument();
    await openApp(user, "答题小游戏");
    expect(screen.queryByRole("complementary", { name: /^画中画：/ })).not.toBeInTheDocument();
    expect(await screen.findByText("「答题小游戏」会话")).toBeInTheDocument();
    expect(screen.getByText("对局中")).toBeInTheDocument();
    expect(
      invokeMock.mock.calls.some((c) => c[0] === "apps_session_cancel"),
    ).toBe(false);
  });

  it("归档画中画中的程序：取消会话并关闭小窗", async () => {
    const user = userEvent.setup();
    const runPromise = new Promise<AppRunResult>(() => {});
    mockSessionBackend(() => runPromise);
    renderAppsPage();
    await openApp(user, "答题小游戏");
    await user.click(screen.getByRole("button", { name: "运行" }));
    expect(await screen.findByText("会话启动中…")).toBeInTheDocument();
    emitSession({
      kind: "ui",
      appId: "quiz",
      runId: 49,
      nodes: [{ type: "text", text: "对局中" }],
    });
    expect(await screen.findByText("对局中")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "画中画" }));
    await screen.findByRole("complementary", {
      name: "画中画：答题小游戏",
    });
    expect(await screen.findByText("工资单匹配")).toBeInTheDocument();
    const titles = await screen.findAllByText("答题小游戏");
    const card = titles
      .map((t) => t.closest(".nm-card"))
      .find((c) =>
        c
          ? within(c as HTMLElement).queryByRole("button", {
              name: "归档程序：答题小游戏",
            })
          : null,
      );
    if (!card) throw new Error("找不到「答题小游戏」的程序卡");
    await user.click(
      within(card as HTMLElement).getByRole("button", {
        name: "归档程序：答题小游戏",
      }),
    );
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("apps_session_cancel", {
        appId: "quiz",
        runId: null,
      }),
    );
    await waitFor(() =>
      expect(screen.queryByRole("complementary", { name: /^画中画：/ })).not.toBeInTheDocument(),
    );
  });

  it("卸载清理尊重画中画归属：已入小窗的会话即使引用未清也不被误杀", async () => {
    const user = userEvent.setup();
    const runPromise = new Promise<AppRunResult>(() => {});
    mockSessionBackend(() => runPromise);
    const { rerender } = render(<ExternalPipHarness showPage />);
    await openApp(user, "答题小游戏");
    await user.click(screen.getByRole("button", { name: "运行" }));
    expect(await screen.findByText("会话启动中…")).toBeInTheDocument();
    emitSession({ kind: "ui", appId: "quiz", runId: 61, nodes: [{ type: "text", text: "守卫用例" }] });
    expect(await screen.findByText("守卫用例")).toBeInTheDocument();
    // 外部入口先开画中画：此时工作台仍在、页面 refs 仍指向 quiz
    await user.click(screen.getByRole("button", { name: "外部收进画中画" }));
    await screen.findByRole("complementary", { name: "画中画：答题小游戏" });
    // 程序页卸载：卸载清理必须认「已入画中画」，不能误杀该会话
    rerender(<ExternalPipHarness showPage={false} />);
    expect(invokeMock.mock.calls.some((c) => c[0] === "apps_session_cancel")).toBe(false);
  });

  it("未收进画中画时卸载程序页仍会取消在途会话", async () => {
    const user = userEvent.setup();
    const runPromise = new Promise<AppRunResult>(() => {});
    mockSessionBackend(() => runPromise);
    const { rerender } = render(<PipHarness showPage />);
    await openApp(user, "答题小游戏");
    await user.click(screen.getByRole("button", { name: "运行" }));
    expect(await screen.findByText("会话启动中…")).toBeInTheDocument();
    emitSession({
      kind: "ui",
      appId: "quiz",
      runId: 52,
      nodes: [{ type: "text", text: "未收进小窗" }],
    });
    expect(await screen.findByText("未收进小窗")).toBeInTheDocument();
    rerender(<PipHarness showPage={false} />);
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("apps_session_cancel", {
        appId: "quiz",
        runId: null,
      }),
    );
  });

  it("换一个程序进画中画时停掉上一个会话（单窗）", async () => {
    const user = userEvent.setup();
    const runPromise = new Promise<AppRunResult>(() => {});
    const quiz2: App = {
      ...SESSION_APP,
      id: "quiz2",
      name: "猜数字",
      icon: "🎲",
    };
    invokeMock.mockImplementation(
      (cmd: string, args?: Record<string, unknown>) => {
        const a = args ?? {};
        switch (cmd) {
          case "apps_list_active":
            return Promise.resolve([...APPS, SESSION_APP, quiz2]);
          case "apps_list_archived":
            return Promise.resolve([]);
          case "apps_runs_list":
          case "apps_versions_list":
            return Promise.resolve([]);
          case "apps_run":
            return runPromise;
          case "apps_session_cancel":
            return Promise.resolve(1);
          default:
            return routeInvoke(cmd, a);
        }
      },
    );
    renderAppsPage();
    await openApp(user, "答题小游戏");
    await user.click(screen.getByRole("button", { name: "运行" }));
    expect(await screen.findByText("会话启动中…")).toBeInTheDocument();
    emitSession({
      kind: "ui",
      appId: "quiz",
      runId: 50,
      nodes: [{ type: "text", text: "旧游戏" }],
    });
    expect(await screen.findByText("旧游戏")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "画中画" }));
    await screen.findByRole("complementary", {
      name: "画中画：答题小游戏",
    });

    await openApp(user, "猜数字");
    await user.click(screen.getByRole("button", { name: "运行" }));
    expect(await screen.findByText("会话启动中…")).toBeInTheDocument();
    emitSession({
      kind: "ui",
      appId: "quiz2",
      runId: 51,
      nodes: [{ type: "text", text: "新游戏" }],
    });
    expect(await screen.findByText("新游戏")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "画中画" }));
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("apps_session_cancel", {
        appId: "quiz",
        runId: null,
      }),
    );
    const pip = await screen.findByRole("complementary", {
      name: "画中画：猜数字",
    });
    expect(within(pip).getByText("新游戏")).toBeInTheDocument();
  });
});
