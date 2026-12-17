// SettingsPage 子模块：受管长驻服务面板。
//
// 数据流：services_list 读宿主托管的服务全景（状态 / pid / 运行时长 / 资源占用 /
// 输出尾部），services_stop 停一个服务（后端走 SIGINT→SIGTERM→SIGKILL 阶梯）。
// 面板只做「看 + 停」：起服务是机器人的活，用户在这里看着它、随时叫停。
// 资源告警（RSS / CPU）只出声不自动杀——杀正在构建的 dev server 比让它跑飞更糟。

import { useCallback, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { RefreshCw, Server, Square } from "lucide-react";
import { handleCommandError, formatCommandError } from "../../lib/errorHandler";
import { formatUptime } from "../../lib/uptime";
import { useRaceSeq } from "../../lib/useRaceSeq";
import { EmptyState } from "../EmptyState";

/** 服务状态（后端 ServiceState 的小写形态） */
type ServiceState = "starting" | "running" | "stopping" | "exited" | "failed";

/** 一个受管服务的展示视图（后端 services_snapshot_json 的单条） */
type ManagedServiceView = {
  serviceId: string;
  name: string;
  command: string;
  args: string[];
  cwd: string;
  pid: number;
  state: ServiceState;
  startedAt: number;
  uptimeSecs: number;
  exitCode: number | null;
  sessionId: string | null;
  readySnapshot?: string;
  /** 整棵进程树合计的常驻内存（MB），没采到时没有这个字段 */
  rssMb?: number;
  /** 整棵进程树合计的 CPU 占用率（百分比） */
  cpuPct?: number;
  /** 告警项（rss_over_limit / cpu_sustained_high） */
  warnings: string[];
  /** 最近一次端口/地址违规（正交于生命周期状态：服务死了记录还在） */
  violation?: {
    rule: "L1" | "L2" | "L3";
    address: string;
    port: number;
    at: number;
    action: "killed" | "rejected";
    detail: string;
  };
  stdoutTail?: string[];
  stderrTail?: string[];
};

/** 服务全景（后端 services_snapshot_json） */
type ServicesSnapshot = {
  services: ManagedServiceView[];
  /**
   * 全部在跑服务的合计内存（MB）。
   * 本平台采不到进程资源时为 null——**「没判」不是「没占用」**，
   * 面板不能把它显示成「合计内存 0 MB」。
   */
  totalRssMb: number | null;
  /** 本平台能不能采到进程资源占用（Windows 不能） */
  snapshotSupported?: boolean;
  warnings: string[];
  sampledAt: number | null;
  /** 本平台能不能采到监听 socket（Windows 不能） */
  listeningSupported?: boolean;
  /**
   * 最近一次监听端口采样是否成功。false = 采集路径存在但本次采不到——
   * 端口闸本轮**没判**（不是「判了没事」），必须说出来。
   */
  listeningSampleOk?: boolean;
};

/** 状态 → 中文 + 徽章色 */
const STATE_LABEL: Record<ServiceState, { text: string; cls: string }> = {
  starting: { text: "启动中", cls: "text-blue-600 bg-blue-50" },
  running: { text: "运行中", cls: "text-emerald-600 bg-emerald-50" },
  stopping: { text: "停止中", cls: "text-amber-600 bg-amber-50" },
  exited: { text: "已退出", cls: "text-[var(--t5)] bg-[var(--inset-bg)]" },
  failed: { text: "启动失败", cls: "text-red-600 bg-red-50" },
};

/** 告警项 → 中文 */
const WARNING_LABEL: Record<string, string> = {
  rss_over_limit: "内存超阈值（>512MB）",
  cpu_sustained_high: "CPU 持续跑满（>95% 持续 5 分钟）",
  total_rss_over_limit: "全部服务合计内存超阈值（>1GB）",
};

/** 违规档位 → 中文短标签 */
const VIOLATION_LABEL: Record<string, string> = {
  L1: "非 loopback 暴露",
  L2: "占用保留端口",
  L3: "特权端口",
};

/** 受管服务面板：看状态与资源占用，随时停掉不用的服务。
 *
 *  active：本分类是否正在显示。设置页分类是「惰性挂载 + hidden 隐藏」，
 *  面板挂上后不会卸载——可见性要由外面告知，否则不可见时也在后台
 *  5s 一次地调 services_list（后端每轮都要拍进程快照）。 */
export function ServicesPanel({ active = true }: { active?: boolean }) {
  const [snapshot, setSnapshot] = useState<ServicesSnapshot | null>(null);
  const [busyId, setBusyId] = useState("");
  const [error, setError] = useState("");
  // 竞态令牌：5s 轮询与手动刷新可能并发，慢的旧响应后到会覆盖新快照——
  // 面板是「看 + 停」的控制面，对着一份过期的 pid 点「停止」会误伤。
  const race = useRaceSeq();
  // 在飞标记（ref）：render 之间不变，闸与按钮态都读它
  const inFlightRef = useRef(false);
  const [refreshing, setRefreshing] = useState(false);

  /** 拉一次服务快照。
   *
   * force=true（手动刷新 / 停止后刷新）：不等在飞的那次，直接发起——用户
   * 刚点了「停止」，等 5s 轮询才反映出来是不能接受的。
   * force=false（轮询）：在飞时跳过——5s 一轮的服务列表接口不慢，堆积
   * 只会让每一拍都被下一拍作废（慢响应永远盖不掉）。
   */
  const refresh = useCallback(async (force = false) => {
    if (!force && inFlightRef.current) return;
    const seq = race.next();
    inFlightRef.current = true;
    setRefreshing(true);
    try {
      const snap = await invoke<ServicesSnapshot>("services_list");
      if (!race.isCurrent(seq)) return; // 已有更新的一拍在飞，丢弃过期结果
      setSnapshot(snap);
      setError(""); // 成功即清错误行（失败过一次后错误行常驻是缺陷）
    } catch (e) {
      if (!race.isCurrent(seq)) return;
      handleCommandError(e, "services_list", { silent: true });
      setError(formatCommandError(e));
    } finally {
      if (race.isCurrent(seq)) {
        inFlightRef.current = false;
        setRefreshing(false);
      }
    }
  }, [race]);

  useEffect(() => {
    if (!active) return;
    // 挂载即拉一次（外部数据同步既有模式）
    // oxlint-disable-next-line react/set-state-in-effect
    void refresh();
    // 服务在跑时状态一直在变（pid / 运行时长 / 资源占用）→ 定时刷新
    const timer = setInterval(() => void refresh(), 5000);
    return () => clearInterval(timer);
  }, [active, refresh]);

  const stop = async (id: string) => {
    if (busyId) return;
    setBusyId(id);
    setError("");
    try {
      await invoke("services_stop", { serviceId: id });
      await refresh(true);
    } catch (e) {
      handleCommandError(e, "services_stop", { silent: true });
      setError(formatCommandError(e));
    } finally {
      setBusyId("");
    }
  };

  const services = snapshot?.services ?? [];
  const runningServices = services.filter(
    (s) => s.state === "running" || s.state === "starting",
  );

  return (
    <div className="nm-card p-5">
      <div className="flex items-start justify-between gap-3">
        <div>
          <h2 className="text-lg font-semibold text-[var(--t1)]">受管服务</h2>
          <p className="mt-1 text-xs text-[var(--t5)]">
            机器人起的长驻进程（node MCP server / dev server / watcher）归宿主托管：
            可查可停，退出时自动收干净。资源超阈值只告警不自动杀
          </p>
        </div>
        <button
          className="nm-btn shrink-0 px-3 py-1.5 text-xs text-[var(--t3)] inline-flex items-center gap-1"
          onClick={() => void refresh(true)}
          disabled={refreshing}
          aria-label="刷新服务列表"
        >
          <RefreshCw size={12} aria-hidden /> {refreshing ? "刷新中…" : "刷新"}
        </button>
      </div>

      {snapshot && (
        <div className="mt-3 flex flex-wrap items-center gap-x-4 gap-y-1 text-xs text-[var(--t5)]">
          <span>运行中 {runningServices.length} 个</span>
          {/* 采不到资源时不显示合计内存——写「合计内存 0 MB」等于告诉用户
              「这些服务不占内存」，而真相是「这台机器采不到」 */}
          {snapshot.totalRssMb !== null && snapshot.totalRssMb !== undefined && (
            <span>合计内存 {snapshot.totalRssMb.toFixed(0)} MB</span>
          )}
          {snapshot.warnings.map((w) => (
            <span key={w} className="text-[var(--danger)]">
              ⚠ {WARNING_LABEL[w] ?? w}
            </span>
          ))}
        </div>
      )}

      {snapshot && snapshot.snapshotSupported === false && (
        <p className="mt-1 text-xs text-[var(--t5)]">
          本平台暂不支持进程资源采集——内存 / CPU 显示为空不代表没占用
        </p>
      )}

      {snapshot && snapshot.listeningSupported === false && (
        <p className="mt-1 text-xs text-[var(--t5)]">
          本平台暂不支持监听端口采集——端口闸在本平台不生效（仅保留启动前的参数诊断）
        </p>
      )}

      {snapshot && snapshot.listeningSampleOk === false && (
        <p className="mt-1 text-xs text-[var(--danger)]">
          最近一次监听端口采集失败——端口闸本轮未判（不是「判了没事」），详见审计日志
          service.listening_sample_failed
        </p>
      )}

      {error && <p className="mt-2 text-xs text-[var(--danger)]">{error}</p>}

      {services.length === 0 ? (
        <EmptyState
          icon={<Server size={18} aria-hidden />}
          title="暂无受管服务"
          description="机器人用 start_service 起的服务会出现在这里"
        />
      ) : (
        <div className="mt-3 flex flex-col gap-2">
          {services.map((s) => {
            const badge = STATE_LABEL[s.state] ?? STATE_LABEL.exited;
            const canStop = s.state === "running" || s.state === "starting";
            const lastOut = s.stdoutTail?.filter(Boolean).slice(-1)[0] ?? "";
            return (
              <div
                key={s.serviceId}
                className="rounded border border-[var(--inset-bg)] px-3 py-2"
              >
                <div className="flex items-center gap-2">
                  <span
                    className={`shrink-0 rounded px-1.5 py-0.5 text-xs font-medium ${badge.cls}`}
                  >
                    {badge.text}
                  </span>
                  {/* 违规徽章：正交于生命周期状态——服务死了记录还在 */}
                  {s.violation && (
                    <span
                      className="shrink-0 cursor-help rounded bg-red-50 px-1.5 py-0.5 text-xs font-medium text-red-600"
                      title={`${s.violation.rule} ${VIOLATION_LABEL[s.violation.rule] ?? ""}：${s.violation.address}:${s.violation.port}（${s.violation.action === "killed" ? "已终止" : "已拒绝启动"}）· ${new Date(s.violation.at).toLocaleString()}\n${s.violation.detail}`}
                    >
                      ⚠ {VIOLATION_LABEL[s.violation.rule] ?? s.violation.rule}
                    </span>
                  )}
                  <span
                    className="min-w-0 flex-1 truncate text-xs font-medium text-[var(--t2)]"
                    title={`${s.command} ${s.args.join(" ")}`}
                  >
                    {s.name || s.command}
                    {s.name && (
                      <span className="ml-1 font-normal text-[var(--t5)]">
                        {s.command}
                      </span>
                    )}
                  </span>
                  {canStop && (
                    <button
                      className="shrink-0 inline-flex items-center gap-1 text-xs text-[var(--t5)] hover:text-[var(--danger)]"
                      onClick={() => stop(s.serviceId)}
                      disabled={busyId !== ""}
                      aria-label={`停止服务 ${s.name || s.command}`}
                    >
                      <Square size={11} aria-hidden />
                      {busyId === s.serviceId ? "停止中…" : "停止"}
                    </button>
                  )}
                </div>
                <div className="mt-1 flex flex-wrap items-center gap-x-3 gap-y-0.5 text-xs text-[var(--t5)]">
                  <span>pid {s.pid}</span>
                  <span>{formatUptime(s.uptimeSecs)}</span>
                  {s.rssMb !== undefined && (
                    <span>内存 {s.rssMb.toFixed(0)} MB</span>
                  )}
                  {s.cpuPct !== undefined && (
                    <span>CPU {s.cpuPct.toFixed(0)}%</span>
                  )}
                  {s.exitCode !== null && s.exitCode !== undefined && (
                    <span>退出码 {s.exitCode}</span>
                  )}
                </div>
                {s.warnings.length > 0 && (
                  <div className="mt-1 flex flex-wrap gap-2 text-xs text-[var(--danger)]">
                    {s.warnings.map((w) => (
                      <span key={w}>⚠ {WARNING_LABEL[w] ?? w}</span>
                    ))}
                  </div>
                )}
                {lastOut && (
                  <p
                    className="mt-1 truncate font-mono text-[11px] text-[var(--t5)]"
                    title={lastOut}
                  >
                    {lastOut}
                  </p>
                )}
              </div>
            );
          })}
        </div>
      )}
    </div>
  );
}
