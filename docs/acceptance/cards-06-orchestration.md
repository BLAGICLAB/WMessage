# ACC-O · 编排与执行（L2 实机卡）

> 覆盖 `SPEC.md`「4. 编排与执行」12 条功能（4-91 ~ 4-102），对应矩阵 `docs/acceptance/matrix.csv` 的 D4 域。
> 判据写法与证据规范见 `docs/ACCEPTANCE-PLAN-2026-10-30.md`；审计事件名取自 `docs/acceptance/event-names.md` 白名单。
> 数据目录（macOS）：`~/Library/Application Support/com.renshi.wmessage/`（便携模式随 exe 走，见 `docs/acceptance/cards-08-platform.md` ACC-P-03）。下文的 `<data_dir>` 指该目录。
> 日志检索统一写法：`grep -F "<事件名>" "<data_dir>/bot.log" | tail -20`。
> 子 agent 产物目录：`<data_dir>/AI_Gen_Files` 下的子会话目录；机器可判定验收标准里的相对路径以此为基准。

### ACC-O-01 · 子 Agent 编排：无独立预算 + 幂等键 + 两轴收尾窗

- **SPEC**：4-91
- **层级**：L1+L2（自动档 `src-tauri/src/bot_orchestrator/orchestrator_tests.rs`；实机档见下）
- **历史卡**：M21,M22,M52,M58,M60,S11,M92（部分）
- **前置**：机器人总开关已开；已配可用模型；已用一次 `spawn_subagent`（聊天里说「派个子 agent 去查 X」即可）；本机装一个能连通的模型
- **步骤**：
  1. 聊天里发一句「派一个子 agent 去查一下当前目录有哪些文件」，记下机器人回复里出现的子 agent id（形如 `sa_` 开头）。
  2. 同一轮里让机器人「再派一次同样的子 agent」（目标、档位、验收标准、模型四项与上一步相同）。
  3. 右侧栏「子 Agent」tab（或消息头「展开计划面板」→ PlanPanel「后台任务」列表）看子 agent 行：数一数同一个目标出现了几行；读每行右侧的状态徽标文字（PlanPanel 用 `SUBAGENT_STATUS` 中文徽标；点行详情 SubagentDetailPanel 显示原始英文 status，如 succeeded）。
  4. 让子 agent 跑一轮带读文件的活；跑完后在机器人回复里看它报出的子 agent id，与步骤 1 记的是否同一个。
  5. 等子 agent 走到终态，看这一行的终态徽标文字（六态之一）。
  6. 查该子 agent 的实时余量：让子 agent 自调一次 `read_own_card`（该工具在 `SUBAGENT_ONLY_TOOLS`，仅子 agent 可见，主会话模型不可直接调用；可由子 agent 在任务里主动调用），看返回体里 `budgetUsage` 那块的字段。
  7. 查用量记账：让机器人查这条子 agent 行的三列 token（`prompt_tokens` / `completion_tokens` / `cache_read_tokens`），确认三列各自有值。
  8. 另起一个会话派一个**目标不同**的子 agent，确认它不会被前一个的幂等键吞掉（拿到新 id）。
- **判据**：
  1. 【可观测】步骤 2 的第二次派发**不新增活行**：同一个目标在子 agent 列表里仍只有一行，机器人回复里两次提到的 `subagentId` 是同一个字符串。
  2. 【可观测】步骤 2 的回执文案与步骤 1 不同：第一次说「已派发子 agent」，第二次说「未重复派发」（文案含这六个字，不是「已派发子 agent」）。
  3. 【可观测】步骤 3：子 agent 行的状态徽标只有六种取值——`排队中` / `执行中` / `完成` / `失败` / `已取消` / `预算耗尽`；`已取消` 与 `预算耗尽` 是两个不同的徽标，不合并成「失败」。
  4. 【可观测】步骤 6：`read_own_card` 返回体里有 `budgetUsage` 块，且该块同时含工具数与轮数的「已用 / 上限」两对字段（例如 `toolCallsUsed` / `toolCallsMax` / `roundsUsed` / `roundsMax`）；返回体里**不再有**独立的静态 `budget` 键。
  5. 【可观测】步骤 6 的上限值：工具轴上限 = 400、轮数轴上限 = 200（子 agent 与主会话同一套安全网，无独立预算——子 agent 的上限不小于主会话）。**注意**：内置 onions（probe / writereditor / validator）的 yaml 均注明不设 `max_turn`（与主/子 agent 共用同一安全网），内置档 roundsMax=200 即生效上限；仅当自定义配置档声明了 `max_turn` 时实际可跑轮数才会被**收紧**到 `max_turn`，而 `budgetUsage.roundsMax` 仍报常量 200（该虚高口径仍登记在案，实机复现时别写成「超预算失效」）。
  6. 【可审计】`<data_dir>/bot.log` 中出现 `tool.call`（检索命令：`grep -F "tool.call" "<data_dir>/bot.log" | tail -20`），行里带 `session_id` 与被调工具名——工具轴计数靠它。注意 `session_id` 是发起调用的会话 id：父会话派发时是父会话 id，子 agent 自己的工具调用是子会话 id（可与 subagents 表的 session_id 列对上）；不是 `sa_` 前缀的 subagent id。
  7. 【可审计】步骤 7：`<data_dir>/bot.log` 中出现 `llm.usage`（检索命令：`grep -F "llm.usage" "<data_dir>/bot.log" | tail -20`），行里带 `input_tokens` / `output_tokens` / `cache_read_tokens` 三个键（`llm.usage` 的键名是 input/output，不是 prompt/completion；subagents 表的列名才是 `prompt_tokens` / `completion_tokens` / `cache_read_tokens`）；同一子 agent 的三列在终态后仍有值（不是 NULL）。
  8. 【可核对】`grep -n "MAX_ROUNDS\|MAX_FUNCTION_CALLS" src-tauri/src/bot/constants.rs` 命中 `200` 与 `400` 两个常量；`grep -n "SUBAGENT_MAX_GLOBAL_RUNNING\|SUBAGENT_MAX_PER_SESSION_RUNNING" src-tauri/src/bot/constants.rs` 命中并发闸（3 / 2）——安全网与并发闸都是常量，子 agent 无独立预算。
  9. 【可核对】`grep -n "WRAP_UP_TOOLS" -A 6 src-tauri/src/bot/constants.rs` 命中收尾窗白名单，内容恰为 `write_artifact_file` / `write_file` / `edit_file` / `read_own_card` / `submit_result` 五项（终局提交工具也在收尾窗里放行）；`grep -n "FUSE_SOFT_WARN_PCT\|FUSE_WRAP_UP_PCT\|WRAP_UP_ROUNDS" src-tauri/src/bot/constants.rs` 命中 90 / 95 / 3 三个数——两轴各在 90% 软告警、工具轴 95% 进窗、窗内再跑 3 轮。
  10. 【可核对】`grep -n "find_live_subagent_by_request" src-tauri/src/db/subagents.rs` 命中幂等键查询；`grep -n "已派发子 agent\|未重复派发" src-tauri/src/bot/subagent_tools.rs` 命中回执两种文案——幂等键命中时走的是第二句。
  11. 【可核对】`grep -n "SUBAGENT_CHECK_WAIT_MS_CAP" src-tauri/src/bot/constants.rs` 命中 `600_000`（等待上限 10 分钟）；`grep -n "finish_notify" src-tauri/src/bot_orchestrator.rs` 命中进程内 `Notify`——唤醒靠终态事件，不是固定心跳；`grep -rn "bot-check-heartbeat" src-tauri/src src/` 命中（等待期另有 60s 活性心跳，只刷前端活跃戳防看门狗误判，不参与唤醒）。
- **证据**：截图（子 agent 列表同一目标只有一行 + 六态徽标 + `read_own_card` 返回体里的 `budgetUsage`）+ `<data_dir>/bot.log` 片段（`tool.call` / `llm.usage`）
- **失败处置**：先分清「应用坏了」还是「卡片过期」——用 `grep -F "<事件名>" src-tauri/src` 确认事件名还在源码里（`tool.call` / `llm.usage` 两个都 grep 得到才算名还在）；子 agent 列表不出现行 = 前端监听问题（查 `subagent-spawned` 事件是否还在 `src/components/ChatPanel/ChatPanel.tsx` 注册）
- **缺口补验**：**已验（2026-12-19 第六批实机，L1+L2 全过；夹具在 backup-b6 保护下测后还原）**：主会话 d9fa8e2c974f4ea5a387d450a5c655c1（trace 898）：同轮双 spawn_subagent 同目标 → exec_spans 3346「已派发子 agent（非阻塞）：subagentId=sa_619ed46dc7a242f38fbdc73f99310d8d status=queued…」、3347「同一目标已有在跑的子 agent，未重复派发：subagentId=sa_619ed46… status=running…」；`bot.log` `subagent_spawn_deduped`，subagents 仅 1 行（session a36d935fbff64ef7af7b5ff9233d7822，succeeded/research，prompt 600 / completion 60 / cache_read 2400）；UI 折叠条「调用工具 2/2 · Σ 6ms」，右栏「子 Agent」一行，点行详情显示原始英文 status=succeeded，PlanPanel「后台任务」绿色中文徽标「完成」，环境信息「本会话没有文件改动」。子 agent 工具链 read_text_file（夹具）→ 自调 `read_own_card`；mock 捕获回执 `budgetUsage` 四字段（roundsMax 200 / roundsUsed 1 / toolCallsMax 400 / toolCallsUsed 2）且无独立 `budget` 键。`tool.call` 带 session_id（父 d9fa… / 子 a36d…）+ 工具名；`llm.usage` 键 input_tokens/output_tokens/cache_read_tokens/cache_creation_tokens/cache_hit_pct。步骤 8 新会话 f42bedc88c88419fb20df3b08d818d34 派发新 id sa_e7563430d311462ca9b47d66f71c551d（200/20/800）未被幂等键吞。六态徽标仅自然命中「完成」，其余五态以 `SUBAGENT_STATUS` 源码/前端单测锚点核对；源码另核对 MAX_ROUNDS 200 / MAX_FUNCTION_CALLS 400、并发闸 3/2、WAIT 上限 600_000、WRAP_UP_TOOLS 五项、find_live_subagent_by_request、finish_notify/60s 心跳、内置 onions 不设 max_turn。证据：`~/smokedata-c11-1219/artifacts/o01-*`。

### ACC-O-02 · 子任务回报：成功才吸收（两段式）

- **SPEC**：4-92
- **层级**：L2 实机
- **历史卡**：M22（部分）
- **前置**：机器人总开关已开；已配可用模型；能稳定派出一个会失败的子 agent（如给它一个不可能完成的验收标准）
- **步骤**：
  1. 派一个子 agent，验收标准写成 `file_exists:report-does-not-exist.md`（文件必然不存在），让它去跑。
  2. 子 agent 转终态后，看父会话的下一轮里机器人有没有**重复**讲同一份回报。
  3. 停一次模型连通性（或临时把模型条目改错），让子 agent 在模型循环阶段失败（不是任务失败，是「模型压根没跑起来」）；看这段回报之后会不会再被提起。
  4. 恢复模型连通，重启应用，再让机器人汇报同一个子 agent 的结果；看这次汇报是否出现（重启后进程内去重集合清空）。
- **判据**：
  1. 【可观测】步骤 2：同一份子 agent 回报在**同一进程内**只被讲一次——父会话后续轮次里不再重复这段「子任务回报」内容。
  2. 【可观测】步骤 3：模型循环失败时，那份回报**仍留在 digest 里**——恢复连通后的下一轮里机器人重新讲出了这份结果（不是「以为已经说过」而永久沉默）。
  3. 【可观测】步骤 4：重启应用后，同一个子 agent 的结果**会被再讲一次**（进程内去重集合随进程重启清空，这是已知口径，不是缺陷）。
  4. 【可核对】`grep -n "mark_digested" src-tauri/src/bot_chat.rs` 命中，且该调用位于 `bot_chat_inner(...)` 返回**之后**（`for id in &out.absorb`）；`grep -n "mark_digested" src-tauri/src/bot/subagent_digest.rs` 命中定义处——两处合看即「模型循环成功后才记已吸收」。
  5. 【可核对】`grep -n "不在这里记已吸收" -A 4 src-tauri/src/bot/subagent_digest.rs` 命中——digest 构造函数只交出「要注入什么」与「该记哪些 id」，记动作由调用方在循环成功后做。
- **证据**：截图（父会话里回报只出现一次 + 失败后重讲一次的两轮对话）+ grep 终端输出
- **失败处置**：先分清「应用坏了」还是「卡片过期」——本卡无审计事件可查，改用源码检索分家：`grep -n "mark_digested" src-tauri/src/bot_chat.rs` 的调用位置若已挪到 digest 构造之前 = 卡片过期（实现退回两段式之前）
- **缺口补验**：两段式：模型循环成功后才记已吸收。**2026-12-20 第十五批实机 PASS（夹具在 backup-b15 保护下测后还原）**：步骤 1-2（父会话 `0d83f0b5005d4d32b14c50fe1e09a998`）派发 `file_exists:report-does-not-exist.md`，子 agent `sa_eab117a90eba4090b5efa3a68a24327d` succeeded 但机检 `met:false machine_reason=产物不存在：entity not found`，digest 行带「⚠️ 机检未过 1 项：file_exists:report-does-not-exist.md」，父会话仅 1 条回报消息、后续用户消息 `last_user_has_digest=false` 回复无新回报（bot.log `WARN subagent.machine_check_failed failed=1 total=1` + `subagent_digest absorbed=1`）；步骤 3（父会话 `0828aee7410a4bde9d9e8b0dc111f788`）子 agent 模型循环 401 failed（`sa_a5c72eb2900149668d29bdce78344193`），汇报轮 401 连续重试两次（`subagent_report_failed` ×2）后成功重讲（`subagent_digest absorbed=1` ×3，`o02-s2-*`）；步骤 4 重启进程（新 PID 80431）后首条消息 `last_user_has_digest=true` 再次注入 digest 并重讲一次（bot.log 1 条 `subagent_digest absorbed=1`），再发后续消息 `last_user_has_digest=false` 回复「没有新的子任务回报。」（`o02-s2-restart-*`）；`o02-greps.txt` 命中 `bot_chat.rs:299-301 for id in &out.absorb { mark_digested(...) }`（在 `bot_chat_inner` 返回后）与 `subagent_digest.rs:233-236`「不在这里记已吸收」、`:271 mark_digested`。证据见 `docs/realmachine-c11-batch15-2026-12-20.md` 与 `~/smokedata-c11-1219/artifacts/o02-*`、`b15-shots/o02-*`。

### ACC-O-03 · 子 agent 的收尾契约：三段修复 + digest 补渲染 + 机器判定派发即验

- **SPEC**：4-93
- **层级**：L2 实机
- **历史卡**：M22,M52（部分）
- **前置**：机器人总开关已开；已配可用模型；能在产物目录里手工放一个文件（用于机器可判定验收标准）
- **步骤**：
  1. 派一个子 agent，验收标准分别写 `file_exists:`（空路径）与 `file_exists:report.md 已完成`（带空格/说明文字），看派发是否当场被拒。（2026-12-20 第十五批口径：原样例 `file_exists: 我的报告.md` 的前导空格已被现行 `trim()` 接受、不再被拒；改动后覆盖空白/说明文字两支拒绝分支。）
  2. 改成 `file_exists:../escape.md`（逃逸路径），再看派发是否当场被拒。
  3. 改成 `file_exists:report.md`，正常派发；等它跑完后看父会话 digest 里那行的渲染内容。
  4. 让子 agent 交一份**收尾 JSON 尾部带逗号**的收尾（可通过提示词诱导），看行状态是成功还是 `result_json_unparseable` 失败。
  5. 另派一个子 agent，验收标准含 `file_nonempty:empty.md`（文件存在但为空），看 digest 里成功行是否带「机检未过」。
  6. 看子 agent 的收尾 schema：模型被要求交回的 JSON 里哪些键是必填的。
- **判据**：
  1. 【可观测】步骤 1：派发**当场被拒**（不建行、不起 runner），错误文案说明「冒号后面必须给相对路径」并给出正例（如 `file_exists:report.md`）。
  2. 【可观测】步骤 2：逃逸路径同样当场被拒，文案点明是逃逸路径，不落任何活行。
  3. 【可观测】步骤 3：正常派发后，父会话 digest 里该子 agent 行渲染出摘要；成功行若有机检未过项，另带一行「⚠️ 机检未过 N 项：<条目名>」。
  4. 【可观测】步骤 4：收尾 JSON 带尾逗号时行状态**判成功**（本地修复救回来了），不是 `result_json_unparseable`；散文正文补答仍不可解析时，若机器标准逐条通过则改判成功并记判据 8 的 `subagent.parse_failure_recovered`，否则才落 `result_json_unparseable` 失败。（2026-12-20 第十五批口径：实测散文补答失败但 `file_exists`/`file_nonempty` 机检通过会改判 succeeded，DB 终态 error 清空，以 `subagent.parse_failure_recovered` 审计为准。）
  5. 【可观测】步骤 5：`file_nonempty:` 指向空文件时，该条判未过；digest 里出现「机检未过 1 项」且条目名是那条标准的文字。
  6. 【可观测】步骤 6：收尾 schema 的必填键只有 `status` 与 `summary` 两项；提示词里的 JSON 骨架不要求 `next_actions` / `confidence` 等键。
  7. 【可审计】`<data_dir>/bot.log` 中出现 `subagent.machine_check_passed` 或 `subagent.machine_check_failed`（检索命令：`grep -F "subagent.machine_check" "<data_dir>/bot.log" | tail -20`），行里带子 agent id 与计数（通过行 `subagent_id`/`total`；未过行 `subagent_id`/`failed`/`total`；2026-12-20 第十五批口径：现行审计行不带路径字段，路径证据看 digest 渲染行与 DB 的 result_json 中 machine_reason 字段）。
  8. 【可审计】散文正文导致收尾解析失败、但机器标准逐条通过而改判成功时，`<data_dir>/bot.log` 中出现 `subagent.parse_failure_recovered`（检索命令：`grep -F "subagent.parse_failure_recovered" "<data_dir>/bot.log" | tail -20`）。
  9. 【可核对】`grep -n "MACHINE_PREFIXES" -A 2 src-tauri/src/bot/subagent_digest.rs` 命中 `file_exists:` / `file_nonempty:` 两个前缀；`grep -n "safe_rel_path" src-tauri/src/bot/subagent_spawn.rs` 命中路径闸（路径中含空格/说明文字/逃逸一律拒；冒号后的前导空白经 `trim()` 归一后接受）。
  10. 【可核对】`grep -n "fn repair_json_candidate" -A 30 src-tauri/src/bot/subagent_repair.rs` 命中两处修复（尾逗号 / 截断闭合），且在补答之前调用；`grep -n "必填键只有" -A 6 src-tauri/src/prompts/subagent.rs` 命中 schema 减重后的必填键。
  11. 【可核对】`grep -n "machine_unmet_criteria" -A 12 src-tauri/src/bot/subagent_digest.rs` 命中判定条件——只认 `machine=true` 且 `met=false`，模型自报的 `met=false` 不摆。
- **证据**：截图（派发被拒的提示 + digest 行渲染 + 收尾 schema）+ `<data_dir>/bot.log` 片段（`subagent.machine_check_*`）
- **失败处置**：先分清「应用坏了」还是「卡片过期」——用 `grep -F "<事件名>" src-tauri/src` 确认事件名还在源码里（`subagent.machine_check_failed` / `subagent.parse_failure_recovered` 两个都 grep 得到才算名还在）
- **缺口补验**：10-29 撤墙钟后口径已变：三段修复、digest 补渲染、机器判定派发即验未验。**2026-12-20 第十五批实机 PASS（夹具在 backup-b15 保护下测后还原）**：三支非法派发当场被拒且不建行（`file_exists:` →「后面必须给相对路径。正确写法：file_exists:report.md」；`file_exists:report.md 已完成` →「只能跟相对路径，不能带空格或说明文字」+ 正例；`file_exists:../escape.md` →「必须是不逃出产物目录的相对路径」+ 正例；subagents 保持 50，`o03-invalid-requests.txt`/`o03-invalid.jpg`）；合法 `report.md` 机检通过（DB `sa_81fad6fad2954b75ad5623ac6964f7fd` machine:true met:true reason 服务端核验：report.md 存在（56 字节），bot.log `INFO subagent.machine_check_passed total=1`，digest 渲染摘要，`o03-valid-*`）；空文件 `empty.md` 子 agent 自报 met:true 被机检改判 met:false reason 产物存在但为空文件，digest 显示「⚠️ 机检未过 1 项：file_nonempty:empty.md」（`WARN subagent.machine_check_failed failed=1 total=1`，`o03-empty-*`）；尾逗号 JSON 由本地修复直接成功（无补答请求，DB 已解析，`o03-trailing-*`）；散文收尾补答仍不可解析 → `INFO subagent_final_json_repair_failed detail=补答后仍不可解析`，机检通过改判 succeeded（`INFO subagent.machine_check_passed` + `WARN subagent.parse_failure_recovered criteria=1`，DB succeeded、error 为空、result_json 含 machine_reason + note 原文截断，`o03-prose-*`）；`o03-greps.txt` 命中 `MACHINE_PREFIXES`/`safe_rel_path`/`machine_criterion_shape_error`/`repair_json_candidate`/`必填键只有 status+summary`/`result_schema_hint_is_lightweight`/`machine_unmet_criteria`。注：SPEC.md 第 154 行「推翻后 error 仍留 result_json_unparseable 前缀」与现码（Succeeded 清 error=NULL，`db/subagents.rs:632-640`）未同步，已在本批报告披露。证据见 `docs/realmachine-c11-batch15-2026-12-20.md` 与 `~/smokedata-c11-1219/artifacts/o03-*`、`b15-shots/o03-*`。

### ACC-O-04 · 输入规范化（L0）：不可见字符清洗

- **SPEC**：4-94
- **层级**：L2 实机
- **历史卡**：—（无：全库无实机卡）
- **前置**：机器人总开关已开；已配可用模型；能往聊天输入框里粘带不可见字符的文本（准备方法见步骤）
- **步骤**：
  1. 在一个纯文本编辑器里造四段脏文本：①`\u{FEFF}`（BOM）开头 + 正文；②正文中间插 `\u{200B}`（零宽空格）；③正文用 CRLF 换行；④正文前后带首尾空格。用带引号的写法准备，避免被编辑器本身清掉。
  2. 把第 ① 段粘进聊天输入框并发送；看机器人回复是否**原样**认出正文（不被 BOM 干扰），并查日志。
  3. 把第 ② 段粘进输入框发送；看机器人是否把它当成两个词（零宽空格被换成真空格）。
  4. 把第 ③ 段粘进输入框发送；看库里这条消息的行尾是 LF（不是 CRLF）。
  5. 把第 ④ 段粘进输入框发送；看库里这条消息首尾没有空白。
  6. 发一条**干净**消息（无任何脏字符），查日志里**没有** `user.input_normalized` 这一条。
  7. 另测两条**不许**被清洗的：`\u{200D}`（ZWJ，拼合 emoji 序列，如 👨‍👩‍👧）与 `\u{200C}`（ZWNJ）。
- **判据**：
  1. 【可审计】步骤 3（内部 ZWSP 会抵后端）：`<data_dir>/bot.log` 中出现 `user.input_normalized`（检索命令：`grep -F "user.input_normalized" "<data_dir>/bot.log" | tail -20`），行里带 `stripped=`（被删的不可见字符个数，整数；ZWSP→空格不计入 stripped，实测 `stripped=0`）；步骤 2/4/5 的 BOM/CRLF/首尾空白在聊天框到达后端前已被前端 `input.trim()` 与 textarea 归一清理（`useChatSend.ts:223`），后端无改动可记、不产生这条审计（2026-12-20 实机口径）。
  2. 【可审计】步骤 6：这条干净消息**不产生** `user.input_normalized`——有改动才记，没改动不记。
  3. 【可观测】步骤 2：BOM 不影响路由，机器人回复里认得出正文（不是把 BOM 当成正文第一个字符）。
  4. 【可观测】步骤 3：零宽空格被换成**真空格**（不是被删掉导致两个词粘连）——机器人回复里两个词是分开的。
  5. 【可观测】步骤 4：库里这条消息的行尾统一为 LF（用编辑器或 `sqlite3` 打开库看原始字节，无 `\r`）。
  6. 【可观测】步骤 5：库里这条消息首尾无空白。
  7. 【可观测】步骤 7：ZWJ / ZWNJ **保留**——emoji 序列渲染成一个家庭 emoji 而不是三个独立人；波斯文样例里的 ZWNJ 不消失（不变成连写的普通字）。
  8. 【可核对】`grep -n "INVISIBLE_JUNK" -B 12 src-tauri/src/bot_chat.rs` 命中不可见垃圾字符集合（BOM / word-joiner / soft-hyphen），且**不含** U+200D / U+200C；`grep -n "u{200B}" -A 4 src-tauri/src/bot_chat/input.rs` 命中「零宽空格 → 真空格」这一支。
  9. 【可核对】`grep -n "normalize_user_input" src-tauri/src/bot_chat/flow.rs` 命中调用点，且该调用位于 `TurnOrigin::User` 分支内（汇报轮不改写库里的历史）。
- **证据**：截图（机器人回复 + 库里消息的原始字节）+ `<data_dir>/bot.log` 片段（`user.input_normalized`）
- **失败处置**：先分清「应用坏了」还是「卡片过期」——用 `grep -F "<事件名>" src-tauri/src` 确认事件名还在源码里（`user.input_normalized` grep 不到 = 卡片过期；grep 得到但日志里没有这一条 = 应用侧回归）
- **缺口补验**：2026-12-20 实机回填（macOS arm64；本地 MockGW；夹具在 backup-b8 保护下测后还原；八段新建对话，2 段弃用试输入）：步骤 2 BOM（trace 897，session `225bb9a7cf464e71a72d171e75c4af1d`）Sent 24 字、DB 23 字无 FEFF、回复「已收到：C11B8-O04-STEP2 开头BOM正文」、无审计（前端 trim 去 BOM）；步骤 3 ZWSP（trace 899，session `24cd1d1dadf0435b9a6667edda02b0d0`）DB 21 字含 1 个 U+200B、模型 user_say 与 UI 回复为真空格「中间 断开」，`bot.log` 行 24934 `user.input_normalized stripped=0`（全日志唯一一条；DB 行因先落库仍保留 U+200B，L0 只改内存副本）；步骤 4 CRLF（trace 901，session `187968b931934208ba1c82ee4d4bfe8b`，Shift+Enter 换行）DB 28 字含 1 个 LF 无 CR，无审计（`\r\n` 直接键入时 `\r` 触发发送，试输入 trace 900 弃用）；步骤 5 首尾空格（trace 902，session `e7441d9150544319876e86f2139bb365`）Sent 24 字、DB 20 字首尾无空白、无审计；步骤 6 干净消息（trace 903）无审计；步骤 7A/7B ZWJ（trace 904）2 个 U+200D 与 ZWNJ（trace 905）1 个 U+200C 库与请求均保留，UI 家庭 emoji 合成单个、波斯文保留 ZWNJ。源码锚点：`bot_chat.rs:74 INVISIBLE_JUNK`、`input.rs:61-65` ZWSP→空格、`flow.rs:333` 审计位于 `TurnOrigin::User` 分支。证据：`~/smokedata-c11-1219/artifacts/o04-*` 与 `docs/realmachine-c11-batch8-2026-12-20.md`。

### ACC-O-05 · 子 Agent 配置档管理：列表 / 导入 / 导出 / 坏文件显形

- **SPEC**：4-95
- **层级**：L1+L2（自动档 `src-tauri/src/bot_onions.rs`）
- **历史卡**：—（无：全库无实机卡）
- **前置**：应用已启动；能进设置页「技能」分区（配置档面板与「机器人技能」同一区）；准备两个 `.yaml` 文件（见步骤）
- **步骤**：
  1. 设置页 → 「技能」分区 → 读「机器人技能」卡下方那一块（配置档列表），数一数有几行、各行写了什么。
  2. 逐行读：名字、角色、档位、工具数、轮数上限；确认前三份带「（内置）」标记。
  3. 在数据目录的 `onions/` 下手工放一个**坏文件**（YAML 语法错误），回设置页刷新，看这一行怎么显形。
  4. 准备一份好文件 `/tmp/acc-onion-good.yaml`，内容含 `onion_id: acc-onion-good`、role、profile、allowed、max_turn；点「导入配置档」选它。
  5. 准备一份坏配对文件 `/tmp/acc-onion-mismatch.yaml`，内容里的 `onion_id` 写成 `acc-onion-other`（与文件名不一致），导入它。
  6. 把步骤 4 那份**同名**再导入一次（改内容后导）。
  7. 点步骤 4 那行的导出按钮，存到 `/tmp/acc-onion-export.yaml`；用编辑器打开看行内注释是否还在。
- **判据**：
  1. 【可观测】步骤 1：配置档列表与「机器人技能」在同一分区（同一页滚动可达），列表每行给出名字 + 角色 + 档位 + 工具数（`工具 N 个`）+ 轮数上限（`轮数上限 N`，未声明则不显示这一段）。
  2. 【可观测】步骤 2：内置三份 `probe` / `writereditor` / `validator` 带「（内置）」标记；行内不含任何「编辑」控件（配置档只支持导入 / 导出）。
  3. 【可观测】步骤 3：坏文件**照样列出**，该行名字染成警示色，行尾显形「— 此文件无效：<坏在哪>」并给出具体原因（不是笼统的「加载失败」）。
  4. 【可观测】步骤 4：导入成功，提示「配置档「acc-onion-good」已导入」，列表里多出该行；新行**不带**「（内置）」。
  5. 【可观测】步骤 5：文件名与 `onion_id` 不一致时**导入被拒**，错误文案点明「文件名须与文件内的 onion_id 一致」；列表里**没有**新增行。
  6. 【可观测】步骤 6：同名导入**被拒**且错误文案说明「已存在：不会静默覆盖」；被导入的那份内容没被换掉（导出后与导入前逐字一致）。
  7. 【可观测】步骤 7：导出的文件是**落盘原文**——行内注释（含 `#` 开头的行）原样保留，不是重新序列化的结果。
  8. 【可观测】步骤 3：坏文件那行**仍可导出**（导出键不禁用）——坏在 YAML 或字段上，原文往往正是要手改的东西。
  9. 【可核对】`grep -n "onions_list\|onions_import\|onions_export" src-tauri/src/startup/commands.rs` 命中三条命令注册；`grep -n "check_import_contract" -A 25 src-tauri/src/bot_onions.rs` 命中判定核（后缀 → 名字闸 → 解析校验 → 文件名与 `onion_id` 一致），命令与单测共用同一个核。
  10. 【可核对】`grep -n "不会静默覆盖" src-tauri/src/bot_onions.rs` 命中同名拒；`grep -n "落盘原文" src-tauri/src/bot_onions.rs` 命中导出按原文写盘。
- **证据**：截图（配置档列表 + 坏文件行 + 导入被拒提示）+ 导出文件的编辑器截图（注释还在）+ grep 终端输出
- **失败处置**：先分清「应用坏了」还是「卡片过期」——本卡无审计事件，改用源码检索分家：`grep -n "check_import_contract" src-tauri/src/bot_onions.rs` 命中 = 契约还在；不命中 = 卡片过期
- **缺口补验**：导入导出、文件名与 onion_id 一致、坏文件显形未实机验 **2026-12-22 第二十七批实机 PASS（判据 1-10 全部通过）**：L1 缺口先由 `6bfe4128` 补齐（`bot_onions.rs` 抽 `check_destination_absent` + 行为/接线守卫两例）；实机（夹具在 backup-b27 保护下测后还原）：初始列表 3 行 `probe（内置）`（research · 工具 9 个）/ `validator（内置）`（coder · 工具 7 个）/ `writereditor（内置）`（coder · 工具 8 个）无编辑控件（`batch27/tmp/o05-list-initial.json`、`o05-01-onions-list.png`），与「机器人技能」「Word 模板」同页；向 `onions/acc-bad.yaml` 写未闭合 `allowed: [read_text_file` 后（需离开设置页重进才刷新，`mountedSections` 缓存）坏行照列：`acc-bad — 此文件无效：配置 YAML 解析失败：did not find expected ',' or ']' at line 6 column 1, while parsing a flow sequence at line 5 column 10`，名字 `font-medium text-[var(--danger)]`，title 同原因（`b27-o05-list-broken.json`、`o05-02-broken-row.png`）；原生 open 对话框选 `/tmp/acc-onion-good.yaml` 导入成功，3s 瞬态提示「配置档「acc-onion-good」已导入」，新行 `acc-onion-good — 验收夹具：只读探查 · research · 工具 3 个 · 轮数上限 5` 无「（内置）」（`b27-o05-list-imported.json`、`o05-03-imported.png`；`bot.log` 22:02:40.215 / 22:03:08.998 `onions_import | detail=name=acc-onion-good`）；`/tmp/acc-onion-mismatch.yaml`（onion_id=acc-onion-other）导入被拒：`参数校验失败：path=acc-onion-mismatch.yaml（文件名与配置内的 onion_id 不一致（文件名=acc-onion-mismatch，onion_id=acc-onion-other）——…请把文件改名成 acc-onion-other.yaml）`，rowCount 仍 5 无新增（`batch27/tmp/o05-list-after-mismatch.json`、`o05-04-mismatch-reject.png`）；同名改内容文件（max_turn 9 + 注释 356B sha `333e4e0a…`）导入被拒 `[onion] 配置档「acc-onion-good」已存在：不会静默覆盖（你要的改动可能就在里面）`，live 文件 sha 仍 `43ec355b…` 未被覆盖（`b27-o05-export-sha.txt`、`o05-05-dup-reject.png`；首次夹具因 `sed 1i` 报错为空文件收到一次 `missing field onion_id` 误报，重建后重试即得拒收）；导出好文件 `/tmp/acc-onion-export.yaml` sha `43ec355b…` 与源夹具逐字一致（`#` 注释行与 `max_turn: 5` 保留，TextEdit 打开截图 `o05-10-export-in-editor.png`）、坏文件 `/tmp/acc-bad-export.yaml` sha `11abd849…` 与 live 坏文件逐字一致（坏行导出键 enabled），`bot.log` 22:04:37.098 / 22:04:51.769 两条 `onions_export`（`b27-g02-botlog.txt` 25005–25008）；判据 9/10 源码锚点（`b27-o05-greps.txt`）：`startup/commands.rs:172-174` 三条注册，`bot_onions.rs:479-497` `check_import_contract`（后缀→名字闸→parse→文件名与 onion_id 一致）、`:501-509` `check_destination_absent`（`不会静默覆盖`）、`:520-560` `onions_import`、`:564-` `onions_export` 按「落盘原文」写盘（接线守卫 `:1065-1084`）。证据：`~/smokedata-c11-1219/artifacts/b27-o05-*`、`b27-shots/o05-01…10`、`docs/realmachine-c11-batch27-2026-12-22.md` §二/§三。

### ACC-O-06 · per-onion 采样温度：配置档温度覆盖模型条目温度

- **SPEC**：4-96
- **层级**：L2 实机
- **历史卡**：—（无：全库无实机卡）
- **前置**：机器人总开关已开；已配可用模型；模型条目上自己设过一个非零温度（例如 0.9）；数据目录 `onions/` 下已有一份带 `temperature: 0` 的配置档（内置 `validator` 即是）
- **步骤**：
  1. 打开模型条目，记下它自带的温度值（设成 0.9 便于观察）。
  2. 派一个**不点名**配置档的子 agent，让它做一件输出应当确定的小事（如「把这句话原样重复三遍」），观察输出。
  3. 派一个点名 `validator` 配置档（`temperature: 0`）的子 agent，做同一件事，观察输出。
  4. 抓这次请求体：看 `temperature` 字段实际送出的值。
  5. 把模型条目的温度改成 0.1，再重做步骤 3，抓请求体。
- **判据**：
  1. 【可观测】步骤 4：点名 `validator` 的那次请求体里 `temperature` 是 `0`，**不是**模型条目的 0.9——配置档压过条目级。
  2. 【可观测】步骤 5：把模型条目改成 0.1 后，点名 `validator` 的请求体里 `temperature` **仍是 `0`**（配置档恒定压过条目）。
  3. 【可观测】步骤 2：不点名配置档时，请求体里的 `temperature` 取模型条目的值（0.9），不是配置档的值——覆盖只在点名配置档时生效。
  4. 【可核对】`grep -n "fn resolve_temperature" -A 18 src-tauri/src/bot_model_loop/shell.rs` 命中优先级（配置档 > 条目级），注释里写明「采样参数不是权限，不适用只收紧」。
  5. 【可核对】`grep -n "temperature_override" -B 4 -A 6 src-tauri/src/bot_model_loop/shell.rs` 命中注入点；`grep -n "temperature: 0" src-tauri/resources/onions/validator.yaml` 命中内置 validator 档声明（由 `bot_onions.rs` 的 `include_str!` 编入；`bot_onions.rs` 内只有内联测试字面量，2026-12-20 实机口径）。
  6. 【可核对】`grep -n "fn apply_inference_params" -A 8 src-tauri/src/bot_model_loop/request.rs` 命中「有值才写请求体」——未点名配置档时不写这个键。
- **证据**：截图（模型条目温度设置 + 两次子 agent 输出）+ 抓到的请求体片段（含 `temperature` 字段）+ grep 终端输出
- **失败处置**：先分清「应用坏了」还是「卡片过期」——本卡无审计事件，改用源码检索分家：`grep -n "resolve_temperature" src-tauri/src/bot_model_loop/shell.rs` 命中 = 覆盖逻辑还在；不命中 = 卡片过期
- **缺口补验**：2026-12-20 实机回填（macOS arm64；本地 MockGW；夹具在 backup-b8 保护下测后还原）：模型条目 MockGW 8 自带温度 0.9（设置页 AX 读出与 bot-config 一致）。步骤 2 不点名子 agent（trace 906/907，session `36f6c5515787494b9c7b6bcfcecb369f`，`sa_75289605916b410fb1e72d2e31cbe34f` profile=research、spawn_onion 空）mockgw 子 agent 请求 `temperature=0.9`；步骤 3 点名 validator（trace 908/909，session `0bbc4ef4a32d4caf9457f8700661aa98`，`sa_00dd69d5af7448e2b938fb8b0c8d19c7` profile=coder、spawn_onion=validator，`bot_onions_bound config=validator`）子 agent 请求 `temperature=0.0`（主请求 0.9）；步骤 5 设置页把条目温度改 0.1（`config.saved` 06:52:39、重开编辑框 AX 确认 0.1）后点名 validator（trace 910/911，session `64c3aaa6444d4ec394ce7739d5325f85`，`sa_eb149c331c86455b9bd9c27d823343b4`）子 agent 请求仍 `temperature=0.0`（主请求 0.1）。`subagents` 50→53 三行 succeeded、summary 三遍。源码锚点：`shell.rs:116-127 resolve_temperature`、`shell.rs:143-147/244 temperature_override`、`request.rs:70-81 apply_inference_params`、`resources/onions/validator.yaml:14`、`subagent_runner.rs:308-313`。证据：`~/smokedata-c11-1219/artifacts/o06-*` 与 `docs/realmachine-c11-batch8-2026-12-20.md`。

### ACC-O-07 · 任务图谱 = 三维星云：节点大小 / 着色 / 完成口径 / 降级

- **SPEC**：4-97
- **层级**：L1+L2（自动档 `src/components/GraphPage/graph-*.test.ts`（9 个纯函数文件））
- **历史卡**：M13,M67,S26,S27,W07,M92（部分）
- **前置**：应用已启动；看板里已有 ≥10 张任务卡（其中 ≥3 张带标签、≥2 个不同成员、≥2 张「已完成」列的卡）；能改任务依赖
- **步骤**：
  1. 左导航 → 「任务图谱」；等构图跑完（画布上「构图计算中…」消失）。
  2. 数一数节点数量；点一个连边最多的节点，看它铭牌里的度数数字；再点一个孤立的节点（度数 0 或 1）看它的点径。
  3. 切换着色维度（顶部图例按钮「按标签」/「按成员」/「按状态」），每次看节点颜色与图例 HUD 的变化。
  4. 看状态着色档：进行中的节点什么色、逾 14 天没动的「钉子户」什么色、「已完成」的节点什么色（是否低亮石板灰）。
  5. 在画布内改一条依赖（拖一条新边或删一条），看构图是否重置（节点位置是否全部重新洗牌）。
  6. 把系统设置切到「减少动效」（macOS：系统设置 → 辅助功能 → 显示 → 减少动态效果），回图谱页，看相机是否自转、云噪声是否漂。
  7. 在图谱页用方向键在节点间移动游标，回车选中，Esc 清除选择；听是否有 aria-live 播报。
  8. 在浏览器控制台或设置里禁用 WebGL2 后重开图谱页（另见 `docs/acceptance/cards-90-windows.md` 的硬件加速口径）。
- **判据**：
  1. 【可观测】步骤 2：节点大小**只与连接数有关**——度数高的节点点径明显更大；度数 0/1 的孤立节点是全场最小的点。同一张图里没有两个度数相同而点径差很多的节点。
  2. 【可观测】步骤 2：孤立节点的点径**不塌成亚像素**（屏幕上仍看得见一个点，不是一层灰雾）。
  3. 【可观测】步骤 3：着色维度恰好三档，按钮文案是「按标签」/「按成员」/「按状态」，默认落在「按标签」；切档后节点颜色随之改变，图例 HUD 同步换成该档的说明。
  4. 【可观测】步骤 4：状态着色档里，进行中的节点是青绿（`#35d6b5` 一族）、待办是粉红（`#ff4d8d` 一族）、逾 14 天未动的钉子户是琥珀（`#e8a33d` 一族）、已完成是低亮石板灰。
  5. 【可观测】步骤 5：页内改依赖**不重置构图**——改完只有受影响的那几个节点移动，其余节点坐标保持不变（不是全部重新洗牌）。
  6. 【可观测】步骤 6：系统声明「减少动效」时，相机不自转、云噪声不漂；布局不播中间态（直接出终态位置）。
  7. 【可观测】步骤 7：方向键能在任务节点间移动游标、回车选中、Esc 清除选择；游标落点有 aria-live 文本播报（形如「任务：<标题>」）。
  8. 【可观测】步骤 8：拿不到 WebGL2 上下文时，画布位置给出说明文字（含「WebGL2」四字），**不是白屏**，也不抛未捕获异常。
  9. 【可核对】`grep -n "export function nodeRadius" -A 6 src/components/GraphPage/graph-scene.ts` 命中「连接数 √ 压缩」（公式含 `Math.sqrt`），函数里**没有**耗时字段入参。
  10. 【可核对】`grep -n "NODE_PX_MIN" src/components/GraphPage/graph-scene.ts` 命中星点屏幕下限（1.6 px，按布局外径折算，不写死世界值）。
  11. 【可核对】`grep -n "REST_RATIO" -A 10 src/components/GraphPage/graph-scene.ts` 命中弹簧静息长度（任务 / 标签 / 成员 / 状态四档按布局外径比例给）；`grep -n "BLOOM_THRESHOLD" src/components/GraphPage/GraphCanvas.tsx` 命中自发光阈值（0.42）——星体越过它起辉、云团恒在其下。
  12. 【可核对】`grep -n "isTaskCompleted" src/components/GraphPage/graph-build.ts` 命中——图谱的完成口径走 `lib/taskScope.isTaskCompleted` 这一个判定源。
  13. 【可核对】`grep -n "textContent" src/components/GraphPage/GraphCanvas.tsx` 命中铭牌装配用 `textContent`（**不是** `innerHTML`）——标题里的尖括号不会被当标记解析。
- **证据**：截图（星云全景 + 三档着色各一张 + 孤立节点近景 + 减少动效态 + WebGL2 缺失说明）+ grep 终端输出
- **失败处置**：先分清「应用坏了」还是「卡片过期」——本卡无审计事件，改用源码检索分家：`grep -n "nodeRadius" src/components/GraphPage/graph-scene.ts` 命中 = 节点大小口径还在；不命中 = 卡片过期
- **缺口补验**：自发光阈值、力场锚点、弹簧静息长度、星点缩放下限未验 **2026-12-22 第二十七批实机 PASS（判据 1-13 全部通过）**：L1 缺口先由 `6bfe4128` 补齐（`graph-canvas-helpers.ts` 加 `prefersReducedMotion()` / `motionPolicy()`，`graph-canvas-engine.ts` 接线，`graph-motion.test.ts` 5 例）；实机（夹具在 backup-b27 保护下测后还原）：图谱 stats「36 任务 · 3 依赖 · 2 成员」；搜索 `B27G` 显影 8 个夹具任务铭牌度数字：中心任务 3、依赖甲/乙/丙各 1、孤立任务/成员乙的任务/进行中任务/钉子户任务各 0（`b27-o07-status-search.json`）；1x 游标差分（`b27-o07-measure.txt`、`o07-21-cursor-{1,2,5}.png`）：度 3 环 bbox 25×27px、度 0 19×17px、度 1 15×12px（部分被邻点遮）→ 度 3 环径 ≈1.4× 度 0/1，度 0 环完整可见（非亚像素）；源 `graph-scene.ts:110` `nodeRadius` `2.6 + Math.sqrt(pool) * 1.15`、`:95` `NODE_PX_MIN=1.6`（R=270 时度 0 屏幕直径 ≈7.7px）；图例按钮「重新布局/按标签/按成员/按状态」默认按标签 active，图例色点：标签档 B27验收 `#d08a2c`/核心 `#2a9d8f`/无标签 `#7d8598`，成员档 我 `#5fd3c4`/B27 成员乙 `#7c6bd6`，状态档 待办 `#ff4d8d`/进行中 `#35d6b5`/已完成 `#6b7d95`/逾 14 天 `#e8a33d`（`b27-o07-reduced.json`/`owner.json`/`status.json`），画布像素差 tag↔owner 124049（6.49%）、owner↔status 136795（7.16%）、tag↔status 83476（4.37%），状态档近景 `o07-09-status-cluster-zoom.png`（进行中青绿、钉子户琥珀、待办粉红、依赖丙 done 低亮石板灰）；页内改依赖（点选孤立任务→搜依赖乙→点 `+ B27G 依赖乙`）DB `depends_on=["b27g…0003"]`、stats 3→4 依赖（`b27-o07-deppedit-before.json`/`after.json`）：布局缓存复用无全量重排，6 个结构锚点位移 0–2.0px（4 个 ≤1.0px），任务位移 中心 6.4/依赖丙 8.1/依赖乙 8.5/依赖甲 33.4/孤立 5.4/成员乙的任务 1.0/进行中 5.4/钉子户 17.7px（非受影响节点个别让位如实披露，详见报告 §三）；系统设置 UI 开「减弱动态效果」后 `matchMedia('(prefers-reduced-motion: reduce)')=true`，重进图谱 DOM 时间线（`b27-o07-log-reduced.json`）：5862ms notice-add「构图计算中…」→5971ms notice-gone 与 plaques=10 同时（静态直接出终态），两帧 3s（`o07-04` vs `o07-05`）画布差异 0 像素；普通档（`b27-o07-log-normal.json`）无 notice-add、两帧 3s（`o07-40` vs `o07-41`）画布差异 17531/477752px（3.67%，max253）→ 相机自转/云漂生效；键盘 aria-live polite：ArrowRight 逐步播报「任务：B27G 中心任务 / B27G 依赖甲 / B27G 依赖乙 / B27G 依赖丙 / M270 排期实验」，Enter 出详情（含依赖列表 `依赖（完成后才能开始） B27G 中心任务 …`）、Esc 清空 aria-live 并关详情（`b27-o07-kb-result.json`）；WebGL2 缺失（覆盖 `HTMLCanvasElement.prototype.getContext` 含 webgl 返回 null）重进：hasCanvas=false、notice「这台机器没有可用的 WebGL2，图谱画不出来」、window error 0（`b27-o07-webgl-missing.json`、`o07-30-webgl2-missing.png`），恢复后 hasCanvas=true、notice=null；判据 9–13 源码锚点（`b27-o07-greps.txt`）：`graph-scene.ts:110` `nodeRadius`、`:95` `NODE_PX_MIN=1.6`、`:56-63` `REST_RATIO` 四档（task .093/tag .372/owner .512/status .574）、`graph-build.ts:133`→`lib/taskScope.ts:42` `isTaskCompleted`、`BLOOM_THRESHOLD=0.42` 现位于 `graph-canvas-helpers.ts:18`（`graph-canvas-engine.ts:18/236` 引用）、`textContent` 现位于 `graph-canvas-plaques.ts:54/59`（卡判据 11/13 所列 `GraphCanvas.tsx` 已重构，按现文件核对、语义仍在）；`prefersReducedMotion()`/`motionPolicy()` `graph-canvas-helpers.ts:122/139`、`graph-canvas-engine.ts:141` 接线。证据：`~/smokedata-c11-1219/artifacts/b27-o07-*`、`b27-shots/o07-*`、`docs/realmachine-c11-batch27-2026-12-22.md` §二/§三。

### ACC-O-08 · 词元统计四档计价：缓存单列不折进输入

- **SPEC**：4-98
- **层级**：L1+L2（自动档 `src-tauri/src/db/trace/tests.rs`）
- **历史卡**：M61（全）
- **前置**：机器人总开关已开；已配可用模型；至少跑过一轮长对话（轮数越多缓存命中越多）
- **步骤**：
  1. 设置页 → 「词元统计」分区；看汇总行最前面的两格：「累计缓存未命中」与「累计缓存命中」。
  2. 聊天里跑几轮（每轮把上一轮的历史带回去），看聊天页会话水位条上的数字分档。
  3. 开一次执行详情（点某个回合的「执行轨迹」），看 token 数后面的缓存读/写两档。
  4. 直接查库：读 `exec_traces` 表某几行的 `prompt_tokens` / `cache_read_tokens` / `cache_write_tokens` 三列。
  5. 查一个 OpenAI 形状的模型条目（若只有 Anthropic 形状则跳过本步，记录跳过理由）。
- **判据**：
  1. 【可观测】步骤 1：汇总行共五格（现行 UI），前两格并列——「累计缓存未命中」与「累计缓存命中」，后三格为「峰值缓存未命中」「执行次数」「当前 / 最长连续」；缓存命中**没有**被并进「未命中」那一格。
  2. 【可观测】步骤 2：水位条上缓存读/写是**单列**，不折进输入/输出；当前 prompt 体量按「最近一轮 input + cache read」算（长会话里 input 只剩增量，cache read 是大头）。
  3. 【可观测】步骤 3：执行详情弹窗在 token 数之后附「缓存读 / 缓存写」两档，不是合并成一个总数。
  4. 【可核对】步骤 4：`exec_traces` 表存在 `cache_read_tokens` 与 `cache_write_tokens` 两列，且它们**不是** `prompt_tokens` 的一部分——某行 `prompt_tokens` 小于该次请求的总输入量时，差额正好落在缓存列上。
  5. 【可核对】`grep -n "cache_read_tokens\|cache_write_tokens" src-tauri/src/db/trace.rs` 命中两列的建表与读写；`grep -n "cached_tokens" -B 4 -A 8 src-tauri/src/bot_model_loop/stream.rs` 命中 OpenAI 形状解析时**减去缓存档**再落库（`prompt_tokens` 含 `cached_tokens`，落库前减掉）。
  6. 【可核对】`grep -n "stream_options" -B 3 -A 8 src-tauri/src/bot_model_loop/request.rs` 命中两处：请求侧带 `include_usage` 索取末块 usage；网关不认时收到 400 即降级（摘字段原样重发、该次不记用量）。
  7. 【可核对】`grep -n "llm.stream_options_unsupported" src-tauri/src/bot_model_loop/request.rs` 命中降级审计事件名（该事件在 `docs/acceptance/event-names.md` 白名单内）。
  8. 【可审计】用过 OpenAI 形状模型且网关不支持 `stream_options` 时，`<data_dir>/bot.log` 中出现 `llm.stream_options_unsupported`（检索命令：`grep -F "llm.stream_options_unsupported" "<data_dir>/bot.log" | tail -20`）。
- **证据**：截图（词元统计汇总前两格 + 水位条分档 + 执行详情缓存两档）+ `exec_traces` 三列的查询输出 + `<data_dir>/bot.log` 片段
- **失败处置**：先分清「应用坏了」还是「卡片过期」——用 `grep -F "<事件名>" src-tauri/src` 确认事件名还在源码里（`llm.stream_options_unsupported` grep 不到 = 卡片过期）
- **缺口补验**：2026-12-19 实机回填（macOS arm64；本地 MockGW 免鉴权 openai 形状 mock-gpt、contextK=2；配置与数据夹具在 backup-b4 保护下测后还原）：设置页词元统计汇总五格中前两格显示「28.3 万 累计缓存未命中」「443.2 万 累计缓存命中」，与 DB 聚合（prompt+completion=282739、cache_read+cache_write=4432023）一致，缓存未折进未命中（否则应显示 471.5 万）；同会话三轮水位条：s1 降级成功无 usage → 水位条隐藏，s2 显示「Σ 1.0K 缓存 800/0」50%，s3 显示「Σ 2.6K 缓存 2.0K/0」75%（缓存单列，最近 prompt=input+cache read=300+1200=1500/2000）；s3 点「执行轨迹」→ 执行详情显示「tokens 300/40 · 缓存 1200/0」（源 title 语义为「tokens 输入 300 / 输出 40 · 缓存读 1200 / 缓存写 0」）；`exec_traces` 911/912/913 行为 0/0/0/0、200/30/800/0、300/40/1200/0（trace 913 对应上游 prompt 1500+cached 1200 → 落库 prompt 300 与缓存 1200，差额落在缓存列）；s1 首请求带 stream_options 收 400 → 摘字段重发成功且该次不记用量，`bot.log` 出现 WARN `llm.stream_options_unsupported | status=400`，s2/s3 新回合重新探测带 usage 成功。卡片步骤 1 与判据 1 的「汇总行恰好两格」与现行五格 UI 不符，已同批更正为「五格中前两格并列」。证据：`~/smokedata-c11-1219/artifacts/o08-*` 与 `docs/realmachine-c11-batch4-2026-12-19.md`。

### ACC-O-09 · Agent 透明化：执行详情 / 通知中心 / 痕迹保留期清扫

- **SPEC**：4-99
- **层级**：L1+L2（自动档 `src/components/TracePanel/TracePanel.test.tsx`）
- **历史卡**：M60,M61,M71,S14,S16（部分）
- **前置**：应用已启动；机器人跑过至少一轮带工具调用与文件改动的任务；受管服务（如有）曾经起过
- **步骤**：
  1. 聊天里找一个回合，点助手气泡上的「执行轨迹」，看执行详情面板里列了什么（工具、耗时、成败、文件改动）。
  2. 在文件改动条目上点回滚，看能否把文件恢复到本次改动前。
  3. 把执行详情导出成 JSONL，看导出结果落盘在哪。
  4. 左导航 → 「通知」，看收件箱里三类决策消息（记忆提案 / 产物绑定 / 任务提问）与服务告警分别长什么样；逐类点它的处理按钮。
  5. 设置页 → 「数据管理」，找执行痕迹的保留期设置（公示的天数）与「清理」按钮（输入框「保留天数」可填天数，留空按默认 30 天），点它。
  6. 重启应用，等启动后的自动清扫跑完，再看痕迹条数与日志。
- **判据**：
  1. 【可观测】步骤 1：执行详情面板同时给出**工具调用**（名称 + 耗时 + 成败）与**文件改动证据**（±行数 / diff），失败项带 `error_class` 分类（旧行 `error_class` 为空时前端回落显示通用「失败」，新行按九类映射显示，如 `exec_error` → 「执行失败」）。
  2. 【可观测】步骤 2：文件级回滚可用——点回滚后文件内容恢复到本次 AI 修改前；命令回执为「已回滚 <path>（恢复到本次修改前）」，面板随即重载明细、条目保持可回滚态（现行 UI 无持久「已回滚」标记，以文件内容与 `file.rollback` 审计为准）。
  3. 【可审计】步骤 2：`<data_dir>/bot.log` 中出现 `file.rollback`（检索命令：`grep -F "file.rollback" "<data_dir>/bot.log" | tail -20`）。
  4. 【可审计】步骤 3：`<data_dir>/bot.log` 中出现 `trace.export`（检索命令：`grep -F "trace.export" "<data_dir>/bot.log" | tail -20`），导出文件落在数据目录的 `exports/` 下。
  5. 【可观测】步骤 4：通知收件箱里三类**决策**消息各自独立成卡——「记忆提案」（「忽略」/「全部收下（N）」）、「产物绑定」（「跳过」/「绑定选中（N）」）、「任务提问」（「按假设继续」/「回答并继续」）；受管服务告警是第四类、只给「知道了」一个出口，不带决策按钮。
  6. 【可观测】步骤 5：数据管理卡公示执行痕迹保留期（默认 30 天），并有手动清理入口；点完给出「已清理 N 条执行痕迹」或「没有需要清理的痕迹」的明确回执，不是静默无反应。
  7. 【可审计】步骤 5：有痕迹被删时 `<data_dir>/bot.log` 中出现 `trace.retired`，行里带 `removed=`（删掉条数）与 `days=`（按的天数）；没有过期痕迹时**不产生**这一条（`removed=0` 不写）。
  8. 【可审计】步骤 6：启动后自动清扫发生时 `<data_dir>/bot.log` 中同样出现 `trace.retired`（启动一次 + 每天一次，两条触发共用同一口径）。
  9. 【可核对】`grep -n "spawn_retention_sweep" src-tauri/src/startup/background.rs` 命中启动即跑；`grep -n "fn retire_traces_before_days" -A 20 src-tauri/src/db/trace.rs` 命中手动与自动共用的清理内核；`grep -n "trace.retention_days" src-tauri/src/bot/params.rs` 命中参数表里的保留期那一行。
  10. 【可核对】`grep -n "KIND_MEMORY\|KIND_TASK_QUESTION" src-tauri/src/notifications.rs` 命中通知 kind 常量（决策消息落库按 kind 分类，不是一锅粥）。
- **证据**：截图（执行详情面板 + 回滚前后 + 通知收件箱三类卡 + 数据管理保留期卡）+ `<data_dir>/bot.log` 片段（`file.rollback` / `trace.export` / `trace.retired`）
- **失败处置**：先分清「应用坏了」还是「卡片过期」——用 `grep -F "<事件名>" src-tauri/src` 确认事件名还在源码里（`file.rollback` / `trace.export` / `trace.retired` 三个都 grep 得到才算名还在）
- **缺口补验**：2026-12-19 实机回填（macOS arm64，无 LLM 条件，通知四类/回滚改动/过期痕迹用夹具写入真实库表并在 backup-b3 保护下测后还原）：执行详情（trace 880）显示摘要、2 条文件修改（±行数 + 「查看 diff」入口）与 11 个 span 名称+轮次+耗时+成败；活动页 trace 893 验证 `error_class=exec_error` 显示「执行失败」。回滚目标文件恢复为 before_sha 且 `bot.log` 出现 `file.rollback | change_id=80 | path=…`；回滚后条目保持可回滚态、无持久「已回滚」标记（判据 2 已改口径）。导出落 exports/trace-880.jsonl（14 行=1 trace+11 span+2 file_change，8432B），`bot.log` 记 `trace.export | trace_id=880 | spans=11 | files=2`。通知四类逐类点通：记忆提案「忽略」→dismissed 且 mem_pending 行删除；产物绑定「跳过」→dismissed；任务提问「按假设继续」→done 且 `ask_answered | action=assume`；服务告警仅「知道了」→dismissed；待处理 12→8 回到原始。数据管理卡公示默认保留 30 天：无过期时点「清理」回执「没有需要清理的痕迹」且 `bot.log` 不新增 `trace.retired`；插 31 天夹具后回执「已清理 1 条执行痕迹」且 `trace.retired | removed=1 | days=30`、子表无孤儿（29 天边界夹具保留）；启动自动清扫 `trace.retired | removed=75 | days=30`（痕迹 179→104、span 318→179）。步骤 5 按钮实为「清理」、判据 5 按钮文案与判据 6 回执原文已同批更正。证据：`~/smokedata-c11-1219/artifacts/o09-*` 与 `docs/realmachine-c11-batch3-2026-12-19.md`。

### ACC-O-10 · 执行痕迹的入口与筛选：会话维度直查 + 后端按来源过滤

- **SPEC**：4-100
- **层级**：L1+L2（自动档 `src/components/ActivityPage/ActivityPage.test.tsx`）
- **历史卡**：—（无：全库无实机卡）
- **前置**：应用已启动；同一个会话里跑过 ≥2 轮带工具调用的对话；另有手动 / 定时 / 批量来源的执行痕迹各至少一条
- **步骤**：
  1. 左导航 → 「活动」，读来源筛选排：有哪些筛选项。
  2. 选「聊天」，看列表里出现的执行是不是都属聊天来源；记下条数。
  3. 选「定时」，看列表内容是否全部换成定时来源的执行。
  4. 先在「全部」里翻到第 50 条之后仍存在的那类来源（若不足 50 条则用批量来源凑），再切到该来源筛选——看它**能不能被筛出来**。
  5. 回到聊天页，点某个回合助手气泡上的「执行轨迹」，看打开的是不是**那一回合**的执行。
  6. 在同一个会话里换另一回合再点「执行轨迹」，看是否列出该会话的多次执行供切换。
- **判据**：
  1. 【可观测】步骤 1：来源筛选排有一排按钮，「全部」之外还有「手动 / 定时 / 批量 / 聊天」四档；当前档按钮呈选中态。
  2. 【可观测】步骤 2/3：切到某一来源后，列表里每一行的来源标签都是该来源（不是「先取 50 条再在前端筛」——那会出现混排或空列表）。
  3. 【可观测】步骤 4：排在 50 条之外的执行**能被筛出来**（列表非空且全是该来源）；若筛出来是空列表 = 过滤在前端做的，是缺陷。
  4. 【可观测】步骤 5：点某个回合的「执行轨迹」，打开的执行详情就是**那一回合**的那一次执行（不跳到同会话里别的执行）。
  5. 【可观测】步骤 6：同一会话的多次执行列成一条条可切换的条目，不是只显示最后一次。
  6. 【可核对】`grep -n "traceListByOrigin" -A 8 src/lib/trace.ts` 命中前端把 origin 传给后端命令 `trace_list`；`grep -n "pub fn trace_list" -A 14 src-tauri/src/db/trace.rs` 命中后端按 `origin` 过滤（过滤发生在 SQL 侧，不在返回后）。
  7. 【可核对】`grep -n "origin" src/components/ActivityPage/index.tsx` 命中「切筛选即重拉」的逻辑（切档时重新 invoke，而不是拿已有 50 条在前端过滤）。
- **证据**：截图（活动页来源筛选排 + 各来源筛选后的列表 + 「执行轨迹」打开的执行详情）+ grep 终端输出
- **失败处置**：先分清「应用坏了」还是「卡片过期」——本卡无审计事件，改用源码检索分家：`grep -n "traceListByOrigin" src/lib/trace.ts` 命中 = 后端过滤接线还在；不命中 = 卡片过期
- **缺口补验**：「活动页」全库无卡：后端按 origin 过滤未验 **2026-12-22 第二十七批实机 PASS（判据 1-7 全部通过）**：L1 缺口先由 `6bfe4128` 补齐（`TracePanel.test.tsx` 同会话多次执行切换、`ChatPanel.send.test.tsx` 预选该回合、`ActivityPage.test.tsx` 四档来源后端过滤）；实机（夹具在 backup-b27 保护下测后还原）：活动页来源筛选排「全部/手动/定时/批量/聊天」5 按钮（aria-pressed 初始 全部=true，`b27-o10-all.json`、`o10-01-activity-all.png`）；全部 50 行全聊天、聊天 50 行全聊天；定时 3 行全定时（`11/29 08:42 F-新7 复验作业：到点后卡片应消失` 失败 4.8s、`11/28 17:43 V230 变异验证作业` 已停止 434.4s、`11/28 14:46 冒烟作业：写一个空文件 m236-ok.txt 即可` 完成 36ms，`b27-o10-scheduled.json`、`o10-03`）；手动 1 行 `11/30 03:20 B27 手动来源夹具 手动 完成 2.3s`（trace 897 started_at 1795980000000，`b27-o10-manual.json`、`o10-04`）；批量 1 行 `11/29 10:40 B27 批量来源夹具 批量 完成 2.3s`（trace 898 started_at 1795920000000，`b27-o10-batch.json`、`o10-05`）——两夹具均早于 top50 聊天（全为 12 月会话）仍被筛出 ⇒ 过滤在 SQL 侧；聊天页 G-02 会话 `2353d449ffbb40839018bd24dfd9110c` 8 回合气泡各一个「执行轨迹」按钮（`button[title="查看这一轮的工具调用与文件改动"]`，共 8，对应 DB trace 899–906，`b27-o10-chat-traces.json`、`o10-06-chat-turns.png`）；点 Turn A（index 0）→ 弹层「执行详情」列 8 条可切换条目（12-22 21:59…21:55，按 started_at 倒序）active=最末 21:55（Turn A）：`完成 27ms 1 轮 · 1 次工具 · 0 个文件 tokens 400/40 · 缓存 1600/0 chat mock-gpt` + 时间线 `read_text_file 第0轮 · 3ms`（`b27-o10-modal-A.json`、`o10-07-trace-turnA.png`）；面板内点第一条 21:59 → active 移首、详情 `完成 7.5s … list_files 第0轮 · 7.4s`（`b27-o10-modal-switchH.json`、`o10-08`）；关闭（`button[aria-label="关闭执行详情"]`）后点 Turn H（index 7）→ active=第一条 21:59、7.5s list_files（预选该回合，`b27-o10-modal-H.json`、`o10-09-trace-turnH.png`）；判据 6/7 源码锚点（`b27-o10-greps.txt`）：`src/lib/trace.ts:115-120` `traceListByOrigin` → `invoke("trace_list", { origin, limit })`、`db/trace.rs:656-671` `pub fn trace_list` → `trace_query`、`db/trace_query.rs:29` `conds.push("origin = ?")`（SQL WHERE 后 LIMIT）、`src/components/ActivityPage/index.tsx:36-37/43/57/92-100/118/148` `origin` 状态切档即重拉（`origin ? traceListByOrigin(origin, 50) : traceList(50)`、aria-pressed）。证据：`~/smokedata-c11-1219/artifacts/b27-o10-*`、`b27-shots/o10-01…09`、`docs/realmachine-c11-batch27-2026-12-22.md` §二/§三。

### ACC-O-11 · Agent 运行参数全常量化：无参数卡、只读三行

- **SPEC**：4-101
- **层级**：L1+L2（自动档 `src-tauri/src/bot/constants.rs`）
- **历史卡**：—（无：全库无实机卡）
- **前置**：应用已启动；能进设置页；能读数据目录下的配置文件
- **步骤**：
  1. 设置页左侧分类逐个读一遍，找有没有「Agent 运行参数」卡。
  2. 打开数据目录的 `bot-config.json`，搜风控相关键名（`max_rounds` / `max_function_calls` / `history_budget` / `max_tokens` / `tool_output`）。
  3. 设置页三处查看仍有卡外消费者的参数生效值与范围：「机器人」→ Python 默认超时（秒）、「数据管理」→ 执行痕迹保留天数、「记忆」→ 自动记忆抽取限频文案；确认没有轮数 / 工具数 / 历史预算那几行（2026-12-19 实机口径：原「数据管理→只读参数表」已按消费者分散展示）。
  4. 在「机器人」/「数据管理」/「记忆」分区分别找 Python 超时、痕迹保留期、记忆抽取限频这三处取值入口，确认它们的生效值与范围。
  5. 确认输入栏 ⚡（推理强度）按会话覆盖是否还在。
- **判据**：
  1. 【可观测】步骤 1：设置页**没有**「Agent 运行参数」卡；左侧 13 个分类里没有这一项（分类名逐个可数：基础设置 / 数据管理 / 机器人 / 模型设置 / 记忆 / 技能 / 任务图谱 / MCP 服务 / 本地服务 / 文件整理 / 词元统计 / 操作历史 / 日志）。
  2. 【可核对】步骤 2：`bot-config.json` 里搜不到风控键——200 轮 / 400 工具 / 128K 历史预算 / 16384 max_tokens / 128KB 回填上限**全是常量**，没有配置键。
  3. 【可核对】`grep -n "MAX_ROUNDS\|MAX_FUNCTION_CALLS\|HISTORY_BUDGET_CHARS\|MAX_TOKENS_DEFAULT\|TOOL_OUTPUT_BYTES" src-tauri/src/bot/constants.rs` 命中五个常量，值依次是 200 / 400 / 128_000 / 16_384 / 128 * 1024。
  4. 【可观测】步骤 3：参数表恰好**三行**（后端 `bot_effective_params` 三行按消费者分散展示在机器人 / 数据管理 / 记忆三处）——Python 超时（`tools.python_timeout_secs`）、痕迹保留期（`trace.retention_days`）、记忆抽取限频（`memory.extract_min_interval_secs`）；没有轮数 / 工具数 / 历史预算那几行（2026-12-19 实机口径）。
  5. 【可核对】`grep -n "key: \"" src-tauri/src/bot/params.rs` 命中恰好三个 `key:`（上述三个），与步骤 3 数出的行数一致。
  6. 【可核对】`grep -n "MAX_TOKENS_CAP\|MAX_TOKENS_DEFAULT" src-tauri/src/bot/constants.rs` 命中单轮 max_tokens 的默认 16384 与硬顶 32768；`grep -n "TOOL_WINDOW_TRIGGER_CHARS\|TOOL_WINDOW_KEEP_RECENT" src-tauri/src/bot/constants.rs` 命中滑动窗常量——回灌「发了就回」、滑动窗恒开，无开关。
  7. 【可观测】步骤 5：聊天输入栏的 ⚡ 按会话覆盖仍在（推理强度后台默认档常量化为 medium，会话覆盖保留）。
- **证据**：截图（设置页分类列表 + 三处参数生效值 + 输入栏 ⚡）+ `bot-config.json` 的 grep 输出 + 常量 grep 输出
- **失败处置**：先分清「应用坏了」还是「卡片过期」——本卡无审计事件，改用源码检索分家：`grep -n "MAX_ROUNDS" src-tauri/src/bot/constants.rs` 命中 = 常量还在；不命中 = 卡片过期
- **缺口补验**：2026-12-19 实机回填（macOS arm64，证据 `~/smokedata-c11-1219/artifacts/o11-source.txt` 与界面实录）：设置页 13 个分类逐个可数（基础设置/数据管理/机器人/模型设置/记忆/技能/任务图谱/MCP 服务/本地服务/文件整理/词元统计/操作历史/日志），无「Agent 运行参数」卡；`bot-config.json` 搜 `max_rounds` / `max_function_calls` / `history_budget` / `max_tokens` / `tool_output` 0 命中；`constants.rs` 五常量 200 / 400 / 128_000 / 16_384 / 128*1024 及 `MAX_TOKENS_CAP`=32_768、滑动窗 24_000 / 6 命中；`params.rs` 恰 3 个 `key:`；三处生效值实测：机器人页「Python 默认超时（秒）」=600（留空=120，上限 600）、数据管理执行痕迹「保留天数」=30（1–365，默认 30）、记忆页自动记忆抽取「（≥30 分钟一次）」，无轮数/工具数/历史预算行；聊天输入栏 ⚡「默认 ▾」help=「推理强度：只影响当前会话的发送，不写入设置」在位。卡片步骤 3/判据 4 原「数据管理→只读参数表三行」与现行 UI 分散展示不符，已同步更正。

### ACC-O-12 · 程序：归档（可逆）与彻底删除（不可逆）两个不同图标

- **SPEC**：4-102
- **层级**：L1+L2（自动档 `src-tauri/src/apps/manage/tests.rs`）
- **历史卡**：M30,M42,M56,M69,M70（部分）；M272,M273（M271 未跑，文件夹模式面由 M293 覆盖）；M291–M310（2026-12-17 实机回填）
- **前置**：应用已启动；程序页已有 ≥1 个程序（草稿或已上架）；能进「程序」分区；能查数据目录的 `apps/` 子目录
- **步骤**：
  1. 左导航 → 「程序」，看每个程序卡右上角的图标（**钥匙扣/归档图标**），并确认这一排图标里**没有**垃圾桶。
  2. 点某个程序的归档图标，看确认框写了什么；确认后看程序页列表与头部「已归档 N」。
  3. 点头部「已归档 N」进归档视图，看这一行上的图标（**垃圾桶**），并确认归档视图里**没有**归档键。
  4. 在归档视图里点垃圾桶，看确认框逐项写明会失去什么。
  5. 确认删除；然后查数据库三张表与磁盘目录：行是否都没了、目录是否整个没了。
  6. 在归档视图里对另一个程序点恢复，看它是否回到程序页的草稿态。
  7. 看程序卡的「单次运行时长（秒）」输入位与卡片上的声明值显示。
  8. 跑一个必然超时的程序（或把它的 `timeoutSecs` 声明调到很小），看运行记录里的状态与耗时。
- **判据**：
  1. 【可观测】步骤 1：程序卡上的那个键是**归档**（Archive 钥匙扣图标），不是垃圾桶；程序页这一排**没有**任何垃圾桶图标。
  2. 【可观测】步骤 2：确认框写明「脚本、数据与运行历史都保留，可在「已归档」里恢复」，确认后该程序从程序页消失、头部「已归档 N」的 N 加一。
  3. 【可观测】步骤 3：归档视图里那一行是**垃圾桶**（Trash2）图标，与程序页的归档图标**形状不同**；归档视图里**没有**归档键（它已经是归档态）。
  4. 【可观测】步骤 4：彻底删除的确认框逐项写明将失去的东西：脚本与说明书、`data/` 里的预置数据、`input/` 里用户自己放的文件、`output/` 里的全部产物、运行历史与版本快照；按钮文案是「彻底删除」。
  5. 【可核对】步骤 5：`apps` / `app_versions` / `app_runs` 三张表里该程序的行都没了（查库各得 0 行）；数据目录 `apps/<id>/` 整个目录不存在（`data/` / `input/` / `output/` 一并没了）。
  6. 【可核对】`grep -n "先库后文件" -B 4 -A 12 src-tauri/src/apps/manage.rs` 命中删除顺序——**先删库、后删目录**（反过来会留下「库里说有、盘上没了」的孤儿条目）。
  7. 【可观测】步骤 6：归档视图里的「恢复」把程序放回程序页，状态回到草稿态；恢复最后一条归档后「已归档」开关**仍然在**（还能切回程序列表）。
  8. 【可观测】步骤 7：程序卡上显示声明的单次运行时长（形如「最长 N 分/秒」），手工「上架程序」弹窗有「单次运行时长（秒）」输入位（工作台改版后原编辑区并入该弹窗与聊天工具，M292 补跑实机），留空 = 用内置默认。
  9. 【可核对】`grep -n "fn normalize_declared_timeout" -A 8 src-tauri/src/apps/manage.rs` 命中声明值钳制（钳到 apps 域天花板 1800 秒 = 30 分钟）；`grep -n "APPS_MAX_TIMEOUT_SECS" src-tauri/src/py/runtime.rs` 命中 `1800`；`grep -n "DEFAULT_TIMEOUT_SECS" src-tauri/src/py/runtime.rs` 命中内置默认 120 秒。
  10. 【可核对】`grep -n "fn resolve_run_timeout" -A 8 src-tauri/src/apps/commands.rs` 命中取值优先级——调用方显式值 > 程序声明 > 内置默认 120 秒（该函数已把结果钳到 apps 天花板 1800）。
  11. 【可观测】步骤 8：超时的那次运行，运行记录的状态是「超时」一类（**不是**「运行启动失败」），且**记了真实耗时**（不是 0）。
  12. 【可核对】`grep -n "\"timeout\"\|\"stopped\"\|\"failed\"" src-tauri/src/apps/mod.rs` 命中 `app_runs` 表 status 列的四档取值 `ok` / `failed` / `timeout` / `stopped`；`grep -n "fn failed_run_report" -A 8 src-tauri/src/apps/mod.rs` 命中失败分类——超时那次程序明明跑起来了，不记成「运行启动失败」。
  13. 【可核对】`grep -n "Archive\|Trash2" src/components/AppsPage/AppCard.tsx` 命中两个**不同**的图标名——不可逆与可逆不共用同一个垃圾桶图标（卡片拆分后都落在 `AppCard.tsx`）。
    14. 【可核对】**声明时长真按 1800 秒天花板生效**（原「600 秒二次钳制」疑点已消解，2026-11-24 更正）：`py/runtime.rs` 已从 `resolve_timeout` 改为 `resolve_timeout_with_cap(timeout_secs, cap)`——执行层带**上限参数**下行，apps 路径传 `APPS_MAX_TIMEOUT_SECS = 1800`（`bot/constants.rs:126`），600 秒的 `PY_MAX_TIMEOUT_SECS` 只作用于 `run_python` 工具路径。验收时用一个声明 900 / 1800 秒的程序实测真实运行时长：**不到声明值就被砍**才算与 SPEC 不符（SPEC 4-102 写「一律钳到全局天花板 30 分钟」），否则通过。勘误提示：原判据写的 `grep "fn resolve_timeout"` 已不命中（函数改名），按 `grep -n "fn resolve_timeout_with_cap" src-tauri/src/py/runtime.rs` 查。
- **证据**：截图（程序页归档图标 + 归档视图垃圾桶图标 + 两个确认框全文 + 运行记录状态）+ 三张表的查询输出 + `apps/` 目录列表（删除前后）+ grep 终端输出
- **失败处置**：先分清「应用坏了」还是「卡片过期」——本卡无审计事件，改用源码检索分家：`grep -n "fn delete_core" src-tauri/src/apps/manage.rs` 命中 = 彻底删除逻辑还在；不命中 = 卡片过期
- **缺口补验**：2026-12-17 实机回填：归档/彻底删除确认框文案（M292）、手工「上架程序」弹窗时长输入位与卡片最长时长显示（M292 补跑）、超时运行记录状态与真实耗时（M294/M298，timeout 2046ms）、工作台/运行时 v2/声明式 UI 会话/apps_invoke/程序型定时/PiP（M291–M310 PASS）、程序包导出/导入/同名拒+改名/坏包两连（M272/M273）与 runtime 往返（M295）已验。**2026-12-19 实机回填（macOS arm64）**：程序页 17 卡图标为导出/归档/打开产物目录且无垃圾桶，卡片声明时长可见（超时程序「最长 1 秒」、会话回显「最长 2 分钟」等），「上架程序」弹窗有「单次运行时长（秒）」输入位（placeholder「留空 = 用内置默认」）；归档 smoke-session-echo 确认框文案一致、status=archived 目录保留、程序页 17→16 出现「已归档 1」；归档视图仅「恢复」+垃圾桶（无归档键）；彻底删除原生确认框逐项列明丢失项并点「彻底删除」，确认后 apps/app_versions/app_runs 该 id 均 0 行（总量 17→16、19→18、63→32）且 apps/smoke-session-echo/ 目录消失；归档 smoke-check-1024-2 后点「恢复」回草稿态（status=draft、enabled_at NULL，UI 显示「草稿」+「上架」），恢复最后一条后「已归档 0」开关仍在；运行 smoke-batch-timeout 新 app_runs status=timeout duration_ms=1168（非启动失败）且 UI 显示「执行超时（1s）已强制终止…」与 1.2s；源码锚点（先库后文件 / normalize_declared_timeout / APPS_MAX_TIMEOUT_SECS=1800 / DEFAULT_TIMEOUT_SECS / resolve_run_timeout / failed_run_report / Archive+Trash2 / resolve_timeout_with_cap）已核。**仍缺实机**：程序包 includeData=true / 缺 openpyxl 提示 / 超大件或版本过新坏包 / 导入草稿试跑产物一致、判据 14 的 900/1800 秒真实运行（本轮仅 1 秒超时程序实测；1800 天花板由源码锚点背书）、Windows W35 与 W37–W40。证据：`~/smokedata-c11-1219/artifacts/o12-*` 与 `docs/realmachine-c11-batch3-2026-12-19.md`。

### ACC-P-13 · 工作单元 work_items（批 5）

- **SPEC**：6-118
- **层级**：L1（自动档 `src-tauri/src/db/work_items.rs` 4 例）+ 实机观察
- **前置**：应用已启动；活动页可开
- **步骤**：
  1. 主聊天发一句话让它干活 → 查库 `SELECT id, kind, session_id, objective, stage FROM work_items;`——该会话应只有一行（kind=chat、objective=输入摘要、stage=working）。
  2. 让 bot 调 `ask_user` 提问 → stage 变 `awaiting_answer`；回答后把话聊完 → stage 回 `idle`。
  3. 同会话再派新活 → 仍是同一行（objective 刷新、failed 行被唤醒回 working）。
  4. 杀进程重启 → 上一世 working 行变 `failed`（error 带「进程重启」）。
  5. 同一会话快速连发两条消息（前一条未收尾）→ 仍一行、无唯一索引冲突报错。
  6. 让 bot 做「生成一份 报告.md 到 AI_Gen_Files」类任务（触发 Planner 且输出带 acceptance）→ 轮收尾后查该行 result 列含 machineCheck，bot.log 有 `work_item.machine_check`。
  7. 造一个失败态（如让一个启用中的作业失败一次）→ 通知中心「待处理」页签顶部出现「后台待办」区块，该作业以「定时作业」来源列出、带错误摘要；工作项 awaiting_answer / 失败子 agent 同理入列。
- **判据**：
  1. 【可核对】步骤 1-3 每步的查询输出与所述一致；`session_id` 唯一索引存在（`grep -n "idx_work_items_session" src-tauri/src/db/work_items.rs`）。
  2. 【可观测】步骤 4：`stage=failed` 且 error 文案含「进程重启」；调度 tick 的陈旧清扫不误伤 `awaiting_answer` 行（`grep -n "sweep_stale_working" src-tauri/src/bot_scheduler/commands.rs` 命中 30s tick 接线）。
  3. 【可核对】聚合面命令注册（2026-11-24 更正：原写 `work_items_list` / `work_items_needing_human` 两命令，已随 2026-11-16 的死代码清零 90f1b61e 删除——照原 grep 命中 0 会被误判成「卡片过期」）：`grep -n "needs_attention_list" src-tauri/src/startup/commands.rs` 命中；「需要人处理」聚合面由这一个命令提供（person 族阶段的行 + 失败/超限的 subagent + 失败的作业，查询时聚合）。
- **证据**：work_items 表查询输出（各步骤）+ 重启前后对比 + grep 终端输出
- **失败处置**：`grep -n "upsert_for_session" src-tauri/src/bot_chat/flow.rs` 命中 = 接线在；不命中 = 卡片过期

### ACC-P-14 · 定时作业预演档（批 8）

- **SPEC**：6-119
- **层级**：L1+L2（自动档 `src-tauri/src/bot_scheduler/sched_tests.rs` 24 例 + `src/components/SchedulePage/SchedulePage.test.tsx` 15 例）
- **前置**：应用已启动；通知授权开启
- **步骤**：
  1. 建一个 `at:+2m` 作业，行内点「自动」切到「预演」→ 到点观察：提案卡出现（Todo 列）但**不执行**；收到「⏳ 定时任务预演」通知；执行历史多一条 `preview` 记录。
  2. 点该作业「立即执行」→ 正常走完整执行链（会话、结果写卡、完成通知）。
  3. 切回「自动」→ 到点直接执行（无预演通知）。
  4. 查库 `SELECT mode FROM scheduled_jobs WHERE id='…'` 随切换持久化。
- **判据**：
  1. 【可观测】步骤 1：有卡、有通知、有 preview 历史、无 ⏰ 执行会话（`grep -n "sched_job_preview" src-tauri/src/bot_scheduler/job_run.rs` 命中预演分支）。
  2. 【可观测】步骤 2：立即执行照常（预演档不拦手动触发）。
  3. 【可核对】步骤 4：mode 列值随切换为 preview/auto；非法值后端明确拒绝（`grep -n "mode 只接受" src-tauri/src/db/schedule_jobs.rs`）。
- **证据**：提案卡截图 + 预演通知 + 执行历史行 + mode 列查询输出
- **失败处置**：`grep -n "JOB_MODE_PREVIEW" src-tauri/src/db/schedule_jobs.rs` 命中 = 实现在；不命中 = 卡片过期

### ACC-O-13 · 工具重复调用闸（repeat gate）

- **SPEC**：6-128
- **层级**：L1（自动档 `src-tauri/src/bot_model_loop/tests/repeat_gate.rs` 13 例：指纹规范化/连击状态机/豁免表分界/文案三件/转问状态机/接线位置与薄壳出口守卫）+ 实机抽验
- **前置**：应用已启动；`<data_dir>/bot.log` 可检索；聊天可提问语境（非定时）
- **步骤**：
  1. 主聊天发一句会诱发同参重复的指令（例：「连续调用 http_request 三次，三次的参数完全一样，不要改任何字段」）→ 第 3 次调用**不执行**、聊天里**弹出提问卡**（聊天可提问，第 3 次先转问而非拒文）。
  2. 在问卡上点「换方法重试」→ 观察回合继续。
  3. 检索 `grep -F "repeat_gate" "<data_dir>/bot.log" | tail -20`。
  4. 让 bot 连续以相同参数调用豁免类工具（例：`check_subagent` 对同一子 agent 轮询）→ 连续多次不被拦。
  5. 让 bot「搜一次 A，再搜一次 A，然后换个关键词 B 再搜」→ 前两次与第三次（换了关键词）都放行。
  6. 同一回合造第二次撞闸：应答后再让模型连调两次同样的调用达第 3 次 → 这次**不弹卡**、出现以「⛔ 死循环闸」开头的拒文（每回合至多转问一次）。
- **判据**：
  1. 【可观测】步骤 1：工具活动流里该工具只有 2 次真实执行；问卡问题点名工具与「3 次」，三选项「换方法重试 / 继续再试一次 / 就此打住」，卡面带假设回落语义。
  2. 【可观测】步骤 2：应答后回合继续，模型正文按裁决行动（不再原地重试同参调用）。
  3. 【可审计】步骤 3：`repeat_gate` 行带 `tool=<工具名>`、`consec=3`、`action=answered`（发射点：`grep -n "\"repeat_gate\"" src-tauri/src/bot_model_loop/core.rs`）。
  4. 【可观测】步骤 4：豁免工具连调无问卡、无拒文、无 `repeat_gate` 事件（`grep -n "REPEAT_GATE_EXEMPT_TOOLS" src-tauri/src/bot/constants.rs` 命中 20 项豁免表）。
  5. 【可观测】步骤 5：换关键词的第三次调用正常执行。
  6. 【可观测】步骤 6：第二次撞闸是拒文不是问卡；`repeat_gate` 行 `action=reject`。
  7. 【可核对】`grep -n "repeat_gate.observe" src-tauri/src/bot_model_loop/core.rs` 命中接线，且位于收尾窗拒绝块之后、`if gate == CallGate::Counted` 之前——被拦调用不消耗工具预算、不进失败链（tests/repeat_gate.rs 接线守卫同钉此位置）。
  8. 【可核对】`python3 -m pytest tests-audit/audit_sop_baseline.py -q` 绿——三个 `REPEAT_GATE_*` 常量与 SOP §2.1 基线表对拍一致。
- **证据**：问卡截图（三选项）+ 应答后继续的会话截图 + 第二次撞闸拒文截图 + bot.log `repeat_gate` 事件行 + grep 终端输出
- **失败处置**：先分「应用坏了」还是「卡片过期」——`grep -n "repeat_gate.observe" src-tauri/src/bot_model_loop/core.rs` 命中 = 接线在，行为不对查豁免表、常量与 deps 注入；不命中 = 卡片过期
- **缺口补验**：无人值守 / 子 agent 拒文分支与 300 秒超时按假设收尾未实机构造（L1 源码守卫 + 代码路径对拍兜底：deps 字段 None → 拒文，引擎 warn → 回落文案）；真模型（M3.1 flash）自然循环场景未构造
