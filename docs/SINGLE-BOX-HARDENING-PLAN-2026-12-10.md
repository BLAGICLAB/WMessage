# 单机版加固与验证收口方案（2026-12-10）

> **这是什么**：2026-12-10 只读静态取证后给出的改进方案全文。原案当时只在对话里交付，这里原样落盘，
> 并补上批 0 的执行结果。
>
> **基线**：取证基线 HEAD `00e10b09`；批 0 执行完 HEAD `11073326`（本地 `main`，未推送）。
>
> **状态**：批 0 四条 P0、批 1 八条、批 2 九条、批 3、批 4 七条 **全部执行完**（§三 / §4.2 / §5.1 / §6.1 / §7.1；2-10 列专项维持拍板；4-5 任务索引偏离转台账 B-17；实机欠账维持台账与 ACC-P-25~P-35 缺口位）。**本方案全部批次收官。**
>
> **行号口径**：各条「证据」里的 `文件:行号` 是**取证当时**的行号。批 0 已改动其中若干文件
> （`bot/mcp/mount.rs`、`db/paths.rs`、`ui/mod.rs`、`bot_ui.rs`、`bot/services/*`、`bot/procs.rs`），
> 落到具体文件前先按现码复核，别照抄行号。
>
> **挂账口径**：本文件不是台账。执行中冒出的遗留事项按仓规只记
> `docs/OUTSTANDING-LEDGER-2026-11-21.md`，这里不另起一份。

## 一、范围与判据

**做**：单机本地能力的安全收敛、数据兜底、崩溃与离线的可感知性、性能与体验、验证债收口。

**不做**：任何「从别的设备或远端控制本应用」「远程桌面操控」类功能。`bot_skills/remote.rs`（远程技能包，1245 行）只加固或收敛，不扩展。台账 §四「拍板不做 / 登记不修」不重提。

**三条排序判据**：① 不可逆损失（数据丢、写坏、权限被自授）优先于一切；② 用户可感知（装不上、静默失败、卡住）优先于内部质量；③ 长期约束力（有自动化锚点）优先于一次性实机结论。

## 二、先更正一条旧结论

上一轮写过「MCP 工具不过 dispatch 闸栈」——**这是错的**。`dispatch.rs:771-786` 证明 MCP 工具走 `execute_tool_impl`：查表 miss 后由 `mount::execute_mcp_tool` 兜底路由，而 8 级闸（565 记账 / 569 pre_tool / 577 allowed-tools / 610 休眠组 / 625 per-tool 规则表 / 633 skill 熔断 / 654 子 agent 白名单 / 710 入参 JSON）全在它之前，重复调用闸也含 MCP 动态名（`constants.rs:261-263`）。

准确说法：**MCP 工具过 dispatch 的 8 级闸，但不过工具本体层与能力层的六道**——mutating 分类、幻觉守卫、目的地闸、确认弹窗与授权档、分类器兜底、rlimit+seatbelt。后面所有 MCP 相关建议都按这个口径。

## 三、批 0 · P0 四条（已执行完毕）

### 3.1 原案（取证时给出的改法）

| # | 事项 | 证据 | 改法 | 判据 |
|---|---|---|---|---|
| 0-1 | `browser_run_code_unsafe` 关不掉 | `playwright-core/lib/coreBundle.js:69192`（`capability:"core"`，自述 RCE-equivalent）、`:69997`（`capability.startsWith("core")` 恒真）、`bot/mcp/builtin.rs:229-230`（`--caps` 只增不减、`--caps=core` 非法）、`bot/mcp/config.rs:84-125`（无 allow/deny 工具列表） | `McpServerConfig` 加 `blockedTools`，在 `mount.rs:184` 的 `build_mounted_tools` 按名过滤；内置条目默认填 `["browser_run_code_unsafe"]` | 挂载后 `mcp_mounted_tools()` 不含该名；变异（去掉过滤）用例转红 |
| 0-2 | `start_service` 不裁环境 | `bot/services/start.rs:42-120` 是全仓唯一不裁 env 就 spawn 的路径；py 与 MCP stdio 都走 `procs::child_env_allowed`（`bot/procs.rs:1247-1255`） | `do_start` 补 `apply_child_env` | 子进程 env 只含白名单；守卫测试锁调用点 |
| 0-3 | UI 自动化总开关可被 run_python 打开 | flag 落数据目录（`paths.rs:187-190`）；py 沙箱 profile 只有 `(deny network*)`（`py/seatbelt.rs:21`），不管文件 | flag 改存 keyring 随机 token + 启动校验，写入记审计 | 写文件不等于开权限；变异（去掉校验）转红 |
| 0-4 | AI 写盘走无 fsync 的原子写 | `db/paths.rs:62-79`（tmp+rename，无 fsync）调用面约 20 处，含 `bot_fs/edit.rs:512,629`（AI 写用户文件）、回滚快照、overflow、`profile.json`、`instructions.md`；对照 `bot/config/io.rs:83-118` 明写「要求 fsync 故不复用」 | `atomic_write_bytes` 补 `sync_all()` + unix 父目录 fsync，与 `write_config_atomic` 收敛成一份 | 掉电后写盘内容完整；锚点锁 fsync 调用 |

### 3.2 执行结果

| # | 提交 | 实际改法 | 与原案的偏离 | 锚点 / 验证 |
|---|---|---|---|---|
| 0-1 | `2e1dcab6` | `mount.rs` 加 `BLOCKED_TOOL_NAMES` 常量，在 `build_mounted_tools` 里**先于名字分配**跳过 → 不进 `NameRegistry` → `find_mounted` 反查不到、schema 动态段也不出现 | **没做 `McpServerConfig.blockedTools`，也没有 opt-out**：设置页保存时按表单字段重建整条服务器配置（`SettingsPage/McpPanel.tsx` 的 `buildPayload`），前端不认识的字段每次保存都会被静默抹掉——抹掉 = 重新放开，等于给一个看似可配的开关 | `blocked_tool_names_are_neither_mounted_nor_registered`、`blocked_tool_names_are_absent_from_tools_json_body` |
| 0-2 | `0da5b241` + `3870cac4` | `bot/procs.rs` 抽 `whitelisted_child_env()` 纯过滤内核 + `apply_child_env_allowlist()`（std 应用侧）；py 与 MCP（tokio）改为调用同一内核；`bot/services/start.rs::build_command` 应用裁剪。**补遗**：看门狗的 `/bin/sh` 助手（`bot/services/watchdog.rs:147`）此前同样不裁环境，同批补上 | 原案写「`do_start` 补 `apply_child_env`」；实际是抽内核供两侧共用——`std::process::Command` 与 `tokio::process::Command` 是不同类型，无法共用一个应用侧函数 | 3 条锚点，含真进程用例（钉 `env_clear()`）；变异：摘掉裁剪调用 → `LEAK True` 红 |
| 0-3 | `6ccc562d` | flag 内容必须与系统凭据存储里的随机令牌（`wmessage.bot.v1` / `ui-automation-token`）一致才算开启；开启先写令牌再写 flag（flag 失败撤销令牌）、关闭先删 flag 再删令牌、每次开启换新令牌；`ui_enabled` / `ui_get_enabled` / `ui_set_enabled` 改 async + `spawn_blocking`；启动自检 `audit_flag_state_at_startup` 写 `ui_automation_flag_rejected` | 无（按用户拍板「按原方案做 keyring token」实施）。凭据存储经 `UiTokenStore` 注入，单测走内存桩、不碰真钥匙串 | 7 条锚点；变异 3 条（判据退化 / 撤销缺失 / 自检不报警）全部 KILLED |
| 0-4 | `bee5501d` | `db/paths.rs` 抽 `atomic_write_via_tmp(tmp, path, contents)`：写 tmp → `sync_all` → rename → unix 父目录 fsync（best-effort），任一步失败清 tmp；`atomic_write` / `atomic_write_bytes` 与 `bot/config/io.rs::write_config_atomic` 共用该内核 | tmp 命名策略各归各（db 侧 `{name}.tmp`，配置侧带 pid+seq 防并发撕裂），内核只管落盘顺序与耐久保证 | `atomic_write_via_tmp_honors_injected_tmp_path` + 既有 5 条 |

**批 0 期间的三笔连带**（都已落库，不单独立项）：

- `ebf28a7d`：同步 `docs/rust-bot-architecture.md` 模块树与 `docs/agent-audit-sop-zcode.md` §3.1 的行数标注（两道门禁会因行数漂移当场红）。
- `8d6082ee`：`api_server.rs` 里「atomic_write rename 失败会残留同级 tmp（既有缺口，另登记）」的注释在 0-4 之后已假，其下的自清理循环是死代码，且它扫的是**系统临时目录**、删任何名字含 `.tmp` 的文件（并行跑的别的测试的 tmp 会被误删）——删掉，换成一条断言。
- `11073326`：0-1 屏蔽后设置页表头的「N 个工具」仍取服务器侧原始条数（模型实际少 1 个）。`mount.rs` 抽 `is_blocked_tool_name()` / `mountable_tool_count()`，`status_of` 改用后者；「查看工具」仍列原始清单但给被屏蔽条目标「宿主已屏蔽」。

**验证汇总**（HEAD `11073326`）：全量 `cargo test --lib` 2558 passed / 0 failed / 10 ignored；前端 vitest 1312 passed；九道对拍 59 passed + `audit_no_eval.py`；`clippy -D warnings` / `cargo fmt --check` / `tsc --noEmit` / `oxlint` 全绿。

## 四、批 1 · 数据兜底与崩溃恢复（1–2 天）

| # | 事项 | 证据 | 改法 |
|---|---|---|---|
| 1-1 | **没有整库备份/恢复** | 设置页「数据管理」只有任务/工作区导出导入（`SettingsPage/DataSection.tsx:60-274`）；命令表无整库备份（`lib.rs:798-975`）；台账自认「数据备份导出 → 并入 B 组另议」 | 加 `db_backup` / `db_restore`：`PRAGMA wal_checkpoint(TRUNCATE)` 后拷库 + 清单（表行数 + sha256）打 zip；恢复走「预览不落盘 → 确认 → 原子替换」，复用 `apps/package.rs` 两段式骨架 |
| 1-2 | 导出覆盖面缺一半 | 已有：任务、工作区、记忆含向量、onions、程序包、trace、日志包。**无**：聊天记录、定时作业与提醒、子 agent、work_items、通知、skills、`bot-config.json` / `profile.json` / `instructions.md`、模板 | 备份包清单逐项标「已含/未含」；聊天记录与作业/提醒补 JSON 导出（与 `tasks_export` 同形） |
| 1-3 | 密钥不可导出（结构性） | LLM/搜索/厂商/MCP/OAuth 全在系统凭据存储（`bot/config/keyring.rs:212-218`、`bot/mcp/secrets.rs:177-178`） | 备份包**不含**密钥，但生成「需重录清单」（slot 名 + 厂商名，无值），换机当 checklist |
| 1-4 | schema 迁移无版本戳、DDL 不在事务里 | 无 `PRAGMA user_version`；靠 `CREATE TABLE IF NOT EXISTS` + `ensure_columns` 幂等补列，约 30 条 DDL 逐条自动提交（`db/mod.rs:86-109,183-371`） | 加 `user_version` 版本戳（仅诊断）+ DDL 序列包进一个事务，失败整体回滚 |
| 1-5 | 无 DB 一致性自检 | 全仓无 `integrity_check` / `quick_check`；唯一的 `wal_checkpoint(TRUNCATE)` 在不可达代码里 | 启动后台跑一次 `quick_check`，失败走服务告警（照 `ort_env.rs:65-95` 口径）+ 提示用备份恢复 |
| 1-6 | 死代码 + 头注释漂移 | `copy_legacy_db`（`db/paths.rs:95-219`，219 行）生产不可达（`db/mod.rs:138` 的 `legacy_db != db_path` 恒假，**静态推理，需运行期确认**）；`db/paths.rs:7-9` 仍写「便携模式优先放 exe 同目录」，与现码及 AGENTS.md「便携模式退役」冲突 | 删死代码 + 修头注释 + 处置 `db/tests/legacy_wal.rs`（AGENTS.md 硬性禁令「不留死代码」） |
| 1-7 | 迁移失败文案不含数据目录 | `open_db` 失败后前端只报错重试（`App.tsx:437-443`），真实目录只在 bot.log（`lib.rs:450-458`） | 文案补「数据目录 = <path>」+「打开目录」；启动期升格为一次性服务告警 |
| 1-8 | journal_replay 太晚 | 只覆盖文件迁移，且在启动 60s 后首轮轮询才跑（`migration/run.rs:390-393`） | 提到 setup 的 blocking 线程，与其它启动清扫同批 |

> 1-6 的行号已被 0-4 挪动（`db/paths.rs` 加了 `atomic_write_via_tmp` 内核），按现码复核。

### 4.2 执行结果（2026-12-10，`963cfadf..da56b01a`）

| # | 提交 | 实际改法 | 与原案的偏离 | 锚点 / 验证 |
|---|---|---|---|---|
| 1-6 | `963cfadf` | 删 `copy_legacy_db` + `remove_staging` + `wal_sidecar`（现码复核：`probe_dir` 除 cargo test 隔离分支外恒返回 `app_data`，生产恒同路径不可达；测试进程下该分支反而会把真实用户库拷进测试隔离目录）+ 删 `open_db` 的 legacy 拷贝分支 + 删 `db/tests/legacy_wal.rs` | 无 | 全量 cargo/vitest 绿；`grep copy_legacy_db` 零命中 |
| 1-4 | `7fddcaa6` + `da56b01a` | `open_db` 拆 `open_db_inner`，schema 序列抽 `apply_schema` 包进单个 `unchecked_transaction`，提交前落 `PRAGMA user_version = SCHEMA_VERSION`（`SCHEMA_VERSION=1`，migrations.rs，仅诊断）；`ensure_task_id_nullable` 感知外层事务（事务内不再自带 BEGIN/COMMIT 与 FK 开关） | 原案没提的坑：版本戳**每次都写**会把稳态 open_db 变成写事务，并行打开互相顶锁（实测 bot_chat 轮询测试被顶挂）→ `da56b01a` 改为只在值不一致时写，稳态回到只读事务 | `db::tests::schema_tx` 3 例（版本戳 / 序列中途失败整体回滚 / 事务内表重建）+ subagents 既有 standalone 重建测试仍过 |
| 1-5 | `ecc05073` | 新模块 `db/integrity.rs`：启动后台（照 ort_env 口径）open_db → quick_check；打开失败与 quick_check 异常各自 resolve+insert 服务告警（`db_integrity`，正文含数据目录）+ 审计 `db.open_failed` / `db.quick_check_failed`；干净收掉历史告警 | 原案只要求 quick_check；顺手把 1-7 的「启动期升格为一次性服务告警」一并落地（打开失败同一条自检线） | `db::integrity` 3 例（健康/损坏文件/汇总截 3 条） |
| 1-7 | `da56b01a` 同批 + `db_open_data_dir` | `open_db` 失败文案统一包 `数据库打开失败（数据目录 <path>）：…`（所有 db 命令的打开失败都带目录）；设置页数据卡「打开数据目录」按钮（`db_open_data_dir` 命令走 opener 插件） | 文案方案从「前端拼接目录」改为「后端统一包」——前端拿不到目录且改一处即全链路生效 | tsc/oxlint/vitest 绿；实机观察入 ACC-P-28 |
| 1-8 | `7310b09a` | 轮询线程的启动 replay 抽成 `replay_pending_at_startup`（守卫有界等待语义原样保留），setup 以 `spawn_blocking` 即跑；轮询线程只剩自动迁移 | 无 | `migration` 100 例全过 |
| 1-1 | `e8a96758` + `d18f83df` + `e0e50430` | 新模块 `db/backup.rs`：备份 = rusqlite **backup feature**（Cargo 新开 rusqlite 自带 feature，非新外部依赖——在线快照防并发撕裂）→ 快照 quick_check → manifest（表行数动态枚举 + 覆盖面 7 项标注 + 密钥需重录清单）→ zip；恢复 = 预览（sha 对拍 + 临时目录 quick_check）→ 暂存（pending + flag 原子写）→ 启动顶端 `apply_pending_restore` 原子替换（旧库让位 `wmessage.db.pre-restore` 单代保底、旧边车随旧库走、崩溃窗口全覆盖、sha 闸 fail-closed）；前端 `DbBackupPanel` 卡（备份/预览弹窗/确认） | **恢复生效必须重启**（原案「原子替换」未说明时机：进程内多连接无法热替换库文件——旧连接继续写旧 inode，新库必然收不到写入分叉）；备份 staging 文件名缀 uuid（并发备份不互踩） | `db::tests::backup` 11 例（roundtrip/篡改拒收/暂存与标记/启动替换五态/导出内核 2 例）+ 前端 3 例 |
| 1-2 | `e0e50430`（覆盖面）+ `cdc979cc`（导出） | manifest 覆盖面 7 项逐项「已含/未含」；聊天记录与作业/提醒 JSON 导出（`bot_history_export` / `scheduled_jobs_export`，与 tasks_export 同形：路径闸 + 写锁 + 原子落盘 + 审计），设置页数据卡加两个导出行 | 导出定为**单向留档**，无导入（聊天/作业恢复走整库备份恢复）——SPEC 已写明口径 | 导出内核 2 例 + 组件测试 |
| 1-3 | `e8a96758` | manifest `secretsReentry`：主四 slot + 按配置枚举厂商 key（与 `bot_get_config` 的 vendor_keys 同口径）+ MCP 服务器机密（`mcp:{id}`）与 OAuth 令牌（`mcp-oauth:{id}`，oauth.rs 补 `oauth_has_token` 探测）的在场性；只记 slot 名与在场性、不读值；探测故障按「未配置」降级 | 无 | 随备份 roundtrip（注入桩）过；真钥匙串探测属实机欠账（ACC-P-25 缺口） |

**验证汇总**（HEAD `da56b01a`）：`cargo test --lib` 2568 passed / 0 failed；前端 vitest 1315 passed（130 文件）；`audit_acceptance_matrix.py` 9 passed（SPEC 6-131~6-134 ↔ 矩阵 ↔ ACC-P-25~P-28 三方对拍）；clippy / fmt / tsc / oxlint / knip 全绿。新功能已登记 SPEC §6 四条（整库备份与恢复 / 聊天记录导出 / 定时作业与提醒导出 / 数据库完整性自检与打开失败告警）。

**批 1 执行期间的四笔连带**：① 前端 knip 抓到 `getDataDirPath` 死导出 → 删（`db_open_data_dir` 返回值已含路径，`db_data_dir` 命令随之失去调用方一并删）；② 备份测试最初借 mock app 开共享测试库，backup API 快照与并行写者互踩（`database is locked`）→ `d18f83df` 改纯 `&Connection` 内核、测试自建库文件；③ schema_tx 测试暴露 `PRAGMA user_version` 每开必写的问题（见 1-4 行）；④ SPEC/矩阵/卡四条新功能同步（见验证汇总）。

## 五、批 2 · 能力面收敛

| # | 事项 | 证据 | 改法 | 规模 |
|---|---|---|---|---|
| 2-1 | MCP 工具无 mutating 分类 | 分类只从 `TOOLS_TABLE` 派生（`registry/schemas.rs:1308-1312`），MCP 不在注册表 → 永不算变更类 | 挂载条目加 `mutating` 标记（服务器 annotations 或按工具名启发式），并入 `mutating_tools()` | 中 |
| 2-2 | MCP 入参审计裸截断 | URL 型工具有裁剪（`dispatch.rs:21-29,48-53,60-65`），MCP 走通用 80/500 字裸截断——入参可含表单密码、令牌、Cookie | `sink_args_preview` / `audit_args_for_log` 加 `mcp_` 前缀分支，按键名（password/token/secret/cookie/key）替换占位符 | 小 |
| 2-3 | MCP 无目的地闸 | `check_destination` 唯一调用点 `bot_web/http.rs:138`；MCP http 端点被列为信任域（`destination.rs:133-142`）；Playwright `browser_navigate` 可任意出网 | MCP 工具层扫 URL 型入参，过 `check_destination`（只拦导航/下载类工具名白名单） | 中 |
| 2-4 | MCP 无确认弹窗/授权档 | `execute_mcp_tool` 签名不含 `interactive`（`mount.rs:277-282`）；`execute_mcp_direct` 直调远端（`mount.rs:406`） | 新服务器首次调用弹一次确认、批准记会话；`interactive=false` 透传做无人值守拒 | 中 |
| 2-5 | per-tool 规则表对 MCP 难用 | 机制在（`dispatch.rs:625` → `bot_fs.rs:70-73`）但默认无规则＝放行；设置页不列 MCP 工具名，名字由 `mcp_{前缀}_{工具}` 生成且可能带 `_2` 消歧后缀（`mcp/config.rs:467`、`mount.rs:147-162`） | 设置页规则编辑器加「MCP 工具」下拉，从 `mount::mcp_mounted_tools()` 取名 | 中 |
| 2-6 | 远程技能包无签名/来源钉死/版本 | `remote.rs` 全文无 sha256/校验/签名；`SkillSource::Zip{url}` 接受任意 https zip（`remote.rs:161-169`）；version 只解析展示 | 装包时算内容指纹落 `skills/<name>/.wmessage-manifest.json`（源 URL + sha256 + 时间），设置页展示来源与指纹；同名重装改「指纹不同需二次确认」 | 中 |
| 2-7 | 远程技能准入核近乎无 | 黑名单只有 5 条中文字面量（`bot_skills/runtime.rs:25-31`），且只查 `description` + `intents`（`manage/create.rs:27-39`），**不查技能正文** | 扫描面扩到正文，换成结构化检查（是否声明 `allowed-tools`、是否 `mode: auto`、是否含脚本附件） | 中 |
| 2-8 | 远程技能装上即生效的影响面大 | 正文进系统提示（`manage/create.rs:221-222`）；`allowed-tools` 空＝不限制（`parse.rs:44-47`、`dispatch.rs:531`）；技能目录进读白名单（`bot_fs.rs:180-183`）；`mode=auto` 时 DSL 无 LLM 参与 | 远程来源的技能默认要求显式 `allowed-tools`（空则按只读工具默认集）；安装确认窗逐项列出将获得的工具面 | 中 |
| 2-9 | UI 自动化危险动作靠关键词 | 关键词表 26 条（`bot_ui.rs:54-84`）；有标题且不命中的按钮直接点（「立即购买」「同意」「授权」「转账」变体都不在表内） | 补关键词是打补丁；改「应用级白名单」——只有用户显式授权过的应用窗口允许无确认点击，其余默认确认 | 中 |
| 2-10 | MCP 无 rlimit/seatbelt | rlimit 只在 `py/rlimit.rs`、seatbelt 只在 `py/seatbelt.rs`；MCP stdio 只有启动器白名单 + env + cwd + 进程组（`mcp/manager.rs:777-820`） | **列为专项，不进本轮**：给 MCP 子进程加 OS 级资源闸牵动所有 MCP 服务器的兼容性，需单独立项与实机回归 | 大 |

> `mount.rs` 的行号已被 0-1 与后续计数改动挪动；2-4 / 2-5 按现码复核。

### 5.1 执行结果（2026-12-11，`aa704187..147401b1`）

| # | 提交 | 实际改法 | 与原案的偏离 | 锚点 / 验证 |
|---|---|---|---|---|
| 2-1 | `aa704187` | `McpMountedTool`/`McpToolRef` 加 `mutating` 标记；`classify_mutating`（annotations 优先：read_only=true 恒否、destructive 缺省按规范默认判是、additive 判是；无 annotations 按名字分段**包含**匹配启发式）；registry 加 `is_mutating_tool`（内置表 + MCP 合并判定）；`mutation_succeeded` 与主循环自检触发改走它 | 名字启发式从分段全等改为**包含**匹配（复合动词段 deleterow/batch_create 也命中；误判代价只是多一次收尾自检） | mount.rs 2 例（判定矩阵/挂载标记）+ 既有 standalone 重建测试仍过 |
| 2-2 | `f8883864` | `redact_mcp_args`（password/token/secret/cookie/key 小写包含匹配 → `***`；非 JSON 原样）接进三个 sink 面（sink_args_preview 80 字 / audit_args_for_log 500 字 / sink_args_full 500 字） | 无 | dispatch 1 例（三 sink 同源 + 非 JSON 透传 + 内置工具不脱敏） |
| 2-3 | `3ab4465d` | `MCP_NAV_NAME_HINTS`（navigate/goto/download/fetch/browse/url 分段包含）触发；`collect_arg_urls` 递归收集 http(s) URL；逐个过 `check_destination`（bot_web 顶面新转出 `check_destination`/`DestOutcome`） | 只闸**入参** URL；服务器内部重定向宿主不可见（归 2-10 专项边界） | mount 2 例（导航类匹配/URL 收集） |
| 2-4 | `3ab4465d` | `confirm_server_once`：会话级批准缓存（OnceLock Mutex HashSet，(session, server_id)）；yolo 整层跳过（显式全放行，与目的地闸同口径）；无人值守 interactive=false 直接拒；确认走既有 `ask_user_confirm`；dispatch 穿 `interactive` 给 MCP 路由 | 无 | mount 1 例（批准缓存会话隔离）；弹窗流属实机 |
| 2-5 | `3ab4465d` 前端 `a306cd7e` | `mcp_mounted_tool_names` 命令 + 规则编辑器 input 挂 datalist 补全（含 `_2` 消歧后缀真实名）；读取失败空清单不炸 | 无 | BotApiSection.test 2 例；全量前端过 |
| 2-6 | `16790095` | `skill_content_fingerprint`（逐文件 sha256 按相对路径排序整体再 sha256）落 `skills/<name>/.wmessage-manifest.json`；同名重装指纹不同走**二次确认**（无清单的旧版安装按「不同」）；设置页技能清单展示来源与指纹（`SkillInfo` 加 `remoteSource`/`contentSha256`） | 无 | remote/tests 2 例（内容寻址/子目录参与） |
| 2-7 | `16790095` | `validate_created_meta` 正文同款黑名单扫描（截断口径 MAX_SKILL_BODY 与运行时一致） | 无 | 随 bot_skills 241 例过 |
| 2-8 | `16790095` | `REMOTE_SKILL_DEFAULT_TOOLS`（8 个只读工具）兜底未声明 allowed-tools；确认窗（抽 `confirm_install` 辅助）逐项列 intents/mode/allowed-tools/脚本附件四项事实；`count_script_files` 按扩展名统计 | 无 | remote/tests 1 例（脚本统计）+ 指纹/二次确认流属实机 |
| 2-9 | `147401b1` | 删 26 条危险关键词表与 `detail_is_dangerous`（`contains_word` 保留给敏感输入闸）；`ui_trusted_apps` 进 BotConfig（save 侧 `sanitize_ui_trusted_apps` 清洗）；`app_is_trusted_in` 字面精确比较；ui_click/ui_type 的确认判定 = 名单（`click_needs_confirm(trusted)`）；确认弹窗文案抽 `click_confirm_detail` 纯函数并附名单入口提示；设置页 bot 分区加信任应用编辑（textarea 一行一个） | 无标题控件的 fail-closed 在白名单外场景自然成立（整窗不信任）；敏感输入闸独立不受名单影响 | bot_ui 3 例（判定/精确匹配/detail 文案）+ commands 1 例（清洗） |

**验证汇总**（收尾 HEAD）：`cargo test --lib` 2577 passed / 0 failed；前端 vitest 1317 passed（131 文件）；61 道对拍门禁全绿（SPEC 6-135~6-137 ↔ 矩阵 ↔ ACC-P-29~P-31 三方对拍）；clippy / fmt / tsc / oxlint / knip 全绿。

**批 2 执行期间的三笔连带**：① 2-5 的 useEffect 兼容测试桩 undefined 返回（SettingsPage.test 8 例被炸）→ 非数组不落状态 + 卸载后不写（`a306cd7e`）；② `remote.rs` 落到 1516 行超 1500 红线 → 测试外移 `bot_skills/remote/tests.rs`（A 类纯搬移，1115 + 403）；③ 模块地图与 SOP §3.1 行数列随批 2 文件变动同步（audit_module_map / audit_sop_baseline 两道门禁兜住）。

## 六、批 3 · 验证债收口

**3-1 台账补登（本轮新核出的三条，台账零命中）**

| 事项 | 证据 | 处置 |
|---|---|---|
| **预算轴被结构性绕开**（M190/M192 受限） | `realmachine-smoke-report-2026-11-15.md:55-58,121,130,256`：200 轮 / 400 工具双轴（`constants.rs:23,25`）被「并行 tool_calls 批发 + 父级拆分 + 收尾 JSON 超长被截」三连绕开，`budget_exceeded` 行两次构造不出；熔断恢复链只认这一行 → 恢复链在批量任务场景不可达。报告已给建议：预算计数对「父级拆分后合计」或对并行同参批做合并计数。⚠️ **2026-12-12 更正（以台账 A-8 为准）**：三连里只有两条成立——①并行批**不绕计数**（`bot_model_loop/core.rs:831` 逐调用循环内 `:960-961` 逐次 `function_calls_total += 1`，并行批发 10 个就计 10；`fuse.rs:55-58` 注释同口径；计数器每条循环从 0 起 `core.rs:105`、cap 取 `MAX_FUNCTION_CALLS = 400` `constants.rs:25`）；②**父级拆分**才是绕开机制（子 agent 与主会话同一套阶梯 `core.rs:844`，各自从 0 计、同 cap）；③收尾截断落的是 `result_json_unparseable` → failed，**不是** `budget_exceeded`（后者靠正文熔断标记判 `bot/subagent_repair.rs:478-503`；模型自报 `budget_exceeded` 反而落 Failed `:556-558`；已有「补答一次」`bot/subagent_runner.rs:295`） | **补登台账**（不是新发现，是漏登）。修法属口径拍板，单列一项；重复调用闸在子 agent 语境几乎不触发同条登记。口径已于 **2026-12-12 拍板：不做家族合计**（见 §6.1 与台账 A-8） |
| **31 行「未验且仅 L2」不在任何队列** | 矩阵 130 行、未验 118；队列生成器池子是 `状态=="未验" and "L1" in 验收层`（`gen-acceptance-queue.py:33`）+ 缺口说明须含「缺实机：」（`:38`）。31 行 L2-only 被排除，其中 13 行写「无实机卡」、2 行写「负向卡」 | 队列口径补一档「仅 L2」：这些行没有 L1 可先核，本该是最容易跑的，却既没进 11-25 核验轮也不在队列里 |
| **L0 门禁行 3-60 未验** | 矩阵 3-60「新增代码不得再走 blanket 降级」验收层 L0、状态未验；缺口说明自认判据 4（反向注入验证）与判据 5（每处 `audit-ok` 逐条说理由）无自动化也无执行记录 | 补判据 4 的反向注入用例；判据 5 逐条过一遍 `audit-ok` 标注 |

**3-2 验证基础设施自身在漂**

| 事项 | 证据 | 处置 |
|---|---|---|
| 4 个审计脚本未接门禁 | `test-all.sh:22-33` 只点名 9 个 pytest + `audit_no_eval.py`；`audit_config_write_migration.py`、`scripts/audit-card-greps.py`、`scripts/gen-acceptance-queue.py`、`scripts/tool-hotspots.py` 都不在 | 逐个评估接进 `test-all.sh`；`gen-acceptance-queue.py` 尤其该接——矩阵改了不重新生成，队列与矩阵会互相矛盾 |
| 卡面判据锚点漂移 1 条 | `audit-card-greps.py` 320 条判据、实机待跑 43、**待查 1**：`ACC-P-23` 的 `grep -n "no_auth_vendors.retain" bot/config/commands.rs` 已 grep 不到——f986336c 把它抽成了 `commands.rs:241` 的 `drop_vendor_from_no_auth` 纯函数 | 重锚到新函数；这条正是台账 D-8「锚点随代码挪动」的同族 |
| 变异脚本健康 | 12 个锚点干跑全部生效（0 NO-OP、0 文件缺失、0 行号越界），D-8 的修复撑住了 | 无需动，作为对照基线 |

**3-3 实机欠账（按台账）**

- **C-11**：86 行未验∧含 L1（L1 全过只缺实机 33 / L1 也缺 53）。53 条先补自动化再跑实机，否则结论没有长期约束力。
- **C-1**：8 张冒烟卡（M204–207 OAuth 全链 / 恶意服务器 / 钥匙串真实读写 / elicit-demo 重建，M217–219 MCP 生命周期，M228 官方 SDK 按会话复用）。
- **C-2 Windows 总缺口**（文档自认「当前最大的结构性缺口」）：W04–06 / W10–12 / W19–29 未跑；W01–09 只在 10-22 跑过一次；F-2 限额待实机；D-19 启动缺列报错未定位。
- **C-3 / C-4 / C-5 / C-7 / C-8 / C-9 / C-10**：O-1~O-4 复验、溢出 I/J、eval 基线（13 用例 12 PASS 1 FAIL，M3 基线待充值）、11-08 四批无卡覆盖、M222(b) 与 V208、S-1/S-2 数值闸、钥匙串 ACL 三件。

### 6.1 执行结果（2026-12-11，`654d0382..db912e4a`）

**3-1 台账补登**（`docs/OUTSTANDING-LEDGER-2026-11-21.md` 四条，台账零命中 → 收拢进总账）：

| 条 | 落点 | 状态 |
|---|---|---|
| 预算轴被结构性绕开（恢复链在批量场景不可达；⚠️ 2026-12-12 更正：并行批发**不绕计数**，真机制是**父级拆分**，收尾截断落 failed 而非 `budget_exceeded`——详见台账 A-8） | **A-8（2026-12-12 拍板不做家族合计）**：安全网保持「每次请求一张网」——400 是单次请求的刹车（`function_calls_total` 是 `run_model_loop_core` 循环局部量 `core.rs:105`，主聊天 / 任务执行 / 逐步执行 / 子 agent 各自从 0 起）、父级拆分消耗父会话自己的额度（`spawn_subagent` 照常计数，收尾窗五项 `constants.rs:199-206` 不放行派发）、瞬时并发已有硬闸（每会话 2 / 全局 3 `constants.rs:314-316` + 停滞 600s）；家族合计要跨会话树聚合，且与按「行」粒度的恢复链 / `resume_subagent` 冲突。**重立项触发条件**：实机工单证明父级拆分导致总量失控且父会话自身未熔断。**剩余**：M190/M192 实机欠账不依赖本口径（`fuse_cap_override` + 桩）；重复调用闸那半条仍开放 | 闭环（口径拍板） |
| 31 行「未验且仅 L2」不在任何队列 | **B-15（已闭环）**：队列口径补「仅 L2」档（`pool_l2`，缺口说明整段进第二张表）并重生成队列 | 闭环 |
| L0 门禁行 3-60 未验（判据 4/5 无自动化） | **B-16（已闭环）**：见下 | 闭环 |
| 卡面判据锚点漂移（ACC-P-23 `no_auth_vendors.retain` grep 不到；audit-card-greps 对待查恒返回 0——D-8 同族） | **D-14（已闭环）**：按现码重锚 + 工具加牙 | 闭环 |

**3-2 验证基础设施收编门禁**（`654d0382`）：

- 四个未接脚本全部进 `test-all.sh`：`audit_config_write_migration.py`（pytest 形态，+2 用例）；`audit-card-greps.py`（直调 + **加牙**——待查非零退出，此前漂移只打印不拦）；`gen-acceptance-queue.py --check`（新加比对形态：不落盘、队列与矩阵不一致非零退出——矩阵改了不重生成队列当场红）；`tool-hotspots.py`（可跑性守卫）。对拍形态从「pytest 9 + 守卫 1」扩到「pytest 11 + 守卫 4」。
- `ACC-P-26` 负向判据改用工具的「0 命中」豁免词表（原写「零命中」不在豁免正则里，是我批 1 写卡时的口径漂移）。
- 实机队列重生成（124 行 = 含 L1 主队列 + 仅 L2 第二张表）。

**3-1c 的 L0 行 3-60 全自动化**（`db912e4a`）：

- 防线本体从 test-fast.sh 内联抽成 `scripts/check-blanket-downgrade.sh`（独立直跑形态，test-fast 步骤 0.5 调它，退出码/输出契约不变）。
- 判据 4 反向注入 + 判据 5 audit-ok 理由核查落成 `tests-audit/audit_blanket_downgrade.py` 四例：注入 blanket 行必被拦（退出码非 0 且打印命中行）/ 行内带 audit-ok 放行（「行内」语义由失败用例钉死）/ 干净工作区通过 / audit-ok+blanket 代码行必须带 ≥6 字符理由。接 test-all.sh 提交即跑。
- 矩阵 3-60 转通过；卡 ACC-E-04 判据/证据/缺口段同步。

**3-3 实机欠账**：全部维持台账原状（C-1/C-2/C-3/C-4/C-5/C-7/C-8/C-9/C-10/C-11），本批不跑——批 0/1/2 的新增实机面已并进各卡缺口位（ACC-P-25~P-31）与 C-11 队列（仅 L2 档补录后队列 124 行）。

**验证汇总**（收尾 HEAD）：`cargo test --lib` 2577 / vitest 1317 全绿；对拍 **65 项**全绿（61 + 反向注入四例）；test-all.sh 全量过（新四守卫在内）。

## 七、批 4 · 可感知性与性能

| # | 事项 | 证据 | 改法 |
|---|---|---|---|
| 4-1 | 三处静默/弱信号失败 | ① macOS 通知未授权静默失败、仅 `console.error`（`App.tsx:384-395`）；② 语义记忆降级只 `eprintln!`（`memory/embed.rs:113-117`）；③ 屏幕录制未授权时 `screencapture` 成功但产物是壁纸，只校验 `size>0`（`bot_desktop.rs:333-334,449-452`）——模型可能把壁纸当屏幕内容 | ①②各补服务告警通知；③截图前用 `CGPreflightScreenCaptureAccess` 预检，未授权直接返 `permission_gap_notice` |
| 4-2 | mac 打包版语义记忆静默降级 | 嵌入模型解析只查 env → exe 同目录 → 仓库根（`memory/embed.rs:64-74`），macOS 资源在 `Contents/Resources/` | 解析链补 `resource_dir()` 一档 |
| 4-3 | 无首次运行引导 | 全仓无 onboarding；权限引导只有工具侧文案；托盘图标未 `set_icon_as_template`（`lib.rs:735`）→ macOS 菜单栏不随深浅色自适应 | 首启一次性检查卡（通知授权 / 辅助功能 / 屏幕录制 / 模型目录 / API Key 五项状态 + 跳转）；托盘加 `set_icon_as_template(true)` |
| 4-4 | 长会话全量加载 + 全量渲染 | `bot_history_load` 无 LIMIT（`db/bot_history.rs:59-65`，上限每会话 2000 行）；前端 `MessageList` 全量 map、无虚拟化（`MessageList.tsx:709-715`） | 先加载最近 N 条 + 向上滚动补齐，或直接上虚拟列表 |
| 4-5 | 任务与通知全表 | `tasks load_all` 无 LIMIT（`db/tasks.rs:571-575`）；`notifications_list` 无 LIMIT（`notifications.rs:178-189`）；trace 已有 500 上限 | 通知页补 LIMIT + 分页；任务表加归档/删除索引，归档与回收站按需查 |
| 4-6 | 启动链路有同步 DB 调用 | `sweep_zombie_subagents` 同步 `open_db`（`lib.rs:635` → `bot_orchestrator.rs:602-612`） | 挪进 `spawn_blocking` |
| 4-7 | 无磁盘占用展示 | 全仓无占用入口；`AI_Gen_Files` 无清理（拍板为用户资产） | 设置页加只读体积行（库 / `AI_Gen_Files` / apps / overflow / checkpoints 各多大） |

### 7.1 执行结果（2026-12-12，批 4 七条全落地）

| # | 实际改法 | 与原案的偏离 | 锚点 / 验证 |
|---|---|---|---|
| 4-6 | 清扫挪 `spawn_blocking`；派发器 spawn 挂清扫完成之后——顺序约束由 chain 保证 | 保证方式从「同步跑完」改为「chain 完成后再 spawn」，语义等价 | clippy/fmt 绿 |
| 4-1 | 三处静默失败转服务告警：通知授权被拒 → `frontend_service_alert`（先收后插）；嵌入引擎失败 → `memory::embed::startup_selfcheck`（照 ort_env/db_integrity 口径）；录屏未授权 → `CGPreflightScreenCaptureAccess` 预检直接给 permission_gap_notice | ③从「截图后校验文件」改为「截图前预检」——壁纸是「进程成功+产物非零」挡不住的 | embed 解析链 1 例 |
| 4-2 | `pick_model_dir` 补 `Contents/Resources/` 档（exe 在 Contents/MacOS 时上翻一层） | 未用 `resource_dir()`（AppHandle 穿线太深）——按 exe 路径推导 bundle 根，纯函数可测 | `pick_model_dir_falls_back_to_bundle_resources` |
| 4-7 | `disk_usage_report` 命令（库三件 + 产物/程序/溢出/快照递归统计）+ 数据卡只读行 | 无 | DbBackupPanel 1 例 |
| 4-5 | 通知列表补 `NOTIF_LIST_LIMIT`=500 + limit 参数；**任务索引未做**：tasks 读路径是全表 load + 内存过滤，索引无可服务的查询，按需查属架构改动转台账（B-17） | 任务索引偏离 | notifications 11 例 |
| 4-4 | `bot_history_load_page`（倒序窗口+ord 游标+hasMore）+ `historyPager` + 「加载更早」按钮；init/switch 走分页，openExecSession/收尾仍全量（按钮诚实隐藏）；全量读取保留给终稿等待/回放 | 未上虚拟列表（取 plan 的「或」分支）；PagedRow 用 serde flatten 附 ord 不搅浑写路径语义 | `history_page_returns_recent_window_with_cursor` + 前端 1318 例 |
| 4-3 | `onboarding_probe` 命令（辅助功能/屏幕录制 C 查询 + 模型目录）+ `OnboardingCard` 五项状态卡（「知道了」落 localStorage）+ 托盘 `icon_as_template(true)` | 无 | OnboardingCard 2 例 |

**4-5 任务索引的偏离（台账 B-17）**：复核发现 tasks 读路径是**全表 load + 内存过滤**（前端 applyArchiveRule、迁移扫描都在内存做），没有按 archived/deleted 过滤的 SQL 可让索引服务；按需查是把 load 路径拆成「活跃/归档/回收站」的架构改动，超出本批。已登记台账转专项。

**验证汇总**（批 4 收尾）：cargo 全绿 / vitest **1320**（132 文件）/ 65 道对拍全绿；SPEC 6-138~6-141 ↔ 矩阵 ↔ ACC-P-32~P-35 三方对拍；clippy / fmt / tsc / oxlint / knip 全绿。

**批 4 执行期间的连带**：ChatPanel 测试桩批量补 `bot_history_load_page` 分支（11 个测试文件——init/switch 路径走分页后，桩里的非空历史行必须从 page 命令出）；`CommandError::from` 降级防线当场拦住分页命令的 join 错误映射（改显式 Internal——防线有牙的实证）。

## 八、暂缓项

- **多窗**：现状仅扇出就绪（单窗口、`get_webview_window("main")` 硬编码）。立项前置可先做：窗口标签抽常量、`tasks-updated` 与 `toggle-theme` 从 `emit_to("main")` 改广播 + 前端按 `MutationOrigin` 过滤。UI 本身另立项（台账 C-6）。
- **macOS 签名与公证**：`signingIdentity: "-"`、无 hardenedRuntime / entitlements / 公证。台账 A-7 已拍板不做（自用场景）。**触发条件**：真要分发给别人时重新立项。注意台账写「剩 macOS dmg」不准确——dmg target 已配置，缺的是签名/公证/实机出包。

## 九、不做清单

远端操控（用户约束）；台账 §四全部拍板不做项；`SPEC.md:180` 的 D1（`fetch_url` 不纳入目的地闸，触发条件已写「出现实机工单再评估」）；`AI_Gen_Files` 清扫（拍板为用户资产）；macOS Developer ID（触发条件见上）；工作项每回合一行（台账 B-14 拍板转专项另立）。

## 十、风险与取证边界

原案基于只读静态取证，**未跑任何构建/测试/实机**。规模估计是按改动面与需补锚点数的粗估，不是排期。两处判定是静态推理、需运行期确认：`copy_legacy_db` 的不可达（依赖 `probe_dir` 在非 cargo-target 分支恒返回 `app_data`）、以及 Windows 侧 seatbelt/rlimit 缺失。

批 0 执行后的补充（这几条**都还没实机跑过**，按台账口径属实机欠账，本文件不另记）：

- **0-3 的真钥匙串往返**：单测全走内存桩，`SystemUiTokenStore` 的真实读写未执行。要在本机验一次：设置页开/关该开关 → `runtime/flags/ui-enabled.flag` 内容是否等于钥匙串条目 → 连调两次 UI 工具（第二次会不会弹授权框）。
- **0-3 的屏障边界**：只在 macOS 有意义——Windows 上同用户进程可用 `CredRead` 读令牌，相对现状无改善；`run_python` 子进程能否读到令牌**未验证**（`py/seatbelt.rs` 的 profile 里没有钥匙串规则）。
- **0-3 的升级行为**：老版本写的 flag 内容是 `1`，升级后判为未开启（fail-closed，不自动迁移），需到设置页重开一次。
- **面板观感与真服务器**：`11073326` 的「宿主已屏蔽」标记与计数口径只由单测 + 变异钉住，没连真 Playwright MCP 服务器验过，也没看过设置页渲染。
- **`mcp.tools_discovered` 审计**仍记服务器侧原始条数，与面板的挂载口径差 1 是设计（发现口径 vs 挂载口径），不是 bug。
- **全局 `MAX_TOTAL_MOUNTED_TOOLS = 512`** 触顶时靠后的服务器整台被截掉，单台计数反映不了这一层（既有限制）。
