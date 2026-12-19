# C-13 实机复验可执行清单（2026-12-19，macOS arm64）

> **对应台账**：`docs/OUTSTANDING-LEDGER-2026-11-21.md` C-13——2026-12-18
> 两轮审计修复的实机复验。
> **执行状态**：✅ 2026-12-19 实机执行完成：7 项 PASS（C13-02 中断窗口未实机构造，见 §四）、C13-07 部分通过（P3-3 文案通过；失败后弹层未自动关闭，观察项转台账 B-18）、C13-04 真实 DST 切换待时区观察（单测背书，不写 PASS）。结论见 §四、§五。
> **基线**：`2435796c` + 临时 env 回退补丁（仅测试期使用，跑完 `git checkout --`
> 还原；不随代码入库）。
> **范围**：只覆盖 C-13 列出的两轮修复项，不替代完整 21 卡冒烟或 C-11 的 86 行实机欠账。

## 一、环境与安全前置

| 项 | 口径 |
|---|---|
| 数据目录 | `/Users/renshi/Library/Application Support/com.renshi.wmessage`（`app_data_dir()`） |
| 备份目录 | `~/smokedata-1219/backup/`：开始前备份 `wmessage.db`、`wmessage.db-wal`、`wmessage.db-shm`、`bot-config.json`、`runtime/flags/`；测完还原 |
| 启动文件 | 仓库外 `~/smokedata-1219/env.sh`（0600，含 `WM_SMOKE_LLM_KEY` / `WM_SMOKE_VENDOR`；key 不在日志或提交中打印） |
| 临时补丁 | `src-tauri/src/bot/config/keyring.rs` 读点回退到 `WM_SMOKE_LLM_KEY` / `WM_SMOKE_VENDOR`；`src-tauri/src/bot/mcp/secrets.rs` System 分支跳过钥匙串（避免重建 debug 二进制触发钥匙串 ACL 弹窗）；跑完还原 |
| 构建形态 | `npm run build` → `cd src-tauri && cargo build --features tauri/custom-protocol`；禁止裸 `cargo build`（devUrl 落空白屏） |
| 启动核对 | 启动后以 `bot.log` 首部 `app_data_dir` 字段（`path=...`）核对数据目录 |
| 日志水位线 | 每个场景前 `bash scripts/regression-probe.sh mark`，场景后 `report` |
| 判定纪律 | 应用自报不算数：同时看 UI 现象、`bot.log`、`wmessage.db` / 文件系统地面真相 |
| 杀进程 | macOS `pkill -x wmessage`（禁 `pkill -f`）；结束前确认无残留进程 |

## 二、可执行清单

### C13-01 `/compact` 失败保留原消息且清除流式占位

- **来源**：首轮 P1-1（失败保留原消息）+ 第二轮 P1-1（失败后占位气泡）
- **前置**：应用已启动；当前会话有至少 2 条已落库的非 hint/非流式消息（用户 + 助手）；无在途回合。
- **操作步骤**：
  1. `bash scripts/regression-probe.sh mark`，记录当前会话消息数/首条内容。
  2. 临时将当前模型 baseUrl 指向本地延时 1s 后返回 500 的桩（或不可达端点），使
     `bot_compact` 的摘要请求失败；保持原模型配置备份。
  3. 在聊天输入框发送 `/compact`。
  4. 请求期间观察输入区上方是否短暂出现「📦 压缩上下文中…」占位。
  5. 请求失败后观察占位是否消失、原消息是否仍在、是否出现
     「⚠️ 压缩失败：…」本地提示；确认无额外错误弹窗。
  6. 核对库内消息未被摘要行替换（`bot_history_replace_summary` 未被调用/消息数未变）。
- **通过判据**：
  1. 请求中可见「📦 压缩上下文中…」占位（截图）。
  2. 失败后该占位即时消失，消息列表中无永久「压缩上下文中」气泡。
  3. 原消息列表的数量、正文、身份与操作前一致，未被清屏或替换。
  4. 出现「⚠️ 压缩失败：<真实错误>」提示，不出现 `undefined`；仅内联提示、无二次弹窗。
- **证据**：请求中截图 + 失败后截图 + `bot.log` 水位线后片段 + 消息库计数；结果回填 §四。

### C13-02 整库备份覆盖已有目标成功，失败/中断不毁旧文件

- **来源**：首轮 P2-3（整库备份原子写 + 路径闸）
- **前置**：设置 →「数据管理」可见「导出整库备份」区域；`~/smokedata-1219/targets/` 下有一个已存在的旧备份 `existing.zip`（独立目录，避免与原始数据备份混放）。
- **操作步骤**：
  1. 记录 `targets/existing.zip` 原始大小与 sha256。
  2. 设置 → 数据管理 → 点「备份」，原生保存框选择 `targets/existing.zip` 并确认覆盖。
  3. 观察结果行是否显示「备份完成：…」；用 `unzip -t` 核对新包完整。
  4. **失败保旧**：将目标父目录临时设为不可写（`chmod 555`），再点「备份」选择同一路径；观察错误提示后恢复目录权限。
  5. 核对旧目标文件 sha256/大小是否与失败前一致，目录内是否残留 `.*.tmp`。
  6. 如可行，记录中断窗口的验证方式；不可稳定构造时以失败路径 + 现有单测说明，不冒充已做中断。
- **通过判据**：
  1. 覆盖已有目标成功，界面提示含表数与行数，新 zip 可读且 manifest/db 完整。
  2. 写入失败时显示错误，不崩溃；旧目标文件内容未被截断/清空（sha256 不变）。
  3. 数据目录与目标目录无临时文件残留。
- **证据**：覆盖前后 `ls -l`/`sha256sum`、`unzip -t` 输出、界面截图、`db.backup` 审计行；结果回填 §四。

### C13-03 CSP 收紧后应用启动与字体/内嵌资源正常

- **来源**：首轮 P2-4（CSP 分号粘连 + 收紧项）
- **前置**：`src-tauri/tauri.conf.json` 生产 CSP 含 `object-src 'none';`；`npm run build` 完成。
- **操作步骤**：
  1. 以 `cargo build --features tauri/custom-protocol` 产物启动应用。
  2. 观察首屏是否完整渲染（聊天页/侧栏/图标/字体），切换设置页、数据管理页是否正常。
  3. 查看 `app-launch.log` / `bot.log` 是否出现 CSP violation/空白屏相关错误。
  4. 运行 `python3 -m pytest tests-audit/audit_csp_config.py -q` 复核配置守卫。
- **通过判据**：
  1. 应用窗口正常显示，无白屏、无缺字/缺图标、页面切换可用。
  2. 无致命 CSP 报错；页面交互正常。
  3. `audit_csp_config.py` 全绿，生产 CSP 分号与 `object-src 'none'` 在位。
- **证据**：首屏/设置页截图 + `app-launch.log` + CSP 守卫输出；结果回填 §四。

### C13-04 定时 daily/weekly 跨 DST 行为

- **来源**：首轮 P2-5（跨 DST 偏移）
- **前置**：定时页可创建/查看 daily 与 weekly 作业；真实时区切换窗口不可人工加速。
- **操作步骤**：
  1. 在定时页查看/创建 daily 与 weekly 规则，核对预览的下一次触发时间显示正常。
  2. 记录本轮系统时区（CST/无 DST）与日期；说明跨 DST 的真实切换需等到时区切换日观察。
  3. 以 `cargo nextest run --manifest-path src-tauri/Cargo.toml sched_tests`（或等价过滤）复核模拟时区单测。
- **通过判据**：
  1. UI 预览与规则保存正常（实机可构造部分）。
  2. DST 春拨/秋拨/weekly 模拟单测通过；**真实 DST 切换实机观察未发生，状态不得写成 PASS**，记「单测背书 + 实机观察待时区切换」。
- **证据**：定时页截图 + 单测输出 + 时区/日期记录；结果回填 §四。

### C13-05 二次恢复失败保留此前已成功暂存的恢复

- **来源**：第二轮 P2-1（二次恢复失败清掉旧暂存）
- **前置**：已有一个有效整库备份 `A.zip`；另造一个「预览可通过、但暂存校验失败」的 `B-bad-sha.zip`（有效 manifest，库条目字节被改动）；应用未重启。
- **操作步骤**：
  1. 设置 → 数据管理 → 恢复 → 选 `A.zip` → 预览正常 → 点「确认恢复（重启生效）」；记录成功提示「恢复已暂存：重启应用后生效」。
  2. 记录 `wmessage.db.pending-restore` 的 sha256 与 `runtime/flags/db-restore-pending.flag` 内容哈希。
  3. 再次恢复：选 `A.zip` 打开预览；在弹窗未确认前把磁盘上的同一路径文件替换为 `B-bad-sha.zip`，再点确认。
  4. 观察错误提示；立即检查 pending 与 flag 哈希是否与第 2 步完全一致，目录无 `wmessage.db.pending-restore.*.tmp` 残留。
  5. 重启应用；查 `bot.log` 是否有 `db.restore_applied`，核对库内容来自 `A.zip`（备份后追加的测试标记行应消失），并确认 `wmessage.db.pre-restore` 存在。
- **通过判据**：
  1. 二次失败显示明确错误，不崩溃、不覆盖旧 pending/flag。
  2. 重启前 pending/flag 哈希与第一次成功后一致，无 `.tmp` 残留。
  3. 重启后旧暂存成功生效（`db.restore_applied`），库内容对应 `A.zip`，旧库保底 `wmessage.db.pre-restore` 在位。
- **证据**：两次界面截图、pending/flag `shasum` 前后对照、`bot.log` 审计行、重启后库查询；结果回填 §四。

### C13-06 超大/损坏备份包被拒收且无 `.tmp` 残留

- **来源**：第二轮 P3-1（清单/库条目体积上界、有界读）
- **前置**：准备 3 个坏包：`corrupt-truncated.zip`（截断/非 zip）、`manifest-oversized.zip`（manifest 条目 >4 MiB）、`db-declared-oversized.zip`（manifest 声明库 >1 GiB）；可从有效包改造。
- **操作步骤**：
  1. 设置 → 数据管理 → 恢复，逐个选择坏包。
  2. 记录界面错误文案（应分别体现打开/清单超限/库超限或校验不符），确认不进入预览。
  3. 检查数据目录无新增 `wmessage.db.pending-restore.*.tmp`，也不覆盖既有 pending/flag（如 C13-05 已暂存）。
  4. 查 `bot.log` 是否有对应失败审计/错误行。
- **通过判据**：
  1. 三类坏包均被拒收并给出可读错误，不崩溃。
  2. 解压/校验失败后无临时残件，数据目录与原 pending/flag 未被改动。
- **证据**：坏包构造尺寸、界面错误截图、`find` 残留检查、`bot.log` 片段；结果回填 §四。

### C13-07 撤回失败显示真实错误文本且不出现 `undefined`

- **来源**：第二轮 P3-3（`撤回失败：undefined`）
- **前置**：会话中有用户消息 + 助手回复，助手消息可触发「撤回到此」；能够构造锚消息不存在的失败条件（例如在界面仍保留消息时从库中删除对应 `bot_messages` 表的 `msg_id` 行）。
- **操作步骤**：
  1. 打开含完整回合的会话，确认助手消息悬停/操作区有「撤回到此」。
  2. 记录界面中用户锚消息的 `msg_id`；用 sqlite 删除该锚行（或使用等价的锚不存在构造），保持界面消息不变。
  3. 点「撤回到此」→ 弹层选「撤回复 + 撤文件改动（保留我的消息，可重新生成）」。
  4. 观察内联提示文本与是否弹出额外错误对话框；确认按钮恢复可点。
  5. 核对没有 `undefined`/`[object Object]`，提示含真实「锚消息不存在…」原因。
- **通过判据**：
  1. 出现「撤回失败：<真实原因>」内联提示（截图为证）。
  2. 不出现 `撤回失败：undefined`，无二次错误弹窗。
  3. 弹层关闭、撤回按钮恢复、不残留 loading；库/文件未发生意外回滚。
- **证据**：失败提示截图 + 删除 anchor 的 sqlite 记录 + `bot.log`/DB 状态；结果回填 §四。

### C13-08 dev 工具链升级后开发运行与构建正常

- **来源**：第二轮 P3-5（vite/vitest/jsdom/knip 升级）
- **前置**：工作区依赖已安装；Node 版本满足新 vite/vitest。
- **操作步骤**：
  1. 运行 `npm run build`，确认 tsc + vite build 通过。
  2. 运行 `npm run tauri dev`（或等价 dev 启动），确认 Vite dev server 启动且应用窗口正常显示、可交互；测试后结束 dev 进程。
  3. 记录实际版本（`node -v`、`npm ls vite vitest jsdom knip --depth=0`）与 `npm audit` 结果。
- **通过判据**：
  1. 构建通过；dev 模式应用可启动、页面可渲染，无模块解析/依赖缺失错误。
  2. `npm audit` 与 `--omit=dev` 0 漏洞（修复轮已测，可复核）。
- **证据**：构建输出、dev 窗口截图、版本输出、audit 输出；结果回填 §四。

## 三、执行顺序与隔离约束

1. 先备份原数据目录，再创建 `env.sh`（0600）与临时补丁，构建 debug 二进制。
2. 场景顺序：C13-03（启动/CSP）→ C13-08（dev 工具链）→ 正常聊天准备会话 →
   C13-01（/compact 失败）→ C13-07（撤回失败）→ C13-02（备份覆盖/失败保旧）→
   C13-06（坏包拒收）→ C13-05（二次恢复失败保旧 + 重启生效）→ C13-04（DST 观察记录）。
3. 每步结束记录截图/日志；任何 FAIL 保留现场并记录，不把失败改写成通过。
4. 收尾：还原临时补丁（`git checkout -- src-tauri/src/bot/config/keyring.rs src-tauri/src/bot/mcp/secrets.rs`）、删除 `env.sh`、还原原始数据库/config/flags、重编干净二进制并跑全量门禁。

## 四、执行结果回填（2026-12-19 实机）

| 项 | 结果 | 证据与备注 |
|---|---|---|
| C13-01 `/compact` 失败 | **PASS** | 本地桩 `127.0.0.1:18999` 延时 3s 后返回 500（清单写 1s，实跑用 3s 留截图窗口；配置临时改当前模型 `baseUrl` 指向桩并保持 vendor 不变，测后已恢复原配置并停桩）。请求期间截图可见原消息上方出现「正在思考 / 📦 压缩上下文中…」占位；失败后占位消失，原 2 条消息（`b858a951-…`、`112f9876-…`）正文与数量不变，出现内联提示「⚠️ 压缩失败：大模型 API 错误 500: 上游服务异常：请稍后重试（上游：simulated upstream failure C13-STUB）」，无 `undefined`、无二次弹窗；库内仍 2 行、未调用摘要替换（无摘要行新增）。桩请求 1 次，`bot.log` 水位线后无其他异常事件。证据：`~/smokedata-1219/artifacts/c13-01-*.txt`、`stub/requests.log`。 |
| C13-02 备份覆盖/失败保旧 | **PASS（中断窗口未实机构造）** | 覆盖：`targets/existing.zip` 由旧 149B 哨兵包（sha256 `e55c1006…`）覆盖为新包 4,311,044B（sha256 `266e6a7a…`），`unzip -t` 两项 OK；UI 显示「备份完成：27 张表共 14438 行、4.1 MB。密钥不在包内（2/7 项在场）…」；`bot.log` 记 `db.backup bytes=4311044 tables=27`；目录无 `.*.tmp`。写失败：`chmod 555 targets` 后再备份同一路径，UI 红字「文件 IO 错误：创建备份临时文件失败：Permission denied (os error 13)」，目标 sha256 保持 `266e6a7a…`、大小不变、无 `.tmp` 残留，`bot.log` 记 `db.backup_failed`。中断窗口：未稳定构造杀进程中断，由原子写（同目录 tmp + fsync + rename，失败清 tmp）实现与现有单测背书，不冒充已做。证据：`artifacts/c13-02-*.txt`。 |
| C13-03 CSP 启动/资源 | **PASS** | `npm run build` → `cargo build --features tauri/custom-protocol` 产物启动；首屏（首页/聊天/定时/设置/数据管理）渲染与切换正常，无白屏、无缺字/缺图标；`app-launch.log` 仅 `[memory] 嵌入引擎加载成功`，未见 CSP violation/加载失败；`python3 -m pytest tests-audit/audit_csp_config.py -q` 4 passed。 |
| C13-04 DST 定时 | **部分（单测背书 + 实机待时区切换，不写 PASS）** | 本机时区 China Standard Time（UTC+8，无 DST），日期 2026-12-19（周六）。定时页已有 daily 作业显示「每天 23:53 下次 15 小时后」「每天 23:54 下次 15 小时后」；新建 weekly 规则「每周六 09:00」时预览显示「每周六 09:00，到点自动新建任务卡并交给机器人执行」，确认保存后按既有「首跑立即生效」规则执行一次成功，随后列表显示「每周六 09:00 下次 34 分钟后 上次 刚刚 成功」，顶部摘要「最近将执行：C13 weekly 冒烟（不执行操作），34 分钟后」。DST 春拨/秋拨与 weekly 跨 DST 无法在无 DST 时区实机构造，仅由 `cargo test --lib sched_tests` 31 passed（FixedOffset 模拟）背书；真实切换待观察。新建的测试规则与任务卡已随 C13-05 恢复 A.zip 消失（核实计数 0）。 |
| C13-05 二次恢复失败保旧 | **PASS** | `A.zip`（C13-02 新备份，sha256 `266e6a7a…`，manifest 声明库 sha256 `cbf86935…`）经 UI「恢复」预览正常，点「确认恢复（重启生效）」后显示「恢复已暂存：重启应用后生效（旧库保底在数据目录 wmessage.db.pre-restore）…」；`wmessage.db.pending-restore` sha256 `cbf86935…`，`runtime/flags/db-restore-pending.flag` sha256 `90435233…`，无 `.tmp`。二次恢复：先对 `restore-swap.zip`（A 副本）完成预览，确认前把磁盘文件换成 `B-bad-sha.zip`（manifest 相同、库字节改动，sha256 `845e4253…`），确认后 UI 红字「[db-backup] 库文件校验不符（包内声明 cbf86935…，实际 b0248e29…），备份包已损坏，拒收」；`pending`/`flag` sha256 与首次完全一致（`diff` 无输出），无 `wmessage.db.pending-restore.*.tmp`，`bot.log` 记 `db.restore_staged_failed`。重启后 `bot.log` 记 `db.restore_applied prerestore=wmessage.db.pre-restore`，`pending`/`flag` 已清，`wmessage.db.pre-restore` 更新为本次旧库；恢复后库中 `c13-restore-marker` 行=0、新建 weekly 作业=0（内容来自 A.zip），首屏正常加载。注：原 `wmessage.db.pre-restore`（12-13 遗留）被单代保底覆盖，原内容未另存。证据：`artifacts/c13-05-*.txt`、`artifacts/c13-05-botlog-after-restart.txt`。 |
| C13-06 超大/损坏包拒收 | **PASS** | 三类坏包均经 UI「恢复」选择后被拒收、未进入预览、应用不崩溃：①`corrupt-truncated.zip`（512B 截断）→「文件 IO 错误：打开备份包失败：invalid Zip archive: Could not find EOCD」；②`manifest-oversized.zip`（manifest 条目 4,197,819B > 上限 4,194,304B）→「[db-backup] 清单条目过大（4197819 字节，上限 4194304 字节），拒收」；③`db-declared-oversized.zip`（清单声明库 2,147,483,648B > 上限 1,073,741,824B）→「[db-backup] 库文件体积超出体积上限（清单声明 2147483648 字节，上限 1073741824 字节），拒收」。三次后既有 `pending`/`flag` sha256 仍为 `cbf86935…`/`90435233…`，数据目录无 `wmessage.db.pending-restore.*.tmp`。注：预览阶段（`db_inspect_backup`）失败只有 UI 可读错误，`bot.log` 未记失败审计行（与后端仅在暂存阶段失败记 `db.restore_staged_failed` 一致）。证据：`artifacts/c13-06-after-*.sha256`。 |
| C13-07 撤回失败文案 | **部分通过（P3-3 修复项通过；新观察转 B-18）** | 删除用户锚行 `b858a951-…` 后在界面点「撤回到此」→ 选「撤回复 + 撤文件改动（保留我的消息，可重新生成）」：提示显示真实文本「撤回失败：数据库错误：锚消息不存在（可能已被删除）：b858a951-c07f-43a5-94d3-5a4bc6b2f80f」，无 `undefined`、无额外错误对话框；库无进一步变动（助手行保留，未发生回滚）。**但弹层在失败后没有自动关闭**（须手动点「取消」才能完整看到提示；取消后按钮可点、无 loading），与清单判据 3 不符；该行为是既有实现（`runTurnRollback` 的 `catch` 未清 `turnRollbackAnchor`，不在 P3-3 修改范围），已作为新观察项登记台账 B-18。证据：界面截图与 `artifacts/c13-07-anchor-deleted-db.txt`。 |
| C13-08 dev 工具链/build | **PASS** | 版本：node v26.5.0、vite 7.3.8、vitest 4.1.12、jsdom 30.1.3、knip 6.56.2；`npm run build` exit 0（2.81s）；`npm audit` 与 `npm audit --omit=dev` 均 0 vulnerabilities；`npm run tauri dev`：Vite 7.3.8 ready 98ms、监听 `http://localhost:1420`，debug 构建完成（34.27s），新 `wmessage` 进程窗口正常渲染首屏（截图实证），无模块解析/依赖缺失错误；测试后 dev 进程全部结束（无 wmessage 进程、1420 无监听、无 tauri/vite 残留）。证据：`artifacts/c13-08-*.txt`、`tauri-dev.log`。 |

## 五、S0 环境与还原记录

- 执行基线：代码基线 `2435796c`；临时 env 回退补丁与 `env.sh` 未入库，测后已还原/删除；文档与台账回填另起一笔提交。
- 数据目录备份：`~/smokedata-1219/backup/` 保存 `wmessage.db`（sha256 `b2988f1c507e…`）、`wmessage.db-wal`、`wmessage.db-shm`、`bot-config.json`（sha256 `0cdea5128566…`）、`runtime/flags/`、`bot.log`、`error.log`；测后已还原（数据库/配置/日志与备份哈希一致，flags 目录与备份一致）。烟雾期间 `bot.log`/`error.log` 另存 `artifacts/bot.log.post-smoke`、`artifacts/error.log.post-smoke`。
- 数据目录遗留说明：`wmessage.db.pre-restore` 原文件（12-13 遗留）在 C13-05 重启恢复时被单代保底覆盖为本次旧库，原内容未单独备份；`due-notify-state.json` 为运行态小文件随启动改写。
- env 文件：`~/smokedata-1219/env.sh`（0600，仅 `WM_SMOKE_LLM_KEY` / `WM_SMOKE_VENDOR`；值未写入文档或日志），测完已删除（确认不存在）。
- 临时补丁：`src-tauri/src/bot/config/keyring.rs`、`src-tauri/src/bot/mcp/secrets.rs` 已 `git checkout --` 还原，`git diff` 为空；重编干净 `--features tauri/custom-protocol` 二进制成功（17.42s，`target/debug/wmessage` 219,091,928B）。
- 残留核查：无 `wmessage` 进程；1420 / 18999 无监听；数据目录无 `wmessage.db.pending-restore` / `db-restore-pending.flag` / `*.tmp`；3 份 D-15 文档保持 untracked；本清单与台账回填待提交。
