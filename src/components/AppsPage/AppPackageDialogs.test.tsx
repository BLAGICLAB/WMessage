import { describe, it, expect, vi, beforeEach } from "vitest";
import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { ExportAppDialog, ImportAppDialog } from "./AppPackageDialogs";
import type { App, PackagePreview } from "../../lib/apps";

const invokeMock = vi.fn();
vi.mock("@tauri-apps/api/core", () => ({
  invoke: (...args: unknown[]) => invokeMock(...args),
}));

const openMock = vi.fn();
const saveMock = vi.fn();
vi.mock("@tauri-apps/plugin-dialog", () => ({
  open: (...args: unknown[]) => openMock(...args),
  save: (...args: unknown[]) => saveMock(...args),
}));

const APP: App = {
  id: "wage-match",
  name: "工资单匹配",
  description: "把银行流水和工资表对上",
  icon: "💰",
  inputSchema: '{"kind":"folder"}',
  scriptPath: "app.py",
  manual: "",
  status: "enabled",
  enabledAt: 1,
  createdAt: 1,
  updatedAt: 1,
  timeoutSecs: null,
  runtime: "batch",
};

function preview(over: Partial<PackagePreview> = {}): PackagePreview {
  return {
    manifest: {
      format: "wmessage-app-package",
      formatVersion: 1,
      exportedAt: 1,
      exportedBy: { appVersion: "0.5.0", platform: "windows" },
      app: {
        id: "wage-match",
        name: "工资单匹配",
        description: "把银行流水和工资表对上",
        icon: "💰",
        inputSchema: '{"kind":"folder"}',
        scriptPath: "app.py",
        manual: "把流水放进 input/",
        timeoutSecs: 300,
        runtime: "batch",
        version: 7,
      },
      includesData: true,
      files: [],
      deps: { python: ["openpyxl"], unknownImports: [], scanned: true },
    },
    script: "import openpyxl\nprint('##RESULT## {}')\n",
    dataFiles: [{ path: "data/人员对照表.csv", bytes: 2048, sha256: "ab" }],
    totalBytes: 4096,
    idConflict: false,
    suggestedId: null,
    deps: { python: ["openpyxl"], unknownImports: [], scanned: true },
    missingDeps: ["openpyxl"],
    installHint: "python -m pip install openpyxl",
    pythonAvailable: true,
    platformMismatch: false,
    ...over,
  };
}

beforeEach(() => {
  invokeMock.mockReset();
  openMock.mockReset();
  saveMock.mockReset();
});

describe("ExportAppDialog", () => {
  it("默认不带 data/，导出时把勾选状态如实传给后端", async () => {
    invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "apps_versions_list") return [{ version: 7 }];
      if (cmd === "apps_export_package")
        return {
          path: "/tmp/wage-match-v7.zip",
          fileName: "wage-match-v7.zip",
          version: 7,
          includesData: false,
          entries: 2,
          totalBytes: 1024,
        };
      return null;
    });
    saveMock.mockResolvedValue("/tmp/wage-match-v7.zip");
    const onExported = vi.fn();

    render(<ExportAppDialog app={APP} onClose={vi.fn()} onExported={onExported} />);

    const checkbox = screen.getByRole("checkbox");
    expect(checkbox).not.toBeChecked();
    expect(screen.getByText(/可能含敏感内容/)).toBeTruthy();

    await userEvent.click(screen.getByRole("button", { name: /选择位置并导出/ }));

    await waitFor(() => expect(onExported).toHaveBeenCalledWith("wage-match-v7.zip"));
    const call = invokeMock.mock.calls.find((c) => c[0] === "apps_export_package");
    expect(call?.[1]).toMatchObject({
      id: "wage-match",
      includeData: false,
      targetPath: "/tmp/wage-match-v7.zip",
    });
  });

  it("勾上 data/ 后才带（敏感数据必须显式同意）", async () => {
    invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "apps_versions_list") return [{ version: 7 }];
      return {
        path: "/tmp/x.zip",
        fileName: "x.zip",
        version: 7,
        includesData: true,
        entries: 4,
        totalBytes: 2048,
      };
    });
    saveMock.mockResolvedValue("/tmp/x.zip");

    render(<ExportAppDialog app={APP} onClose={vi.fn()} onExported={vi.fn()} />);
    await userEvent.click(screen.getByRole("checkbox"));
    await userEvent.click(screen.getByRole("button", { name: /选择位置并导出/ }));

    await waitFor(() => {
      const call = invokeMock.mock.calls.find((c) => c[0] === "apps_export_package");
      expect(call?.[1]).toMatchObject({ includeData: true });
    });
  });

  it("用户取消保存对话框时什么都不做", async () => {
    invokeMock.mockImplementation(async (cmd: string) =>
      cmd === "apps_versions_list" ? [{ version: 7 }] : null,
    );
    saveMock.mockResolvedValue(null);
    const onExported = vi.fn();

    render(<ExportAppDialog app={APP} onClose={vi.fn()} onExported={onExported} />);
    await userEvent.click(screen.getByRole("button", { name: /选择位置并导出/ }));

    await waitFor(() => expect(saveMock).toHaveBeenCalled());
    expect(onExported).not.toHaveBeenCalled();
    expect(
      invokeMock.mock.calls.some((c) => c[0] === "apps_export_package"),
    ).toBe(false);
  });
});

describe("ImportAppDialog", () => {
  it("预览必须展示脚本全文与缺依赖提示，确认后导入为草稿", async () => {
    openMock.mockResolvedValue("/tmp/pkg.zip");
    invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "apps_inspect_package") return preview();
      if (cmd === "apps_import_package") return { ...APP, status: "draft" };
      return null;
    });
    const onImported = vi.fn();

    render(<ImportAppDialog onClose={vi.fn()} onImported={onImported} />);
    await userEvent.click(screen.getByRole("button", { name: /选择程序包/ }));

    // 脚本全文可见（装之前必须知道要跑什么）
    await waitFor(() =>
      expect(screen.getByText(/import openpyxl/)).toBeTruthy(),
    );
    expect(screen.getByText(/本机缺：openpyxl/)).toBeTruthy();
    expect(screen.getByText(/python -m pip install openpyxl/)).toBeTruthy();
    expect(screen.getByText(/data\/人员对照表\.csv/)).toBeTruthy();

    await userEvent.click(screen.getByRole("button", { name: "导入为草稿" }));

    await waitFor(() => expect(onImported).toHaveBeenCalled());
    const call = invokeMock.mock.calls.find((c) => c[0] === "apps_import_package");
    expect(call?.[1]).toMatchObject({ path: "/tmp/pkg.zip", idOverride: null });
  });

  it("同 id 冲突时默认不覆盖，只给改名导入", async () => {
    openMock.mockResolvedValue("/tmp/pkg.zip");
    invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "apps_inspect_package")
        return preview({ idConflict: true, suggestedId: "wage-match-2" });
      if (cmd === "apps_import_package") return { ...APP, id: "wage-match-2" };
      return null;
    });

    render(<ImportAppDialog onClose={vi.fn()} onImported={vi.fn()} />);
    await userEvent.click(screen.getByRole("button", { name: /选择程序包/ }));

    await waitFor(() => expect(screen.getByText(/本机已有同名程序/)).toBeTruthy());
    expect(screen.queryByRole("button", { name: "导入为草稿" })).toBeNull();

    await userEvent.click(
      screen.getByRole("button", { name: /改名导入为「wage-match-2」/ }),
    );

    await waitFor(() => {
      const call = invokeMock.mock.calls.find((c) => c[0] === "apps_import_package");
      expect(call?.[1]).toMatchObject({ idOverride: "wage-match-2" });
    });
  });

  it("包读不出来时如实报错，不进预览", async () => {
    openMock.mockResolvedValue("/tmp/bad.zip");
    invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "apps_inspect_package") throw new Error("包内含不允许的条目：input/x.xlsx");
      return null;
    });

    render(<ImportAppDialog onClose={vi.fn()} onImported={vi.fn()} />);
    await userEvent.click(screen.getByRole("button", { name: /选择程序包/ }));

    await waitFor(() => expect(screen.getByText(/input\/x\.xlsx/)).toBeTruthy());
    expect(screen.queryByRole("button", { name: "导入为草稿" })).toBeNull();
  });

  it("依赖没扫出来时如实说明，不假装没问题", async () => {
    openMock.mockResolvedValue("/tmp/pkg.zip");
    invokeMock.mockImplementation(async (cmd: string) =>
      cmd === "apps_inspect_package"
        ? preview({
            deps: { python: [], unknownImports: [], scanned: false },
            missingDeps: [],
            installHint: null,
          })
        : null,
    );

    render(<ImportAppDialog onClose={vi.fn()} onImported={vi.fn()} />);
    await userEvent.click(screen.getByRole("button", { name: /选择程序包/ }));

    await waitFor(() => expect(screen.getByText(/没能扫描依赖/)).toBeTruthy());
  });
});
