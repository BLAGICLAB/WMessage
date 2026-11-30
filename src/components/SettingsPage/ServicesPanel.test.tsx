import { describe, it, expect, vi, beforeEach } from "vitest";
import { render, screen, act, fireEvent } from "@testing-library/react";
import { ServicesPanel } from "./ServicesPanel";

/** 一个运行中的服务 + 一个已退出的服务 */
const SNAPSHOT = {
  services: [
    {
      serviceId: "svc_aaa11111",
      name: "前端 dev server",
      command: "npx",
      args: ["vite"],
      cwd: "/tmp/web",
      pid: 4321,
      state: "running" as const,
      startedAt: 1,
      uptimeSecs: 125,
      exitCode: null,
      sessionId: null,
      rssMb: 145.2,
      cpuPct: 12.5,
      warnings: [],
      stdoutTail: ["VITE v7.3.6 ready in 312 ms", "Local: http://127.0.0.1:5173/"],
    },
    {
      serviceId: "svc_bbb22222",
      name: "",
      command: "python3",
      args: ["-c", "pass"],
      cwd: "/tmp",
      pid: 4322,
      state: "exited" as const,
      startedAt: 1,
      uptimeSecs: 3,
      exitCode: 0,
      sessionId: null,
      warnings: ["rss_over_limit"],
      stdoutTail: [],
    },
  ],
  totalRssMb: 145.2,
  warnings: [],
  sampledAt: 1000,
};

const mocks = vi.hoisted(() => ({
  // 返回类型放宽成 unknown：各用例的 mockImplementation 形状不同
  // （空列表 / 带告警 / 抛错），写死窄类型会让后写的用例类型不匹配
  invokeMock: vi.fn(
    async (cmd: string, args?: Record<string, unknown>): Promise<unknown> => {
      if (cmd === "services_list") return structuredClone(SNAPSHOT);
      if (cmd === "services_stop")
        return { serviceId: args?.serviceId, stopped: true };
      return null;
    },
  ),
}));

vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.invokeMock }));

beforeEach(() => {
  mocks.invokeMock.mockClear();
});

async function flush() {
  await act(async () => {});
}

describe("ServicesPanel", () => {
  it("列出服务：状态 / pid / 运行时长 / 资源占用都看得见", async () => {
    render(<ServicesPanel />);
    await flush();
    expect(screen.getByText("受管服务")).toBeInTheDocument();
    expect(screen.getByText("运行中")).toBeInTheDocument();
    expect(screen.getByText("前端 dev server")).toBeInTheDocument();
    expect(screen.getByText("pid 4321")).toBeInTheDocument();
    expect(screen.getByText("2 分 5 秒")).toBeInTheDocument();
    expect(screen.getByText("内存 145 MB")).toBeInTheDocument();
    expect(screen.getByText("CPU 13%")).toBeInTheDocument();
    // 已退出的服务不显示停止按钮，但保留历史
    expect(screen.getByText("已退出")).toBeInTheDocument();
    expect(screen.getByText("退出码 0")).toBeInTheDocument();
  });

  it("合计口径与告警显示在顶部", async () => {
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "services_list") {
        return {
          ...structuredClone(SNAPSHOT),
          warnings: ["total_rss_over_limit"],
          totalRssMb: 1200,
        };
      }
      return null;
    });
    render(<ServicesPanel />);
    await flush();
    expect(screen.getByText(/合计内存 1200 MB/)).toBeInTheDocument();
    expect(screen.getAllByText(/全部服务合计内存超阈值/).length).toBeGreaterThan(0);
  });

  it("点停止 → 调 services_stop 并带 serviceId", async () => {
    render(<ServicesPanel />);
    await flush();
    fireEvent.click(screen.getByLabelText("停止服务 前端 dev server"));
    await flush();
    const stopCall = mocks.invokeMock.mock.calls.find(
      (c) => c[0] === "services_stop",
    );
    expect(stopCall).toBeTruthy();
    expect(stopCall?.[1]).toEqual({ serviceId: "svc_aaa11111" });
  });

  it("空态：没有服务时给引导", async () => {
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "services_list") {
        return { services: [], totalRssMb: 0, warnings: [], sampledAt: null };
      }
      return null;
    });
    render(<ServicesPanel />);
    await flush();
    expect(screen.getByText("暂无受管服务")).toBeInTheDocument();
  });

  it("列表接口报错 → 面板显示错误信息", async () => {
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "services_list") throw new Error("boom");
      return null;
    });
    render(<ServicesPanel />);
    await flush();
    expect(screen.getByText(/boom/)).toBeInTheDocument();
  });

  it("定时刷新（5s 一轮）且卸载后不留计时器", async () => {
    // 假定时器必须在 render 之前装：定时器是挂载时创建的，
    // 之后再装 fake timers 管不到已经建好的那个
    vi.useFakeTimers();
    try {
      const { unmount } = render(<ServicesPanel />);
      await flush();
      const before = mocks.invokeMock.mock.calls.length;
      await act(async () => {
        vi.advanceTimersByTime(5000);
      });
      expect(mocks.invokeMock.mock.calls.length).toBeGreaterThan(before);
      unmount();
      expect(vi.getTimerCount()).toBe(0);
    } finally {
      vi.useRealTimers();
    }
  });
});

describe("ServicesPanel 并发与错误清除", () => {
  it("慢的旧响应不得覆盖新快照（竞态令牌）", async () => {
    // 第一次立刻返回旧快照；第二次（手动刷新）挂起成慢响应；
    // 第三次（停止后的强制刷新）立刻返回新快照
    let resolveSlow: (v: unknown) => void = () => {};
    const slow = new Promise((res) => {
      resolveSlow = res;
    });
    let call = 0;
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "services_stop") return { serviceId: "svc_aaa11111", stopped: true };
      if (cmd !== "services_list") return null;
      call += 1;
      if (call === 2) return slow as never;
      if (call >= 3) {
        return {
          ...structuredClone(SNAPSHOT),
          services: [{ ...SNAPSHOT.services[0], name: "新快照" }],
        } as never;
      }
      return structuredClone(SNAPSHOT) as never;
    });
    render(<ServicesPanel />);
    await flush();
    expect(screen.getByText("前端 dev server")).toBeInTheDocument();
    // 手动刷新 → 第二次调用挂起（慢响应）
    fireEvent.click(screen.getByLabelText("刷新服务列表"));
    await flush();
    // 停止服务 → 触发一次强制刷新（第三次调用，立刻返回新快照）
    fireEvent.click(screen.getByLabelText("停止服务 前端 dev server"));
    await flush();
    expect(screen.getByText("新快照")).toBeInTheDocument();
    // 慢的旧响应这时才到——不得把新快照覆盖回去
    resolveSlow(structuredClone(SNAPSHOT));
    await flush();
    expect(screen.getByText("新快照")).toBeInTheDocument();
    expect(screen.queryByText("前端 dev server")).toBeNull();
  });

  it("刷新在飞时刷新按钮禁用（防连点并发）", async () => {
    let resolveSlow: (v: unknown) => void = () => {};
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd !== "services_list") return null;
      return new Promise((res) => {
        resolveSlow = res;
      }) as never;
    });
    render(<ServicesPanel />);
    await flush();
    expect(screen.getByLabelText("刷新服务列表")).toBeDisabled();
    resolveSlow(structuredClone(SNAPSHOT));
    await flush();
    expect(screen.getByLabelText("刷新服务列表")).not.toBeDisabled();
  });

  it("刷新成功后错误行消失（失败过一次不再常驻）", async () => {
    let call = 0;
    mocks.invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd !== "services_list") return null;
      call += 1;
      if (call === 1) throw new Error("boom");
      return structuredClone(SNAPSHOT);
    });
    render(<ServicesPanel />);
    await flush();
    expect(screen.getByText(/boom/)).toBeInTheDocument();
    fireEvent.click(screen.getByLabelText("刷新服务列表"));
    await flush();
    expect(screen.queryByText(/boom/)).toBeNull();
    expect(screen.getByText("前端 dev server")).toBeInTheDocument();
  });
});

describe("ServicesPanel 违规与平台降级", () => {
  it("违规徽章：显示档位 + tooltip 带地址与处置", async () => {
    const snap = structuredClone(SNAPSHOT) as unknown as Record<string, unknown>;
    (snap.services as Record<string, unknown>[])[1].violation = {
      rule: "L1",
      address: "0.0.0.0",
      port: 7000,
      at: 1_700_000_000_000,
      action: "killed",
      detail: "只允许监听 loopback（127.0.0.0/8 或 ::1）",
    };
    mocks.invokeMock.mockImplementation(async (cmd: string) =>
      cmd === "services_list" ? snap : null,
    );
    render(<ServicesPanel />);
    await flush();
    const badge = screen.getByText(/非 loopback 暴露/);
    expect(badge).toBeInTheDocument();
    // tooltip 里要有规则、地址端口、处置与时间
    const tip = badge.getAttribute("title") ?? "";
    expect(tip).toContain("L1");
    expect(tip).toContain("0.0.0.0:7000");
    expect(tip).toContain("已终止");
    // 状态本身不动：违规是正交字段
    expect(screen.getByText("已退出")).toBeInTheDocument();
  });

  it("无违规：不显示徽章", async () => {
    mocks.invokeMock.mockImplementation(async (cmd: string) =>
      cmd === "services_list" ? structuredClone(SNAPSHOT) : null,
    );
    render(<ServicesPanel />);
    await flush();
    expect(screen.queryByText(/非 loopback 暴露/)).not.toBeInTheDocument();
    expect(screen.queryByText(/占用保留端口/)).not.toBeInTheDocument();
  });

  it("平台不支持采集：明说端口闸在本平台不生效", async () => {
    const snap = structuredClone(SNAPSHOT) as unknown as Record<string, unknown>;
    snap.listeningSupported = false;
    mocks.invokeMock.mockImplementation(async (cmd: string) =>
      cmd === "services_list" ? snap : null,
    );
    render(<ServicesPanel />);
    await flush();
    expect(screen.getByText(/本平台暂不支持监听端口采集/)).toBeInTheDocument();
  });

  it("平台支持采集：不显示那句说明", async () => {
    const snap = structuredClone(SNAPSHOT) as unknown as Record<string, unknown>;
    snap.listeningSupported = true;
    mocks.invokeMock.mockImplementation(async (cmd: string) =>
      cmd === "services_list" ? snap : null,
    );
    render(<ServicesPanel />);
    await flush();
    expect(screen.queryByText(/本平台暂不支持监听端口采集/)).not.toBeInTheDocument();
  });

  it("采集失败：明说端口闸本轮未判（不是「判了没事」）", async () => {
    const snap = structuredClone(SNAPSHOT) as unknown as Record<string, unknown>;
    snap.listeningSupported = true;
    snap.listeningSampleOk = false;
    mocks.invokeMock.mockImplementation(async (cmd: string) =>
      cmd === "services_list" ? snap : null,
    );
    render(<ServicesPanel />);
    await flush();
    expect(screen.getByText(/端口闸本轮未判/)).toBeInTheDocument();
  });

  it("采样成功：不显示那句说明", async () => {
    const snap = structuredClone(SNAPSHOT) as unknown as Record<string, unknown>;
    snap.listeningSupported = true;
    snap.listeningSampleOk = true;
    mocks.invokeMock.mockImplementation(async (cmd: string) =>
      cmd === "services_list" ? snap : null,
    );
    render(<ServicesPanel />);
    await flush();
    expect(screen.queryByText(/端口闸本轮未判/)).not.toBeInTheDocument();
  });

  it("平台采不到资源：明说「没占用」不等于没判，且不显示合计内存", async () => {
    // Windows 上进程快照层退化 → 合计恒为 0。显示「合计内存 0 MB」等于告诉
    // 用户「这些服务不占内存」——那是**没判**，不是「判了没事」。
    const snap = structuredClone(SNAPSHOT) as unknown as Record<string, unknown>;
    snap.snapshotSupported = false;
    snap.totalRssMb = null;
    mocks.invokeMock.mockImplementation(async (cmd: string) =>
      cmd === "services_list" ? snap : null,
    );
    render(<ServicesPanel />);
    await flush();
    expect(screen.getByText(/本平台暂不支持进程资源采集/)).toBeInTheDocument();
    expect(screen.queryByText(/合计内存/)).not.toBeInTheDocument();
    expect(screen.queryByText(/合计内存 0 MB/)).not.toBeInTheDocument();
  });

  it("平台采得到资源：显示合计内存，且不显示那句能力说明", async () => {
    const snap = structuredClone(SNAPSHOT) as unknown as Record<string, unknown>;
    snap.snapshotSupported = true;
    mocks.invokeMock.mockImplementation(async (cmd: string) =>
      cmd === "services_list" ? snap : null,
    );
    render(<ServicesPanel />);
    await flush();
    expect(screen.getByText(/合计内存 145 MB/)).toBeInTheDocument();
    expect(screen.queryByText(/本平台暂不支持进程资源采集/)).not.toBeInTheDocument();
  });
});
