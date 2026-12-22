# ACC-G · 治理与记忆沉淀（L2 实机卡）

> 覆盖 `SPEC.md`「5. 治理与记忆沉淀」3 条功能（5-103 ~ 5-105），对应矩阵 `docs/acceptance/matrix.csv` 的 D5 域。
> 判据写法与证据规范见 `docs/ACCEPTANCE-PLAN-2026-10-30.md`；审计事件名取自 `docs/acceptance/event-names.md` 白名单。
> 数据目录（macOS）：`~/Library/Application Support/com.renshi.wmessage/`（便携模式随 exe 走，见 `docs/acceptance/cards-08-platform.md` ACC-P-03）。下文的 `<data_dir>` 指该目录。
> 日志检索统一写法：`grep -F "<事件名>" "<data_dir>/bot.log" | tail -20`。

### ACC-G-01 · 记忆整理与沉淀：ops 同事务直写 + 四条 lesson 渠道

- **SPEC**：5-103
- **层级**：L1+L2（L1 自动化 + L2 实机）
- **历史卡**：—（无：全库无实机卡）
- **前置**：应用已启动；机器人总开关已打开；模型可用；记忆库里已有 ≥20 条记忆（含 ≥2 条 lesson）
- **步骤**：
  1. 设置页 → 「记忆」分区 → 「记忆整理」卡，看开关状态与「上次整理」时间，点「立即整理」。
  2. 记下完成提示里的三个数字（合并 / 提炼 / 解决矛盾各多少）。
  3. 回「记忆库」列表，看本轮整理后条目数与新增条目的 kind。
  4. 聊天里让机器人「记住：验收时先开日志再看界面」，等它回复；随后在记忆库列表里找这条 lesson。
  5. 再让机器人「记住：验收时先开日志再看界面」（几乎同义的一句），刷新记忆库列表看行数变化。
  6. 在「记忆库」里手动改写一条已有记忆的内容，看改后行数与 kind。
- **判据**：
  1. 【可观测】「记忆」分区有独立的「记忆整理」卡，含启用开关与「立即整理」按钮；点后按钮变「整理中…」，完成时给出提示「整理完成：合并 N 条、提炼 N 条规律、解决 N 处矛盾」（N 为整数，0 合法）。
  2. 【可审计】`<data_dir>/bot.log` 中出现 `memory.consolidate_now`（检索命令：`grep -F "memory.consolidate_now" "<data_dir>/bot.log" | tail -20`）。
  3. 【可审计】定时整理到期跑批时 `<data_dir>/bot.log` 中出现 `memory.consolidate`；LLM 不可用时出现 `memory.consolidate_failed`（该轮静默放弃，但审计里留痕）。
  4. 【可观测】整理产出的条目落在记忆库列表里且 kind 不是 lesson——**整理不产 lesson**，行为准则只由下面四条渠道沉淀。
  5. 【可观测】步骤 4：模型主动记下的教训在记忆库列表里 kind=lesson，且出现在下一轮机器人的「经验教训」上下文里（下一轮回答能引用到它）。
  6. 【可观测】步骤 5：几乎同义的两条不新增行（行数不增），那条的内容是后写的一句——cos≥0.92 合并即替换。
  7. 【可观测】步骤 6：改写一条记忆后行数不增、kind 与该行内容自洽（不会出现「内容是 lesson、kind 仍是 fact」的行）。
  8. 【可核对】`grep -n "fn record_lesson_core" -A 30 src-tauri/src/memory/mod.rs` 命中，且能看到 kind=lesson / importance=4 / tags 首元素为 lesson；`source` 是入参（模型主动记录传 `model_inferred`，任务失败 / 技能失败 / 用户纠正传 `system`）——四条渠道共用这一个落库口。
  9. 【可核对】`grep -rn "record_lesson_core" src-tauri/src/` 的调用点覆盖四条渠道：模型主动记（`src-tauri/src/memory/mod.rs`）、任务失败沉淀（tags 含 task_exec）、技能失败沉淀（`src-tauri/src/bot_skills/runtime.rs`，scenario 为 skill:<名>）、用户纠正聚簇（`src-tauri/src/bot/corrections.rs`）。
  10. 【可核对】`grep -n "DEDUP_MERGE_COSINE\|DEDUP_HINT_COSINE" src-tauri/src/memory/store.rs` 命中 0.92 与 0.75 两个阈值——合并与冲突提示的分界。
- **证据**：截图（「记忆整理」卡 + 完成提示 + 记忆库列表前后对比）+ `<data_dir>/bot.log` 片段
- **失败处置**：先分清「应用坏了」还是「卡片过期」——用 `grep -F "<事件名>" src-tauri/src` 确认事件名还在源码里（`memory.consolidate` / `memory.consolidate_failed` / `memory.consolidate_now` 三个都 grep 得到才算名还在）
- **缺口补验**：**已验（2026-12-19 第六批实机，L1+L2 全过；夹具在 backup-b6 保护下测后还原）**：① 手动整理（22→21）：AX toast「整理完成：合并 1 条、提炼 1 条规律、解决 1 处矛盾」、上次整理 12/17 00:29→12/19 15:31；DB fact 10→8 / reflection 3→4，f01 并入 f02、f04 删除、f03 改写、f05/f06 保留，新增 reflection `a059121ab1a24be6a555409016ab7272`（source=system、tags=reflection,consolidation、importance=4）——整理不产 lesson；`bot.log` INFO `memory.consolidate_now` merged=1 distilled=1 contradictions=1。② 二次立即整理（延迟 3000ms + 空 ops）：抓到 AXButton「整理中…」[enabled=false]，完成后恢复；审计 merged=0 distilled=0 contradictions=0（N=0 合法）。③ 步骤 4 新会话记录 lesson：回执「已记录教训：验收时先开日志再看界面」，DB 新增 `b02d9eae20ae4940a66ff13501eb7920`（kind=lesson importance=4 source=model_inferred tags=lesson,验收流程）；下一轮 mock 请求 `last_user_has_lesson_section=true`、`last_user_lesson_lines` 含「- [推断]验收时先开日志再看界面」。④ 步骤 5 近似句：回执「已记录教训（与已有记忆语义重复，已合并更新）：…」，DB 总数不变、同一行 content 带句号、updated_at 更新、access_count=3（cos≥0.92 合并即替换）。⑤ 步骤 6 编辑：内容改写 + 类型改「教训」，列表显示「教训」行「22/500 条 · 向量覆盖 15/22」；DB `c11b6f070000000000000000000000000` kind=lesson importance=3 tags=编辑验证 updated_at 更新，fact 7 / lesson 7。⑥ 定时整理：T0+600s 成功（INFO `memory.consolidate` merged=0 distilled=0 contradictions=0，mock 非流式 `system_has_consolidate=true` status=200，lastRunAt→1797666023170）；T0+1200s 失败（WARN `memory.consolidate_failed` error=大模型 API 错误 401…「上游：mock llm unavailable for consolidation」，mock status=401，lastRunAt 推进 1797666623184）。⑦ 源码锚点：record_lesson_core（`memory/mod.rs:652-698`）四处调用（mod.rs:725/774、`bot_skills/runtime.rs:840`、`bot/corrections.rs:478`）；DEDUP 0.92/0.75（`memory/store.rs:23-25`）；合并 UPDATE 一并覆盖 kind/importance/source/updated_at/access_count（store.rs:446-466）；SCHED_TICK_SECS=600 与三事件（`memory/consolidate.rs:48/456/492/500`）；UI「整理中…」（`MemorySection.tsx:110`）与 toast 文案（`useSettingsOps.tsx:191`）。证据：`~/smokedata-c11-1219/artifacts/g01-*`（`g01-step4-db.txt` 内有一条列名报错已由 `g01-step5-db.txt` 的 WAL 修正版补正）。

### ACC-G-02 · 文件治理：授权两档 + per-tool 权限规则表

- **SPEC**：5-104
- **层级**：L1+L2（L1 自动化 + L2 实机）
- **历史卡**：无（2026-11-24 勘误：原记的 M43 / W05 是「工作区导入路径闸」、M83 是「并行调用引导」，都与文件治理无关——本卡从无实机证据，原引用指向不相干的卡）
- **前置**：应用已启动；机器人总开关已打开；模型可用；准备一个**白名单外**的路径（例如 `/tmp/wmessage-acceptance-probe.txt`，先自己写好）
- **步骤**：
  1. 进「聊天」，看输入卡底栏 🛡 授权模式 pill 与点开后的下拉（记下两档文案）。
  2. 确认在 `ask`，先让机器人读一个**白名单内**文件（如桌面），再读白名单外文件；弹出授权窗后分别试「拒绝」与「始终允许该目录」。
  3. 切到 `yolo`，让机器人读同一个白名单外文件；观察 pill 颜色。
  4. 设置页 → 「机器人」分区 → 「工具权限规则（按工具覆盖授权模式）」→ `+ 添加规则`，加一条 `deny` 某工具（如 `read_text_file`）的规则并保存；回聊天让机器人调该工具。
  5. 再加一条 `ask` 某工具的规则并保存，重试该工具。
- **判据**：
  1. 【可观测】授权模式下拉由严到宽两档：`ask` / `yolo`，每档右侧给一句完整语义——ask=「白名单内静默放行，白名单外弹授权窗」、yolo=「全部放行（覆盖已存在文件仍确认，仍记审计）」。
  2. 【可核对】退役档不复活：直接调 `bot_set_perm_mode` 传 `mode="strict"` 或 `mode="auto"`，读回 `bot-config.json` 的 `perm_mode` 应为 `ask`（退役值与非法值同口径归一，绝不落 `yolo`）。
  3. 【可观测】`ask` 档读白名单内文件：**不弹窗直接放行**（白名单判定在档位之前）；读白名单外文件：弹授权窗，窗内含 60s 倒计时、「拒绝 / 确认」两个出口，白名单外路径另给三选一（含「始终允许该目录」）；点「始终允许该目录」后该目录进入白名单。
  4. 【可观测】`yolo` 档读白名单外文件：不弹窗、直接放行；pill 同时转成警示色（设置页里给出「⚠️ 不弹任何授权」的整段说明）。
  5. 【可审计】`<data_dir>/bot.log` 中按档位出现对应事件（检索命令：`grep -F "bot_fs.ask_denied" "<data_dir>/bot.log" | tail -20`）：ask 放行 → `bot_fs.ask_allow_once` 或 `bot_fs.ask_allow_always`；ask 拒绝 → `bot_fs.ask_denied`；yolo → `bot_fs.yolo_allow`。
  6. 【可审计】切档后 `<data_dir>/bot.log` 中出现 `bot.perm_mode_set`（检索命令：`grep -F "bot.perm_mode_set" "<data_dir>/bot.log" | tail -20`）。
  7. 【可审计】步骤 4/5 命中 per-tool 规则时 `<data_dir>/bot.log` 中出现 `tool_rule.hit`（检索命令：`grep -F "tool_rule.hit" "<data_dir>/bot.log" | tail -20`）；`deny` 规则命中时该工具被硬拒，**规则优先于全局授权模式**。
  8. 【可核对】`grep -n "bot_set_perm_mode" src-tauri/src/bot/config/commands.rs` 命中——写盘走窄命令只动 `perm_mode`，不整份替换写（不抹掉设置页并发改的白名单与开关）。
  9. 【可核对】`grep -n "PermMode::Ask\|PermMode::Yolo" src-tauri/src/bot/config/types.rs` 命中两档枚举且 `grep -n "PermMode::Strict\|PermMode::Auto" src-tauri/src` 无命中；`grep -n "tool_rules" src-tauri/src/bot/config/types.rs` 命中 per-tool 规则表字段（deny/ask/allow 首中即停，无命中走全局档）。
- **证据**：截图（两档下拉 + 每档的弹窗/放行结果 + 设置页规则表）+ `<data_dir>/bot.log` 片段
- **失败处置**：先分清「应用坏了」还是「卡片过期」——用 `grep -F "<事件名>" src-tauri/src` 确认事件名还在源码里（`bot.perm_mode_set` / `tool_rule.hit` / `bot_fs.ask_denied` 三者任一 grep 不到 = 卡片过期；grep 得到但机器上没有对应事件 = 应用侧回归）
- **缺口补验**：授权两档与 per-tool 规则表未验；精确命中与软链逃逸已验 **2026-12-22 第二十七批实机 PASS（判据 1-9 全部通过）**：L1 缺口先由 `6bfe4128` 补齐（`bot_fs.rs` 抽 `OutsideAllowlistAction` / `outside_allowlist_action` + `bot_fs/tool_rule_tests.rs` 两例规则首中即停；`InputArea.test.tsx` pill 两档文案、`ConfirmMap.test.tsx` file_access 三档与 60s）；实机（本地 MockGW 免鉴权、夹具在 backup-b27 保护下测后还原）：pill 默认 ask 文案「弹授权 ▾」/切 yolo「全放行 ▾」，两档 title 语义与下拉（`g02-01-pill-dropdown.png`）；console invoke `bot_set_perm_mode` 传 strict（21:54:42.244）/ auto（21:54:42.253）→ `bot.log` 两条 `bot.perm_mode_set | mode=ask`，读回 `bot-config.json` `permMode=ask`（口径：卡写 `perm_mode`，实际文件 `bot-config.json` 字段为 camelCase `permMode`，按现码核对）；ask 下白名单内 `AI_Gen_Files/b27-whitelist-inside.txt` 直放（Turn A trace 899，27ms 无弹窗）；白名单外 `batch27/outside-ask/wmessage-acceptance-probe.txt` 弹窗「read_text_file文件访问」56s 倒计时（title「60s 无响应默认拒绝」）三出口：拒绝→WARN `bot_fs.ask_denied`（Turn B 900）、允许一次→INFO `bot_fs.ask_allow_once` + `bot_fs.read`（Turn C 901）、始终允许该目录→INFO `bot_fs.ask_allow_always | dir=…/outside-ask` 且 config allowedDirs 追加该目录（Turn D 902）、再读同一文件无弹窗直放（Turn E 903）；切 yolo pill 转 `border-[var(--danger)] text-[var(--danger)]`、读 `batch27/outside-yolo/…` 无弹窗→INFO `bot_fs.yolo_allow`（Turn F 904）、设置页机器人区含「⚠️ 不弹任何授权：机器人可读本机任意文件…」整段告警与「工具权限规则（按工具覆盖授权模式）」+「+ 添加规则」（`g02-04-settings-bot-section.png`）；规则优先全局档实测：全局 yolo 下 UI 保存 read_text_file=deny（21:58:15.553 `config.saved`）→Turn G 读白名单内文件被硬拒（21:58:33.035 `tool.return | reason=denied_by_rule` + `tool_rule.hit | tool=read_text_file | action=deny`，trace 905），追加 list_files=ask（21:59:08.825 `config.saved`）→Turn H 弹窗「list_files高危」detail「工具规则要求确认：list_files」按钮 拒绝/确认，确认后 `tool_rule.hit | tool=list_files | action=ask_approved` + `bot_fs.list`（trace 906）；判据 8/9 源码锚点（`b27-g02-greps.txt`）：`bot_set_perm_mode` `bot/config/commands.rs:445-470`（持 CONFIG_WRITE_LOCK、只 `apply_perm_mode`、`invalidate_grants`、写 `bot.perm_mode_set`）、`PermMode::Ask|Yolo` `types.rs:405-412`、`PermMode::Strict|PermMode::Auto` 仅 `--include=*.rs` 无命中（`.mimosa` 快照非源码已注记）、`tool_rules` `types.rs:262-264/529`、`tool_rule_for` `bot_fs.rs:92` → `lookup_tool_rule` `:50-62` 首中即停、`tool_rule_gate` `bot/dispatch.rs:404`。证据：`~/smokedata-c11-1219/artifacts/b27-g02-*`、`b27-shots/g02-01…05`、`docs/realmachine-c11-batch27-2026-12-22.md` §二/§三。

### ACC-G-03 · 密钥纪律：key 不落明文配置 + 厂商用自己的 key

- **SPEC**：5-105
- **层级**：L1+L2（L1 自动化 + L2 实机）
- **历史卡**：M14、M15、M16、M17（`docs/realmachine-mutation-test-2026-10-23.md`）、S04、W08（`docs/realmachine-regression-test.md`）
- **前置**：应用已启动；设置页可进「模型设置」「MCP 服务」「机器人」三个分区；已有一个厂商条目可填 key
- **步骤**：
  1. 设置页 → 「模型设置」→ 某厂商条目 → 填一个**可辨认的假 key**（如 `sk-ACC-FAKE-KEY-0001`）→ 保存。
  2. 在磁盘上搜这个假 key：`grep -c "sk-ACC-FAKE-KEY-0001" "<data_dir>/bot-config.json"`。
  3. 设置页 → 「MCP 服务」→ 某台服务器 → 填 header/env 里的机密值 → 保存。
  4. 同样在磁盘上搜那个机密值；再看 MCP 配置文件里该处是不是空串。
  5. 清掉刚填的假 key（留空保存），把磁盘上的假 key 手动塞回配置文件对应字段，重启应用，看启动后配置文件与日志。
  6. 给一个**没配 key** 的厂商条目发一次请求（或触发它的探活），看界面报什么。
- **判据**：
  1. 【可观测】步骤 1 保存后：厂商条目页显示 key 已存入凭据存储（输入框不再回显明文）。
  2. 【可核对】步骤 2：`<data_dir>/bot-config.json` 里搜不到该假 key（`grep -c` 返回 0）——API key 不落明文配置。
  3. 【可核对】步骤 4：MCP 配置文件里对应字段是空串，机密值搜不到——MCP 机密同样走系统凭据存储。
  4. 【可审计】`<data_dir>/bot.log` 中出现 `config.plaintext_key_stripped`（写盘前把盘上残留旧明文安置进凭据存储并剥除时；检索命令：`grep -F "config.plaintext_key_stripped" "<data_dir>/bot.log" | tail -20`）。
  5. 【可审计】搜索 key 从老配置迁移进凭据存储时出现 `config.search_key_migrated`；MCP 侧迁移成功出现 `mcp.secret_migrated`、备份原文件出现 `mcp.secret_backup_created`。
  6. 【可审计】凭据存储不可用时 MCP 侧回落保留明文，出现 `mcp.secret_fallback_plaintext` 或 `mcp.secret_migrate_failed`；回滚路径出现 `mcp.secrets_rollback_ok` / `mcp.secrets_rollback_failed`——**安置不进凭据存储就中止本次写盘**，宁可这次配置没存上也不丢密钥。
  7. 【可观测】步骤 6：厂商条目没配 key 时，请求侧明确报缺 key；探活请求不带鉴权，且不带鉴权的 2xx **不被**转成「已验证」（该厂商仍显示未验证）。
  8. 【可观测】厂商条目用自己的 key：给某厂商填它自己的 key 后，发请求走该厂商条目（不借用全局主 key），该厂商的 base_url 不被带出去做探活。
  9. 【可核对】`grep -n "fn migrate_legacy_key\|fn migrate_search_keys" src-tauri/src/bot/config/io.rs` 命中——启动期把老配置明文迁进凭据存储。
  10. 【可核对】`grep -n "KEYRING_SERVICE\|LEGACY_KEYRING_SERVICE" src-tauri/src/bot/config/types.rs` 命中——凭据存储的 service 名有新旧两套，老条目有迁移路径。
- **证据**：截图（厂商条目已存凭据、MCP 机密已存凭据）+ 两条 grep 的终端输出 + `<data_dir>/bot.log` 片段
- **失败处置**：先分清「应用坏了」还是「卡片过期」——用 `grep -F "<事件名>" src-tauri/src` 确认事件名还在源码里（`config.plaintext_key_stripped` / `config.search_key_migrated` / `mcp.secret_migrated` 三个都 grep 得到才算名还在）
- **缺口补验**：**2026-12-21 第十七批实机 FAIL（开总账 B-21；判据 1-4、6-10 通过，判据 5 正向通过但组合迁移失败；判据 6 仅 L1 覆盖）**：方法披露——本批未打 `keyring.rs` 补丁，改用临时隔离 macOS 钥匙串作为默认钥匙串（走真实 Keychain API，不读写用户 login 钥匙串），测后已恢复默认钥匙串为 login、恢复 user 列表并删除临时钥匙串；因此未触碰/验证 login 钥匙串既有条目 ACL（原遗留 4 条 ACL=-A 仍待拍板）。① 判据 1/2 通过：设置页给 B17Vendor 填假 key `sk-ACC-FAKE-KEY-0001` 保存后显示「已存入系统凭据存储 ✓」「已保存（输入新 Key 可覆盖）」「连接测试通过 ✓」（`g03-vendor-saved.png`）；`bot-config.json` grep 该假 key 返回 0（配置 sha `25585746…`、size 8156）；临时钥匙串出现 `vendor:B17Vendor`；保存时连接测试 GET `/models` 带 Bearer，MockGW 记 authorization_sha256=`11e61fda99a12ea82553766b875cd01dcd7ded0dd36bc6a9f1606db5f2c2d03e`（=sha256("Bearer sk-ACC-FAKE-KEY-0001")）。② 判据 3 通过：MCP 服务 UI 新增并保存服务器 B17MCPUI（id `343b9c0a70b34073ac7b6d7694e817e8`），配置条目无 env/headers 字段、两机密值 grep 0，临时钥匙串出现 `mcp:343b9c0a70b34073ac7b6d7694e817e8`，`bot.log` 记 `mcp.server_saved`；迁移夹具 `b17mcpfix0001` 的 env+header 明文首次启动迁移成功（`mcp.secret_migrated count=1`，配置剥除，钥匙串 `mcp:b17mcpfix0001`）。③ 判据 4 通过：授权弹窗（`read_text_file` 访问 `/usr/share/zoneinfo/zone.tab`，`g03-ask-dialog.png`）打开期间向配置注入明文 tavilyKey=`sk-ACC-RESIDUE-0009`，点「始终允许该目录」后 `bot.log` 06:52:52.824 记 `config.plaintext_key_stripped slots=tavily_api_key`，配置无明文、allowedDirs 追加 `/usr/share/zoneinfo`，临时钥匙串新增 `tavily_api_key`（MCP 页随后显示 Tavily key「已存入系统凭据存储 ✓」）。④ 判据 5 正向通过、组合迁移失败（B-21）：重启夹具 A（仅搜索 key 明文 + 新 MCP 服务器 env/header，旧备份移走）→ `bot.log` 06:55:18.042 `mcp.secret_backup_created`、06:55:18.058 `mcp.secret_migrated count=1`、06:55:18.082 `config.search_key_migrated slot=brave_api_key` 与 `slot=deepseek_api_key`；备份文件权限 0600 / 8942 字节 / 含 2 处明文，配置明文全清，钥匙串新增 `mcp:b17mcpfresh0002`、`brave_api_key`、`deepseek_api_key`。组合夹具 B（同时注入 apiKey=`sk-ACC-B21-LLM-0013` + 三搜索 key 明文后重启）：配置 sha 回到注入前 `81895ae70357f50b8a95da3e0a4a9663d3e0a87feefdf8914a31d5a11cfcf267`（size 8652），四条明文全部从磁盘消失，`bot.log` 06:55:43 之后无任何迁移审计行，三搜索 key 的钥匙串条目 mdat 与注入前完全相同 → 搜索 key 永久丢失。根因：`src-tauri/src/bot/config/io.rs:667 fn migrate_legacy_key` 取 apiKey 后 `:693` 整份序列化 `BotConfig`，四个 key 字段均 `skip_serializing`，搜索 key 在 `:702 fn migrate_search_keys` 读取前已被剥掉；b17 首次启动与切页 `bot_get_config` 兜底迁移同样复现。⑤ 判据 6 仅 L1 覆盖（macOS 真实钥匙串无法安全构造不可用/回滚窗口，锁定会弹窗卡启动），未做 L2。⑥ 判据 7 通过：B17NoKey 探活 MockGW 记 authorization_present=false，未加入 verifiedVendors，界面灰点 + 测试按钮 help 文案「厂商「B17NoKey」还没配 API Key…不算连接测试通过」（`g03-nokey-probe.png`）；请求侧夹具（active=`b17-nokey-model-0001` 且 B17NoKey 放入 verifiedVendors 模拟存量已验证标记）发消息 → 界面「⚠️ 机器人 API 未配置：请到设置页「机器人设置」填写 API Key」（`g03-nokey-chat.png`）、trace 905 status=failed ms=15、MockGW 新增请求 0。⑦ 判据 8 通过：active=`b17-ownkey-model-0001`（B17Vendor）发消息，MockGW 两条 `/v1/chat/completions`（流式+后台）均 authorization_present=true、Bearer、authorization_sha256=`11e61fda…`（=B17Vendor 假 key）≠ `66f756436568ef99a422303e67770cf3733cd9bc0200f8eaa34f1c8ffa1ba6e3`（全局 key）；全 mockgw 日志全局 hash 命中 0，本轮无 `/models` 探活（`g03-ownkey-chat.png`）。⑧ 判据 9/10 通过（`artifacts/b17-greps.txt`）：`io.rs:667 fn migrate_legacy_key`、`:702 fn migrate_search_keys`；`types.rs:20 KEYRING_SERVICE="wmessage.bot.v1"`、`:23 LEGACY_KEYRING_SERVICE="wmessage_bot"`。观察项：请求侧缺 key 文案指向「机器人设置」通用全局文案（未指向厂商页）；探活部分按 help 文案与 MockGW 无 Authorization 核对通过。遗留：4 条 keyring 条目 ACL=-A 仍待拍板（本批未触 login 钥匙串）。证据：`docs/realmachine-c11-batch17-2026-12-21.md`、`~/smokedata-c11-1219/artifacts/b17-greps.txt`、`g03-*.txt`、`b17-shots/g03-*.png`。
- **缺口补验（第十八批复验）**：**2026-12-21 第十八批实机 PASS（B-21 已修 e01f93fe，ACC-G-03 转通过）**：判据 1-4、5、7-10 通过，判据 6 仍仅 L1 覆盖（`bot/config/io.rs` 14 例，含 B-21 两条混合明文回归）。① 判据 5 组合老配置迁移通过（run1/run2）：夹具同时注入明文 apiKey=`sk-ACC-MIGRATE-LLM-0007`、tavilyKey=`sk-ACC-MIGRATE-TAVILY-0004`、braveKey=`sk-ACC-MIGRATE-BRAVE-0005`、deepseekKey=`sk-ACC-MIGRATE-DEEPSEEK-0006` 与 MCP `b17mcpfix0001` env/header 后，移走旧基线备份并重置干净临时钥匙串重启（run2）→ `mcp.secret_backup_created`（0600/8464B/含六处明文）、`mcp.secret_migrated count=1`、三条 `config.search_key_migrated`（tavily/brave/deepseek）；配置 sha `6ca29bdc…` size 8139、四明文键全无、MCP 条目无 env/headers、六机密 grep 全 0；临时钥匙串 5 条账户（`api-key`、`tavily_api_key`、`brave_api_key`、`deepseek_api_key`、`mcp:b17mcpfix0001`）；run1（旧备份已存在按写一次不覆盖跳过备份事件）同样迁移成功。B-21 修法：`io.rs` 新增 `remove_config_keys` 外科手术式只删指定顶层字段；`migrate_legacy_key` 只删 apiKey、`migrate_search_keys` 只删已安置/存储已有槽位，写失败保留盘上原文；两条回归测试先红后绿。② 判据 1/2 重跑通过：B17Vendor 填假 key `sk-ACC-FAKE-KEY-0001` 保存后显示「API Key · 已存入系统凭据存储 ✓」「连接测试通过 ✓」、输入框不回显，配置 grep 0（sha `25585746…` size 8156），探活 GET /v1/models 带 Bearer hash `11e61fda…`。③ 判据 3 重跑通过：MCP UI 新增 B18MCPUI（id `e712b1c1f03d48c28cba12193885a686`），配置无 env/headers、机密 grep 0，钥匙串 `mcp:e712b1c1…`，`bot.log` 记 `mcp.server_saved`。④ 判据 4 重跑通过：授权弹窗期间注入明文 tavilyKey=`sk-ACC-RESIDUE-0009` 后点「始终允许该目录」，`bot.log` 07:26:44.034 记 `config.plaintext_key_stripped slots=tavily_api_key` 与 `bot_fs.ask_allow_always dir=/usr/share/zoneinfo`，配置清零、`allowedDirs` 追加，钥匙串已有 `tavily_api_key` 不被覆盖。⑤ 判据 7 重跑通过：B17NoKey 探活 MockGW `authorization_present=false`、未入 `verifiedVendors`、help 文案「厂商「B17NoKey」还没配 API Key…不算连接测试通过」；请求侧 active=`b17-nokey-model-0001` 且 verifiedVendors 含 B17NoKey 发消息 → 界面「机器人 API 未配置：请到设置页「机器人设置」填写 API Key」、trace 896 failed ms=18、MockGW 新增 0。⑥ 判据 8 重跑通过：active=`b17-ownkey-model-0001`（B17Vendor）发消息，MockGW 本轮 1 条流式 `/v1/chat/completions` 带 Bearer hash `11e61fda…`（B17Vendor 假 key）≠全局主 key hash `66f75643…`，全 requests 日志全局 hash 命中 0、本轮 `/v1/models` 新增 0。⑦ 判据 9/10 命中（`artifacts/b18-greps.txt`）：`io.rs:681 migrate_legacy_key`、`:695 migrate_legacy_key_file_locked`、`:730 migrate_search_keys`、`:755 migrate_search_keys_file_locked`；`types.rs:20 KEYRING_SERVICE="wmessage.bot.v1"`、`:23 LEGACY_KEYRING_SERVICE="wmessage_bot"`。方法披露：未打 keyring 补丁，临时隔离 macOS 钥匙串作默认（测后恢复 login+System 并经 `mavis-trash` 移走两把临时钥匙串，未触 login 既有条目）；期间一次尝试读条目值触发系统授权弹窗已由用户点「拒绝」关闭（未读值/未授权）。观察项：请求侧缺 key 文案为通用全局文案；B18MCPUI 假包 10s discover_failed 为夹具副作用。遗留：4 条 keyring 条目 ACL=-A 仍待拍板（C-10）。证据：`docs/realmachine-c11-batch18-2026-12-21.md`、`artifacts/b18-run1-migration.txt`、`b18-run2-migration.txt`、`b18-greps.txt`、`b18-restore-verify.txt`、`b18-shots/g03-*.png`。
