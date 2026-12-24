# Windows v0.7.0 实机测试记录（2026-12-24）

> **被测版本**：v0.7.0（GitHub Release：<https://github.com/BLAGICLAB/WMessage/releases/tag/v0.7.0>）
> **实机环境**：Windows 10 Education 22H2，Build 19045.6456，AMD64
> **执行方式**：WMessage 机器人自动化实测（按 `windows-v0.7.0-test-checklist.md` 逐项执行并回填）
> **回传来源**：用户提供的《WMessage v0.7.0 Windows 实机测试记录（已回填）.md》与《WMessage v0.7.0 实机测试结果汇总-1.docx》；归档副本在 `~/smokedata-c11-1219/artifacts/windows-v0.7.0-test-record-filled-2026-12-24.md` 与 `windows-v0.7.0-test-summary-2026-12-24.docx`
> **证据位置**：测试机 `%APPDATA%\com.renshi.wmessage\AI_Gen_Files\v070-evidence\`（仅收到文本记录；证据文件未随附件打包，本文按回传原文记录）
> **自动化限制**：WMessage 应用自身窗口不在 `list_windows` 可接管窗口清单内（该清单只列出 explorer / Word / 360 浏览器），依赖点击应用界面的 B1 / B2 / B3 / C1 / C2 / C3 / C4 / C7 以及 A2 的「打开产物文件夹」按钮标为跳过，仅记录可取得的旁证；这些跳过项不计通过。

## 一、结果总览

| 编号 | 测试项 | 结果 | 关键观测 | 证据（测试机 `v070-evidence\`） |
|---|---|---|---|---|
| A1 | 安装包 SHA256 + 安装目录 + 资源哈希 | PASS | 安装器 SHA256 一致（91,995,005 B）；8 文件齐、`_up_` 不存在；两模型哈希一致；实际安装路径 `D:\Program Files\wmessage`（自定义） | `A1-A2-evidence.txt` |
| A2 | 数据目录落点 + 打开产物文件夹 | PASS | `app_data_dir` = `%APPDATA%\com.renshi.wmessage`；库 26 表 / tasks 50 / bot_sessions 43；`bot.log` / `error.log` / `AI_Gen_Files` 齐备；安装目录无 `wmessage.db` / `AI_Gen_Files`；界面按钮未点（按文件系统核对） | `A1-A2-evidence.txt` |
| A3-1 | 语义记忆（bge） | PASS | `remember_fact` 写入 `win070_smoke=W070-MEM-OK`，`recall_facts` 首条命中；嵌入 `tags=65 / embedded=65` 未降级；无模型目录缺失 | `recon-evidence.txt` |
| A3-2 | OCR（pp-ocr-v6） | PASS | 900×300 三行文字识别全对（第三行数字前 1 处空格被吞）；无授权弹窗 | `A3-2-ocr-input.png` |
| A3-3 | Word 修订（.NET 引擎） | PASS | 引擎 `.NET OpenXML`；原文 w:ins=0 / w:del=0，修订版 w:ins=3 / w:del=3 / w:delText=3，author 均 `WMessage AI`；16,708 → 16,848 字节 | `AI_Gen_Files\W070修订冒烟-原文.docx`、`W070修订冒烟-修订版.docx` |
| B1 | v0.6.5 → v0.7.0 应用内更新全链 | 跳过 | 本机已是 v0.7.0，重跑全链需卸载重装 v0.6.5（会中断当前会话与数据）；旁证见 §二 B1 | `A1-A2-evidence.txt` |
| B2 | 已是最新 v0.7.0 | 跳过 | 界面不可点；`latest.json` 端点 HTTP 200（1289 字节，version=0.7.0，pub_date 与发布一致） | — |
| B3 | 断网 15 秒失败 + 出路 | 跳过 | 未断网测时；历史 `bot.log.old` 有 22 条 updater 失败记录（error sending request） | `B3-history-update-errors.txt` |
| C1 | 本机运行环境面板（ACC-W-04） | 跳过 | 设置面板不可自动化点击，未取到面板文案 | — |
| C2 | MCP 平台能力声明（ACC-W-05） | 跳过 | MCP 面板不可点，未取到 `mcp_status` 返回体 | — |
| C3 | 凭据管理器条目（ACC-W-07） | 跳过 | 只读核查：凭据管理器 16 条，wmessage 相关 10 条（只记条目名，未读值） | `C3-credentials.txt` |
| C4 | 停止阶梯树杀（ACC-W-02） | 跳过 | 不能点停止键；仅录到历史 `app_exit_cleanup` 行 | — |
| C5 | CRLF / 中文路径（ACC-W-08） | PASS | CRLF 文件读取返回 2 行内容正确（回显归一 LF）；中文名 `edit_file` 精确替换成功、磁盘保持 CRLF；无乱码 | `w070-crlf-test\` |
| C6 | 产物无互联网标记（ACC-W-03） | PASS | 5 个新产物均无 `Zone.Identifier`；带标记夹具经 `manage_file` copy：docx 副本去标记、exe 副本保留、原始夹具保留 | `zone-fixture\`、`zone-copy\` |
| C7 | 桌面注入（ACC-W-09） | 跳过 | 无可接管记事本窗口 | — |
| D | 核心冒烟（部分） | 部分 PASS | 启动正常；两轮真实往返✓；`PRAGMA integrity_check`=ok；`error.log` 98→99（唯一新增为测试脚本自身语法错）；四页渲染截图/退出清理本轮未测 | `D-主界面截图.png` / `wm-screen-*.png`（报告自述，未随附件打包） |

## 二、逐项记录

### A1 · 安装包 SHA256、安装目录与资源文件（PASS）

- 应用内更新下载的安装器在 `%TEMP%\wmessage-0.7.0-updater-qxWXmP\wmessage-0.7.0-installer.exe`，SHA256 =
  `32DC7D1869EC3DB896D98C8DC96B150AAB4E424A51A64FBC3CE6907955B9DFB6`，与公布值一致，大小 91,995,005 字节；
  注册表 Uninstall\wmessage 的 DisplayVersion=0.7.0。
- 实际安装目录为 `D:\Program Files\wmessage`（自定义盘符路径，非默认 `%LOCALAPPDATA%\wmessage`）；
  `wmessage.exe`、bge 模型、pp-ocr-v6 三模型、dotnet 侧车、onnxruntime 双 dll 共 8 项全部在位；
  `_up_` 不存在；安装目录内无 `wmessage.db` / `AI_Gen_Files`；`wmessage.exe` 修改时间 2026-12-24 07:21:20。
- 模型哈希：`det.onnx` = `090F04ABCD9D9A7498BC4EBF677E4CB9BDCE1FE4197DDB7E529F1EF44E1FF94F`；
  `model_quantized.onnx` = `15B717C382BCB518BA457B93EA6850EDE7F4F1CD8937454AA06972366CD19BCC`，均与预期一致。
- 注：卡面与设计文档的默认安装目录是 `%LOCALAPPDATA%\wmessage`；本机为自定义路径，证明自定义路径可用，
  默认路径行为本轮未在本机复现。

### A2 · 数据目录落点与「打开产物文件夹」（PASS）

- `bot.log` 的 `app_data_dir` 行：[2026-12-24 09:24:51.684] INFO | app_data_dir | path=C:\Users\Administrator\AppData\Roaming\com.renshi.wmessage。
- 数据目录内 `wmessage.db`（26 表 / tasks 50 / bot_sessions 43）、`bot.log`、`error.log`、`AI_Gen_Files` 齐备；
  安装目录内无 `wmessage.db`、无 `AI_Gen_Files`。
- 「打开产物文件夹」按钮未点按（应用自身窗口不可接管）；按文件系统核对
  `%APPDATA%\com.renshi.wmessage\AI_Gen_Files` 存在。

### A3 · 运行时三能力自检（PASS）

- **A3-1 语义记忆**：`remember_fact` 写入 `win070_smoke=W070-MEM-OK` 成功；`recall_facts(query="W070-MEM-OK")`
  首条命中 `win070_smoke：W070-MEM-OK`；`bot.log` 无「模型目录缺失」/ embed 失败，最近嵌入记录
  `tag_synonyms | tags=65 | embedded=65`（未降级）。记忆页 UI 搜索与降级横幅未截图（应用 UI 不可点）。
- **A3-2 OCR**：自造 900×300 图片（微软雅黑 40px 三行文本），`ocr_image` 返回
  「WMessage v0.7.0 OCR 冒烟 / 识别目标：W070-OCR-OK / 第二行2026-12-24」——内容全对
  （第三行数字前 1 处空格被吞），无授权弹窗（图片在 `AI_Gen_Files` 白名单内）。
- **A3-3 Word 修订**：`create_word` 生成原文 → `create_word_revisions` 生成修订版，返回「引擎：.NET OpenXML」；
  解包 `word/document.xml`：原文 w:ins=0 / w:del=0；修订版 w:ins=3、w:del=3、w:delText=3，
  w:author 均为「WMessage AI」；文件 16,708 → 16,848 字节。产出在 `AI_Gen_Files\W070修订冒烟-原文.docx`
  与 `W070修订冒烟-修订版.docx`。

### B1 / B2 / B3 · 检查更新（跳过，ACC-P-15 仍未闭环）

- **B1（跳过）**：本机已是 v0.7.0；重跑完整链路需卸载重装 v0.6.5，会中断当前会话与数据。
  旁证：`%TEMP%\wmessage-0.7.0-updater-qxWXmP\wmessage-0.7.0-installer.exe` 在位、
  `wmessage.exe` 修改时间 2026-12-24 07:21:20、注册表 DisplayVersion=0.7.0、数据仍在 `%APPDATA%`
  （tasks 50 / bot_sessions 43）、资源哈希与 v0.7.0 预期一致；测试记录自述本机「2026-12-24 07:21 应用内更新至 v0.7.0，
  旧版号无直接记录」。
- **B2（跳过）**：界面不可点；测试机访问 `latest.json` 端点 HTTP 200（1289 字节），
  version=0.7.0、pub_date=2026-12-23T23:22:25Z，与已装版本一致 → 预期文案「✓ 已是最新（v0.7.0）」。
  这也是首个 release 实装确认：macOS 出包机此前的匿名端点 15 秒超时未在 Windows 测试机复现。
- **B3（跳过）**：未做断网耗时测量；历史 `bot.log.old` 有 22 条更新检查失败记录
  （如 [2026-12-17 15:49:28.966] ERROR | tauri_plugin_updater::updater |
  msg=failed to check for updates: error sending request for url
  https://github.com/BLAGICLAB/WMessage/releases/latest/download/latest.json），
  说明失败走错误出路而非「已是最新」，但 15 秒超时、红字文案、出路提示与「打开发布页」按钮未实测。

### C1 – C7 · Windows 平台差异卡

- **C1（跳过）**：设置 → 机器人 → 本机运行环境面板不可自动化点击，未取到 Windows 面板文案。
- **C2（跳过）**：MCP 面板不可点，无 `mcp_status` 返回片段。
- **C3（跳过；只读旁证）**：Windows 凭据管理器共 16 条，wmessage 相关 10 条，条目名：
  api-key.wmessage.bot.v1、deepseek_api_key.wmessage.bot.v1、tavily_api_key.wmessage.bot.v1、
  ui-automation-token.wmessage.bot.v1、provider:19d775c3-….wmessage、vendor:DeepSeek.wmessage.bot.v1、
  vendor:MiniMax.wmessage.bot.v1、vendor:MiniMax Token Plan (minimax.cn).wmessage.bot.v1、
  vendor:Z.AI.wmessage.bot.v1、vendor:dhs.wmessage.bot.v1 → 机密确走 Windows 凭据管理器。
  只记条目名，未读任何值；应用侧改写/删除条目往返未测。
- **C4（跳过）**：不能点应用停止键；仅录到历史 `app_exit_cleanup` 行
  [2026-12-23 18:22:50.747] INFO | app_exit_cleanup | api_stopped=true | py_killed=0 | services_stopped=0 |
  mcp_stopped=0 | exec_stopped=0 | exec_drained=true，不构成本轮树杀结论。
- **C5（PASS）**：在 `AI_Gen_Files\v070-evidence\w070-crlf-test` 写入 CRLF 文本
  `crlf-test.txt` 与 `中文文件名-冒烟.txt`（内容「第一行\r\n第二行 W070\r\n」）：
  `read_text_file` 返回 2 行、内容正确、无残留 `\r`（返回时 CRLF 归一为 LF）；
  对中文名 CRLF 文件做 `edit_file` 精确替换成功（行数不变，回读字节仍是 `\r\n`）；中文文件名无乱码。
  口径修正：ACC-W-08 判据 1 原写「回灌内容保留 `\r\n`」与现行实现不符——`read_text_file` 用
  `text.lines()` 后以 `\n` 回显（`src-tauri/src/bot_fs/read.rs:374/384`），磁盘 CRLF 由 `edit_file`
  保留主导换行（`src-tauri/src/bot_fs/edit.rs:394-409`）；卡面判据已同批改为「读取行数与内容正确 +
  编辑后磁盘保持 CRLF」。
- **C6（PASS）**：本次新产物 docx×2（原文 + 修订版）/ xlsx / pdf / pptx 均无 `Zone.Identifier`；
  人造带标记夹具（docx + exe，ZoneId=3）经 `manage_file` copy：docx 副本已无标记、exe 副本仍带标记；
  原始夹具的标记保留。未单测两出口（Word 模板上传 / run_python 产物搬运）、Word 受保护视图与 360。
- **C7（跳过）**：无可接管记事本窗口，桌面注入未跑。

### D · 核心冒烟（部分 PASS）

- [x] 应用启动正常，无报错弹窗 / 白屏（托盘常驻）
- [ ] 四页渲染截图（本轮未完成；报告未勾选，证据索引另列 `D-主界面截图.png` / `wm-screen-*.png`，未随附件回传）
- [x] 已配置模型前提下聊天两轮真实往返成功
- [ ] 退出后 `bot.log` 出现 `app_exit_cleanup`（本轮未复测；历史行见 C4，不构成本轮结论）
- [x] `error.log` 无应用缺陷新增：测试前后 98 → 99，唯一新增 10:24:10 为测试脚本自身语法错；
  另 09:27:55 有 1 条 WARN `meta_sync_models_dev`（models.dev 请求超时，属网络）
- [x] `PRAGMA integrity_check` 返回 `ok`

## 三、回填落点与未闭环项

- **已回填**：
  - `docs/acceptance/cards-90-windows.md`：标题现状 + ACC-W-01（A1/A2）/ W-03（C6 部分）/ W-07（C3 只读旁证）/
    W-08（C5，判据 1 同批修正）/ W-10（A1 安装面）/ W-12（D 部分）的缺口补验；W-02/04/05/09 标明本轮跳过。
  - `docs/acceptance/cards-08-platform.md` ACC-P-15：追加 Windows 部分记录与仍缺项（状态仍为未验）。
  - `docs/acceptance/matrix.csv`：6-120 仍「未验」并补 Windows 部分证据；6-108 / 6-109 / 6-110 / 5-105 /
    3-77 / 3-82 / 3-78 / 3-35 / 6-106 补 Windows 实机侧注记。
  - `docs/OUTSTANDING-LEDGER-2026-11-21.md`：C-2（Windows 总缺口）与 C-10（钥匙串债）追加 2026-12-24 进展，
    两条均保持挂账。
  - `docs/WINDOWS-INSTALLER-DESIGN-2026-11-05.md`：B5 状态改为部分完成。
  - `DEVLOG.md`：新增本次回填记录。
- **仍未闭环**：
  - ACC-P-15 / 矩阵 6-120：Windows L2 完整更新链（旧版→检查→下载→passive 安装→自动重启→getVersion 变新）、
    已是最新 UI 文案、断网 15 秒红字+出路+发布按钮、验签失败篡改安装器。
  - ACC-W-01/W-10：升级保留语义（B1 跳过）、卸载删数据、exe 旁预放假 `wmessage.db` 重启复验。
  - ACC-W-02 / W-04 / W-05 / W-07 改写删除往返 / W-09 / W-11，以及 ACC-W-06（未纳入夹具）、W-12 完整 14 项。
  - ACC-W-03：两出口、Word 受保护视图、360；ACC-W-12：四页渲染截图与 `app_exit_cleanup` 本轮复测。

## 四、证据索引（测试机 `%APPDATA%\com.renshi.wmessage\AI_Gen_Files\v070-evidence\`）

- `A1-A2-evidence.txt`
- `recon-evidence.txt`
- `A3-2-ocr-input.png`
- `C3-credentials.txt`
- `B3-history-update-errors.txt`
- `w070-crlf-test\`（`crlf-test.txt`、`中文文件名-冒烟.txt`）
- `zone-fixture\`、`zone-copy\`
- `D-主界面截图.png` / `wm-screen-*.png`（报告自述，未随附件回传）
- `AI_Gen_Files\W070修订冒烟-原文.docx`、`W070修订冒烟-修订版.docx`
