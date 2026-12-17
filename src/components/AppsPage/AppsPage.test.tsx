import { describe, it, expect, vi, beforeEach } from "vitest";
import { useState } from "react";
import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { AppsPage } from "./AppsPage";
import { AppsSessionProvider, useAppsSession } from "./AppsSessionContext";
import { AppPipWindow } from "./AppPipWindow";
import type { App, AppRun, AppRunResult } from "../../lib/apps";

const invokeMock = vi.fn();
vi.mock("@tauri-apps/api/core", () => ({
  invoke: (...args: unknown[]) => invokeMock(...args),
}));

const listenMock = vi.fn();
vi.mock("@tauri-apps/api/event", () => ({
  listen: (...args: unknown[]) => listenMock(...args),
}));

// 归档走 useConfirm → Tauri 原生弹窗：mock 成「直接确认」
const askMock = vi.fn(async () => true);
vi.mock("@tauri-apps/plugin-dialog", () => ({
  ask: (...args: unknown[]) => askMock(...(args as [])),
}));

const hourAgo = Date.now() - 3_600_000;

const APPS: App[] = [
  {
    id: "wage-match",
    name: "工资单匹配",
    description: "把银行流水和工资表对上",
    icon: "💰",
    inputSchema: '{"kind":"folder"}',
    scriptPath: "app.py",
    manual: "",
    status: "enabled",
    enabledAt: 1,
    createdAt: 1,
    updatedAt: 1,
    timeoutSecs: null,
    runtime: "batch",
  },
  {
    id: "daily-report",
    name: "日报汇总",
    description: "",
    icon: "",
    inputSchema:
      '{"kind":"form","fields":[{"key":"k1","label":"字段1","type":"text"}]}',
    scriptPath: "app.py",
    manual: "",
    status: "enabled",
    enabledAt: 1,
    createdAt: 1,
    updatedAt: 2,
    // 声明了单次运行时长（转写长录音这类活）→ 卡上要看得见
    timeoutSecs: 1800,
    runtime: "batch",
  },
  {
    id: "ai-draft",
    name: "竞品截图归档",
    description: "AI 开发中的草稿",
    icon: "📷",
    inputSchema: '{"kind":"folder"}',
    scriptPath: "app.py",
    manual: "",
    status: "draft",
    enabledAt: null,
    createdAt: 1,
    updatedAt: 3,
    timeoutSecs: null,
    runtime: "batch",
  },
];

const RUN_OK: AppRun = {
  id: 1,
  appId: "wage-match",
  startedAt: hourAgo,
  finishedAt: hourAgo + 1200,
  durationMs: 1200,
  status: "ok",
  summary: "匹配 32 行",
  kind: "batch",
};

/** 被时长上限砍掉的一次运行：状态是 timeout，文案说清是被砍而不是没起来 */
const RUN_TIMEOUT: AppRun = {
  id: 2,
  appId: "wage-match",
  startedAt: hourAgo,
  finishedAt: hourAgo + 1_800_000,
  durationMs: 1_800_000,
  status: "timeout",
  summary: "执行超时（1800s）已强制终止",
  kind: "batch",
};

const RUN_RESULT: AppRunResult = {
  runId: 9,
  appId: "wage-match",
  outputDir: "/data/apps/wage-match/output/9/",
  resultJson: null,
  summary: "匹配 32 行",
  stdout: "",
  stderr: "",
  exitCode: 0,
  truncated: false,
  durationMs: 1200,
};

const ARCHIVED: App[] = [
  {
    id: "old-tool",
    name: "旧工具",
    description: "上季度用的，现在不用了",
    icon: "🗄",
    inputSchema: '{"kind":"folder"}',
    scriptPath: "app.py",
    manual: "",
    status: "archived",
    enabledAt: 1,
    createdAt: 1,
    updatedAt: 1,
    timeoutSecs: null,
    runtime: "batch",
  },
];

function routeInvoke(cmd: string, args: Record<string, unknown>) {
  switch (cmd) {
    case "apps_list_active":
      return Promise.resolve(APPS);
    case "apps_list_archived":
      return Promise.resolve(ARCHIVED);
    case "apps_runs_list":
      return Promise.resolve(args.appId === "wage-match" ? [RUN_OK] : []);
    case "apps_versions_list":
      return Promise.resolve(
        args.appId === "wage-match"
          ? [
              {
                id: 2,
                appId: "wage-match",
                version: 2,
                name: "工资单匹配",
                icon: "💰",
                source: "update",
                createdAt: hourAgo,
              },
              {
                id: 1,
                appId: "wage-match",
                version: 1,
                name: "工资单匹配",
                icon: "💰",
                source: "create",
                createdAt: hourAgo - 86_400_000,
              },
            ]
          : [],
      );
    case "apps_run":
      return Promise.resolve(RUN_RESULT);
    // 文件夹模式的运行前两步：清空 input/ → 选文件 → 复制进去
    case "apps_clear_input":
      return Promise.resolve(2);
    case "pick_files_dialog":
      return Promise.resolve(["/Users/t/Desktop/本月.xlsx"]);
    case "apps_import_inputs":
      return Promise.resolve(["本月.xlsx"]);
    default:
      return Promise.resolve(null);
  }
}

beforeEach(() => {
  invokeMock.mockReset();
  listenMock.mockReset();
  listenMock.mockResolvedValue(vi.fn());
  askMock.mockClear();
  askMock.mockResolvedValue(true);
  invokeMock.mockImplementation(
    (cmd: string, args?: Record<string, unknown>) =>
      routeInvoke(cmd, args ?? {}),
  );
});

/** 从程序库点某张卡的「打开」进入工作台 */
async function openApp(
  user: ReturnType<typeof userEvent.setup>,
  name: string,
) {
  const titles = await screen.findAllByText(name);
  const card = titles
    .map((t) => t.closest(".nm-card"))
    .find(
      (c) =>
        c &&
        within(c as HTMLElement).queryByRole("button", { name: "打开" }),
    );
  if (!card) throw new Error(`找不到「${name}」的程序卡`);
  await user.click(
    within(card as HTMLElement).getByRole("button", { name: "打开" }),
  );
}

const SESSION_APP: App = {
  id: "quiz",
  name: "答题小游戏",
  description: "多轮会话",
  icon: "🎯",
  inputSchema: '{"kind":"form","fields":[]}',
  scriptPath: "app.py",
  manual: "",
  status: "enabled",
  enabledAt: 1,
  createdAt: 1,
  updatedAt: 4,
  timeoutSecs: null,
  runtime: "session",
};

type SessionListener = (e: { payload: unknown }) => void;

function getSessionListener(): SessionListener {
  const call = listenMock.mock.calls.find((c) => c[0] === "apps-session");
  if (!call) throw new Error("未订阅 apps-session 事件");
  return call[1] as SessionListener;
}

function emitSession(payload: unknown) {
  act(() => {
    getSessionListener()({ payload });
  });
}

function mockSessionBackend(run: () => Promise<AppRunResult>) {
  invokeMock.mockImplementation((cmd: string, args?: Record<string, unknown>) => {
    const a = args ?? {};
    switch (cmd) {
      case "apps_list_active":
        return Promise.resolve([...APPS, SESSION_APP]);
      case "apps_list_archived":
        return Promise.resolve([]);
      case "apps_runs_list":
      case "apps_versions_list":
        return Promise.resolve([]);
      case "apps_run":
        return run();
      case "apps_session_cancel":
        return Promise.resolve(1);
      default:
        return routeInvoke(cmd, a);
    }
  });
}

/** 程序页 + 会话 Provider + 画中画小窗（与 App 壳同构的聚焦/渲染单元） */
function PipHost({
  onOpenApps,
}: {
  onOpenApps?: (appId: string) => void;
}) {
  const [focus, setFocus] = useState<{ appId: string; nonce: number } | null>(
    null,
  );
  return (
    <AppsSessionProvider>
      <AppsPage key={focus?.nonce ?? 0} initialAppId={focus?.appId ?? null} />
      <AppPipWindow
        onOpenApp={(appId) => {
          onOpenApps?.(appId);
          setFocus((prev) => ({
            appId,
            nonce: (prev?.nonce ?? 0) + 1,
          }));
        }}
      />
    </AppsSessionProvider>
  );
}

function renderAppsPage(onOpenApps?: (appId: string) => void) {
  return render(<PipHost onOpenApps={onOpenApps} />);
}

/** 可卸载程序页的宿主：验证切去别的页面时画中画会话保活 */
function PipHarness({ showPage }: { showPage: boolean }) {
  return (
    <AppsSessionProvider>
      {showPage ? <AppsPage /> : null}
      <AppPipWindow onOpenApp={vi.fn()} />
    </AppsSessionProvider>
  );
}

/** 外部入口（非程序页按钮）先开会话画中画：用来直接钉住卸载清理的 isPipped 守卫 */
function ExternalPipOpener() {
  const { openPip } = useAppsSession();
  const target = { appId: "quiz", name: "答题小游戏", icon: "🎯" };
  return (
    <button type="button" onClick={() => openPip(target)}>
      外部收进画中画
    </button>
  );
}

function ExternalPipHarness({ showPage }: { showPage: boolean }) {
  return (
    <AppsSessionProvider>
      {showPage ? <AppsPage /> : null}
      <ExternalPipOpener />
      <AppPipWindow onOpenApp={vi.fn()} />
    </AppsSessionProvider>
  );
}

describe("AppsPage", () => {
  it("列表渲染：卡片名/输入模式徽章/上次运行状态线/草稿徽章", async () => {
    renderAppsPage();
    expect(await screen.findByText("工资单匹配")).toBeInTheDocument();
    expect(screen.getByText("日报汇总")).toBeInTheDocument();
    // wage-match 有成功记录（1 小时前）；daily-report / ai-draft 无记录 → 尚未运行
    expect(screen.getByText("上次成功 · 1 小时前")).toBeInTheDocument();
    expect(screen.getAllByText("尚未运行")).toHaveLength(2);
    expect(screen.getAllByText("文件夹")).toHaveLength(2);
    expect(screen.getByText("表单")).toBeInTheDocument();
    // draft 程序带「草稿」徽章（M2 草稿可试跑）
    expect(screen.getByText("草稿")).toBeInTheDocument();
    // 头部计数徽章
    expect(screen.getByText("3 个")).toBeInTheDocument();
  });

  it("草稿卡有「上架」按钮（已启用卡没有）：确认后调 apps_publish，上架后徽章消失", async () => {
    const user = userEvent.setup();
    let apps = APPS;
    invokeMock.mockImplementation((cmd: string, args?: Record<string, unknown>) => {
      if (cmd === "apps_publish") {
        apps = apps.map((a) =>
          a.id === args?.id
            ? { ...a, status: "enabled", enabledAt: 123 }
            : a,
        );
        return Promise.resolve(apps.find((a) => a.id === args?.id));
      }
      if (cmd === "apps_list_active") return Promise.resolve(apps);
      return routeInvoke(cmd, args ?? {});
    });
    renderAppsPage();
    await screen.findByText("竞品截图归档");
    // 只有草稿卡有「上架」；两张已启用卡没有
    expect(screen.getAllByRole("button", { name: /^上架$/u })).toHaveLength(1);
    // 草稿还没有成功运行记录 → 确认文案里如实提示（但不拦上架）
    await user.click(screen.getByRole("button", { name: /^上架$/u }));
    expect(askMock).toHaveBeenCalled();
    const confirmText = JSON.stringify(askMock.mock.calls[0]);
    expect(confirmText).toContain("还没有成功运行记录");
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("apps_publish", {
        id: "ai-draft",
      }),
    );
    // 上架后重拉列表：草稿徽章与上架按钮都消失
    await waitFor(() =>
      expect(screen.queryByText("草稿")).not.toBeInTheDocument(),
    );
    expect(
      screen.queryByRole("button", { name: /^上架$/u }),
    ).not.toBeInTheDocument();
  });

  it("草稿已有成功运行记录时，上架确认不再提示先试跑", async () => {
    const user = userEvent.setup();
    invokeMock.mockImplementation((cmd: string, args?: Record<string, unknown>) => {
      if (cmd === "apps_runs_list") {
        if (args?.appId === "ai-draft") return Promise.resolve([RUN_OK]);
        return routeInvoke(cmd, args ?? {});
      }
      return routeInvoke(cmd, args ?? {});
    });
    renderAppsPage();
    await screen.findByText("竞品截图归档");
    // 等每条卡的上次运行查询落地（ai-draft 也有成功记录了）
    await waitFor(() =>
      expect(screen.getAllByText(/上次成功/)).toHaveLength(2),
    );
    await user.click(screen.getByRole("button", { name: /^上架$/u }));
    expect(askMock).toHaveBeenCalled();
    const confirmText = JSON.stringify(askMock.mock.calls[0]);
    expect(confirmText).not.toContain("还没有成功运行记录");
  });

  it("取消上架确认就不发 apps_publish", async () => {
    const user = userEvent.setup();
    askMock.mockResolvedValue(false);
    renderAppsPage();
    await screen.findByText("竞品截图归档");
    await user.click(screen.getByRole("button", { name: /^上架$/u }));
    expect(askMock).toHaveBeenCalled();
    expect(invokeMock).not.toHaveBeenCalledWith(
      "apps_publish",
      expect.anything(),
    );
  });

  it("打开工作台点「运行」调 apps_run，结果画布显示完成（含耗时与摘要）", async () => {
    const user = userEvent.setup();
    renderAppsPage();
    await openApp(user, "工资单匹配");
    await user.click(screen.getByRole("button", { name: "运行" }));
    const heading = await screen.findByText("「工资单匹配」运行完成");
    const canvas = heading.closest("section") as HTMLElement;
    expect(canvas).not.toBeNull();
    expect(within(canvas).getByText("1.2s")).toBeInTheDocument();
    expect(within(canvas).getByText("匹配 32 行")).toBeInTheDocument();
    expect(invokeMock).toHaveBeenCalledWith("apps_run", expect.anything());
  });

  it("文件夹模式点运行：先清空 input/ → 选文件 → 导入 → 才运行", async () => {
    const user = userEvent.setup();
    renderAppsPage();
    await openApp(user, "工资单匹配");
    await user.click(screen.getByRole("button", { name: "运行" }));
    expect(await screen.findByText("「工资单匹配」运行完成")).toBeInTheDocument();
    const order = invokeMock.mock.calls.map((c) => c[0] as string);
    const at = (name: string) => order.indexOf(name);
    expect(at("apps_clear_input")).toBeGreaterThanOrEqual(0);
    expect(at("pick_files_dialog")).toBeGreaterThan(at("apps_clear_input"));
    expect(at("apps_import_inputs")).toBeGreaterThan(at("pick_files_dialog"));
    expect(at("apps_run")).toBeGreaterThan(at("apps_import_inputs"));
    // 只选文件：不给文件夹入口
    expect(invokeMock).toHaveBeenCalledWith("pick_files_dialog", {
      directory: false,
    });
    expect(invokeMock).toHaveBeenCalledWith("apps_import_inputs", {
      args: { id: "wage-match", paths: ["/Users/t/Desktop/本月.xlsx"] },
    });
  });

  it("取消选文件：input/ 已清空，不运行并把这件事说清", async () => {
    const user = userEvent.setup();
    invokeMock.mockImplementation((cmd: string, args: Record<string, unknown>) => {
      if (cmd === "pick_files_dialog") return Promise.resolve([]);
      return routeInvoke(cmd, args);
    });
    renderAppsPage();
    await openApp(user, "工资单匹配");
    await user.click(screen.getByRole("button", { name: "运行" }));
    expect(
      await screen.findByText(/没有选择文件，本次未运行/),
    ).toBeInTheDocument();
    expect(invokeMock).toHaveBeenCalledWith(
      "apps_clear_input",
      expect.anything(),
    );
    expect(invokeMock).not.toHaveBeenCalledWith("apps_run", expect.anything());
    expect(invokeMock).not.toHaveBeenCalledWith(
      "apps_import_inputs",
      expect.anything(),
    );
  });

  it("表单模式不碰 input/：在工作台直接运行，空可选字段不写入 params", async () => {
    const user = userEvent.setup();
    renderAppsPage();
    await openApp(user, "日报汇总");
    await user.click(screen.getByRole("button", { name: "运行" }));
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("apps_run", {
        args: { id: "daily-report", params: "{}", timeoutSecs: null },
      }),
    );
    expect(invokeMock).not.toHaveBeenCalledWith(
      "apps_clear_input",
      expect.anything(),
    );
    expect(invokeMock).not.toHaveBeenCalledWith(
      "pick_files_dialog",
      expect.anything(),
    );
  });

  it("工作台右栏固定显示运行历史与版本页签", async () => {
    const user = userEvent.setup();
    renderAppsPage();
    await openApp(user, "工资单匹配");
    expect(await screen.findByText("匹配 32 行")).toBeInTheDocument();
    // 历史行时间走 MM-DD HH:mm
    expect(screen.getByText(/\d{2}-\d{2} \d{2}:\d{2}/)).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "版本" })).toBeInTheDocument();
  });

  it("超时的运行：历史里如实显示被砍，不说成「启动失败」，状态点不是红的", async () => {
    const user = userEvent.setup();
    invokeMock.mockImplementation((cmd: string, args: Record<string, unknown>) => {
      if (cmd === "apps_runs_list") {
        return Promise.resolve(
          args.appId === "wage-match" ? [RUN_TIMEOUT, RUN_OK] : [],
        );
      }
      return routeInvoke(cmd, args);
    });
    renderAppsPage();
    await openApp(user, "工资单匹配");
    const summary = await screen.findByText("执行超时（1800s）已强制终止");
    expect(summary).toBeInTheDocument();
    expect(screen.queryByText(/启动失败/)).not.toBeInTheDocument();
    // 超时行的状态点走中性色（不是错误红）
    const dot = summary.parentElement?.querySelector("span[aria-hidden]");
    expect(dot?.className).toContain("bg-[var(--t5)]");
    expect(dot?.className).not.toContain("bg-[var(--danger)]");
  });

  it("版本页签：列出快照，最新版无回滚钮、旧版可回滚", async () => {
    const user = userEvent.setup();
    renderAppsPage();
    await openApp(user, "工资单匹配");
    await user.click(await screen.findByRole("button", { name: "版本" }));
    expect(await screen.findByText("v2")).toBeInTheDocument();
    expect(screen.getByText("v1")).toBeInTheDocument();
    expect(screen.getByText("创建")).toBeInTheDocument();
    // 最新版（v2）就是当前内容不提供回滚；v1 有一个回滚钮
    expect(screen.getAllByRole("button", { name: "回滚" })).toHaveLength(1);
  });

  it("无程序时空态引导上架（头部 CTA + 空态行动钮）", async () => {
    invokeMock.mockImplementation(() => Promise.resolve([]));
    renderAppsPage();
    expect(await screen.findByText("还没有程序")).toBeInTheDocument();
    expect(
      screen.getAllByRole("button", { name: "上架程序" }),
    ).toHaveLength(2);
  });

  it("上架弹窗：填表提交 apps_create", async () => {
    renderAppsPage();
    await screen.findByText("工资单匹配");
    await userEvent.click(screen.getAllByRole("button", { name: "上架程序" })[0]);
    const dialog = await screen.findByRole("dialog", { name: "上架程序" });
    expect(dialog).toBeInTheDocument();
    await userEvent.type(screen.getByPlaceholderText("wage-match"), "new-app");
    await userEvent.type(screen.getByPlaceholderText("工资单匹配"), "新程序");
    await userEvent.click(screen.getByRole("button", { name: "确认上架" }));
    await vi.waitFor(() => {
      expect(invokeMock).toHaveBeenCalledWith(
        "apps_create",
        expect.objectContaining({
          args: expect.objectContaining({ id: "new-app", name: "新程序" }),
        }),
      );
    });
  });

  it("声明了运行时长的程序，卡上看得见「最长 30 分钟」；没声明的不写时长", async () => {
    renderAppsPage();
    await screen.findByText("日报汇总");
    expect(screen.getByText("最长 30 分钟")).toBeInTheDocument();
    // 未声明 = 走内置默认，不是这个程序的属性 → 卡上不摆时长
    expect(screen.queryByText("最长 1 分钟")).not.toBeInTheDocument();
  });

  it("上架弹窗：填的运行时长随 apps_create 一起提交", async () => {
    renderAppsPage();
    await screen.findByText("工资单匹配");
    await userEvent.click(screen.getAllByRole("button", { name: "上架程序" })[0]);
    await userEvent.type(screen.getByPlaceholderText("wage-match"), "stt");
    await userEvent.type(screen.getByPlaceholderText("工资单匹配"), "语音转写");
    await userEvent.type(
      screen.getByLabelText("单次运行时长（秒）"),
      "1800",
    );
    await userEvent.click(screen.getByRole("button", { name: "确认上架" }));
    await vi.waitFor(() => {
      expect(invokeMock).toHaveBeenCalledWith(
        "apps_create",
        expect.objectContaining({
          args: expect.objectContaining({ id: "stt", timeoutSecs: 1800 }),
        }),
      );
    });
  });

  it("上架弹窗：非整数时长当场拒（不静默按默认跑）", async () => {
    renderAppsPage();
    await screen.findByText("工资单匹配");
    await userEvent.click(screen.getAllByRole("button", { name: "上架程序" })[0]);
    await userEvent.type(screen.getByPlaceholderText("wage-match"), "stt");
    await userEvent.type(screen.getByPlaceholderText("工资单匹配"), "语音转写");
    await userEvent.type(
      screen.getByLabelText("单次运行时长（秒）"),
      "十分钟",
    );
    await userEvent.click(screen.getByRole("button", { name: "确认上架" }));
    expect(
      await screen.findByText(/单次运行时长填非负整数秒/),
    ).toBeInTheDocument();
    expect(
      invokeMock.mock.calls.some((c) => c[0] === "apps_create"),
    ).toBe(false);
  });
  it("程序页的删除键走归档（可逆）：确认后调 apps_archive，卡片从程序页消失", async () => {
    const user = userEvent.setup();
    askMock.mockResolvedValue(true);
    renderAppsPage();
    await screen.findByText("工资单匹配");
    await user.click(screen.getByRole("button", { name: "归档程序：工资单匹配" }));
    expect(askMock).toHaveBeenCalled();
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("apps_archive", {
        id: "wage-match",
      }),
    );
    // 归档后重新拉两个列表（测试夹具里 active 恒有卡，故只断言命令被调）
    await waitFor(() =>
      expect(
        invokeMock.mock.calls.filter((c) => c[0] === "apps_list_active").length,
      ).toBeGreaterThan(1),
    );
    // 程序页这一下是归档不是删除：不碰 apps_delete
    expect(invokeMock).not.toHaveBeenCalledWith(
      "apps_delete",
      expect.anything(),
    );
  });

  it("程序页没有彻底删除键——不可逆的那一下只在归档视图里", async () => {
    renderAppsPage();
    await screen.findByText("工资单匹配");
    // 两个垃圾桶摆在一处、一个可逆一个不可逆时，光看图标分不出来：
    // 程序页这侧必须是归档键，彻底删除键不出现
    expect(
      screen.queryByRole("button", { name: /彻底删除程序/ }),
    ).not.toBeInTheDocument();
  });

  it("脚本失败（exit_code!=0）结果画布显示失败态，不谎报运行完成", async () => {
    const user = userEvent.setup();
    invokeMock.mockImplementation((cmd: string, args?: Record<string, unknown>) => {
      if (cmd === "apps_run")
        return Promise.resolve({
          ...RUN_RESULT,
          exitCode: 2,
          summary: "❌ input/本月.xlsx 不存在",
        });
      return routeInvoke(cmd, args ?? {});
    });
    renderAppsPage();
    await openApp(user, "工资单匹配");
    await user.click(screen.getByRole("button", { name: "运行" }));
    expect(await screen.findByText("「工资单匹配」运行失败")).toBeInTheDocument();
    expect(screen.getByText(/❌ input\/本月\.xlsx 不存在/)).toBeInTheDocument();
    expect(screen.queryByText("「工资单匹配」运行完成")).not.toBeInTheDocument();
  });

  it("恢复最后一条归档后仍能切回程序列表（视图开关不消失）", async () => {
    const user = userEvent.setup();
    let hasArchived = true;
    invokeMock.mockImplementation((cmd: string, args?: Record<string, unknown>) => {
      if (cmd === "apps_unarchive") {
        hasArchived = false;
        return Promise.resolve(null);
      }
      if (cmd === "apps_list_archived")
        return Promise.resolve(hasArchived ? ARCHIVED : []);
      return routeInvoke(cmd, args ?? {});
    });
    renderAppsPage();
    await screen.findByText("工资单匹配");
    await user.click(screen.getByRole("button", { name: /已归档/ }));
    await user.click(await screen.findByRole("button", { name: "恢复" }));
    // 恢复后归档列表清空：空态出现，但「已归档」开关必须还在（否则回不去）
    expect(await screen.findByText("没有已归档的程序")).toBeInTheDocument();
    const toggle = screen.getByRole("button", { name: /已归档/ });
    await user.click(toggle);
    expect(await screen.findByText("工资单匹配")).toBeInTheDocument();
  });

  it("「已归档」视图：列出归档程序，点恢复调 apps_unarchive", async () => {
    const user = userEvent.setup();
    renderAppsPage();
    await screen.findByText("工资单匹配");
    await user.click(screen.getByRole("button", { name: /已归档/ }));
    expect(screen.getByText("旧工具")).toBeInTheDocument();
    // 归档视图里不显示运行，不显示归档键（它已经是归档态），只给恢复 + 彻底删除
    expect(screen.queryByRole("button", { name: "运行" })).not.toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: "归档程序：旧工具" }),
    ).not.toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "恢复" }));
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("apps_unarchive", {
        id: "old-tool",
      }),
    );
  });

  it("归档视图里能彻底删除：确认后调 apps_delete 并重拉列表", async () => {
    const user = userEvent.setup();
    askMock.mockResolvedValue(true);
    let hasArchived = true;
    invokeMock.mockImplementation((cmd: string, args?: Record<string, unknown>) => {
      if (cmd === "apps_delete") {
        hasArchived = false;
        return Promise.resolve(null);
      }
      if (cmd === "apps_list_archived")
        return Promise.resolve(hasArchived ? ARCHIVED : []);
      return routeInvoke(cmd, args ?? {});
    });
    renderAppsPage();
    await screen.findByText("工资单匹配");
    await user.click(screen.getByRole("button", { name: /已归档/ }));
    await user.click(
      await screen.findByRole("button", { name: "彻底删除程序：旧工具" }),
    );
    // 不可逆操作必须先过确认，且确认文案要说清会失去什么
    expect(askMock).toHaveBeenCalled();
    const confirmText = JSON.stringify(askMock.mock.calls[0]);
    expect(confirmText).toContain("彻底删除");
    expect(confirmText).toContain("无法恢复");
    expect(confirmText).toContain("input/");
    expect(confirmText).toContain("output/");
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("apps_delete", {
        id: "old-tool",
      }),
    );
    expect(await screen.findByText("没有已归档的程序")).toBeInTheDocument();
  });

  it("取消确认就不该发出删除命令", async () => {
    const user = userEvent.setup();
    askMock.mockResolvedValue(false);
    renderAppsPage();
    await screen.findByText("工资单匹配");
    await user.click(screen.getByRole("button", { name: /已归档/ }));
    await user.click(
      await screen.findByRole("button", { name: "彻底删除程序：旧工具" }),
    );
    expect(invokeMock).not.toHaveBeenCalledWith(
      "apps_delete",
      expect.anything(),
    );
    expect(screen.getByText("旧工具")).toBeInTheDocument();
  });

  it("表单字段收集：必填为空当场拦下；填写后数字转 number、空可选字段不写入", async () => {
    const user = userEvent.setup();
    const survey: App[] = [
      {
        id: "survey",
        name: "问卷统计",
        description: "",
        icon: "📝",
        inputSchema:
          '{"kind":"form","fields":[{"key":"name","label":"答题人","type":"text","required":true},{"key":"rounds","label":"轮次","type":"number"},{"key":"day","label":"日期","type":"date"}]}',
        scriptPath: "app.py",
        manual: "",
        status: "enabled",
        enabledAt: 1,
        createdAt: 1,
        updatedAt: 1,
        timeoutSecs: null,
        runtime: "batch",
      },
    ];
    invokeMock.mockImplementation((cmd: string, args?: Record<string, unknown>) => {
      if (cmd === "apps_list_active") return Promise.resolve(survey);
      return routeInvoke(cmd, args ?? {});
    });
    renderAppsPage();
    await openApp(user, "问卷统计");
    await user.click(screen.getByRole("button", { name: "运行" }));
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "请填写「答题人」",
    );
    expect(invokeMock).not.toHaveBeenCalledWith("apps_run", expect.anything());

    await user.type(screen.getByLabelText("答题人"), "张三");
    await user.type(screen.getByLabelText("轮次"), "3");
    await user.click(screen.getByRole("button", { name: "运行" }));
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("apps_run", {
        args: {
          id: "survey",
          params: '{"name":"张三","rounds":3}',
          timeoutSecs: null,
        },
      }),
    );
    // 日期没填：可选字段不写入 params
    expect(
      invokeMock.mock.calls.some(
        (c) =>
          c[0] === "apps_run" &&
          String((c[1] as { args?: { params?: string } }).args?.params).includes(
            "day",
          ),
      ),
    ).toBe(false);
  });

  it("结果画布：resultJson 除 summary 外逐项展开，截断与 stdout/stderr 有提示", async () => {
    const user = userEvent.setup();
    invokeMock.mockImplementation((cmd: string, args?: Record<string, unknown>) => {
      if (cmd === "apps_run") {
        return Promise.resolve({
          ...RUN_RESULT,
          summary: "统计完成",
          resultJson: {
            summary: "统计完成",
            matched: 42,
            unmatched_count: 3,
          },
          stdout: "out-line",
          stderr: "warn-line",
          truncated: true,
        });
      }
      return routeInvoke(cmd, args ?? {});
    });
    renderAppsPage();
    await openApp(user, "工资单匹配");
    await user.click(screen.getByRole("button", { name: "运行" }));
    const heading = await screen.findByText("「工资单匹配」运行完成");
    const canvas = heading.closest("section") as HTMLElement;
    expect(canvas).not.toBeNull();
    expect(within(canvas).getByText("统计完成")).toBeInTheDocument();
    expect(within(canvas).getByText("matched")).toBeInTheDocument();
    expect(within(canvas).getByText("42")).toBeInTheDocument();
    expect(within(canvas).getByText("unmatched_count")).toBeInTheDocument();
    expect(within(canvas).getByText("3")).toBeInTheDocument();
    // summary 已在正文显示，不重复进键值表
    const dl = canvas.querySelector("dl") as HTMLElement;
    expect(dl).not.toBeNull();
    expect(within(dl).queryByText("summary")).not.toBeInTheDocument();
    expect(
      within(canvas).getByText("输出超过 64KB 上限，仅保留开头部分"),
    ).toBeInTheDocument();
    expect(
      within(canvas).getByText("标准输出（stdout）"),
    ).toBeInTheDocument();
    expect(
      within(canvas).getByText("标准错误（stderr）"),
    ).toBeInTheDocument();
    expect(within(canvas).getByText("out-line")).toBeInTheDocument();
  });

  it("工作台「返回程序库」回到列表", async () => {
    const user = userEvent.setup();
    renderAppsPage();
    await openApp(user, "工资单匹配");
    expect(screen.getByText("返回程序库")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: /返回程序库/ }));
    expect(await screen.findByText("3 个")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: /上架程序/ })).toBeInTheDocument();
  });

  it("工作台里草稿可以直接上架：调 apps_publish，草稿徽章与上架钮消失", async () => {
    const user = userEvent.setup();
    let apps = APPS;
    invokeMock.mockImplementation((cmd: string, args?: Record<string, unknown>) => {
      if (cmd === "apps_publish") {
        apps = apps.map((a) =>
          a.id === args?.id ? { ...a, status: "enabled", enabledAt: 123 } : a,
        );
        return Promise.resolve(apps.find((a) => a.id === args?.id));
      }
      if (cmd === "apps_list_active") return Promise.resolve(apps);
      return routeInvoke(cmd, args ?? {});
    });
    renderAppsPage();
    await openApp(user, "竞品截图归档");
    expect(screen.getByText("草稿")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: /^上架$/u }));
    expect(askMock).toHaveBeenCalled();
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("apps_publish", {
        id: "ai-draft",
      }),
    );
    await waitFor(() =>
      expect(screen.queryByText("草稿")).not.toBeInTheDocument(),
    );
    expect(
      screen.queryByRole("button", { name: /^上架$/u }),
    ).not.toBeInTheDocument();
  });

  it("运行完成后右栏运行记录自动刷新出新记录", async () => {
    const user = userEvent.setup();
    let runs: AppRun[] = [];
    invokeMock.mockImplementation((cmd: string, args?: Record<string, unknown>) => {
      if (cmd === "apps_run") {
        runs = [
          {
            id: 9,
            appId: "wage-match",
            startedAt: Date.now(),
            finishedAt: Date.now() + 1200,
            durationMs: 1200,
            status: "ok",
            summary: "新记录摘要",
            kind: "session",
          },
        ];
        return Promise.resolve({ ...RUN_RESULT, resultJson: null });
      }
      if (cmd === "apps_runs_list") {
        if (args?.appId === "wage-match") return Promise.resolve(runs);
        return Promise.resolve([]);
      }
      return routeInvoke(cmd, args ?? {});
    });
    renderAppsPage();
    await openApp(user, "工资单匹配");
    expect(await screen.findByText("还没有运行记录")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "运行" }));
    expect(await screen.findByText("新记录摘要")).toBeInTheDocument();
  });

  it("运行失败（apps_run 报错）后右栏运行记录也自动刷新出新记录", async () => {
    const user = userEvent.setup();
    let runs: AppRun[] = [];
    invokeMock.mockImplementation((cmd: string, args?: Record<string, unknown>) => {
      if (cmd === "apps_run") {
        runs = [{ ...RUN_TIMEOUT, id: 11, appId: "daily-report", summary: "失败后刷新的新记录" }];
        return Promise.reject({ code: "DOMAIN_RULE", message: "执行超时（1s）已强制终止", recoverable: false });
      }
      if (cmd === "apps_runs_list") {
        return Promise.resolve(args?.appId === "daily-report" ? runs : []);
      }
      return routeInvoke(cmd, args ?? {});
    });
    renderAppsPage();
    await openApp(user, "日报汇总");
    expect(await screen.findByText("还没有运行记录")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "运行" }));
    expect(await screen.findByText("失败后刷新的新记录")).toBeInTheDocument();
  });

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
