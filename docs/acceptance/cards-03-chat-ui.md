# 验收卡 · D3a 聊天交互与呈现（ACC-I-01 ~ ACC-I-24）

> 对应 SPEC「3 机器人聊天与模型」第 3 节的 24 条功能条目（3-33 ~ 3-56）。
> 追踪矩阵：`docs/acceptance/matrix.csv`；总方案：`docs/ACCEPTANCE-PLAN-2026-10-30.md`。
> 判据三档：【可观测】界面上看得见的状态 / 文案 / 计数 / 布局；【可审计】日志里出现指定审计事件名；【可核对】库、目录或文件内容能核对出数字。
> 通用检索：`grep -F "<事件名>" "~/Library/Application Support/com.renshi.wmessage/bot.log" | tail -20`；通用核对：`sqlite3 "~/Library/Application Support/com.renshi.wmessage/wmessage.db" "<sql>"`（数据目录默认 `"~/Library/Application Support/com.renshi.wmessage/`，便携模式随 exe 走）。
> 平台：macOS（主线）。每轮记录 `git rev-parse --short HEAD` 写进证据目录。

### ACC-I-01 · 多会话聊天

- **SPEC**：3-33
- **层级**：L1+L2（自动档 `src/components/ChatPanel.send.test.tsx`；实机档见下）
- **历史卡**：S19,S20（部分）
- **前置**：机器人总开关已开；已配至少一个可用模型；数据目录里已有若干历史会话
- **步骤**：
  1. 左导航「Agent 能力 → 聊天」进聊天页，点会话栏顶「新建对话」，输入「第一句」回车，等回复出完。
  2. 再点一次「新建对话」，输入「第二句」回车；随后在左栏点回第一条会话，再点回第二条。
  3. 在输入框键入 `/` 看补全列表；依次执行 `/clean`、`/compact`、`/retry`、`/stop`。
  4. 悬停左栏任一会话条目 → 点右下角删除键 → 系统弹窗点「取消」；再悬停另一条 → 删除 → 点「确定」。
- **判据**：
  1. 【可观测】左栏出现两条独立条目；发过首轮的那条标题自动改成用户消息前 20 字，没发过的那条仍是「新对话」；点哪条，聊天头部标题与消息区内容都切到哪条。
  2. 【可观测】键入 `/` 浮出的补全列表恰为四条：`/stop` 停止当前回复、`/compact` 压缩对话上下文、`/clean` 清空当前对话、`/retry` 重新生成上一条回复；列表中没有 `/help`。
  3. 【可观测】`/clean` 后消息区清空并露出空会话引导卡，左栏该条目仍在；`/compact` 后消息区只剩一条以「📦 上下文已压缩（原 N 条消息）：」开头的助手消息；`/retry` 后从最后一条用户消息重新出答复；无在途回复时 `/stop` 给出一行「当前对话没有进行中的回复」。
  4. 【可观测】删除确认是系统原生警告弹窗，正文为「删除对话「<标题>」？消息记录一并删除。」；点「取消」条目保留，点「确定」条目从左栏消失。
  5. 【可审计】`"~/Library/Application Support/com.renshi.wmessage/bot.log"` 中本轮出现 `llm.request` 与 `llm.response`；本轮调用过工具时另有 `tool.call` 与 `tool.return`。
  6. 【可核对】`sqlite3 "~/Library/Application Support/com.renshi.wmessage/wmessage.db" "select session_id, role, substr(content,1,12) from bot_messages order by created_at"` 中两条会话的用户行分别落在各自 session_id 下，互不串台。
- **证据**：截图（左栏两条条目 + `/` 补全列表 + 删除确认弹窗）+ `"~/Library/Application Support/com.renshi.wmessage/bot.log"` 片段（检索命令：`grep -F "llm.request" "~/Library/Application Support/com.renshi.wmessage/bot.log" | tail -20`）
- **失败处置**：先分清「应用坏了」还是「卡片过期」——用 `grep -F "llm.request" src-tauri/src` 确认事件名还在源码里；斜杠命令清单以 `src/components/ChatPanel/constants.ts` 的 SLASH_COMMANDS 为准，条目数或文案对不上就是卡片过期。
- **缺口补验**：斜杠命令 /compact /retry /clean、删除确认 60s 超时自动拒未验 —— 补验点：①消息少于 2 条时 `/compact` 只给「消息太少，暂无需压缩」不压缩；②无用户消息时 `/retry` 只给「没有可重试的消息」；③「60s 超时自动拒」**不属本卡**：会话删除走系统原生对话框（`src/lib/useConfirm.ts`），没有 60s 倒计时，60s 自动拒是 ACC-I-12 ConfirmMap 的口径，在该卡验。**2026-12-22 第二十四批实机 PASS（判据 1-6 + 缺口补验全部通过）**：L1 缺口先由 `6247d02f` 补齐（`constants.test.ts` 恰四条无 /help、`InputArea.test.tsx` 键入 `/` 四条与说明及 `/c` 前缀 + Tab 补全、`ChatPanel.send.test.tsx` 斜杠命令/删除确认/草稿/停止回显等用例）；实机 A 会话 26 字消息标题自动改前 20 字、B 会话工具回合、另建空会话 C 保持「新对话」+3 引导短语，点 A/B 头部与气泡互切；`/` 补全四条带说明无 `/help`；`/clean` 清空露引导卡且左栏条目仍在；`/compact` 少于 2 条给「消息太少，暂无需压缩」；`/retry` 无用户消息给「没有可重试的消息」；`/compact` 成功（会话「压缩测试第一问」）只剩「📦 上下文已压缩（原 2 条消息）： B24 后台摘要：讨论要点与待办事项」；`/retry` 成功（会话「重试测试问题」）重新出答复、MockGW 两次同内容请求；原生确认弹窗（标题「确认操作」，按钮 取消/确定）取消保留 C 条目与 2 气泡、确定删除 B（railCount 133→132，与 I-21 步骤 6 同一操作）；bot.log trace 895（A `llm.request`/`llm.response`）与 896（B 两次 `llm.request` + `tool.call`/`tool.return`）；DB 行按 session_id 分会话不串台。口径：另建空会话 C 验「没发过仍新对话」（与 I-02 共用）；B 早前误发 `//compact` 普通消息不影响判据；60s 自动拒不属本卡。证据：`docs/realmachine-c11-batch24-2026-12-22.md` §二、`batch24/i01-*.json`、`artifacts/b24-i01-*`、`artifacts/b24-shots/i01-*`。

### ACC-I-02 · 本地提示是纯瞬态

- **SPEC**：3-34
- **层级**：L1+L2（自动档 `src/components/ChatPanel.send.test.tsx`；实机档见下）
- **历史卡**：S20（部分）
- **前置**：机器人总开关已开；已配至少一个可用模型
- **步骤**：
  1. 在一个空会话里输入 `/stop` 回车 —— 消息区出现一行本地提示「当前对话没有进行中的回复」。
  2. 重载聊天页（⌘R），回到同一会话。
  3. 回到同一会话发一句「刚才那条提示写的是什么？」，让模型复述它看到的上下文。
  4. 另开一个会话，在回复进行中再发一条消息 —— 出现本地提示「⏳ 本对话正在回复中：可切换到其他对话发送，或输入 /stop 停止本条」。
- **判据**：
  1. 【可观测】提示行出现在消息区，它不是模型答复形态：没有活体指示、没有工具折叠行、没有「正在思考」字样。
  2. 【可观测】重载后回到同一会话，消息区**不再显示**该提示行（空会话则回到引导卡）。
  3. 【可核对】`sqlite3 "~/Library/Application Support/com.renshi.wmessage/wmessage.db" "select count(*) from bot_messages where content like '%没有进行中的回复%'"` 返回 0 —— 提示没进历史库。
  4. 【可核对】第 3 步模型答复里**不含**「当前对话没有进行中的回复」这句提示原文 —— 提示没进模型上下文。
  5. 【可审计】`"~/Library/Application Support/com.renshi.wmessage/bot.log"` 中第 3 步只有 1 条 `llm.request` —— 提示不是一条对话内容，不会引发额外请求。
- **证据**：截图（提示行 + 重载后的同一会话）+ `"~/Library/Application Support/com.renshi.wmessage/bot.log"` 片段（检索命令：`grep -F "llm.request" "~/Library/Application Support/com.renshi.wmessage/bot.log" | tail -20`）+ sqlite 查询输出
- **失败处置**：先分清「应用坏了」还是「卡片过期」——用 `grep -F "llm.request" src-tauri/src` 确认事件名还在源码里；提示是否落库看 `src-tauri/src/db/bot_history.rs` 的整段覆盖写与前端 `src/components/ChatPanel/useChatSend.ts` 的 `!m.hint` 过滤。
- **缺口补验**：只覆盖停止回显；/compact 不足 /retry 不可重试等提示不落库未验 —— 补验点：在「消息少于 2 条」的会话触发 `/compact`、在「没有用户消息」的会话触发 `/retry`，各自重复第 2–4 步（重载后提示消失 + 库查询 0 行 + 模型复述里没有提示原文）。**2026-12-22 第二十四批实机 PASS（判据 1-5 + 缺口补验全部通过）**：L1 缺口先由 `6247d02f` 补齐（`ChatPanel.send.test.tsx` 三本地提示纯瞬态/不进载荷/零 save、`/compact` 不足与 `/retry` 无消息各例）；实机空会话 C 依次 `/stop` `/compact` `/retry` 出现三行本地提示（无 live/thinking/tools）；重载后提示全部消失、同一会话 lastSid 仍 `f315096c…` 且回到空会话 3 引导短语（⌘R 在生产 webview 不触发重载，改 Web Inspector location.reload；重载后落回首页需点导航「聊天」回会话）；DB 三提示短语计数均 0；第 3 步发「刚才那条提示写的是什么？」→ 答复「我看不到任何本地提示，只有你这条问题。」，MockGW 请求 9 `last_user_probe_hits=[]`/`system_probe_hits=[]`，bot.log trace 901 仅 1 条 `llm.request`；第 4 步在途再发首次实机暴露流式残影缺陷（提示排在流式气泡后），当批修复 `c35f9401` 后新会话 `73831433…` 复验通过：流式中再发 → 提示气泡（无 live/thinking/tools）排在流式气泡前，终态 3 气泡 user/hint/完整终稿无残影重复、stopBtn 消失、输入框保留被拒文本；MockGW 请求 10→11 仅 +1、trace 903 仅 1 条 `llm.request`、DB 快照仅 user+assistant 2 行且提示/再发文本计数 0。证据：`docs/realmachine-c11-batch24-2026-12-22.md` §二/§三、`batch24/i02-*.json`、`artifacts/b24-i02-*`、`artifacts/b24-shots/i02-*`。

### ACC-I-03 · 停止有回显：停了多少条

- **SPEC**：3-35
- **层级**：L1+L2（自动档（无）；实机档见下）
- **历史卡**：S20（全）
- **前置**：机器人总开关已开；已配至少一个可用模型；当前会话有一条正在跑的回复
- **步骤**：
  1. 在聊天页发一句会跑较久的请求（例如「用 run_python 打印 1 到 100 并 sleep 20 秒」），等流式开始。
  2. 点输入卡内的红描边圆形停止键（title 为「停止当前回复」）。
  3. 另开一个会话，在**没有**在途回复时点同一个停止键。
  4. 在第 2 步的会话里再发一条新消息，观察停止反馈行是否还在。
- **判据**：
  1. 【可观测】停止后输入区**上方**出现一行「⏹ 已停 N 条」，N ≥ 1（鼠标悬停提示为「本会话被置停止标志的执行条数」）。
  2. 【可观测】该行不在消息流里：它不是消息区里的助手气泡，位置在输入卡正上方。
  3. 【可观测】被停的这一轮已流出的正文**保留**在原助手气泡里，不被清空或替换。
  4. 【可观测】无在途回复时点停止：不出现「已停 0 条」，改为消息区一行本地提示「当前对话没有进行中的回复」。
  5. 【可观测】开始下一轮消息后，第 1 步那行「⏹ 已停 N 条」消失（它说的是上一轮的事）。
  6. 【可审计】`"~/Library/Application Support/com.renshi.wmessage/bot.log"` 出现一行 `bot_stop | session: <会话 id>`（检索命令：`grep -F "bot_stop" "~/Library/Application Support/com.renshi.wmessage/bot.log" | tail -20`）。
- **证据**：截图（输入区上方的停止反馈行 + 保留正文的助手气泡）+ `"~/Library/Application Support/com.renshi.wmessage/bot.log"` 片段（检索命令：`grep -F "bot_stop" "~/Library/Application Support/com.renshi.wmessage/bot.log" | tail -20`）
- **失败处置**：先分清「应用坏了」还是「卡片过期」——用 `grep -F "bot_stop" src-tauri/src` 确认停止留痕与置位计数还在源码里（`src-tauri/src/bot_slash.rs`）；反馈行位置看 `src/components/ChatPanel/ChatPanel.tsx` 的 stopNotice 渲染块。
- **缺口补验**：—（本行历史覆盖度为「全」，本次只补实机留证；补验点：停止计数 N 与 `bot_stop` 返回值一致——同会话并行两条执行时 N = 2，界面上不得显示 1）。**2026-12-22 第二十四批实机 PASS（判据 1-6 全过；缺口补验口径见下）**：L1 缺口先由 `6247d02f` 补齐（`ChatPanel.send.test.tsx` 停止回显条数/不报 0/回显位于输入卡正上方/下一轮消失/已流出正文保留；`bot_slash.rs` 新增 `bot_stop` 审计行守卫与 `flag_session_stopped_counts_two_parallel_in_same_session`）；实机新会话 `2a08bc8f…` 慢流式 13:44:38 点停止键：`stopNotice`「⏹ 已停 1 条」位于输入卡正上方（y=709 紧贴消息区底 y=709、textarea y=747、inScroll=false），气泡保留已流出正文「B24I03停止保留正文A段。B ⏹ 已停止」；bot.log 13:44:38.741 `bot_stop` 含 session `2a08bc8f7cd7414481f19c1e99f6458c`、trace 904 `trace.complete status=stopped ms=2124`；下一轮「B24I03下一轮 继续」在途与终态 stopNotice 均 None（4 气泡终稿正常，trace 905 ms=8439）；空闲时 UI 渲染发送键而非停止键，以 `/stop` 斜杠命令走同一 `bot_stop` 路径验证「当前对话没有进行中的回复」且无「已停 0 条」；口径：bot.log 实际格式为 `INFO | bot_stop | detail=session: <会话 id>`（含 `bot_stop` 与 session id）；同会话并行两条交互执行在现有 UI/后端路径无法自然构造（N=2 实机未构造），由 L1 `flag_session_stopped_counts_two_parallel_in_same_session` 与 `bot_stop_returns_the_stopped_count` 覆盖，界面 N 直接取 `bot_stop` 返回值（`src/components/ChatPanel/useChatSessionActions.ts:388-393`）。证据：`docs/realmachine-c11-batch24-2026-12-22.md` §二/§三、`batch24/i03-*.json`、`artifacts/b24-i03-evidence.txt`、`artifacts/b24-shots/i03-*`。

### ACC-I-04 · 会话锁被占时的拒答不当成答复

- **SPEC**：3-36
- **层级**：L1+L2（自动档 `src/components/ChatPanel.send.test.tsx`；实机档见下）
- **历史卡**：S19（全）
- **前置**：机器人总开关已开；已配至少一个可用模型
- **步骤**：
  1. 造出会话锁被占：对一个会话发起耗时执行（任务卡 🤖 触发的执行会话，或长跑的模型回合），让该会话后端有执行实例在跑。
  2. 在同一个会话上再发一条消息，命中会话锁（拒答在落库之前发生——库里不留这轮的任何一行）。
  3. 对照自动档：在 `src/components/ChatPanel.send.test.tsx` 里跑「会话锁被占：拒答不当成模型答复——只显示本地提示，不落库」一例，让 mock 返 `busy: true`。
- **判据**：
  1. 【可观测】界面上出现的是**本地提示**「⏳ 模型正忙，本次未生成回复，请稍后重试」，不是拒答文案「这条会话正在处理上一条消息，请稍候再发。」——后者一个字都不许出现在气泡里。
  2. 【可观测】本轮的空占位气泡被摘掉：消息区不出现转圈的活体指示，末条是上面那条提示。
  3. 【可核对】提示不落库：`sqlite3 "~/Library/Application Support/com.renshi.wmessage/wmessage.db" "select count(*) from bot_messages where role='assistant' and content like '%正在处理上一条消息%'"` 返回 0。
  4. 【可核对】用户消息**也不在库里**（真源化后口径翻转，2026-11-24 更正）：`sqlite3 "~/Library/Application Support/com.renshi.wmessage/wmessage.db" "select count(*) from bot_messages where role='user' and content like '%刚才那条%'"` 返回 0——busy 拒答发生在**任何落库之前**（`bot_chat/flow.rs` 的防重入守卫先于 `bot_chat_guarded`，后者才落用户行），前端乐观用户行一并摘掉，不留孤立用户消息。**原判据写「用户消息仍在库里 ≥ 1」，与现码相反**（真源化前的老口径），已被 `src/components/ChatPanel.test.tsx` 的「busy 拒答：乐观用户行一并摘掉（后端零落行）」一例钉住。
  5. 【可审计】`"~/Library/Application Support/com.renshi.wmessage/bot.log"` 出现一行 `bot_chat_rejected`，含「已有执行实例在跑（防重入拦截）」；判据是后端回的 `busy` **标记**，不是文案 —— 文案能被别的路径复述，标记不会。
- **证据**：截图（提示行 + 无活体指示的末条）+ `"~/Library/Application Support/com.renshi.wmessage/bot.log"` 片段（检索命令：`grep -F "bot_chat_rejected" "~/Library/Application Support/com.renshi.wmessage/bot.log" | tail -20`）+ 自动档该用例的通过输出
- **失败处置**：先分清「应用坏了」还是「卡片过期」——用 `grep -F "busy_chat_result" src-tauri/src` 确认后端仍在返 `busy` 标记（`src-tauri/src/bot_chat/flow.rs`），前端摘气泡的分支看 `src/components/ChatPanel/useChatSessionActions.ts` 里读 busy 标记的那段判断（后端返的 busy 字段为真时先摘占位气泡再补提示）。
- **缺口补验**：实机 2026-12-19（macOS arm64；本地 MockGW；夹具在 backup-b5 保护下测后还原）已验：普通用户回合前端禁用输入、任务卡执行会话有 execWatchRef 围观拦截，后端锁的实机命中走「子 agent 收尾触发的后端汇报轮」（TurnOrigin::Report 经 bot_chat_inner 持 ChatGuard，前端不标 inflight）；汇报轮期间输入框可用，同会话再发「刚才那条先别管，再帮我看看时间」立即得本地提示气泡「⏳ 模型正忙，本次未生成回复，请稍后重试」，无转圈活体指示、无「这条会话正在处理上一条消息，请稍候再发。」字样、乐观用户行被摘除；`bot.log` 唯一新增 INFO bot_chat_rejected 含「已有执行实例在跑（防重入拦截）」；DB 核对 assistant 含拒答文案=0、user 含刚才那条=0、assistant 含模型正忙=0；会话最终 3 条消息（5840/5841/5844）；自动档两例（`ChatPanel.send.test.tsx` 会话锁被占、`ChatPanel.test.tsx` busy 拒答）均 1 passed。

### ACC-I-05 · 注入块并进本轮用户消息，保住缓存前缀

- **SPEC**：3-37
- **层级**：L1+L2（自动档 `src-tauri/src/bot_chat/inject_tests.rs`；实机档见下）
- **历史卡**：M80,V87（全）
- **前置**：机器人总开关已开；已配至少一个可用模型（OpenAI 兼容协议优先，隐式前缀缓存按该口径）；会话已有 ≥10 轮对话
- **步骤**：
  1. 在同一会话连续聊 ≥10 轮，每轮内容不同（便于观察缓存命中）。
  2. 第 11 轮起，在聊天页水位条（头部下方）观察缓存读取量。
  3. 查库看本轮用户消息落库的正文。
  4. 跑自动档 `cargo test --manifest-path src-tauri/Cargo.toml --lib inject` 看注入并进末条用户消息与截断滞回两条纯函数口径。
- **判据**：
  1. 【可核对】注入块**不落库**：`sqlite3 "~/Library/Application Support/com.renshi.wmessage/wmessage.db" "select content from bot_messages where role='user' order by created_at desc limit 1"` 只有用户原话，没有摘要块 / 记忆块前缀。
  2. 【可核对】注入**只并进末条**：库里的历史消息条数与用户可见条数一致，没有多出 system 角色的消息行。
  3. 【可审计】`"~/Library/Application Support/com.renshi.wmessage/bot.log"` 中第 11 轮起的 `llm.usage` 记 `cache_read_tokens` > 0（长会话前缀被复用，不再整段重算 input）；`llm.request` 的 `msgs_count` 逐轮单调增加，不出现因另起 system 消息而多出的条目。
  4. 【可核对】用户原话在末条消息的**最后**（注入块排在原话前面，recency 权重最高的位置留给真正的指令）。
  5. 【可审计】历史超预算被裁时 `"~/Library/Application Support/com.renshi.wmessage/bot.log"` 出现 `chat.history_truncated`（带 `dropped` 与 `budget` 字段），裁切点是预算的 70%（常量 HISTORY_TRUNCATE_TARGET_PCT，见 `src-tauri/src/bot/constants.rs`），不是贴着预算边裁。
- **证据**：截图（聊天页水位条的缓存读取量）+ `"~/Library/Application Support/com.renshi.wmessage/bot.log"` 片段（检索命令：`grep -F "llm.usage" "~/Library/Application Support/com.renshi.wmessage/bot.log" | tail -20`）+ sqlite 查询输出
- **失败处置**：先分清「应用坏了」还是「卡片过期」——用 `grep -F "llm.usage" src-tauri/src` 确认事件名还在源码里；注入拼装口径看 `src-tauri/src/bot_chat/inject.rs`（并进末条 + 分隔符两个空行）。
- **缺口补验**：实机 2026-12-19（macOS arm64；本地 MockGW；OpenAI 兼容 usage 固定 prompt 1500/cached 1200/completion 40；夹具在 backup-b5 保护下测后还原）已验：V88 recency 通过——同一会话 11 轮（消息 5853-5874 共 22 行、无 system 行）每轮末条消息均为【系统背景】注入块在前、【用户发言】+空行+用户原话在最后；user 行含注入标记=0、末条 user 仅原话；mock 请求 msgs_count 2→22 逐轮 +2（11 条 `llm.request` 同步单调）；11 条 `llm.usage` 均 input_tokens=300、output_tokens=40、cache_read_tokens=1200、cache_hit_pct=80；水位条 4/8/11 轮为「Σ 6.2K 缓存 4.8K/0 · 5%」「Σ 12.3K 缓存 9.6K/0 · 5%」「Σ 16.9K 缓存 13.2K/0 · 5%」；自动档 `cargo test --lib inject` 31 passed。截断滞回（70%）因 11 轮短消息远低于预算（HISTORY_BUDGET_CHARS=128000，`chat.history_truncated` 新增 0 行）未触发，按本条注记只记前半段结论。

### ACC-I-06 · 助手气泡承载本轮全部执行态

- **SPEC**：3-38
- **层级**：L1+L2（自动档 `src/components/ChatPanel/LiveIndicator.test.tsx`（10 例——2026-11-25 更正：原写 12 例，实为 10）；实机档见下）
- **历史卡**：M91,M92（部分）
- **前置**：机器人总开关已开；已配至少一个可用模型；已配至少一个会触发思考 / 工具调用的模型
- **步骤**：
  1. 发一句会触发工具调用的请求（例如「用 run_python 打印 1 到 100」），在流式期间盯着最后一条助手气泡。
  2. 让本轮派出一个子 agent（请求里明确要求派子 agent 做一件事），等它跑起来。
  3. 等本轮结束，再往上翻到这条历史气泡。
- **判据**：
  1. 【可观测】活体指示在**最后一条助手气泡内部**（气泡顶部），不在聊天头部、也不在消息区顶部；文本为「正在思考」或回合收尾时的「收尾中」，右侧跟一个秒表计时。
  2. 【可观测】气泡内自上而下的次序是：活体指示 → 思考过程折叠（标题「思考过程」）→ 工具调用折叠（标题「🔧 调用工具 N/M」）→ 子 agent 条带 → 正文。
  3. 【可观测】本轮结束后（`turnStatus` 落 completed / interrupted / failed），同一条历史气泡**不再**出现活体指示。
  4. 【可观测】子 agent 条带只挂在**最后一条**助手回复上，往上翻的旧气泡里没有子 agent 条带。
  5. 【可观测】聊天头部看不到任何活体指示（头部只有标题与三个图标钮）。
- **证据**：截图（流式中的助手气泡，含活体指示 / 思考折叠 / 工具折叠 / 子 agent 条带）+ 结束后的同一气泡截图
- **失败处置**：先分清「应用坏了」还是「卡片过期」——气泡内次序看 `src/components/ChatPanel/MessageList.tsx` 的渲染顺序；活体指示组件看 `src/components/ChatPanel/LiveIndicator.tsx`（状态取值与计时来源 turnStatus / turnDetail / turnStartedAt）。
- **缺口补验**：气泡内四段次序（活体→思考→工具→子 agent→正文）未验 —— 补验点：必须一轮里同时凑齐四段（配了带思考模式的模型 + 一个会调工具的请求 + 一次派子 agent）；凑不齐时逐段单独验，缺哪段记哪段未验。 **2026-12-22 第二十五批实机 PASS（判据 1-5 + 缺口补验全部通过）**：L1 缺口先由 `bfc8de57` 补齐（`MessageList.test.tsx`「助手气泡承载本轮执行态」组：气泡内四段完整次序 活体→思考→工具→子 agent 条带→正文）；实机会话 `f56ddbe6e00a41bb93cd6239b0a9fc1a`：Turn A 回复「收到。」无条带无活体；Turn B「B25I06B」派子 agent + 自检 + slow_text，流式 68 样本 20.35s 中最后一条助手气泡内部 live「正在思考 · 第 3 轮 0s→16s」、sections 次序 live→思考折叠→工具折叠（调 1/1 Σ 2ms）→子 Agent 条带（折叠「子 Agent 1 个执行中 ▾」，条带取消钮 aria-label「取消子 agent：B25SUBQ…」）→自检瞬态 SPAN→正文；终态 livesInDom=0、`.wmsg-live-label` 全 DOM 0 个、该气泡 hasStrip=false 仅剩思考/工具折叠与完整正文（不含自检通过）；旧气泡无条带；头部仅 h2 + 3 图标钮 lives=0；子 agent 在途详情含执行详情 AGENTS.md 第 1-8 行，终态 failed(result_json_unparseable) 按设计不渲染执行详情。口径：自检通过仅流式瞬态；子 agent 收尾失败致条带在 live 消失（约 20:02:33）后拖尾约 67s，到子任务 20:03:39.900 failed 后才移除。证据：`docs/realmachine-c11-batch25-2026-12-22.md` §二、`batch25/i06-*.json`、`batch25/i17-subagent-*.json`、`artifacts/b25-shots/i06-*`。**2026-12-26 更新**：通过时的用户可见「✅ 自检通过」外显已移除（`SELFCHECK_PASS_EMIT` 已删，通过时静默续跑；未达预期仍显示「⚠️ 自检未达预期」），上述「自检瞬态 SPAN」为变更前口径。

### ACC-I-07 · 气泡下方的附件位改成「交付物区」

- **SPEC**：3-39
- **层级**：L1+L2（自动档 `src/lib/deliverables.test.ts`（14 例）+ `src/components/ChatPanel/MessageList.deliverable.test.tsx`；实机档见下）
- **历史卡**：—（无）
- **前置**：机器人总开关已开；已配至少一个可用模型；本机有可写的产物目录
- **步骤**：
  1. 发一句要求写文件的请求（例如「用 run_python 在产物目录写一份 说明.md 和一份 data.csv，并在回复里点名 说明.md 的绝对路径」）。
  2. 看这条助手气泡下方的区域。
  3. 再发一句要求写文件但**不许在正文点名**的请求（例如「用 run_python 在产物目录写一份 secret.txt」，回复里不要提它；此时 .txt 属交付物形态会直接挂 chip；若要验空态行，需写只有脚本等非交付物形态的产物，如 onlyscript.py）。
  4. 再发一句完全不改文件的请求（例如「回答：1+1=？」）。
  5. 点交付物条目，看右侧栏跳到哪一面。
- **判据**：
  1. 【可观测】气泡下方是「交付物区」，列出的**只有最终产物**；本轮写过的中间产物（生成脚本等）不出现。
  2. 【可观测】正文点名的交付物**不过形态过滤**：配套说明文档（.md）与表格（.csv）同样挂上，不做主 / 辅分档。
  3. 【可观测】交付物 ≤2 个时直接平铺成条目；>2 个时折叠成一行「交付物 N ▾」，点开才列条目。
  4. 【可观测】存在性探测：挂上的条目点得开（文件确实在盘上）；不存在的路径不挂。
  5. 【可观测】空态两态分得开：produced 中**交付物形态**（`FILE_EXTS` 如 .txt / .md / .csv / .png）即使正文没点名也会直接挂 chip；只有脚本等非交付物形态被过滤。仅当 `probed.items` 为空且 `produced.length > 0` 时显示一行「本轮有 N 个产物未在回复中列出」（N 取 produced 总数）；第 4 步无产物时**什么都不显示**（不留空行）。点名后若文件被删、重挂载重新 probe 缺失的 declared 被丢弃，若 produced 仍有条目则转空态行。
  6. 【可观测】点交付物条目 → 右侧栏打开并切到「文件」tab 直接进入该文件的预览页（一次跳转，不先跳文件列表；文本与二进制都在此预览页）；文本直接预览，二进制给「用系统默认程序打开」。
- **证据**：截图（交付物区平铺态 / 折叠态 / 空态提示 / 右侧栏预览）+ 产物目录清单
- **失败处置**：先分清「应用坏了」还是「卡片过期」——清单口径看 `src/lib/deliverables.ts`（正文自报 ∪ 新产生兜底 + 形态过滤），气泡渲染看 `src/components/ChatPanel/MessageList.tsx` 的 DeliverableArea。
- **缺口补验**：**已验（2026-12-19 第六批实机，L1+L2 全过；夹具在 backup-b6 保护下测后还原）**：八个子用例各新建会话（消息 5856-5871，traces 904-911）：① 点名 c11b6-说明.md + c11b6-data.csv → 平铺 2 chip，正文未点名的 c11b6-gen.py 不出现；② 点名 3 份报告 → 折叠「交付物 3 ▾」，点开变「交付物 3 ▴」列出三 chip；③ 点 c11b6-preview.png chip → 右栏「文件」tab 一步进入预览页（非文件列表；判据 6 旧文案「交付物子页」已按实测改为「文件」tab），显示二进制警示「⚠ 这是二进制文件（图片、PDF、Office 文档等），无法在栏内预览内容」+「用系统默认程序打开」+「← 返回文件列表」；④ 写 secret.txt + helper.py 不点名 → 实测挂起「c11b6-secret.txt」chip、仅 .py 被过滤（无空态；旧卡判据 5 预期已按实测改写）；⑤ 只写 onlyscript.py 不点名 → 无 chip、空态行「📄 本轮有 1 个产物未在回复中列出」（N=1=produced 总数）；⑥ 无文件回复「1+1=2。」→ 无交付物区无空态行；⑦ 点名存在的 c11b6-ok.md 与不存在的 c11b6-gone.md → 只挂前者（存在性探测），点开右栏文本预览（只读快照提示）；⑧ 生成并点名 c11b6-vanish.md → chip 出现，外部删除后切走再切回 → chip 消失并转空态行「本轮有 1 个产物未在回复中列出」（重挂载重新 probe，缺失 declared 被丢弃、produced 仍 1 条）。源码锚点：`deliverables.ts` mergeDeliverables / pickDeliverableShaped、`MessageList.tsx` DeliverableArea（空态条件）、`openTarget.ts` extractFilePaths、`useDeliverables.ts` probe、ChatPanel openFilePreview。证据：`~/smokedata-c11-1219/artifacts/i07-*`（`i07-ui-evidence.txt`、`i07-source-anchors.txt`）。

### ACC-I-08 · 叫停后不留活体气泡

- **SPEC**：3-40
- **层级**：L1+L2（自动档 `src/components/ChatPanel.stream.test.tsx`；实机档见下）
- **历史卡**：—（无）
- **前置**：机器人总开关已开；已配至少一个可用模型
- **步骤**：
  1. 发一句会连续输出的请求（例如「用 run_python 逐行打印 1 到 500，每行 sleep 0.1 秒」）。
  2. 流式还在跑时点停止键，等 10 秒。
  3. 停止后再等 60 秒，观察消息区。
  4. 切到别的会话再切回来，观察同一条气泡。
- **判据**：
  1. 【可观测】停止后消息区**不出现**任何转圈的活体指示；最后一个助手气泡直接收成终态（不再是「正在思考」）。
  2. 【可观测】停止后 60 秒内消息区不冒出新的「正在思考」气泡（迟到增量不得另开一个活体气泡）。
  3. 【可观测】切走再切回，原气泡仍是终态，活体指示不复活。
  4. 【可观测】已流出的正文保留在原气泡里，不被清空。
  5. 【可审计】`"~/Library/Application Support/com.renshi.wmessage/bot.log"` 中停止后不再有新的流式增量事件（检索命令：`grep -F "bot_stop" "~/Library/Application Support/com.renshi.wmessage/bot.log" | tail -20`，其后不再出现本会话的增量记录）。
- **证据**：截图（停止后 60 秒的同一会话）+ `"~/Library/Application Support/com.renshi.wmessage/bot.log"` 片段（检索命令：`grep -F "bot_stop" "~/Library/Application Support/com.renshi.wmessage/bot.log" | tail -20`）
- **失败处置**：先分清「应用坏了」还是「卡片过期」——前端丢合并窗口里的迟到增量看 `src/components/ChatPanel/streamState.ts` 的终态处理；后端叫停后不推增量看 `src-tauri/src/bot_model_loop/` 的推流闸。
- **缺口补验**：10-26 新增：叫停后不得残留永远转圈的活体气泡 —— 补验点：第 2 步的等待时长必须 ≥60 秒（历史事故是转了 1m32s 才被用户发现），并分别验「停止键」与「/stop」两条入口。**2026-12-21 第十九批实机 PASS（两入口均验；发现并修复 `/stop` 输入禁用缺陷 `99f296a2`）**：停止键入口 trace 908——`B19I08停止键` 10.55 秒点停止，`bot_stop` + `trace.complete status=stopped`，气泡保留 8/50 片+「⏹ 已停止」，停止瞬间/约 10 秒/约 74 秒（≥60 秒）均 stop=false/live=0/spinner=0/n=18/lastLen=249，切走切回仍终态（截图 `i08-01/03/04`）；`/stop` 入口——首轮 trace 909 因回复中 textarea 被 `controlsDisabled` 禁用而无法输入 `/stop`（占位文案与卡片口径都承诺可用，判应用缺陷），先补 InputArea/ChatPanel 两条先红后绿用例，修复为 textarea 仅 `disabled={botDisabled}`（附件仍禁、发送键仍替换停止键），提交 `99f296a2`；复验 trace 910 `B19I08斜杠重验` 流式中输入 `/stop` 回车两次发送成功，`bot_stop` + stopped ms=25589，保留 18/50 片+「⏹ 已停止」+「⏹ 已停 1 条」，约 30 秒/约 69 秒（≥60 秒）/切走切回均无活体复活（截图 `i08-05…08`）；DB msg 5863（trace 908）与 msg 5867（trace 910）均 `turn_status=interrupted` 且末尾保留「⏹ 已停止」；停止后 `bot.log` 无该会话新事件、MockGW 请求数不增。L1 缺口「切走切回原气泡仍终态、已流出正文保留」已由 `eb79a25f` 补齐（stream.test.tsx 新用例）。证据：`docs/realmachine-c11-batch19-2026-12-21.md` / `batch19/c08-*.json`、`c08-slash-db.txt`、`db-i08-slash-snap/` / `b19-shots/i08-*`

### ACC-I-09 · 工具调用收进折叠

- **SPEC**：3-41
- **层级**：L2（自动档（无）；实机档见下）
- **历史卡**：—（无）
- **前置**：机器人总开关已开；已配至少一个可用模型
- **步骤**：
  1. 发一句会连着调多个工具的请求（例如「读一下项目里的 SPEC.md，再用 run_python 数一下它的行数，再把行数写进一个 report.txt」）。
  2. 流式期间盯着工具折叠行标题；等工具跑完再看一次标题。
  3. 点折叠标题展开，看展开态内容。
- **判据**：
  1. 【可观测】工具调用**收在一行折叠标题**里：「🔧 调用工具 N/M」（N = 已完成数，M = 总数），不铺成一排徽章行。
  2. 【可观测】有工具失败时标题里带「· N 失败」（N = 失败数），失败数为 0 时不出现这句。
  3. 【可观测】有工具正在跑时，标题右侧跟一个转圈图标 + 「正在跑 <工具名>」；该工具跑完后这句消失，进度变为 N/M。
  4. 【可观测】展开后是 mono pill 徽章行（每枚显示工具名与状态标），下面紧跟每个工具的入参、结果与单次耗时——没有档位设置，展开即全量。
  5. 【可观测】折叠块恒默认收起（新消息、新会话都一样）；工具有耗时数据时标题里带「· Σ <总耗时>」。输入卡底栏不再有「🔍 执行过程详细度」控件。
- **证据**：截图（折叠态标题 + 展开态徽章行 + 「正在跑 <工具名>」瞬间）
- **失败处置**：先分清「应用坏了」还是「卡片过期」——折叠行与展开明细都看 `src/components/ChatPanel/MessageList.tsx` 的 ToolBadges（单档呈现，无档位分支）。
- **缺口补验**：实机 2026-12-19（macOS arm64；本地 MockGW；夹具在 backup-b7 保护下测后还原）：场景 i09_multi 同回合两个 `run_python` 串行（15s 成功 `print('i09 slow ok')` + 10s `RuntimeError('i09 fail boom')`），trace 902（session `419c4db02bb045c3b0ab4253ffc243f8`）。四帧截图：发送后 1.5s 折叠标题「调用工具 0/2」+ 转圈「正在跑 run_python」（无失败段、无 Σ）；约 19s（工具 2 于 22:50:29.633–39.786 在跑）标题「调用工具 1/2 · Σ 15.1s · 正在跑 run_python」；终态默认收起「▸ 调用工具 2/2 · 1 失败 · Σ 25.2s」（红字 1 失败；Σ 25.2s ≈ 15091+10152ms），终稿「两次工具都已返回，结果见上方折叠块。」；点开折叠标题后徽章行 mono pill「run_python ✓」「run_python ✕」+ 逐工具入参/结果/单耗时（`run_python 15.1s` 入参 `{"code":"import time\ntime.sleep(15)\nprint('i09 slow ok')"}` 结果 `i09 slow ok`；`run_python 10.2s` 入参 `{"code":"import time\ntime.sleep(10)\nraise RuntimeError('i09 fail boom')"}` 结果「脚本退出码 1（未跑成功）」+ Traceback + `RuntimeError: i09 fail boom`），折叠块内可滚动；零失败对照（E-10 会话 `get_current_time` 2/2 成功、duration_ms=0）标题仅「▸ 调用工具 2/2」（无失败段、无 Σ）；输入卡底栏仅有「全放行 / mock-gpt / 默认」、无「执行过程详细度」（AX 查「详细度」0 命中，`InputArea.test.tsx` 钉住退役）。证据：`~/smokedata-c11-1219/artifacts/i09-*`。

### ACC-I-10 · 每条消息带头像

- **SPEC**：3-42
- **层级**：L2（自动档（无）；实机档见下）
- **历史卡**：—（无）
- **前置**：机器人总开关已开；已配至少一个可用模型；设置页个人资料里已设头像
- **步骤**：
  1. 发一句消息，观察用户那条消息的排布。
  2. 等助手回复出来，观察助手那条消息的排布。
  3. 往回翻到更早的消息，看头像是否每条都有。
  4. 把窗口拉窄，看长回复时气泡与头像的关系。
- **判据**：
  1. 【可观测】每条消息都带头像：用户侧头像在**右**、助手侧头像在**左**，两侧头像都是 24px。
  2. 【可观测】头像固定写在 DOM 首位，左右只由行方向一个开关决定（用户侧行 `flex-row-reverse`）—— 两条消息分支不会一边左一边右。
  3. 【可观测】头像复用任务卡 / 计划块同一枚 ActorAvatar，悬停出姓名。
  4. 【可观测】限宽挂在**列容器**上而不是气泡上：长回复时气泡不侵入另一侧头像那一列；用户与机器人共用一条 85% 上限。
  5. 【可观测】操作行（复制 / 移除）仍与气泡同列，不被排到头像那一侧。
- **证据**：截图（同一屏里用户消息与助手消息各一条，标出头像位置与 24px 尺寸）
- **失败处置**：先分清「应用坏了」还是「卡片过期」——渲染看 `src/components/ChatPanel/MessageList.tsx` 的 MsgBubble 首段（ActorAvatar 渲染 + 行方向 class）；上限常量看 `src/components/ChatPanel/constants.ts` 的 BUBBLE_MAX_W_PCT。
- **缺口补验**：2026-12-20 实机回填（macOS arm64；本地 MockGW b10_long 四段长回复；夹具在 backup-b10 保护下测后还原，keyring.rs 临时补丁已回退）：会话 004133a7ae3547849304de0e67a4a899 发两条 B10-I10 消息后逐行量测 18 条（9 用户+9 助手）：18/18 头像为行内 DOM 首位、24x24、rounded-full，用户行 flex-row-reverse=true 而助手行 false；头像与气泡水平不重叠、间距 8px；title 用户「晓峰」、助手「机器人」；列容器 maxWidth 85%；9 条助手操作行（复制/移除）与气泡同列，用户消息无操作行。截图同屏可见四段长回复与左右头像。证据：`~/smokedata-c11-1219/artifacts/i10-*` 与 `docs/realmachine-c11-batch10-2026-12-20.md`。

### ACC-I-11 · 机器人气泡宽度只增不减

- **SPEC**：3-43
- **层级**：L1+L2（自动档 `src/components/ChatPanel/stickyBubbleWidth.test.tsx`（7 例）；实机档见下）
- **历史卡**：M37,M88,W11,V95（全）
- **前置**：机器人总开关已开；已配至少一个可用模型
- **步骤**：
  1. 发一句会调工具的请求，在工具跑着的时候盯着助手气泡的宽度。
  2. 等工具跑完、气泡里只剩正文，再看宽度。
  3. 把窗口收窄到一半，再看同一条气泡。
  4. 切到别的会话再切回聊天页，看宽度下限是否还在。
- **判据**：
  1. 【可观测】同一条助手气泡的宽度在流式过程中**只增不减**：工具折叠行里「正在跑 xxx」把气泡撑宽后，工具跑完不再缩回去。
  2. 【可核对】宽度下限写在气泡所在列的 `min-width` 上，形态为 `min(<下限>px, 85%)` —— 百分比那一半随窗口走，收窄时上限自动取小。
  3. 【可观测】气泡宽度**不超过**列容器那条 85% 上限（用户与机器人同一条），不伸到对面头像底下。
  4. 【可观测】收窄窗口后气泡宽度跟着变窄（不被纯 px 下限顶出上限）。
  5. 【可观测】切走聊天页再切回，同一条气泡的宽度下限仍在（容器隐藏期间量到的宽高全是 0，此时不动下限）。
  6. 【可观测】用户气泡不参与该机制（用户消息内容静态，无跳宽）。
- **证据**：截图（同一条气泡在「工具跑着」与「工具跑完」两帧的宽度对比 + 收窄窗口后的一帧）
- **失败处置**：先分清「应用坏了」还是「卡片过期」——测量与写回逻辑看 `src/components/ChatPanel/stickyBubbleWidth.ts`（ResizeObserver + `min(下限px, BUBBLE_MAX_W_PCT%)`）。
- **缺口补验**：**已验（2026-12-19 第六批实机，L1+L2 全过；夹具在 backup-b6 保护下测后还原）**：会话 e801a8e25ef24d6dbd31bc0164dedb57（trace 912，run_python sleep 8s；宿主截图固定 1366 px 宽，按窗口比例缩放量宽）。帧 A（运行中：「正在思考·第 1 轮 1s」+「调用工具 0/1 · 正在跑 run_python」）助手气泡逻辑宽 265.3pt；帧 B（完成后「调用工具 1/1 · Σ 8.1s」+「完成」）284.6pt（+19.3pt，只增不减）；帧 C（切到「I07 用例8」再切回）仍 284.6pt（未缩回，下限保留）；帧 D（窗口设 960x800，`computer_window_set_frame` 回报 did not settle 但 `computer_window_list` 实测 w33 bounds 960x800 已生效）助手气泡 191.2pt（较 B 缩约 32.8%，占列可用宽 228.2pt 的 83.8% ≤ 85% 上限）；用户气泡同帧仍按 85% 上限（194.0pt），不参与粘性下限。源码锚点：stickyBubbleWidth.ts 的 `min(ceil(floor)px, 85%)`（BUBBLE_MAX_W_PCT=85，constants.ts:51）、ResizeObserver、avail<=0 不写下限、avail 变化先收回下限；stickyBubbleWidth.test.tsx 7 例。证据：`~/smokedata-c11-1219/artifacts/i11-ui-evidence.txt`、`i11-source-anchors.txt`。

### ACC-I-12 · 危险操作确认单一呈现者

- **SPEC**：3-44
- **层级**：L1+L2（自动档 `src/components/ConfirmMap/ConfirmMap.test.tsx`（10 例）；实机档见下）
- **历史卡**：M01,M02,M09,M16（部分）
- **前置**：机器人总开关已开；授权模式在「🛡 授权模式」里设为「弹授权」（ask）；白名单里**没有**目标路径
- **步骤**：
  1. 发一句让机器人读白名单外路径的请求（例如「读一下 /etc/hosts 的内容」）。
  2. 观察弹窗出现的位置与数量；记下倒计时起点。
  3. 点「拒绝」，看弹窗是否消失、界面是否留残影。
  4. 再发一次同样的请求，等倒计时走完不点任何按钮。
  5. 在弹窗出现时切到别的应用视图，看弹窗是否仍然可见。
- **判据**：
  1. 【可观测】同一请求**只弹一次**确认窗，窗口里不出现第二个同样的弹窗（两个呈现者会让同一请求弹两次）。
  2. 【可观测】弹窗带 60s 倒计时（倒计时文本随剩余秒数递减，最后 10 秒转红）。
  3. 【可观测】白名单外路径的弹窗给三选一：允许一次 / 始终允许该目录 / 拒绝。
  4. 【可观测】点「拒绝」后弹窗消失且**不留残影**（不出现点不动的遮罩或透明弹层）。
  5. 【可观测】第 4 步倒计时归零后弹窗自行关闭，机器人按「已拒绝」处理，不会继续读写该路径。
  6. 【可观测】弹窗在**全窗**呈现：切到别的应用视图时它仍然可见（确认可能发生在任何视图下）。
  7. 【可审计】`"~/Library/Application Support/com.renshi.wmessage/bot.log"` 中出现 `bot_fs.ask_denied`（拒绝时）或 `bot_fs.ask_allow_once`（允许一次时）。
- **证据**：截图（确认窗 + 倒计时 + 三选一按钮）+ `"~/Library/Application Support/com.renshi.wmessage/bot.log"` 片段（检索命令：`grep -F "bot_fs.ask_denied" "~/Library/Application Support/com.renshi.wmessage/bot.log" | tail -20`）
- **失败处置**：先分清「应用坏了」还是「卡片过期」——用 `grep -F "bot_fs.ask_denied" src-tauri/src` 确认事件名还在源码里；呈现者唯一性看 `src/components/ConfirmMap/ConfirmMap.tsx`（监听后端 `bot-confirm` 事件，60s 兜底）。
- **缺口补验**：「全窗唯一呈现者」未验：同一请求不得弹两次、答完后不得留残影 —— 补验点：第 1 步的弹窗计数（截屏数弹窗个数 = 1）、第 3 步的残影（拒绝后能立刻点到底下的输入框并正常输入）、第 5 步的自动关闭（倒计时归零后机器人不继续执行）。 **2026-12-22 第二十五批实机 PASS（判据 1-7 + 缺口补验全部通过）**：L1 缺口先由 `bfc8de57` 补齐（`ConfirmMap.test.tsx` 最后 10 秒转红、拒绝后弹窗从 DOM 彻底移除无残留且底层可交互）；实机 Run R 拒绝：弹窗恰 1 个（confirmModals=1/backdrops=1/dialogs=1、挂 body 全窗 1200×768、role=dialog aria-modal、标题「read_text_file文件访问」、detail「访问白名单外路径：/etc/hosts」、倒计时 58s→52s 灰、按钮 close/始终允许该目录/允许一次/拒绝），点拒绝后 backdrops/dialogs/inert 均 0、elementFromPoint=TEXTAREA、真实键盘输入并清空成功，bot.log confirm_denied→`bot_fs.ask_denied`→tool.return「用户未授权访问该路径…」，MockGW 下一请求 last_tool 含 denied 不含 localhost；Run T 超时：切应用内「任务」视图（chatVisible=false）后弹窗仍全窗可见（119 样本 backdrops=1/dialogs=1），倒计时 60→11s 灰、10s 起红（text-red-600 rgb(220,38,38)）、约 60s 自行关闭无残留，bot.log 超时同走 confirm_denied「用户拒绝」（无独立 confirm_timeout 行）→`bot_fs.ask_denied`→tool.return ms=60189「用户未授权…」，机器人答「倒计时结束未获授权，已放弃读取 /etc/hosts。」、折叠「调用工具 1/1 1 失败 Σ 60.2s」；Run A 允许一次：`bot_fs.ask_allow_once | tool=read_text_file | path=/etc/hosts`→tool.return 读到 9 行→气泡「已读取 /etc/hosts（允许一次）。」，allowedDirs 未变。证据：`docs/realmachine-c11-batch25-2026-12-22.md` §二、`batch25/i12-*.json`、`artifacts/b25-shots/i12-*`。

### ACC-I-13 · 会话栏交互

- **SPEC**：3-45
- **层级**：L2（自动档（无）；实机档见下）
- **历史卡**：—（无）
- **前置**：机器人总开关已开；会话栏里至少有 3 条会话
- **步骤**：
  1. 看会话栏顶部的按钮与条目结构；点顶部的「新建对话」。
  2. 点其中一个非当前会话，看它的标记变化。
  3. 用键盘 Tab 走到当前会话条目上，看高亮与朗读属性。
  4. 悬停条目，看删除键出现在哪一行；把标题改长后再看首行显示。
- **判据**：
  1. 【可观测】栏顶是独立的「新建对话」主按钮，占满整行；栏内没有第二个折叠入口（折叠钮只在聊天头部）。
  2. 【可观测】当前会话有**三重标记**：`nm-inset` 底 + 品牌色竖条 + 实心图标（历史会话是空心图标）。
  3. 【可核对】当前会话条目带 `aria-current="page"`（用 DevTools 检查该按钮的属性）。
  4. 【可观测】条目是**两行式**：首行图标 + 标题，次行相对时间（刚刚 / N 分钟前 / N 小时前 / N 天前 / 超 7 天落日期，10px 灰字）；时间左侧留一个与图标同宽的空位，使时间与标题左缘对齐。
  5. 【可观测】删除键贴在**第二行右端**（与时间同一行、底对齐），未显形时不可点（不占行尾点击区），列表因此不因悬停抖动。
  6. 【可观测】栏底显示会话计数（「共 N 个会话」）；没有 `updatedAt` 的行不渲染时间位。
- **证据**：截图（栏顶按钮 + 一条当前会话 + 一条历史会话 + 悬停态删除键 + 栏底计数）
- **失败处置**：先分清「应用坏了」还是「卡片过期」——条目渲染看 `src/components/ChatPanel/SessionRail.tsx`；相对时间文案看 `src/format.ts` 的 relativeTime。
- **缺口补验**：2026-12-20 实机回填（macOS arm64；无 MockGW；夹具在 backup-b9 保护下测后还原）：三重标记逐个确认——切换当前会话后底色 RGB 224/227/234（nm-inset）对历史行 RGB 238/241/246、当前行左缘品牌竖条 RGB 87/100/144（历史行无）、实心图标深色像素 120 对空心 28；当前会话按钮 `aria-current="page"`（Console 实测 `[["BUTTON","","true"],["BUTTON","请严格按顺序调用工具并把每次返回文本原样","page"]]`）；两行式条目时间 10px 灰字（RGB 93/105/132）左缘=标题左缘=237（图标宽 13、占位 w-[13px]）；删除键贴第二行右端（几何 del y 95–115 对第二行 98–113），隐藏态 absolute/opacity=0/pointer-events=none 不占点击区，悬停截图见第 6 行；栏底「共 124/125 个会话」；栏顶新建对话按钮占满内容宽 211、railCollapse=0 仅头部 1 个折叠钮；判据 6 后半句因 updated_at INTEGER NOT NULL（238/238 非空）无实机空值行，按源码守卫 SessionRail.tsx:93 核对。证据：`~/smokedata-c11-1219/artifacts/i13-*` 与 `docs/realmachine-c11-batch9-2026-12-20.md`。

### ACC-I-14 · 会话条目首行用满整宽

- **SPEC**：3-46
- **层级**：L2（自动档（无）；实机档见下）
- **历史卡**：—（无）
- **前置**：机器人总开关已开；会话栏里至少有一条**标题较长**的会话（如超过 12 个汉字）
- **步骤**：
  1. 找一条长标题的会话条目，**不悬停**，看首行标题能显示到几个字。
  2. 把鼠标悬停到该条目上，看首行标题是否被删除键压掉一截。
  3. 用 DevTools 量首行标题元素的可用宽度。
- **判据**：
  1. 【可观测】未悬停时首行标题用满整行宽度（不留删除键的预留）。
  2. 【可核对】预留只落在第二行：首行那一行**没有** `pr-7`；第二行（时间行）有 `pr-7`。
  3. 【可观测】悬停显形删除键后，首行标题可见宽度不变（删除键在第二行右端，不压首行）。
  4. 【可核对】长标题在 224px 栏里未悬停时可见字数明显多于悬停态的旧行为（对照口径：整行预留会白丢 28px）。
- **证据**：截图（同一条长标题条目，未悬停 / 悬停两帧）+ DevTools 量宽截图
- **失败处置**：先分清「应用坏了」还是「卡片过期」——看 `src/components/ChatPanel/SessionRail.tsx` 的两行 class：首行是 `flex min-w-0 items-center gap-1.5`，次行才带 `pr-7`。
- **缺口补验**：2026-12-20 实机回填（macOS arm64；本地 MockGW；夹具在 backup-b10 保护下测后还原，keyring.rs 临时补丁已回退）：20 字长标题行（第 2 行）未悬停时首行宽 188（按钮 198、栏 rail 224），首行 paddingRight 0px 且无 pr-7，次行 pr-7=28px；真实悬停该行（成为当前并悬停）时删除键在第二行右端显形（20x20 absolute，l2 [219,146,186,15] 对 del [382,144,20,20]），首行标题宽 186、标题 text 宽 167，与当前行非悬停对照的 167 相同（可见宽度不被删除键压缩）。证据：`~/smokedata-c11-1219/artifacts/i14-*` 与 `docs/realmachine-c11-batch10-2026-12-20.md`。

### ACC-I-15 · 会话活跃时间随清空推进

- **SPEC**：3-47
- **层级**：L2（自动档 `src/components/ChatPanel.session.test.tsx`；实机档见下）
- **历史卡**：—（无）
- **前置**：机器人总开关已开；会话栏里至少有 2 条会话，其中一条排在后面
- **步骤**：
  1. 在排在后面的那条会话里发一句消息，等它出现在列表靠前位置。
  2. 记下它当前的相对时间位置。
  3. 在这条会话里执行 `/clean` 清空对话。
  4. 看这条会话在列表里的排序位置与相对时间。
  5. 查库看该会话的 `updated_at`。
- **判据**：
  1. 【可观测】`/clean` 后该会话在列表里**排到了活跃时间最新的一档**（清空也算一次会话活动），不是留在旧位置。
  2. 【可观测】`/clean` 后该会话的相对时间变成「刚刚」，会话条目本身仍在列表里（会话保留、只清消息）。
  3. 【可核对】`sqlite3 "~/Library/Application Support/com.renshi.wmessage/wmessage.db" "select id, updated_at from bot_sessions order by updated_at desc"` 中该会话的 `updated_at` 不小于清空前，且与其它会话相比排在前面。
  4. 【可核对】`sqlite3 "~/Library/Application Support/com.renshi.wmessage/wmessage.db" "select count(*) from bot_messages where session_id='<该会话 id>'"` 返回 0（消息真的清掉了）。
  5. 【可核对】删消息与更新时间写在同一事务里：清空后库里不会出现「消息还在但时间没动」或「时间动了但消息还在」的半截状态。
- **证据**：截图（`/clean` 前后的会话栏排序）+ sqlite 查询输出
- **失败处置**：先分清「应用坏了」还是「卡片过期」——落库侧看 `src-tauri/src/db/bot_history.rs` 的清空事务（删消息与推 `updated_at` 同一事务）；前端调用看 `src/components/ChatPanel/useChatSend.ts` 的 `/clean` 分支。
- **缺口补验**：2026-12-20 实机回填（macOS arm64；本地 MockGW 控制发送回「（mock 默认回复）」；夹具在 backup-b11 保护下测后还原，keyring.rs 临时补丁已回退）：**失败（判据 1/2 失败，开 B-19）**——控制发送：原第 123 位会话 166056740eab4d53850375ea7155d8b0 发送后 DB updated_at 1794157332042→1797731054765、消息 2→4、DB 排序第 1，但会话栏既未前移也未改相对时间；`/clean`：目标会话 5731840625924be49399ad1570450ca1（原第 116 位、updated_at=1794724167403、消息 10 条）执行后 DB updated_at=1797731192381、消息 0 条、DB 排序第 1、删除与更新时间同一事务（`bot_history.rs:702-733`；判据 3/4/5 通过），但会话栏仍停在 2026-11-15 旧位等待数分钟不变，重载页面后才排首位并显示「5 分钟前」（判据 1/2 失败）。根因：`ChatPanel` 的 sessions 状态只在挂载初始化与 execute-task 收尾重载，`useChatSend.ts` 的发送完成与 `/clean` 成功分支未更新本地 updatedAt/排序也未重载会话列表（缺陷 B-19）。证据：`~/smokedata-c11-1219/artifacts/i15-sessions-before.txt`、`i15-db-after.txt`、`artifacts/b11-shots/i15-01…05` 与 `docs/realmachine-c11-batch11-2026-12-20.md`。**第十二批复验（2026-12-20 同批回写）：通过（判据 1-5 全过）**——B-19 修复提交 `de17c17e`（`touchSession` 置顶接入 `runChat` 成功分支与 `/clean` 成功分支，先红后绿 3 条组件用例）后实机复验（macOS arm64；本地 MockGW；夹具在 backup-b12 保护下测后还原，keyring.rs 临时补丁已回退）：发送场景会话 166056740eab4d53850375ea7155d8b0 原停 2026-11-09 旧位，发送后 MockGW 回复，**未重载页面**滚顶即见其排首位并显示「刚刚」，DB updated_at 1794157332042→1797734828420、消息 2→4、DB 排序第 1；`/clean` 场景会话 5731840625924be49399ad1570450ca1 原停 2026-11-15 旧位、10 条消息，执行后消息视图立即清为欢迎页，**未重载页面**滚顶即见其排首位显示「刚刚」、A 第二显示「刚刚」，DB updated_at 1794724167403→1797734881704、消息 10→0、DB 排序 B→A；删消息与推 `updated_at` 仍为同一事务（`bot_history.rs:702-733`）。证据：`~/smokedata-c11-1219/artifacts/b12-shots/i15-01…06`、`i15-db-before.txt`、`i15-db-after-send.txt`、`i15-db-after.txt` 与 `docs/realmachine-c11-batch12-2026-12-20.md`。

### ACC-I-16 · 会话栏可折叠

- **SPEC**：3-48
- **层级**：L2（自动档（无）；实机档见下）
- **历史卡**：—（无）
- **前置**：机器人总开关已开；聊天页已打开
- **步骤**：
  1. 点聊天头部左侧的折叠钮。
  2. 重载聊天页，看会话栏是展开还是收起。
  3. 完全退出应用再启动，进聊天页看会话栏状态。
  4. 再点一次折叠钮把它展开。
- **判据**：
  1. 【可观测】聊天头部左侧**只有这一个**折叠钮（侧栏收起即卸载，栏内不再有第二个入口）。
  2. 【可观测】点它会话栏整栏消失，聊天主体占满宽度；按钮的 aria-label 在「收起会话栏」/「展开会话栏」之间切换。
  3. 【可核对】折叠态存 localStorage 的 `chat-rail-open`（值为 `0`），重载与重启后保持收起。
  4. 【可观测】默认展开（localStorage 里没有 `chat-rail-open` 时会话栏是展开的）。
  5. 【可核对】重新展开后 localStorage 的 `chat-rail-open` 变回 `1`。
- **证据**：截图（展开态 + 收起态各一张）+ DevTools Application 面板里的 `chat-rail-open`
- **失败处置**：先分清「应用坏了」还是「卡片过期」——折叠态读写看 `src/components/ChatPanel/useChatRail.ts`（读 `chat-rail-open !== "0"` 判展开）。
- **缺口补验**：2026-12-20 实机回填（macOS arm64；无 MockGW；夹具在 backup-b9 保护下测后还原）：基线 localStorage 无 chat-rail-open（6 键：chat-ctx-open、wm.home.kpi.snapshot、wmessage-bubble-style、wmessage-chat-drafts、wmessage-chat-last-session、wmessage-theme）→ 默认展开；点击头部唯一折叠钮后整栏卸载、聊天主体占满宽度，按钮 aria-label 收起会话栏/展开会话栏切换（railCollapse=0、header 仅 1 个）；chat-rail-open 写 0，重载（location.reload 回首页再进聊天）仍收起且值仍 0；**完全退出应用**（pkill -x wmessage 确认无进程）后重启（PID 11341）进聊天页仍收起且 localStorage 仍 0；重新展开后变回 1；WebKit Inspector Storage→Local Storage 截图分别记录 chat-rail-open=0/1（sqlite 只读解码一致）。证据：`~/smokedata-c11-1219/artifacts/i16-*` 与 `docs/realmachine-c11-batch9-2026-12-20.md`。

### ACC-I-17 · 右侧上下文栏

- **SPEC**：3-49
- **层级**：L1+L2（自动档 `src/components/ChatPanel/ContextRail.test.tsx`（22 例）；实机档见下）
- **历史卡**：M33,M58,M59,M60（部分）
- **前置**：机器人总开关已开；右侧栏默认收起；本会话写过至少一个文件
- **步骤**：
  1. 点聊天头部右侧的展开钮，打开右侧栏；看三个图标分类（任务 / 文件 / 子 Agent）。
  2. 切到「文件」页，看「改动」「交付物」两个子页。
  3. 在「改动」子页点一个改过的文件，看预览面是 diff 还是全文；点「返回文件列表」退回。
  4. 从聊天气泡下方的交付物区点一个交付物，看落在哪个子页、预览面是哪一面。
  5. 在「子 Agent」页点一条子 agent 记录，看详情面板。
  6. 拖窄窗口，看右侧栏宽度。
- **判据**：
  1. 【可观测】右侧栏是聊天主体的**兄弟节点**（不是头部的子节点），展开后聊天主体仍占剩余空间，两者按 2:1 分。
  2. 【可核对】右侧栏宽度兜底为 min 240px / max 420px（极窄或极宽窗口下都守这条）。
  3. 【可观测】栏顶三个图标分类：任务 / 文件 / 子 Agent；切类别不打断对话（主对话留在原位）。
  4. 【可观测】「文件」页分「改动」「交付物」两个子页：改动页是本会话动过的文件（±行 / diff / 回滚，完整清单只此一处），交付物页是本会话的产物。
  5. 【可观测】预览看哪一面**由点击来源决定**：从改动清单点进去看 diff，从交付物区点进去看内容（配套说明文档也在改动清单里，按「在不在清单里」判就会把交付物打开成 diff）。
  6. 【可观测】点交付物是一次跳转：栏打开 + 切到交付物子页 + 就地预览，不先跳列表。
  7. 【可观测】子 agent 页点条目打开只读详情（目标 / 状态 / profile / 起止 / 用时 / trace / 执行详情窗），详情里没有干预入口（取消钮只留在列表行）。
  8. 【可核对】右侧栏默认收起，开合态存 localStorage 的 `chat-ctx-open`。
- **证据**：截图（三个分类各一张 + 改动页 diff + 交付物页预览 + 子 agent 详情）+ DevTools 里的 `chat-ctx-open`
- **失败处置**：先分清「应用坏了」还是「卡片过期」——栏体看 `src/components/ChatPanel/ContextRail.tsx`；开合态与子页落点看 `src/components/ChatPanel/useChatRail.ts`。
- **缺口补验**：10-27 拆双子页后：改动/交付物双子页切换、点击来源决定预览面未验 —— 补验点：第 4 步与第 5 步必须是**同一个文件**（配套说明文档最稳），从两个入口点进去看到的预览面必须不同（diff vs 内容）。 **2026-12-22 第二十五批实机 PASS（判据 1-8 + 缺口补验全部通过）**：L1 缺口先由 `bfc8de57` 补齐（`ChatPanel.test.tsx` chat-ctx-open 默认收起与持久化、`ContextRail.test.tsx` 宽度兜底 min240/max420 与 flex-1、`ChatPanel.usage.test.tsx` 气泡交付物一次跳转）；实机：右侧栏是聊天主体兄弟节点（1200 窗子节点 会话栏 224/主体 467/上下文栏 245、inHeader=false、主体:栏≈1:1.9、style min-width 240px/max-width 420px；950 窄窗栏 240 主体 222；1880 宽窗栏 420 主体 972）；流式中依次切任务→文件→子 Agent，live「正在思考 · 第 1 轮」持续、正文 23→…→110 字持续增长、气泡数不变、终态完整 119 字；文件页 tablist「文件分类」含改动/交付物两 tab，同一文件 b25-i17-配套说明.md 从改动列表点入为 diff 面（---/+++/@@ +4 −0 + 看全文），从交付物 tab 与气泡交付物 chip 点入为只读内容预览面（+ 看改动），返回列表各自选中态保持；收起态点气泡 chip 13ms 内一次跳到文件预览（无中间列表态）；子 agent 详情仅 3 tab +「返回子 agent 列表」无取消钮，返回列表可再点入；chat-ctx-open 清键重载默认收起（S0 自带 1 已披露）→展开写 1→收起写 0。口径：改动/交付物页无回滚按钮（回滚在 TodoCard 执行痕迹与气泡「撤回到此」），改动详情提供「看全文」只读快照；窄窗 950 受 min240 兜底不再 2:1；在途 rail 列表行取消钮由 L1 与共享组件覆盖，气泡条带取消钮实测（I-06）。证据：`docs/realmachine-c11-batch25-2026-12-22.md` §二、`batch25/i17-*.json`、`artifacts/b25-shots/i17-*`。

### ACC-I-18 · 阅读带限宽

- **SPEC**：3-50
- **层级**：L2（自动档（无）；实机档见下）
- **历史卡**：—（无）
- **前置**：机器人总开关已开；聊天页窗口宽度明显大于 760px
- **步骤**：
  1. 把主窗口拉宽到 1400px 以上，聊天页发一句长消息。
  2. 用 DevTools 量消息区内容容器的宽度。
  3. 看输入卡与消息区是否共用同一条居中带。
  4. 把窗口收窄到 700px 以下再看一次。
- **判据**：
  1. 【可核对】消息区内容容器宽度 = 760px（class `max-w-[760px]`），且在容器里水平居中（`mx-auto`）。
  2. 【可观测】窗口宽于 760px 时正文不贴着窗口右缘，正文行宽保持在 760px 内。
  3. 【可观测】输入卡与消息区在同一条居中带上（两者左右缘对齐）。
  4. 【可核对】窗口窄于 760px 时容器宽度跟随窗口变窄（`w-full`），不被 760px 撑破，滚动条仍占满容器宽。
- **证据**：截图（宽窗口下的消息区与输入卡）+ DevTools 量宽截图
- **失败处置**：先分清「应用坏了」还是「卡片过期」——看 `src/components/ChatPanel/MessageList.tsx` 的 760px 容器 class 与输入卡容器的同一上限。
- **缺口补验**：2026-12-20 实机回填（macOS arm64；本地 MockGW b10_long 长回复；夹具在 backup-b10 保护下测后还原，keyring.rs 临时补丁已回退）：全页仅 2 个 max-w-[760px] 容器（消息带 + 输入卡，class 均 mx-auto w-full max-w-[760px]）；1480 宽窗 msg/input outerW 均 760=maxW，msg 在 clientW 995 内容盒居中（566..1326）、正文最长气泡 643px；950 窄窗（tauri.conf.json minWidth=950 无法压到 700 以下，取 950：中栏 478<700、内容容器 465<760）msg 465 跟随变窄、scrollW=clientW=465 无横向溢出；短会话无滚动条对照（Inspector 拆为独立窗口，避免停靠压缩高度制造假滚动条）scroll offsetW=clientW=478、clientH=scrollH=563，msg 与 input 均 448..926、msgGap/inGap 均 [0,0]。注：18 条消息会话有 13px 纵向滚动条，导致宽窗中心差 6px、窄窗右缘差 13px，属滚动条占宽（无滚动条对照完全对齐）。证据：`~/smokedata-c11-1219/artifacts/i18-*` 与 `docs/realmachine-c11-batch10-2026-12-20.md`。

### ACC-I-19 · 聊天头部

- **SPEC**：3-51
- **层级**：L2（自动档（无）；实机档见下）
- **历史卡**：—（无）
- **前置**：机器人总开关已开；会话栏里至少有 2 条会话
- **步骤**：
  1. 切到不同会话，看头部标题。
  2. 发一句长请求，在流式期间盯住头部。
  3. 回到流式进行中的那条会话，往回翻到旧消息，看头部与眼前内容是否对得上号。
- **判据**：
  1. 【可观测】头部标题**常驻**，显示当前会话标题；切到历史会话后标题跟着换（不靠侧栏高亮反推自己在哪）。
  2. 【可观测】头部只有三个图标钮：计划面板钮（ListTodo）、右侧栏展开钮，加上左侧的会话栏折叠钮；标题本身不承载任何活体指示。
  3. 【可观测】流式进行中头部**不出现**「正在思考」/「正在回复」字样，也不出现转圈指示 —— 活体指示只在最后一条助手气泡内。
  4. 【可观测】往回翻旧消息时头部不跟着变（头部不随消息区滚动切换内容）。
- **证据**：截图（流式进行中的头部 + 同一屏的助手气泡活体指示）
- **失败处置**：先分清「应用坏了」还是「卡片过期」——头部结构看 `src/components/ChatPanel/ChatPanel.tsx` 的 header 块；活体指示搬进气泡是 10-18 的改动，若头部又出现指示即判失败。
- **缺口补验**：2026-12-20 实机回填（macOS arm64；本地 MockGW b10_stream 延迟 30s 后才发 SSE；夹具在 backup-b10 保护下测后还原，keyring.rs 临时补丁已回退）：header 恒 3 个按钮（aria-controls 为 chat-session-rail / chat-plan-panel / chat-context-rail），依次切三会话 h2 文本跟随（当前会话：请只回复四个字：探活成功 → 请先用 apps_list 看一下我的程 → 请严格按顺序调用工具并把每次返回文本原样）；在 18 条消息会话发 B10-I19 后流式 30s 期间，header.innerText 不含「正在思考」/「正在回复」、header 内无 .wmsg-activity 或转圈，唯一活体指示在最后一条助手气泡内（inHead=false、inBot=true、y=573 远大于 headBottom=52），头部截图与气泡活体同屏；流式进行中往回翻旧消息（scrollTop 7598→6798）头部标题与 y 位置不变（headTop=24/headBottom=52）；完成后活体指示消失（ac=[]）；点计划钮展开 #chat-plan-panel 浮层（执行计划/后台任务/环境信息），再点收起。注：步骤 3「回到流式进行中的会话」时机上为流式期间留在该会话内上翻旧消息，跨会话标题切换在步骤 1 验证。证据：`~/smokedata-c11-1219/artifacts/i19-*` 与 `docs/realmachine-c11-batch10-2026-12-20.md`。

### ACC-I-20 · 输入卡底栏三件套

- **SPEC**：3-52
- **层级**：L1+L2（自动档 `src/components/ChatPanel/InputArea.test.tsx`（13 例）+ `src/components/ChatPanel/chatLayout.test.ts`（5 例）；实机档见下）
- **历史卡**：—（无）
- **前置**：机器人总开关已开；已配至少一个可用模型；已配至少两个可用模型条目（便于验快切）
- **步骤**：
  1. 看输入卡底栏，依次点三个控件：🧠 模型下拉、⚡ 推理强度、🛡 授权模式。
  2. 展开 🛡 授权模式，看两档顺序与每档说明。
  3. 选「全放行」（yolo），看 pill 颜色；再切回「弹授权」。
  4. 发一句触发白名单外写盘的请求，核对授权档位确实生效。
  5. 在设置页并发改动白名单后，回到聊天窗改授权档位，再回设置页看白名单是否被覆盖。
  6. 用 🧠 下拉切到另一个模型，再发一句。
  7. 两侧栏都展开，把窗口拖到最窄，再慢慢拉宽；中途切到一个名字很长的模型再拖一次。
- **判据**：
  1. 【可观测】输入卡底栏三件套齐全：🧠 模型下拉、⚡ 推理强度（会话级覆盖，不回写）、🛡 授权模式；不再有「🔍 执行过程详细度」控件（已退役，工具明细恒单档呈现，见 ACC-I-09）。
  2. 【可观测】🛡 下拉两档**由严到宽**排列：弹授权（ask）/ 全放行（yolo）。
  3. 【可观测】每档都带一句完整语义；「弹授权」档必须写全「白名单内静默放行，白名单外弹授权窗」——白名单判定在档位之前，只写「白名单外弹窗」会让人以为它什么都弹。
  4. 【可观测】选中「全放行」时 pill 转警示色（danger 描边与文字），其余档位为普通描边。
  5. 【可审计】改档位后 `"~/Library/Application Support/com.renshi.wmessage/bot.log"` 出现 `bot.perm_mode_set`（带 `mode` 字段）；写盘走窄命令 `bot_set_perm_mode`，不是整份替换的 `bot_set_config`。
  6. 【可核对】退役值（`strict`/`auto`）与非法档位值按 `ask` 归一，不得当成 `yolo` 落盘（直接调 `bot_set_perm_mode` 传 `mode="strict"` 与 `mode="bogus"`，随后读回 `bot-config.json` 的 `perm_mode` 应为 `ask`）。
  7. 【可核对】第 5 步并发改白名单后，聊天窗改授权档位**不覆盖**设置页的白名单与开关（设置页的白名单条目仍在）。
  8. 【可观测】🧠 下拉可切模型：切换后 pill 上的模型名跟着变，下一轮回复由新模型作答（协议分组标注为「OpenAI 兼容」/「Anthropic 兼容」）。
  9. 【可观测】窗口拖不到 950px 以下；最窄时底栏是一行全图标（＋ / 🛡 / 🧠 / ⚡ / 发送），互不重叠、不换行、没有 ⋯ 菜单；拉宽过程中文字按 推理强度 → 授权 → 模型 的顺序依次回来；长模型名会比短模型名更早图标化。
  10. 【可观测】图标态悬停：🧠 显示「切换模型（当前：<全名>）」，🛡 显示档位全称与说明；推理强度被会话覆盖时 ⚡ 右上角有小圆点。
- **证据**：截图（底栏三件套 + 🛡 两档下拉 + yolo 警示色 pill）+ `"~/Library/Application Support/com.renshi.wmessage/bot.log"` 片段（检索命令：`grep -F "bot.perm_mode_set" "~/Library/Application Support/com.renshi.wmessage/bot.log" | tail -20`）
- **失败处置**：先分清「应用坏了」还是「卡片过期」——用 `grep -F "bot.perm_mode_set" src-tauri/src` 确认事件名还在源码里；两档语义文案看 `src/components/ChatPanel/constants.ts` 的 PERM_LABELS / PERM_HINTS / PERM_ORDER。
- **缺口补验**：授权模式两档在输入卡内直接改、乐观更新失败回滚未验 —— 补验点：乐观更新失败回滚要在**落盘失败**时验（把 `"~/Library/Application Support/com.renshi.wmessage/bot-config.json"` 临时改成只读或用不可写路径逼 invoke 失败），此时 pill 必须弹错并**回滚**到旧档位，不许留在假绿状态。**2026-12-21 第十九批实机 PASS（判据 1-10 + 回滚补验全部通过）**：底栏五件齐全无「详细度」；🛡 两档 ask/yolo 完整语义与 yolo danger pill（`i20-yolo-pill.json`）；`bot.perm_mode_set` 6 行（mode=yolo/ask、strict/bogus 归一 ask 两条 mode=ask）、全程 `bot_set_config` 0 次；ask 档写白名单外弹确认窗、拒绝后 `bot_fs.ask_denied_write` 且文件未生成，yolo 档直写 `b19-i20-yolo.txt` 24 字节并记 `bot_fs.yolo_allow_write`；设置页白名单追加 `/private/tmp/b19-allow` 后聊天切档不覆盖（`i20-settings-whitelist-after.json`）；切 MockGW 19 备→mock-gpt-2、MockGW 19 协议→mock-claude `/v1/messages` 正常作答；窗口夹在 950、底栏 row 200 无重叠/换行/⋯，长模型比短模型更早图标化（`i20-composer-*.json`、`i20-long-*.json`）；图标态悬停文案与 ⚡ 6×6 覆盖圆点命中且覆盖前后 config sha 不变。**回滚**：`chflags uchg bot-config.json` 后点全放行 → IO_ERROR 弹错（截图 `i20-10-rollback.jpg`）、pill 回滚「弹授权」、config 仍 ask、`bot.perm_mode_set` 计数 6 未增，已 `chflags nouchg`。**口径注记**：拉宽文字回归实测顺序 模型→授权→推理强度（与 SPEC 逐级图标化让位顺序 推理强度→授权→模型互逆），判据 9 的「依次回来」措辞与 SPEC/实现相反，以 SPEC 让位顺序为准并在批次报告记录，未改判据原文；L1 缺口（档位语义/协议分组/悬停文案）已由 `eb79a25f` 补齐（InputArea.test.tsx 3 例）。观察项：🛡 下拉「弹授权」标签换两行；自检默认文案不影响判据。证据：`docs/realmachine-c11-batch19-2026-12-21.md` / `batch19/i20-*.json` / `b19-shots/i20-01…10`

### ACC-I-21 · 输入区草稿按会话隔离且跨卸载存活

- **SPEC**：3-53
- **层级**：L1+L2（自动档 `src/App.test.tsx`；实机档见下）
- **历史卡**：M20（全）
- **前置**：机器人总开关已开；会话栏里至少有 2 条会话
- **步骤**：
  1. 在会话 A 的输入框里打「AAA 未发送」，切到会话 B。
  2. 在会话 B 的输入框里打「BBB 未发送」，切回会话 A。
  3. 切到设置页再切回聊天页（面板被卸载过）。
  4. 完全退出应用再启动，进聊天页看两个会话的输入框。
  5. 在会话 A 把草稿发出去，看输入框与存储条目。
  6. 删掉会话 B，看它那条草稿的存储条目。
- **判据**：
  1. 【可观测】会话 A 的输入框只显示「AAA 未发送」，会话 B 只显示「BBB 未发送」——草稿按会话各存一份，不串台。
  2. 【可核对】草稿落在 localStorage 的 `wmessage-chat-drafts`，键是会话 id、值含 `text` / `files` / `refs` 三段。
  3. 【可观测】第 3 步（面板被卸载）与第 4 步（应用重启）后草稿仍在。
  4. 【可核对】发出去即清空：发送后该会话在 `wmessage-chat-drafts` 里的条目被移除，输入框为空。
  5. 【可核对】空草稿不落盘：库里不残留空条目（只有非空会话才有键）。
  6. 【可核对】删会话连带清草稿：第 6 步后 `wmessage-chat-drafts` 里不再有被删会话的键。
  7. 【可核对】待发附件与待发任务引用同样按会话隔离并随草稿一起落盘（`files` / `refs` 两段不丢）。
- **证据**：截图（A/B 两个会话的输入框内容）+ DevTools Application 面板里的 `wmessage-chat-drafts`
- **失败处置**：先分清「应用坏了」还是「卡片过期」——草稿读写看 `src/components/ChatPanel/chatDrafts.ts`（键名 `wmessage-chat-drafts`、空草稿剪除、脏数据归一）。
- **缺口补验**：—（本行历史覆盖度为「全」；补验点：第 4 步要**完全退出应用**再启动（重载只验到浏览器存储）；第 6 步要确认删的是「有草稿」的那条会话）。**2026-12-22 第二十四批实机 PASS（判据 1-7 + 缺口补验通过）**：L1 缺口先由 `6247d02f` 补齐（`ChatPanel.send.test.tsx` 草稿含附件与任务引用按会话隔离并随草稿落盘/重挂载恢复、删除会话连清草稿，新建 `chatDrafts.test.ts` 4 例：空草稿剪除与三段原样读回/坏 JSON 归一/脏字段归一/写失败静默）；实机 A 新会话 `77b19d8e…` 带任务引用（B24I21 引用任务）+ 原生选文件 `b24-draft-attach.txt` + 文本「AAA 未发送」，localStorage `wmessage-chat-drafts` A 键 `{text,files,refs}` 三段齐；B 会话初始无键（空草稿不落盘），加引用（B24I03 逐步执行慢任务）+「BBB 未发送」后 B 键独立存在，来回切 A/B 草稿与 chip 不串台；设置叠层返回与切首页再回聊天草稿仍在（主窗 ChatPanel 常挂载 hidden 切换，未真正卸载）；Cmd+Q 完全退出（bot.log 13:48:19.342 `app_exit_cleanup | api_stopped=true …`）后重启，A 文本+附件/引用 chip、B 文本+引用 chip 全复原（实际 WebKit 数据源 `~/Library/WebKit/wmessage/…/nkrT…/LocalStorage/localstorage.sqlite3` 快照含 A/B 两键）；发送 A 后输入框与 chips 清空、A 键移除，用户气泡与 MockGW 请求 15 载荷含 `[附件文件]` 路径块与 `[已选任务]` id/标题块，trace 906 正常答复；切 B 删除并点原生确定后 B 从栏消失（railCount 133→132）、B 键移除。口径：步骤 3「面板被卸载」在主窗口常挂载下只能验到草稿保留，真正卸载由步骤 4 完全退出重启 + L1 重挂载恢复用例覆盖；证据：`docs/realmachine-c11-batch24-2026-12-22.md` §二/§三、`batch24/i21-*.json`、`artifacts/b24-i21-*`、`artifacts/b24-shots/i21-*`。

### ACC-I-22 · 空会话引导

- **SPEC**：3-54
- **层级**：L2（自动档（无）；实机档见下）
- **历史卡**：—（无）
- **前置**：机器人总开关已开；会话栏里当前会话是**没有任何消息**的空会话
- **步骤**：
  1. 点「新建对话」，进入空会话，看引导卡。
  2. 点第一枚起始短语。
  3. 看输入框与消息区。
  4. 点第二枚与第三枚短语，重复观察。
- **判据**：
  1. 【可观测】空会话里消息区显示引导卡：一个图标 + 说明文字「和机器人说点什么」+ 一行副说明。
  2. 【可观测】引导卡上有三枚可点击的起始短语，恰为「列出我当前的任务」「把今天的安排整理成清单」「帮我写一条周报」。
  3. 【可观测】点短语只把文字**填进输入框**，**不自动发送**：消息区仍无消息，输入框里出现该短语原文，可继续编辑。
  4. 【可观测】三枚短语各自独立，点第二枚不会叠加第一枚（输入框被替换不是拼接）。
  5. 【可观测】会话里有消息后，引导卡消失（不再与消息区并存）。
- **证据**：截图（空会话引导卡 + 点短语后输入框有字、消息区仍空）
- **失败处置**：先分清「应用坏了」还是「卡片过期」——引导卡与三枚短语看 `src/components/ChatPanel/MessageList.tsx` 的 STARTERS 与 EmptyState；点击只填不发看 `src/components/ChatPanel/ChatPanel.tsx` 的 `onPickStarter={setInput}`。
- **缺口补验**：2026-12-20 实机回填（macOS arm64；无 MockGW；夹具在 backup-b9 保护下测后还原）：点「新建对话」进入空会话（session 204ddf3ad4444601b71e80c763419d3f，0 条消息），引导卡显示 Bot 图标+「和机器人说点什么」+副说明「问我任务、进度、安排，或直接让我动手（输入 / 看可用命令）」+恰三枚短语「列出我当前的任务」「把今天的安排整理成清单」「帮我写一条周报」；点第一枚后输入框出现该句、消息区仍空，等待 5 秒后 DB bot_messages 计数 0 且 bot.log 当日 0 条 llm.request；再点第二/第三枚输入框分别被替换为对应句（不叠加，草稿仅最终「帮我写一条周报」）；切到非空会话后消息区只显示历史消息、引导卡与三枚短语消失（AX 查询 0 匹配）。证据：`~/smokedata-c11-1219/artifacts/i22-*` 与 `docs/realmachine-c11-batch9-2026-12-20.md`。

### ACC-I-23 · 一次执行 = 一个新会话

- **SPEC**：3-55
- **层级**：L2（自动档 `src-tauri/tests/task_chat_exec.rs`；实机档见下）
- **历史卡**：—（无）
- **前置**：机器人总开关已开；已配至少一个可用模型；有一张可执行的任务卡
- **步骤**：
  1. 记下当前会话列表（会话数与各条标题）。
  2. 在任务卡上点 🤖 执行按钮，等执行结束。
  3. 看会话列表新增了什么；点进那条新会话。
  4. 建一条定时任务（每天），把时间设到 1 分钟后，等它自动跑完。
  5. 看会话列表新增了什么。
- **判据**：
  1. 【可观测】任务卡 🤖 执行后，会话列表**新增一条会话**，标题以「📋 任务：」开头（后接任务标题前 30 字）；执行不发生在当前会话里。
  2. 【可观测】点进新会话，第一条消息是应用拼装的任务块（带任务 id 与标题），随后是本轮执行的结果。
  3. 【可观测】定时任务到点执行后，会话列表**又新增一条会话**，标题以「⏰ 定时：」开头（不是复用已有会话）。
  4. 【可核对】`sqlite3 "~/Library/Application Support/com.renshi.wmessage/wmessage.db" "select id, title, is_subagent from bot_sessions order by created_at desc limit 5"` 中两条新会话的 `title` 前缀分别为「📋 任务：」与「⏰ 定时：」，`is_subagent=0`（非子 agent）。口径注记（2026-12-20 第十四批）：原判据的 `is_exec` 列已退役，现行 `bot_sessions` schema 无该列（原 SQL 实测报 `no such column: is_exec`），执行会话身份以标题前缀 + `execute_task` / `trace.start`（带 `session_id` 与 `task_id`）核对。
  5. 【可核对】一次执行只对应**一条**新会话（第 2 步与第 4 步各自只 +1 条，不多不少）。
  6. 【可审计】`"~/Library/Application Support/com.renshi.wmessage/bot.log"` 中本轮执行有 `llm.request` 与 `llm.usage` 记录，事件归属新会话（口径注记 2026-12-20 第十四批：`llm.request` / `llm.usage` 行内不带 `session_id`，归属靠同一 trace 区间包夹——`trace.start` 带 `session_id` / `origin=manual|scheduled` / `task_id`，到 `trace.complete` 之间夹着本轮的 `llm.request` / `llm.response` / `llm.usage`）。
- **证据**：截图（执行后的会话列表两条新会话 + 新会话内的任务块与结果）+ sqlite 查询输出
- **失败处置**：先分清「应用坏了」还是「卡片过期」——会话创建口径看 `src-tauri/src/bot_chat/exec.rs`（标题前缀三档：📋 任务：/ ⏰ 定时：/ 📦 批量：）；前端触发看 `src/components/ChatPanel/ChatPanel.tsx` 的 `bot_execute_task` 调用。
- **缺口补验**：无实机卡：任务卡 🤖 与定时执行统一走新会话 —— 补验点：定时任务必须**真的到点跑**（把触发时间设到最近一分钟），跑完看列表是否 +1 条「⏰ 定时：」会话；只建定时任务不触发不算验过。**2026-12-20 第十四批实机 PASS**：手动执行「B14 P09 确认窗测试」→ 新会话 `bd6df…`「📋 任务：B14 P09 确认窗测试」（sessions 239→240），首条任务块含 id/标题/状态 + 结果，`trace_id=896 origin=manual`；定时作业 `b86be7…`（`daily:15:48`）首跑 15:47:50（`sched_last=NULL` 立即首跑）建新会话 `704d2a…`「⏰ 定时：B14 I-23 定时执行验收」（240→241，`trace_id=897 origin=scheduled`），到点 15:48:20 又按日程触发一次（241→242，`trace_id=898`，`i23-second-run.txt`），每次触发各 +1 条；`is_exec` 已退役改按 schema/标题前缀/执行链路核对，`llm.request` / `llm.usage` 无行内 `session_id` 按 trace 区间归属；证据见 `docs/realmachine-c11-batch14-2026-12-20.md` 与 `~/smokedata-c11-1219/artifacts/i23-*`。

### ACC-I-24 · 双协议（OpenAI 兼容 + Anthropic 兼容）与模型中心

- **SPEC**：3-56
- **层级**：L1+L2（自动档 `src-tauri/src/bot/config/mod.rs`（49 例）；实机档见下）
- **历史卡**：M14,M68,M78（部分）
- **前置**：机器人总开关已开；厂商条目至少各配一个 OpenAI 兼容与一个 Anthropic 兼容（厂商级 key 存系统 keyring）；全局主 key 不借用
- **步骤**：
  1. 进设置页 → 机器人分区，看模型中心的厂商分类与内置模型库。
  2. 给 OpenAI 兼容厂商与 Anthropic 兼容厂商各填一把**自己的** key 并保存。
  3. 回聊天页，用 🧠 下拉分别切到两个协议下的模型，各发一句并等回复。
  4. 看模型中心的可用性门禁：把某厂商的 key 清掉或 URL 改错，看该条目被标成不可用。
  5. 改某个模型条目的推理参数（如 temperature / max_tokens），保存后回聊天页发一句看是否按新参数走。
- **判据**：
  1. 【可观测】模型中心按厂商分类列出模型条目，协议分组标注为「OpenAI 兼容」/「Anthropic 兼容」；内置模型库可直接选。
  2. 【可核对】厂商级 key 存系统 keyring（macOS 钥匙串），不落 `bot-config.json` 源文件。
  3. 【可审计】`"~/Library/Application Support/com.renshi.wmessage/bot.log"` 中两轮请求的 `llm.request` 事件 `provider` 字段分别为 `openai` 与 `anthropic`。
  4. 【可观测】聊天内快切模型生效：切到 Anthropic 兼容模型后发一句，回复正常返回，模型 pill 跟着变。
  5. 【可观测】可用性门禁：key 缺失或 URL 不对的厂商条目在模型中心被标为不可用（且不排在可选列表前列）。
  6. 【可核对】每模型推理参数按**条目**保存（ModelEntry 上的 temperature / top_p / max_tokens / system_prompt 可选覆盖，None = 用全局）：改一个条目不影响另一条目；推理强度是全局 / 会话级，不是条目级。
  7. 【可审计】模型切换留痕：`"~/Library/Application Support/com.renshi.wmessage/bot.log"` 出现 `config.active_switched`（带 `from` / `to` / `provider` 字段）。
- **证据**：截图（模型中心两个厂商分组 + 聊天内切模型前后）+ `"~/Library/Application Support/com.renshi.wmessage/bot.log"` 片段（检索命令：`grep -F "config.active_switched" "~/Library/Application Support/com.renshi.wmessage/bot.log" | tail -20`）+ 钥匙串截图（key 条目存在）
- **失败处置**：先分清「应用坏了」还是「卡片过期」——用 `grep -F "config.active_switched" src-tauri/src` 确认事件名还在源码里；协议分流与模型库看 `src-tauri/src/bot/config/`；key 落盘看 `src-tauri/src/bot/config/keyring.rs`。
- **缺口补验**：厂商级 key、每模型推理参数、可用性门禁、聊天内快切模型未逐项验 —— 补验点：第 2 步两把 key 必须**分别**属于两个厂商条目（不借用全局主 key），且第 4 步要同时留「key 缺失」与「URL 写错」两种坏法各验一次；第 5 步的推理参数改动要落到**条目级**（改一条不牵连同厂商其它条目）。 **2026-12-22 第二十五批实机 PASS（判据 1-7 + 缺口补验全部通过）**：L1 缺口先由 `bfc8de57` 补齐（`bot/config/mod.rs` 条目级推理参数跨条目隔离、新建 `bot/config/commands/active_switch_audit_tests.rs` 3 例）；模型中心实际在设置页「模型设置」分区（「机器人」分区为机器人配置已截图披露）：厂商列表含内置厂商与添加厂商网格，MiniMax Token Plan (minimax.cn) 模型库 11 模型、「从模型库添加」选 MiniMax-M3.1-Flash-Preview 1000K 落盘条目 enabled=false contextK=1000；MockGW-O（API 格式 OpenAI Chat Completions，Base /v1）与 MockGW-A（Anthropic Messages，Base 根路径）各填一把独立假 key 保存显示「已存入系统凭据存储 ✓」「清除已保存的 Key」「连接测试通过 ✓」，两 key 只写隔离 keyring 服务（acct vendor:MockGW-O、vendor:MockGW-A），bot-config.json 无 key 明文、keyring_fallback_plaintext 0 条，MockGW 探活 Bearer sha 93009b7a… 与 x-api-key sha 6753f896…+anthropic_version 2023-06-01 各自匹配；坏法：MockGW-NoKey 提示「还没配 API Key…不算连接测试通过」、MockGW-BadUrl 连接测试失败 error sending request 且 verified 不变，两者不进聊天下拉、绿点 false；聊天 🧠 下拉按「OpenAI 兼容 / Anthropic 兼容」分组列 5 条已通过条目；新会话 6f2b785ec8164f3a86c70561de55703e 快切 5 条条目发 6 轮回复正常 pill 跟随，bot.log 6 条 `config.active_switched` 带 from/to/provider/prev_provider、`llm.request` provider 依次 openai/anthropic/openai/openai/anthropic/anthropic；参数编辑 MockGW-O 主 4 项后 config diff 恰 4 项全在 openai[3]、同厂商次条目与 A 两条目未变，四 profile 探活分别命中各自温度/顶采样/系统提示（A 主 1234、A 次 2345 max_tokens 生效；OpenAI 路径请求体未带 max_tokens；条目级无 reasoning 字段，推理强度仅会话级）；三假 key 经 UI 清除并确认原生弹窗后 verifiedVendors 回落 ['MockGW']、隔离 keyring 三 acct 与整个服务 missing。口径：协议文案模型中心 API 格式用「OpenAI Chat Completions / Anthropic Messages」，聊天下拉组头与自定义厂商表单用「OpenAI 兼容 / Anthropic 兼容」；临时 keyring 隔离服务补丁测后已回退。证据：`docs/realmachine-c11-batch25-2026-12-22.md` §二、`batch25/i24-*.json`、`artifacts/b25-i24-requests.json`、`artifacts/b25-shots/i24-*`。
