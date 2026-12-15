# 程序工作台改造方案（程序库 → 工作台 + 声明式会话）

> 2026-12-15 立项。定位不变：程序是大模型开发时写好的确定性小程序，运行时
> 不连大模型、不花 token、同输入必同输出（见 `docs/APPS-DESIGN-2026-10-15.md`）。
> 本文只改「程序怎么跑、结果怎么呈现、页面怎么组织」。
>
> 状态：**批 0 已落地（2026-12-15）；批 1 起待实施**。当前程序运行仍是 batch
> 一次性脚本；`session` 运行时与声明式 UI 协议是后续批次，不是已上线能力。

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
- 后续展示模式：聊天内嵌卡片（inline card）、工作台（fullscreen）、画中画
  （PiP，小游戏/持续会话）——批 2/3 再分别接入，本期不建空壳。

### 2.3 显示模式对应关系

| 场景 | 展示模式 | 批次 |
|---|---|---|
| 程序页打开某个程序 | 全屏工作台（三栏） | 批 0 |
| 聊天里调用程序返回结果 | inline 卡片，主操作 ≤ 2 | 批 3 |
| 小游戏 / 持续会话 | 画中画（PiP） | 批 3 以后可选项 |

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
{"type":"action","action":"answer","payload":{"value":"B"}}
{"type":"done","summary":"答对 4 题","result":{"score":4,"total":5}}
{"type":"error","message":"..."}
```

   - `action` 的 `id`/`action` 由 `button`/`input` 节点的 `action` 指定（缺省用
     节点 `id`）；`payload` 为节点当前值。宿主只转发声明过的动作，程序端不得
     依赖任意宿主能力。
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
- 会话限额：沿用 `timeoutSecs` 作为会话硬上限；空闲超时（批 1 可先按总超时
  一刀切）；会话结束/程序页离开/应用退出时杀进程组。输出总量沿用 64KB 上限
  （`session` 的 UI 消息总量另设上限，防刷屏）。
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
| 1 | manifest `runtime` + DB 迁移 + 创建/更新/导入导出/版本快照透传 + session 驱动骨架（进程/NDJSON/超时/收尾）+ `app_runs.kind` | 老数据缺省 batch；非法 runtime 拒绝；NDJSON 正常/坏行/超时/停止/单行超限；session 与 batch 共用沙箱；运行行落入终态 |
| 2 | 声明式节点渲染器（8 节点）+ 会话工作台接入 + action 回传 + file 越界拒绝 + 未知节点降级 | 每节点渲染；未知节点降级；action payload；文件路径越界拒；会话结束 UI 置终态 |
| 3 | 聊天内嵌 inline 卡片 + `apps_invoke` / 定时调用 + PiP（小游戏可选） | 聊天结果卡、定时运行记录 |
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
