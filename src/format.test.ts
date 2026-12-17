// format.ts 是事故高发纯逻辑（注释里两次 NaN 历史事故）。
// 行为断言：datetime-local 校验、schedule 四分支解析、月末顺延。
import { describe, it, expect } from "vitest";
import {
  isValidDateTimeLocal,
  scheduleToDatetime,
  formatSchedule,
  formatDue,
  basename,
  relativeTime,
  untilTime,
  formatMsShort,
  formatBytes,
  formatDisplayValue,
} from "./format";

describe("isValidDateTimeLocal", () => {
  it("合法值通过", () => {
    expect(isValidDateTimeLocal("2026-09-02T09:30")).toBe(true);
  });

  it("2026-02-31 这类不存在的日期必须拒绝（防 Date 静默进位，历史 NaN 事故）", () => {
    expect(isValidDateTimeLocal("2026-02-31T09:00")).toBe(false);
  });

  it("时分越界拒绝", () => {
    expect(isValidDateTimeLocal("2026-09-02T25:00")).toBe(false);
    expect(isValidDateTimeLocal("2026-09-02T09:99")).toBe(false);
  });

  it("不完整/畸形输入拒绝", () => {
    expect(isValidDateTimeLocal("2026-09-02")).toBe(false);
    expect(isValidDateTimeLocal("2026-9-2T9:0")).toBe(false);
    expect(isValidDateTimeLocal("")).toBe(false);
    expect(isValidDateTimeLocal("not-a-date")).toBe(false);
  });
});

describe("scheduleToDatetime", () => {
  const FALLBACK_RE = /^\d{4}-\d{2}-\d{2}T09:00$/;

  it("空值/未知前缀回退「今天 09:00」", () => {
    expect(scheduleToDatetime(undefined)).toMatch(FALLBACK_RE);
    expect(scheduleToDatetime(null)).toMatch(FALLBACK_RE);
    expect(scheduleToDatetime("garbage")).toMatch(FALLBACK_RE);
  });

  it("at: 一次性规则原样透出（合法时）", () => {
    expect(scheduleToDatetime("at:2026-12-25T18:30")).toBe("2026-12-25T18:30");
  });

  it("at: 坏值回退 fallback，不扩散 NaN", () => {
    expect(scheduleToDatetime("at:not-a-date")).toMatch(FALLBACK_RE);
  });

  it("daily: 解析出今天的 HH:MM", () => {
    expect(scheduleToDatetime("daily:07:05")).toMatch(/T07:05$/);
  });

  it("weekly: 三段解构——分钟不丢（历史 bug：两段拆分分钟 NaN）", () => {
    const out = scheduleToDatetime("weekly:3:14:45");
    expect(out).toMatch(/T14:45$/);
    expect(out).not.toContain("NaN");
  });

  it("weekly: 非法星期回退 fallback", () => {
    expect(scheduleToDatetime("weekly:0:10:00")).toMatch(FALLBACK_RE);
    expect(scheduleToDatetime("weekly:8:10:00")).toMatch(FALLBACK_RE);
  });

  it("monthly: 月末顺延——如 31 日落在无 31 号的月份，逐月顺延不死循环", () => {
    const out = scheduleToDatetime("monthly:31:08:00");
    expect(out).toMatch(/^\d{4}-\d{2}-31T08:00$/);
    expect(out).not.toContain("NaN");
  });

  it("monthly: 非法日回退 fallback", () => {
    expect(scheduleToDatetime("monthly:0:08:00")).toMatch(FALLBACK_RE);
    expect(scheduleToDatetime("monthly:32:08:00")).toMatch(FALLBACK_RE);
  });
});

describe("formatSchedule", () => {
  it("daily/weekly/monthly/at 四分支文案", () => {
    expect(formatSchedule("daily:07:05")).toBe("每天 07:05");
    expect(formatSchedule("weekly:5:18:30")).toBe("每周五 18:30");
    expect(formatSchedule("monthly:15:09:00")).toBe("每月15日 09:00");
    expect(formatSchedule("at:2026-12-25T18:30")).toBe("12-25 18:30 一次");
  });

  it("monthly 坏数据原样显示，不展开 NaN", () => {
    expect(formatSchedule("monthly:0:09:00")).toBe("monthly:0:09:00");
  });
});

describe("formatDue / basename", () => {
  it("due 两种格式（含年份，2026-09-08 老板）", () => {
    expect(formatDue("2026-09-02")).toBe("截止 2026-09-02");
    expect(formatDue("2026-09-02T18:30")).toBe("截止 2026-09-02 18:30");
  });

  it("basename 处理 unix/windows 分隔符", () => {
    expect(basename("/Users/x/report.docx")).toBe("report.docx");
    expect(basename("C:\\Users\\x\\report.docx")).toBe("report.docx");
  });
});

describe("relativeTime（U5 会话栈）", () => {
  const now = Date.parse("2026-10-01T12:00:00");
  const ago = (ms: number) => now - ms;

  it("五档：刚刚 / 分钟 / 小时 / 天 / 落日期", () => {
    expect(relativeTime(ago(30_000), now)).toBe("刚刚");
    expect(relativeTime(ago(5 * 60_000), now)).toBe("5 分钟前");
    expect(relativeTime(ago(3 * 3_600_000), now)).toBe("3 小时前");
    expect(relativeTime(ago(2 * 86_400_000), now)).toBe("2 天前");
    expect(relativeTime(ago(8 * 86_400_000), now)).toBe("2026-09-23");
  });

  it("边界：59 秒=刚刚、60 分钟=1 小时前、未来/非法=刚刚", () => {
    expect(relativeTime(ago(59_000), now)).toBe("刚刚");
    expect(relativeTime(ago(60 * 60_000), now)).toBe("1 小时前");
    expect(relativeTime(now + 5_000, now)).toBe("刚刚");
    expect(relativeTime(NaN, now)).toBe("刚刚");
  });
});

describe("untilTime（定时任务模块「下次执行」倒计时）", () => {
  const now = Date.parse("2026-10-01T12:00:00");
  const later = (ms: number) => now + ms;

  it("五档：刚刚 / 分钟后 / 小时后 / 天后 / 超 7 天落日期", () => {
    expect(untilTime(later(30_000), now)).toBe("刚刚");
    expect(untilTime(later(5 * 60_000), now)).toBe("5 分钟后");
    expect(untilTime(later(3 * 3_600_000), now)).toBe("3 小时后");
    expect(untilTime(later(2 * 86_400_000), now)).toBe("2 天后");
    expect(untilTime(later(8 * 86_400_000), now)).toBe("2026-10-09");
  });

  it("已过期/非法时间戳回「刚刚」", () => {
    expect(untilTime(now - 5_000, now)).toBe("刚刚");
    expect(untilTime(NaN, now)).toBe("刚刚");
  });
});

describe("formatMsShort（执行耗时短文案）", () => {
  it("不足 1 秒给毫秒，否则一位小数秒", () => {
    expect(formatMsShort(0)).toBe("0ms");
    expect(formatMsShort(999)).toBe("999ms");
    expect(formatMsShort(1000)).toBe("1.0s");
    expect(formatMsShort(255_000)).toBe("255.0s");
  });
});

describe("formatBytes（字节大小文案）", () => {
  it("B / KB / MB 三档，非 B 保留一位小数", () => {
    expect(formatBytes(0)).toBe("0 B");
    expect(formatBytes(1023)).toBe("1023 B");
    expect(formatBytes(1024)).toBe("1.0 KB");
    expect(formatBytes(1536)).toBe("1.5 KB");
    expect(formatBytes(1024 * 1024)).toBe("1.0 MB");
    expect(formatBytes(5 * 1024 * 1024)).toBe("5.0 MB");
  });
});

describe("formatDisplayValue（结构化结果字段展示）", () => {
  it("空值破折号，基础类型直出，对象走 JSON", () => {
    expect(formatDisplayValue(null)).toBe("—");
    expect(formatDisplayValue(undefined)).toBe("—");
    expect(formatDisplayValue("abc")).toBe("abc");
    expect(formatDisplayValue(12)).toBe("12");
    expect(formatDisplayValue(false)).toBe("false");
    expect(formatDisplayValue({ a: 1 })).toBe('{"a":1}');
    expect(formatDisplayValue([1, 2])).toBe("[1,2]");
  });

  it("maxLen 给定时超长截断加省略号，未超长原样", () => {
    expect(formatDisplayValue("abcdef", 4)).toBe("abcd…");
    expect(formatDisplayValue("abcd", 4)).toBe("abcd");
    expect(formatDisplayValue({ a: 1 }, 200)).toBe('{"a":1}');
  });
});
