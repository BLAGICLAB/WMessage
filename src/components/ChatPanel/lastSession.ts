/** 上次停留的会话 id（刷新后回到这里，而不是「最近更新的会话」）。
 *
 *  背景：会话列表按 updated_at 倒序，用户离开时所在的会话未必是最近更新的
 *  ——另一条链路（子 agent 汇报轮 / 定时作业 / API 写入）更新了别的会话，
 *  刷新后落点就跳走了，把用户丢进一个陌生上下文（在途态、计划浮层、
 *  提问卡全部对不上）。
 *
 *  落盘用 localStorage（与聊天草稿同范式）：只记 id，不记内容。
 *  读回时要校验该会话仍在列表里（删过 / 换设备 → 列表里没有）→ 回退
 *  「最近更新的会话」。
 */
const KEY = "wmessage-chat-last-session";

/** 落盘键（测试与诊断用：断言「确实写进了 localStorage」）。 */
export const LAST_SESSION_KEY = KEY;

/** 读上次停留的会话 id（没有 / 读不到 → null）。 */
export function readLastSessionId(): string | null {
  try {
    const v = localStorage.getItem(KEY);
    return v && v.trim() ? v : null;
  } catch {
    return null; // 隐私模式等：读不到就按「没有」处理
  }
}

/** 记下当前会话 id（切走 / 新建 / 删除后切换都走这里）。 */
export function rememberLastSessionId(id: string | null): void {
  try {
    if (id) localStorage.setItem(KEY, id);
    else localStorage.removeItem(KEY);
  } catch {
    // 写失败 = 会话内生效即可
  }
}
