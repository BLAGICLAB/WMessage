// 自绘 listbox 下拉（ApiProviderSelect / AvatarPicker）共用的浮层状态：
// open / activeIdx / rootRef / triggerRef / listboxId，以及 useDismissable
//（点外部 / Esc 收起，Esc 路径把焦点归还触发钮）与共用的键盘前置守卫。
import { useId, useRef, useState } from "react";
import type { KeyboardEvent } from "react";
import { useDismissable } from "./useDismissable";

export function usePopoverListbox() {
  const [open, setOpen] = useState(false);
  /** 键盘导航高亮项；open 时由调用方对齐当前值 */
  const [activeIdx, setActiveIdx] = useState(0);
  const rootRef = useRef<HTMLDivElement>(null);
  const triggerRef = useRef<HTMLButtonElement>(null);
  const listboxId = useId();
  useDismissable(
    open,
    () => setOpen(false),
    [rootRef],
    () => {
      setOpen(false);
      // 焦点归还触发钮（浮层卸载后焦点会掉到 body）；点外部收起不归还
      triggerRef.current?.focus();
    },
  );
  /** 提交/选中后收起浮层并把焦点收回触发钮（选项卸载后不掉 body） */
  const closeAndRefocus = () => {
    setOpen(false);
    triggerRef.current?.focus();
  };
  /** 键盘前置守卫：关闭态 ArrowUp/Down 直接展开（对齐原生 select/网格），
   *  展开态 Tab 收起（不拦默认移动焦点）。返回 true 表示事件已处理完，调用方 return。 */
  const handleListKeyDown = (
    e: KeyboardEvent,
    onOpen: () => void,
  ): boolean => {
    if (!open) {
      if (e.key === "ArrowDown" || e.key === "ArrowUp") {
        e.preventDefault();
        onOpen();
      }
      return true;
    }
    if (e.key === "Tab") {
      setOpen(false);
      return true;
    }
    return false;
  };
  return {
    open,
    setOpen,
    activeIdx,
    setActiveIdx,
    rootRef,
    triggerRef,
    listboxId,
    closeAndRefocus,
    handleListKeyDown,
  };
}
