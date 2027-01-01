import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { TtsSettingsCard } from "./TtsSettingsCard";
import {
  DEFAULT_VOICE_TTS_SETTINGS,
  getVoiceTtsSettings,
  setVoiceTtsSettings,
  type VoiceTtsSettings,
} from "./voiceTtsStore";

const mocks = vi.hoisted(() => ({
  invokeMock: vi.fn(),
  listeners: new Map<string, (e: { payload: unknown }) => void>(),
}));

vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.invokeMock }));
vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn(
    async (event: string, cb: (e: { payload: unknown }) => void) => {
      mocks.listeners.set(event, cb);
      return () => {
        mocks.listeners.delete(event);
      };
    },
  ),
}));

const voicesFixture = [
  { id: "zh-cn-premium", name: "婷婷", locale: "zh-CN", quality: "premium" },
  { id: "zh-cn-enhanced", name: "美佳", locale: "zh-CN", quality: "enhanced" },
];

const naturalVoicesFixture = [
  { id: "Junhao", group: "中文男声", description: "欢迎关注模思智能" },
  { id: "Xiaoyu", group: "中文女声", description: "明星" },
];

let savedFixture: VoiceTtsSettings;

beforeEach(() => {
  mocks.listeners.clear();
  mocks.invokeMock.mockReset();
  setVoiceTtsSettings({ ...DEFAULT_VOICE_TTS_SETTINGS });
  savedFixture = {
    ...DEFAULT_VOICE_TTS_SETTINGS,
    rate: 1.25,
    scope: "voice",
  };
  mocks.invokeMock.mockImplementation(
    async (cmd: string, args?: unknown) => {
      if (cmd === "tts_get_settings") return savedFixture;
      if (cmd === "tts_voices") return voicesFixture;
      if (cmd === "tts_natural_voices") return naturalVoicesFixture;
      if (cmd === "tts_set_settings") {
        const settings = (args as { settings?: VoiceTtsSettings })?.settings;
        return settings ?? null;
      }
      if (cmd === "tts_speak" || cmd === "tts_stop") return null;
      return null;
    },
  );
});

async function renderReady() {
  const view = render(<TtsSettingsCard />);
  await screen.findByRole("option", { name: "婷婷（zh-CN · 高级）" });
  return view;
}

describe("TtsSettingsCard", () => {
  it("加载已保存设置与系统音色：语速按 0.1 归一化，范围回显", async () => {
    await renderReady();
    const toggle = screen.getByRole("switch", { name: "开启语音回复朗读" });
    expect(toggle).toHaveAttribute("aria-checked", "false");
    expect(toggle).toBeEnabled();
    expect(screen.getByText("语速（1.3×）")).toBeInTheDocument();
    const scope = screen.getByLabelText("朗读范围") as HTMLSelectElement;
    expect(scope.value).toBe("voice");
    expect(
      screen.getByRole("option", { name: "美佳（zh-CN · 增强）" }),
    ).toBeInTheDocument();
  });

  it("打开开关：保存设置并同步共享 store", async () => {
    await renderReady();
    fireEvent.click(screen.getByRole("switch", { name: "开启语音回复朗读" }));
    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith("tts_set_settings", {
        settings: expect.objectContaining({
          enabled: true,
          rate: 1.3,
          scope: "voice",
        }),
      });
    });
    await waitFor(() => {
      expect(getVoiceTtsSettings().enabled).toBe(true);
      expect(
        screen.getByRole("switch", { name: "开启语音回复朗读" }),
      ).toHaveAttribute("aria-checked", "true");
    });
  });

  it("切换音色与朗读范围会分别保存", async () => {
    await renderReady();
    fireEvent.change(screen.getByLabelText("系统音色"), {
      target: { value: "zh-cn-enhanced" },
    });
    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith("tts_set_settings", {
        settings: expect.objectContaining({ voiceId: "zh-cn-enhanced" }),
      });
    });
    await waitFor(() =>
      expect(screen.getByLabelText("系统音色")).toBeEnabled(),
    );
    fireEvent.change(screen.getByLabelText("朗读范围"), {
      target: { value: "all" },
    });
    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith("tts_set_settings", {
        settings: expect.objectContaining({ scope: "all" }),
      });
    });
  });

  it("拖动语速先本地回显，防抖后再保存", async () => {
    await renderReady();
    const slider = screen.getByLabelText(/语速/);
    fireEvent.change(slider, { target: { value: "1.5" } });
    expect(screen.getByText("语速（1.5×）")).toBeInTheDocument();
    await waitFor(
      () => {
        expect(mocks.invokeMock).toHaveBeenCalledWith("tts_set_settings", {
          settings: expect.objectContaining({ rate: 1.5 }),
        });
      },
      { timeout: 1500 },
    );
  });

  it("试听发 preview 请求，朗读状态驱动停止按钮", async () => {
    await renderReady();
    const stop = screen.getByRole("button", { name: "停止朗读" });
    expect(stop).toBeDisabled();
    fireEvent.click(screen.getByRole("button", { name: "试听" }));
    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith("tts_speak", {
        turnId: "preview",
        seq: 0,
        text: "你好，这是系统音色朗读测试。",
        preview: true,
      });
    });
    act(() => {
      mocks.listeners.get("vc-tts-state")?.({
        payload: { phase: "speaking", turnId: "preview", seq: 0 },
      });
    });
    expect(screen.getByText("正在朗读…")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "停止朗读" })).toBeEnabled();
    fireEvent.click(screen.getByRole("button", { name: "停止朗读" }));
    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith("tts_stop");
    });
    await waitFor(() => {
      expect(screen.queryByText("正在朗读…")).not.toBeInTheDocument();
    });
  });

  it("试听失败给出错误提示并复位朗读状态", async () => {
    await renderReady();
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "tts_speak") throw new Error("所选系统音色不可用");
      return null;
    });
    fireEvent.click(screen.getByRole("button", { name: "试听" }));
    const alert = await screen.findByRole("alert");
    expect(alert).toHaveTextContent("所选系统音色不可用");
    expect(screen.queryByText("正在朗读…")).not.toBeInTheDocument();
  });

  it("无中文音色：开关与试听禁用并给安装指引，不弹错误", async () => {
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "tts_get_settings") return savedFixture;
      if (cmd === "tts_voices") return [];
      return null;
    });
    render(<TtsSettingsCard />);
    await screen.findByText(/未检测到中文系统音色/);
    expect(
      screen.getByRole("switch", { name: "开启语音回复朗读" }),
    ).toBeDisabled();
    expect(screen.getByRole("button", { name: "试听" })).toBeDisabled();
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  });

  it("读取音色失败：提示错误并不崩溃", async () => {
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "tts_get_settings") return savedFixture;
      if (cmd === "tts_voices") throw new Error("枚举失败");
      return null;
    });
    render(<TtsSettingsCard />);
    const alert = await screen.findByRole("alert");
    expect(alert).toHaveTextContent("枚举失败");
  });

  it("保存失败：展示错误且开关状态不变", async () => {
    await renderReady();
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "tts_set_settings") throw new Error("磁盘只读");
      return null;
    });
    fireEvent.click(screen.getByRole("switch", { name: "开启语音回复朗读" }));
    const alert = await screen.findByRole("alert");
    expect(alert).toHaveTextContent("磁盘只读");
    expect(
      screen.getByRole("switch", { name: "开启语音回复朗读" }),
    ).toHaveAttribute("aria-checked", "false");
    expect(getVoiceTtsSettings().enabled).toBe(false);
  });

  it("切换音色档为自然：保存 engine 并显示自然音色说明与下载入口", async () => {
    await renderReady();
    fireEvent.change(screen.getByLabelText("音色档位"), {
      target: { value: "natural" },
    });
    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith("tts_set_settings", {
        settings: expect.objectContaining({ engine: "natural" }),
      });
    });
    expect(
      await screen.findByRole("option", {
        name: "Junhao（中文男声 · 欢迎关注模思智能）",
      }),
    ).toBeInTheDocument();
    expect(
      screen.getByRole("option", { name: "Xiaoyu（中文女声 · 明星）" }),
    ).toBeInTheDocument();
    expect(screen.getByLabelText("自然音色")).toHaveValue("Junhao");
    expect(screen.getByText(/内置 18 个参考音色/)).toBeInTheDocument();
    expect(screen.queryByLabelText("系统音色")).not.toBeInTheDocument();
    expect(screen.queryByLabelText(/语速/)).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "下载模型" })).toBeEnabled();
    expect(
      screen.getByRole("switch", { name: "开启语音回复朗读" }),
    ).toBeDisabled();
    expect(screen.getByRole("button", { name: "试听" })).toBeDisabled();
    expect(screen.getByText(/自然音色模型尚未下载/)).toBeInTheDocument();
  });

  it("自然档已下载：试听发自然文本，降级原因以状态提示展示且可强制重试", async () => {
    savedFixture = { ...DEFAULT_VOICE_TTS_SETTINGS, engine: "natural" };
    mocks.invokeMock.mockImplementation(
      async (cmd: string, args?: unknown) => {
        if (cmd === "tts_get_settings") return savedFixture;
        if (cmd === "tts_voices") return voicesFixture;
        if (cmd === "tts_natural_voices") return naturalVoicesFixture;
        if (cmd === "tts_natural_status") {
          return {
            ready: true,
            downloading: false,
            totalBytes: 716921866,
            receivedBytes: 716921866,
            currentFile: "",
            degradedReason: "当前设备合成速度不足",
          };
        }
        if (cmd === "tts_set_settings") {
          const settings = (args as { settings?: VoiceTtsSettings })?.settings;
          return settings ?? null;
        }
        return null;
      },
    );
    render(<TtsSettingsCard />);
    expect(
      await screen.findByText(/当前设备合成速度不足/),
    ).toBeInTheDocument();
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
    expect(screen.getByText("已下载")).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: "删除模型" }),
    ).toBeInTheDocument();
    expect(
      screen.getByRole("switch", { name: "开启语音回复朗读" }),
    ).toBeEnabled();
    expect(screen.getByRole("button", { name: "试听" })).toBeEnabled();
    fireEvent.click(screen.getByRole("button", { name: "试听" }));
    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith("tts_speak", {
        turnId: "preview",
        seq: 0,
        text: "你好，这是自然音色朗读测试。",
        preview: true,
      });
    });
  });

  it("自然档回退事件只刷新降级提示，不作为错误 alert 弹出", async () => {
    savedFixture = { ...DEFAULT_VOICE_TTS_SETTINGS, engine: "natural" };
    let degraded = "";
    mocks.invokeMock.mockImplementation(
      async (cmd: string, args?: unknown) => {
        if (cmd === "tts_get_settings") return savedFixture;
        if (cmd === "tts_voices") return voicesFixture;
        if (cmd === "tts_natural_voices") return naturalVoicesFixture;
        if (cmd === "tts_natural_status") {
          return {
            ready: true,
            downloading: false,
            totalBytes: 716921866,
            receivedBytes: 716921866,
            currentFile: "",
            ...(degraded ? { degradedReason: degraded } : {}),
          };
        }
        if (cmd === "tts_set_settings") {
          const settings = (args as { settings?: VoiceTtsSettings })?.settings;
          return settings ?? null;
        }
        return null;
      },
    );
    render(<TtsSettingsCard />);
    await screen.findByRole("option", {
      name: "Junhao（中文男声 · 欢迎关注模思智能）",
    });
    degraded = "模型文件缺失";
    act(() => {
      mocks.listeners.get("vc-tts-state")?.({
        payload: {
          phase: "error",
          code: "natural_fallback",
          message: "自然音色不可用，已自动改用系统音色：模型文件缺失",
        },
      });
    });
    expect(
      await screen.findByText(/上次自然音色朗读失败，已自动回退系统音色：模型文件缺失/),
    ).toBeInTheDocument();
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  });

  it("自然档未下载：开关与试听禁用，下载显示进度，完成后可删除", async () => {
    savedFixture = { ...DEFAULT_VOICE_TTS_SETTINGS, engine: "natural" };
    const readyStatus = {
      ready: true,
      downloading: false,
      totalBytes: 716921866,
      receivedBytes: 716921866,
      currentFile: "",
    };
    const emptyStatus = {
      ready: false,
      downloading: false,
      totalBytes: 716921866,
      receivedBytes: 0,
      currentFile: "",
    };
    let downloaded = false;
    let finishDownload: ((status: unknown) => void) | null = null;
    mocks.invokeMock.mockImplementation(
      async (cmd: string, args?: unknown) => {
        if (cmd === "tts_get_settings") return savedFixture;
        if (cmd === "tts_voices") return voicesFixture;
        if (cmd === "tts_natural_voices") return naturalVoicesFixture;
        if (cmd === "tts_natural_status") {
          return downloaded ? readyStatus : emptyStatus;
        }
        if (cmd === "tts_natural_download") {
          return await new Promise((resolve) => {
            finishDownload = resolve;
          });
        }
        if (cmd === "tts_natural_remove") {
          downloaded = false;
          return emptyStatus;
        }
        if (cmd === "tts_set_settings") {
          const settings = (args as { settings?: VoiceTtsSettings })?.settings;
          return settings ?? null;
        }
        return null;
      },
    );
    render(<TtsSettingsCard />);
    const downloadButton = await screen.findByRole("button", {
      name: "下载模型",
    });
    expect(
      screen.getByRole("switch", { name: "开启语音回复朗读" }),
    ).toBeDisabled();
    expect(screen.getByRole("button", { name: "试听" })).toBeDisabled();
    fireEvent.click(downloadButton);
    act(() => {
      mocks.listeners.get("tts-natural-progress")?.({
        payload: {
          file: "moss_tts_global_shared.data",
          overallGot: 358460933,
          overallTotal: 716921866,
        },
      });
    });
    expect(await screen.findByRole("progressbar")).toHaveAttribute(
      "aria-valuenow",
      "50",
    );
    downloaded = true;
    await act(async () => {
      finishDownload?.(readyStatus);
    });
    expect(await screen.findByText("已下载")).toBeInTheDocument();
    expect(screen.queryByRole("progressbar")).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "删除模型" }));
    expect(
      await screen.findByRole("button", { name: "下载模型" }),
    ).toBeInTheDocument();
    expect(mocks.invokeMock).toHaveBeenCalledWith("tts_natural_remove");
  });

  it("自然档切换自然音色：保存 naturalVoice 并同步共享 store", async () => {
    savedFixture = { ...DEFAULT_VOICE_TTS_SETTINGS, engine: "natural" };
    mocks.invokeMock.mockImplementation(
      async (cmd: string, args?: unknown) => {
        if (cmd === "tts_get_settings") return savedFixture;
        if (cmd === "tts_voices") return voicesFixture;
        if (cmd === "tts_natural_voices") return naturalVoicesFixture;
        if (cmd === "tts_natural_status") {
          return {
            ready: true,
            downloading: false,
            totalBytes: 716921866,
            receivedBytes: 716921866,
            currentFile: "",
          };
        }
        if (cmd === "tts_set_settings") {
          const settings = (args as { settings?: VoiceTtsSettings })?.settings;
          return settings ?? null;
        }
        return null;
      },
    );
    render(<TtsSettingsCard />);
    const select = (await screen.findByLabelText(
      "自然音色",
    )) as HTMLSelectElement;
    await screen.findByRole("option", {
      name: "Xiaoyu（中文女声 · 明星）",
    });
    expect(select.value).toBe("Junhao");
    fireEvent.change(select, { target: { value: "Xiaoyu" } });
    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith("tts_set_settings", {
        settings: expect.objectContaining({
          engine: "natural",
          naturalVoice: "Xiaoyu",
        }),
      });
    });
    await waitFor(() => {
      expect(getVoiceTtsSettings().naturalVoice).toBe("Xiaoyu");
    });
  });
});
