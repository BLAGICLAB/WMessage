import { describe, it, expect, vi, beforeEach } from "vitest";
import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { NotificationsPage } from "./NotificationsPage";
import type { NotificationItem } from "../../lib/notifications";

// —— Tauri mocks（同 TrashPage.test 模式）——
const invokeMock = vi.fn();

vi.mock("@tauri-apps/api/core", () => ({
  invoke: (...args: unknown[]) => invokeMock(...args),
}));

vi.mock("@tauri-apps/api/event", () => ({
  emit: vi.fn(async () => {}),
  listen: vi.fn(async () => () => {}),
}));

function mkItem(partial: Partial<NotificationItem>): NotificationItem {
  return {
    id: "n1",
    kind: "memory_proposal",
    title: "新记忆提案 · 1 条",
    body: "",
    payload: {},
    status: "pending",
    createdAt: 1760000000000,
    resolvedAt: null,
    ...partial,
  };
}

beforeEach(() => {
  invokeMock.mockReset();
  // 默认：列表空（notifications_list）；其余命令返回成功
  invokeMock.mockImplementation(async (cmd: string) => {
    if (cmd === "notifications_list") return [];
    if (cmd === "needs_attention_list") return [];
    if (cmd === "notifications_pending_count") return 0;
    if (cmd === "needs_attention_list") return [];
    return null;
  });
});

describe("NotificationsPage", () => {
  it("空列表：显示空状态文案", async () => {
    render(<NotificationsPage />);
    await waitFor(() =>
      expect(screen.getByText("没有待处理的通知")).toBeTruthy(),
    );
  });

  it("待处理页签只显示 pending 消息；已处理在「全部」页签置灰展示", async () => {
    invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "notifications_list")
        return [
          mkItem({ id: "done1", status: "done", title: "已处理消息" }),
          mkItem({ id: "p1", title: "待处理消息" }),
        ];
      if (cmd === "notifications_pending_count") return 1;
      return null;
    });
    const { container } = render(<NotificationsPage />);
    await waitFor(() => expect(screen.getByText("待处理消息")).toBeTruthy());
    expect(screen.queryByText("已处理消息")).toBeNull();
    // 切「全部」页签
    await userEvent.click(screen.getByRole("tab", { name: "全部" }));
    expect(screen.getByText("已处理消息")).toBeTruthy();
    expect(screen.getByText("已处理")).toBeTruthy();
    expect(container).toBeTruthy();
  });

  it("提醒留档行（kind=reminder，出生即 done）：全部页签可渲染，带「提醒」标签且无操作按钮", async () => {
    invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "notifications_list")
        return [
          mkItem({
            id: "reminder-fired-r1-1000",
            kind: "reminder",
            status: "done",
            title: "该喝水了",
            body: "起来活动一下",
            payload: { reminderId: "r1", firedAt: 1000 },
          }),
        ];
      return null;
    });
    const { container } = render(<NotificationsPage />);
    await waitFor(() =>
      expect(screen.getByText("没有待处理的通知")).toBeTruthy(),
    );
    // 留档行不是待处理项：不进「待处理」页签、不计角标
    expect(screen.queryByText("该喝水了")).toBeNull();
    await userEvent.click(screen.getByRole("tab", { name: "全部" }));
    // KIND_META 对 kind 穷举：缺这一项时 meta 为 undefined，取 meta.label 即整页崩
    const article = screen.getByRole("article", { name: "提醒：该喝水了" });
    expect(article).toBeInTheDocument();
    expect(screen.getByText("起来活动一下")).toBeInTheDocument();
    expect(
      within(article).queryByRole("button"),
    ).toBeNull();
    expect(container).toBeTruthy();
  });

  it("记忆提案卡：全部收下 → mem_pending_approve(ids)", async () => {
    invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "notifications_list")
        return [
          mkItem({
            id: "m1",
            kind: "memory_proposal",
            title: "新记忆提案 · 2 条",
            payload: { ids: [7, 8] },
          }),
        ];
      return null;
    });
    render(<NotificationsPage />);
    const btn = await screen.findByRole("button", { name: "全部收下（2）" });
    await userEvent.click(btn);
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("mem_pending_approve", {
        ids: [7, 8],
      }),
    );
  });

  it("产物绑定卡：默认全选，绑定选中 → confirm_artifact_batch；跳过 → notifications_resolve(dismissed)", async () => {
    invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "notifications_list")
        return [
          mkItem({
            id: "a1",
            kind: "artifact_bind",
            title: "任务「测试」完成，2 个产物待绑定",
            payload: { taskId: "t1", paths: ["/a/x.txt", "/a/y.txt"] },
          }),
        ];
      return null;
    });
    render(<NotificationsPage />);
    const bindBtn = await screen.findByRole("button", {
      name: "绑定选中（2）",
    });
    await userEvent.click(bindBtn);
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("confirm_artifact_batch", {
        taskId: "t1",
        paths: ["/a/x.txt", "/a/y.txt"],
      }),
    );
  });

  it("产物绑定卡：默认全选为复选列表，取消一项后按钮与提交路径同步", async () => {
    invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "notifications_list")
        return [
          mkItem({
            id: "a3",
            kind: "artifact_bind",
            title: "任务「测试」完成，2 个产物待绑定",
            payload: { taskId: "t1", paths: ["/a/x.txt", "/a/y.txt"] },
          }),
        ];
      return null;
    });
    render(<NotificationsPage />);
    const xBox = await screen.findByRole("checkbox", { name: "/a/x.txt" });
    const yBox = screen.getByRole("checkbox", { name: "/a/y.txt" });
    expect((xBox as HTMLInputElement).checked).toBe(true);
    expect((yBox as HTMLInputElement).checked).toBe(true);
    await userEvent.click(xBox);
    const bindBtn = screen.getByRole("button", { name: "绑定选中（1）" });
    await userEvent.click(bindBtn);
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("confirm_artifact_batch", {
        taskId: "t1",
        paths: ["/a/y.txt"],
      }),
    );
  });

  it("产物绑定卡：跳过 → notifications_resolve(id, dismissed)", async () => {
    invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "notifications_list")
        return [
          mkItem({
            id: "a2",
            kind: "artifact_bind",
            title: "任务「测试」完成，1 个产物待绑定",
            payload: { taskId: "t1", paths: ["/a/x.txt"] },
          }),
        ];
      return null;
    });
    render(<NotificationsPage />);
    const skipBtn = await screen.findByRole("button", { name: "跳过" });
    await userEvent.click(skipBtn);
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("notifications_resolve", {
        id: "a2",
        status: "dismissed",
      }),
    );
  });

  it("任务提问卡：选项按单选行呈现、选中凹陷；回答并继续 → ask_respond(answer)", async () => {
    invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "notifications_list")
        return [
          mkItem({
            id: "q1",
            kind: "task_question",
            title: "任务「周报」提问",
            body: "投放哪个平台？",
            payload: {
              questionId: "wfq-1",
              question: "投放哪个平台？",
              options: ["公众号", "知乎"],
              assumption: "公众号",
            },
          }),
        ];
      return null;
    });
    render(<NotificationsPage />);
    const zhihu = await screen.findByRole("radio", { name: "选项 B：知乎" });
    expect(zhihu.className).toContain("nm-outset");
    await userEvent.click(zhihu);
    expect(zhihu.getAttribute("aria-checked")).toBe("true");
    expect(zhihu.className).toContain("nm-inset");
    await userEvent.click(screen.getByRole("button", { name: "回答并继续" }));
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("ask_respond", {
        questionId: "wfq-1",
        action: "answer",
        answer: "知乎",
      }),
    );
  });

  it("服务告警卡：只告知不决策——「知道了」→ notifications_resolve(id, dismissed)", async () => {
    invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "notifications_list")
        return [
          mkItem({
            id: "s1",
            kind: "service_alert",
            title: "前端 dev server · 端口违规",
            body: "监听地址 0.0.0.0 不是 loopback（L1）",
            payload: {
              serviceId: "svc_1",
              alertType: "port_violation",
              rule: "L1",
              address: "0.0.0.0",
              port: 7000,
            },
          }),
        ];
      return null;
    });
    render(<NotificationsPage />);
    // 标题与正文照常显示，档位信息在正文里
    expect(await screen.findByText("前端 dev server · 端口违规")).toBeTruthy();
    expect(
      screen.getByText("监听地址 0.0.0.0 不是 loopback（L1）"),
    ).toBeTruthy();
    // 类别标签
    expect(screen.getByText("服务告警")).toBeTruthy();
    // 只有「知道了」，没有别的决策按钮
    const btn = screen.getByRole("button", { name: "知道了" });
    await userEvent.click(btn);
    await waitFor(() =>
      expect(invokeMock).toHaveBeenCalledWith("notifications_resolve", {
        id: "s1",
        status: "dismissed",
      }),
    );
  });
});
