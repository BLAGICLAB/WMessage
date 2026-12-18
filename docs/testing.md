# 测试与门禁手册

> 面向日常维护者（含 AI 代理）。回答三个问题：提交时什么在挡我、失败了怎么修、什么时候跑全量。
> 门禁实现都在 `scripts/test-fast.sh` / `scripts/test-all.sh`；
> 基线口径（单人口径）见 `SPEC.md`「开发基线」。

## 日常提交流程

```bash
scripts/install-hooks.sh   # 首次 clone 后跑一次（幂等）：git 指向版本化 .githooks/
```

之后每次 `git commit` 自动跑 pre-commit → `scripts/test-fast.sh`：

- 按 staged/unstaged 改动文件**智能跳过**：只改了 docs/ 就跳过编译与单测（"nothing to test"），
  但 `[0/N]` 工单号防线与 `[0.5/N]` CommandError 降级防线**无条件先跑**；
  碰 `src-tauri/` 才跑 Rust 链路，碰 `src/` 才跑 TS 链路。
- 预期耗时：无相关改动 0s；单链路几秒；全链路（含 vitest）< 30s。
- 手动跑一份同样的检查：`bash scripts/test-fast.sh`（不用 stage，看 unstaged+staged）。
- 万不得已跳过门禁：`git commit --no-verify`（别养成习惯——门禁抓到的都是真问题，
  若确定误伤见下文「豁免方式」）。

## 步骤清单（test-fast.sh）

| 步骤 | 防什么 | 失败了怎么修 |
|---|---|---|
| `[0/N]` 工单号防线 | 注释里混入工单号/拍板记录（`批次N审计` / `P0-12` / `W8-ATTACH` / `OCR C5` / `B0-1` / `AUDIT-*` / `SUBA-2` /「拍板」），烂成考古化石 | 把工单号从新增注释里删掉，只留"为什么"；确需引用历史口径 → 行内加 `audit-ok` |
| `[0.5/N]` CommandError 降级防线 | 新增行用 blanket 降级（`CommandError::from(...)` / `.into()`）把字符串错误压成 `Internal`（recoverable=false），前端失去具体错误码 | 显式选变体（`Internal` / `DbError` / `LlmApiError` / `InvalidArgument` 等）；确属内部故障的行内加 `audit-ok` 并写明理由 |
| `[1/N]` cargo fmt --check | 格式漂移 | `cargo fmt --manifest-path src-tauri/Cargo.toml` |
| `[2/N]` cargo check | 编译错误 | 按报错修 |
| `[2.4/N]` cargo clippy（`--all-targets -- -D warnings`） | Rust lint 报错的**全部**，含最阴的那类：**缺 `#[test]` / `#[tokio::test]` 的测试从未被收集运行**——`cargo nextest` 跑起来是全绿的（那个函数压根不在测试集合里），只有 clippy 的 `dead_code` 知道它 | 按 clippy 提示改；确认是误报就 `#[allow(clippy::<lint>)]` 并写清理由。**clippy 没装 = 这道门禁直接失败**（`rustup component add clippy`），不静默 skip——静默 skip 等于门禁只剩一个名字 |
| `[2.5/N]` cargo machete | 未使用的 Rust 依赖（Cargo.toml 只进不出） | 删依赖；误报 → Cargo.toml `[package.metadata.cargo-machete] ignored = [...]`。未安装时该步 skip 并提示：`cargo install cargo-machete --locked` |
| `[3/N]` tsc --noEmit | 前端类型错误 | 按报错修 |
| `[3.5/N]` knip | 前端死文件/死 export/未使用 npm 依赖 | 删或改为内部使用；tauri 插件类包若只在 Rust 侧用（字符串 invoke），属低置信误报，按实际情况取舍 |
| `[3.6/N]` oxlint | 前端 lint error（rules-of-hooks 等；warning 放行） | 按报错修 |
| `[4/N]` vitest --changed | 前端单测回归（只跑改动相关） | 修测试或修代码 |

注意点：

- **machete 的正确用法是位置参数** `cargo machete src-tauri`（不支持 `--manifest-path`，
  这个坑是 fail 路径注入验证时抓到的）。
- 上面两个数是**源码扫描口径**（测试属性 / `it(`·`test(` 调用行），不是运行口径；精确
  例数以命令输出为准（`docs/realmachine-smoke-test-2026-11-28.md:63-64` 记的 v0.5.0
  冻结点是 nextest 2692 passed / lib 2476 + vitest 1280，两者口径不同别互相对拍）。
  每次提交都会漂，别当门禁基线。
- knip 在 devDependencies（`^6.35.1`），门禁走本地安装：`npx --no-install knip --no-progress`。
- 工单号防线对 `.rs/.ts/.tsx` **新增行**三源扫描——staged（无 staged 时看 unstaged）+ untracked 新文件全文；存量历史注释不会误炸。

## 全量验证（push 前 / 大改动后）

```bash
bash scripts/test-all.sh   # pre-push 自动跑：nextest 全量 + vitest + 一致性对拍
```

分项：

```bash
cd src-tauri && cargo test --lib          # Rust lib 单测（测试属性 2672 个：2555 #[test] + 117 #[tokio::test]）
npm test                                  # 前端 vitest（136 文件 / 1355 个 it(/test( 调用行）
cargo test --test llm_integration         # 集成：mock LLM 全链路
cargo test --test task_chat_exec          # 集成：任务卡执行聊天化
cargo test --test skill_e2e               # 集成：Skill DSL 端到端
cargo test --test memory_v2_degraded      # 集成：记忆体 v2 降级模式
cargo test --lib memory::embed -- --ignored   # bge 模型真实推理冒烟（需仓库根 bge-small-zh-v1.5/）
bash scripts/realmachine/smoke.sh        # 实机冒烟（macOS）：启动/静态面/退出清理自动化，
                                         #   界面与聊天往返人工段衔接；输出报告同构清单
```

## 提示词 / 引擎行为改动后的 eval 口径（手动，不进门禁）

eval 不进 CI/pre-push（既有拍板），「改了必跑」是纪律不是门禁。**触发面**——改了
下列任一项就该跑一轮，PASS/FAIL 数字与偏差记入 DEVLOG：

- `SYSTEM_PROMPT` 或 `src-tauri/src/prompts/` 下任何提示词文件/常量
- `bot_model_loop` 行为（重试 / 收尾 / 滑动窗 / 侧调判定等）
- 工具 schema 文案（`bot/registry/schemas.rs`）

```bash
bash scripts/run-eval.sh          # 全量 13 用例（真模型，花钱；WMESSAGE_EVAL_ONLY 可挑用例）
bash scripts/run-eval.sh --memory # 末尾追加记忆黄金集 recall@1/@5（本地 ONNX，不花模型钱）
```

跑法、判据形态与「幻觉守卫置惰」的量纲分离口径见 `src-tauri/src/bot/eval.rs` 头注释；
用例表 `all_cases()` 是条数唯一真相源（头注释不写死数字）。

## Windows 发版前最低验证

自动化测试平时只在 macOS 跑，Windows 行为靠实机 W 卡手测兜底。发 Windows 包之前，
在 Windows 实机上按此最低口径过一遍，结果回填当次发版记录：

1. **测试全量**：`cargo nextest`（或 `cargo test`）跑一遍——平台相关用例按既有
   `#[cfg]` / skip 语义跳过是预期，**不许出现红的**（Windows 上没判 ≠ 没事，
   见 procs 的 Unsupported 口径）。
2. **冒烟子集**：realmachine 方案的 Windows 专章逐卡跑——**最新一批是 W37–W40**
   （`docs/realmachine-smoke-test-2026-12-16.md`；前序批次 W30–W32 / W33–W36 及各轮
   Windows 专章见对应日期方案）；上一版修过 Windows 专属行为的，先跑复验手册
   点名的卡再跑其余。
3. 不设 CI：单人项目无自托管 Windows runner，不为验证口径上云；口径本身只约束
   「出包前」，不出包不触发。


## 一致性对拍（tests-audit/，已在 test-all.sh 门禁内）

源码文本断言式检查（不跑业务代码，读源码断言结构/协议），`scripts/test-all.sh` 第 3 步会跑，
pre-push 自动触发。门禁里点名了**12 个** pytest 用例，另跑 4 个独立守卫脚本
（`audit_no_eval.py` / `scripts/audit-card-greps.py` / `scripts/gen-acceptance-queue.py --check` /
`scripts/tool-hotspots.py`），两种形态分开跑：

```bash
python3 -m pytest tests-audit/audit_error_codes.py tests-audit/audit_module_map.py \
                  tests-audit/audit_tauri_bridge.py tests-audit/audit_doc_claims.py \
                  tests-audit/audit_bot_namespace.py tests-audit/audit_file_size.py \
                  tests-audit/audit_constants_single_source.py \
                  tests-audit/audit_acceptance_matrix.py \
                  tests-audit/audit_sop_baseline.py \
                  tests-audit/audit_config_write_migration.py \
                  tests-audit/audit_blanket_downgrade.py \
                  tests-audit/audit_csp_config.py -q   # pytest 用例：必须逐个点名
python3 tests-audit/audit_no_eval.py                     # 独立守卫脚本：看退出码
python3 scripts/audit-card-greps.py
python3 scripts/gen-acceptance-queue.py --check
python3 scripts/tool-hotspots.py
```

- 文件名不匹配 pytest 默认的 `test_*.py` glob，所以 `pytest tests-audit/`（整目录）收不到
  任何用例，退出码 5 `no tests ran`——逐个点名文件才会真的跑。
- 独立守卫脚本不能交给 pytest 跑：它一 tests 没收集到就是退出码 5，脚本体压根没执行，
  却会被同批其他用例的通过掩盖成绿。
- 新增对拍脚本时记得接进 `scripts/test-all.sh`（并在这里登记），别只落文件——漏接的脚本
  不在门禁里，等于形同虚设。`audit_config_write_migration.py`（MCP 机密明文 → keyring 迁移
  不变式）与 `audit_blanket_downgrade.py`（降级守卫）现已点名在门禁内。

对拍内容：

- `audit_tauri_bridge.py`：Tauri 桥双向一致性（命令注册 ↔ 前端 invoke、emit ↔ listen）
- `audit_error_codes.py`：错误码跨语言一致性（`error.rs::CommandErrorCode` ↔
  `errorHandler.ts::CommandErrorCode` 集合与声明顺序）
- `audit_module_map.py`：模块地图对拍（`docs/rust-bot-architecture.md` 模块树 ↔ 实际
  `src-tauri/src/**/*.rs`：树条目必须指向真实文件、不得重复、标了 `(NNN)` 的行数要与文件一致，
  每个源码文件必须有条目）
- `audit_doc_claims.py`：实机验收卡片的**审计事件名**对拍（`docs/realmachine-regression-test.md`
  与 `docs/realmachine-rerun-2026-10-22.md` 里引用的每个 `a.b` 形事件名都必须在源码里真的
  存在）。卡片与代码分家时，执行者在机器上 grep 不到那一行，只能靠猜是「应用坏了」还是
  「文档过期」——附录 D-3 就是这么被实机否证的。中文期望文案不在这道闸里：它们多是
  `format!` 拼出来的运行时文本，整句比对会得到一堆假失败。**验收方案的新卡集
  （`docs/acceptance/cards-*.md`）按 glob 纳入这道闸**，新增卡文件自动进对拍范围
- `audit_acceptance_matrix.py`：**验收方案 ↔ SPEC ↔ 卡片三方对拍**（`docs/ACCEPTANCE-PLAN-2026-10-30.md`）。
  查五件事：① 矩阵的功能 ID 与 SPEC「功能规格」节解析出的条目**逐条相等**（只比数量会漏掉错位）；
  ② 每条功能都有卡；③ 卡号全局唯一；④ 卡里标的 SPEC 编号与矩阵该行一致（防张冠李戴）；
  ⑤ 卡里引用的审计事件名真实存在（复用 `audit_doc_claims.py` 的扫描器，事件名规则单源）。
  改 SPEC 功能条目时，矩阵与卡要同步改——否则这道闸当场报
- `audit_no_eval.py`：前端禁动态求值静态守卫（CSP 配套）
- `audit_csp_config.py`：生产 CSP 指令分隔/收紧项守卫（`object-src 'none'` / `base-uri` /
  `frame-ancestors` 必须独立在场，禁 `unsafe-eval`，且 `tauri.csp-verify.json` 与生产 CSP 同步）
- `audit_sop_baseline.py`：**审计 SOP 的真值表对拍**（`docs/agent-audit-sop-zcode.md` ↔ 代码）。
  查五件事：① `bot/constants.rs` 的每个 `pub const` 都必须在 SOP 的常量表里，
  且值表达式一致（漏 = 审计者不知道这个限额；多 = SOP 写了不存在的常量，
  审计者会去找一个不存在的约束）；② SOP 里的结构计数（工具总数 70 / 调度早退点 8 /
  子 agent profile 档数 / 内置 onion 档数）与代码一致；③ 早退点数与仓库自己的
  计数断言（`dispatch/pre_tool_hook_tests.rs`）一致——两边都从同一处读，不各说各话；
  ④ SOP 引用的审计事件名在源码里真存在；⑤ SOP §3.1 模块地图的**行数列**等于实际
  文件行数（口径 = 该行路径列第一个反引号路径那个文件，多文件行只算主文件；写 `—`
  的行不参与）。改文件不更新行数列 → 这道闸当场红。
  **这道闸的理由**：审计 SOP 里那张「定稿值」表一旦过期，审计就会对着**不存在的规格**
  找问题——旧版 SOP 写着「三档 turn 预算 60/100/250 + 墙钟 3600s」，而那套模型
  2026-10-28 已整套撤销，于是 12 条「缺失项」全是假发现。SOP 自己不能过期，
  这是它唯一的长期有效性来源
- `audit_bot_namespace.py`：bot 族命名空间守卫（族外不得直接摸 `crate::bot_*::`
  深层路径，跨族引用必须走 `crate::bot::` 门面；族内互引豁免——豁免的边界是
  「文件在族内」不是「路径在族内」）。同一条目只留一条合法路径，新代码不必猜
  该走哪条；缺门面 re-export 时先补门面，不许回退到深层路径
- `audit_file_size.py`：源码文件行数门禁，**前后端统一口径**——扫 `src-tauri/{src,tests,examples}/**/*.rs`
  （`vendor/` 不在内）与仓库根 `src/` 的 `.ts` / `.tsx`（含测试文件）。**新文件 ≤ 1500 行**；
  **存量超限文件的 `WHITELIST` 已清空
  （2026-10-25 拆分计划 18 条全部销掉）——现在任何文件超 1500 行都当场 fail**。
  机制仍在：真出现存量超限文件时登记一条，带登记时的行数上限，只许变小不许变大——
  变小了更新清单里的行数（棘轮收紧），拆到 1500 以内就把整条销掉。
  要往冻结文件里加内容，只能先拆文件。
  这道闸替代的是「≤1200 行」那句没人检查的约定：约定不执行，拆完
  `bot_skills.rs` 当天就全族超标而无人察觉

改 `docs/rust-bot-architecture.md` 的模块树后，本地跑一遍 `audit_module_map.py`：新增/删除/
改名模块要同步登记条目，条目上标的行数也会随代码改动漂移。

Rust 侧另有编译期协议锁先例可参考：`bot/registry.rs` 的 `registry_tests`
（schema ↔ `TOOLS_TABLE` ↔ baseline 三源一致 + `ToolDef.name` 与 schema 内名一致）、
`bot_model_loop.rs` 的 `tools_schema_parses`、`lib.rs` 的 `dead_commands_not_registered`、
`mutation.rs` 的协议漂移锁。

### 安全相关锁（改动判定逻辑时先看这里）

| 锁 | 位置 | 拦什么 |
|---|---|---|
| 白名单逃逸 | `bot_fs.rs::allowlist_rejects_traversal_and_prefix_similar_dir` / `allowlist_rejects_symlink_escape` | `..` 穿越、软链逃逸、前缀相似目录（`/x/ab` vs `/x/abc`）误吞——判定核 `is_within_allowlist` 是 canonicalize 之后的分量比较 |
| 打开/删除放行口 | `bot_skills/files.rs::openable_*`（3 例） | 绑定集合必须**精确命中**；产物目录内才放行，`..`/软链/前缀相似目录/不存在路径全拒（`open_file_path`、`delete_bound_file` 是前端直达命令，属 XSS→RCE 一跳） |
| intent 规则松紧 | `intent_router.rs::every_docx_pattern_has_positive_and_negative_case` | **每条 pattern 一正一负**（正例命中该条、负例整条路由 PassThrough），防规则越写越松把无关输入捞进 Skill 链路 |
| bypass 开关语义 | `bot/config.rs::bypass_llm_switch_defaults_true_and_honors_explicit_false` | 只有显式 `false` 才关 bypass；文件缺失/损坏/缺字段一律默认开 |

## 门禁误伤时的豁免方式

| 门禁 | 豁免 |
|---|---|
| 工单号防线 | 行内加 `audit-ok`（留一句为什么引历史口径更好） |
| cargo machete | Cargo.toml `[package.metadata.cargo-machete] ignored = ["包名"]`（误报时） |
| knip | 优先按报告修；确属误报再考虑 knip 配置豁免（并在注释写清原因） |
| 全部 | `git commit --no-verify`（最后手段） |
