import {
  Check,
  CircleX,
  FileText,
  FolderOpen,
  Loader2,
  MessageSquare,
  PictureInPicture2,
  Square,
} from "lucide-react";
import {
  App,
  AppRun,
  AppRunResult,
  openAppOutput,
  parseInputSchema,
  SessionUiState,
} from "../../lib/apps";
import { relativeTime } from "../../format";
import { handleCommandError } from "../../lib/errorHandler";
import { SessionUiView } from "./SessionUiView";
import { sessionStatusText } from "./appShared";

/** 工作台中间结果画布：展示本次会话内真实发生的运行结果；历史记录只给记录字段，不回放全文 */
export function RunResultView({
  app,
  result,
  lastRun,
  sessionUi,
  running,
  onSessionAction,
  onStopSession,
  onPopOut,
}: {
  app: App;
  result: AppRunResult | undefined;
  lastRun: AppRun | null | undefined;
  sessionUi: SessionUiState | undefined;
  running: boolean;
  onSessionAction: (
    runId: number,
    action: string,
    payload: Record<string, unknown>,
  ) => Promise<void>;
  onStopSession: (runId?: number) => void;
  /** 把进行中的会话收进画中画小窗（离开工作台但会话继续运行） */
  onPopOut: () => void;
}) {
  const sessionStarting = app.runtime === "session" && running && !sessionUi;

  if (!result && !sessionUi && !sessionStarting) {
    const form = parseInputSchema(app.inputSchema)?.kind === "form";
    return (
      <section className="nm-card flex min-h-[260px] flex-col items-center justify-center gap-2 p-6 text-center">
        <FileText size={20} aria-hidden className="text-[var(--t5)]" />
        <p className="text-sm font-medium text-[var(--t2)]">还没有本次运行结果</p>
        <p className="text-xs leading-relaxed text-[var(--t4)]">
          {form
            ? "在左侧填写字段后点「运行」，结果会显示在这里"
            : "在左侧选择本次输入文件并运行，结果会显示在这里"}
        </p>
        {lastRun && (
          <p className="mt-1 text-[11px] text-[var(--t5)]">
            上次运行：{lastRun.status === "ok" ? "成功" : lastRun.status === "timeout" ? "超时" : lastRun.status === "stopped" ? "已停止" : "失败"} ·{" "}
            {relativeTime(lastRun.startedAt)}
            {lastRun.summary ? ` · ${lastRun.summary}` : ""}
          </p>
        )}
      </section>
    );
  }

  const sessionCard = sessionUi ? (
    <section className="nm-card flex min-w-0 flex-col gap-3 p-4">
      <div className="flex flex-wrap items-center gap-2">
        <MessageSquare
          size={15}
          aria-hidden
          className="shrink-0 text-[var(--brand)]"
        />
        <p className="text-sm font-semibold text-[var(--t1)]">
          「{app.name}」会话
        </p>
        <span className="text-[11px] tabular-nums text-[var(--t5)]">
          #{sessionUi.runId}
        </span>
        {sessionUi.ended ? (
          <span role="status" className="nm-tag text-[10px]">
            {`会话已结束${
              sessionStatusText(sessionUi.status)
                ? `（${sessionStatusText(sessionUi.status)}）`
                : ""
            }`}
          </span>
        ) : (
          <>
            <span className="nm-tag text-[10px]">进行中</span>
            <div className="flex-1" />
            <button
              type="button"
              className="nm-btn flex h-7 items-center gap-1.5 rounded-[var(--r-sm)] px-2.5 text-[11px]"
              title="收进画中画小窗：切到别的页面也会继续运行"
              onClick={onPopOut}
            >
              <PictureInPicture2 size={12} aria-hidden />
              画中画
            </button>
            <button
              type="button"
              className="nm-btn flex h-7 items-center gap-1.5 rounded-[var(--r-sm)] px-2.5 text-[11px]"
              onClick={() => onStopSession(sessionUi.runId)}
            >
              <Square size={11} aria-hidden />
              停止会话
            </button>
          </>
        )}
      </div>
      <SessionUiView
        key={`${sessionUi.runId}:${sessionUi.seq}`}
        appId={app.id}
        runId={sessionUi.runId}
        nodes={sessionUi.nodes}
        ended={sessionUi.ended}
        onAction={(action, payload) =>
          onSessionAction(sessionUi.runId, action, payload)
        }
      />
    </section>
  ) : sessionStarting ? (
    <section className="nm-card flex min-h-[260px] flex-col items-center justify-center gap-3 p-6 text-center">
      <Loader2
        size={18}
        aria-hidden
        className="wmsg-activity text-[var(--brand)]"
      />
      <p className="text-sm font-medium text-[var(--t2)]">会话启动中…</p>
      <div className="flex items-center gap-1.5">
        <button
          type="button"
          className="nm-btn flex h-7 items-center gap-1.5 rounded-[var(--r-sm)] px-2.5 text-[11px]"
          title="收进画中画小窗：切到别的页面也会继续运行"
          onClick={onPopOut}
        >
          <PictureInPicture2 size={12} aria-hidden />
          画中画
        </button>
        <button
          type="button"
          className="nm-btn flex h-7 items-center gap-1.5 rounded-[var(--r-sm)] px-2.5 text-[11px]"
          onClick={() => onStopSession()}
        >
          <Square size={11} aria-hidden />
          停止会话
        </button>
      </div>
    </section>
  ) : null;

  const resultCard = result ? (
    <ResultCard app={app} result={result} />
  ) : null;

  if (sessionCard && resultCard) {
    return (
      <div className="flex min-w-0 flex-col gap-3">
        {sessionCard}
        {resultCard}
      </div>
    );
  }
  return sessionCard ?? resultCard;
}

function ResultCard({ app, result }: { app: App; result: AppRunResult }) {
  const failed = result.exitCode !== 0;
  const extras = result.resultJson
    ? Object.entries(result.resultJson).filter(([k]) => k !== "summary")
    : [];

  return (
    <section
      className={`nm-card flex min-w-0 flex-col gap-3 p-4 ${
        failed
          ? "border-[color-mix(in_srgb,var(--danger)_35%,transparent)]"
          : ""
      }`}
    >
      <div className="flex flex-wrap items-center gap-2">
        {failed ? (
          <CircleX size={15} aria-hidden className="shrink-0 text-[var(--danger)]" />
        ) : (
          <Check size={15} aria-hidden className="shrink-0 text-[var(--success)]" />
        )}
        <p className="text-sm font-semibold text-[var(--t1)]">
          「{app.name}」{failed ? "运行失败" : "运行完成"}
        </p>
        <span className="text-[11px] tabular-nums text-[var(--t4)]">
          {(result.durationMs / 1000).toFixed(1)}s
        </span>
        <span className="text-[11px] tabular-nums text-[var(--t5)]">
          #{result.runId}
        </span>
      </div>

      {result.summary && (
        <p className="whitespace-pre-wrap break-words text-xs leading-relaxed text-[var(--t2)]">
          {result.summary}
        </p>
      )}

      {extras.length > 0 && (
        <dl className="grid grid-cols-[minmax(90px,auto)_minmax(0,1fr)] gap-x-3 gap-y-1 rounded-[var(--r-sm)] border border-[var(--edge)] bg-[var(--surface)] p-2.5 text-[11px]">
          {extras.map(([k, v]) => (
            <div key={k} className="contents">
              <dt className="truncate text-[var(--t5)]" title={k}>
                {k}
              </dt>
              <dd className="min-w-0 break-words text-[var(--t2)]">
                {formatValue(v)}
              </dd>
            </div>
          ))}
        </dl>
      )}

      {result.truncated && (
        <p className="text-[11px] text-[var(--plan-amber)]">
          输出超过 64KB 上限，仅保留开头部分
        </p>
      )}

      {result.stdout && (
        <details className="rounded-[var(--r-sm)] border border-[var(--edge)] bg-[var(--surface)] px-2.5 py-1.5">
          <summary className="cursor-pointer text-[11px] text-[var(--t4)]">
            标准输出（stdout）
          </summary>
          <pre className="mt-1 max-h-60 overflow-auto whitespace-pre-wrap break-words text-[11px] leading-relaxed text-[var(--t3)]">
            {result.stdout}
          </pre>
        </details>
      )}

      {result.stderr && (
        <details className="rounded-[var(--r-sm)] border border-[var(--edge)] bg-[var(--surface)] px-2.5 py-1.5">
          <summary className="cursor-pointer text-[11px] text-[var(--t4)]">
            标准错误（stderr）
          </summary>
          <pre className="mt-1 max-h-60 overflow-auto whitespace-pre-wrap break-words text-[11px] leading-relaxed text-[var(--t3)]">
            {result.stderr}
          </pre>
        </details>
      )}

      <div className="flex justify-end">
        <button
          type="button"
          className="nm-btn flex h-7 items-center gap-1.5 rounded-[var(--r-sm)] px-2.5 text-[11px] text-[var(--t3)]"
          onClick={() => {
            openAppOutput(app.id, result.runId).catch((e) =>
              handleCommandError(e, "打开产物目录"),
            );
          }}
        >
          <FolderOpen size={12} aria-hidden />
          打开产物目录
        </button>
      </div>
    </section>
  );
}

function formatValue(v: unknown): string {
  if (v === null || v === undefined) return "—";
  if (typeof v === "string") return v;
  if (typeof v === "number" || typeof v === "boolean") return String(v);
  try {
    return JSON.stringify(v);
  } catch {
    return String(v);
  }
}
