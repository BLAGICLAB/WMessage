import { describe, it, expect, vi, beforeEach, afterEach } from "vitest";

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

import { ensureNotifyPermission } from "./notifyPermission";

beforeEach(() => {
  mocks.invokeMock.mockReset();
  mocks.invokeMock.mockResolvedValue(undefined);
  mocks.isPermissionGrantedMock.mockReset();
  mocks.requestPermissionMock.mockReset();
  mocks.isPermissionGrantedMock.mockResolvedValue(true);
  mocks.requestPermissionMock.mockResolvedValue("granted");
});

afterEach(() => {
  vi.restoreAllMocks();
});

describe("ensureNotifyPermission", () => {
  it("已授权：不请求授权，也不发服务告警", async () => {
    await ensureNotifyPermission();
    expect(mocks.requestPermissionMock).not.toHaveBeenCalled();
    expect(mocks.invokeMock).not.toHaveBeenCalled();
  });

  it("未授权且用户拒绝：调 frontend_service_alert 上报标题与正文", async () => {
    mocks.isPermissionGrantedMock.mockResolvedValue(false);
    mocks.requestPermissionMock.mockResolvedValue("denied");
    await ensureNotifyPermission();
    expect(mocks.invokeMock).toHaveBeenCalledWith("frontend_service_alert", {
      title: "系统通知未授权",
      body: "提醒与任务截止通知将静默失败。请在系统设置 → 通知里允许本应用，重启应用后生效。",
    });
  });

  it("未授权但请求后授权通过：不告警", async () => {
    mocks.isPermissionGrantedMock.mockResolvedValue(false);
    mocks.requestPermissionMock.mockResolvedValue("granted");
    await ensureNotifyPermission();
    expect(mocks.requestPermissionMock).toHaveBeenCalledTimes(1);
    expect(mocks.invokeMock).not.toHaveBeenCalled();
  });

  it("授权流程抛错：只留 console 痕迹，不上抛、不发告警", async () => {
    const errSpy = vi.spyOn(console, "error").mockImplementation(() => {});
    mocks.isPermissionGrantedMock.mockResolvedValue(false);
    mocks.requestPermissionMock.mockRejectedValue(new Error("plugin unavailable"));
    await expect(ensureNotifyPermission()).resolves.toBeUndefined();
    expect(errSpy).toHaveBeenCalledWith(
      "[notify] requestPermission failed",
      expect.any(Error),
    );
    expect(mocks.invokeMock).not.toHaveBeenCalled();
  });
});
