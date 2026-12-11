// BotApiSection 规则编辑器测试：MCP 已挂载工具名进 datalist 补全。

import { describe, it, expect, vi, beforeEach } from "vitest";
import { render, screen, act } from "@testing-library/react";
import { BotApiSection } from "./BotApiSection";
import type { SettingsConfig } from "./types";

const mocks = vi.hoisted(() => ({ invokeMock: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.invokeMock }));

beforeEach(() => {
  mocks.invokeMock.mockClear();
  mocks.invokeMock.mockImplementation(async () => []);
});

const baseConfig = {
  toolRules: [{ tool: "run_python", action: "deny" as const }],
} as unknown as SettingsConfig;

function renderSection() {
  return render(
    <BotApiSection
      config={baseConfig}
      setPermMode={async () => {}}
      configBusy={false}
      setConfig={() => {}}
      renderSaveButton={() => <button>保存</button>}
    />,
  );
}

async function flush() {
  await act(async () => {});
}

describe("BotApiSection 工具权限规则", () => {
  it("MCP 已挂载工具名进 datalist 补全（含消歧后缀的真实名）", async () => {
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "mcp_mounted_tool_names") return ["mcp_pw_browser_navigate", "mcp_fs_read_2"];
      return [];
    });
    renderSection();
    await flush();
    expect(mocks.invokeMock).toHaveBeenCalledWith("mcp_mounted_tool_names");
    const list = document.getElementById("tool-rule-tool-names");
    expect(list).not.toBeNull();
    expect(list?.querySelectorAll("option").length).toBe(2);
    expect(
      list?.querySelector('option[value="mcp_fs_read_2"]'),
    ).not.toBeNull();
    // 既有规则行仍在（手打输入保持自由文本能力）
    expect(screen.getByDisplayValue("run_python")).toBeInTheDocument();
  });

  it("清单读取失败不炸规则编辑器（空 datalist）", async () => {
    mocks.invokeMock.mockImplementation(async () => {
      throw new Error("boom");
    });
    renderSection();
    await flush();
    const list = document.getElementById("tool-rule-tool-names");
    expect(list?.querySelectorAll("option").length).toBe(0);
    expect(screen.getByDisplayValue("run_python")).toBeInTheDocument();
  });
});
