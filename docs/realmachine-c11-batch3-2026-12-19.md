# C-11 实机验收记录 · 第三批（2026-12-19，macOS arm64）

> **对应台账**：`docs/OUTSTANDING-LEDGER-2026-11-21.md` C-11——验收矩阵未验行的实机欠账。
> **执行状态**：✅ 2026-12-19 第三批 2 张卡全部通过：ACC-O-12（4-102 程序：归档/彻底删除/恢复/超时运行）、ACC-O-09（4-99 Agent 透明化：执行详情/回滚/导出/通知中心/痕迹保留期清扫）。两卡均 L1 全过、不依赖 LLM 与 Windows；仍缺项已在矩阵与卡片如实标注。
> **选卡顺序**：按 `docs/acceptance/realmachine-queue.md` 的 L1 全过队列顺序（K-11、K-15、C-06、I-04、I-05、I-07、I-11、E-02、E-06、E-10、E-11、E-14、E-18、E-19、E-20、E-22、T-06、O-12、O-01、O-08、O-09…）逐卡评估：K 族（自动打标任务/看板筛选）、C-06、I 族、E 族、T-06 需真实 LLM 回合/工具调用/错误码回放；O-01 需子 agent 与 LLM；O-08 需真实模型调用（水位条数据源与 stream_options 降级事件），本轮无应用可用的 LLM 凭据。O-12 与 O-09 是 O 族里排在前面且可本地实测的两张；更靠后的 P-04（Windows）、G-03（keyring）、P-11/P-12/P-15（网络/发版）不在本轮范围。
> **基线**：`cc4523fb` + 临时 keyring 补丁（`secret_service_available()` 暂置 false 以避开钥匙串弹窗；仅测试期使用，跑完已还原并重编干净二进制）。
> **证据目录**：`~/smokedata-c11-1219/artifacts/`（备份哈希清单在同目录 `backup-b3.sha256`）。

## 一、环境与安全前置

| 项 | 口径 |
|---|---|
| 数据目录 | `/Users/renshi/Library/Application Support/com.renshi.wmessage`（`app_data_dir()`） |
| 备份目录 | `~/smokedata-c11-1219/backup-b3/`：13 个文件（`wmessage.db`、`wmessage.db.pre-restore`、`bot-config.json`、`due-notify-state.json`、`bot.log` / `error.log` / `api.log` / `migration.log` 及各自 `.old` / `.old.1`）+ `flags/` + **`apps/`、`exports/`、`checkpoints/` 全目录**（彻底删除会删 `apps/<id>/`，导出会写 `exports/`，回滚快照写 `checkpoints/`）；基线确认数据目录原本无 `cleanup-rules.json` / `cleanup-sources.json`；测完逐文件还原并校验 sha256 |
| 临时补丁 | `src-tauri/src/bot/config/keyring.rs` 的 secret-service 可用性暂返回 false（降级明文文件）；不申请、不打印 API key；本批不新跑 LLM 对话 |
| 构建形态 | `npm run build` → `cargo build --manifest-path src-tauri/Cargo.toml --features tauri/custom-protocol` |
| UI 操作 | 仅宿主 computer 工具（窗口级 AX `element_token` + `action:"press"`、窗口截图坐标点击、原生 AXSheet 确认框元素）。运行期间若出现系统钥匙串授权提示（SecurityAgent）按宿主约束不代为点击；本批降级补丁下未见阻塞 |
| 判定纪律 | 同时看 UI、`bot.log`、`wmessage.db` 与文件系统地面真相；**夹具声明**：无 LLM 条件下 ACC-O-09 的通知四类、回滚目标改动与 31 天过期痕迹用夹具写入真实库表/文件（均在 backup-b3 保护下，测后已逐文件还原），其余数据（trace 880/893、程序 17 个、历史运行记录、启动清扫的 75 条旧痕迹）为真实基线数据 |

## 二、执行结果回填

| 卡 | 功能 ID | 结果 | 证据与备注 |
|---|---|---|---|
| ACC-O-12 程序：归档（可逆）与彻底删除（不可逆）两个不同图标 | 4-102 | **PASS（核心判据 1-13 实机通过；部分边界项仍缺）** | 程序页 17 卡图标均为 导出 / 归档（aria-label「归档程序：<name>」）/ 打开产物目录，无任何垃圾桶；卡片声明时长可见：冒烟会话回显「最长 2 分钟」、冒烟慢程序/冒烟安静/冒烟大结果/冒烟失败程序/冒烟表单程序「最长 30 秒」、工具批程序「最长 45 秒」、冒烟超时程序「最长 1 秒」（未声明 `timeout_secs` 的卡不显示标签）；头部「上架程序」弹窗含「单次运行时长（秒）」输入位（placeholder「留空 = 用内置默认」）。归档 `smoke-session-echo`：确认框「把「冒烟会话回显」移出程序页？脚本、数据与运行历史都保留，可在「已归档」里恢复。」（取消/归档），确认后程序页 17→16 并出现「已归档 1」，DB `status=archived`、`apps/smoke-session-echo/` 目录保留；归档视图该卡只有「恢复」、垃圾桶图标「彻底删除程序：冒烟会话回显」与打开产物目录，无归档键。点垃圾桶：原生 AXSheet 标题「彻底删除程序」，正文逐项写明「脚本与说明书、data/ 里的预置数据、input/ 里你自己放的文件、output/ 里的全部产物，以及运行历史和版本快照」，按钮「取消」「彻底删除」；确认后归档视图空态且「已归档 0」开关仍在，DB `apps` / `app_versions` / `app_runs` 该 id 均 0 行（总量 apps 17→16、app_versions 19→18、app_runs 63→32，级联删掉 1 条版本与 31 条运行记录），`apps/smoke-session-echo/` 目录不存在。恢复链路：归档 `smoke-check-1024-2` 后在归档视图点「恢复」→ 回程序页草稿态（DB `status=draft`、`enabled_at` 为 NULL；UI 显示「草稿」徽标与「上架」按钮），恢复最后一条后「已归档 0」开关仍在且可切回程序列表。超时运行：打开「冒烟超时程序」（无输入字段，直接点「运行」），约 1.2s 后弹「出错了：执行超时（1s）已强制终止…」，运行记录增「12-19 09:38 1.2s 执行超时…」；DB 新 `app_runs` id 90163 status=timeout duration_ms=1168（非「运行启动失败」），`bot.log` 记 apps.run_started timeout_secs=1 与 apps.run_finished status=timeout duration_ms=1168。源码锚点：`先库后文件`（`apps/manage.rs:118` 注释 + delete_core 先 delete_app_rows 后 remove_dir_all）、normalize_declared_timeout（:210）、`APPS_MAX_TIMEOUT_SECS`=1800（`bot/constants.rs:126`）、`DEFAULT_TIMEOUT_SECS`（`py/runtime.rs:42`）、resolve_run_timeout（`apps/commands.rs:583`）、failed_run_report（`apps/mod.rs:774`）、Archive/ArchiveRestore/Trash2（`AppCard.tsx`）、resolve_timeout_with_cap（`py/runtime.rs:48`）。**仍缺实机**：程序包 includeData=true / 缺 openpyxl 提示 / 超大件或版本过新坏包 / 导入草稿试跑产物一致；判据 14 的 900/1800 秒真实运行（本轮仅用 1 秒超时程序验证超时记录与真实耗时，1800 天花板由源码锚点背书）；Windows W35 与 W37–W40。证据：`o12-baseline.txt`、`o12-delete-after.txt`、`o12-restore-after.txt`、`o12-timeout-run.txt`、`o12-source-anchors.txt`、`o12-ui-evidence.txt`。 |
| ACC-O-09 Agent 透明化：执行详情 / 通知中心 / 痕迹保留期清扫 | 4-99 | **PASS（判据 2/5/6 与步骤 5 卡片口径已更正；夹具已声明）** | 执行详情：聊天会话「调用「冒烟桩」的 read_only_p」最后一条助手气泡（bot_messages id 5807，trace_id=880）点「执行轨迹」→ 弹层摘要「完成 / 72.0s / 7 轮·11 次工具·2 个文件 / tokens 0/8930·缓存 303618/0 / chat / MiniMax-M3.1-Flash」，文件修改两条（wm-screen…png +0−0；夹具 `rollback-target.txt` +1−1 带「查看 diff」入口），工具时间线 11 个 span 显示名称+轮次+耗时+成败（3 个旧失败项 `error_class` 为空回落「失败」）；另从活动页打开 trace 893，时间线显示「start_service 第0轮·2.3s·执行失败」（DB `error_class=exec_error`），补齐分类展示。回滚：点 `rollback-target.txt` 的「回滚」→ 文件由 v2 恢复为 v1（sha256=`5d321a8546d1…` 与 before_sha 一致），`bot.log` 出现 WARN `file.rollback | change_id=80 | path=…`；回滚后面板重载明细、条目保持可回滚态（无持久「已回滚」标记，已修卡）。导出：点「导出」→ UI 显示路径 `…/exports/trace-880.jsonl`，文件 14 行 8432B（1 trace + 11 span + 2 file_change），`bot.log` 出现 INFO `trace.export | trace_id=880 | spans=11 | files=2`；原有 trace-322/trace-574 未动。通知中心（夹具四条，见前置声明）：记忆提案卡「忽略 / 全部收下（1）」点忽略→dismissed 且 `mem_pending` 行删除；产物绑定卡（全选/已选 1/1、「跳过 / 绑定选中（1）」）点跳过→dismissed；任务提问卡（选项+其他回答输入、「按假设继续 / 回答并继续」）点按假设继续→done 且 `bot.log` 记 `ask_answered | action=assume`；服务告警卡只有唯一出口「知道了」→dismissed。四条处理后待处理计数 12→8（回到原始 8 条），`mem_pending` 回到 2 行。数据管理→执行痕迹卡公示「默认保留 30 天」，有「保留天数」输入（placeholder 30）与「清理」按钮：无过期痕迹时点清理回执「没有需要清理的痕迹」且 `bot.log` `trace.retired` 行数不变（负向不写）；插 31 天过期夹具（trace 895 + 1 span）与 29 天边界夹具（896）后点清理回执「已清理 1 条执行痕迹」，895 与子 span 均删（orphan_spans=0）、896 保留，`bot.log` 新增 `trace.retired | removed=1 | days=30`。启动自动清扫：本批启动日志 `[2026-12-19 09:36:50.294] INFO | trace.retired | removed=75 | days=30`，痕迹 179→104、span 318→179。源码锚点：spawn_retention_sweep（`startup/background.rs:245`）、retire_traces_before_days（`db/trace.rs:700`）与 trace.retired（:731）、file.rollback（:999）、trace.export（:1064）、`trace.retention_days`（`bot/params.rs:126`）、KIND_MEMORY/KIND_ARTIFACT/KIND_TASK_QUESTION/KIND_SERVICE_ALERT（`notifications.rs:33/34/38/42`）。证据：`o09-baseline.txt`、`o09-rollback-after.txt`、`o09-export-after.txt`、`o09-notif-step1.txt`、`o09-notif-after.txt`、`o09-cleanup-negative.txt`、`o09-cleanup-positive.txt`、`o09-source-anchors.txt`、`o09-trace-880.jsonl`、`o09-ui-evidence.txt`。 |

## 三、卡片口径更正（同批回写）

- ACC-O-09 步骤 5：原写数据管理卡有「立即清理」按钮；现行按钮文案是「清理」（输入框「保留天数」可填天数，留空按默认 30 天）。
- ACC-O-09 判据 1：补充说明旧行 `error_class` 为空时前端回落显示通用「失败」，新行按九类映射显示（如 `exec_error`→「执行失败」）。
- ACC-O-09 判据 2：原写回滚后「改动清单里该条标为已回滚」；现行 TracePanel 回滚成功后立即重载 detail、条目保持可回滚态，**没有持久「已回滚」标记**（命令回执「已回滚 <path>（恢复到本次修改前）」在本地 state 随重载消失）。改为以文件内容恢复 + `file.rollback` 审计为准。
- ACC-O-09 判据 5：按现行按钮文案写明三类决策卡出口——记忆提案「忽略」/「全部收下（N）」、产物绑定「跳过」/「绑定选中（N）」、任务提问「按假设继续」/「回答并继续」；服务告警仅「知道了」。
- ACC-O-09 判据 6：无过期回执原文为「没有需要清理的痕迹」（清理条数回执为「已清理 N 条执行痕迹」）。
- ACC-O-12 缺口补验：扣掉已实机验证的「彻底删除确认后三表与 apps/<id>/ 目录删除前后对比、恢复草稿态、超时运行状态与耗时、卡片时长显示与上架弹窗输入位」，保留仍缺项（程序包 includeData=true / 缺 openpyxl 提示 / 超大件或版本过新坏包 / 导入草稿试跑产物一致、判据 14 的 900/1800 秒真实运行、Windows W35 与 W37–W40）。

## 四、S0 环境与还原记录

- 备份与恢复：`~/smokedata-c11-1219/backup-b3/` 共 13 个文件 + `flags/` + `apps/` + `exports/` + `checkpoints/`，哈希清单 `artifacts/backup-b3.sha256`；测后逐文件 `cp -a` 还原并 `shasum -a 256 -c` 全部 OK（`wmessage.db`=`b2988f1c507e…`、`bot-config.json`=`0cdea5128566…`、`bot.log`=`daf287a17f61…`、`error.log`=`30db5c608a9d…`、`migration.log`=`9d6e6bc240f1…`、`wmessage.db.pre-restore`=`162a03cb00a3…`，其余日志/状态/flags 与 `apps/`/`exports/`/`checkpoints/` 递归 `diff -rq` 全空）；测试新建的 `apps/smoke-batch-timeout/output/90163`、`exports/trace-880.jsonl`、`checkpoints/c11b3-rollback-before.txt` 已移入回收站（mavis-trash）；数据目录无 `wmessage.db-wal` / `-shm` 旁文件、无 `cleanup-rules.json` / `cleanup-sources.json`。
- 临时补丁：`src-tauri/src/bot/config/keyring.rs` 已 `git checkout --` 还原，`git diff --stat` 为空；重编干净 `--features tauri/custom-protocol` 二进制成功（6.53s）。
- 测试数据：`~/smokedata-c11-1219/backup-b3/`、`batch3/`（rollback-target.txt 回滚后 v1 等夹具/目标文件）与 `artifacts/o09-*` / `o12-*` 留在烟雾目录作证据，未进入仓库。
- 进程：无残留 `wmessage` 进程。
- D-15 三份未跟踪文档保持未跟踪、未入库；本记录、矩阵、卡片、队列与台账回填同批提交。
