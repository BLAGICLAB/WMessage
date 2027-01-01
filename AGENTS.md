# AGENTS.md — AI 代理工作约定

给在本仓库工作的编码代理。基线全文见 `SPEC.md`「开发基线」，本文件只放
每次干活都要的第一屏；改了门禁或约定时同步这里（本文件过长即失职）。

## 地图

- `docs/testing.md` — 门禁清单、失败修法、豁免方式
- `docs/rust-bot-architecture.md` — 模块树，现行架构以此为准
- `SPEC.md` — 现行产品规格（功能规格全景）+ 开发基线（准绳）；功能变更随提交更新它
- `DEVLOG.md` — 只写「为什么换方向」；git log 是事实记录
- **挂账台账（唯一）**：`docs/OUTSTANDING-LEDGER-2026-11-21.md`——闭环项挪 §三（须带证据）、新挂账记 §二；各报告以本表为准
- 审计：`docs/agent-audit-2026-{10-19,10-21,11-16,11-17,11-21}.md`、`docs/FULL-AUDIT-2026-12-18.md`、`docs/module-audit-2026-10-22.md`、`docs/archive/graph-audit-2026-10-19.md`；SOP：`docs/agent-audit-sop-zcode.md`（基线表由 `tests-audit/audit_sop_baseline.py` 对拍）
- 验收：`docs/ACCEPTANCE-PLAN-2026-10-30.md` + `docs/acceptance/matrix.csv` / `cards-*.md` / `event-names.md`（改 SPEC 功能条目须同步矩阵与卡）
- 实机测试：`docs/realmachine-*.md`（方案/报告按日期；已纳入 `audit_doc_claims.py` 对拍；探针 `scripts/regression-probe.sh` / `.ps1`）；溢出专项 `docs/realmachine-overflow-test.md`
- 设计/改造档案（现行）：`docs/AGENT-BUDGET-SIMPLIFICATION-DESIGN-2026-10-28.md`（无墙钟/无档位，200 轮 400 工具主子共用）、`docs/BACKEND-TRUTH-PERSISTENCE-DESIGN-2026-11-06.md`、`docs/AGENT-GAP-CLOSURE-DESIGN-2026-11-07.md`、`docs/SINGLE-BOX-HARDENING-PLAN-2026-12-10.md`、`docs/WINDOWS-INSTALLER-DESIGN-2026-11-05.md`（便携模式退役）、`docs/APPS-PACKAGE-SHARE-DESIGN-2026-12-09.md`、`docs/APPS-WORKSPACE-REDESIGN-2026-12-15.md`、`docs/STREAM-BREAK-RECOVERY-AND-WINDOWS-RUNTIME-FIX-2026-11-14.md`、`docs/BOT-EVENT-ENVELOPE-DESIGN-2026-10-27.md`、`docs/ASK-USER-CHAT-MULTICHOICE-RESEARCH-2026-10-30.md`、`docs/ASK-CARD-UI-REDESIGN-RESEARCH-2026-11-08.md`、`docs/RUN-PYTHON-NETWORK-POLICY-2026-10-30.md`、`docs/HTTP-REQUEST-TOOL-DESIGN-2026-10-30.md`、`docs/RUN-PYTHON-SECURITY-REFIT-PLAN-2026-10-31.md`、`docs/SUBAGENT-EFFICIENCY-TRANSPARENCY-DESIGN-2026-10-24.md`、`docs/MCP-ON-DEMAND-LIFECYCLE-DESIGN-2026-10-24.md`、`docs/SKILL-ENABLE-TOGGLE-DESIGN-2026-10-24.md`、`docs/CONTEXT-TOOLCALL-OPTIMIZATION-DESIGN-2026-10-25.md`、`docs/WORK-ITEM-REDESIGN-PLAN-2026-11-04.md`（未实施）、`docs/AGENT-REMEDIATION-PLAN-2026-10-24.md`、`docs/FILE-SPLIT-*.md`（已执行）、`docs/TOOL-EXECUTION-FACT-SHEET-2026-10-30.md`（工具/闸序/缺口，改动须同步）
- 语音操控：`docs/VOICE-CONTROL-RESEARCH-2026-12-23.md`（对标 OpenAI Skydive 的调研）、`docs/VOICE-CONTROL-DESIGN-2026-12-23.md`（方案，按 §12 推荐值实施中）、`docs/VOICE-CONTROL-DEVPLAN-2026-12-24.md`（分批开发计划，执行中——批次与门禁以此为准）、`docs/VOICE-CONTROL-A-PLUS-PHASE1-2026-12-26.md`（路线 A+ 第一阶段实施方案，执行中（批 1~2 已实施）：实时聆听内核 + 预取 + 免提/打断 + D-9/停止词/诊断，含验收标准与已确认口径）、`docs/VOICE-CONTROL-ROUNDTRIP-OPT-2026-12-31.md`（模型往返优化方案；批 1~2 与批 3 候选 1 已实施，L1 通过、实机待验，候选 2 待做，候选 3 待实机 L2、候选 4 暂不动）、`docs/VOICE-CONTROL-ASK-VOICE-OPTIONS-2026-12-31.md`（提问卡 a/b/c 字母分类与语音作答方案；批 1~4 已实施，L1 通过、实机待验，见 `SPEC.md` 6-156）、`docs/VOICE-AUDIT-2026-12-25.md`（2026-12-25 初轮 1 P0/6 P1/7 P2/4 P3 + 修复轮 f0f94543；同日第二轮复核 5.7/10 修复已实施并完成真实数据目录实机一轮）、`docs/realmachine-voice-2026-12-25.md`（真实数据目录实机测试报告；挂账见台账 §二 E 余项/C-15 与 §三）
- 已撤销/存档：`docs/MSG-IDENTITY-PERSISTENCE-DESIGN-2026-11-06.md`（被 BACKEND-TRUTH 取代）、`docs/SUBAGENT-HANDOFF-BUDGET-REDESIGN-2026-10-23.md`（墙钟已撤）、`docs/AGENT-SANDBOX-NETWORK-RESEARCH-2026-10-30.md`（调研存档）

## 命令

- 快检：`bash scripts/test-fast.sh`（pre-commit 自动跑，按改动智能跳过）
- 全量：`bash scripts/test-all.sh`（pre-push 自动跑：cargo nextest + vitest）
- Rust 单测：`cd src-tauri && cargo test --lib`；lint：`cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings`（**已在快门禁内**；clippy 是唯一能发现「测试压根没被收集运行」的信号，没装 = 门禁失败，不静默 skip）
- 前端：`npm test`；lint：`npx oxlint src`；类型：`npx tsc --noEmit`
- 文件行数：`python3 -m pytest tests-audit/audit_file_size.py -q`（已在全量门禁内；**前后端统一口径**——扫描 `src-tauri/` 的 `.rs` 与仓库根 `src/` 的 `.ts/.tsx`，上限同为 1500）
- 验收对拍：`python3 -m pytest tests-audit/audit_acceptance_matrix.py -q`（已在全量门禁内；查 SPEC 功能条目 ↔ 追踪矩阵 ↔ 验收卡三方是否还对得住——**改 SPEC 功能条目时必须同步矩阵与卡**）
- 审计 SOP 基线对拍：`python3 -m pytest tests-audit/audit_sop_baseline.py -q`（已在全量门禁内；查 `docs/agent-audit-sop-zcode.md` 的常量表 ↔ `bot/constants.rs` 双向一致 + 结构计数 + 事件名 + §3.1 模块地图行数列 ↔ 实际文件行数——**改风控常量必须同步 SOP 的表**、**改文件行数必须同步 §3.1 的行数列**，否则审计者对着过期规格审，产出全是假发现）
- 拆大文件后核「纯搬移」：Rust 用 `python3 scripts/verify_pure_move.py <原文件> --manifest <清单> --base-dir <目录>`（清单每行 `<相对路径>:<起>-<止>`，行号指原文件；`--strip-prefix 'pub(super) '` 声明可见性改写，`--allow-chunk` 声明已知获准改动）；前端用 `python3 scripts/verify_pure_move_tsx.py <原文件> --manifest <清单> --base-dir <目录>`（逐行 lstrip 后必须完全相同；前端无格式化器，比 Rust 版更硬）

## 硬性禁令（门禁会拦，人也退）

- 注释不带工单号/日期决策/拍板记录（`W8-ATTACH`、`OCR C5`、`B0-1`、`AUDIT-*`、「拍板」）——这些只进 DEVLOG；不画横幅分隔线。注释只写代码说不出的约束。
- 不吞错误：禁空 catch、禁 `unwrap()`/`expect()` 绕错、禁 `as any` 逃逸类型——要么处理要么上抛。
- 不留死代码：本次改动孤儿化的函数/导入/依赖随同一提交删除；未要求的无关遗留不顺手重构。
- 不加投机抽象：trait/中间件/config 开关等，第二个调用方出现前不抽象（YAGNI）。
- 新文件 ≤1500 行：超了先拆子模块；存量超限文件的白名单（`tests-audit/audit_file_size.py` 的 `WHITELIST`）已清空——现在任何文件超 1500 行都当场 fail（真出现存量超限文件时再登记，只许变小不许变大）。
- 密钥只走系统 keyring / 环境变量，不进源码、不进仓库。

## 工作方式

- 动手前工作区是干净 commit（checkpoint）；小步提交，一个逻辑变更一个 commit。
- 行为变更换测试；修 bug 先写复现测试再修。
- 新增依赖先给一行理由：stdlib / 现有依赖为何不行。
- 提交前人眼看一遍 diff——门禁只懂规则，不懂意图。
- **不主动出 Windows 包**：修完先让用户在现有环境过一遍，有问题他们直接反馈；出包只在明确要求时做。出包不只是几分钟的事，换 exe 还牵连 SHA256 与路径两处记账（写进手册后很快又会过期）。
