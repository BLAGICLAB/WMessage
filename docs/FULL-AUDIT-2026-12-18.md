# 全量审计与评分（2026-12-18）

> 范围：wmessage 全仓（`src-tauri/src` 385 文件 / 165,830 行 Rust；`src` 377 个
> ts/tsx / 78,678 行；10 个 Python；docs 416 文件 / 81MB）。
> 基线：commit `950f3706`（2026-12-18）。工作区仅有 3 份未跟踪文档
> （`docs/CODE-REFINEMENT-PLAN-2026-12-17.md`、`docs/VOICE-INPUT-DESIGN-2026-12-17.md`、
> `docs/VOICE-INPUT-RESEARCH-2026-12-17.md`），无源码改动。
> 方法：**只读审计，未修改任何业务代码**。先实跑全量门禁取基线，再分模块定向读码，
> 所有发现逐条回源码亲验并带 `file:line`。
> 说明：本轮 4 个并行只读审计子代理因 Token Plan 用量上限中断（错误码 2056），
> 报告中的发现全部由主会话直接读码核实；未做实机测试。本轮未新增/修改任何业务代码，
> 只新增本报告文件。

---

## 一、总评：8.3 / 10

与两次历史评分对比：

| 时点 | 对象 | 得分 |
|---|---|---|
| 2026-10-24 | Agent 内核专项 | 8.2 / 10 |
| 2026-12-17 | 全仓精炼度专项 | 8.1 / 10 |
| **2026-12-18（本轮）** | **全仓 8 维全面审计** | **8.3 / 10** |

| # | 维度 | 权重 | 得分 | 结论 |
|---|---|---|---|---|
| 1 | 功能正确性与运行时稳定性 | 20% | 8.2 | 主链路稳定；`/compact` 失败清屏（P1）与 DST 触发偏移（P2）拉低 |
| 2 | 安全与隐私边界 | 20% | 8.4 | 纵深防御体系完整；CSP `object-src` 因缺分号失效（P2，防线回退非新洞） |
| 3 | 数据可靠性与崩溃一致性 | 15% | 8.0 | 原子写/单写者锁/备份恢复底子厚；锁纪律 1 处失守 + 备份非原子 + retry 列漏写 |
| 4 | 架构与模块化 | 15% | 8.8 | 385 个 Rust 文件全部 <1500 行；模块地图/命名空间门禁齐；拆分批次已收尾 |
| 5 | 代码质量与精炼度 | 10% | 8.2 | 无死代码/无 TODO 堆积；oxlint 25 条已知 warning；少量 stale 注释级问题 |
| 6 | 测试与门禁有效性 | 10% | 8.8 | 2865 Rust + 1366 前端 + 65 对拍；clippy/tsc/knip/machete 全绿；守卫能抓真问题 |
| 7 | 文档与工程治理 | 5% | 7.2 | 文档体系极厚但账实漂移显眼（README/SPEC/testing.md/AGENTS 超预算） |
| 8 | 依赖与仓库卫生 | 5% | 7.5 | 依赖干净（machete/knip/npm audit 0 漏洞）；仓库携带 81MB 文档归档与 70MB+ 二进制资产 |

加权计算：`8.2×20% + 8.4×20% + 8.0×15% + 8.8×15% + 8.2×10% + 8.8×10% + 7.2×5% + 7.5×5%`
= `1.640 + 1.680 + 1.200 + 1.320 + 0.820 + 0.880 + 0.360 + 0.375 = 8.275 ≈ 8.3`。
（8 维等权算术平均为 8.26，同为 8.3，口径不敏感。）

**一句话结论**：工程底子（门禁、架构、测试、安全纵深）处于高水位，未发现 P0；
本轮发现 1 项 P1 + 5 项 P2 + 4 项 P3，集中在「边界状态处理」与「文档账实」，
无一为阻断级问题。

---

## 二、门禁与基线实测

| 检查 | 结果 |
|---|---|
| `bash scripts/test-all.sh`（日志 `/tmp/wmessage-test-all-2026-12-18.log`，总耗时 61s） | **EXIT=0** |
| └ `cargo nextest run` | **2865 passed / 12 skipped**，0 failed（12 binaries） |
| └ `npm test`（vitest） | **136 文件 / 1366 tests passed** |
| └ tests-audit | **65 passed**（11 个 pytest 用例 + 4 个独立守卫） |
| `cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings` | **0 警告** |
| `cargo machete src-tauri` | 无未用依赖 |
| `npx tsc --noEmit` | **0 错误** |
| `npx --no-install knip --no-progress` | 无输出（干净） |
| `npx oxlint src` | 0 error / **25 warning**（与 12-17 精炼计划登记一致） |
| `npm audit --omit=dev` | **0 漏洞**（prod 165 / dev 367 / total 533） |
| 死代码 / TODO 扫描 | 生产代码仅 1 处 TODO 类注释（`bot/tools/http.rs:51`，良性说明） |
| 源码规模 | Rust 385 文件 165,830 行；前端 377 ts/tsx 78,678 行；Python 10 文件；`src/ui/main.css` 1391 行 |
| 最大文件 | Rust 最大 `db/trace/tests.rs` 1434 行、`bot_model_loop/tests/guard.rs` 1426、`bot/subagent_runner.rs` 1337（全部 <1500）；前端最大 `App.test.tsx` 1139、`ChatPanel.tsx` 1122 |
| 内置工具 | `BUILTIN_TOOL_COUNT = 70`（`src-tauri/src/bot/registry/schemas.rs:379`）；主可见 67（70 − 3 个 `SUBAGENT_ONLY_TOOLS`，`schemas.rs:1112`） |

---

## 三、发现清单

严重度口径：**P0** 阻断/数据不可恢复；**P1** 用户可见的功能缺陷；**P2** 边界条件下
的可复现缺陷或防线缺口；**P3** 轻微/文档/卫生。所有条目已对照
`docs/OUTSTANDING-LEDGER-2026-11-21.md` 与往期 `agent-audit-*` 确认**未登记、非重复**。

### P1-1 `/compact` 失败时把整段可见消息替换成一条错误提示

- **位置**：`src/components/ChatPanel/useChatSend.ts:149-156`
- **证据**：catch 分支注释写着「压缩失败不动库（原历史完好），只提示」，但实际执行
  `if (sessionIdRef.current === sid) setMessages([note]);`（`:155`）——把当前视图的
  全部消息替换为单条 `⚠️ 压缩失败：…`。`bot_compact` 成功但随后
  `bot_history_replace_summary`（`:139-142`）失败时也走同一 catch，同样清屏。
- **影响**：数据库内原历史完好，切会话或刷新可恢复，因此**不是数据丢失**；但界面
  与注释承诺相反，用户会误以为历史被清空、丢失当前阅读上下文。常规命令路径可复现。
- **建议修法**：失败时不触碰 `messages`，改用 `addHint(...)` 或追加一条错误气泡
  （保留原消息列表）；并把「失败保留原历史」写成前端单测断言。

### P2-1 `scheduled_job_update` 清空重试状态未落库

- **位置**：`src-tauri/src/db/schedule_jobs.rs:454-459`；
  `src-tauri/src/db/schedule_jobs/queries.rs:81-89`
- **证据**：更新命令在内存里把 `job.retry_at = None; job.retry_count = None;`
  （`schedule_jobs.rs:455-456`，注释「配置变更 → 重试状态失效（下一周期从零计）」），
  但 `upsert_scheduled_job` 的 `INSERT ... (id, content, schedule, sched_last, enabled,
  created_at, updated_at, pause_on_failure, retry_max, mode, kind, app_id, app_params)`
  与 `ON CONFLICT(id) DO UPDATE SET ...`（`queries.rs:82-89`）**均不含 `retry_at` /
  `retry_count` 两列**。旧重试时间与计数原样留在库里。
- **影响**：用户编辑一个处于失败重试中的作业后，期望重试状态清零、按新配置从零计；
  实际仍按旧 `retry_at` 提前重试并沿用旧 `retry_count`（可能提前触发自动暂停）。
- **测试缺口**：`db/schedule_jobs/tests.rs:320` 的
  `upsert_persists_retry_policy_columns` 只验证 `retry_max` / `pause_on_failure`，
  未覆盖 `retry_at` / `retry_count`。
- **建议修法**：把两列加入 INSERT 值与 `DO UPDATE` 列表（并补回归断言，含编辑路径
  `retry_at=None` 后读回为 `None`）。

### P2-2 `notifications` pending 清扫未持写锁（守卫被立即丢弃）

- **位置**：`src-tauri/src/notifications.rs:546`
- **证据**：`crate::db::lock_db_write();` 作为语句调用，返回的 `DbWriteGuard` 立即
  Drop——互斥锁当场释放、线程本地持锁标记 `HOLDING_DB_WRITE` 清零，随后
  `open_db` + `sweep_stale_pending`（`UPDATE notifications ...`，`notifications.rs:517-532`）
  实际在**无锁**状态下执行。全仓仅此一处未绑定守卫（其余调用均为 `let _g = ...`，
  `grep` 验证）；`DbWriteGuard` 未标 `#[must_use]`，所以 clippy 不会报。
- **影响**：清扫 UPDATE 可与其它写者并发，靠 2s `busy_timeout` 兜底；极端并发下
  可能 `SQLITE_BUSY` 丢一次清扫（只记 `pending_sweep_fail`），并破坏单写者契约。
- **建议修法**：改为 `let _g = crate::db::lock_db_write();`；顺手给
  `DbWriteGuard`（`src-tauri/src/db/mod.rs:386-394`）加 `#[must_use]`，让编译器拦住
  同类漏绑。

### P2-3 整库备份写目标非原子、且不走导出路径闸

- **位置**：`src-tauri/src/db/backup.rs:428-453`（`write_backup_zip`）、
  `backup.rs:354-425`（`backup_core_in`）、`backup.rs:729-767`（`db_backup` 命令）
- **证据**：`write_backup_zip` 直接 `File::create(target)`（`:438`）边压缩边写用户
  选定路径；失败/中断会留下半份 zip，且同名旧备份已先被截断。`backup_core_in` 的
  cleanup 只清 staging（`:422-423`），不处理 target。`db_backup` 只校验非空
  （`:731-738`），不走 `check_export_path_gate`（对比 JSON 导出 `run_json_export`
  在 `backup.rs:933-943` 有路径闸 + 写锁 + `atomic_write`）。
- **影响**：导出失败可能毁掉用户已有的同名备份；目标路径为符号链/含 `..` 时无
  防护（同仓其它导出都有闸与原子写，口径不一致）。
- **建议修法**：在目标同目录写临时文件 → 成功后 `rename` 覆盖；对 target 做基础
  路径校验（非空、无 `..`、父目录存在且为目录、拒绝符号链）；在命令层补审计/或复用
  统一导出壳（zip 可按扩展名开单独入口）。

### P2-4 CSP 缺一个分号，`object-src 'none'` 实际失效

- **位置**：`src-tauri/tauri.conf.json:21`
- **证据**：生产 CSP 字符串为 `... style-src 'self' 'unsafe-inline'; font-src 'self'
  object-src 'none'; base-uri 'self'; frame-ancestors 'none';`——
  `font-src 'self'` 与 `object-src` 之间**缺分号**，`object-src 'none'` 被合并进
  `font-src` 的源列表（无效源被浏览器忽略），`object-src` 指令实际回落
  `default-src 'self'`。该写法来自 `354ee358`（2026-10-08 CSP 收紧）的追加笔误。
  同目录 `src-tauri/tauri.csp-verify.json` 是旧 CSP 快照（只含到
  `font-src 'self'`），没有这四项，无法对拍发现回归。
- **影响**：纵深防御回退（并非新开洞，`default-src 'self'` 仍在）；若未来有 `<object>`
  / 插件类嵌入面，隔离弱于设计意图。
- **建议修法**：改为 `font-src 'self'; object-src 'none'; base-uri 'self';
  frame-ancestors 'none';`；同步更新 `tauri.csp-verify.json` 或加源码/配置守卫。

### P2-5 调度 `daily` / `weekly` 跨 DST 偏移 1 小时

- **位置**：`src-tauri/src/bot_scheduler/schedule_time.rs:92-95`（daily）、
  `:107-112`（weekly）
- **证据**：`occ = resolve_local(after.date_naive() ...)` 之后用
  `occ += chrono::Duration::days(1)` / `(7)`。chrono 0.4.45（Cargo.lock 实锁）的
  `DateTime<Local> + TimeDelta` 走绝对时间相加（UTC 时钟），跨夏令时切换日本地墙钟
  会偏移 1 小时；而 `resolve_local` 的 DST 处理只作用在初始目标日，`+days` 后未再
  解析。`monthly` 分支逐日重算（`:125-138`）不受影响。单测注释
  `bot_scheduler/sched_tests.rs:139-141` 自认「单测环境（国内无 DST）只能锁正常路径」。
- **影响**：有 DST 的时区里，daily/weekly 在切换日会在错误本地时刻触发（春拨晚
  1 小时；秋拨早 1 小时后，同一 `sched_last` 再算仍可能给出当日目标时刻，存在同日
  二次触发风险）。中国时区无 DST，本地用户不受影响。
- **建议修法**：不用绝对 `+days`，改为对 `NaiveDate` 加天数后重新
  `and_hms_opt(h, m, 0).and_then(resolve_local)`（与 monthly 同构），并补一条可注入
  时区/日期的单测（至少用 `FixedOffset` 或直接测日期推进逻辑）。

### P3-1 `useChatSubagents` 失败分支无会话守卫

- **位置**：`src/components/ChatPanel/useChatSubagents.ts:52`
- **证据**：`.then(...)` 内有 `if (sessionIdRef.current === sessionId)` 守卫（`:48-50`），
  但 `.catch(() => setSubagents([]))` 无条件清空。
- **影响**：切会话后旧会话的 `list_subagents` 请求若失败晚到，会清掉新会话已加载的
  子 agent 列表（竞态，窗口小）。**建议**：catch 内同样判断
  `sessionIdRef.current === sessionId`，或统一在 `.then` 内按 `Array.isArray` 处理失败。

### P3-2 `newSession` 未同步 `sessionIdRef`

- **位置**：`src/components/ChatPanel/useChatSessionActions.ts:129-141`
- **证据**：`newSession` 只 `setSessionId(s.id); setMessages([]);`（`:134-135`），未像
  其他入口那样同步 `sessionIdRef.current = s.id`（对比 `:84`、`:198`、`:226`）；
  渲染后由 `ChatPanel.tsx:287-289` 的 `useEffect` 兜底同步，存在 commit → effect
  之间的短暂窗口。
- **影响**：极小窗口内若有异步回调/流事件读取 ref，可能仍指向旧会话。**建议**：
  在 `setSessionId` 旁同步写入 ref，保持与其它入口一致。

### P3-3 文档账实漂移（成组）

| 文档 | 现状 | 实际 |
|---|---|---|
| `README.md:9` | 子 agent「预算三硬顶（轮数/工具调用/墙钟）」 | 墙钟/档位已于 2026-10-28 撤销，现仅 `MAX_ROUNDS=200` / `MAX_FUNCTION_CALLS=400`（见 `AGENTS.md:42`、`docs/AGENT-BUDGET-SIMPLIFICATION-DESIGN-2026-10-28.md`） |
| `README.md:8` | 「43 个主可见工具」 | 67 个（70 − 3，`schemas.rs:379,1112`） |
| `README.md:93` | `Rust lib 1400+ 例`、`前端 670+ 例` | 全量 nextest 2865 例；vitest 136 文件 / 1366 例 |
| `README.md:21,73,118,127-128` | 便携模式（数据随 exe 走等） | 已退役，`src-tauri/src/paths.rs:65-103` 恒用 `app_data_dir()`（见 `WINDOWS-INSTALLER-DESIGN-2026-11-05`） |
| `SPEC.md:136` | 「工具（69 个…」 | `BUILTIN_TOOL_COUNT = 70`（`schemas.rs:379`；SOP 已写 70） |
| `docs/testing.md:56-57` | 测试属性 2519（2402+117）；前端 128 文件 / 1303 调用行 | 测试属性 2669；前端 136 文件 / 1354 调用行 / 1366 tests |
| `docs/testing.md:103,107-112,120-123` | 「九个」pytest；`audit_config_write_migration.py` 不在门禁 | `scripts/test-all.sh:21-34` 点名 **11 个** pytest（含该脚本与 `audit_blanket_downgrade.py`），另有 4 个独立守卫 |
| `AGENTS.md` | 35,658 字节 / 89 行 | 超出本地运行时 32,768 字节指令预算被截断，违背自述「本文件过长即失职」 |

- **建议**：同步 README / SPEC / testing.md 的数字与已退役机制；AGENTS 把「地图」
  长条目移回各自文档，只留一行指针，把体积压回预算内。

### P3-4 仓库体量与卫生

- **位置 / 证据**：`docs/` 81MB（243 个 md；`docs/archive` 65MB，单个
  `OCR-CODE-REVIEW-2026-09-21-fullscan.html` 19MB；`docs/logo` 12MB）；`.git` 123MB；
  仓库跟踪大二进制：`bge-small-zh-v1.5/onnx/model_quantized.onnx` 24MB、
  `pp-ocr-v6/rec.onnx` 21MB、`pp-ocr-v6/det.onnx` 9.9MB；根目录跟踪旧观测产物
  `src-tauri/observe-report.json`（380 字节，全仓无代码引用，仅归档文档提同名旧脚本）。
- **影响**：克隆/备份体积偏大；无功能影响。**建议**：归档/logo 及大模型改 Git LFS
  或移出仓库；清理无引用的 `src-tauri/observe-report.json`。

---

## 四、维度评分依据

### 1. 功能正确性与运行时稳定性 — 8.2

- 加分：2865 Rust + 1366 前端全绿；循环控制（`fuse.rs` 的三档收尾阶梯、`repeat_gate.rs`
  的连击指纹闸）有清晰注释与回归锁；流断流恢复/重试、压缩与真源化历史、定时/提醒
  等近期改动均有单测；无 P0。
- 扣分：`/compact` 失败清屏（P1-1）；DST 偏移（P2-5）；两处前端竞态/同步小窗口
  （P3-1/P3-2）。

### 2. 安全与隐私边界 — 8.4

- 加分：CSP、权限两档（ask/yolo）、分类器 fail-safe 三态、目的地闸、凭据不回显、
  run_python 沙箱与 macOS seatbelt 硬闸、单机加固批（browser_run_code_unsafe 屏蔽、
  UI 自动化令牌、服务环境裁剪、MCP 首调确认）落地；前端无 `dangerouslySetInnerHTML`
  等危险汇点（全仓仅守卫测试命中）。
- 扣分：CSP 分号笔误使 `object-src 'none'` 失效（P2-4，纵深防御回退）；备份路径缺
  基础校验（P2-3，同时计入数据可靠性）。

### 3. 数据可靠性与崩溃一致性 — 8.0

- 加分：WAL + 单写者 `DB_WRITE_LOCK` + 契约断言；`atomic_write`（临时文件 + rename +
  fsync）；schema DDL 进单事务 + `user_version` 诊断戳；启动 `quick_check` 与
  待恢复原子替换；整库备份 sha256 + 快照自检 + 恢复预览；`migration_journal`。
- 扣分：`scheduled_job_update` retry 列漏落库（P2-1）；清扫未持写锁（P2-2）；
  备份目标非原子写（P2-3）。

### 4. 架构与模块化 — 8.8

- 加分：模块地图/命名空间/文件大小门禁齐全；385 个 Rust 文件全部 <1500 行；12-17
  精炼计划 15 批全部落地（`CODE-REFINEMENT-PLAN-2026-12-17.md` §七）；近期 refactor
  抽查（`734d5cb4`、`d8aff4cd`、`057ad3b9` 等）未见行为漂移；子模块拆分后
  `pub(super)`/测试守卫均有同步修正。
- 扣分：几乎无结构性扣分；仅少量跨层重复守卫（如导出路径闸只覆盖 JSON 导出，zip
  备份另写一套）留待收敛。

### 5. 代码质量与精炼度 — 8.2

- 加分：clippy `-D warnings` 0 警告；knip 干净；仅 1 处良性 TODO；`#[allow(dead_code)]`
  均有理由；命名与注释质量高（多数函数带「为什么」注释）。
- 扣分：oxlint 25 条已知 warning；文档注释中残余过期口径（如 `useChatSend` 的
  「不动库，只提示」与实际行为不符，属实现 bug 的诱因之一）。

### 6. 测试与门禁有效性 — 8.8

- 加分：11 个 pytest 对拍（错误码/模块地图/Tauri 桥/文档声明/常量单源/验收矩阵/
  SOP 基线/配置迁移/降级守卫）+ 4 个独立守卫；源码文本断言能拦真问题（`c9013b6a`
  即修过守卫自身截断）；测试与源码同步修改的纪律良好。
- 扣分：文档对门禁清单的描述失真（P3-3），会误导新人；护城河本身有效。

### 7. 文档与工程治理 — 7.2

- 加分：`SPEC.md`、`OUTSTANDING-LEDGER`、`AGENTS.md` 地图、多份审计/方案/冒烟文档
  体系罕见地完整；「为什么」记录充分。
- 扣分：README 多处停留在旧版本口径；`SPEC` 工具数错 1；`testing.md` 门禁清单过期；
  `AGENTS.md` 超 32KB 预算被截断；仓库携带大体积归档。

### 8. 依赖与仓库卫生 — 7.5

- 加分：`cargo machete` 无未用依赖；`knip` 干净；`npm audit --omit=dev` 0 漏洞；
  `.gitignore` 覆盖 target/node_modules 等。
- 扣分：仓库跟踪大模型与 19MB 级归档 HTML；`src-tauri/observe-report.json` 旧产物
  在库；`.git` 123MB。

---

## 五、建议处理顺序

| 优先级 | 条目 | 预估工作量 |
|---|---|---|
| 1 | P1-1 `/compact` 失败保留原消息（改 3 行 + 1 条前端测试） | 极小 |
| 2 | P2-2 `let _g` 绑定 + `DbWriteGuard` 加 `#[must_use]` | 极小 |
| 3 | P2-1 upsert 补 `retry_at`/`retry_count` 两列 + 测试 | 小 |
| 4 | P2-4 CSP 补分号 + 更新 verify 快照/加守卫 | 极小 |
| 5 | P2-3 备份改临时文件 + rename，补路径基础校验 | 小~中 |
| 6 | P2-5 DST 改为日期重算 + 单测 | 小 |
| 7 | P3-1/P3-2 前端两处守卫/ref 同步 | 极小 |
| 8 | P3-3 文档同步（README/SPEC/testing/AGENTS 瘦身） | 小 |
| 9 | P3-4 仓库瘦身（归档/模型走 LFS、清旧产物） | 中（需决策） |

---

## 六、已排除的疑似点（不算新发现，防止误报）

- `open_file_path` 允许任意存在路径：已接受风险，台账/设计在案。
- `fetch_url` 未接目的地闸：已拍板不做（D1），SPEC 已记缺口。
- `install_skill` 无签名、`start_service` / MCP stdio 无 rlimit：已登记的已知设计取舍。
- `bot_archive` 打包总量超限时留下半截包：代码注释明确取舍
  （`src-tauri/src/bot_archive.rs:675`），非缺陷。
- oxlint 25 条 warning：12-17 精炼计划已登记，非新发现。
- `SchedulePage` 提醒开关走 `reminder_set_enabled` 而非 `schedule_set_enabled`：
  已核对为正确实现。
- `src-tauri/target` 33GB、`node_modules`、`.mimosa/`、`.DS_Store`：均为 gitignore
  产物，不计入仓库卫生。
- 3 份未跟踪文档：工作区既有状态（本轮审计前即存在），不是本轮创建。

---

## 七、本轮局限

1. **子代理额度中断**：4 个并行只读 `verifier` 均因 Token Plan 用量上限（2056）
   中断；本报告依靠全量门禁实跑 + 主会话定向读码 + 对每条线索回源码亲验完成，
   未做到对 385+377 个文件逐行覆盖。未复查的历史条目以 11-16/11-17/11-21 报告与
   台账为准。
2. **未做实机/跨平台运行验证**：结论来自静态读码与单测/门禁；P2-5 的 DST 行为基于
   `chrono 0.4.45` 的 `DateTime<Local> + TimeDelta` 语义推导，未在真实 DST 时区做
   系统级测试（国内时区无 DST，本地不可复现）。
3. **评分性质**：8 个维度的分数是基于门禁数据、发现密度与工程判断的评审结论，
   不是形式化度量。

---

## 附录：本轮核验命令（只读）

```bash
bash scripts/test-all.sh
cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings
cargo machete src-tauri
npx tsc --noEmit
npx --no-install knip --no-progress
npx oxlint src
npm audit --omit=dev
```

取证核对：`git log --oneline -15`、`git status --short`、`wc -l` / `grep -c` 规模统计、
`git ls-files | xargs ls -l | sort -rn` 大文件盘点、逐文件 `read`（行号见各条目）。

---

## 八、修复状态回填（2026-12-18）

> 按本报告建议完成修复；审计原文保留不动。修复后全量门禁：`bash scripts/test-all.sh`
> 通过（nextest 2868 passed / 12 skipped；vitest 136 文件 / 1367 tests；tests-audit
> 69 passed）；clippy `-D warnings` 0 警告、tsc 0 错、knip 干净、machete 无未用依赖；
> oxlint 25 条既有 warning 不变。

| 条目 | 状态 | 落点与验证 |
|---|---|---|
| P1-1 | 已修 | `useChatSend.ts` 失败分支改 `addHint` 保留原消息；`ChatPanel.send.test.tsx` 新增回归用例 |
| P2-1 | 已修 | `schedule_jobs/queries.rs` UPSERT 补 `retry_at`/`retry_count`；`schedule_jobs/tests.rs` 扩展读写断言 |
| P2-2 | 已修 | `notifications.rs:546` 绑定 `let _g`；`DbWriteGuard` 加 `#[must_use]` 防复发 |
| P2-3 | 已修 | `backup.rs` 同目录临时文件 + fsync + rename；`db_backup` 增加 `validate_backup_target`；补路径闸与失败保旧 2 个测试 |
| P2-4 | 已修 | `tauri.conf.json` 补分号；`tauri.csp-verify.json` 同步；新增 `tests-audit/audit_csp_config.py` 并接入 `scripts/test-all.sh` |
| P2-5 | 已修 | `schedule_time.rs` daily/weekly 改为在 `NaiveDate` 上步进后重新 `resolve_local`；补模拟 DST 时区单测 |
| P3-1 / P3-2 | 已修 | `useChatSubagents.ts` catch 加会话守卫；`useChatSessionActions.ts` newSession 同步 `sessionIdRef` |
| P3-3 | 已修 | README / SPEC / `docs/testing.md` 同步；`AGENTS.md` 地图压缩至 6,481 字节；`docs/rust-bot-architecture.md` 行数标注同步 |
| P3-4 | 部分 | 已删无引用的 `src-tauri/observe-report.json`；归档/logo/模型改 LFS 或移出仓库涉及发布与历史，留待拍板 |
