/** 设置页「参数视图」子域：bot_effective_params 拉取与生效值/范围/时长的
 *  展示派生。从 useSettingsActions 拆出（对外返回键集合不变），代码逐字搬移。
 */
import { useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { handleCommandError } from "../../lib/errorHandler";
import type { ParamView } from "./types";
import { U32_MAX } from "./constants";

export function useSettingsParamViews() {
  const [paramViews, setParamViews] = useState<ParamView[] | null>(null);
  const traceRetentionDays = paramViews?.find(
    (p) => p.key === "trace.retention_days",
  )?.value;
  const pyTimeoutView = paramViews?.find(
    (p) => p.key === "tools.python_timeout_secs",
  );
  const paramRangeText = (key: string) => {
    const row = paramViews?.find((p) => p.key === key);
    return row?.min != null && row?.max != null ? `${row.min}–${row.max}` : null;
  };
  const fmtDurationSecs = (secs: number) =>
    secs % 60 === 0 ? `${secs / 60} 分钟` : `${secs} 秒`;
  const extractIntervalText = (() => {
    const raw = paramViews?.find(
      (p) => p.key === "memory.extract_min_interval_secs",
    )?.value;
    const secs = Number(raw);
    return raw != null && Number.isFinite(secs) && secs > 0
      ? fmtDurationSecs(secs)
      : null;
  })();
  const pyTimeoutText = (() => {
    const raw = pyTimeoutView?.value;
    const secs = Number(raw);
    return raw != null && Number.isFinite(secs) && secs > 0
      ? fmtDurationSecs(secs)
      : null;
  })();
  const pySandboxDesc = `沙箱：独立临时目录 + ${
    pyTimeoutText ? `${pyTimeoutText} 超时` : "限时执行"
  } + 审计留痕`;
  const traceRetentionTitle = (() => {
    const range = paramRangeText("trace.retention_days");
    const tail = traceRetentionDays
      ? `默认 ${traceRetentionDays}`
      : "留空 = 用内置默认";
    return range ? `保留天数（${range}，${tail}）` : `保留天数（${tail}）`;
  })();
  const loadParamViews = async () => {
    try {
      const views = await invoke<ParamView[]>("bot_effective_params");
      setParamViews(Array.isArray(views) ? views : null);
    } catch (e) {
      // 拉不到就让页面退回本地兜底：展示文案不能因为一个展示用的命令挂了就整块
      // 消失（设置页其余部分照常用）
      handleCommandError(e, "bot_effective_params", { silent: true });
      setParamViews(null);
    }
  };
  const paramNumber = (key: string, raw: string): number | null => {
    const t = raw.trim();
    if (!t) return null;
    const n = parseInt(t, 10);
    if (!Number.isFinite(n) || n < 0) return null;
    const view = paramViews?.find((p) => p.key === key);
    const lo = view?.min ?? 1;
    const hi = view?.max ?? U32_MAX;
    if (n === 0) return lo === 0 ? 0 : null;
    if (n < lo) return lo;
    if (n > hi) return hi;
    return n;
  };

  return {
    extractIntervalText,
    loadParamViews,
    paramNumber,
    pySandboxDesc,
    pyTimeoutView,
    traceRetentionDays,
    traceRetentionTitle,
  };
}
