// 列表页的「全部折叠 / 全部展开」开关：单个按钮，标签随当前是否全折叠翻转
import { ChevronsDownUp, ChevronsUpDown } from "lucide-react";

export function FoldAllButton({
  allCollapsed,
  onSet,
}: {
  /** 当前列表里的卡是否全部处于折叠态 */
  allCollapsed: boolean;
  /** 把全部卡置为目标折叠态（调用方自己决定哪些卡需要发补丁） */
  onSet: (collapsed: boolean) => void;
}) {
  return (
    <button
      type="button"
      onClick={() => onSet(!allCollapsed)}
      className="nm-btn shrink-0 px-3 py-2.5 text-xs text-[var(--t3)] flex items-center gap-1.5 whitespace-nowrap"
      title={allCollapsed ? "展开当前列表的全部卡片" : "折叠当前列表的全部卡片"}
    >
      {allCollapsed ? (
        <ChevronsUpDown size={12} aria-hidden />
      ) : (
        <ChevronsDownUp size={12} aria-hidden />
      )}
      {allCollapsed ? "全部展开" : "全部折叠"}
    </button>
  );
}
