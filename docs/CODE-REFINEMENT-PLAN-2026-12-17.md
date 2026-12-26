# 代码冗余清理与精炼改造方案（2026-12-17）

> 来源：2026-12-17 全仓审计（死代码 / 冗余 / 精炼度；总评 8.1/10）。
> 定位：**等价重构方案**——不新增功能、不改对外契约（Tauri 命令名、事件名、
> 前端导出字段、错误主文案）。任何批次若顺带发现行为缺陷，单独立项修复，不夹带。
> 状态：**批 1–15 已全部落地**（批 15 为可选仓库资产整理，已执行）。落地进度按批次回填 §七；偏离与新增发现记 §九。

## 〇、一句话结论

分三轮、共 15 批推进：

| 阶段 | 批次 | 主题 | 目标 |
|---|---|---|---|
| **P1 低风险去重** | 批 1–6 | 死代码、前端共享工具/类型/元数据、Rust 截断与错误链单源、三个小抽离、前端小重复组件、`useChatStream` 处理器去重 | 净减约 250–350 行，消除 12+ 处重复块，修掉 1 处潜在边界 panic |
| **P2 结构性精炼** | 批 7–11 | `bot_model_loop` / `migration` / `scheduler` 中风险去重；`lib.rs::run()` 728 行拆启动模块；`App.tsx` 967 行壳组件拆 hooks；设置页两个 50+ 字段 hook 内部拆域；oxlint 53 条 warning 分批治理 | 主要长函数与巨型组件降到可读规模，`lib.rs::run()` ≤150 行、`App` 组件 ≤550 行 |
| **P3 安全敏感与大文件** | 批 12–15 | `bot_archive` 解包/打包循环统一；MCP/服务启动白名单构造共享；贴线大文件预拆；仓库资产整理（需拍板） | 消除最高风险的重复段，5 个贴线 Rust 文件与前端大文件回到安全余量 |

每批独立可回滚（一批 = 一个主题 commit，或一个主题内 2–3 个连续 commit）；
批内过 `bash scripts/test-fast.sh` + 目标测试；每个阶段收尾过 `bash scripts/test-all.sh`。

---

## 一、审计基线（2026-12-17 实测）

### 1.1 规模

| 范围 | 文件数 | 行数 | 说明 |
|---|---|---|---|
| `src-tauri/src` Rust | 364 | 165,491 | 约 10.4 万生产 + 6.1 万测试（含内联 `#[cfg(test)]`） |
| `src/` TS/TSX | 348 | 77,681 | 生产 45,569 + 测试 32,112（135 个测试文件）|
| `src/ui/main.css` | 1 | 1,395 | 贴 1500 行门禁 |
| `src-tauri/tests` 集成测试 | 23 | 11,146 | 另有 fixtures 约 1.1k 行 |

### 1.2 门禁实测

| 检查 | 结果 |
|---|---|
| `cargo clippy --all-targets -- -D warnings` | ✅ 0 warning |
| `cargo machete src-tauri` | ✅ 无未使用依赖 |
| `tsc --noEmit` | ✅ 通过 |
| `knip --no-progress` | ✅ 退出码 0，无死文件/死 export/未用依赖 |
| `oxlint src` | ⚠️ 0 error，53 warning（22 exhaustive-deps / 17 set-state-in-effect / 4 no-await-in-loop / 3 refs / 3 no-array-index-key / 2 immutability / 1 purity / 1 default-prop） |
| `vitest run` | ✅ 135 文件 / 1,362 用例通过（19.5s） |
| Rust 全量测试 | ⏸ 审计时仅经 clippy 全目标编译，未跑 nextest |

### 1.3 问题清单来源（详见各批）

- **死代码**：仅 `src/ui/main.css:50-53` 的 `--fs-xs/sm/md/lg` 四个未用变量；其余
  11 处 `#[allow(dead_code)]` 都有明确理由（平台分支/测试构造器）。
- **重复块**：≥8 行重复块 20+ 处（Rust 11 组 + 前端 12 组，见 §四–§六）。
- **重复 helper**：`truncate_chars` ×4（语义不一致）、`err_chain` ×3（格式/截断/
  深度不一致）、`fmtBytes` ×2、`formatValue` ×2、`subscribeStore` ×2（暂不处理）。
- **重复类型/映射**：历史消息行内联类型 ×5、通知 kind 映射 ×2
  （`KIND_LABEL` / `KIND_META`，注释自己写着「漏一处整页崩」）。
- **超长函数/组件**：Rust 73 个 ≥120 行（`lib.rs::run` 728 行最大）；前端
  29 个 ≥100 行（`App` 967 行、`GraphCanvas` 937 行、`useSettingsVendors`
  858 行 / 返回 53 键、`useChatStream` 626 行、`useSettingsActions` 571 行 /
  返回 54 键）。
- **贴线文件**：16 个 Rust 生产文件 >1200 行、39 个 >1000 行；`bot_scheduler.rs`
  （1467）、`bot/mcp/manager.rs`（1458）、`bot/mcp/mount.rs`（1407）、
  `bot/config/commands.rs`（1434）、`db/schedule_jobs.rs`（1393）离 1500 门禁
  只剩 33–107 行；前端 `AppsPage.test.tsx`（1490）、`main.css`（1395）、
  `App.tsx`（1215）同样贴线。
- **潜在缺陷**：`src-tauri/src/bot_model_loop/sse.rs:143` 对 `String` 做
  `out.truncate(400)` 字节截断——若第 400 字节落在多字节字符中间会 panic
  （未复现的低概率风险；批 2 顺手修）。

---

## 二、全局红线与门禁约束（每批动手前必读）

### 2.1 行为等价红线

1. **对外契约不动**：命令名 / 事件名 / 字段名 / 错误码 / 主错误文案保持原样；
   允许统一的是仅出现在诊断链与截断边界的细节（见批 2 的偏离登记）。
2. **安全闸语义与顺序不动**：`bot_archive` 的路径校验 / 软链拒收 / 单文件上限 /
   目标存在 / 总量上限 / 放大比检查，`bot/mcp`、`bot/services` 的启动白名单
   逐臂字面量构造——代码抽取只能改变组织形态，不能改变检查顺序与跳过原因文案。
3. **启动顺序不动**：`lib.rs` setup 里的顺序约束（如 `apply_pending_restore`
   必须最先、`sweep_zombie_subagents` 必须先于 effects dispatcher）在抽取后
   必须保持原行序。
4. **先有锚点再动代码**：抽公共逻辑前，确认该分支有「改坏就会红」的单测/守卫；
   没有就先在同一批补一条行为测试，或在抽取时把一个测试跨分支复用。

### 2.2 门禁与文档同步三件套

| 改动类型 | 必须同提交同步 | 对应门禁 |
|---|---|---|
| 新增 / 拆分 `.rs` | `docs/rust-bot-architecture.md`：模块树条目（带 `(NNN)` 的必须精确等于实际行数）+ §6.4 源文件清单 + 开头散文「共 N 个文件、约 M 万行」三处 | `tests-audit/audit_module_map.py` |
| 改 SOP 列出的核心文件行数 | `docs/agent-audit-sop-zcode.md` §3.1 行数表 | `tests-audit/audit_sop_baseline.py` |
| 新增文件 / 拆分 | 新文件 ≤1500 行、存量只许变小；本仓白名单当前为空，超限新文件直接红 | `tests-audit/audit_file_size.py` |
| 新增 bot 族文件或跨族引用 | 族外只能走 `crate::bot::` 门面，不得 `crate::bot_*::...` 深路径 | `tests-audit/audit_bot_namespace.py` |
| 改名 / 移动被卡面 grep 钉住的符号 | 对应卡面判据同批重锚（按既有纪律：门禁拦截后当场重锚，不许积压） | `scripts/audit-card-greps.py` |
| 任何新增源码行 | `.rs/.ts/.tsx` 注释里不得出现工单号 / 批次号 / 「拍板」等字样（只进本方案、DEVLOG 与 commit message） | `scripts/test-fast.sh` 第 0 步 |

### 2.3 共享代码放置约定

- **Rust 通用错误链** → `src-tauri/src/error.rs`（crate 根中性位置，各族都能用，
  不触 bot 命名空间规则）。
- **Rust 文本截断/日志消毒** → `src-tauri/src/bot/log_sanitize.rs`（已经存在；
  跨族经 `crate::bot::log_sanitize::...`，bot 门面已有 `pub mod log_sanitize;`）。
- **TS 纯显示格式化** → `src/format.ts`（已承载日期/路径格式化）；**TS 领域类型**
  → `src/lib/*.ts`；**React 元数据组件** → `src/lib/*.tsx`。
- 不新建 `utils.rs` / `utils.ts` 杂物桶；不为单个调用方做抽象。

### 2.4 大文件拆分工具

拆分类批次（批 9、14）先「纯搬移」再「小改」，用仓库既有核对器证明没夹带修改：

```bash
python3 scripts/verify_pure_move.py <原文件> --manifest <清单> --base-dir <目录>
python3 scripts/verify_pure_move_tsx.py ...
```

---

## 三、批次总表

| 批 | 阶段 | 主题 | 主要文件 | 风险 | 预计变化 / 收益 | 依赖 |
|---|---|---|---|---|---|---|
| 1 | P1 | 死代码 + 前端共享工具/类型/通知元数据 | `main.css`、`format.ts`、`DbBackupPanel`、`AppPackageDialogs`、`RunResultView`、`AppResultCard`、`useChatHistory`、`useChatSessionActions`、`ChatPanel`、`NotificationsPage`、`HomePanels` | 低 | 净减约 40–60 行；消除 5 组重复 | 无 |
| 2 | P1 | `truncate_chars` / `err_chain` 单源 + 边界修复 | `log_sanitize.rs`、`error.rs`、`bot_skills/remote.rs`、`apps/invoke.rs`、`bot/tools/trace.rs`、`bot_web.rs`、`bot_model_loop/sse.rs`、`meta/sync.rs` | 低–中 | 净减约 35–50 行；修 `String::truncate` 边界 panic 风险 | 无 |
| 3 | P1 | `apps/mod.rs` 抽 `prepare_run` | `src-tauri/src/apps/mod.rs` | 低 | 净减约 35–45 行；batch/session 初始化单源 | 无 |
| 4 | P1 | `db/apps.rs` 行映射 + `api_handlers` 读 body 抽离 | `src-tauri/src/db/apps.rs`、`src-tauri/src/api_handlers/handlers.rs` | 低 | 净减约 40 行；防列序/响应文案漂移 | 无 |
| 5 | P1 | 前端小组件去重（5 组） | `MarkdownText`、`AppInputPanel`、`ModelSection`、`FilePreview`、`FileDiffView`、`AvatarPicker`、`ApiProviderSelect` | 低–中 | 净减约 70–90 行 | 批 1 |
| 6 | P1 | `useChatStream` 事件处理器守卫/patch 去重 + SSE 测试夹具 | `useChatStream.ts`、`bot_model_loop/tests/sse.rs`（测试侧） | 中 | 净减约 30–40 行（测试另计） | 无 |
| 7 | P2 | `bot_model_loop` 两处中风险去重 | `bot_model_loop/request.rs`、`bot_model_loop/core.rs` | 中–高 | 净减约 50–60 行 | 批 2 |
| 8 | P2 | `migration` / `scheduler` / `finalize-guard` 三处抽离 | `migration/run.rs`、`bot_skills/scheduler.rs`、`bot_model_loop/finalize.rs`、`bot_model_loop/guard.rs` | 中 | 净减约 60–75 行 | 批 7 |
| 9 | P2 | `lib.rs::run()` 728 行拆启动模块 | `lib.rs`、新增 `startup/*.rs`、架构文档 | 中 | 行数净变化≈0；`run()` ≤150 行 | 批 3 |
| 10 | P2 | `App.tsx` 壳组件拆 hooks | `App.tsx`、新增壳层 hooks | 中–高 | `App` 967 → ≤550 行 | 批 6 |
| 11 | P2 | 设置页巨型 hook 内部拆域 + oxlint 53 warning 分批治理 | `useSettingsVendors.tsx`、`useSettingsActions.ts`、~15 个告警文件 | 中 | 两 hook ≤450 行；warning 分两档下降 | 无 |
| 12 | P3 | `bot_archive.rs` 解包/打包循环统一 | `src-tauri/src/bot_archive.rs` | **高** | 净减约 50–70 行；消除安全逻辑双份 | 需拍板 |
| 13 | P3 | MCP/服务启动白名单命令构造共享 | `bot/mcp/manager.rs`、`bot/services/start.rs` | 中–高 | 净减约 30–40 行 | 需拍板 |
| 14 | P3 | 贴线大文件预拆 + 前端大组件/大测试拆分 | `bot_scheduler.rs`、`mcp/manager.rs`、`mcp/mount.rs`、`config/commands.rs`、`db/schedule_jobs.rs`、`GraphCanvas.tsx`、`AppsPage.test.tsx` | 中 | 行数净变化≈0；回到安全余量 | 批 9 |
| 15 | P3 | 仓库资产整理（已完成） | `plans/`、`gui-test-screenshots/`、`docs/` 归档 | 低 | 84 个文件归档至 `docs/archive/` | 无 |

---

## 四、P1 低风险批次（批 1–6）

### 批 1：死代码 + 前端共享工具 / 类型 / 通知元数据

**改动清单**

1. 删除 `src/ui/main.css:50-53` 的 `--fs-xs` / `--fs-sm` / `--fs-md` / `--fs-lg`
   （全仓零引用；动手前 `rg -- "--fs-" src` 复核一次）。
2. `src/format.ts` 新增两个纯函数，删两处本地拷贝：
   - `formatBytes(n: number): string` —— 从 `DbBackupPanel.tsx:25` /
     `AppPackageDialogs.tsx:22` 逐字搬入（三行判断完全一致）。
   - `formatDisplayValue(v: unknown, maxLen?: number): string` —— 基座用
     `RunResultView.tsx:273` 的实现；带 `maxLen` 时按 `AppResultCard.tsx:18`
     的 200 字符截断口径追加 `…`。`FIELD_VALUE_MAX` / `MAX_EXTRA_FIELDS`
     仍留在 `AppResultCard.tsx`。
3. 新增 `src/lib/botHistory.ts` 导出 `BotHistoryRow` 类型：
   ```ts
   export type BotHistoryRow = {
     msgId?: string | null;
     role: string;
     content: string;
     refsJson?: string | null;
     thinking?: string | null;
     toolsJson?: string | null;
     turnStatus?: string | null;
     fileChangesJson?: string | null;
     traceId?: number | null;
   };
   ```
   替换 5 处内联：`useChatSessionActions.ts:34,94,203`、
   `useChatHistory.ts:72,111`、`ChatPanel.tsx:320`；`rowsToMsgs` 参数直接收窄为
   `BotHistoryRow[]`（保留 `sid` 参数）。
4. 新增 `src/lib/notificationMeta.tsx` 导出
   `KIND_META: Record<NotificationItem["kind"], { icon: ReactNode; label: string }>`：
   把 `NotificationsPage.tsx:37` 的图标 + 文案整表搬入；`HomePanels.tsx:149`
   的 `KIND_LABEL` 删除，改用 `KIND_META[n.kind].label`；`src/lib/notifications.ts`
   头注释里「新增 kind 必须同步两处」改为「单一 `KIND_META` 穷举」。
   `Record` 的穷举类型保证新增 kind 时编译期报错（不再靠人记）。
   同步 `NotificationsPage.test.tsx:95` 相关断言（导入来源改 lib，断言保留）。

**语义保留**：三个格式化函数输出逐字不变（`formatDisplayValue` 不带 `maxLen`
时与 `RunResultView` 完全一致）；通知卡片渲染用到的 icon / label 逐项不变。

**验收**：`npx tsc --noEmit`；`npx oxlint src`；`npx --no-install knip --no-progress`；
`npx vitest run` 全量（19s 可接受，确保 HomePage / NotificationsPage / ChatPanel /
Settings / Apps 各测试都过）。

**回滚**：单 commit 回滚无副作用。

---

### 批 2：`truncate_chars` / `err_chain` 单源化 + 边界修复

**A. `truncate_chars` 收敛（3 份本地拷贝 → `bot::log_sanitize`）**

| 调用点 | 现状 | 统一后 |
|---|---|---|
| `src-tauri/src/bot_skills/remote.rs:1080` | 结果 ≤ `max` 字符（`take(max-1)+'…'`） | `truncate_chars(s, max.saturating_sub(1), true)` |
| `src-tauri/src/apps/invoke.rs:37` | 结果 ≤ `max+1` 字符（`take(max)+'…'`） | `truncate_chars(s, max.saturating_sub(1), true)`，保持总长 ≤ `max` |
| `src-tauri/src/bot/tools/trace.rs:240` | 同 `invoke.rs` | 同上 |

- 统一口径为「**结果总长 ≤ max（含省略号）**」，与 `remote.rs` 原口径一致；
  `apps/invoke.rs` 与 `trace.rs` 在「恰好超限一个字符」时输出会由「原样」变为
  「末位换省略号」——这是有意的边界口径统一，需检查相关断言并在 §九 登记。
- 若某调用点的上限是「显式字段长度契约」（如 `CARD_SUMMARY_MAX_CHARS`），
  改前先确认调用方没有再对长度做二次断言。
- 测试：`bot/log_sanitize.rs` 已有 5 条 `truncate_chars` 边界测试，补一条
  「总长口径」用例在调用点核对（或直接断言 `apps::invoke` 既有测试）。

**B. `err_chain` 收敛（3 份 → `src-tauri/src/error.rs` 一份）**

- 新增 `pub fn err_chain(e: &(dyn std::error::Error + 'static)) -> String`：
  - 统一格式：`顶层消息 ← cause1 ← cause2`（沿用 `sse.rs` 分隔符）；
  - 硬深度上限 8（沿用 `meta/sync.rs` 的防环设计）；
  - 长度上限 **400 个字符**（不是字节），按字符边界安全截断——
    同时修掉 `sse.rs:143` `out.truncate(400)` 的多字节边界 panic 风险；
  - 调用点：`bot_web.rs:37`、`bot_model_loop/sse.rs:135`、`meta/sync.rs:132`
    三处本地函数删除，改 `use crate::error::err_chain;`。
  - `bot_web.rs` 与 `meta/sync.rs` 的失败文案分隔符随之变化（`（原因: x）` /
    `：x` → ` ← x`）；前缀文案（如 `models.dev 请求失败`）不动；
    `meta/sync.rs:450` 只断言前缀，不会被破坏。
- 测试：在 `error.rs`（或 `sse.rs` 既有测试模块）补 3 条：
  1. 链接展开包含 cause 文本；
  2. 多字节字符超 400 字符不 panic 且 ≤400 字符；
  3. 深链（>8 层）在第 8 层截断。
- 验收：`cargo nextest run -E 'test(err_chain) or test(sse) or test(bot_web) or test(meta)'`；
  `cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings`。

**偏离登记**：错误链分隔符统一与截断边界统一 → 写进本方案 §九 + DEVLOG 一行。

---

### 批 3：`apps/mod.rs` 抽 `prepare_run`

**重复位置**：`src-tauri/src/apps/mod.rs:103` 的 `run()` 与 `:546` 的
`run_session()` 前约 50 行逐字重复。

**设计**

```rust
struct PreparedRun {
    run_id: i64,
    dir: std::path::PathBuf,
    script_abs: std::path::PathBuf,
    script_text: String,
    output_dir: std::path::PathBuf,
    started: Instant,
}

fn prepare_run(
    app: &App,
    script_rel: &str,
    kind: &str, // "batch" | "session"
    timeout_secs: Option<u64>,
    app_handle: &AppHandle,
) -> Result<PreparedRun, String>
```

- 按原顺序执行：`app_dir` → `script_rel_path` → 脚本存在检查 → `ensure_contract_dirs`
  → `sweep_stale_runs` → 持写锁 `record_app_run(kind)` → `apps.run_started` 审计
  → `started` → 建 `output_dir`（失败 `mark_run_failed`）→ 读脚本（失败
  `mark_run_failed`）。错误文案与审计键逐字不变。
- `run()` / `run_session()` 保留各自后续执行器（batch 驱动 vs 会话注册），
  只替换公共前导。
- 注意：`run_session` 后续用到 `ActiveSessionRegistration`，prep 返回的
  `output_dir` / `script_text` / `run_id` / `started` 与其衔接保持原变量名与类型。

**验收**：`cargo nextest run -E 'test(apps)'`；`cargo clippy --all-targets -- -D warnings`。
预期净减约 40 行。

---

### 批 4：`db/apps.rs` 行映射 + `api_handlers/handlers.rs` 读 body 抽离

**A. `src-tauri/src/db/apps.rs`**

- 新增常量 `const APP_SELECT_COLS: &str = "id, name, description, icon, input_schema, script_path, manual, status, enabled_at, created_at, updated_at, timeout_secs, runtime";`
- 新增 `fn row_to_app(r: &rusqlite::Row<'_>) -> rusqlite::Result<App>`（13 个
  `r.get(n)?` 收一处）。
- `list_by_status` 的 SQL 用 `format!("SELECT {APP_SELECT_COLS} FROM apps WHERE {where_clause} ORDER BY updated_at DESC")`；
  `get_app` 用 `format!("SELECT {APP_SELECT_COLS} FROM apps WHERE id = ?1")`（或
  `concat!` 常量串）；两处 `.query_map(..., row_to_app)`。
- 语义：列顺序 / where / order 不变；`row_to_app` 的 `r.get` 索引与列清单顺序绑定，
  今后加列只改一处。

**B. `src-tauri/src/api_handlers/handlers.rs`**

- 新增 `fn read_body_or_respond(req: &mut Request) -> Option<Vec<u8>>`：
  内部就是对 `read_body_limited(req)` 的 5 臂 match，分别回 413/408/400/400
  原响应（`"body too large"` / `"body read failed or timed out"` /
  `"malformed Content-Length header"` / `"request body is not valid UTF-8"`）；
  出错返回 `None`。
- `create_task`（`:204`）与 `update_task`（`:383`）改
  `let body = match read_body_or_respond(&mut req) { Some(b) => b, None => return };`。
- 顺带可选项（低风险）：`:513-545` 与 `:625-650` 的 `rmw` 结果匹配尾段同形
  （Load / NotFound / Upsert 三臂 + 成功臂），可抽一个 `respond_rmw_result`
  小 helper；若触及 `break 'rmw` 借用复杂则本轮跳过，不强求。

**验收**：`cargo nextest run -E 'test(api) or test(apps)'`；clippy 全绿。

---

### 批 5：前端小组件去重（5 组）

| 组 | 位置 | 抽法 | 关键保留点 |
|---|---|---|---|
| B1 | `MarkdownText.tsx:60` 与 `:95` | 抽 `LinkAnchor({ isUrl, target, title, children })` 局部组件，code 与 `a` 两个渲染器共用 | `href` 仅 URL 时给、路径链接 `role="link"` + `tabIndex=0` + Enter 触发、`title` 文案、className 逐字不变 |
| B2 | `AppInputPanel.tsx:48` 与 `:131` | 抽 `RunButton({ running })` | `type="submit"`、`disabled`、`Loader2/Play` 图标与「运行中…/运行」文案、Tailwind 类串不变 |
| B3 | `ModelSection.tsx:292` 与 `:343` | 抽 `MetaSyncAction({ busy, msg, onSync })`（「更新模型库」按钮 + `metaSyncMsg` 行） | `title` / `disabled` / 文案 / 排版 class 不变 |
| B4 | `FilePreview.tsx:111` 与 `FileDiffView.tsx:41` | 新建 `src/components/ChatPanel/FileHeader.tsx`，收 `{ name, path, added?, deleted?, changes? }` | 文件图标、truncate 双行、增删行着色与 `changes > 1` 附加文案不变 |
| B5 | `AvatarPicker.tsx:33` 与 `ApiProviderSelect.tsx:20` | 先抽 `usePopoverListbox`（`open` / `activeIdx` / `rootRef` / `triggerRef` / `listboxId` / `useDismissable` 含焦点归还），再视情况抽键盘处理 | 网格方向键（4 列）与列表方向键差异保留在调用方；Esc/点外/焦点归还激活钮的时序不变；两组件现有测试全过，另补 1 条键盘用例 |

**验收**：`npx tsc --noEmit`；`npx oxlint src`（error=0）；相关 vitest：
SettingsPage / AppsPage / ChatPanel / Markdown / FilePreview 测试；knip。

---

### 批 6：`useChatStream` 事件处理器去重 + SSE 测试夹具

**A. `src/components/ChatPanel/useChatStream.ts:150-300`**

四个工具事件处理器（`bot-tool` / `bot-tool-name` / `bot-tool-done` /
`bot-tool-running`）重复两段样板：

1. 前置守卫：`sid === null` 返回 → 非当前会话且非 inflight 返回 → `noteSeq`
   去重 → `ensureMeta(sid)`；
2. 落视图尾：给最后一个 `streaming` 消息替换 `tools` 后 `setMessages`。

抽法（模块级/闭包内各一个）：

```ts
function patchLastStreaming(prev: Msg[], tools: ToolCall[]): Msg[] {
  const last = prev[prev.length - 1];
  if (!last || !last.streaming) return prev;
  const copy = [...prev];
  copy[copy.length - 1] = { ...last, tools };
  return copy;
}

const gateToolEvent = (
  p: { sessionId?: string | null; seq?: number } | null | undefined,
) => {
  const sid = p?.sessionId ?? null;
  if (sid === null) return null;
  if (sid !== sessionIdRef.current && !streamState.isInflight(sid)) return null;
  if (!streamState.noteSeq(sid, p?.seq)) return null;
  return { sid, meta: streamState.ensureMeta(sid) };
};
```

每个处理器保留各自领域更新（拼工具数组的逻辑），末尾统一
`meta.tools = tools; if (sid === sessionIdRef.current) setMessages(prev => patchLastStreaming(prev, tools));`。

**语义核对点**（逐条对照现码，防丢分支）：
- 原代码 `bot-tool` / `bot-tool-name` / `bot-tool-done` / `bot-tool-running`
  都是「先 `m.tools = tools`，再 `if (sid !== current) return; setMessages(...)`」——
  非当前会话仍要写 `ensureMeta` 的权威副本，新 helper 必须保持同样顺序；
- `bot-tool-running` 的 `startedAt: Date.now()` 只在 running 分支赋值；
- `bot-tool-done` 的 `card: card ?? x.card` 等字段合并逻辑原样保留；
- `bot-chat-delta` / `bot-think-delta` 的 guard 也可看向量化，但两份处理器各自
  带 `noteSeq` 与 meta 累加，若抽后不能明显减少行数则保持原样（不硬抽）。

**B. 测试侧（低优先，可选同批）**：`src-tauri/src/bot_model_loop/tests/sse.rs`
每个用例重复约 60 行 `LlmHttp` / `ModelLoopDeps` / mock 响应搭建——抽
`fn llm_http()` 已在，再抽 `fn mock_response(chunk: &str)` 与 `fn deps(...)`
builder 即可。此项不影响生产代码，放批 6 尾部或另开测试整理 commit。

**验收**：`npx tsc --noEmit`；`npx vitest run` 中 `ChatPanel*.test.tsx` 全过
（stream / inflight / send / session / usage）；如果改了 `tests/sse.rs` 跑
`cargo nextest run -E 'test(bot_model_loop)'`。

---

## 五、P2 结构性精炼（批 7–11）

### 批 7：`bot_model_loop` 两处中风险去重

**A. `src-tauri/src/bot_model_loop/request.rs:213` 与 `:270`（约 30 行 ×2）**

两处模式相同：改了 `msgs` 之后重建 `work.body`，失败则走同一段
`skill_finish` + `llm.request_failed` 审计 + `ErrorDisposition::Fatal(err)`。
抽：

```rust
fn rebuild_body(
    http: &LlmHttp,
    work: &mut RequestWork,
    plan: &RequestPlan,
    deps: &ModelLoopDeps,
) -> Result<(), ErrorDisposition>
```

- 内部调用原 `build_request_body(http, &*work.msgs, &plan.tools, plan.state.openai_usage_supported)`，
  失败路径逐字保留原审计字段与错误文案（`Anthropic 消息转换失败：{e}{hint}`）；
- 两处调用点改为 `if let Err(d) = rebuild_body(...) { return d; }`（或按实际
  控制流适配 `ErrorDisposition` 返回）。

**B. `src-tauri/src/bot_model_loop/core.rs:353` 与 `:400`（约 40 行 ×2）**

读流侧（`send_stream` 失败）与收尾侧（`stream_round` 失败）重复：
`fail.retryable && !fail.emitted_body && stream_retry < MAX_STREAM_RETRIES`
→ 计数 + `llm.stream_retry` 审计 → 停止检查 → `emit("bot-turn-restart")` →
`LLM_RETRY_DELAY` 睡眠 → `continue`；否则拼 `retried_note` + `skill_finish`
后返回 `Err`。

抽内层 helper（用 enum 表达控制流，避免 `continue` 不能跨函数）：

```rust
enum StreamFailureAction {
    Retry,
    Stopped(String, Vec<...>, Vec<ChatMsg>), // 或调用点需要的成功返回载荷
}
fn handle_stream_failure(
    fail: &StreamFailure,
    stream_retry: &mut u32,
    stop: &StopGuard,
    deps: &ModelLoopDeps,
    skill_finish: /* 闭包签名按现码 */,
    emit: /* 闭包 */,
) -> Result<StreamFailureAction, CommandError>
```

- 若参数超过 8 个、抽取反而难读，则**允许退化为局部宏**或保留一处薄封装；
  方案目标是消除双份判定逻辑，不为了函数签名好看而引入 struct 堆砌。
- **锚点追加**：确认读流侧与收尾侧各有一条「可重试失败 → 重发一次」的单测；
  若现有测试只覆盖一侧，补另一侧（否则抽完没人守）。

**验收**：`cargo nextest run -E 'test(bot_model_loop)'`（或全 lib）；clippy 全绿；
`llm_integration` 集成测试若本地可跑一并跑（mock LLM，不花钱）。

---

### 批 8：`migration` / `scheduler` / `finalize-guard` 三处抽离

1. **`src-tauri/src/migration/run.rs:174` 与 `:287`（约 25 行 ×2）**
   - `move` 分支与 `delete` 分支在「源文件不存在」时都走：查 pending journal
     → `dst_exists` → `decide_src_missing` → `RepairMove`（改路径/记 moved/
     入 commit 队列/写报告与日志）或 `Unbind`（按分支补 commit/解绑）。
   - 抽法：引入 `struct ReconcileCtx<'a>`（持 `jconn`、`t`、`f`、`new_files`、
     `journals_commit_after_batch`、`report`、`task_changed` 的 `&mut`），方法
     `fn reconcile_missing_src(&mut self, name: &str) -> Result<ReconcileOutcome, String>`
     返回「已修/已解绑/需外层继续原逻辑」；避免把 8 个 `&mut` 平铺成函数参数。
   - 语义核对：日志文案 `修复绑定「{name}」→ {dst}（上轮 move 落库失败，journal={journal_id} 对账恢复）` 逐字保留；`report.moved += 1` 只在 `RepairMove` 发生。

2. **`src-tauri/src/bot_skills/scheduler.rs:505` 与 `:546`（失败收尾尾段）**
   - 两段共同尾：`run_rollback_segment_core(...)` → `final_reason` 文案
     `技能「{name}」Step {index} ({title}) 失败：{text}` → `format_completed_summary`
     → `persist_outcome(..., "failed_recoverable", ...)` → 返回
     `Ok(DslOutcome::FailedButRecoverable { ... })`。
   - 抽 `fail_step(...)`；allowed-tools 违规分支独有的 `audit_log_hook`
     与它的具体 `text` 文案保留在调用点之前；工具失败分支独有的
     `sink_skill_failure_lesson`（仅 `!ctx.is_empty()`）保留在调用点之后。
   - 风险点：两个分支的 `rb_attempted` 来源与 `text` 构造不同，参数传值不要合并语义。

3. **`src-tauri/src/bot_model_loop/finalize.rs:274` 与 `guard.rs:88`（侧调 ~15 行同形）**
   - 两处都构造 `side_msgs` 后调 `crate::bot_chat::summarize_http(...)`（参数：
     client/base_url/api_key/model/""/&side_msgs/provider/32/None/None）。
   - 在 `bot_model_loop` 内加一个小 helper
     `async fn sidecall_yn(http: &LlmHttp, prompt: String) -> Result<String, CommandError>`
     （或复用现有相似 helper，若有则直接调），两处各自保留 prompt 构造与判定
     后的审计/回写逻辑。

**验收**：`cargo nextest run -E 'test(migration) or test(bot_skills) or test(bot_model_loop)'`；
clippy 全绿。

---

### 批 9：`lib.rs::run()` 728 行拆启动模块（含文档同步）

**目标**：`run()` 从 728 行降到 ≤150 行；plugin 注册链保持原样，仅把 `setup`
里的内联块移入新模块，**行序/顺序约束/日志文案逐字不变**。

**新增文件**（放在 `src-tauri/src/startup/`，非 bot 族，不触命名空间门禁）：

| 文件 | 内容 |
|---|---|
| `startup/mod.rs` | `pub fn init(app: &tauri::App)`（按原顺序调用下面两组）+ 两个子模块声明 |
| `startup/services.rs` | 同步初始化：`apply_pending_restore`、panic hook + logger、`ApiState` / `AppState` manage、`app_data_dir` 审计、`migrate_legacy_runtime_files`、`bot_skills::materialize_at_startup`、`bot_onions::materialize_builtin_configs`、`rebuild_intent_routes`、`start_scheduler`、`trace_sink::init`、`due_notify`、`services::start_output_sweeper`、API 自动恢复 |
| `startup/background.rs` | 全部 `spawn_blocking` / `spawn` / `std::thread::spawn` 块（顺序与依赖注释一起搬）：stale app runs 清扫、MCP 重载、legacy key 迁移链（含 CONFIG_WRITE_LOCK 块）、内置 MCP 补写、UI flag 审计、`memory::embed::warmup_async`、ort/db/embed 三项 `startup_selfcheck`、记忆整理调度器、correction 聚类调度、meta 种子+同步、journal replay、migration 轮询、py-runs 清扫、僵尸子 agent 清扫→`effects::spawn_dispatcher`、工作单元清扫等 |

**关键约束清单**（搬移时逐条对照原注释）：
- `apply_pending_restore` 必须是 setup 中第一件事（任何 `open_db` 之前）；
- `sweep_zombie_subagents` 必须在 `bot::effects::spawn_dispatcher` 之前（同一
  async 块内先 `spawn_blocking` 再 spawn，不可拆成无序并发）;
- 三处迁移（schema → legacy key → search key → MCP secrets）顺序不能换；
- 所有 `app.handle().clone()` 的捕获与 `spawn_blocking(move || ...)` 的 move 语义
  逐块保持原样，别顺手改 `Arc`/`AppHandle` 传递方式。

**文档同步**（同提交）：
- `docs/rust-bot-architecture.md` 模块树加 `startup/` 条目（带行数标注的写实际值）、
  §6.4 源文件清单补 3 个新文件、开头「共 N 个文件、约 M 万行」更新；
- 若 `docs/agent-audit-sop-zcode.md` §3.1 有 `lib.rs` 行数行则同步更新；
- 跑 `python3 -m pytest tests-audit/audit_module_map.py tests-audit/audit_sop_baseline.py tests-audit/audit_file_size.py -q` 直至全绿。

**验收**：`bash scripts/test-all.sh`（nextest 全量 + vitest + 对拍）；
`cargo clippy --all-targets -- -D warnings`；有条件时跑
`bash scripts/realmachine/smoke.sh` 冒烟启动（启动顺序改动建议实机走一遍）。

**风险与回滚**：单一 commit 可整笔 revert；搬移过程用 `verify_pure_move.py`
核对未夹带逻辑修改。

---

### 批 10：`App.tsx` 壳组件拆 hooks（`App` 967 行 → ≤550 行）

**现状**：`src/App.tsx:247` 的 `App` 组件 967 行、22 个 `useEffect`、十余个
事件监听与启动加载全在一个函数体内；模块级 `mutating` 串行队列在组件外
（`App.tsx:94-100`），拆分时**不得**移进 hook。

**拆分方案**（按关注点，移到 `src/components/` 或 `src/lib/` 的新 hook 文件）：

| Hook | 迁入内容 | 对 JSX 的暴露 |
|---|---|---|
| `useAppTheme` | `theme` state、`applySetting` / `getSetting` / `subscribeSystem`、字号同步、`toggle-theme` 监听与全局快捷键触发的主题切换 | `theme`、`setTheme`/`toggleTheme` |
| `useAppShortcuts` | 全局 `keydown`（⌘K 搜索、⌘N 新建等）、Tauri 事件 `quick-add` / 命令面板触发、`showQuickAdd` 类状态 | 打开面板的回调/状态 |
| `useAppStartup` | 首屏 `loadTasksFromDb`、通知权限请求、迁移探针/迁移页事件、图谱松动度迁移、归档规则加载、机器人开关读取等启动型 effects | 只暴露 JSX 需要的最小值；大部分副作用不回传 |
| `useTaskActions` | `mutating` 队列包装的 task mutate 函数（`mutate` helper、拖拽改列、patch 回滚、删除/恢复等） | `mutateTasks` / 具体 handler |
| `useAppNotifications` | 通知角标计数订阅、`NOTIFICATIONS_CHANGED_EVENT` 监听 | `pendingNotif`、刷新函数 |

**实施纪律**：
- **一次只搬一块**：每搬一个 hook 跑一次 `npx tsc --noEmit` + `App.test.tsx`；
- **effect 顺序不变**：依赖数组原样搬，不改语义；lint 修复留到批 11；
- **不改任何 event 名 / localStorage key / invoke 命令名**；
- 新 hook 若有未使用返回项会被 knip/tsc 抓出，只暴露 JSX 真用的字段。

**验收**：`npx tsc --noEmit`；`npx vitest run` 全量（App.test.tsx 1139 行是主锚点）；
`npx --no-install knip --no-progress`；oxlint error=0。

---

### 批 11：设置页巨型 hook 内部拆域 + oxlint 53 warning 分批治理

**A. `useSettingsVendors.tsx`（900 行 / 返回 53 键）与 `useSettingsActions.ts`（571 行 / 54 键）**

优先做**内部拆域**（对外返回面不变，零调用点改动）：
- `useSettingsVendors.tsx` 内部拆出：
  - `useMetaLibrarySync.ts`（~150–200 行）：models.dev 同步状态/搜索/应用厂商预设
    与模型（`metaProviders`、`metaSyncBusy`、`metaSyncMsg`、`applyMetaProvider`、
    `syncMetaLibrary` 等）；
  - `useVendorEditing.ts`（~200–250 行）：当前厂商表单态（`keyInput`、
    `vendorBaseUrl`、`vendorProtocol`、`makeVendorActive`、`saveVendorPage` 等）；
  - `useSettingsVendors` 保留编排、组合返回值并补 `useMemo`（若需要）。
- `useSettingsActions.ts` 按「加载保存配置 / 参数（模型参数视图） / 连接测试与
  校验」三段拆内部子 hook，同样保持返回对象键集合不变。
- 若拆后主编排文件仍 >600 行，再把「返回分组对象」作为独立批次评估（会改
  `SettingsPage.tsx` 的 ~135 个解构引用，收益是调用点更清晰，但改动面大，单列）。

**B. oxlint 53 warning 分两档**

| 档 | 规则 | 条数 | 处置 |
|---|---|---|---|
| 一·直接修 | `no-array-index-key`（3）、`refs`（3）、`purity`（1：`GraphPage.tsx:177` 渲染期 `Date.now()`）、`no-object-type-as-default-prop`（1：`TaskPool.tsx:26`）、`immutability`（2：`useChatHistory.ts:129` 的 `loadFinalText` 自引用、`useSettingsActions.ts:398` 的 `refreshUi` 自引用） | ~10 | 逐条修（自引用改具名函数表达式或 `useRef` 保持行为）；每条跑对应组件测试 |
| 二·分诊后修 | `exhaustive-deps`（22）、`set-state-in-effect`（17）、`no-await-in-loop`（4） | ~43 | 按「明确 bug → 修；依赖本就有意省略 → 保持现状并留注释说明」逐文件分诊；**不为了清零 warning 加 disable 注释** |

**验收**：`npx tsc --noEmit`；`npx oxlint src` error=0；warning 较基线下降并记录
剩余清单（写入本方案 §九）；`npx vitest run` 全量。

---

## 六、P3 安全敏感与大文件预拆（批 12–15，开工前需拍板）

### 批 12：`bot_archive.rs` 解包/打包循环统一（高风险）

**现状**：
- `unpack_zip`（`src-tauri/src/bot_archive.rs:282` 起，主循环从 `:325`）与
  `unpack_tar`（`:397` 起，主循环从 `:449`）的「单条目校验 + 写盘 + 限额」
  约 56 行逐字重复；差异只在入口：zip 的软链判定（`is_symlink_mode`）与 tar
  的 UTF-8 转码/`etype` 判定在前，之后流程完全相同；
- `pack_tar`（`:711`）里 `TarGz` 与纯 tar 的写入循环约 25 行重复。

**设计**
- 抽共享条目处理函数（以闭包传「写出字节」动作，避免 zip/tar 类型互斥）：
  ```rust
  fn process_entry<W>(
      raw_name: String,
      size: u64,
      limits: &Limits,
      dest: &Path,
      out: &mut UnpackOutcome,
      compressed_total: u64,
      write: W,
  ) -> std::io::Result<()> where W: FnOnce(&Path) -> std::io::Result<u64>
  ```
  内部逐字保留：`is_dir` 建目录 → `safe_rel_path`（跳过原因文案）→
  `entry.size() > max_entry_bytes` → `joined_under` → `final_path.exists()` →
  `write`（`InvalidData` 记跳过，其余上抛）→ `total_bytes` 累计 →
  `max_total_bytes` → `RATIO_FLOOR_BYTES` / `MAX_EXPANSION_RATIO`。
  跳过原因四段中文文案**一字不改**（实机卡与单测按文案断言）。
  若借用检查因 `out` 多字段可变借用打架，把 `out` 字段收进小 struct 或传
  独立 `&mut` 参数，不要为了过借用把逻辑拆散。
- `pack_tar` 抽泛型写入 helper `write_tar_entries<W: std::io::Write>(builder: &mut tar::Builder<W>, files: &[(PathBuf, String)], limits: &Limits, progress) -> io::Result<(u64, usize)>`，`TarGz` 分支把 `GzEncoder` 交给它，`finish/into_inner` 差异留外层。

**安全验收（必须先行）**：动代码前逐项确认 `bot_archive.rs` 现测试覆盖以下
分支，缺哪条先补哪条再抽：
1. 绝对路径 / `..` / 盘符 / 控制字符路径被跳过且文案不变；
2. 软链条目不落盘；
3. 单文件声明大小超限被跳过；
4. 目标已存在不覆盖；
5. 解压总量超限中止；
6. 放大比超限中止；
7. tar.gz 与 zip 正常往返（pack → unpack）仍通过。

**验收**：`cargo nextest run -E 'test(bot_archive)'`；`bash scripts/test-all.sh`；
`python3 scripts/audit-card-greps.py`（涉及归档的卡面判据不得漂移）。
**门槛**：此项列为 P3 最高风险——若评审时认为收益（~60 行）不抵风险，可只做
「测试补齐 + 注释标注重叠关系」而不合并，方案允许跳过本批并登记原因。

---

### 批 13：MCP / 服务启动白名单命令构造共享（中高风险）

**现状**：`src-tauri/src/bot/mcp/manager.rs:771-790` 的 `spawn_service` 与
`src-tauri/src/bot/services/start.rs:12` 的 `build_command` 各自包含：
`STDIO_LAUNCH_ALLOWLIST.contains` 检查 + 10 臂逐字面量 `Command::new` 构造
（`npx/bunx/uvx/pipx/node/deno/python/python3/docker/podman`）。
两条路径的白名单文案相同、臂集合相同，但各抄一份。

**设计**
- 把 `build_whitelisted_command(command: &str) -> Result<Command, String>` 收到
  一处（建议 `bot/services/start.rs` 保留为单一实现并 `pub(crate)` 暴露，或
  移到 `bot/procs.rs` 等中性位置——以不破坏现有模块归属为准，二选一在实现时定）；
- `manager.rs` 调用它并只补 MCP 自己的 `args/env/current_dir/stderr` 设置；
- **逐臂字面量构造必须原样保留**（源码层面不允许「运行时变量 → 进程名」）；
- 现有 parity 单测（注释称「评审 parity 单测锁双清单」——找到它并改为直接
  遍历 `STDIO_LAUNCH_ALLOWLIST` 断言每个命令都能构造、白名单外命令都拒绝）。

**验收**：`cargo nextest run -E 'test(mcp) or test(services)'`；clippy 全绿。

---

### 批 14：贴线大文件预拆 + 前端大组件/大测试拆分

**优先级顺序**：先「内联测试外移 / 纯搬移」（极低风险），再按职责切生产代码。

**Rust（先跑 `wc -l` 与 `grep -n "#\[cfg(test)\]"` 确认最新切法）**

| 文件 | 行数（2026-12-17） | 建议 |
|---|---|---|
| `src-tauri/src/bot_scheduler.rs` | 1467 | 主逻辑按「触发时刻计算 / 作业执行 / 预演与命令」切子模块（目录已有 `app_job.rs`、测试子模块），facade 保持导出 |
| `src-tauri/src/bot/mcp/manager.rs` | 1458 | 先把内联测试外移/确认外置（`#[cfg(test)]` 多处），再把连接生命周期与配置加载拆文件 |
| `src-tauri/src/bot/mcp/mount.rs` | 1407 | 工具分类/`build_mounted_tools` 与严格加载拆分 |
| `src-tauri/src/bot/config/commands.rs` | 1434 | 配置 sanitize/保留字段 helper 与命令壳拆分 |
| `src-tauri/src/db/schedule_jobs.rs` | 1393 | `:916` 起的测试是否可外移；校验（`validate_content`）与读写查询拆分 |

**前端**

| 文件 | 行数 | 建议 |
|---|---|---|
| `src/components/GraphPage/GraphCanvas.tsx` | 1134（组件 937） | 场景构建/交互事件/渲染拆子组件或 helpers（`graph-scene.ts` 已存在，可复用其边界） |
| `src/components/SettingsPage/MemoryPanel.tsx` | 794（组件 567） | 记忆列表/提案/IO 三块拆子组件 |
| `src/components/WorkspacePage.tsx` | 653（组件 567） | 面板区块拆子组件 |
| `src/components/AppsPage/AppsPage.test.tsx` | 1490 | **必须优先**：按 describe 块拆测试文件（纯搬移，`verify_pure_move_tsx.py` 核对），否则下一次加用例即触 1500 门禁 |
| `src/ui/main.css` | 1395 | 暂列观察项：拆分需调整 `@import` 顺序且收益有限，非必要不做 |

**每拆一个文件**：同步 `docs/rust-bot-architecture.md` 三处 + 跑
`audit_module_map` / `audit_file_size`；测试外移类用纯搬移核对器；
`bash scripts/test-all.sh` 收尾。

---

### 批 15：仓库资产整理（可选，需拍板）

- `plans/`：20 个已完成的动效计划（README 自述各条均已落地）——建议整目录移入
  `docs/archive/plans/` 或删除前确认无文档外链引用；
- `gui-test-screenshots/`：64 个文件 / 10MB 跟踪入仓——确认是否仍有验收引用，
  无则移出仓库或以验收文档附件形式归档；
- `docs/`：70MB / 222 个 md（含历史方案、截图、Logo、docx 等）——**不动正文**
  （历史账本是本仓资产），仅评估超大附件是否有归档去向。
- 本批不影响任何代码与门禁；不拍板则整批跳过。

---

## 七、验收标准与进度回填

### 7.1 固定验证命令

```bash
# 每批（快检：fmt / check / clippy / machete / tsc / knip / oxlint / vitest --changed）
bash scripts/test-fast.sh

# 每阶段收尾（nextest 全量 + vitest 全量 + 11 个 pytest 对拍 + 4 个独立守卫）
bash scripts/test-all.sh

# 拆/增 .rs 后先行自查（快速反馈，避免等全量）
python3 -m pytest tests-audit/audit_module_map.py tests-audit/audit_sop_baseline.py \
                  tests-audit/audit_file_size.py tests-audit/audit_bot_namespace.py -q

# 移动/改名被卡面 grep 钉住的代码后
python3 scripts/audit-card-greps.py
```

### 7.2 每批完成定义（DoD）

1. 目标改动完成，行为测试 / 断言无回归（新增分支有锚点）；
2. `scripts/test-fast.sh` 绿；阶段内最后一批后 `scripts/test-all.sh` 绿；
3. 新/拆 `.rs` 已同步架构文档三处且 `audit_module_map` 绿；
4. 无新增 `oxlint` error；无新增 `#[allow(...)]`（确需豁免写清理由）；
5. 提交信息说明批次主题与净变化，源码注释不出现工单号/「拍板」字样；
6. 回填 §7.3 进度表。

### 7.3 进度回填表（落地时逐行填）

| 批 | 状态 | commit | 净变化（估→实） | 备注 / 偏离 |
|---|---|---|---|---|
| 1 | 已完成 | `607ea593`、`4a26570e` | −40~60 → 生产约 −40（含新增测试与两个新文件共 15 文件 +142/−145） | 拆两次提交（CSS 变量 / 四项合并）；新文件 botHistory.ts / notificationMeta.tsx |
| 2 | 已完成 | `d6b0bc63` | −35~50 → 生产约 −35（含新增测试共 12 文件 +174/−99） | 错误链格式与截断边界统一（§九 R-1/R-2 已落地）；同步架构文档行数与 DEVLOG |
| 3 | 已完成 | `37380264` | −35~45 → −12（1 文件 +58/−70） | PreparedRun 含 now_ms（衔接 finish 时间基准）；app_dir_arg 等后续执行器原样保留 |
| 4 | 已完成 | `aafd499f` | −40 → −29（2 文件 +61/−90；apps.rs 460→439、handlers.rs 653→645） | `read_body_or_respond` 传值并在成功时归还 `Request`（`Request::respond` 消费 `self`）；`update_task`/`delete_task` 尾段 rmw 匹配因局部 enum 差异未抽 |
| 5 | 已完成 | `657e11ac` | −70~90 → 既有源码 −70（7 文件）；新增两个辅助文件 +113；含测试共 +66（10 文件 +289/−223） | B1–B5 全做；`MetaSyncAction` 增 `children` 插槽以保持原 DOM（按钮行与 msg 行同级）；`usePopoverListbox` 额外收 `closeAndRefocus` 与键盘前置守卫（Tab/关闭态方向键展开），网格/列表方向键差异留在调用方；ProfileRow 测试补 1 条网格键盘用例 |
| 6 | 已完成 | `4970cfc0` | −30~40 → −123（3 文件 +117/−240；useChatStream 650→633、tests/sse.rs 402→296） | 四个工具处理器共用 `gateToolEvent` 与 `patchLastStreaming`（保持先写 meta.tools 再仅当前会话 setMessages 的顺序）；SSE 测试抽 `mock_response` / `deps`（noop 回调为静态 fn 指针）；同步架构文档（sse.rs 296、总行数约 16.5 万行） |
| 7 | 已完成 | `734d5cb4` | −50~60 → +6（4 文件 +113/−107；core.rs 1312→1319、request.rs 775→774） | `rebuild_body`（request.rs）+ `StreamFailureAction`/`handle_stream_failure`（core.rs，enum 控制流保可读，故行数略增）；`CommandError::Internal` 显式变体避开降级防线；两端重试测试已有（stream_failure / stream_error_retry）；同步架构文档与 SOP 行数 |
| 8 | 已完成 | `b2024efb` | −60~75 → +54（8 文件 +205/−151；run.rs 480、scheduler.rs 650、request.rs 796、guard.rs 708、finalize.rs 392、tests/guard.rs 1426） | `ReconcileCtx::reconcile_missing_src` 消费 self：RepairMove 内改 path 后入 `new_files`、Unbind 丢弃（保留原语义）；`unbind_with_src` 区分 move/delete 文案后缀；`fail_step` 返回 `(final_reason, DslOutcome)`，allowed-tools 审计与工具失败教训沉淀留在调用点；`sidecall_yn` 放 `request.rs` 并由门面转出，`stop_guards_the_two_long_awaits` 重锚为「唯一文件定位 + `sidecall_yn(` 调用点」；同步架构文档与 SOP 行数 |
| 9 | 已完成 | `057ad3b9` | ≈0（结构）→ +74（17 文件 +760/−686；lib.rs 1384→750，`run()` 728→87 行；新增 startup/{mod,services,background,commands}.rs 计 19/212/263/206 行；文件 364→368、总行数 16.5→16.6 万） | setup 按原顺序拆入 mod/services/background：因原 setup 中同步块与后台块交错，mod.rs 以五阶段调用（`services::init_base` → `background::spawn_early` → `services::init_services` → `background::spawn_background` → `services::init_ui`）严格保序；invoke_handler 196 行命令清单若留在 run() 无法达到 ≤150 行，故额外新增 `startup/commands.rs`（`generate_handler!` 列表逐字搬移，`use crate::*` 保原路径）；`verify_pure_move.py` 11 段 9 段逐字、2 段获准（tray `include_bytes!` 相对路径、fmt 去列表尾逗号）；同步架构文档/SOP、4 个 include_str 守卫改读新文件、2 个对拍脚本（audit_tauri_bridge 与 audit_config_write_migration）及 8 条验收卡 grep；全量 test-all 通过 |
| 10 | 已完成 | `566be3fd` | ≈0（结构）→ +114（8 文件 +791/−677；`App.tsx` 1215→569，`App()` 约 385 行；新增 7 文件 11/19/24/51/148/42/465 行） | 拆为 5 个壳层 hook（`useAppNotifications` / `useAppTheme` / `useAppStartup` / `useTaskActions` / `useAppShortcuts`）+ `types.ts`（EditorState/TasksUpdatedPayload）+ `taskRules.ts`（applyTodayRule）；模块级 `mutating` 串行队列仍留 `App.tsx` 模块作用域按参数传入；`useAppTheme` 以回调 + ref 承接字号同步里的归档规则重套；effect 依赖数组原样搬（仅 interval 的既有 eslint-disable 注释保留）；拆细后 oxlint 报出原 1215 行 `App.tsx` 未报过的 10 条既有模式（53→63 warning，App 壳相关 10 条），按方案留批 11 分诊；全量 vitest 135 文件 1366 用例通过 |
| 11 | 已完成 | `5658fd86`（11A）、`b0eea585`（11B） | ≈0（结构）；11A 8 文件 +1468/−1143，11B 21 文件 +196/−168 | 11A：设置页两个巨型 hook 拆内部子域——`useSettingsVendors` 900→396、`useSettingsActions` 596→126，新增 `useMetaLibrarySync`(258) / `useVendorEditing`(430) / `useSettingsConfig`(206) / `useSettingsParamViews`(84) / `useSettingsToggles`(306)，对外返回键拆前拆后严格一致（vendors 53/53、actions 54/54），SettingsPage 零改动；11B：oxlint **63→25 warning**（error 0）——Tier1 修 3 条 no-array-index-key、1 条 default-prop、1 条 purity、3 条 refs；Tier2 补稳定依赖/回调稳定化、`rowsToMsgs` 提到模块作用域、App `openEditor`/`addTask` 稳定化、`useAppShortcuts` 改 useCallback 依赖、`ServicesPanel.refresh`/`MemoryPanel.showIoMsg` useCallback；批 10 新增 10 条告警全部消除；剩余 25 条（20 set-state-in-effect + 4 no-await-in-loop + 1 拆出 exhaustive-deps）列 §九，未新增 disable 注释 |
| 12 | 已完成 | `30638f4c`（测试）、`d8aff4cd`（重构） | −50~70 → **−18**（2 文件 +168/−186；`bot_archive.rs` 1076→1058、`bot_archive/tests.rs` 452→670） | 先按安全门槛补齐 7 项验收（新增 7 个测例 + 收紧 5 处断言，覆盖 zip/tar 双侧与精确文案，archive 测试 21→28）；再抽共享：`entry_cap_exceeded` / `ensure_entry_dir` / `process_entry`（写盘闭包由格式层提供）+ `write_tar_entries`；跳过/中止文案与检查顺序逐字保留；净减低于估算因 helper 文档注释约占 30 行（实际消除两处逐字重复段约 110 行）；同步 `docs/rust-bot-architecture.md` 行数；clippy / 4 个 docs audit / test-fast 通过 |
| 13 | 已完成 | `f40d8134` | −30~40 → 生产 **−14**（含测试 −10；6 文件含架构文档 +87/−95；`procs.rs` 1293→1334、`manager.rs` 1458→1431、`services/start.rs` 546→517、`services.rs` 497→498、`send_probe.rs` 38→42） | 共享构造落 `bot/procs.rs::build_whitelisted_command`（白名单校验 + 逐臂字面量 + `apply_child_env_allowlist`）；manager 经 `tokio::process::Command::from` 包装后补 MCP 专属 args/cfg.env/stdio/cwd/进程组/窗口标志；`send_probe` 假 parity 测试改为调用生产构造遍历白名单正反断言（程序名等值 + 拒绝文案精确）；同步架构文档行数与描述 |
| 14 | 已完成 | `89b062a5`、`bc517446`、`daffc909`、`bacacd92`、`20c1aa69`、`9ce8e564`、`5acc8b2e`、`d6d76cac`、`cc0a5a0f`、`a5108a3c`（修正：`c9013b6a`、`904180cd`、`950f3706`） | ≈0（结构）→ 文件 364→385、总行数约 16.6 万（165,830）；AppsPage.test.tsx 1490→657（+582/312）；bot_scheduler.rs 1467→54（+283/791/386）；manager.rs 1431→868（+451/134）；mount.rs 1407→479（+375 catalog、569 tests）；config/commands.rs 1434→722（+187 sanitize、6 个测试文件）；schedule_jobs.rs 1393→534（+315/80/474）；GraphCanvas.tsx 1134→144（+661/161/193/133/64）；MemoryPanel.tsx 794→365（+145/107/71/171/63）；WorkspacePage.tsx 653→346（+376） | 先测试外移/纯搬移（`verify_pure_move.py` / `verify_pure_move_tsx.py` 核对）再按职责拆生产；Rust 子模块同步架构文档树 / §6.4 / 行数（385 文件、约 16.6 万行）；前端导出面与交互契约不变；`main.css` 1395 行观察项按方案未动；守卫/锚点修正与偏离见 §九.6 |
| 15 | 已完成 | `3012288a` | 84 跟踪文件归档（`plans/` 20 + `gui-test-screenshots/` 64）；84 renames + 3 文件小改（+7/−4） | `plans/` → `docs/archive/plans/`（仓内零外部引用）；`gui-test-screenshots/` → `docs/archive/gui-test-screenshots/`（仅历史 DEVLOG/归档验收文档/OCR 扫描产物引用，无现行验收卡/代码引用）；harness `graph-demo-entry.tsx` 三条 `../src` 导入改 `../../../src`；`package.json` knip ignore 同步；`docs/archive/README.md` 登记两目录与旧路径说明；历史文档正文未改；`docs/` 仅评估未动（见 §九.5） |

---

## 八、不做清单（明确保留 / 防误伤）

1. **不合并五套确认弹窗**——各面板有文档化理由，10-14 冗余审计已查过；
2. **不合并 `bot_anthropic` 与 `bot_model_loop`**——协议适配层 vs 模型循环，
   双响应形态是刻意设计；
3. **不重写 `bot/registry/schemas.rs` / `handlers.rs`**——表格式 schema 与
   一行转发注册是「显式清单 + 门禁钉数」的设计，不做宏化简；
4. **不动 `bot_onions::NOT_YET_WIRED_LAYERS` 与 11 处 `#[allow(dead_code)]`**——
   有文档与单测钉住的刻意保留；
5. **不合并 `truncate_for_log`（日志安全转义）与 `truncate_chars`**——前者带
   控制字符转义，语义不同，只统一字符截断家族；
6. **不合并 `subscribeStore` 两处 3 行小函数**——抽象收益小于理解成本；
7. **不引入 CI / 不做 Windows 自动化**——基线明确单人项目 + 发版前实机手工卡；
8. **不为单个调用方提前抽象**（沿用「≥2 个现存调用方才收敛」基线）。

---

## 九、风险登记与偏离追踪

| # | 风险 / 偏离 | 影响面 | 处置 |
|---|---|---|---|
| R-1 | `err_chain` 统一后，`bot_web` / `meta/sync` 失败链分隔符由 `（原因: x）` / `：x` 变为 ` ← x`，且最多 400 字符 | 诊断文案（非契约） | **已落地（d6b0bc63）**：统一 `error::err_chain`（` ← ` 连接、深度 ≤8、按字符 400 上限，兼修 `sse.rs` 字节截断 panic 风险），DEVLOG 已记；相关测试全绿（meta err_chain_walks_source / llm_integration stream_failure / sse） |
| R-2 | `truncate_chars` 统一为「总长 ≤ max」后，`apps/invoke` / `bot/tools/trace` 恰好超限 1 字符的边界输出改变 | 极窄边界 | **已落地（d6b0bc63）**：三处（含 `bot_skills/remote`）改用 `log_sanitize::truncate_chars(max.saturating_sub(1), true)`；恰好等于 max 时末位换省略号（三处同口径）；`apps/invoke` 补 `truncation_respects_total_char_budget` 断言；无旧断言冲突 |
| R-3 | `bot_archive` 重构可能弱化路径/炸弹闸 | 安全 | **已落地（30638f4c + d8aff4cd）**：先补齐 7 项锚点测试（zip/tar 双侧、精确文案、声明大小与实际读取超限、放大比），再抽共享 helper，逐字保留跳过/中止文案与检查顺序；archive 28 测例、clippy、test-all 全绿 |
| R-4 | `lib.rs` 启动块搬移可能打乱顺序约束 | 启动/数据迁移 | 行序原样搬、注释一起搬；`verify_pure_move.py` 核对；跑全量 + 冒烟 |
| R-5 | 拆文件改行数触发 `audit_module_map` / `audit_sop_baseline` | 门禁 | 每批同提交更新文档三处，已列固定命令 |
| R-6 | 移动符号导致 `audit-card-greps.py` 待查 | 验收卡 | 每批跑该脚本，漂移当场重锚（既有纪律） |
| R-7 | `App.tsx` / 设置页 hook 拆分改 effect 顺序或依赖数组 | 前端行为 | 逐块搬移 + 每步 vitest；不在批 10 同时改 lint deps |
| R-8 | oxlint warning 清零压力下加 disable 注释 | 代码质量 | 明确禁止；分诊后剩余项记录在本节，不设清零 KPI |
| R-9 | 安全敏感批（12/13）收益有限 | 进度 | **已落地（均选择补齐测试后合并）**：批 12 `30638f4c` + `d8aff4cd`；批 13 `f40d8134`；偏离见 §九.3 / §九.4 |

---


### 九.1 批 11B 收口后的剩余 oxlint warning（25 条；基线 53 → 拆后 63 → 25）

> 分诊口径：不为了清零新增 disable 注释；稳定 setter/ref/回调可直接补依赖者已补；外部数据加载与草稿同步类 set-state-in-effect 保留原语义；串行 await 属必要序列。下列条目均为既有模式，留待后续专项（若做，须逐条配行为测试）。

**react(set-state-in-effect) · 20 条**

| 位置 | 场景 | 保留理由 |
|---|---|---|
| `src/App.tsx:196`、`:205` | 离开 archive / apps 视图清定位态 | 视图切换的派生清理，改为渲染期派生会改更新时机 |
| `src/App.tsx:306` | 编辑中的任务被硬删后收起浮层 | 依赖 tasks 变化的外部状态收敛，属既有行为 |
| `src/components/ChatPanel/ContextRail.tsx:343`、`:367` | 文件 diff 加载/换文件清详情态 | 外部数据同步 + 派生重置，带 alive 守卫 |
| `src/components/ChatPanel/useChatSubagents.ts:56`、`:62` | 会话切换刷新子 agent 列表 / 清空活动流 | 挂载与 sessionId 变化同步外部列表 |
| `src/components/GraphPage/GraphPage.tsx:196` | 标签近义词接口结果写入 tagGroups | 异步结果同步；空词表时清空 Map |
| `src/components/HomePage/BingCard.tsx:28` | 每日一图 load() 挂载加载 | 既有数据加载模式（setState 在 promise 后） |
| `src/components/HomePage/HomePage.tsx:170` | KPI 快照滚动写 prev | 本地快照与计算值同步，首帧惰性初始化已避免闪烁 |
| `src/components/SettingsPage/MemoryPanel.tsx:238` | pending 队列 reloadPending 加载 | 既有数据加载模式 |
| `src/components/SettingsPage/OnionsPanel.tsx:84` | refresh() 挂载加载 | 既有数据加载模式 |
| `src/components/SettingsPage/OperationHistoryTab.tsx:24` | reload() 挂载加载 | 既有数据加载模式 |
| `src/components/SettingsPage/UsageStatsCard.tsx:785` | loadModelDays() 按 range 重拉 | 异步结果落 state，项目既有模式 |
| `src/components/SettingsPage/WordTemplatePanel.tsx:54` | refresh() 挂载加载 | 既有数据加载模式 |
| `src/components/TagConsolidateModal.tsx:79` | 簇列表首次进入初始化默认选择态 | 按簇下标惰性补齐选择，避免渲染期修改 Map |
| `src/components/TaskTimeline/TaskDetailPanel.tsx:100`、`:109`、`:117`、`:126` | 任务切换/外部更新同步 title / note / tags 草稿与 saveOnClose | 草稿与外部行同步的既有模式（含 ref 镜像） |

**eslint(no-await-in-loop) · 4 条**

| 位置 | 场景 | 保留理由 |
|---|---|---|
| `src/components/TagConsolidateModal.tsx:130` | 逐个簇串行调 `tagsConsolidateMerge` | 共享标签集合，并发会相互覆盖；下标顺序即用户勾选顺序 |
| `src/components/TodoCard.test.tsx:230`、`:255`、`:260` | 两个封存态循环里逐个 render / unmount / user.click | DOM 全局唯一，必须逐次挂载-断言-卸载串行 |

**react-hooks(exhaustive-deps) · 1 条**

| 位置 | 场景 | 保留理由 |
|---|---|---|
| `src/components/SettingsPage/useSettingsActions.ts:65` | 挂载期一次性初始化调用三个子 hook 的 refresh/load | 拆分后子 hook 函数每次 render 重建，纳入 deps 会让 effect 每次渲染重跑（行为变更）；已在 effect 上方注释说明有意空依赖 |

### 九.3 批 12 偏离登记

- 净变化：估算 −50~70，实际 **−18**（`bot_archive.rs` 1076→1058）。原因：`process_entry` + `entry_cap_exceeded` + `ensure_entry_dir` + `write_tar_entries` 的签名与安全注释约 30 行；被消除的重复段约 110 行（`unpack_zip`/`unpack_tar` 逐字尾段约 90 行 + `pack_tar` 双分支约 18 行）。
- 测试文件先行独立提交：`bot_archive/tests.rs` 452→670（+233/−15），新增/收紧覆盖 7 项安全验收；放大比用例构造 65MB 展开量（zip + tar.gz 双侧），单测耗时约 1.7s（可接受）。
- 行为等价说明：`process_entry` 的早退顺序与原文 `continue` 一一对应（路径安全 → 声明大小 → 越界 → 存在不覆盖 → 写入/InvalidData 跳过 → 总量 → 放大比）；`pack_tar` 尾部的总量检查保留原样。

### 九.4 批 13 偏离登记

- 净变化：估算 −30~40，实际生产代码 **−14**（含测试 **−10**；6 文件含架构文档 +87/−95 净 −8）。原因：`build_whitelisted_command` 的签名与安全/环境注释占 41 行（`procs.rs` 1293→1334），`services.rs` 的测试专用 import 从生产段移到 `#[cfg(test)]` 段多一行属性；被消除的两处重复段约 60 行。
- 共享落点选 `bot/procs.rs`（与 `apply_child_env_allowlist` / `whitelisted_child_env` 同处，两个调用方原本都已依赖 procs）；procs 新增对 `mcp::config::STDIO_LAUNCH_ALLOWLIST` 的引用，已同步 procs 模块头注释与架构文档描述。
- 环境白名单并入共享构造（`apply_child_env_allowlist`），manager 经 `tokio::process::Command::from(std_cmd)` 包装后继续追加 `cfg.env`，配置覆盖顺序不变；`process_group` / `creation_flags` 仍留在各调用方。
- 原 `send_probe::stdio_allowlist_and_spawn_match_stay_in_sync` 在测试内重抄 match 属假 parity；已改为调用生产 `procs::build_whitelisted_command`，遍历 `STDIO_LAUNCH_ALLOWLIST` 断言程序名等于命令本身，并以 6 个白名单外样本（含空串）断言拒绝与精确文案。
- 验收：`cargo nextest run -E 'test(mcp) or test(services)'` 203 passed；clippy / 4 个 docs audit / card-greps（待查 0）/ test-fast 通过；全量 `test-all.sh` 通过（cargo nextest 2865 passed / 12 skipped；vitest 135 文件 1366 passed；pytest 65 passed；总耗时 59s）。

### 九.5 批 15 仓库资产整理记录

- 已完成：`plans/`（19 条动效计划 + README，20 文件）→ `docs/archive/plans/`；`gui-test-screenshots/`（62 PNG + 2 harness 文件，64 文件）→ `docs/archive/gui-test-screenshots/`。全部 `git mv` 保留 git 历史（84 个 100% rename，无删除）；根目录不再有这两个目录。
- 引用处理：`plans/` 仓内无外部引用；`gui-test-screenshots/` 仅历史 `DEVLOG.md` 与 `docs/archive/process-2026-10/*`（手工验收 / OCR 扫描产物）引用，无现行 `docs/acceptance/` 卡或代码/脚本引用。历史文档正文不改，旧根目录路径映射写入 `docs/archive/README.md`；harness 导入由 `../src/` 改为 `../../../src/` 保持可用；knip ignore 改为 `docs/archive/gui-test-screenshots/**`。
- `docs/` 评估（未动正文）：移动后 `docs/` 共 **81MB / 408 跟踪文件（240 个 md）**；其中 `docs/archive/process-2026-10/` 53MB（OCR-CODE-REVIEW-*.html 合计 43MB、OCR-SCAN-FULL-*.json 3.8MB、ocr-scan-report md 1.4MB）、`docs/logo/` 12MB（PNG 资产为主）、`docs/archive/gui-test-screenshots/` 10MB、`docs/archive/plans/` 252KB、其余顶层文档约 4MB。若后续需进一步减重，优先将 OCR 原始扫描件（HTML/JSON）移出 git 跟踪或外部归档，logo 可压缩或转 WebP；本次仅评估不动。
- 验证：`npx tsc --noEmit`、`npx knip --no-progress`、docs audits（module_map 23 / sop+file_size+namespace+bridge+config 22 / doc_claims+acceptance_matrix 10）、`audit-card-greps`（待查 0）通过；`test-fast` 因无源码改动跳过；全量 `test-all.sh` exit 0（59s：cargo nextest 2865 passed / 12 skipped；vitest 135 文件 1366 passed；pytest 65 passed）。

### 九.6 批 14 拆分与偏离登记

- **纯搬移/测试外移先行**：`AppsPage.test.tsx` 1490→657（新 `AppsPage.session.test.tsx` 582、`appsPageTestMocks.tsx` 312；前端核对器 10 段逐字 + 1 段获准）；`mount/tests.rs` 566 与 `schedule_jobs/tests.rs` 474 外移；`config/commands.rs` 先外移 6 个测试文件（1434→897）；随后生产拆分均用 `verify_pure_move.py` 验证（mount 7 段、schedule_jobs 5 段、config 6 段、bot_scheduler 17 段、manager 17 段逐字/获准；`--strip-prefix 'pub(super) '` 声明新增可见性）。
- **Rust 生产拆分落点**：
  - `bot_scheduler.rs` 1467→54（facade）+ `schedule_time.rs` 283 / `job_run.rs` 791 / `commands.rs` 386；`sched_tests.rs` 源码锁 `include_str!("../bot_scheduler.rs")`→`include_str!("job_run.rs")` 保持原检查对象（`run_task_in_chat` 调用点）。
  - `mcp/manager.rs` 1431→868 + `manager/lifecycle.rs` 451 / `manager/config.rs` 134；`spawn_service` 留根文件，`e2e_stdio.rs` 与 `http_gate.rs` 的 `include_str!("../manager.rs")` 守卫不改；原 `super::tool_cache` 由父模块 `use super::tool_cache;` 别名保留。
  - `mcp/mount.rs` 1407→479 + `mount/catalog.rs` 375 + `mount/tests.rs` 569；顶层 `#[cfg(test)] pub(crate) use catalog::build_tools_json_body;` 移到文件末尾，修复 `include_str!("../mount.rs")` 按首个 `#[cfg(test)]` 截生产段导致 `execute_mcp_tool_wires_over_budget_audit` 误红（`c9013b6a`），`mount.rs` 行数 478→479 同步。
  - `config/commands.rs` 1434→722 + `commands/sanitize.rs` 187；`include_str!("commands.rs")` 两处改 `../commands.rs`；原 `super::types` 路径经父模块 `use super::types;` 别名保留；`VendorKeyParam` 经 `pub use` 保持路径。
  - `db/schedule_jobs.rs` 1393→534 + `schedule_jobs/queries.rs` 315 / `validate.rs` 80 + `tests.rs` 474；父模块 `use crate::db::{holding_db_write, tasks};` 保留子模块原 `super::` 路径。
  - 等价微调：`bot_scheduler/commands.rs` 三处 `CommandError::from(format!(...))` 显式改 `CommandError::Internal(format!(...))`（`impl From<String>` 等价，过 pre-commit 降级闸）；`mount` 等子模块新增 `pub(super)` 可见性（核对器 `--strip-prefix` 声明）；架构文档树中歧义条目 `validate.rs` 改全路径 `api_handlers/validate.rs`。
  - 与拆分相关的测试守卫修正：`audit/freeform_freeze.rs` 白名单补 `bot_scheduler/commands.rs`、`bot_scheduler/job_run.rs`；`task_chat_exec.rs` 定时源码锁改为合并扫描 `bot_scheduler.rs` 与 `bot_scheduler/{app_job,commands,job_run,schedule_time}.rs`（`904180cd`）。
- **前端拆分**：
  - `GraphCanvas.tsx` 1134→144（组件壳）+ `graph-canvas-engine.ts` 661 / `helpers.ts` 161 / `appearance.ts` 193 / `plaques.ts` 133 / `keyboard.ts` 64；原导出面（`CAMERA_DIST_RATIO`、材料常量、`markAppearanceDirty`、`canReuseLayout`、`isClickGesture`、`CLICK_SLOP_PX`、`GraphCanvasProps`）全部由壳文件重导出；场景/力场/渲染/交互/清理顺序逐段保留。
  - `MemoryPanel.tsx` 794→365 + `memoryPanelShared.ts` 63 / `MemoryTuningCard.tsx` 145 / `MemoryPendingSection.tsx` 107 / `MemoryIoHeader.tsx` 71 / `MemoryItemRow.tsx` 171；类型从 `MemoryPanel.tsx` 继续 re-export，`mem_delete` 等 invoke 调用仍留在 `MemoryPanel.tsx`（`audit_tauri_bridge` 对拍通过）。
  - `WorkspacePage.tsx` 653→346 + `WorkspaceItemCard.tsx` 376（useSortable 外壳与卡片标题/链接表单合一）；写并发守卫、数据读写与 DnD 排序仍留在父组件。
  - `src/ui/main.css` 1395 行观察项未动（方案标注非必要不做）。
- 验收卡 13 条 grep 锚点按新落点重锚（`950f3706`），`audit-card-greps` 待查 0。
- 验证：最终 `bash scripts/test-all.sh` exit 0（59s：cargo nextest 2865 passed / 12 skipped；vitest 136 文件 1366 passed；pytest 65 passed；card-greps 待查 0；队列与矩阵一致）；架构文档 385 文件 / 约 16.6 万行。

### 九.2 批 11 偏离登记

- **收尾补记（`bfad6c17`）**：批 10 拆出的 `src/components/App/` hooks 使 ACC-K-10 / ACC-C-10 / ACC-P-32 三条验收卡的 grep 仍锚在 `src/App.tsx`，收尾全量 `test-all` 时由 `audit-card-greps.py` 报 3 条待查；已把卡面锚点重锚到 `useTaskActions.ts` / `useAppStartup.ts`（`audit-card-greps` 待查归零）。
- **11A**：`useSettingsActions` 主 hook 的挂载期 `useEffect(..., [])` 移到三个子 hook 调用之后以保空依赖语义，同时新增 1 条 exhaustive-deps 告警（见 §九.1 末行）；`useVendorEditing.ts` 430 行高于方案估算 200–250（仍 ≤450）。
- **11B**：
  - `GraphPage` 的 `stalledCount` 时间基准改 `useState(() => Date.now())` 挂载取一次（原 `useMemo` 在 `graph.nodes` 变化时重取）；阈值是日级（`STALL_DAYS`），挂载后跨日不刷新属可接受极窄偏离；换用 effect 内 setState 会新增同类告警。
  - `BotApiSection` 原误置于子 `<input>` 上方的既有 `oxlint-disable-next-line react/no-array-index-key` 移到外层 `<div key={i}>` 上方使其生效（豁免总数未增；该条告警由此消除而非改 key）。
  - `useDeliverables` / `useAppTheme` 的渲染期 `ref.current = x` 改为 effect 内同步；`useChatSend` 拖拽监听改 `useCallback` + 稳定依赖（`addFiles`/`rootRef`/`setDragHover` 均稳定，effect 仍只订阅一次）；`useChatHistory.rowsToMsgs` 提到模块作用域后保持稳定引用。
  - `App.openEditor` 改 `useCallback([setEditor])`，`useTaskActions` 入参由 `openEditorRef` 改为 `openEditor` 函数；`mutate`/`mutateFire`/`addTask` 稳定化，`useAppShortcuts` 去掉 ref 间接改 `useCallback([addTask])` 依赖。行为等价，全量 vitest 135 文件 1366 用例通过。

## 十、开工前需确认

1. **P1 + P2 + P3（批 1–15）**：已全部落地；
2. **批 12 / 13（安全敏感）**：已落地（批 12 补齐 7 项验收后合并；批 13 合并并补真实 parity 测试）；
3. **批 14（贴线大文件预拆 + 前端拆分）**：已落地（10 个主题提交 + 3 个守卫/锚点修正，见 §九.6）；
4. **批 15（仓库资产整理）**：已落地（`plans/` 与 `gui-test-screenshots/` 归档至 `docs/archive/`；`docs/` 仅评估见 §九.5）。
