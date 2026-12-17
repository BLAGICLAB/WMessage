// TodoCard 等任务卡视图共用的展示格式化

const pad = (n: number) => String(n).padStart(2, "0");

export function basename(p: string): string {
  const parts = p.split(/[\\/]/);
  return parts[parts.length - 1] || p;
}

/** 周几单字标签（"一二三四五六日"，下标 = (getDay()+6)%7，周一为 0）：
 *  时间网格角标 / 定时每周文案共用 */
export const DOW1 = "一二三四五六日";

/** 时间戳 → "MM-DD HH:mm"（执行痕迹列表 / 通知列表：不需要跨年精度） */
export function formatMonthDayTime(ms: number): string {
  const d = new Date(ms);
  return `${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

/** 时间戳 → "YYYY-MM-DD HH:mm"（操作历史列表 / 完成时间前缀：跨年可读）。
 *  非法时间戳产 "NaN-…" 串，调用方自行判守（formatCompletedAt 有守卫）。 */
export function formatDateTime(ms: number): string {
  const d = new Date(ms);
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

/** 时间戳 → locale 短式 "MM/DD HH:mm"（记忆条目「更新于」提示） */
export function formatShortDateTime(ms: number): string {
  return new Date(ms).toLocaleString("zh-CN", {
    month: "2-digit",
    day: "2-digit",
    hour: "2-digit",
    minute: "2-digit",
  });
}

/** 执行耗时 → 短文案：<1s 给毫秒（亚秒级任务占比高），否则一位小数秒 */
export function formatMsShort(ms: number): string {
  if (ms < 1000) return `${ms}ms`;
  return `${(ms / 1000).toFixed(1)}s`;
}

/** 字节数 → 可读大小（备份 / 程序包 / 磁盘占用共用）：B / KB / MB 一位小数 */
export function formatBytes(n: number): string {
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(1)} KB`;
  return `${(n / 1024 / 1024).toFixed(1)} MB`;
}

/** 结构化结果字段值 → 展示文案（工作台结果画布与聊天内嵌结果卡共用）：
 *  null/undefined → 破折号，基础类型直出，其余 JSON 序列化（失败回落 String）。
 *  maxLen 给定时超长截断并补省略号。 */
export function formatDisplayValue(v: unknown, maxLen?: number): string {
  let s: string;
  if (v === null || v === undefined) {
    s = "—";
  } else if (typeof v === "string") {
    s = v;
  } else if (typeof v === "number" || typeof v === "boolean") {
    s = String(v);
  } else {
    try {
      s = JSON.stringify(v) ?? String(v);
    } catch {
      s = String(v);
    }
  }
  return maxLen !== undefined && s.length > maxLen
    ? `${s.slice(0, maxLen)}…`
    : s;
}

/** 图片扩展名白名单（与 Rust bot_chat.rs::IMAGE_EXTS 对齐；后端 attach_images
 *  按同一列表判断是否转 base64 image_url）。改动需两侧同步。 */
const IMAGE_EXTS = ["png", "jpg", "jpeg", "webp", "gif", "bmp"] as const;
const IMAGE_EXT_SET = new Set<string>(IMAGE_EXTS);

/** 路径后缀是否图片类型（大小写不敏感）。无后缀或未知后缀按文件处理。
 *  （自 ChatPanel/UserBubbleContent 归位：纯路径谓词与 basename 同属此处） */
export function isImagePath(p: string): boolean {
  const m = p.toLowerCase().match(/\.([a-z0-9]+)$/);
  return m ? IMAGE_EXT_SET.has(m[1]) : false;
}

// due 格式兼容两种："YYYY-MM-DD"（旧数据）与 "YYYY-MM-DDTHH:mm"
// 输出含年份：与完成时间显示对齐（避免跨年任务识别不清）
export function formatDue(due: string): string {
  if (due.includes("T")) {
    const [d, t] = due.slice(0, 16).split("T");
    return `截止 ${d} ${t}`;
  }
  return `截止 ${due}`;
}

// 截止日期（"YYYY-MM-DD" 或 "YYYY-MM-DDTHH:mm"）的日期部分是否为今天（本地时区）
export function isDueToday(due?: string): boolean {
  if (!due) return false;
  const d = new Date();
  return (
    due.slice(0, 10) ===
    `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`
  );
}

// completedAt(ms) → 「完成 YYYY-MM-DD HH:mm」；无效回空串
// （老板加年份，避免跨年任务识别不出是哪一年的完成时间；
// 显示在截止日期下方；取消完成即清除）
export function formatCompletedAt(ms: number): string {
  if (isNaN(new Date(ms).getTime())) return "";
  return `完成 ${formatDateTime(ms)}`;
}

/** 相对时间共享内核：dir="past" 走「N 分钟前」档（会话栈），
 *  dir="future" 走「N 分钟后」档（定时任务「下次执行」）。
 *  past 对未来时间戳、future 对已过期/非法时间戳一律回「刚刚」。now 可注入（测试）。 */
function relTime(ms: number, dir: "past" | "future", now: number): string {
  const d = new Date(ms);
  const wrongSide = dir === "past" ? ms > now : ms <= now;
  if (isNaN(d.getTime()) || wrongSide) return "刚刚";
  const diffMs = dir === "past" ? now - ms : ms - now;
  const suffix = dir === "past" ? "前" : "后";
  const minutes = Math.floor(diffMs / 60_000);
  if (minutes < 1) return "刚刚";
  if (minutes < 60) return `${minutes} 分钟${suffix}`;
  const hours = Math.floor(minutes / 60);
  if (hours < 24) return `${hours} 小时${suffix}`;
  const days = Math.floor(hours / 24);
  if (days < 7) return `${days} 天${suffix}`;
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
}

/** 相对时间（会话栈）：刚刚 / N 分钟前 / N 小时前 / N 天前 / 超过 7 天落日期。
 *  now 可注入（测试）；非法/未来时间戳回「刚刚」。 */
export function relativeTime(ms: number, now: number = Date.now()): string {
  return relTime(ms, "past", now);
}

/** 未来倒计时（定时任务模块「下次执行」）：刚刚 / N 分钟后 / N 小时后 / N 天后 / 超 7 天落日期。
 *  已过期/非法时间戳回「刚刚」。 */
export function untilTime(ms: number, now: number = Date.now()): string {
  return relTime(ms, "future", now);
}

// datetime-local 值校验：格式完整 + 时分在界 + Date 往返一致
// （防 2026-02-31 被 Date 静默进位、防 25:99、防不完整输入产生坏数据——
// 沿用定时面板 NaN 事故教训：无效值一律不写库）
export function isValidDateTimeLocal(v: string): boolean {
  if (!/^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}$/.test(v)) return false;
  const h = Number(v.slice(11, 13));
  const m = Number(v.slice(14, 16));
  if (h > 23 || m > 59) return false;
  const d = new Date(v);
  if (isNaN(d.getTime())) return false;
  const pad2 = (n: number) => String(n).padStart(2, "0");
  return (
    `${d.getFullYear()}-${pad2(d.getMonth() + 1)}-${pad2(d.getDate())}` ===
    v.slice(0, 10)
  );
}

// 把已有 schedule 转成 datetime-local 输入框默认值（定时任务模块 ScheduleEditorPanel 回填用）
// 全程防御：任何分支算出无效日期都回退「今天 09:00」，防止 NaN 字符串扩散
// （历史事故：Invalid Date → NaN 写进 schedule → 面板回填死循环卡死 App）
export function scheduleToDatetime(s?: string | null): string {
  const now = new Date();
  const pad = (n: number) => String(n).padStart(2, "0");
  const fallback = () =>
    `${now.getFullYear()}-${pad(now.getMonth() + 1)}-${pad(now.getDate())}T09:00`;
  const fmt = (d: Date) => {
    if (isNaN(d.getTime())) return fallback();
    return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}T${pad(
      d.getHours(),
    )}:${pad(d.getMinutes())}`;
  };
  if (!s) return fallback();
  if (s.startsWith("at:")) {
    const t = s.slice(3, 19);
    return isNaN(new Date(t).getTime()) ? fallback() : t;
  }
  if (s.startsWith("daily:")) {
    const [h, m] = s.slice(6).split(":");
    return fmt(
      new Date(
        now.getFullYear(),
        now.getMonth(),
        now.getDate(),
        Number(h),
        Number(m),
      ),
    );
  }
  if (s.startsWith("weekly:")) {
    // weekly:D:HH:MM —— 三段解构（此前 t 只拿到小时，分钟 NaN 导致回退）
    const [d, h, m] = s.slice(7).split(":");
    const target = Number(d);
    if (!Number.isInteger(target) || target < 1 || target > 7)
      return fallback();
    const cur = ((now.getDay() + 6) % 7) + 1;
    const diff = (target + 7 - cur) % 7;
    return fmt(
      new Date(
        now.getFullYear(),
        now.getMonth(),
        now.getDate() + diff,
        Number(h),
        Number(m),
      ),
    );
  }
  if (s.startsWith("monthly:")) {
    // monthly:DD:HH:MM —— 三段解构
    const [dd, h, m] = s.slice(8).split(":");
    const day = Number(dd);
    if (!Number.isInteger(day) || day < 1 || day > 31) return fallback();
    let date = new Date(
      now.getFullYear(),
      now.getMonth(),
      day,
      Number(h),
      Number(m),
    );
    if (date.getTime() < now.getTime()) {
      date = new Date(
        now.getFullYear(),
        now.getMonth() + 1,
        day,
        Number(h),
        Number(m),
      );
    }
    // 下月无该日（如 2 月 31 日）→ 逐月顺延，上限 12 个月（防死循环）
    for (let i = 0; i < 12 && date.getDate() !== day; i++) {
      date = new Date(
        date.getFullYear(),
        date.getMonth() + 1,
        day,
        Number(h),
        Number(m),
      );
    }
    return fmt(date);
  }
  return fallback();
}

// 定时执行规则 → 可读文案（定时任务模块列表/预览共用）
export function formatSchedule(s: string): string {
  if (s.startsWith("daily:")) {
    const [h, m] = s.slice(6).split(":");
    return `每天 ${h}:${m}`;
  }
  if (s.startsWith("weekly:")) {
    // weekly:D:HH:MM —— 直接三段解构；段数不足（截断/损坏数据）原样显示
    const parts = s.slice(7).split(":");
    if (parts.length < 3) return s;
    const [d, h, m] = parts;
    const n = DOW1[Number(d) - 1] ?? "?";
    return `每周${n} ${h}:${m}`;
  }
  if (s.startsWith("monthly:")) {
    // monthly:DD:HH:MM —— 三段解构
    const [dd, h, m] = s.slice(8).split(":");
    const day = Number(dd);
    // 坏数据（非整数或超出 1-31）原样显示，不再展开 NaN / 每月0日
    if (!Number.isInteger(day) || day < 1 || day > 31) return s;
    return `每月${day}日 ${h}:${m}`;
  }
  if (s.startsWith("at:")) {
    const t = s.slice(3, 19); // YYYY-MM-DDTHH:mm（此前 slice(3,16) 把分钟切没了）
    const [d, hm] = t.split("T");
    // 截断/损坏数据（无 T 或缺时间部分）原样显示，不渲染 undefined
    if (!d || !hm) return s;
    return `${d.slice(5)} ${hm} 一次`;
  }
  return s;
}
