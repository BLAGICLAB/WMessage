// SettingsPage 子模块：技能列表 + 状态徽章。
// SkillsPanel：数据目录 skills/<name>/SKILL.md 的导入/删除/打开入口。
// SkillOutcomeBadge：技能最近一次执行结果的颜色 + 图标。

import { useEffect, useState } from "react";
import { useFlashMsg } from "../../lib/useFlashMsg";
import { invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import { FolderInput, FolderOpen, Trash2, Upload } from "lucide-react";
import { handleCommandError, formatCommandError } from "../../lib/errorHandler";
import { useConfirm } from "../../lib/useConfirm";
import { EmptyState } from "../EmptyState";
import { Toggle } from "../Toggle/Toggle";
import type { SkillInfo, SkillOutcome, SkillOutcomeKind } from "./types";

/** Skill 状态徽章颜色 + 图标 */
function SkillOutcomeBadge({ outcome }: { outcome: SkillOutcome }) {
  const map: Record<
    SkillOutcomeKind,
    { color: string; label: string; icon: string }
  > = {
    done: {
      color: "text-emerald-600 bg-emerald-50",
      label: "完成",
      icon: "OK",
    },
    await_user: {
      color: "text-blue-600 bg-blue-50",
      label: "等待确认",
      icon: "PAUSE",
    },
    failed_recoverable: {
      color: "text-amber-600 bg-amber-50",
      label: "可恢复失败",
      icon: "WARN",
    },
    terminated: {
      color: "text-red-600 bg-red-50",
      label: "已终止",
      icon: "STOP",
    },
  };
  const m = map[outcome.kind];
  const tip = [m.label, outcome.reason, outcome.completedSummary]
    .filter(Boolean)
    .join(" | ");
  return (
    <span
      className={`shrink-0 rounded px-1.5 py-0.5 text-xs font-medium ${m.color}`}
      title={tip}
    >
      [{m.icon}] {m.label}
    </span>
  );
}

/** 机器人技能管理：导入/删除/打开目录（技能 = 数据目录 skills/<name>/SKILL.md） */
export function SkillsPanel() {
  const confirm = useConfirm();
  const [skills, setSkills] = useState<SkillInfo[]>([]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [notice, flashNotice] = useFlashMsg(3000);

  const refresh = async () => {
    try {
      setSkills(await invoke<SkillInfo[]>("skills_list"));
    } catch (e) {
      // 自动加载失败：只 console 记 code，inline UI 仍展示 message
      handleCommandError(e, "skills_list", { silent: true });
      setError(formatCommandError(e));
    }
  };

  useEffect(() => {
    // 挂载即刷新已装技能（外部数据同步既有模式）：refresh 链路含 setState，
    // lint 对 effect 内调用按同步路径处理，保既有直写
    // oxlint-disable-next-line react/set-state-in-effect
    refresh();
  }, []);

  const importSkill = async () => {
    if (busy) return;
    setBusy(true);
    setError("");
    try {
      const selected = await open({ multiple: false, directory: true });
      if (typeof selected !== "string") return;
      const name = await invoke<string>("skills_import", { path: selected });
      flashNotice(`技能「${name}」已安装`);
      await refresh();
    } catch (e) {
      handleCommandError(e, "skills_import", { silent: true });
      setError(formatCommandError(e));
    } finally {
      setBusy(false);
    }
  };

  const removeSkill = async (name: string) => {
    if (busy) return;
    if (!(await confirm(`删除技能「${name}」？`))) return;
    setBusy(true);
    setError("");
    try {
      await invoke("skills_delete", { name });
      await refresh();
    } catch (e) {
      handleCommandError(e, "skills_delete", { silent: true });
      setError(formatCommandError(e));
    } finally {
      setBusy(false);
    }
  };

  const openDir = async () => {
    try {
      // Rust 侧 opener 直接打开（便携模式下技能目录在 exe 旁，不在前端
      // opener scope 内；与 open_file_path 同方案）。失败同样可见，不静默吞掉
      await invoke("skills_open_dir");
    } catch (e) {
      handleCommandError(e, "skills_open_dir", { silent: true });
      setError(formatCommandError(e));
    }
  };

  /** 启停开关：写进技能自身 SKILL.md 的 frontmatter enabled 键。
   * 关掉的技能不进机器人清单、也不产意图路由、use_skill 启动即拒。 */
  const toggleEnabled = async (name: string, enabled: boolean) => {
    if (busy) return;
    setBusy(true);
    setError("");
    try {
      await invoke("skills_set_enabled", { name, enabled });
      await refresh();
    } catch (e) {
      handleCommandError(e, "skills_set_enabled", { silent: true });
      setError(formatCommandError(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="nm-card p-5">
      <h2 className="text-lg font-semibold text-[var(--t1)]">机器人技能</h2>
      <p className="mt-1 text-xs text-[var(--t5)]">
        技能 = 一个文件夹（SKILL.md +
        可选脚本）。机器人对话时自动看到技能清单，需要时读取完整文档执行。
        行尾开关关掉后该技能不进清单，模型看不到也调不到
      </p>
      <div className="mt-3 flex items-center gap-2">
        <button
          className="nm-btn px-3 py-1.5 text-xs text-[var(--t3)] inline-flex items-center gap-1 whitespace-nowrap"
          onClick={importSkill}
          disabled={busy}
        >
          {busy ? (
            "导入中…"
          ) : (
            <>
              <Upload size={12} aria-hidden /> 导入技能文件夹
            </>
          )}
        </button>
        <button
          className="nm-btn px-3 py-1.5 text-xs text-[var(--t3)] inline-flex items-center gap-1 whitespace-nowrap"
          onClick={openDir}
        >
          <FolderOpen size={12} aria-hidden /> 打开技能目录
        </button>
        {notice && (
          <span className="text-xs text-[var(--success)]">{notice}</span>
        )}
        {error && <span className="text-xs text-[var(--danger)]">{error}</span>}
      </div>
      {skills.length === 0 ? (
        <EmptyState
          icon={<FolderInput size={18} aria-hidden />}
          title="暂无技能"
          description="点上方「导入技能文件夹」选择含 SKILL.md 的文件夹"
        />
      ) : (
        <div className="mt-3 flex flex-col gap-1.5">
          {skills.map((s) => {
            const isEnabled = s.enabled !== false;
            return (
              <div
                key={s.name}
                className={`flex items-center gap-2 ${
                  isEnabled ? "" : "opacity-60"
                }`}
              >
                <span
                  className={`min-w-0 flex-1 truncate text-xs ${
                    isEnabled ? "text-[var(--t3)]" : "text-[var(--t5)]"
                  }`}
                >
                  <span
                    className={`font-medium ${
                      s.unknownTools?.length
                        ? "text-[var(--danger)]"
                        : isEnabled
                          ? "text-[var(--t2)]"
                          : "text-[var(--t5)]"
                    }`}
                    title={
                      s.unknownTools?.length
                        ? `引用了未内置工具：${s.unknownTools.join("、")}`
                        : undefined
                    }
                  >
                    {s.name}
                  </span>
                  {s.version && (
                    <span className="text-[var(--t5)]"> v{s.version}</span>
                  )}
                  {s.description && (
                    <span className="text-[var(--t5)]"> — {s.description}</span>
                  )}
                  {s.remoteSource && (
                    <span
                      className="text-[var(--t5)] font-mono text-[10px]"
                      title={`远程安装来源：${s.remoteSource}\n内容指纹：${s.contentSha256 ?? "未知"}`}
                    >
                      ← {s.remoteSource}
                    </span>
                  )}
                </span>
                {s.lastOutcome && <SkillOutcomeBadge outcome={s.lastOutcome} />}
                <button
                  className="shrink-0 flex items-center text-[var(--t5)] hover:text-[var(--danger)]"
                  onClick={() => removeSkill(s.name)}
                  disabled={busy}
                  aria-label={`删除技能 ${s.name}`}
                  title="删除技能"
                >
                  <Trash2 size={12} aria-hidden />
                </button>
                {/* 启停开关：拨杆形态，解释文字走悬停 tooltip（按钮后不挂文字） */}
                <Toggle
                  checked={isEnabled}
                  disabled={busy}
                  onChange={(next) => toggleEnabled(s.name, next)}
                  ariaLabel={`启用技能 ${s.name}`}
                  title={
                    isEnabled
                      ? "已启用：技能进机器人清单，模型可按需读取执行"
                      : "已停用：技能不进清单，模型看不到也调不到"
                  }
                  size="sm"
                />
              </div>
            );
          })}
        </div>
      )}
    </div>
  );
}
