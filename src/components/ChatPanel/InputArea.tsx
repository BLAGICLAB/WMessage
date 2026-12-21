// ChatPanel 子模块：斜杠命令 picker + 输入卡（ 拆分自 ChatPanel.tsx，JSX 逐字搬移）。
// 上多行输入区（自动增高）、附件 chips（图片悬停缩略图）、下工具栏
// （＋ 附件 / 🛡 授权模式 / 🧠 模型下拉 / ⚡ 推理强度 / 发送-停止一体键；
// 放不下时按 useComposerIconLevel 逐级图标化——推理强度 → 授权 → 模型，单行不换行）。
// 发送/停止的调用语义由父级闭包提供，本组件不做任何数据流决策。

import { useRef } from "react";
import type { Dispatch, RefObject, SetStateAction } from "react";
import { convertFileSrc } from "@tauri-apps/api/core";
import {
  Brain,
  Image as ImageIcon,
  ListTodo,
  Paperclip,
  Plus,
  Shield,
  Square,
  Zap,
} from "lucide-react";
import { basename, isImagePath } from "../../format";
import {
  COMPOSER_CHIP_ICON_W,
  COMPOSER_GAP,
  COMPOSER_PLUS_W,
  COMPOSER_SEND_W,
} from "./chatLayout";
import {
  EFFORT_LABELS,
  PERM_HINTS,
  PERM_LABELS,
  PERM_ORDER,
  PROVIDER_LABELS,
  SLASH_COMMANDS,
} from "./constants";
import { useComposerIconLevel } from "./useComposerIconLevel";
import type {
  ModelItem,
  PermMode,
  ReasoningLevel,
  TaskRef,
} from "./types";

/** 输入框占位文案：机器人关闭 / 回复中 / 带附件 / 默认 四态 */
function placeholderOf(
  viewedBusy: boolean,
  hasFiles: boolean,
  botDisabled: boolean,
): string {
  if (botDisabled) return "机器人已关闭，到设置页开启后才能对话";
  if (viewedBusy) return "回复中…（点右侧停止键或输入 /stop 可停止）";
  if (hasFiles) return "输入指令，如：润色这个文件";
  return "和机器人说点什么";
}

/** 当前输入命中的斜杠命令（picker 渲染与键盘导航共用同一份匹配结果） */
function slashMatches(input: string) {
  return SLASH_COMMANDS.filter((c) => c.cmd.startsWith(input));
}

type InputAreaProps = {
  input: string;
  setInput: (v: string) => void;
  files: string[];
  setFiles: (v: string[] | ((prev: string[]) => string[])) => void;
  /** 待发任务引用（右侧栏点任务加入）：随消息发送，渲染成可移除的芯片。
   *  命名避开 refs：那是 React 的特殊 prop 名，用作普通 prop 会触发 refs 语义 */
  taskRefs: TaskRef[];
  setTaskRefs: (v: TaskRef[] | ((prev: TaskRef[]) => TaskRef[])) => void;
  /** 输入卡 textarea 引用（父级 useAutoGrow 自动增高） */
  taRef: RefObject<HTMLTextAreaElement | null>;
  slashIdx: number;
  setSlashIdx: Dispatch<SetStateAction<number>>;
  slashDismissed: boolean;
  setSlashDismissed: Dispatch<SetStateAction<boolean>>;
  send: () => void;
  pickFiles: () => void;
  /** 停止当前回复 */
  onStop: () => void;
  viewedBusy: boolean;
  /** 机器人总开关关闭：输入框/附件/发送禁用 + 提示（见解构处注释） */
  botDisabled?: boolean;
  /** 🛡 授权模式：窄命令 bot_set_perm_mode 落盘，改的是全局档位（不是会话级） */
  perm: {
    mode: PermMode;
    menuOpen: boolean;
    setMenuOpen: Dispatch<SetStateAction<boolean>>;
    onSelect: (m: PermMode) => void;
  };
  permBtnRef: RefObject<HTMLButtonElement | null>;
  permDropdownRef: RefObject<HTMLDivElement | null>;
  // 🧠/⚡ 的按钮与下拉 ref 顶层传（与滚动容器同模式）：ref 与普通值混嵌同一
  // prop 对象会触发 react/refs 的全对象标记
  modelBtnRef: RefObject<HTMLButtonElement | null>;
  modelDropdownRef: RefObject<HTMLDivElement | null>;
  effortBtnRef: RefObject<HTMLButtonElement | null>;
  effortDropdownRef: RefObject<HTMLDivElement | null>;
  model: {
    models: ModelItem[];
    provider: "openai" | "anthropic";
    activeId: string | null;
    label: string;
    menuOpen: boolean;
    setMenuOpen: Dispatch<SetStateAction<boolean>>;
    onSwitch: (id: string) => void;
  };
  effort: {
    base: ReasoningLevel;
    effective: ReasoningLevel;
    isOverridden: boolean;
    menuOpen: boolean;
    setMenuOpen: Dispatch<SetStateAction<boolean>>;
    setForSession: (level: ReasoningLevel | null) => void;
  };
};

export function InputArea({
  input,
  setInput,
  files,
  setFiles,
  taskRefs,
  setTaskRefs,
  taRef,
  slashIdx,
  setSlashIdx,
  slashDismissed,
  setSlashDismissed,
  send,
  pickFiles,
  onStop,
  viewedBusy,
  /** 机器人总开关关闭（App 由 bot_get_enabled 读入、bot-changed 驱动）：
   *  输入卡整体禁用 + 说明文案——发送/附件入口不可点，打不了字；
   *  后端 require_bot_enabled 仍是权威闸，这里只是把「为什么发不出去」
   *  从发送后的报错提前到输入框本身 */
  botDisabled = false,
  perm,
  permBtnRef,
  permDropdownRef,
  modelBtnRef,
  modelDropdownRef,
  effortBtnRef,
  effortDropdownRef,
  model,
  effort,
}: InputAreaProps) {
  // 禁用面只罩「对外交互」三件（打字 / 附件 / 发送）；🛡🧠⚡ 下拉是本地 UI
  // 不对外，照常可点——禁用面扩大只会让用户以为整个页面都坏了。
  // 回复中只禁附件：输入框必须保持可编辑，/stop 才打得出（占位文案与
  // useChatSend 的 busy 提示都把它当停止入口，非 /stop 发送由 send 拦下并提示）。
  const controlsDisabled = viewedBusy || botDisabled;
  // 底栏放不下时逐级图标化：推理强度 → 授权 → 模型，模型名信息量最大、最后才让。
  // 图标态宽度是 chatLayout 里的常量，全图标行宽即聊天中栏的最小宽度——单行、
  // 不换行、互不压住。底栏浮层都从卡内 absolute bottom-full 向上弹出：输入卡不得
  // 加 overflow-hidden，裁剪会连浮层一起裁掉（防溢出靠定档与中栏下限）。
  const cardRef = useRef<HTMLDivElement | null>(null);
  const effortText = effort.isOverridden
    ? EFFORT_LABELS[effort.effective]
    : "默认";
  const permText = PERM_LABELS[perm.mode];
  const level = useComposerIconLevel(
    cardRef,
    effortBtnRef,
    permBtnRef,
    modelBtnRef,
    { effort: effortText, perm: permText, model: model.label },
  );
  const effortIcon = level >= 1;
  const permIcon = level >= 2;
  const modelIcon = level >= 3;
  return (
    <>
      {/* 斜杠 picker 与输入卡共用 760px 限宽：与消息区同一条阅读带，
          否则 picker 会比输入框宽出一截 */}
      <div className="mx-auto w-full max-w-[760px]">
      {/* 斜杠命令 autocomplete：第一个字是 / 且无空格时浮出 picker。
          点选 / Tab / ↑↓ 选 / Esc 关；无匹配命令不渲染空壳容器 */}
      {!slashDismissed &&
        input.startsWith("/") &&
        !input.includes(" ") &&
        slashMatches(input).length > 0 && (
          <div className="mb-1.5 nm-card rounded-xl p-1 max-h-40 overflow-y-auto shrink-0">
            {slashMatches(input).map((c, i) => (
              <button
                key={c.cmd}
                type="button"
                className={`w-full flex flex-col items-start gap-0 px-2 py-1 rounded-lg text-left ${
                  i === slashIdx ? "nm-inset" : "hover:bg-[var(--hover-bg)]"
                }`}
                onMouseEnter={() => setSlashIdx(i)}
                onClick={(e) => {
                  e.stopPropagation();
                  setInput(c.cmd + " ");
                  setSlashIdx(0);
                  setSlashDismissed(false);
                }}
              >
                <span className="text-xs text-[var(--t2)] font-medium">
                  {c.cmd}
                </span>
                <span className="text-[10px] text-[var(--t4)]">
                  {c.description}
                </span>
              </button>
            ))}
          </div>
        )}

      {/* 输入卡（换肤版）：大圆角（20px）卡片一体式——上多行输入区（placeholder 左上、
          自动增高到 max-h-40 后内部滚动）、下工具栏（左 ➕ 附件，中 🛡 授权模式 +
          🧠 模型下拉 + ⚡ 推理强度，右圆形发送键）；斜杠 picker 仍浮在卡片上方 */}
      <div
        ref={cardRef}
        className="nm-card rounded-[20px] border border-[var(--edge)] p-2.5 shrink-0"
      >
        {/* 待发任务引用：与附件同形态，但语义是「把卡摆进对话让机器人看着办」 */}
        {taskRefs.length > 0 && (
          <div className="mb-1.5 flex flex-wrap gap-1">
            {taskRefs.map((r) => (
              <span
                key={r.id}
                className="nm-inset inline-flex max-w-full items-center gap-1 rounded-lg px-2 py-0.5 text-[10px] text-[var(--t3)]"
                title={r.title}
              >
                <ListTodo size={10} aria-hidden className="shrink-0" />
                <span className="truncate max-w-[220px]">{r.title}</span>
                <button
                  type="button"
                  aria-label={`移除引用 ${r.title}`}
                  className="text-[var(--t5)] hover:text-[var(--danger)]"
                  onClick={() =>
                    setTaskRefs((prev) => prev.filter((x) => x.id !== r.id))
                  }
                >
                  ×
                </button>
              </span>
            ))}
          </div>
        )}
        {/* 已添加附件：随消息一起发送 */}
        {files.length > 0 && (
          <div className="mb-1.5 flex flex-wrap gap-1">
            {files.map((f) => {
              const isImg = isImagePath(f);
              return (
                <div key={f} className="relative group">
                  <span
                    className="nm-inset inline-flex items-center gap-1 rounded-lg px-2 py-0.5 text-[10px] text-[var(--t3)] max-w-full"
                    title={f}
                  >
                    <span className="truncate max-w-[280px]">
                      {isImg ? (
                        <ImageIcon
                          size={10}
                          aria-hidden
                          className="inline-block align-[-1px]"
                        />
                      ) : (
                        <Paperclip
                          size={10}
                          aria-hidden
                          className="inline-block align-[-1px]"
                        />
                      )}{" "}
                      {basename(f)}
                    </span>
                    <button
                      type="button"
                      aria-label="移除附件"
                      className="text-[var(--t5)] hover:text-[var(--danger)]"
                      onClick={() =>
                        setFiles((prev) => prev.filter((x) => x !== f))
                      }
                      title="移除"
                    >
                      ×
                    </button>
                  </span>
                  {/* 图片附件悬停缩略图：convertFileSrc 走 asset:// 协议。
                      tauri.conf.json 启用 assetProtocol.enable 后可读图；
                      未启用时 <img> 加载失败自然隐藏，chip 行为不变。 */}
                  {isImg && (
                    <img
                      src={convertFileSrc(f)}
                      alt={basename(f)}
                      loading="lazy"
                      onError={(e) => {
                        // 资产协议未启用（403）时隐藏占位元素
                        (e.currentTarget as HTMLImageElement).style.display =
                          "none";
                      }}
                      className="pointer-events-none absolute bottom-full left-0 mb-1 hidden group-hover:block max-w-[220px] max-h-[120px] rounded-lg border border-[var(--edge)] bg-[var(--bg)] shadow-lg object-contain z-10"
                    />
                  )}
                </div>
              );
            })}
          </div>
        )}
        {botDisabled && (
          <div
            className="mb-1 text-[10px] leading-4 text-[var(--t3)]"
            role="status"
          >
            机器人已关闭：输入与发送不可用，到设置页「机器人设置」开启后恢复
          </div>
        )}
        <textarea
          ref={taRef}
          value={input}
          disabled={botDisabled}
          onChange={(e) => {
            setInput(e.target.value);
            setSlashIdx(0);
            setSlashDismissed(false);
          }}
          onKeyDown={(e) => {
            // 斜杠 picker 开着时拦截上下/Tab/Esc
            const pickerOpen =
              !slashDismissed && input.startsWith("/") && !input.includes(" ");
            const matches = slashMatches(input);
            if (pickerOpen && e.key === "ArrowDown" && matches.length) {
              e.preventDefault();
              setSlashIdx((slashIdx + 1) % matches.length);
              return;
            }
            if (pickerOpen && e.key === "ArrowUp" && matches.length) {
              e.preventDefault();
              setSlashIdx((slashIdx - 1 + matches.length) % matches.length);
              return;
            }
            if (
              pickerOpen &&
              (e.key === "Tab" || e.key === "Enter") &&
              !e.nativeEvent.isComposing &&
              matches.length
            ) {
              // Tab 总是补全；Enter 在 picker 开着时也补全（避免输入半截命令误发送）；
              // isComposing 与下方发送分支同理：IME 组合态的按键不劫持
              e.preventDefault();
              setInput(matches[slashIdx].cmd + " ");
              setSlashIdx(0);
              return;
            }
            if (pickerOpen && e.key === "Escape") {
              e.preventDefault();
              setSlashDismissed(true);
              setSlashIdx(0);
              return;
            }
            // 与 TodoCard 一致：中文输入法组合态下回车确认候选词不应触发发送；
            // 多行输入（UI-1）：Shift+Enter 换行，Enter 发送（textarea 需手动阻止默认换行）
            if (
              e.key === "Enter" &&
              !e.shiftKey &&
              !e.nativeEvent.isComposing
            ) {
              e.preventDefault();
              send();
            }
          }}
          placeholder={placeholderOf(viewedBusy, files.length > 0, botDisabled)}
          rows={1}
          className="w-full min-h-[48px] max-h-40 overflow-y-auto resize-none bg-transparent outline-none text-xs text-[var(--t2)] leading-relaxed placeholder:text-[var(--t4)]"
        />
        <div className="mt-1 flex items-center" style={{ gap: COMPOSER_GAP }}>
          <button
            type="button"
            aria-label="添加文件或图片"
            className="shrink-0 h-7 flex items-center justify-center rounded-lg text-[var(--t4)] hover:text-[var(--t2)] hover:bg-[var(--hover-bg)] transition-[color,background-color,border-color,transform] duration-[var(--dur-chip)] ease-[var(--ease-out)] active:scale-[0.97]"
            style={{ width: COMPOSER_PLUS_W }}
            title="添加文件或图片，和消息一起发送（如：添加 Word 后输入「润色」；图片发给机器人识别：png / jpg / jpeg / webp / gif / bmp，最大 3MB/张、最多 4 张/消息）"
            onClick={pickFiles}
            disabled={controlsDisabled}
          >
            <Plus size={15} aria-hidden />
          </button>
          <div className="flex-1 min-w-0" />
          {/* 🛡 授权模式：从只读展示改为可选下拉（与 🧠/⚡ 同排同款，向上弹出）。
              以前只能去设置页改，而设置页离「机器人正要动手」那一刻很远——
              授权档位恰恰是在那个瞬间最该就地决定的事。写盘走窄命令
              bot_set_perm_mode（只动 perm_mode），不整份回写覆盖设置页的并发改动。 */}
          <div className="relative shrink-0">
            <button
              type="button"
              ref={permBtnRef}
              aria-haspopup="listbox"
              aria-expanded={perm.menuOpen}
              aria-label={permIcon ? `授权模式 ${permText}` : undefined}
              className={`inline-flex items-center gap-1 rounded-full border py-0.5 text-[10px] leading-4 transition-[color,background-color,border-color,transform] duration-[var(--dur-chip)] ease-[var(--ease-out)] active:scale-[0.97] ${
                permIcon ? "justify-center px-1.5" : "px-2"
              } ${
                perm.mode === "yolo"
                  ? "border-[var(--danger)] text-[var(--danger)] hover:bg-[var(--hover-bg)]"
                  : "border-[var(--edge)] text-[var(--t4)] hover:bg-[var(--hover-bg)] hover:text-[var(--t2)]"
              }`}
              style={permIcon ? { width: COMPOSER_CHIP_ICON_W } : undefined}
              title={`授权模式 ${permText}：${PERM_HINTS[perm.mode]}（点击切换）`}
              onClick={() => perm.setMenuOpen((v) => !v)}
            >
              <Shield size={10} aria-hidden />
              {/* 图标态只留盾牌：档位语义靠红边色编码（yolo）与 tooltip 保住 */}
              {!permIcon && permText}
              <span aria-hidden className="text-[9px]">
                {perm.menuOpen ? "▴" : "▾"}
              </span>
            </button>
            {perm.menuOpen && (
              <div
                ref={permDropdownRef}
                role="listbox"
                className="absolute bottom-full right-0 mb-2 w-60 nm-card p-1 rounded-xl z-50"
              >
                {PERM_ORDER.map((m) => (
                  <button
                    key={m}
                    role="option"
                    aria-selected={perm.mode === m}
                    className={`w-full text-left px-2 py-1 rounded-lg text-xs ${
                      perm.mode === m
                        ? "nm-inset text-[var(--t1)]"
                        : "text-[var(--t3)] hover:bg-[var(--hover-bg)]"
                    }`}
                    onClick={() => perm.onSelect(m)}
                  >
                    <span className="flex items-center gap-1.5">
                      <span className="font-medium">{PERM_LABELS[m]}</span>
                      <span className="text-[10px] text-[var(--t5)]">
                        {PERM_HINTS[m]}
                      </span>
                    </span>
                  </button>
                ))}
              </div>
            )}
          </div>
          {/* 🧠 模型下拉（UI-1 从顶栏移入输入卡底栏；按钮/列表/切换逻辑不变，
              相对按钮向上弹出，免 JS 测量定位）。文字态标签上限 150px，模型名是
              底栏信息量最大的一枚，定档时最后才图标化；文字态保留可收缩
              （min-w-0 + truncate）兜住字体度量的一两像素偏差，图标态钉死宽度 */}
          <div className={modelIcon ? "relative shrink-0" : "relative min-w-0"}>
            <button
              type="button"
              ref={modelBtnRef}
              aria-label={modelIcon ? `切换模型（当前：${model.label}）` : undefined}
              className={`flex min-w-0 items-center gap-1 rounded-lg py-1 text-xs text-[var(--t4)] hover:text-[var(--t2)] hover:bg-[var(--hover-bg)] transition-[color,background-color,border-color,transform] duration-[var(--dur-chip)] ease-[var(--ease-out)] active:scale-[0.97] ${
                modelIcon ? "justify-center px-1.5" : "px-2"
              }`}
              style={modelIcon ? { width: COMPOSER_CHIP_ICON_W } : undefined}
              title={modelIcon ? `切换模型（当前：${model.label}）` : "切换模型"}
              onClick={() => model.setMenuOpen((v) => !v)}
            >
              <span className="flex min-w-0 items-center gap-1">
                <Brain size={13} aria-hidden className="shrink-0" />
                {!modelIcon && (
                  <span className="min-w-0 truncate max-w-[150px]">{model.label}</span>
                )}
              </span>
              <span className="shrink-0 text-[10px]">
                {model.menuOpen ? "▴" : "▾"}
              </span>
            </button>
            {model.menuOpen && (
              <div
                ref={modelDropdownRef}
                className="absolute bottom-full right-0 mb-2 w-52 nm-card p-1 rounded-xl z-50 max-h-40 overflow-y-auto"
              >
                {model.models.length === 0 ? (
                  <p className="px-2 py-1 text-xs text-[var(--t5)]">
                    模型列表为空，去设置页添加
                  </p>
                ) : (
                  // 双协议同列——各协议一组（组头小字），当前协议下的
                  // active 模型高亮；跨协议选中由后端连协议一起切
                  (["openai", "anthropic"] as const).map((prov) => {
                    const list = model.models.filter(
                      (m) => m.provider === prov,
                    );
                    if (!list.length) return null;
                    return (
                      <div key={prov}>
                        <p className="px-2 pt-1.5 pb-0.5 text-[10px] text-[var(--t5)]">
                          {PROVIDER_LABELS[prov]}
                        </p>
                        {list.map((m) => {
                          const isActive =
                            prov === model.provider && m.id === model.activeId;
                          return (
                            <button
                              key={m.id}
                              className={`w-full text-left px-2 py-1 rounded-lg text-xs truncate ${
                                isActive
                                  ? "nm-inset text-[var(--t1)] font-medium"
                                  : "text-[var(--t3)] hover:bg-[var(--hover-bg)]"
                              }`}
                              onClick={() => model.onSwitch(m.id)}
                              title={`${PROVIDER_LABELS[prov]} · ${m.label}`}
                            >
                              {m.label}
                            </button>
                          );
                        })}
                      </div>
                    );
                  })
                )}
              </div>
            )}
          </div>
          {/* ⚡ 推理强度（RE-1）：会话级覆盖下拉——未覆盖时按钮就叫「默认」
              （跟随后台档位这一层解释放下拉首项的悬停提示里），
              选档只存本会话内存、不回写设置；向上弹出，交互镜像模型下拉。
              底栏放不下时第一个图标化；会话覆盖时 ⚡ 右上角挂角标保住「是否
              覆盖」这个信号（绝对定位，不占图标态的宽度） */}
          <div className="relative shrink-0">
            <button
              type="button"
              ref={effortBtnRef}
              aria-label={
                effortIcon ? `推理强度：${effortText}（只影响当前会话）` : undefined
              }
              className={`flex items-center gap-1 rounded-lg py-1 text-xs text-[var(--t4)] hover:text-[var(--t2)] hover:bg-[var(--hover-bg)] transition-[color,background-color,border-color,transform] duration-[var(--dur-chip)] ease-[var(--ease-out)] active:scale-[0.97] ${
                effortIcon ? "justify-center px-1.5" : "px-2"
              }`}
              style={effortIcon ? { width: COMPOSER_CHIP_ICON_W } : undefined}
              title="推理强度：只影响当前会话的发送，不写入设置"
              onClick={() => effort.setMenuOpen((v) => !v)}
            >
              <span className="flex items-center gap-1">
                <span className="relative inline-flex shrink-0">
                  <Zap size={13} aria-hidden />
                  {effortIcon && effort.isOverridden && (
                    <span
                      aria-hidden
                      data-testid="effort-override-dot"
                      className="absolute -right-0.5 -top-0.5 h-1.5 w-1.5 rounded-full bg-[var(--brand)]"
                    />
                  )}
                </span>
                {!effortIcon && <span>{effortText}</span>}
              </span>
              <span className="shrink-0 text-[10px]">
                {effort.menuOpen ? "▴" : "▾"}
              </span>
            </button>
            {effort.menuOpen && (
              <div
                ref={effortDropdownRef}
                className="absolute bottom-full right-0 mb-2 w-44 nm-card p-1 rounded-xl z-50"
              >
                <button
                  className={`w-full text-left px-2 py-1 rounded-lg text-xs truncate ${
                    !effort.isOverridden
                      ? "nm-inset text-[var(--t1)] font-medium"
                      : "text-[var(--t3)] hover:bg-[var(--hover-bg)]"
                  }`}
                  onClick={() => effort.setForSession(null)}
                  title={`清掉本会话覆盖，跟随后台默认（当前：${EFFORT_LABELS[effort.base]}）`}
                >
                  默认
                </button>
                {(["off", "low", "medium", "high"] as const).map((lv) => (
                  <button
                    key={lv}
                    className={`w-full text-left px-2 py-1 rounded-lg text-xs truncate ${
                      effort.effective === lv && effort.isOverridden
                        ? "nm-inset text-[var(--t1)] font-medium"
                        : "text-[var(--t3)] hover:bg-[var(--hover-bg)]"
                    }`}
                    onClick={() => effort.setForSession(lv)}
                  >
                    {EFFORT_LABELS[lv]}
                  </button>
                ))}
              </div>
            )}
          </div>
          {/* 发送/停止一体键：回复中变为红描边圆形停止键，
              点击即 bot_stop 中断本次运行；中断/回答结束自动变回发送键 */}
          {viewedBusy ? (
            <button
              type="button"
              aria-label="停止当前回复"
              className="shrink-0 h-8 rounded-full flex items-center justify-center border border-[var(--danger)] text-[var(--danger)] hover:bg-[var(--hover-bg)] transition-[color,background-color,border-color,transform] duration-[var(--dur-chip)] ease-[var(--ease-out)] active:scale-[0.97]"
              style={{ width: COMPOSER_SEND_W }}
              title="停止当前回复"
              onClick={onStop}
            >
              <Square size={10} aria-hidden fill="currentColor" />
            </button>
          ) : (
            <button
              type="button"
              className="shrink-0 h-8 rounded-full flex items-center justify-center bg-[var(--t1)] text-[var(--bg)] hover:opacity-85 transition-[opacity,transform] duration-[var(--dur-chip)] ease-[var(--ease-out)] active:scale-[0.97] disabled:opacity-40 disabled:hover:opacity-40"
              style={{ width: COMPOSER_SEND_W }}
              title="发送（Enter 发送，Shift+Enter 换行）"
              aria-label="发送"
              onClick={send}
              disabled={controlsDisabled}
            >
              <svg
                width="14"
                height="14"
                viewBox="0 0 16 16"
                fill="none"
                stroke="currentColor"
                strokeWidth="1.8"
                strokeLinecap="round"
                strokeLinejoin="round"
                aria-hidden="true"
              >
                <path d="M8 12.5v-9M3.8 7.7 8 3.5l4.2 4.2" />
              </svg>
            </button>
          )}
        </div>
      </div>
      </div>
    </>
  );
}
