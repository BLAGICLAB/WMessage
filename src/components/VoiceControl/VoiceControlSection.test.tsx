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

let onProgress: ((e: { payload: { file: string; got: number; total: number } }) => void) | null =
  null;

beforeEach(() => {
  onProgress = null;
  mocks.invokeMock.mockReset();
  mocks.invokeMock.mockImplementation(async (cmd: string) => {
    if (cmd === "vc_model_status") return noModels;
    if (cmd === "vc_mic_permission") return "granted";
    if (cmd === "vc_request_mic_permission") return "granted";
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
});
