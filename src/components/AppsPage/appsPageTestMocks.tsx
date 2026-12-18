import { vi } from "vitest";
import { useState } from "react";
import { act, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { AppsPage } from "./AppsPage";
import { AppsSessionProvider, useAppsSession } from "./AppsSessionContext";
import { AppPipWindow } from "./AppPipWindow";
import type { App, AppRun, AppRunResult } from "../../lib/apps";

const invokeMock = vi.fn();

const listenMock = vi.fn();

// 归档走 useConfirm → Tauri 原生弹窗：mock 成「直接确认」
const askMock = vi.fn(async () => true);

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

export function resetAppsPageMocks() {
  invokeMock.mockReset();
  listenMock.mockReset();
  listenMock.mockResolvedValue(vi.fn());
  askMock.mockClear();
  askMock.mockResolvedValue(true);
  invokeMock.mockImplementation(
    (cmd: string, args?: Record<string, unknown>) =>
      routeInvoke(cmd, args ?? {}),
  );
}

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

export { invokeMock, listenMock, askMock, APPS, RUN_OK, RUN_TIMEOUT, RUN_RESULT, ARCHIVED, routeInvoke, openApp, SESSION_APP, emitSession, mockSessionBackend, renderAppsPage, PipHarness, ExternalPipHarness };
