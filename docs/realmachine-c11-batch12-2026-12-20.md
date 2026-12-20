# C-11 实机验收记录 · 第十二批（2026-12-20，macOS arm64，ACC-I-15 / B-19 修复复验）

> **对应台账**：`docs/OUTSTANDING-LEDGER-2026-11-21.md` B-19（C-11 第十一批 ACC-I-15 实机失败新开的 P1）与 C-11。
> **执行状态**：✅ 2026-12-20 复验 ACC-I-15（3-47 会话活跃时间随清空推进）**判据 1-5 全过**：修复前失败点（发送与 `/clean` 后会话栏不即时刷新排序与相对时间）已由提交 `de17c17e` 修复，本次实机发送与 `/clean` 均在**不重载页面**的情况下即时看到目标会话置顶并显示「刚刚」；I-15 状态由「失败」转「通过」，B-19 闭环。
> **基线**：`de17c17e`（B-19 修复提交），工作区仅 3 份 D-15 未跟踪文档。因本批复验控制发送，沿用先例对 `src-tauri/src/bot/config/keyring.rs` 做临时补丁（非 Linux 的 secret_service_available() 返回 false，避免钥匙串授权弹窗）后构建运行，测后已 `git checkout --` 回退并干净重编（EXIT=0，6.77s）。
> **证据目录**：`~/smokedata-c11-1219/artifacts/`（`b12-shots/i15-01…06` 共 6 张、`batch12-fixtures.txt`、`b12-restore-verify.txt`、`b12-db-before.txt`、`i15-db-before.txt`、`i15-db-after-send.txt`、`i15-db-after.txt`、`b12-restore-sha.log`、`backup-b12.sha256`、`backup-b12-webkit.sha256`）。

## 一、环境与夹具

| 项 | 口径 |
|---|---|
| 数据目录 | `/Users/renshi/Library/Application Support/com.renshi.wmessage` |
| 备份目录 | `~/smokedata-c11-1219/backup-b12/`（完整副本，哈希清单 2785 行）；基线 DB sha256=`b2988f1c507e3eb8cc3f1f3c43db14ecd564a3d14a8e48351ffa65693046700a`、size 14209024、九项计数 sessions 238 / messages 803 / exec_traces 179 / exec_spans 318 / tasks 35 / subagents 50 / notifications 36 / mem_items 10 / mem_pending 2、updated_at 空值 0/238、tasks_archived=14、`archiveAfterDays=1`、`memoryConsolidation.enabled=true`（`b12-db-before.txt`）；WebKit localStorage 三件备份 `~/smokedata-c11-1219/backup-b12-webkit/`（3 条哈希） |
| 夹具声明 | 详见 `batch12-fixtures.txt`：① 新建 `flags/bot-enabled.flag`（内容 "1"，测后移走）；② `bot-config.json` 指向本地 MockGW（apiProvider=openai、baseUrl=`http://127.0.0.1:18998/v1`、model=mock-gpt、新增模型条目 b12-mockgw-model-0001 label MockGW 12、activeModelId.openai 指向它、verifiedVendors 追加 MockGW、noAuthVendors=["MockGW"]、memoryConsolidation.enabled=false；夹具态 sha `2593774e…` size 7377，测后覆盖回基线 `0cdea512…` size 7087）；③ 本地 MockGW（`batch12/mockgw/mockgw.py`，PID 46246，监听 127.0.0.1:18998，场景 b12_send：default_text=「B12 I-15 复验：发送成功，会话栏应即时前移并显示刚刚。」）；④ `keyring.rs` 临时补丁（测后回退重编）；⑤ UI 操作：会话 A 166056740eab4d53850375ea7155d8b0 发送一句、会话 B 5731840625924be49399ad1570450ca1 执行 `/clean`；localStorage 被写入后整套还原；运行期写入 `bot.log`、生成 `runtime/bing/2026-12-20.jpg` 与 `.json` 及 `flags/`（随还原/extras 移走）。无真实 API key、不触发钥匙串弹窗 |
| 构建与进程 | `npm run build` EXIT=0（3.00s，dist/index.html 更新）；临时补丁 `cargo build --manifest-path src-tauri/Cargo.toml --features tauri/custom-protocol` EXIT=0（12.05s）；应用 PID 46539、主窗口 w13（window_id 6688，初始 1200x800 @ (360,72)，宿主截图 1366x911）；日志 `batch12/build-frontend.log`、`batch12/build-keyring-patch.log`、`batch12/app-launch.log` |
| UI 操作与留证 | 仅宿主 `computer_*` 工具操作原生窗口：左导航点「聊天」进入聊天页；会话栏滚动到底部旧会话区（共 124 条非子 agent 会话）；截图由宿主内联返回，从会话 messages.jsonl 的 toolResult image 提取保存到 `artifacts/b12-shots/`（原始 JPEG，不后期标注）；DB 用 `sqlite3 -readonly` 查询。本次不需要 WebKit Inspector |
| 判定纪律 | 同时看 UI/AX、`wmessage.db` 与截图；夹具明示；测后还原并校验（双备份 + sha256 全量 + 关键指纹） |

## 二、执行结果回填

| 卡 | 功能 ID | 结果 | 证据与备注 |
|---|---|---|---|
| ACC-I-15 会话活跃时间随清空推进 | 3-47 | **PASS（判据 1-5 全过；B-19 修复复验）** | **发送场景（判据 1 前半/判据 3 对照）**：会话 A 166056740eab4d53850375ea7155d8b0 原停旧位（`i15-01-before-rail.jpg`：2026-11-09 旧时间，在列表底部旧会话区）；打开 A 发「B12 控制发送：核对会话栏即时前移」，MockGW 回复「B12 I-15 复验：发送成功，会话栏应即时前移并显示刚刚。」（`i15-02-send-reply.jpg`）；会话栏向上滚到顶部（**未重载页面**）可见 A 已排首位并显示「刚刚」（`i15-03-after-send-top.jpg`）。DB 同刻：A updated_at 1794157332042→1797734828420、bot_messages 2→4、按 updated_at 倒序排第 1（`i15-db-after-send.txt`）。<br>**`/clean` 场景（判据 1/2）**：会话 B 5731840625924be49399ad1570450ca1 原在 2026-11-15 旧位、10 条消息（`i15-04-before-clean.jpg`）；输入 `/clean ` 执行后消息视图立即清为欢迎页、B 从旧位移走（`i15-05-after-clean-immediate.jpg`）；会话栏滚到顶部（**未重载页面**）可见 B 排首位显示「刚刚」、A 排第二显示「刚刚」（`i15-06-after-clean-top.jpg`）。DB 同刻：B updated_at 1794724167403→1797734881704、bot_messages 10→0（显式 `messages(B)=0`）、按 updated_at 倒序为 B → A → 15a1373c…（`i15-db-after.txt`）。<br>**判据 3/4/5**：DB 排序与 updated_at 推进满足（判据 3）；B 消息清零、A 保留 4 条（判据 4）；清空删消息与推 `updated_at` 同一事务见 `src-tauri/src/db/bot_history.rs:702-733`（判据 5）。证据：`b12-shots/i15-01…06`、`i15-db-before.txt`、`i15-db-after-send.txt`、`i15-db-after.txt`。 |

## 三、修复与口径注记（同批回写）

- **B-19 修复（提交 `de17c17e`）**：`src/components/ChatPanel/useChatSessions.ts` 新增 `touchSession`（把目标会话 updatedAt 置为当前时刻并置顶，其余条目相对次序不变，对齐后端 `bot_sessions_load` 的 updated_at 倒序）；`src/components/ChatPanel/useChatSessionActions.ts` 的 `runChat` 成功分支（非 busy）调用它（覆盖普通发送与 `/retry`）；`src/components/ChatPanel/useChatSend.ts` 的 `/clean` 成功分支调用它（按发起会话 sid 记账，等待期切走也照常反映库里事实）；`ChatPanel.tsx` 向 `useChatSend` 传入 `setSessions`。
- **先红后绿组件用例**（`src/components/ChatPanel.session.test.tsx` 三条）：发送成功后会话栏即时前移并刷新相对时间；`/clean` 成功后会话栏即时前移并刷新相对时间；发送回包前切走会话时迟到的回复只推进发起会话的活跃时间（不抢走当前视图排序）。修复前三条全红，修复后全绿；ChatPanel 定向 31 文件 299 用例通过、`npx tsc --noEmit` EXIT=0、oxlint 25 条既有 warning 不变。同批全量门禁 `bash scripts/test-all.sh` 通过（nextest 2872 passed / 12 skipped、vitest 136 文件 / 1380 tests、tests-audit 70 passed、4 个独立守卫通过，总耗时 85s）。
- **口径注记**：本次只覆盖 ACC-I-15 判据要求的发送成功与 `/clean` 成功两条路径；后端 `bot_history_drop` / `bot_history_drop_after` / `bot_history_replace_summary` 等其它也会推进 `updated_at` 的写路径未在本次界面刷新范围内（不宣称「会话栏与库全写路径同步」）。
- **ACC-I-15 缺口补验**同批回写本批复验结果与证据路径；矩阵 3-47 状态由「失败」转「通过」；I-15 失败记录与 B-19 根因保留在第十一批记录与本记录供追溯。

## 四、S0 环境与还原记录

- 备份与恢复：数据目录由 `backup-b12` 全量备份（2785 条哈希）、WebKit localStorage 三件由 `backup-b12-webkit` 备份（3 条哈希）。测后 `pkill -x wmessage` 确认无进程、kill MockGW（PID 46246，端口 18998 无监听）；WebKit 三件 `cp -p` 还原后 3/3 OK；数据目录 `rsync -a` 覆盖还原（无 `--delete`），首次 `diff -rq` 仅 3 项 extras（`flags/`、`runtime/bing/2026-12-20.jpg`、`runtime/bing/2026-12-20.json`），均经 `/Users/renshi/.minimax/bin/mavis-trash` 移入回收站后 `diff -rq` 无输出（DATA_DIR_IDENTICAL）；`backup-b12.sha256` 2785/2785 OK（`b12-restore-sha.log`）；还原后 `wmessage.db` sha=`b2988f1c…`、size 14209024、九项计数回 238/803/179/318/35/50/36/10/2、updated_at 空值 0/238、tasks_archived=14；`bot-config.json` sha=`0cdea512…`、size 7087；`bot.log` sha=`daf287a1…`、5179053 字节；`archiveAfterDays=1`、`memoryConsolidation.enabled=true`；`flags` 不存在（`b12-restore-verify.txt`）。
- 进程与临时文件：`pgrep -x wmessage` 为空；MockGW 端口 18998 lsof 为空；`/tmp/wm-ls.*` 残留数 0；`batch12/`、`artifacts/` 留档。
- 构建与仓库：`git checkout -- src-tauri/src/bot/config/keyring.rs` 回退临时补丁，干净 `cargo build --manifest-path src-tauri/Cargo.toml --features tauri/custom-protocol` 成功（EXIT=0，6.77s）；`git status --porcelain` 仅 3 份 D-15 未跟踪文档。
- 仓库变更范围：同批提交本记录、`docs/acceptance/matrix.csv`、`docs/acceptance/cards-03-chat-ui.md`、`docs/OUTSTANDING-LEDGER-2026-11-21.md`、`tests-audit/audit_doc_claims.py`；队列 `docs/acceptance/realmachine-queue.md` 为未验行投影（I-15 已不在未验池），`gen-acceptance-queue.py --check` 保持一致；D-15 三份未跟踪文档保持未跟踪、未入库。
