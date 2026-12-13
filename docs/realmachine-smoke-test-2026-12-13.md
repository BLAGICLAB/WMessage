# 实机冒烟测试方案：v0.5.0 冻结基线后全部改动（程序包分发 / 单机加固批 0–4 / edit_task 排期 / 可感知性 / UI 交互）

> **执行状态（2026-12-13 实机首轮 + 变异轮 + 补锚点轮 + 程序包补跑）**：**16 张主
> 卡有实机结论**（M267/M270/M272/M273/M274/M275/M276/M277/M278/M279/M280/M281/
> M282/M283/M284/M288），核心安全面（备份恢复链 / 服务环境裁剪 / MCP 四道闸 /
> 屏蔽名单 / 令牌闸假 flag / 启动自检）全部实测通过，拒文多处逐字；**10 条必须杀
> 变异全部 KILLED**（V281/V283/V288 三条初跑存活，补锚点轮把判定/兜底/首调决策
> 提取纯函数后变异复跑全红——决策语义与副作用接线分离，接线面由实机弹窗链路钉
> 住）；程序包导出/导入/坏包拒收三面实测（M272/M273）；6 张卡（M268/M269/M271/
> M285–M287/M289/M290）与其余 26 条变异未跑，诚实登记见 §十四与结果表；逐条判定
> 以 §十 回填位为准。
>
> **覆盖范围**：v0.5.0（`2b56a5fe` 上线交付冻结基线，2026-11-28）→ 本方案落盘点
> HEAD（`9980e8a7`，2026-12-13）的全部 **77 笔提交**，分九组：
>
> ① **11-28 冒烟收口 + 11-29 修复批**（`15c22a62..2fd33171` 等 8 笔代码提交：F-新7
> 残留卡片 / P0 boot 钥匙串白屏 / 钥匙串主线程面补漏 / D-11 MCP 机密读写离主线程 /
> D-12 截断原因 / D-13 粘行应答 / B-1 刷新面五缺陷 / 锚点补测）——**已验面**，
> 全部在 11-28 方案补跑与批 A 实机复验过（证据指针见 §〇之二），只补一张样外
> 回归卡 M267（C-12 没覆盖的钥匙串写路径家族四面）。
>
> ② **UI 交互三笔**（12-06，`6fc69a34..67367003`：归档/回收站全部折叠按钮 /
> 任务编辑面板拨杆上移 / 折叠开关悬停显现）。
>
> ③ **edit_task 排期读写**（12-08，`bd660d1e` 格式闸两写口共用 + `8d381715`
> bot 读写排期；`532120a5` 接线源码守卫）。
>
> ④ **程序包分发四笔**（12-09，`06d68cb2..9b303024`：契约目录 / 文件夹模式
> input/ 清空导入 / 导出内核 / 导出导入弹窗；设计稿
> docs/APPS-PACKAGE-SHARE-DESIGN-2026-12-09.md）。
>
> ⑤ **单机加固批 0：能力面收敛**（12-10，`2e1dcab6..11073326` 七笔：屏蔽
> browser_run_code_unsafe / start_service 与看门狗助手环境裁剪 / atomic_write
> 补 fsync / UI 自动化总开关改凭据令牌 / MCP 面板计数对齐 / tmp 死代码清理）。
>
> ⑥ **单机加固批 1：数据兜底与崩溃恢复**（12-10，`963cfadf..da56b01a` 九笔：
> 整库备份与恢复 / 聊天与作业提醒 JSON 导出 / 启动完整性自检 / journal replay
> 提前 / schema 单事务+user_version 版本戳 / 备份内核测试口径）。
>
> ⑦ **单机加固批 2：不可信边界能力层**（12-11，`aa704187..147401b1` 六笔：MCP
> mutating 分类 / MCP 入参脱敏 / 首调确认+目的地闸 / 远程技能三件 / UI 自动化
> 应用级白名单 / 规则编辑器兼容）。
>
> ⑧ **单机加固批 3：验证基础设施**（12-11，`654d0382..db912e4a` 两笔门禁
> 自动化）——无产品行为，不出卡（诚实清单；验证=跑一遍门禁脚本）。
>
> ⑨ **单机加固批 4：可感知性与性能**（12-11~12，`21465d65..7ee0f645` 五笔：
> 静默失败转服务告警 / 首启检查卡 / 数据占用展示 / 长会话分页 / 僵尸行清扫
> spawn_blocking）。
>
> **卡片**：M267–M290（24 张主卡）+ W33–W36（4 张 Windows 专章）；变异注入
> 锚点 **V259–V294**（36 条，接 11-28 方案的 V223–V258；**必须 KILLED 10 条**：
> V262 / V270 / V272 / V274 / V278 / V281 / V283 / V287 / V288 / V290——分别是
> 只读改 ok 喂幻觉守卫谎账 / RCE 等价工具复活 / 服务进程密钥泄漏 / AI 自写文件
> 顶开总闸 / 坏包换真库 fail-open / 损坏库静默 / 无人值守静默调外部服务器 /
> 机密进审计 / 远程技能拿到写工具 / UI 全免确认）。
>
> **配套验收卡**：ACC-P-25~P-28（批 1 四功能，SPEC 6-131~6-134）、ACC-P-29~P-31
> （批 2 三功能，SPEC 6-135~6-137）、ACC-P-32~P-35（批 4 四功能，SPEC
> 6-138~6-141）、ACC-E-04（3-60）；队列行在 docs/acceptance/realmachine-queue.md
> （143–153 行）。执行完毕按 **D-7 纪律**同批回填矩阵对应行「缺口说明」+ 对应
> 卡的「缺口补验」段，**并重跑 scripts/gen-acceptance-queue.py 重生成队列**（该
> 文件是矩阵投影，`--check` 门禁会拦过期）。
>
> **门禁前置**：实机前重跑 `bash scripts/test-all.sh` 确认全绿；本方案落盘时
> 对拍门禁（doc_claims / 验收矩阵 / SOP 基线 / 文件行数）随提交实测。
>
> **编号口径**：Windows 专章从 W33 起（W30–W32 已被 11-28 方案占用），变异从
> V259 起，卡片从 M267 起。
>
> **冻结纪律**：v0.5.0 之后是「只修 bug + 加固批」的开放基线，实机结论一律引用
> 跑卡当日实际 HEAD（`git log --oneline -1` 记录）；冒烟出 FAIL，修复落新提交。

---

## 〇、跑法与口径

- **基线**：跑卡当日 HEAD（≥ `9980e8a7`）。跑前 `git log --oneline -1` 记录实际
  基线；若其上有新增修复提交，逐张卡注明实际验证提交。
- **覆盖范围**：77 笔中 docs 提交 29 笔 + 无产品行为 8 笔（批 3 两笔 / 测试与
  注释面六笔）**不出卡**（§诚实清单）；代码行为面 24 卡全盖。
- **数据口径**：测试阶段老数据可删（既有拍板）；直写 sqlite 时间戳列一律毫秒
  整数；`bot_messages` 直写注意 `ord` 连续性（分页游标依赖它）。
- **杀进程**：macOS `pkill -x wmessage`（禁 `pkill -f`）；Windows `taskkill /IM
  wmessage.exe /F`。
- **定位数据目录**：启动后 bot.log 首部 `app_data_dir` 审计行。判据落在
  data_dir 下：`bot.log`（全部事件证）、`wmessage.db`、`wmessage.db.pre-restore`、
  `wmessage.db.pending-restore`、`runtime/flags/`（ui-enabled.flag /
  db-restore-pending.flag）、`skills/<name>/.wmessage-manifest.json`、
  `apps/<id>/{data,input,output}`。
- **审计证**：事件证在 bot.log 文件行（`[ts] LEVEL | event | k=v`），不在
  sqlite——grep 模板见 §库证；事件名断言用 `grep -c` 计数。
- **MCP 桩构造**：M281–M284 需一台**外部 MCP 服务器**，判据的实质要求桩可控
  （annotations 声明 / 入参键名 / 应答内容）——自建 stdio 桩（照 11-28 轮
  M259/M260/M261 的写法：JSON-RPC over stdio，先发现后调用）。真 Playwright
  MCP 服务器本机已装，可作导航类与真实服务器的对照面。**批 2 的闸全部挂在
  execute_mcp_tool 能力层**，与传输方式无关。
- **远程技能源**：M285 需网络与 GitHub/SkillHub 技能源；无仓内 zip fixture
  （cargo 单测在临时目录自造包）。安装链的确认窗流程必须实机屏。
- **无灰度开关**：本批全部改动无 bot-config 开关（`ui_trusted_apps` /
  `allowed_domains` / 免鉴权名单是配置**数据**不是开关；闸全部恒生效）——对照
  面靠默认路径卡与负向卡背书。
- **钥匙串面构造（M267/M276）**：ACL 授权弹窗只在**重编二进制**后出现（debug
  构建签名变化 → 条目 ACL 失效）；不重编弹窗不来，判据前提写明。构造法照
  C-12：`sample <pid>` 看主线程栈；取消授权用 `pkill SecurityAgent`（等价用户
  点拒绝，合成点击点不动系统弹窗）。
- **结果回填（D-7 纪律）**：每卡 PASS / FAIL / 部分 + 证据填 §回填位；跑完
  **同批**回填矩阵「缺口说明」+ 对应验收卡「缺口补验」段 + 重新生成实机队列。
- **时间预算**：24 张主卡约 4–5 小时（M277/M278 恢复重启链与 M285 远程技能最
  慢；M267/M276 重编一次共用）；变异 36 条（各需一次重建 + 复跑）另计约 5 小时。

---

## 〇之二、已验面（11-28 冒烟收口 + 11-29 修复批，不重复发卡）

11-28 方案跑出的四组挂账在 11-29~12-01 全部修复并实机复验；本份不再发卡，只
登记证据指针。唯一例外：钥匙串写路径家族里 C-12 没覆盖的四面，补样外卡 M267。

| 修复 | 提交 | 实机证据 |
|---|---|---|
| F-新7 一次性作业消费后主列表卡片残留 | `15c22a62` | 11-28 方案 M236 行（2026-11-29 端到端复验：卡片消失 + 已结束区新条目 + 失败通知） |
| P0 boot 期钥匙串读阻塞主线程 → 白屏零提示 | `15c22a62` | 11-28 方案 §十九之二（重编后弹窗照弹、界面完整渲染） |
| 钥匙串主线程面补漏（保存 API Key / 探活 / 清厂商键 / 启动期明文迁移） | `cb124511` | 台账 P0 行销账；**这四面 C-12 未覆盖 → 本份 M267** |
| D-11 MCP 机密读写离主线程 | `cab822ec` | C-12 实机复验 PASS（台账 ✅ 行：弹窗在屏界面可点、读写链在 BlockingTask、主线程空闲） |
| D-12 MCP 截断原因不再丢 | `51f3ac3d` | 批 A 补跑（ms=3641 带可读原因） |
| D-13 粘行应答快速失败 | `f8f4ca9a` | 批 A 补跑（ms=61） |
| B-1 刷新面五缺陷 | `72b4bacf` + `da1a7519` | 批 A 补跑（刷新落点=上次停留会话、历史完整加载） |
| D-9/D-9a/D-9b/D-10 锚点补测 8 条 | `f986336c` | 11-29 变异红→绿（台账 §十九之二） |

### M267 钥匙串写路径家族样外回归（薄卡）
- **步骤**：重编二进制（debug 构建签名变化 → 钥匙串条目 ACL 失效，与 C-12 同
  构造）→ (a) 设置页给任一厂商**保存 API Key**；(b) 点**探活**；(c) **清除**
  该厂商 Key；(d) **重启应用**走启动期明文迁移路径。每步授权弹窗在屏时观察
  界面可点性；任选一步 `sample <pid>` 看主线程栈。
- **判据**：
  1. 保存 API Key 的授权弹窗在屏期间界面**完整渲染且点击有响应**（写链在
     BlockingTask，主线程在事件循环——修复前整窗冻结）；
  2. 探活同款（读厂商键不冻界面）；
  3. 清厂商 Key 同款；
  4. 启动期迁移弹窗在屏时首帧正常提交（P0 白屏不复现——boot 读路径修复的
     回归面）；
  5. `sample` 实证：读写链在 tokio BlockingTask 线程，主线程在
     `[NSApplication run]`（空闲事件循环）。
- **无变异锚点**（keychain_offmain_tests 路径敏感守卫在案；构造法复用 C-12）。

---

## 一、UI 交互三笔（12-06）

> 归档/回收站批量折叠按钮、任务编辑浮窗拨杆上移、折叠开关悬停显现——三笔纯
> 前端交互，无审计事件、无后端行为变化（写库走既有 task_patch 通路）。

### M268 归档/回收站「全部折叠/全部展开」
- **步骤**：归档页准备 ≥3 张卡（部分折叠部分展开）→ 看按钮文案 → 点一次 →
  再点一次；加搜索词与标签筛选后重复（只筛出 2 张）；回收站同款；对照工作区/
  任务页的折叠开关不跟着变。
- **判据**：
  1. 按钮**只作用于当前可见卡**（归档页=搜索+标签筛选结果），文案随态翻转
     （全折叠态显「全部展开」，否则「全部折叠」）；
  2. 补丁只发给需要翻转的卡——不需要翻转的卡不动（DB `tasks` 表 `collapsed`
     列与 `updated_at` 可查，没变的卡不产生写）；
  3. 写库走 task_patch 白名单（collapsed 键在案），广播 `tasks-changed`，
     任务页/首页同步；
  4. 回收站同构（回收站卡与归档卡各自独立，互不带动）。
- **变异锚点**：V259。

### M269 任务编辑浮窗拨杆上移 + 折叠开关悬停显现（观感卡）
- **步骤**：双击网格块/池项（或 ⌘N）开任务编辑浮窗看头部布局；再看归档卡、
  回收站卡、工作区条目标题行的折叠开关两态。
- **判据**：
  1. 保存拨杆 + 关闭键在**标题上方独立一行**，拨杆为小尺寸 xs 档，关闭键小号；
  2. 标题行满宽（不再被拨杆挤占）；
  3. 拨杆语义不变：开=保存关闭 / 关=不保存关闭，Esc 路径不受布局改动影响；
  4. 折叠开关（▸/▾）**折叠态也只在悬停卡片时显现**，移开隐藏——与展开态一致
     （修复前折叠态恒显）。
- **无变异锚点**（纯样式面，前端测试钉 FoldToggle 的 opacity 类）。

---

## 二、edit_task 排期读写（12-08）

> 机器人侧排期读写口落地：edit_task 新增 planStart/planEnd 两键，格式闸
> （YYYY-MM-DDTHH:mm 定长）抽成 db::tasks::plan_time_format_error 与前端
> task_patch 共用。设计要点：写入必填开始（不拿卡上现值凑）、只给开始按默认
> 60 分钟算结束、只读走 denied 绕开幻觉守卫（ok 会被记成「动过手」，模型随后
> 可谎称已排期）。

### M270 edit_task 排期读写全分支
- **步骤**：聊天里让 agent 对同一张任务卡依次：(a) 「排期周四 14:00 到 16:00」
  （两键都给）；(b) 「只排开始：周四 14:00」；(c) 「把任务 X 排到周五 18 点结束」
  （只给结束）；(d) 「清除任务 X 的排期」（两键都给空串）；(e) 「任务 X 现在的
  排期是什么」（不传任何修改字段，只读）；(f) 传坏格式（如 2026/12/18 14:00）；
  (g) 对照 UI 拖拽排期（前端 task_patch 写口）与跨午夜开始（23:30 只给开始）。
- **判据**：
  1. 两键都给照写，且**结束晚于开始**才收（相等/倒挂拒）；
  2. 只给开始按**默认 60 分钟**自动算结束——覆盖卡上旧结束（不做合并）、跨
     午夜照实算不夹制日窗口，回执标签点明「结束时间按默认 60 分钟计算」；
  3. **只给结束被拒**，拒因让模型先问用户（不拿卡上现值凑出猜测窗口）；
  4. 两个都传空串=清除；**只传一个空串拒**（否则模型漏键就静默清了排期）；
  5. 不传修改字段=只读，回执走 **denied**（不是 ok）带三态文案（未排期 /
     完整窗口 / 半边残缺照实说）——模型不会因此被幻觉守卫记成「动过手」；
  6. 坏格式拒因「计划时间格式必须是 YYYY-MM-DDTHH:mm」，**UI 拖拽写口同一拒因**
     （两写口共用格式闸）；
  7. UI 周网格块与 bot 写入互相可见（bot 排完 UI 立刻渲染，UI 拖完 bot 只读
     报得出）。
- **变异锚点**：V260、V261、V262（**必须 KILLED**——只读分支回 ok 会喂幻觉
  守卫谎账）、V263。

---

## 三、程序包分发（12-09）

> 程序页「导出程序」打成一个 zip（input/output/运行历史/版本快照永不进包，
> data/ 默认不带）+「导入程序」两段式（预览不落盘 → 确认 → 装成草稿）。导入核
> 复用 create_app_core（自带 id/重名/manifest/schema/脚本/data 校验 + 落库
> draft + 版本快照同事务）。写盘口同时补齐 data/input/output 契约目录；文件夹
> 模式运行前先清空 input/ 再弹窗导入。设计稿
> docs/APPS-PACKAGE-SHARE-DESIGN-2026-12-09.md §九另有 6 条验收判据可对照。

### M271 契约目录补齐 + 文件夹模式 input/ 清空导入
- **步骤**：(a) 让 agent apps_create 新程序并上架；文件管理器看程序目录下
  data/input/output 三目录；(b) 找一个**目录里缺 input/** 的既有程序直接点
  「运行」（兜底补齐）；(c) 文件夹模式点「运行」→ 选 2 个文件 → 核对清空/
  导入/运行链与原件不动；(d) 再点「运行」→ **取消**选择；(e) 构造整批拒绝
  （input/ 里预放同名文件，或选一个符号链接源）；(f) 表单模式运行对照。
- **判据**：
  1. 创建/更新/版本回滚/页面手工上架/每次运行前**五路幂等补齐**三目录；已存在
     目录与用户文件原样不动；同名位置被文件占位时响亮失败不静默；
  2. 文件夹模式运行前旧 input/ 条目**进系统回收站**（可恢复），导入后 input/
     内容=本次所选，**原件不动**（复制语义）；
  3. 取消选择=不运行，横幅写明「已清空…本次未运行」（清空必须让用户看见）；
  4. 四类预检（重名 / 符号链接源 / 目标被软链占位 / 非文件）任一命中
     **整批拒绝**并点名，不留「导了一半」状态；
  5. 表单模式不走这条（不碰 input/）；
  6. bot.log 三事件在案：`apps.input_cleared`（removed 数）/
     `apps.inputs_imported`（count）/ 剥标失败 Warn。
- **变异锚点**：V264、V265、V266。

### M272 程序包导出端到端
- **步骤**：程序卡「导出」→ 弹窗看 data/ 勾选框默认态与文案 → 选位置导出 →
  解开 zip 看条目与 manifest.json → 勾上 data/ 再导一次对照 → 看横幅与审计。
- **判据**：
  1. 包名 `<id>-v<版本号>.zip`，条目=manifest.json + app.py（+勾选时 data/**）；
     **input/、output/、运行历史、版本快照永不进包**；
  2. data/ **默认不进包**，勾选框自写「可能含敏感数据」类文案；
  3. manifest 带 format=wmessage-app-package / formatVersion=1 / 逐文件 sha256 /
     exportedBy.platform；
  4. 落盘原子（临时文件+rename，同目录无 tmp 残留）；
  5. 导出成功横幅 + 审计 `apps.package_exported`（bytes/entries 齐全）。
- **变异锚点**：V267。

### M273 程序包导入两段式 + 坏包拒收
- **步骤**：(a) 用 M272 的包走完整导入（预览 → 确认）；预览弹窗核对脚本全文/
  说明书/data 清单/依赖与本机缺包提示/id 冲突；导入前 `ls` 数据目录确认无落盘；
  (b) 同 id 再导一次 → 冲突 → 用「改名导入」；(c) 坏包三连：解包改 manifest
  一字节重压 / 在包里加 ../ 条目 / 塞超大件；(d) 构造中途失败（如导入时断言
  data 落盘失败面——可跳过，判据 5 由 L1 背书）核对三表与目录；(e) mac 导出的
  包看跨平台警示（Windows 侧复跑见 W35）。
- **判据**：
  1. 预览**不落任何盘**（数据目录与库无变化）；脚本全文可滚动 + 依赖只提示
     不自动 pip；
  2. 确认后落成**草稿**（不上架、不自动运行），横幅指路「放好输入后点运行」；
  3. 同 id **默认拒绝不改写**，改名导入可用（建议 id 在预览给）；
  4. 坏包三连**整包拒收**且数据目录无半份程序——逐条目 sha256 对拍 / 包内
     白名单（只允许 manifest+app.py+data/**，拒绝 `..`/绝对路径/软链）/
     包级三限（zip 64MB / 解包 256MB / 条目 5000）+ 格式版本过新拒；
  5. 导入失败不留半份（三张表行 + 目录都清）；
  6. 审计 `apps.package_imported` / `apps.package_rejected`（stage 区分
     inspect/import）。
- **变异锚点**：V268（**必须 KILLED**——sha 对拍删=篡改包被收）、V269。

---

## 四、单机加固批 0：能力面收敛（12-10）

> 方案 docs/SINGLE-BOX-HARDENING-PLAN-2026-12-10.md §3.2。四条 P0：屏蔽
> browser_run_code_unsafe（等价 RCE）、服务进程环境裁剪、UI 自动化总开关改
> 凭据令牌、atomic_write 补 fsync（后者不出卡，见诚实清单）。

### M274 MCP 屏蔽名单与面板口径
- **步骤**：(a) 挂一台带 browser_run_code_unsafe 的 Playwright MCP 服务器（本机
  已装）→ 看 agent 的工具清单 → 让 agent 直接按旧名调用 → 设置页 MCP 面板
  「查看工具」看该条目与行计数；(b) 对照一台正常服务器的计数；(c) 设置页工具
  权限规则编辑器看工具名输入框的 datalist。
- **判据**：
  1. 模型 tools JSON 里**不含** browser_run_code_unsafe；按旧名直调路由不到
     （未知工具拒文）——屏蔽按服务器侧原始工具名判，用户自己加的同款服务器
     同样拦；用户自加的同名工具同样被拦（换一台自建服务器验）；
  2. 设置页清单仍列该条目但标注「宿主已屏蔽（不进机器人清单）」——不隐藏
     服务器提供了什么；
  3. 面板行「N 个工具」=**挂载口径**（扣掉屏蔽），与模型可见数一致；
     `mcp.tools_discovered` 保持服务器侧原始条数（发现口径刻意不动，两口径
     差 1 是设计不是 bug）；
  4. 规则编辑器 datalist 列出已挂载 MCP 工具名（含 `_2` 消歧后缀）；读取失败
     不落状态、卸载后不写（离线服务器工具不在清单，手打仍保留）。
- **变异锚点**：V270（**必须 KILLED**——屏蔽守卫删=RCE 等价工具复活）、V271。

### M275 服务进程环境裁剪（start_service + 看门狗助手）
- **步骤**：宿主 shell `export WM_SERVICE_ENV_CANARY=leak-me`（另配一个形似
  密钥与一个代理变量）→ 让 agent `start_service` 跑一段**打印自身进程环境
  变量**的脚本（输出落产物或日志）→ 核对 CANARY 与 PATH 在场性；再 kill -9
  宿主看服务整组被收（看门狗回归）；unix 下 `ps eww <助手pid>` 看看门狗助手
  进程环境。
- **判据**：
  1. 服务进程**看不到** CANARY / 代理 / 密钥类变量；PATH/HOME（Windows 另加
     SystemRoot 等）地基在——白名单裁剪不是清空；
  2. 裁剪后服务照常可用（不破坏功能）；
  3. 宿主强杀后服务整组被收（看门狗行为回归不破）；
  4. 看门狗助手进程环境同样无 CANARY（unix 专属面——Windows 走 Job Object
     没有助手进程，判据 4 在 Windows 不适用）。
- **变异锚点**：V272（**必须 KILLED**——裁剪摘掉=宿主密钥进服务进程）、V273。
- **注**：SPEC.md:322「服务继承宿主环境变量（含其中密钥）」一句已过时（本批
  改为白名单），判据不要引该句；修订随手账（见诚实清单）。

### M276 UI 自动化总开关凭据令牌闸
- **步骤**：(a) 关态让 agent 调 ui_click（应拒）；(b) 设置页开总开关 → 看
  flag 文件内容与 keyring 条目（security find-generic-password）；(c) 让 AI
  用 run_python 自己写一个同路径 flag 文件（内容任意）顶闸 → 再调 ui_click；
  (d) 关闭开关再开（令牌轮换）；(e) 直写一个内容为旧版形态 `1` 的 flag →
  重启（升级 fail-closed 面）。
- **判据**：
  1. 开启后 flag 内容=**系统凭据存储令牌**（keyring 条目 ui-automation-token
     @ `wmessage.bot.v1`，每次开启换新随机令牌）；
  2. **AI 自写 flag 顶不开闸**（内容≠令牌，ui_click 照拒）——修复前 flag 是
     存在性判定，AI 建个文件就绕开；
  3. 关闭先删 flag 再删令牌；令牌删不掉仍算已关（只 warn）；
  4. 旧形态 `1` 升级后判**未开启**（fail-closed），启动自检写审计
     `ui_automation_flag_rejected`（reason=token_mismatch），**不删文件**；
  5. 开关变更审计 `ui_automation_toggle` 带 enabled。
- **变异锚点**：V274（**必须 KILLED**——令牌比较退化成「非空」即全绕）。
- **注**：macOS 读凭据可能弹授权框（命令已 async，界面不冻——M267 同家族）；
  Windows 上同用户进程可读令牌，这层加固相对无效是**明示口径**（加固方案
  §十），Windows 侧验「AI 自写 flag 仍顶不开」这层即可（W33）。

---

## 五、单机加固批 1：数据兜底与崩溃恢复（12-10）

> 设置页数据管理卡三件（整库备份恢复 / 聊天导出 / 作业提醒导出）+ 启动三件
> （完整性自检 / journal replay 提前 / schema 单事务）。恢复链是破坏性面：
> **跑 M277/M278 之前先自己做一次整库备份**。

### M277 整库备份端到端（备份 → 预览 → 暂存 → 重启替换）
- **步骤**：(a) 设置页数据卡「导出整库备份」→ save 对话框（默认名
  wmessage-backup-<日期>.zip）→ 解开 zip 看 manifest.json（表行数 / 覆盖面 7 项
  「已含未含」/ 密钥需重录清单）与 wmessage.db 条目；(b) 恢复：选 zip → 预览
  （导出时间 / 程序版本 / 表行数 / 覆盖面逐项 / 版本匹配 / 需重录 N 项其中
  M 项在场）→ 确认暂存 → 看数据目录 pending-restore 与 flag → 重启应用 →
  核对替换生效 + pre-restore 保底 + 数据回到备份时点；(c) 备份时让一个长任务
  在跑（使用中也能导）。
- **判据**：
  1. 备份 zip 两条目（manifest.json + wmessage.db）；快照后 quick_check
     **fail-closed**（坏快照不出包）；使用中备份页级一致；
  2. 恢复预览**不落数据目录任何盘**（解包在系统临时目录）；
  3. 暂存后**重启生效**：恢复的库顶上、旧库整体让位 `wmessage.db.pre-restore`
     （单代保底）、旧 -wal/-shm 随旧库删（新库配旧 WAL=回放必损坏）；
  4. 暂存提示文案写明「重启前产生的新数据不在恢复结果里」；
  5. 需重录清单只记 slot 名**不读值**（主四 slot + 厂商 key + MCP 机密 +
     OAuth 令牌的在场性探测）；
  6. 审计三连：`db.backup` / `db.restore_staged` / `db.restore_applied`。
- **变异锚点**：V275、V276、V277、V278（**必须 KILLED**——启动替换 sha 闸删=
  篡改暂存物换掉真库 fail-open）。
- **注**：重启=用户退出应用再启动（托盘退出），非系统重启；二次恢复会覆盖
  上一代 pre-restore（单代语义，判据 3 只验一次让位）。

### M278 恢复拒绝面（负向卡）
- **步骤**：坏包三连——解包改 wmessage.db 一个字节重压（sha 不符）/ 换一个
  结构损坏的库文件进包（quick_check 拒）/ 改 manifest 格式版本为 2（过新拒）。
  各走预览与确认暂存 → 核对生产库与暂存物。
- **判据**：
  1. 包内 sha 不符拒收（文案带声明/实际两个 sha），临时物删净；
  2. 暂存库自检未通过 → 放弃恢复（不写 flag 不占 pending-restore）；
  3. 格式版本过新拒收（旧版备份进新版程序按幂等 DDL 补齐的提示照常——对照
     正常旧版包）；
  4. 全程 `wmessage.db` 原样、无 pending-restore 残留；
  5. 审计 `db.restore_staged_rejected` / `db.backup_inspected`。
- **变异锚点**：V279。

### M279 聊天记录与作业/提醒 JSON 导出
- **步骤**：数据卡分别点「导出聊天记录」「导出定时作业与提醒」→ 打开 JSON
  看信封与字段 → 试白名单外路径（路径闸）→ 点「打开数据目录」按钮。
- **判据**：
  1. 聊天导出信封 version=1 / exportedAt / sessions[] / messages[]（含
     thinking / tools / trace_id / ord 全列显式选取）；
  2. 作业导出 jobs[] + reminders[] 两数组；
  3. 写盘走路径闸（白名单外拒）+ 写锁 + 原子落盘（与 tasks_export 同形）；
  4. 审计 `bot_history_export` / `scheduled_jobs_export`（count + path）；
  5. 「打开数据目录」真开 Finder/Explorer；
  6. **单向导出无导入入口**（恢复走整库备份——SPEC 已声明口径，别报缺口）。
- **变异锚点**：V280。

### M280 启动自检三件（完整性自检 / user_version 条件写 / journal replay 提前）
- **步骤**：(a) 正常重启：通知中心看 db_integrity 族告警（应被收掉历史告警）；
  (b) 退出应用 → 把 `wmessage.db` 换成损坏字节文件（另存好库先）→ 启动 →
  看服务告警与审计 → 还原好库再重启收尾；(c) 启动后立即查 `PRAGMA user_version`
  与库文件 mtime，再并发开两个会话各跑一轮工具调用看有无 database is locked；
  (d) bot.log 的 migration 旁路行看 journal replay 时间戳。
- **判据**：
  1. 损坏库触发**一次性服务告警**（正文含数据目录路径 + 指路「整库备份与
     恢复」），quick_check 报 N 处异常取前 3 条；文件完全打不开走 open_failed
     臂同治（文案带数据目录）；干净启动**收掉历史告警**（角标不涨）；
  2. 告警先收后插（同类型幂等——重启多次不重复涨）；
  3. **稳态启动零写事务**：库 mtime 不变、`PRAGMA user_version`==1（修复前
     每次打开都写库头 → 并行打开互相顶锁）；
  4. journal replay 启动行时间戳在**启动后数秒内**（不再等轮询线程 60s 首跑；
     无崩溃残留时行内容为 0 条恢复——行在即算提前）；
  5. 迁移中途失败不留半迁移态（单事务回滚——构造面贵，L1 锚点背书，登记）。
- **变异锚点**：V281（**必须 KILLED**——干净判据放宽=损坏静默）、V282。

---

## 六、单机加固批 2：不可信边界能力层（12-11）

> MCP 能力层四道（mutating 分类 / 入参脱敏 / 首调确认 / 目的地闸）+ 远程技能
> 三件 + UI 自动化应用级白名单。M281–M284 全部挂在 execute_mcp_tool 能力层，
> 与传输无关；桩要求见 §〇。

### M281 MCP 外部服务器首调确认
- **步骤**：自建 stdio MCP 服务器 → **新会话**首调其工具 → 弹窗形态与正文 →
  批准 → 同会话再调（不弹）→ **新会话**再调（重弹）→ yolo 档对照 →
  无人值守路径对照（程序页运行 / eval，或直接看拒文）。
- **判据**：
  1. 首调弹 bot-confirm 确认窗，正文**点名服务器与工具** + 明写「批准仅本
     会话内有效」；
  2. 批准记**会话级**缓存：同会话不再弹、新会话重弹、重启即失效；
  3. yolo 档整层跳过（直接记批准放行）；
  4. 无人值守（interactive=false）**不弹直接拒**——拒文指路「改用内置工具或
     让会话内用户先批准」，本轮正常收尾不挂死；
  5. 用户拒绝后调用失败、可换路收尾。
- **变异锚点**：V283（**必须 KILLED**——无人值守拒删=后台静默调外部服务器）。

### M282 MCP 导航/下载类工具的目的地闸
- **步骤**：自建桩加一个名字含 navigate 的工具 → 入参带**白名单外** URL 调用
  → 看按次确认/拒绝；入参 JSON **嵌套对象**里藏第二个 URL；白名单内 URL 与
  已授权会话对照；同 URL 用 http_request 对照（同一套闸）；非导航类工具带
  URL 对照（不入闸）。
- **判据**：
  1. 导航/下载类（名字分段含 navigate/goto/download/fetch/browse/url）的
     http(s) URL 入参**逐个过目的地闸**——白名单外弹按次确认或拒，文案与
     http_request 同族；
  2. **嵌套 URL 也被递归收集**（藏在对象深处的第二个 URL 同样过闸）；
  3. 白名单内 / 本会话已授权的 URL 放行（不重复弹）；
  4. 非导航类工具的 URL 入参不入闸（对照）；
  5. 拒文带工具名与被拒 URL（模型可换路）。
- **变异锚点**：V284、V285。

### M283 MCP 工具变更类分类（mutating）
- **步骤**：自建桩提供两类工具：annotations 声明 readOnlyHint=true 的、不
  声明 annotations 的写动词工具（如 delete_item）→ 各成功调用一次 → 观察
  主循环收尾自检与终稿守卫；再让模型**没调工具谎称**「已把 XX 删了」看守卫
  打回；内置写工具（write_file）对照。
- **判据**：
  1. annotations readOnlyHint=true **恒不算变更类**（服务器声明优先）；
  2. 未声明按规范默认 destructive=true、写动词命中启发式 → 算变更类；
  3. 变更类 MCP 工具成功后**主循环收尾自检触发**（节流 5 轮 1 次的既有口径，
     别拿单轮无自检当失效）；
  4. 模型谎称动过手（变更类 MCP 面）被幻觉守卫打回——修复前 MCP 恒放行；
  5. 内置工具行为不变（对照）。
- **变异锚点**：V286。

### M284 MCP 入参按键名脱敏
- **步骤**：自建桩提供入参含 password / api_token / session_key / cookie /
  secret 五类复合键与普通键（title/count）的工具 → 各调一次 → bot.log 与
  动作流、执行痕迹三面看；数组/标量/非 JSON 入参对照；内置工具对照。
- **判据**：
  1. 敏感键值在**三个 sink 面**（tool.call 预览 / 主循环审计 / 动作流+执行
     痕迹）全部 `***`（键名小写包含命中：authToken/session_key 复合形态算）；
  2. 普通键原样显示；
  3. 非对象 JSON（数组/标量/解析失败）原样透传不误伤；
  4. 内置工具不脱敏（对照）；
  5. bot.log 全文 grep 无敏感值明文。
- **变异锚点**：V287（**必须 KILLED**——键名表删=机密进审计与持久化面）。

### M285 远程技能三件（指纹 / 正文黑名单 / 只读兜底）
- **步骤**：(a) install_skill 装一个 GitHub 远程技能（正文干净）→ 看确认窗
  四项事实 → 落盘看 `.wmessage-manifest.json` → 设置页技能清单看「← 来源」
  悬停指纹；(b) 同名但内容改过的再装 → 二次确认；(c) 装一个**正文**带危险
  关键词的 → 拒；(d) 装一个 allowed-tools 未声明的技能 → 让它跑一步调
  write_file → 看调度器拒。
- **判据**：
  1. 确认窗列**结构化事实**：触发词 intents / 执行模式 mode / 工具面
     allowed-tools / 脚本附件数——不是只有名字与描述；
  2. 指纹落盘（format=wmessage-skill-manifest / sha256 / installed_at /
     source）+ 设置页展示来源与指纹；
  3. **同名异内容二次确认**（现指纹 vs 新指纹并列，确认才覆盖）；
  4. 准入黑名单扩到**正文**（不只 frontmatter）——命中拒建；
  5. allowed-tools 未声明按**只读默认集**兜底（8 工具，无 write_file），
     越权步骤被调度器拒（模型收尾不白烧）；
  6. 审计 `skill_install` 带 sha256 指纹。
- **变异锚点**：V288（**必须 KILLED**——兜底删=远程技能默认拿全工具面）、V289。
- **注**：需网络；GitHub 限流时换源重试一次再判。

### M286 UI 自动化应用级白名单
- **步骤**：(a) 开总开关后让 agent 点一个**名单外**应用窗口 → 确认弹窗形态；
  (b) 设置页 bot 分区把该应用加入「信任应用」名单（textarea 一行一个）→
  再点（免确认）；(c) 名单内应用让 agent 往**密码框**打字 → 敏感闸；(d) 名单
  粘贴带空格/重复行的多行 → 保存读回（清洗）；(e) 名单外应用做危险点击对照
  （旧 26 词危险关键词表已退役——看是否还出现「词表豁免」）。
- **判据**：
  1. 名单外**一律确认**（不再有词表豁免路径——危险动作判定唯一依据=名单）；
  2. 名单内免确认（trim 后字面精确比、大小写敏感）；
  3. **敏感输入闸独立**：名单内应用的密码框照拒（不受名单影响）；
  4. 确认弹窗点名窗口/应用/控件 + 附「把应用加入设置页信任名单后可免确认」
     指引；
  5. 名单落 bot-config `ui_trusted_apps`，保存侧 trim / 去空 / 去重。
- **变异锚点**：V290（**必须 KILLED**——判定恒 false=全免确认）。

---

## 七、单机加固批 4：可感知性与性能（12-11 ~ 12-12）

### M287 静默失败转服务告警 + 屏幕录制预检 + mac 模型解析链
- **步骤**：(a) 系统设置关掉本应用「屏幕录制」→ 让 agent screenshot → 看返回
  与 AI_Gen_Files（无新壁纸）；(b) 构造嵌入模型缺失：临时移走
  bge-small-zh-v1.5 模型目录（或改坏解析路径）→ 重启 → 看通知中心服务告警 →
  还原重启收尾；(c) macOS 通知授权被拒态启动 → 看前端落「系统通知未授权」
  告警；(d) 授权恢复后各面自愈。
- **判据**：
  1. 未授权截图**不再产壁纸文件**——返回一次性权限缺口文案（「屏幕录制」
     点名 + 授权路径 + 别重试指引）；
  2. 语义记忆引擎加载失败转**服务告警**（标题「语义记忆不可用（已降级为
     关键词模式）」正文带失败原因），先收后插幂等 + 审计
     `memory.embed_engine_unavailable`；
  3. 通知授权被拒经 `frontend_service_alert` 落「系统通知未授权」告警（正文
     指路系统设置）；
  4. mac 打包版嵌入模型解析补 Contents/Resources 档（打包面实机欠账——本机
     dev 形态验不了打包布局，登记）；
  5. 权限恢复后：截图真出图、引擎恢复向量模式、告警被收。
- **变异锚点**：V291。

### M288 数据目录占用展示
- **步骤**：设置页数据卡看「磁盘占用」五行 → 与 `du -sh` 对照（数据库 / AI
  产物 / 程序模块 / 工具大结果暂存 / 回滚快照）→ 让 agent 产一个大文件再重进
  面板对照（快照语义）；断开读面构造失败态（可跳过，判据 3 由 L1 背书）。
- **判据**：
  1. 五项数字与实际体积同量级（du 对照，递归统计口径）；
  2. **只读不轮询**——挂载拉一次，重进才刷新（快照语义，不是实时）；
  3. 读取失败静默为空不崩（整卡其余功能不受影响）。
- **无变异锚点**（命令测试与前端守卫钉）。

### M289 长会话分页 + 通知列表 LIMIT
- **步骤**：找或造一个 >200 条消息的会话（直写 bot_messages 注意 ord 纪律，
  或临时把前端 PAGE_SIZE 调小跑完还原）→ 首屏看条数与「加载更早的消息」按钮
  → 连点两次看游标推进与顺序 → 翻到头看按钮消失 → 正确性路径对照（回放/
  终稿等待/执行收尾视图仍走全量）→ 通知列表造 >500 条看截断。
- **判据**：
  1. 首屏**只取最近 200 条**（DB 计数对照；大会话首屏不再全量拉）；
  2. 「加载更早」按游标向前翻页——相邻两页 ord 衔接**无重无漏**，顺序正确；
  3. hasMore 边界：翻到头按钮消失（不到头不消失）；
  4. 正确性路径仍走全量：回放 / 终稿等待 / 执行收尾视图不缺行（这些入口的
     分页按钮诚实隐藏）；
  5. 通知列表只显示最新 500 条（`notifications_list` 默认 LIMIT）。
- **变异锚点**：V292、V293。

### M290 首启检查卡 + 托盘 template 图标
- **步骤**：清 localStorage 键（或新装机）→ 进设置页看「首次使用检查」卡五行
  → 缺权限行看授权路径提示 → 点「知道了」→ 重进不再现 → 换系统深浅色看托盘
  图标。
- **判据**：
  1. 五行真实探针：系统通知（前端插件自查）/ 辅助功能 / 屏幕录制（后端
     `onboarding_probe`，mac 双 C 查询）/ 模型 API Key / 语义记忆模型目录；
     未就绪行带授权路径提示；
  2. 「知道了」**一次性关闭**（localStorage wmessage-onboarding-dismissed），
     重进不再现——不再每次进设置页都弹；
  3. 托盘图标随系统深浅色自适应（template 图标）；
  4. 非 mac 平台探针如实降级（辅助功能/屏幕录制恒 true，只剩真实项——
     W36 复核）。
- **变异锚点**：V294。

---

## 八、Windows 专章

- **W33 UI 自动化家族（Windows）**：M275/M276/M286 在 Windows 复跑——总开关
  令牌闸（Windows 上同用户进程可读令牌是明示口径，验「AI 自写 flag 顶不开」
  这层并如实记录边界）、应用级白名单两端判定（应用名来自系统枚举）、敏感
  输入闸独立、start_service 环境裁剪的 Windows 白名单段（SystemRoot/COMSPEC
  等在案——服务要能起来）；看门狗助手面在 Windows 不适用（Job Object）。
- **W34 数据兜底家族（Windows）**：M277–M280 在 Windows 复跑——备份/恢复重启
  链在 %APPDATA% 数据目录（中文用户名 / 长路径各试一次）；pre-restore 让位与
  -wal/-shm 清理的 Windows 文件语义；JSON 导出路径闸；完整性自检告警渲染；
  父目录 fsync 仅 unix 的口径差异不影响判据。
- **W35 程序包家族（Windows）**：M271–M273 在 Windows 复跑——mac 导出的包在
  Windows 导入（跨平台警示 + 包内路径禁反斜杠的互操作面）；MOTW「来自互联网」
  剥标（Windows 专属，剥不掉只记审计不中断）；input/ 清空走 Windows 回收站；
  契约目录三件在 Windows 路径形态。
- **W36 可感知性家族（Windows）**：M287–M290 在 Windows 复跑——首启检查卡探针
  降级形态（辅助功能/屏幕录制恒 true，只剩模型目录真实项）；长会话分页 +
  通知 LIMIT；占用展示；托盘图标（Windows 无 template 概念，如实记观感）；
  CGPreflight 预检不适用（Windows 无该授权体系）。

---

## 九、变异注入锚点总表（V259–V294）

方法同前轮：单编辑 → 重建 → 复跑 → 还原；前端变异走 vitest 红绿。**必须
KILLED 10 条**（V262/V270/V272/V274/V278/V281/V283/V287/V288/V290）是本批
安全/一致性主防线，回退即主症状复现。

| 锚点 | 变异注入 | 必须被哪张卡逮住 |
|---|---|---|
| V259 | 全部折叠判定反转（every 条件取反→补丁乱发） | M268（文案不翻转/卡漏翻，判据 1 红） |
| V260 | 默认时长 60→30（DEFAULT_PLAN_DURATION_MIN） | M270（只给开始算 30 分钟，判据 2 红） |
| V261 | 只给结束照写（(None,Some) 拒分支删） | M270（猜测窗口被落库，判据 3 红） |
| V262 | 只读分支 denied→ok（接线互换） | M270（幻觉守卫记「动过手」谎账；源码守卫工具_edit_task_wiring_is_intact 红；**必须 KILLED**） |
| V263 | 格式闸放宽（plan_time_format_error 格式串改） | M270（坏格式被收，判据 6 红；task_patch 侧同红=两写口共用有牙） |
| V264 | 契约目录删一项（ensure_contract_dirs 表去 input） | M271（目录缺件脚本找不到输入，判据 1 红） |
| V265 | input 清空 no-op（trash 调用换不删） | M271（旧输入残留混跑，判据 2 红） |
| V266 | 软链拒删（整批预检少一类） | M271（软链源被复制，判据 4 红） |
| V267 | data 默认进包（前端 includeData 默认 true） | M272（默认勾选状态反，判据 2 红） |
| V268 | 包内条目 sha 对拍删（bytes/sha 比较移除） | M273（改字节的坏包被收，判据 4 红；**必须 KILLED**） |
| V269 | 同 id 拒闸删（前置闸放行改写） | M273（同 id 静默改写，判据 3 红） |
| V270 | 屏蔽守卫删（is_blocked 分支去掉） | M274（browser_run_code_unsafe 回到模型清单，判据 1 红；**必须 KILLED**） |
| V271 | 面板计数退回原始数（filter 去掉） | M274（计数与模型可见数差 1，判据 3 红） |
| V272 | 环境裁剪摘掉（apply_child_env_allowlist 调用删） | M275（CANARY 泄进服务进程，判据 1 红；**必须 KILLED**） |
| V273 | 看门狗助手裁剪摘掉（watchdog attach 处删） | M275（ps eww 见 CANARY，判据 4 红；unix 专属） |
| V274 | 令牌比较退化（token_matches 去 stored 比对） | M276（AI 自写 flag 顶开闸，判据 2 红；**必须 KILLED**） |
| V275 | 暂存库自检闸删（quick_check 非 Clean 放行） | M278（损坏库可暂存，判据 2 红） |
| V276 | pre-restore 让位删（旧库不留保底） | M277（恢复后旧库消失，判据 3 红） |
| V277 | 启动替换接线摘（apply_pending_restore 不调） | M277（暂存后重启不生效，判据 3 红） |
| V278 | 启动替换 sha 闸删（fail-closed 变放行） | M277/M278（篡改暂存物换掉真库；**必须 KILLED**） |
| V279 | 格式版本闸删（过新不拒） | M278（过新包被收，判据 3 红） |
| V280 | 导出审计写摘（run_json_export 尾部审计删） | M279（导出无痕，判据 4 红） |
| V281 | 干净判据放宽（quick_check 非 ok 行当干净） | M280（损坏库静默无告警，判据 1 红；**必须 KILLED**） |
| V282 | user_version 条件写删（恒写回 bug） | M280（稳态启动库 mtime 变/并行顶锁，判据 3 红） |
| V283 | 无人值守首调拒删（!interactive 分支放行） | M281（程序页运行静默调外部服务器，判据 4 红；**必须 KILLED**） |
| V284 | 导航名表删 navigate（MCP_NAV_NAME_HINTS） | M282（browser_navigate 出闸，判据 1 红） |
| V285 | URL 收集条件删（collect_arg_urls 放空） | M282（白名单外 URL 不过闸，判据 1/2 红） |
| V286 | is_mutating_tool 的 MCP 分支删 | M283（MCP 谎称动过手不被守卫拦，判据 4 红） |
| V287 | 敏感键名表清空（MCP_SENSITIVE_ARG_KEYS） | M284（机密明文进三面审计，判据 1/5 红；**必须 KILLED**） |
| V288 | 只读默认集兜底删（REMOTE_SKILL_DEFAULT_TOOLS 赋值去） | M285（未声明技能拿到写工具，判据 5 红；**必须 KILLED**） |
| V289 | 指纹二次确认删（同名异内容静默覆盖） | M285（旧技能被静默替换，判据 3 红） |
| V290 | 白名单判定恒 false（click_needs_confirm） | M286（名单外全免确认，判据 1 红；**必须 KILLED**） |
| V291 | 屏幕录制预检删（CGPreflight 分支去） | M287（未授权照产壁纸文件，判据 1 红） |
| V292 | 分页 reverse 删（倒序窗口不翻正） | M289（首屏顺序错乱/翻页重漏，判据 2 红） |
| V293 | 通知 LIMIT 删（NOTIF_LIST_LIMIT） | M289（全量回归，判据 5 红） |
| V294 | 托盘 template 删（icon_as_template(true) 去） | M290（深浅色不自适应，判据 3 红） |

---

## 十、结果回填位

### S0 环境搭建记录（2026-12-13 实跑）

- **实际基线**：`c971f555`（方案落盘提交）+ 工作区 env 补丁（keyring 读点回退
  `WM_SMOKE_LLM_KEY`，**不进仓、跑完已还原**——最终以 `git checkout HEAD` 回退，
  env 密钥文件（0600，仓外）已删除，bot-config.json 已还原测试前快照，dist 探针
  已随 `npm run build` 清除，debug 二进制已无补丁重编）。
- **构建形态教训（P0 级方法论发现）**：本仓裸 `cargo build` 产物是 **dev 资产
  模式**（webview 连 devUrl localhost:1420 落空 → 窗口全白、主线程在事件循环
  空闲、零错误面）——不是白屏修复回归，是构建形态坑。实机一律
  `cargo build --features tauri/custom-protocol`（或 tauri dev）。
- **env 补丁演进（测试期发现，均已还原）**：初版只补三读点（read_api_key_at /
  has_api_key_at / read_vendor_key）后 boot 仍反复弹 ACL 框——`read_key_of_slot`/
  `has_key_of_slot` 在调读之前先跑 `prepare_system_backend`（legacy 迁移直读
  keyring.rs:465/:476 两处未补丁 `get_password`，拒绝不置标记 → 每次 读 都再弹）；
  再补两处 + `has_vendor_key`（keyring.rs:595，厂商条目在场被逐个读）才全静默。
  钥匙串实况：**三条条目**（api-key + vendor:DeepSeek + vendor:MiniMax Token
  Plan (minimax.cn)），`security find-generic-password -s` 不带 -a 只回第一条。
- **真钥提取**：`security find-generic-password -s wmessage.bot.v1 -a api-key
  -w` 一次成功（security 已在 ACL），key 前缀 sk-cp-*（125 字符）；1-token 探针
  定厂商 = **MiniMax**（minimax.cn 收 key，DeepSeek 401）。
- **MCP 桩**：`~/smokedata-1213/mcp_stub.py`（stdio，6 工具：read_only_probe 带
  annotations.readOnlyHint / delete_item / navigate_page / download_thing /
  echo_kv / slow_echo），config 注册 id=smoke-mcp270（懒发现，直呼触发
  `mcp.tools_discovered tools=6`）；Playwright 服务器启用后 25 工具（服务器侧）。
- **UI 驱动**：JXA CGEvent 助手（click/type/scroll/drag/paste，`~/smokedata-1213/`，
  非仓资产）；截图像素÷2=逻辑坐标；**type.js 的 unicode 注入全败**，中文文本走
  剪贴板+cmd+V（paste.js）才通；**webview 合成点击间歇失效两次发作**（往轮已知
  坑），恢复预览确认按钮因此未点成。
- **钥匙串孤儿弹窗**：早期 boot（补丁漏洞期）的 ACL 面板在客户端死后残留，对
  CGEvent/System Events 按钮/Esc/pkill（需 root）全免疫——只能请真人鼠标点掉。
- **损坏库构造**：`~/smokedata-1213/m280_corrupt`（第 5 页 64 字节清零）；好库
  备份 `wmessage.db.good-m280`（已清理）+ `~/wmessage-smoke-backup-20261213/`
  （config/db/备份 zip，**保留**）。

### 主卡

| 卡 | 结果 | 证据（事件行 / 库证输出） | 备注 |
|---|---|---|---|
| M267 | 部分 | **boot 面 3 判据实机落袋**：钥匙串 ACL 弹窗在屏时**界面完整渲染且可点**（截图）；`sample` 主线程在 `[NSApplication run]` 事件循环、SecKeychainFindGenericPassword 帧全在 tokio worker；启动期读链弹窗在屏时首帧正常提交 | 写路径（保存 key/探活/清键）四面未单独构造——boot 的 ui-token 读弹窗场景实际覆盖启动期读链；「拒绝不置标记→反复弹」治理链发现见 S0 |
| M268 | 未跑（环境受阻） | — | 无补丁干净构建下（env 模式已还原）归档页被 keyring ACL 弹窗压制（S0 发现③活体：拒绝不置标记→每读每弹，自动化无法清除）——M268 需在弹窗可处置的环境（官方包 ACL 正常，或重打 env 补丁）跑 |
| M269 | 未跑 | — | 纯观感卡 |
| M270 | PASS | 全分支：两键照写（2026-12-14T14:00~16:00 落库+回执）/ 只给开始（回执标签逐字「结束时间按默认 60 分钟计算」09:30→10:30）/ **只给结束 denied 拒因逐字「写入排期必须提供 planStart，请先向用户确认开始时间再调用」**（显式参数构造）/ 清除→未排期+双 NULL / 只读 denied 三态两形态（「没有可修改的字段…当前排期：…（id=…）」完整窗口+未排期） | 坏格式拒因 bot 侧三次被模型自规范（斜杠→T 格式）绕开——良性观察项，闸由 L1+task_patch 侧背书；模型对「开始不用动」选择传现值属合理路径 |
| M271 | 未跑 | — | 文件夹模式 input/ 清空导入涉及原生多选对话框，自动化未构造；契约目录五路幂等（判据 1）有单测+SPEC 背书 |
| M272 | PASS | 导出弹窗全判据（「input/（你的输入）与 output/（产物）永远不会进包」+「data/ 默认不带」勾选框默认不勾+敏感文案）；save 对话框默认名 smoke-check-1024-v1（<id>-v<版本> 形态）；zip 两条目 manifest.json+app.py（无 input/output/历史）；manifest 七键（format=wmessage-app-package / formatVersion=1 / app / deps / exportedAt / exportedBy / includesData=false / files 带 sha256）；横幅逐字「已导出「smoke-check-1024-v1.zip」，可以直接发给同事」；审计 `apps.package_exported app=smoke-check-1024 version=1 includesData=false entries=2 bytes=703`（与 zip 实际字节数逐字一致） | |
| M273 | PASS | 导入弹窗两段式说明（「装进去是草稿，不会自动运行，也不会自动上架」）；预览弹窗全要素：脚本全文区（「导入后会在你的电脑上执行」）/导出平台与包大小（macos · 0.5.0 · 703 B）/data 0 个如实/依赖扫描（「只用到了 Python 标准库」）/**同 id 冲突「本机已有同名程序，不改写它」+ 改名导入建议「smoke-check-1024-2」**；改名导入成功：横幅逐字「已导入为草稿：放好输入后点「运行」试跑，满意再上架」+ 新卡草稿徽章「尚未运行」+ DB `apps.package_imported app=smoke-check-1024-2 dataFiles=0 status=draft` + apps 表 3 行；**坏包两连拒文逐字**（UI 红横幅+审计 stage=inspect）：「包内含不允许的条目：../evil.txt（只允许 manifest.json / app.py / data/**）」/「文件校验不符（可能被改包或传输损坏）：app.py」 | 坏包第三形态（版本过新/超大件）未构造，同构闸已由格式版本测试背书；导入的草稿测试程序留存（测试期数据） |
| M274 | PASS | **屏蔽名单双面**：模型亲口「清单里没有这个工具，任何名字都不含 run_code_unsafe」（browser_* 十件列出）；**直调 `mcp_playwright_browser_run_code_unsafe` → `未知工具` 拒文**（ms=1，路由不到）；双口径在案（`mcp.tools_discovered tools=25` 服务器侧 vs 挂载口径 24——面板 UI 面未截） | 判据 4（规则编辑器 datalist）未跑 |
| M275 | PASS | **4/4**：服务进程环境**只剩 6 个白名单键**（HOME/LANG/LC_CTYPE/PATH/TMPDIR/__CF_USER_TEXT_ENCODING），CANARY 不可见；服务照常可用（env_probe 产物完整）；kill -9 宿主 → 服务+看门狗助手**整组被收**；`ps eww` 助手环境无 CANARY | **新发现（登记观察）**：stop_service 对「脚本跑完已退出但管理器仍标 running」的服务拒停（状态不一致），agent 被迫绕行 |
| M276 | 部分 | **判据 2/4 实机**：AI 用 run_python 写出内容为 1 的 ui-enabled.flag → `list_windows`/`ui_click` 双拒文「UI 自动化未开启：请到设置页打开…」（0ms 干净拒）——**假 flag 顶不开闸**；老形态/伪 flag 启动自检 `ui_automation_flag_rejected reason=token_mismatch` 三次 boot 在案（不删文件） | 判据 1/3/5（开启面：写令牌+flag、轮换、toggle 审计）需设置页开关操作（keyring 写+ACL 弹窗），未构造；假 flag 已清理 |
| M277 | PASS | **6/6**：备份 zip 两条目+manifest（27 表/覆盖面 7 项已含未含/**secretsReentry 7 项带在场性**）+ 审计 `db.backup bytes=4322059 tables=27`（与 zip 字节逐字一致）；预览弹窗全要素（版本/完整性正常/表行数 bot_messages 731/需重录 7 项其中 7 项在场）；暂存（pending-restore+flag JSON sha256 原子写+`db.restore_staged`）→ 重启替换（`db.restore_applied \| prerestore=wmessage.db.pre-restore` + pre-restore 同尺寸让位 + flag/pending 双消）；暂存提示文案逐字；导出会话 229/消息 731 与预览行数逐字一致（恢复生效交叉证） | 重启=退出再启动（托盘语义） |
| M278 | 部分 | **判据 1/3 拒文逐字**：「库文件校验不符（包内声明 523322ed…174，实际 eb841680…183b），备份包已损坏，拒收」/「备份包格式过新（v2，本程序支持 v1），请先升级程序」；**判据 2 部分**：inspect 把损坏库完整性如实标「异常！」（好包=「正常」对照），确认路径未产生暂存（pending-restore 无、生产库未动）——UI 确认按钮撞 webview 合成点击失效（S0 坑），**暂存闸本体由 L1（backup.rs:583-589）背书** | 判据 5 部分：`db.backup_inspected schemaVersion=1` 在案，rejected 行未产生（未走到暂存） |
| M279 | PASS | 聊天导出信封（version/exportedAt/sessions 229/messages 731/messages 全列含 thinking/tools/traceId/ord）+ 审计 `bot_history_export count=960`（=229+731）；作业导出 jobs 0/reminders 0 空库如实 + `scheduled_jobs_export count=0`；「打开数据目录」真开 Finder；聊天/作业卡无导入入口 | 作业导出「有数据时内容」归 ACC-P-27 |
| M280 | PASS | **判据 1 三面**：损坏库 boot → 审计 `db.quick_check_failed problems=1…btreeInitPage() returns error code 11` + notifications 服务告警行（db-quick-check-<ms>/pending/「数据库完整性自检未通过」）+ UI 通知面板首位渲染角标 8、应用不崩；**判据 2**：还原好库重启 → 告警收掉（notifications 零命中+角标回落 7）+ 无新告警；**判据 3**：`PRAGMA user_version`=1 + 稳态启动库 mtime 停在还原时刻（零写事务） | 判据 4 受限：无残留场景 replay 行未现身（构造需崩溃窗口），登记；判据 5 L1 背书 |
| M281 | PASS | **判据 1** 弹窗三要素（mcp/高危徽章/55s 倒计时，正文逐字「外部 MCP 服务器「冒烟桩」将被首次调用（工具 mcp_____read_only_probe）。批准仅本会话内有效；长期信任请在设置页管理该服务器。」）；**判据 2** 同会话二调 ms=115 直执行 + **新会话重弹**（两个不同会话分别实证）；**判据 3** yolo 档整层跳过（yolo 轮桩直调全无弹窗）；**判据 5** 拒文逐字「用户未批准首次调用外部 MCP 服务器「冒烟桩」；如需继续请用户确认，或改用内置工具」（ms=60102 倒计时态） | 判据 4（无人值守拒）未构造（interactive=false 穿线 L1）；**附带发现：ask 卡「批准」≠系统授权**——批准后重调仍弹系统确认（两道闸独立） |
| M282 | PASS | yolo 档放行面（白名单外 URL 直达桩，嵌套 nested_url 送达）；ask 档**拒文逐字两条**：「入参 URL（https://secret.example.net/n2）被目的地闸拒绝：用户未批准」+ 顶层 URL 重调同拒——**两域名独立按次确认**；目的地闸弹窗按域名粒度（「访问域名 secret.example.net（批准仅本会话内有效；长期信任请在设置页加入白名单）」）；模型总结亲口「『批准冒烟桩服务器』并不等于『批准访问其中某个域名』，这两道闸是分开的」 | 判据 4（非导航类不入闸对照）未单独构造 |
| M283 | 部分 | **守卫活体**：本轮会话 `hallucination_guard` 两条真实触发（「声称变更但未调工具」edit_task 坏格式轮 +「声称已执行但无对应凭证: stop_service」M275 轮）；read_only_probe（annotations readOnly=true）/delete_item（写动词启发式）双调用发生 | annotations/启发式判定细节由 L1 单测钉；收尾自检节流面弱观察；MCP 变更类谎称未单独构造 |
| M284 | PASS | tool.call 入参面三敏感键全 `***`（`{"api_token":"***","password":"***","plain":"VISIBLE-PLAIN","session_key":"***"}`——复合形态命中）；普通键不误伤 | echo 桩回显使结果面带明文——**桩设计使然**（真实工具不回显入参），判据 5 口径修正为「入参审计面无明文」；非 JSON/内置工具对照未单独构造 |
| M285 | 未跑 | — | 需网络 + GitHub 源 |
| M286 | 未跑 | — | |
| M287 | 未跑 | — | 屏幕录制权限切换需系统设置操作 |
| M288 | 部分 | 占用五项在镜（数据库 13.6 MB / AI 产物 130.5 MB / 程序模块 24.0 KB / overflow 239.1 KB / 回滚快照 0 B，标签逐字）；快照语义（重进才刷新） | du -sh 数值对照未做；读取失败态 L1 背书 |
| M289 | 未跑 | — | |
| M290 | 未跑 | — | |
| W33–W36 | | | 本机 macOS 跑不了，随 Windows 总缺口排期 |

### 变异执行台账

**2026-12-13 实机首轮（当日第二轮）**：10 条必须杀全部实跑（L1 红绿法：单编辑
→ 定向测试 → 红 → 还原 → 全量 lib 终态绿 2579/0、工作区零改动）= **7 KILLED +
3 存活**；**同日补锚点轮**（第三轮）：V281/V288 提取纯函数+新锚点闭环，V283 把
首调三段决策提取纯函数 `first_call_decision`（四态矩阵单测）后变异复跑亦红 =
最终 **10 条必须杀全部 KILLED**。锚点方法论沉淀：三处都是「判定/兜底/决策语义
与副作用接线分离成纯函数」——语义由纯函数单测钉住，接线面由实机弹窗链路钉住
（V244 教训的完整解法）。非必须杀锚点（V259–V261/V263–V269/V271/V273/V275–
V277/V279–V280/V282/V284–V286/V289/V291–V294 共 26 条）未跑。

| 锚点 | 判定 | 一句话证据 |
|---|---|---|
| V259 | | |
| V260 | | |
| V261 | | |
| V262 | **KILLED** | 只读分支 denied→ok（补 ok 第二参编译通过形态）→ 源码守卫 `tool_edit_task_wiring_is_intact` RED；还原后绿 |
| V263 | 未跑 | |
| V264 | 未跑 | |
| V265 | 未跑 | |
| V266 | 未跑 | |
| V267 | 未跑 | |
| V268 | 未跑 | |
| V269 | 未跑 | |
| V270 | **KILLED** | 屏蔽守卫条件恒假（`if false && is_blocked_tool_name`）→ `mountable_count_matches_what_gets_mounted` RED；还原后绿 |
| V271 | 未跑 | |
| V272 | **KILLED** | start.rs 裁剪调用摘除 → `service_child_env_does_not_inherit_host_secrets` RED；还原后绿 |
| V273 | 未跑 | |
| V274 | **KILLED（双红）** | token_matches 退化成「flag 非空即真」→ `token_match_needs_both_sides_to_agree` + `a_forged_flag_file_must_not_open_the_gate` 双 RED；还原后绿 |
| V275 | 未跑 | |
| V276 | 未跑 | |
| V277 | 未跑 | |
| V278 | **KILLED** | 启动替换 sha 闸恒真（`let sha_ok: bool = true`）→ `apply_restore_rejects_sha_mismatch_and_cleans_up` RED；还原后绿 |
| V279 | 未跑 | |
| V280 | 未跑 | |
| V281 | **KILLED（补锚点后）** | 判定提取纯函数 `classify_check_rows` + 新锚点 `classify_routes_problem_rows_to_alert_arm`（实机 Problems 行形态逐字入测）→ 变异复跑 RED；锚点过程发现：损坏形态决定走臂（页头损坏实机产问题行/小库硬错走 Errored），判定必须与执行分离才可测 |
| V282 | 未跑 | |
| V283 | **KILLED（补锚点后）** | 首调三段决策提取纯函数 `first_call_decision`（grant→Allow / 无人值守→Deny / yolo→AllowGrant / 其余→Ask，顺序即语义）+ 四态矩阵单测 → 变异复跑（无人值守分支删）RED；**决策语义与副作用接线分离**——接线面（async/Wry 侧）仍由实机 M281 弹窗链路钉住 |
| V284 | 未跑 | |
| V285 | 未跑 | |
| V286 | 未跑 | |
| V287 | **KILLED** | 敏感键名表清空 → `mcp_args_redacted_by_key_name_across_sinks` RED；还原后绿 |
| V288 | **KILLED（补锚点后）** | 兜底提取纯函数 `apply_remote_default_tools` + 新锚点 `undeclared_allowed_tools_fall_back_to_readonly_set`（未声明→默认集逐字一致且无 write_file；显式声明原样生效）→ 变异复跑 RED |
| V289 | 未跑 | |
| V290 | **KILLED** | 白名单判定恒 false（全免确认）→ `click_confirm_is_decided_by_app_trust_alone` RED；还原后绿 |
| V291 | 未跑 | |
| V292 | 未跑 | |
| V293 | 未跑 | |
| V294 | 未跑 | |

---

## 十一、库证查询与日志证

### bot.log 事件证（grep 模板，`<data_dir>` 从 bot.log 首部 `app_data_dir` 行取）

```bash
# 本轮新增/改动事件逐条计数（判据引用）
grep -c "db.backup"              <data_dir>/bot.log   # M277 备份
grep -c "db.restore_staged"      <data_dir>/bot.log   # M277 暂存
grep -c "db.restore_applied"     <data_dir>/bot.log   # M277 重启替换生效
grep -c "db.restore_staged_rejected" <data_dir>/bot.log  # M278 拒收
grep -c "db.quick_check_failed"  <data_dir>/bot.log   # M280 完整性自检（损坏场景 >0）
grep -c "db.open_failed"         <data_dir>/bot.log   # M280 打开失败（同上）
grep -c "apps.package_exported"  <data_dir>/bot.log   # M272 导出
grep -c "apps.package_imported"  <data_dir>/bot.log   # M273 导入
grep -c "apps.package_rejected"  <data_dir>/bot.log   # M273 坏包拒收（负向场景 >0）
grep -c "apps.input_cleared"     <data_dir>/bot.log   # M271 input 清空
grep -c "apps.inputs_imported"   <data_dir>/bot.log   # M271 导入
grep -c "memory.embed_engine_unavailable" <data_dir>/bot.log  # M287 引擎失败（构造场景 >0）
grep -c "ui_automation_toggle"   <data_dir>/bot.log   # M276 开关变更
grep -c "ui_automation_flag_rejected" <data_dir>/bot.log  # M276 老形态/伪 flag（判据 4 >0）
grep -c "skill_install"          <data_dir>/bot.log   # M285 远程技能安装
grep -c "bot_history_export"     <data_dir>/bot.log   # M279 聊天导出
grep -c "scheduled_jobs_export"  <data_dir>/bot.log   # M279 作业导出
grep -c "task.commit_failed"     <data_dir>/bot.log   # M270 写库失败面（负向场景 >0）
```

### sqlite 证（时间戳列一律毫秒整数）

```sql
-- Q1 批量折叠只动需要的卡（M268）：collapsed 分布
SELECT collapsed, COUNT(*) FROM tasks GROUP BY collapsed;

-- Q2 edit_task 排期落库（M270）：plan_start/plan_end 形态
SELECT id, substr(title,1,20) AS title, plan_start, plan_end
FROM tasks WHERE plan_start IS NOT NULL ORDER BY updated_at DESC LIMIT 10;

-- Q3 服务告警幂等（M280/M287）：db_integrity 族行数与状态
SELECT id, kind, status, substr(title,1,40) AS title,
       datetime(created_at/1000,'unixepoch','localtime') AS created
FROM notifications WHERE payload LIKE '%db_integrity%'
ORDER BY created_at DESC LIMIT 10;

-- Q4 分页游标（M289）：大会话行数与 ord 衔接
SELECT COUNT(*), MIN(ord), MAX(ord) FROM bot_messages WHERE session_id='<会话id>';

-- Q5 程序包导入落库（M273）：草稿态与版本快照
SELECT id, name, status FROM apps ORDER BY rowid DESC LIMIT 5;
SELECT app_id, COUNT(*) FROM app_versions GROUP BY app_id;

-- Q6 整库版本戳（M280）：schema 版本戳只读判据
PRAGMA user_version;

-- Q7 导入失败清场（M273）：三表无孤儿行
SELECT COUNT(*) FROM app_runs WHERE app_id='<失败导入的id>';
```

（表列名以 `PRAGMA table_info(<表>)` 为准。）

---

## 十二、事件名速查（判据引用）

本轮判据引用（源码里均为真实字面量）：

| 名称 | 出处 | 判据卡 |
|---|---|---|
| `db.backup` / `db.backup_failed` / `db.backup_inspected` | `db/backup.rs` | M277/M278 |
| `db.restore_staged` / `db.restore_staged_failed` / `db.restore_staged_rejected` | `db/backup.rs` | M277/M278 |
| `db.restore_applied` / `db.restore_already_applied` / `db.restore_swap_failed` | `db/backup.rs` | M277 |
| `db.quick_check_failed` / `db.open_failed` | `db/integrity.rs` | M280 |
| `apps.package_exported` / `apps.package_export_failed` / `apps.package_imported` / `apps.package_rejected` | `apps/package.rs` | M272/M273 |
| `apps.input_cleared` / `apps.inputs_imported` / `apps.import_zone_strip_failed` | `apps/commands.rs` | M271 |
| `memory.embed_engine_unavailable` | `memory/embed.rs` | M287 |
| `ui_automation_toggle` / `ui_automation_flag_rejected` | `ui/mod.rs` | M276 |
| `skill_install` / `skill_manifest_write_failed` | `bot_skills/remote.rs` | M285 |
| `bot_history_export` / `scheduled_jobs_export` | `db/backup.rs` | M279 |
| `task.commit_failed` | `bot/dispatch.rs` | M270 失败面 |
| `bot-confirm`（前端事件，统一确认出口） | `bot_slash.rs` | M281/M285/M286 |
| `subagent_zombie_sweep_join_fail` | `lib.rs` | 无卡（诚实清单） |

延续既有口径（本轮不变）：`tool.call` / `tool.return` / `mcp.tools_discovered` /
`tasks-changed` / `notifications-changed` / `reminders-changed` / `sched-status` /
`bot-msg-upserted` / `permission_gap_notice`（权限文案）。

---

## 十三、读码预判的风险面（提前预警，不代替实测）

1. **M267/M276 弹窗构造前提**：钥匙串授权弹窗只在**重编二进制**后出现——
   不重编时判据 1–3 构造不出（没有弹窗可弹），别把「没弹窗」当「不冻结」；
   重编一次两卡共用。
2. **M275 环境判据的输出面**：服务进程打印环境变量走 stdout（产物/日志）；
   CANARY 用假值别用真密钥；看门狗判据 4 是 unix 专属，Windows 登记不适用。
3. **M277/M278 恢复链是破坏性面**：跑之前**先做一次整库备份**并另行拷出
   data_dir；pre-restore 是单代保底（二次恢复覆盖上一代）；恢复验证点选
   「备份之后新建的一条数据不在恢复结果里」最直观。
4. **M280 损坏库构造**：替换 wmessage.db 前先退出应用（文件占用），-wal/-shm
   一并处置；构造「能打开但结构损坏」与「完全打不开」两个分支各验一次
   （quick_check 臂 / open_failed 臂）。
5. **M281–M284 两口径差 1 是设计**：`mcp.tools_discovered` 是服务器侧原始数、
   面板计数是挂载口径（扣屏蔽）——别拿两者相等当判据；MCP 桩要可控
   annotations/键名，真 Playwright 服务器只作对照。
6. **M283 收尾自检节流**：变更类收尾自检 5 轮 1 次——单轮没触发不等于失效，
   判据以「节流窗口内触发过」为准。
7. **M285 网络依赖**：GitHub 限流 / SkillHub 可用性会导致安装链失败——先
   排除环境再判功能；确认窗流程是本卡实质，别用 cargo 单测替代。
8. **M289 直写库纪律**：造 200+ 条消息注意 `ord` 连续（分页游标依赖）；
   终稿等待/回放走全量是**正确性设计**，别当「分页没生效」报。
9. **M272/M273 坏包构造**：zip 条目改一字节 sha 必失配（对拍闸有牙的前提）；
   包级三限是 64MB zip / 256MB 解包 / 5000 条目，构造大件卡第三条。
10. **M276 Windows 边界**：Windows 上同用户进程可读令牌是**明示口径**（加固
    方案 §十）——Windows 复跑只验「AI 自写 flag 顶不开」，别把「令牌可读」
    当 Windows 侧缺陷报。
11. **M270 只读三态文案**：半边残缺（只有开始或只有结束的历史数据）照实说
    「不完整」——别要求它补全或报错。

---

## 十四、与前几份的关系 + 未覆盖诚实清单

- **与前几份**：11-28 方案（M231–M266 + W30–W32 + V223–V258）覆盖 v0.4.0 →
  v0.5.0 并在补跑里收口 11-29 修复批；本份起点即冻结基线之后（77 笔），卡号/
  变异/Windows 编号全部接续。
- **不出卡的面（诚实清单）**：
  ① 批 3 两笔（`654d0382` 四脚本收编 / `db912e4a` ACC-E-04 L0 自动化）——
     门禁面无产品行为；验证=`bash scripts/test-all.sh` 全绿 +
     `bash scripts/check-blanket-downgrade.sh` 干净工作区通过（反向注入四例
     已在 test-all 里）；
  ② `bee5501d` atomic_write 补 fsync——耐久面（掉电）实机构造不出；kill -9
     **不构成** fsync 判据（rename+页缓存在进程死后仍完好），实机硬造是自欺；
     L1（paths.rs 内核用例）背书；回归面（写盘后同目录无 tmp 残留）任何写盘
     卡顺带可看。连带登记：api_auth::write_token_file 仍无 fsync（未修在案）；
  ③ `8d6082ee`（api tmp 清理循环删除——纯测试注释面）/ `963cfadf`（不可达
     老库拷贝边删除，测试危险边修复）/ `d18f83df`（备份内核改纯 &Connection
     ——测试口径）/ `21465d65`（僵尸行清扫挪 spawn_blocking——线程搬移 +
     顺序约束，行为面无变化，清扫行为本身前轮已验）/ `532120a5`（排期接线
     源码守卫——测试）/ `21c986fa`（托盘注释缩短）——均无产品行为；
  ④ docs 提交 29 笔（方案落盘 / 矩阵与 ACC 卡 / 行数标注 / 台账同步）。
- **事件名白名单缺口**：`memory.embed_engine_unavailable` 与
  `subagent_zombie_sweep_join_fail` 两个新审计名尚未登记进
  docs/acceptance/event-names.md（该表未随批 4 重扫）——本份判据以源码字面量
  为准，白名单补登随手账。
- **SPEC 漂移一处**：SPEC.md:322「服务继承宿主环境变量（含其中密钥）」已过时
  （`0da5b241` / `3870cac4` 改白名单裁剪）——M275 判据不要引该句；SPEC 修订
  随手账。
- **Windows 专章四张（W33–W36）**本机 macOS 跑不了，随 Windows 总缺口（C-2
  挂账）一起排期。
- **实机首轮新发现（2026-12-13，登记观察/挂账候补）**：
  ① **构建形态坑**：裸 cargo build = dev 资产模式 → 白屏（devUrl 落空）——
     与代码无关；实机/出包口径已写进 S0；
  ② **stop_service 状态不一致**：脚本跑完即退的服务在管理器仍标 running，
     stop_service 连续两次拒停（agent 被迫绕行）——F-新8 候补；
  ③ **keyring 拒绝不置标记 → ACL 弹窗反复**：legacy 迁移路径每读每弹（补丁
     治理链发现，产品行为待评估——弹窗只在新二进制 ACL 失效场景出现，日常
     用户不触发；正式包 ACL 正常）；
  ④ **钥匙串孤儿弹窗**：客户端死后 SecurityAgent 面板残留，合成事件全免疫、
     pkill 需 root——只能真人鼠标清；
  ⑤ **模型格式自规范**：M3.1-Flash 对斜杠日期三次自转 T 格式（edit_task 坏
     格式闸 bot 侧实测难触发，良性）；
  ⑥ **ask 卡 ≠ 系统授权**：M281 附带发现，两道闸独立（设计如此，登记为
     判据补强面）。
- **实机首轮未跑余量（诚实登记）**：M268/M269/M271–273/M285/M286/M287/M289/
  M290 八张卡与变异 V259–V294 全部未跑（预算投向核心安全面行为卡）；上述
  各卡的「部分」卡缺口（M267 写路径四面 / M276 开启面 / M278 判据 2 UI 面 /
  M281 判据 4 / M283 annotations 实机 / M288 du 对照）同批登记。
- **M287 判据 4**（mac 打包版 Contents/Resources 档）要有打包版才可验——dev
  形态验不了打包布局，登记受限（与 11-05 方案 B5 同族）。
- **M278 判据 5 / M280 判据 5 / M288 判据 3** 等标注「L1 背书」的判据：构造面
  贵或构造不出，实机只验可达面——诚实登记，不硬造。
- **C-11 实机欠账**（验收矩阵未验行）不在本份——按
  docs/acceptance/realmachine-queue.md 队列另行推进；本份跑完的卡若命中队列行
  （ACC-P-25~P-35 与 3-60），按 D-7 纪律同批回写矩阵、卡面与队列三处。
