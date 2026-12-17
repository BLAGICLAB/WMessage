// ChatPanel 子模块：文件工作面（全文预览 / 改动视图）共用的文件头。
import { FileText } from "lucide-react";
import type { ReactNode } from "react";

/** 文件图标 + 文件名/路径双行 + 可选增删行统计（changes > 1 附加改了几次）+ 右侧动作 */
export function FileHeader({
  name,
  path,
  added,
  deleted,
  changes,
  children,
}: {
  name: string;
  path: string;
  added?: number;
  deleted?: number;
  /** 本会话改动次数（仅改动视图详情有）；> 1 时附加「· 本会话改了 N 次」 */
  changes?: number;
  /** 右侧动作按钮（全文视图=外部打开 / 改动视图=看全文） */
  children?: ReactNode;
}) {
  return (
    <div className="mb-1.5 flex items-start gap-1.5 px-0.5">
      <FileText
        size={12}
        aria-hidden
        className="mt-0.5 shrink-0 text-[var(--t5)]"
      />
      <div className="min-w-0 flex-1">
        <p className="truncate text-[11px] font-medium text-[var(--t2)]" title={path}>
          {name}
        </p>
        <p className="truncate text-[10px] text-[var(--t5)]" title={path}>
          {path}
        </p>
        {added !== undefined && deleted !== undefined && (
          <p className="font-mono text-[10px] text-[var(--t5)]">
            <span className="text-[var(--success)]">+{added}</span>{" "}
            <span className="text-[var(--danger)]">−{deleted}</span>
            {changes !== undefined && changes > 1 && (
              <span className="font-sans">
                {" "}
                · 本会话改了 {changes} 次
              </span>
            )}
          </p>
        )}
      </div>
      {children}
    </div>
  );
}
