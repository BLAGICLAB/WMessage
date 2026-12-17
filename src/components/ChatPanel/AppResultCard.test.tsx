import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { AppResultCard } from "./AppResultCard";
import type { AppResultCardData } from "./types";

const { openAppOutput } = vi.hoisted(() => ({ openAppOutput: vi.fn() }));
vi.mock("../../lib/apps", () => ({ openAppOutput }));

function card(over: Partial<AppResultCardData> = {}): AppResultCardData {
  return {
    kind: "app-result",
    appId: "daily-report",
    name: "日报生成",
    icon: "📊",
    runId: 7,
    status: "ok",
    summary: "共 3 条",
    result: { summary: "共 3 条", date: "2026-12-15", rows: [1, 2, 3] },
    resultTruncated: false,
    durationMs: 1234,
    truncated: false,
    ...over,
  };
}

describe("聊天内嵌程序结果卡", () => {
  beforeEach(() => {
    openAppOutput.mockReset();
    openAppOutput.mockResolvedValue("/tmp/out");
  });

  it("成功卡：名称/状态/耗时/runId/摘要/结果字段，summary 键不重复展示", () => {
    render(<AppResultCard card={card()} />);
    expect(screen.getByLabelText("程序结果：日报生成")).not.toBeNull();
    expect(screen.getByText("日报生成")).not.toBeNull();
    expect(screen.getByText("完成")).not.toBeNull();
    expect(screen.getByText("1.2s")).not.toBeNull();
    expect(screen.getByText("#7")).not.toBeNull();
    // 摘要展示一次；result 里的 summary 键被过滤
    expect(screen.getAllByText("共 3 条")).toHaveLength(1);
    expect(screen.getByText("date")).not.toBeNull();
    expect(screen.getByText("2026-12-15")).not.toBeNull();
    expect(screen.getByText("[1,2,3]")).not.toBeNull();
  });

  it("失败卡：状态失败、无 runId 时不展示编号、截断提示可见", () => {
    render(
      <AppResultCard
        card={card({
          status: "failed",
          runId: null,
          summary: "程序退出码 1",
          result: null,
          resultTruncated: true,
          truncated: true,
        })}
      />,
    );
    expect(screen.getByText("失败")).not.toBeNull();
    expect(screen.queryByText(/^#/)).toBeNull();
    expect(screen.getByText("程序退出码 1")).not.toBeNull();
    expect(screen.getByText("结果较长，本卡未完整展示")).not.toBeNull();
    expect(screen.getByText("输出超过 64KB 上限，仅保留开头部分")).not.toBeNull();
  });

  it("结果字段超 6 项时截断展示并提示剩余数量", () => {
    const result: Record<string, unknown> = {};
    for (let i = 0; i < 8; i++) result[`k${i}`] = i;
    render(<AppResultCard card={card({ result })} />);
    expect(screen.getByText("k0")).not.toBeNull();
    expect(screen.queryByText("k6")).toBeNull();
    expect(screen.getByText("另有 2 项结果字段未展示")).not.toBeNull();
  });

  it("打开产物目录：调用 openAppOutput，失败就地 role=alert 提示", async () => {
    openAppOutput.mockRejectedValueOnce(new Error("目录不存在"));
    render(<AppResultCard card={card()} />);
    fireEvent.click(screen.getByRole("button", { name: /打开产物目录/ }));
    await waitFor(() =>
      expect(screen.getByRole("alert").textContent).toContain("目录不存在"),
    );
    expect(openAppOutput).toHaveBeenCalledWith("daily-report", 7);
    expect(screen.getByRole("button", { name: /打开产物目录/ })).not.toBeDisabled();
  });

  it("无 runId 的卡片打开产物目录：传 null（后端回落 output/ 根）", async () => {
    render(<AppResultCard card={card({ runId: null })} />);
    fireEvent.click(screen.getByRole("button", { name: /打开产物目录/ }));
    await waitFor(() =>
      expect(openAppOutput).toHaveBeenCalledWith("daily-report", null),
    );
  });
});
