// BotToolsSection 本地 HTTP API 卡控件清单与接线测试。

import { describe, it, expect, vi } from "vitest";
import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { BotToolsSection } from "./BotToolsSection";
import type { ApiStatus, SettingsConfig } from "./types";

const baseConfig = {
  bypassLlmOnPreStepHit: true,
} as unknown as SettingsConfig;

function renderSection(over: {
  status?: ApiStatus;
  toggle?: () => Promise<void>;
  copyToken?: () => Promise<void>;
  rotateToken?: () => Promise<void>;
} = {}) {
  const toggle = over.toggle ?? vi.fn(async () => {});
  const copyToken = over.copyToken ?? vi.fn(async () => {});
  const rotateToken = over.rotateToken ?? vi.fn(async () => {});
  render(
    <BotToolsSection
      config={baseConfig}
      setConfig={() => {}}
      configBusy={false}
      status={over.status ?? { enabled: false, port: 4763 }}
      toggle={toggle}
      busy={false}
      error=""
      copyToken={copyToken}
      copied={false}
      rotateToken={rotateToken}
      renderSaveButton={() => <button>保存</button>}
    />,
  );
  return { toggle, copyToken, rotateToken };
}

describe("BotToolsSection 本地 HTTP API 卡", () => {
  it("关闭态：开关行在，令牌与接口说明不显示；点开关调 toggle", async () => {
    const user = userEvent.setup();
    const { toggle } = renderSection({ status: { enabled: false, port: 4763 } });
    expect(screen.getByText("开启外部机器人 API 接口")).toBeInTheDocument();
    expect(screen.getByText("默认关闭，开启后仅监听本机 127.0.0.1")).toBeInTheDocument();
    const btn = screen.getByRole("button", { name: "已关闭" });
    expect(screen.queryByText("访问令牌（Bearer Token）")).not.toBeInTheDocument();
    expect(screen.queryByText(/GET\s+\/api\/health/)).not.toBeInTheDocument();
    await user.click(btn);
    expect(toggle).toHaveBeenCalledTimes(1);
  });

  it("开启态：端口/令牌输入框/复制/重新生成与接口说明五项齐全", async () => {
    const user = userEvent.setup();
    const { copyToken, rotateToken } = renderSection({
      status: { enabled: true, port: 4763, token: "tok-abc-123" },
    });
    expect(screen.getByText("运行中 · http://127.0.0.1:4763")).toBeInTheDocument();
    expect(screen.getByText("访问令牌（Bearer Token）")).toBeInTheDocument();
    const tokenInput = screen.getByDisplayValue("tok-abc-123");
    expect(tokenInput).toHaveAttribute("readonly");
    expect(
      screen.getByRole("button", { name: "已开启" }),
    ).toBeInTheDocument();
    const copyBtn = screen.getByRole("button", { name: "复制" });
    await user.click(copyBtn);
    expect(copyToken).toHaveBeenCalledTimes(1);
    const rotateBtn = screen.getByRole("button", { name: "重新生成" });
    await user.click(rotateBtn);
    expect(rotateToken).toHaveBeenCalledTimes(1);
    expect(
      screen.getByText(/接口（均需 Authorization: Bearer <token>）/),
    ).toBeInTheDocument();
    expect(screen.getByText(/GET\s+\/api\/health/)).toBeInTheDocument();
    expect(screen.getByText(/健康检查（免鉴权，仅服务状态）/)).toBeInTheDocument();
    expect(screen.getByText(/GET\s+\/api\/tasks —/)).toBeInTheDocument();
    expect(screen.getByText(/POST\s+\/api\/tasks —/)).toBeInTheDocument();
    expect(screen.getByText(/GET\s+\/api\/tasks\/:id/)).toBeInTheDocument();
    expect(screen.getByText(/GET\s+\/api\/events/)).toBeInTheDocument();
  });
});
