// CommandError 统一处理入口
//
// Rust 侧 src-tauri/src/error.rs 把 Result<T, String> 升级为 CommandResult<T> =
// Result<T, CommandError>；序列化形如 `{ code, message, recoverable }`。
//
// 本模块：识别 → 按 code 给出对应提示 → 兜底展示 message。
//
// 设计取舍：
// - 不引入新依赖：应用内错误弹窗用事件桥（ERROR_DIALOG_EVENT → ErrorDialogHost
//   渲染 nm 卡片，❌/💡/🔁 由 lucide 图标承载）；未挂 Host 的窗口回退原生
//   alert/confirm 旧格式（原生弹窗无富文本能力，emoji 是兜底路径的视觉语言）
// - silent 选项：调用方已有 inline 错误 UI（如 SettingsPage setError）时只 console
//   不弹窗，避免双重提示
// - recoverable 驱动 UI：CommandError.recoverable === true 且调用方
//   传了 onRetry 时弹「重试」选择；recoverable === false 时只提示
//   并引导反馈日志（hint 文案与后端 error.rs is_recoverable() 保持一致，不再误导"可重试"）
// - formatCommandError()：供调用方取出 user-friendly 文本（替代 `String(e)`，
//   后者对结构化对象只得到 "[object Object]"）
// - 空 message 兜底：CommandError.message 为空时回退 code，
//   再空回退「未知错误」；非结构化空 msg 同样兜底——不弹空窗、不静默跳过

/**
 * CommandError.code 的取值全集——与 Rust 侧 `src-tauri/src/error.rs::CommandErrorCode`
 * 一一对应（那里是单一真相：`#[serde(rename = "…")]` 就是线协议字符串）。
 *
 * 漂移防线：
 * - Rust：`as_str_matches_serde_rename_for_all_codes` / `all_codes_listed_and_unique`
 * - 前端：`errorHandler.test.ts` 用 `ALL_COMMAND_ERROR_CODES` 断言每个 code 都有专属 hint
 * - 跨语言：`tests-audit/audit_error_codes.py`（提交门禁）比对 Rust 枚举 ↔ 本联合类型
 */
export type CommandErrorCode =
  | "BOT_DISABLED"
  | "API_KEY_MISSING"
  | "KEYRING_ERROR"
  | "HTTP_START_FAILED"
  | "PORT_IN_USE"
  | "AUTH_MISSING"
  | "AUTH_INVALID"
  | "PAYLOAD_TOO_LARGE"
  | "TASK_NOT_FOUND"
  | "TASK_INVALID_STATE"
  | "INVALID_ARGUMENT"
  | "INVALID_WORKSPACE_LINK_KIND"
  | "DB_ERROR"
  | "IO_ERROR"
  | "UNKNOWN_TOOL"
  | "ATOMIC_TOOL_BLOCKED"
  | "SKILL_LOAD_FAILED"
  | "SKILL_NOT_INSTALLED"
  | "LLM_REQUEST_FAILED"
  | "LLM_API_ERROR"
  | "CONFIRM_TIMEOUT"
  | "CONFIRM_REJECTED"
  | "DOMAIN_RULE"
  | "VC_DISABLED"
  | "VC_UI_AUTOMATION_OFF"
  | "VC_MIC_DENIED"
  | "VC_MODEL_UNAVAILABLE"
  | "VC_BUSY"
  | "VC_HOTKEY_TAKEN"
  | "INTERNAL";

/** 全部 code（顺序与 Rust `CommandErrorCode::ALL` 一致） */
export const ALL_COMMAND_ERROR_CODES: readonly CommandErrorCode[] = [
  "BOT_DISABLED",
  "API_KEY_MISSING",
  "KEYRING_ERROR",
  "HTTP_START_FAILED",
  "PORT_IN_USE",
  "AUTH_MISSING",
  "AUTH_INVALID",
  "PAYLOAD_TOO_LARGE",
  "TASK_NOT_FOUND",
  "TASK_INVALID_STATE",
  "INVALID_ARGUMENT",
  "INVALID_WORKSPACE_LINK_KIND",
  "DB_ERROR",
  "IO_ERROR",
  "UNKNOWN_TOOL",
  "ATOMIC_TOOL_BLOCKED",
  "SKILL_LOAD_FAILED",
  "SKILL_NOT_INSTALLED",
  "LLM_REQUEST_FAILED",
  "LLM_API_ERROR",
  "CONFIRM_TIMEOUT",
  "CONFIRM_REJECTED",
  "DOMAIN_RULE",
  "VC_DISABLED",
  "VC_UI_AUTOMATION_OFF",
  "VC_MIC_DENIED",
  "VC_MODEL_UNAVAILABLE",
  "VC_BUSY",
  "VC_HOTKEY_TAKEN",
  "INTERNAL",
];

/** Tauri 拒绝时拿到的反序列化 CommandError JSON 形状。
 *  code 保持 string：Rust 侧可能比前端更早引入新 code，
 *  `hintForCode` 的 default 分支负责这种「未知 code」的兜底。 */
export interface CommandErrorPayload {
  code: string;
  message: string;
  recoverable: boolean;
}

/** 运行时类型守卫：识别 Rust 端结构化 CommandError */
export function isCommandError(e: unknown): e is CommandErrorPayload {
  return (
    !!e &&
    typeof e === "object" &&
    typeof (e as { code?: unknown }).code === "string" &&
    typeof (e as { message?: unknown }).message === "string" &&
    typeof (e as { recoverable?: unknown }).recoverable === "boolean"
  );
}

/**
 * 按 code 给一个短提示（附加在 message 后），让用户知道下一步该做什么。
 * 没匹配到时返回 null，调用方只用 message。
 */
function hintForCode(code: string): string | null {
  switch (code) {
    case "BOT_DISABLED":
      return "请先到设置页「机器人设置」开启";
    case "API_KEY_MISSING":
      return "请先到设置页填写 API Key";
    case "KEYRING_ERROR":
      return "不可自动重试；请检查系统凭据存储权限或重启应用";
    case "HTTP_START_FAILED":
    case "PORT_IN_USE":
      return "请到设置页更换端口或关闭占用进程";
    case "AUTH_MISSING":
    case "AUTH_INVALID":
      return "请检查 Authorization Bearer token";
    case "PAYLOAD_TOO_LARGE":
      return "请求体过大（>1MB），请减小后重试";
    case "TASK_NOT_FOUND":
      return "该任务可能已被删除，请刷新列表";
    case "TASK_INVALID_STATE":
      return "任务当前状态不允许该操作（执行中/已完成/已归档），请调整后重试";
    case "INVALID_ARGUMENT":
      return "请检查输入参数";
    case "INVALID_WORKSPACE_LINK_KIND":
      return "工作区链接类型不受支持（仅 url/file/folder），请删除后重新添加";
    case "SKILL_LOAD_FAILED":
    case "SKILL_NOT_INSTALLED":
      return "请先到设置页导入对应技能";
    case "UNKNOWN_TOOL":
      return "不可自动重试；请反馈日志（模型行为异常）";
    case "ATOMIC_TOOL_BLOCKED":
      return "原子工具禁止直接调用，需通过 Skill 内部使用";
    case "LLM_REQUEST_FAILED":
      return "请检查网络与 API 配置后重试";
    case "LLM_API_ERROR":
      // 上游状态码定性的错误（余额不足 / 密钥无效 / 模型下线）由后端在 message 里
      // 给出具体下一步；这里的兜底只说「去查配置和账户状态」——说「稍后重试」
      // 会把「充值才能恢复」这类错误引向反复重试。
      return "请检查 API 配置与账户状态后再重试";
    case "CONFIRM_TIMEOUT":
      return "请在 60 秒内确认操作";
    case "CONFIRM_REJECTED":
      return "已取消当前操作";
    case "DOMAIN_RULE":
      // 域规则：message 已带 [domain] 前缀，hint 只给通用下一步
      return "请按提示调整后重试；若反复失败请反馈日志";
    case "VC_DISABLED":
      return "请到设置页「语音操控」打开开关";
    case "VC_UI_AUTOMATION_OFF":
      return "请到设置页「机器人」开启「允许机器人操作桌面界面」";
    case "VC_MIC_DENIED":
      return "请检查系统麦克风权限与输入设备";
    case "VC_MODEL_UNAVAILABLE":
      return "请到设置页「语音操控」下载或重新下载语音模型";
    case "VC_BUSY":
      return "请等当前操作完成后再试";
    case "VC_HOTKEY_TAKEN":
      return "请换一个热键（可能与系统或其他应用冲突）";
    case "DB_ERROR":
    case "IO_ERROR":
      return "不可自动重试；请反馈日志（含操作步骤）";
    case "INTERNAL":
      return "不可自动重试；请反馈日志（含复现步骤）";
    default:
      return null;
  }
}

/**
 * 把 invoke 抛出的 unknown 格式化成 user-friendly 文本（任意类型都能转）：
 * - CommandError → message
 * - Error → message
 * - 字符串 → 自身
 * - 其他对象 → JSON.stringify
 * - null / undefined → ""
 */
export function formatCommandError(e: unknown): string {
  if (e == null) return "";
  if (isCommandError(e)) return e.message;
  if (e instanceof Error) return e.message || e.name || "未知错误";
  if (typeof e === "string") return e;
  try {
    return JSON.stringify(e);
  } catch {
    return String(e);
  }
}

export interface HandleOptions {
  /**
   * 不弹 alert，仅写 console。
   * 用于已有 inline 错误 UI 的位置（如 SettingsPage 面板 setError），
   * 避免双重提示。
   * 默认 false（弹 alert 提示用户）。
   */
  silent?: boolean;
  /**
   * 重试回调：仅当错误 recoverable === true 时生效——
   * 弹 confirm 询问「是否重试」，用户确认后调用本回调重新执行失败的操作。
   * recoverable === false（或调用方未传）时走普通 alert，不调用本回调。
   */
  onRetry?: () => void;
}

/** 应用内错误弹窗的事件名（ErrorDialogHost 监听；window 按 webview 天然隔离） */
export const ERROR_DIALOG_EVENT = "wmessage-error-dialog";

/** 弹窗请求载荷：Host 收到事件后渲染 nm 卡片（图标由 Host 提供，不再用 emoji），
 *  结束时必须调用恰好一次 resolve——retry=true 仅在 retryable 且用户点「重试」。 */
export interface ErrorDialogRequest {
  message: string;
  hint: string | null;
  retryable: boolean;
  resolve: (retry: boolean) => void;
}

/**
 * 请求应用内错误弹窗。返回值 = 是否已有 ErrorDialogHost 接管
 * （Host 对事件 preventDefault 表示接管）：
 * - true：走应用内弹窗（图标化 UI）
 * - false：调用方走原生 alert/confirm 兜底（旧格式；未挂 Host 的窗口 /
 *   非常规宿主——原生弹窗无法富文本，emoji 是兜底路径的视觉语言）
 */
function requestErrorDialog(req: ErrorDialogRequest): boolean {
  if (typeof window === "undefined") return false;
  try {
    const ev = new CustomEvent(ERROR_DIALOG_EVENT, {
      detail: req,
      cancelable: true,
    });
    // dispatchEvent 返回 false 当且仅当有监听者调用了 preventDefault（= 接管）
    return !window.dispatchEvent(ev);
  } catch {
    return false;
  }
}

/**
 * 非 Tauri 宿主（纯浏览器 / 自动化夹具）检测：invoke 全部不可用，
 * boot 期每个调用都会失败——弹窗只会洪水化（自动化挂死根因），
 * 降级为只留 console。Tauri 宿主行为不变（真实用户必须看到弹窗）。
 */
function isTauriHost(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

/**
 * 统一错误处理入口。CommandError → console 打 code + 弹 alert；其他原样。
 *
 * @param e    invoke() 抛出的 unknown
 * @param ctx  调用上下文（command 名 / 函数名），用于 console 前缀
 * @param options.silent  已有 inline UI 时设 true（只 console，不 alert）
 * @param options.onRetry 可恢复错误的重试回调（recoverable=true 时弹 confirm 询问）
 */
export function handleCommandError(
  e: unknown,
  ctx?: string,
  options: HandleOptions = {},
): void {
  const prefix = ctx ? `[${ctx}]` : "[invoke]";
  if (!isTauriHost()) {
    // 非 Tauri 宿主：一律只 console，不弹窗、不重试询问
    console.error(`${prefix} (non-tauri host, popup suppressed)`, e);
    return;
  }
  if (isCommandError(e)) {
    console.error(
      `${prefix} CommandError code=${e.code} recoverable=${e.recoverable}`,
      e,
    );
    if (options.silent) return;
    // 空 message 不弹空 alert——fallback 到 code，code 也空再兜底「未知错误」
    const msg = e.message.trim() ? e.message : e.code || "未知错误";
    const hint = hintForCode(e.code);
    const legacyBody = hint ? `${msg}\n\n💡 ${hint}` : msg;
    // recoverable 驱动 UI：可恢复 + 调用方给了重试回调 → 弹「重试」选择；
    // 不可恢复（或无回调）→ 提示 + hint 引导（hint 已按 code 区分「去设置页」/「反馈日志」）
    const retry = () => {
      try {
        options.onRetry!();
      } catch (retryErr) {
        // 重试回调同步抛错不能逃出错误处理器本身——回收进同一入口
        //（silent：弹窗刚关，不二次弹）
        handleCommandError(retryErr, ctx, { silent: true });
      }
    };
    if (e.recoverable && options.onRetry) {
      // 应用内弹窗优先（批 4：❌/💡/🔁 由 ErrorDialogHost 用 lucide 图标渲染）
      if (
        requestErrorDialog({
          message: msg,
          hint,
          retryable: true,
          resolve: (r) => r && retry(),
        })
      ) {
        return;
      }
      // 兜底：无 Host 的窗口走原生 confirm（errorHandler 不在 React 树内，
      // 没法用 useConfirm hook；这是测不到的回退路径，UI 上几乎不可达）
      if (window.confirm(`❌ ${legacyBody}\n\n🔁 是否重试？`)) retry();
      return;
    }
    if (
      requestErrorDialog({
        message: msg,
        hint,
        retryable: false,
        resolve: () => {},
      })
    ) {
      return;
    }
    window.alert(`❌ ${legacyBody}`);
    return;
  }
  // 非结构化错误（一般是同步抛出的 JS 异常，未被 Rust 端包装）
  const msg = formatCommandError(e);
  console.error(`${prefix} ${msg || "(empty)"}`, e);
  if (options.silent) return;
  // msg 为空也兜底「未知错误」，不弹空 alert、也不静默跳过
  if (
    requestErrorDialog({
      message: msg || "未知错误",
      hint: null,
      retryable: false,
      resolve: () => {},
    })
  ) {
    return;
  }
  window.alert(`❌ ${msg || "未知错误"}`);
}
