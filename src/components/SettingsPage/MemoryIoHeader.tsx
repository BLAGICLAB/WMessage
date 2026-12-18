// 记忆库顶栏：统计行 + 导出/导入/刷新按钮 + IO 结果提示。

import { Download, RefreshCw, Upload } from "lucide-react";
import { IconButton } from "../../ui/IconButton";
import type { MemStats } from "./memoryPanelShared";

interface MemoryIoHeaderProps {
  stats: MemStats | null;
  busy: boolean;
  ioMsg: string;
  onExport: () => void;
  onImport: () => void;
  onRefresh: () => void;
}

export function MemoryIoHeader({
  stats,
  busy,
  ioMsg,
  onExport,
  onImport,
  onRefresh,
}: MemoryIoHeaderProps) {
  return (
    <>
      <div className="flex items-center justify-between gap-4">
        <div className="min-w-0">
          <p className="text-sm font-medium text-[var(--t2)]">记忆库</p>
          {/* 统计行：总数/容量 + 向量覆盖（覆盖低 = 部分条目靠关键词模式检索） */}
          <p className="mt-1 text-xs text-[var(--t5)]">
            {stats
              ? `${stats.total}/${stats.capacity} 条 · 向量覆盖 ${stats.withEmbedding}/${stats.total}`
              : "加载中…"}
          </p>
        </div>
        <div className="flex shrink-0 items-center gap-1">
          {/* 导出/导入：向量随 JSON 带出，导入走语义去重只增不删；
            低风险的导出在左，导入紧随，刷新贴列表侧 */}
          <IconButton
            aria-label="导出记忆"
            title="导出全部记忆到 JSON 文件（含语义向量）"
            className="text-[var(--t5)] hover:text-[var(--t2)]"
            onClick={onExport}
            disabled={busy}
          >
            <Download size={13} aria-hidden />
          </IconButton>
          <IconButton
            aria-label="导入记忆"
            title="从 JSON 文件导入记忆（与现有记忆语义重复的会自动合并）"
            className="text-[var(--t5)] hover:text-[var(--t2)]"
            onClick={onImport}
            disabled={busy}
          >
            <Upload size={13} aria-hidden />
          </IconButton>
          <IconButton
            aria-label="刷新记忆列表"
            title="刷新记忆列表"
            className="text-[var(--t5)] hover:text-[var(--t2)]"
            onClick={onRefresh}
            disabled={busy}
          >
            <RefreshCw size={13} aria-hidden />
          </IconButton>
        </div>
      </div>
      {ioMsg && <p className="text-xs text-[var(--t4)]">{ioMsg}</p>}
    </>
  );
}
