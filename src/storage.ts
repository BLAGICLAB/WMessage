// 任务数据存 SQLite（wmessage.db），行级增量读写
import { invoke } from "@tauri-apps/api/core";
import { handleCommandError } from "./lib/errorHandler";
import type { PeopleEntry, Task } from "./types";

/** 稳定序列化：对象的键按字典序排序后再拼串——键序不同但内容相同的数据必须判等，
 *  否则同一份数据换个来源（DB 读回 / 前端组装）就产生一次性假变更：
 *  多一次落盘 + 无意义推进 updatedAt。
 * 语义对齐 JSON.stringify：对象里的 undefined 值被丢弃，数组里的 undefined 记 null。 */
function stableStringify(value: unknown): string {
  if (value === null || typeof value !== "object") {
    return JSON.stringify(value) ?? "null";
  }
  // 带 toJSON 的（Date 等）按 JSON.stringify 语义走
  if (typeof (value as { toJSON?: unknown }).toJSON === "function") {
    return JSON.stringify(value) ?? "null";
  }
  if (Array.isArray(value)) {
    return `[${value.map(stableStringify).join(",")}]`;
  }
  const obj = value as Record<string, unknown>;
  const keys = Object.keys(obj)
    .filter((k) => obj[k] !== undefined)
    .sort();
  return `{${keys
    .map((k) => `${JSON.stringify(k)}:${stableStringify(obj[k])}`)
    .join(",")}}`;
}

/** 结构相等（用于 diff 行级变更）。expectedUpdatedAt 是写前比对基线（传输元数据，
 *  非内容），不参与比较——否则 state 残留的脏基线会击穿纯排序豁免 / 制造假变更 */
export const taskEq = (a: Task, b: Task) =>
  stableStringify({ ...a, expectedUpdatedAt: undefined }) ===
  stableStringify({ ...b, expectedUpdatedAt: undefined });

/** loadTasksFromDb 结果：区分「读失败」与「空库」——读失败必须显式告警，不得当空库继续 */
export type LoadTasksResult =
  { ok: true; tasks: Task[] } | { ok: false; error: unknown };

/** 全量读取（Rust 侧自动迁移旧 data.json）；失败返回错误载荷，由调用方决定如何展示 */
export async function loadTasksFromDb(): Promise<LoadTasksResult> {
  try {
    const tasks = await invoke<Task[]>("db_load");
    return { ok: true, tasks };
  } catch (e) {
    console.error("[db_load] read failed", e);
    return { ok: false, error: e };
  }
}

/**
 * 行级增量写入（INSERT OR REPLACE）。
 * 写失败不再静默吞错：弹 alert 并把错误抛给调用方——
 * 否则 UI 已更新而磁盘没落，重启后 UI/DB 永久分叉。
 */
export async function upsertTasks(tasks: Task[]): Promise<void> {
  if (!tasks.length) return;
  try {
    await invoke("db_upsert", { tasks });
  } catch (e) {
    handleCommandError(e, "db_upsert");
    throw e;
  }
}

/** 行级删除（失败处理同 upsertTasks：alert + 传播，不静默） */
export async function deleteTaskRows(ids: string[]): Promise<void> {
  if (!ids.length) return;
  try {
    await invoke("db_delete", { ids });
  } catch (e) {
    handleCommandError(e, "db_delete");
    throw e;
  }
}

/** 导出任务卡数据为 JSON 文件（全量：含归档、回收站），返回条数；失败 throw（alert 职责在 caller） */
export async function exportTasksToFile(path: string): Promise<number> {
  return await invoke<number>("tasks_export", { path });
}

/** 从 JSON 文件导入任务卡数据：按 id 合并，同 id 保留最后修改更晚的。返回写入条数；失败 throw */
export async function importTasksFromFile(path: string): Promise<number> {
  return await invoke<number>("tasks_import", { path });
}

/** 成员注册表（任务图谱设计 §1.2）：归属人 chips / 图例数据源；失败 throw */
export async function loadPeople(): Promise<PeopleEntry[]> {
  return await invoke<PeopleEntry[]>("people_list");
}

/** 按 order 稳定排序（旧数据无 order 时保持原相对顺序） */
export const sortByOrder = (tasks: Task[]) =>
  [...tasks].sort((a, b) => (a.order ?? 0) - (b.order ?? 0));

/**
 * 行级 diff + 打修改时间戳（mutate 写路径与外部批量写共用）。
 * upserts = 新增/变化行，deletes = 消失行 id；变化行打 updatedAt=now。
 * 纯排序变更（除 order 外无字段差异）保留原 updatedAt——
 * 否则拖拽排序把被重排行的 updatedAt 全刷成 now，多客户端按 updatedAt 合并时
 * 排序写互相覆盖，顺序来回乱跳。
 * 不就地突变 caller 的 next 对象：upserts 全是新建副本（React state 引用相等假设不破坏）。
 */
export function diffTaskRows(
  prev: Task[],
  next: Task[],
  now: number,
): { upserts: Task[]; deletes: string[] } {
  const prevMap = new Map(prev.map((t) => [t.id, t]));
  const upserts: Task[] = [];
  for (const t of next) {
    const p = prevMap.get(t.id);
    if (p && taskEq(p, t)) continue;
    // 纯 order 变更：不刷新 updatedAt（新任务 p 为 undefined，照常打戳）；
    // 纯排序也带基线——排序写若撞上他端内容修改同样拒写，不用旧行整行压过去
    if (p && taskEq({ ...p, order: t.order }, t)) {
      upserts.push({ ...t, expectedUpdatedAt: p.updatedAt });
      continue;
    }
    // RMW 写回基线 = 快照行 updatedAt；新任务（无 prev）不带基线。
    // 基线字段不参与「是否变化」比较（taskEq 已剔除），否则纯排序豁免会被脏基线击穿。
    // 新行兜底打创建时间（createdAt 只在创建时写一次，后端 UPDATE 不覆盖该列——
    // 此处防「未来新增入口忘打戳」，已有显式 createdAt 的以显式值为准）
    upserts.push({
      ...t,
      createdAt: t.createdAt ?? (p ? undefined : now),
      updatedAt: now,
      expectedUpdatedAt: p?.updatedAt,
    });
  }
  const nextIds = new Set(next.map((t) => t.id));
  const deletes = prev.filter((t) => !nextIds.has(t.id)).map((t) => t.id);
  return { upserts, deletes };
}

// 工作区（静态链接）
import type { WorkspaceItem } from "./types";

/** loadWorkspaceFromDb 结果：区分「读失败」与「空库」（对齐 loadTasksFromDb 的判别式契约） */
export type LoadWorkspaceResult =
  { ok: true; items: WorkspaceItem[] } | { ok: false; error: unknown };

/** 全量读取工作区条目；失败返回错误载荷（不再静默返 [] 冒充空库） */
export async function loadWorkspaceFromDb(): Promise<LoadWorkspaceResult> {
  try {
    return { ok: true, items: await invoke<WorkspaceItem[]>("workspace_load") };
  } catch (e) {
    handleCommandError(e, "workspace_load", { silent: true });
    return { ok: false, error: e };
  }
}

/** 行级增量写入工作区条目（失败处理同 upsertTasks：alert + 传播，不静默） */
export async function upsertWorkspaceItems(
  items: WorkspaceItem[],
): Promise<void> {
  if (!items.length) return;
  try {
    await invoke("workspace_upsert", { items });
  } catch (e) {
    handleCommandError(e, "workspace_upsert");
    throw e;
  }
}

/** 行级删除工作区条目（失败处理同 upsertTasks：alert + 传播，不静默） */
export async function deleteWorkspaceRows(ids: string[]): Promise<void> {
  if (!ids.length) return;
  try {
    await invoke("workspace_delete", { ids });
  } catch (e) {
    handleCommandError(e, "workspace_delete");
    throw e;
  }
}

/** 导出工作区链接数据为 JSON 文件（全量 WorkspaceItem），返回条数；失败 throw */
export async function exportWorkspaceToFile(path: string): Promise<number> {
  return await invoke<number>("workspace_export", { path });
}

/** 从 JSON 文件导入工作区链接数据：按 id 合并，同 id 保留 updatedAt 更晚的。返回写入条数；失败 throw */
export async function importWorkspaceFromFile(path: string): Promise<number> {
  return await invoke<number>("workspace_import", { path });
}

/**
 * 给指定条目分配插入位 order：取新位置左右邻居的中点；
 * 边界取邻居 ±1；间隙耗尽（浮点精度）时全量整数重排。
 * 只有被拖条目生成新对象，配合 taskEq 只落盘变化行。
 * 任务卡与工作区条目共用（只需 id + order 字段）。
 */
export function assignInsertOrder<T extends { id: string; order?: number }>(
  arr: T[],
  activeId: string,
): T[] {
  const idx = arr.findIndex((t) => t.id === activeId);
  if (idx === -1) return arr;
  const lo = idx > 0 ? arr[idx - 1].order : undefined;
  const hi = idx < arr.length - 1 ? arr[idx + 1].order : undefined;
  let order: number | null = null;
  if (lo !== undefined && hi !== undefined) {
    if (hi - lo > 1e-9) order = (lo + hi) / 2;
    // 浮点耗尽全量整数重排：order 未变的条目保留原引用（对齐上方 docstring），
    // 内容未变的行 React 引用稳定、taskEq 内容相等直接豁免，不产生多余落盘
    else return arr.map((t, i) => (t.order === i ? t : { ...t, order: i }));
  } else if (lo !== undefined) {
    order = lo + 1;
  } else if (hi !== undefined) {
    order = hi - 1;
  } else {
    order = 0;
  }
  return arr.map((t, i) => (i === idx ? { ...t, order } : t));
}

// ── 整库备份与恢复 ────────────────────────────────────────────────────────

/** 备份预览（db/backup.rs BackupPreview 的前端形态） */
export type DbBackupPreview = {
  exportedAt: number;
  appVersion: string;
  platform: string;
  schemaVersion: number;
  schemaVersionMatches: boolean;
  dbBytes: number;
  dbSha256: string;
  integrity: string;
  tables: { name: string; rows: number }[];
  coverage: { key: string; label: string; included: boolean; note: string }[];
  secretsReentry: { slot: string; label: string; configured: boolean }[];
  restartRequired: boolean;
};

/** 备份结果报告 */
export type DbBackupReport = {
  path: string;
  fileName: string;
  entries: number;
  totalBytes: number;
  tableKinds: number;
  tablesTotalRows: number;
  secretsConfigured: number;
  secretsTotal: number;
};

/** 整库备份：在线快照打 zip 到选定路径 */
export async function backupDbToFile(path: string): Promise<DbBackupReport> {
  return await invoke("db_backup", { targetPath: path });
}

/** 整库备份预览（不落任何盘） */
export async function inspectDbBackup(path: string): Promise<DbBackupPreview> {
  return await invoke("db_inspect_backup", { path });
}

/** 整库恢复暂存（重启后生效） */
export async function restoreDbFromFile(
  path: string,
): Promise<{ staged: boolean; restartRequired: boolean; dbBytes: number }> {
  return await invoke("db_restore", { path });
}

/** 在系统文件管理器里打开数据目录 */
export async function openDataDir(): Promise<string> {
  return await invoke<string>("db_open_data_dir");
}

/** 聊天记录导出（全部会话 + 消息，JSON 文件） */
export async function exportChatToFile(path: string): Promise<number> {
  return await invoke<number>("bot_history_export", { targetPath: path });
}

/** 定时作业与提醒导出（jobs + reminders，JSON 文件） */
export async function exportJobsToFile(path: string): Promise<number> {
  return await invoke<number>("scheduled_jobs_export", { targetPath: path });
}

/** 数据目录占用单项 */
export type DiskUsageEntry = {
  key: string;
  label: string;
  bytes: number;
};

/** 数据目录占用报告（库/产物/程序/溢出/快照，只读展示） */
export async function diskUsage(): Promise<DiskUsageEntry[]> {
  return await invoke<DiskUsageEntry[]>("disk_usage_report");
}
