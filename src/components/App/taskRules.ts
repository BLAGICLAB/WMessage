import { isDueToday } from "../../format";
import type { Task } from "../../types";

// 今日规则：截止日期为当天的任务自动进「今日」列（「完成」列不受影响）
export function applyTodayRule(tasks: Task[]): Task[] {
  return tasks.map((t) =>
    isDueToday(t.due) && t.column === "todo" && !t.deletedAt
      ? { ...t, column: "doing" }
      : t,
  );
}
