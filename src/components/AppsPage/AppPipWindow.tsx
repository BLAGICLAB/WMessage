import { Loader2, Maximize2, X } from "lucide-react";
import { useAppsSession } from "./AppsSessionContext";
import { SessionUiView } from "./SessionUiView";
import { sessionStatusText, tileColor } from "./appShared";

/** 画中画小窗：常驻会话（小游戏/持续会话）收进右下角浮窗，切到别的页面也继续运行。
 *  只渲染宿主清洗过的声明式节点，不执行任意代码；关闭运行中的小窗 = 停止会话。 */
export function AppPipWindow({
  onOpenApp,
}: {
  /** 返回工作台：切到程序页并打开对应程序（由壳层负责视图切换与聚焦） */
  onOpenApp?: (appId: string) => void;
}) {
  const { pip, sessionUis, starting, sendAction, cancelSession, closePip } =
    useAppsSession();

  if (!pip) return null;
  const sessionUi = sessionUis[pip.appId];
  const isStarting = !sessionUi && !!starting[pip.appId];
  const active = sessionUi ? !sessionUi.ended : isStarting;

  const handleExpand = () => {
    const appId = pip.appId;
    closePip();
    onOpenApp?.(appId);
  };

  const handleClose = () => {
    if (sessionUi && !sessionUi.ended) {
      cancelSession(pip.appId, sessionUi.runId);
    } else if (!sessionUi && isStarting) {
      cancelSession(pip.appId);
    }
    closePip();
  };

  return (
    <aside
      aria-label={`画中画：${pip.name}`}
      className="nm-card fixed right-4 bottom-4 z-30 flex w-[340px] max-w-[calc(100vw-2rem)] flex-col gap-2.5 p-3 shadow-[0_12px_32px_rgba(0,0,0,0.28)]"
    >
      <header className="flex items-center gap-2">
        <span
          aria-hidden
          className="app-tile flex h-8 w-8 shrink-0 items-center justify-center rounded-[var(--r-md)] text-base"
          style={{ "--c": tileColor(pip.appId) } as React.CSSProperties}
        >
          {pip.icon || "📦"}
        </span>
        <div className="min-w-0 flex-1">
          <p className="truncate text-xs font-semibold text-[var(--t1)]">
            {pip.name}
          </p>
          <p className="truncate text-[10px] tabular-nums text-[var(--t5)]">
            {sessionUi
              ? `会话 #${sessionUi.runId}`
              : isStarting
                ? "会话启动中…"
                : "画中画"}
          </p>
        </div>
        <button
          type="button"
          className="nm-icon-btn h-7 w-7 shrink-0"
          aria-label="返回工作台"
          title="返回工作台"
          onClick={handleExpand}
        >
          <Maximize2 size={13} aria-hidden />
        </button>
        <button
          type="button"
          className="nm-icon-btn h-7 w-7 shrink-0"
          aria-label={active ? "停止会话并关闭" : "关闭画中画"}
          title={active ? "停止会话并关闭画中画" : "关闭画中画"}
          onClick={handleClose}
        >
          <X size={13} aria-hidden />
        </button>
      </header>

      {sessionUi && sessionUi.ended && (
        <span role="status" className="nm-tag w-fit text-[10px]">
          {`会话已结束${
            sessionStatusText(sessionUi.status)
              ? `（${sessionStatusText(sessionUi.status)}）`
              : ""
          }`}
        </span>
      )}

      {sessionUi ? (
        <div className="max-h-[min(60vh,420px)] overflow-y-auto pr-0.5">
          <SessionUiView
            key={`${sessionUi.runId}:${sessionUi.seq}`}
            appId={pip.appId}
            runId={sessionUi.runId}
            nodes={sessionUi.nodes}
            ended={sessionUi.ended}
            onAction={(action, payload) =>
              sendAction(sessionUi.runId, action, payload)
            }
          />
        </div>
      ) : isStarting ? (
        <div className="flex items-center gap-2 py-3 text-xs text-[var(--t4)]">
          <Loader2
            size={14}
            aria-hidden
            className="wmsg-activity text-[var(--brand)]"
          />
          会话启动中…
        </div>
      ) : (
        <p className="py-2 text-[11px] text-[var(--t5)]">当前没有会话界面</p>
      )}
    </aside>
  );
}
