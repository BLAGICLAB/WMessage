// TrustedAppsField（设置页「机器人」分区 · UI 自动化信任应用）单测。
//
// 盯住四件容易出事的：① 当前窗口应用候选可一键加入、已信任的不重复加；
// ② 名字片段（Chrome）未命中系统上报名（Google Chrome）时给出未匹配提示与
// 一键纠正；③ 写应用标识（Bundle ID）时按命中处理；④ 候选读取失败要报错，
// 不能假装「全部未匹配」。

import { useState } from "react";
import { describe, it, expect, vi, beforeEach, afterEach } from "vitest";
import { render, screen, fireEvent, waitFor, cleanup } from "@testing-library/react";

const invokeMock = vi.fn();
vi.mock("@tauri-apps/api/core", () => ({
  invoke: (...args: unknown[]) => invokeMock(...args),
}));

import { TrustedAppsField } from "./TrustedAppsField";

function setup(initial: string[]) {
  const onChange = vi.fn();
  function Harness() {
    const [value, setValue] = useState(initial);
    return (
      <TrustedAppsField
        value={value}
        onChange={(next) => {
          onChange(next);
          setValue(next);
        }}
      />
    );
  }
  render(<Harness />);
  return { onChange };
}

describe("TrustedAppsField", () => {
  beforeEach(() => {
    invokeMock.mockReset();
  });
  afterEach(cleanup);

  it("列出候选并一键加入；已信任的候选禁用（按应用标识命中也不重复加）", async () => {
    invokeMock.mockResolvedValue([
      { app: "Google Chrome", appId: "com.google.Chrome" },
      { app: "Finder" },
    ]);
    const { onChange } = setup(["com.google.Chrome"]);
    const addFinder = await screen.findByRole("button", { name: "添加 Finder" });
    expect(
      screen.getByRole("button", { name: "已信任 Google Chrome" }),
    ).toBeDisabled();
    fireEvent.click(addFinder);
    expect(onChange).toHaveBeenCalledWith(["com.google.Chrome", "Finder"]);
  });

  it("名字片段未命中 → 未匹配提示 + 一键改为系统上报应用名", async () => {
    invokeMock.mockResolvedValue([
      { app: "Google Chrome", appId: "com.google.Chrome" },
      { app: "Finder" },
    ]);
    const { onChange } = setup(["Chrome"]);
    const fix = await screen.findByRole("button", {
      name: "改为「Google Chrome」",
    });
    expect(screen.getByTestId("trusted-app-unmatched").textContent).toContain(
      "Chrome",
    );
    fireEvent.click(fix);
    expect(onChange).toHaveBeenCalledWith(["Google Chrome"]);
    // 替换后候选按钮变成已信任
    expect(
      await screen.findByRole("button", { name: "已信任 Google Chrome" }),
    ).toBeDisabled();
  });

  it("按应用标识配置时视为已匹配，不弹未匹配提示", async () => {
    invokeMock.mockResolvedValue([
      { app: "Google Chrome", appId: "com.google.Chrome" },
    ]);
    setup(["com.google.Chrome"]);
    await screen.findByTestId("trusted-app-candidates");
    expect(screen.queryByTestId("trusted-app-unmatched")).toBeNull();
  });

  it("候选读取失败报错且不显示未匹配提示；重试后恢复候选", async () => {
    invokeMock
      .mockRejectedValueOnce(new Error("辅助功能未授权"))
      .mockResolvedValueOnce([{ app: "Finder" }]);
    setup(["Chrome"]);
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "读取当前窗口应用失败：辅助功能未授权",
    );
    expect(screen.queryByTestId("trusted-app-unmatched")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "重试" }));
    expect(
      await screen.findByRole("button", { name: "添加 Finder" }),
    ).toBeInTheDocument();
    expect(screen.getByTestId("trusted-app-unmatched")).toBeInTheDocument();
  });

  it("手动添加应用名或应用标识；重复与空白不追加", async () => {
    invokeMock.mockResolvedValue([]);
    const { onChange } = setup(["微信"]);
    const input = screen.getByLabelText("手动添加信任应用");
    fireEvent.change(input, { target: { value: " 微信 " } });
    fireEvent.click(screen.getByRole("button", { name: "添加" }));
    expect(onChange).not.toHaveBeenCalled();
    fireEvent.change(input, { target: { value: " com.apple.Safari " } });
    fireEvent.click(screen.getByRole("button", { name: "添加" }));
    expect(onChange).toHaveBeenCalledWith(["微信", "com.apple.Safari"]);
  });

  it("移除条目", async () => {
    invokeMock.mockResolvedValue([]);
    const { onChange } = setup(["微信", "Finder"]);
    await screen.findByText(/当前没有可接管的窗口应用/);
    fireEvent.click(screen.getByRole("button", { name: "移除 微信" }));
    expect(onChange).toHaveBeenCalledWith(["Finder"]);
  });

  it("无窗口应用时给出空候选提示", async () => {
    invokeMock.mockResolvedValue([]);
    setup([]);
    expect(
      await screen.findByText(/当前没有可接管的窗口应用/),
    ).toBeInTheDocument();
    expect(
      screen.getByText(/尚未信任任何应用/),
    ).toBeInTheDocument();
  });

  it("候选调用的是 ui_trusted_app_candidates 命令", async () => {
    invokeMock.mockResolvedValue([]);
    setup([]);
    await waitFor(() => {
      expect(invokeMock).toHaveBeenCalledWith("ui_trusted_app_candidates");
    });
  });
});
