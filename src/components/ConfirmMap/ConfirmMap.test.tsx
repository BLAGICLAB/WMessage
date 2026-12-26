import { describe, expect, it, vi, beforeEach, afterEach } from "vitest";
import { render, screen, fireEvent, act, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import "@testing-library/jest-dom/vitest";

// Mock @tauri-apps/api/event + core BEFORE import
const listenMock = vi.fn();
const invokeMock = vi.fn();
vi.mock("@tauri-apps/api/event", () => ({
  listen: (...args: unknown[]) => listenMock(...args),
}));
vi.mock("@tauri-apps/api/core", () => ({
  invoke: (...args: unknown[]) => invokeMock(...args),
}));

import ConfirmMap from "./ConfirmMap";

type Payload = {
  id: string;
  tool: string;
  detail: string;
  kind: string;
  sessionId: string | null;
  reason?: string;
  severity?: string;
  trustApp?: string | null;
  remainingSecs?: number;
};

type Listener = (e: { payload: Payload }) => void;
let listeners: Listener[] = [];

describe("ConfirmMap", () => {
  beforeEach(() => {
    listeners = [];
    listenMock.mockReset();
    listenMock.mockImplementation(async (_event: string, cb: Listener) => {
      listeners.push(cb);
      return () => {
        listeners = listeners.filter((l) => l !== cb);
      };
    });
    invokeMock.mockReset();
    invokeMock.mockResolvedValue(undefined);
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  function emit(payload: Payload) {
    for (const cb of listeners) cb({ payload });
  }

  it("默认不渲染（无 pending）", () => {
    render(<ConfirmMap />);
    expect(screen.queryByTestId("confirm-map-modal")).not.toBeInTheDocument();
  });

  it("收到 bot-confirm 事件 → 弹 modal + 倒计时 60s + 详情", async () => {
    render(<ConfirmMap />);
    await act(async () => {
      emit({
        id: "test-id-1",
        tool: "apps_publish",
        detail: "上架程序\napp_id: a1\nname: test",
        kind: "danger",
        sessionId: null,
      });
    });
    expect(screen.getByTestId("confirm-map-modal")).toBeInTheDocument();
    expect(screen.getByTestId("confirm-map-detail").textContent).toContain(
      "上架程序",
    );
    expect(screen.getByTestId("confirm-map-countdown").textContent).toBe("60s");
    expect(screen.getByText(/高危/)).toBeInTheDocument();
  });

  it("普通需确认（untrusted_app）：显示需确认与触发原因，并支持一键始终信任", async () => {
    render(<ConfirmMap />);
    await act(async () => {
      emit({
        id: "trust-1",
        tool: "ui_click",
        detail: "在「Google Chrome」里点击「加入购物车」",
        kind: "danger",
        sessionId: null,
        reason: "untrusted_app",
        severity: "normal",
        trustApp: "Google Chrome",
      });
    });
    expect(screen.getByTestId("confirm-map-normal-badge").textContent).toBe(
      "需确认",
    );
    expect(screen.queryByText(/高危/)).not.toBeInTheDocument();
    expect(screen.getByTestId("confirm-map-reason").textContent).toContain(
      "应用不在信任名单",
    );
    const trust = screen.getByTestId("confirm-map-trust-app");
    expect(trust.textContent).toContain("始终信任「Google Chrome」");
    fireEvent.click(trust);
    await act(async () => {});
    expect(invokeMock).toHaveBeenCalledWith("bot_confirm_response", {
      requestId: "trust-1",
      approved: true,
      always: true,
    });
    expect(screen.queryByTestId("confirm-map-modal")).not.toBeInTheDocument();
  });

  it("语音会话不可逆动作仍标高危并展示触发原因，无始终信任按钮", async () => {
    render(<ConfirmMap />);
    await act(async () => {
      emit({
        id: "irreversible-1",
        tool: "ui_click",
        detail: "在「Chrome」里点击「发送」",
        kind: "danger",
        sessionId: "s1",
        reason: "irreversible_action",
        severity: "high",
      });
    });
    expect(screen.getByText(/高危/)).toBeInTheDocument();
    expect(screen.queryByTestId("confirm-map-normal-badge")).toBeNull();
    expect(screen.getByTestId("confirm-map-reason").textContent).toContain(
      "不可逆动作",
    );
    expect(screen.queryByTestId("confirm-map-trust-app")).toBeNull();
  });

  it("无标题控件为普通需确认，不显示始终信任按钮", async () => {
    render(<ConfirmMap />);
    await act(async () => {
      emit({
        id: "untitled-1",
        tool: "ui_click",
        detail: "在「微信」里点击无标题控件",
        kind: "danger",
        sessionId: "s1",
        reason: "untitled_control",
        severity: "normal",
      });
    });
    expect(screen.getByTestId("confirm-map-normal-badge")).toBeInTheDocument();
    expect(screen.getByTestId("confirm-map-reason").textContent).toContain(
      "无标题控件",
    );
    expect(screen.queryByText(/高危/)).not.toBeInTheDocument();
    expect(screen.queryByTestId("confirm-map-trust-app")).toBeNull();
  });

  it("整屏坐标目标为普通需确认并展示触发原因，无始终信任按钮", async () => {
    render(<ConfirmMap />);
    await act(async () => {
      emit({
        id: "screen-1",
        tool: "ui_mouse",
        detail: "在整屏坐标（窗口外目标）里点击坐标 (960, 30)",
        kind: "danger",
        sessionId: "s1",
        reason: "screen_target",
        severity: "normal",
      });
    });
    expect(screen.getByTestId("confirm-map-normal-badge")).toBeInTheDocument();
    expect(screen.getByTestId("confirm-map-reason").textContent).toContain(
      "整屏坐标",
    );
    expect(screen.queryByText(/高危/)).not.toBeInTheDocument();
    expect(screen.queryByTestId("confirm-map-trust-app")).toBeNull();
  });

  it("点确认 → 调 invoke('bot_confirm_response', approved=true) + modal 消失", async () => {
    render(<ConfirmMap />);
    await act(async () => {
      emit({
        id: "approve-1",
        tool: "apps_publish",
        detail: "d",
        kind: "danger",
        sessionId: null,
      });
    });
    fireEvent.click(screen.getByTestId("confirm-map-approve"));
    await act(async () => {});
    expect(invokeMock).toHaveBeenCalledWith("bot_confirm_response", {
      requestId: "approve-1",
      approved: true,
      always: null,
    });
    expect(screen.queryByTestId("confirm-map-modal")).not.toBeInTheDocument();
  });

  it("点拒绝 → approved=false", async () => {
    render(<ConfirmMap />);
    await act(async () => {
      emit({
        id: "deny-1",
        tool: "apps_discard",
        detail: "d",
        kind: "danger",
        sessionId: null,
      });
    });
    fireEvent.click(screen.getByTestId("confirm-map-deny"));
    await act(async () => {});
    expect(invokeMock).toHaveBeenCalledWith("bot_confirm_response", {
      requestId: "deny-1",
      approved: false,
      always: null,
    });
  });

  it("重复点击确认按钮 → 只 invoke 一次（busy 锁）", async () => {
    render(<ConfirmMap />);
    await act(async () => {
      emit({
        id: "double-1",
        tool: "apps_publish",
        detail: "d",
        kind: "danger",
        sessionId: null,
      });
    });
    fireEvent.click(screen.getByTestId("confirm-map-approve"));
    fireEvent.click(screen.getByTestId("confirm-map-approve"));
    await act(async () => {});
    const approveCalls = invokeMock.mock.calls.filter(
      (c) => c[0] === "bot_confirm_response" && c[1]?.approved === true,
    );
    expect(approveCalls).toHaveLength(1);
  });

  it("确认 invoke 挂起 + 倒计时冲零 → 只 invoke 一次（busyRef 挡 respond(false)）", async () => {
    vi.useFakeTimers();
    let resolveInvoke: (() => void) | undefined;
    invokeMock.mockImplementation(
      () => new Promise<void>((r) => (resolveInvoke = r)),
    );
    render(<ConfirmMap />);
    await act(async () => {
      emit({
        id: "race-1",
        tool: "apps_publish",
        detail: "d",
        kind: "danger",
        sessionId: null,
      });
    });
    // 点击确认（invoke 挂起不返回），倒计时冲到 0 → effect 触发 respond(false)
    fireEvent.click(screen.getByTestId("confirm-map-approve"));
    await act(async () => {
      vi.advanceTimersByTime(61000);
    });
    await act(async () => {
      resolveInvoke?.();
    });
    const calls = invokeMock.mock.calls.filter(
      (c) => c[0] === "bot_confirm_response",
    );
    expect(calls).toHaveLength(1);
    expect(calls[0][1]).toMatchObject({ requestId: "race-1", approved: true });
  });

  it("响应 invoke 挂起期间新请求到达 → 旧响应完成后新弹窗仍在（快照清理）", async () => {
    let resolveInvoke: (() => void) | undefined;
    invokeMock.mockImplementation(
      () => new Promise<void>((r) => (resolveInvoke = r)),
    );
    render(<ConfirmMap />);
    await act(async () => {
      emit({
        id: "old-1",
        tool: "apps_publish",
        detail: "old",
        kind: "danger",
        sessionId: null,
      });
    });
    fireEvent.click(screen.getByTestId("confirm-map-approve"));
    // invoke 挂起期间新请求覆盖 pending
    await act(async () => {
      emit({
        id: "new-1",
        tool: "apps_discard",
        detail: "new detail",
        kind: "file_access",
        sessionId: null,
      });
    });
    expect(screen.getByTestId("confirm-map-detail").textContent).toContain(
      "new detail",
    );
    // 旧 invoke 完成：不得清掉用户正在看的新请求弹窗
    await act(async () => {
      resolveInvoke?.();
    });
    expect(screen.getByTestId("confirm-map-detail").textContent).toContain(
      "new detail",
    );
    const calls = invokeMock.mock.calls.filter(
      (c) => c[0] === "bot_confirm_response",
    );
    expect(calls).toHaveLength(1);
  });

  it("新 confirm 到达 → 未响应旧 id 自动拒旧（approved=false）+ 新 confirm 上屏", async () => {
    render(<ConfirmMap />);
    await act(async () => {
      emit({
        id: "stale-1",
        tool: "apps_publish",
        detail: "old request",
        kind: "danger",
        sessionId: null,
      });
    });
    expect(screen.getByTestId("confirm-map-modal")).toBeInTheDocument();
    await act(async () => {
      emit({
        id: "fresh-2",
        tool: "apps_publish",
        detail: "new request",
        kind: "danger",
        sessionId: null,
      });
    });
    // 旧 id 立即被拒（不靠 60s 超时兜底）
    const rejectCalls = invokeMock.mock.calls.filter(
      (c) => c[0] === "bot_confirm_response",
    );
    expect(rejectCalls).toHaveLength(1);
    expect(rejectCalls[0][1]).toMatchObject({
      requestId: "stale-1",
      approved: false,
    });
    // 新 confirm 正常上屏
    expect(screen.getByTestId("confirm-map-detail").textContent).toContain(
      "new request",
    );
  });
  it("file_access 三选一：始终允许该目录 → always=true", async () => {
    render(<ConfirmMap />);
    await act(async () => {
      emit({
        id: "fa-1",
        tool: "read_text_file",
        detail: "/Users/me/outside.txt",
        kind: "file_access",
        sessionId: null,
      });
    });
    fireEvent.click(screen.getByTestId("confirm-map-always"));
    await waitFor(() => {
      const calls = invokeMock.mock.calls.filter(
        (c) => c[0] === "bot_confirm_response",
      );
      expect(calls).toHaveLength(1);
      expect(calls[0][1]).toMatchObject({
        requestId: "fa-1",
        approved: true,
        always: true,
      });
    });
  });

  it("file_access 弹窗：60s 倒计时 + 三选一按钮齐全 + 详情带路径", async () => {
    render(<ConfirmMap />);
    await act(async () => {
      emit({
        id: "fa-modal",
        tool: "read_text_file",
        detail: "访问白名单外路径：/tmp/outside-probe.txt",
        kind: "file_access",
        sessionId: "s1",
      });
    });
    expect(screen.getByTestId("confirm-map-countdown").textContent).toBe("60s");
    expect(
      screen.getByTestId("confirm-map-detail").textContent,
    ).toContain("/tmp/outside-probe.txt");
    expect(
      screen.getByRole("button", { name: "始终允许该目录" }),
    ).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: "允许一次" }),
    ).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "拒绝" })).toBeInTheDocument();
  });

  it("file_access 三选一：允许一次 → always=false", async () => {
    render(<ConfirmMap />);
    await act(async () => {
      emit({
        id: "fa-2",
        tool: "read_text_file",
        detail: "/Users/me/outside.txt",
        kind: "file_access",
        sessionId: "s1",
      });
    });
    fireEvent.click(screen.getByTestId("confirm-map-approve"));
    await waitFor(() => {
      const calls = invokeMock.mock.calls.filter(
        (c) => c[0] === "bot_confirm_response",
      );
      expect(calls).toHaveLength(1);
      expect(calls[0][1]).toMatchObject({
        requestId: "fa-2",
        approved: true,
        always: null,
      });
    });
  });

  /* 挂载还原（webview 重载后按后端确认表重查）：倒计时用后端剩余秒数
   * （deadline 不随还原重置），已到期的不还原直接拒收，多条并发还原最早
   * 那条、其余拒收。 */
  it("挂载还原：带后端剩余时长的第一条上屏，过期与其余的拒收", async () => {
    invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "bot_pending_confirms")
        return [
          {
            id: "expired-1",
            tool: "删除任务",
            detail: "早已到期",
            kind: "danger",
            sessionId: "s1",
            remainingSecs: 0,
          },
          {
            id: "old-1",
            tool: "删除任务",
            detail: "50 秒前入表",
            kind: "danger",
            sessionId: "s1",
            remainingSecs: 9,
          },
          {
            id: "fresh-1",
            tool: "apps_publish",
            detail: "刚入表",
            kind: "danger",
            sessionId: "s1",
            remainingSecs: 59,
          },
        ];
      return undefined;
    });
    render(<ConfirmMap />);
    // 还原最早那条（old-1），倒计时是后端剩余 9s 而不是重置的 60s
    expect(await screen.findByTestId("confirm-map-modal")).toBeInTheDocument();
    expect(screen.getByTestId("confirm-map-countdown").textContent).toBe("9s");
    expect(screen.getByTestId("confirm-map-detail").textContent).toContain(
      "50 秒前入表",
    );
    // 过期的与较新的按 stale 口径拒收
    await waitFor(() => {
      const calls = invokeMock.mock.calls.filter(
        (c) => c[0] === "bot_confirm_response",
      );
      const ids = calls.map((c) => (c[1] as { requestId: string }).requestId);
      expect(ids).toContain("expired-1");
      expect(ids).toContain("fresh-1");
      expect(ids).not.toContain("old-1");
    });
  });

  it("挂载还原：保留 reason/severity/trustApp 元数据", async () => {
    invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "bot_pending_confirms")
        return [
          {
            id: "restore-trust",
            tool: "ui_click",
            detail: "d",
            kind: "danger",
            sessionId: "s1",
            reason: "untrusted_app",
            severity: "normal",
            trustApp: "Google Chrome",
            remainingSecs: 30,
          },
        ];
      return undefined;
    });
    render(<ConfirmMap />);
    expect(
      await screen.findByTestId("confirm-map-normal-badge"),
    ).toBeInTheDocument();
    expect(screen.getByTestId("confirm-map-reason").textContent).toContain(
      "应用不在信任名单",
    );
    expect(screen.getByTestId("confirm-map-trust-app").textContent).toContain(
      "Google Chrome",
    );
  });

  it("挂载还原：全部已到期 → 不弹窗，全部拒收", async () => {
    invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "bot_pending_confirms")
        return [
          {
            id: "dead-1",
            tool: "删除任务",
            detail: "d",
            kind: "danger",
            sessionId: null,
            remainingSecs: 0,
          },
        ];
      return undefined;
    });
    render(<ConfirmMap />);
    await act(async () => {
      await new Promise((r) => setTimeout(r, 10));
    });
    expect(screen.queryByTestId("confirm-map-modal")).not.toBeInTheDocument();
    await waitFor(() => {
      const calls = invokeMock.mock.calls.filter(
        (c) => c[0] === "bot_confirm_response",
      );
      expect(calls).toHaveLength(1);
      expect(calls[0][1]).toMatchObject({ requestId: "dead-1", approved: false });
    });
  });

  it("倒计时最后 10 秒转红：11s 仍是常色，10s 起变红", async () => {
    vi.useFakeTimers();
    render(<ConfirmMap />);
    await act(async () => {
      emit({
        id: "red-1",
        tool: "read_text_file",
        detail: "/etc/hosts",
        kind: "file_access",
        sessionId: null,
      });
    });
    const countdown = () => screen.getByTestId("confirm-map-countdown");
    expect(countdown().textContent).toBe("60s");
    // 每秒一拍：每次推进后等 effect 排下一拍
    for (let i = 0; i < 49; i++) {
      act(() => {
        vi.advanceTimersByTime(1000);
      });
    }
    expect(countdown().textContent).toBe("11s");
    expect(countdown().className).toContain("text-[var(--t3)]");
    expect(countdown().className).not.toContain("text-red-600");
    await act(async () => {
      vi.advanceTimersByTime(1000);
    });
    expect(countdown().textContent).toBe("10s");
    expect(countdown().className).toContain("text-red-600");
  });

  it("点拒绝后弹窗从 DOM 彻底移除（无遮罩/透明层残留），底层界面可立刻交互", async () => {
    const onUnderlying = vi.fn();
    render(
      <>
        <button type="button" onClick={onUnderlying}>
          底层按钮
        </button>
        <ConfirmMap />
      </>,
    );
    await act(async () => {
      emit({
        id: "residue-1",
        tool: "apps_publish",
        detail: "d",
        kind: "danger",
        sessionId: null,
      });
    });
    const modal = screen.getByTestId("confirm-map-modal");
    expect(modal).toHaveClass("modal-backdrop");
    expect(modal).toHaveClass("fixed", "inset-0");

    fireEvent.click(screen.getByTestId("confirm-map-deny"));
    await act(async () => {});

    expect(modal.isConnected).toBe(false);
    expect(document.querySelector('[data-testid="confirm-map-modal"]')).toBeNull();
    expect(document.querySelector(".modal-backdrop")).toBeNull();
    expect(document.querySelector(".fixed.inset-0")).toBeNull();
    // 没有点不动的遮罩压住底层：下层控件能立刻响应点击
    fireEvent.click(screen.getByRole("button", { name: "底层按钮" }));
    expect(onUnderlying).toHaveBeenCalledTimes(1);
  });

  /* a11y 基线：确认弹窗要有可读的对话框语义、带 aria-label 的关闭按钮，
   * 且主要交互控件 Tab 可达。 */
  it("对话框语义：role=dialog + aria-modal + aria-labelledby 指向可见标题", async () => {
    render(<ConfirmMap />);
    await act(async () => {
      emit({
        id: "a11y-1",
        tool: "apps_publish",
        detail: "d",
        kind: "danger",
        sessionId: null,
      });
    });
    const dialog = screen.getByRole("dialog");
    expect(dialog).toHaveAttribute("aria-modal", "true");
    const labelledBy = dialog.getAttribute("aria-labelledby");
    expect(labelledBy).toBeTruthy();
    // 可读名称取自可见标题（Label in Name），不是另编一个名字
    expect(document.getElementById(labelledBy!)?.textContent).toContain(
      "apps_publish",
    );
    expect(dialog).toHaveAccessibleName(/apps_publish/);
  });

  it("带 aria-label 的关闭按钮：点它 = 拒绝（approved=false，不放行）", async () => {
    render(<ConfirmMap />);
    await act(async () => {
      emit({
        id: "a11y-2",
        tool: "apps_publish",
        detail: "d",
        kind: "danger",
        sessionId: null,
      });
    });
    const close = screen.getByRole("button", { name: "关闭" });
    fireEvent.click(close);
    await act(async () => {});
    expect(invokeMock).toHaveBeenCalledWith("bot_confirm_response", {
      requestId: "a11y-2",
      approved: false,
      always: null,
    });
    expect(screen.queryByTestId("confirm-map-modal")).not.toBeInTheDocument();
  });

  it("焦点移进对话框：Tab 依次走到关闭 → 拒绝 → 确认", async () => {
    const user = userEvent.setup();
    render(<ConfirmMap />);
    await act(async () => {
      emit({
        id: "a11y-3",
        tool: "apps_publish",
        detail: "d",
        kind: "danger",
        sessionId: null,
      });
    });
    expect(screen.getByRole("dialog")).toHaveFocus();
    await user.tab();
    expect(screen.getByRole("button", { name: "关闭" })).toHaveFocus();
    await user.tab();
    expect(screen.getByTestId("confirm-map-deny")).toHaveFocus();
    await user.tab();
    expect(screen.getByTestId("confirm-map-approve")).toHaveFocus();
  });
});
