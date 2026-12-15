import {
  Archive,
  ArchiveRestore,
  ArrowRight,
  ArrowUp,
  Download,
  FolderOpen,
  Trash2,
} from "lucide-react";
import {
  App,
  AppRun,
  fmtTimeoutSecs,
  openAppOutput,
  parseInputSchema,
} from "../../lib/apps";
import { DraftBadge, LastRunLine, tileColor } from "./appShared";
import { handleCommandError } from "../../lib/errorHandler";

/** 程序库卡片：主操作只有「打开」（草稿卡另有「上架」），其余收进图标按钮 */
export function AppCard({
  app,
  lastRun,
  archived,
  onOpen,
  onPublish,
  onArchive,
  onExport,
  onRestore,
  onDelete,
}: {
  app: App;
  lastRun: AppRun | null | undefined;
  /** 已归档视图：不显示运行/打开，只给恢复 + 彻底删除 */
  archived?: boolean;
  onOpen?: () => void;
  /** 草稿上架（仅草稿卡显示；确认后草稿 → 已启用） */
  onPublish?: () => void;
  /** 程序页的归档键 = 移入已归档（可逆） */
  onArchive?: () => void;
  /** 导出成 zip 包（发给同事） */
  onExport?: () => void;
  onRestore?: () => void;
  /** 归档视图的删除键 = 彻底删除（不可逆，只此一处入口） */
  onDelete?: () => void;
}) {
  const inputKind = parseInputSchema(app.inputSchema)?.kind ?? "folder";
  return (
    <div className="nm-card nm-card-hover flex flex-col gap-2.5 p-4">
      <div className="flex items-start gap-3">
        <span
          aria-hidden
          className="app-tile flex h-11 w-11 shrink-0 items-center justify-center rounded-[var(--r-md)] text-xl"
          style={{ "--c": tileColor(app.id) } as React.CSSProperties}
        >
          {app.icon || "📦"}
        </span>
        <div className="min-w-0 flex-1 pt-0.5">
          <p className="truncate text-sm font-medium text-[var(--t1)]">
            {app.name}
          </p>
          <p className="mt-1 line-clamp-2 text-xs leading-relaxed text-[var(--t4)]">
            {app.description || "（无说明）"}
          </p>
        </div>
      </div>

      <div className="flex items-center gap-1.5 text-[10px] text-[var(--t5)]">
        <LastRunLine run={lastRun} />
        <span className="flex-1" />
        {app.status === "draft" && <DraftBadge />}
        {app.timeoutSecs != null && (
          <span className="nm-tag text-[10px] tabular-nums">
            最长 {fmtTimeoutSecs(app.timeoutSecs)}
          </span>
        )}
        <span className="nm-tag text-[10px]">
          {inputKind === "form" ? "表单" : "文件夹"}
        </span>
      </div>

      <div className="mt-auto flex items-center gap-1">
        {archived ? (
          <button
            type="button"
            className="nm-btn flex h-7 items-center gap-1.5 rounded-[var(--r-sm)] px-3 text-xs font-medium text-[var(--t1)]"
            onClick={onRestore}
            title="恢复回程序页（草稿态，可试跑）"
          >
            <ArchiveRestore size={12} aria-hidden />
            恢复
          </button>
        ) : (
          <button
            type="button"
            className="nm-btn-brand flex h-7 items-center gap-1.5 rounded-[var(--r-sm)] px-3 text-xs font-medium"
            onClick={onOpen}
            title="打开工作台：填输入、看结果、翻运行历史与版本"
          >
            <ArrowRight size={12} aria-hidden />
            打开
          </button>
        )}
        {!archived && app.status === "draft" && onPublish && (
          <button
            type="button"
            className="nm-btn flex h-7 items-center gap-1.5 rounded-[var(--r-sm)] px-3 text-xs font-medium text-[var(--t1)]"
            onClick={onPublish}
            title="试跑满意后上架为已启用（上架后草稿徽章消失，仍可继续修改）"
          >
            <ArrowUp size={12} aria-hidden />
            上架
          </button>
        )}
        <div className="flex-1" />
        {!archived && onExport && (
          <button
            type="button"
            className="nm-icon-btn h-7 w-7"
            title="导出成 zip 包（发给同事）"
            aria-label={`导出程序：${app.name}`}
            onClick={onExport}
          >
            <Download size={13} aria-hidden />
          </button>
        )}
        {!archived && (
          <button
            type="button"
            className="nm-icon-btn h-7 w-7 text-[var(--t5)] hover:text-[var(--t2)]"
            title="归档程序（移入已归档，可恢复）"
            aria-label={`归档程序：${app.name}`}
            onClick={onArchive}
          >
            <Archive size={13} aria-hidden />
          </button>
        )}
        {archived && (
          <button
            type="button"
            className="nm-icon-btn h-7 w-7 text-[var(--t5)] hover:text-[var(--danger)]"
            title="彻底删除程序（不可恢复）"
            aria-label={`彻底删除程序：${app.name}`}
            onClick={onDelete}
          >
            <Trash2 size={13} aria-hidden />
          </button>
        )}
        <button
          type="button"
          className="nm-icon-btn h-7 w-7"
          title="在系统文件管理器中打开 output/"
          aria-label="打开产物目录"
          onClick={() => {
            openAppOutput(app.id).catch((e) =>
              handleCommandError(e, "打开产物目录"),
            );
          }}
        >
          <FolderOpen size={13} aria-hidden />
        </button>
      </div>
    </div>
  );
}
