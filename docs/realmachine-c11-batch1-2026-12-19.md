# C-11 实机验收记录 · 第一批（2026-12-19，macOS arm64）

> **对应台账**：`docs/OUTSTANDING-LEDGER-2026-11-21.md` C-11——验收矩阵未验行的实机欠账。
> **执行状态**：✅ 2026-12-19 第一批 5 张卡全部通过：ACC-P-01（6-106）、ACC-P-03（6-108）、ACC-P-07（6-112）、ACC-P-27（6-133）、ACC-O-11（4-101）。本批只选 L1 全过、不依赖 LLM 与 Windows 的卡。
> **基线**：`656ab257` + 临时 keyring 补丁（`secret_service_available()` 暂置 false 以避开钥匙串弹窗；仅测试期使用，跑完已还原并重编干净二进制）。
> **证据目录**：`~/smokedata-c11-1219/artifacts/`（备份哈希清单在同目录 backup.sha256）。

## 一、环境与安全前置

| 项 | 口径 |
|---|---|
| 数据目录 | `/Users/renshi/Library/Application Support/com.renshi.wmessage`（`app_data_dir()`） |
| 备份目录 | `~/smokedata-c11-1219/backup/`：`wmessage.db`、`wmessage.db.pre-restore`、`bot-config.json`、`due-notify-state.json`、`bot.log` / `error.log` / `api.log` / `migration.log` 及各自 `.old` / `.old.1`、`runtime/flags/`；测完还原 |
| 临时补丁 | `src-tauri/src/bot/config/keyring.rs` 的 secret-service 可用性暂返回 false（降级明文文件，避开钥匙串 ACL 弹窗）；不申请、不打印 API key；本批不新跑 LLM 对话 |
| 构建形态 | `npm run build` → `cargo build --manifest-path src-tauri/Cargo.toml --features tauri/custom-protocol` |
| UI 操作 | 仅宿主 computer 工具（AX 元素 / 窗口坐标）；原生保存框走前台交互 |
| 判定纪律 | 同时看 UI、`bot.log`、`wmessage.db` 与文件系统地面真相；卡片口径过期如实记录并同批修卡 |

## 二、执行结果回填

| 卡 | 功能 ID | 结果 | 证据与备注 |
|---|---|---|---|
| ACC-P-01 SQLite：WAL + busy_timeout 2s + 单写者行级增量 | 6-106 | **PASS（判据 2/5/9 卡片过期已更正）** | `PRAGMA journal_mode`=wal、`integrity_check`=ok、`sqlite_master` 28 张表含 tasks / bot_sessions / bot_messages / mem_items / exec_traces（35/238/803/10/104 行，≥21）。任务页双击「M270 排期实验」改标题为「M270 排期实验 C11」，失焦提交后 DB `updated_at=1797641040838` 落库，首页图谱速览+本周日程、图谱页节点、聊天右侧栏任务池同步显示新标题。WAL 边车：空闲时数据目录无 `wmessage.db-wal`/`-shm`（应用按命令开闭连接），UI 触发 DB 命令期间轮询捕获 `wmessage.db-wal` 24 次、`wmessage.db-shm` 21 次、持续约 1.35s 后随连接关闭消失。判据 2：`sqlite3` 新连接 `PRAGMA busy_timeout` 返回 0（连接级参数不持久化），应用侧 2s 由 `src-tauri/src/db/mod.rs:136` 的 `conn.busy_timeout(Duration::from_secs(2))` 与判据 7 锚点背书。判据 8：`journal_mode=WAL` 在 `migrations.rs:10`、`DB_WRITE_LOCK` 在 `db/mod.rs:375` 命中。判据 9：数据目录无 `data.json` / `data.json.migrated`（无旧文件可迁）；实现用 `file.with_extension("json.migrated")`（`migrations.rs:224`）生成 `data.json.migrated`，由 `db/tests/migrate_json.rs` 断言背书（字面串不在实现文件里，锚点已改）。证据：`p01-baseline.txt`、`p01-wal-poll.txt`、`p01-wal-poll.py`。 |
| ACC-P-03 数据目录落点：恒 app_data | 6-108 | **PASS（Windows 卸载步骤不适用未跑）** | 基线：exe 目录 `src-tauri/target/debug` 无数据类条目；app_data 下 `wmessage.db`、`bot.log`、`AI_Gen_Files/`、`runtime/flags/` 均在位。运行时诱饵：停应用后在 exe 目录预放 `wmessage.db`（含 decoy_marker 表）与 `AI_Gen_Files/C11-DECOY.txt` 再重启——两诱饵 sha256/大小/mtime 完全不变、无 `-wal`/`-shm`/`-journal` 旁文件、exe 顶层清单与启动前 diff 为空；启动后 `bot.log` 记 `app_data_dir path=...` 指向 app_data，UI 首页排期块显示 app_data 库内的「M270 排期实验 C11」（诱饵库只有 decoy_marker 无 tasks）。判据 3：`probe_dir` 函数体仅判断 exe 是否 cargo target 与是否测试进程，直接返回 app_data（无写探针、无数据痕迹锚定），`probe_dir_cached_in` + `PROBE_CACHE` 首次探测钉死。判据 4：`RUNTIME_SUBDIR` = `runtime`（`paths.rs:168`），`runtime/flags` 在数据目录内。证据：`p03-baseline.txt`、`p03-decoys-before.txt`、`p03-after-restart.txt`、`p03-exe-listing-before.txt`、`p03-exe-listing-after.txt`。 |
| ACC-P-07 日志体系：四落盘日志 + 5MB 轮转两代 | 6-112 | **PASS（未新跑 LLM 对话；按钮文案差异已注）** | 四落盘日志齐全：`bot.log`、`error.log`、`api.log`、`migration.log`（另有 bot/error 各自 `.old`/`.old.1`）。行格式 `[ts] LEVEL | event | k=v`：既有 `llm.request` 历史行 5 条均可拆（时间戳/INFO/事件名/kv）。镜像：`apps.package_rejected` 与本次启动的 `keyring_fallback_plaintext` 两条 WARN 在 `error.log` 与 `bot.log` 同文出现。轮转：向 `bot.log` 追加 943 行合法格式探测行至 5,311,067B（>5,242,880B）后，经设置→数据管理→导出定时作业与提醒触发一次真实写入：新 `bot.log` 132B 单行（`scheduled_jobs_export`）；新 `bot.log.old` 哈希 `3634d9dd…` = 轮转前 `bot.log`；新 `bot.log.old.1` 哈希 `e0b84af4…` = 轮转前 `bot.log.old`；轮转前 `bot.log.old.1`（`f82512c8…`）被丢弃，目录只留两代。设置→日志三段来源（错误日志/机器人审计/文件迁移）均可切换并展示对应文件，源码 `READ_LIMIT=200` 读末 200 行；点击「复制全部」（卡片写「复制全部日志」，实际按钮文案为「复制全部」）变「已复制」，剪贴板日志包：error 三段在前 → bot 三段 → api → migration，单文件超 256KB 尾部截断并标「[已截断，仅含尾部]」（实测 6 个大段均截断，api/migration 原样）。判据 6/7 锚点：`LOG_ROTATE_BYTES`=5*1024*1024（`db/paths.rs:54`）、`ERROR_LOG_NAME`="error.log"（`audit.rs:396`）、`frontend_event_report` 前后端接线（`audit.rs:562`、`startup/commands.rs:16`、`src/lib/globalErrorReport.ts`、`src/main.tsx`）与 32 签名去重（`audit.rs:553/575`）在位。证据：`p07-baseline.txt`、`p07-pre-rotation.sha256`、`p07-rotation-after.txt`、`p07-trigger.json`、`p07-clipboard.txt`、`p07-bundle-breakdown.txt`、`p07-source-and-mirror.txt`。 |
| ACC-P-27 定时作业与提醒导出 | 6-133 | **PASS** | 设置→数据管理→「导出定时作业与提醒」→原生保存框落盘 `p27-jobs-export.json`（1807B）：`version`=1、`exportedAt`=1797641250523、`jobs`=3、`reminders`=[]。3 条作业 job-pygate-001 / job-retry-001 / job-slow-001 与数据库 `scheduled_jobs` 及定时页「定时任务 3 / 提醒 0」一致；启动时过期一次性作业 e4794184… 已由调度器按 `sched_job_stale` 清理，导出为当前库状态。UI toast「作业导出完成：共 3 条记录」；`bot.log` 审计行 `[2026-12-19 08:47:30.533] INFO | scheduled_jobs_export | count=3 | path=...`。判据 1：`load_scheduled_jobs` / `load_reminders` 命中 `db/backup.rs:1068/1069`。提醒表为空，`reminders=[]` 符合空表口径。证据：`p27-jobs-export.json`。 |
| ACC-O-11 Agent 运行参数全常量化 | 4-101 | **PASS（判据 4 卡片口径已更正）** | 设置页左侧 13 个分类逐个可数（基础设置/数据管理/机器人/模型设置/记忆/技能/任务图谱/MCP 服务/本地服务/文件整理/词元统计/操作历史/日志），无「Agent 运行参数」卡。`bot-config.json` 搜 `max_rounds` / `max_function_calls` / `history_budget` / `max_tokens` / `tool_output` 0 命中。常量：MAX_ROUNDS=200、MAX_FUNCTION_CALLS=400、HISTORY_BUDGET_CHARS=128_000、MAX_TOKENS_DEFAULT=16_384、MAX_TOKENS_CAP=32_768、TOOL_OUTPUT_BYTES=128*1024、TOOL_WINDOW_TRIGGER_CHARS=24_000、TOOL_WINDOW_KEEP_RECENT=6。`params.rs` 恰 3 个 `key:`（`tools.python_timeout_secs` / `trace.retention_days` / `memory.extract_min_interval_secs`）。现行 UI 不再在数据管理放字面「只读参数表」，而是把三行参数分散到三处消费者入口：机器人页「Python 默认超时（秒）」=600（说明「留空 = 120 秒；大计算可调大，上限 600 秒（超出自动钳制）」）、数据管理执行痕迹「保留天数」=30（help「保留天数（1–365，默认 30）」）、记忆页自动记忆抽取「（≥30 分钟一次）」；无轮数/工具数/历史预算行。判据 7：聊天输入栏 ⚡「默认 ▾」help=「推理强度：只影响当前会话的发送，不写入设置」。证据：`o11-source.txt` 与界面实录。 |

## 三、卡片口径更正（同批回写）

- ACC-P-01 判据 2：`busy_timeout` 是连接级参数，`sqlite3` 新连接读取必为 0，不可能读出应用连接的 2000；改为说明由判据 7 的 `conn.busy_timeout(Duration::from_secs(2))` 保障。
- ACC-P-01 判据 5：现行架构每个命令 `open_db` 开闭一次连接，WAL 边车只在命令执行期间瞬时存在、空闲被清理；改为「执行数据库命令期间瞬时出现」。
- ACC-P-01 判据 9：实现用 `file.with_extension("json.migrated")` 构造目标名，字面串 `data.json.migrated` 只在迁移测试里；锚点改为 `grep -n "json.migrated" src-tauri/src/db/migrations.rs`。
- ACC-O-11 步骤 3 / 判据 4：UI 已把三行参数按消费者分散展示在机器人 / 数据管理 / 记忆三处（后端 `bot_effective_params` 仍恰三行），不再有「数据管理 → 只读参数表」实体卡；同步改写。
- ACC-P-07：卡片步骤写「复制全部日志」，实际按钮文案为「复制全部」；功能行为一致，已在卡「缺口补验」注明。
- ACC-P-27：前置「有一个定时作业与一条提醒」实跑为 3 条作业 + 提醒空表；信封 shape 与当前库/定时页一致。

## 四、S0 环境与还原记录

- 备份与恢复：`~/smokedata-c11-1219/backup/` 共 13 个文件 + `flags/`；测后逐文件 `cp -a` 还原并核对 sha256，全部与备份一致（`wmessage.db`=`b2988f1c507e…`、`bot-config.json`=`0cdea5128566…`，日志/迁移/状态文件与 flags 目录逐一 OK）；数据目录无残留 `wmessage.db-wal`/`-shm`。
- 临时补丁：`src-tauri/src/bot/config/keyring.rs` 已 `git checkout --` 还原，`git diff` 为空；重编干净 `--features tauri/custom-protocol` 二进制成功。
- 诱饵清理：`src-tauri/target/debug/wmessage.db` 与 `AI_Gen_Files/` 经 `mavis-trash` 移入回收站（已确认不在 exe 目录）。
- 进程：无残留 `wmessage` 进程。
- D-15 三份未跟踪文档保持未跟踪、未入库；本记录、矩阵、卡片、队列与台账回填同批提交。
