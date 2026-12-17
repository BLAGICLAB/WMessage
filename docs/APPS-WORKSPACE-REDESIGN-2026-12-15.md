# 程序工作台改造方案（程序库 → 工作台 + 声明式会话）

> 2026-12-15 立项。定位不变：程序是大模型开发时写好的确定性小程序，运行时
> 不连大模型、不花 token、同输入必同输出（见 `docs/APPS-DESIGN-2026-10-15.md`）。
> 本文只改「程序怎么跑、结果怎么呈现、页面怎么组织」。
>
> 状态：**批 0、批 1、批 2、批 3 与 PiP（可选）已落地（2026-12-15）；批 4（可选）待实施**。
> 当前程序运行默认仍是 batch 一次性脚本；`session` 程序已有常驻进程驱动、8 节点声明式
> UI 渲染器、工作台会话展示与 `action` 交互回传；批 3 已落 `apps_invoke` 聊天调用 +
> 聊天内嵌结果卡、程序型定时作业与定时页配置；PiP（画中画）已落——会话浮窗可跨页
> 保活、返回工作台、关闭即停止（见 §五之五）；批 4 沙箱 Web 运行时未做。

## 一、现状与问题

| 现状 | 问题 |
|---|---|
| 程序页是卡片墙，运行结果只走顶部横幅，历史藏在卡片里的折叠面板 | 「跑之前填什么 / 跑出什么 / 上次为什么失败」分散在三个地方 |
| 表单模式点「运行」直接 `apps_run(params=null)` | 字段收集是半成品：`inputSchema.fields` 没渲染成输入区，表单程序拿不到参数 |
| 结果只展示 summary 一行 | `AppRunResult` 里的 `resultJson` / `stdout` / `stderr` / `truncated` 没有呈现位 |
| 运行是单次 `run_python` 读完退出 | 知识问答、回合制小游戏这类多轮交互程序做不了 |
| 卡片操作铺到 7 个按钮 | 主操作不突出，和「打开程序」的直觉不符 |

外部调研（2026-12，见文末来源）的共同结论：大厂没有把自定义程序做成「程序版
App Store」或任意 Web 容器，而是拆成 **能力/逻辑、UI、宿主** 三层，走两条路线：

- **声明式 UI + 宿主原生渲染**：Raycast（React 组件树经自研 reconciler 转
  AppKit 原生视图）、Google A2UI（声明式 JSON + 预批准 catalog，不执行任意
  代码）、微信小程序（WXML/WXSS 视图层 + JS 逻辑层，数据绑定通信）、
  Streamlit/Gradio（组件树由宿主渲染）。
- **沙箱 iframe/WebView + postMessage 桥**：MCP Apps / OpenAI Apps SDK（工具
  声明 `ui://` HTML，sandboxed iframe 内渲染，postMessage JSON-RPC 方言）、
  Claude Artifacts、VS Code Webview（官方明确「能不用就不用」）。

共识四条，本方案照此取舍：

1. **UI 可选，工具优先**：没有 UI 的程序（纯文本/JSON 结果）必须始终能用。
2. **声明式优先**：UI 节点走白名单，宿主原生渲染；不执行任意 UI 代码。
3. **展示位置分场景**：工作台内全屏、聊天内嵌卡片、小游戏画中画是三种不同
   容器，不该用同一个壳硬塞。
4. **能力显式、宿主兜底**：状态、权限、文件边界由宿主控制；Web 形态要等
   声明式路线跑通后再作为有边界的特例引入。

## 二、页面改造：程序库 + 工作台

### 2.1 程序库（列表态）

- 保留卡片网格；卡片展示：图标、名称、一句话说明、状态徽章（草稿/启用）、
  最近一次运行状态线、类型徽章（表单/文件夹）、声明过的时长。
- 主操作收敛到 1–2 个：**「打开」**（进工作台）、草稿卡另有 **「上架」**；
  导出、归档、打开产物目录收为图标按钮。移除卡上的「运行」「运行历史」——
  运行需要输入上下文，历史属于工作台右栏。
- 归档视图保留：恢复 + 彻底删除 + 打开产物目录（不可逆入口只在这里）。

### 2.2 工作台（运行态）

点「打开」进入。顶栏是「返回程序库 + 图标/名称/说明/状态 + 上架/导出/归档/
打开产物目录」，主体三栏（桌面宽屏三列，窄屏自动堆叠）：

```
┌───────────────┬───────────────────────────┬─────────────────┐
│ 输入区         │ 结果画布                   │ 右栏：历史/版本   │
│ · 文件夹模式：  │ · 本次运行状态/耗时/摘要    │ · 运行记录（含    │
│   清空 input/  │ · resultJson 键值区       │   状态点/时间/耗时 │
│   选文件→运行  │ · stdout / stderr 折叠     │   /摘要）         │
│ · 表单模式：    │ · 截断提示                │ · 版本列表（回滚）  │
│   按 schema    │ · 打开产物目录             │                 │
│   渲染字段     │                           │                 │
└───────────────┴───────────────────────────┴─────────────────┘
```

- **表单模式输入区**（批 0 落地）：按 `inputSchema.fields` 顺序渲染 `text` /
  `number` / `date`；`required` 字段为空当场拦并提示；`number` 必须是合法数字
  并按数字写入 `params.json`；空的可选字段不写入；提交 `runApp(id, params)`。
- **文件夹模式输入区**（保序不改）：点运行 → 清空 `input/`（移入回收站）→
  原生多选文件 → 复制进 `input/` → 运行；取消选文件不运行，并把「已清空
  `input/`」说清。
- **结果画布**：只展示**本次会话内真实发生过的运行**（`AppRunResult` 直出）。
  运行历史目前只落库 summary/status/duration，不能回放历史 run 的完整
  stdout/resultJson——界面不假装能回放；历史行只展示记录字段。
- 运行失败（`exitCode != 0`）以失败态展示，不显示成完成；后端直接报错
  （超时/停止/启动失败等）走现有错误提示。
- 右栏固定两页签：运行记录 / 版本（页签不叫「运行」，避免与运行按钮重名）。
  运行结束后右栏运行记录自动刷新；版本回滚成功会重载程序列表并留在当前程序。
- 展示模式：工作台（fullscreen）、聊天内嵌卡片（inline card，批 3）、画中画
  （PiP，小游戏/持续会话，§五之五）——三种容器已按场景接入。

### 2.3 显示模式对应关系

| 场景 | 展示模式 | 批次 |
|---|---|---|
| 程序页打开某个程序 | 全屏工作台（三栏） | 批 0 |
| 聊天里调用程序返回结果 | inline 卡片，主操作 ≤ 2 | 批 3（已落地） |
| 小游戏 / 持续会话 | 画中画（PiP） | 可选，已落地（§五之五） |

## 三、运行时 v2：batch 与 session 二分

### 3.1 manifest 增量（批 1）

- 新增 `runtime` 字段：`batch`（默认，缺省即此值，老程序与老包无需迁移）/ `session`。
- 其余沿用：`inputSchema`、`timeoutSecs`、`manual` 等不变；能力面一期只有
  「无网络」——不新增联网开关。
- 数据库用 `ensure_columns` 加列；版本快照与导出包格式版本保持向后兼容
  （缺 `runtime` 按 `batch` 读）。
- `app_runs` 记录运行种类（`kind`: batch/session），不改变现有四档状态
  `ok / failed / timeout / stopped`。

### 3.2 batch（现行，保持不变）

- 一次性 `apps_run`：`run_python` 子进程 → 抓 `##RESULT##` 哨兵 → 回写
  `app_runs`。文件夹/表单输入规则不变。

### 3.3 session（批 1–2）

- 同一个 Python 沙箱（macOS seatbelt 出网硬闸、环境变量白名单、资源限额、
  进程组回收、无网络），保持常驻；通信走 stdin/stdout 的 **NDJSON**（每行一个
  JSON 对象）。stderr 仍是诊断日志，不参与协议解析。
- 生命周期：
  1. 宿主创建会话与 `output/<run_id>/`，写入运行行（status=running）。
  2. 宿主发 `init`（含 `params`、程序目录、产物目录）。
  3. 程序回 `ready`（带协议版本 `protocol: 1`）。
  4. 循环：程序发 `ui` 更新界面；宿主把用户动作作为 `action` 发回；程序可
     继续发 `ui`。
  5. 程序发 `done` 或 `error`，或进程退出 / 超时 / 被停止，宿主结算运行行。
- 协议消息（v1，全量替换式 UI；每行一个 JSON）：

```json
{"type":"init","protocol":1,"params":{"month":"2026-10"},"appDir":"...","outputDir":"..."}
{"type":"ready","protocol":1}
{"type":"ui","nodes":[{"type":"text","text":"第 1 题：..."}]}
{"type":"action","action":"answer","payload":{"answer":"B"}}
{"type":"done","summary":"答对 4 题","result":{"score":4,"total":5}}
{"type":"error","message":"..."}
```

   - `action` 的 `id`/`action` 由 `button`/`input` 节点的 `action` 指定（缺省用
     节点 `id`，trim 后 1–64 字符）；`payload` 为当前 UI 树所有 `input` 的扁平
     值对象 `{[inputId]: value}`（`number` 合法数字转数字，其余字符串）。按钮
     点击、`input` 回车（text/number）、`select` 变更都会触发动作；宿主只转发
     当前界面声明过的动作（且整行 ≤64KB），程序端不得依赖任意宿主能力。
   - 单行超限（建议 64KB）截断/终止并记失败；非法 JSON 行忽略并计数，连续
     非法即终止（不让一个坏行拖死整会话）。
- 声明式 UI 节点白名单 v1（先做 8 个，未知节点降级为 `text` 或忽略）：

| type | 关键字段 | 说明 |
|---|---|---|
| `text` | `text` | Markdown 纯文本展示（宿主渲染，不解析 HTML） |
| `input` | `id`, `label`, `kind`(text/number/select), `options?`, `placeholder?`, `value?` | 输入控件；值随 action 回传 |
| `button` | `id`, `label`, `action`, `disabled?`, `primary?` | 触发 action |
| `card` | `title?`, `children` | 分组容器 |
| `table` | `columns:[{key,label}]`, `rows` | 结构化小表 |
| `list` | `items` | 行/选项列表 |
| `progress` | `value`(0–1), `label?` | 进度条 |
| `file` | `path`, `label?` | 只允许指向本次 `outputDir` 内的产物 |

   - 节点全部按数据渲染：文本转义、无 HTML 注入、无任意 JS；样式继承宿主
     主题 token。
   - `file.path` 只允许 `output/<run_id>/` 下的相对路径，越界拒绝。
- 会话限额（批 1 落地值）：沿用 `timeoutSecs` 作为会话硬上限；空闲超时批 1
  按总超时一刀切（不另设空闲计时）；会话结束/程序页离开/应用退出时杀进程组。
  单行协议消息 > **64KB** 立即终止并记失败（`truncated=true`）；非法 JSON 行
  忽略并计数、**连续 3 行**非法终止（合法 JSON 清零计数）；`ui` 消息累计
  **256KB** 上限防刷屏（超限终止并记 `truncated=true`）；`ready` 的
  `protocol` 必须为 1（否则拒绝）；stderr 只作诊断日志，不参与协议解析。
- 批 1 落地边界（历史）：`apps_run` 对 `session` 程序走会话驱动（`apps/session.rs`）
  但宿主传 no-op 回调——只消费 `ready`/`ui`/`done`/`error` 与 `done` 结算，
  不向程序回发 `action`。
- 批 2 落地边界：声明式节点渲染器（8 节点）、工作台会话 UI、`action` 回传通道、
  `file` 越界闸与未知节点降级已接入，详见 §五之三。
- 审批范围：session 不开放网络、不开放 shell；与 batch 相同无额外权限。

### 3.4 数据与兼容

- 老程序（无 `runtime`）= batch，行为一字不变。
- 导出包 `formatVersion`：加 `runtime` 字段但保持旧字段存在；旧包导入按 batch。
- 版本快照：`runtime` 随 manifest 入快照（回滚恢复内容时一并恢复）；与
  `timeoutSecs`「不进快照」的既有口径区分开——`runtime` 属于内容契约。

## 四、批次切分与锚点

| 批 | 内容 | 锚点测试 |
|---|---|---|
| 0（已落地） | 程序库/工作台拆分；卡片主操作收敛；表单字段收集与校验；结果画布（resultJson/stdout/stderr/截断）；右栏历史/版本 | 表单 required 拦截、number 以数字传递、文件夹保序、取消选文件提示、失败不谎报完成、历史/版本/回滚/上架/归档/删除回归 |
| 1（已落地） | manifest `runtime` + DB 迁移 + 创建/更新/导入导出/版本快照透传 + session 驱动骨架（进程/NDJSON/超时/收尾）+ `app_runs.kind` | 老数据缺省 batch；非法 runtime 拒绝；NDJSON 正常/坏行/超时/停止/单行超限；session 与 batch 共用沙箱；运行行落入终态 |
| 2（已落地） | 声明式节点渲染器（8 节点）+ 会话工作台接入 + action 回传 + file 越界拒绝 + 未知节点降级 | 每节点渲染；未知节点降级；action payload；文件路径越界拒；会话结束 UI 置终态 |
| 3（已落地） | 聊天内嵌 inline 卡片 + `apps_invoke` / 定时调用 | 聊天结果卡、定时运行记录 |
| 可选（已落地） | 画中画 PiP：常驻会话浮窗（跨页保活、交互回传、返回工作台、关闭即停止、单窗替换） | 收进/启动中收进/跨页保活/关闭停止/返回工作台/程序库接管/归档关闭/单窗替换 |
| 4（可选） | 沙箱 Web 运行时（iframe HTML，仅富交互/游戏特例） | sandbox/CSP/消息桥/能力拒绝 |

**不做清单**

- 不做任意 HTML/JS 默认执行；不做程序版 App Store / 审核体系。
- 不做 LLM 自由问答壳（程序运行不连大模型）。
- 不做联网程序（能力面维持无网络）。
- 不把 `app_runs` 当完整结果日志回放（要回放需另立产物/结果留存方案）。

## 五、批 0 落地位置（2026-12-15）

- 前端拆分：`src/components/AppsPage/AppsPage.tsx`（库/归档/编排）、
  `AppCard.tsx`、`AppWorkspace.tsx`、`AppInputPanel.tsx`、`RunResultView.tsx`、
  `HistoryRail.tsx`、`CreateAppDialog.tsx`、`appShared.tsx`。
- 表单字段收集直接在前端工作台完成，`runApp` 的 `params` 语义不变
  （JSON 写入 `params.json`）；开发规范 §3 的「弹窗收集」文案同步为工作台输入区。
- 后端本批不改；`apps_run` / `##RESULT##` / 文件夹模式顺序保持原样。

## 五之二、批 1 落地位置（2026-12-15）

- **DB 迁移**（`db/apps.rs` + `db/mod.rs`）：`apps.runtime`、`app_runs.kind`、
  `app_versions.runtime` 三列均 `TEXT NOT NULL DEFAULT 'batch'`，由
  `ensure_columns` 对老库补列（重复执行幂等）；`AppRun.kind` / `AppVersion.runtime`
  随之读写。`record_app_run` 新增 `kind` 参数（batch 路径传 `"batch"`，
  session 路径传 `"session"`）。
- **manifest 与管理核**（`apps/manage.rs`、`apps/commands.rs`）：新增
  `validate_runtime` / `normalize_runtime`（只收 `batch` / `session`，缺省
  `batch`；非法值返回 `InvalidArgument(field=runtime)`）。`create_app_core` 保留
  为 batch 包装，新增 `create_app_core_with_runtime`；`update_app_core` 保留为
  「不改 runtime」包装，新增 `update_app_core_with_runtime`（显式传值才校验并改，
  无变更判断纳入 runtime）。`record_app_version` 写 `runtime`；`restore_version_core`
  从快照恢复 `runtime`（老快照空值按 batch），`timeoutSecs` 仍保持当前值。
  `apps_create` 命令（`build_app_from_create`）与 bot 工具 `apps_create` /
  `apps_update_files` 参数 schema 已加 `runtime`（enum batch/session）。
- **程序包**（`apps/package.rs`）：`PackagedApp.runtime` 用 serde 缺省值
  `"batch"` 读旧包；导出写入当前程序 runtime；`load_package` 调
  `validate_runtime` 拒非法值；`import_package_core` 走
  `create_app_core_with_runtime`。`formatVersion` 维持 1。
- **共享沙箱与常驻进程**（`py/runtime.rs`）：从 `run_python_at` 抽出
  `spawn_sandboxed_python`（seatbelt 出网硬闸 / 环境变量白名单 / rlimit 与 Job
  Object / 进程组 / 子进程登记同一路径）；新增 `PySessionProc` +
  `spawn_python_session`（占 Python 并发许可闸、建运行目录、stdin piped、
  持有 `ChildRegGuard`，Drop 兜底强杀；成功删运行目录、失败保留同 batch）。
- **协议机与驱动**（`apps/session.rs`）：`SessionMachine`（纯状态机）实现
  `ready`（校 `protocol == 1`）/ `ui`（累计字节 ≤256KB）/ `done`（summary +
  result）/ `error` / 未知类型忽略 / 空行跳过 / 连续 3 行非法 JSON 终止；
  `read_lines_capped` 逐块按行读、单行 >64KB 产 `TooLong` 终止；`run` 驱动
  常驻进程：发 `init`（protocol/params/appDir/outputDir）→ 收 `ui` 时调 `host`
  回调（返回 `Some(SessionAction)` 则写 `action` 行，`None` 不回发）→ 进程
  退出后 2s 宽限排空管道再结算；`done` 给 300ms 自行退出窗口，否则强杀进程组。
  超时文案 `会话超时（{n}s）已强制终止`、停止 `已停止`、提前退出带 exit code
  与 stderr 末行。
- **运行入口**（`apps/mod.rs`、`apps/commands.rs`）：`apps_run` 按
  `app.runtime == "session"` 分流到 `run_session`（否则原 batch `run`）；
  `run_session` 同 batch 口径登记 running 行（`kind=session`）、写审计
  `apps.run_started`（带 `kind`）、建 `output/<run_id>/`、执行、结算终态：
  `StartFailed`/`Timeout`/`Stopped` 走 `mark_run_failed` 并返回 Err，
  `Script`（程序 error / 协议失败 / 提前退出）落 `failed` 行并返回
  `AppRunResult{exitCode: Some(1)}`，`done` 落 `ok` 行并返回
  `exitCode: Some(0)` 与合成的 `resultJson`（`done.result` 为对象时补 `summary`
  键、否则包成 `{summary, result}`；摘要统一 300 字截断）。
- **测试**：`apps/manage/runtime_tests.rs`（老库三表迁移缺省 batch + 幂等 /
  非法 runtime 创建、更新、工具参数均拒 / create 默认 batch / runtime 入快照、
  更新缺省保持、显式改 batch、回滚恢复且 timeoutSecs 保持当前）；
  `apps/session.rs` 内嵌测试（协议机各分支与限额 / 限长读 / 真实 Python
  init→ready→ui→action→done、单坏行忽略、超长行快速失败、超时、停止令牌、
  环境变量白名单 canary、app_runs kind 与终态）；`apps/package/tests.rs`
  （导出写 runtime + session 导入往返、旧包缺 runtime 默认 batch、非法 runtime
  拒收）；前端 `src/lib/apps.ts` 类型同步（`App.runtime`、`AppRun.kind`、
  `PackagedApp.runtime`、`CreateAppArgs.runtime?`）与夹具补字段。
- **未做 / 留批 2**：声明式节点渲染器（8 节点）、工作台会话 UI 与 action
  回传（批 1 `apps_run` 对 session 用 no-op host）、file 节点越界闸、未知节点
  降级；无真机验证。

## 五之三、批 2 落地位置（2026-12-15）

- **节点清洗与动作集**（`apps/ui.rs`，324 行）：`sanitize_nodes(nodes, output_dir)`
  把非数组 → 空数组并计拒绝、非对象/缺 `type` 节点剔除、`card.children` 递归清洗；
  白名单 8 类节点原样交给前端渲染，未知类型原样保留（前端降级为文本提示）。
  `file.path` 走 `validate_output_rel_path`：拒空/空白/NUL/绝对路径（含盘符）与
  `..` 片段，仅 Normal 分段拼 `/` 规范化；从最深已存在祖先 canonicalize 校验
  落点必须在 canonical `output/<run_id>/` 以内（拦 symlink 逃逸）；越界节点替换为
  `{"type":"text","text":"⛔ 已拒绝越界的文件路径"}`（不回显原始路径）并计入拒绝数。
  `collect_allowed_actions` 只递归 `card.children` 收集 `button`/`input` 的动作名
  （`action` 非空优先否则 `id`，trim，1–64 字符）；空/超长不收集，结果写进活动
  会话的允许动作集。
- **事件与命令**（`app_state.rs`、`apps/mod.rs`、`apps/commands.rs`、`lib.rs`）：
  `AppState` 新增 `apps_sessions` 表（`run_id` → 动作通道 + 会话取消令牌 + 允许
  动作集）；`run_session` 执行前登记、`SessionLifecycleGuard` Drop 时移除条目并
  广播 `apps-session` 的 `{"kind":"closed","appId","runId","status"}`；每条 UI
  先清洗再更新允许动作集，随后广播 `{"kind":"ui","appId","runId","nodes"}`，
  有节点被拒时写审计 `apps.session_ui_rejected`（Warn，带 app/run_id/rejected）。
  前端动作走 `apps_session_action({runId, action, payload})`：会话不在活动表报
  `DOMAIN_RULE`；`prepare_action` 校验动作名 1–64 字符、必须在当前允许动作集内、
  整条动作 JSON 行 ≤64KB；通过后送入会话 mpsc 队列，由 `session::run` 每轮
  `flush_actions` 非阻塞写 stdin。停止按钮/离开页面走
  `apps_session_cancel({appId, runId?})`：`runId` 缺省取消该程序全部活动会话，
  置位会话级 `StopToken`，循环下一轮按 `Stopped` 收尾（会话级取消 guard 非交互，
  `/stop` 不误停；外层 stop 令牌与取消令牌任一置位都停）。`file` 节点点击走
  `apps_session_open_file({appId, runId, path})`：重走路径校验 + canonicalize
  前缀复验（防 TOCTOU），只打开本次产物目录内已存在的文件。
- **前端渲染器**（`src/components/AppsPage/SessionUiView.tsx`）：8 类节点按数据
  渲染（React 文本转义、无 HTML 注入、无任意 JS）：`text`（保留换行）、`input`
  （text/number/select，初始值取 `value`）、`button`（`primary`/`disabled`）、
  `card`（标题 + 子节点递归）、`table`（列定义 + 行，兼容对象行/数组行）、`list`、
  `progress`（0–1 夹取，`role="progressbar"`）、`file`（点击调宿主打开产物）；
  未知类型或畸形节点降级为 `[不支持的节点类型：…]` 文本，不崩整棵树。`input`
  文本/数字回车、`select` 变更、`button` 点击触发动作；动作名 = trim 后 `action`
  优先否则 `id`；`payload` = 当前 UI 树所有 `input` 的扁平对象 `{[inputId]: value}`
  （`number` 合法数字转数字，其余字符串，含 `card.children`）。动作发送失败在
  组件内 `role="alert"` 展示；`ended` 后所有 `input`/动作按钮禁用，`file` 仍可
  打开产物；每次 `ui` 事件递增 `seq` 作为渲染器 key 重挂载以重置输入状态（全量
  替换语义）。
- **工作台接入**（`src/components/AppsPage/AppsPage.tsx`、`AppWorkspace.tsx`、
  `RunResultView.tsx`、`src/lib/apps.ts`）：`AppsPage` 用 `useTauriListen` 订阅
  `apps-session`，按 `appId` 存 `SessionUiState`（忽略已结束或更旧 `runId` 的
  迟到 `ui`；`closed` 只匹配当前 `runId` 并置 `ended`+`status`）；运行命令返回
  后再兜底置终态（防事件缺失）。启动中（`running && runtime=session && 无
  sessionUi`）显示「会话启动中…」与停止按钮；会话卡显示 runId/状态，未结束时
  有「停止会话」，`closed` 后显示 `role="status"` 的「会话已结束（状态）」；
  `result` 存在时在会话卡下方仍渲染原结果卡。停止按钮、「返回程序库」与页面
  卸载（`runningAppRef` 跟踪在途程序）都会调 `apps_session_cancel`；用户主动
  停止后 `apps_run` 返回的错误按预期抑制（不弹错误弹窗）并兜底置 `stopped`。
  `src/lib/apps.ts` 新增 `APPS_SESSION_EVENT` / `SessionUiNode` / `SessionEvent` /
  `SessionUiState` 与三条桥接函数。
- **测试**：`apps/ui.rs` 8 项（动作收集与缺省 id / 动作名空超长拒绝 / 合法路径
  归一化 / 越界替换且不回显 / symlink 逃逸 / 畸形 nodes 与 children / 未知类型
  保留）；`apps/session.rs` 新增三项（动作经通道回传 / 取消令牌停止 /
  `prepare_action` 白名单与限额）；前端 `SessionUiView.test.tsx` 7 项（8 节点渲染
  且不解析 HTML / 未知节点降级 / payload 与 number 转换 / input 动作与 select /
  发送失败提示 / file 打开与失败 / ended 禁用）；`AppsPage.test.tsx` 3 项
  （ui→action→closed 全链与迟到 ui 忽略 / 停止按钮与已停止终态 / 返回程序库取消
  在途会话）。
- **未做 / 留批 3**：聊天内嵌 inline 卡片、`apps_invoke` / 定时调用、PiP（前两项
  已由批 3 落地，PiP 后由 §五之五 落地）；无真机验证。

## 五之四、批 3 落地位置（2026-12-15）

- **聊天调用工具 `apps_invoke`**（`src-tauri/src/apps/invoke.rs`，478 行）：
  - 参数：`id` 必填去空白；`params` 接受对象或对象 JSON 字符串（规范化成 compact
    串，空/null/空串 = 文件夹模式无参数；非对象/坏 JSON 拒绝）。
  - 准入：归档程序拒绝（同 `apps_run`）；`session`（常驻会话）程序拒绝并提示「请到
    程序页工作台打开交互」；草稿允许试跑（与 `apps_run` 同口径）。
  - 执行面与 `apps_run` 同一内核：`ensure_py_enabled` Python 执行闸（失败归
    denied）、超时用 `resolve_run_timeout(None, app.timeout_secs)`、无网沙箱、
    停止令牌取自 `ctx.stop`（`/stop` 可中断在途程序）。审计 `apps_invoke` /
    `apps_invoke_failed`（只记 id 与 params 字节数，不记原文）。
  - 结果：成功/非 0 退出/runner 报错都附结构化卡片 `app-result`（`ToolResult.card`），
    失败时 runner 报错 `runId=null`；卡片字段 `kind/appId/name/icon/runId/status/
    summary/result/resultTruncated/durationMs/truncated`，`result` 仅收对象且序列化
    ≤4000B（超限折 null 并置 `resultTruncated`），摘要 ≤300 字，不塞绝对路径；回给
    模型的文本另截 1200 字并给产物目录相对路径 `output/{run_id}/`。
  - 注册：`bot/registry/schemas.rs` 新增 `SCHEMA_APPS_INVOKE` 与 `TOOLS_TABLE` 末尾
    `apps_invoke`（`mutating=true` + 4 条 claims_patterns、`max_output_bytes=8192`，
    `BUILTIN_TOOL_COUNT` 69→70），`handlers.rs` `call_apps_invoke`，`groups.rs` 进
    `apps` 休眠组（3→4）；`registry_tests.rs` 名称/顺序/mutating 集合同步。
- **`ToolResult.card` 持久化链路**：`registry.rs` 的 `ToolResult` 新增
  `card: Option<Value>` 与 `with_card`（所有构造器默认 `None`）；`bot_model_loop/shell.rs`
  重建结果时透传；`core.rs` 的 `bot-tool-done` 载荷在卡片存在时追加 `card` 键
  （无卡片不带键）；`bot/turn_record.rs` 在 `tools_json` 条目里同样只在有卡片时写入
  `card`（旧消息不变）；`turn_record/tests.rs` 锁「只有带卡片才落键」。
- **聊天内嵌结果卡**（`src/components/ChatPanel/AppResultCard.tsx`）：`types.ts` 定义
  `AppResultCardData` 与 `ToolCall.card`；`useChatStream.ts` 的 `bot-tool-done` 把
  `card` 合入对应工具调用（`card ?? x.card` 保留已有）；`MessageList.tsx` 在工具徽章
  下方为每个带 `app-result` 卡片的工具渲染内嵌卡（去重、按工具 id 作 key）。卡片按
  数据渲染不解析 HTML：图标/名称/状态（完成/失败）/耗时/`#runId`（null 不显示）/
  摘要/`result` 除 `summary` 外的键值（最多 6 项，单值截 200 字，超出提示「另有 N 项」）
  /`resultTruncated` 与 `truncated` 提示；主操作仅「打开产物目录」（`openAppOutput` →
  `apps_open_output`，传 `card.runId` 直达 `output/<runId>/`、runId 为空则开
  `output/` 根；失败在卡内 `role="alert"` 提示）。历史会话从 `tools_json` 读回
  时 `rowsToMsgs` 原样透传 `card`。
- **程序型定时作业（后端）**：
  - `db/schedule_jobs.rs`：`scheduled_jobs` 增 `kind TEXT NOT NULL DEFAULT 'content'` /
    `app_id TEXT` / `app_params TEXT`（`ensure_scheduled_jobs_columns` 补列，老库缺省
    content）；`ScheduledJob` 增 `kind/app_id/app_params` 与 `is_app_job()`；常量
    `JOB_KIND_CONTENT` / `JOB_KIND_APP` / `MAX_APP_PARAMS_BYTES=64KB`；
    `normalize_job_kind` / `normalize_app_params`（必为 JSON 对象、compact 入库）/
    `validate_app_job_target`（缺程序/归档/session 均 `InvalidArgument{field:"appId"}`）。
    `scheduled_job_create/update` 增 `kind/app_id/app_params`：app 型 content 可空
    （自动生成 `运行程序「{name}」`）、必须选定有效一次性程序、非法参数拒绝、不支持
    preview 档（显式传 preview 拒绝，从内容型预演档切到程序型自动回落自动档）；内容型
    原校验与载荷完全不变；从 app 型切回 content 时清空 `app_id/app_params`。
  - `bot_scheduler.rs`：`classify_job` 对 `is_app_job()` 忽略机器人总开关（内容型
    语义不变）；`run_scheduled_job` 豁免总开关检查、推进 `sched_last` 后分派
    `app_job::run_app_job`；`finalize_job_run` 的 `card_id` 改 `Option<&str>`（内容型传
    `Some(card_id)`，程序型传 `None`，运行记录 `card_id` 为 `NULL`）；`JobEntry` 增
    `job_kind`（序列化 `jobKind`，避免与枚举 tag `kind` 撞名）/`app_id`/`app_params`，
    `schedule_overview` 对程序型查询程序名写 `detail = "程序：{name}"`。
  - `bot_scheduler/app_job.rs`（354 行）：`validate_runnable_app`（归档/session 拒）、
    `app_job_outcome`（成功=退出码 0、摘要缺省「运行完成」；失败优先摘要、其次 stderr
    末个非空行、再退出码兜底）；`run_app_job` 读程序 → 准入 → Python 闸 → 广播
    `sched-status started` → spawn_blocking 内建非交互 `StopGuard` 取令牌调
    `apps::run`（超时取程序声明值）→ 去抖通知 `⏰ 定时程序完成/失败`（key
    `sched_done:{jobId}`，投递失败记 `notify_enqueue_failed`）→ 审计
    `sched_job_done`（带 app/run_id）或 `sched_job_err` → `finalize_job_run`（共用
    历史留档/重试/自动暂停/at 消费）→ 最后广播 `sched-status done/failed`（无
    taskId/sessionId）。运行前失败（程序缺失/归档/会话/闸关/读库错）同样走 finalize，
    不广播 started。
  - `bot_scheduler/sched_tests.rs`：`job()` 与 `JobEntry` 夹具补新字段，锁
    `jobKind` 线协议与「总开关关闭时程序型仍 Dispatch、内容型仍 Held」。
- **定时页程序型配置（前端）**：`src/types.ts` `JobEntry` 增 `jobKind/appId/appParams`；
  `ScheduleEntryEditor.tsx` 作业变体增 `<select aria-label="定时作业类型">`（机器人任务/
  运行程序），app 模式选程序（过滤 `runtime === "session"`）+ JSON 参数输入（非法
  JSON/非对象 `role="alert"` 且禁用提交），隐藏内容输入框；内容型提交载荷保持
  `{content, schedule, retryMax, pauseOnFailure}` 不多传键，app 型带
  `{content:"", schedule, retryMax, pauseOnFailure, kind:"app", appId, appParams}`，
  从 app 型切回内容型显式带 `kind:"content"`；`SchedulePage.tsx` 挂载时拉
  `apps_list_active` 过滤常驻会话程序（失败静默退化为空列表），`saveJob` 仅在有
  `extra` 时展开新键；程序型行标签显示「程序」、隐藏预演/自动切换、编辑回填类型/
  程序/参数、历史复用 `JobRunList`（`cardId=null` 时不显示痕迹按钮）。
- **测试清单**：Rust `apps::invoke` 7 项（参数/准入/卡片形状与截断/失败 null runId）、
  `bot_scheduler::app_job` 4 项（结果归类三分支/准入/失败文案优先级）、
  `db::schedule_jobs` 新增 5 项（老表迁移缺省 content / kind+app 字段落库 / 两种
  规范化规则 / 程序型运行记录 card_id 为 NULL 且保留耗时摘要）、
  `bot/turn_record::tool_done_card_persists_only_when_present`、
  `sched_tests::classify_job_app_kind_ignores_bot_switch` 与程序型收尾广播晚于
  finalize 的源码顺序守卫；前端
  `AppResultCard.test.tsx` 4 项、`MessageList.test.tsx` 2 项、`SchedulePage.test.tsx`
  6 项（新建/参数校验/行展示/历史记录/编辑回填/切回内容型），原 31 项定时页测试
  全部保持通过。
- **未做 / 说明**：PiP（画中画，可选项）由 §五之五 落地；`apps_invoke` 与程序型定时
  作业均只受理一次性 batch 程序，常驻会话程序（`session`）仅在程序页工作台/画中画
  小窗交互；程序型作业与内容型共用作业并发闸（2 槽），长跑程序会占用槽位、其余作业
  排队等待不失败；本次无真机验证。

## 五之五、画中画（PiP）落地位置（2026-12-15）

- **会话状态宿主**（`src/components/AppsPage/AppsSessionContext.tsx`，259 行）：
  `AppsSessionProvider` / `useAppsSession` 挂在 App 壳上、跨页面存活：
  - 常驻订阅 `apps-session`：按 `appId` 维护 `SessionUiState`（`ui` 全量替换、`closed`
    置终态；忽略已结束或更旧 `runId` 的迟到 `ui`）；`starting` 记「已开始运行但尚未
    收到首个 `ui`/终态」；`results` 记各程序最近一次 `AppRunResult`（跨页/重挂载存活，
    会话在程序页卸载期间结束时返回工作台仍能看到结果卡）。
  - 取消意图：`cancelSession(appId, runId?)` 先记「用户主动停止」再调
    `apps_session_cancel`；`consumeCancelRequested(appId)` 供在途 `apps_run` 的失败
    分支判定是否属于预期停止（是则置 `stopped` 终态且不弹错误）；`clearCancelRequested`
    在新一轮运行开始/成功返回时清旧标记。
  - 画中画单窗状态：`pip: {appId,name,icon} | null`、`openPip`（换程序时先取消上一个
    会话，不留无声运行的后台进程）、`closePip`、`isPipped`；`sendAction` 统一回传
    `apps_session_action`（失败记 silent 日志并抛给渲染器 inline 展示）。
- **画中画小窗**（`src/components/AppsPage/AppPipWindow.tsx`，119 行）：固定在应用
  右下角的浮窗（`<aside aria-label="画中画：{name}">`，宽 340px、窄屏不溢出、内容区
  最高 420px/60vh 滚动；`z-30` 低于任务编辑浮窗 z-40、弹窗 z-50、设置壳 z-60、确认/
  错误弹窗 z-100，且在设置壳打开时随主树 `inert`）。头部：图标/名称/`会话 #runId`
  （启动中显示「会话启动中…」）+ 两个操作：**返回工作台**（关闭小窗不取消会话，通知
  壳层切到程序页并直接打开原程序）与**关闭**（运行中 = 先取消会话再关闭；启动中按
  程序取消全部活动会话；已结束 = 仅关闭）。正文复用 8 节点 `SessionUiView`（动作经
  `sendAction` 回传、`file` 节点沿用 `apps_session_open_file` 越界复验）；结束态显示
  `role="status"` 的「会话已结束（终态）」，启动中显示加载态，无界面时给兜底文案。
- **工作台入口与生命周期**（`AppsPage.tsx`、`AppWorkspace.tsx`、`RunResultView.tsx`）：
  - 工作台会话卡（进行中）与「会话启动中…」新增「画中画」按钮 → 退出工作台回到程序库
    并把会话移入小窗（清 `runningAppRef`，所有权转移）；
  - `AppsPage` 接收 `initialAppId` 直接打开目标程序；卸载清理只取消仍在工作台/在途且
    `!isPipped` 的会话，已收进画中画的不动；返回程序库、归档与在程序库重新打开同一
    程序都尊重画中画（归档画中画中的程序会取消会话并关闭小窗；重新打开则由工作台接管
    并收起小窗、不取消会话）；
  - 启动前 `beginSession` 清旧 UI 并置启动中；`runApp` 返回后 `setRunResult` +
    `finishSession` 兜底终态，失败分支按取消意图 `failSession(stopped|error)`；工作台
    `running` 合并「在途/启动中/当前会话未结束」，避免画中画展开后重复启动同一程序。
- **壳层接入**（`src/App.tsx`）：主树与设置壳外包裹 `AppsSessionProvider`；`AppPipWindow`
  挂在主树 flex 容器内（`onOpenApp` → `setView("apps")` + `appsFocus` 变更）；`appsFocus`
  （`{appId,nonce}`）作为 `AppsPage` 的 `key` 与 `initialAppId`，使「返回工作台」重新
  挂载并直达目标程序，离开程序页即清空（之后从导航进程序页回到程序库）。`sessionStatusText`
  抽到 `appShared.tsx` 供工作台会话卡与小窗共用。
- **边界与不做**：单窗（同时只有一个小窗；换程序进画中画会停掉上一个会话）；固定右下角，
  不做拖拽/缩放；只做应用内浮窗，不做系统级 PiP；不开放任何新能力面。
- **测试清单**：`AppsPage.test.tsx` 新增 8 项（收进小窗+动作回传+事件更新+终态 /
  启动中收进 / 跨页保活+关闭停止且不弹错 / 返回工作台不取消 / 程序库打开接管 /
  归档取消并关闭 / 未收进小窗卸载仍取消 / 单窗替换停旧会话）；原有 31 项经 Provider
  包装全部通过；全量前端 1358 项通过；无真机验证。

## 六、参考来源（2026-12 调研）

- MCP Apps 概览：https://modelcontextprotocol.io/extensions/apps/overview
- OpenAI Apps SDK（MCP Apps in ChatGPT）：https://developers.openai.com/apps-sdk/mcp-apps-in-chatgpt
- OpenAI UI guidelines：https://developers.openai.com/plugins/concepts/ui-guidelines
- Claude Artifacts 帮助中心：https://support.claude.com/en/articles/17153992-what-are-artifacts-and-how-do-i-use-them
- A2UI：https://a2ui.org/
- Raycast FAQ（原生渲染）：https://developers.raycast.com/faq
- VS Code Webview API：https://code.visualstudio.com/api/extension-guides/webview
- 微信小程序 MINA 框架：https://developers.weixin.qq.com/miniprogram/dev/framework/MINA.html
- Streamlit Session State/Rerun：https://docs.streamlit.io/get-started/fundamentals/advanced-concepts
- Gradio State：https://www.gradio.app/docs/gradio/state
