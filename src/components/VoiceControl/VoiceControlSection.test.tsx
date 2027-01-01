import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { VoiceControlSection } from "./VoiceControlSection";

const mocks = vi.hoisted(() => ({
  invokeMock: vi.fn(),
  listenMock: vi.fn(),
}));

vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.invokeMock }));
vi.mock("@tauri-apps/api/event", () => ({ listen: mocks.listenMock }));

type ModelStatus = {
  silero: boolean;
  sensevoice: boolean;
  sensevoiceTokens: boolean;
  ready: boolean;
};

const noModels: ModelStatus = {
  silero: false,
  sensevoice: false,
  sensevoiceTokens: false,
  ready: false,
};

const diagnosticsFixture = {
  vcEnabled: true,
  uiAutomation: true,
  modelsReady: true,
  micPermission: "granted",
  hotkeyRegistered: true,
  handsFreeActive: false,
  recentLatencies: [
    {
      turn: "t1",
      session: "s1",
      status: "completed",
      endpointToFinalMs: 120,
      finalToBindMs: 40,
      prefetch: "hit",
      prefetchAgeMs: 250,
      contextMs: 30,
      turnTotalMs: 900,
      stopToTerminalMs: 0,
      partialFirstMs: 600,
      partialCount: 3,
      modelFirstMs: 420,
      modelMs: 560,
      firstToolMs: 0,
      llmCalls: 1,
    },
  ],
};

const hotkeyInfo = {
  shortcut: "control+KeyV",
  display: "⌃V",
  defaultShortcut: "control+KeyV",
  defaultDisplay: "⌃V",
  presets: [
    { shortcut: "control+KeyV", display: "⌃V", label: "推荐（默认）" },
    { shortcut: "control+KeyQ", display: "⌃Q", label: "备选" },
    { shortcut: "control+super+KeyV", display: "⌃⌘V", label: "兼容旧三键" },
  ],
  isDefault: true,
  registered: false,
  error: null as string | null,
  warnings: ["⌃V 在终端里是 quoted-insert（列出控制字符），个别应用可能占用"],
};

let onProgress: ((e: { payload: { file: string; got: number; total: number } }) => void) | null =
  null;

beforeEach(() => {
  onProgress = null;
  mocks.invokeMock.mockReset();
  mocks.invokeMock.mockImplementation(async (cmd: string) => {
    if (cmd === "vc_model_status") return noModels;
    if (cmd === "vc_mic_permission") return "granted";
    if (cmd === "vc_request_mic_permission") return "granted";
    if (cmd === "vc_hotkey_get") return hotkeyInfo;
    if (cmd === "vc_auto_collapse_get") return false;
    if (cmd === "vc_mouse_auto_approve_get") return false;
    if (cmd === "vc_blocklist_get") return [];
    if (cmd === "vc_trace_shots_info") return { count: 0, bytes: 0 };
    if (cmd === "vc_diagnostics_get") return diagnosticsFixture;
    if (cmd === "tts_get_settings")
      return { enabled: false, voiceId: "", rate: 1.0, scope: "all" };
    if (cmd === "tts_voices")
      return [{ id: "zh-test", name: "婷婷", locale: "zh-CN", quality: "default" }];
    return null;
  });
  mocks.listenMock.mockReset();
  mocks.listenMock.mockImplementation(
    async (event: string, cb: (e: { payload: unknown }) => void) => {
      if (event === "vc-model-progress") {
        onProgress = cb as typeof onProgress;
      }
      return () => {};
    },
  );
});

/** 设置分区：开关点击交给 onToggle；模型状态与麦克风权限由后端命令驱动。 */
describe("VoiceControlSection", () => {
  it("关闭态：开关显示已关闭，前置未开启给指引，模型状态加载后显示下载按钮", async () => {
    render(
      <VoiceControlSection
        vcEnabled={false}
        vcBusy={false}
        uiEnabled={false}
        onToggle={() => {}}
      />,
    );
    expect(screen.getByText("开启语音操控")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "已关闭" })).toBeInTheDocument();
    expect(
      screen.getByText(/未开启——先到「机器人」分类开启/),
    ).toBeInTheDocument();
    expect(screen.getByText("语音内核（本地模型）")).toBeInTheDocument();
    // 模型状态加载完成后走 map + 进度块渲染（曾因 active 越出 map 作用域崩溃）
    expect(await screen.findAllByRole("button", { name: "下载" })).toHaveLength(3);
    expect(await screen.findByText("已授权")).toBeInTheDocument();
  });

  it("开启态：开关显示已开启，前置已开启不再给指引", async () => {
    render(
      <VoiceControlSection
        vcEnabled
        vcBusy={false}
        uiEnabled
        onToggle={() => {}}
      />,
    );
    expect(screen.getByRole("button", { name: "已开启" })).toBeInTheDocument();
    expect(
      screen.queryByText(/未开启——先到「机器人」分类开启/),
    ).not.toBeInTheDocument();
    expect(await screen.findAllByRole("button", { name: "下载" })).toHaveLength(3);
  });

  it("点开关交给 onToggle；busy 时禁用", async () => {
    const onToggle = vi.fn();
    const { rerender } = render(
      <VoiceControlSection
        vcEnabled={false}
        vcBusy={false}
        uiEnabled
        onToggle={onToggle}
      />,
    );
    await screen.findAllByRole("button", { name: "下载" });
    fireEvent.click(screen.getByRole("button", { name: "已关闭" }));
    expect(onToggle).toHaveBeenCalledTimes(1);
    rerender(
      <VoiceControlSection
        vcEnabled={false}
        vcBusy
        uiEnabled
        onToggle={onToggle}
      />,
    );
    const busy = screen.getByRole("button", { name: "…" });
    expect(busy).toBeDisabled();
    fireEvent.click(busy);
    expect(onToggle).toHaveBeenCalledTimes(1);
  });

  it("下载中收到进度事件显示进度条，完成后收起", async () => {
    const pending: { finish?: (s: ModelStatus) => void } = {};
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "vc_model_status") return noModels;
      if (cmd === "vc_mic_permission") return "granted";
      if (cmd === "vc_model_download") {
        return await new Promise<ModelStatus>((resolve) => {
          pending.finish = resolve;
        });
      }
      return null;
    });
    render(
      <VoiceControlSection
        vcEnabled={false}
        vcBusy={false}
        uiEnabled
        onToggle={() => {}}
      />,
    );
    const downloads = await screen.findAllByRole("button", { name: "下载" });
    fireEvent.click(downloads[0]);
    await waitFor(() => {
      expect(screen.getByRole("button", { name: "下载中" })).toBeDisabled();
    });
    expect(screen.getByText(/正在连接下载源/)).toBeInTheDocument();
    act(() => {
      onProgress?.({
        payload: { file: "silero", got: 512 * 1024, total: 1024 * 1024 },
      });
    });
    expect(await screen.findByRole("progressbar")).toHaveAttribute(
      "aria-valuenow",
      "50",
    );
    act(() => {
      pending.finish?.(noModels);
    });
    await waitFor(() => {
      expect(screen.queryByRole("progressbar")).not.toBeInTheDocument();
    });
  });

  it("模型状态按 camelCase 读：三份全就绪时三行都显示已就绪且无下载按钮", async () => {
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "vc_model_status")
        return {
          silero: true,
          sensevoice: true,
          sensevoiceTokens: true,
          ready: true,
        };
      if (cmd === "vc_mic_permission") return "granted";
      if (cmd === "vc_hotkey_get") return hotkeyInfo;
      if (cmd === "vc_auto_collapse_get") return false;
      return null;
    });
    render(
      <VoiceControlSection
        vcEnabled={false}
        vcBusy={false}
        uiEnabled
        onToggle={() => {}}
      />,
    );
    expect(await screen.findByText("全部就绪")).toBeInTheDocument();
    const readies = screen.getAllByText("已就绪");
    expect(readies).toHaveLength(3);
    // 就绪状态与下载按钮共用同一尺寸槽位类，字号不随状态切换跳动
    for (const el of readies) expect(el).toHaveClass("btn-sm-action");
    expect(screen.queryByRole("button", { name: "下载" })).not.toBeInTheDocument();
    expect(screen.getByText(/模型就绪。/)).toBeInTheDocument();
  });

  it("下载最后一份词表：wire key 传 sensevoice_tokens，完成后该行切成已就绪", async () => {
    let statusCalls = 0;
    const partial: ModelStatus = {
      silero: true,
      sensevoice: true,
      sensevoiceTokens: false,
      ready: false,
    };
    const allReady: ModelStatus = {
      silero: true,
      sensevoice: true,
      sensevoiceTokens: true,
      ready: true,
    };
    mocks.invokeMock.mockImplementation(async (cmd: string, args?: unknown) => {
      if (cmd === "vc_model_status") {
        statusCalls += 1;
        return statusCalls === 1 ? partial : allReady;
      }
      if (cmd === "vc_mic_permission") return "granted";
      if (cmd === "vc_hotkey_get") return hotkeyInfo;
      if (cmd === "vc_auto_collapse_get") return false;
      if (cmd === "vc_model_download") {
        expect(args).toEqual({ key: "sensevoice_tokens" });
        return allReady;
      }
      return null;
    });
    render(
      <VoiceControlSection
        vcEnabled={false}
        vcBusy={false}
        uiEnabled
        onToggle={() => {}}
      />,
    );
    const downloads = await screen.findAllByRole("button", { name: "下载" });
    expect(downloads).toHaveLength(1);
    expect(screen.getAllByText("已就绪")).toHaveLength(2);
    expect(screen.getByText("已就绪 2/3")).toBeInTheDocument();
    fireEvent.click(downloads[0]);
    expect(await screen.findByText("全部就绪")).toBeInTheDocument();
    expect(screen.getAllByText("已就绪")).toHaveLength(3);
    expect(screen.queryByRole("button", { name: "下载" })).not.toBeInTheDocument();
    expect(mocks.invokeMock).toHaveBeenCalledWith("vc_model_download", {
      key: "sensevoice_tokens",
    });
  });

  it("模型状态读取失败：显示错误与重试，重试成功后恢复列表", async () => {
    let fail = true;
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "vc_model_status") {
        if (fail) {
          throw { code: "INTERNAL", message: "状态读取失败", recoverable: false };
        }
        return {
          silero: true,
          sensevoice: true,
          sensevoiceTokens: true,
          ready: true,
        };
      }
      if (cmd === "vc_mic_permission") return "granted";
      if (cmd === "vc_hotkey_get") return hotkeyInfo;
      if (cmd === "vc_auto_collapse_get") return false;
      if (cmd === "vc_blocklist_get") return [];
      if (cmd === "vc_trace_shots_info") return { count: 0, bytes: 0 };
      return null;
    });
    render(
      <VoiceControlSection
        vcEnabled={false}
        vcBusy={false}
        uiEnabled
        onToggle={() => {}}
      />,
    );
    expect(await screen.findByRole("alert")).toHaveTextContent("状态读取失败");
    fail = false;
    fireEvent.click(screen.getByRole("button", { name: "重试" }));
    expect(await screen.findByText("全部就绪")).toBeInTheDocument();
    expect(screen.getAllByText("已就绪")).toHaveLength(3);
  });

  it("麦克风未决定：点「授权麦克风」调用系统授权并更新状态", async () => {
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "vc_model_status") return noModels;
      if (cmd === "vc_mic_permission") return "not_determined";
      if (cmd === "vc_request_mic_permission") return "granted";
      return null;
    });
    render(
      <VoiceControlSection
        vcEnabled={false}
        vcBusy={false}
        uiEnabled
        onToggle={() => {}}
      />,
    );
    const btn = await screen.findByRole("button", { name: "授权麦克风" });
    expect(screen.getByText("未授权")).toBeInTheDocument();
    fireEvent.click(btn);
    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith("vc_request_mic_permission");
    });
    expect(await screen.findByText("已授权")).toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: "授权麦克风" }),
    ).not.toBeInTheDocument();
  });

  it("麦克风被拒：显示去系统设置指引，点按钮调用跳转命令", async () => {
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "vc_model_status") return noModels;
      if (cmd === "vc_mic_permission") return "denied";
      return null;
    });
    render(
      <VoiceControlSection
        vcEnabled={false}
        vcBusy={false}
        uiEnabled
        onToggle={() => {}}
      />,
    );
    const btn = await screen.findByRole("button", { name: "去系统设置" });
    expect(screen.getByText("已拒绝")).toBeInTheDocument();
    expect(screen.getByText(/隐私与安全性/)).toBeInTheDocument();
    fireEvent.click(btn);
    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith("vc_open_mic_settings");
    });
  });

  it("开关打开且未决定：自动拉起系统授权弹窗", async () => {
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "vc_model_status") return noModels;
      if (cmd === "vc_mic_permission") return "not_determined";
      if (cmd === "vc_request_mic_permission") return "not_determined";
      return null;
    });
    const { rerender } = render(
      <VoiceControlSection
        vcEnabled={false}
        vcBusy={false}
        uiEnabled
        onToggle={() => {}}
      />,
    );
    await screen.findByRole("button", { name: "授权麦克风" });
    expect(mocks.invokeMock).not.toHaveBeenCalledWith(
      "vc_request_mic_permission",
    );
    rerender(
      <VoiceControlSection
        vcEnabled
        vcBusy={false}
        uiEnabled
        onToggle={() => {}}
      />,
    );
    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith(
        "vc_request_mic_permission",
      );
    });
  });

  it("窗口重新聚焦时刷新麦克风授权态", async () => {
    let mic: "denied" | "granted" = "denied";
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "vc_model_status") return noModels;
      if (cmd === "vc_mic_permission") return mic;
      return null;
    });
    render(
      <VoiceControlSection
        vcEnabled={false}
        vcBusy={false}
        uiEnabled
        onToggle={() => {}}
      />,
    );
    await screen.findByRole("button", { name: "去系统设置" });
    mic = "granted";
    act(() => {
      window.dispatchEvent(new Event("focus"));
    });
    expect(await screen.findByText("已授权")).toBeInTheDocument();
  });

  it("热键卡片：显示当前键位、预设与关闭态说明", async () => {
    render(
      <VoiceControlSection
        vcEnabled={false}
        vcBusy={false}
        uiEnabled
        onToggle={() => {}}
      />,
    );
    expect(await screen.findByText("按住说话热键")).toBeInTheDocument();
    expect(
      await screen.findByRole("button", { name: "⌃V · 当前" }),
    ).toBeDisabled();
    expect(screen.getByRole("button", { name: "⌃Q" })).toBeEnabled();
    expect(screen.getByText(/功能关闭时不占用热键/)).toBeInTheDocument();
    expect(screen.getByText(/终端/)).toBeInTheDocument();
  });

  it("热键卡片：点预设调用 vc_hotkey_set 并更新注册状态", async () => {
    mocks.invokeMock.mockImplementation(async (cmd: string, args?: unknown) => {
      if (cmd === "vc_model_status") return noModels;
      if (cmd === "vc_mic_permission") return "granted";
      if (cmd === "vc_hotkey_get") return hotkeyInfo;
      if (cmd === "vc_hotkey_set") {
        expect(args).toEqual({ shortcut: "control+KeyQ" });
        return {
          ...hotkeyInfo,
          shortcut: "control+KeyQ",
          display: "⌃Q",
          isDefault: false,
          registered: true,
          warnings: [],
        };
      }
      return null;
    });
    render(
      <VoiceControlSection
        vcEnabled
        vcBusy={false}
        uiEnabled
        onToggle={() => {}}
      />,
    );
    fireEvent.click(await screen.findByRole("button", { name: "⌃Q" }));
    expect(
      await screen.findByRole("button", { name: "⌃Q · 当前" }),
    ).toBeDisabled();
    expect(await screen.findByText(/状态：已注册/)).toBeInTheDocument();
  });

  it("热键卡片：录制态捕获组合键并忽略纯修饰键", async () => {
    const captured: unknown[] = [];
    mocks.invokeMock.mockImplementation(async (cmd: string, args?: unknown) => {
      if (cmd === "vc_model_status") return noModels;
      if (cmd === "vc_mic_permission") return "granted";
      if (cmd === "vc_hotkey_get") return hotkeyInfo;
      if (cmd === "vc_hotkey_set") {
        captured.push(args);
        return {
          ...hotkeyInfo,
          shortcut: "control+KeyQ",
          display: "⌃Q",
          isDefault: false,
        };
      }
      return null;
    });
    render(
      <VoiceControlSection
        vcEnabled={false}
        vcBusy={false}
        uiEnabled
        onToggle={() => {}}
      />,
    );
    fireEvent.click(await screen.findByRole("button", { name: "修改" }));
    expect(screen.getByRole("button", { name: "取消" })).toBeInTheDocument();
    fireEvent.keyDown(window, {
      key: "Control",
      code: "ControlLeft",
      ctrlKey: true,
    });
    expect(captured).toHaveLength(0);
    fireEvent.keyDown(window, { key: "q", code: "KeyQ", ctrlKey: true });
    await waitFor(() => {
      expect(captured).toEqual([{ shortcut: "control+KeyQ" }]);
    });
    expect(
      await screen.findByRole("button", { name: "修改" }),
    ).toBeInTheDocument();
  });

  it("热键卡片：改键被占用时显示错误并保留录制态", async () => {
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "vc_model_status") return noModels;
      if (cmd === "vc_mic_permission") return "granted";
      if (cmd === "vc_hotkey_get") return hotkeyInfo;
      if (cmd === "vc_hotkey_set") {
        throw {
          code: "VC_HOTKEY_TAKEN",
          message: "热键 ⌃Q 无法注册（可能已被系统或其他应用占用）：boom",
          recoverable: true,
        };
      }
      return null;
    });
    render(
      <VoiceControlSection
        vcEnabled
        vcBusy={false}
        uiEnabled
        onToggle={() => {}}
      />,
    );
    fireEvent.click(await screen.findByRole("button", { name: "修改" }));
    fireEvent.keyDown(window, { key: "q", code: "KeyQ", ctrlKey: true });
    expect(await screen.findByText(/无法注册/)).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "取消" })).toBeInTheDocument();
  });

  it("热键卡片：开启态注册失败显示占用原因", async () => {
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "vc_model_status") return noModels;
      if (cmd === "vc_mic_permission") return "granted";
      if (cmd === "vc_hotkey_get") {
        return { ...hotkeyInfo, registered: false, error: "FailedToRegister" };
      }
      return null;
    });
    render(
      <VoiceControlSection
        vcEnabled
        vcBusy={false}
        uiEnabled
        onToggle={() => {}}
      />,
    );
    expect(await screen.findByText(/热键被占用或注册失败/)).toBeInTheDocument();
    expect(screen.getByText(/FailedToRegister/)).toBeInTheDocument();
    expect(screen.queryByText(/状态：尚未注册/)).not.toBeInTheDocument();
  });

  it("遮蔽名单读取/保存；留痕截图显示占用并一键清除", async () => {
    let shots = { count: 2, bytes: 2048 };
    mocks.invokeMock.mockImplementation(async (cmd: string, args?: unknown) => {
      if (cmd === "vc_model_status") return noModels;
      if (cmd === "vc_mic_permission") return "granted";
      if (cmd === "vc_hotkey_get") return hotkeyInfo;
      if (cmd === "vc_auto_collapse_get") return false;
      if (cmd === "vc_blocklist_get") return ["微信"];
      if (cmd === "vc_blocklist_set") {
        expect(args).toEqual({ apps: ["微信", "Finder"] });
        return ["微信", "Finder"];
      }
      if (cmd === "vc_trace_shots_info") return shots;
      if (cmd === "vc_trace_shots_clear") {
        shots = { count: 0, bytes: 0 };
        return 2;
      }
      return null;
    });
    render(
      <VoiceControlSection
        vcEnabled={false}
        vcBusy={false}
        uiEnabled
        onToggle={() => {}}
      />,
    );
    const area = (await screen.findByLabelText("遮蔽名单")) as HTMLTextAreaElement;
    await waitFor(() => expect(area.value).toBe("微信"));
    fireEvent.change(area, { target: { value: "微信\nFinder" } });
    fireEvent.click(screen.getByRole("button", { name: "保存名单" }));
    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith("vc_blocklist_set", {
        apps: ["微信", "Finder"],
      });
    });
    expect(await screen.findByText("已保存")).toBeInTheDocument();
    expect(screen.getByText("生效 2 个应用")).toBeInTheDocument();

    expect(await screen.findByText(/2 张 · 2\.0 KB/)).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "清除留痕截图" }));
    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith("vc_trace_shots_clear");
    });
    expect(await screen.findByText(/0 张 · 0 B/)).toBeInTheDocument();
    expect(screen.getByText("已清除 2 张留痕截图")).toBeInTheDocument();
  });

  it("自动收起卡片：读取开关并按当前值取反保存", async () => {
    mocks.invokeMock.mockImplementation(async (cmd: string, args?: unknown) => {
      if (cmd === "vc_model_status") return noModels;
      if (cmd === "vc_mic_permission") return "granted";
      if (cmd === "vc_hotkey_get") return hotkeyInfo;
      if (cmd === "vc_auto_collapse_get") return false;
      if (cmd === "vc_auto_collapse_set") {
        expect(args).toEqual({ enabled: true });
        return true;
      }
      return null;
    });
    render(
      <VoiceControlSection
        vcEnabled={false}
        vcBusy={false}
        uiEnabled
        onToggle={() => {}}
      />,
    );
    const toggle = await screen.findByRole("button", {
      name: "完成后自动收起",
    });
    await waitFor(() => expect(toggle).toBeEnabled());
    expect(toggle).toHaveAttribute("aria-pressed", "false");
    expect(toggle).toHaveTextContent("已关闭");
    fireEvent.click(toggle);
    await waitFor(() => {
      expect(toggle).toHaveAttribute("aria-pressed", "true");
    });
    expect(toggle).toHaveTextContent("已开启");
    expect(mocks.invokeMock).toHaveBeenCalledWith("vc_auto_collapse_set", {
      enabled: true,
    });
  });

  it("自动收起设置失败时展示错误并保持原状态", async () => {
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "vc_model_status") return noModels;
      if (cmd === "vc_mic_permission") return "granted";
      if (cmd === "vc_hotkey_get") return hotkeyInfo;
      if (cmd === "vc_auto_collapse_get") return false;
      if (cmd === "vc_auto_collapse_set") throw new Error("磁盘只读");
      if (cmd === "vc_blocklist_get") return [];
      if (cmd === "vc_trace_shots_info") return { count: 0, bytes: 0 };
      return null;
    });
    render(
      <VoiceControlSection
        vcEnabled={false}
        vcBusy={false}
        uiEnabled
        onToggle={() => {}}
      />,
    );
    const toggle = await screen.findByRole("button", {
      name: "完成后自动收起",
    });
    await waitFor(() => expect(toggle).toBeEnabled());
    fireEvent.click(toggle);
    expect(await screen.findByRole("alert")).toHaveTextContent("磁盘只读");
    expect(toggle).toHaveAttribute("aria-pressed", "false");
    expect(toggle).toHaveTextContent("已关闭");
  });

  it("鼠标操作免确认卡片：读取开关并按当前值取反保存", async () => {
    mocks.invokeMock.mockImplementation(async (cmd: string, args?: unknown) => {
      if (cmd === "vc_model_status") return noModels;
      if (cmd === "vc_mic_permission") return "granted";
      if (cmd === "vc_hotkey_get") return hotkeyInfo;
      if (cmd === "vc_auto_collapse_get") return false;
      if (cmd === "vc_mouse_auto_approve_get") return false;
      if (cmd === "vc_mouse_auto_approve_set") {
        expect(args).toEqual({ enabled: true });
        return true;
      }
      if (cmd === "vc_blocklist_get") return [];
      if (cmd === "vc_trace_shots_info") return { count: 0, bytes: 0 };
      if (cmd === "vc_diagnostics_get") return diagnosticsFixture;
      return null;
    });
    render(
      <VoiceControlSection
        vcEnabled={false}
        vcBusy={false}
        uiEnabled
        onToggle={() => {}}
      />,
    );
    const toggle = await screen.findByRole("button", {
      name: "鼠标操作免确认",
    });
    await waitFor(() => expect(toggle).toBeEnabled());
    expect(toggle).toHaveAttribute("aria-pressed", "false");
    expect(toggle).toHaveTextContent("已关闭");
    fireEvent.click(toggle);
    await waitFor(() => {
      expect(toggle).toHaveAttribute("aria-pressed", "true");
    });
    expect(toggle).toHaveTextContent("已开启");
    expect(mocks.invokeMock).toHaveBeenCalledWith("vc_mouse_auto_approve_set", {
      enabled: true,
    });
  });

  it("鼠标操作免确认设置失败时展示错误并保持原状态", async () => {
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "vc_model_status") return noModels;
      if (cmd === "vc_mic_permission") return "granted";
      if (cmd === "vc_hotkey_get") return hotkeyInfo;
      if (cmd === "vc_auto_collapse_get") return false;
      if (cmd === "vc_mouse_auto_approve_get") return false;
      if (cmd === "vc_mouse_auto_approve_set") throw new Error("磁盘只读");
      if (cmd === "vc_blocklist_get") return [];
      if (cmd === "vc_trace_shots_info") return { count: 0, bytes: 0 };
      if (cmd === "vc_diagnostics_get") return diagnosticsFixture;
      return null;
    });
    render(
      <VoiceControlSection
        vcEnabled={false}
        vcBusy={false}
        uiEnabled
        onToggle={() => {}}
      />,
    );
    const toggle = await screen.findByRole("button", {
      name: "鼠标操作免确认",
    });
    await waitFor(() => expect(toggle).toBeEnabled());
    fireEvent.click(toggle);
    expect(await screen.findByRole("alert")).toHaveTextContent("磁盘只读");
    expect(toggle).toHaveAttribute("aria-pressed", "false");
    expect(toggle).toHaveTextContent("已关闭");
  });

  it("遮蔽名单读取失败：显示错误与重试，空文本时禁止保存，输入名单可覆盖保存修复", async () => {
    let fail = true;
    mocks.invokeMock.mockImplementation(async (cmd: string, args?: unknown) => {
      if (cmd === "vc_model_status") return noModels;
      if (cmd === "vc_mic_permission") return "granted";
      if (cmd === "vc_hotkey_get") return hotkeyInfo;
      if (cmd === "vc_auto_collapse_get") return false;
      if (cmd === "vc_blocklist_get") {
        if (fail) throw new Error("名单文件损坏");
        return ["Finder"];
      }
      if (cmd === "vc_blocklist_set") {
        expect(args).toEqual({ apps: ["Finder", "微信"] });
        return ["Finder", "微信"];
      }
      if (cmd === "vc_trace_shots_info") return { count: 0, bytes: 0 };
      return null;
    });
    render(
      <VoiceControlSection
        vcEnabled={false}
        vcBusy={false}
        uiEnabled
        onToggle={() => {}}
      />,
    );
    expect(await screen.findByRole("alert")).toHaveTextContent("名单文件损坏");
    const save = screen.getByRole("button", { name: "保存名单" });
    expect(save).toBeDisabled();

    // 读取失败时可直接输入完整名单覆盖保存修复
    const area = screen.getByLabelText("遮蔽名单") as HTMLTextAreaElement;
    fireEvent.change(area, { target: { value: "Finder\n微信" } });
    expect(save).toBeEnabled();
    fireEvent.click(save);
    expect(await screen.findByText("已保存")).toBeInTheDocument();
    expect(screen.getByText("生效 2 个应用")).toBeInTheDocument();
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  });

  it("遮蔽名单读取失败后点重试恢复列表", async () => {
    let fail = true;
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "vc_model_status") return noModels;
      if (cmd === "vc_mic_permission") return "granted";
      if (cmd === "vc_hotkey_get") return hotkeyInfo;
      if (cmd === "vc_auto_collapse_get") return false;
      if (cmd === "vc_blocklist_get") {
        if (fail) throw new Error("读取失败");
        return ["微信"];
      }
      if (cmd === "vc_trace_shots_info") return { count: 0, bytes: 0 };
      return null;
    });
    render(
      <VoiceControlSection
        vcEnabled={false}
        vcBusy={false}
        uiEnabled
        onToggle={() => {}}
      />,
    );
    expect(await screen.findByRole("alert")).toHaveTextContent("读取失败");
    fail = false;
    fireEvent.click(screen.getByRole("button", { name: "重试" }));
    await waitFor(() => {
      expect(
        (screen.getByLabelText("遮蔽名单") as HTMLTextAreaElement).value,
      ).toBe("微信");
    });
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  });

  it("清除留痕截图后刷新统计失败：给出部分成功提示而不静默", async () => {
    let cleared = false;
    let infoCalls = 0;
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "vc_model_status") return noModels;
      if (cmd === "vc_mic_permission") return "granted";
      if (cmd === "vc_hotkey_get") return hotkeyInfo;
      if (cmd === "vc_auto_collapse_get") return false;
      if (cmd === "vc_blocklist_get") return [];
      if (cmd === "vc_trace_shots_info") {
        infoCalls += 1;
        if (cleared) throw new Error("磁盘读取失败");
        return { count: 2, bytes: 2048 };
      }
      if (cmd === "vc_trace_shots_clear") {
        cleared = true;
        return 2;
      }
      return null;
    });
    render(
      <VoiceControlSection
        vcEnabled={false}
        vcBusy={false}
        uiEnabled
        onToggle={() => {}}
      />,
    );
    const clear = await screen.findByRole("button", { name: "清除留痕截图" });
    await waitFor(() => expect(clear).toBeEnabled());
    fireEvent.click(clear);
    expect(
      await screen.findByText("已清除 2 张，但刷新统计失败，请重试"),
    ).toBeInTheDocument();
    expect(infoCalls).toBeGreaterThanOrEqual(2);
  });

  it("开关从关到开时刷新热键注册状态", async () => {
    let enabled = false;
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "vc_model_status") return noModels;
      if (cmd === "vc_mic_permission") return "granted";
      if (cmd === "vc_hotkey_get") {
        return { ...hotkeyInfo, registered: enabled };
      }
      return null;
    });
    const { rerender } = render(
      <VoiceControlSection
        vcEnabled={false}
        vcBusy={false}
        uiEnabled
        onToggle={() => {}}
      />,
    );
    expect(await screen.findByText(/功能关闭时不占用热键/)).toBeInTheDocument();
    enabled = true;
    rerender(
      <VoiceControlSection
        vcEnabled
        vcBusy={false}
        uiEnabled
        onToggle={() => {}}
      />,
    );
    expect(await screen.findByText(/状态：已注册/)).toBeInTheDocument();
  });
  it("操控模型与视觉探针：选择条目保存并调用探针显示结果", async () => {
    const modelInfo = {
      current: null,
      options: [
        {
          id: "m-vision",
          label: "视觉模型",
          model: "gpt-4o",
          provider: "openai",
          enabled: true,
          vendor: "openai",
        },
        {
          id: "m-off",
          label: "停用模型",
          model: "old-1",
          provider: "anthropic",
          enabled: false,
          vendor: null,
        },
      ],
    };
    const calls: Array<{ cmd: string; args: Record<string, unknown> | undefined }> = [];
    mocks.invokeMock.mockImplementation(
      async (cmd: string, args?: Record<string, unknown>) => {
        calls.push({ cmd, args });
        if (cmd === "vc_model_status") return noModels;
        if (cmd === "vc_mic_permission") return "granted";
        if (cmd === "vc_hotkey_get") return hotkeyInfo;
        if (cmd === "vc_auto_collapse_get") return false;
        if (cmd === "vc_blocklist_get") return [];
        if (cmd === "vc_trace_shots_info") return { count: 0, bytes: 0 };
        if (cmd === "vc_voice_model_get") return modelInfo;
        if (cmd === "vc_voice_model_set") return args?.entryId ?? null;
        if (cmd === "vc_probe_model") {
          return {
            seesImage: false,
            detail: "模型回复无法查看图片：无法查看",
            model: "old-1",
            cached: false,
          };
        }
        return null;
      },
    );
    render(
      <VoiceControlSection
        vcEnabled={false}
        vcBusy={false}
        uiEnabled
        onToggle={() => {}}
      />,
    );
    const select = await screen.findByLabelText("操控模型");
    expect(select).toHaveValue("");
    expect(screen.getByRole("option", { name: /停用模型/ })).toBeDisabled();
    fireEvent.change(select, { target: { value: "m-vision" } });
    await waitFor(() =>
      expect(
        calls.some(
          (c) =>
            c.cmd === "vc_voice_model_set" && c.args?.entryId === "m-vision",
        ),
      ).toBe(true),
    );
    await waitFor(() => expect(select).toHaveValue("m-vision"));

    fireEvent.click(screen.getByRole("button", { name: "测试视觉能力" }));
    await waitFor(() =>
      expect(
        calls.some(
          (c) =>
            c.cmd === "vc_probe_model" &&
            c.args?.modelId === "m-vision" &&
            c.args?.force === true,
        ),
      ).toBe(true),
    );
    expect(
      await screen.findByText(
        "不能看图：模型回复无法查看图片：无法查看",
      ),
    ).toBeInTheDocument();
  });

  it("视觉探针失败显示错误提示", async () => {
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "vc_model_status") return noModels;
      if (cmd === "vc_mic_permission") return "granted";
      if (cmd === "vc_hotkey_get") return hotkeyInfo;
      if (cmd === "vc_auto_collapse_get") return false;
      if (cmd === "vc_blocklist_get") return [];
      if (cmd === "vc_trace_shots_info") return { count: 0, bytes: 0 };
      if (cmd === "vc_voice_model_get") return { current: null, options: [] };
      if (cmd === "vc_probe_model") throw new Error("网络不可用");
      return null;
    });
    render(
      <VoiceControlSection
        vcEnabled={false}
        vcBusy={false}
        uiEnabled
        onToggle={() => {}}
      />,
    );
    await screen.findByLabelText("操控模型");
    fireEvent.click(screen.getByRole("button", { name: "测试视觉能力" }));
    const alert = await screen.findByRole("alert");
    expect(alert).toHaveTextContent("网络不可用");
  });


  it("只读诊断行显示开关/权限/模型/热键/免提与最近延迟条数", async () => {
    render(
      <VoiceControlSection
        vcEnabled
        vcBusy={false}
        uiEnabled
        onToggle={() => {}}
      />,
    );
    const line = await screen.findByTestId("vc-diagnostics-line");
    expect(line).toHaveAttribute("role", "status");
    await waitFor(() => {
      expect(line).toHaveTextContent("语音开关 已开");
      expect(line).toHaveTextContent("界面自动化 已开");
      expect(line).toHaveTextContent("语音模型 就绪");
      expect(line).toHaveTextContent("麦克风 已授权");
      expect(line).toHaveTextContent("热键 已注册");
      expect(line).toHaveTextContent("免提 未开启");
      expect(line).toHaveTextContent("最近延迟 1 条");
    });
  });

  it("诊断命令失败时在只读诊断行显示可读错误", async () => {
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "vc_model_status") return noModels;
      if (cmd === "vc_mic_permission") return "granted";
      if (cmd === "vc_hotkey_get") return hotkeyInfo;
      if (cmd === "vc_auto_collapse_get") return false;
      if (cmd === "vc_blocklist_get") return [];
      if (cmd === "vc_trace_shots_info") return { count: 0, bytes: 0 };
      if (cmd === "vc_diagnostics_get") {
        throw new Error("诊断服务不可用");
      }
      return null;
    });
    render(
      <VoiceControlSection
        vcEnabled
        vcBusy={false}
        uiEnabled
        onToggle={() => {}}
      />,
    );
    const line = await screen.findByTestId("vc-diagnostics-line");
    expect(line).toHaveAttribute("role", "status");
    await waitFor(() => {
      expect(line).toHaveTextContent("诊断不可用");
      expect(line).toHaveTextContent("诊断服务不可用");
    });
  });

  it("诊断记录缺少模型段字段时显示返回格式异常", async () => {
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "vc_model_status") return noModels;
      if (cmd === "vc_mic_permission") return "granted";
      if (cmd === "vc_hotkey_get") return hotkeyInfo;
      if (cmd === "vc_auto_collapse_get") return false;
      if (cmd === "vc_blocklist_get") return [];
      if (cmd === "vc_trace_shots_info") return { count: 0, bytes: 0 };
      if (cmd === "vc_diagnostics_get") {
        const legacy = {
          ...diagnosticsFixture.recentLatencies[0],
        } as Record<string, unknown>;
        delete legacy.modelFirstMs;
        delete legacy.modelMs;
        delete legacy.firstToolMs;
        delete legacy.llmCalls;
        return { ...diagnosticsFixture, recentLatencies: [legacy] };
      }
      return null;
    });
    render(
      <VoiceControlSection
        vcEnabled
        vcBusy={false}
        uiEnabled
        onToggle={() => {}}
      />,
    );
    const line = await screen.findByTestId("vc-diagnostics-line");
    await waitFor(() => {
      expect(line).toHaveTextContent("诊断不可用");
      expect(line).toHaveTextContent("返回格式异常");
    });
  });

});
