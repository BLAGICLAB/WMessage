// OnboardingCard 测试：五项状态渲染（未就绪项带提示）/ 「知道了」落 localStorage 不再现。

import { describe, it, expect, vi, beforeEach } from "vitest";
import { render, screen, act } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { OnboardingCard } from "./OnboardingCard";

const mocks = vi.hoisted(() => ({
  invokeMock: vi.fn(),
  isPermissionGrantedMock: vi.fn(),
  requestPermissionMock: vi.fn(),
}));

vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.invokeMock }));
vi.mock("@tauri-apps/plugin-notification", () => ({
  isPermissionGranted: mocks.isPermissionGrantedMock,
  requestPermission: mocks.requestPermissionMock,
}));

beforeEach(() => {
  localStorage.clear();
  mocks.invokeMock.mockClear();
  mocks.isPermissionGrantedMock.mockReset();
  mocks.requestPermissionMock.mockReset();
  mocks.isPermissionGrantedMock.mockResolvedValue(true);
  mocks.requestPermissionMock.mockResolvedValue("granted");
});

function sampleProbe() {
  return { accessibility: true, screenRecording: false, modelDir: true };
}

async function flush() {
  await act(async () => {});
}

describe("OnboardingCard", () => {
  it("五项状态渲染：后端探针 + 通知授权 + API Key，未就绪项带授权提示", async () => {
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "onboarding_probe") return sampleProbe();
      return null;
    });
    render(<OnboardingCard hasApiKey={false} />);
    await flush();
    expect(mocks.invokeMock).toHaveBeenCalledWith("onboarding_probe");
    expect(screen.getByText(/辅助功能权限（就绪）/)).toBeInTheDocument();
    expect(screen.getByText(/屏幕录制权限（未就绪）/)).toBeInTheDocument();
    expect(
      screen.getByText(/未授权时截图工具拿到的是壁纸/),
    ).toBeInTheDocument();
    expect(screen.getByText(/模型 API Key（未就绪）/)).toBeInTheDocument();
    // 通知授权前端自查 granted
    expect(screen.getByText(/系统通知（就绪）/)).toBeInTheDocument();
  });

  it("探针读取失败按未就绪处理不炸卡；「知道了」落 localStorage 后不再渲染", async () => {
    mocks.invokeMock.mockImplementation(async () => {
      throw new Error("boom");
    });
    render(<OnboardingCard hasApiKey />);
    await flush();
    expect(screen.getByText(/辅助功能权限（未就绪）/)).toBeInTheDocument();
    const user = userEvent.setup();
    await user.click(screen.getByRole("button", { name: "关闭首次使用检查" }));
    await flush();
    expect(localStorage.getItem("wmessage-onboarding-dismissed")).toBe("1");
    // 重新挂载（模拟重进设置页）：已关闭的不再现
    render(<OnboardingCard hasApiKey />);
    await flush();
    expect(screen.queryByText("首次使用检查")).toBeNull();
  });
});
