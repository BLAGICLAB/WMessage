/** 设置页「数据管理」的整库备份与恢复卡。
 *
 * 备份 = 在线快照打 zip（manifest 含表行数 / 覆盖面已含未含标注 / 密钥需重录
 * 清单）；恢复 = 预览 → 确认 → 暂存，重启应用后启动顶端原子替换生效。
 * 恢复生效必须重启：进程内多连接无法安全热替换库文件（旧连接继续写旧
 * inode，新库收不到写入必然分叉）。
 */
import { useEffect, useState } from "react";
import { open, save } from "@tauri-apps/plugin-dialog";
import { DatabaseBackup, Upload, X } from "lucide-react";
import { Modal } from "../../ui/Modal";
import { formatCommandError } from "../../lib/errorHandler";
import {
  backupDbToFile,
  diskUsage,
  exportChatToFile,
  exportJobsToFile,
  inspectDbBackup,
  openDataDir,
  restoreDbFromFile,
  type DbBackupPreview,
  type DiskUsageEntry,
} from "../../storage";

function fmtBytes(n: number): string {
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(1)} KB`;
  return `${(n / 1024 / 1024).toFixed(1)} MB`;
}

function pad2(n: number): string {
  return String(n).padStart(2, "0");
}

function dayStamp(): string {
  const d = new Date();
  return `${d.getFullYear()}${pad2(d.getMonth() + 1)}${pad2(d.getDate())}`;
}

function fmtTime(ms: number): string {
  const d = new Date(ms);
  return `${d.getFullYear()}-${pad2(d.getMonth() + 1)}-${pad2(d.getDate())} ${pad2(d.getHours())}:${pad2(d.getMinutes())}`;
}

export function DbBackupPanel() {
  const [busy, setBusy] = useState<"backup" | "restore" | null>(null);
  const [preview, setPreview] = useState<DbBackupPreview | null>(null);
  const [restorePath, setRestorePath] = useState<string | null>(null);
  const [msg, setMsg] = useState<string | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const [usage, setUsage] = useState<DiskUsageEntry[]>([]);

  // 占用只读展示：挂载拉一次（数字是快照，不为它做轮询——量级感知足够）
  useEffect(() => {
    let alive = true;
    Promise.resolve(diskUsage())
      .then((rows) => {
        if (alive) setUsage(Array.isArray(rows) ? rows : []);
      })
      .catch(() => {});
    return () => {
      alive = false;
    };
  }, []);

  const runJsonExport = async (
    label: string,
    stem: string,
    transfer: (path: string) => Promise<number>,
  ) => {
    setErr(null);
    setMsg(null);
    try {
      const target = await save({
        defaultPath: `${stem}-${dayStamp()}.json`,
        filters: [{ name: "JSON", extensions: ["json"] }],
      });
      if (typeof target !== "string") return; // 用户取消
      const count = await transfer(target);
      setMsg(`${label}完成：共 ${count} 条记录`);
    } catch (e) {
      setErr(formatCommandError(e));
    }
  };

  const runBackup = async () => {
    setErr(null);
    setMsg(null);
    setBusy("backup");
    try {
      const target = await save({
        defaultPath: `wmessage-backup-${dayStamp()}.zip`,
        filters: [{ name: "整库备份", extensions: ["zip"] }],
      });
      if (typeof target !== "string") return; // 用户取消
      const r = await backupDbToFile(target);
      setMsg(
        `备份完成：${r.tableKinds} 张表共 ${r.tablesTotalRows} 行、${fmtBytes(r.totalBytes)}。` +
          `密钥不在包内（${r.secretsConfigured}/${r.secretsTotal} 项在场），换机按 manifest 需重录清单重录。`,
      );
    } catch (e) {
      setErr(formatCommandError(e));
    } finally {
      setBusy(null);
    }
  };

  const startRestore = async () => {
    setErr(null);
    setMsg(null);
    try {
      const picked = await open({
        multiple: false,
        directory: false,
        filters: [{ name: "整库备份", extensions: ["zip"] }],
      });
      if (typeof picked !== "string") return; // 用户取消
      setBusy("restore");
      const p = await inspectDbBackup(picked);
      setRestorePath(picked);
      setPreview(p);
    } catch (e) {
      setErr(formatCommandError(e));
    } finally {
      setBusy(null);
    }
  };

  const confirmRestore = async () => {
    if (!restorePath) return;
    setBusy("restore");
    try {
      await restoreDbFromFile(restorePath);
      setMsg(
        "恢复已暂存：重启应用后生效（旧库保底在数据目录 wmessage.db.pre-restore）。重启前产生的新数据不在恢复结果里。",
      );
    } catch (e) {
      setErr(formatCommandError(e));
    } finally {
      setPreview(null);
      setRestorePath(null);
      setBusy(null);
    }
  };

  return (
    <div className="nm-card p-5">
      <h2 className="text-lg font-semibold text-[var(--t1)]">数据备份与导出</h2>
      <p className="mt-1 text-xs leading-relaxed text-[var(--t5)]">
        把整个数据库（任务卡/聊天/定时作业/提醒/子 agent/通知/程序/执行痕迹等全部表）打成一个
        zip。设置与密钥不在包内——manifest
        逐项标注覆盖面与需重录密钥清单，换机照单补齐。
      </p>
      <div className="mt-4 space-y-3">
        <div className="flex items-center justify-between gap-4">
          <div className="min-w-0">
            <p className="text-sm font-medium text-[var(--t2)]">导出整库备份</p>
            <p className="mt-1 text-xs text-[var(--t5)]">
              在线一致性快照，正在使用的状态下也能安全导出
            </p>
          </div>
          <button
            className={`btn-sm-action shrink-0 ${busy === "backup" ? "nm-inset" : "nm-outset"}`}
            onClick={() => void runBackup()}
            disabled={busy !== null}
          >
            {busy === "backup" ? (
              "备份中…"
            ) : (
              <>
                <DatabaseBackup size={12} aria-hidden /> 备份
              </>
            )}
          </button>
        </div>
        <div className="flex items-center justify-between gap-4 border-t border-[var(--edge)] pt-3">
          <div className="min-w-0">
            <p className="text-sm font-medium text-[var(--t2)]">恢复整库备份</p>
            <p className="mt-1 text-xs text-[var(--t5)]">
              预览确认后暂存，重启应用生效；当前数据先让位成单代保底
            </p>
          </div>
          <button
            className={`btn-sm-action shrink-0 ${busy === "restore" ? "nm-inset" : "nm-outset"}`}
            onClick={() => void startRestore()}
            disabled={busy !== null}
          >
            {busy === "restore" ? (
              "处理中…"
            ) : (
              <>
                <Upload size={12} aria-hidden /> 恢复
              </>
            )}
          </button>
        </div>
        {msg && <p className="text-xs text-[var(--t4)]">{msg}</p>}
        {err && <p className="text-xs text-[var(--danger)]">{err}</p>}
        <div className="flex items-center justify-between gap-4 border-t border-[var(--edge)] pt-3">
          <div className="min-w-0">
            <p className="text-sm font-medium text-[var(--t2)]">导出聊天记录</p>
            <p className="mt-1 text-xs text-[var(--t5)]">
              全部会话与消息导出为 JSON 文件（含思考/工具段原文）
            </p>
          </div>
          <button
            className="btn-sm-action shrink-0 nm-outset"
            disabled={busy !== null}
            onClick={() => void runJsonExport("聊天记录导出", "wmessage-chat", exportChatToFile)}
          >
            导出
          </button>
        </div>
        <div className="flex items-center justify-between gap-4 border-t border-[var(--edge)] pt-3">
          <div className="min-w-0">
            <p className="text-sm font-medium text-[var(--t2)]">导出定时作业与提醒</p>
            <p className="mt-1 text-xs text-[var(--t5)]">
              全部定时作业与提醒导出为 JSON 文件
            </p>
          </div>
          <button
            className="btn-sm-action shrink-0 nm-outset"
            disabled={busy !== null}
            onClick={() =>
              void runJsonExport("作业导出", "wmessage-jobs", exportJobsToFile)
            }
          >
            导出
          </button>
        </div>
        <div className="flex items-center justify-between gap-4 border-t border-[var(--edge)] pt-3">
          <div className="min-w-0">
            <p className="text-sm font-medium text-[var(--t2)]">数据目录</p>
            <p className="mt-1 text-xs text-[var(--t5)]">
              数据库与配置都落在这里；怀疑「打开了错误的库」时先来这核对
            </p>
          </div>
          <button
            className="btn-sm-action shrink-0 nm-outset"
            onClick={() => void openDataDir().catch((e) => setErr(formatCommandError(e)))}
          >
            打开
          </button>
        </div>
        {usage.length > 0 && (
          <div className="border-t border-[var(--edge)] pt-3">
            <p className="text-xs text-[var(--t5)]">磁盘占用（打开面板时快照）</p>
            <div className="mt-1.5 space-y-0.5">
              {usage.map((u) => (
                <p key={u.key} className="text-[11px] text-[var(--t3)]">
                  {u.label} · {fmtBytes(u.bytes)}
                </p>
              ))}
            </div>
          </div>
        )}
      </div>
      {preview && (
        <RestorePreviewModal
          preview={preview}
          busy={busy === "restore"}
          onClose={() => {
            setPreview(null);
            setRestorePath(null);
          }}
          onConfirm={() => void confirmRestore()}
        />
      )}
    </div>
  );
}

function RestorePreviewModal({
  preview,
  busy,
  onClose,
  onConfirm,
}: {
  preview: DbBackupPreview;
  busy: boolean;
  onClose: () => void;
  onConfirm: () => void;
}) {
  const configured = preview.secretsReentry.filter((s) => s.configured).length;
  return (
    <Modal
      closeOnEsc
      onClose={onClose}
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/40 p-6"
    >
      <div
        className="nm-card flex max-h-[85vh] w-full max-w-xl flex-col gap-3 p-5"
        role="dialog"
        aria-modal="true"
        aria-label="恢复整库备份"
      >
        <div className="flex items-center">
          <p className="text-sm font-semibold text-[var(--t1)]">恢复整库备份</p>
          <span className="flex-1" />
          <button
            type="button"
            className="nm-icon-btn h-6 w-6"
            aria-label="关闭"
            onClick={onClose}
          >
            <X size={14} aria-hidden />
          </button>
        </div>
        <p className="text-xs leading-relaxed text-[var(--t3)]">
          {fmtTime(preview.exportedAt)} 由 wmessage {preview.appVersion}（
          {preview.platform}）导出，库 {fmtBytes(preview.dbBytes)}、完整性{" "}
          {preview.integrity === "quick_check:ok" ? "正常" : "异常！"}。
        </p>
        {!preview.schemaVersionMatches && (
          <p className="text-xs text-[var(--danger)]">
            备份的 schema 版本（{preview.schemaVersion}）与当前程序不一致：
            旧版备份恢复进新版程序会按幂等 DDL 补齐，新版备份恢复进旧版程序可能
            字段错位，谨慎确认来源版本。
          </p>
        )}
        <div className="max-h-36 overflow-y-auto rounded-[var(--r-sm)] nm-inset p-2">
          {preview.tables.map((t) => (
            <p key={t.name} className="font-mono text-[11px] text-[var(--t3)]">
              {t.name} · {t.rows} 行
</p>
          ))}
        </div>
        <div className="max-h-32 overflow-y-auto space-y-1">
          {preview.coverage.map((c) => (
            <p key={c.key} className="text-[11px] text-[var(--t3)]">
              {c.included ? "✓" : "✗"} {c.label}
              {c.note && !c.included ? `（${c.note}）` : ""}
            </p>
            ))}
        </div>
        <p className="text-xs text-[var(--t3)]">
          密钥不在包内：需重录 {preview.secretsReentry.length} 项（其中 {configured}{" "}
          项当时在场）。恢复确认后重启应用生效。
        </p>
        <div className="flex justify-end gap-2 pt-1">
          <button
            type="button"
            className="btn-sm-action nm-outset"
            onClick={onClose}
            disabled={busy}
          >
            取消
          </button>
          <button
            type="button"
            className="btn-sm-action nm-outset text-[var(--danger)]"
            onClick={onConfirm}
            disabled={busy}
          >
            {busy ? "暂存中…" : "确认恢复（重启生效）"}
          </button>
        </div>
      </div>
    </Modal>
  );
}
