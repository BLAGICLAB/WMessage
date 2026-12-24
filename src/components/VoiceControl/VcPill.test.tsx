import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { VcPill } from "./VcPill";

/** 胶囊的显隐真相在后端 flag + vc-config-changed 事件：显隐随开关即时变化、
 *  点按深链设置、画中画可见时让位。invoke / listen 都在这层 mock。 */
const mocks = vi.hoisted(() => {
  return {
    invokeMock: vi.fn(),
    eventHandlers: new Map<string, (payload: unknown) => void>(),
  };
});

vi.mock("@tauri-apps/api/core", () => ({
  invoke: mocks.invokeMock,
}));
vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn(
    (event: string, cb: (e: { payload: unknown }) => void) => {
      mocks.eventHandlers.set(event, (payload: unknown) =>
        cb({ payload }),
      );
      return Promise.resolve(() => {
        mocks.eventHandlers.delete(event);
      });
    },
  ),
}));

// 画中画可见性：胶囊与画中画同角互斥，画中画开着时胶囊让位
const pipState = vi.hoisted(() => ({ pip: null as unknown }));
vi.mock("../AppsPage/AppsSessionContext", () => ({
  useAppsSession: () => ({ pip: pipState.pip }),
}));

function emitConfigChanged(enabled: boolean) {
  const h = mocks.eventHandlers.get("vc-config-changed");
  if (h) h(enabled);
}

describe("VcPill", () => {
  beforeEach(() => {
    mocks.eventHandlers.clear();
    pipState.pip = null;
  });

  it("开关关闭时不渲染（默认关）", async () => {
    mocks.invokeMock.mockResolvedValue(false);
    const { container } = render(<VcPill onOpenSettings={() => {}} />);
    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith("vc_get_enabled");
    });
    expect(container).toBeEmptyDOMElement();
  });

  it("开关开启时常驻待命胶囊；事件带 false 即退出（关闭开关胶囊即时退）", async () => {
    mocks.invokeMock.mockResolvedValue(true);
    const { container } = render(<VcPill onOpenSettings={() => {}} />);
    expect(
      await screen.findByRole("button", { name: "语音操控：待命中" }),
    ).toBeInTheDocument();
    emitConfigChanged(false);
    await waitFor(() => {
      expect(container).toBeEmptyDOMElement();
    });
  });

  it("点按胶囊深链设置页", async () => {
    mocks.invokeMock.mockResolvedValue(true);
    const onOpenSettings = vi.fn();
    render(<VcPill onOpenSettings={onOpenSettings} />);
    const user = userEvent.setup();
    await user.click(
      await screen.findByRole("button", { name: "语音操控：待命中" }),
    );
    expect(onOpenSettings).toHaveBeenCalledTimes(1);
  });

  it("画中画可见时让位（不渲染）", async () => {
    mocks.invokeMock.mockResolvedValue(true);
    pipState.pip = { appId: "a", name: "示例程序" };
    const { container } = render(<VcPill onOpenSettings={() => {}} />);
    await waitFor(() => {
      expect(mocks.invokeMock).toHaveBeenCalledWith("vc_get_enabled");
    });
    expect(container).toBeEmptyDOMElement();
  });
});
