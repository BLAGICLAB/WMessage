// SchedulePage 组件测试：mock invoke 按命令名分发（schedule_overview /
// scheduled_job_* / schedule_set_enabled），验证分组渲染与写通道参数。
import { describe, it, expect, vi, beforeEach } from "vitest";
import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { SchedulePage } from "./SchedulePage";
import type { FinishedJob, JobEntry, ReminderEntry, ScheduleEntry } from "../../types";
import type { App } from "../../lib/apps";

// 返回值类型按命令而异，用 unknown 宽松签名（mockImplementation 分发各命令桩）
const invokeMock = vi.hoisted(() =>
  vi.fn(async (_cmd: string): Promise<unknown> => null),
);
vi.mock("@tauri-apps/api/core", () => ({ invoke: invokeMock }));
// 事件订阅要能取到 handler 才能手动触发（sched-status 消费事件面）
const listenMock = vi.hoisted(() =>
  vi.fn(
    async (_event: string, _handler: (e: { payload: unknown }) => void) =>
      () => {},
  ),
);
vi.mock("@tauri-apps/api/event", () => ({
  listen: listenMock,
  emit: vi.fn(async () => {}),
}));
// 系统通知授权状态（提醒到点靠它；默认已授权——未授权的用例单独改桩）
const notifyPermMock = vi.hoisted(() => vi.fn(async () => true));
vi.mock("@tauri-apps/plugin-notification", () => ({
  isPermissionGranted: notifyPermMock,
  requestPermission: vi.fn(async () => "granted"),
}));

const jobEntry: JobEntry = {
  kind: "job",
  targetId: "j1",
  title: "整理昨日进展写站会稿",
  detail: null,
  schedule: "daily:09:00",
  schedLast: null,
  nextRunAt: Date.now() + 2 * 3_600_000,
  missed: false,
  enabled: true,
  lastStatus: null,
  lastError: null,
  retryMax: 0,
  pauseOnFailure: false,
};

/** 提醒条目：周期提醒（每天 11:00），已触发 12 次 */
const remEntry: ReminderEntry = {
  kind: "reminder",
  targetId: "r1",
  title: "站起来活动一下",
  schedule: "daily:11:00",
  schedLast: Date.now() - 3_600_000,
  nextRunAt: Date.now() + 40 * 60_000,
  enabled: true,
  firedCount: 12,
  oneShot: false,
};

/** invoke 默认分发：overview 给入参列表，其余 null */
function stubInvoke(overview: ScheduleEntry[]) {
  invokeMock.mockImplementation(async (cmd: string) => {
    switch (cmd) {
      case "schedule_overview":
        return overview;
      default:
        return null;
    }
  });
}

beforeEach(() => {
  invokeMock.mockReset();
  listenMock.mockReset();
  listenMock.mockImplementation(async () => () => {});
  notifyPermMock.mockReset();
  notifyPermMock.mockResolvedValue(true);
});

/** onOpenChat 是切视图的出口，列表渲染用例不关心它 */
const noop = () => {};

describe("SchedulePage 列表渲染", () => {
  it("频率人话 + 下次倒计时 + 即将执行摘要", async () => {
    stubInvoke([jobEntry]);
    render(<SchedulePage onOpenChat={noop} />);
    // 标题会同时出现在「即将执行」摘要条里，按行断言
    const jobRow = await screen.findByTestId("schedule-row-job:j1");
    expect(
      within(jobRow).getByText("整理昨日进展写站会稿"),
    ).toBeInTheDocument();
    // formatSchedule 人话文案
    expect(within(jobRow).getByText("每天 09:00")).toBeInTheDocument();
    // 即将执行摘要：倒计时档位随断言时刻漂移（floor），只钉前缀与单位
    expect(screen.getByText(/最近将执行：/)).toHaveTextContent(
      /最近将执行：整理昨日进展写站会稿，\d+ 小时后/,
    );
  });

  it("missed →「已错过」警示徽标；enabled=false →「已暂停」置灰徽标", async () => {
    stubInvoke([{ ...jobEntry, missed: true, enabled: false, nextRunAt: null }]);
    render(<SchedulePage onOpenChat={noop} />);
    expect(await screen.findByText("已错过")).toBeInTheDocument();
    expect(screen.getByText("已暂停")).toBeInTheDocument();
  });

  it("空态：引导文案 + 新建定时入口", async () => {
    stubInvoke([]);
    render(<SchedulePage onOpenChat={noop} />);
    expect(await screen.findByText("暂无定时任务")).toBeInTheDocument();
    expect(
      screen.getByText(/写下要做什么，到点自动新建任务卡执行/),
    ).toBeInTheDocument();
  });
});

describe("SchedulePage 写通道", () => {
  it("新建定时任务：写内容 + 选频率 → 预览确认 → scheduled_job_create(content, schedule)", async () => {
    const user = userEvent.setup();
    stubInvoke([]);
    render(<SchedulePage onOpenChat={noop} />);
    // 空态时顶栏与 EmptyState 各有一个「新建定时」，点哪个都进创建流程
    await user.click((await screen.findAllByText("新建定时"))[0]);
    // 直接写内容
    await user.type(
      screen.getByLabelText("定时任务内容"),
      "每天早上收集未完成任务",
    );
    // 面板选频率：每天（时间输入默认回填今天 09:00）
    await user.click(screen.getByText("每天"));
    // 保存前人话预览（说明到点语义：新建任务卡交机器人）
    expect(
      screen.getByText(/每天 09:00，到点自动新建任务卡并交给机器人执行/),
    ).toBeInTheDocument();
    await user.click(screen.getByText("确认保存"));
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("scheduled_job_create", {
        content: "每天早上收集未完成任务",
        schedule: "daily:09:00",
        retryMax: 0,
        pauseOnFailure: false,
      }),
    );
  });

  it("内容为空时提交禁用", async () => {
    const user = userEvent.setup();
    stubInvoke([]);
    render(<SchedulePage onOpenChat={noop} />);
    await user.click((await screen.findAllByText("新建定时"))[0]);
    await user.click(screen.getByText("每天"));
    expect(screen.getByText("确认保存")).toBeDisabled();
  });

  it("取消作业定时：两步确认 → scheduled_job_delete(id)", async () => {
    const user = userEvent.setup();
    stubInvoke([jobEntry]);
    render(<SchedulePage onOpenChat={noop} />);
    const row = await screen.findByTestId("schedule-row-job:j1");
    await user.click(within(row).getByText("取消定时"));
    // 第一次点击只 arm，不落库
    expect(invokeMock).not.toHaveBeenCalledWith(
      "scheduled_job_delete",
      expect.anything(),
    );
    await user.click(within(row).getByText("确认取消？"));
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("scheduled_job_delete", {
        id: "j1",
      }),
    );
  });

  it("修改作业：编辑内容提交 → scheduled_job_update(id, content, schedule)", async () => {
    const user = userEvent.setup();
    stubInvoke([jobEntry]);
    render(<SchedulePage onOpenChat={noop} />);
    const row = await screen.findByTestId("schedule-row-job:j1");
    await user.click(within(row).getByText("修改"));
    const input = within(row).getByLabelText("定时任务内容");
    await user.clear(input);
    await user.type(input, "改成每周汇总");
    // 编辑态预填原规则，不重选频率也能提交
    await user.click(within(row).getByText("确认修改"));
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("scheduled_job_update", {
        id: "j1",
        content: "改成每周汇总",
        schedule: "daily:09:00",
        retryMax: 0,
        pauseOnFailure: false,
      }),
    );
  });

  it("暂停作业 → schedule_set_enabled(kind=job, id, enabled=false)", async () => {
    const user = userEvent.setup();
    stubInvoke([jobEntry]);
    render(<SchedulePage onOpenChat={noop} />);
    const row = await screen.findByTestId("schedule-row-job:j1");
    await user.click(within(row).getByText("暂停"));
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("schedule_set_enabled", {
        kind: "job",
        id: "j1",
        enabled: false,
      }),
    );
  });

  it("立即执行作业 → scheduled_job_fire(id)", async () => {
    const user = userEvent.setup();
    stubInvoke([jobEntry]);
    render(<SchedulePage onOpenChat={noop} />);
    const jobRow = await screen.findByTestId("schedule-row-job:j1");
    await user.click(within(jobRow).getByText("立即执行"));
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("scheduled_job_fire", {
        id: "j1",
      }),
    );
  });
});

describe("SchedulePage 最近状态与执行历史", () => {
  it("lastStatus=fail → 失败徽标（title 带 lastError）；ok → 成功徽标", async () => {
    stubInvoke([{ ...jobEntry, lastStatus: "fail", lastError: "模型超时" }]);
    render(<SchedulePage onOpenChat={noop} />);
    const row = await screen.findByTestId("schedule-row-job:j1");
    const failBadge = within(row).getByText("失败");
    expect(failBadge).toBeInTheDocument();
    expect(failBadge).toHaveAttribute("title", "模型超时");
  });

  it("lastStatus=ok → 成功徽标", async () => {
    stubInvoke([{ ...jobEntry, lastStatus: "ok" }]);
    render(<SchedulePage onOpenChat={noop} />);
    const row = await screen.findByTestId("schedule-row-job:j1");
    expect(within(row).getByText("成功")).toBeInTheDocument();
  });

  it("展开历史 → scheduled_job_history 调用 + 渲染状态/耗时/摘要；空历史提示", async () => {
    invokeMock.mockImplementation(async (cmd: string) => {
      switch (cmd) {
        case "schedule_overview":
          return [jobEntry];
        case "scheduled_job_history":
          return [
            {
              id: "r2",
              jobId: "j1",
              firedAt: Date.now() - 3_600_000,
              status: "fail",
              durationMs: 3200,
              summary: "模型超时",
              cardId: "c2",
            },
            {
              id: "r1",
              jobId: "j1",
              firedAt: Date.now() - 86_400_000,
              status: "ok",
              durationMs: 800,
              summary: null,
              cardId: "c1",
            },
          ];
        default:
          return null;
      }
    });
    const user = userEvent.setup();
    render(<SchedulePage onOpenChat={noop} />);
    const row = await screen.findByTestId("schedule-row-job:j1");
    await user.click(within(row).getByText("历史"));
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("scheduled_job_history", {
        id: "j1",
      }),
    );
    expect(await within(row).findByText("模型超时")).toBeInTheDocument();
    expect(within(row).getByText("3.2s")).toBeInTheDocument();
    expect(within(row).getByText("800ms")).toBeInTheDocument();
    // 历史列表内的成功/失败（行内还有 lastStatus 徽标位，故只钉存在性）
    expect(within(row).getAllByText("失败").length).toBeGreaterThan(0);
    expect(within(row).getAllByText("成功").length).toBeGreaterThan(0);
  });

  it("空历史：显示「还没有执行记录」", async () => {
    stubInvoke([jobEntry]);
    const user = userEvent.setup();
    render(<SchedulePage onOpenChat={noop} />);
    const row = await screen.findByTestId("schedule-row-job:j1");
    await user.click(within(row).getByText("历史"));
    expect(await within(row).findByText("还没有执行记录")).toBeInTheDocument();
  });
});

describe("SchedulePage 失败策略配置", () => {
  it("新建带 retryMax=2 + 自动暂停 → create 参数携带 retryMax/pauseOnFailure", async () => {
    const user = userEvent.setup();
    stubInvoke([]);
    render(<SchedulePage onOpenChat={noop} />);
    await user.click((await screen.findAllByText("新建定时"))[0]);
    await user.type(
      screen.getByLabelText("定时任务内容"),
      "每周汇总失败也要通知我",
    );
    await user.click(screen.getByText("每天"));
    // 失败重试选 2 次、打开自动暂停
    await user.selectOptions(screen.getByLabelText("失败重试次数"), "2");
    await user.click(screen.getByLabelText("失败自动暂停"));
    await user.click(screen.getByText("确认保存"));
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("scheduled_job_create", {
        content: "每周汇总失败也要通知我",
        schedule: "daily:09:00",
        retryMax: 2,
        pauseOnFailure: true,
      }),
    );
  });

  it("编辑作业时回填 retryMax/pauseOnFailure", async () => {
    const user = userEvent.setup();
    stubInvoke([{ ...jobEntry, retryMax: 3, pauseOnFailure: true }]);
    render(<SchedulePage onOpenChat={noop} />);
    const row = await screen.findByTestId("schedule-row-job:j1");
    await user.click(within(row).getByText("修改"));
    expect(within(row).getByLabelText("失败重试次数")).toHaveValue("3");
    expect(within(row).getByLabelText("失败自动暂停")).toBeChecked();
    // 不改任何值直接提交：配置原样带回
    await user.click(within(row).getByText("确认修改"));
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("scheduled_job_update", {
        id: "j1",
        content: "整理昨日进展写站会稿",
        schedule: "daily:09:00",
        retryMax: 3,
        pauseOnFailure: true,
      }),
    );
  });
});

describe("SchedulePage 提醒分组", () => {
  it("默认停在定时任务 tab；两个标签各带计数", async () => {
    stubInvoke([jobEntry, remEntry]);
    render(<SchedulePage onOpenChat={noop} />);
    expect(await screen.findByTestId("schedule-row-job:j1")).toBeInTheDocument();
    // 提醒不在当前 tab：默认看不见（这是标签切换的语义，不是漏渲染）
    expect(screen.queryByTestId("schedule-row-reminder:r1")).not.toBeInTheDocument();
    const jobsTab = screen.getByRole("tab", { name: /定时任务/ });
    expect(jobsTab).toHaveAttribute("aria-selected", "true");
    expect(jobsTab).toHaveTextContent("1");
    expect(screen.getByRole("tab", { name: /提醒/ })).toHaveTextContent("1");
  });

  it("切到提醒 tab → 显示提醒行；摘要条换成「最近会提醒」", async () => {
    const user = userEvent.setup();
    stubInvoke([jobEntry, remEntry]);
    render(<SchedulePage onOpenChat={noop} />);
    await user.click(screen.getByRole("tab", { name: /提醒/ }));
    const row = await screen.findByTestId("schedule-row-reminder:r1");
    expect(within(row).getByText("站起来活动一下")).toBeInTheDocument();
    expect(within(row).getByText("每天 11:00")).toBeInTheDocument();
    expect(within(row).getByText(/已触发 12 次/)).toBeInTheDocument();
    // 摘要条只取当前 tab 的条目：提醒 tab 下不说「最近将执行」（提醒不执行）
    expect(screen.getByText(/最近会提醒：/)).toBeInTheDocument();
    expect(screen.queryByText(/最近将执行：/)).not.toBeInTheDocument();
  });

  it("提醒行没有作业专属动作（立即执行/预演/历史）", async () => {
    const user = userEvent.setup();
    stubInvoke([remEntry]);
    render(<SchedulePage onOpenChat={noop} />);
    await user.click(screen.getByRole("tab", { name: /提醒/ }));
    const row = await screen.findByTestId("schedule-row-reminder:r1");
    expect(within(row).queryByText("立即执行")).not.toBeInTheDocument();
    expect(within(row).queryByText("历史")).not.toBeInTheDocument();
    expect(within(row).queryByText("预演")).not.toBeInTheDocument();
    // 只有提醒自己的三个动作
    expect(within(row).getByText("暂停")).toBeInTheDocument();
    expect(within(row).getByText("修改")).toBeInTheDocument();
    expect(within(row).getByText("取消提醒")).toBeInTheDocument();
  });

  it("一次性提醒不显示「暂停」（触发即删，没有下次可停）", async () => {
    const user = userEvent.setup();
    stubInvoke([{ ...remEntry, oneShot: true, firedCount: null }]);
    render(<SchedulePage onOpenChat={noop} />);
    await user.click(screen.getByRole("tab", { name: /提醒/ }));
    const row = await screen.findByTestId("schedule-row-reminder:r1");
    expect(within(row).queryByText("暂停")).not.toBeInTheDocument();
    expect(within(row).getByText("修改")).toBeInTheDocument();
  });

  it("暂停提醒 → reminder_set_enabled(id, enabled=false)", async () => {
    const user = userEvent.setup();
    stubInvoke([remEntry]);
    render(<SchedulePage onOpenChat={noop} />);
    await user.click(screen.getByRole("tab", { name: /提醒/ }));
    const row = await screen.findByTestId("schedule-row-reminder:r1");
    await user.click(within(row).getByText("暂停"));
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("reminder_set_enabled", {
        id: "r1",
        enabled: false,
      }),
    );
  });

  it("取消提醒：两步确认 → reminder_delete(id)", async () => {
    const user = userEvent.setup();
    // reminder_delete 回 true（真的删掉了）；回 false 是「行不存在」的另一条路径
    invokeMock.mockImplementation(async (cmd: string) => {
      switch (cmd) {
        case "schedule_overview":
          return [remEntry];
        case "reminder_delete":
          return true;
        default:
          return null;
      }
    });
    render(<SchedulePage onOpenChat={noop} />);
    await user.click(screen.getByRole("tab", { name: /提醒/ }));
    const row = await screen.findByTestId("schedule-row-reminder:r1");
    await user.click(within(row).getByText("取消提醒"));
    // 第一次点击只 arm，不落库
    expect(invokeMock).not.toHaveBeenCalledWith(
      "reminder_delete",
      expect.anything(),
    );
    await user.click(within(row).getByText("确认取消？"));
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("reminder_delete", { id: "r1" }),
    );
  });

  it("新建提醒 → reminder_create(text, schedule)", async () => {
    const user = userEvent.setup();
    stubInvoke([]);
    render(<SchedulePage onOpenChat={noop} />);
    await user.click(screen.getByRole("tab", { name: /提醒/ }));
    // 顶栏与空态各有一个「新建提醒」
    await user.click((await screen.findAllByText("新建提醒"))[0]);
    await user.type(screen.getByLabelText("提醒内容"), "站起来活动一下");
    await user.click(screen.getByText("每天"));
    // 预览文案说清到点语义：只说话，不做事
    expect(
      screen.getByText(/每天 09:00，到点发一条系统通知提醒你（只说话，不做事）/),
    ).toBeInTheDocument();
    // 提醒没有失败策略（不执行就没有失败）
    expect(screen.queryByLabelText("失败重试次数")).not.toBeInTheDocument();
    await user.click(screen.getByText("确认保存"));
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("reminder_create", {
        text: "站起来活动一下",
        schedule: "daily:09:00",
      }),
    );
  });

  it("修改提醒 → reminder_update(id, text, schedule)", async () => {
    const user = userEvent.setup();
    stubInvoke([remEntry]);
    render(<SchedulePage onOpenChat={noop} />);
    await user.click(screen.getByRole("tab", { name: /提醒/ }));
    const row = await screen.findByTestId("schedule-row-reminder:r1");
    await user.click(within(row).getByText("修改"));
    const input = within(row).getByLabelText("提醒内容");
    expect(input).toHaveValue("站起来活动一下");
    await user.clear(input);
    await user.type(input, "改成喝水");
    // 编辑态预填原规则，不重选频率也能提交
    await user.click(within(row).getByText("确认修改"));
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("reminder_update", {
        id: "r1",
        text: "改成喝水",
        schedule: "daily:11:00",
      }),
    );
  });

  it("两个 tab 的空态文案不同（提醒不做事，得说清）", async () => {
    const user = userEvent.setup();
    stubInvoke([]);
    render(<SchedulePage onOpenChat={noop} />);
    expect(await screen.findByText("暂无定时任务")).toBeInTheDocument();
    await user.click(screen.getByRole("tab", { name: /提醒/ }));
    expect(await screen.findByText("还没有提醒")).toBeInTheDocument();
    expect(
      screen.getByText(/到点发系统通知，不建任务卡、不执行任何内容/),
    ).toBeInTheDocument();
  });
});

describe("SchedulePage 通知授权提示", () => {
  it("页标题是「定时」（不与标签「定时任务」重名）", async () => {
    stubInvoke([]);
    render(<SchedulePage onOpenChat={noop} />);
    expect(await screen.findByRole("heading", { name: "定时" })).toBeInTheDocument();
  });

  it("通知未授权 → 提醒 tab 顶部出现提示条；授权后不出现", async () => {
    const user = userEvent.setup();
    notifyPermMock.mockResolvedValue(false);
    stubInvoke([jobEntry, remEntry]);
    render(<SchedulePage onOpenChat={noop} />);
    // 任务 tab 不查授权（作业不靠系统通知）
    await screen.findByTestId("schedule-row-job:j1");
    expect(notifyPermMock).not.toHaveBeenCalled();
    await user.click(screen.getByRole("tab", { name: /提醒/ }));
    expect(
      await screen.findByText(/系统通知未授权——提醒到点不会响/),
    ).toBeInTheDocument();
    // 用户去系统设置里授权后回来点「重新检查」→ 提示条消失
    notifyPermMock.mockResolvedValue(true);
    await user.click(screen.getByText("重新检查"));
    await waitFor(() =>
      expect(screen.queryByText(/系统通知未授权/)).not.toBeInTheDocument(),
    );
  });

  it("通知已授权 → 提醒 tab 不出提示条", async () => {
    const user = userEvent.setup();
    stubInvoke([remEntry]);
    render(<SchedulePage onOpenChat={noop} />);
    await user.click(screen.getByRole("tab", { name: /提醒/ }));
    await screen.findByTestId("schedule-row-reminder:r1");
    expect(screen.queryByText(/系统通知未授权/)).not.toBeInTheDocument();
  });
});

describe("SchedulePage 已结束的一次性作业", () => {
  /** 已结束的一次性作业：作业行已被消费掉，执行记录留档 */
  const finished = {
    jobId: "j-done",
    content: "站起来活动一下",
    schedule: "at:2026-11-20T09:00",
    lastFiredAt: Date.now() - 3600_000,
    lastStatus: "ok",
    runs: [
      {
        id: 2,
        jobId: "j-done",
        firedAt: Date.now() - 3600_000,
        status: "ok" as const,
        durationMs: 1200,
        summary: "做完了",
        cardId: "card-9",
      },
      {
        id: 1,
        jobId: "j-done",
        firedAt: Date.now() - 7200_000,
        status: "fail" as const,
        durationMs: null,
        summary: "炸了",
        cardId: null,
      },
    ],
  };

  it("已结束区列出留档作业并能展开执行记录", async () => {
    const user = userEvent.setup();
    invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "schedule_overview") return [];
      if (cmd === "scheduled_job_finished") return [finished];
      return null;
    });
    render(<SchedulePage onOpenChat={noop} />);
    const row = await screen.findByTestId("finished-job-j-done");
    // 内容快照在（作业行已删，靠快照认出是哪个作业）
    expect(within(row).getByText("站起来活动一下")).toBeInTheDocument();
    expect(within(row).getByText("共 2 次尝试")).toBeInTheDocument();
    // 展开后才出记录（默认收起）
    expect(screen.queryByText("做完了")).toBeNull();
    await user.click(within(row).getByRole("button", { name: "执行记录" }));
    expect(await screen.findByText("做完了")).toBeInTheDocument();
    expect(screen.getByText("炸了")).toBeInTheDocument();
    // 失败记录显示「失败」；预演不是失败（老渲染把它说成失败）
    expect(screen.getByText("失败")).toBeInTheDocument();
  });

  it("预演记录显示「预演」而不是「失败」", async () => {
    const user = userEvent.setup();
    invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "schedule_overview") return [];
      if (cmd === "scheduled_job_finished")
        return [
          {
            ...finished,
            lastStatus: "preview",
            runs: [{ ...finished.runs[0], status: "preview", durationMs: null }],
          },
        ];
      return null;
    });
    render(<SchedulePage onOpenChat={noop} />);
    const row = await screen.findByTestId("finished-job-j-done");
    await user.click(within(row).getByRole("button", { name: "执行记录" }));
    // 徽标与记录两处都显示「预演」（预演既不是成功也不是失败）
    expect((await screen.findAllByText("预演")).length).toBeGreaterThan(0);
    expect(screen.queryByText("失败")).toBeNull();
  });

  it("读取失败 → 留错误行，不渲染成「没有已结束的作业」", async () => {
    invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "schedule_overview") return [];
      if (cmd === "scheduled_job_finished") throw "库读不了";
      return null;
    });
    render(<SchedulePage onOpenChat={noop} />);
    expect(
      await screen.findByText(/已结束的定时任务读取失败/),
    ).toBeInTheDocument();
  });
});

/// 作业被调度器消费（一次性作业到点执行完）后：作业行已被后端删掉，
/// 主列表必须跟着把那张卡片撤掉——调度器消费只发 `sched-status`，
/// 不发 `tasks-changed`，主列表不订阅 sched-status 就会停在旧快照，
/// 留下一个「立即执行/取消定时」都点不动（行已不存在）的死卡片。
describe("SchedulePage 作业消费事件", () => {
  it("收到 sched-status(done) → 重读列表（消费掉的作业卡片消失）", async () => {
    let call = 0;
    invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "schedule_overview") {
        call += 1;
        return call === 1 ? [jobEntry] : [];
      }
      return null;
    });
    // 捕获 sched-status 的 handler
    let statusHandler: ((e: { payload: unknown }) => void) | undefined;
    listenMock.mockImplementation(
      async (event: string, handler: (e: { payload: unknown }) => void) => {
        if (event === "sched-status") statusHandler = handler;
        return () => {};
      },
    );

    render(<SchedulePage onOpenChat={noop} />);
    const row = await screen.findByTestId("schedule-row-job:j1");
    expect(
      within(row).getByText("整理昨日进展写站会稿"),
    ).toBeInTheDocument();
    const before = call;

    await waitFor(() => expect(statusHandler).toBeDefined());
    statusHandler?.({ payload: { jobId: "j1", phase: "done" } });

    await waitFor(() => expect(call).toBeGreaterThan(before));
    await waitFor(() =>
      expect(screen.queryByTestId("schedule-row-job:j1")).toBeNull(),
    );
  });

  it("一次性作业消费后：作业行撤掉，已结束区出现该作业留档", async () => {
    const finished: FinishedJob[] = [
      {
        jobId: "j1",
        content: "一次性晨报",
        schedule: "at:2026-12-22T09:00",
        lastFiredAt: Date.now() - 60_000,
        lastStatus: "ok",
        runs: [
          {
            id: 1,
            jobId: "j1",
            firedAt: Date.now() - 60_000,
            status: "ok",
            durationMs: 800,
            summary: "做完了",
            cardId: "card-1",
          },
        ],
      },
    ];
    let consumed = false;
    invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "schedule_overview") return consumed ? [] : [{ ...jobEntry }];
      if (cmd === "scheduled_job_finished") return consumed ? finished : [];
      return null;
    });
    let statusHandler: ((e: { payload: unknown }) => void) | undefined;
    listenMock.mockImplementation(
      async (event: string, handler: (e: { payload: unknown }) => void) => {
        if (event === "sched-status") statusHandler = handler;
        return () => {};
      },
    );

    render(<SchedulePage onOpenChat={noop} />);
    await screen.findByTestId("schedule-row-job:j1");
    expect(screen.queryByTestId("finished-job-j1")).toBeNull();

    await waitFor(() => expect(statusHandler).toBeDefined());
    consumed = true;
    await act(async () => {
      statusHandler?.({ payload: { jobId: "j1", phase: "done" } });
    });

    await waitFor(() =>
      expect(screen.queryByTestId("schedule-row-job:j1")).toBeNull(),
    );
    const row = await screen.findByTestId("finished-job-j1");
    expect(within(row).getByText("一次性晨报")).toBeInTheDocument();
    expect(within(row).getByText("成功")).toBeInTheDocument();
    expect(within(row).getByText("共 1 次尝试")).toBeInTheDocument();
  });
});


describe("程序型定时作业", () => {
  const batchApp: App = {
    id: "daily",
    name: "日报生成",
    description: "生成日报",
    icon: "📊",
    inputSchema: '{"kind":"form"}',
    scriptPath: "app.py",
    manual: "",
    status: "enabled",
    enabledAt: null,
    createdAt: 1,
    updatedAt: 1,
    timeoutSecs: 60,
    runtime: "batch",
  };
  const sessionApp: App = {
    ...batchApp,
    id: "chat",
    name: "聊天助手",
    icon: "💬",
    runtime: "session",
  };

  const appJob: JobEntry = {
    ...jobEntry,
    targetId: "j2",
    title: "运行程序「日报生成」",
    detail: "程序：日报生成",
    jobKind: "app",
    appId: "daily",
    appParams: '{"date":"2026-12-15"}',
  };

  function stubInvokeWithApps(
    overview: ScheduleEntry[],
    apps: App[],
    history: unknown = [],
  ) {
    invokeMock.mockImplementation(async (cmd: string) => {
      switch (cmd) {
        case "schedule_overview":
          return overview;
        case "apps_list_active":
          return apps;
        case "scheduled_job_history":
          return history;
        default:
          return null;
      }
    });
  }

  it("新建程序型作业：切类型 → 选程序（过滤常驻会话）→ 填参数 → create 带 kind/appId/appParams", async () => {
    const user = userEvent.setup();
    stubInvokeWithApps([], [batchApp, sessionApp]);
    render(<SchedulePage onOpenChat={noop} />);
    await user.click((await screen.findAllByText("新建定时"))[0]);
    await user.selectOptions(screen.getByLabelText("定时作业类型"), "app");
    // 程序模式下不再显示机器人任务内容输入，改显示程序选择器
    expect(screen.queryByLabelText("定时任务内容")).toBeNull();
    expect(screen.getByLabelText("选择程序")).toBeInTheDocument();
    // 常驻会话程序不进选项
    expect(
      within(screen.getByLabelText("选择程序")).queryByRole("option", {
        name: /聊天助手/,
      }),
    ).toBeNull();
    await user.selectOptions(screen.getByLabelText("选择程序"), "daily");
    fireEvent.change(screen.getByLabelText("程序参数（JSON，可选）"), {
      target: { value: '{"date":"2026-12-15"}' },
    });
    await user.click(screen.getByText("每天"));
    expect(
      screen.getByText(
        /每天 09:00，到点自动运行程序「日报生成」（不调用大模型）/,
      ),
    ).toBeInTheDocument();
    await user.click(screen.getByText("确认保存"));
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("scheduled_job_create", {
        content: "",
        schedule: "daily:09:00",
        retryMax: 0,
        pauseOnFailure: false,
        kind: "app",
        appId: "daily",
        appParams: '{"date":"2026-12-15"}',
      }),
    );
  });

  it("程序参数非法（坏 JSON / 非对象）→ 提示并禁用提交", async () => {
    const user = userEvent.setup();
    stubInvokeWithApps([], [batchApp]);
    render(<SchedulePage onOpenChat={noop} />);
    await user.click((await screen.findAllByText("新建定时"))[0]);
    await user.selectOptions(screen.getByLabelText("定时作业类型"), "app");
    await user.selectOptions(screen.getByLabelText("选择程序"), "daily");
    await user.click(screen.getByText("每天"));
    const params = screen.getByLabelText("程序参数（JSON，可选）");
    fireEvent.change(params, { target: { value: "{bad" } });
    expect(screen.getByRole("alert").textContent).toContain(
      "程序参数不是合法 JSON",
    );
    expect(screen.getByText("确认保存")).toBeDisabled();
    await user.clear(params);
    fireEvent.change(params, { target: { value: "[1,2]" } });
    expect(screen.getByRole("alert").textContent).toContain(
      "程序参数必须是 JSON 对象（键值）",
    );
    expect(screen.getByText("确认保存")).toBeDisabled();
  });

  it("程序型作业行：标签「程序」、展示程序名、不显示预演/自动切换", async () => {
    stubInvokeWithApps([appJob], [batchApp]);
    render(<SchedulePage onOpenChat={noop} />);
    const row = await screen.findByTestId("schedule-row-job:j2");
    expect(within(row).getByText("程序")).toBeInTheDocument();
    expect(within(row).getByText("程序：日报生成")).toBeInTheDocument();
    expect(within(row).queryByText("自动")).toBeNull();
    expect(within(row).queryByText("预演")).toBeNull();
  });

  it("程序型作业历史：显示运行记录摘要与耗时，cardId 为空不显示痕迹按钮", async () => {
    const user = userEvent.setup();
    stubInvokeWithApps([appJob], [batchApp], [
      {
        id: 1,
        jobId: "j2",
        firedAt: Date.now() - 60_000,
        status: "ok",
        durationMs: 1234,
        summary: "共 3 条",
        cardId: null,
      },
      {
        id: 2,
        jobId: "j2",
        firedAt: Date.now() - 120_000,
        status: "fail",
        durationMs: 600,
        summary: "字段缺失",
        cardId: null,
      },
    ]);
    render(<SchedulePage onOpenChat={noop} />);
    const row = await screen.findByTestId("schedule-row-job:j2");
    await user.click(within(row).getByText("历史"));
    expect(await within(row).findByText("共 3 条")).toBeInTheDocument();
    expect(within(row).getByText("字段缺失")).toBeInTheDocument();
    expect(within(row).getByText("1.2s")).toBeInTheDocument();
    expect(within(row).queryByText("痕迹")).toBeNull();
  });

  it("编辑程序型作业：回填类型/程序/参数，提交 update 带 kind/appId/appParams", async () => {
    const user = userEvent.setup();
    stubInvokeWithApps([appJob], [batchApp]);
    render(<SchedulePage onOpenChat={noop} />);
    const row = await screen.findByTestId("schedule-row-job:j2");
    await user.click(within(row).getByText("修改"));
    expect(within(row).getByLabelText("定时作业类型")).toHaveValue("app");
    expect(within(row).getByLabelText("选择程序")).toHaveValue("daily");
    const params = within(row).getByLabelText("程序参数（JSON，可选）");
    expect(params).toHaveValue('{"date":"2026-12-15"}');
    await user.clear(params);
    fireEvent.change(params, { target: { value: '{"date":"2026-12-16"}' } });
    await user.click(within(row).getByText("确认修改"));
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("scheduled_job_update", {
        id: "j2",
        content: "",
        schedule: "daily:09:00",
        retryMax: 0,
        pauseOnFailure: false,
        kind: "app",
        appId: "daily",
        appParams: '{"date":"2026-12-16"}',
      }),
    );
  });

  it("程序型切回内容型：提交 update 带 kind=content", async () => {
    const user = userEvent.setup();
    stubInvokeWithApps([appJob], [batchApp]);
    render(<SchedulePage onOpenChat={noop} />);
    const row = await screen.findByTestId("schedule-row-job:j2");
    await user.click(within(row).getByText("修改"));
    await user.selectOptions(within(row).getByLabelText("定时作业类型"), "content");
    await user.type(within(row).getByLabelText("定时任务内容"), "汇总周报");
    await user.click(within(row).getByText("确认修改"));
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("scheduled_job_update", {
        id: "j2",
        content: "汇总周报",
        schedule: "daily:09:00",
        retryMax: 0,
        pauseOnFailure: false,
        kind: "content",
      }),
    );
  });
});
