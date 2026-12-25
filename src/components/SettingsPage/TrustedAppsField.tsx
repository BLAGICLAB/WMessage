// SettingsPage 子模块：UI 自动化信任应用名单（机器人分区）。
//
// 名单条目可写应用名（窗口列表的 app，系统上报的显示名）或应用标识
// （macOS 为 Bundle ID，如 com.google.Chrome）。系统上报的显示名会随语言
// 与品牌形态变化（Chrome / Google Chrome），手抄容易写成片段导致名单不生效；
// 这里从后端当前窗口枚举候选，未命中的条目给出提示与一键纠正。

import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";

export type TrustedAppCandidate = {
  app: string;
  appId?: string;
};

type Props = {
  value: string[];
  onChange: (next: string[]) => void;
};

/** 与后端 `app_is_trusted_in` 同口径：trim 后按应用名或应用标识精确匹配 */
function matchesCandidate(entry: string, c: TrustedAppCandidate): boolean {
  const key = entry.trim();
  if (!key) return false;
  const appId = c.appId?.trim() ?? "";
  return key === c.app.trim() || (appId.length > 0 && key === appId);
}

/** 去空白、去重（保持顺序） */
function normalizeList(list: string[]): string[] {
  const seen = new Set<string>();
  const out: string[] = [];
  for (const raw of list) {
    const key = raw.trim();
    if (!key || seen.has(key)) continue;
    seen.add(key);
    out.push(key);
  }
  return out;
}

/** 名字片段可能对应的候选（如 Chrome → Google Chrome）；未匹配是前提 */
function suggestionsFor(
  entry: string,
  candidates: TrustedAppCandidate[],
): TrustedAppCandidate[] {
  const needle = entry.trim().toLowerCase();
  if (!needle) return [];
  return candidates.filter((c) => {
    if (matchesCandidate(entry, c)) return false;
    const app = c.app.toLowerCase();
    const appId = (c.appId ?? "").toLowerCase();
    return app.includes(needle) || appId.includes(needle);
  });
}

export function TrustedAppsField({ value, onChange }: Props) {
  const [candidates, setCandidates] = useState<TrustedAppCandidate[] | null>(
    null,
  );
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState("");
  const [reloadKey, setReloadKey] = useState(0);
  const [manual, setManual] = useState("");

  function reload() {
    setLoading(true);
    setLoadError("");
    setReloadKey((k) => k + 1);
  }

  useEffect(() => {
    let cancelled = false;
    invoke<TrustedAppCandidate[]>("ui_trusted_app_candidates")
      .then((rows) => {
        if (cancelled) return;
        setCandidates(Array.isArray(rows) ? rows : []);
      })
      .catch((e: unknown) => {
        if (cancelled) return;
        setCandidates(null);
        setLoadError(e instanceof Error ? e.message : String(e));
      })
      .finally(() => {
        if (!cancelled) setLoading(false);
      });
    return () => {
      cancelled = true;
    };
  }, [reloadKey]);

  const entries = normalizeList(value);

  function addEntry(raw: string) {
    const key = raw.trim();
    if (!key) return;
    if (value.some((e) => e.trim() === key)) return;
    onChange([...value, key]);
  }

  function removeEntry(entry: string) {
    onChange(value.filter((e) => e.trim() !== entry.trim()));
  }

  function replaceEntry(entry: string, next: string) {
    const key = next.trim();
    if (!key) return;
    onChange(
      normalizeList(
        value.map((e) => (e.trim() === entry.trim() ? key : e)),
      ),
    );
  }

  return (
    <div className="mt-3 space-y-2" data-testid="trusted-apps-field">
      <div className="flex items-center justify-between gap-2">
        <p className="text-xs text-[var(--t5)]">
          信任应用（应用名或应用标识；名单内窗口操作免确认）
        </p>
        <button
          type="button"
          className="shrink-0 text-xs text-[var(--t4)] hover:text-[var(--t2)] disabled:opacity-50"
          disabled={loading}
          onClick={reload}
        >
          {loading ? "读取中…" : "刷新候选"}
        </button>
      </div>

      <div className="rounded-lg nm-inset px-2 py-1.5">
        {entries.length === 0 ? (
          <p className="text-xs text-[var(--t6)]">
            尚未信任任何应用：名单外应用的每次点击 / 输入都会弹窗确认。
          </p>
        ) : (
          <ul className="space-y-1.5" data-testid="trusted-app-entries">
            {entries.map((entry) => {
              const matched =
                candidates?.some((c) => matchesCandidate(entry, c)) ?? false;
              const suggestions = candidates
                ? suggestionsFor(entry, candidates)
                : [];
              return (
                <li key={entry} className="text-xs">
                  <div className="flex items-center justify-between gap-2">
                    <code className="font-mono text-[var(--t2)]">{entry}</code>
                    <button
                      type="button"
                      className="shrink-0 text-xs text-[var(--t4)] hover:text-[var(--danger)]"
                      aria-label={`移除 ${entry}`}
                      onClick={() => removeEntry(entry)}
                    >
                      移除
                    </button>
                  </div>
                  {candidates !== null && !matched && (
                    <div
                      className="mt-1 flex flex-wrap items-center gap-1.5 text-[var(--t5)]"
                      data-testid="trusted-app-unmatched"
                    >
                      <span>
                        「{entry}」当前没有匹配到正在运行的窗口应用（应用未运行时可忽略）
                      </span>
                      {suggestions.map((c) => (
                        <button
                          key={`${c.app}:${c.appId ?? ""}`}
                          type="button"
                          className="rounded bg-amber-100 px-1.5 py-0.5 text-xs text-amber-800 hover:bg-amber-200"
                          onClick={() => replaceEntry(entry, c.app)}
                        >
                          改为「{c.app}」
                        </button>
                      ))}
                    </div>
                  )}
                </li>
              );
            })}
          </ul>
        )}
      </div>

      <form
        className="flex gap-1.5"
        onSubmit={(e) => {
          e.preventDefault();
          if (!manual.trim()) return;
          addEntry(manual);
          setManual("");
        }}
      >
        <input
          value={manual}
          onChange={(e) => setManual(e.target.value)}
          aria-label="手动添加信任应用"
          placeholder="手动输入应用名或应用标识（如 com.google.Chrome）"
          className="min-w-0 flex-1 rounded-lg nm-inset px-2 py-1.5 font-mono text-xs text-[var(--t2)] outline-none"
        />
        <button
          type="submit"
          className="nm-btn shrink-0 px-2.5 py-1.5 text-xs text-[var(--t3)]"
          disabled={!manual.trim()}
        >
          添加
        </button>
      </form>

      {loadError ? (
        <p className="text-xs text-[var(--danger)]" role="alert">
          读取当前窗口应用失败：{loadError}
          <button
            type="button"
            className="ml-1.5 underline"
            onClick={reload}
          >
            重试
          </button>
        </p>
      ) : candidates === null ? (
        <p className="text-xs text-[var(--t6)]">正在读取当前窗口应用…</p>
      ) : candidates.length > 0 ? (
        <div
          className="flex flex-wrap items-center gap-1.5"
          data-testid="trusted-app-candidates"
        >
          {candidates.map((c) => {
            const added = entries.some((e) => matchesCandidate(e, c));
            return (
              <button
                key={`${c.app}:${c.appId ?? ""}`}
                type="button"
                className={`rounded px-1.5 py-0.5 text-xs ${
                  added
                    ? "nm-inset cursor-default text-[var(--t5)]"
                    : "nm-outset text-[var(--t3)] hover:text-[var(--t1)]"
                }`}
                disabled={added}
                title={c.appId ? `应用标识：${c.appId}` : undefined}
                onClick={() => addEntry(c.app)}
              >
                {added ? "已信任" : "添加"} {c.app}
              </button>
            );
          })}
        </div>
      ) : (
        <p className="text-xs text-[var(--t6)]">
          当前没有可接管的窗口应用（打开目标应用窗口后点「刷新候选」）。
        </p>
      )}

      <p className="text-xs text-[var(--t6)]">
        候选来自当前窗口列表；应用标识（macOS Bundle ID）不随系统语言变化，推荐使用。
        名单随下方「保存配置」按钮一起落盘；语音会话的不可逆动作 / 无标题控件底线不受名单影响，敏感输入（密码 / 验证码）永远拒绝。
      </p>
    </div>
  );
}
