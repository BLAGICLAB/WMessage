// 程序包的两个弹窗：导出（打 zip）与导入（预览 → 确认 → 装成草稿）。
//
// 设计稿：docs/APPS-PACKAGE-SHARE-DESIGN-2026-12-09.md
// 两条硬口径：
// - `data/` 默认不进包，勾选框自己把「可能含敏感数据」写出来；
// - 导入前必须看见脚本全文，确认文案写明「会在你的电脑上执行 Python 脚本」。

import { useState } from "react";
import { open, save } from "@tauri-apps/plugin-dialog";
import { Download, Upload, X } from "lucide-react";
import { Modal } from "../../ui/Modal";
import {
  App,
  PackagePreview,
  exportAppPackage,
  importAppPackage,
  inspectAppPackage,
  listAppVersions,
} from "../../lib/apps";
import { formatCommandError } from "../../lib/errorHandler";

function fmtBytes(n: number): string {
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(1)} KB`;
  return `${(n / 1024 / 1024).toFixed(1)} MB`;
}

function DialogShell({
  title,
  onClose,
  children,
  wide,
}: {
  title: string;
  onClose: () => void;
  children: React.ReactNode;
  wide?: boolean;
}) {
  return (
    <Modal
      closeOnEsc
      onClose={onClose}
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/40 p-6"
    >
      <div
        className={`nm-card flex max-h-[85vh] w-full flex-col gap-3 p-5 ${
          wide ? "max-w-2xl" : "max-w-md"
        }`}
        role="dialog"
        aria-modal="true"
        aria-label={title}
      >
        <div className="flex items-center">
          <p className="text-sm font-semibold text-[var(--t1)]">{title}</p>
          <span className="flex-1" />
          <button
            type="button"
            className="nm-icon-btn h-6 w-6"
            aria-label="关闭"
            onClick={onClose}
          >
            <X size={14} aria-hidden />
          </button>
        </div>
        {children}
      </div>
    </Modal>
  );
}

// ── 导出 ──────────────────────────────────────────────────────────────────

export function ExportAppDialog({
  app,
  onClose,
  onExported,
}: {
  app: App;
  onClose: () => void;
  onExported: (fileName: string) => void;
}) {
  const [includeData, setIncludeData] = useState(false);
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);

  const submit = async () => {
    setErr(null);
    setBusy(true);
    try {
      // 默认文件名带版本号：同事那边一眼看得出是第几版
      const versions = await listAppVersions(app.id, 1).catch(() => []);
      const version = versions[0]?.version ?? 1;
      const target = await save({
        defaultPath: `${app.id}-v${version}.zip`,
        filters: [{ name: "程序包", extensions: ["zip"] }],
      });
      if (typeof target !== "string") {
        setBusy(false);
        return; // 用户取消：什么都不做
      }
      const report = await exportAppPackage(app.id, includeData, target);
      onExported(report.fileName);
    } catch (e) {
      setErr(formatCommandError(e));
      setBusy(false);
    }
  };

  return (
    <DialogShell title={`导出「${app.name}」`} onClose={onClose}>
      <p className="-mt-1.5 text-[11px] leading-relaxed text-[var(--t5)]">
        打成一个 zip，可以直接用微信发给同事，对方在程序页「导入程序」里装。
        脚本、说明书与输入声明一定进包；<code>input/</code>（你的输入）与{" "}
        <code>output/</code>（产物）永远不进包。
      </p>
      <label className="flex items-start gap-2 text-xs text-[var(--t3)]">
        <input
          type="checkbox"
          className="mt-0.5"
          checked={includeData}
          onChange={(e) => setIncludeData(e.target.checked)}
        />
        <span>
          连同 <code>data/</code> 一起导出
          <span className="mt-0.5 block text-[11px] text-[var(--t5)]">
            data/ 是常驻数据，可能含敏感内容（如人员对照表）。发给别人的包默认不带。
          </span>
        </span>
      </label>
      {err && <p className="text-xs text-[var(--danger)]">{err}</p>}
      <div className="flex items-center justify-end gap-2">
        <button
          type="button"
          className="nm-btn px-3 py-1.5 text-xs text-[var(--t3)]"
          onClick={onClose}
          disabled={busy}
        >
          取消
        </button>
        <button
          type="button"
          className="nm-btn-brand flex items-center gap-1.5 px-3 py-1.5 text-xs"
          onClick={() => void submit()}
          disabled={busy}
        >
          <Download size={13} aria-hidden />
          {busy ? "导出中…" : "选择位置并导出"}
        </button>
      </div>
    </DialogShell>
  );
}

// ── 导入 ──────────────────────────────────────────────────────────────────

export function ImportAppDialog({
  onClose,
  onImported,
}: {
  onClose: () => void;
  onImported: (app: App) => void;
}) {
  const [preview, setPreview] = useState<PackagePreview | null>(null);
  const [path, setPath] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);

  const pick = async () => {
    setErr(null);
    const selected = await open({
      multiple: false,
      directory: false,
      filters: [{ name: "程序包", extensions: ["zip"] }],
    });
    if (typeof selected !== "string") return;
    setBusy(true);
    try {
      const p = await inspectAppPackage(selected);
      setPath(selected);
      setPreview(p);
    } catch (e) {
      setErr(formatCommandError(e));
    } finally {
      setBusy(false);
    }
  };

  const confirmImport = async (idOverride: string | null) => {
    if (!path) return;
    setErr(null);
    setBusy(true);
    try {
      const app = await importAppPackage(path, idOverride);
      onImported(app);
    } catch (e) {
      setErr(formatCommandError(e));
      setBusy(false);
    }
  };

  if (!preview) {
    return (
      <DialogShell title="导入程序" onClose={onClose}>
        <p className="-mt-1.5 text-[11px] leading-relaxed text-[var(--t5)]">
          选同事发来的 zip 包。导入前会先给你看脚本全文与依赖，装进去是**草稿**，
          不会自动运行、也不会自动上架。
        </p>
        {err && <p className="text-xs text-[var(--danger)]">{err}</p>}
        <div className="flex items-center justify-end gap-2">
          <button
            type="button"
            className="nm-btn px-3 py-1.5 text-xs text-[var(--t3)]"
            onClick={onClose}
            disabled={busy}
          >
            取消
          </button>
          <button
            type="button"
            className="nm-btn-brand flex items-center gap-1.5 px-3 py-1.5 text-xs"
            onClick={() => void pick()}
            disabled={busy}
          >
            <Upload size={13} aria-hidden />
            {busy ? "读取中…" : "选择程序包"}
          </button>
        </div>
      </DialogShell>
    );
  }

  const a = preview.manifest.app;
  return (
    <DialogShell title="导入程序 · 预览" onClose={onClose} wide>
      <div className="min-h-0 flex-1 overflow-y-auto pr-1">
        <div className="flex items-start gap-3">
          <span className="app-tile flex h-10 w-10 shrink-0 items-center justify-center rounded-[var(--r-md)] text-lg">
            {a.icon || "📦"}
          </span>
          <div className="min-w-0 flex-1">
            <p className="text-sm font-medium text-[var(--t1)]">
              {a.name}
              <span className="ml-2 font-mono text-[11px] text-[var(--t5)]">
                {a.id} · v{a.version}
              </span>
            </p>
            <p className="mt-0.5 text-xs text-[var(--t4)]">
              {a.description || "（无说明）"}
            </p>
            <p className="mt-1 text-[11px] text-[var(--t5)]">
              导出自 {preview.manifest.exportedBy.platform} · wmessage{" "}
              {preview.manifest.exportedBy.appVersion} · 包大小{" "}
              {fmtBytes(preview.totalBytes)}
              {a.timeoutSecs != null && ` · 单次最长 ${a.timeoutSecs} 秒`}
            </p>
          </div>
        </div>

        {preview.platformMismatch && (
          <p className="mt-2 rounded-[var(--r-sm)] bg-amber-500/10 px-2 py-1.5 text-[11px] text-[var(--t3)]">
            这个包是在 {preview.manifest.exportedBy.platform} 上导出的，与本机不同。
            脚本里的路径或编码可能不通用，建议先试跑一次。
          </p>
        )}

        <div className="mt-3">
          <p className="text-[11px] font-medium text-[var(--t3)]">
            脚本全文（app.py）——导入后会在你的电脑上执行
          </p>
          <pre className="nm-inset mt-1 max-h-56 overflow-auto p-2 font-mono text-[11px] leading-relaxed text-[var(--t2)]">
            {preview.script}
          </pre>
        </div>

        {a.manual && (
          <div className="mt-3">
            <p className="text-[11px] font-medium text-[var(--t3)]">说明书</p>
            <p className="mt-1 whitespace-pre-wrap text-[11px] leading-relaxed text-[var(--t4)]">
              {a.manual}
            </p>
          </div>
        )}

        <div className="mt-3">
          <p className="text-[11px] font-medium text-[var(--t3)]">
            data/ 文件（{preview.dataFiles.length} 个）
          </p>
          {preview.dataFiles.length === 0 ? (
            <p className="mt-1 text-[11px] text-[var(--t5)]">
              包里没有带 data/，脚本若依赖常驻数据会按契约报错。
            </p>
          ) : (
            <ul className="mt-1 space-y-0.5">
              {preview.dataFiles.map((f) => (
                <li
                  key={f.path}
                  className="flex items-center gap-2 font-mono text-[11px] text-[var(--t4)]"
                >
                  <span className="min-w-0 flex-1 truncate">{f.path}</span>
                  <span className="shrink-0 tabular-nums text-[var(--t5)]">
                    {fmtBytes(f.bytes)}
                  </span>
                </li>
              ))}
            </ul>
          )}
        </div>

        <div className="mt-3">
          <p className="text-[11px] font-medium text-[var(--t3)]">依赖</p>
          {!preview.deps.scanned ? (
            <p className="mt-1 text-[11px] text-[var(--t5)]">
              没能扫描依赖（本机没有 Python，或 Python 沙箱开关未开）。装完试跑才知道缺什么。
            </p>
          ) : (
            <>
              <p className="mt-1 text-[11px] text-[var(--t4)]">
                {preview.deps.python.length === 0
                  ? "只用到 Python 标准库"
                  : `需要：${preview.deps.python.join("、")}`}
              </p>
              {preview.deps.unknownImports.length > 0 && (
                <p className="mt-0.5 text-[11px] text-[var(--t5)]">
                  未识别的 import（可能是程序自带模块或未登记的包）：
                  {preview.deps.unknownImports.join("、")}
                </p>
              )}
              {preview.missingDeps.length > 0 && (
                <p className="mt-1 rounded-[var(--r-sm)] bg-amber-500/10 px-2 py-1.5 text-[11px] text-[var(--t3)]">
                  本机缺：{preview.missingDeps.join("、")}
                  {preview.installHint && (
                    <span className="mt-0.5 block font-mono">
                      {preview.installHint}
                    </span>
                  )}
                  <span className="mt-0.5 block text-[var(--t5)]">
                    我们不会替你装——要不要装由你决定。
                  </span>
                </p>
              )}
            </>
          )}
          {!preview.pythonAvailable && (
            <p className="mt-1 text-[11px] text-[var(--danger)]">
              本机没有检测到 Python：这个程序装进去也跑不起来。
            </p>
          )}
        </div>
      </div>

      {err && <p className="text-xs text-[var(--danger)]">{err}</p>}

      <div className="flex items-center gap-2">
        <button
          type="button"
          className="nm-btn px-3 py-1.5 text-xs text-[var(--t3)]"
          onClick={onClose}
          disabled={busy}
        >
          取消
        </button>
        <span className="flex-1" />
        {preview.idConflict && (
          <p className="text-[11px] text-[var(--t3)]">
            本机已有同名程序「{a.id}」，不改写它。
          </p>
        )}
        {preview.idConflict && preview.suggestedId ? (
          <button
            type="button"
            className="nm-btn-brand px-3 py-1.5 text-xs"
            onClick={() => void confirmImport(preview.suggestedId)}
            disabled={busy}
          >
            {busy ? "导入中…" : `改名导入为「${preview.suggestedId}」`}
          </button>
        ) : (
          <button
            type="button"
            className="nm-btn-brand px-3 py-1.5 text-xs"
            onClick={() => void confirmImport(null)}
            disabled={busy || preview.idConflict}
          >
            {busy ? "导入中…" : "导入为草稿"}
          </button>
        )}
      </div>
    </DialogShell>
  );
}
