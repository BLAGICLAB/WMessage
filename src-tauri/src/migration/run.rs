//! 迁移引擎 + 后台轮询线程。
//!
//! 核心入口 `run_migration`：持 RAII 防重入 + 调 `run_migration_inner`。
//! `spawn_polling`：每 10min 跑一轮；启动时 replay journal 修复 DB。

use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use tauri::AppHandle;

use crate::db;
use crate::error::CommandError;

use super::journal::{journal_cleared, journal_committed, journal_find_pending, journal_pending};
use super::ops::{
    emit_upserts, filename_matches, log_line, move_entry, move_remove_permanently_failed,
    path_inside, resolve_archive_dir_checked, verify_dir_under, MigrationGuard,
    MAX_MOVE_REMOVE_FAILURES,
};
use super::recovery::{decide_src_missing, journal_replay_pending, SrcMissingAction};
use super::rules::load_rules;
use super::sources::load_sources;
use super::types::MigrationReport;

pub(crate) const POLL_INTERVAL_SECS: u64 = 600;

/// 核心迁移：返回报告。silent 模式（轮询）不向 UI 抛错。
/// replay 前守卫等待上限（次数 × 步长 = 5min）：RUNNING 卡死时跳过本轮 replay
const GUARD_WAIT_ATTEMPTS: u32 = 60;
const GUARD_WAIT_STEP_SECS: u64 = 5;

pub fn run_migration(app: &AppHandle) -> Result<MigrationReport, CommandError> {
    let _guard = MigrationGuard::acquire()?;
    run_migration_inner(app)
}

/// 源文件不存在时的对账结果（RepairMove 就地修复绑定 / Unbind 解绑）
enum ReconcileOutcome {
    Repaired,
    Unbound,
}

/// 源文件不存在的对账上下文：集中持有本任务处理循环里要改写的跨分支状态，
/// 避免把多个可变引用平铺成函数参数。
struct ReconcileCtx<'a> {
    app: &'a AppHandle,
    jconn: &'a rusqlite::Connection,
    task_id: &'a str,
    /// 当前绑定项：RepairMove 改写 path 后放回 new_files；Unbind 直接丢弃解绑
    file: db::TaskFile,
    new_files: &'a mut Vec<db::TaskFile>,
    journals_commit_after_batch: &'a mut Vec<i64>,
    report: &'a mut MigrationReport,
    task_changed: &'a mut bool,
    /// delete 分支的解除绑定文案不带源路径后缀（保持既有文案）
    unbind_with_src: bool,
}

impl ReconcileCtx<'_> {
    fn reconcile_missing_src(
        self,
        name: &str,
        src: &std::path::Path,
        src_str: &str,
    ) -> Result<ReconcileOutcome, String> {
        // 源不存在时先对账 journal——「上一轮 move 成功但落库失败」
        // 时 journal 仍 pending 且 dst 存在，此时应就地修复绑定到 dst，而非解绑
        // （旧逻辑直接解绑 → 附件链接丢失一整个会话周期，要等重启 replay 才恢复）。
        let pending = journal_find_pending(self.jconn, self.task_id, src)?;
        let dst_exists = pending
            .as_ref()
            .and_then(|e| e.dst.as_ref())
            .map(|d| PathBuf::from(d).exists())
            .unwrap_or(false);
        match decide_src_missing(pending, dst_exists) {
            SrcMissingAction::RepairMove { dst, journal_id } => {
                let mut file = self.file;
                file.path = dst.clone();
                let new_files = self.new_files;
                let journals_commit = self.journals_commit_after_batch;
                let report = self.report;
                let task_changed = self.task_changed;
                let app = self.app;
                new_files.push(file);
                *task_changed = true;
                journals_commit.push(journal_id);
                report.moved += 1;
                let line = format!(
                    "修复绑定「{name}」→ {dst}（上轮 move 落库失败，journal={journal_id} 对账恢复）"
                );
                report.log.push(line.clone());
                log_line(app, &line);
                Ok(ReconcileOutcome::Repaired)
            }
            SrcMissingAction::Unbind { commit_journal } => {
                // 确认解绑：无 pending（用户外部删除/文件本就不存在），
                // 或 pending 为 delete（解绑本就是其终态）/ move 但 dst 也丢失。
                // 不回收 file：仅从绑定列表移除该文件，其余绑定不动。
                *self.task_changed = true;
                if let Some(id) = commit_journal {
                    self.journals_commit_after_batch.push(id);
                }
                self.report.skipped += 1;
                let line = if self.unbind_with_src {
                    format!("解除绑定「{name}」：源文件已不存在（{src_str}）")
                } else {
                    format!("解除绑定「{name}」：源文件已不存在")
                };
                self.report.log.push(line.clone());
                log_line(self.app, &line);
                Ok(ReconcileOutcome::Unbound)
            }
        }
    }
}

#[allow(clippy::too_many_lines)]
fn run_migration_inner(app: &AppHandle) -> Result<MigrationReport, CommandError> {
    // db_load/db_upsert 改 async 了；run_migration_inner 在 spawn_polling 的 std::thread
    // 或 spawn_blocking(migration_run) 线程里跑，不在 tokio runtime 上 → 用 block_on 桥接。
    let mut report = MigrationReport {
        ts: db::now_ms(),
        ..Default::default()
    };
    // 规则不可读（损坏/权限）→ 本轮迁移中止：绝不以空规则执行任何 move/delete。
    // 本调用点保持 CommandError 结构化直传（IoError/DomainRule 不塌回 Internal）；
    // 函数内 DB 类错误维持既有 String/Internal 口径，全量改造属独立批不做
    let rules = load_rules(app)?;
    // 来源表不可读（损坏/权限）→ 本轮中止：与规则表同口径，绝不以空源表执行任何搬移
    let sources = load_sources(app)?;
    let tasks = tauri::async_runtime::block_on(async { db::db_load(app.clone()).await })
        .map_err(|e| e.to_string())?;
    // 归档阈值随设置走（数据管理 → 任务卡归档时间，默认 7 天钳 1..=365）：
    // 本轮扫描开始时读一次，单轮内一致
    let archive_after_ms = crate::bot::archive_after_days(app) as i64 * 24 * 60 * 60 * 1000;
    // 本轮所有 journal 读写复用同一条连接（原来每次 journal 调用各 open_db 一次，
    // 迁一个文件付 3 次全套 schema 检查）；journal 写由 journal_* 内部持 DB_WRITE_LOCK 串行。
    let jconn = db::open_db(app).map_err(|e| e.to_string())?;
    let now = db::now_ms();
    let mut changed: Vec<db::Task> = vec![];
    // 解绑时确认关闭的 pending journal id——在 changed 批量落盘成功后统一提交，
    // 避免「journal 已提交但解绑未落盘」对账空洞。
    let mut journals_commit_after_batch: Vec<i64> = vec![];

    // 阶段一：完成满归档天数且未归档的任务 → 归档（兜底：主窗口关闭时也照常到期）
    let mut due: Vec<db::Task> = vec![];
    for t in tasks.iter() {
        if t.deleted_at.is_some()
            || t.archived == Some(true)
            || t.column != crate::db::TaskStatus::Done
        {
            continue;
        }
        if let Some(completed) = t.completed_at {
            if completed > 0 && now - completed >= archive_after_ms {
                let mut nt = t.clone();
                nt.expected_updated_at = t.updated_at; // T1-1：RMW 基线 = 快照 updated_at
                nt.archived = Some(true);
                nt.updated_at = Some(now);
                due.push(nt);
            }
        }
    }
    if !due.is_empty() {
        tauri::async_runtime::block_on(async { db::db_upsert(app.clone(), due.clone()).await })
            .map_err(|e| e.to_string())?;
        // 归档即刻落盘（后续阶段出错也不回退归档）；阶段二对 due 克隆的
        // RMW 基线直接用 due.updated_at（= 刚写入的库内现值）
        report.archived = due.len();
        let line = format!("归档到期任务 {n} 个", n = due.len());
        report.log.push(line.clone());
        log_line(app, &line);
        emit_upserts(app, &due);
    }

    // 阶段二：对已归档任务按规则迁移绑定文件——存量归档任务 + 本轮刚归档的 due
    // （归档与迁移同轮完成，不等下一个轮询周期）。due 任务在存量快照中尚未标记
    // 归档，两段遍历天然不重叠。每个绑定文件独立按文件名匹配规则（多文件任务
    // 的各文件可命中不同规则/目录），逐文件处理后整卡一次性落盘。
    for t in tasks.iter().chain(due.iter()) {
        if t.archived != Some(true) || t.deleted_at.is_some() {
            continue; // 保护：非归档/回收站任务一律不动
        }
        let mut new_files: Vec<db::TaskFile> = Vec::new();
        let mut task_changed = false;
        for mut f in t.effective_files() {
            let src_str = f.path.clone();
            let src = PathBuf::from(&src_str);
            let Some(name) = src.file_name().map(|s| s.to_string_lossy().to_string()) else {
                report.skipped += 1;
                let line = format!("跳过「{}」：路径无文件名", t.title);
                report.log.push(line.clone());
                log_line(app, &line);
                new_files.push(f);
                continue;
            };
            // 规则顺序即优先级：该文件命中的第一条
            let Some(rule) = rules
                .rules
                .iter()
                .find(|r| r.enabled && filename_matches(&name, r))
            else {
                new_files.push(f); // 无命中规则：不动，也不记噪音日志
                continue;
            };

            match rule.action.as_str() {
                "move" => {
                    // 规则归档基准跟源地盘走：绑定文件落在哪个启用源内就用该源的
                    // 归档根，都不在 → 桌面（任意地址绑定物的兜底归位）
                    let base = match super::sources::resolve_rule_base(app, &src, &sources) {
                        Ok(b) => b,
                        Err(e) => {
                            report.skipped += 1;
                            let line = format!("跳过「{name}」：{e}");
                            report.log.push(line.clone());
                            log_line(app, &line);
                            new_files.push(f);
                            continue;
                        }
                    };
                    let target = match resolve_archive_dir_checked(&base, &rule.archive_dir) {
                        Ok(t) => t,
                        Err(e) => {
                            report.skipped += 1;
                            let line = format!("跳过「{name}」：{e}");
                            report.log.push(line.clone());
                            log_line(app, &line);
                            new_files.push(f);
                            continue;
                        }
                    };
                    let (dir, anchor) = (target.dir, target.anchor);
                    if let Err(e) = fs::create_dir_all(&dir) {
                        report.skipped += 1;
                        let line = format!("跳过「{name}」：创建归档目录失败：{e}");
                        report.log.push(line.clone());
                        log_line(app, &line);
                        new_files.push(f);
                        continue;
                    }
                    // 落地后复验：关闭 resolve→create 之间祖先被换成符号链接的窗口
                    // （canonicalize 终态目录比对锚点前缀；残余窗缩至 create→verify 间，
                    // 文件系统原语限制归既有 follow-up）
                    if let Err(e) = verify_dir_under(&anchor, &dir) {
                        report.skipped += 1;
                        let line = format!("跳过「{name}」：{e}");
                        report.log.push(line.clone());
                        log_line(app, &line);
                        new_files.push(f);
                        continue;
                    }
                    if !src.exists() {
                        ReconcileCtx {
                            app,
                            jconn: &jconn,
                            task_id: &t.id,
                            file: f,
                            new_files: &mut new_files,
                            journals_commit_after_batch: &mut journals_commit_after_batch,
                            report: &mut report,
                            task_changed: &mut task_changed,
                            unbind_with_src: true,
                        }
                        .reconcile_missing_src(&name, &src, &src_str)
                        .map_err(CommandError::Internal)?;
                        continue;
                    }
                    // 自搬防线：绑定已落在归档目录内 = 上轮已归档完成，而规则按文件名
                    // 匹配对已归档文件永远命中——不挡则每轮 claim_dst_name 递增 "(n)"
                    // 后缀在归档目录内自我改名（文件名逐轮膨胀，DB/UI 每轮空转）。
                    // 静默跳过：该命中此后每轮复现，记日志即 10min 刷屏。
                    if path_inside(&src, &dir) {
                        new_files.push(f);
                        continue;
                    }
                    // 跨卷 copy 成功但 remove 持续失败（Windows 占用）的 src 永久跳过，
                    // 不再每轮生成新冲突名再 copy（归档目录不累积副本）。首次越阈时已记 ERROR，
                    // 后续轮静默跳过（10min/轮不刷屏）。
                    if move_remove_permanently_failed(&src_str) {
                        report.skipped += 1;
                        new_files.push(f);
                        continue;
                    }
                    // 选定后落盘前复检（TOCTOU）——并发任务抢占同名时递增后缀重选
                    let Some(dst) = super::ops::claim_dst_name(&dir, &name) else {
                        report.skipped += 1;
                        let line =
                            format!("跳过「{name}」：目标目录同名冲突过多（不覆盖、不删除）");
                        report.log.push(line.clone());
                        log_line(app, &line);
                        new_files.push(f);
                        continue;
                    };
                    // 写 journal pending → move_entry → 末尾批量落盘 → 批后统一 committed；
                    // 中途任一步崩了，启动时 journal_replay_pending 修复 DB
                    let journal_id = match journal_pending(&jconn, "move", &src, Some(&dst), &t.id)
                    {
                        Ok(id) => id,
                        Err(e) => {
                            report.skipped += 1;
                            let line = format!("跳过「{name}」：journal_pending 失败：{e}");
                            report.log.push(line.clone());
                            log_line(app, &line);
                            new_files.push(f);
                            continue;
                        }
                    };
                    if let Err(e) = move_entry(&src, &dst, &mut |m| log_line(app, m)) {
                        // move 未启动 / 明确失败 → clear journal，下次重试不需要修复
                        journal_cleared(&jconn, journal_id).ok();
                        // dst 已存在且 src 仍在 = copy 成功但 remove 失败
                        // （区别于 copy 本身失败：此时 dst 不存在，不计数）。
                        // 失败计数越阈 → 记 ERROR 审计并永久跳过该 src，防止归档副本累积。
                        if src.exists() && dst.exists() {
                            let n = super::ops::record_move_remove_failure(&src_str);
                            if n >= MAX_MOVE_REMOVE_FAILURES {
                                let line = format!(
                                    "ERROR「{name}」：跨卷复制后删除源持续失败 {n} 次（{src_str}），已永久跳过该源；归档目录可能已有副本，请手动处理"
                                );
                                report.log.push(line.clone());
                                log_line(app, &line);
                            }
                        }
                        report.skipped += 1;
                        let line = format!("跳过「{name}」：{e}");
                        report.log.push(line.clone());
                        log_line(app, &line);
                        new_files.push(f);
                        continue;
                    }
                    f.path = dst.to_string_lossy().to_string();
                    new_files.push(f);
                    task_changed = true;
                    journals_commit_after_batch.push(journal_id);
                    report.moved += 1;
                    let line = format!("已移动「{name}」→ {}", dst.display());
                    report.log.push(line.clone());
                    log_line(app, &line);
                }
                "delete" => {
                    if !src.exists() {
                        // 同 move 分支——先对账 journal。pending delete 的终态本就是
                        // 解绑，落盘后提交 journal 关闭环路；pending move 且 dst 在 → 就地修复。
                        ReconcileCtx {
                            app,
                            jconn: &jconn,
                            task_id: &t.id,
                            file: f,
                            new_files: &mut new_files,
                            journals_commit_after_batch: &mut journals_commit_after_batch,
                            report: &mut report,
                            task_changed: &mut task_changed,
                            unbind_with_src: false,
                        }
                        .reconcile_missing_src(&name, &src, &src_str)
                        .map_err(CommandError::Internal)?;
                        continue;
                    }
                    // write journal pending → delete → 末尾批量落盘 → 批后统一 committed
                    let journal_id = match journal_pending(&jconn, "delete", &src, None, &t.id) {
                        Ok(id) => id,
                        Err(e) => {
                            report.skipped += 1;
                            let line = format!("跳过「{name}」：journal_pending 失败：{e}");
                            report.log.push(line.clone());
                            log_line(app, &line);
                            new_files.push(f);
                            continue;
                        }
                    };
                    let res = if f.is_dir {
                        fs::remove_dir_all(&src)
                    } else {
                        fs::remove_file(&src)
                    };
                    if let Err(e) = res {
                        // delete 失败 → clear journal，下次重试
                        journal_cleared(&jconn, journal_id).ok();
                        report.skipped += 1;
                        let line = format!("删除「{name}」失败（可能被占用/权限不足）：{e}");
                        report.log.push(line.clone());
                        log_line(app, &line);
                        new_files.push(f);
                        continue;
                    }
                    // 不回收 f = 仅从绑定列表移除该文件，其余绑定不动
                    task_changed = true;
                    journals_commit_after_batch.push(journal_id);
                    report.deleted += 1;
                    let line = format!("已删除「{name}」（规则显式启用 delete）");
                    report.log.push(line.clone());
                    log_line(app, &line);
                }
                _ => {
                    new_files.push(f);
                }
            }
        }
        if task_changed {
            let mut nt = t.clone();
            nt.expected_updated_at = t.updated_at; // RMW 基线 = 遍历项 updated_at（due 为刚落库值）
            nt.files = if new_files.is_empty() {
                None
            } else {
                Some(new_files)
            };
            nt.updated_at = Some(now);
            changed.push(nt);
        }
    }

    // 统一落盘：changed 每任务至多一条，逐文件改动已合并进该条的 files
    if !changed.is_empty() {
        tauri::async_runtime::block_on(async { db::db_upsert(app.clone(), changed.clone()).await })
            .map_err(|e| e.to_string())?;
        emit_upserts(app, &changed);
        // 解绑已落盘 → 提交对应 pending journal，关闭对账环路
        // （若落盘失败则上面已 return，journal 保持 pending，留待下轮/启动 replay）
        for id in journals_commit_after_batch {
            journal_committed(&jconn, id).ok();
        }
    }

    Ok(report)
}

/// 启动早修：拿迁移守卫（上限 5min 有界等待）后 replay 上轮未提交的 pending
/// journal，修复 move/delete 成功但 db_upsert 失败造成的 DB 不一致。
/// 此前这步收编在轮询线程启动 60s 后的首跑——上轮崩溃后，不一致要挂满启动后
/// 首个 11 分钟。现在 setup 即跑（blocking 线程，不占主线程）；MI-04b：replay
/// 是 run_migration 之外唯一另一个 journal 写者，等守卫互斥，journal 保持
/// 单写者语义。守卫作用域只包住 replay，不泄漏进轮询 loop。
pub fn replay_pending_at_startup(app: &AppHandle) {
    let mut guard = None;
    for _ in 0..GUARD_WAIT_ATTEMPTS {
        match MigrationGuard::acquire() {
            Ok(g) => {
                guard = Some(g);
                break;
            }
            Err(_) => std::thread::sleep(Duration::from_secs(GUARD_WAIT_STEP_SECS)),
        }
    }
    match guard {
        Some(_g) => match journal_replay_pending(app) {
            Ok((rec, err)) if rec > 0 || err > 0 => {
                log_line(
                    app,
                    &format!("journal replay 启动：恢复 {rec} 条，失败 {err} 条"),
                );
            }
            Ok(_) => {}
            Err(e) => log_line(app, &format!("journal replay 启动失败：{e}")),
        },
        None => log_line(
            app,
            "journal replay 跳过：迁移守卫 5 分钟内未释放（疑似卡死）",
        ),
    }
}

/// 后台轮询线程：先睡 60s（让启动清扫先走完），此后每 POLL_INTERVAL_SECS 跑
/// 一轮自动迁移，失败只记日志。启动 replay 已由 `replay_pending_at_startup`
/// 承担（setup 调用），本线程只管自动迁移。
pub fn spawn_polling(app: AppHandle) {
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(60));
        loop {
            std::thread::sleep(Duration::from_secs(POLL_INTERVAL_SECS));
            // 防 panic 杀死轮询线程（审计 ）：单轮崩溃只废这一轮，后台自动迁移永久可用
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run_migration(&app)));
            if let Err(e) = r {
                let msg = crate::audit::panic_message(e);
                log_line(&app, &format!("轮询迁移 panic（已恢复）：{msg}"));
            }
        }
    });
}
