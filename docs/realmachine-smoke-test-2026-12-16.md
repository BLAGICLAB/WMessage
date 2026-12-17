# 实机冒烟测试方案：v0.6.0 冻结基线后全部改动（草稿上架 / 程序库→三栏工作台 / 运行方式 v2 / 声明式 UI 会话 / 聊天 apps_invoke 与程序型定时 / PiP 画中画）

> **执行状态**：**已跑（2026-12-17，macOS arm64；含 M292 补跑与 32 条非必须杀变异补跑）**
> ——21 张主卡 21 PASS（M292 空程序库空态与手工「上架程序」弹窗已补跑实机点验）；
> 变异台账 42 条全 KILLED（10 条必须 KILLED + 32 条非必须杀补跑，V297 补回归用例
> 后红）；首跑发现并修复 F-1（超时/失败后右栏运行记录不自动刷新，提交 `4994e51b`，
> 含回归测试）；W37–W40 未跑（Windows 专章，随 Windows 总缺口挂账）。逐条判定以
> §十 为准。
>
> **覆盖范围**：v0.6.0（`3c10b337` 冻结基线，2026-12-14 09:50）→ 本方案落盘点
> HEAD（`df27c864`，2026-12-16 08:49）的全部 **6 笔提交**，分六组：
>
> ① **草稿卡「上架」按钮**（12-15，`8e8cf5b9`）：试跑满意后用户自己点，软确认
> （尚无成功运行记录时确认框提示但不拦）；`apps_publish` 只把草稿改启用并写
> `enabled_at`/`updated_at`，不产生版本快照，已归档拒绝（先恢复成草稿），已启用
> 幂等。
>
> ② **程序工作台改造批 0**（12-15，`4d817e58`）：程序页从卡片墙改为「程序库 →
> 三栏工作台」（左输入区 / 中结果画布 / 右「运行记录 / 版本」页签栏）；卡片主操作
> 收敛为「打开」（草稿另有「上架」），导出/归档/打开产物收图标键；表单字段收集
> 迁进工作台左侧（必填拦截 / number 校验 / 空可选不写入）；结果画布只展示本次
> 窗口内真实结果（状态/耗时/摘要/resultJson 除 summary 键值表/截断提示/stdout·
> stderr 折叠/打开产物目录）；历史运行只展示记录字段不回放全文。
>
> ③ **程序运行方式 v2 批 1**（12-15，`89038d8d`）：manifest 增 `runtime`
> （`batch` 缺省 / `session`），迁移补 `apps`/`app_runs`/`app_versions` 三列
> （老行读 batch）；`runtime` 随版本快照并随回滚恢复、`timeoutSecs` 仍不进快照；
> 程序包导出带 runtime、老包缺省 batch、非法 runtime 拒收；`session` 程序
> `apps_run` 走 `apps/session.rs` 常驻进程 NDJSON 协议 v1（init/ready/ui/action/
> done/error；单行 >64KB 终止、连续 3 行非法 JSON 终止、ui 累计 >256KB 终止、
> ready 校验 protocol=1、提前退出记失败）。
>
> ④ **程序工作台改造批 2**（12-15，`e32ed36d`）：声明式 UI 渲染器（8 节点白名单
> text/input/button/card/table/list/progress/file；未知节点降级为文本提示）；
> 会话 `action` 回传通道（`apps_session_action` 只转发当前 UI 声明过的动作，名
> ≤64 字符、整行 ≤64KB）与 `apps_session_cancel`；`file.path` 只允许本次
> `output/<runId>/` 内相对路径，越界节点替换为拒绝提示并记审计
> `apps.session_ui_rejected`；`apps_session_open_file` 二次校验后调系统打开器。
>
> ⑤ **程序工作台改造批 3**（12-16，`e27f6c11`）：聊天工具 `apps_invoke`（内置
> 工具 69→70，进 apps 休眠组 3→4 工具；只跑一次性 batch 程序，归档/会话程序/
> Python 开关关均拒）+ 聊天内嵌结果卡（`app-result` 随 `bot-tool-done` 的 `card`
> 字段落回合记录并在气泡内渲染，不落绝对路径）+ 程序型定时作业（`scheduled_jobs`
> 补 kind/app_id/app_params 三列，kind=app 时到点直接运行程序，不建卡、不调模型、
> 不受机器人总开关约束，共用扫描/防重入/并发闸与 finalize 收尾，历史行 card_id
> 为空）。
>
> ⑥ **程序工作台改造 PiP 画中画**（12-16，`df27c864`）：会话状态提升到 App 壳的
> `AppsSessionProvider`（常驻订阅 `apps-session`、跨页保活、取消意图集合、画中画
> 目标）；`AppPipWindow` 固定右下角（z-30、单窗、只渲染清洗后节点）；工作台/
> 启动中的「画中画」收进小窗，切页不取消会话（未收进画中画仍取消）；小窗「返回
> 工作台」经 `appsFocus` 重挂载程序页直达目标程序且不取消会话；关闭运行中小窗 =
> 先取消再关；单窗替换先停旧会话；归档画中画中的程序取消+关窗。
>
> **区间澄清（补薄卡）**：`git log 9980e8a7..v0.6.0` 里另有一笔
> `5909e697`（12-13 17:13 fix(services)：就绪路径不再把已退出的服务覆盖回
> Running）——它进 v0.6.0 出包但不在 12-13 方案 77 笔覆盖内（方案落盘快照之后
> 的修复），本份补薄卡 **M311**；该区间其余提交为 12-13 实机轮的 docs/锚点回填
> （无产品行为）。设计稿全文见 `docs/APPS-WORKSPACE-REDESIGN-2026-12-15.md`
> （批 0/1/2/3 与 PiP 已落地；**批 4 沙箱 Web 运行时待实施**，不出卡见 §十四）。
>
> **卡片**：M291–M311（21 张主卡）+ W37–W40（4 张 Windows 专章）；变异注入锚点
> **V295–V336**（42 条，接 12-13 方案的 V259–V294；**必须 KILLED 10 条**：
> V299 / V307 / V310 / V316 / V318 / V325 / V326 / V328 / V329 / V331——分别是
> 共享沙箱环境裁剪摘除 / file 越界闸删 / 动作白名单删 / 聊天直跑会话程序 /
> Python 闸删 / 总开关误挡程序型定时 / 收尾广播早于落库 / 单窗替换不取消旧会话 /
> 画中画跨页保活清理误杀 / 关运行中小窗不取消会话）。
>
> **配套验收卡**：本轮未新增 SPEC 功能编号与 ACC 卡（SPEC.md 第 163 行「程序」
> 条目已扩写覆盖批 0–3 与 PiP）；D-7 回填只落本方案 §十。ACC-O-12 程序条目的
> 旧实机缺口（归档/彻底删除确认框全文、时长输入位、超时记录等）已由本轮
> M292/M294/M298 命中并同批回写矩阵、卡面与队列（2026-12-17，见 §十四 ⑤）。
>
> **门禁前置**：实机前重跑 `bash scripts/test-all.sh` 确认全绿；本方案落盘时
> 对拍门禁（doc_claims / 验收矩阵 / SOP 基线 / 文件行数）随提交实测。
>
> **编号口径**：卡片从 M291 起（12-13 止于 M290），Windows 专章从 W37 起
> （W33–W36 已被 12-13 占用），变异从 V295 起。
>
> **冻结纪律**：v0.6.0 之后是开放基线，实机结论一律引用跑卡当日实际 HEAD
> （`git log --oneline -1` 记录）；冒烟出 FAIL，修复落新提交。

---

## 〇、跑法与口径

- **基线**：跑卡当日 HEAD（≥ `df27c864`）。跑前 `git log --oneline -1` 记录实际
  基线；若其上有新增修复提交，逐张卡注明实际验证提交。
- **覆盖范围**：6 笔功能提交 + 区间澄清一笔 `5909e697` 全部出卡；docs/注释面
  改动不出卡（§十四诚实清单）。
- **数据口径**：测试阶段老数据可删（既有拍板）；直写 sqlite 时间戳列一律毫秒
  整数；直写会话消息注意 `ord` 连续性（分页游标依赖它）。
- **杀进程**：macOS `pkill -x wmessage`（禁 `pkill -f`）；Windows `taskkill /IM
  wmessage.exe /F`。
- **构建形态（前轮 S0 教训）**：裸 `cargo build` 产物是 **dev 资产模式**（webview
  连 devUrl localhost:1420 落空 → 窗口全白、主线程空闲无错误面）。实机一律
  `cargo build --features tauri/custom-protocol`（或 tauri dev）。
- **定位数据目录**：启动后 bot.log 首部 `app_data_dir` 审计行。判据落在 data_dir
  下：`bot.log`（全部事件证）、`wmessage.db`、`apps/<id>/{app.py, data/, input/,
  output/}`（产物在 `output/<runId>/`）、`apps/<id>/manifest.json`（如有）。
- **钥匙串面**：本批不直接测 keyring；重编二进制后钥匙串 ACL 弹窗可能弹出
  （前轮 S0 记录），阻塞时按 12-13 方案 S0 的处理口径对待，**不把环境受阻当
  功能缺陷**。
- **无灰度开关**：本批全部改动无 bot-config 灰度开关（`runtime` 是程序 manifest
  内容字段、`kind` 是作业数据字段，均非全局开关）；全部闸恒生效，对照面靠正向
  卡与负向卡背书。临时改过的开关（Python 执行开关 / yolo 档 / 机器人总开关）跑
  完必须还原并记入 S0。
- **样例程序构造（本批前置作业）**：`CreateAppDialog` 无 runtime 字段（手工上架
  弹窗只建 batch 程序，见 §十四）——**session 程序须用 bot 工具 `apps_create`
  传 `runtime:"session"` 生成，或对既有程序用 `apps_update_files runtime:
  "session"` / 直改 app.py + 直改库内 runtime 列后重启**。建议跑卡前准备：
  - `smoke-batch-form`：表单程序（fields：`name` 必填 text、`count` 必填
    number、`note` 可选 text、`day` 可选 date），脚本从 params 取值并
    `print("##RESULT## " + json.dumps({...}, ensure_ascii=False))` 收尾。
  - `smoke-batch-folder`：文件夹模式，读 `argv[1]/input/` 下文件写产物到
    `argv[2]` 并输出哨兵行。
  - `smoke-session-echo`：session 程序，读 stdin NDJSON：收到 `init` 后发
    `{"type":"ready","protocol":1}` 与首屏 `ui`（8 节点 + input/button/select/
    progress/table/list/card/file）→ 收 `action` 行（
    `{"type":"action","action":"...","payload":{...}}`）后回显 payload 到新
    `ui` → 收到 `action=quit` 发 `done`（带 summary/result）。每条 JSON 行后
    必须 `flush`。
  - **协议变体脚本**（按卡内步骤临时替换 app.py）：protocol=2 的 ready /
    连续 3 行非 JSON / 单行 >64KB / ui 累计 >256KB / error 行 / 未知 type 行 /
    不发 done 直接 exit(3) / 含越界 file 节点 / card.children 内越界 file /
    越界 symlink 逃逸 / sleep 不结束的超时变体。替换建议经版本回滚或
    `apps_update_files`（自动落版本快照），跑完恢复并在 S0 记。
- **`apps_invoke` 的休眠组**：apps 组默认休眠（4 工具）。模型先
  `activate_tools` 激活 `apps` 组再调 `apps_invoke` 属正常路径——别把「需要先
  激活」当工具缺失。
- **结果回填**：每卡 PASS / FAIL / 部分 + 证据填 §十；变异台账逐条 KILLED /
  SURVIVED / 未判。
- **时间预算**：21 张主卡约 3–4 小时（session 协议变体构造与定时逐项最慢；程序
  型定时可用「立即执行」或 `at:` 一分钟排期）；变异 42 条另计约 5–6 小时
  （前端变异走 vitest 红绿较快，Rust 变异各需一次重建 + 定向测试）。

---

## 一、草稿上架（12-15，`8e8cf5b9`）

> 草稿 → 已启用由用户在卡片/工作台自己点（AI 侧 `status="enabled"` 口径不变，
> 共用同一状态语义）；软确认（无成功运行记录时提示但不拦）；只改生命周期，不
> 产生版本快照；已归档拒绝；已启用幂等；无审计事件（诚实清单）。

### M291 草稿上架全分支（确认文案 + 幂等 + 状态切换）
- **步骤**：
  (a) 用 `apps_create` 落一张无任何运行记录的草稿 `smoke-draft-1`（或导入程序包
  落草稿）→ 程序库看卡片「上架」按钮与「草稿」徽章 → 点「上架」看确认框 → 点
  取消；
  (b) 再点「上架」→ 确认 → 看卡片徽章与按钮变化 → 查库；
  (c) 打开 `smoke-batch-form` 工作台跑成功一次（或直接用已有成功运行记录的草稿）
  → 回程序库点该草稿卡「上架」看确认框文案差异；
  (d) 打开一张草稿的工作台 → 看头部「草稿」徽章与「上架」按钮（title 与卡片
  不同）→ 确认后看头部变化；
  (e) 对已启用程序（AI 用 `apps_update_files status="draft"` 造回草稿或直接看
  已启用卡）确认卡片/工作台**没有**「上架」按钮；
  (f) 构造已启用重复上架（前端无入口时可看 L1 背书；或对同一草稿连点确认两次，
  第二次卡片已无按钮）→ 查库 `updated_at`；
  (g) 归档一张草稿 → 在归档视图「恢复」回草稿 → 再上架（归档拒绝的实机替代
  路径；直调拒文由 L1 背书）。
- **判据**：
  1. 「上架」按钮**仅草稿卡**显示（title「试跑满意后上架为已启用（上架后草稿
     徽章消失，仍可继续修改）」），工作台头部同款（title「试跑满意后上架为已
     启用」）；已启用卡/工作台无此按钮，草稿徽章「草稿」只挂在草稿上（title
     「草稿程序：可试运行，满意后点「上架」」）；
  2. 确认框标题「上架程序」、okLabel「上架」；**还没有成功运行记录**时文案含
     「把「{name}」从草稿上架为已启用？」+「注意：还没有成功运行记录，建议先点
     「打开」进入工作台试跑通过再上架。」；**已有成功运行记录**时文案为「把
     「{name}」从草稿上架为已启用？上架后草稿徽章消失，之后仍可继续修改。」
     （不再提示先试跑）；取消确认不发 `apps_publish`；
  3. 确认后状态落 `enabled`、`enabled_at` 写入当前时刻、`updated_at` 更新；**不
     新增 `app_versions` 快照**（上架前后版本计数不变）；草稿徽章与「上架」按钮
     消失；
  4. 已启用重复上架幂等（返回原行且 `updated_at` 不变）；已归档程序拒绝，拒文
     「程序「{id}」已归档，请先在程序页恢复成草稿再上架」（前端无入口，L1
     `publish_is_idempotent_for_enabled_and_rejects_archived` 背书；实机以归档→
     恢复→上架对照）；本身不写审计事件（日志无对应行属预期，判据用 UI + 库证）；
  5. 与 AI 的 `apps_update_files status="enabled"` 同一口径：AI 上架后的卡同样无
     草稿徽章与上架钮；用户上架后 AI 再改脚本，版本号递增且状态仍 enabled。
- **变异锚点**：V295。

---

## 二、程序工作台改造批 0（12-15，`4d817e58`）

> 程序页改为「程序库 → 三栏工作台」；卡片主操作收敛为「打开」（草稿另有
> 「上架」），导出/归档/打开产物收图标键；表单字段收集迁进工作台左侧；结果画布
> 只展示本次窗口内真实运行结果；右栏常驻「运行记录 / 版本」页签。

### M292 程序库与三栏工作台布局/导航（观感 + 结构卡）
- **步骤**：程序页准备 ≥3 张程序（含草稿与已启用、表单与文件夹各一）→ 看卡片
  主按钮/图标键/元数据行 → 点「打开」进工作台 → 拉宽/缩窄窗口看三栏→两栏→单栏
  切换 → 点「返回程序库」→ 清空程序列表看空态（或技巧：临时归档全部后看空态
  再恢复）→ 切「已归档 N」视图 → 点「上架程序」看手工上架弹窗并提交一张。
- **判据**：
  1. 卡片主按钮只有「打开」（title「打开工作台：填输入、看结果、翻运行历史与
     版本」），草稿卡另有「上架」；导出/归档/打开产物为图标键（aria-label 为
     `导出程序：{name}` / `归档程序：{name}` / `打开产物目录`，归档视图为
     `彻底删除程序：{name}`）；元数据行含输入模式徽章「表单」/「文件夹」、
     `最长 …`（仅声明了 timeoutSecs 显示；60 倍数显「N 分钟」否则「N 秒」）、
     草稿徽章、上次运行状态线（无运行「尚未运行」，有则「上次成功 / 上次失败 ·
     相对时间」）；
  2. 工作台顶栏：「返回程序库」、程序名/描述/草稿徽章、输入模式徽章 + `最长 …`、
     「上架」（草稿）、导出/归档/打开产物图标；主体三栏（xl 起左 280px 输入区 /
     中间结果画布 / 右 300px 历史栏；lg 两栏；更窄单栏），不横向溢出、不互相
     挤压；
  3. 右栏**常驻**「运行记录」「版本」两页签（默认运行记录）；空态分别为「还没有
     运行记录」/「还没有版本快照」，加载中「加载中…」，读取失败落错误态
     「运行记录读取失败，稍后重试」/「版本快照读取失败，稍后重试」（不是空态）；
  4. 程序库空态「还没有程序」+ 描述「把 app.py 放进 data/apps/<id>/ 目录，点
     「上架程序」登记即可」+ 行动钮「上架程序」；头部「程序」、「N 个」、「运行
     不连大模型，零成本」、按钮「导入程序」「上架程序」；已归档开关
     「已归档 {N}」；恢复最后一条归档后开关不消失（还能切回程序列表）；
  5. 归档/彻底删除确认框文案不变（归档标题「归档程序」+「把「{name}」移出程序
     页？脚本、数据与运行历史都保留，可在「已归档」里恢复。」；彻底删除标题
     「彻底删除程序」+ 五要素清单文案）；程序页列表无「彻底删除」键（只在归档
     视图）；
  6. 手工「上架程序」弹窗标题「上架程序」、提交按钮「上架中…」/「确认上架」，
     落库 `status="enabled"` 且**无 runtime 字段**（新建即 batch 程序；诚实清单）；
     非整数时长当场拒。
- **无变异锚点**（布局/文案面，前端测试 `AppsPage.test.tsx` 的列表渲染 / 空态
  引导 / 工作台右栏 / 返回程序库 / 归档视图等用例钉住）。

### M293 表单字段收集与文件夹运行顺序（工作台输入区）
- **步骤**：
  (a) 打开 `smoke-batch-form` 工作台 → 看左侧字段顺序/类型/必填 ` *` → 不填
  必填直接点「运行」→ 填一个非数字到 number 字段（若受控输入拦截则直接用
  L1/L2 规则的「非有限值」构造，可跳过实机构造）→ 填入合法值并留空可选字段 →
  点「运行」→ 查结果、库内 params 与结果卡；
  (b) 打开 `smoke-batch-folder` 工作台 → 看文件夹提示 → 点「运行」→ 选 2 个
  文件 → 核对 input/ 只含本次文件、output 产物与运行记录 → 再点「运行」→ 取消
  选择 → 看横幅与 input/；
  (c) 打开无字段表单程序（`{"kind":"form"}` 无 fields）→ 看提示；展开/收起
  「使用说明」。
- **判据**：
  1. 表单模式按 `inputSchema.fields` 顺序渲染 `text`/`number`/`date`，`aria-label`
     为字段 label，必填带 ` *`；**必填为空当场拦下**：`role="alert"` 文案
     「请填写「{label}」」且不发 `apps_run`；number 非法提示「「{label}」必须是
     数字」亦不发运行（2026-12-17 勘误：`type="number"` 控件把非法/溢出串清洗为
     空串，常规 UI 走不到该分支，实际触发必填提示；该分支由
     `AppInputPanel.test.tsx` 临时改 text 构造非有限值钉住）；
  2. 合法提交：number 字段以**数字**写入 params（不是字符串）、空可选字段**不
     写入** params、text/date 原样；`apps_run` 的 params 为 JSON 串；运行中按钮
     文案「运行中…」且 disabled；
  3. 文件夹模式提示逐字：文件夹模式：点「运行」会先清空 input/，再选择本次输入
     文件（复制进 input/，原件不动），然后启动脚本。约定目录：data/ input/
     output/。；点运行顺序 = 清空 input/ → 选文件 → 导入 → `apps_run(params=null)`；
     取消选择不运行 + 横幅「已清空「{name}」的 input/，没有选择文件，本次未
     运行。」；input/ 清空导入审计口径沿用 `apps.input_cleared` /
     `apps.inputs_imported`；
  4. 表单模式不碰 input/；无字段提示「该程序没有输入字段，直接点「运行」即
     可。」；「使用说明」折叠可展开 manual 全文。
- **变异锚点**：V296、V297。

### M294 结果画布 / 运行记录 / 版本栏
- **步骤**：
  (a) 刚打开工作台未运行 → 看空态（表单/文件夹两种引导句 + 上次运行线）；
  (b) 跑成功程序（resultJson 含 summary + 多键 + stdout + stderr）→ 看结果卡
  各块与折叠展开；
  (c) 造失败（校验段向 stderr 打「❌…」并 `sys.exit(2)`）与超时（声明
  `timeoutSecs: 1` 的 sleep 脚本）各跑一次 → 看画布与右栏是否自动刷新；
  (d) 右栏点「版本」→ 看快照列表 → 对旧版点「回滚」看确认框 → 确认 → 看版本
  行与来源变化、右栏刷新；
  (e) 改脚本再跑一次（触发新版本快照）→ 对照版本列表与最新版无回滚钮。
- **判据**：
  1. 空态标题「还没有本次运行结果」，表单程序引导「在左侧填写字段后点「运行」，
     结果会显示在这里」/文件夹程序「在左侧选择本次输入文件并运行，结果会显示在
     这里」；有上次运行时追加「上次运行：成功/超时/已停止/失败 · 相对时间 ·
     摘要」；
  2. 结果卡标题成功为「「{app.name}」运行完成」、失败为「「{app.name}」运行
     失败」且卡片红色边框（**不谎报运行完成**）；含耗时（如 0.8s）与 `#{runId}`、
     summary、`resultJson` 除 summary 外逐项键值表（`dt`/`dd` 对）；`truncated`
     显「输出超过 64KB 上限，仅保留开头部分」；「标准输出（stdout）」「标准错误
     （stderr）」`details` 可折叠；「打开产物目录」调 `apps_open_output` 打开
     系统文件管理器；
  3. 运行结束后右栏「运行记录」**自动刷新**出新记录（时间/耗时/摘要/状态点：
     ok 绿、timeout/stopped 灰、其余红）；超时如实显示被砍（不标红、不说成「启动
     失败」）；历史条目只展示记录字段，**不回放 stdout/resultJson 全文**；
  4. 「版本」页签列 `v{n}` + 时间 + 来源（创建/更新/回滚）+ 名称；最新版（列表
     首位）无「回滚」钮，旧版有 → 确认框标题「回滚版本」、message「回滚到
     v{n}？当前内容会先存为新版本，可再次回滚撤销。」、okLabel「回滚」；busy
     显「回滚中…」；确认后列表刷新出新快照（来源=回滚）；
  5. 版本/运行读取失败落错误态（见 M292 判据 3），不把失败渲染成空态。
- **变异锚点**：V298。

---

## 三、程序运行方式 v2 批 1（12-15，`89038d8d`）

> manifest 增 `runtime`（batch 缺省 / session）；三列迁移幂等；session 程序走
> 常驻进程 NDJSON 协议 v1（与 batch 共用同一沙箱启动路径）；`apps_run` 按
> runtime 分流；程序包带 runtime 往返。

### M295 runtime 迁移 / 管理 / 版本快照 / 程序包往返
- **步骤**：
  (a) 跑前留一份旧库快照（或备份 v0.6.0 前的 `wmessage.db`）→ 用旧库启动 →
  查 `apps`/`app_runs`/`app_versions` 三列与老行值 → 查老程序在程序页仍可跑；
  (b) 聊天里让 agent `apps_create` 分别建 batch 与 session 程序（传
  `runtime:"session"` / 缺省），再对既有程序 `apps_update_files runtime:
  "session"`；看工具日志；再各传非法 runtime（如 `"rt"`）→ 看拒文；
  (c) 对同一程序依次改脚本（session）→ 看版本快照 → 回滚到 runtime 不同的旧版
  （batch 旧版）→ 查程序 runtime 是否随快照恢复、timeoutSecs 是否保持当前值；
  只改 timeoutSecs 不传 runtime → 查 runtime 保持不变；
  (d) 导出 session 程序包 → 解包看 manifest.json 的 `runtime`；导入 → 查新程序
  runtime；构造老包（manifest 删 runtime）导入 → 应落 batch；构造非法 runtime
  包（改 manifest 为 `"rt"` 重打包）导入 → 应在预览阶段拒收且不落盘；
  (e) 分别跑 batch 与 session 程序一次 → 查 `app_runs` 的 `kind` 列与日志
  `apps.run_started` 的 kind 字段。
- **判据**：
  1. 老库启动后 `apps` 补 `runtime`、`app_runs` 补 `kind`、`app_versions` 补
     `runtime`，均 `TEXT NOT NULL DEFAULT 'batch'`，老行读作 batch、老程序照常
     运行；新库同样带列且重复启动幂等；
  2. `runtime` 只收 `batch`/`session`：创建/更新工具参数与程序包加载三处非法值
     均拒（拒因含「runtime 只接受 batch 或 session」；工具拒文前缀分别为
     `apps_create：` / `apps_update_files：`）；缺省=创建落 batch、更新保持不变；
  3. `runtime` 随内容契约进版本快照（`app_versions.runtime`）并随回滚恢复（空
     快照按 batch）；`timeoutSecs` 回滚**保持当前值**不动；改脚本产生的新快照
     带当前 runtime；
  4. 程序包导出 manifest 写当前 runtime；导入落地 runtime 与包内一致；**老包缺
     runtime 按 batch 读**；非法 runtime 包在 inspect 阶段拒收且数据目录/库无
     残留；formatVersion 仍为 1；
  5. 运行行 `app_runs.kind` 如实记本次运行方式（batch/session），审计
     `apps.run_started` 行带 `kind` 与 `timeout_secs`。
- **变异锚点**：V300。

### M296 session 正常交互链（工作台）
- **步骤**：打开 `smoke-session-echo` 工作台 → 点「运行」→ 看启动中态 → 首个
  `ui` 到达后看会话卡与声明式界面 → 在 input 填值、点按钮/回车/select 变更 →
  看程序收到 action 后全量刷新界面 → 发动作触发程序 `done` → 看终态标签、结果
  卡、右栏刷新与通知 → 查日志、库与进程。
- **判据**：
  1. session 程序在程序页工作台运行（`apps_run` 按 runtime 分流走
     `run_session`，不落 batch 路径）；启动期画布显「会话启动中…」+「画中画」
     「停止会话」；首个 `ui` 后换会话卡：标题「「{app.name}」会话」+ `#{runId}`
     +「进行中」+「画中画」（title「收进画中画小窗：切到别的页面也会继续运行」）
     +「停止会话」；
  2. 8 节点按数据渲染（不解析 HTML、不执行任意脚本，text 保留换行）；input
     改值/按钮点击/回车/select 变更向程序送 `action` 行，payload=当前全部 input
     值（number 合法转数字）；程序回 `ui` 全量替换（seq 递增重挂载）；
  3. 程序 `done`：落 `app_runs` status=ok + 真实耗时；审计 `apps.run_finished`
     （带 app/run_id/status=ok/duration_ms）；`apps-session` 广播 `closed`
     （status=ok）→ 会话卡 `role="status"` 「会话已结束（完成）」，全部输入与
     按钮禁用（file 仍可点）；结果卡「运行完成」出现（done 的 summary/result
     合成 resultJson：summary 补进对象、非对象 result 包成 `{summary,result}`）；
  4. 日志 `apps.run_started` kind=session 带 timeout_secs；`apps.run_finished`
     有一条 ok；运行期间 `openai`/模型调用审计无新增（运行不连大模型）；
  5. 收尾干净：done 后程序 300ms 内自行退出否则强杀进程组；运行临时目录按
     既有口径（成功删、失败留诊断）；`ps` 核对无残留 python 进程；
     `app_runs` 无 `running` 残留行。
- **变异锚点**：V306。

### M297 会话协议容错与限额
- **步骤**：依次把 `smoke-session-echo` 的 app.py 替换为下列变体后在工作台运行
  （每变体后恢复或版本回滚）：
  (a) `ready` 发 `protocol:2`；
  (b) 发 2 条非 JSON 行 → 1 条合法 `ui` → 再发 2 条非 JSON（应不终止，共 >=3
  非连续）；再另跑「连续 3 条非 JSON」变体；
  (c) 单行 >64KB（发超长 JSON 行）；另跑 `ui` 累计 >256KB（连续/一次超限）；
  (d) 发 `{"type":"error","message":"boom"}`；另跑不带 message 的 error；
  (e) 发未知 type 合法 JSON（如 `{"type":"ping"}`）后继续正常交互；
  (f) 不发 done 直接 `sys.exit(3)`（stderr 打一行诊断）；
  每个变体看画布/结果卡、右栏运行记录、日志与库。
- **判据**：
  1. `ready` protocol≠1 → 会话失败，摘要含「会话协议版本不支持：{protocol}（本机
     支持 1）」，落 failed 行；
  2. 非 JSON 连续 3 行 → 终止，摘要「连续 3 行协议消息不是合法 JSON，会话已
     终止」；**中途合法行会清零连续计数**（2 坏→1 好→2 坏不终止）；未知 type
     合法 JSON 忽略且清零计数；
  3. 单行超过 65536 字节 → 终止，摘要「协议单行超过 65536 字节上限，会话已
     终止」（truncated=true）；`ui` 消息累计超过 262144 字节 → 终止，摘要
     「会话 UI 消息总量超过 262144 字节上限，已终止」（truncated=true）；
  4. `error` 行 → 失败，文案取 message，缺省「程序报告了错误」；
  5. 提前退出（未收到 done/error）→ 失败，摘要「会话进程提前退出（exit
     code={code}），未收到 done/error：{stderr 末行}」（无 stderr 行时不附冒号
     段）；脚本/协议失败均落 `failed` 行 + `apps.run_finished` status=failed
     （该支带 `app` 键），不残留 running；
  6. 以上失败在界面上会话卡置终态（`role="status"` 「会话已结束（失败）」）且
     结果卡显「运行失败」（不谎报完成）。
- **变异锚点**：V301、V302、V303、V304。

### M298 会话超时 / 停止 / 沙箱环境 / 取消回收
- **步骤**：
  (a) 造一个发完 `ready`/首屏 `ui` 后无限 sleep 的 session 变体，声明
  `timeoutSecs: 2`（或工具更新设置短超时）→ 运行等超时 → 看结果/日志/库/进程；
  (b) 正常 session 运行中点「停止会话」→ 看终态、日志与库；再点一次或无会话时
  由前端/直调对照幂等；
  (c) 工作台启动会话后直接点「返回程序库」→ 查会话是否取消、进程是否退出；
  (d) 沙箱环境：宿主 shell `export WM_SESSION_HOST_SECRET=leak-session`（另配
  一个假密钥变量）→ 启动 session 变体，脚本把 `os.environ` 键名与 PATH 是否在
  写进 `ui` 文本或 output 文件 → 核对；顺带核对无网络（脚本 socket 连接失败）；
  (e) 并发：先起一个 session 常驻，再跑 batch 程序（或再起第二个 session）→
  看 Python 并发许可闸是否按既有配额排队/报忙，会话结束后许可释放（后续可跑）。
- **判据**：
  1. 超时：摘要「会话超时（{N}s）已强制终止」；`app_runs` status=timeout、真实
     耗时落库；`apps.run_finished` 有 status=timeout 行（`mark_run_failed` 形态
     只带 run_id/status/duration_ms，**无 app 键**）；进程组已收、无残留 python；
  2. 停止：点「停止会话」→ `apps_session_cancel` 生效 → 落 `stopped`、会话卡
     「会话已结束（已停止）」，**主动取消不弹错误横条**；重复取消幂等（无会话
     返回 0）；广播 `closed` 后界面置终态；
  3. 离开工作台 / 切页（未收进画中画）：在途会话被取消（runId 为空取消该程序
     全部活动会话），落 stopped；`ps` 无残留 python；
  4. 沙箱白名单：session 进程**看不到** `WM_SESSION_HOST_SECRET` 与假密钥变量，
     PATH 在；与 batch 共用同一套环境裁剪（`apply_child_env`）与出网硬闸——不因
     session 形态放宽；
  5. 失败种类如实落行：启动失败/超时/停止/脚本错误分别落
     failed/timeout/stopped/failed，无 `running` 残留；Python 并发许可在会话
     正常结束/停止/超时后释放（后续程序可跑）。
- **变异锚点**：V299（**必须 KILLED**）、V305。

---

## 四、程序工作台改造批 2（12-15，`e32ed36d`）

> 声明式 UI 渲染器 8 节点白名单 + 未知节点降级；动作回传白名单与长度闸；
> `file.path` 越界清洗与 `apps_session_open_file` 二次校验；会话卡生命周期与
> 终态兜底。

### M299 8 节点渲染 + 未知节点降级
- **步骤**：构造 session 变体（或在首屏 / 交互后）发含全部 8 种节点的 `ui`：
  `text`（含 `<b>`、`<script>alert(1)</script>` 与换行）、`input`（text /
  number / select，select options 混用字符串与 `{value,label}` 对象）、`button`
  （primary 与 disabled 各一）、`card`（带 title 与 children）、`table`
  （columns 含 key/label 与缺 label，rows 混用对象与数组，含 null 单元格）、
  `list`（items 字符串/数字/对象）、`progress`（value 0.42，另试 1.5 / -0.2 /
  非数字）、`file`（合法相对路径，label 缺省）、以及未知 type
  `{"type":"webview"}` 与无 type 节点、空 `nodes: []`。观察渲染。
- **判据**：
  1. 8 节点全部按数据渲染：text 保留换行、**不解析 HTML**（尖括号原样显示、
     无弹窗/无脚本执行）；input 三 kind（select 空值显「请选择」、选项支持
     字符串/数字/对象）；button `primary` 用主色、`disabled` 生效；card 渲染
     标题与子节点；table 按 columns 取值（行对象按 key / 数组按序，空值「—」）；
     list 列表项；progress 夹到 0–1，`role="progressbar"` aria-valuemin=0 /
     aria-valuemax=100 / aria-valuenow=pct 且 label 行显 `pct%`；file 按钮
     label 缺省 path 或「文件」、无 path 时禁用；
  2. 空 `nodes` 显示「当前界面为空」；
  3. 未知类型节点降级为「[不支持的节点类型：{type}]」（缺 type 显「未知」），
     **不影响其余节点渲染**；
  4. 前端无 HTML 注入/任意 JS 执行面（`domSinkGuard.test.ts` 禁 `<iframe`、
     `audit_no_eval.py` 门禁绿）。
- **变异锚点**：V315。

### M300 动作回传 / payload / 白名单 / 长度闸
- **步骤**：
  (a) 在 session 界面给多个 input 填值（text、number 合法数字、number 非法字符
  串、select 选中、留空一个）→ 点按钮 → 看程序收到的 action 行回显（把 action
  名与 payload 原样发回新 ui）；
  (b) 构造 input 缺 `action` 仅 `id` → 回车触发、select 变更触发；再构造 input
  同时带 `action` 与 `id`（不同名）→ 看发的是 action；
  (c) 构造**未在当前 UI 声明**的动作：由程序直接发一个带未声明 action 的旧界面
  后再点（或直调 `apps_session_action` 传未声明名/空名/65 字符动作名/超大
  payload）→ 看拒绝（后端拒文或 L1 背书）；
  (d) 会话结束后在界面点按钮/输入框回车；或直调已结束 runId 的动作 → 看
  「会话不存在或已结束」/「会话已结束」拒绝；
  (e) 构造动作发送失败（在动作发出前后端已结束会话）→ 看界面内错误提示。
- **判据**：
  1. 按钮点击 payload = 当前所有 input 键值（递归含 card.children），number
     kind 合法数字转 number、非法/空保留字符串，空串也带上；动作名 `action`
     非空优先，否则用 `id`；
  2. input 动作缺省用 `id`：回车（Enter）与 select 变更触发（select 变更先
     更新值再发，payload 含新值）；`action` 字段可覆盖 `id`；
  3. 后端 `prepare_action` 校验：空/超 64 字符拒（field=action reason「动作名需
     1–64 个字符」）；不在当前 UI 声明集拒（field=action reason「动作未在当前
     界面声明」）；序列化整行 >65536 字节拒（field=payload reason「动作消息超过
     65536 字节上限」）；`action_name_of` 同为 64 字符上限；`collect_allowed_
     actions` 只递归 card.children 收 button/input（未知节点不产生动作）；
  4. 每次 `ui` 到达动作集随之刷新（旧界面动作不被转发）；已结束/不存在会话拒
     （DomainRule：「会话不存在或已结束」/「会话已结束」）；
  5. `SessionUiView` 会话结束后禁用全部 input 与 button（Enter 不触发），file
     仍可点；发送动作失败时界面内 `role="alert"`（formatCommandError 或「发送
     动作失败」）。
- **变异锚点**：V310（**必须 KILLED**）、V311、V312、V313、V314。

### M301 file 路径越界清洗 / 审计 / 打开产物
- **步骤**：
  (a) session 变体在 `output/<runId>/` 下写一个真实文件（如 result.txt）并
  发合法 `file` 节点（相对路径 result.txt / `./sub/../result.txt` 规范化
  对照）→ 点按钮看系统打开该文件；
  (b) 同变体发越界 `file` 节点：`../secret.txt`、`/etc/passwd`、含 NUL、空白
  path、缺 path、`sub/../../x` → 看界面替换节点与日志；
  (c) 在 `output/<runId>/` 下建指向 output 外的符号链接 esc.txt → 发
  `{"type":"file","path":"esc.txt"}` → 看是否被拒；
  (d) 把越界 file 放进 `card.children` 里再发 → 看是否同样被清洗；
  (e) 用已删除产物路径构造合法清洗节点点击（或直调 `apps_session_open_file`
  指向不存在文件/越界路径）→ 看错误提示；
  (f) 核对日志 `apps.session_ui_rejected` 的 `rejected` 计数（单条 ui 多节点
  越界只记一条带总数）；合法 ui 不产生该日志。
- **判据**：
  1. `file.path` 只允许本次 `output/<runId>/` 内相对路径：绝对/盘符/`..`/NUL/
     空白/缺 path/symlink 逃逸一律替换为 `{"type":"text","text":"⛔ 已拒绝越界的
     文件路径"}`，**不回显原始路径**；合法相对路径规范化为正斜杠相对路径（去
     `./`、消中间正常段）；
  2. 被拒/被替换节点计入 rejected；rejected>0 落 `apps.session_ui_rejected`
     Warn（app/run_id/rejected），为 0 不落；
  3. `card.children` 递归清洗（嵌套越界同样替换并计入总数）；未知节点保留给前
     端降级；动作收集只递归 card.children；
  4. 打开再校验（防 TOCTOU）：`apps_session_open_file` 对不存在报 IoError
     「产物文件不存在：{rel}」、对 canonicalize 落在 output 外报 InvalidArgument
     field=path reason「文件路径越界（不在本次产物目录内）」、非法相对路径在
     前端前先被 `validate_output_rel_path` 拒；合法则调系统打开器打开；
  5. 前端 file 点击失败静默日志 + 界面内提示「打开产物文件失败」（role=alert）；
     file 按钮禁用只看 path 是否为空，**不随会话结束禁用**。
- **变异锚点**：V307（**必须 KILLED**）、V308、V309。

### M302 会话卡生命周期 / 停止 / 离开 / 终态兜底（无 PiP）
- **步骤**：
  (a) session 运行中看画布会话卡头部与操作按钮；
  (b) 点「停止会话」→ 看终态与按钮消失；
  (c) 不点停止直接点「返回程序库」（或切到别的页）→ 看会话取消与运行记录；
  (d) 造 `error` 分支（M297 变体）与脚本失败 → 看终态标签文案（失败/运行失败）；
  (e) 构造 `closed` 事件后迟到 `ui`（或在 L2 规则背书下跳过）核对不被复活；
  (f) 造 `apps_run` 返回失败但界面已有会话卡（脚本错误分支）→ 看终态兜底。
- **判据**：
  1. 会话卡头部：「「{app.name}」会话」+ `#{runId}`；进行中显「进行中」+「画中
     画」+「停止会话」；启动中显「会话启动中…」+ 两按钮；结束后标签
     `role="status"` 「会话已结束（完成/失败/超时/已停止/运行失败）」（未知状态
     原样）且两按钮隐藏；
  2. 结束后 `SessionUiView` 置终态（输入/按钮禁用、file 仍可点），会话卡与结果
     卡（若有）同时呈现且在结果卡上方；
  3. 运行中离开工作台（未收进画中画）：触发取消，无未处理报错横条；返回后
     右栏记录为 stopped；
  4. 卸载程序页时对 `runningAppRef` / `activeSessionAppRef` 指向且**未收进画中
     画**的会话发取消；事件规则：`ui` 全量替换且同 runId seq+1；`closed` 仅匹配
     当前 runId 且未 ended 时置终态；已 ended 或 `cur.runId > p.runId` 的迟到
     `ui` 被忽略；
  5. 事件缺失兜底：`apps_run` 返回后 `finishSession`（exitCode 0→ok 否则 failed）
     与 catch 分支 `failSession`（取消意图→stopped，否则 error）都能把界面置
     终态，不卡「进行中」；取消意图消费后清空（下一次运行不误判）。
- **变异锚点**：V334、V335。

---

## 五、程序工作台改造批 3（12-16，`e27f6c11`）

> 聊天 `apps_invoke` + 内嵌结果卡（`app-result` 随工具 done 落记录）；程序型
> 定时作业（kind=app）配置、执行、通知与收尾。工具总数 69→70，apps 休眠组
> 3→4 工具。

### M303 apps_invoke 成功链 + 聊天内嵌结果卡
- **步骤**：
  (a) 聊天里让 agent 对 `smoke-batch-form` 调 `apps_invoke`（先 `apps_list`；
  若 apps 组休眠先行 `activate_tools` 激活）；给合法 params 对象 → 看工具调用
  卡、气泡内嵌结果卡、模型回复；
  (b) 让模型复述工具返回文本或看执行轨迹/trace 核对文本格式；查日志与库；
  (c) 再对 `smoke-batch-folder` 不传 params（或传空对象对照）调一次；对照传
  对象与对象 JSON 字符串两种形态 → 看程序收到 params 与结果；
  (d) 点结果卡「打开产物目录」→ 看系统文件管理器定位 `output/<runId>/`。
- **判据**：
  1. 模型工具清单含 `apps_invoke`（内置总数 70；apps 组 4 工具；schema 描述含
     「仅支持一次性程序，常驻会话程序需用户到程序页工作台交互（会被拒绝）；已
     归档程序或 Python 执行开关关闭同样会被拒绝」「运行时长按程序声明（上限
     30 分钟）」）；工具返回文本格式：`程序「{name}」运行完成（runId #{runId}，
     耗时 {:.1}s）。` + 可选 `摘要：{≤300}` + `结果：{JSON≤1200}` + `产物目录：
     output/{runId}/（用户可在聊天卡片点「打开产物目录」查看）`；
  2. 工具调用气泡内嵌结果卡 `section aria-label="程序结果：{name}"`：状态标签
     「完成」、耗时、`#{runId}`、summary、result 除 summary 外键值项；无卡片
     的工具调用不渲染内嵌卡；`bot-tool-done` 事件带 `card` 块（kind=app-result），
     前端 `useChatStream` 收入 ToolCall.card，MessageList 只在
     `card.kind==="app-result"` 时渲染；
  3. 日志 `apps.invoke` Info（app/paramsBytes）+ `tool.call`/`tool.return`；
     `app_runs` 新增 ok 行（kind=batch）、产物落 `output/<runId>/`；点「打开
     产物目录」调 `apps_open_output` 打开该目录；
  4. params 支持对象或对象 JSON 字符串（空串/ null / 缺省→None→文件夹模式）；传
     表单参数时程序内 `params.json` 与字段一致；结果卡字段与程序输出一致
     （summary/result 键值）；
  5. 结果卡**不落绝对路径**（字段仅 kind/appId/name/icon/runId/status/
     summary/result/resultTruncated/durationMs/truncated）。
- **变异锚点**：V321。

### M304 apps_invoke 拒绝 / 失败分支
- **步骤**：
  (a) 对归档程序（先归档 `smoke-batch-folder` 或另建一张）调 `apps_invoke`；
  (b) 对 session 程序 `smoke-session-echo` 调 `apps_invoke`；
  (c) 设置页「机器人设置」关闭「允许机器人执行 Python」（授权模式非 yolo）→
  对正常程序调 `apps_invoke` → 看拒文；随后恢复开关（或切 yolo 对照，再还原）；
  (d) 传不存在 id / 空 id / 坏 params（`"not json"`、`"[1]"`、`"123"`）；
  (e) 造程序非 0 退出（exit 2 校验脚本）调一次 → 看失败卡与模型文本、日志；
  (f) 构造 runner Err（如临时把审过的脚本移走后调，或直改脚本路径）→ 看失败卡
  （无 runId）与文本；
  (g) 对照工作台：归档程序不可运行、session 程序工作台可交互、Python 开关关时
  程序页同样拒绝。
- **判据**：
  1. 缺/空/非字符串 id 拒文前缀 `apps_invoke：` +「缺少 id（先用 apps_list 查
     可用程序）」；坏 params 拒文含「params 不是合法 JSON 对象：…」/「params
     必须是 JSON 对象（表单字段键值）」/「params 必须是 JSON 对象（表单字段
     键值）或对象 JSON 字符串」；不存在 id 拒「apps_invoke：未找到程序「{id}」
     （先用 apps_list 查可用程序）」；
  2. 归档拒「apps_invoke：程序「{name}」已归档，不可运行」；session 拒
     「apps_invoke：程序「{name}」是常驻会话程序，聊天内暂只支持一次性程序；
     请到程序页工作台打开交互」；二者走 denied，不执行、不落运行行（`apps.invoke`
     记账行仍已写出）；
  3. Python 执行开关关闭：拒文「无法运行程序：{reason}」（reason 指向设置页
     「机器人设置」打开「允许机器人执行 Python」或切 yolo），不执行；
  4. 非 0 退出：失败内嵌卡（状态「失败」、带 `#runId`，summary 为原因 ≤300）+
     模型文本「程序「{name}」运行失败（退出码 {code}，runId #{runId}，耗时
     {:.1}s）：{reason}」（reason 优先 summary、其次 stderr 末非空行、兜底「未知
     错误」，≤600）；审计 `apps.invoke_failed` Warn（app/run_id/exit）；
  5. 运行前错误（runner Err）：失败卡 `runId=null`（界面不显示 `#`）、summary
     为原因（≤300）；模型文本「程序「{name}」运行未完成：{e}」；审计
     `apps.invoke_failed` Warn 带 app/reason；运行线程异常分支文本「程序
     「{name}」运行未完成：运行线程异常：{e}」；
  6. 拒绝/失败面均无新 output 目录残留（拒绝面）或按 runner 口径留诊断。
- **变异锚点**：V316（**必须 KILLED**）、V317、V318（**必须 KILLED**）。

### M305 结果卡持久化 / 历史 / 截断边界
- **步骤**：
  (a) 发一次成功 `apps_invoke` → 重启应用 / 重进会话 → 看历史气泡内卡片还原；
  (b) 造大结果（resultJson 序列化 >4000 字节，或程序输出非对象 result）→ 调
  `apps_invoke` → 看卡片与文本的截断差异；
  (c) 造 resultJson 含 >6 个键（含 summary）→ 看 extras 截断提示；
  (d) 造输出 >64KB 导致 `truncated=true` → 看卡片提示；失败卡无 runId 时不显
  编号；
  (e) 查消息表的 `tools` 列（Rust 字段 tools_json）：带卡工具条目有
  `card` 键，普通工具 done 条目**无** `card` 键（不造 null）。
- **判据**：
  1. 卡片随工具调用条目持久化，重进会话/重启后由历史还原渲染；无 card 的工具
     不渲染；`MessageList` 只对 `card.kind==="app-result"` 渲染内嵌卡；
  2. 卡片字段有界：summary trim 空→null 且 ≤300；result 仅当**对象**且序列化
     ≤4000 字节才入卡，否则 `result=null` 且 `resultTruncated=true`（模型文本
     另按 1200 字符截）；卡片不含绝对路径/路径字符串；
  3. 卡片 extra 最多展示 6 项，超出提示「另有 {N} 项结果字段未展示」；单值
     >200 字符截断带 `…`；`resultTruncated` 显「结果较长，本卡未完整展示」；
     `truncated` 显「输出超过 64KB 上限，仅保留开头部分」（两者是不同来源，
     各自独立显示）；失败卡 runId 为 null 时不展示编号；
  4. 回合记录写入口径：`bot-tool-done` 含非 null card 才落 `card` 键，无卡片不
     造 `"card":null`（`tool_done_card_persists_only_when_present` 口径）；
  5. `apps_invoke` 的 mutating 分类在案（幻觉守卫凭证口径含「已运行程序 / 程序
     已运行 / 已调用程序 / 程序已调用」），声称已运行但未调工具会被守卫拦。
- **变异锚点**：V319、V320。

### M306 定时页程序型作业配置（新建 / 编辑 / 校验 / 行展示）
- **步骤**：
  (a) 「定时」页新建 → 作业类型选「运行程序」→ 看程序下拉（应只列一次性程序，
  过滤 session 程序）→ 看无可用时提示（可临时归档全部一次性程序构造）→ 选
  `smoke-batch-form` → 填合法 JSON 参数 `{"name":"张三","count":2}` → 看预览
  文案 → 提交 → 看作业行；
  (b) 再新建/编辑填坏 JSON（`{bad`）与非对象（`[]` / `"abc"`）→ 看错误与提交
  禁用；
  (c) 编辑该作业 → 看回填（类型/程序/参数）→ 改参数保存 → 查库与列表刷新；
  再从程序型切回「机器人任务」并填写内容提交 → 查库 app_id/app_params 被清；
  (d) 对归档/会话程序构造（如把已选程序改为归档/会话后保存，或后端拒文由 L1
  背书）看拒；
  (e) 看程序型作业行：标签、详情、是否有预演切换按钮。
- **判据**：
  1. 编辑器有「作业类型」（`aria-label="定时作业类型"`：机器人任务 / 运行程序）；
     程序型显示「选择程序」（首项「选择要运行的程序…」，选项过滤 session 程序）
     + 参数 textarea（`aria-label="程序参数（JSON，可选）"`，placeholder 逐字
     「留空为文件夹模式；表单程序填 JSON 对象，如 {"date":"2026-12-15"}」）+ 内
     容框隐藏；无可用提示「还没有可用的一次性程序，先到程序页创建或启用。」；
     不可提交时提示「先选择要运行的程序」/「先修正程序参数」；
  2. 参数校验：坏 JSON →「程序参数不是合法 JSON」；非对象 →「程序参数必须是
     JSON 对象（键值）」；`role="alert"` 且提交按钮禁用；预览文案逐字
     「{formatSchedule}，到点自动运行程序「{所选程序名}」（不调用大模型）」；
  3. 新建提交带 `kind:"app"` + `appId` + `appParams`（content 传空串）；编辑回
     填类型/程序/参数并可保存；从程序型切回内容型显式带 `kind:"content"`；
  4. 程序型行标签「程序」、详情「程序：{name}」；**不显示预演/自动切换按钮**
     （预演档只对内容型有意义）；历史列表显示运行摘要与耗时，`cardId` 为空不
     显示「痕迹」按钮；
  5. 后端校验：kind 只收 content/app（否则「kind 只接受 content / app（收到
     「{other}」）」）；程序型必须指定程序；target 不存在/归档/会话程序拒
     （「未找到程序「{app_id}」」/「程序「{name}」已归档，不能设为定时作业」/
     「程序「{name}」是常驻会话程序，定时作业暂只支持一次性程序」）；appParams
     非 JSON/非对象/超 65536 字节拒；程序型显式 mode=preview 拒「程序型定时作
     业不支持预演档」；切回 content 清 app_id/app_params；创建/更新写
     `scheduled_job_create` / `scheduled_job_update` 审计（jobId/schedule/kind）；
     老库启动补 `kind`/`app_id`/`app_params` 列，老作业按 content 读（L1 背书 +
     旧库现象对照）。
- **变异锚点**：V322、V323、V324。

### M307 程序型定时执行 / 通知 / 收尾 / 总开关豁免
- **步骤**：
  (a) 新建一个 `at:` 一分钟后的程序型作业（或用已存的点「立即执行」title「不等
  定时，立即试跑一次」）→ 等触发（调度器 30s 一轮；或直接看立即执行）→ 看行
  内执行中徽标、通知中心/应用通知列表、运行历史、日志与库；
  (b) 分别在成功（exit 0，含/不含 summary）与失败（exit 2；删掉脚本文件造程序
  缺失；把程序归档；把 runtime 改成 session 后触发）各跑一次 → 看通知标题/正文、
  历史摘要、日志；
  (c) 设置页**关闭机器人总开关** → 触发程序型作业（立即执行或到点）→ 应照常
  执行；同期对照内容型作业：到点不触发（判 Held，不写日志），对内容型点「立即
  执行」→ 日志留文本行 `sched_job_skip | id: … | 机器人开关未开启`；跑完恢复总
  开关；
  (d) 运行中再次触发同一程序型作业（立即执行 / 到点撞车）→ 看跳过日志与不重复
  运行；
  (e) 程序型作业配失败重试（retryMax=1）与失败自动暂停（pauseOnFailure）→ 连续
  失败两次 → 看重试执行与自动暂停（日志 `sched_job_autopaused`）；一次性 `at:`
  程序型作业成功后看父行被消费与已结束区留档。
- **判据**：
  1. 到点/立即执行直接跑已登记程序（**不建任务卡、不调用大模型**，无会话/任务
     卡 id）；`sched-status` 广播 `started`→`done`/`failed`（started 无 taskId/
     sessionId）；成功落 `app_runs` ok 行 + 审计 `sched_job_done` Info（结构化行
     带 id/app/run_id），失败 `sched_job_err` Warn（id/app/reason）；
  2. 通知：成功标题「⏰ 定时程序完成：{content≤30}」、失败「⏰ 定时程序失败：…」，
     正文 ≤120 字；key `sched_done:{jobId}`；通知入队失败才落
     `notify_enqueue_failed` Warn；
  3. 运行历史 `scheduled_job_runs` 落行：status/耗时/摘要（成功缺省「运行完成」；
     失败原因优先 summary→stderr 末非空行→「程序退出码 {code}」/「程序被中断」），
     **card_id 为 NULL**（前端不显示痕迹按钮）；一次性作业成功后父行被消费、
     已结束区留档；
  4. 运行前失败（缺 app_id / 程序不存在 / 归档 / session / Python 闸关 / 读库
     失败）同样发失败通知 + `sched_job_err` + finalize（**不广播 started**）；
     文案：「程序型定时作业缺少程序 id」/「未找到程序「{app_id}」（可能已删
     除）」/「程序「{name}」已归档，不可运行」/「程序「{name}」是常驻会话程序，
     定时作业只支持一次性程序；请到程序页工作台打开交互」/「无法运行程序：
     {reason}」；
  5. 机器人总开关关闭：程序型作业**照常执行**（分类器把 app 作业视同开启
     `bot_on || job.is_app_job()`：到点照常 Dispatch、未超保鲜窗口的重试照常
     RetryDispatch、过期一次性照常 Delete；run 层也不检查总开关）；内容型到点被
     判 Held（不派发、水位不推进、**不写 `sched_job_skip` 行**——该文本行由手动
     「立即执行」/已入队执行在 `run_scheduled_job` 的开关检查写出）；内容型过期
     一次性作业在总开关关闭期间不删除（Held），恢复后按原语义补跑或判 missed；
  6. 收尾顺序：`finalize_job_run` **先**落库/重试/消费/自动暂停，**再**广播
     `sched-status` done/failed（一次性消费删行在 finalize 末尾——广播晚于删行，
     前端刷新拿到正确快照）；重试与自动暂停对程序型一视同仁；防重入沿用
     `sched_job_skip | 上一次执行仍在进行…` 与 `sched_job_manual_skipped`（已到点
     排队中跳过手动触发）；
  7. 程序型无预演档（不建提案卡）；`schedule_overview` 序列化带 jobKind / appId /
     appParams 与 detail「程序：{name}」；手动「立即执行」走同一
     `run_scheduled_job`（程序型可用）。
- **变异锚点**：V325（**必须 KILLED**）、V326（**必须 KILLED**）、V327。

---

## 六、程序工作台改造 PiP 画中画（12-16，`df27c864`）

> 会话状态提升到 App 壳：`AppsSessionProvider` 常驻订阅 `apps-session`，维护
> 各程序会话 UI、启动中集合、运行结果缓存、取消意图集合与画中画目标；
> `AppPipWindow` 固定右下角单窗（z-30）；「画中画」= 离开工作台但会话继续；
> 返回工作台经 `appsFocus{appId, nonce}` 重挂载程序页直达目标程序；关闭运行中
> 小窗 = 先取消再关。

### M308 收进画中画 + 跨页保活
- **步骤**：
  (a) 工作台运行 `smoke-session-echo` → 看会话卡「画中画」按钮 → 点它 → 看
  界面回到程序库且右下角出现小窗 → 在小窗内填值/点按钮 → 看程序响应与界面更新；
  (b) 重新在工作台运行，在「会话启动中…」态就点「画中画」→ 看小窗启动中态
  → 首个 ui 到达后小窗渲染界面；
  (c) 小窗挂着时切到聊天页、定时页、任务页 → 在小窗里继续交互 → 看 ui 事件
  持续更新（无断供）；再切到设置页记录观感（设置壳 z-[60] 盖住主树且主树
  inert——小窗被覆盖且不可点属结构口径，交互验证回非设置页）；
  (d) 对照：不放画中画，在工作台运行中直接切页/返回程序库 → 会话被取消；
  (e) 起第二个 session 程序（可再建一张 session 空壳）→ 工作台运行中点「画中
  画」→ 看单窗替换（前一个会话被停）。
- **判据**：
  1. 点「画中画」：清空运行中标记与提示、回程序库、`openPip` 记目标；Provider
     挂在 App 壳，程序页卸载后仍订阅 `apps-session`（小窗照收 ui/closed）；
  2. 小窗形态：`<aside aria-label="画中画：{name}">` 固定右下角（z-30、宽
     340px、max-w-[calc(100vw-2rem)]）；头部程序图标砖/名称/`会话 #{runId}` 或
     「会话启动中…」或「画中画」；正文 `SessionUiView`（滚动区 max-h
     min(60vh,420px)）或启动中态或「当前没有会话界面」；可交互并随 ui 事件
     更新（seq 重挂载）；
  3. 启动中收进画中画：先显「会话启动中…」，首个 ui 到达后渲染界面并可交互
     （动作集在首个 ui 后生效）；
  4. **跨页保活**：程序页卸载不取消已收进画中画的会话；**未收进画中画**时卸载
     程序页仍会取消在途会话（两个用例互不打脸）；
  5. 单窗替换：换一个程序进画中画先取消上一个程序的活动会话（不留无声后台
     进程），小窗显示新程序；
  6. 小窗只渲染宿主清洗后的节点（无 HTML 注入/任意 JS）；关闭动作只由头部
     两键触发（不误触）。
- **变异锚点**：V329（**必须 KILLED**）。

### M309 返回工作台 / 程序库接管
- **步骤**：
  (a) 画中画运行中点「返回工作台」（aria-label/title「返回工作台」）→ 看小窗
  消失 + 程序页打开且直达该程序工作台 + 会话仍进行中（同一 `#runId`）；
  (b) 小窗运行中从程序库卡片点同一程序「打开」→ 看小窗收起由工作台接管；
  (c) 返回工作台后切到别的页（未重新收进画中画）→ 会话按「离开工作台」取消；
  (d) 在小窗与工作台之间往返一次 → 看会话不中断、动作继续可用；记录未提交
  输入值是否因重挂载重置（输入值来自 ui 事件初始值，重挂载按最新 ui 重建属
  设计，记录观感）。
- **判据**：
  1. 「返回工作台」= 先 `closePip()` 再通知壳层：切到程序页 + `appsFocus{appId,
     nonce}` 递增 → `AppsPage` 以 nonce 重挂载并带 `initialAppId` 直达该程序；
     **不取消会话**；工作台显示同一 `#runId` 会话进行中且可交互；
  2. 小窗随之关闭（不再双显）；离开程序页后壳层清 `appsFocus`（下次从导航进
     程序页回程序库）；
  3. 从程序库点画中画中程序的「打开」：`closePip()` 后由工作台接管，**不取消
     会话**；
  4. 返回工作台后不点画中画再切页，会话仍按未收进画中画口径取消（不出现保活
     泄漏）；
  5. 会话终态在交接后照常到达：closed 事件经 Provider 置态，工作台标签正确。
- **变异锚点**：V332、V333。

### M310 关闭小窗 / 单窗 / 归档联动 / 卸载清理边界
- **步骤**：
  (a) 画中画运行中点关闭按钮（aria-label「停止会话并关闭」、title「停止会话并
  关闭画中画」）→ 看会话停止（日志/库/进程）+ 小窗消失；
  (b) 在小窗启动中（尚无 sessionUi）点关闭 → 应取消该程序全部活动会话并关窗；
  (c) 等小窗内会话自然结束（显示 `role="status"` 「会话已结束（…）」）后看关闭
  按钮 aria-label 变「关闭画中画」→ 点关闭 → 不发取消；
  (d) 画中画挂着程序 A 时，在程序库把 A 归档 → 看小窗关闭 + 会话取消 → 已归档
  列表出现 A；对照在工作台打开会话程序时归档（未画中画）也会取消；
  (e) A 画中画运行中，切到程序页把 B 跑起来点「画中画」→ 看 A 被停 + 小窗换 B
  （单窗替换，日志与库各一行 stopped）；
  (f) 收进画中画后关闭应用（`pkill -x wmessage`）→ 重启查无残留 python 进程、
  库内 A 行为 stopped/timeout/failed 而非长期 running（强杀场景走陈旧清扫/
  进程世代口径，记录实际落值）。
- **判据**：
  1. 运行中关闭 = 先 `cancelSession(appId, runId)` 再 `closePip()`：会话落
     stopped、广播 closed 或取消收尾、python 进程组退出；已结束态关闭只关窗不
     发取消（aria-label/title 随 active 状态切换）；
  2. 启动中关闭走 `cancelSession(appId)`（runId 为空取消该程序全部活动会话）；
  3. 归档画中画中的程序：取消会话 + 关闭小窗，列表移到已归档；未画中画且正
     打开/运行的会话程序归档也取消（原口径不破）；
  4. 单窗替换（同 M308 判据 5）；`AppPipWindow` 仅渲染清洗后节点，file 在终态
     仍可点；关闭后 Provider 的 pip 清空，`isPipped` 归 false；
  5. 未收进画中画的卸载清理仍取消会话（回归）；收进画中画后关闭应用不欠脏
     进程（`ps` 核对），库内无本世代长期 running 行。
- **变异锚点**：V328（**必须 KILLED**）、V330、V331（**必须 KILLED**）。

---

## 七、区间补薄卡：services 就绪路径（`5909e697`）

> 该笔在 v0.6.0 冻结线前进入出包、不在 12-13 方案 77 笔内：修「打印 ready
> 后立刻退出的服务」在就绪路径被无条件写回 Running 的僵尸态（watcher 已记终态
> 后无人纠正 → `stop_service` 对死 pid 永远报「进程仍在运行」、并发名额永久
> 占用）。修法：就绪提升改成原子 compare-and-set，只有仍处 Starting 才写
> Running 并固化快照，否则归入「启动后立即退出」失败路径。

### M311 services 就绪路径不覆盖终态（薄卡）
- **步骤**：
  (a) 让 agent `start_service` 调起一个「打印 ready 标记后立刻退出」的短命
  命令（如 `echo READY; exit 0`，`readyPattern` 指向 READY）→ 看返回
  结果、`list_services` 列表与 `stop_service` 行为；
  (b) 对照一个持续运行的服务：正常启动 → 就绪 → 查 `service.ready` 日志 →
  停止 → 状态归位；
  (c) 再对照一个就绪超时服务（readyPattern 永不匹配且进程活着）→ 看失败归因
  仍是超时停杀类、不被改写成「启动后立即退出」。
- **判据**：
  1. 「打印 ready 后立即退出」的脚本**不被登记为 Running**：归入「启动后立即
     退出」失败路径返回错误（带真实退出码/文案）；`list_services` 无僵尸 running
     行；`stop_service` 不再出现对死 pid 的「进程仍在运行」永久拒停；并发名额
     不被占用（随后可正常起服务）；
  2. 正常服务仍原子提升 Starting→Running 并固化 stdout 尾部快照；`service.ready`
     审计（service_id/pid/elapsed_ms/stdout_head/stdout_tail）齐全；停止/就绪
     超时/提前退出路径既有归因不变（超时杀不归因成「启动后立即退出（退出码
     1）」）；
  3. 竞态面：就绪提升时状态已非 Starting（watcher 记终态 / 停止在途）一律拒
     绝提升（L1 `promote_running_refuses_when_watcher_already_marked_terminal`
     / `promote_running_refuses_while_a_stop_is_in_flight` 背书）；失败审计
     `service.start_failed` 在案。
- **变异锚点**：V336。

---

## 八、Windows 专章

- **W37 工作台 / 上架家族（Windows）**：M291–M294 在 Windows 复跑——草稿卡
  「上架」确认框与徽章切换（软确认双文案）；三栏工作台在 Windows 窗口宽度与
  字体渲染下的断点/滚动；表单字段收集与文件夹模式运行（input/ 清空走 Windows
  回收站）；结果画布「打开产物目录」走资源管理器；与 W35（跨平台程序包）相邻
  面：导入落草稿 → 上架。
- **W38 会话运行时家族（Windows）**：M295–M298 在 Windows 复跑——迁移三列
  （老库在 %APPDATA% 数据目录、中文用户名路径）；session 程序运行与动作回传；
  超时/停止后进程组回收（Windows 走 Job Object/taskkill 语义，用 tasklist 核对
  无残留 python）；环境白名单 Windows 段（SystemRoot 等在、CANARY 不可见）；
  单行/累计字节限额同构；协议变体报错文案逐字。
- **W39 聊天结果卡与程序型定时（Windows）**：M303–M307 在 Windows 复跑——
  `apps_invoke` 与聊天内嵌结果卡渲染/「打开产物目录」；程序型定时到点执行与
  系统通知（Action Center）标题/正文；`sched-status` 刷新行状态；总开关关闭时
  程序型仍跑、内容型 skip；一次性 `at:` 消费与已结束区留档。
- **W40 PiP / 窗口层级（Windows）**：M302/M308–M310 在 Windows 复跑——画中画
  小窗 z-30 在窗口失焦/重叠形态下的可见性（仅应用内浮窗，不做系统级 PiP）；
  跨页保活与未收进画中画的卸载清理；关闭即停（taskkill 后无残留）；单窗替换；
  「返回工作台」重挂载聚焦；设置壳覆盖时小窗被盖且主树 inert 的口径。

---

## 九、变异注入锚点总表（V295–V336）

方法同前轮：单编辑 → 重建 → 复跑 → 还原；前端变异走 vitest 红绿。**必须
KILLED 10 条**（V299/V307/V310/V316/V318/V325/V326/V328/V329/V331）是本批
安全/一致性主防线，回退即主症状复现。

| 锚点 | 变异注入 | 必须被哪张卡逮住 |
|---|---|---|
| V295 | `publish_core` 归档拒绝分支删（放行 archived） | M291（归档程序被上架，判据 4 红；L1 `publish_is_idempotent_for_enabled_and_rejects_archived` 红） |
| V296 | `AppInputPanel` 必填拦截删（空必填照发运行） | M293（空必填送去运行，判据 1 红；vitest 表单字段收集用例红） |
| V297 | `AppInputPanel` number 校验删（非有限值不拦） | M293（非数字被提交，判据 1 红；同条 vitest 红）→ 执行勘误：type=number 清洗使 UI 不可达、原用例不红；补 `AppInputPanel.test.tsx` 后红（见 V297 台账） |
| V298 | `RunResultView` 失败判定恒成功（`failed = false`） | M294（exit!=0 显示「运行完成」，判据 2 红；vitest 脚本失败用例红） |
| V299 | `spawn_python_session` 摘掉共享沙箱环境裁剪（不调 `apply_child_env`） | M298（CANARY 泄进 session 进程，判据 4 红；L1 `session_shares_sandbox_env_allowlist` 红；**必须 KILLED**） |
| V300 | `validate_runtime` 恒 Ok（非 batch/session 放行） | M295（非法 runtime 被落库/导入，判据 2 红；L1 `invalid_runtime_is_rejected_on_create_update_and_tool_args` + `load_rejects_invalid_runtime` 红） |
| V301 | `SessionMachine` 的 ready 协议版本闸删 | M297（protocol=2 会话照跑，判据 1 红；L1 `machine_rejects_unsupported_protocol_version` 红） |
| V302 | `read_lines_capped` 超长行不产 TooLong（截断续读） | M297（>64KB 单行不终止，判据 3 红；L1 `read_lines_capped_splits_lines_and_flags_overlong` + `run_fails_on_overlong_line` 红） |
| V303 | `SessionMachine` 的 ui 累计字节闸删 | M297（ui 超 256KB 不终止，判据 3 红；L1 `machine_enforces_ui_byte_budget` 红） |
| V304 | 连续非法行计数不清零 / 阈值放大 | M297（合法行后误终止或永不终止，判据 2 红；L1 `machine_terminates_after_consecutive_invalid_and_resets_on_valid` 红） |
| V305 | `session::run` 的 cancel 令牌判定删（只认 stop） | M298（停止会话不生效，判据 2/3 红；L1 `run_stops_on_cancel_token` 红） |
| V306 | `apps_run` 的 session 分流删（恒走 batch） | M296（session 程序无会话链，判据 1 红；实机无 `apps-session` 事件） |
| V307 | `sanitize_file_node` 越界闸删（原样返回 file 节点） | M301（越界路径到前端，判据 1 红；L1 `file_node_outside_output_is_replaced_with_refusal_text` + `file_node_rejects_symlink_escape` 红；**必须 KILLED**） |
| V308 | `sanitize_node` 的 card.children 递归清洗删 | M301（card 内越界 file 漏网，判据 3 红；L1 `malformed_nodes_and_children_are_rejected_safely` 红） |
| V309 | `emit_session_ui` 拒绝审计不写 | M301（rejected>0 无 `apps.session_ui_rejected` 行，判据 2 红） |
| V310 | `prepare_action` 动作白名单校验删（不查 allowed） | M300（未声明动作照转发，判据 3 红；L1 `prepare_action_only_forwards_declared_actions_within_size` 红；**必须 KILLED**） |
| V311 | `action_name_of` 的 64 字符上限删 | M300（超长动作名可收集/转发，判据 3 红；L1 `action_name_rejects_empty_and_overlong` 红） |
| V312 | `SessionUiView` 的 ended 禁用删（输入/按钮可继续操作） | M300（结束后仍可操作，判据 5 红；vitest 「会话结束后输入与动作按钮全部禁用，file 仍可打开」红） |
| V313 | `SessionUiView.actionNameOf` 优先级反转（id 先于 action） | M300（覆盖语义反，判据 1 红；vitest action 优先用例红） |
| V314 | `SessionUiView.collectPayload` 的 number 不转数字 | M300（payload 类型错，判据 1 红；同条 vitest 红） |
| V315 | `SessionUiView` 未知节点降级删（default 不渲染） | M299（未知节点无降级提示，判据 3 红；vitest 未知节点用例红） |
| V316 | `validate_invocable_app` 的 session 拒删 | M304（session 程序被聊天直跑，判据 2 红；L1 `validate_invocable_app_rejects_archived_and_session` 红；**必须 KILLED**） |
| V317 | `validate_invocable_app` 的归档拒删 | M304（归档程序可被聊天跑，判据 2 红；同一 L1 红） |
| V318 | `tool_apps_invoke` 的 `ensure_py_enabled` 闸删 | M304（Python 开关关仍能跑，判据 3 红；**必须 KILLED**） |
| V319 | `build_result_card` 的 4000B/非对象截断闸删 | M305（超限 result 原样进卡，判据 2 红；L1 `result_card_truncates_oversize_or_non_object_result` 红） |
| V320 | `turn_record` 无卡片也写 `"card":null` 键 | M305（记录出现空 card 键，判据 4 红；L1 `tool_done_card_persists_only_when_present` 红） |
| V321 | `bot_model_loop` 的 done 载荷不附 card 块 | M303（聊天内嵌结果卡不出现，判据 2 红） |
| V322 | `normalize_app_params` 的对象/64KB 校验删 | M306（坏参数/超大参数被收，判据 5 红；L1 `normalize_app_params_rules` 红） |
| V323 | `ScheduleEntryEditor` 的 appParams 校验删（不拦提交） | M306（坏 JSON 可提交，判据 2 红；vitest 程序参数非法用例红） |
| V324 | `SchedulePage` 程序型隐藏预演切换条件删 | M306（程序型行出现预演按钮，判据 4 红；vitest 程序型作业行用例红） |
| V325 | `classify_job` 的 `bot_on \|\| job.is_app_job()` 删 | M307（总开关关时程序型到点不触发，判据 5 红；L1 `classify_job_app_kind_ignores_bot_switch` 红；**必须 KILLED**） |
| V326 | `finish_app_job` 收尾广播提前到 finalize 前 | M307（前端刷新拿到未消费的作业行，判据 6 红；L1 `app_job_done_broadcast_comes_after_finalize` 红；**必须 KILLED**） |
| V327 | 程序型作业 `finalize_job_run` 传 `card_id = Some(...)` | M307（历史行 card_id 非 NULL，判据 3 红） |
| V328 | `openPip` 单窗替换不取消旧会话 | M310（换程序后旧会话无声在跑，判据 4 红；vitest 单窗替换用例红；**必须 KILLED**） |
| V329 | `AppsPage` 卸载清理不判 `isPipped` | M308（跨页保活被误杀 / 未画中画也不取消，判据 4 红；vitest 跨页保活 + 未收进画中画卸载用例红；**必须 KILLED**） |
| V330 | `AppsPage.handleArchive` 的 pipped 分支删 | M310（归档画中画程序后小窗/会话残留，判据 3 红；vitest 归档画中画用例红） |
| V331 | `AppPipWindow.handleClose` 运行中不取消（只 closePip） | M310（关窗后会话继续跑，判据 1 红；vitest 关闭小窗停止会话用例红；**必须 KILLED**） |
| V332 | `AppPipWindow.handleExpand` 返回工作台误取消会话 | M309（返回工作台后会话被停，判据 1 红；vitest 返回工作台用例红） |
| V333 | `AppsPage.onOpen` 不 closePip | M309（工作台接管后小窗双显，判据 3 红；vitest 程序库打开画中画程序用例红） |
| V334 | `AppsSessionContext` 的 closed 不置 ended（或迟到 ui 不忽略） | M302（会话结束不置终态/被迟到 ui 复活，判据 5 红；vitest closed 置终态用例红） |
| V335 | `SessionLifecycleGuard::drop` 不广播 closed | M302（实机会话结束界面卡「进行中」，判据 2 红） |
| V336 | `promote_running` 恒 true（不检查 Starting） | M311（就绪后把已退出的服务覆盖回 Running，判据 1 红；L1 `promote_running_refuses_when_watcher_already_marked_terminal` + `print_and_exit_script_is_never_registered_as_running` 红） |

---

## 十、结果回填位

### S0 环境搭建记录

- **实际基线**：`df27c864`（2026-12-16 08:49:14 +0800，`feat(apps): 程序工作台改造
  PiP 画中画`）；执行期无新增提交，跑完后 F-1 修复（`AppsPage.tsx`/`AppWorkspace.tsx`/
  `HistoryRail.tsx` + `AppsPage.test.tsx` 回归用例）与 V329 补锚点回归用例提交为
  `4994e51b`，本方案回填与门禁登记提交为 `23c9ea9b`；临时 env 钥匙串补丁已还原。
  逐卡结论对应实际验证代码 = `df27c864` + `4994e51b`。
- **构建形态**：`npm run build`（vite build，约 2.8s）→ `cd src-tauri && cargo
  build --features tauri/custom-protocol`（增量约 13–14s，产物
  `src-tauri/target/debug/wmessage`）；启动时加载仓外 `~/smokedata-1216/env.sh`
  （临时密钥环境变量，0600，跑完删除）。前置门禁 `bash scripts/test-all.sh` 全绿
  （cargo nextest 2853/0 + vitest 1358 + 审计脚本，约 110s，日志
  `~/smokedata-1216/test-all.log`）。
- **数据目录**：`app_data_dir | path=/Users/renshi/Library/Application Support/com.renshi.wmessage`
  （bot.log 首部原样抄录）；库 `.../wmessage.db`；程序目录 `.../apps/<id>/`。
- **样例程序**：`smoke-batch-form`（冒烟表单程序）/ `smoke-batch-folder`（文件夹）/
  `smoke-batch-fail`（失败 exit 2）/ `smoke-batch-timeout`（超时，`timeout_secs=1`）
  / `smoke-session-echo`（会话回显）/ `smoke-session-echo2`（回显二）/
  `smoke-check-1024-2`（检查）/ `smoke-quiet`（无摘要）/ `smoke-big-result`（大结果）
  / `smoke-slow`（sleep 3）。源码与协议变体放仓外 `~/smokedata-1216/apps_src/` 与
  `~/smokedata-1216/variants/`（v_protocol2 / v_bad3 / v_bad2good2 / v_overlong /
  v_uibudget / v_error / v_error_nomsg / v_early_exit / v_early_nostderr / v_ping /
  v_nodes / v_empty_nodes / v_timeout / v_env_probe / v_actions / v_file_escape /
  v_overlong_action / v_slowstart）。M295(d) 往返产物：导出包
  `~/smokedata-1216/pkg/smoke-session-echo-export.zip`（含 `exported/manifest.json`），
  导入草稿 `smoke-session-echo-2`（session）与 `smoke-session-echo-3`（老包 batch），
  非法 runtime 包 `pkg-bad-runtime.zip` 被拒无残留（`pkg-old-noruntime.zip` 为老包）。
- **测试夹具**：M307 异常态夹具直接写入 `scheduled_jobs`（`job-fail-001` /
  `job-runnererr-001` / `job-arch-001` / `job-session-001` / `job-missing-001` /
  `job-noid-001` / `job-retry-001` / `job-slow-001` / `job-pygate-001` 等，均仓外
  测试数据）；通知通过轮询 `effect_queue` 捕获 payload；重试等待用 `retry_at`
  时间推进，M310(f) 陈旧 running 清扫用 `started_at` 前推 3h（90157 落 failed，
  duration_ms=10837977ms 为推进产物）；一次性作业成功父行由 finalize 消费删行属
  预期。测试数据有意保留：上述新增程序/导入草稿、夹具作业行与大量 smoke
  `app_runs` 行（可按需清理）。
- **环境阻塞与还原**：重建 debug 二进制后 macOS 钥匙串 ACL 弹窗阻塞启动 → 临时
  env 回退补丁（`src-tauri/src/bot/config/keyring.rs` 读 `WM_SMOKE_LLM_KEY` /
  `WM_SMOKE_VENDOR`，`src-tauri/src/bot/mcp/secrets.rs` System 分支跳过钥匙串）+
  仓外 `env.sh` 启动；补丁**已 `git checkout --` 还原**，`env.sh` 跑完删除。原生
  保存/打开对话框经 AX 树 + `Cmd+Shift+G` 路径粘贴 + `key code 36` + 点 Save/Open
  自动化；原生确认框（归档/上架）用 cliclick 点 `action-button-1`。临时改过并
  **均已还原**：`smoke-session-echo` timeout 2s→120；归档的 `smoke-check-1024-2` 与
  `smoke-session-echo` 恢复 enabled；`smoke-batch-fail/app.py` 移走已还原；
  `py-enabled.flag` 移走已还原；`bot-enabled.flag` 移走已还原；`bot-config.json`
  `permMode=ask`→`yolo`。`services-enabled.flag` 未动。M292 补跑另：备份库
  （`~/smokedata-1216/backup/wmessage-pre-m292.db` 与 `bot-config-pre-m292.json`）
  →全部 17 条归档看空态→预置 `apps/m292-manual-1/app.py` 手工上架→还原库
  （draft 4 / enabled 13）并删该目录；补跑再次临时套用 env 回退补丁启动，测完
  已再次 `git checkout --` 还原两文件、删 `env.sh` 并重编干净二进制。

### 主卡

| 卡 | 结果 | 证据（事件行 / 库证输出） | 备注 |
|---|---|---|---|
| M291 | PASS | 确认框双文案（无成功记录提示先试跑 / 有成功记录后文案简化）；取消不发 `apps_publish`；确认后落库 `status=enabled`、`enabled_at`/`updated_at` 更新且 `app_versions` 计数不变；已启用卡/工作台无「上架」按钮；`smoke-check-1024-2` 归档→恢复→上架通；重复上架幂等与归档拒文由 L1 `publish_is_idempotent_for_enabled_and_rejects_archived` 背书 | 判据 4 归档直调由 L1 背书；无审计事件属诚实清单 |
| M292 | PASS（补跑） | 卡片主按钮「打开」/图标键 aria-label、草稿徽章/「最长…」元数据、上次运行状态线；工作台 xl 三栏→lg 两栏→更窄单栏切换；右栏运行记录/版本页签常驻与空态；已归档视图；归档/彻底删除确认框文案；恢复最后一条归档后开关不消失。**补跑（判据 4/6）**：全部 17 条归档后空态——标题「程序」、无「N 个」徽章、「运行不连大模型，零成本」、已归档开关「已归档 17」、头部「导入程序」「上架程序」、空态「还没有程序」+描述「把 app.py 放进 data/apps/<id>/ 目录，点「上架程序」登记即可」+行动钮「上架程序」；点空态行动钮开手工弹窗——标题「上架程序」、提示「脚本须已放在 data/apps/<id>/ 下；上架只登记元数据并检查脚本可读」、字段 ID/名称/图标（默认 📦）/输入模式（文件夹、表单）/说明/单次运行时长（秒）、按钮「取消」「确认上架」；时长填 1.5 提交 → 弹窗内 alert「单次运行时长填非负整数秒，或留空用内置默认」不关窗且库内该 id count=0；改 45 提交 → 弹窗关闭新卡片「M292 手工上架」（尚未运行 / 最长 45 秒 / 文件夹）+头部「1 个」，已归档 17 仍在；库证 apps 行 status=enabled、timeout_secs=45、input_schema={"kind":"folder"}、runtime=batch、enabled_at 非空，app_versions 1 条 source=create，目录补齐 data/input/output | 补跑：预置 `apps/m292-manual-1/app.py`（输出 `##RESULT##` 摘要）→备份库→归档 17 条→点验→还原库（draft 4 / enabled 13）并删测试目录与 env.sh；瞬态按钮「上架中…」未捕获（初始「确认上架」已观察）；`apps_create` 代码无 audit_event，无创建审计行（判据用 UI+库证） |
| M293 | PASS | 必填为空 `role=alert`「请填写「…」」且不发 `apps_run`；number 字段为 `type="number"`，实机输入非法/溢出串被控件清洗为空串、触发的是必填提示「请填写「…」」（2026-12-17 勘误：原记「必须是数字」不实，`Number.isFinite` 分支经 UI 不可达，由 `AppInputPanel.test.tsx` 临时改 text 构造非有限值钉住）；合法提交 number 转数字、空可选不写、params 为 JSON 串、运行中「运行中…」disabled；文件夹模式清空 input→选文件导入→运行；取消选择显示「已清空「…」的 input/，没有选择文件，本次未运行。」横幅；无字段提示与使用说明展开收起 | 表单/文件夹/无字段三态均实机 |
| M294 | PASS（修复后） | 空态两引导句与上次运行线；成功结果卡（标题/耗时/#runId/summary/resultJson 键值表/stdout·stderr 折叠/打开产物目录）；exit 2 显示「运行失败」不谎报完成；失败/超时显示被砍；版本页签快照/来源/回滚确认框/回滚新快照来源=回滚/最新版无回滚钮；读取失败错误态（vitest）。**首跑发现 F-1**：超时/失败后右栏运行记录不自动刷新 → 修复 `AppsPage` `runEpoch` + `AppWorkspace`/`HistoryRail` `refreshKey` + 回归用例「运行失败（apps_run 报错）后右栏运行记录也自动刷新出新记录」；重建后实机复验：超时 run 90162 结束后右栏自动出现 `12-17 01:06` 新行（旧行仍在下），无需手动刷新 | F-1 修复已提交 `4994e51b`；验证 = `df27c864` + `4994e51b` |
| M295 | PASS | (a) 三列迁移与老行默认 batch 核对（列缺失形态由 L1 `legacy_rows_default_to_batch_after_schema_migration` 背书）；(b) `apps_create`/`apps_update_files` 缺省 batch、`runtime:"session"` 通、非法 `rt` 拒；只改 timeout 保持 runtime；(c) 版本快照带 runtime 且回滚恢复 runtime、timeoutSecs 保持当前值；(d) 导出 zip manifest `formatVersion=1`、`runtime="session"`；改名导入 `smoke-session-echo-2` draft runtime=session（`apps.package_imported`）；删 runtime 老包导入 `smoke-session-echo-3` runtime=batch；非法 `runtime:"rt"` 包 inspect 拒「参数校验失败：runtime=rt（runtime 只接受 batch 或 session）」（`apps.package_rejected` stage=inspect，库 count=0、apps 目录不存在）；(e) 运行行 kind 与 `apps.run_started` kind/timeout_secs 核对 | (d) 往返在本轮补跑完成；验证提交 = `df27c864` + `4994e51b` |
| M296 | PASS | `smoke-session-echo` 工作台 90111：启动中「会话启动中…」→ 首个 ui 换会话卡「「冒烟会话回显」会话」+#90111+「进行中」+「画中画」+「停止会话」；8 节点按数据渲染；input/按钮/回车/select 送 action payload（number 转数字）；ui 全量替换 seq 递增；done → `app_runs` ok + 真实耗时、`apps.run_finished` 带 app/run_id/status=ok/duration_ms、closed → 「会话已结束（完成）」、输入/按钮禁用 file 仍可点；结果卡「运行完成」；日志 kind=session timeout_secs、运行期间无 openai 调用、无残留 python、无 running 行 | — |
| M297 | PASS | 10 变体全跑：90112 protocol=2 failed「会话协议版本不支持：2（本机支持 1）」；90113 bad2-good2-bad2 ok；90114 连续 3 行非 JSON failed「连续 3 行协议消息不是合法 JSON，会话已终止」；90115 单行>64KB failed「协议单行超过 65536 字节上限，会话已终止」且会话卡已结束（失败）；90116 ui>256KB failed「会话 UI 消息总量超过 262144 字节上限，已终止」；90117 error boom failed summary=boom；90118 error 无 message failed「程序报告了错误」；90119 exit 3 failed「会话进程提前退出（exit code=3），未收到 done/error：stderr 诊断行 early exit」；90121 exit 4 无 stderr failed「…exit code=4），未收到 done/error」无冒号段；90120 未知 type ping 忽略后点击继续 done ok。脚本失败支 `apps.run_finished` 带 app 键；无 python 残留 | — |
| M298 | PASS | 90122 timeout 2046ms「会话超时（2s）已强制终止」status=timeout（无 app 键）；90123 停止 stopped 2194ms、会话卡「会话已结束（已停止）」且不弹错误；90124 返回程序库 stopped 2195ms；v_env_probe 90125：has_WM_SESSION_HOST_SECRET=false、has_WM_SMOKE_LLM_KEY=false、has_PATH=true、net=blocked:PermissionError；并发：90158 会话画中画常驻时 batch 90159 ok 67ms，关闭小窗 90158 stopped 后 90160 ok | >2 并发排队/报忙未构造（L1 gate 测试背书）；重复取消/无会话返回 0 由 L1 背书；超时右栏刷新见 M294 修复复验 |
| M299 | PASS | v_nodes 90126 触发 WARN `apps.session_ui_rejected` rejected=2（缺 path/缺 type 被清洗）；8 节点逐一核对：text 原文显示 `<b>`/`<script>` 无弹窗无脚本；input 三 kind（select 空值显「请选择」）；button 确定启用、disabled=1 不可用；card 容器；table key/label/空值「—」/数组行；list 字符串/数字/对象；progress 42%/100%/0；file 无 label 显 result.txt；未知 type webview 降级「[不支持的节点类型：webview]」不影响其余节点；v_empty_nodes 90127 先显「当前界面为空」后脚本无 done exit(0) → 失败（提前退出 exit code=0） | 判据 4 `domSinkGuard`/`audit_no_eval` 门禁绿；前端未知节点降级文案由 vitest 背书 |
| M300 | PASS | v_actions 90128/90129：按钮点击 payload 为全部 input 键值（number 合法转数字 5、空串保留、递归 card child、select 新值入 payload）；`action` 优先 `id`（both=v2x）；缺 action 用 id（empty）回车触发；输入框改值回车；v_overlong_action 90130 65 字符动作名界面 alert「参数校验失败：action=…（动作名需 1–64 个字符）」；会话结束后输入/按钮 disabled（file 仍 enabled=1）；每次 ui 刷新动作集 | 判据 3 未声明动作/空动作名/超大 payload 直调面由 L1 `prepare_action_only_forwards_declared_actions_within_size` + `action_name_rejects_empty_and_overlong` 背书 |
| M301 | PASS | v_file_escape 90131 触发 WARN `apps.session_ui_rejected` rejected=9（合法 ui 无该日志）；合法 result.txt 与 card 内 sub/inner.txt 渲染按钮并打开 TextEdit；越界 9 项（../secret.txt、/etc/passwd、sub/../../x、空白、缺 path、NUL、symlink esc.txt、嵌套 ../nested.txt、./sub/../result.txt）全部替换为「⛔ 已拒绝越界的文件路径」且不回显路径；点不存在 missing.txt 界面 alert「文件 IO 错误：产物文件不存在：missing.txt」 | 步骤标注 `./sub/../result.txt` 为规范化对照，但实现按判据 1「含 `..` 一律替换」拒绝（不解析中间 `..`），记口径差异不阻断；`open_file` 二次校验由 L1 背书 |
| M302 | PASS | 会话卡进行中/启动中/终态文案与两按钮隐藏（90149/90150/90127 等可见）；停止 90123 终态；离开工作台 90124 stopped；运行中切聊天页卸载 → 90132 stopped 2224ms 无 python；结束后 SessionUiView 全部 disabled（file 仍可点）；强制退出无 done 90127 → failed 终态兜底（见 M299） | 判据 4 迟到 ui 忽略 / closed 匹配由 L2 vitest 背书；判据 5 由 M299+90127 佐证 |
| M303 | PASS | `apps_list` + `apps_invoke smoke-batch-form` params {"name":"张三","count":3} → 90133 ok 68ms：日志 `apps.invoke` app=… paramsBytes=27、`apps.run_started` kind=batch timeout_secs=30、`apps.run_finished` ok；tool.return 文本逐字（程序「冒烟表单程序」运行完成（runId #90133，耗时 0.1s）+摘要+结果+产物目录）；聊天内嵌卡（冒烟表单程序/完成/90133/摘要/键值/打开产物目录）；模型复述；消息表 tools 列中 apps_invoke 带 `card`（11 键无绝对路径），普通工具无 card 键；90134 传对象 JSON 字符串被解析为对象；90135 smoke-batch-folder 缺省 params paramsBytes=0、摘要「文件夹程序完成 1 个文件」；点「打开产物目录」调 `apps_open_output` 打开并 reveal `apps/smoke-batch-form/output` | 实跑当时 `apps_open_output` 只开 `output/` 根并 reveal（未传 runId）——2026-12-17 小账收口：增可选 `runId`，聊天卡/工作台结果卡传 runId 直达 `output/<runId>/`（目录不在/越界 symlink 回落根，仍用 reveal 定位目标目录），程序库/工作台根入口缺省开 `output/` 根；70 工具/schema 文案由代码+L1 佐证 |
| M304 | PASS | (a) 临时归档 smoke-check-1024-2 后 `apps_invoke` denied「apps_invoke：程序「冒烟检查」已归档，不可运行」，`apps.invoke` 审计仍写，无新 run 行/output；(b) session smoke-session-echo denied「apps_invoke：程序「冒烟会话回显」是常驻会话程序，聊天内暂只支持一次性程序；请到程序页工作台打开交互」，无 run 行；(c) permMode=ask + 移走 py-enabled.flag：工作台运行弹「参数校验失败：pythonEnabled=false（Python 编程未开启：请到设置页「机器人设置」打开「允许机器人执行 Python」（或将授权模式切为 yolo））」；聊天 `apps_invoke` denied「无法运行程序：Python 编程未开启：…」，无确认弹窗，无 run 行；(d) no-such-app 拒「未找到程序「no-such-app」（先用 apps_list 查可用程序）」；params 传 "not json"/"[1]"/"123" 均拒「params 必须是 JSON 对象（表单字段键值）」；(e) smoke-batch-fail 90136 failed 68ms、WARN `apps.invoke_failed` app/run_id=90136/exit=2、tool.return「程序「冒烟失败程序」运行失败（退出码 2，runId #90136，耗时 0.1s）：❌ 校验失败：input/缺失.xlsx」、失败内嵌卡、tools 持久化失败卡 runId=90136 status=failed；(f) 移走 app.py → WARN `apps.invoke_failed` reason=脚本文件不存在…、tool.return「运行未完成：…」、失败卡 runId=null 不显 `#`、无新 run 行/output；已还原 | 非 JSON 解析错分支与「或对象 JSON 字符串」文案由 L1 背书（模型把字符串多包一层成为合法 JSON，实机走对象校验分支）；归档/py flag/app.py 均已还原 |
| M305 | PASS | 历史还原口径：card 随 bot_messages.tools 持久化（M303 90133 行核对），重启后气泡内嵌卡渲染由 MessageList/AppResultCard 单测背书（实机重启后未复看）；extras 90137：result 对象 summary+a..g → 卡 result 非 null、resultTruncated=false、truncated=false，UI「另有 1 项结果字段未展示」、单值 250 字符截断带 `…`，模型文本 result 356 字符未截；huge 90139：result=null、resultTruncated=true、truncated=true、summary=「huge 完成」，UI 同时显「结果较长，本卡未完整展示」+「输出超过 64KB 上限，仅保留开头部分」，模型文本结果 JSON 截到 1200 字符；tools 持久化仅带卡工具写 card，无 `"card":null`；失败卡无 runId 不显编号（M304(f)）；claims_patterns 含「已运行程序/程序已运行/已调用程序/程序已调用」由代码核对 | 首次 huge 变体把 `##RESULT##` 打在 70KB stdout 之后被 64KB 截断而丢结果（脚本构造顺序问题，非缺陷），改先打 RESULT 再冲输出后 90139 通过 |
| M306 | PASS | 作业类型切换逐字核对：「定时作业类型」（机器人任务/运行程序）、「选择程序」（首项「选择要运行的程序…」，下拉 10 个一次性程序、已过滤 2 个 session、含草稿）、「程序参数（JSON，可选）」placeholder 逐字；坏 JSON `{bad` →「程序参数不是合法 JSON」；`[]`/`"abc"` →「程序参数必须是 JSON 对象（键值）」；role=alert 且「确认保存」disabled；预览行「12-17 09:00 一次，到点自动运行程序「冒烟表单程序」（不调用大模型）」逐字；提交落库 kind=app app_id=smoke-batch-form app_params={"count":2,"name":"张三"} content=运行程序「冒烟表单程序」，审计 `scheduled_job_create` jobId/schedule/kind；行展示标签「程序」、详情「程序：冒烟表单程序」、无「自动」预演切换按钮；编辑回填类型/程序/参数，改参保存 app_params 更新；切回机器人任务保存 kind=content、app_id 空、app_params NULL | 实机当时 `scheduled_job_update` 审计行仅 jobId（无 schedule/kind），与判据文案轻微出入记备注——2026-12-17 小账收口：已补 `schedule`/`kind` 字段对齐 `scheduled_job_create`；无可用提示与后端拒文由 L1 `normalize_app_params_rules`/`normalize_job_kind_rules` 等背书 |
| M307 | PASS | 立即执行 smoke-batch-form 90140 ok 66ms：`sched_job_run`→`apps.run_started` batch→`apps.run_finished` ok→`sched_job_done` id/app/run_id=90140，无 LLM 调用、无任务卡；一次性 at 成功父行消费并出现「已结束的一次性作业（执行记录留档 30 天）」；`scheduled_job_runs` 行 card_id NULL、status ok、duration_ms 66、summary「定时张三 的表单程序完成」、job_content/job_schedule 留档；通知捕获：job-params 90143 title「⏰ 定时程序完成：运行程序「冒烟表单程序」-带摘要」body「定时参数 的表单程序完成」key `sched_done`；job-fail 90142 failed：WARN `sched_job_err` app/reason=❌ 校验失败…、通知「⏰ 定时程序失败：运行程序「冒烟失败程序」」body 同原因、历史 fail summary=reason；job-runnererr 缺 app.py → `sched_job_err` reason=脚本文件不存在…、无 run 行、通知 body 120 字截断带 `…`；job-arch → reason=程序「冒烟检查」已归档，不可运行；job-session → reason=…常驻会话程序，定时作业只支持一次性程序；…；job-missing → 未找到程序；job-noid → 缺少程序 id；job-pygate → 无法运行程序：Python 编程未开启…；以上均无 `apps.run_started`；总开关关闭：内容型立即执行 → `sched_job_skip`「机器人开关未开启」tasks 保持 35，程序型 90144 ok 并通知照发；慢作业 job-slow 90147 ok 3056ms，连点 3 次仅 1 次运行 1 条历史；job-retry-001（retry_max=1 pause_on_failure=1）90145 failed → `sched_job_retry`「第 1/1 次重试已排（5 分钟后）」DB retry_count=1 retry_at=now+300000；时间推进后重试 90146 failed → `sched_job_autopaused`、通知「⏸ 定时任务已自动暂停：运行程序「冒烟失败程序」-重试暂停」body「执行重试用尽仍失败；已暂停该定时任务，检查后在模块中恢复」、DB enabled=0、历史 2 条 fail；运行中行显「执行中…」、完成后「上次 刚刚 成功」 | 到点 Held / 过期不删、30s 扫描撞车跳过、`sched-status` started/done/failed 形态、finalize 先于广播、`schedule_overview` 字段由 L1（`classify_job_due_held_when_bot_off`/`classify_job_expired_at_is_deleted_only_when_enabled`/`app_job_done_broadcast_comes_after_finalize`）与代码背书；夹具直接写库与 retry_at/started_at 时间推进属测试构造（见 S0） |
| M308 | PASS | 90149 工作台会话卡点「画中画」→ 回程序库右下小窗「冒烟会话回显/会话 #90149/返回工作台/停止会话并关闭」+ 完整 SessionUiView；小窗内输入「pip里发送」点发送 → echo 更新「收到动作 submit：{"choice":"","msg":"pip里发送","num":7}」；v_slowstart 90150：工作台先「会话启动中…」+两按钮，0.35s 内点画中画 → 小窗「会话启动中…」+两按钮，2.5s 后首个 ui 渲染「慢启动会话就绪/退出」；小窗挂着切到聊天页仍能交互更新；未画中画卸载取消由 M302 90132 与 M309 90149 stopped 佐证；单窗替换见 M310(e) | 定时/任务/设置页未逐屏点验（共享 Provider 与设置壳 z-60/inert 为结构口径，由代码与 vitest 背书） |
| M309 | PASS | (a) 聊天页小窗点「返回工作台」→ 小窗消失、直达 smoke-session-echo 工作台同一 #90149 进行中可交互；(b) 小窗 #90154（echo2）挂着时从程序库点 echo2「打开」→ 小窗收起、工作台接管 #90154（DB 仍 running），发「接管后发送」echo 更新，点退出 → 90154 ok 17753ms；(c) 返回工作台后不点画中画切到定时页 → 90149 stopped 39467ms；(d) 90154 closed 终态正常到达：会话已结束（完成）/运行完成/会话正常结束 | 重挂载时未提交输入值按最新 ui 重建重置（设计口径，记观感） |
| M310 | PASS | (a) 小窗运行中点「停止会话并关闭」→ 90151 stopped 3132ms、小窗消失、无 python；(b) 启动中（v_slowstart 无 ui）点停止并关闭 → 90152 stopped 1043ms、小窗消失、无残留；(c) 小窗会话自然结束 90150 ok 9764ms → 显「会话已结束（完成）」、按钮变「关闭画中画」，点之心窗消失、DB 仍 ok 未取消；(d) 画中画运行中 90155 归档 smoke-session-echo → 原生确认后小窗关闭、90155 stopped 7971ms、status archived、已归档计数 1、见恢复/彻底删除；恢复后 status=draft 再 sqlite 设回 enabled；对照工作台未画中画运行中归档 90156 stopped 3390ms；(e) 单窗替换：90153 画中画中开 echo2 跑 90154 点画中画 → 90153 stopped 7315ms、小窗换「冒烟会话回显二 #90154」；(f) 画中画 90157 运行中 `pkill -x wmessage` → python 随父退出无残留；重启后 90157 仍 running（清扫阈值 2h 且世代不同才清），把 started_at 前推 3h 后打开工作台读历史触发清扫 → 90157 failed summary「进程中断（未回写结果）」、日志「[apps] 清扫陈旧运行行：1 行由 running 标成失败」 | (f) 为时间推进验证（duration_ms=10837977ms 属推进产物）；实际落值 failed/进程中断（非 stopped/timeout），按实测记录 |
| M311 | PASS | (a) start_service svc_7df1b5bc pid=211（python3 print READY 后 exit 0）→ `service.started` → `service.exited` exit_code=0 uptime_ms=43 → WARN `service.start_failed` reason=服务「python3」启动后立即退出（退出码 0）。stdout: READY；tool.return「启动失败：…」；list_services 行 state=exited（无僵尸 running）；stop_service 返回 method=already_exited/stopped=false（无「进程仍在运行」永久拒停）；紧接 (b) 起服务成功证明并发名额未占；(b) svc_371adf8c pid=855（sleep 60 + READY）→ `service.started` → `service.ready` service_id/pid=855/elapsed_ms=109/stdout_head=READY\n/stdout_tail=READY\n；list_services state=running 带 readySnapshot；stop_service SIGTERM stopped=true；`service.exited` stop_reason=tool；`service.stopped` SIGTERM；list 复查 state=exited；(c) svc_90c412ab pid=1257（sleep 30，NEVERMATCH，timeout 2s）→ `service.started` → `service.exited` stop_reason=ready_timeout → `service.stopped` SIGTERM → WARN `service.start_failed` reason=服务「python3」在 2s 内未就绪，已停止。list state=exited 无残留；未改写成「启动后立即退出（退出码 1）」 | 判据 3 竞态由 L1 `promote_running_refuses_when_watcher_already_marked_terminal` + `promote_running_refuses_while_a_stop_is_in_flight` 背书 |
| W37–W40 | 未跑 | — | 本机 macOS 跑不了，随 Windows 总缺口（C-2 挂账）排期 |

### 变异执行台账

**2026-12-17 实机轮（macOS arm64）**：
- **首轮 10 条必须 KILLED**：Rust 7 条走 L1 红绿（V299/V307/V310/V316/V325/V326
  定向 `cargo test --lib` 红→还原绿；V318 无 L1 用例，按方案判据走实机：变异重建
  二进制后在 ask 档 + 移走 `py-enabled.flag` 下 `apps_invoke` 直接跑成功（run 90161
  ok），对照组同条件 denied），前端 3 条走 vitest 红绿（V328/V331 命中既有用例；
  V329 字面变异在原有用例下存活，补回归用例后红）= **10/10 KILLED**。
- **补跑 32 条非必须杀**（同日；API key 临时写进仓外 `env.sh` + env 回退补丁启动，
  跑完还原补丁/库并重编干净二进制）：Rust L1 14 条（V295/V300/V301/V302/V303/V304/
  V305/V308/V311/V317/V319/V320/V322/V336 定向 `cargo test --lib` 红→还原）；
  前端 vitest 13 条（V296/V298/V312/V313/V314/V315/V323/V324/V330/V332/V333/V334
  命中既有用例红；V297 原用例只测合法 number 转换→存活，补
  `src/components/AppsPage/AppInputPanel.test.tsx` 非有限值用例后红）；实机 5 条
  （V306/V309/V321/V327/V335，变异重建二进制 + AX/聊天操作 + 日志/库证，见下表；
  V335 实际症状为超时终态标签退化成「运行失败」，正常 done 有 `finishSession` 兜底
  不卡「进行中」，与锚点表预告不同）→ **合计 42/42 KILLED**。

| 锚点 | 判定 | 一句话证据 |
|---|---|---|
| V295 | **KILLED** | 删 `publish_core` 归档拒绝分支 → `publish_is_idempotent_for_enabled_and_rejects_archived` RED（归档可上架/`unwrap_err` 得 Ok）；还原后绿 |
| V296 | **KILLED** | 删 `AppInputPanel` 必填拦截 → vitest「表单字段收集：必填为空当场拦下…」RED（空必填照发运行）；还原后绿 |
| V297 | **KILLED（补测）** | 删 `AppInputPanel` number 校验 → 既有 vitest「表单字段收集…」仍绿（存活：只测合法 number 转换；jsdom/WKWebView 的 type=number 把非法/溢出串清洗为空串，UI 不可达，原表「同条 vitest 红」不确）→ 新增 `AppInputPanel.test.tsx`「number 字段收到非有限值时当场拦下，不提交 NaN」后该变异 RED；还原后新用例绿 |
| V298 | **KILLED** | `RunResultView` 的 `failed = false` → vitest「脚本失败（exit_code!=0）结果画布显示失败态，不谎报运行完成」RED；还原后绿 |
| V299 | **KILLED** | 摘除 `spawn_sandboxed_python` 的 `apply_child_env(&mut cmd)` → `session_shares_sandbox_env_allowlist` RED（leak=true）；还原后绿 |
| V300 | **KILLED** | `validate_runtime` 恒 Ok → `invalid_runtime_is_rejected_on_create_update_and_tool_args` + `load_rejects_invalid_runtime` 双 RED；还原后绿 |
| V301 | **KILLED** | 删 `SessionMachine` ready 协议版本闸 → `machine_rejects_unsupported_protocol_version` RED（left Continue vs Fail）；还原后绿 |
| V302 | **KILLED** | `read_lines_capped` 删 TooLong 分支（截断续读）→ `read_lines_capped_splits_lines_and_flags_overlong` + `run_fails_on_overlong_line` 双 RED；还原后绿 |
| V303 | **KILLED** | 删 `SessionMachine` ui 累计字节闸 → `machine_enforces_ui_byte_budget` RED；还原后绿 |
| V304 | **KILLED** | 删合法行清零 `consecutive_invalid` → `machine_terminates_after_consecutive_invalid_and_resets_on_valid` RED；还原后绿 |
| V305 | **KILLED** | `drive_loop` 删 cancel 令牌判定（只认 stop）→ `run_stops_on_cancel_token` RED；还原后绿 |
| V306 | **KILLED（实机）** | `apps_run` 的 session 分流改恒 batch → 重建带 env 启动，smoke-session-echo 工作台运行 run 90163：日志 `apps.run_started` kind=batch、`apps.run_finished` status=ok，库 `app_runs.kind=batch`，界面出批次结果卡「运行完成」无会话卡；已还原并重建 |
| V307 | **KILLED** | `sanitize_file_node` 越界分支改为原样返回 file 节点 → `file_node_outside_output_is_replaced_with_refusal_text` + `file_node_rejects_symlink_escape` 双 RED；还原后绿 |
| V308 | **KILLED** | `sanitize_node` 删 card.children 递归清洗 → `malformed_nodes_and_children_are_rejected_safely` RED；还原后绿 |
| V309 | **KILLED（实机）** | 删 `emit_session_ui` 的 rejected>0 审计块 → 重建运行 v_nodes run 90164：界面正常渲染会话卡（含「[不支持的节点类型：webview]」），日志仅 `apps.run_started` 无 `apps.session_ui_rejected` 行（基线 rejected=2）；停止落 stopped，还原脚本并重建 |
| V310 | **KILLED** | `prepare_action` 删 `allowed.contains(action)` 校验 → `prepare_action_only_forwards_declared_actions_within_size` RED（`hack` 返回 Ok）；还原后绿 |
| V311 | **KILLED** | 删 `action_name_of` 的 64 字符上限 → `action_name_rejects_empty_and_overlong` RED；还原后绿 |
| V312 | **KILLED** | `SessionUiView` 删 ended 禁用（select/input/button）→ vitest「会话结束后输入与动作按钮全部禁用，file 仍可打开」RED；还原后绿 |
| V313 | **KILLED** | `SessionUiView.actionNameOf` 优先级反转（id 先于 action）→ vitest「按钮点击回传 payload…」+「input 动作缺省用 id…」双 RED；还原后绿 |
| V314 | **KILLED** | `SessionUiView.collectPayload` number 不转数字 → vitest「按钮点击回传 payload…」RED；还原后绿 |
| V315 | **KILLED** | `SessionUiView` 未知节点 default 不渲染 → vitest「未知节点类型降级为文本提示，不影响其余节点」RED；还原后绿 |
| V316 | **KILLED** | `validate_invocable_app` 删 session 拒 → `validate_invocable_app_rejects_archived_and_session` RED（session `unwrap_err` 得 Ok）；还原后绿 |
| V317 | **KILLED** | `validate_invocable_app` 删归档拒 → `validate_invocable_app_rejects_archived_and_session` RED；还原后绿 |
| V318 | **KILLED（实机）** | 删 `tool_apps_invoke` 的 `ensure_py_enabled` 闸 → 重建二进制，在 `permMode=ask` + 移走 `py-enabled.flag` 下聊天 `apps_invoke smoke-batch-form` 直接执行成功（`apps.run_started` run_id=90161 ok）；未变异同条件为 denied「无法运行程序：Python 编程未开启…」；已还原配置/flag 并重建 |
| V319 | **KILLED** | `build_result_card` 删 4000B 截断闸 → `result_card_truncates_oversize_or_non_object_result` RED；还原后绿 |
| V320 | **KILLED** | `turn_record` 无卡片也写 `"card":null` → `tool_done_card_persists_only_when_present` RED；还原后绿 |
| V321 | **KILLED（实机）** | `bot_model_loop` 删 done 载荷附 card 块 → 重建聊天 `apps_invoke smoke-batch-form` run 90166 ok：新 assistant 消息 5837 tools 的 apps_invoke 记录 keys 无 `card`（对照首跑消息 5835 有 card），界面新消息无内嵌程序结果卡；模型文本正常；已还原 |
| V322 | **KILLED** | `normalize_app_params` 删对象/64KB 校验 → `normalize_app_params_rules` RED；还原后绿 |
| V323 | **KILLED** | `ScheduleEntryEditor.appParamsError` 恒 null（删校验）→ vitest「程序参数非法（坏 JSON / 非对象）→ 提示并禁用提交」RED；还原后绿 |
| V324 | **KILLED** | `SchedulePage` 程序型行也显示预演切换 → vitest「程序型作业行：标签「程序」…不显示预演/自动切换」RED；还原后绿 |
| V325 | **KILLED** | 删 `bot_on \|\| job.is_app_job()` → `classify_job_app_kind_ignores_bot_switch` RED（app 作业 bot_on=false 得 Held≠Dispatch）；还原后绿 |
| V326 | **KILLED** | `finish_app_job` 把 `sched-status` 广播提前到 `finalize_job_run` 之前 → `app_job_done_broadcast_comes_after_finalize` RED（finalize=346 > broadcast=193）；还原后绿 |
| V327 | **KILLED（实机）** | `finish_app_job` 的 `finalize_job_run` 传 card_id=Some("app-result-card") → 重建后定时页 job-slow-001「立即执行」run 90167 ok 落 `scheduled_job_runs` id=54 card_id=app-result-card（基线 id=51/52 为 NULL）；已还原库与代码 |
| V328 | **KILLED** | `openPip` 注释掉 `cancelSession(prev.appId)` → vitest「换一个程序进画中画时停掉上一个会话（单窗）」RED（未收到 `apps_session_cancel`）；还原后绿 |
| V329 | **KILLED（补测）** | 字面变异（卸载清理去掉 `if (!isPipped(id))` 改无条件取消）在原有用例下存活（实测清理时 `ids=[]`：`handlePopOut` 已清两个 ref、effect 也清空 `activeSessionAppRef`）；补回归用例「卸载清理尊重画中画归属：已入小窗的会话即使引用未清也不被误杀」后该变异 RED（误发 1 次 `apps_session_cancel`），原「跨页保活」用例仍绿；还原后 41 用例全绿 |
| V330 | **KILLED** | `AppsPage.handleArchive` 删 pipped 分支 → vitest「归档画中画中的程序：取消会话并关闭小窗」RED；还原后绿 |
| V331 | **KILLED** | `AppPipWindow.handleClose` 注释掉两处 `cancelSession` → vitest「画中画跨页保活：程序页卸载不取消会话，关闭小窗时停止会话」RED（关窗后未收到 `apps_session_cancel`）；还原后绿 |
| V332 | **KILLED** | `AppPipWindow.handleExpand` 返回工作台时加取消会话 → vitest「画中画「返回工作台」：收起小窗并打开原程序，不取消会话」RED；还原后绿 |
| V333 | **KILLED** | `AppsPage.onOpen` 删 `if (isPipped(a.id)) closePip()` → vitest「从程序库打开画中画中的程序：小窗收起由工作台接管，不取消会话」RED；还原后绿 |
| V334 | **KILLED** | `AppsSessionContext` 删 closed 事件处理器（不置 ended）→ vitest「会话程序：ui 事件渲染界面，action 回传 payload，closed 后 UI 置终态」RED；还原后绿 |
| V335 | **KILLED（实机）** | `SessionLifecycleGuard::drop` 删 closed 广播 → 重建后 smoke-session-echo 超时 2s run 90165：界面终态标签「会话已结束（运行失败）」（closed 缺失走 failSession error），干净对照二进制同条件为「会话已结束（超时）」；正常 done 有 finishSession 兜底未卡「进行中」（实际症状为终态状态标签退化）；已还原并重建 |
| V336 | **KILLED** | `promote_running` 删 Starting 检查恒 true → `promote_running_refuses_when_watcher_already_marked_terminal` + `print_and_exit_script_is_never_registered_as_running` 双 RED；还原后绿 |

---

## 十一、库证查询与日志证

### bot.log 事件证（grep 模板，`<data_dir>` 从 bot.log 首部 `app_data_dir` 行取）

```bash
# 本轮新增/改动事件逐条计数（判据引用）
grep -c "apps.run_started"         <data_dir>/bot.log   # M295/M296/M298（kind=batch/session）
grep -c "apps.run_finished"        <data_dir>/bot.log   # M296–M298/M307
grep -c "apps.session_ui_rejected" <data_dir>/bot.log   # M301 越界构造 >0，合法 UI 不落
grep -c "apps.invoke"              <data_dir>/bot.log   # M303/M304 每次调用一条（含 denied 面）
grep -c "apps.invoke_failed"       <data_dir>/bot.log   # M304 失败构造 >0
grep -c "sched_job_done"           <data_dir>/bot.log   # M307 程序型成功（结构化行带 app=）
grep -c "sched_job_err"            <data_dir>/bot.log   # M307 程序型失败 >0
grep -c "sched_job_skip"           <data_dir>/bot.log   # M307 总开关对照/防重入
grep -c "sched_job_manual_skipped" <data_dir>/bot.log   # M307 已到点排队手点
grep -c "scheduled_job_create"     <data_dir>/bot.log   # M306 新建落审计
grep -c "scheduled_job_update"     <data_dir>/bot.log   # M306 更新落审计
grep -c "sched_job_autopaused"     <data_dir>/bot.log   # M307 失败自动暂停（构造场景 >0）
grep -c "notify_enqueue_failed"    <data_dir>/bot.log   # M303/M307 仅入队失败出现
grep -c "apps.package_exported"    <data_dir>/bot.log   # M295 runtime 包导出
grep -c "service.ready"            <data_dir>/bot.log   # M311 正常服务就绪
grep -c "service.start_failed"     <data_dir>/bot.log   # M311 短命脚本/超时归因
```

> 形态提醒：程序型的 `sched_job_done` / `sched_job_err` 是结构化审计行
> （`[ts] LEVEL | sched_job_done | id=… app=… run_id=…`），内容型的是老文本行
> （`sched_job_done | id: … | card: …`）——M307 判据用 `app=` 键区分两形态；
> `apps.run_finished` 的 `mark_run_failed` 支（timeout/stopped/startFailed）只带
> `run_id`/`status`/`duration_ms`、无 `app` 键，ok/脚本失败支才带 `app`。

### sqlite 证（时间戳列一律毫秒整数）

```sql
-- Q1 三列迁移与程序运行方式（M295）
PRAGMA table_info(apps);
PRAGMA table_info(app_runs);
PRAGMA table_info(app_versions);
SELECT id, name, status, runtime, timeout_secs FROM apps ORDER BY rowid DESC LIMIT 10;

-- Q2 运行行与 kind（M291/M294/M295/M296/M298）
SELECT id, app_id, kind, status, started_at, finished_at, duration_ms,
       substr(summary,1,60) AS summary
FROM app_runs ORDER BY id DESC LIMIT 15;

-- Q3 上架不产生版本快照（M291）；版本快照的 runtime 与回滚（M294/M295）
SELECT COUNT(*) FROM app_versions WHERE app_id='<程序id>';
SELECT app_id, version, source, runtime, name,
       datetime(created_at/1000,'unixepoch','localtime') AS created
FROM app_versions ORDER BY app_id, version DESC LIMIT 20;

-- Q4 会话终态与无 running 残留（M296–M298/M302/M310）
SELECT COUNT(*) FROM app_runs WHERE status='running';
SELECT id, status, substr(summary,1,80) AS summary FROM app_runs
WHERE app_id='<session程序id>' ORDER BY id DESC LIMIT 10;

-- Q5 程序型定时作业与历史（M306/M307）
PRAGMA table_info(scheduled_jobs);
SELECT id, content, schedule, kind, app_id, app_params, mode, enabled, sched_last
FROM scheduled_jobs ORDER BY rowid DESC LIMIT 10;
SELECT job_id, status, duration_ms, card_id, substr(summary,1,80) AS summary,
       datetime(fired_at/1000,'unixepoch','localtime') AS fired
FROM scheduled_job_runs ORDER BY id DESC LIMIT 15;

-- Q6 聊天结果卡持久化（M303/M305）：工具轨迹存在 bot_messages.tools（JSON 串）
SELECT id, session_id, role, substr(tools,1,200) AS tools_head
FROM bot_messages WHERE tools LIKE '%app-result%' ORDER BY id DESC LIMIT 5;
```

（表列名以 `PRAGMA table_info(<表>)` 为准；消息工具轨迹实际列名为 `tools`，
Rust 结构字段名为 tools_json。）

---

## 十二、事件名速查（判据引用）

本轮判据引用（源码里均为真实字面量）：

| 名称 | 出处 | 判据卡 |
|---|---|---|
| `apps.invoke` / `apps.invoke_failed` | `apps/invoke.rs` | M303/M304 |
| `apps.session_ui_rejected` | `apps/mod.rs` | M301 |
| `apps.run_started` / `apps.run_finished` | `apps/mod.rs` | M295–M298/M307 |
| `scheduled_job_create` / `scheduled_job_update` | `db/schedule_jobs.rs` | M306 |
| `sched_job_done` / `sched_job_err`（程序型结构化行） | `bot_scheduler/app_job.rs` | M307 |
| `notify_enqueue_failed` | `bot_scheduler/app_job.rs`、`apps/commands.rs` | M307（失败面） |
| `apps-session`（Tauri 事件：ui / closed） | `apps/session.rs`、`apps/mod.rs` | M296/M299–M302/M308–M310 |
| `sched-status`（Tauri 事件：started / done / failed） | `bot_scheduler/app_job.rs` | M307 |
| `bot-tool-done`（带 card 块） | `bot_model_loop/core.rs` | M303/M305 |
| `service.ready` / `service.start_failed` | `bot/services/start.rs` | M311 |
| `sched_job_autopaused` / `sched_job_skip` / `sched_job_run` / `sched_job_manual_skipped`（文本审计行） | `bot_scheduler.rs` | M307 |
| `apps.package_exported` / `apps.package_imported` / `apps.package_rejected` | `apps/package.rs` | M295 |

延续既有口径（本轮不变）：`tool.call` / `tool.return` / `mcp.tools_discovered` /
`tasks-changed` / `notifications-changed` / `reminders-changed` /
`bot-msg-upserted` / `permission_gap_notice`（权限文案）。

---

## 十三、读码预判的风险面（提前预警，不代替实测）

1. **构建形态坑（前轮 P0 方法论）**：裸 `cargo build` 是 dev 资产模式（webview
   连 devUrl 落空 → 白屏零错误）——实机一律
   `cargo build --features tauri/custom-protocol`（或 tauri dev），别把白屏当
   功能 bug 报。
2. **session 程序没有 UI 创建入口**：`CreateAppDialog` 无 runtime 字段，手工
   「上架程序」只能建 batch。要造 session 程序走 `apps_create` 传
   `runtime:"session"`（或 `apps_update_files` 改 / 直改 app.py + 库列后重启）；
   别在界面上找「新建会话程序」入口。
3. **`apps_invoke` 在休眠组**：apps 组默认休眠（`apps_list` / `apps_create` /
   `apps_update_files` / `apps_invoke` 4 工具）；模型先 `activate_tools` 激活
   `apps` 组再调属正常路径，工具总数 70 而默认主可见集不含休眠组——别把
   「默认 tools JSON 找不到 apps_invoke」当注册缺失（激活后才可见；实机可按
   模型自然路径观察）。
4. **结果卡两套截断别混淆**：卡片 `result` 仅对象且序列化 ≤4000 字节（否则
   `resultTruncated=true`）、模型文本 result ≤1200 字符、summary ≤300；而
   `truncated=true` 指 stdout 输出超 64KB 被运行器截断——两条提示独立显示，
   判据别互相替代。
5. **`apps_publish` 无审计事件**：用户点「上架」不会在 bot.log 留事件行——判据
   用 UI 变化 + 库证（`apps` 行 `status`/`enabled_at`/`updated_at` + 版本数不变）；
   别因 grep 不到上架事件判 FAIL。
6. **`sched_job_done` / `sched_job_err` 双形态**：程序型是结构化审计行（带
   `id=… app=… run_id=…` 或 `reason=…`），内容型是老文本行（`id: … card: …`）；
   grep 总数混两形态，M307 用 `app=` 键区分。`sched_job_run` 文本行对程序型同样
   会先写（含 content），随后才走 app 执行。
7. **`apps.run_finished` 的 `app` 键不齐**：ok / 脚本失败支带 `app`+`run_id`+
   `status`+`duration_ms`；`mark_run_failed` 支（timeout/stopped/startFailed）
   只有 `run_id`/`status`/`duration_ms`——核对超时/停止行时别拿 `app=` 断言。
8. **`params` 形态差**：`apps_invoke` 传对象或对象 JSON 字符串（缺/ null / 空串
   →None）；工作台 `apps_run` 表单传 JSON 字符串、文件夹传 null；定时
   `appParams` 存 compact JSON 串、空→None。空对象 `{}` 与 None 不等价（前者
   会写 `params.json` `{}`，后者不写）——M293/M303 判据按形态核对。
9. **定时触发等待与手动入口**：调度器 30s 一轮；「立即执行」走同一
   `run_scheduled_job`（同享防重入/并发闸）——被跳过时先查日志
   `sched_job_manual_skipped` 或 `sched_job_skip`，别当功能坏；总开关关时内容型
   到点判 Held（不写日志），手动「立即执行」才会留 `sched_job_skip` 行；`at:`
   一次性从未执行时首跑按扫描器判定（可能立即生效）。
10. **通知验证顺序**：macOS 需系统通知授权；判据优先看应用内通知列表 / 通知
    中心 + bot.log（`notify_enqueue_failed` 只在入队失败出现，不等同用户没
    收到）。程序型定时通知 key 固定 `sched_done:{jobId}`——同一作业连续两次结果
    通知可能按键去重（以落库/历史/日志为证，记录实际表现）。
11. **会话协议变体替换**：直接改 app.py 不走版本快照（建议经
    `apps_update_files` 或回滚旧版恢复）；每个失败变体跑完确认无残留 python
    （`ps` 核对），变体间不要共用同一 runId 的旧界面动作。
12. **超时在界面上的文案口径**：timeout/stopped/startFailed 走 `apps_run` 返回
    Err → 前端 catch → `failSession` 兜底（未记取消意图时显示「运行失败」），
    而 `sessionStatusText("timeout")` 的「超时」只在 closed 事件带 status 或库！
    ——判据以库/log 的 `timeout` 状态为准，界面标签差异记备注，不误判超时未
    生效。
13. **设置壳与小窗层级**：设置页是 z-[60] 全屏壳且主树 `inert`，画中画小窗
    （z-30）在设置页被**盖住且不可交互**（结构口径，不是保活丢了）——跨页保活
    验证选聊天/定时/任务页；在设置页核对视觉时记「被设置壳覆盖」。
14. **画中画设计边界**：单窗（换程序进画中画停旧会话）、固定右下角不做拖拽/
    缩放、只做应用内浮窗不做系统级 PiP（设计稿 §五之五边界）——别把「不能拖」
    或「第二个程序替换了第一个」当缺陷；单窗替换停旧会话是「不留无声后台
    进程」的设计。
15. **结果画布只展示本次窗口内真实结果**：`Results` 由 Provider 缓存跨页存活、
    重启清空；历史运行不回放 stdout/resultJson（库内未存全文）——重启后右栏
    有记录但画布空属设计，别报「历史丢结果」。
16. **文档漂移（2026-12-17 已收口；判据仍以源码为准）**：`src/lib/apps.ts` 注释与
    `docs/APP-DEV-CONVENTIONS.md` 的默认超时已改回源码实际 120s
    （`PYTHON_TIMEOUT_SECS`，`resolve_run_timeout` 统一钳 1800/30 分钟）；该
    conventions §5 命令清单已按 Tauri 注册表重列（删 `apps_get`/`apps_update`/
    `apps_preflight`）；`bot_scheduler.rs` 的 `scheduled_job_fire` 注释已改
    内容型/程序型通用口径。
17. **前端变异红绿口径**：`AppsPage.test.tsx` 小窗/取消相关断言依赖 mock 的
    `apps_session_cancel` 参数形态（`{ appId, runId }`）与
    `findByRole("complementary", { name: "画中画：…" })` 的 aria-label 结构；
    改变异时注意保持测试能编译到断言红（否则是测试编译失败而非 KILLED）。
18. **Windows 专章不在本机跑**：W37–W40 于 Windows 复跑，随 Windows 总缺口
    （C-2 挂账）排期；macOS 侧不因 Windows 卡缺失而判本份未完成。

---

## 十四、与前几份的关系 + 未覆盖诚实清单

- **与前几份**：12-13 方案（M267–M290 + W33–W36 + V259–V294）覆盖 v0.5.0 →
  v0.6.0 前全部 77 笔；本份起点即 v0.6.0 冻结基线之后（6 笔）+ 区间澄清
  `5909e697`；卡号/变异/Windows 编号全部接续。11-28 方案（M231–M266）及更早
  不重复发卡。
- **区间澄清**：`git log 9980e8a7..v0.6.0` 含 6 笔：`3c10b337`（DEVLOG）、
  `898eb771`（bump 0.6.0）、`d0a51e68`（模块树行数 docs）、**`5909e697`**
  （12-13 17:13 fix(services) 就绪路径不再把已退出的服务覆盖回 Running，改
  `bot/services.rs`、`bot/services/start.rs` 与两份测试）及 docs/锚点回填笔；
  其中只有 `5909e697` 是有产品行为的新增修复且不在 12-13 方案 77 笔内 → 已出
  薄卡 M311。
- **提交 → 卡覆盖映射**：

  | 提交 | 日期 | 卡 |
  |---|---|---|
  | `8e8cf5b9` 草稿上架按钮 | 12-15 21:01 | M291 |
  | `4d817e58` 工作台批 0 | 12-15 22:03 | M292–M294 |
  | `89038d8d` 运行方式 v2 批 1 | 12-15 22:49 | M295–M298 |
  | `e32ed36d` 声明式 UI 批 2 | 12-15 23:48 | M299–M302 |
  | `e27f6c11` apps_invoke + 结果卡 + 程序型定时批 3 | 12-16 07:45 | M303–M307 |
  | `df27c864` PiP 画中画 | 12-16 08:49 | M308–M310 |
  | `5909e697` services 就绪路径（区间澄清） | 12-13 17:13 | M311 |

- **不出卡的面（诚实清单）**：
  ① **批 4 沙箱 Web 运行时（iframe HTML）未实施**（设计稿标「批 4（可选）待
     实施」）——不出卡；与设计稿「不做任意 HTML/JS 默认执行」及既有门禁
     （`src/ui/domSinkGuard.test.ts` 禁 `<iframe`、`tests-audit/audit_no_eval.py`）
     存在方向冲突，若将来实施需另拍板并同步门禁。
  ② **docs/注释面改动**（10 份文档：AGENTS / README / SPEC / APP-DEV-
     CONVENTIONS / APPS-DESIGN / APPS-WORKSPACE-REDESIGN / TOOL-EXECUTION-FACT-
     SHEET / 验收卡 / agent-audit-sop-zcode / rust-bot-architecture）与测试适配
     改动——无产品行为；验证=`bash scripts/test-all.sh` 与审计对拍门禁全绿。
  ③ **L1/L2 背书面（实机构造贵或构造不出）**：
     - M291 判据 4：`apps_publish` 无前端入口对归档 id 调用（归档卡无上架钮），
       拒文由 L1 背书，实机以归档→恢复→上架替代。
     - M292 判据 6：补跑已实机确认手工「上架程序」弹窗无 runtime 字段、落库
       `runtime=batch`（新建即 batch 程序；session 构造见 §〇）；登记为 UI 缺口
       候补，非本轮缺陷。
     - M295 判据 1：老库迁移可由旧库快照实机看，列缺失形态由 L1
       `legacy_rows_default_to_batch_after_schema_migration` 背书。
     - M300 判据 3：空动作名 / 65 字符动作名 / payload 超 64KB 无 UI 入口，由
       L1 `prepare_action_only_forwards_declared_actions_within_size` +
       `action_name_rejects_empty_and_overlong` 背书。
     - M302 判据 4/5：迟到 ui / closed 丢失的时序构造由 L2 vitest 与规则背书
       （可跳过实机硬造）。
     - M305 判据 4：回合记录无卡不造 null 键由 L1
       `tool_done_card_persists_only_when_present` 背书。
     - M306 判据 5：非法 kind / 超 64KB 参数 / 显式 preview 无 UI 入口，由 L1
       `normalize_job_kind_rules` / `normalize_app_params_rules` /
       `app_job_run_record_keeps_duration_summary_with_null_card_id` 背书。
     - M307 判据 6：收尾顺序由源码顺序守卫
       `app_job_done_broadcast_comes_after_finalize` 背书（实机只验最终刷新）。
     - M311 判据 3：就绪与停止竞态由 L1
       `promote_running_refuses_while_a_stop_is_in_flight` 背书。
  ④ **版本漂移与小账收口**：
     - （2026-12-17 已修）`src/lib/apps.ts` 注释与 `docs/APP-DEV-CONVENTIONS.md`
       多处 60s 默认已改回源码实际：内置默认 120s（`PYTHON_TIMEOUT_SECS = 120`）、
       `resolve_run_timeout` 统一钳 1800（30 分钟）；该 conventions §5 命令清单
       已按 Tauri 注册表重列（删 `apps_get` / `apps_update` / `apps_preflight`）；
       `bot_scheduler.rs` 的 `scheduled_job_fire` 注释已改内容型/程序型通用口径。
     - （2026-12-17 已修）`scheduled_job_update` 审计补 `schedule` / `kind`，
       对齐 `scheduled_job_create` 与 M306 判据 5。
     - （2026-12-17 已修）`apps_open_output` 增可选 `runId`：聊天结果卡与工作台
       结果卡传本次 runId 直达 `output/<runId>/`（目录不在/越界 symlink 回落
       `output/` 根），程序库/工作台顶栏入口缺省开 `output/` 根；打开方式保持
       Finder reveal 目标目录。
     - `apps_publish` 无审计事件（判据用 UI + 库证）——维持现状。
  ⑤ **无新增 ACC 卡**：SPEC.md 第 163 行「程序」条目已扩写覆盖批 0–3 与 PiP；
     2026-12-17 账实收口：`docs/acceptance/matrix.csv` 的 ACC-O-12 行已补登
     M272/M273/M291–M310（并记 M271 未跑）与改写缺口说明，
     `docs/acceptance/cards-06-orchestration.md` 的 ACC-O-12 历史卡与「缺口补验」
     同批回写，`docs/acceptance/realmachine-queue.md` 已重生成（残余实机缺口见
     矩阵与卡面）；不再挂候选账。
  ⑥ 既有 `docs/realmachine-smoke-test-2026-12-13.md` 头部仍标「方案，未跑」而
     §十 已回填（实测首轮 + 变异轮 + 补跑）——历史快照不改，以该文 §十 为准。
  ⑦ **Windows 专章四张（W37–W40）** 本机 macOS 跑不了，随 Windows 总缺口
     （C-2 挂账）一起排期。
  ⑧ **实机执行结果（2026-12-17，macOS arm64；含 M292 补跑与变异补跑）**：
     M291–M311 共 21 张主卡实跑（21 PASS；M292 空程序库空态与手工「上架程序」
     弹窗由补跑实机点验——归档 17 条看空态、预置脚本提交 m292-manual-1 落库
     enabled/runtime=batch 并还原库；瞬态「上架中…」未捕获）；变异台账 42 条全
     KILLED（10 条必须 KILLED：V318 实机、V329 补回归用例后红；32 条非必须杀补跑：
     Rust L1 14 + 前端 13（V297 补 `AppInputPanel.test.tsx` 后红）+ 实机 5
     （V306/V309/V321/V327/V335，带 env.sh 启动并还原库/补丁/重编））；W37–W40
     未跑（Windows 挂账）；首跑发现 F-1 已修复并实机复验（提交 `4994e51b`，详见
     §十 M294/M298 与 S0）。
  ⑨ 设计稿/SPEC 中批 1 历史文案「批 1 的 `apps_run` 对 session 程序不回发
     `action`（宿主传 no-op 回调）」已被批 2 覆盖（现码已接活动会话动作通道）——
     以现码为准，设计稿历史段保留不改。
