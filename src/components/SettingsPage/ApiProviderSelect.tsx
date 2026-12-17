// SettingsPage 子模块：API 协议自绘下拉。
// 原生 <select> 在 macOS 上弹系统级菜单——样式脱离新拟态主题，深浅色都不跟随。
// 自绘下拉：触发钮 + 浮层全部走主题变量（nm-inset/nm-outset/var(--t*)），
// 深浅色自动生效。交互：点触发钮开合；点外部 / Esc 收起；点选项即选即收。

import { API_PROVIDER_OPTIONS, type ApiProvider } from "./constants";
import { usePopoverListbox } from "../../lib/usePopoverListbox";

export function ApiProviderSelect({
  value,
  onChange,
  options = API_PROVIDER_OPTIONS,
}: {
  value: ApiProvider;
  onChange: (v: ApiProvider) => void;
  /** 选项覆盖（厂商详情页 API 格式用「OpenAI Chat Completions」等全名）；缺省协议短名 */
  options?: readonly { value: ApiProvider; label: string }[];
}) {
  const {
    open,
    setOpen,
    activeIdx,
    setActiveIdx,
    rootRef,
    triggerRef,
    listboxId,
    closeAndRefocus,
    handleListKeyDown,
  } = usePopoverListbox();
  const current = options.find((o) => o.value === value) ?? options[0];
  const openList = () => {
    setActiveIdx(
      Math.max(
        0,
        options.findIndex((o) => o.value === value),
      ),
    );
    setOpen(true);
  };
  const commit = (idx: number) => {
    onChange(options[idx].value);
    closeAndRefocus();
  };
  const onListKeyDown = (e: React.KeyboardEvent) => {
    if (handleListKeyDown(e, openList)) return;
    const n = options.length;
    if (e.key === "ArrowDown") {
      e.preventDefault();
      setActiveIdx((i) => (i + 1) % n);
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      setActiveIdx((i) => (i - 1 + n) % n);
    } else if (e.key === "Home") {
      e.preventDefault();
      setActiveIdx(0);
    } else if (e.key === "End") {
      e.preventDefault();
      setActiveIdx(n - 1);
    } else if (e.key === "Enter" || e.key === " ") {
      e.preventDefault();
      commit(activeIdx);
    }
  };
  return (
    <div ref={rootRef} className="relative" onKeyDown={onListKeyDown}>
      <button
        ref={triggerRef}
        type="button"
        aria-haspopup="listbox"
        aria-expanded={open}
        aria-controls={listboxId}
        aria-activedescendant={
          open ? `${listboxId}-opt-${options[activeIdx].value}` : undefined
        }
        className="nm-inset w-full rounded-xl px-3 py-2 text-xs text-[var(--t3)] outline-none flex items-center justify-between gap-2"
        onClick={() => (open ? setOpen(false) : openList())}
      >
        <span className="truncate">{current.label}</span>
        <span
          className={`shrink-0 text-[var(--t5)] transition-transform duration-[var(--dur-chip)] ease-[var(--ease-out)] ${open ? "rotate-180" : ""}`}
        >
          ▾
        </span>
      </button>
      {open && (
        <div
          id={listboxId}
          role="listbox"
          className="nm-popover absolute z-50 mt-1 w-full p-1 space-y-0.5 origin-top"
        >
          {options.map((o, i) => (
            <button
              key={o.value}
              id={`${listboxId}-opt-${o.value}`}
              type="button"
              role="option"
              // activedescendant 模式：选项不进 Tab 序（焦点保持在触发钮）
              tabIndex={-1}
              aria-selected={o.value === value}
              className={`w-full text-left px-3 py-1.5 text-xs rounded-lg ${
                o.value === value
                  ? "nm-inset text-[var(--t1)]"
                  : "text-[var(--t3)] hover:bg-[var(--hover-bg)]"
              } ${i === activeIdx && o.value !== value ? "bg-[var(--hover-bg)]" : ""}`}
              onClick={() => commit(i)}
            >
              {o.label}
            </button>
          ))}
        </div>
      )}
    </div>
  );
}
