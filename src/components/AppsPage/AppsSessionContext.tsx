import {
  createContext,
  useCallback,
  useContext,
  useMemo,
  useRef,
  useState,
} from "react";
import {
  APPS_SESSION_EVENT,
  AppRunResult,
  SessionEvent,
  SessionUiState,
  cancelSessionRun,
  sendSessionAction,
} from "../../lib/apps";
import { handleCommandError } from "../../lib/errorHandler";
import { useTauriListen } from "../../lib/useTauriListen";

/** 画中画小窗里的会话目标：进入画中画时记下展示信息 */
export interface PipTarget {
  appId: string;
  name: string;
  icon: string;
}

interface AppsSessionContextValue {
  /** 各程序当前会话界面（事件全量替换，closed 置终态） */
  sessionUis: Record<string, SessionUiState | undefined>;
  /** 已开始运行但尚未收到首个 ui / 终态的程序 id */
  starting: Record<string, boolean | undefined>;
  /** 各程序本次窗口生命周期内最近一次运行结果（跨页/重组存活） */
  results: Record<string, AppRunResult | undefined>;
  setRunResult: (appId: string, result: AppRunResult) => void;
  /** 当前画中画会话（null = 未打开） */
  pip: PipTarget | null;
  beginSession: (appId: string) => void;
  finishSession: (appId: string, runId: number, fallbackStatus: string) => void;
  failSession: (appId: string, fallbackStatus: string) => void;
  clearCancelRequested: (appId: string) => void;
  consumeCancelRequested: (appId: string) => boolean;
  /** 取消在途会话（先记下「用户主动停止」意图，再通知后端） */
  cancelSession: (appId: string, runId?: number) => void;
  sendAction: (
    runId: number,
    action: string,
    payload: Record<string, unknown>,
  ) => Promise<void>;
  openPip: (target: PipTarget) => void;
  /** 关闭画中画窗口（不取消会话；取消由调用方决定） */
  closePip: () => void;
  isPipped: (appId: string) => boolean;
}

const AppsSessionContext = createContext<AppsSessionContextValue | null>(null);

/** 会话状态宿主：挂在 App 壳上，跨页面存活。
 *  - 常驻订阅 `apps-session` 事件（程序页卸载后画中画仍能收到界面更新）
 *  - 维护画中画目标与「返回工作台」跳转请求
 *  - 记录用户主动停止意图，供在途 `apps_run` 的错误分支判定是否弹窗 */
export function AppsSessionProvider({ children }: { children: React.ReactNode }) {
  const [sessionUis, setSessionUis] = useState<
    Record<string, SessionUiState | undefined>
  >({});
  const [starting, setStarting] = useState<Record<string, boolean | undefined>>(
    {},
  );
  const [results, setResults] = useState<
    Record<string, AppRunResult | undefined>
  >({});
  const [pip, setPipState] = useState<PipTarget | null>(null);
  const pipRef = useRef<PipTarget | null>(null);
  const cancelRequestedRef = useRef<Set<string>>(new Set());

  const setPip = useCallback((next: PipTarget | null) => {
    pipRef.current = next;
    setPipState(next);
  }, []);

  const stopStarting = useCallback((appId: string) => {
    setStarting((prev) => (prev[appId] ? { ...prev, [appId]: false } : prev));
  }, []);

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
      stopStarting(p.appId);
    } else if (p.kind === "closed") {
      setSessionUis((prev) => {
        const cur = prev[p.appId];
        if (!cur || cur.runId !== p.runId || cur.ended) return prev;
        return {
          ...prev,
          [p.appId]: { ...cur, ended: true, status: p.status ?? null },
        };
      });
      stopStarting(p.appId);
    }
  });

  const beginSession = useCallback((appId: string) => {
    setSessionUis((prev) => (prev[appId] ? { ...prev, [appId]: undefined } : prev));
    setStarting((prev) => ({ ...prev, [appId]: true }));
  }, []);

  const finishSession = useCallback(
    (appId: string, runId: number, fallbackStatus: string) => {
      setSessionUis((prev) => {
        const cur = prev[appId];
        if (!cur || cur.runId !== runId || cur.ended) return prev;
        return {
          ...prev,
          [appId]: {
            ...cur,
            ended: true,
            status: cur.status ?? fallbackStatus,
          },
        };
      });
      stopStarting(appId);
    },
    [stopStarting],
  );

  const failSession = useCallback(
    (appId: string, fallbackStatus: string) => {
      setSessionUis((prev) => {
        const cur = prev[appId];
        if (!cur || cur.ended) return prev;
        return {
          ...prev,
          [appId]: {
            ...cur,
            ended: true,
            status: cur.status ?? fallbackStatus,
          },
        };
      });
      stopStarting(appId);
    },
    [stopStarting],
  );

  const setRunResult = useCallback((appId: string, result: AppRunResult) => {
    setResults((prev) => ({ ...prev, [appId]: result }));
  }, []);

  const clearCancelRequested = useCallback((appId: string) => {
    cancelRequestedRef.current.delete(appId);
  }, []);

  const consumeCancelRequested = useCallback((appId: string) => {
    return cancelRequestedRef.current.delete(appId);
  }, []);

  const cancelSession = useCallback((appId: string, runId?: number) => {
    cancelRequestedRef.current.add(appId);
    cancelSessionRun(appId, runId).catch(() => {
      // 会话可能已自然结束：取消失败不打断界面收尾
    });
  }, []);

  const sendAction = useCallback(
    async (runId: number, action: string, payload: Record<string, unknown>) => {
      try {
        await sendSessionAction(runId, action, payload);
      } catch (e) {
        handleCommandError(e, "发送会话动作", { silent: true });
        throw e;
      }
    },
    [],
  );

  const openPip = useCallback(
    (target: PipTarget) => {
      const prev = pipRef.current;
      if (prev && prev.appId !== target.appId) {
        // 单窗：换一个程序进画中画时停掉上一个会话，不留无声运行的后台进程
        cancelSession(prev.appId);
      }
      setPip(target);
    },
    [cancelSession, setPip],
  );

  const closePip = useCallback(() => setPip(null), [setPip]);

  const isPipped = useCallback(
    (appId: string) => pipRef.current?.appId === appId,
    [],
  );

  const value = useMemo<AppsSessionContextValue>(
    () => ({
      sessionUis,
      starting,
      results,
      setRunResult,
      pip,
      beginSession,
      finishSession,
      failSession,
      clearCancelRequested,
      consumeCancelRequested,
      cancelSession,
      sendAction,
      openPip,
      closePip,
      isPipped,
    }),
    [
      sessionUis,
      starting,
      results,
      setRunResult,
      pip,
      beginSession,
      finishSession,
      failSession,
      clearCancelRequested,
      consumeCancelRequested,
      cancelSession,
      sendAction,
      openPip,
      closePip,
      isPipped,
    ],
  );

  return (
    <AppsSessionContext.Provider value={value}>
      {children}
    </AppsSessionContext.Provider>
  );
}

export function useAppsSession(): AppsSessionContextValue {
  const ctx = useContext(AppsSessionContext);
  if (!ctx) {
    throw new Error("useAppsSession 必须在 AppsSessionProvider 内使用");
  }
  return ctx;
}
