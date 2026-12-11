// DbBackupPanel 测试：备份按钮走 db_backup / 预览弹窗渲染清单并按确认恢复 /
// 用户取消恢复不落暂存。

import { describe, it, expect, vi, beforeEach } from "vitest";
import { render, screen, act } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { DbBackupPanel } from "./DbBackupPanel";
import type { DbBackupPreview } from "../../storage";

const mocks = vi.hoisted(() => ({
  invokeMock: vi.fn(),
  saveMock: vi.fn(),
  openMock: vi.fn(),
}));

vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.invokeMock }));
vi.mock("@tauri-apps/plugin-dialog", () => ({
  save: mocks.saveMock,
  open: mocks.openMock,
}));

beforeEach(() => {
  mocks.invokeMock.mockClear();
  mocks.invokeMock.mockImplementation(async () => null);
  mocks.saveMock.mockReset();
  mocks.openMock.mockReset();
  mocks.saveMock.mockImplementation(async () => null);
  mocks.openMock.mockImplementation(async () => null);
});

function samplePreview(): DbBackupPreview {
  return {
    exportedAt: 1_765_000_000_000,
    appVersion: "0.5.0",
    platform: "macos",
    schemaVersion: 1,
    schemaVersionMatches: true,
    dbBytes: 2048,
    dbSha256: "abc",
    integrity: "quick_check:ok",
    tables: [
      { name: "tasks", rows: 3 },
      { name: "bot_messages", rows: 12 },
    ],
    coverage: [
      { key: "sqlite", label: "库内数据", included: true, note: "" },
      { key: "secrets", label: "系统凭据存储中的密钥", included: false, note: "见需重录清单" },
    ],
    secretsReentry: [
      { slot: "api-key", label: "主模型 API Key", configured: true },
      { slot: "tavily_api_key", label: "Tavily 搜索 Key", configured: false },
    ],
    restartRequired: true,
  };
}

async function flush() {
  await act(async () => {});
}

describe("DbBackupPanel", () => {
  it("备份按钮：选路径后走 db_backup，结果行反馈表数与密钥口径", async () => {
    const user = userEvent.setup();
    mocks.saveMock.mockResolvedValue("/tmp/wmessage-backup.zip");
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "db_backup") {
        return {
          path: "/tmp/wmessage-backup.zip",
          fileName: "wmessage-backup.zip",
          entries: 2,
          totalBytes: 4096,
          tableKinds: 20,
          tablesTotalRows: 99,
          secretsConfigured: 2,
          secretsTotal: 4,
        };
      }
      return null;
    });
    render(<DbBackupPanel />);
    await user.click(screen.getByRole("button", { name: /备份/ }));
    await flush();
    expect(mocks.invokeMock).toHaveBeenCalledWith("db_backup", {
      targetPath: "/tmp/wmessage-backup.zip",
    });
    expect(
      screen.getByText(/20 张表共 99 行/),
    ).toBeInTheDocument();
  });

  it("磁盘占用：挂载拉取 disk_usage_report 并按项渲染（读取失败静默为空）", async () => {
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "disk_usage_report") {
        return [
          { key: "db", label: "数据库（任务/聊天/作业等全部表）", bytes: 2048 },
          { key: "overflow", label: "工具大结果暂存（overflow，按保留期自动清扫）", bytes: 1024 },
        ];
      }
      return null;
    });
    render(<DbBackupPanel />);
    await flush();
    expect(mocks.invokeMock).toHaveBeenCalledWith("disk_usage_report");
    expect(screen.getByText(/数据库（任务\/聊天\/作业等全部表） · 2\.0 KB/)).toBeInTheDocument();
    expect(screen.getByText(/工具大结果暂存（overflow，按保留期自动清扫） · 1\.0 KB/)).toBeInTheDocument();
  });

  it("恢复：预览渲染表行数与覆盖面，确认后走 db_restore", async () => {
    const user = userEvent.setup();
    mocks.openMock.mockResolvedValue("/tmp/pick.zip");
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "db_inspect_backup") return samplePreview();
      return null;
    });
    render(<DbBackupPanel />);
    await user.click(screen.getByRole("button", { name: /恢复/ }));
    await flush();
    expect(mocks.invokeMock).toHaveBeenCalledWith("db_inspect_backup", {
      path: "/tmp/pick.zip",
    });
    expect(screen.getByText(/tasks · 3 行/)).toBeInTheDocument();
    expect(screen.getByText(/库内数据/)).toBeInTheDocument();
    expect(
      screen.getByText(/✗ 系统凭据存储中的密钥/),
    ).toBeInTheDocument();
    expect(screen.getByText(/需重录 2 项/)).toBeInTheDocument();

    mocks.invokeMock.mockClear();
    await user.click(screen.getByRole("button", { name: /确认恢复/ }));
    await flush();
    expect(mocks.invokeMock).toHaveBeenCalledWith("db_restore", {
      path: "/tmp/pick.zip",
    });
    expect(screen.getByText(/重启应用后生效/)).toBeInTheDocument();
  });

  it("预览弹窗点取消：不调用 db_restore", async () => {
    const user = userEvent.setup();
    mocks.openMock.mockResolvedValue("/tmp/pick.zip");
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "db_inspect_backup") return samplePreview();
      return null;
    });
    render(<DbBackupPanel />);
    await user.click(screen.getByRole("button", { name: /恢复/ }));
    await flush();
    await user.click(screen.getByRole("button", { name: "取消" }));
    await flush();
    const cmds = mocks.invokeMock.mock.calls.map((c) => c[0]);
    expect(cmds).not.toContain("db_restore");
  });
});
