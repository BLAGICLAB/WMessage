import { AppRun } from "../../lib/apps";
import { relativeTime } from "../../format";
// 程序图标砖与时间网格计划块共用一套 --plan-* 色板 + 稳定哈希：
// 同一 id 永远同色，重启/重排不变色
import { planColorVar } from "../TaskTimeline/week";

/** planColorVar 收 tag 数组取首项哈希；程序砖以 id 为种子 */
export const tileColor = (id: string) => planColorVar([id]);

/** 草稿徽章：可试跑，满意后在卡片或工作台点「上架」 */
export function DraftBadge() {
  return (
    <span
      className="nm-tag text-[10px]"
      title="草稿程序：可试运行，满意后点「上架」"
      style={{
        color: "var(--plan-amber)",
        borderColor: "color-mix(in srgb, var(--plan-amber) 40%, transparent)",
        background: "color-mix(in srgb, var(--plan-amber) 10%, transparent)",
      }}
    >
      草稿
    </span>
  );
}

/** 会话终态 → 中文文案（工作台会话卡与画中画小窗共用） */
export function sessionStatusText(status: string | null): string {
  switch (status) {
    case "ok":
      return "完成";
    case "failed":
      return "失败";
    case "timeout":
      return "超时";
    case "stopped":
      return "已停止";
    case "error":
      return "运行失败";
    default:
      return status ?? "";
  }
}

/** 最近一次运行状态线（卡片列表用） */
export function LastRunLine({ run }: { run: AppRun | null | undefined }) {
  if (run === undefined) return null;
  const dot = (cls: string) => (
    <span aria-hidden className={`h-1.5 w-1.5 shrink-0 rounded-full ${cls}`} />
  );
  if (run === null) {
    return (
      <span className="inline-flex items-center gap-1.5">
        {dot("bg-[var(--t6)]")}
        尚未运行
      </span>
    );
  }
  const ok = run.status === "ok";
  return (
    <span className="inline-flex items-center gap-1.5">
      {dot(ok ? "bg-[var(--success)]" : "bg-[var(--danger)]")}
      {ok ? "上次成功" : "上次失败"} · {relativeTime(run.startedAt)}
    </span>
  );
}
