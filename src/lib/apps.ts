// 程序模块 Tauri 桥（后端 `crate::apps::commands`）
//
// 入参/出参字段名（camelCase）= 后端 serde camelCase 直出。AI 上架时的
// 入口契约见 `docs/APP-DEV-CONVENTIONS.md`。

import { invoke } from "@tauri-apps/api/core";

/** 程序元数据（与 Rust `db::apps::App` 对应，serde camelCase 直出） */
export interface App {
  id: string;
  name: string;
  description: string;
  icon: string;
  /**
   * 输入声明 JSON 字符串（保持原始 JSON 文本，前端按需 JSON.parse）：
   * - 文件夹模式 `{"kind":"folder"}`（约定 `data/ input/ output/`，无字段）
   * - 表单模式 `{"kind":"form","fields":[{"key","label","type","required","placeholder"}]}`
   */
  inputSchema: string;
  /** `{data_dir}/apps/<id>/` 之下的相对路径（M1 恒为 `app.py`） */
  scriptPath: string;
  manual: string;
  status: "draft" | "enabled" | "archived";
  enabledAt: number | null;
  createdAt: number;
  updatedAt: number;
  /**
   * 声明的单次运行时长上限（秒）；null = 未声明（运行时用内置默认 120s）。
   * 耗时随输入规模增长的程序（转写长录音、装依赖、批处理）必须声明，
   * 否则会在默认时长被中途掐掉。写侧已钳到后端天花板（落盘值 = 生效值）。
   */
  timeoutSecs: number | null;
  /**
   * 运行方式：`batch`（缺省，跑完出结果）或 `session`（长驻进程，按 NDJSON
   * 协议与宿主交互）。老数据/老包缺省一律 `batch`。
   */
  runtime: "batch" | "session";
}

/** 单次运行元数据（与 Rust `db::apps::AppRun` 对应） */
export interface AppRun {
  id: number;
  appId: string;
  startedAt: number;
  finishedAt: number | null;
  durationMs: number | null;
  status: string;
  summary: string | null;
  /** 这次运行走的是哪种运行方式（`batch` / `session`） */
  kind: "batch" | "session";
}

/** 一次运行的结果（runner 直出） */
export interface AppRunResult {
  runId: number;
  appId: string;
  /** 产物目录：`{data_dir}/apps/<id>/output/<run_id>/` */
  outputDir: string;
  /** 哨兵 `##RESULT## {...}` 解析出的结构化对象；无哨兵 = None */
  resultJson: Record<string, unknown> | null;
  /** 哨兵里的 `summary` 字段（无哨兵时 = `resultJson` 序列化）；通知用 */
  summary: string | null;
  stdout: string;
  stderr: string;
  exitCode: number | null;
  truncated: boolean;
  durationMs: number;
}

/** 秒 → 人读时长（整分钟走分钟，否则走秒）。展示用；秒数本身来自后端。 */
export function fmtTimeoutSecs(secs: number): string {
  return secs % 60 === 0 ? `${secs / 60} 分钟` : `${secs} 秒`;
}

/** 程序页 M2 全量视图（草稿 + 已启用，归档不返回），按 updated_at 倒序 */
export function listActiveApps(): Promise<App[]> {
  return invoke<App[]>("apps_list_active");
}

/** 已归档程序（程序页「已归档」视图的数据源） */
export function listArchivedApps(): Promise<App[]> {
  return invoke<App[]>("apps_list_archived");
}

/** 归档：程序页用户动作，bot 工具不受理。脚本、数据、版本快照、运行历史
 *  原地保留，只是不再出现在程序页——所以它是可逆的，不是删除。
 *  重复点幂等。 */
export function archiveApp(id: string): Promise<App> {
  return invoke<App>("apps_archive", { id });
}

/** 恢复归档程序 → 草稿态：回到程序页可试跑，重新上架由用户满意后再定 */
export function unarchiveApp(id: string): Promise<App> {
  return invoke<App>("apps_unarchive", { id });
}

/** 草稿上架（程序页用户动作）：试跑满意后自己点，草稿 → 已启用。
 *  只改生命周期、不产生版本快照；归档程序后端拒绝（先恢复成草稿）。 */
export function publishApp(id: string): Promise<App> {
  return invoke<App>("apps_publish", { id });
}

/** 彻底删除归档程序：库内三张表的行 + 程序目录全部抹掉，**不可逆**。
 *  后端只受理已归档程序——归档视图里那个删除键是唯一入口。
 *  `data/`（AI 预置）、`input/`（你自己放的数据）、`output/`（产物）都在目录内，
 *  一并删除，不留任何东西。 */
export function deleteApp(id: string): Promise<void> {
  return invoke<void>("apps_delete", { id });
}

/** 跑一个 app。
 * - 文件夹模式：`params` = null
 * - 表单模式：`params` = 字段 JSON 串（与 `inputSchema` 的 `fields` 顺序一致）
 * - 超时：不传 = 用程序声明的时长（未声明则 120s）；传值 = 本次运行覆盖声明。
 *   最终值由后端钳到全局天花板 */
export function runApp(
  id: string,
  params: Record<string, unknown> | null,
  timeoutSecs?: number,
): Promise<AppRunResult> {
  return invoke<AppRunResult>("apps_run", {
    args: {
      id,
      params: params ? JSON.stringify(params) : null,
      timeoutSecs: timeoutSecs ?? null,
    },
  });
}

/** 清空程序的 `input/`：条目移入系统回收站（可恢复），目录本身保留。
 *  程序页点「运行」的第一步——本次运行只带这次导入的输入。返回清掉的条目数。 */
export function clearAppInput(id: string): Promise<number> {
  return invoke<number>("apps_clear_input", { id });
}

/** 选本次运行的输入文件（Rust 原生对话框，多选文件；不受理文件夹）。
 *  取消 = 空数组。 */
export function pickInputFiles(): Promise<string[]> {
  return invoke<string[]>("pick_files_dialog", { directory: false });
}

/** 把选中的文件**复制**进程序的 `input/`（原件不动）。返回导入的文件名。
 *  整批预检：重名 / 符号链接 / 非文件任一命中就整批拒绝，不留导了一半的状态。 */
export function importAppInputs(id: string, paths: string[]): Promise<string[]> {
  return invoke<string[]>("apps_import_inputs", { args: { id, paths } });
}

/** 上架。`app.py` 等脚本必须已先落在 `{data_dir}/apps/<id>/` 下；
 *  命令只登记元数据 + 检查脚本可读。
 *  status 推荐传 'enabled'（M1 阶段用，不存在 draft 流程） */
export interface CreateAppArgs {
  id: string;
  name: string;
  description: string;
  icon: string;
  inputSchema: string;
  scriptPath: string;
  manual: string;
  status: "draft" | "enabled" | "archived";
  /** 声明的单次运行时长（秒）；不传/0 = 未声明（运行时用内置默认 120s） */
  timeoutSecs?: number | null;
  /** 运行方式；不传 = batch */
  runtime?: "batch" | "session";
}
export function createApp(args: CreateAppArgs): Promise<App> {
  return invoke<App>("apps_create", { args });
}

/** 最近运行历史（程序页 + 管理面板） */
export function listAppRuns(appId: string, limit = 20): Promise<AppRun[]> {
  return invoke<AppRun[]>("apps_runs_list", { appId, limit });
}

// ── session 会话（声明式 UI / 动作回传 / 取消 / 产物文件）──────────────────

/** 会话 UI 事件名（与 Rust `apps::session::APPS_SESSION_EVENT` 对应） */
export const APPS_SESSION_EVENT = "apps-session";

/** 声明式 UI 节点（后端已按白名单清洗；未知类型由渲染器降级） */
export type SessionUiNode = Record<string, unknown>;

/** 后端推给前端的会话事件 */
export type SessionEvent =
  | { kind: "ui"; appId: string; runId: number; nodes: SessionUiNode[] }
  | { kind: "closed"; appId: string; runId: number; status: string };

/** 会话当前界面快照：每次 `ui` 全量替换，`closed` 置终态 */
export interface SessionUiState {
  runId: number;
  /** 每次 `ui` 事件递增；渲染器以它为 key 重挂载并重置输入值 */
  seq: number;
  nodes: SessionUiNode[];
  ended: boolean;
  /** 终态：ok / failed / timeout / stopped；本地兜底可为 stopped */
  status: string | null;
}

/** 回传用户动作给在途会话：只接受当前 UI 声明过的动作（后端再校验与限额） */
export function sendSessionAction(
  runId: number,
  action: string,
  payload: Record<string, unknown>,
): Promise<void> {
  return invoke<void>("apps_session_action", {
    args: { runId, action, payload },
  });
}

/** 取消在途会话（停止按钮 / 离开程序页）：runId 缺省取消该程序全部活动会话 */
export function cancelSessionRun(appId: string, runId?: number): Promise<number> {
  return invoke<number>("apps_session_cancel", {
    appId,
    runId: runId ?? null,
  });
}

/** 打开会话 `file` 节点指向的产物：路径只能是本次 `output/<runId>/` 内的相对路径 */
export function openAppSessionFile(
  appId: string,
  runId: number,
  path: string,
): Promise<void> {
  return invoke<void>("apps_session_open_file", { appId, runId, path });
}

/** 版本快照元数据（列表行，不含脚本全文） */
export interface AppVersionMeta {
  id: number;
  appId: string;
  version: number;
  name: string;
  icon: string;
  /** create / update / restore */
  source: string;
  createdAt: number;
}

/** 版本快照列表（新→旧） */
export function listAppVersions(appId: string, limit = 100): Promise<AppVersionMeta[]> {
  return invoke<AppVersionMeta[]>("apps_versions_list", { appId, limit });
}

/** 回滚到历史版本：内容整体回旧版，回滚本身记为新版本（可再回滚撤销） */
export function restoreAppVersion(appId: string, version: number): Promise<App> {
  return invoke<App>("apps_version_restore", { appId, version });
}

/** 在系统文件管理器中打开程序的产物目录（output/ 根不存在则先建）。
 *  传 runId 且该次运行目录 output/<runId>/ 存在 → 直达本次产物；
 *  缺省 / null / 该目录不在 → 回落 output/ 根。
 *  返回打开的目录绝对路径 */
export function openAppOutput(
  appId: string,
  runId?: number | null,
): Promise<string> {
  return invoke<string>("apps_open_output", {
    id: appId,
    runId: runId ?? null,
  });
}

// ── 程序包（导出 / 导入）──────────────────────────────────────────────────

/** 包清单里的程序元数据（与 Rust `apps::package::PackagedApp` 对应） */
interface PackagedApp {
  id: string;
  name: string;
  description: string;
  icon: string;
  inputSchema: string;
  scriptPath: string;
  manual: string;
  timeoutSecs: number | null;
  /** 运行方式；老版本导出的包没有该字段，后端按 batch 读入 */
  runtime: "batch" | "session";
  /** 导出时的程序版本号 */
  version: number;
}

interface PackagedFile {
  path: string;
  bytes: number;
  sha256: string;
}

interface PackageDeps {
  /** 需要的 pip 包名 */
  python: string[];
  /** 映射不到已知 pip 包的 import 模块名（本地模块或未登记的包） */
  unknownImports: string[];
  /** false = 依赖扫描没跑成（本机无 Python / 沙箱开关关闭） */
  scanned: boolean;
}

interface AppPackageManifest {
  format: string;
  formatVersion: number;
  exportedAt: number;
  exportedBy: { appVersion: string; platform: string };
  app: PackagedApp;
  includesData: boolean;
  files: PackagedFile[];
  deps: PackageDeps;
}

/** 导出结果（包本身已落盘） */
export interface ExportReport {
  path: string;
  fileName: string;
  version: number;
  includesData: boolean;
  entries: number;
  totalBytes: number;
}

/** 导入预览（第一段：不落任何盘） */
export interface PackagePreview {
  manifest: AppPackageManifest;
  /** 脚本全文——装之前必须看得见要跑的是什么 */
  script: string;
  dataFiles: PackagedFile[];
  totalBytes: number;
  idConflict: boolean;
  suggestedId: string | null;
  deps: PackageDeps;
  missingDeps: string[];
  installHint: string | null;
  pythonAvailable: boolean;
  platformMismatch: boolean;
}

/** 导出程序为 zip 包。`includeData` 默认应由调用方传 false——
 *  data/ 是常驻敏感数据（人员对照表这类），进包必须由用户显式勾选。 */
export function exportAppPackage(
  id: string,
  includeData: boolean,
  targetPath: string,
): Promise<ExportReport> {
  return invoke<ExportReport>("apps_export_package", {
    id,
    includeData,
    targetPath,
  });
}

/** 预览程序包（不落盘） */
export function inspectAppPackage(path: string): Promise<PackagePreview> {
  return invoke<PackagePreview>("apps_inspect_package", { path });
}

/** 导入程序包 → **草稿**（不上架、不自动运行）。
 *  `idOverride` 用于同 id 冲突时的改名导入。 */
export function importAppPackage(
  path: string,
  idOverride?: string | null,
): Promise<App> {
  return invoke<App>("apps_import_package", { path, idOverride: idOverride ?? null });
}

/** 解析 inputSchema JSON 串为对象（解析失败 = null，让 UI 走文件夹模式兜底） */
export function parseInputSchema(
  raw: string,
):
  | { kind: "folder" }
  | { kind: "form"; fields: AppInputField[] }
  | null {
  try {
    const v = JSON.parse(raw) as { kind?: string; fields?: AppInputField[] };
    if (v?.kind === "folder") return { kind: "folder" };
    if (v?.kind === "form" && Array.isArray(v.fields)) {
      return { kind: "form", fields: v.fields };
    }
    return null;
  } catch {
    return null;
  }
}

export interface AppInputField {
  key: string;
  label: string;
  type: "text" | "number" | "date";
  required?: boolean;
  placeholder?: string;
}
