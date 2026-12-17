import {
  Archive,
  ArrowLeft,
  ArrowUp,
  Download,
  FolderOpen,
  X,
} from "lucide-react";
import {
  App,
  AppRun,
  AppRunResult,
  fmtTimeoutSecs,
  openAppOutput,
  parseInputSchema,
  SessionUiState,
} from "../../lib/apps";
import { handleCommandError } from "../../lib/errorHandler";
import { DraftBadge, tileColor } from "./appShared";
import { AppInputPanel } from "./AppInputPanel";
import { RunResultView } from "./RunResultView";
import { HistoryRail } from "./HistoryRail";

/** 单个程序的工作台：左侧输入、中间结果画布、右侧运行记录/版本 */
export function AppWorkspace({
  app,
  lastRun,
  result,
  sessionUi,
  running,
  notice,
  onNotice,
  onRun,
  onSessionAction,
  onStopSession,
  onPopOut,
  onBack,
  onPublish,
  onExport,
  onArchive,
  onReload,
  runEpoch,
}: {
  app: App;
  lastRun: AppRun | null | undefined;
  result: AppRunResult | undefined;
  sessionUi: SessionUiState | undefined;
  running: boolean;
  notice: string | null;
  onNotice: (notice: string | null) => void;
  onRun: (params: Record<string, unknown> | null) => void;
  onSessionAction: (
    runId: number,
    action: string,
    payload: Record<string, unknown>,
  ) => Promise<void>;
  onStopSession: (runId?: number) => void;
  onPopOut: () => void;
  onBack: () => void;
  onPublish: () => void;
  onExport: () => void;
  onArchive: () => void;
  onReload: () => void;
  /** 运行收尾计数：失败/停止路径没有新 runId，也靠它刷新右栏 */
  runEpoch: number;
}) {
  const inputKind = parseInputSchema(app.inputSchema)?.kind ?? "folder";
  return (
    <div className="flex flex-col gap-4">
      <div className="flex flex-wrap items-center gap-2">
        <button
          type="button"
          className="nm-btn flex h-8 shrink-0 items-center gap-1.5 whitespace-nowrap px-2.5 text-xs text-[var(--t3)]"
          onClick={onBack}
        >
          <ArrowLeft size={13} aria-hidden />
          返回程序库
        </button>
        <span
          aria-hidden
          className="app-tile flex h-9 w-9 shrink-0 items-center justify-center rounded-[var(--r-md)] text-lg"
          style={{ "--c": tileColor(app.id) } as React.CSSProperties}
        >
          {app.icon || "📦"}
        </span>
        <div className="min-w-0">
          <div className="flex items-center gap-1.5">
            <h2 className="truncate text-base font-semibold text-[var(--t1)]">
              {app.name}
            </h2>
            {app.status === "draft" && <DraftBadge />}
          </div>
          {app.description && (
            <p className="truncate text-[11px] text-[var(--t4)]">{app.description}</p>
          )}
        </div>
        <div className="flex items-center gap-1.5">
          <span className="nm-tag text-[10px]">
            {inputKind === "form" ? "表单" : "文件夹"}
          </span>
          {app.timeoutSecs != null && (
            <span className="nm-tag text-[10px] tabular-nums">
              最长 {fmtTimeoutSecs(app.timeoutSecs)}
            </span>
          )}
        </div>
        <div className="flex-1" />
        {app.status === "draft" && (
          <button
            type="button"
            className="nm-btn flex h-8 shrink-0 items-center gap-1.5 whitespace-nowrap px-2.5 text-xs"
            onClick={onPublish}
            title="试跑满意后上架为已启用"
          >
            <ArrowUp size={13} aria-hidden />
            上架
          </button>
        )}
        <button
          type="button"
          className="nm-icon-btn h-8 w-8"
          title="导出成 zip 包（发给同事）"
          aria-label={`导出程序：${app.name}`}
          onClick={onExport}
        >
          <Download size={14} aria-hidden />
        </button>
        <button
          type="button"
          className="nm-icon-btn h-8 w-8 text-[var(--t5)] hover:text-[var(--t2)]"
          title="归档程序（移入已归档，可恢复）"
          aria-label={`归档程序：${app.name}`}
          onClick={onArchive}
        >
          <Archive size={14} aria-hidden />
        </button>
        <button
          type="button"
          className="nm-icon-btn h-8 w-8"
          title="在系统文件管理器中打开 output/"
          aria-label="打开产物目录"
          onClick={() => {
            openAppOutput(app.id).catch((e) =>
              handleCommandError(e, "打开产物目录"),
            );
          }}
        >
          <FolderOpen size={14} aria-hidden />
        </button>
      </div>

      {notice && (
        <div className="flex shrink-0 items-center gap-2 rounded-[var(--r-md)] border border-[var(--edge)] bg-[var(--surface)] px-3 py-2 text-xs text-[var(--t3)]">
          <span className="min-w-0 flex-1">{notice}</span>
          <button
            type="button"
            className="nm-icon-btn h-6 w-6 shrink-0"
            aria-label="关闭提示"
            onClick={() => onNotice(null)}
          >
            <X size={13} aria-hidden />
          </button>
        </div>
      )}

      <div className="grid grid-cols-1 gap-4 lg:grid-cols-[280px_minmax(0,1fr)] xl:grid-cols-[280px_minmax(0,1fr)_300px]">
        <AppInputPanel
          key={`${app.id}:${app.inputSchema}`}
          app={app}
          running={running}
          onRun={onRun}
        />
        <RunResultView
          app={app}
          result={result}
          lastRun={lastRun}
          sessionUi={sessionUi}
          running={running}
          onSessionAction={onSessionAction}
          onStopSession={onStopSession}
          onPopOut={onPopOut}
        />
        <div className="lg:col-span-2 xl:col-span-1">
          <HistoryRail
            appId={app.id}
            refreshKey={`${result?.runId ?? 0}:${runEpoch}`}
            onChanged={onReload}
          />
        </div>
      </div>
    </div>
  );
}
