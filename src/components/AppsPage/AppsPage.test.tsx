import { beforeEach, describe, expect, it, vi } from "vitest";
import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { App, AppRun } from "../../lib/apps";
import {
  APPS,
  ARCHIVED,
  RUN_OK,
  RUN_RESULT,
  RUN_TIMEOUT,
  askMock,
  invokeMock,
  listenMock,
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
});
