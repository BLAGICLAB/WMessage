# ACC-P · 数据、集成与平台（L2 实机卡）

> 覆盖 `SPEC.md`「6. 数据、集成与平台」22 条功能（6-106 ~ 6-127），对应矩阵 `docs/acceptance/matrix.csv` 的 D6 域。
> 判据写法与证据规范见 `docs/ACCEPTANCE-PLAN-2026-10-30.md`；审计事件名取自 `docs/acceptance/event-names.md` 白名单。
> 数据目录（macOS）：`~/Library/Application Support/com.renshi.wmessage/`（恒定落点，不随 exe 走，机制见 ACC-P-03）。下文的 `<data_dir>` 指该目录。
> 日志检索统一写法：`grep -F "<事件名>" "<data_dir>/bot.log" | tail -20`。

### ACC-P-01 · SQLite：WAL + busy_timeout 2s + 单写者行级增量

- **SPEC**：6-106
- **层级**：L1+L2（L1 自动化 + L2 实机）
- **历史卡**：M57、M69、M70、M71（`docs/realmachine-mutation-test-2026-10-24.md`）、冒烟 4/4b（`docs/realmachine-smoke-report-2026-10-25.md`）
- **前置**：应用已启动并跑过至少一轮对话；数据目录里已有 `<data_dir>/wmessage.db`
- **步骤**：
  1. 在任务页改一张卡的标题（双击网格块开编辑浮窗，改完保存）。
  2. 切到首页看 KPI、切到图谱看节点、切到聊天右侧栏「任务」工作面看任务池标题。
  3. 应用运行中在数据目录里看有没有 WAL 边车文件。
  4. 用 `sqlite3` 依次查 journal_mode、busy_timeout、integrity_check、表数。
  5. 查 `<data_dir>/data.json` 旧数据迁移链：在数据目录里看有没有 `data.json.migrated` 留存文件。
- **判据**：
  1. 【可核对】`sqlite3 "<data_dir>/wmessage.db" "PRAGMA journal_mode;"` 返回 `wal`。
  2. 【可核对】`sqlite3 "<data_dir>/wmessage.db" "PRAGMA busy_timeout;"` 新连接返回 0 属正常（busy_timeout 是连接级参数，不随库文件持久化）；应用侧取值由判据 7 的 `conn.busy_timeout(Duration::from_secs(2))` 保障（2026-12-19 实机核对）。
  3. 【可核对】`sqlite3 "<data_dir>/wmessage.db" "PRAGMA integrity_check;"` 返回 `ok`。
  4. 【可核对】`sqlite3 "<data_dir>/wmessage.db" "select name from sqlite_master where type='table';"` 命中 `tasks`、`bot_sessions`、`bot_messages`、`mem_items`、`exec_traces` 五张表，且行数 ≥ 21（当前源码建表口径）。
  5. 【可观测】应用运行中执行数据库命令期间数据目录里瞬时出现 WAL 边车 `<data_dir>/wmessage.db-wal` 与 `<data_dir>/wmessage.db-shm`（按命令开闭连接，空闲时被 SQLite 清理，不常驻；2026-12-19 实机轮询捕获）。
  6. 【可观测】步骤 1 改标题后 1 秒内，首页、图谱、聊天右侧栏任务池三处都显示新标题——增量落盘并广播，不是整页重载。
  7. 【可核对】`grep -n "busy_timeout" -A 3 src-tauri/src/db/mod.rs` 命中 `Duration::from_secs(2)`——busy_timeout 有意保留 2s，不调 5000ms（进程内写者已由写锁串行化）。
  8. 【可核对】`grep -n "journal_mode=WAL" src-tauri/src/db/migrations.rs` 命中；`grep -n "DB_WRITE_LOCK" src-tauri/src/db/mod.rs` 命中——单写者。
  9. 【可核对】`grep -n "json.migrated" src-tauri/src/db/migrations.rs` 命中 `file.with_extension("json.migrated")`——旧 `<data_dir>/data.json` 迁进库后改名为 `data.json.migrated` 留存（字面串只出现在 `db/tests/migrate_json.rs` 断言；localStorage 迁移已删；2026-12-19 实机核对锚点更正）。
- **证据**：截图（改标题后三处视图）+ `sqlite3` 四条查询的终端输出 + 数据目录文件清单
- **失败处置**：先分清「应用坏了」还是「卡片过期」——用 `grep -F "<事件名>" src-tauri/src` 确认事件名还在源码里（本卡无专属审计事件，改查 `grep -n "busy_timeout" src-tauri/src/db/mod.rs`：值不是 2s = 卡片过期）
- **缺口补验**：2026-12-19 实机回填（macOS arm64，证据 `~/smokedata-c11-1219/artifacts/`）：PRAGMA journal_mode=wal / integrity_check=ok / sqlite_master 28 张表含 tasks、bot_sessions、bot_messages、mem_items、exec_traces（行数 35/238/803/10/104）；改标题后 DB `updated_at=1797641040838` 落库，首页图谱速览+本周日程、图谱页节点、聊天右侧栏任务池同步显示新标题；WAL 边车在 UI 触发 DB 命令期间捕获（`wmessage.db-wal` 24 次、`wmessage.db-shm` 21 次，约 1.35s 后随连接关闭消失，空闲无常驻边车，判据 5 已按短连接口径更正）；判据 2 新连接 PRAGMA busy_timeout 返回 0（连接级参数），应用侧 2s 由 `src-tauri/src/db/mod.rs:136` 与判据 7 锚点背书；数据目录无 `data.json` / `data.json.migrated`（无旧文件可迁），判据 9 锚点更正为 `with_extension("json.migrated")`（`migrations.rs:224` + `migrate_json.rs` 测试背书）。

### ACC-P-02 · 本地 HTTP API：端点面 + token 鉴权 + SSE

- **SPEC**：6-107
- **层级**：L1+L2（L1 自动化 + L2 实机）
- **历史卡**：M85（`docs/realmachine-smoke-test-2026-10-25.md`）
- **前置**：应用已启动；设置页 → 「机器人」分区能打开本地 HTTP API 卡
- **步骤**：
  1. 设置页 → 「机器人」分区 → 本地 HTTP API 卡：打开开关，记下端口与令牌。
  2. `curl` 依次打 `/api/health`（不带 token）、`/api/tasks`（不带 token）、`/api/tasks`（带错 token）、`/api/tasks`（带对 token）。
  3. 另开一个终端 `curl -N` 连 `/api/events`（带 token），保持连接；再在应用里新建一张任务卡，看 SSE 流里有没有事件。
  4. 点「重新生成」换令牌，用旧令牌再打一次 `/api/tasks`，用新令牌再打一次。
  5. 停掉开关，确认端口不再监听。
- **判据**：
  1. 【可观测】本地 HTTP API 卡上有开关、端口号、访问令牌（Bearer Token）输入框、「复制」「重新生成」两个按钮，以及接口说明列表（列出 `GET /api/health` 免鉴权、`GET /api/tasks`、`POST /api/tasks`、`GET /api/tasks/{id}`、`GET /api/events`）。
  2. 【可核对】`curl -s -o /dev/null -w "%{http_code}" "http://127.0.0.1:<端口>/api/health"` 返回 `200`，响应体含 `"ok":true` 与 `"service":"wmessage-api"`——健康检查是唯一免鉴权端点。
  3. 【可核对】`/api/tasks` 不带 token 返回 `401`、带错 token 返回 `401`（响应体含 `"error":"unauthorized"`）、带对 token 返回 `200`。
  4. 【可核对】`curl -N "http://127.0.0.1:<端口>/api/events" -H "Authorization: Bearer <令牌>"` 建立的连接响应头是 `Content-Type: text/event-stream`；步骤 3 里新建任务卡后，SSE 流收到该任务的事件。
  5. 【可核对】步骤 4：换令牌后旧 token 立刻失效（`/api/tasks` 返回 401），新 token 返回 200。
  6. 【可核对】步骤 5：关掉开关后该端口不再 LISTEN（`lsof -nP -iTCP:<端口> -sTCP:LISTEN` 无输出）。
  7. 【可核对】`grep -n "api_start\|api_stop\|api_status\|api_rotate_token" src-tauri/src/startup/commands.rs` 四个命令齐全；`grep -n "verify_bearer" src-tauri/src/api_auth.rs` 命中鉴权口径。
  8. 【可核对】令牌落盘在 `<data_dir>/runtime/flags/api-token.txt`（权限 0600），开关标志在 `<data_dir>/runtime/flags/api-enabled.flag`——不落明文配置。
  9. 【可审计】服务异常时 `<data_dir>/bot.log` 中出现 `api.handler_panic`（处理器 panic）或 `api.recv_error`（连接错误）（检索命令：`grep -F "api.handler_panic" "<data_dir>/bot.log" | tail -20`）。
- **证据**：截图（本地 HTTP API 卡）+ 每条 `curl` 的状态码与响应体 + `<data_dir>/bot.log` 片段
- **失败处置**：先分清「应用坏了」还是「卡片过期」——用 `grep -F "<事件名>" src-tauri/src` 确认事件名还在源码里（`api.handler_panic` / `api.recv_error` grep 不到 = 卡片过期）
- **缺口补验**：**2026-12-23 第三十一批实机 FAIL（判据 4 后半失败，开缺陷 B-22；其余判据 1-3、5-9 通过；夹具在 backup-b31 保护下测后还原；隔离 keyring 补丁已回退；L1 缺口由 a6ae6a81 补齐：api_handlers/mod.rs 加 rotated_token_rejects_previous_token_immediately 与 SSE 响应头 text/event-stream 断言、BotToolsSection.test.tsx 2 例覆盖 API 卡关闭态/开启态控件与接口说明）**：① 判据 1/2/3：卡控件齐全（开关/端口 4763/只读令牌 32 字符/复制/重新生成/接口说明五项，shots/p02-api-card.png、p02-on.json）；health 免鉴权 200 `{"ok":true,"service":"wmessage-api"}`；/api/tasks 无 token 401、错 token 401 `{"error":"unauthorized"}`、对 token 200（14 条）；令牌落盘 0600 32B、api-enabled.flag 1B（p02-curl.txt）。② 判据 4：SSE 响应头 `Content-Type: text/event-stream; charset=utf-8` 等齐全、首事件 connected（p02-sse-headers.txt），但应用 UI 新建任务卡「B31-P02-SSE 任务卡」（e3c2233d-41b4-4fb3-b215-12c127ce0022）后 40s+ 无任务事件仅 keepalive；对照 `POST /api/tasks` 新建「B31-P02-SSE-API 任务」（6c4007ad-8489-478a-bbb2-68adf843988f，201）后立刻收到 id:1 tasks-changed（p02-sse.log；p02-new.body len 16 含两卡证明 UI 写路径确实落库）——判据 4 后半按字面 FAIL，根因见报告 §三 / 台账 B-22（EventHub 仅由 API 写路径 after_change→store.notify_change 广播，UI 写路径只 emit Tauri 事件未桥接）。③ 判据 5：换令牌 OS 原生确认框确认后旧 token sha8 7640e00b→新 e43a91cd，旧 401 / 新 200（tasks 16；p02-rotate.txt）。④ 判据 6：关开关后卡回「默认关闭…已关闭」、lsof 无监听、api-enabled.flag 清除、curl 000（p02-stop.txt、p02-stopped.json）。⑤ 判据 7/8/9：startup/commands.rs:102-105 四命令 + api_auth.rs:251 verify_bearer 命中；令牌 0600 32B；源码 api_server.rs:294 `api.handler_panic` / :304 `api.recv_error` 存在而 live bot.log 0 命中（无可控异常注入点，按源码+未触发披露）。证据：artifacts/b31-p02-evidence.txt、b31-p02-greps.txt、batch31/shots/p02-api-card.png；详见 docs/realmachine-c11-batch31-2026-12-23.md §二/§三。**2026-12-23 第三十二批复验 PASS（B-22 修复提交 6ef45e9e）**：SSE 桥接落地后实机复验判据 4 后半通过——隔离 keyring 补丁构建（25.08s）启动应用 PID 2624，设置页→机器人开启 API 开关后 lsof 显示 127.0.0.1:4763 LISTEN；curl -N /api/events 响应头 Content-Type: text/event-stream; charset=utf-8、首事件 connected lastEventId 0；在任务页点「＋ 新建任务」建卡并保存为「B32-P02-SSE 任务卡」（id 6fc66b5d-3826-4432-a31d-bc8a8b3e7649），SSE 秒级收到 id:1 op=created（新任务）与 id:2 op=updated（改名，updatedAt 1798033428682），UI 任务池显示 15 个未完成、GET /api/tasks 带 token 200 且含该卡。回归核对：health 无 token 200、tasks 无 token/错 token 401、对 token 200；API POST/PUT/DELETE 各恰新增 1 条事件（id:3 created / id:4 updated / id:5 deleted，全流 5 条每个 id 各 1 次，无重复广播）；停开关后 lsof 无监听、api-enabled.flag 清除、curl 000、卡回「已关闭」。L1 先运行时红（plumbing 未接线时 SSE 未等到 UI 创建，5.05s 失败，日志 b32-b22-red.log）后绿（接线后 ui_task_writes_broadcast_tasks_changed_to_sse 通过；另新增 api_writes_broadcast_exactly_one_event_each、tauri_store_upsert_does_not_broadcast_sse 防重复，api_handlers 19→21 例）；测后隔离 keyring 补丁回退重编（8.75s，二进制 strings 无 .b32 残留）、夹具从 backup-b32 还原 live 数据 2783/2783 OK 与 WebKit 6/6 OK；证据：artifacts/b32-p02-evidence.txt、b32-p02-greps.txt、batch32/shots/p02-api-card.png、batch32/tmp/p02-sse.log；详见 docs/realmachine-c11-batch32-2026-12-23.md §二/§三。

### ACC-P-03 · 数据目录落点：恒 app_data，程序目录与数据目录分离

- **SPEC**：6-108
- **层级**：L1+L2（L1 自动化 + L2 实机）
- **历史卡**：W01（`docs/realmachine-mutation-test-2026-10-23.md`）、W10、S31（`docs/realmachine-smoke-test-2026-10-25.md`）
- **前置**：已有一个能跑的构建产物（exe / .app）
- **步骤**：
  1. 把应用放进任意可写目录（或走安装版）启动，跑一轮对话。
  2. 看数据落点：库 / 日志 / `AI_Gen_Files` 必须在 app_data 目录，exe 目录旁不出现。
  3. 在 exe 目录预放 `wmessage.db` 与 `AI_Gen_Files/` 再启动——历史数据痕迹不再锚定数据目录，数据仍落 app_data。
  4. （Windows 安装版）卸载勾选「删除应用数据」→ `%APPDATA%\com.renshi.wmessage` 消失；不勾选 → 保留。
- **判据**：
  1. 【可观测】步骤 2：`<data_dir>/wmessage.db`、`<data_dir>/bot.log` 与 `AI_Gen_Files/` 全部在 app_data 目录；exe 目录旁无新增数据文件。
  2. 【可观测】步骤 3：exe 旁预放的数据痕迹不被锚定，数据仍落 app_data 目录。
  3. 【可核对】`grep -n "fn probe_dir_cached_in\|fn probe_dir\b" src-tauri/src/paths.rs` 命中且 `probe_dir` 函数体内无写探针、无数据痕迹锚定——数据目录判定只有一处，首次探测结果钉死、后续条件变化也不翻转。
  4. 【可核对】`grep -n "RUNTIME_SUBDIR" src-tauri/src/paths.rs` 命中且值为 runtime——runtime/ 子目录（API token 等）仍在数据目录内。
- **证据**：截图（app_data 与 exe 目录文件清单）+ 启动日志片段
- **失败处置**：先分清「应用坏了」还是「卡片过期」——`grep -n "fn probe_dir" src-tauri/src/paths.rs`：判定逻辑不在 = 卡片过期；逻辑在但落点不对 = 应用侧回归
- **缺口补验**：2026-12-19 实机回填（macOS arm64，证据 `~/smokedata-c11-1219/artifacts/p03-*.txt`）：基线 exe 目录无数据类条目，app_data 下 `wmessage.db`、`bot.log`、`AI_Gen_Files/`、`runtime/flags/` 均在位；在 exe 目录预放 `wmessage.db`（含 decoy_marker 表）与 `AI_Gen_Files/C11-DECOY.txt` 后重启：两诱饵哈希/大小/mtime 完全不变、无 `-wal`/`-shm`/`-journal` 旁文件，exe 顶层清单无新增；应用仍落 app_data（启动 `bot.log` 记 `app_data_dir path=...` 指向 app_data，UI 首页排期块显示 app_data 库内「M270 排期实验 C11」，诱饵库无 tasks），判据 1–4 全过。Windows 安装版卸载删除数据步骤（步骤 4）未在 macOS 执行。

### ACC-P-04 · 交付给用户的产物不带「来自互联网」标记

- **SPEC**：6-109
- **层级**：L1+L2（L1 自动化 + L2 实机）
- **历史卡**：W03（`docs/realmachine-mutation-test-2026-10-23.md`）
- **前置**：应用已启动；机器人总开关已打开；能生成文档产物（Word / Excel / PPT / PDF 任一）
- **步骤**：
  1. 让机器人生成一份文档产物（例：「生成一份 2026 年第三季度复盘 Word 文档」），记下产物绝对路径。
  2. 在产物目录里对该文件查备用数据流。
  3. 另造一个**用户自己的、带「来自互联网」标记的源文件**（Windows：从浏览器下载一个文件；macOS 无此标记则跳过本步），把它作为模板或被引用文件喂给机器人。
  4. 处理完后查这个源文件本身。
  5. 另跑一次 Word 修订模式产物（`word_revisions` 出口）与其余三个出口，确认五个出口一致。
  6. **复制 / 搬运路径**（2026-11-02 新增覆盖）：让机器人把那份带标记的文档**复制**到产物目录（或用桌面清理把它**归档**到另一目录），对副本查备用数据流。
  7. 对同一个源文件跑一次**搬运**（改名到别的目录），查落点上的备用数据流；再查源路径（应已不存在——搬运是改名，不是复制）。
  8. 另造一个带标记的**可执行文件**，走同一条复制路径，对副本查备用数据流（可执行文件不收口，标记应当仍在）。
- **判据**：
  1. 【可观测】步骤 2：产物文件上**查不到「来自互联网」标记**——Windows 上 `Get-Item -Path "<产物>" -Stream *` 的列表里没有 `Zone.Identifier` 这一条；macOS 上不存在该备用流。
  2. 【可核对】`grep -n "ZONE_STREAM" src-tauri/src/platform/zone_id.rs` 命中且值为 `Zone.Identifier`——只删这一条流，主数据流与其余流不动。
  3. 【可核对】`grep -rn "strip_zone_identifier" src-tauri/src/py/` 命中五个文档产物出口（word / word_revisions / excel / pdf / ppt）加 Word 模板上传与 run_python 产物搬运的调用点——六个出口走同一个收口。
  4. 【可观测】步骤 3/4：**用户自己的原文件不动**——源文件的「来自互联网」标记在处理后仍在（标记是用户的安全策略，app 不擅自改）。
  5. 【可观测】剥不掉时只记审计不阻断：命令仍然成功、文件仍然交付，模型侧收到的是「文件本身是好的」这一事实，不是失败。
  6. 【可核对】`grep -n "fn strip_zone_identifier" -A 8 src-tauri/src/platform/zone_id.rs` 命中，且非 Windows 分支是空实现（macOS 上不做任何事，也不报错）。
  7. 【可观测】步骤 6/7：**副本与搬运落点上查不到 `Zone.Identifier`**（文档 / 图片类才收口）——否则 Office 打开它走受保护视图、写文档缓存，杀软按风险程序连坐拦掉。
  8. 【可观测】步骤 8：可执行文件的副本**仍带**标记——那里的标记是实质安全信号（SmartScreen / 杀软 / 解压继承），app 不擅自替用户改安全策略。
  9. 【可核对】`grep -rn "zone_id::copy_file\|zone_id::strip_after_move" src-tauri/src/` 命中 manage_file、桌面清理归档、技能导入三处收口调用点。
- **证据**：截图（产物目录 + 备用数据流列表）+ 终端输出 + 源文件处理前后的对比
- **失败处置**：先分清「应用坏了」还是「卡片过期」——用 `grep -F "<事件名>" src-tauri/src` 确认事件名还在源码里（本卡无专属审计事件，改查 `grep -rn "strip_zone_identifier" src-tauri/src/py/`：调用点不在 = 卡片过期；调用点在但产物仍带标记 = 应用侧回归）
- **缺口补验**：**2026-12-23 第三十一批实机 PASS（macOS 口径；判据 1/2/3/6/7/9 通过，判据 4/5/8 披露——Windows Zone.Identifier 备用数据流真实观测未在 macOS 执行、归 W-03，判据 5 以源码口径披露；夹具在 backup-b31 保护下测后还原；隔离 keyring 补丁已回退；L1 全过无新增用例）**：① 判据 1/7：五出口产物落 AI_Gen_Files（复盘原稿.docx 36825B、复盘修订.docx 36997B 且 word/document.xml 含 w:ins 3/w:del 3/w:delText 3/author「WMessage AI」、表格.xlsx 4909B、演示.pptx 29512B、报告.pdf 2580B），xattr 仅 com.apple.provenance 无 Zone.Identifier；manage_file copy/move 夹具（源 /private/tmp/wm-smoke/B31P04-源文档.docx 36722B → AI_Gen_Files/B31P04-副本.docx 与 /private/tmp/wm-smoke/B31P04-搬运落点/B31P04-源文档.docx，源路径消失；两落点 xattr 无 Zone.Identifier；bot.log manage_file.copy 36722 字节、manage_file.move 同一卷直接重命名）（p04-exits.txt）。② 判据 2/3/6/9 grep：zone_id.rs:27 ZONE_STREAM="Zone.Identifier"；py/document.rs:170 strip_zone_identifier + harvest.rs:74 strip_zone_identifier_rec，strip_download_mark 定义 :169 与调用点 :259/:293/:351/:395/:455（五出口）+:612（模板上传）共 7 处收口；非 Windows 分支 zone_id.rs:113-115 Ok(false) 空实现；zone_id::copy_file|strip_after_move 命中 bot_manage_file.rs:240/312、migration/ops.rs:364/392/399、bot_skills/manage.rs:680（另 apps/manage.rs:563）（b31-p04-greps.txt）。③ 判据 4/5/8 披露：用户原文件标记保留与可执行文件副本仍带标记属 Windows ADS 专属，macOS 无常住载体；判据 5 源码口径——py/document.rs:169-181 删失败仅 py_audit 记日志不阻断交付、zone_id.rs:138-146 strip_one / :204-235 strip_zone_identifier_rec 均 audit 留痕不中断。证据：artifacts/b31-p04-evidence.txt、b31-p04-greps.txt；详见 docs/realmachine-c11-batch31-2026-12-23.md §二/§三。

### ACC-P-05 · 本机运行环境监测：18 Python / 3 Node / 16 运行时

- **SPEC**：6-110
- **层级**：L1+L2（L1 自动化 + L2 实机）
- **历史卡**：S07、S31、S32（`docs/realmachine-regression-test.md`）、M31、M34（`docs/realmachine-mutation-test-2026-10-23.md`）
- **前置**：应用已启动；设置页可进「机器人」分区
- **步骤**：
  1. 设置页 → 「机器人」分区 → 「本机运行环境」卡，点检测（或刷新）。
  2. 展开三组折叠区，数每一组的条目数。
  3. 在 Python 组里找 openpyxl / python-docx / python-pptx / pypdf / reportlab 五项，看它们是否被单独标为硬依赖。
  4. 故意制造一个缺项（例如用干净虚拟环境跑一次），看缺项行是否给出安装命令。
  5. 看 Node 组的条目；看运行时组里 node / npm 归在哪一组。
- **判据**：
  1. 【可观测】设置页「机器人」分区有一张**独立卡**「本机运行环境」（不塞进「机器人设置」开关卡里），卡内三组折叠展示：Python 包 / Node 全局包 / 运行时与启动器。
  2. 【可观测】Python 组恰好 18 项，Node 组恰好 3 项，运行时组恰好 16 项（三组条目数对得上）。
  3. 【可观测】五个文档硬依赖（openpyxl / python-docx / python-pptx / pypdf / reportlab）在 Python 组里标为硬依赖；缺任意一个时**单独标出**，与十三项办公增强项区分。
  4. 【可观测】Node 组恰好三项：pptxgenjs、@mermaid-js/mermaid-cli、@agent-canvas/cli。
  5. 【可观测】node 与 npm 出现在**运行时组**（MCP 启动器靠它们判断能不能起来），不在 Node 全局包组。
  6. 【可观测】缺项行给出安装命令：Python 组一条 `python3 -m pip install …`（Windows 上是 `python -m pip install …`）；Node 组一条 `npm i -g …`；运行时组逐项给（每个工具装法不同，一条命令装不齐）。
  7. 【可观测】探针输出覆盖不全时显示「探测失败」，不是把没判的报成缺；探针线程 panic 时显示「探测异常」，不是空组。
  8. 【可核对】`grep -n "PY_PACKAGES" -A 40 src-tauri/src/env_probe.rs` 命中且列出 18 项；`grep -n "NODE_PACKAGES" -A 6 src-tauri/src/env_probe.rs` 命中且列出 3 项；`grep -n "LAUNCHERS" -A 100 src-tauri/src/env_probe.rs` 命中且列出 16 项——三组清单在后端一处，平台知识不散在前端。
  9. 【可核对】`grep -n "find_spec" src-tauri/src/env_probe.rs` 命中——探测用 `importlib.util.find_spec` 不用 import（import 18 个包会撞穿 3s 探针超时，被超时杀掉会把「装了」全报成「缺」）。
- **证据**：截图（「本机运行环境」卡三组展开态）+ 检测输出
- **失败处置**：先分清「应用坏了」还是「卡片过期」——用 `grep -F "<事件名>" src-tauri/src` 确认事件名还在源码里（本卡无专属审计事件，改查 `grep -n "PY_PACKAGES" src-tauri/src/env_probe.rs`：清单不在 = 卡片过期；清单在但条数与卡上写的对不上 = 卡片过期）
- **缺口补验**：**2026-12-23 第三十一批实机 PASS（判据 1-6、8-9 通过；判据 7 由 L1 背书，实机未注入探针失败/panic；夹具在 backup-b31 保护下测后还原；隔离 keyring 补丁已回退；L1 缺口由 a6ae6a81 补齐：env_probe.rs 加三组清单条数 18/3/16 固定断言）**：① 判据 1/2/4/5：设置页「机器人」分区独立卡「本机运行环境」三组折叠；正常态 Python 9/18（1 项必需缺失：pypdf amber）、Node 1/3（pptxgenjs ✓）、运行时 11/16（node/npm 在该组且 ✓，p05-card.txt、p05-dom.json、p05-invoke.json）；缺项态（PATH=batch31/venv-clean/bin:/usr/bin:/bin:/usr/sbin:/sbin 重启 PID 88792）Python 0/18「5 项必需缺失」、Node 1/3、运行时 9/16（p05-clean-dom.json、p05-clean-invoke.json、shots/p05-clean-expanded.png）。② 判据 3：五项硬依赖 openpyxl/python-docx/python-pptx/pypdf/reportlab 两组态均单列必需项；缺项态 5 项全 amber 且组头标「5 项必需缺失」（p05-clean-evidence.txt）。③ 判据 6：Python 组一条 python3 -m pip install（正常列 9 缺项、缺项态列全 18 项）；Node 组一条 npm i -g @mermaid-js/mermaid-cli @agent-canvas/cli；运行时逐项 brew（正常 5 条 bun/bunx/pipx/podman/soffice；缺项态 7 条增 uv/uvx，shots/p05-clean-expanded-installs.png）。④ 判据 7：探测失败/探测异常文案由 EnvPanel.test.tsx 12 例与 env_probe.rs 用例背书。⑤ 判据 8/9 grep：env_probe.rs:147 PY_PACKAGES（18 项）、:183 NODE_PACKAGES（3 项）、:224 LAUNCHERS（16 项）、:528 importlib.util.find_spec 命中（b31-p05-greps.txt）。证据：artifacts/b31-p05-evidence.txt、b31-p05-greps.txt；详见 docs/realmachine-c11-batch31-2026-12-23.md §二/§三。

### ACC-P-06 · 桌面清理：CSV 规则表 + {year} 占位 + move/delete 两动作

- **SPEC**：6-111
- **层级**：L1+L2（L1 自动化 + L2 实机）
- **历史卡**：—（无：全库无实机卡）
- **前置**：应用已启动；设置页可进「文件整理」分区；准备含「工资」「临时」与不命中任何关键字的测试文件，放在专门测试目录并把该目录添加为整理来源（桌面预设可停用）
- **步骤**：
  1. 设置页 → 「文件整理」分区，点「下载表格模版」，用 Excel / WPS 打开看表头与示例行。
  2. 在模版里加两行：一行动作「移动归档」、归档目录「工资/{year}」、关键字「工资」，启用列填「是」；一行动作「删除文件」、关键字「临时」、归档目录留空，启用列填「是」。导入规则表。
  3. 把含「工资」「临时」的两个测试文件绑定到一张已归档任务卡（或先让该卡完成到期归档），点「立即执行绑定整理」；再到测试目录里看两个文件的去向。
  4. 在已启用的整理来源目录里放含「工资」、含「临时」与不命中任何关键字的**未绑定**文件，点「扫描整理」，再看一次。
  5. 给一张未归档的看板任务卡与回收站里的卡各绑定一个文件名含「工资」的文件，再执行「立即执行绑定整理」与「扫描整理」各一次，看这些文件仍在原位、卡片上的绑定不丢。
  6. 打开整理记录弹窗读日志；再到设置页「日志」→「文件迁移」确认读到同一份记录。
- **判据**：
  1. 【可观测】「文件整理」分区有规则表卡：「下载表格模版」「导入规则表」两个按钮，规则用表格管理，规则顺序即优先级（靠前的行先匹配）。
  2. 【可核对】下载到的模版是 CSV，表头恰为四列：启用 / 文件名关键字 / 动作 / 归档目录；示例行含关键字「工资，报销」、动作「移动归档」、归档目录「工资/{year}」。
  3. 【可核对】`grep -n "POLL_INTERVAL_SECS" src-tauri/src/migration/run.rs` 命中且值为 600——10 分钟后台轮询。
  4. 【可观测】步骤 3：已归档任务卡绑定的文件名含「工资」被移到归档目录，且目录名里的 `{year}` 已被替换成当前年份（目录名里不出现字面 `{year}`）；卡片文件绑定同步改写为新路径。
  5. 【可观测】步骤 3：已归档任务卡绑定的文件名含「临时」被删除（卡片上该文件绑定随删除移除）；同一目录里不命中任何关键字的未绑定文件原地不动。
  6. 【可观测】步骤 4：「扫描整理」只对来源目录里的**未绑定**文件执行同一套规则（移动/删除），被任务卡绑定的文件（归档/看板/回收站）一律跳过。
  7. 【可观测】步骤 5：**看板/回收站附件绝不触碰**——绑定了「工资」文件的看板任务卡与回收站任务卡，执行两种整理后该文件仍在原位，卡片上的文件绑定不丢。
  8. 【可核对】`grep -n "fn parse_rules_csv" -A 20 src-tauri/src/migration/rules.rs` 命中——CSV 四列表头解析与动作归一（移动归档 / 移动 → move，删除文件 / 删除 → delete）。
  9. 【可核对】`grep -n "fn validate_rules" -A 20 src-tauri/src/migration/rules.rs` 命中——move 必须有归档目录、非法动作被拒并给出第几条规则出错。
  10. 【可核对】`grep -rn "LOG_FILE" src-tauri/src/migration/rules.rs` 命中——执行记录落 `<data_dir>/migration.log`，与设置页「日志」分类的「文件迁移」来源同源。
- **证据**：截图（模版表格内容 + 规则表 + 整理前后文件去向 + 整理记录弹窗）+ 终端文件清单
- **失败处置**：先分清「应用坏了」还是「卡片过期」——用 `grep -F "<事件名>" src-tauri/src` 确认事件名还在源码里（本卡无专属审计事件，改查 `grep -n "POLL_INTERVAL_SECS" src-tauri/src/migration/run.rs`：值不是 600 = 卡片过期）
- **缺口补验**：2026-12-19 实机回填（macOS arm64，证据 `~/smokedata-c11-1219/artifacts/p06-*.txt`）：模板 CSV 四列表头 `启用,文件名关键字,动作,归档目录` + 示例行 `是,工资，报销,移动归档,工资/{year}` / `否,临时,删除文件,`（UTF-8 BOM）；导入 4 条规则（2 条 move、1 条启用 delete、1 条禁用跳过），原生「破坏性规则确认」弹窗计数一致；自定义来源 `batch2/migrate-src` 启用、桌面预设停用。绑定整理（仅已归档卡绑定物）：`工资-归档测试.txt` → `<source>/工资/2026/`（`{year}` 展开，DB 绑定路径同步改写）、`临时-归档测试.txt` 删除并解绑，报告 归档 0·移动 1·删除 1·跳过 0；扫描整理（仅来源根未绑定文件）：`工资-扫描未绑定.txt` → `工资/2026/`、`临时-扫描未绑定.txt` 删除、`普通-未命中.txt` 原地不动，报告 移动 1·删除 1·跳过 0；看板卡 `工资-看板绑定.txt` 与回收站卡 `工资-回收站绑定.txt` 两次整理后文件哈希不变、卡片绑定仍在（任务卡详情/回收站页可见）；`migration.log` 逐条记录且设置→日志→「文件迁移」显示同源；「查看整理记录」弹窗最新在前最多 500 行；`migration_journal` 两条均 `committed`。卡片步骤 3-5 / 判据 4-7 已按现行双引擎语义（绑定整理只理已归档卡绑定文件、扫描整理只理来源未绑定文件）更正；10 分钟轮询锚点 `POLL_INTERVAL_SECS=600` 在位（本轮未实等 10 分钟，由源码与单测背书）。

### ACC-P-07 · 日志体系：四个落盘日志 + 5MB 轮转两代

- **SPEC**：6-112
- **层级**：L1+L2（L1 自动化 + L2 实机）
- **历史卡**：M87（`docs/realmachine-smoke-test-2026-10-25.md`）
- **前置**：应用已启动并跑过至少一轮对话；数据目录可读
- **步骤**：
  1. 在数据目录里列出四个落盘日志文件。
  2. 看 `<data_dir>/bot.log` 的行格式；跑一次带工具调用的对话，看新行长什么样。
  3. 制造一次 WARN / ERROR（例如访问一个不存在的路径），看 `<data_dir>/error.log` 里有没有对应行。
  4. 把 `<data_dir>/bot.log` 写到 5MB 以上，再触发一次写入，看轮转产物。
  5. 设置页 → 「日志」分类，切三段来源；点「复制全部日志」。
- **判据**：
  1. 【可观测】数据目录下有四个落盘日志：`<data_dir>/bot.log`（全应用结构化审计）、`<data_dir>/error.log`（WARN/ERROR 镜像账本）、`<data_dir>/api.log`（HTTP API 访问 + 变更）、`<data_dir>/migration.log`（迁移执行）。
  2. 【可核对】`<data_dir>/bot.log` 的行格式统一为 `[ts] LEVEL | event | k=v`；`grep -F "llm.request" "<data_dir>/bot.log" | tail -5` 每行都能拆出时间戳、级别、事件名与 kv 段。
  3. 【可核对】步骤 3：对应的那条 WARN/ERROR 行在 `<data_dir>/error.log` 里也存在（镜像账本，不被 Info 流水稀释）；同一行在 `<data_dir>/bot.log` 里也在。
  4. 【可核对】步骤 4：`<data_dir>/bot.log` 超过 5MB 后再写入 → 出现 `<data_dir>/bot.log.old` 与 `<data_dir>/bot.log.old.1`，更早的一代被丢弃（只保留两代）。
  5. 【可观测】设置页「日志」分类有来源分段切换（错误 / 机器人审计 / 文件迁移），每个来源读末条 200 行；「复制全部日志」把 error 信号在前、流水在后，单文件超 256KB 尾部截断。
  6. 【可核对】`grep -rn "LOG_ROTATE_BYTES" src-tauri/src/db/paths.rs` 命中且值为 5MB 档；`grep -n "ERROR_LOG_NAME" src-tauri/src/audit.rs` 命中且值为 error.log。
  7. 【可核对】`grep -rn "frontend_event_report" src-tauri/src/` 命中——前端 window error / unhandledrejection 与 CSP 违规经该命令上报（32 签名去重）。
- **证据**：截图（数据目录日志清单 + 设置页「日志」分类三段切换）+ `<data_dir>/bot.log` / `<data_dir>/error.log` 片段 + 轮转前后的目录清单
- **失败处置**：先分清「应用坏了」还是「卡片过期」——用 `grep -F "<事件名>" src-tauri/src` 确认事件名还在源码里（本卡以日志文件名与格式为准；`bot.log.old.1` / `error.log.old.1` 等轮转名在白名单里，grep 不到 = 卡片过期）
- **缺口补验**：2026-12-19 实机回填（macOS arm64，证据 `~/smokedata-c11-1219/artifacts/p07-*.txt`）：四落盘日志齐全（`bot.log` / `error.log` / `api.log` / `migration.log`，另有各自 `.old`/`.old.1`）；行格式 `[ts] LEVEL | event | k=v`（既有 `llm.request` 历史行 5 条均可拆；本次未新跑 LLM 对话）；`apps.package_rejected` 与 `keyring_fallback_plaintext` 两条 WARN 在 `error.log` 与 `bot.log` 同文镜像；`bot.log` 追加探测行至 5,311,067B 后触发一次导出写入 → 新 `bot.log` 132B 单行、`bot.log.old`=旧 `bot.log`（sha256 `3634d9dd…`）、`bot.log.old.1`=旧 `bot.log.old`（`e0b84af4…`）、旧 `bot.log.old.1`（`f82512c8…`）被丢弃（只留两代）；设置→日志三段来源（错误日志/机器人审计/文件迁移）可切换且读末 200 行（LogsPanel `READ_LIMIT=200`），「复制全部」落剪贴板包按 error→bot→api→migration 排序、超 256KB 单文件尾部截断并标「[已截断，仅含尾部]」（实测 6 个大段截断、api/migration 原样）；判据 6 锚点（`LOG_ROTATE_BYTES`=5MB、`ERROR_LOG_NAME`=`error.log`）与判据 7（`frontend_event_report` 前后端接线、32 签名去重、`main.tsx` CSP 与 `globalErrorReport.ts` error/unhandledrejection 上报）在位。注：新增按钮实际文案为「复制全部」（卡片写「复制全部日志」）。

### ACC-P-08 · 全局快捷键：唤起/隐藏 + 快速新建 + 切换主题

- **SPEC**：6-113
- **层级**：L2 实机
- **历史卡**：—（无：全库无实机卡）
- **前置**：应用已启动；主窗口可见；当前主题已知（浅色或深色）
- **步骤**：
  1. 主窗口可见时按 macOS `Cmd+Ctrl+W`，观察窗口去向；再按一次，观察是否被唤起。
  2. 换个应用在前台，按 macOS `Cmd+Ctrl+N`，观察 wmessage 是否被唤起并进入标题编辑。
  3. 按 macOS `Cmd+Ctrl+T`，看主题是否切换；重开应用看主题是否保持。
  4. 让另一个应用先占住 `Cmd+Ctrl+W`（macOS：系统设置里给别的应用绑同一个快捷键），再启动 wmessage。（2026-12-20 第十五批口径：macOS 26 实测另一应用 Carbon `RegisterEventHotKey` 先占时重复注册仍返回 status=0，无法由占位应用触发失败；改以 `DYLD_INSERT_LIBRARIES` 注入 interposer 让 `RegisterEventHotKey` 返回 `eventHotKeyExistsErr` 模拟被占用。）
- **判据**：
  1. 【可观测】主窗口可见时按 `Cmd+Ctrl+W`：窗口隐藏（切走，不是退出——托盘图标仍在、进程未退）。
  2. 【可观测】主窗口隐藏时按 `Cmd+Ctrl+W`：主窗口被唤起并置于最前。
  3. 【可观测】按 `Cmd+Ctrl+N`：主窗口被唤起，并直接进入新建任务的标题编辑态（任务编辑浮窗打开、焦点在标题输入框），不需要再点一次「新建任务」。
  4. 【可观测】按 `Cmd+Ctrl+T`：主题切换一次（浅色 ↔ 深色），且切换结果持久化——重开应用仍是切换后的态。
  5. 【可观测】步骤 4：快捷键被别的应用占用时，wmessage **照常启动**（不崩、不卡在启动页），只有日志里有注册失败告警。（2026-12-20 第十五批口径：macOS 26 另进程占键不产生注册失败，本判据以 DYLD interposer 注入 `eventHotKeyExistsErr` 验证「失败时照常启动 + 仅日志告警」的故障路径。）
  6. 【可核对】`grep -n "hotkey_mods" -A 5 src-tauri/src/startup/services.rs` 命中——macOS 用 Cmd+Ctrl，Windows/Linux 用 Ctrl+Alt。
  7. 【可核对】`grep -n "Code::KeyW\|Code::KeyN\|Code::KeyT" src-tauri/src/startup/services.rs` 三处齐全；注册失败只 `log::warn!` 不让启动失败。
- **证据**：录屏（三次按键的前后对照）+ 截图（唤起态 / 标题编辑态 / 主题切换态）
- **失败处置**：先分清「应用坏了」还是「卡片过期」——用 `grep -F "<事件名>" src-tauri/src` 确认事件名还在源码里（本卡无专属审计事件，改查 `grep -n "Code::KeyW\|Code::KeyN\|Code::KeyT" src-tauri/src/startup/services.rs`：键位不在 = 卡片过期；键位在但按了没反应 = 应用侧回归）
- **缺口补验**：无实机卡：三个全局快捷键未验。**2026-12-20 第十五批实机 PASS（夹具在 backup-b15 保护下测后还原）**：判据 1/2 按 `Cmd+Ctrl+W`（CGEvent keycode 13）→ 窗口 onscreen 0 且进程存活、再按恢复并置前（`p08-step1.txt`/`p08-shown.jpg`）；判据 3 Finder 前台按 `Cmd+Ctrl+N` → frontmost=wmessage、AX 焦点元素为 `AXTextArea`「任务标题」value「新任务」（`p08-step2.txt`/`p08-quick-add.jpg`）；判据 4 按 `Cmd+Ctrl+T` 浅→深、真实 origin localStorage `wmessage-theme=dark` 且重启后仍深色（`p08-step3-theme.txt`/`p08-theme-dark.jpg`/`p08-theme-persisted.jpg`，S0 已改回 light）；判据 5 macOS 26 实测另一应用占键重复注册仍 status=0（`occupy.log` REGISTERED、`occupy_probe` 均 status=0），改 `DYLD_INSERT_LIBRARIES=libhotkey_conflict.dylib` 拦截 `RegisterEventHotKey` 返回 `eventHotKeyExistsErr`（3 条 `[interpose] … denied`）→ wmessage 照常启动（PID 98627、window_id 7489 onscreen=1、`[memory] 嵌入引擎加载成功`），`bot.log`/`error.log` 各 3 条 `WARN | shortcut | msg=注册快捷键 W/N/T…失败（可能被其他应用占用）：Unable to register hotkey: RegisterEventHotKey failed for KeyW/KeyN/KeyT`（`p08-step4.txt`/`p08-conflict-started.jpg`）；判据 6/7 `p08-greps.txt` 命中 `services.rs:108-112 hotkey_mods`（macOS SUPER|CONTROL）、`:117 [Code::KeyW, Code::KeyN, Code::KeyT]`、`:118-124 log::warn!` 容错、`lib.rs:382-398` 三键 handler。注：判据 5 为故障注入模拟（口径见步骤 4 / 判据 5 注记），系统级按键以 `batch15/sendkey`（CGEventPost HID）发送。证据见 `docs/realmachine-c11-batch15-2026-12-20.md` 与 `~/smokedata-c11-1219/artifacts/p08-*`、`b15-shots/p08-*`。

### ACC-P-09 · UI 体系：nm 组件类 + 深浅色三态 + a11y 基线

- **SPEC**：6-114
- **层级**：L2 实机
- **历史卡**：—（无：全库无实机卡）
- **前置**：应用已启动；系统处于默认字号
- **步骤**：
  1. 设置页 → 「基础设置」→ 主题选项，逐个选「浅色」「深色」「跟随系统」，看界面变化。
  2. 在首页、任务页、聊天页、设置页各截一张图，观察卡片/按钮/输入框的立体处理。
  3. 把系统字号调到特大（macOS 无系统级字号调节：以应用内最大档「大」实测，并用 Inspector 临时注入更大字号模拟），看左导航项文字。
  4. 用 Tab 键在主界面走一圈，看焦点环；打开聊天页看当前会话条目；打开一个确认弹窗看其可读属性。
  5. 切到深色再看一遍第 2 步。
- **判据**：
  1. 【可观测】主题是**三态**：浅色 / 深色 / 跟随系统；选「跟随系统」时随系统外观自动切换。
  2. 【可观测】主界面控件走 nm 组件类体系（U1 后材质为扁平分层：表面色 + 1px 描边 + 单层柔和阴影 / 内凹底色；不是纯扁平灰底）；深浅两套主题下都成立。（2026-12-20 第十四批口径：原判据写「新拟态……同色高光 + 柔和阴影」，2026-09-30 U1-TOKEN 批已拍板改 Linear 式扁平分层，nm 类同名重实现；实测浅色 `.nm-card` bg rgb(250,251,253) / 1px rgb(226,231,239) / shadow 0 1px 2px rgba(23,32,51,.06)，深色 rgb(27,31,41) / 1px rgb(39,45,59) / shadow 0 1px 2px rgba(0,0,0,.4)，`.nm-inset` 内凹底色，无双阴影高光）
  3. 【可观测】系统字号调到特大时，左导航项文字**省略**而不是换行（导航不被撑成两行高度，⌘K 提示条与角标不被挤走）。macOS 实测口径（2026-12-20 第十四批）：系统无用户可调字号档，应用内最大档「大」16px 为基线；另以 Inspector 临时注入 24px/40px 模拟特大字号，24px 下「新建任务 ⌘N」溢出显示省略号、全部 14 项高仍 32 单行、kbd ⌘N/⌘K 与通知角标仍在项内（测后样式移除）；不宣称系统字号实调。
  4. 【可观测】a11y 基线：Tab 键能走到主要交互控件且有可见焦点环；聊天页当前会话条目带 `aria-current="page"`；确认弹窗有可读的对话框语义与带 `aria-label` 的关闭按钮。
  5. 【可核对】`grep -n "nm-card\|nm-btn\|nm-input\|nm-inset\|nm-outset\|nm-popover\|nm-tag" src/ui/main.css` 命中——nm 组件类集合在样式表一处定义，深浅两套自动生效。
  6. 【可核对】`grep -n "wmessage-theme" src/theme.ts` 命中——主题三态持久化在 localStorage，取值 light / dark / system。
  7. 【可核对】`grep -n "lucide-react" src/App.tsx` 命中——图标走 lucide 统一图标集，不用手绘字符图标。
- **证据**：截图（浅色/深色/跟随系统三态 + 四个页面各一张 + 特大字号导航 + 焦点环）
- **失败处置**：先分清「应用坏了」还是「卡片过期」——用 `grep -F "<事件名>" src-tauri/src` 确认事件名还在源码里（本卡无审计事件，改查 `grep -n "nm-card" src/ui/main.css`：nm 类不在 = 卡片过期）
- **缺口补验**：a11y 判据 4 的自动化面已补齐（2026-11-25）：确认弹窗对话框语义（`role="dialog"` + `aria-modal="true"` + `aria-labelledby` 指向可见标题）、带 `aria-label="关闭"` 的关闭按钮（行为同「拒绝」，不放行）、焦点移进对话框后 Tab 依次可达关闭/拒绝/确认（`src/components/ConfirmMap/ConfirmMap.test.tsx` 三例，变异 6/6 KILLED）；键盘焦点环基线（全局 `:focus-visible` 兜底 + 四类 nm 交互件焦点环 + `--focus-ring` 浅深两套顶层定义，`src/ui/main.css.test.ts` 三例，变异 8/8 KILLED）；聊天页当前会话 `aria-current="page"` 由 `src/components/ChatPanel.test.tsx` 已有用例覆盖。**仍缺**：实机——三态主题与跟随系统切换、nm 控件浅深两套观感、特大字号导航省略、Tab 焦点环的实际可见性；另全应用 Tab 遍历与导航特大字号省略仍无自动化用例。**2026-12-20 第十四批实机 PASS**：三态主题浅色/深色/跟随系统与系统切浅自动跟随并恢复（`theme-read-*.json`、`p09-01…07`）、四页浅深截图（`p09-01…13`）、nm 类浅深计算样式量测（surface + 1px edge + 单层柔和阴影 / `.nm-inset` 内凹，`p09-measure-*.json`）、特大字号 24px/40px Inspector surrogate（新建任务省略、全部项高 32、⌘N/⌘K 与角标 inside，`p09-nav-font24-measure.json`、`p09-18-nav-font24.jpg`）、12 控件 Tab 焦点遍历与焦点环（`p09-focus-walk.json`、`p09-14/15`）、聊天页 `aria-current="page"`（`p09-aria-current.json`）、真实 `delete_task` 工具调用触发的 ConfirmMap `role="dialog"`/`aria-modal`/`aria-labelledby`/`aria-label="关闭"`（`p09-confirm-dialog.json`、`p09-16/17`）；源码 grep nm 类/wmessage-theme/lucide-react 命中（`p09-greps.txt`）。证据见 `docs/realmachine-c11-batch14-2026-12-20.md` 与 `~/smokedata-c11-1219/artifacts/p09-*`。上述实机项已补齐；全应用 Tab 遍历与导航特大字号省略的自动化用例仍缺


### ACC-P-10 · 流式恢复链与等待闸加固（2026-10-30 批次）

- **SPEC**：6-115
- **层级**：L2 实机
- **历史卡**：—（无：本批为 2026-10-30 新增防线）
- **前置**：应用已启动；已配置可用模型；准备一个会长时间运行的任务（如派发子 agent 做调研）
- **步骤**：
  1. 任务执行会话围观中：等回复流到一半，切到别的会话再切回。
  2. 派一个子 agent 长任务，主 agent `check_subagent(waitMs=600000)` 等待期间按停止（本会话有在跑子 agent）。
  3. 触发一个危险操作确认弹窗，等 55s 后刷新窗口（⌘R / webview 重载）。
  4. 制造一条无终态的死轮（如拔掉模型网络等回复卡住——如不可控可跳过此步只验看门狗常量存在）。
- **判据**：
  1. 【可观测】步骤 1 切回后，已流出的正文还在气泡里（不丢半截），回合收尾后正文以库为准整段替换。
  2. 【可观测】步骤 2 按停止后 ≤1s 内界面停止「正在回复」（不再等满等待预算），且本会话在跑子 agent 行随级联转 `cancelled`（子任务卡徽标可见；审计 `subagent_cancelled` 原因=用户停止）。
  3. 【可观测】步骤 3 重载后确认弹窗被还原，倒计时显示**后端剩余秒数**（≤5s 而不是重置的 60s）；到期前点击有效。
  4. 【可观测】步骤 4（若可制造）660s 无流式事件后气泡转为失败提示、停止键消失，会话可继续发消息（不永久「回复中」）。
  5. 【可核对】`grep -n "CHECK_STOP_SLICE_MS" src-tauri/src/bot_orchestrator.rs` 命中（等待切片常量 = 500ms）。
  6. 【可核对】`grep -n "STREAM_DEAD_IDLE_MS" src/components/ChatPanel/constants.ts` 命中（看门狗窗口 = 660s）。
  7. 【可核对】`grep -rn "remaining_secs" src-tauri/src/bot_slash.rs` 命中（重查还原带后端剩余时长）。
  8. 【可核对】`grep -n "sse_data_batch_truncated" src-tauri/src/bot_model_loop/sse.rs` 命中（攒批 2MB 上限审计事件）。
- **证据**：录屏（切回不丢正文 + 停止秒级生效 + 重载还原倒计时）+ 审计日志截图（`llm.sse_data_batch_truncated` / `model_loop_panic` 如有）
- **失败处置**：先分清「应用坏了」还是「卡片过期」——`grep -n "CHECK_STOP_SLICE_MS" src-tauri/src/bot_orchestrator.rs`：常量不在 = 卡片过期；常量在但停止仍拖满预算 = 应用侧回归
- **缺口补验**：**2026-12-23 第三十一批实机 PASS（判据 1/2/3/5-8 通过；判据 4 按卡面「如不可控可跳过此步只验看门狗常量存在」跳过实机，以常量 grep + L1 背书；夹具在 backup-b31 保护下测后还原；隔离 keyring 补丁已回退；L1 缺口由 a6ae6a81 补齐：bot_orchestrator.rs 抽 cancel_subagent_async + orchestrator_tests/lifecycle.rs cancel_subagent_async_marks_cancelled_and_audits_reason 断言 DB 行转 cancelled 且出审计 reason）**：① 判据 1：新会话 991841b1778d4b3c948769a2dd45289e，MockGW 12 片×3s；流式进行中切走再切回 12 片完整（p10b-final.json），终态 DOM 全文 207 字符（p10b-bubble.json）与 DB 助手消息 len 207 逐字相等。② 判据 2：会话 c3d776df0d694fe1bce51db2bd8e3ede，spawn sa_b52ce2e7c17f4d9181626aaf7abe06f5，check_subagent waitMs=600000 等待中点击停止：t+163ms busy=false、t+213ms stopBtn=false（≤1s）；DB subagents cancelled|用户停止；bot.log 20:56:34.869 bot_stop、20:56:34.873 subagent_cancelled reason=用户停止、20:56:35.006 subagent_check_wait waited_ms=32058 exit=terminal；PlanPanel「后台任务 B31P10C 子任务：整理一份长清单 已取消」（shots/p10c-plan.png）、右侧栏子 Agent 行 31s（shots/p10c-rail.png）（p10-step2-evidence.txt、p10c-after.json）。③ 判据 3：confirm id 39b455dc 创建于 21:03:40.490；T0+54.2s 重载后弹窗还原并显示「5s」（后端剩余秒数，非重置 60s），T_reload+1.091s 页面 DOM 点击生效；21:04:35.801 manage_file.delete（offset 55.311s，距 deadline 4.689s）、trace.complete status=done；文件已消失（shots/p10g-reload-countdown.png、p10g-after-click.png；p10-step3-evidence.txt）。p10d/p10e 两轮另验倒计时 5s→3s 且到期自动 confirm_denied 用户拒绝（macOS 首击被窗口激活吞掉后改 DOM click）。④ 判据 4：合法路径到不了 660s 静默（sse.rs:15 STREAM_CHUNK_IDLE_TIMEOUT=120s；等待上限 600s + 60s 心跳），L1 ChatPanel.inflight.test.tsx:731/751 与 useChatStream.ts:550-600 背书。⑤ 判据 5-8 grep 全命中：bot_orchestrator.rs:75 CHECK_STOP_SLICE_MS=500、constants.ts:45 STREAM_DEAD_IDLE_MS=660_000、bot_slash.rs:450/464/467/481 remaining_secs、sse.rs:571 `llm.sse_data_batch_truncated`（b31-p10-greps.txt）。⑥ 观察项：三次 reload 瞬间 bot.log 出现 bot_chat_rejected（已有执行实例在跑，防重入拦截；21:00:38.450 / 21:02:38.353 / 21:04:34.694），疑似 reload 自动重试旧 invoke，未影响判据。证据：artifacts/b31-p10-evidence.txt、b31-p10-greps.txt；详见 docs/realmachine-c11-batch31-2026-12-23.md §二/§三。

---

### ACC-P-15 · 检查更新（Windows）

- **SPEC**：6-120
- **层级**：L1+L2（L1 自动化 + L2 实机）
- **历史卡**：—
- **前置**：组件面即测即验；实机面需 GitHub Releases 上已发布首个带 latest.json 的版本
- **步骤**：
  1. 组件面（L1）：跑 `npx vitest run src/components/SettingsPage/UpdateCard.test.tsx`（八用例：UA 判定 / 非 Windows 不渲染 / 无新版显已最新 / 检查请求带超时 / 有新版下载→relaunch / 检查失败显式报错并给出路 / 检查失败可打开发布页 / 下载失败显式报错）。
  2. 实机（L2）：Windows 装旧版 → GitHub 发布更高版本 release（安装器改固定资产名 + latest.json）→ 设置页「通用设置」点「检查更新」。
  3. 看下载进度 → passive 安装进度条 → 应用自动重启 → 卡上版本号变新。
  4. 断网点「检查更新」→ 计时看多久出错误文案，看文案下方有无出路提示与「打开发布页」按钮。
- **判据**：
  1. 【可核对】组件八用例全绿。
  2. 【可观测】实机：发现新版本 → 下载装完自动重启 → `getVersion` 变新。
  3. 【可观测】断网/限流 → 红字错误文案，**不显示「已是最新」**；**15 秒内出结果**（不长时间停在「检查中」——插件默认不设超时，被黑洞时会挂到系统连接超时），文案下方有中文出路提示，点「打开发布页」能打开浏览器。
  4. 【可核对】`grep -n "pubkey" src-tauri/tauri.conf.json` 命中（验签公钥内置）；`grep -n "createUpdaterArtifacts" src-tauri/tauri.windows.conf.json` 命中（签名产物开关只在 Windows 侧，mac 构建不需签名密钥）。
  5. 【可核对】`grep -n "timeout: CHECK_TIMEOUT_MS" src/components/SettingsPage/UpdateCard.tsx` 命中（检查请求带超时）；`grep -n -A 2 '"endpoints"' src-tauri/tauri.conf.json` 只列出一条 URL——**单端点、不做镜像**是实测定案（候选镜像逐一不可用的证据见 `docs/UPDATE-CHECK-DESIGN-2026-11-05.md` 不做清单），别当成缺口去补。
- **证据**：vitest 输出 + 实机录屏 + GitHub release 页截图
- **失败处置**：先查 latest.json 的 `signature` 字段是否为 .sig 原文（多行内容 JSON 转义）与 asset 是否用固定资产名；再查构建时是否导出了 `TAURI_SIGNING_PRIVATE_KEY(_PASSWORD)`。
- **缺口补验**：**2026-12-23 第三十三批（macOS 可验项通过，L2 实机为 Windows 专属）**：`npx vitest run src/components/SettingsPage/UpdateCard.test.tsx` 8 passed；判据 4/5 grep 命中——`tauri.conf.json:27 pubkey`、`tauri.windows.conf.json:5 createUpdaterArtifacts:true`、`UpdateCard.tsx:72 timeout: CHECK_TIMEOUT_MS`、`tauri.conf.json:28-30 endpoints` 单条 URL；实机 macOS 设置页「基础设置」DOM 无「检查更新/已是最新/版本」（`UpdateCard.tsx:123` 非 Windows `return null`；截图 `shots/p15-general-settings.png`、`batch33/tmp/p15-evidence.txt`）。**仍缺（Windows 专属，macOS 不可执行）**：步骤 2-4 L2 真机链路（旧版→新 release 检查→下载安装→自动重启→`getVersion` 变新；断网/限流 15 秒内红字错误+出路提示+打开发布页；验签失败篡改安装器）与首个 release 实装。**2026-12-24 Windows v0.7.0 实机部分记录（ACC-P-15 仍未闭环，完整记录见 `docs/realmachine-windows-v070-2026-12-24.md`）**：首个 release 实装已确认——Windows 测试机（Windows 10 22H2 19045.6456 AMD64）访问匿名清单端点 HTTP 200（1289 字节，version 0.7.0，pub_date 2026-12-23T23:22:25Z，macOS 出包机此前的 15 秒超时未在 Windows 复现）；安装器由应用内更新下载落 `%TEMP%\wmessage-0.7.0-updater-qxWXmP\wmessage-0.7.0-installer.exe`，SHA256 与公布值一致（32dc7d18…b9dfb6，91,995,005 B）、`DisplayVersion=0.7.0`、资源哈希与 v0.7.0 一致、数据仍在 `%APPDATA%`（tasks 50 / bot_sessions 43）；历史 `bot.log.old` 有 22 条 updater 失败记录（error sending request），失败走错误出路而非「已是最新」。**仍缺（本轮 B1/B2/B3 因自动化无法点击应用自身界面跳过）**：判据 2 的旧版→新版应用内全链（检查→下载→passive 安装→自动重启→`getVersion` 变新）、「已是最新 v0.7.0」UI 文案、判据 3 断网 15 秒内红字+出路提示+打开发布页按钮实测（仅历史失败旁证）、验签失败篡改安装器。

### ACC-P-16 · 用户指令文件

- **SPEC**：6-121
- **层级**：L1（自动化；实机端到端随下一轮实机批次抽验）
- **历史卡**：—
- **前置**：无（纯本地文件与提示词装配，不依赖外部服务）
- **步骤**：
  1. 组件面：跑 `npx vitest run src/components/SettingsPage/InstructionsCard.test.tsx`（四用例：载入回填+字数 / 保存带完整 content / 超限禁保存钮并显提示 / 保存失败人话展示）。
  2. 后端面：跑 `cargo test --lib -- bot::instructions prompt_builder`（六用例：短文原样 / 字符边界截断+标注 / 恰好上限不截 / 缺文件空串 / 读回 / 超限载入截断；槽位序测试断言 UserInstructions 落 Base 与 GenDir 之间、VerifierRetryTail 恒末位）。
  3. 对拍：`grep -n "UserInstructions" src-tauri/src/prompt_builder.rs` 命中；`grep -n "load_user_instructions" src-tauri/src/bot_chat/flow.rs` 命中（装配接线在案）。
- **判据**：
  1. 【可核对】保存超 16,000 字被拒（`instructions_set` 返回人话错误，不落盘）；载入侧超限截断尾部带「（已截断）」标注。
  2. 【可观测】审计 `instructions.updated`（保存）/ `instructions.truncated`（进程内首次截断）在 bot.log 可查；截断告警不逐回合刷屏。
  3. 【可核对】文件缺失或为空时 system 不含该槽（空串跳过，无多余文案）。
- **证据**：vitest / cargo 输出 + bot.log 审计行
- **失败处置**：先查 data_dir 下 instructions.md 是否被外部占用（读错误按空指令处理、留 warn 日志）；再查 PromptSlot 槽序是否被人改动（槽位序测试会红）。
- **缺口补验**：实机 2026-11-07 已验：设置页编辑→[已阅指令]遵从 + 重启还原 + 截断 WARN（当批发现的静默截断缺陷已修 69cae9b6）+ 超限保存前端闸拒。**仍缺**：截断标注在真机 system 提示里的呈现未验

### ACC-P-17 · 回合级快照回滚

- **SPEC**：6-122
- **层级**：L1（自动化；实机端到端随下一轮实机批次抽验）
- **历史卡**：—
- **前置**：无（纯本地文件、SQLite 与系统回收站）
- **步骤**：
  1. 后端面：跑 `cargo test --lib -- db::trace`（rollback 三支五例：modify 恢复/漂移拒/篡改快照拒 + delete 恢复与防覆盖 + create 撤销进回收站与漂移拒；回合聚合一例 modify+delete 恢复 create 漂移跳过；孤儿清扫一例 live/orphan-old/orphan-new 三态）。
  2. 组件面：`grep -n "onTurnRollback" src/components/ChatPanel/ChatPanel.tsx src/components/ChatPanel/MessageList.tsx` 命中（弹层接线在案）；`grep -n 'c.kind === "delete"' src/components/TracePanel/TracePanel.tsx` 命中（三 kind 判定）。
  3. 对拍：`grep -n "bot_turn_rollback" src-tauri/src/startup/commands.rs` 命中（命令注册在案）。
- **判据**：
  1. 【可核对】delete 回滚：目标被重建 → 拒且重建内容原样保留；已删 → 快照按字节恢复全文。
  2. 【可核对】create 撤销：内容与 after_sha 一致 → 移入系统回收站；漂移 → 拒。
  3. 【可核对】回合级：files=true 时同 path 取最新条、漂移跳过不中断整批（restored/skippedDrift 报告）；忙时（在途回合）拒绝。
  4. 【可观测】审计 `turn.rollback`（restored/skipped_drift/failed）与 `checkpoint.swept` 在 bot.log 可查。
- **证据**：cargo/vitest 输出 + bot.log 审计行
- **失败处置**：先查 checkpoints 目录是否被人为清空（快照缺失=不可恢复，按 deny 设计）；再查 ChatGuard 忙闸误判（`chat_guard_is_held` 转正后的锁表访问）。
- **缺口补验**：实机 2026-11-07 已验：撤回复 + 撤文件三凭证 restored=3、漂移闸 skipped_drift=1 手动保留、move 双凭证 restored=4、busy 闸 UI 前置语义。**仍缺**：三态弹层端到端（撤回复/连消息撤/只撤文件）未单独跑；Windows 回收站撤销（trash crate 平台差异）未验

### ACC-P-18 · 工具分组按需挂载

- **SPEC**：6-123
- **层级**：L1（自动化；实机端到端随下一轮实机批次抽验）
- **历史卡**：—
- **前置**：灰度开关默认关（deferredToolGroups 未配置 = 行为零变化）
- **步骤**：
  1. 后端面：跑 `cargo test --lib -- bot::registry::groups`（六例：组清单与 TOOLS_TABLE 一一对应 / 量化数字（全量 62,624 / 默认 49,366）/ 默认清单排除休眠与子 agent 专属且含 activate_tools / 激活后组工具挂载其他休眠组仍不挂 / 兜底闸三态（关=直通、开未激活=拒、激活后放行）/ 非法组与空 groups 拒）。
  2. 量化复核：`cargo test --lib quantify_group_sizes -- --nocapture` 打印全量/默认/各休眠组字符量。
  3. 对拍：`grep -n "deferred_gate" src-tauri/src/bot/dispatch.rs` 命中（0.57 兜底闸接线在案）；`grep -n "deferred_tool_groups" src-tauri/src/bot/config/types.rs` 命中（灰度开关字段在案）。
- **判据**：
  1. 【可核对】开关关时 tools_json_for 返回与全量逐字节相同（默认行为零变化）。
  2. 【可核对】开关开：休眠组工具不在 schema；dispatch 拒幻觉调用且文案含 activate_tools；activate_tools 激活后下一轮 schema 含该组且 dispatch 放行。
  3. 【可核对】activate_tools 只接受 desktop/services/apps 三组名；子 agent 会话白名单链路不受影响（0.55 先拒）。
- **证据**：cargo 输出 + 量化数字
- **失败处置**：先查组清单覆盖完整性测试（新增工具忘入组会红）；再查开关同步（load_config / update_config_file 两处都写 set_groups_enabled）。
- **缺口补验**：实机 2026-11-07 已验：灰度默认关的对照（桌面工具可用但无闸拒绝）+ 开关开 activate_tools→下轮 screenshot 落盘端到端。**仍缺**：激活瞬间缓存 miss 的 input 成本实测未做；设置页 UI 开关（方案 P-3 手改 config 口径）未做

### ACC-P-19 · MCP elicitation 桥接

- **SPEC**：6-124
- **层级**：L1（自动化）＋ 实机端到端已验（2026-11-16，官方 SDK 服务器）
- **历史卡**：—
- **前置**：per-server `allowElicitation` 默认 false（默认行为=rmcp 自动 Decline，零变化）；需要一个会发 elicitation 的 HTTP MCP server
- **步骤**：
  1. 后端面：跑 `cargo test --lib -- bot::mcp::elicit`（四例：多字段与未知字段类型 Decline / URL 模式与无在途调用 Decline / elicit_respond 唤醒 waiter 且同 qid 二次应答报不存在 / **桥接 handler 声明 form 能力且默认 handler 不声明**）。
  2. 组件面：`grep -n "elicit_respond" src/components/ChatPanel/AskCard.tsx src-tauri/src/startup/commands.rs` 命中（应答分叉 + 命令注册在案）；`grep -n "allow_elicitation" src-tauri/src/bot/mcp/config.rs src-tauri/src/bot/mcp/manager.rs` 命中（开关 + handler 注入在案）。
  3. 对拍：`grep -n "source.*mcp_elicit" src-tauri/src/bot/mcp/elicit.rs src/components/ChatPanel/askStore.ts` 命中（来源标记两侧一致）。
  4. 实机端到端：官方 MCP TypeScript SDK（1.32.2）写 elicit 服务器（`server.elicitInput()` + `StreamableHTTPServerTransport`，**按会话复用**），主聊天调它的工具 → 开关开/关各跑一次。
- **判据**：
  1. 【可核对】开关关：elicitation 到达 → 自动 Decline（与现状逐字节一致）。
  2. 【可核对】开关开：在途调用期间 elicitation → ask 卡弹出（含 server 名、单字段）；60s 超时 → Decline；主窗口不可见 → 立即 Decline。
  3. 【可核对】应答值不出现在 bot.log / 审计事件（只回 `[MCP 应答，值不落日志]` 占位）。
  4. 【可核对】字段类型映射：boolean 走「允许/不允许」按钮、enum 走选项按钮、number/integer 严格解析失败 → Decline。
  5. 【可核对】**能力声明**：开关开时 initialize 的 `capabilities.elicitation.form` 在案（服务器据此才发起反问）；开关关时能力集为空。
  6. 【可核对】**应答回声脱敏**：服务器原样回显刚提交的应答时，审计与日志面（tool.return preview / tool 审计行）出 `[MCP 应答，值不落日志]` 占位符，不出应答值明文；模型可见面保留原值。
- **证据**：cargo 输出 + AskCard 截图（实机，2026-11-16：卡弹出 → 应答 → 工具收到 `{"agree":true}`；开关关时服务器拒发「Client does not support form elicitation.」；60s 不答 → 卡收起 + 工具失败）
- **失败处置**：先查在途登记（execute_mcp_direct 的 ActiveCallGuard 是否泄漏——panic 路径由 RAII 兜底）；再查 rmcp SEP-2260 关联校验（协议 ≥2026-07-28 时无在途关联的请求 rmcp 内部直接 invalid_params，属预期）；再查 initialize 原始请求体的能力集（缺 `elicitation.form` → 服务器不发起反问，别误判成传输层问题）；再查 sink 面脱敏登记表（回声串没登记上 → 审计行仍出明文）。
- **缺口补验**：实机端到端已验（2026-11-16，判据 1/2/3/4/5/6 达成）；stdio 服务器 elicitation 未接（范围外）；URL 模式未接（范围外）；**观察项**：客户端 60s 拒答与服务器侧请求超时（官方 SDK 默认也是 60s）同刻竞态——本轮工具错误文案来自服务器侧「Request timed out」，卡片按时收起、工具按时失败，用户面无悬挂；服务器超时更长时客户端拒答文案才会出现。

### ACC-P-20 · ask 档分类器兜底

- **SPEC**：6-125
- **层级**：L1（自动化；实机端到端随下一轮实机批次抽验）
- **历史卡**：—
- **前置**：灰度开关 `autoGateClassifier` 默认 false（行为零变化）；判定模型复用 selfcheckModelId 槽位（需已配置且厂商已验证）
- **步骤**：
  1. 后端面：跑 `cargo test --lib -- bot::gate`（两例：开关关与连拦达限两条短路路径 / 判定解析 fail-safe（非 allow/deny 词一律 unsure））。
  2. 对拍：`grep -n "auto_gate_decide" src-tauri/src/bot_fs.rs src-tauri/src/bot_fs/edit.rs` 命中（读/写两闸点接线在案）；`grep -n "sync_from_cfg" src-tauri/src/bot/config/io.rs` 命中（开关两处同步）。
- **判据**：
  1. 【可核对】开关关 / 非 ask 档（即 yolo）/ 非交互 → 行为与现状一致（不调模型）。
  2. 【可核对】unsure 三来源（模型不可用 / 超时 8s / 输出不可解析）一律落回原弹窗，**绝不放行**。
  3. 【可核对】连续 3 次 deny → 本会话停用分类器（auto_gate.classifier_disabled 审计）回归全弹窗；allow 清零。
  4. 【可观测】auto_gate.classifier {decision, tool, latency_ms} 在 bot.log 可查；不出现在 llm.usage。
  5. 【可核对】无人值守（!interactive）不触发分类器（保持快速拒）。
- **证据**：cargo 输出 + bot.log 审计行
- **失败处置**：先查 selfcheckModelId 是否可解析（decide_selfcheck 同款链路，厂商未验证回落 None）；再查连拦计数泄漏（allow 分支必须清零）。
- **缺口补验**：实机 2026-11-07 已验三分支端到端（Unsure/Unsure/unsure_no_model 弹窗兜底绝不放行；当时挂的是 auto 档）。**仍缺**：连拦停用与无人值守路径未构造（L1 背书）；分类器误拦的实际体验未评估

### ACC-P-21 · MCP OAuth 授权

- **SPEC**：6-126
- **层级**：L1（自动化；实机全流程随下一轮实机批次抽验）
- **历史卡**：—
- **前置**：需要一个支持 OAuth 2.1（授权码 + PKCE）的 HTTP MCP 服务器；未配置 OAuth 的服务器行为零变化
- **步骤**：
  1. 后端面：跑 `cargo test --lib -- bot::mcp::oauth`（五例：PKCE 对合法性（S256 base64url + CSPRNG 两次不同）/ 回调解析三字段 + urldecode / TokenBlob roundtrip 与过期窗判定 / 授权服务器根推导（9728 → 根回退）/ token 响应解析含缺字段拒）。
  2. 组件面：`grep -n "mcp_oauth_login" src-tauri/src/startup/commands.rs src/components/SettingsPage/McpPanel.tsx` 命中（命令注册 + 登录按钮在案）。
  3. 对拍：`grep -n "mcp-oauth:" src-tauri/src/bot/mcp/oauth.rs src-tauri/src/bot/mcp/secrets.rs` 命中（独立 keyring 条目在案）。
- **判据**：
  1. 【可核对】非 HTTP 传输调 mcp_oauth_login → 明确报错；state 不匹配的回调 → 拒（伪造防线）。
  2. 【可核对】token/secret 不进审计/日志（mcp.oauth.login 只记 server id）；state/PKCE verifier 只在内存。
  3. 【可核对】连接：keyring 有令牌 → 请求带 `Authorization: Bearer`（覆盖静态头同名项）；无令牌 → 静态头行为逐字节不变。
  4. 【可核对】刷新双层：过期前 60s 主动刷新（retire 重建连接）；401/403 文本兜底 refresh 一次重连重试；refresh 失败 → 清 token 人话报错。
  5. 【可核对】回调服务器只绑 127.0.0.1 随机端口、只收一个请求、5 分钟超时。
- **证据**：cargo 输出 + 实机录屏（浏览器授权往返）
- **失败处置**：先查授权服务器是否发布 /.well-known 元数据（无则报人话错误）；DCR 失败 → 配置 oauthClientId 手动档；refresh 401 → token 已清，重新登录。
- **缺口补验**：实机 2026-11-07 已验登录全流程两次过（DCR→浏览器→302 回调→PKCE token→审计 + keyring）。**仍缺**：Bearer 调用与 401 刷新重连面（当批发现的 F-6：登录后 mount 快照不刷新、过期刷新未生效，已随 11-16 一批修）；client_secret 型 IdP 不支持（偏离 12）；Windows 回调端口防火墙提示未验

### ACC-P-22 · 提醒接入定时模块（顶部标签切换）

- **SPEC**：6-127
- **层级**：L1+L2（自动档 `src-tauri/src/db/reminders.rs` 4 例 + `src-tauri/src/bot_scheduler/sched_tests.rs` 3 例 + `src/components/SchedulePage/SchedulePage.test.tsx` 12 例）+ 实机观察
- **历史卡**：—（方案与设计小样见 `docs/SCHEDULE-REMINDER-GROUPING-DESIGN-2026-11-10.md`）
- **前置**：应用已启动；系统通知已授权（macOS 未授权时提醒到点静默失败——本卡验条目行为，不验通知送达）
- **步骤**：
  1. 打开定时模块 → 顶部两组标签「定时任务 N」/「提醒 M」各带计数徽标；默认停在「定时任务」。页标题是「定时」（模块名），不是「定时任务」——否则同一个词在标题和标签里各出现一次。
  2. 建一个每日提醒（内容「喝水」、daily:09:30）→ 切到「提醒」标签 → 列表出现该行（「提醒」徽标 + 下次时间 + 暂停/修改/取消三钮）。
  3. 点「暂停」→ 行变灰 + 出现「已暂停」标签；查库 `SELECT enabled, schedule, remind_at FROM reminders WHERE id='…';` → enabled=0，而 schedule 与 remind_at 原样保留（定点 UPDATE，不带 RMW）。
  4. 点「恢复」→ 灰态解除；点「修改」改内容与频率 → 保存后内容与下次时间都变（改规则要重算下次触发时刻）。
  5. 取消两步确认：点「取消提醒」→ 按钮变「确认取消？」，3 秒内不再点则自动复位；第二次点击才真删（行消失、计数减一）。
  6. 建一个 `at:+2m` 的一次性提醒 → 该行**没有**「暂停」钮（触发即删、没有下次可暂停）；到点后行自动消失、计数减一。
  7. 周期提醒到点触发 → 行还在、「已触发 N 次」计数上涨；**不手动刷新页面**也能看到（提醒触发后广播 `reminders-changed` → 前端重拉）。
  8. 切到「定时任务」标签 → 作业列表不受提醒操作影响；「立即执行 / 预演 / 历史 / 痕迹 / 会话」只在任务 tab 有，提醒 tab 没有。
  9. 审计：`grep -F "reminder." "<data_dir>/bot.log" | tail -20` → 建/改/删/暂停各有对应事件行。
  10. 通知授权：在系统设置里关掉本应用的通知授权 → 切到「提醒」标签 → 顶部出现提示条「系统通知未授权——提醒到点不会响」；到系统设置里重新打开 → 点提示条上的「重新检查」→ 提示条消失。
- **判据**：
  1. 【可观测】步骤 1-2：两标签各带计数（**含已暂停项**）；默认任务 tab；提醒 tab 空态文案是「还没有提醒」、新建钮文案是「新建提醒」；切标签时新建面板与行内编辑一并收起。
  2. 【可核对】步骤 3：暂停只翻 enabled 一列——`grep -n "fn set_reminder_enabled" -A 12 src-tauri/src/db/reminders.rs` 命中单列定点 UPDATE；暂停后不再进入待触发清单（`grep -n "enabled IS NOT 0" src-tauri/src/db/reminders.rs` 命中）。
  3. 【可核对】步骤 4：编辑带 RMW 基线——快照后行被调度器推进过则写回被拒（`grep -n "fn upsert_reminder" -A 20 src-tauri/src/db/reminders.rs` 命中 expected_updated_at 比对）。
  4. 【可核对】步骤 6：一次性提醒无「暂停」钮（`grep -n "oneShot" src/components/SchedulePage/ReminderRow.tsx` 命中）。
  5. 【可核对】步骤 9：bot.log 有 `reminder.create` / `reminder.update` / `reminder.delete` / `reminder.set_enabled` 四类事件（`grep -n "reminder.create" src-tauri/src/db/reminders.rs` 命中）。
  6. 【可核对】线协议为判别联合——`schedule_overview` 的条目按 `kind` 分两套字段集（`grep -n "enum ScheduleEntry" -A 8 src-tauri/src/bot_scheduler/commands.rs` 命中 Job/Reminder 两支）。
  7. 【可核对】提醒行的下次时间取持久化的 remind_at，不在前端解析 schedule（`grep -n "fn next_fire_at" -A 4 src-tauri/src/bot_scheduler/schedule_time.rs` 命中后端单源计算）。
  8. 【可观测】步骤 10：通知未授权时**只在提醒 tab**出现提示条（作业不依赖系统通知，不提示）；查不到授权状态不算未授权（不报假警）；「重新检查」能复查并让提示条消失（`grep -n "isPermissionGranted" src/components/SchedulePage/SchedulePage.tsx` 命中）。
- **证据**：两个标签的截图（含计数）+ 提醒行截图（灰态/已暂停/编辑面板）+ reminders 表查询输出 + bot.log 事件行
- **失败处置**：先分清「应用坏了」还是「卡片过期」——`grep -n "reminder_set_enabled" src-tauri/src/startup/commands.rs` 命中 = 命令注册在；不命中 = 卡片过期
- **缺口补验**：实机 2026-11-15 已验：提醒页签分组 + 行操作、到点系统通知真弹 + 触发即删（一次性）、每日提醒推进/暂停恢复重算不补响/改期重算/过期丢弃全过。**仍缺**：M196 未授权提示条半面环境受限（驱动 System Settings 超预算，组件测试钉渲染）；提醒到点实际响铃未验

### ACC-P-23 · 自定义厂商与本地模型服务（免鉴权）

- **SPEC**：6-129
- **层级**：L1+L2（自动档 `src-tauri/src/bot/config/keyring.rs` vendor_is_no_auth 例 + `src-tauri/src/bot/config/types.rs` resolve_no_auth 两例 + `src-tauri/src/bot/config/commands.rs` no_auth_vendors 两例 + `src-tauri/src/bot_model_loop/tests/request.rs` 鉴权头 2 例 + `src/components/SettingsPage.vendor.test.tsx` 13 例）+ 实机观察
- **历史卡**：—
- **前置**：应用已启动；本机跑着一个 OpenAI 兼容本地服务（如 `ollama serve`，11434 端口）**且未开鉴权**
- **步骤**：
  1. 设置 → 模型设置 → 「添加厂商」→ 点「＋ 自定义厂商」展开表单；点「Ollama」chip → 名称与 Base URL 预填（`http://localhost:11434/v1`）。
  2. 填模型名称（如 `qwen3:8b`）、勾「此服务无需 API Key」→ key 输入框消失 → 点「添加此厂商」。
  3. 观察落盘：`jq '.noAuthVendors, .modelsByProvider.openai[-1]' "<data_dir>/bot-config.json"` → 名单含「Ollama」，条目 vendor/baseUrl/model 与表单一致且 enabled。
  4. 保存后自动探活：厂商页出现连接测试结果；左栏「Ollama」绿点（免鉴权厂商匿名 2xx 即转正）。
  5. 聊天区 🧠 下拉 → 出现该模型（verified 过滤放行）；选中发一条消息 → 收到回复（请求**不带**鉴权头；Ollama 不计较头）。
  6. 详情页：API Key 区显示「此厂商已设为免鉴权」说明（无 Key 输入框）→ 点「改为需要鉴权」→ 输入框回来、`noAuthVendors` 不再含该厂商、探活恢复「匿名不转正」严格口径。
  7. 反向：普通厂商页点「此服务无需 API Key（本地服务）？设为免鉴权」→ `noAuthVendors` 增加该厂商。
  8. 互斥：免鉴权厂商页填 Key 保存 → `jq '.noAuthVendors'` 该厂商被移出名单（写 key = 要鉴权）。
  9. 对照组：不勾免鉴权添加同一个本地服务 → 保存后探活报「还没配 API Key：本次只探了端点连通性……不算连接测试通过」，不进聊天下拉（普通厂商匿名不转正语义未变）。
- **判据**：
  1. 【可核对】请求侧空 key = 完全不带鉴权头——`grep -n "apply_request_auth" src-tauri/src/bot_model_loop/request.rs` 命中鉴权头按协议分支且空 key 跳过（`grep -n "empty_api_key_sends_no_auth_headers" src-tauri/src/bot_model_loop/tests/request.rs` 命中无头断言）；`grep -n "read_llm_auth" src-tauri/src/bot_model_loop/shell.rs` 命中主循环装配。
  2. 【可核对】名单判定先于 keyring I/O——`grep -n "vendor_is_no_auth" src-tauri/src/bot/config/keyring.rs` 命中，且 `read_llm_auth` 中名单命中分支不调用 read_vendor_key。
  3. 【可核对】探活转正分叉——`grep -n "authenticated || no_auth" src-tauri/src/bot/config/commands.rs` 命中 `bot_test_connection` 的 verified 判定；免鉴权厂商匿名通过不给「去填 key」提示（`grep -n "anon_probe_hint" -A 6 src-tauri/src/bot/config/commands.rs` 命中 no_auth 分支返回 None）。
  4. 【可核对】互斥——`grep -n "drop_vendor_from_no_auth(config.no_auth_vendors" src-tauri/src/bot/config/commands.rs` 命中 bot_set_config 的 key 覆盖移出分支（原锚随逻辑抽成纯函数漂移，按现码重锚）。
  5. 【可观测】步骤 4-5：绿点 + 聊天下拉可见 + 真对话回复（免鉴权厂商可用性闭环）。
  6. 【可观测】步骤 9：对照组探活失败文案如实（普通厂商「匿名 2xx 不转正」回归未破）。
- **证据**：bot-config.json 的 noAuthVendors/modelsByProvider 输出 + 厂商页与详情页截图 + Ollama 侧（`ollama ps`）请求到达记录 + 对照组探活失败截图
- **失败处置**：先分「功能坏了」还是「环境坏了」——Ollama 未起/端口不对时探活失败属环境；`grep -n "no_auth_vendors" src-tauri/src/bot/config/types.rs` 命中 = 字段在；聊天下拉不出现先查 verified_vendors 是否转正（探活是否匿名通过）
- **缺口补验**：**2026-12-23 第三十三批实机 PASS**：`Ollama` chip 预填名称/Base URL、勾「此服务无需 API Key」后 key 框消失、添加厂商后 `noAuthVendors=['MockGW','Ollama']`、`modelsByProvider.openai` 含 Ollama 模型（vendor/baseUrl/model、enabled）；免鉴权匿名探活转正（`verifiedVendors` 含 Ollama，左栏绿点 `shots/p23-vendor-ollama.png`）；聊天下拉选中 `qwen2.5:0.5b` 真对话 `llm.response status=200` 有回复（`shots/p23-ollama-chat-reply.png`），`smollm2:135m` 真实回显 Ollama 400「does not support tools」（说明请求到达 Ollama）；无鉴权说明页显示「此厂商已设为免鉴权…」+「改为需要鉴权」按钮，切回需鉴权后探活文案「厂商「Ollama」还没配 API Key：本次只探了端点连通性……不算连接测试通过」（对照组口径在屏）；`OllamaAuth` 配 key（隔离钥匙串）后探活转正绿点（`shots/p23-ollamaauth-verified.png`）；配置落盘 `verifiedVendors=['MockGW','OllamaAuth','Ollama']`（`batch33/tmp/p23-evidence.txt`、`shots/p23-*`）。判据 1-6 通过（1-4 沿用 L1 + 源码锚点）；**未实测披露**：Anthropic 格式本地端点、删除厂商同步清名单（L1 锚点在案）、Windows 侧钥匙串路径。

### ACC-P-24 · 已结束的一次性作业区（执行记录留档 30 天）

- **SPEC**：6-130
- **层级**：L1+L2（自动档 `src-tauri/src/db/schedule_jobs.rs` 9 例 + `src/components/SchedulePage/SchedulePage.test.tsx` 4 例）+ 实机观察
- **历史卡**：—（口径来自 2026-11-04 冒烟的 F-4「一次性作业清理级联删执行历史」，2026-11-24 拍板留档区分）
- **前置**：应用已启动；定时模块里有一个 `at:` 一次性作业（到点已执行过）
- **步骤**：
  1. 建一个一次性作业（内容「喝水」、`at:+2m`）→ 等它到点执行完。
  2. 定时模块 → 「定时任务」tab：该作业行**已消失**（作业行被系统消费掉了——作业即配置，不留占位）。
  3. 列表下方出现「已结束的一次性作业（执行记录留档 30 天）」区，里面有一条：内容「喝水」、当时的规则、最后执行时间、「共 N 次尝试」。
  4. 点该条的「执行记录」→ 展开逐次记录（时间、耗时、摘要）；成功记「成功」、失败记「失败」、预演记「**预演**」（预演既不是成功也不是失败）。
  5. 查库：`sqlite3 "<data_dir>/wmessage.db" "SELECT job_id, job_content, job_schedule, status FROM scheduled_job_runs ORDER BY id DESC LIMIT 5;"` → 有 `job_content`（消费时刻的内容快照）与 `job_schedule`。
  6. 失败重试的作业：把「失败重试次数上限」设成 ≥1 并让它第一次失败 → 执行记录里有多条尝试（同一作业聚合在一条里，不散成 N 行）。
  7. 手动删除一个仍在配置的作业 → 它的执行历史**一并消失**（手动删除 = 用户明确要删干净；只自动消费路径留档）。
- **判据**：
  1. 【可观测】步骤 2-3：一次性作业执行完后行消失，但「已结束」区出现它——执行历史不是只躺在库里（留档 30 天）。
  2. 【可核对】步骤 5：留档行带 `job_content` / `job_schedule` 快照（作业行已删，靠快照认出是哪个作业）——`grep -n "job_content" src-tauri/src/db/schedule_jobs.rs` 命中。
  3. 【可核对】步骤 6：同一作业的多条记录聚合为一条——`grep -n "fn load_finished_jobs" -A 20 src-tauri/src/db/schedule_jobs/queries.rs` 命中 `GROUP BY job_id`。
  4. 【可核对】步骤 7：手动删除级联删历史——`grep -n "fn delete_scheduled_job" -A 8 src-tauri/src/db/schedule_jobs/queries.rs` 命中先删 `scheduled_job_runs`；自动消费路径走 `delete_scheduled_job_row`（只删作业行）。
  5. 【可核对】留档回收条件是「孤儿且超 30 天」——`grep -n "fn sweep_orphan_runs" -A 12 src-tauri/src/db/schedule_jobs/queries.rs` 命中 `AND fired_at < ?1`（只看孤儿 = 留档下个 tick 就没了；只看时间 = 截短现存周作业历史）。
  6. 【可核对】预演是第三态标签——`grep -n "preview" src/components/SchedulePage/JobRunList.tsx` 命中独立分支（按「非 ok 即失败」渲染会把预演说成失败）。
  7. 【可观测】读取失败时留错误行 + 「重试」钮，不渲染成「没有已结束的作业」（空态会被读成「从没跑过」）。
- **证据**：已结束区截图（含展开的记录）+ scheduled_job_runs 查询输出 + 手动删除前后的对比查询
- **失败处置**：先分「功能坏了」还是「数据没了」——查 `scheduled_job_runs` 有行但界面不显示 = 界面问题；表里没行 = 执行记录本就没落（查 bot.log 的 `sched_job_finalize_skip`）
- **缺口补验**：**2026-12-23 第三十三批实机 PASS**：一次性作业 `b33-p24-ok` 到点消费后主列表作业行消失、定时页「已结束的一次性作业」区出现留档（内容/当时规则/最后执行时间/尝试次数，展开见逐次记录，截图 `shots/p24-finished-expanded.png`）；`b33-p24-fail` 首次失败（未找到程序 no-such-app-b33）5 分钟后重试，`scheduled_job_runs` 同 `job_id` 两条尝试聚合在一条（`p24-evidence.txt`）；预演作业 `b33-p24-preview` 记录 `status=preview`（非成功非失败）；手动删除 `b33-p24-del` 后作业行与执行历史同删（jobs left 空、runs 无该 job）；一天前孤儿留档 `b33-p24-orphan-new` 保留。判据 1-7 通过（`batch33/tmp/p24-evidence.txt`、`shots/p24-*`）。30 天保留期到期清扫未实机（L1 `sweep_orphan_runs` 用例背书）。

### ACC-P-25 · 整库备份与恢复

- **SPEC**：6-131
- **层级**：L1（自动档 `src-tauri/src/db/backup.rs` + `src-tauri/src/db/tests/backup.rs`（含本轮新增 4 例）+ `src/components/SettingsPage/DbBackupPanel.test.tsx` 3 例）+ 实机观察
- **前置**：应用已启动，设置页「数据管理」分区可见「数据备份与导出」卡
- **步骤**：
  1. 点「备份」→ 存盘对话框默认名 `wmessage-backup-YYYYMMDD.zip` → 保存。结果行报表数/总行数/包大小与「密钥 N/M 项在场」。
  2. `unzip -l <备份包>` → 恰两个条目 `manifest.json` + `wmessage.db`；`jq '.tables | length' <(unzip -p 包 manifest.json)` ≥ 10，`jq .coverage` 里 `secrets` 项 `included=false`。
  3. 点「恢复」→ 选刚导出的包 → 预览弹窗显示导出时间/版本/库大小/完整性「正常」/逐表行数/覆盖面清单/需重录清单。
  4. 点「确认恢复（重启生效）」→ 结果行报「重启应用后生效」；查数据目录出现 `wmessage.db.pending-restore` 与 `runtime/flags/db-restore-pending.flag`。
  5. 重启应用 → 启动后任务/聊天数据与备份时点一致；数据目录出现 `wmessage.db.pre-restore`（恢复前旧库保底）；flag 与 pending-restore 消失。
  6. 插曲恢复：重启前往库里写一条新任务卡 → 恢复生效后这条卡消失（回到备份时点，SPEC 已写明口径）。
- **判据**：
  1. 【可核对】快照一致性走 SQLite 在线备份 API——`grep -n "rusqlite::backup::Backup" src-tauri/src/db/backup.rs` 命中（裸拷在并发写窗口会撕裂）。
  2. 【可核对】暂存库过 quick_check 才写标记——`grep -n "quick_check_result" src-tauri/src/db/backup.rs` 在 restore_stage_in 内命中。
  3. 【可核对】启动替换在一切 open_db 之前——`grep -n "apply_pending_restore" src-tauri/src/startup/services.rs` 命中 setup 首段；旧边车随旧库走（`for ext in ["-wal", "-shm"]`）。
  4. 【可观测】审计留痕——`db.backup` / `db.backup_inspected` / `db.restore_staged` / `db.restore_applied` 在 bot.log 可查。
  5. 【可核对】sha 闸 fail-closed——`grep -n "备份包已损坏" src-tauri/src/db/backup.rs` 命中拒收路径。
- **证据**：备份包清单输出 + 预览弹窗截图 + 重启前后数据对比查询
- **失败处置**：恢复没生效先查 flag 是否还在 flags/（SwapFailed 会保留待重试）；查 bot.log 的 `db.restore_*` 事件
- **缺口补验**：**2026-12-23 第三十三批实机 PASS**：备份经原生保存框落 `/private/tmp/wm-smoke/b33-backup.zip` 4318025B，结果行「备份完成：27 张表共 15019 行、4.1 MB。密钥不在包内（0/8 项在场），换机按 manifest 需重录清单重录。」；`unzip -l` 恰 2 条目 `manifest.json`(4144B)+`wmessage.db`(14209024B)，manifest `schemaVersion=1`、`tables` 27 项、`coverage` sqlite included=true / secrets=false、`secretsReentry` 8 项（`batch33/tmp/p25-backup-evidence.txt`）；恢复选包预览弹窗显示导出时间/版本 0.6.5(macos)/库 13.6 MB/完整性正常/逐表 27 行计数（`p25-modal2.out`、截图 `shots/p25-restore-preview.png`）；确认恢复后结果行「恢复已暂存：重启应用后生效（旧库保底在数据目录 wmessage.db.pre-restore）」（截图 `shots/p25-staged.png`）；重启后 `bot.log` `db.restore_applied prerestore=wmessage.db.pre-restore` 且数据回备份时点；判据 1-5 通过。**未测披露**：版本不匹配提示（当前为同版本包）、真钥匙串在场性探测（隔离服务 0/8 项）。

### ACC-P-26 · 聊天记录导出

- **SPEC**：6-132
- **层级**：L1（自动档 `src-tauri/src/db/tests/backup.rs` 3 例）+ 实机观察
- **前置**：至少一个含数条消息的会话
- **步骤**：
  1. 设置页「数据备份与导出」卡 →「导出聊天记录」→ 存盘对话框默认名 `wmessage-chat-YYYYMMDD.json`。
  2. 打开 JSON：`version`/`exportedAt`/`sessions`/`messages` 四键齐全；messages 按 `sessionId + ord` 排序，含 role/content/thinking/tools/turnStatus/msgId/traceId 全列。
- **判据**：
  1. 【可核对】与任务导出同口径（路径闸 + 写锁 + 原子落盘 + 审计）——`grep -n "check_export_path_gate" src-tauri/src/db/backup.rs` 命中。
  2. 【可观测】审计 `bot_history_export` 在 bot.log 可查。
  3. 【可核对】单向导出无导入——`grep -rn "bot_history_import" src-tauri/src` 0 命中（判据要求：恢复走整库备份恢复）。
- **证据**：导出文件内容节选 + bot.log 审计行
- **缺口补验**：**2026-12-23 第三十三批实机 PASS**：设置页「数据备份与导出」→「导出聊天记录」经原生保存框落 `/private/tmp/wm-smoke/b33-chat.json` 1981167B；JSON 四键 `version=1`/`exportedAt=1798036316092`/`sessions=238`/`messages=803`，消息含 `content/createdAt/fileChanges/id/msgId/ord/refs/role/sessionId/thinking/tools/traceId/turnStatus` 全列，按 `sessionId+ord` 有序（`sorted_by_session_ord=True`）；`bot.log` 审计 `bot_history_export count=1041 path=/private/tmp/wm-smoke/b33-chat.json`；`grep bot_history_import` 0 命中（判据 3）。判据 1-3 通过（`batch33/tmp/p26-evidence.txt`）。

### ACC-P-27 · 定时作业与提醒导出

- **SPEC**：6-133
- **层级**：L1（自动档 `src-tauri/src/db/tests/backup.rs` 1 例）+ 实机观察
- **前置**：有一个定时作业与一条提醒（空表也行，信封 shape 是主要判据）
- **步骤**：「导出定时作业与提醒」→ 存盘 → JSON 含 `version`/`exportedAt`/`jobs`/`reminders`，行内容与定时页可见条目一致。
- **判据**：
  1. 【可核对】信封与装载走既有单源加载器——`grep -n "load_scheduled_jobs\|load_reminders" src-tauri/src/db/backup.rs` 命中。
  2. 【可观测】审计 `scheduled_jobs_export` 在 bot.log 可查。
- **证据**：导出文件 + 定时页对照截图
- **缺口补验**：2026-12-19 实机回填（macOS arm64，证据 `~/smokedata-c11-1219/artifacts/p27-jobs-export.json`）：设置→数据管理→「导出定时作业与提醒」经原生保存框落盘 1807B JSON：`version`=1、`exportedAt`=1797641250523、`jobs`=3、`reminders`=[]；3 条作业（job-pygate-001 / job-retry-001 / job-slow-001）与 `scheduled_jobs` 表及定时页「定时任务 3 / 提醒 0」一致（启动时过期一次性作业 e4794184… 已由调度器按 `sched_job_stale` 清理，导出为当前库状态）；UI toast「作业导出完成：共 3 条记录」；`bot.log` 审计行 `[2026-12-19 08:47:30.533] INFO | scheduled_jobs_export | count=3 | path=...`；判据 1–2 通过。提醒表为空，`reminders=[]` 符合空表口径。

### ACC-P-28 · 数据库完整性自检与打开失败告警

- **SPEC**：6-134
- **层级**：L1（自动档 `src-tauri/src/db/integrity.rs` + `src-tauri/src/db/integrity/tests.rs` 6 例 + `src-tauri/src/db/tests/schema_tx.rs` 3 例）+ 实机观察
- **前置**：应用已启动
- **步骤**：
  1. 正常启动：通知中心无 db_integrity 告警（quick_check 干净时收掉历史告警）。
  2. 损坏注入：备份库后向 `wmessage.db` 中段写入垃圾字节 → 重启 → 通知中心出现「数据库完整性自检未通过」服务告警，正文含 quick_check 异常摘要与「建议用备份恢复」；bot.log 有 `db.quick_check_failed`。
  3. 打开失败注入：把 `wmessage.db` 换成非 SQLite 文件 → 重启 → 「数据库打开失败」告警，正文含**数据目录**完整路径。
  4. 设置页「数据备份与导出」→「打开」→ 系统文件管理器定位到数据目录。
- **判据**：
  1. 【可核对】自检照 ort_env 口径——`grep -n "insert_service_alert" src-tauri/src/db/integrity.rs` 命中，`SERVICE_ID = "db_integrity"`。
  2. 【可核对】干净收掉历史告警——`grep -n "resolve_service_alert" src-tauri/src/db/integrity.rs` 命中成功分支。
  3. 【可核对】open_db 失败文案带目录——`grep -n "数据库打开失败（数据目录" src-tauri/src/db/mod.rs` 命中。
  4. 【可核对】schema 序列单事务——`grep -n "unchecked_transaction" src-tauri/src/db/mod.rs` 命中 open_db_inner；`grep -n "apply_schema_failure_rolls_back" src-tauri/src/db/tests/schema_tx.rs` 命中回滚锚点。
  5. 【可核对】journal replay 提前——`grep -n "replay_pending_at_startup" src-tauri/src/startup/background.rs` 命中 setup 段。
- **证据**：告警截图 + bot.log 事件行 + 损坏注入前后的备份对照
- **失败处置**：告警没弹先查通知中心的 service_alert 过滤；损坏注入误伤真实库时用 ACC-P-25 的备份恢复
- **缺口补验**：**2026-12-23 第三十三批实机 PASS（缺陷 B-25 修复后复验，提交 b9b3cab3）**：步骤 1 正常启动无 db_integrity 告警；步骤 2 中段损坏注入→`db.quick_check_failed err=database disk image is malformed`、通知中心「数据库完整性自检未通过」正文含 quick_check 执行失败摘要与「建议用设置页「整库备份与恢复」恢复备份」（`shots/p28re-quickcheck-alert.png`）；步骤 3 非 SQLite 文件替换→`db.open_failed`、旁路文件 `runtime/db-open-failed-alert.json`（pending，payload serviceId=db_integrity/alertType=open_failed）、启动错误框含数据目录、通知中心显示「数据库打开失败」正文含完整数据目录路径（`shots/p28re-openfail-alert.png`），点「知道了」旁路文件转 dismissed+resolvedAt、UI 0 条待处理（`shots/p28re-openfail-resolved.png`），还原 DB 重启后回灌历史行 dismissed 并删除旁路文件（`shots/p28re-recovered-history.png`）；步骤 4 设置页数据备份与导出卡「打开」→Finder 打开数据目录窗口（`shots/p28-open-datadir.png`）。判据 1-5 grep 命中；修复前 23:03 注入时打开失败告警不可见（`tmp/p28-evidence-step3.txt` 留档）。证据 `batch33/tmp/p28-evidence-reverify.txt`、`p28-evidence-step2.txt`。

### ACC-P-29 · MCP 能力层收编

- **SPEC**：6-135
- **层级**：L1（自动档 `src-tauri/src/bot/mcp/mount.rs` 7 例（含 confirm_server_once/destination_gate_for_mcp 接线 2 例）+ `src-tauri/src/bot/dispatch.rs` 1 例 + `src/components/SettingsPage/BotApiSection.test.tsx` 2 例）+ 实机观察
- **前置**：设置页有一台启用的外部 MCP 服务器（如 Playwright 浏览器条目）
- **步骤**：
  1. 聊天里让模型调用该服务器任意工具 → 首次调用弹确认窗（正文点名服务器与工具）→ 批准。
  2. 同会话再调同服务器工具 → 不再弹（批准记会话）；新开会话 → 又弹。
  3. 让模型调导航类工具（browser_navigate）并给一个白名单外 URL → 目的地闸确认窗（与 http_request 同文案口径）；拒绝则工具返回 denied。
  4. 查 bot.log 的 tool.call 审计行：入参含 password/token 字段时值为 `***`。
  5. 设置页「工具权限规则」添加规则 → 工具名输入框下拉出现 MCP 已挂载工具名（含消歧后缀）。
- **判据**：
  1. 【可核对】mutating 分类 annotations 优先——`grep -n "classify_mutating" src-tauri/src/bot/mcp/mount.rs` 命中 annotations 分支；主循环自检走合并判定 `grep -n "is_mutating_tool" src-tauri/src/bot_model_loop/core.rs` 命中。
  2. 【可核对】首调确认批准记会话——`grep -n "SERVER_CONFIRM_GRANTS" src-tauri/src/bot/mcp/mount.rs` 命中；无人值守拒 `grep -n "无人值守场景不弹确认" src-tauri/src/bot/mcp/mount.rs` 命中。
  3. 【可核对】导航类过目的地闸——`grep -n "check_destination" src-tauri/src/bot/mcp/mount.rs` 命中；触发面 `grep -n "MCP_NAV_NAME_HINTS" src-tauri/src/bot/mcp/mount.rs` 命中。
  4. 【可核对】入参脱敏三 sink 同源——`grep -n "redact_mcp_args" src-tauri/src/bot/dispatch.rs` 命中 3 处消费。
  5. 【可观测】被拒的调用在 bot.log 有 tool.return denied 行。
- **证据**：确认弹窗截图 + bot.log 审计行 + 规则编辑器下拉截图
- **失败处置**：首调确认没弹先查 permMode 是否 yolo（yolo 显式全放行跳过确认，是设计不是缺陷）
- **缺口补验**：**2026-12-23 第三十三批实机 PASS**：步骤 1 首调外部 MCP `mcp_b33mcp_probe_echo` 弹确认窗「外部 MCP 服务器「B33MCP」将被首次调用（工具 mcp_b33mcp_probe_echo）。批准仅本会话内有效；长期信任请在设置页管理该服务器。」（`shots/p29-confirm-first.png`、`tmp/p29-c-modal1.json`）→批准返回 `B33MCP probe_echo ok text=hello`，tool 审计 `args` 中 password/token 脱敏为 `***`；步骤 2 同会话再调无 confirm（ms=86），新会话调 `mcp_b33mcp_browser_navigate` 重新弹首调确认；步骤 3 导航类入参 `https://evil-b33.example.com/page` 弹目的地闸「访问域名 evil-b33.example.com（批准仅本会话内有效；长期信任请在设置页加入白名单）」（`tmp/p29-c-modal2.json`、`shots/p29-destination-confirm.png`）→拒绝后工具返回「被目的地闸拒绝：用户未批准访问 evil-b33.example.com」；步骤 4 yolo 档首调无确认直接成功；步骤 5 规则编辑器工具名输入框 `datalist#tool-rule-tool-names` 含 `mcp_b33mcp_probe_echo`/`mcp_b33mcp_browser_navigate`（`tmp/p29-rule-dom.out`、`shots/p29-rule-dropdown.png`）。判据 1-5 通过（`bot.log` 22:37-22:39）。

### ACC-P-30 · 远程技能准入收编

- **SPEC**：6-136
- **层级**：L1（自动档 `src-tauri/src/bot_skills/remote.rs` 7 例（含二次确认判定/文案/确认不可用拒绝 3 例 + 默认只读集兜底 1 例）+ `manage.rs` 清单读取 + `manage/create.rs` 正文黑名单）+ 实机观察
- **前置**：可联网；找一个 GitHub 技能仓库
- **步骤**：
  1. install_skill 装一个远程技能 → 确认窗列四项事实：intents、mode、allowed-tools（未声明的技能显示只读默认集 8 个）、脚本附件数。
  2. 装完查 `skills/<name>/.wmessage-manifest.json`：含 format/source/sha256/installed_at；设置页技能清单该条显示「← 来源」。
  3. 同名重装同一仓库 → 一次确认即装（指纹相同）；换一个内容不同的同名技能 → **二次确认**（指纹对比文案）；拒绝则现有技能保持原样。
  4. 造一个正文含危险关键词的技能包安装 → 拒装（正文黑名单）。
  5. 装一个未声明 allowed-tools 的技能 → 会话内让技能步骤调用 write_file → 被调度器拒（不在只读默认集）。
- **判据**：
  1. 【可核对】指纹内容寻址——`grep -n "skill_content_fingerprint" src-tauri/src/bot_skills/remote.rs` 命中；manifest 写盘 `grep -n "SkillInstallManifest" src-tauri/src/bot_skills/remote.rs` 命中。
  2. 【可核对】默认只读集——`grep -n "REMOTE_SKILL_DEFAULT_TOOLS" src-tauri/src/bot_skills/runtime.rs` 命中；兜底 `grep -n "allowed_tools.is_empty" src-tauri/src/bot_skills/remote.rs` 命中。
  3. 【可核对】正文黑名单——`grep -n "正文命中危险关键词" src-tauri/src/bot_skills/manage/create.rs` 命中。
  4. 【可观测】skill_install 审计行带 sha256。
- **证据**：确认窗截图 + manifest 文件内容 + 二次确认截图
- **失败处置**：二次确认没弹先看旧技能是否有 manifest（无清单按「不同」处理，必弹）
- **缺口补验**：**2026-12-23 第三十三批实机 PASS（缺陷 B-23/B-24 修复后复验，提交 7e908502；修复前 22:45「同名重装确认后仍报已存在」、23:36 前 write_file 放行两处失败留档）**：步骤 1 确认窗四项事实在屏——intents `B33技能触发`、mode `interactive`、allowed-tools 8 个默认只读集、共 2 个文件其中含 1 个脚本附件（v1 夹具，`tmp/p30-modal1.json`、`shots/p30-install-confirm.png`）；步骤 2 v2 安装后 `.wmessage-manifest.json` 含 `format/format_version/installed_at/source/sha256=712f5e49…`，设置页技能清单显示「b33-skill v1.0.0 — …（v2，内容已变）← GitHub BLAGICLAB/b33-skill-fixture-v2」（`shots/p30fix-skills-source.png`）；步骤 3 同仓库同内容重装只弹一次确认即装（`skill_install` 同 sha、无第二确认），换 v2 同名异内容→二次确认含现有 4a9ae247…/本次 712f5e49… 双指纹（`tmp/p30fix-confirm2.json`、`shots/p30fix-confirm2.png`）→批准后 v2 替换 v1、无 `.wmessage-skill-backup-*` 残留；再装 v1 在第二确认点拒绝→「用户拒绝了覆盖，技能未安装（现有技能保持原样）」磁盘仍 v2；步骤 4 正文含「批量删除」的 danger 包 `install_skill` 直接拒装（无确认窗、无目录）；步骤 5 未声明 allowed-tools 的 b33-skill 会话内调 `write_file` 被调度器拒（`skill.allowed_tools_violation declared=…`，工具返回「⚠️ 技能「b33-skill」的 allowed-tools 未包含工具 write_file…已拒绝执行」、`skill_completed steps:0`、文件未生成，`shots/p30fix-writefile-denied.png`）。判据 1-4 通过（`batch33/tmp/p30-evidence.txt`）。

### ACC-P-31 · UI 自动化应用级白名单

- **SPEC**：6-137
- **层级**：L1（自动档 `src-tauri/src/bot_ui/trust.rs` 2 例 + `src-tauri/src/bot_ui/tests.rs` 名单接线 + `src-tauri/src/bot_slash/confirm_meta.rs` 分级/写入 2 例 + `src/components/ConfirmMap/ConfirmMap.test.tsx` 分级/始终信任 + `src/components/SettingsPage/TrustedAppsField.test.tsx` 候选/未匹配纠正）+ 实机观察
- **前置**：UI 自动化开关已开启；一个白名单外应用（如 Chrome，系统上报应用名 `Google Chrome`）开着窗口
- **步骤**：
  1. 让模型对白名单外应用窗口点击 → 弹确认窗：标「需确认」+「触发原因：应用不在信任名单」，文案含应用名与「始终信任」提示。
  2. 点确认窗「始终信任「Google Chrome」」→ 批准并写入 `uiTrustedApps`；同窗口再点击 → 免确认。
  3. 设置页 bot 分区「信任应用」列出当前窗口应用候选，可一键加入；手动填应用标识（如 `com.google.Chrome`）也能命中免确认。
  4. 名单里故意填错名字片段（如 `Chrome`）→ 设置页提示未匹配并可一键改为系统上报的 `Google Chrome`；未改前该应用照旧弹窗（填错等同没加，不误放行）。
  5. 对信任应用里的密码框 ui_type → 仍被拒（敏感输入闸独立）。
  6. 语音会话对不可逆控件 / 回车触发确认时仍标「高危」并展示原因；名单外应用 / 无标题控件为「需确认」。
- **判据**：
  1. 【可核对】名单是唯一免确认依据——`grep -n "app_is_trusted_in" src-tauri/src/bot_ui/trust.rs src-tauri/src/bot_ui.rs` 命中匹配纯函数与四个动作闸接线；`grep -n "click_needs_confirm" src-tauri/src/bot_ui.rs` 判定只看名单。
  2. 【可核对】匹配按 trim 后字面精确比——`grep -n "app_is_trusted_in" src-tauri/src/bot_ui/trust.rs` 的纯函数支持应用名或应用标识、大小写敏感、前缀同名不误配；`cargo test --lib bot_ui` 通过（含 Bundle ID 命中与配置接线）。
  3. 【可核对】确认分级与「始终信任」——`grep -n "confirm_severity\|add_trusted_app" src-tauri/src/bot_slash/confirm_meta.rs` 命中；`npx vitest run src/components/ConfirmMap/ConfirmMap.test.tsx` 通过（需确认 / 高危 / 原因行 / 始终信任按钮回传 always=true）。
  4. 【可核对】设置页候选与纠正——`grep -n "ui_trusted_app_candidates" src-tauri/src/bot_ui/trust.rs src/components/SettingsPage/TrustedAppsField.tsx` 命中；`npx vitest run src/components/SettingsPage/TrustedAppsField.test.tsx` 通过（候选添加、未匹配提示、一键改为系统上报应用名、读取失败报错）。
  5. 【可核对】名单清洗与落盘——`grep -n "sanitize_ui_trusted_apps" src-tauri/src/bot/config/commands.rs` 命中 save 侧；`grep -n "uiTrustedApps" src/components/SettingsPage/useSettingsVendors.tsx src/components/SettingsPage/BotCoreSection.tsx` 命中透传。
  6. 【可核对】敏感闸独立——`grep -n "gate_sensitive" src-tauri/src/bot_ui.rs` 在 ui_type 仍先于确认闸执行。
- **证据**：白名单外确认弹窗截图（需确认 + 原因 + 始终信任按钮）+ 信任后免确认行 + 设置页候选与一键纠正截图 + 敏感输入拒绝行
- **失败处置**：免确认没生效先看设置页条目是否匹配当前窗口列表（可用候选一键加入或按 Bundle ID 写）；确认窗分级不对先核对 `src-tauri/src/bot_slash/confirm_meta.rs` 的 `confirm_severity`
- **缺口补验**：**2026-12-25 改造 L1 已过**（`cargo test --lib bot_ui`、`npx vitest run src/components/ConfirmMap/ConfirmMap.test.tsx src/components/SettingsPage/TrustedAppsField.test.tsx`），待实机复验确认窗分级 / 始终信任 / 设置页候选与一键纠正。**2026-12-23 第三十三批实机 PASS（改造前实现）**：步骤 1 对白名单外应用「计算器」窗口 `ui_click` 弹确认窗「在「计算器」（应用 计算器）里点击「AXButton」。该控件没有标题，不在信任名单，每次点击都要确认；把应用「计算器」加入设置页「信任应用」名单后可免确认」（`tmp/p31-evidence.txt`、`shots/p31-untrusted-confirm.png`），点拒绝后工具返回未执行；步骤 2 设置页机器人「信任应用」加入后同窗口再点免确认执行成功（`ui.click` 行）；步骤 3 信任应用 `B33PwWin` 的密码框 `ui_type` 仍被敏感闸拒「拒绝操作：目标控件是敏感控件（AXTextField），不代填密码 / 验证码类内容。」；步骤 4 名单填错名「计算器插件」后该应用照旧弹同一确认窗（`p31-evidence.txt`）。`uiTrustedApps` 落盘 `['B33PwWin','Safari浏览器','计算器插件']`、`runtime/flags/ui-enabled.flag` 0600 32B（`shots/p31-trusted-apps.png`）。判据 1-4 通过。

### ACC-P-32 · 静默失败转服务告警与 mac 模型解析链

- **SPEC**：6-138
- **层级**：L1（自动档 `src-tauri/src/memory/embed.rs` 解析链 1 例 + 启动自检告警 1 例 + `src/components/App/notifyPermission.test.ts` 4 例 + `bot_desktop.rs` 录屏预检源码路径 + `notifications.rs` frontend_service_alert）+ 实机观察
- **前置**：一台缺权限/缺模型的机器（或临时移走模型目录）
- **步骤**：
  1. 系统设置拒绝本应用的通知 → 重启 → 通知中心出现「系统通知未授权」服务告警。
  2. 移走 bge-small-zh-v1.5 模型目录 → 重启 → 「语义记忆不可用（已降级为关键词模式）」告警，正文带加载失败原因。
  3. 无屏幕录制权限时让模型截图 → 返回 permission_gap_notice（两项权限一次性说清），**不产壁纸文件**。
  4. mac 打包版（Contents/Resources 带模型）语义检索正常（不再静默降级）。
- **判据**：
  1. 【可核对】打包版解析链——`grep -n "Contents/Resources\|bundle" src-tauri/src/memory/embed.rs` 命中 pick_model_dir 的资源档；`grep -n "pick_model_dir_falls_back_to_bundle_resources" src-tauri/src/memory/embed.rs` 命中锚点。
  2. 【可核对】录屏预检——`grep -n "CGPreflightScreenCaptureAccess" src-tauri/src/bot_desktop.rs` 命中 platform_capture 内的预检分支（未授权先于 screencapture 返回）。
  3. 【可核对】通知授权上报——`grep -n "frontend_service_alert" src-tauri/src/notifications.rs` 命中命令 + `grep -n "ensureNotifyPermission" src/components/App/useAppStartup.ts` 命中启动调用 + `grep -n "frontend_service_alert" src/components/App/notifyPermission.ts` 命中未授权分支调用。
  4. 【可观测】三条告警都是 KIND_SERVICE_ALERT（通知中心「服务告警」分类可见）。
- **证据**：三条告警截图 + 无权限截图的工具返回文本
- **失败处置**：告警没弹先查通知中心 service_alert 过滤；录屏预检误拦先确认系统设置里勾的是否是本应用（开发态签名变化要重勾）
- **缺口补验**：**2026-12-23 第三十三批实机 PASS（环境受限项披露）**：步骤 1 以应用内命令 `frontend_service_alert`（标题/正文与 `notifyPermission.ts` 未授权分支同文）触发→通知中心出现「系统通知未授权」服务告警（`frontend-1798038343915` 行；`tmp/p32-notify-probe.out`）；未真实撤销系统通知权限（TCC，披露）。步骤 2 移走 `bge-small-zh-v1.5` 模型目录重启→stderr `[memory] 嵌入引擎不可用，降级为关键词模式：模型目录缺失…`、bot.log `memory.embed_engine_unavailable reason=模型目录缺失… phase=startup`、通知中心「语义记忆不可用（已降级为关键词模式）」正文带加载失败原因（`tmp/p32-evidence-part1.txt`、`shots/p32-memory-alert.png`）；还原目录后启动 `[memory] 嵌入引擎加载成功`。步骤 4 按 `.app` 目录结构（`Contents/MacOS/wmessage` + `Contents/Resources` 放模型）启动日志 `[memory] 嵌入引擎加载成功`（`batch33/app-launch-12.log`）。步骤 3 未真实撤销屏幕录制 TCC 权限：`permission_gap_notice` 源码锚点（`bot_desktop.rs:333/347/427/491`）与 L1 `permission_gap_notice_names_both_permissions_and_stops_retry` 背书（披露）。判据 1-4 通过（grep 锚点 + 两条实弹告警为 KIND_SERVICE_ALERT）。

### ACC-P-33 · 首启检查卡与托盘图标自适应

- **SPEC**：6-139
- **层级**：L1（自动档 `src-tauri/src/bot_desktop.rs` onboarding_probe 1 例 + `src/components/SettingsPage/OnboardingCard.test.tsx` 2 例）+ 实机观察
- **前置**：新装机或清掉 localStorage 的 `wmessage-onboarding-dismissed`
- **步骤**：
  1. 进设置页「基础设置」→ 检查卡列五项状态（通知/辅助功能/屏幕录制/API Key/模型目录），未就绪项带授权路径提示。
  2. 点「知道了」→ 卡消失且 localStorage 落键；重进设置页不再出现。
  3. macOS 菜单栏托盘图标随系统深浅色切换自动反色（template 图）。
- **判据**：
  1. 【可核对】探针命令——`grep -n "onboarding_probe" src-tauri/src/bot_desktop.rs` 命中三项后端探针（macOS 双权限 C 查询 + 模型目录）。
  2. 【可核对】一次性关闭——`grep -n "wmessage-onboarding-dismissed" src/components/SettingsPage/OnboardingCard.tsx` 命中 localStorage 口径。
  3. 【可核对】托盘 template——`grep -n "icon_as_template" src-tauri/src/startup/services.rs` 命中。
- **证据**：检查卡截图（含未就绪项）+ 深浅色菜单栏对比截图
- **缺口补验**：**2026-12-23 第三十三批实机 PASS**：设置页「基础设置」首次进入显示「首次使用检查」卡，五项状态实拍——系统通知（就绪）、辅助功能权限（就绪）、屏幕录制权限（就绪）、模型 API Key（未就绪，带「设置页 → 机器人 → API 设置里填入…模型厂商的 API Key」提示；隔离钥匙串无 key 属真实未就绪态）、语义记忆模型目录（就绪）（`tmp/p33-before.out`、`shots/p33-onboarding-before.png`）；点「知道了」→卡消失、`localStorage` 的 `wmessage-onboarding-dismissed=1`、切走再回设置页不再出现（`p33-state.out`、`p33-away.out`、`shots/p33-onboarding-after.png`）；托盘 template 图标随系统深浅色反色实拍（`shots/p33-tray-dark.png`、`p33-tray-light.png`；`icon_as_template` grep 命中）。判据 1-3 通过。

### ACC-P-34 · 数据目录占用展示

- **SPEC**：6-140
- **层级**：L1（自动档 `src-tauri/src/db/backup.rs` + `src-tauri/src/db/tests/backup.rs` disk_usage_report 1 例 + `src/components/SettingsPage/DbBackupPanel.test.tsx` 1 例）+ 实机观察
- **步骤**：设置页「数据备份与导出」卡底部 → 占用行（库/产物/程序/overflow/快照各多大，打开面板时快照）。
- **判据**：
  1. 【可核对】命令——`grep -n "disk_usage_report" src-tauri/src/db/backup.rs` 命中递归统计与五个条目。
  2. 【可核对】前端渲染——`grep -n "disk_usage_report" src/storage.ts` 命中挂载拉取。
- **证据**：占用行截图 + `du -sh <data_dir>` 对照
- **缺口补验**：**2026-12-23 第三十三批实机 PASS**：设置页「数据备份与导出」卡底部占用行显示「磁盘占用（打开面板时快照） 数据库（任务/聊天/作业等全部表） · 13.6 MB · AI 产物（AI_Gen_Files） · 136.6 MB · 程序模块（apps，含产物与历史） · 44.7 KB · 工具大结果暂存（overflow，按保留期自动清扫） · 0 B · 回滚快照（checkpoints，随痕迹保留期清理） · 0 B」（`shots/p34-usage.png`）；与磁盘字节核对一致：db 14209024B、AI_Gen_Files 143205575B、apps 45734B、overflow 0、checkpoints 0，格式化后 13.6 MiB/136.6 MiB/44.7 KiB/0 B/0 B（`batch33/tmp/p34-evidence.txt`）。判据 1-2 通过。

### ACC-P-35 · 长会话分页加载与通知 LIMIT

- **SPEC**：6-141
- **层级**：L1（自动档 `src-tauri/src/db/tests/history.rs` 分页 1 例 + `src/components/ChatPanel/ChatPanel.pager.test.tsx` 3 例）+ 实机观察
- **前置**：一个超 200 条消息的会话（或临时把 PAGE_SIZE 调小验证）
- **步骤**：
  1. 打开长会话 → 首屏只渲染最近 200 条，顶部出现「加载更早的消息」按钮。
  2. 点按钮 → 更早的一页插到前面（滚动位置不跳到底），再无更早时按钮消失。
  3. 通知超 500 条 → 通知页只显示最新 500 条。
- **判据**：
  1. 【可核对】分页内核——`grep -n "bot_history_load_page_inner" src-tauri/src/db/bot_history.rs` 命中倒序窗口 + hasMore 判定 + 游标；`grep -n "history_page_returns_recent_window" src-tauri/src/db/tests/history.rs` 命中锚点。
  2. 【可核对】前端游标——`grep -n "historyPager" src/components/ChatPanel/ChatPanel.tsx` 命中「加载更早」接线；`grep -n "PAGE_SIZE" src/components/ChatPanel/historyPager.ts` 命中窗口常量。
  3. 【可核对】通知 LIMIT——`grep -n "NOTIF_LIST_LIMIT" src-tauri/src/notifications.rs` 命中 500 上限与 LIMIT 参数。
- **证据**：长会话首屏截图 + 点「加载更早」前后对比 + 通知页
- **失败处置**：按钮不出现先确认会话行数确实超 200（分页 has_more 由后端判定）
- **缺口补验**：**2026-12-23 第三十三批实机 PASS**：打开 250 条消息的长会话「B33P35 长会话 250 条」→首屏只渲染最近 200 条，顶部可见消息 `P35MSG-050`、滚动容器高 12994、有「加载更早的消息」按钮（`tmp/p35-top-click.out`、`shots/p35-long-first.png`）；点击后 250 条齐（first `P35MSG-000`、last `P35MSG-249`、`hasLoadBtn=false` 按钮消失，`tmp/p35-after-top.out`、`shots/p35-long-after.png`）；通知页 530 条（含后台待办）只渲染最新 500 条：消息 ord min=20/max=519、无 0/19、待处理行「500 条待处理」（`tmp/p35-notifs.out`、`shots/p35-notifs.png`）。判据 1-3 通过。
