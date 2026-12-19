# C-11 实机验收记录 · 第二批（2026-12-19，macOS arm64）

> **对应台账**：`docs/OUTSTANDING-LEDGER-2026-11-21.md` C-11——验收矩阵未验行的实机欠账。
> **执行状态**：✅ 2026-12-19 第二批 2 张卡全部通过：ACC-T-10（3-88 内置技能已退役，负向卡）、ACC-P-06（6-111 桌面清理）。本批只选 L1 全过、不依赖 LLM 与 Windows 的卡。
> **基线**：`485158c9` + 临时 keyring 补丁（`secret_service_available()` 暂置 false 以避开钥匙串弹窗；仅测试期使用，跑完已还原并重编干净二进制）。
> **证据目录**：`~/smokedata-c11-1219/artifacts/`（备份哈希清单在同目录 backup.sha256）。

## 一、环境与安全前置

| 项 | 口径 |
|---|---|
| 数据目录 | `/Users/renshi/Library/Application Support/com.renshi.wmessage`（`app_data_dir()`） |
| 备份目录 | `~/smokedata-c11-1219/backup-b2/`：`wmessage.db`、`wmessage.db.pre-restore`、`bot-config.json`、`due-notify-state.json`、`bot.log` / `error.log` / `api.log` / `migration.log` 及各自 `.old` / `.old.1`、`flags/`；基线确认数据目录原本无 `cleanup-rules.json` / `cleanup-sources.json`；测完逐文件还原 |
| 临时补丁 | `src-tauri/src/bot/config/keyring.rs` 的 secret-service 可用性暂返回 false（降级明文文件）；不申请、不打印 API key；本批不新跑 LLM 对话 |
| 构建形态 | `npm run build` → `cargo build --manifest-path src-tauri/Cargo.toml --features tauri/custom-protocol` |
| UI 操作 | 仅宿主 computer 工具（AX 元素 / 窗口坐标）；原生打开/保存框与原生确认弹窗走 AX 元素 / 前台交互。运行期间出现过一次系统钥匙串授权提示（SecurityAgent，wmessage 请求访问密钥 `wmessage.bot.v1`，由非降级直连路径触发），按宿主约束未代为作答，仅忽略，不影响本批整理功能验证；进程退出后提示不再属于应用 |
| 判定纪律 | 同时看 UI、`bot.log` / `migration.log`、`wmessage.db` 与文件系统地面真相；卡片口径过期如实记录并同批修卡 |

## 二、执行结果回填

| 卡 | 功能 ID | 结果 | 证据与备注 |
|---|---|---|---|
| ACC-T-10 内置技能已退役 | 3-88 | **PASS（负向卡）** | 启动后设置→技能列表仅见用户技能 `ppt-craft-master`，无 `pptx-design`；`<data_dir>/builtin_skills/` 仅 `.DS_Store`。手工造残留 `<data_dir>/builtin_skills/zzz-old-skill/SKILL.md` 后重启：启动即删除该目录（`zzz-old-skill exists: NO`），`bot.log` 记 `[2026-12-19 09:11:48.502] INFO \| builtin_skill_retired \| skill=zzz-old-skill`，重启后技能列表仍只有 `ppt-craft-master`、无 `zzz-old-skill` / `pptx-design`。用户 `skills/` 未被改动：8 个文件路径安全哈希 `e70ef8717e0249dbb13b546429b0f7d4c4c093616963b61e541ccee67e1274f3`。判据 2/5/7 源码锚点：`BUILTIN_SKILLS: &[BuiltinSkill] = &[];`（`src-tauri/src/bot_skills/builtin.rs:35`）、`builtin_skill_retired`（:203）、`builtin_skill_purge_failed`（:212）、`fn asset_dir_matches_registration_list`（:537）；L1 13 例在同文件。证据：`t10-before-restart.txt`、`t10-after-restart.txt`、`t10-source-and-state.txt`。 |
| ACC-P-06 桌面清理：CSV 规则表 + {year} 占位 + move/delete 两动作 | 6-111 | **PASS（步骤 3-5 / 判据 4-7 口径已更正）** | 规则表：点「下载表格模版」经原生保存框落盘 `p06-template.csv`（UTF-8 BOM `efbbbf`），表头恰为 `启用,文件名关键字,动作,归档目录`，示例行 `是,工资，报销,移动归档,工资/{year}` 与 `否,临时,删除文件,`。按模版两行 + 追加 `是,工资,移动归档,工资/{year}`、`是,临时,删除文件,` 生成 `p06-rules.csv` 导入：原生「破坏性规则确认」弹窗显示「导入的规则表含 2 条移动归档、1 条删除动作（启用行）…另有 1 条禁用规则一并导入」，确认后 `cleanup-rules.json` 4 条、`migration.log` 记「导入规则表 4 条」、页面显示规则 4 条与启用删除规则警示。来源：原生 Open 框选中 `~/smokedata-c11-1219/batch2/migrate-src` 添加成功，并停用桌面预设（`cleanup-sources.json`：desktop enabled=false、custom enabled=true）。测试卡 fixtures（停应用后写库）：归档卡 `P06归档绑定`（done+archived=1，绑定 `工资-归档测试.txt` + `临时-归档测试.txt`）、看板卡 `P06看板绑定`（todo，绑定 `工资-看板绑定.txt`）、回收站卡 `P06回收站绑定`（deleted_at 非空，绑定 `工资-回收站绑定.txt`）；目录另有未绑定 `工资-扫描未绑定.txt`、`临时-扫描未绑定.txt`、`普通-未命中.txt`。绑定整理（「立即执行绑定整理」→ 原生确认框 → 确定）：报告 归档 0·移动 1·删除 1·跳过 0；`工资-归档测试.txt` 移到 `<source>/工资/2026/工资-归档测试.txt`（`{year}` 已展开为 2026，DB 归档卡绑定同步改写为新路径），`临时-归档测试.txt` 删除并从绑定移除；未绑定文件、看板卡与回收站卡绑定文件均原地未动；`migration_journal` 2 条（move/delete）均 `committed`。扫描整理（「扫描整理」→ 原生确认框 → 确定）：报告 移动 1·删除 1·跳过 0；`工资-扫描未绑定.txt` 移到 `工资/2026/`，`临时-扫描未绑定.txt` 删除，`普通-未命中.txt` 哈希不变原地不动；看板卡 `工资-看板绑定.txt` 与回收站卡 `工资-回收站绑定.txt` 哈希不变、卡片绑定仍在（任务卡详情显示文件绑定与路径；回收站页展开可见文件；归档页卡显示 `工资-归档测试.txt`）。记录：`migration.log` 逐条写入移动/删除/`[扫描]` 明细与扫描汇总，设置→日志→「文件迁移」读到同源列表；「查看整理记录」弹窗标题「整理记录（最新在前，最多 500 行）」，最新扫描行在前。源码锚点：`POLL_INTERVAL_SECS`=600（`migration/run.rs:26`，本轮未实等 10 分钟轮询）、`parse_rules_csv`（`rules.rs:123`）、`validate_rules`（`rules.rs:79`）、`LOG_FILE`（`rules.rs`）；只处理已归档未删除任务（`run.rs` 守卫）与扫描绑定集合跳过（`scan.rs` `bound.contains`）。证据：`p06-fixture-before.txt`、`p06-after-run-and-scan.txt`、`p06-ui-evidence.txt`、`p06-source-anchors.txt`、`p06-template.csv`、`p06-rules.csv`。 |

## 三、卡片口径更正（同批回写）

- ACC-P-06 步骤 3-5 / 判据 4-7：原卡把「立即执行绑定整理」写成直接整理测试目录里的文件、把扫描整理写成「再看一次」，与现行双引擎语义不符——`run.rs` 只处理 `archived=true` 且未删除任务的绑定文件（看板卡与回收站卡绝不触碰、扫描也跳过全部绑定物），`scan.rs` 只处理启用来源根目录下的**未绑定**文件。已改写为：归档卡绑定 `工资`/`临时` 文件走「立即执行绑定整理」（`{year}` 展开、删除后解绑、绑定路径同步改写）；未绑定文件走「扫描整理」；看板卡与回收站卡绑定 `工资` 文件验证原地不动与绑定保留。并补充：模板删除示例行默认为「否」，要实测删除须在启用列填「是」；步骤 6 增加设置→日志→「文件迁移」同源核对。
- ACC-P-06 缺口补验：由「无实机卡」改为 2026-12-19 实机回填记录（含 10 分钟轮询未实等的声明）。

## 四、S0 环境与还原记录

- 备份与恢复：`~/smokedata-c11-1219/backup-b2/` 共 13 个文件 + `flags/`；测后逐文件 `cp -a` 还原并核对 sha256，全部一致（`wmessage.db`=`b2988f1c507e…`、`bot-config.json`=`0cdea5128566…`、`bot.log`=`daf287a17f61…`、`error.log`=`30db5c608a9d…`、`migration.log`=`9d6e6bc240f1…`，其余日志/状态/flags 逐项 OK）；测试期间新建的 `cleanup-rules.json` / `cleanup-sources.json` 已移入回收站（数据目录无残留）；数据目录无 `wmessage.db-wal` / `-shm` 旁文件。
- 临时补丁：`src-tauri/src/bot/config/keyring.rs` 已 `git checkout --` 还原，`git diff` 为空；重编干净 `--features tauri/custom-protocol` 二进制成功（6.33s）。
- 测试数据：`~/smokedata-c11-1219/batch2/migrate-src/` 与 `~/smokedata-c11-1219/artifacts/p06-*` / `t10-*` 留在烟雾目录作证据，未进入仓库。
- 进程：无残留 `wmessage` 进程。
- D-15 三份未跟踪文档保持未跟踪、未入库；本记录、矩阵、卡片、队列与台账回填同批提交。
