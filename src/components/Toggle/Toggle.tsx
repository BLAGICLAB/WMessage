//! Toggle 组件：iOS 风格 pill switch（红色 ON / 灰色 OFF）
//!
//! 原按钮点击模式 → 图示 toggle 模式。
//! 受控组件：父组件管状态，Toggle 只负责显示 + 触发 onChange。
//! 视觉规则：disabled 时透明度降；aria-pressed 表达语义。

import { useId } from "react";

type Props = {
  checked: boolean;
  onChange: (next: boolean) => void;
  disabled?: boolean;
  /** ARIA 标签（Tauri webview / screen reader 用） */
  ariaLabel?: string;
  /** 悬停说明（原生 tooltip）：开关旁边不跟文字解释时，解释放这里 */
  title?: string;
  /** 尺寸：xs=28×16，sm=36×20，md=44×24（默认） */
  size?: "xs" | "sm" | "md";
};

/** 三档尺寸：轨道 / 滑块 / 开态位移。开态位移 = 轨道宽 − 滑块宽 − 2px 内边距，
 *  改任一档的宽高都要同步算一次，否则滑块会顶出轨道。 */
const SIZES = {
  xs: { dims: "w-7 h-4", knob: "h-3 w-3", on: "translate-x-[14px]" },
  sm: { dims: "w-9 h-5", knob: "h-4 w-4", on: "translate-x-[18px]" },
  md: { dims: "w-11 h-6", knob: "h-5 w-5", on: "translate-x-[22px]" },
} as const;

export function Toggle({
  checked,
  onChange,
  disabled = false,
  ariaLabel,
  title,
  size = "md",
}: Props) {
  const id = useId();
  const { dims, knob, on } = SIZES[size];

  return (
    <button
      type="button"
      role="switch"
      id={id}
      aria-checked={checked}
      aria-label={ariaLabel}
      title={title}
      disabled={disabled}
      onClick={() => !disabled && onChange(!checked)}
      className={[
        "relative inline-flex shrink-0 items-center rounded-full transition-colors duration-[var(--dur-chip)] ease-[var(--ease-out)]",
        dims,
        checked ? "bg-[#ef4444]" : "bg-[var(--edge-strong)]",
        disabled ? "opacity-50 cursor-not-allowed" : "cursor-pointer",
      ].join(" ")}
      data-testid="toggle"
    >
      <span
        aria-hidden
        className={[
          "inline-block transform rounded-full bg-white shadow transition-transform duration-[var(--dur-chip)] ease-[var(--ease-out)] active:scale-[0.97]",
          knob,
          checked ? on : "translate-x-0.5",
        ].join(" ")}
      />
    </button>
  );
}
