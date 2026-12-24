import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { VoiceControlSection } from "./VoiceControlSection";

/** 设置分区是纯展示件：开关点击交给 onToggle，状态全由 props 决定。
 *  confirm / invoke 都在 useSettingsToggles 层，这里不碰。 */
describe("VoiceControlSection", () => {
  it("关闭态：开关显示已关闭，前置未开启给指引", () => {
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
    expect(screen.getByText("语音内核（按住说话）")).toBeInTheDocument();
  });

  it("开启态：开关显示已开启，前置已开启不再给指引", () => {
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
    await waitFor(() => {});
  });
});
