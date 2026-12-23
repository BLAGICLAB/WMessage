# C-11 第三十四批实机验证（2026-12-24）：C-1 冒烟剩余 8 卡

本批执行台账 C-1 的 8 张冒烟卡：M204 / M205 / M206 / M207（MCP OAuth 全链）与
M217 / M218 / M219（MCP 生命周期）+ M228（elicitation 能力声明）。使用隔离 keyring
服务（wmessage.bot.v1.b34，临时补丁见 `artifacts/b34-temp-keyring-patch.diff`）与本地
mock 网关 / 官方 SDK 1.32.2 桩，测前完整备份 live 数据与 WebKit，测后已原样还原。

## 一、结果总览

| 卡 | 结果 | 主要证据 |
|---|---|---|
| M204 | **PASS（首跑揪出 B-26 并修复后干净重跑）** | 见 §二；`artifacts/b34-evidence/m204-evidence.txt`、`m204-first-run-*` |
| M205 | **PASS** | `artifacts/b34-evidence/m205-evidence.txt`、`malicious-1895*.log` |
| M206 | **判据 1/3 PASS；判据 2 环境受限（L1 背书）** | `artifacts/b34-evidence/m206-evidence.txt` |
| M207 | **PASS（判据 1 基线历史 8 处、增量 0，已披露）** | `artifacts/b34-evidence/m207-evidence.txt` |
| M217 | **判据 1/2 PASS；判据 3 部分（L1 背书）** | `artifacts/b34-evidence/m217-evidence.txt` |
| M218 | **PASS（判据 1/2/3）** | `artifacts/b34-evidence/m218-evidence.txt` |
| M219 | **PASS（判据 1/2/3）** | `artifacts/b34-evidence/m219-evidence.txt` |
| M228 | **PASS（判据 1/2/3，基线历史 4 处、增量 0，已披露）** | `artifacts/b34-evidence/m228-evidence.txt` |

新发现：B-26（M204 首跑缺陷，已修）、B-27（OAuth 过期角标把 1 小时有效令牌显示为
「授权已过期」，未修，已登记台账）。

## 二、逐卡结果与判据

### M204 OAuth 登录全链（主卡）

- **修复前首跑（缺陷 B-26）**：隔离环境登录成功（`mcp.oauth.login` 入日志、令牌进隔离
  keyring），但紧接着出现 `mcp.discover_failed`（初始化握手 401 Auth required），桩日志
  `/mcp POST authPresent:false`。根因：`http_client_for_mcp` 通过 `elicit::app_handle()`
  取 OAuth 令牌挂 Bearer，而进程级 app 原先只在首次工具调用 `execute_mcp_tool` 时登记
  （`mount.rs`）；登录后立即发现 / 设置页展开工具 / 模型循环发现都早于首次工具调用 →
  `app_handle()` 为 None → 请求不带 Authorization。首跑证据见
  `artifacts/b34-evidence/m204-first-run-{server.log,botlog-segment.txt,port-samples.txt,ui-after-login.txt,keychain-attrs.txt,stale-keychain-dialog.png}`。
- **修复（B-26）**：`src-tauri/src/startup/background.rs::spawn_early` 在 `manager::shared()`
  前调用 `bot::mcp::elicit::set_app(app.handle().clone())`；`src-tauri/src/startup/mod.rs`
  新增源码锚点回归测试 `spawn_early_registers_elicit_app_before_mcp_host`（先红后绿）。
  修改 diff 见 `artifacts/b34-fix-m204-app-register.diff`。
- **修复后干净重跑（PASS）**：
  1. 判据 1：`mcp.oauth.login | server=b34oauthsrv0001` 全日志计数 1；`mcp.tools_discovered |
     id=b34oauthsrv0001 | name=B34OAuth | tools=1` 计数 1。桩日志显示 metadata 发现 3 次、
     `/register` 分配 b34-client-1、`/authorize` 回调 `http://127.0.0.1:54569/callback`
     带 state / S256 PKCE / resource、`/token` pkce_ok / client_ok / redirect_ok / issued 均
     true，`/mcp` 全部 authPresent:true authMatches:true。
  2. 判据 2：mockgw 模型请求 tools_count=68 且 tools_names 含 mcp_b34oauth_ping；首调确认窗
     批准后 `tool.return ... preview=B34PONG oauth-ok`，模型第二轮 last_tool 含 B34PONG。
  3. 判据 3：bot.log 全文 grep 内网地址：基线已有 28 处 127.0.0.1（均为 2026-11-16 历史
     `llm.retry` 行），本轮新增段 0 处；169.254. / 192.168. / 10. 全文 0 处。按「基线不变、
     本轮增量 0」口径记 PASS 并披露历史基线。
  4. 判据 4：授权延迟 3.5s 窗口内 15 个采样点仅见 wmessage 监听 127.0.0.1:54569（与桩
     redirect_uri 端口一致）；06:43:05.886 起采样为空，回调后端口已关闭。
  5. 凭据落点：隔离 keyring 条目 svce=wmessage.bot.v1.b34、acct=mcp-oauth:b34oauthsrv0001
     存在（不输出密码）；data_dir JSON 无 mcp-oauth / b34-access，无 bot-mcp-oauth.json。
  6. 观察 B-27：登录成功后设置页 OAuth 行立即显示「授权已过期」——桩签发 1 小时令牌，
     `src/components/SettingsPage/McpPanel.tsx:240-246 oauthExpiryText` 以整天取整，days=0
     即判「授权已过期」；实际 `mcp_oauth_status` 返回 authorized:true 且 expiresAtMs 在未来。
     不阻塞本卡判据，登记为待修 B-27（本轮未改）。
- 截图：`artifacts/b34-shots/b34-00-start-clean.png`、`m204-chat-called.png`；
  原始采样 `artifacts/b34-evidence/m204-port-samples-clean.txt`、`m204-keychain-attrs.txt`。

### M205 派生端点逐 URL 过闸（负向）

- 三台恶意 authserver（18952 → http://169.254.169.254/、18953 → http://10.0.0.1/、
  18954 → file:///etc/passwd）分别经设置页 B34Mal169 / B34Mal10 / B34MalFile 的
  「OAuth 登录」触发，均弹错误框：
  - 「出错了 内部错误：URL 安全闸：拒绝内网/保留 IPv4 地址：169.254.169.254 不可自动重试；请反馈日志（含复现步骤） 确定」
  - 「…拒绝内网/保留 IPv4 地址：10.0.0.1…」
  - 「…URL 安全闸：URL 仅支持 http/https…」
- 判据 1：三例均指向「URL 安全闸」，不是「连不上」。
- 判据 2：三份 `stub/malicious-1895{2,3,4}.log` 均仅 listening + 两次
  GET `/.well-known/oauth-protected-resource`（状态探测 + JSON 取回），无第二跳后续请求。
- 判据 3：本轮 bot.log 新增字节数 0（offset 5182047 前后一致）；全文 grep
  169.254. / 10.0.0.1 / 192.168. 均 0。
- 证据：`artifacts/b34-evidence/m205-evidence.txt`、`malicious-1895{2,3,4}.log`、
  `m205-dialog{169,10,file}.out`；截图 `b34-shots/m205-mal{169,10,fl}-error.png`。

### M206 凭据文件权限与登出不再假成功

- 判据 1（macOS）：登录后隔离 keyring 条目 svce=wmessage.bot.v1.b34、
  acct=mcp-oauth:b34oauthsrv0001 存在（`artifacts/b34-evidence/m204-keychain-attrs.txt`），
  data_dir 的 JSON 中 mcp-oauth / b34-access 命中 0、无 bot-mcp-oauth.json。
- 判据 2（Linux 降级档）：本机 macOS 无法实际走 PlaintextFile 后端，披露为环境受限；
  以 L1 `bot::mcp::secrets::tests::oauth_plaintext_store_write_read_delete_roundtrip`
  （断言 bot-mcp-oauth.json 权限 0600）背书，输出见 `artifacts/b34-evidence/m206-l1-test.log`。
- 判据 3：用临时补丁（WMESSAGE_B34_FAIL_KEYRING 指向文件存在时 raw_delete 返回 Err）构造
  钥匙串不可用；点「OAuth 登出」→ 原生确认窗 → 报错框「出错了 内部错误：模拟系统凭据存储
  不可用（B34 夹具） 不可自动重试；请反馈日志（含复现步骤） 确定」，期间 bot.log 无新增
  字节且无 `mcp.oauth.logout`，`mcp_oauth_status` 仍返回 authorized:true、
  expiresAtMs:1798069385595；删除哨兵后再点登出 → bot.log 仅 1 条
  `mcp.oauth.logout | server=b34oauthsrv0001`（06:46:20.671），keyring 条目消失，
  `mcp_oauth_status` 返回 authorized:false、expiresAtMs:null，UI 行恢复「OAuth 登录」。
- 临时补丁 diff：`artifacts/b34-temp-keyring-patch.diff`、`artifacts/b34-temp-patches.diff`；
  测后已回退。

### M207 elicitation 应答回声面

- 服务器 B34Elicit（http://127.0.0.1:18951/mcp-elicit，allowElicitation=true）经设置页
  启用并发现 tools=3。
- 判据 1：ask_string 应答输入 `a"b-secret`，服务器收到 rawLen 10 且回显；bot.log 全文
  grep `b-secret` 命中 8 行，均为 2026-11-19 历史行（位于本轮 offset 之前，旧测试工具参数），
  本轮 offset 之后增量 0（基线 8 / 本轮 0）。
- 判据 2：webview 监听 `bot-ask` / `bot-ask-resolved`，ask_string 终态 payload
  `action:"answer", answer:"[MCP 应答，值不落日志]"`；ask_bool 同占位符；ask_number 非数字
  终态 `action:"dismiss", answer:null`。
- 判据 3：ask_number 输入非数字 `sk-m207-NUM-S3CRET` → 工具结果/模型/日志均仅
  `MCP error -32602: 输入不是数字，请重新输入`，全文 grep S3CRET 0、增量 0。
- 证据：`artifacts/b34-evidence/m207-evidence.txt`、`m207-events1.out`、`m207-events2.out`；
  截图 `b34-shots/m207-askcard.png`、`m207num-askcard.png`。

### M217 工具发现与槽位自愈

- 判据 1(a)：启用 B34Fast（stdio，fixtures/mcp217_fast.js），设置页点「工具」→
  `mcp.tools_discovered | id=b34fast21700001 | name=B34Fast | tools=2`；下一轮模型请求
  tools_count=73，tools_names 含 mcp_b34fast_fast_echo / mcp_b34fast_fast_hello。
- 判据 1(b)/2：启用 B34Slow（stdio，tools/list 延迟 6.5s，fixtures/mcp217_slow.js），点
  「工具」触发发现，在飞行窗口内（06:53:35.809）点开关禁用；发现 06:53:40.472 返回后
  写 `mcp.tools_discovered_but_disabled | id=b34slow21700001 | name=B34Slow | tools=1`。
  `mcp_status` 该行 enabled:false / state:absent / toolCount:0；`mcp_mounted_tool_names`
  不含 mcp_b34slow_slow_tool；下一轮模型请求 tools_count=73 同样不含该工具（无幽灵条目）。
- 判据 3（部分）：停滞 Connecting 40s 自愈需槽位停在 Connecting 且 in-flight future 被
  drop；本轮挂死握手构造在 10s 连接超时即落 Down（见 M219），未复现停滞 Connecting 态，
  按既有口径披露「部分」；L1 锚点
  `bot::mcp::manager::slot_tests::connecting_slot_is_stale_only_after_the_window` 实跑 ok
  （`artifacts/b34-evidence/m217-l1-test.log`）。
- 证据：`artifacts/b34-evidence/m217-evidence.txt`、`m217-status-after.out`。

### M218 超长响应行快速失败

- 判据 1/2：B34Huge（fixtures/mcp218_huge.js）返回 1,500,000 字节单行 JSON-RPC 响应。首调
  经确认窗批准；同会话已批准后重跑，tool.call 06:55:23.758 → tool.return 06:55:27.447，
  **ms=3688**（秒级，非 600s 超时），错误文案：
  「MCP 调用失败：MCP 调用失败：MCP 服务器响应超过单行上限已被截断——请让该工具返回更小的结果（已标记，下次调用自动重连）」，
  下一轮模型第二请求同会话自动重连（发现 tools=1 后继续）。
- 判据 3：B34Noise（fixtures/mcp218_noise.js）先写 1,200,000 字节 'N' 噪声行 + 换行再发正常
  响应。新会话首调（确认批准）返回 preview=`B34NOISE ok`；同会话续发第二次调用 tool.return
  ms=93、结果仍 `B34NOISE ok`，会话未断。
- 证据：`artifacts/b34-evidence/m218-evidence.txt`；截图 `b34-shots/m218-huge-confirm.png`、
  `m218-huge2-after.png`、`m218-noise1-after.png`、`m218-noise2-after.png`。

### M219 树杀兜底先拍树再收尸

- 对照：先起同前缀无关进程 mcp219_real_control.py（PID 81203）并确认存活。
- B34Tree（stdio → fixtures/mcp219_wrapper.py 以 start_new_session 拉起
  mcp219_real.py，后者 bind 127.0.0.1:18931 并挂死握手）启用后点「工具」：发现中采样
  wrapper PID 81264、real PID 81265、端口 127.0.0.1:18931 LISTEN、control 81203 存活。
- 10s 连接超时后 bot.log 写 `mcp.discover_failed | id=b34tree2190001 | name=B34Tree |
  err=连接超时（10s）：python3`；随后 `pgrep -f 'mcp219_real.py'` 空、
  `pgrep -f 'mcp219_wrapper.py'` 空、`lsof -nP -iTCP:18931 -sTCP:LISTEN` 空；对照组
  PID 81203 仍存活（不误杀）；记录证据后已 kill 对照进程。
- 证据：`artifacts/b34-evidence/m219-evidence.txt`；截图 `b34-shots/m219-after-timeout.png`。

### M228 elicitation 能力声明

- 判据 1（开关开）：B34Elicit allowElicitation=true；桩日志 initialize 行 capabilities
  `{"elicitation":{"form":{}}}`、clientInfo wmessage 0.6.5；模型触发 ask_bool 后聊天区
  弹出「MCP 输入请求」卡（字段：同意；类型：boolean；选项 允许 / 不允许），点「允许」后桩
  记录 `elicit_result tool=ask_bool action=accept agree=true`，模型收到
  `elicit action=accept json={"agree":true}`（模型可见面保留原值）。
- 判据 2（开关关）：经 webview 调用 `mcp_server_save` 把同一配置改为 allowElicitation:false
  （保存后 mcp.server_saved，配置落盘 allowElicitation:false）；下一轮发现 initialize 行
  capabilities 为空 `{}`、clientInfo rmcp 3.5.0；同消息触发 ask_bool → `tool.return`
  ERROR ms=5（秒失败）文案「MCP 工具报告错误：\nClient does not support form elicitation.」，
  期间无新 `bot-ask` 事件。
- 判据 3：bot.log 全文 grep `"agree":true` 命中 4 行（2026-11-16 历史 tool.return/tool 行，
  位于 offset 之前），M228 本轮增量 0；m228 阶段 bot.log 该工具结果为
  `elicit action=accept json=[MCP 应答，值不落日志]`，`bot-ask-resolved.answer` 为占位符。
- 证据：`artifacts/b34-evidence/m228-evidence.txt`；截图 `b34-shots/m228on-askcard.png`、
  `m228on-after-answer.png`、`m228off-after-send.png`。

## 三、缺陷与口径注记

- **B-26（已修）**：M204 首跑暴露——OAuth 登录后立即工具发现请求不带 Bearer（401），因
  `elicit::set_app` 只在首次 `execute_mcp_tool` 调用过晚登记。修法：`startup/background.rs`
  启动早期在 `manager::shared()` 前登记 app；`startup/mod.rs` 回归测试锚定顺序。修复后
  干净重跑 M204 全链通过。修复提交 cb4a9531。
- **B-27（未修，登记台账）**：`McpPanel.tsx:240-246 oauthExpiryText` 用整天向下取整，令牌
  剩余有效期不足 24 小时（含常见 1 小时令牌）时 days=0 被判定为「授权已过期」，与后端
  `mcp_oauth_status` 的 authorized:true / expiresAtMs 未来矛盾（M204 登录后实时观察到）。
- **隔离与临时补丁披露**：本批构建带 4 个临时补丁文件（隔离 keyring 服务
  wmessage.bot.v1.b34；127.0.0.1 回环放行 WMESSAGE_B34_ALLOW_LOOPBACK；密钥删除故障注入
  WMESSAGE_B34_FAIL_KEYRING），diff 已存档 `artifacts/b34-temp-patches.diff` /
  `artifacts/b34-temp-keyring-patch.diff`，测后仅对这 4 个文件 `git checkout --` 回退；
  真实修复文件（startup/background.rs、startup/mod.rs）保留。回退后重新编译干净二进制，
  strings 复核 wmessage.bot.v1 3 处、.b34 0 处、两个 B34 env 名 0 处。
- **历史基线命中披露**：M204 的内网地址 grep（28 处 127.0.0.1，2026-11-16）、M207 的
  `b-secret` grep（8 处，2026-11-19）、M228 的 `"agree":true` grep（4 处，2026-11-16）均
  来自备份基线 bot.log 的历史实机记录，本轮新增段落命中 0；数据备份按约定保持原样未改。
- **口径**：M206 判据 2 为 Linux 降级档不可在本机执行，用 L1 0600 断言背书并披露；
  M217 判据 3 外部构造不可达，用 L1 槽位 40s 判陈旧锚点背书并披露；M218 首调 ms 包含用户
  确认窗等待，故以同会话已批准重跑的 3688ms 作为快速失败度量；M219 对照组在记录证据后
  停止；M228 关开关通过 `mcp_server_save`（完整 McpServerConfig 含 allowElicitation:false）
  完成（设置页编辑表单不含该字段，避免整份覆盖丢失字段）。

## 四、S0 环境与还原记录

- **备份与还原**：测前备份 `backup-b34/com.renshi.wmessage`（2783 文件）与
  `backup-b34-webkit`（6 文件，LocalStorage sqlite 三套含 wal/shm），sha 清单
  `artifacts/b34-backup-data-sha.txt` / `b34-backup-webkit-sha.txt`；测后停 app、mockgw、
  stub、恶意服务器，清隔离 keyring（无残留条目，未读写既有 wmessage.bot.v1 条目），live
  污染态移至 `batch34/data-dirty-after-tests`，备份原样复制回 live 并 `shasum -a 256 -c`
  2783/2783 OK（`artifacts/b34-restore-check.txt`）；WebKit 6 件按清单回填 6/6 OK
  （`artifacts/b34-webkit-restore-check.txt`）；基线指纹复核 wmessage.db sha=b2988f1c…、
  bot-config.json sha=0cdea512…、bot.log sha=daf287a1…。
- **门禁后复核**：复跑全量门禁在 live 数据目录留下 `wmessage.db-shm`（32768B）与
  `wmessage.db-wal`（0B），已移出至 `batch34/data-after-test/wal-shm-sideeffect/`；原因是
  `scripts/tool-hotspots.py` 以 `?mode=ro` 打开 live 的 `wmessage.db` 时 SQLite 会为 WAL
  库生成 `-shm`/`-wal` 旁路文件。提交后在最终树重跑 tests-audit（12 文件 70 passed + 4 个
  独立守卫通过）再次产生同样旁路，已移出至
  `batch34/data-after-test/wal-shm-sideeffect-audit/`；两次移出后复核 live 文件清单与备份
  逐项一致、`shasum -a 256 -c` 2783/2783 OK、WebKit 6/6 OK、三份基线指纹不变
  （wmessage.db `b2988f1c…`、bot-config.json `0cdea512…`、bot.log `daf287a1…`）、隔离
  keyring 仍无残留（`artifacts/b34-post-gate-verify.txt`、`b34-post-gate-webkit-verify.txt`）。
- **临时夹具与清理**：`batch34/` 保留脚本、fixtures、stub、mockgw、js、tmp、shots、
  data-firstrun、data-dirty-after-tests、data-after-test、logs；`artifacts/b34-evidence/`
  存逐卡证据与原始采样，`artifacts/b34-shots/` 存截图，索引
  `artifacts/b34-evidence-index.txt`；隔离 keyring 已核无条目、fail-keyring.flag 已删、
  对照进程与守卫已停、门禁产生的 wal/shm 副作用已移出。

## 五、门禁记录

- 首次全量门禁 `bash scripts/test-all.sh`（`artifacts/b34-gate-all-first-fail.log`）仅
  tests-audit 的 `test_annotated_line_counts_match_files` 失败（1 failed, 69 passed）：
  `docs/rust-bot-architecture.md` 中 startup/mod.rs 19→实际 46、startup/background.rs
  263→实际 266，因 B-26 修复增行未同步；nextest 2950 passed / 12 skipped、vitest 145 文件
  1484 passed。已把模块树行数标注更新为 46 / 266。
- 复跑全量门禁 `bash scripts/test-all.sh` 全部通过（退出码 0，`artifacts/b34-gate-all.log`）：
  cargo nextest 2950 tests run: 2950 passed, 12 skipped（37.130s）；vitest 145 文件 /
  1484 tests passed（18.61s）；tests-audit 70 passed（5.31s）；总耗时 64s，
  `✓ 全量测试通过`。门禁后 live 数据与 WebKit 复核见 §四（2783/2783 + 6/6 OK）。
- 提交后在最终树重跑 tests-audit 段（12 个 pytest 文件 70 passed in 5.08s；独立守卫
  `audit_no_eval` 240 文件零命中、`audit-card-greps` 待查 0、`gen-acceptance-queue --check`
  一致、`tool-hotspots` 不同工具 57/调用 318）全部通过；`tool-hotspots.py` 以 `?mode=ro`
  打开 live 库产生的 wal/shm 旁路文件再次移出并复核（见 §四）。
