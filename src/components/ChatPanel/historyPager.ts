/** 聊天历史的分页状态（长会话性能面：首屏只取最近 N 条，更早的按需翻页）。
 *
 *  模块级单例 + 订阅（与 streamState / askStore 同款形态）：四个加载路径
 *  （init / switchSession / openExecSession / 执行收尾重载）分布在三个 hook
 *  与主组件里，pager 状态必须跨它们一致——谁加载谁更新，组件按订阅渲染
 *  「加载更早」按钮。
 *
 *  口径：
 *  - 分页路径（bot_history_load_page）加载后写 oldestOrd / hasMore；
 *  - 全量路径（bot_history_load，exec 围观与执行收尾用）加载后 hasMore 置
 *    false——全量视图没有游标，按钮隐藏是诚实态（那些会话本身是短命的）。
 */

export type PagerState = {
  /** 状态归属的会话：切会话必须换状态，别会话的游标不能拿来翻这一页 */
  sid: string | null;
  /** 当前视图最早一行的 ord（「加载更早」的 beforeOrd 游标） */
  oldestOrd: number | null;
  /** 视图之前是否还有更早的消息 */
  hasMore: boolean;
  /** 翻页请求在途（防连点重复灌） */
  loading: boolean;
};

let state: PagerState = {
  sid: null,
  oldestOrd: null,
  hasMore: false,
  loading: false,
};

const listeners = new Set<(s: PagerState) => void>();

function notify() {
  for (const l of listeners) l(state);
}

export function getPagerState(): PagerState {
  return state;
}

export function setPagerState(patch: Partial<PagerState>) {
  state = { ...state, ...patch };
  notify();
}

export function subscribePager(l: (s: PagerState) => void): () => void {
  listeners.add(l);
  return () => {
    listeners.delete(l);
  };
}

/** 首屏/翻页的窗口大小：200 条覆盖绝大多数会话的全部历史；真到过 200 条的
 *  长会话，首屏渲染量被钉死，更早的按需取 */
export const PAGE_SIZE = 200;
