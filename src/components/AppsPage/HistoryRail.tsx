import { useCallback, useEffect, useState } from "react";
import {
  AppRun,
  AppVersionMeta,
  listAppRuns,
  listAppVersions,
  restoreAppVersion,
} from "../../lib/apps";
import { formatMonthDayTime } from "../../format";
import { useConfirm } from "../../lib/useConfirm";
import { handleCommandError } from "../../lib/errorHandler";

/** 工作台右栏：运行记录 + 版本快照两页签，常驻显示 */
export function HistoryRail({
  appId,
  refreshKey,
  onChanged,
}: {
  appId: string;
  /** 运行结束后刷新运行记录（最新 runId + 运行收尾计数） */
  refreshKey: string | number;
  onChanged: () => void;
}) {
  const [tab, setTab] = useState<"runs" | "versions">("runs");
  return (
    <aside className="nm-card flex flex-col gap-2 p-3">
      <div className="flex items-center gap-0.5">
        <TabChip active={tab === "runs"} onClick={() => setTab("runs")}>
          运行记录
        </TabChip>
        <TabChip active={tab === "versions"} onClick={() => setTab("versions")}>
          版本
        </TabChip>
      </div>
      {tab === "runs" ? (
        <RunsList appId={appId} refreshKey={refreshKey} />
      ) : (
        <VersionsList appId={appId} onChanged={onChanged} />
      )}
    </aside>
  );
}

function TabChip({
  active,
  onClick,
  children,
}: {
  active: boolean;
  onClick: () => void;
  children: React.ReactNode;
}) {
  return (
    <button
      type="button"
      className={`rounded-[var(--r-sm)] px-2 py-0.5 text-[10px] transition-colors duration-[var(--dur-chip)] ease-[var(--ease-out)] ${
        active
          ? "bg-[var(--hover-bg)] font-medium text-[var(--t1)]"
          : "text-[var(--t5)] hover:text-[var(--t3)]"
      }`}
      onClick={onClick}
    >
      {children}
    </button>
  );
}

function RunsList({
  appId,
  refreshKey,
}: {
  appId: string;
  refreshKey: string | number;
}) {
  const [runs, setRuns] = useState<AppRun[] | null>(null);
  // 失败 ≠ 空库：catch 落错误态而不是 []，否则读失败被显示成「还没有运行记录」
  const [loadError, setLoadError] = useState(false);
  useEffect(() => {
    let alive = true;
    listAppRuns(appId, 10)
      .then((r) => {
        if (!alive) return;
        setRuns(r);
        setLoadError(false);
      })
      .catch(() => {
        if (alive) setLoadError(true);
      });
    return () => {
      alive = false;
    };
  }, [appId, refreshKey]);
  if (runs === null && loadError) {
    return <p className="text-[10px] text-[var(--t5)]">运行记录读取失败，稍后重试</p>;
  }
  if (runs === null) {
    return <p className="text-[10px] text-[var(--t5)]">加载中…</p>;
  }
  if (runs.length === 0) {
    return <p className="text-[10px] text-[var(--t5)]">还没有运行记录</p>;
  }
  return (
    <div className="flex flex-col gap-1.5">
      {runs.map((r) => (
        <div
          key={r.id}
          className="flex items-center gap-2 text-[10px] text-[var(--t4)]"
        >
          <span
            aria-hidden
            className={`h-1.5 w-1.5 shrink-0 rounded-full ${
              r.status === "ok"
                ? "bg-[var(--success)]"
                : r.status === "timeout" || r.status === "stopped"
                  ? "bg-[var(--t5)]"
                  : "bg-[var(--danger)]"
            }`}
          />
          <span className="shrink-0 tabular-nums">
            {formatMonthDayTime(r.startedAt)}
          </span>
          {r.durationMs != null && (
            <span className="shrink-0 tabular-nums text-[var(--t5)]">
              {(r.durationMs / 1000).toFixed(1)}s
            </span>
          )}
          {r.summary && (
            <span className="min-w-0 flex-1 truncate" title={r.summary}>
              {r.summary}
            </span>
          )}
        </div>
      ))}
    </div>
  );
}

const SOURCE_LABELS: Record<string, string> = {
  create: "创建",
  update: "更新",
  restore: "回滚",
};

function VersionsList({
  appId,
  onChanged,
}: {
  appId: string;
  onChanged: () => void;
}) {
  const [versions, setVersions] = useState<AppVersionMeta[] | null>(null);
  // 失败 ≠ 空库：同 RunsList
  const [loadError, setLoadError] = useState(false);
  const [busy, setBusy] = useState(false);
  const confirm = useConfirm();
  const reload = useCallback(() => {
    listAppVersions(appId)
      .then((v) => {
        setVersions(v);
        setLoadError(false);
      })
      .catch(() => setLoadError(true));
  }, [appId]);
  useEffect(() => {
    reload();
  }, [reload]);
  if (versions === null && loadError) {
    return <p className="text-[10px] text-[var(--t5)]">版本快照读取失败，稍后重试</p>;
  }
  if (versions === null) {
    return <p className="text-[10px] text-[var(--t5)]">加载中…</p>;
  }
  if (versions.length === 0) {
    return <p className="text-[10px] text-[var(--t5)]">还没有版本快照</p>;
  }
  return (
    <div className="flex flex-col gap-1">
      {versions.map((v, i) => (
        <div
          key={v.id}
          className="flex items-center gap-2 text-[10px] text-[var(--t4)]"
        >
          <span className="shrink-0 font-medium tabular-nums text-[var(--t3)]">
            v{v.version}
          </span>
          <span className="shrink-0 tabular-nums">
            {formatMonthDayTime(v.createdAt)}
          </span>
          <span className="shrink-0">{SOURCE_LABELS[v.source] ?? v.source}</span>
          <span className="min-w-0 flex-1 truncate" title={v.name}>
            {v.name}
          </span>
          {/* 最新版（列表首位）就是当前内容，不提供回滚 */}
          {i > 0 && (
            <button
              type="button"
              className="nm-btn shrink-0 px-1.5 py-0.5 text-[10px] text-[var(--t3)] disabled:opacity-55"
              disabled={busy}
              onClick={async () => {
                const ok = await confirm({
                  title: "回滚版本",
                  message: `回滚到 v${v.version}？当前内容会先存为新版本，可再次回滚撤销。`,
                  okLabel: "回滚",
                });
                if (!ok) return;
                setBusy(true);
                try {
                  await restoreAppVersion(appId, v.version);
                  reload();
                  onChanged();
                } catch (e) {
                  handleCommandError(e, "回滚版本");
                } finally {
                  setBusy(false);
                }
              }}
            >
              {busy ? "回滚中…" : "回滚"}
            </button>
          )}
        </div>
      ))}
    </div>
  );
}
