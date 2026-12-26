//! 危险操作确认窗：监听后端 `bot-confirm` 事件，弹 modal 等用户确认/拒绝。
//!
//! 后端（bot_slash.rs::ask_confirm_inner）向主窗口广播 `bot-confirm`：
//!   payload = { id, tool, detail, kind, sessionId, reason, severity, trustApp }
//!
//! 前端这里 listen 这个事件 → 弹 modal + 60s 倒计时 + 确认/拒绝按钮 → 调
//!   invoke("bot_confirm_response", { requestId, approved, always })
//! 普通需确认（名单外应用 / 无标题控件）标「需确认」，只有不可逆 / 回车 /
//! 其它危险操作标「高危」；名单外应用带 trustApp 时给「始终信任」按钮，
//! 以 always=true 回传，由后端写入信任名单。
//!
//! 普通会话的唯一呈现者：确认可能在任何视图下发生（任务卡执行、程序上架
//! 动作等），聊天窗只切 hidden 不卸载，弹窗放在聊天窗里会不可见。
//! 语音会话的确认只由语音浮窗 VcPill 的确认卡呈现（后端只发 vc-confirm，
//! 不广播 bot-confirm；bot_pending_confirms 也只返回普通会话的待确认）。
//!
//! kind="file_access" 是白名单外路径授权，三选一（允许一次 / 始终允许该目录 / 拒绝）。
//! 60s 无响应 → 后端自动拒绝（spec §12.7 fail-safe）。

import { useEffect, useId, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { X } from "lucide-react";
import { useTauriListen } from "../../lib/useTauriListen";
import { Modal } from "../../ui/Modal";

/// 与后端 emit 的 payload 字段对齐（bot_slash.rs::ask_confirm_inner）
type BotConfirmPayload = {
  id: string;
  tool: string;
  detail: string;
  kind: string; // "danger" | "file_access" | ...
  sessionId: string | null;
  /** 触发原因：untrusted_app / untitled_control / irreversible_action / enter_key / screen_target / generic_danger */
  reason?: string;
  /** 分级：high = 高危；normal = 普通需确认（缺失按历史 danger 当 high） */
  severity?: string;
  /** 仅「应用不在信任名单」类确认带：可点「始终信任此应用」写入名单 */
  trustApp?: string | null;
  /** 重查还原行独有：后端 60s deadline 的剩余整秒（实时事件不带） */
  remainingSecs?: number;
};

const TIMEOUT_SECS = 60;

/** 只有不可逆 / 回车 / 其它危险操作标高危；信任与无标题控件是普通需确认 */
function isHighRisk(p: BotConfirmPayload): boolean {
  return p.kind === "danger" && p.severity !== "normal";
}

function reasonLabel(reason?: string): string {
  switch (reason) {
    case "untrusted_app":
      return "应用不在信任名单";
    case "untitled_control":
      return "语音会话：无标题控件";
    case "irreversible_action":
      return "语音会话：不可逆动作";
    case "enter_key":
      return "语音会话：回车等于确认 / 发送";
    case "screen_target":
      return "整屏坐标（窗口外目标）操作";
    case "generic_danger":
      return "危险操作";
    default:
      return "";
  }
}

export default function ConfirmMap() {
  const [pending, setPending] = useState<BotConfirmPayload | null>(null);
  const [remaining, setRemaining] = useState(TIMEOUT_SECS);
  const [busy, setBusy] = useState(false);
  // 闭包内稳定的 responder（避免 useCallback 依赖 pending）
  const pendingRef = useRef<BotConfirmPayload | null>(null);
  pendingRef.current = pending;
  // busy 的同步镜像：respond 重入守卫用（state busy 异步提交，同窗双发防不住）
  const busyRef = useRef(false);
  // 标题 id 供 aria-labelledby 引用（对话框的可读名称 = 可见标题）
  const titleId = useId();
  // 面板 ref：弹窗打开时把焦点移进对话框，Tab 从弹窗内控件开始走
  const panelRef = useRef<HTMLDivElement | null>(null);

  // 监听后端 bot-confirm 事件
  useTauriListen<BotConfirmPayload>("bot-confirm", (p) => {
    if (!p || !p.id) return;
    // 新 confirm 到达前自动拒掉未响应的旧请求：后端每 confirm 独立
    // uuid + oneshot + 60s 兜底，重复拒收幂等安全；旧 id 不再依赖超时才被拒。
    // busyRef 在途时旧请求已有响应在飞，不补刀；fire-and-forget 不阻塞新 confirm
    // 上屏（失败仅留痕，60s 兜底仍在）。
    const stale = pendingRef.current;
    // 同步推进 ref：同批连发两条 bot-confirm 时 render 还没跑，两条都会读到
    // 同一个旧值——先写后一条，后一条事件才能把前一条判成 stale 补发拒收
    pendingRef.current = p;
    if (stale && stale.id !== p.id && !busyRef.current) {
      invoke("bot_confirm_response", {
        requestId: stale.id,
        approved: false,
        always: null,
      }).catch((e) => console.error("auto-reject stale confirm failed:", e));
    }
    setPending(p);
    setRemaining(TIMEOUT_SECS);
  });

  // 挂载还原：webview 重载会丢掉挂在事件上的弹窗——后端确认表里还在等的
  // 请求按原样还原。倒计时用后端剩余秒数（deadline 从提问时刻起算不随还原
  // 重置，重置满 60s 是假象——用户会在「看着还剩很多」时点到一条后端早已
  // 超时拒绝的请求上）；已到期的（0）还原无意义，直接按拒收回收。
  // 多请求并发时呈现 UI 只有一格，还原最早入表那条、其余按 stale 口径
  // 拒收（60s 兜底仍在，拒错不放大；busy 在飞时与监听路径同守卫，不补刀）
  useEffect(() => {
    let cancelled = false;
    invoke<BotConfirmPayload[]>("bot_pending_confirms")
      .then((rows) => {
        if (cancelled || !Array.isArray(rows) || rows.length === 0) return;
        const rejectStale = (id: string) => {
          invoke("bot_confirm_response", {
            requestId: id,
            approved: false,
            always: null,
          }).catch((e) => console.error("auto-reject stale confirm failed:", e));
        };
        const live = rows.filter((r) => (r.remainingSecs ?? 0) > 0);
        const expired = rows.filter((r) => (r.remainingSecs ?? 0) <= 0);
        if (!busyRef.current) {
          for (const r of expired) rejectStale(r.id);
          for (const stale of live.slice(1)) rejectStale(stale.id);
        }
        const first = live[0];
        if (!first?.id) return;
        pendingRef.current = first;
        setPending(first);
        setRemaining(Math.min(TIMEOUT_SECS, first.remainingSecs ?? TIMEOUT_SECS));
      })
      .catch((e) => console.error("restore pending confirms failed:", e));
    return () => {
      cancelled = true;
    };
  }, []);

  // 60s 倒计时：到 0 自动拒绝（前端防御，后端会兜底）
  useEffect(() => {
    if (!pending) return;
    if (remaining <= 0) {
      void respond(false);
      return;
    }
    const id = window.setTimeout(() => setRemaining((r) => r - 1), 1000);
    return () => window.clearTimeout(id);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [pending, remaining]);

  // 焦点移进对话框：Tab 键从弹窗内的控件开始走（否则焦点留在被遮住的
  // 主树上，Tab 会先穿过看不见的控件），屏幕阅读器也会播报对话框标题。
  // 面板本身 tabIndex={-1}，不吃 Tab 停靠点。
  const pendingId = pending?.id;
  useEffect(() => {
    if (pendingId) panelRef.current?.focus();
  }, [pendingId]);

  // always=null = 未指定（普通允许/拒绝）；true 只由「始终允许该目录」给出
  async function respond(approved: boolean, always: boolean | null = null) {
    const cur = pendingRef.current;
    // busyRef 同步 check-and-set：state busy 下一渲染才提交，
    // 倒计时归零的 respond(false) 与按钮点击可同窗双发 bot_confirm_response
    if (!cur || busyRef.current) return;
    busyRef.current = true;
    setBusy(true);
    try {
      await invoke("bot_confirm_response", {
        requestId: cur.id,
        approved,
        always,
      });
    } catch (e) {
      // 不阻塞 UI；后端超时也会兜底
      console.error("bot_confirm_response failed:", e);
    } finally {
      busyRef.current = false;
      setBusy(false);
      // 只清「本次响应的那一条」：await 期间到达的新 bot-confirm 已覆盖 pending，
      // 无条件 setPending(null) 会把用户正在看的新请求杀掉（后端仍等该 id 的响应）
      setPending((p) => (p === cur ? null : p));
    }
  }

  if (!pending) return null;

  const reasonText = reasonLabel(pending.reason);

  return (
    <Modal
      className="fixed inset-0 z-[100] flex items-center justify-center bg-black/40 p-6"
      data-testid="confirm-map-modal"
      // portal 到 body：确认可能在任何视图下发生，设置页盖住主树时
      // 主树被 inert（不可点），弹层留在里面就按不动了
      portal
    >
      <div
        ref={panelRef}
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        tabIndex={-1}
        className="nm-card w-full max-w-md p-5 space-y-4 outline-none"
      >
        <div className="flex items-center justify-between">
          <h3 id={titleId} className="text-base font-semibold text-[var(--t1)]">
            {pending.tool}
            {pending.kind === "danger" &&
              (isHighRisk(pending) ? (
                <span className="ml-2 text-xs px-1.5 py-0.5 rounded bg-red-100 text-red-700">
                  高危
                </span>
              ) : (
                <span
                  className="ml-2 text-xs px-1.5 py-0.5 rounded bg-amber-100 text-amber-700"
                  data-testid="confirm-map-normal-badge"
                >
                  需确认
                </span>
              ))}
            {pending.kind === "file_access" && (
              <span className="ml-2 text-xs px-1.5 py-0.5 rounded bg-amber-100 text-amber-700">
                文件访问
              </span>
            )}
          </h3>
          <div className="flex items-center gap-1.5">
            <span
              className={`text-xs tabular-nums ${
                remaining <= 10 ? "text-red-600" : "text-[var(--t3)]"
              }`}
              title="60s 无响应默认拒绝"
              data-testid="confirm-map-countdown"
            >
              {remaining}s
            </span>
            <button
              type="button"
              className="nm-icon-btn h-6 w-6"
              aria-label="关闭"
              data-testid="confirm-map-close"
              disabled={busy}
              // 关闭 = 拒绝（与「拒绝」按钮同一条路径）：60s 超时本来也默认拒绝，
              // 关闭不给「不表态就放行」留口子
              onClick={() => void respond(false)}
            >
              <X size={14} aria-hidden />
            </button>
          </div>
        </div>

        {reasonText && (
          <p
            className="text-xs text-[var(--t3)]"
            data-testid="confirm-map-reason"
          >
            触发原因：{reasonText}
          </p>
        )}

        <pre
          className="nm-inset text-xs text-[var(--t2)] whitespace-pre-wrap break-words max-h-60 overflow-auto p-3 rounded"
          data-testid="confirm-map-detail"
        >
          {pending.detail}
        </pre>

        <div className="flex gap-2 justify-end">
          {pending.kind === "file_access" ? (
            <>
              <button
                className="nm-btn px-3 py-1.5 text-xs text-[var(--t3)]"
                disabled={busy}
                onClick={() => void respond(true, true)}
                data-testid="confirm-map-always"
              >
                始终允许该目录
              </button>
              <button
                className="nm-btn px-3 py-1.5 text-xs text-[var(--t3)]"
                disabled={busy}
                onClick={() => void respond(true)}
                data-testid="confirm-map-approve"
              >
                允许一次
              </button>
              <button
                className="nm-btn px-3 py-1.5 text-xs text-[var(--t3)]"
                disabled={busy}
                onClick={() => void respond(false)}
                data-testid="confirm-map-deny"
              >
                拒绝
              </button>
            </>
          ) : (
            <>
              <button
                className="nm-btn px-3 py-1.5 text-xs text-[var(--t3)]"
                disabled={busy}
                onClick={() => void respond(false)}
                data-testid="confirm-map-deny"
              >
                拒绝
              </button>
              {pending.trustApp && (
                <button
                  className="nm-btn px-3 py-1.5 text-xs text-[var(--t3)]"
                  disabled={busy}
                  onClick={() => void respond(true, true)}
                  data-testid="confirm-map-trust-app"
                >
                  始终信任「{pending.trustApp}」
                </button>
              )}
              <button
                className="nm-btn px-3 py-1.5 text-xs text-[var(--t1)] bg-[var(--accent)]"
                disabled={busy}
                onClick={() => void respond(true)}
                data-testid="confirm-map-approve"
              >
                确认
              </button>
            </>
          )}
        </div>
      </div>
    </Modal>
  );
}
