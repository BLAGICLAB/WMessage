# 全量审计与评分（2026-12-18 第二轮 · 修复后复审）

> 范围：wmessage 全仓（`src-tauri/src` 385 文件 / 166,072 行 Rust；`src` 377 个
> ts/tsx / 78,713 行；Python 28 个文件；docs 418 文件 / 81MB，含本报告）。
> 基线：commit `5a22cdab`（2026-12-18 22:31）。工作区仅有 3 份未跟踪文档
> （`docs/CODE-REFINEMENT-PLAN-2026-12-17.md`、`docs/VOICE-INPUT-DESIGN-2026-12-17.md`、
> `docs/VOICE-INPUT-RESEARCH-2026-12-17.md`，即台账 D-15），无源码改动。
> 方法：**只读审计，未修改任何业务代码**，仅新增本报告。先实跑全量门禁与静态检查，
> 再逐条复核 2026-12-18 首轮审计的 5 个修复提交（`522041d5` / `0f807ee0` /
> `ab8b7ddd` / `8088972f` / `e8d72c85`）与文档同步提交（`253cd36e`），并对全仓做
> 新一轮独立取证。3 个只读 verifier 子代理分头复审前端竞态 / 备份恢复 / 文档账实，
> 报告中的每条发现均由主会话回源码核验行号与原文。未做实机测试。

---

## 一、总评：8.4 / 10

与历史评分对比：

| 时点 | 对象 | 得分 |
|---|---|---|
| 2026-10-24 | Agent 内核专项 | 8.2 / 10 |
| 2026-12-17 | 全仓精炼度专项 | 8.1 / 10 |
| 2026-12-18 首轮 | 全仓 8 维全面审计 | 8.3 / 10 |
| **2026-12-18 第二轮（本轮）** | **全仓 8 维修复后复审** | **8.4 / 10** |

| # | 维度 | 权重 | 得分 | 结论 |
|---|---|---|---|---|
| 1 | 功能正确性与运行时稳定性 | 20% | 8.4 | 上轮清屏 / DST 已修；但 `/compact` 失败遗留流式占位（P1）+ ChatPanel 余留 4 处会话竞态（P3） |
| 2 | 安全与隐私边界 | 20% | 8.5 | CSP 补齐并加门禁守卫；备份目标闸落地；备份包清单/条目仍无体积上界（P3） |
| 3 | 数据可靠性与崩溃一致性 | 15% | 8.5 | 上轮 3 个 P2（retry 落库 / 写锁 / 备份原子）均闭合；二次恢复失败会清掉已暂存恢复（P2） |
| 4 | 架构与模块化 | 15% | 8.8 | 385 个 Rust 文件全部 <1500 行；拆分批次已收尾；地图/命名空间门禁在 |
| 5 | 代码质量与精炼度 | 10% | 8.2 | clippy 0 警告、knip 干净、1 处良性 TODO；oxlint 25 条既定 warning；撤回失败提示显示 `undefined`（P3） |
| 6 | 测试与门禁有效性 | 10% | 8.8 | 2868 Rust + 1367 前端 + 69 对拍全绿；新增 CSP 守卫与回归测试；但仍漏拦占位气泡与 §6.4 重复条目 |
| 7 | 文档与工程治理 | 5% | 7.8 | README / SPEC / testing / AGENTS 上轮问题已修；架构文档 / SOP 仍残留成组过期数字与便携口径 |
| 8 | 依赖与仓库卫生 | 5% | 7.3 | machete / knip / 生产依赖 0 漏洞；全量 `npm audit` 暴露 10 条 dev 链漏洞（含 1 条 critical）；大资产待拍板 A-9 |

加权计算：`8.4×20% + 8.5×20% + 8.5×15% + 8.8×15% + 8.2×10% + 8.8×10% + 7.8×5% + 7.3×5%`
= `1.680 + 1.700 + 1.275 + 1.320 + 0.820 + 0.880 + 0.390 + 0.365 = 8.430 ≈ 8.4`。
（8 维等权算术平均为 8.29 ≈ 8.3，口径略有差异。）

**一句话结论**：首轮 1 项 P1 + 5 项 P2 + 4 项 P3 几乎全部闭合，工程底子（架构、
测试、安全纵深、单写者数据层）仍处高水位，未发现 P0；但首轮 `/compact` 修复引入
1 项 P1 回归，另有 1 项恢复流程 P2 边界缺陷与 5 组 P3（前端竞态、文档残留漂移、
dev 依赖告警等），总分由 8.3 小幅升至 8.4。

---

## 二、门禁与基线实测

| 检查 | 结果 |
|---|---|
| `bash scripts/test-all.sh`（日志 `/tmp/wmessage-test-all-r2.log`，总耗时 60s） | **EXIT=0** |
| └ `cargo nextest run` | **2868 passed / 12 skipped**，0 failed |
| └ `npm test`（vitest） | **136 文件 / 1367 tests passed** |
| └ tests-audit | **69 passed**（12 个 pytest 用例 + 4 个独立守卫脚本） |
| `cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings` | **0 警告** |
| `cargo machete src-tauri` | 无未用依赖 |
| `cargo fmt --manifest-path src-tauri/Cargo.toml --check` | 通过 |
| `npx tsc --noEmit` | **0 错误** |
| `npx --no-install knip --no-progress` | 无输出（干净） |
| `npx oxlint src` | 0 error / **25 warning**（与既有登记一致） |
| `npm audit --omit=dev` | **0 漏洞** |
| `npm audit`（全量，含 devDependencies） | **10 漏洞**（6 moderate / 3 high / 1 critical），见 P3-5 |
| 死代码 / TODO 扫描 | 生产代码仅 1 处 TODO 类注释（`bot/tools/http.rs:51`，良性说明） |
| 源码规模 | Rust 385 文件 166,072 行；前端 377 ts/tsx 78,713 行；Python 28 文件；`docs/` 418 文件 81MB（含本报告）；`.git` 124MB（pack 121.7MiB） |
| 最大文件 | Rust 最大 `db/trace/tests.rs` 1434 行、`bot_model_loop/tests/guard.rs` 1426、`bot/subagent_runner.rs` 1337（全部 <1500）；前端最大 `App.test.tsx` 1139、`ChatPanel.tsx` 1122 |
| 内置工具 | `BUILTIN_TOOL_COUNT = 70`（`src-tauri/src/bot/registry/schemas.rs:379`）；主可见 67（70 − 3 个 `SUBAGENT_ONLY_TOOLS`，`schemas.rs:1112`） |
| 指令文件 | `AGENTS.md` 6,481 字节（已回到 32KB 预算内） |
| 仓库大资产 | `observe-report.json` 已删；`docs/` 81MB、ONNX 模型 24MB / 21MB / 10MB 仍在（台账 A-9） |

---

## 三、上轮发现修复复核

| 上轮条目 | 结论 | 复核证据 |
|---|---|---|
| P1-1 `/compact` 失败清屏 | **部分修（遗留回归见本轮 P1-1）** | `useChatSend.ts:149-155` 失败分支改 `addHint` 保留原消息；`ChatPanel.send.test.tsx:194-222` 新增回归用例；但 `:129` 的流式占位未清理 |
| P2-1 `scheduled_job_update` retry 状态未落库 | **已修** | `db/schedule_jobs/queries.rs:82-107` INSERT/`DO UPDATE` 均补 `retry_at`/`retry_count`；`schedule_jobs/tests.rs:322` 起覆盖读写清空；另核对 `schedule_set_enabled`（`bot_scheduler/commands.rs:360-366`）先 load 完整行再 upsert，不会误清重试态 |
| P2-2 notifications 清扫未持写锁 | **已修** | `notifications.rs:546` 改为 `let _g = lock_db_write()`；`db/mod.rs:389` 给 `DbWriteGuard` 加 `#[must_use]`；clippy `-D warnings` 全绿 |
| P2-3 整库备份非原子 / 无路径闸 | **已修** | `db/backup.rs:430-473` `validate_backup_target`；`:475-529` 同目录 `.tmp` + `sync_all` + `rename` + 失败清临时文件；`db/tests/backup.rs:335-400` 路径闸/失败保旧两用例通过 |
| P2-4 CSP 缺分号 | **已修** | `src-tauri/tauri.conf.json:21` 补分号；`tauri.csp-verify.json:4` 同步；新增 `tests-audit/audit_csp_config.py`（4 个用例）已接入 `scripts/test-all.sh:34`，门禁 69 passed |
| P2-5 daily/weekly 跨 DST 偏移 | **已修** | `bot_scheduler/schedule_time.rs:87-106` 新增 `next_occurrence`，日期步进后重新 `resolve_local`；`sched_tests.rs:139-194` 用模拟 DST 时区锁住春拨/秋拨/weekly |
| P3-1 `useChatSubagents` 失败分支无会话守卫 | **已修** | `useChatSubagents.ts:52-56` catch 内加 `sessionIdRef.current === sessionId` 判断 |
| P3-2 `newSession` 未同步 `sessionIdRef` | **已修**（另见本轮 P3-2 的过期响应竞态） | `useChatSessionActions.ts:135-137` 同步 `sessionIdRef.current = s.id` |
| P3-3 文档账实漂移 | **部分修** | README / SPEC / `docs/testing.md` 主要数字已同步、AGENTS 压至 6,481 字节；但架构文档 / SOP 仍残留成组过期声明，见本轮 P3-4 |
| P3-4 仓库体量与卫生 | **部分** | `src-tauri/observe-report.json` 已删（`371f08de`）；归档 / logo / ONNX 模型改 LFS 或移出仓仍需拍板（台账 A-9，不计新发现） |

补充核对（修复未引入回归的部分）：
- `write_backup_zip` 仅在 `db_backup` 一个生产入口调用；`validate_backup_target`
  覆盖非空 / `..` / 非法文件名 / 父目录存在且为目录 / 符号链与目录拒写。
- `upsert_scheduled_job` 的三个生产调用点（创建、编辑、启停）行为符合预期：
  创建写 `None`、编辑显式清空、启停保留原值。
- `audit_csp_config.py` 对生产 CSP 的分号粘连、三条收紧指令、`unsafe-eval`
  与 verify 覆盖配置四类断言均在门禁内实际执行。

---

## 四、本轮发现清单

严重度口径：**P0** 阻断/数据不可恢复；**P1** 用户可见的功能缺陷；**P2** 边界条件下
的可复现缺陷或状态不一致；**P3** 轻微/文档/卫生。所有条目已对照
`docs/OUTSTANDING-LEDGER-2026-11-21.md` 与往期报告确认**未登记、非重复**。

### P1-1 `/compact` 失败后遗留「📦 压缩上下文中…」流式占位气泡（上轮修复回归）

- **位置**：`src/components/ChatPanel/useChatSend.ts:125-131`（追加占位）、
  `useChatSend.ts:149-155`（失败分支只追加 hint）、
  `src/components/ChatPanel/MessageList.tsx:136-141`（活体指示条件）
- **证据**：
  ```ts
  // useChatSend.ts:126-131
  if (sessionIdRef.current === sid) {
    setMessages((prev) => [
      ...prev,
      { role: "assistant", content: "📦 压缩上下文中…", streaming: true },
    ]);
  }
  ```
  ```ts
  // useChatSend.ts:149-155
  } catch (e) {
    // 压缩失败不动库、也不动当前视图消息列表（原历史完好）：只追加一条
    // 本地提示，不得把整屏历史替换成单条错误
    if (sessionIdRef.current === sid) {
      addHint(`⚠️ 压缩失败：${formatCommandError(e)}`);
    }
    handleCommandError(e, "bot_compact", { silent: true });
  }
  ```
  `MessageList.tsx:136-141` 的 `liveTurn` 只看 `m.streaming` 与 `turnStatus`；
  该占位消息两者为 `true` / `undefined`，会一直显示活体指示。上轮新增的
  `ChatPanel.send.test.tsx:194-222` 只断言原消息保留与失败提示出现，未断言
  占位消失。
- **触发条件**：当前会话历史 ≥2 条且带身份（`msgIds.length >= 2`）时执行
  `/compact`，随后 `bot_compact` 或 `bot_history_replace_summary` 失败
  （如摘要模型不可用 / 请求失败），且用户未切走会话。
- **影响**：上轮 P1-1 的主缺陷（清屏）已修，但界面会同时保留一条永久
  `streaming` 的「📦 压缩上下文中…」气泡（带活体指示）与「压缩失败」提示；
  直到切换会话或重启才消失。`exitChat(sid)` 只清 `streamState`，不会把
  消息上的 `streaming` 旗标改回。
- **建议修法**：失败时移除该占位消息（给占位消息一个标记 / id，在 catch 中
  `setMessages` 过滤掉）；同步给 `ChatPanel.send.test.tsx` 补断言：原消息保留、
  失败提示出现、不存在「📦 压缩上下文中…」与活体指示。

### P2-1 二次恢复失败会清掉此前已成功暂存的恢复

- **位置**：`src-tauri/src/db/backup.rs:562-592`（`extract_db` 直接
  `File::create(target)`）、`backup.rs:648-684`（`restore_stage_in`）、
  `backup.rs:713-726`（`apply_pending_restore_in`）
- **证据**：
  ```rust
  // backup.rs:655-658
  let pending = dir.join(PENDING_NAME);
  let result = (|| -> Result<RestoreStaged, CommandError> {
      let reader = std::fs::File::open(zip_path).map_err(|e| io_err("打开备份包失败", e))?;
      let db_bytes = extract_db(reader, &manifest.db.sha256, &pending)?;
  ```
  ```rust
  // backup.rs:680-682
  if result.is_err() {
      let _ = std::fs::remove_file(&pending);
  }
  ```
  ```rust
  // backup.rs:722-726
  let staged = dir.join(&payload.file);
  if !staged.exists() {
      let _ = std::fs::remove_file(&flag_path);
      return ApplyRestoreOutcome::AlreadyApplied;
  }
  ```
- **触发条件**：用户先成功暂存恢复包 A（`wmessage.db.pending-restore` 与
  `db-restore-pending.flag` 已就绪，等待重启），未重启前又选包 B 执行恢复；
  包 B 在 sha 校验、`quick_check` 或写标记任一步失败。
- **影响**：`extract_db` 在 `backup.rs:573` 一进来就 `File::create(&pending)`
  截断了 A 的暂存库；B 失败后 `:680-682` 又删除 `pending`，但 A 的 flag 仍在。
  下次启动 `apply_pending_restore_in` 看到 flag 存在而暂存件不存在，命中
  `:723-725` 返回 `AlreadyApplied` 并清 flag——A 的恢复被静默取消；启动审计
  会记 Warn 事件 `db.restore_already_applied`，文案称「恢复标记在场但暂存件
  已不在（上次启动已完成替换）」（`backup.rs:770-777`），与事实相反。
  生产库未被改动，但用户已确认的待生效恢复丢失。
- **建议修法**：先解到带 uuid 的同目录临时文件，sha 校验 + `quick_check` 通过
  后 `rename` 覆盖 `pending`，最后写 flag；失败只清临时文件，不触碰既有
  `pending` / flag。补回归测试：先成功暂存 A，再让 B 失败，断言 A 的暂存件与
  flag 仍在且可被 `apply_pending_restore_in` 应用。

### P3-1 备份清单与库条目无体积上界（zip bomb / OOM / 写满盘）

- **位置**：`src-tauri/src/db/backup.rs:535-544`（`load_manifest`）、
  `backup.rs:562-592`（`extract_db`）
- **证据**：`load_manifest` 用 `mf.read_to_string(&mut raw)`（`:541`）整读
  `manifest.json` 无上限；`extract_db` 循环 `entry.read` → `out.write_all`
  （`:576-587`）直到 EOF 无字节上限，仅在结束时比对 sha（`:590-594`），
  `manifest.db.bytes` 未参与校验。同仓任务/工作区导入使用有界读
  `read_import_bounded(..., MAX_IMPORT_BYTES)`，`MAX_IMPORT_BYTES = 64 * 1024 * 1024`
  （`src-tauri/src/db/tasks_transfer.rs:291`，`db/tasks.rs:933`）。
- **触发条件**：用户选中一个损坏或恶意的备份 zip，其中 `manifest.json` 或
  `wmessage.db` 条目解压后体积异常巨大（zip 炸弹 / 超大清单）。
- **影响**：预览（`inspect_core`）与恢复（`restore_stage_in`）阶段可被撑爆内存
  或写满磁盘；虽最后 sha 不符会删残件，但资源耗尽已经发生，且与同仓导入的
  64MiB 有界读约定不一致。
- **建议修法**：`load_manifest` 有界读（如上限数 MiB，超限拒收）；`extract_db`
  校验声明字节数与总字节上限，超限立即中止并清理（预览路径临件也要清）。
  另：临时文件名现固定为 `"{file_name}.tmp"`（`backup.rs:490`），并发直接 invoke
  同一目标会互相覆盖；建议加 uuid 后缀（前端按钮已 `busy` 禁用，实际风险低）。

### P3-2 ChatPanel 仍余 4 处会话切换竞态

- **位置 / 证据**：
  1. `src/components/ChatPanel/useChatSend.ts:100-102`（`/clean`）：
     `invoke("bot_history_clear", { sessionId }).then(() => setMessages([]))`
     ——在会话 A 清空请求返回前切到会话 B，旧 `.then` 会清空 B 的当前视图。
  2. `useChatSend.ts:197-207`（`/retry`）：`await invoke("bot_history_drop_after", …)`
     之后无守卫直接 `await runChat(msgs.slice(0, lastUserIdx + 1))`；旧闭包
     `runChat` 在 `useChatSessionActions.ts:242-252` 无条件
     `setMessages([...history, { streaming: true, … }])`，可覆盖新会话视图。
  3. `useChatSessionActions.ts:129-141`（`newSession`）：`await bot_session_create`
     后无 `sidBefore` 基线校验，直接 `setSessionId(s.id)` / `setMessages([])`；
     同文件删除分支的创建路径已有守卫（`:219-225`：`sidBefore` + 过期即 return）。
     创建期间用户切走会被新会话抢占。
  4. `useChatSend.ts:87-89`（`/stop`）：`.then((n) => { if (n === 0) addHint(...) })`
     无会话守卫，切换后提示会写进新会话（低）。
- **触发条件**：发起对应异步操作后在 Promise 返回前切换 / 新建会话（或由
  `chat-focus-session` 事件触发切会话）。
- **影响**：窗口很小、库内数据不丢，但当前视图可能被旧会话消息 / 提示覆盖，
  或新建会话强行切屏。属上轮 P3-1 / P3-2 同族残留。
- **建议修法**：统一在 await / `.then` 后用发起时捕获的 `sid` 与
  `sessionIdRef.current` 比对再落状态；`newSession` 记录 `sidBefore`；各补一条
  切换竞态前端用例。

### P3-3 撤回失败提示渲染为「撤回失败：undefined」

- **位置**：`src/components/ChatPanel/ChatPanel.tsx:818-821`；
  `src/lib/errorHandler.ts:250-254`
- **证据**：
  ```ts
  // ChatPanel.tsx:818-821
  } catch (e) {
    addHint(
      `撤回失败：${handleCommandError(e, "bot_turn_rollback")}`,
    );
  }
  ```
  `handleCommandError` 的返回类型是 `void`（`errorHandler.ts:250-254`），模板
  字符串插值恒得到 `undefined`。
- **触发条件**：点击「撤回到此」时 `bot_turn_rollback` invoke 抛错。
- **影响**：用户看到「撤回失败：undefined」而非真实错误；且该调用未传
  `silent: true`，Tauri 宿主下 `handleCommandError` 还会再弹一次错误提示
  （ErrorDialogHost / alert，双重提示；非 Tauri 宿主与 `silent` 分支仅 console）。
- **建议修法**：改为
  `addHint(\`撤回失败：${formatCommandError(e)}\`)`，并调用
  `handleCommandError(e, "bot_turn_rollback", { silent: true })`（或只保留弹窗）。

### P3-4 文档账实漂移残留（成组）

上轮 P3-3 修了入口文档的主要数字，但长尾文档仍存大量过期声明与一处门禁盲区：

| 文档:行 | 声明 | 实际 |
|---|---|---|
| `SPEC.md:322` | 内置工具 66 个；`read_own_card/write_artifact_file` 两个仅子 agent 可见 | 70 个（`schemas.rs:379`）；`SUBAGENT_ONLY_TOOLS` 3 个含 `submit_result`（`schemas.rs:1112`）；同文件 `:136` 已写 70 |
| `README.md:93` | 前端 136 文件 / 1366 例 | vitest 实测 136 文件 / 1367 tests |
| `README.md:74` | 表名 `schedule_jobs` | 实际表名 `scheduled_jobs`（`db/schedule_jobs.rs:23`） |
| `docs/rust-bot-architecture.md:3,934` | `tests` 17 个源文件；`src` 368 个 `.rs` | 实测 19 个 / 385 个（同文件 `:3` 前文已写 385，自相矛盾） |
| `docs/rust-bot-architecture.md:223,226,245,255` | 65 个 `SCHEMA_*`、65 个 `call_*`、早退 Denied 10 处、12 条 eval 用例 | 70（`schemas.rs`）、70（`handlers.rs`）、dispatch 8 处构造（`pre_tool_hook_tests.rs:410` 断言）+ `groups::deferred_gate` 1 处 = 9 条早退路径（`groups.rs:317` 的另一处是 `activate_tools` 工具本体拒绝，不属早退闸）、13 条（E01–E12 + E07b） |
| `docs/rust-bot-architecture.md:730,738,836` | `LlmHttp` / `ModelLoopDeps` / `ParsedChunk` 在 `bot_model_loop.rs:906/:1014/:156`；`TOOLS_TABLE` 在 `schemas.rs:333` | `bot_model_loop.rs` 仅 128 行；三类型实际在 `types.rs:82/:110/:40`；`TOOLS_TABLE` 在 `schemas.rs:383` |
| `docs/rust-bot-architecture.md:827` | 数据目录「便携模式随 exe 走」 | 便携模式已退役，`paths.rs:70-101` 恒 `app_data_dir()` |
| `docs/rust-bot-architecture.md` §6.4 | 源文件清单自称由门禁对拍 | 387 条 / 唯一 385 条：`bot_model_loop/tests/tool_window.rs`（:1001/:1349）、`bot/procs/tests.rs`（:1137/:1139）各重复一次；`audit_module_map.py` 的 §6.4 对拍用 `set(...)` 去重，重复条目不被拦 |
| `docs/agent-audit-sop-zcode.md:41-47` | 启动对拍 9 个 pytest + 1 个守卫脚本 | `scripts/test-all.sh:21-42` 实际 12 个 pytest + 4 个守卫（缺列 `audit_config_write_migration` / `audit_blanket_downgrade` / `audit_csp_config` / `audit-card-greps` / `gen-acceptance-queue` / `tool-hotspots`） |
| `docs/agent-audit-sop-zcode.md:284,529` | 64 个常量；66 个工具 | 常量表 65 行 / `constants.rs` 65；`BUILTIN_TOOL_COUNT=70` |
| `docs/testing.md:15`；`README.md:92` | 只改 `docs/` 就什么都不跑；pre-commit 步骤清单 | `test-fast.sh` 的 `[0/N]` 工单号防线与 `[0.5/N]` 降级防线在提前退出前无条件运行（`:48-102`）；README 清单漏列 `clippy` / `[0.5/N]` |

- **影响**：架构文档、SOP 是审计与新人入门的基准材料，过期数字会直接误导判断
  （如把 70 个工具看成 65/66 个、按不存在的 `bot_model_loop.rs:906` 找代码）。
- **建议修法**：同步上述数字与已退役机制；`docs/rust-bot-architecture.md` 的
  散文计数改由门禁对拍或不再重复写死；§6.4 对拍改为同时比较条目总数与去重后
  集合大小（拦重复）；SOP §1 启动清单与 `scripts/test-all.sh` 对齐。

### P3-5 全量 npm audit 暴露 10 条 dev 依赖漏洞

- **位置 / 证据**：`npm audit --omit=dev` 为 **0 漏洞**；全量 `npm audit` 为
  **10 漏洞**（6 moderate / 3 high / 1 critical）：
  - critical：`vite@7.3.6`（`launch-editor` 的 `escapeCmdArgs()` 漏 `%` 转义 /
    编辑器 CLI 参数误判可致任意命令执行）；
  - high：`source-map-js@1.2.1`（事件循环 DoS）、`undici@8.11.2`（EventSource
    内存 DoS / SRI 校验绕过）、`zod@4.6.2`（超大集合校验内存耗尽）；
  - moderate：`@vitest/mocker`、`@vitest/ui`、`vitest`、
    `postcss-selector-parser`、`semver`、`smol-toml`。
  - 依赖链：`vite` / `vitest` 为直接 `devDependencies`（`package.json:64,72,73`）；
    `zod` 经 `knip`，`undici` 经 `jsdom`，`source-map-js` 经 `postcss`；
    均不进入生产运行产物。
- **影响**：仅开发 / 构建工具链受影响（vite 漏洞需要 dev server 与交互触发），
  不影响安装包运行面；此前只跑 `--omit=dev` 时这 10 条不会被看见。
- **建议修法**：在依赖升级批中执行 `npm audit fix` 升级 `vite` / `vitest` 等，
  随后重跑全量门禁；若暂不升级，登记台账并注明只影响 dev 链。

---

## 五、维度评分依据

### 1. 功能正确性与运行时稳定性 — 8.4

- 加分：2868 Rust + 1367 前端 + 69 对拍全绿；上轮 `/compact` 清屏与调度跨 DST
  偏移均已修并有回归测试；流断流恢复、定时/提醒、单写者 DB 近期改动有测试覆盖；
  无 P0。
- 扣分：`/compact` 失败残留流式占位（P1-1，上轮修复回归）；ChatPanel 余留 4 处
  会话切换竞态（P3-2）；撤回失败文案 bug（P3-3）。

### 2. 安全与隐私边界 — 8.5

- 加分：CSP `object-src 'none'` 恢复并新增配置守卫（分号粘连 / 关键收紧项 /
  `unsafe-eval` / verify 同步），门禁 69 passed；备份目标路径闸落地（`..` /
  符号链 / 目录 / 缺父目录均拒）；原有沙箱、目的地闸、凭据不回显、权限两档等
  纵深未回退。
- 扣分：备份包清单与库条目无体积上界（P3-1，zip bomb / OOM 边界）；全量 npm
  audit 的 dev 链漏洞计入维度 8。

### 3. 数据可靠性与崩溃一致性 — 8.5

- 加分：上轮 P2-1（UPSERT 补 retry 列）、P2-2（清扫持写锁 + `must_use`）、
  P2-3（备份临时文件 fsync + rename + 目标路径闸）均已闭合；WAL、单写者锁、
  `atomic_write`、恢复标记与启动替换链保持完整。
- 扣分：二次恢复失败会清掉此前已暂存的恢复（P2-1），flag 与 pending 状态会
  不一致；恢复相关失败路径缺少对应回归测试。

### 4. 架构与模块化 — 8.8

- 加分：385 个 Rust 文件全部 <1500 行（最大 1434）；前端最大 1139 行；
  模块地图 / 命名空间 / 文件大小门禁齐全，拆分批次已收尾。
- 扣分：仅文档侧 §6.4 源文件清单有 2 条重复且门禁未拦（计入 P3-4），
  代码架构本身无明显扣分。

### 5. 代码质量与精炼度 — 8.2

- 加分：clippy `-D warnings` 0 警告；knip 干净；仅 1 处良性 TODO；命名与
  「为什么」注释质量高。
- 扣分：oxlint 25 条既定 warning 不变；`撤回失败：undefined`（P3-3）与若干
  注释/实现小漂移。

### 6. 测试与门禁有效性 — 8.8

- 加分：nextest 2868 / vitest 1367 / tests-audit 69 全绿；新增 CSP 守卫（4 用例）
  与 `/compact` 失败保留原消息、retry 列读写、备份路径闸与失败保旧、DST 模拟等
  回归测试；`cargo fmt --check` 通过；门禁能拦真问题。
- 扣分：`/compact` 新回归测试断言不完整，漏掉占位气泡残留（P1-1）；恢复暂存
  失败路径无测试（P2-1）；`audit_module_map.py` 对 §6.4 用 set 去重，重复条目
  漏拦（P3-4）。

### 7. 文档与工程治理 — 7.8

- 加分：`AGENTS.md` 压至 6,481 字节回到预算内；README 工具数/预算/便携口径、
  SPEC:136 工具数、`docs/testing.md` 门禁清单已同步；台账与修复回填完整。
- 扣分：`SPEC.md:322`、README:74/93、`docs/rust-bot-architecture.md` 大量计数与
  行号过期、SOP 启动清单/常量数/工具数过期、§6.4 重复条目（P3-4 成组）。

### 8. 依赖与仓库卫生 — 7.3

- 加分：`cargo machete` 无未用依赖；`knip` 干净；`npm audit --omit=dev` 0 漏洞；
  `.gitignore` 覆盖构建产物；`observe-report.json` 已清理。
- 扣分：全量 `npm audit` 暴露 10 条 dev 链漏洞（含 vite critical）；仓库仍跟踪
  81MB 文档归档与 24MB/21MB/10MB ONNX 模型（A-9 待拍板，未重复计为新发现）。

---

## 六、建议处理顺序

| 优先级 | 条目 | 预估工作量 |
|---|---|---|
| 1 | P1-1 `/compact` 失败移除流式占位 + 测试补断言 | 极小 |
| 2 | P2-1 恢复暂存改「临时文件 + 校验后 rename」+ 回归测试 | 小 |
| 3 | P3-2 ChatPanel 4 处会话守卫（clean / retry / newSession / stop） | 小 |
| 4 | P3-3 撤回失败文案 + silent 处理 | 极小 |
| 5 | P3-1 备份清单/解压有界读与体积上限 + 临时文件名 uuid | 小 |
| 6 | P3-4 文档同步 + §6.4 门禁补重复检测 | 小~中 |
| 7 | P3-5 `npm audit fix` 升级 dev 工具链并重跑全量门禁 | 小 |
| 8 | A-9 仓库大资产去留（上轮遗留，待拍板） | 中（需决策） |

---

## 七、已排除的疑似点（不算新发现，防止误报）

- 台账已登记项：A-9（仓库大资产待拍板）、C-13（上轮修复实机复验待跑）、
  D-15（3 份 2026-12-17 未跟踪文档）；不计本轮新发现。
- oxlint 25 条 warning：既有登记，非新发现。
- 设计取舍（见 `docs/agent-audit-sop-zcode.md` §6 假阳性清单）：`fetch_url` 无
  目的地白名单（D1 拍板不做）、`run_python` 不隔离文件系统 / 可起子进程、
  Windows 网络软约束、L4 钩子 fail-open、子 agent 无墙钟、`params.rs` 三行等。
- `npm audit --omit=dev` 0 漏洞：生产依赖无命中；dev 链 10 条单独记为 P3-5。
- 备份临时文件固定 `.tmp` 名：前端按钮 busy 禁用且单实例，仅直接并发 invoke
  同目标时才互踩，并入 P3-1 建议不单列。
- 新增 `tests-audit/audit_csp_config.py` 文档串含日期引用：`tests-audit/` 不在
  工单号防线扫描面（仅 `.rs/.ts/.tsx` 新增行），不计缺陷。
- `src-tauri/target`、`node_modules`、`.mimosa/`、`.DS_Store`：均为 gitignore
  产物，不计仓库卫生。
- 3 份 2026-12-17 未跟踪文档：工作区既有状态（本轮前即存在），不是本轮创建。

---

## 八、本轮局限

1. **未做实机 / 跨平台运行验证**：结论来自静态读码、全量单测与门禁；Windows
   行为与 DST 实机切换未跑；P2-5 的 DST 结论来自模拟时区单测。
2. **未逐行覆盖 385+377 个文件**：依靠全量门禁实跑 + 上轮修复逐条复核 +
   3 个只读子代理（前端竞态 / 备份恢复 / 文档账实）定向复审 + 主会话回源码
   亲验完成；未复查的历史条目以台账与往期报告为准。
3. **评分性质**：8 个维度的分数是基于门禁数据、发现密度与工程判断的评审结论，
   不是形式化度量。
4. **本轮未修改业务代码、未更新台账**：仅新增本报告；新发现待修复轮处理后
   回填 `docs/OUTSTANDING-LEDGER-2026-11-21.md`。

---

## 附录：本轮核验命令（只读）

```bash
bash scripts/test-all.sh
cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings
cargo machete src-tauri
cargo fmt --manifest-path src-tauri/Cargo.toml --check
npx tsc --noEmit
npx --no-install knip --no-progress
npx oxlint src
npm audit --omit=dev
npm audit
```

取证核对：`git log --oneline -15`、`git status --short`、`wc -l` / `grep -c` 规模统计、
`git ls-files -z | xargs -0 stat` 大文件盘点、`git show` 五个修复提交 diff、
逐文件 `nl -ba` / `read`（行号见各条目）。

---

## 九、修复状态回填（2026-12-18 修复轮）

> 按本报告建议完成修复；审计原文保留不动。修复后全量门禁：`bash scripts/test-all.sh`
> 通过（nextest 2872 passed / 12 skipped；vitest 136 文件 / 1372 tests；tests-audit
> 70 passed = 12 pytest + 4 独立守卫）；clippy `-D warnings` 0 警告、`cargo fmt --check`
> 通过、`cargo machete` 无未用依赖、`npx tsc --noEmit` 0 错、`knip` 干净、oxlint 25 条
> 既有 warning 不变；`npm audit` 与 `npm audit --omit=dev` 均 **0 漏洞**；`npm run build`
> 通过。未做实机验证（并入台账 C-13）。

| 条目 | 状态 | 落点与验证 |
|---|---|---|
| P1-1 | 已修 | `useChatSend.ts` 压缩进度占位改具名引用，失败时从消息列表过滤掉占位再 `addHint`；`ChatPanel.send.test.tsx` `/compact` 失败用例补断言占位消失 |
| P2-1 | 已修 | `backup.rs::restore_stage_in` 解到唯一临时文件（uuid）→ quick_check 校验 → 先写恢复标记 → rename 落位 pending；写标记失败不触碰旧 pending/flag，rename 失败回滚旧标记；外层失败只清临时文件。新增 `restore_stage_failure_keeps_previous_pending_and_flag`（sha 不符 + quick_check 失败两段）与 `restore_stage_flag_failure_keeps_previous_staged_restore` |
| P3-1 | 已修 | 新增 `MANIFEST_MAX_BYTES`（4 MiB，`mf.size()` 预检 + `take` 有界读）与 `EXTRACT_DB_MAX_BYTES`（1 GiB）；`extract_db` 校验清单声明字节数、条目大小、解出总量（超限中止并清理残件）与 sha；`write_backup_zip` 临时文件加 uuid 后缀。新增超大清单 / 超上限或声明不符 / 失败无 `.tmp` 残留测试 |
| P3-2 | 已修 | `useChatSend.ts` 的 `/stop`、`/clean`、`/retry` 捕获发起时会话 id 并在回包后与 `sessionIdRef.current` 比对；`useChatSessionActions.ts` 的 `newSession` 记录 `sidBefore` 并在 await 后守卫；`ChatPanel.session.test.tsx` 新增 4 条会话切换竞态用例 |
| P3-3 | 已修 | `ChatPanel.tsx` 撤回失败改 `formatCommandError(e)` 生成提示，并 `handleCommandError(e, "bot_turn_rollback", { silent: true })` 避免二次弹窗；`ChatPanel.send.test.tsx` 新增撤回失败真实文案用例 |
| P3-4 | 已修 | 同步 `SPEC.md:322`、README 表名/门禁/例数、`docs/testing.md` 无条件防线与步骤表、`docs/rust-bot-architecture.md` 计数/行号/便携口径与 §6.4 两条重复、SOP 启动清单/常量数/工具数；`tests-audit/audit_module_map.py` 新增 §6.4 重复检测（先红后绿），12 项对拍 70 passed。范围外 D-15 仍留台账；A-9 于 2026-12-19 拍板保留现状（见下） |
| P3-5 | 已修 | 升级 dev 工具链（vite 7.3.8 / vitest 4.1.12 / @vitest/ui 4.1.12 / jsdom 30.1.3 / knip 6.56.2 及 undici、zod、smol-toml、source-map-js、postcss-selector-parser 等传递依赖），锁文件已归一化 registry；`npm audit` 与 `--omit=dev` 均 0 漏洞，类型/单测/构建通过 |

修复提交：`7b18cb86`（ChatPanel 四项）、`008df93c`（备份恢复两项）、`ed6a41fd`
（文档与 §6.4 门禁）、`57cc30e8`（dev 依赖升级）；台账同步见
`docs/OUTSTANDING-LEDGER-2026-11-21.md` 本期回填。

后续拍板：2026-12-19 用户决定 A-9 仓库大资产保留现状（不转 Git LFS、不移出仓），
已关闭并移出台账待拍板区，见 `docs/OUTSTANDING-LEDGER-2026-11-21.md` §四。
