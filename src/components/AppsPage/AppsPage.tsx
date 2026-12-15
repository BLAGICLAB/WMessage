import { useCallback, useEffect, useRef, useState } from "react";
import { Archive, Boxes, Plus, Upload, X } from "lucide-react";
import {
  APPS_SESSION_EVENT,
  App,
  AppRun,
  AppRunResult,
  SessionEvent,
  SessionUiState,
  archiveApp,
  cancelSessionRun,
  clearAppInput,
  deleteApp,
  importAppInputs,
  listActiveApps,
  listArchivedApps,
  listAppRuns,
  pickInputFiles,
  publishApp,
  runApp,
  sendSessionAction,
  unarchiveApp,
} from "../../lib/apps";
import { ExportAppDialog, ImportAppDialog } from "./AppPackageDialogs";
import { useConfirm } from "../../lib/useConfirm";
import { EmptyState } from "../EmptyState";
import { handleCommandError } from "../../lib/errorHandler";
import { useTauriListen } from "../../lib/useTauriListen";
import { AppCard } from "./AppCard";
import { AppWorkspace } from "./AppWorkspace";
import { CreateAppDialog } from "./CreateAppDialog";

export function AppsPage() {
  const confirm = useConfirm();
  const [apps, setApps] = useState<App[]>([]);
  const [archived, setArchived] = useState<App[]>([]);
  /** 已归档视图：归档是程序页的用户动作，没有恢复入口就是单向门 */
  const [showArchived, setShowArchived] = useState(false);
  const [loaded, setLoaded] = useState(false);
  const [lastRuns, setLastRuns] = useState<Record<string, AppRun | null>>({});
  const [createOpen, setCreateOpen] = useState(false);
  /** 导出弹窗的目标程序（null = 不开）；导入弹窗独立一个开关 */
  const [exportTarget, setExportTarget] = useState<App | null>(null);
  const [importOpen, setImportOpen] = useState(false);
  const [running, setRunning] = useState<string | null>(null);
  /** 工作台当前打开的程序（null = 程序库视图） */
  const [activeId, setActiveId] = useState<string | null>(null);
  /** 本次会话内各程序的最近一次运行结果（只覆盖当前窗口生命周期，历史不回放） */
  const [lastResults, setLastResults] = useState<
    Record<string, AppRunResult | undefined>
  >({});
  /** 运行前清空 input/ 后用户取消选文件：input/ 已空、没运行，必须说清 */
  const [notice, setNotice] = useState<string | null>(null);
  /** 会话程序的实时界面（每次 ui 全量替换，closed 置终态） */
  const [sessionUis, setSessionUis] = useState<
    Record<string, SessionUiState | undefined>
  >({});
  /** 在途运行的程序 id：离开页面/卸载时据此取消会话 */
  const runningAppRef = useRef<string | null>(null);
  /** 用户主动停止/离开：运行命令随后的失败是预期结果，不弹错误 */
  const cancelRequestedRef = useRef(false);

  useTauriListen<SessionEvent>(APPS_SESSION_EVENT, (p) => {
    if (!p || typeof p !== "object") return;
    if (p.kind === "ui") {
      setSessionUis((prev) => {
        const cur = prev[p.appId];
        if (cur && (cur.ended || cur.runId > p.runId)) return prev;
        const seq = cur && cur.runId === p.runId ? cur.seq + 1 : 1;
        return {
          ...prev,
          [p.appId]: {
            runId: p.runId,
            seq,
            nodes: Array.isArray(p.nodes) ? p.nodes : [],
            ended: false,
            status: null,
          },
        };
      });
    } else if (p.kind === "closed") {
      setSessionUis((prev) => {
        const cur = prev[p.appId];
        if (!cur || cur.runId !== p.runId || cur.ended) return prev;
        return {
          ...prev,
          [p.appId]: { ...cur, ended: true, status: p.status ?? null },
        };
      });
    }
  });

  // 程序页卸载（切走/关闭）：在途会话连同进程组一起收掉
  useEffect(() => {
    return () => {
      const id = runningAppRef.current;
      if (id) {
        cancelRequestedRef.current = true;
        void cancelSessionRun(id).catch(() => {});
      }
    };
  }, []);

  const requestCancelSession = useCallback((appId: string, runId?: number) => {
    if (runningAppRef.current === appId) cancelRequestedRef.current = true;
    cancelSessionRun(appId, runId).catch(() => {
      // 会话可能已自然结束：取消失败不打断界面收尾
    });
  }, []);

  const handleSessionAction = useCallback(
    async (
      runId: number,
      action: string,
      payload: Record<string, unknown>,
    ) => {
      try {
        await sendSessionAction(runId, action, payload);
      } catch (e) {
        handleCommandError(e, "发送会话动作", { silent: true });
        throw e;
      }
    },
    [],
  );

  // 每张卡一条「上次运行」状态线：limit=1 轻查询；单卡失败退「尚未运行」不阻塞整页
  const loadLastRun = useCallback((appId: string) => {
    listAppRuns(appId, 1)
      .then((runs) =>
        setLastRuns((prev) => ({ ...prev, [appId]: runs[0] ?? null })),
      )
      .catch(() => setLastRuns((prev) => ({ ...prev, [appId]: null })));
  }, []);

  const reload = useCallback(() => {
    Promise.all([listActiveApps(), listArchivedApps()])
      .then(([list, archivedList]) => {
        setApps(list);
        setArchived(archivedList);
        setLoaded(true);
        // 当前打开的程序被归档/删除后自动退回程序库
        setActiveId((cur) =>
          cur && !list.some((a) => a.id === cur) ? null : cur,
        );
        // 已归档视图不查上次运行：那行程序本来就不跑了，历史只在恢复后再看
        if (!showArchived) list.forEach((a) => loadLastRun(a.id));
      })
      .catch((e) => handleCommandError(e, "加载程序列表", { silent: true }));
  }, [loadLastRun, showArchived]);
  useEffect(() => {
    reload();
  }, [reload]);

  const selectedApp = activeId
    ? apps.find((a) => a.id === activeId) ?? null
    : null;

  const handleArchive = async (a: App) => {
    const ok = await confirm({
      title: "归档程序",
      message: `把「${a.name}」移出程序页？脚本、数据与运行历史都保留，可在「已归档」里恢复。`,
      okLabel: "归档",
    });
    if (!ok) return;
    try {
      await archiveApp(a.id);
      if (activeId === a.id) {
        if (a.runtime === "session") requestCancelSession(a.id);
        setActiveId(null);
      }
      reload();
    } catch (e) {
      handleCommandError(e, "归档程序");
    }
  };

  const handleUnarchive = async (a: App) => {
    try {
      await unarchiveApp(a.id);
      reload();
    } catch (e) {
      handleCommandError(e, "恢复程序");
    }
  };

  const handlePublish = async (a: App) => {
    const lastRun = lastRuns[a.id];
    // 软约束：不拦上架，只在还没有成功运行记录时把这件事说清
    const noSuccessYet =
      lastRun === null || (lastRun !== undefined && lastRun.status !== "ok");
    const ok = await confirm({
      title: "上架程序",
      message: noSuccessYet
        ? `把「${a.name}」从草稿上架为已启用？\n注意：还没有成功运行记录，建议先点「打开」进入工作台试跑通过再上架。`
        : `把「${a.name}」从草稿上架为已启用？上架后草稿徽章消失，之后仍可继续修改。`,
      okLabel: "上架",
    });
    if (!ok) return;
    try {
      await publishApp(a.id);
      reload();
    } catch (e) {
      handleCommandError(e, "上架程序");
    }
  };

  const handleDelete = async (a: App) => {
    const ok = await confirm({
      title: "彻底删除程序",
      message: `「${a.name}」将被彻底删除，无法恢复：脚本与说明书、data/ 里的预置数据、input/ 里你自己放的文件、output/ 里的全部产物，以及运行历史和版本快照。想留着的请先取消。`,
      okLabel: "彻底删除",
    });
    if (!ok) return;
    try {
      await deleteApp(a.id);
      reload();
    } catch (e) {
      handleCommandError(e, "删除程序");
    }
  };

  const handleRun = async (a: App, params: Record<string, unknown> | null) => {
    setRunning(a.id);
    runningAppRef.current = a.id;
    cancelRequestedRef.current = false;
    setNotice(null);
    if (a.runtime === "session") {
      setSessionUis((prev) =>
        prev[a.id] ? { ...prev, [a.id]: undefined } : prev,
      );
    }
    try {
      // 文件夹模式：每次运行先清空 input/，再让用户选本次输入（多选文件），
      // 复制进去才跑——旧输入不再混进本次运行
      if (params === null) {
        await clearAppInput(a.id);
        const picked = await pickInputFiles();
        if (picked.length === 0) {
          // 取消 = 不运行：input/ 已经清空，这件事必须让用户看见
          setNotice(`已清空「${a.name}」的 input/，没有选择文件，本次未运行。`);
          return;
        }
        await importAppInputs(a.id, picked);
      }
      const r = await runApp(a.id, params, undefined);
      setLastResults((prev) => ({ ...prev, [a.id]: r }));
      // 兜底置终态：closed 事件可能先到或缺失
      setSessionUis((prev) => {
        const cur = prev[a.id];
        if (!cur || cur.runId !== r.runId || cur.ended) return prev;
        return {
          ...prev,
          [a.id]: {
            ...cur,
            ended: true,
            status: cur.status ?? (r.exitCode === 0 ? "ok" : "failed"),
          },
        };
      });
      reload();
    } catch (e) {
      // 终态兜底：事件缺失时界面也不能卡在进行中
      setSessionUis((prev) => {
        const cur = prev[a.id];
        if (!cur || cur.ended) return prev;
        return {
          ...prev,
          [a.id]: {
            ...cur,
            ended: true,
            status: cur.status ?? (cancelRequestedRef.current ? "stopped" : "error"),
          },
        };
      });
      if (cancelRequestedRef.current) {
        // 用户主动停止/离开：命令报「已停止」是预期结果，不弹错误
        reload();
      } else {
        handleCommandError(e, `运行 ${a.name}`);
      }
    } finally {
      if (runningAppRef.current === a.id) runningAppRef.current = null;
      cancelRequestedRef.current = false;
      setRunning(null);
    }
  };

  const noticeBanner = notice && (
    <div className="flex shrink-0 items-center gap-2 rounded-[var(--r-md)] border border-[var(--edge)] bg-[var(--surface)] px-3 py-2 text-xs text-[var(--t3)]">
      <span className="min-w-0 flex-1">{notice}</span>
      <button
        type="button"
        className="nm-icon-btn h-6 w-6 shrink-0"
        aria-label="关闭提示"
        onClick={() => setNotice(null)}
      >
        <X size={13} aria-hidden />
      </button>
    </div>
  );

  if (selectedApp && !showArchived) {
    return (
      <div className="flex flex-col gap-4">
        <AppWorkspace
          app={selectedApp}
          lastRun={lastRuns[selectedApp.id]}
          result={lastResults[selectedApp.id]}
          sessionUi={sessionUis[selectedApp.id]}
          running={running === selectedApp.id}
          notice={notice}
          onNotice={setNotice}
          onRun={(params) => void handleRun(selectedApp, params)}
          onSessionAction={handleSessionAction}
          onStopSession={(runId) =>
            requestCancelSession(selectedApp.id, runId)
          }
          onBack={() => {
            if (selectedApp.runtime === "session") {
              requestCancelSession(selectedApp.id);
            }
            setNotice(null);
            setActiveId(null);
            reload();
          }}
          onPublish={() => void handlePublish(selectedApp)}
          onExport={() => setExportTarget(selectedApp)}
          onArchive={() => void handleArchive(selectedApp)}
          onReload={reload}
        />
        {exportTarget && (
          <ExportAppDialog
            app={exportTarget}
            onClose={() => setExportTarget(null)}
            onExported={(fileName) => {
              setExportTarget(null);
              setNotice(`已导出「${fileName}」，可以直接发给同事`);
            }}
          />
        )}
      </div>
    );
  }

  return (
    <div className="flex flex-col gap-4">
      <div className="flex shrink-0 flex-wrap items-center gap-2">
        <h2 className="text-base font-semibold text-[var(--t1)]">程序</h2>
        {loaded && apps.length > 0 && (
          <span className="nm-tag text-[10px] tabular-nums">
            {apps.length} 个
          </span>
        )}
        <span className="hidden text-xs text-[var(--t5)] sm:inline">
          运行不连大模型，零成本
        </span>
        <div className="flex-1" />
        {/* 已归档视图自己的空态没有其他出口——恢复最后一条后必须还能切回程序列表 */}
        {(archived.length > 0 || showArchived) && (
          <button
            type="button"
            className={`nm-btn flex h-8 shrink-0 items-center gap-1.5 whitespace-nowrap px-2.5 text-xs ${
              showArchived ? "text-[var(--t1)]" : "text-[var(--t4)]"
            }`}
            aria-pressed={showArchived}
            onClick={() => setShowArchived((v) => !v)}
            title="已归档的程序（可恢复）"
          >
            <Archive size={13} aria-hidden />
            已归档 {archived.length}
          </button>
        )}
        <button
          type="button"
          className="nm-btn flex h-8 shrink-0 items-center gap-1.5 whitespace-nowrap px-2.5 text-xs"
          onClick={() => setImportOpen(true)}
          title="把同事发来的程序包（zip）装进来"
        >
          <Upload size={13} aria-hidden /> 导入程序
        </button>
        <button
          type="button"
          className="nm-btn-brand flex h-8 shrink-0 items-center gap-1.5 whitespace-nowrap px-3 text-sm"
          onClick={() => setCreateOpen(true)}
        >
          <Plus size={14} aria-hidden /> 上架程序
        </button>
      </div>

      {noticeBanner}

      {showArchived ? (
        archived.length === 0 ? (
          <EmptyState
            icon={<Archive size={18} aria-hidden />}
            title="没有已归档的程序"
            description="在程序页点卡上的归档按钮，程序会移到这里（脚本与数据都保留，可在这里彻底删除）"
          />
        ) : (
          <div className="grid grid-cols-[repeat(auto-fill,minmax(250px,1fr))] gap-3">
            {archived.map((a) => (
              <AppCard
                key={a.id}
                app={a}
                lastRun={undefined}
                archived
                onRestore={() => void handleUnarchive(a)}
                onDelete={() => void handleDelete(a)}
              />
            ))}
          </div>
        )
      ) : loaded && apps.length === 0 && !createOpen ? (
        <EmptyState
          icon={<Boxes size={18} aria-hidden />}
          title="还没有程序"
          description="把 app.py 放进 data/apps/<id>/ 目录，点「上架程序」登记即可"
          action={{ label: "上架程序", onClick: () => setCreateOpen(true) }}
        />
      ) : (
        <div className="grid grid-cols-[repeat(auto-fill,minmax(250px,1fr))] gap-3">
          {apps.map((a) => (
            <AppCard
              key={a.id}
              app={a}
              lastRun={lastRuns[a.id]}
              onOpen={() => {
                setNotice(null);
                setActiveId(a.id);
              }}
              onPublish={() => void handlePublish(a)}
              onArchive={() => void handleArchive(a)}
              onExport={() => setExportTarget(a)}
            />
          ))}
        </div>
      )}

      {createOpen && (
        <CreateAppDialog
          onClose={() => setCreateOpen(false)}
          onCreated={() => {
            setCreateOpen(false);
            reload();
          }}
        />
      )}

      {exportTarget && (
        <ExportAppDialog
          app={exportTarget}
          onClose={() => setExportTarget(null)}
          onExported={(fileName) => {
            setExportTarget(null);
            setNotice(`已导出「${fileName}」，可以直接发给同事`);
          }}
        />
      )}

      {importOpen && (
        <ImportAppDialog
          onClose={() => setImportOpen(false)}
          onImported={(app) => {
            setImportOpen(false);
            setNotice(
              `「${app.name}」已导入为草稿：放好输入后打开工作台试跑，满意再上架`,
            );
            reload();
          }}
        />
      )}
    </div>
  );
}
