# 架构事实表：工具的跑位、闸与强制缺口（2026-10-30）

> 本文是**现状盘点**（不是方案，不含待办）。落地后的行为以代码为准。
>
> 用途：评估任何新闸（目的地白名单 / seatbelt / rlimit 补齐 / 子 agent 联网面）
> 之前先查这张表——尤其是 §五「强制缺口清单」。
>
> 相关文档：《`docs/RUN-PYTHON-NETWORK-POLICY-2026-10-30.md`》（run_python 断网口径）、
> 《`docs/HTTP-REQUEST-TOOL-DESIGN-2026-10-30.md`》（专用 HTTP 工具与目的地闸）。

## 一、读法：三条口径

### 1.1 「沙箱」在本仓只有一个含义

指 `src-tauri/src/py/runtime.rs` 那套 Python 执行沙箱。它的维度是**资源 + 生命周期**：
内存限额、CPU 限额、进程数限额、时长、输出上限、独立临时目录、进程组连坐杀。

它**不是**能力维度的隔离：不隔离文件系统、不隔离网络、不禁止起子进程。所以「run_python 在
沙箱里」这句话容易误读成「它被关住了」——实际是「它只是被限量了」。

### 1.2 闸 ≠ 强制

| | 闸（gate） | 强制（enforcement） |
|---|---|---|
| 形态 | 判定「要不要做」 | 「做了也拦得住」 |
| 载体 | dispatch 的闸序 + 各工具本体的闸 | OS 级机制（rlimit / Job / seatbelt / netns） |
| 可被绕过 | 逻辑错误、提示词失守、用户误点 | 绕不过（前提是机制本身没被关掉） |
| 本仓覆盖 | 几乎所有工具 | **只有 py 执行一条路径，且只在资源维度** |

### 1.3 本文的四列

**跑位**（在哪执行）→ **数据边界**（能碰到什么）→ **闸**（判定层）→ **强制层**（有没有 OS 级兜底）。

## 二、闸序：dispatch 的执行链（`src-tauri/src/bot/dispatch.rs`）

工具调用按固定顺序过闸。**顺序本身就是设计**：越靠前越便宜、越通用。

| 序 | 闸 | 位置 | 判定 | 失败方向 | 审计事件 |
|---|---|---|---|---|---|
| 0 | `tool.call` 记账 | `dispatch.rs:688` | — | — | `tool.call` |
| 0.5 | L4 `pre_tool` 钩子层 | `dispatch.rs:692` `run_pre_tool_layer` | 外部注册的钩子只读拦截 | **钩子返 Err / panic → fail-open 放行**（只记审计）；只有 `Interrupt` 才拒 | `pre_tool.hook_failed` / `pre_tool.hook_interrupt` |
| 0.55 | 活动技能 `allowed-tools` | `dispatch.rs:700` `allowed_tools_violation` | 技能作者自限的工具集合 | 硬拒 | `skill.allowed_tools_violation` |
| 0.57 | 休眠组兜底闸 | `dispatch.rs:733` `groups::deferred_gate` | 分组挂载时休眠工具（桌面系统 / 受管服务 / 程序）未激活即拒；开关关 / 已激活 / 非休眠工具直通，`use_skill` 豁免 | 硬拒（`denied` 构造在 `bot/registry/groups.rs:238`，dispatch 侧只 `return denied`；文案带 `activate_tools` 自愈指引） | `pre_execute.deny` + `tool.return`（reason=`deferred_group`） |
| 0.6 | per-tool 规则表 | `dispatch.rs:749` `tool_rule_gate` → `bot_fs::tool_rule_for` | 设置页授权卡：`deny` / `ask` / `allow` | `deny` 硬拒；`ask` 弹确认，被拒则拒 | `tool_rule.hit` |
| 0.58 | 语音会话范围闸 | `dispatch.rs:759` `vc::scope::tool_allowed_in_vc`（2026-12-24；2027-01-01 起含内置 Playwright 白名单） | 语音会话（`VC_SESSIONS` 在册）里只放行桌面组 + ask_user / get_current_time / activate_tools / hand_off_to_chat + 内置 Playwright 浏览器工具白名单（12 个 `browser_*`，只认 `builtin-playwright`；非白名单 MCP 与其它 MCP 服务器硬拒）；范围外硬拒（⚠️ 前缀，配平 tool.return + `vc.scope_denied` 审计）。普通聊天 / 任务执行未登记恒不触发；activate_tools 激活其它组后本闸仍拒（两层正交）。浏览器变更类动作另经 `execute_mcp_tool` 的 `voice_mcp_action_gate` 走语音确认并计 `VC_MAX_MUTATING_ACTIONS` 预算（确认过了才计） |
| 2 | Skill 步骤钩子 | `dispatch.rs:782` `skill_on_step` | 活动技能的计数 / 熔断 | 熔断 = Denied（不是 Warn） | `skill_on_step_error` |
| 1.6 | 子 agent 会话白名单 | `dispatch.rs:803` | 判据是 `ctx.tools`（profile ∩ per-onion 的交集） | 硬拒 | `subagent_whitelist_deny` |
| 3 | 入参 JSON 闸 | `dispatch.rs:860` `invalid_args_message` | 参数合法 | 硬拒 | — |
| 4 | **工具本体的闸** | 各工具自己 | 路径 / 目的地 / 开关 / 确认弹窗 | 拒 | 各工具自记 |

**级数与早退的口径**（SOP 与 AGENTS.md 按同一套数）：dispatch 闸序 **8 级**——上表序 0 ~ 3，
含 0 `tool.call` 记账与 0.57 休眠组兜底闸。**工具本体闸在 dispatch 之后、各工具自己实现，
不计入这 8 级**（末行只为交代全链形状）。早退 **9 条** = `dispatch.rs` 生产段 8 个
`ToolResult::denied(` 构造处（363 / 401 / 429 / 473 / 597 / 647 / 682 / 746）+ 跨文件 1 处
（0.57 的 `bot/registry/groups.rs:238`）；`dispatch/pre_tool_hook_tests.rs` 的计数断言锁的
是前者那个 8。

**两条必须记住的结构事实：**

1. **dispatch 层只管「能不能调这个工具」，管不了「这个工具能碰什么」。** 后者分散在各工具
   本体里各写各的：`bot_fs` 的路径闸、`bot_web` 的公网闸、`py::commands::ensure_py_enabled`
   的 Python 开关、`bot/services` 的端口闸……**这正是口径容易漂移的根源**——新增一个能碰
   同一类资源的工具，旧工具的闸不会自动套用到它身上。
2. dispatch 层的早退恰好 **8 处**（`dispatch/pre_tool_hook_tests.rs` 用计数断言锁住）：
   pre_tool 钩子拒绝 / allowed-tools 集合外 / 规则 deny / **规则 ask 分支对子 agent 直接拒** /
   确认被拒 / skill 熔断 / 子 agent 白名单外 / arguments 非法 JSON。工具本体的拒绝不在这
   8 处计数里。
3. **回灌统一包裹（闸序之后的最后一站）**：执行过的工具（Ok/Warn/Error）结果在
   模型循环薄壳的漏斗内统一加数据声明头（`bot_model_loop::output::wrap_tool_output`，
   前缀 `bot::format::TOOL_OUTPUT_ENVELOPE_PREFIX`）；Denied 不包（拒文是系统指引）。
   trace 存档在包裹前发生——凭证召回拿到的是原文；claims 的回声判定先剥声明头。
   新增能带外部内容进上下文的工具/旁路时，先核它落在漏斗内（自动包裹）还是旁路
   （要单独处理，见 SOP K 维度）。

## 三、事实表 A：76 个工具逐条

> 工具数 76 = `bot::registry::TOOLS_TABLE` 条目数（2026-11-11 +2：submit_result 终局提交（仅子 agent 可见）+ resume_subagent 跨进程续跑（仅主 agent 可见）；2026-12-15 +1：apps_invoke 聊天内运行一次性程序，入 apps 休眠组；2026-12-24 +2：ui_key / ui_scroll 按键与滚动，入 desktop 组；2026-12-24 +1：ui_batch 确定性动作批次，入 desktop 组；2026-12-25 +1：hand_off_to_chat 语音转交聊天助手，仅语音档可见、不进工具组；2026-12-25 +1：ui_mouse 坐标级 agent 鼠标（move / click（左/右/中键与 1-3 连击）/ drag / scroll + 光标浮层），入 desktop 组；2026-12-26 +1：open_app 按系统显示名打开桌面应用，入 desktop 组）；
> `read_own_card` / `write_artifact_file` 仅子 agent 可见，不进主 agent 清单；`hand_off_to_chat` 仅语音档可见（`VOICE_ONLY_TOOLS`），不进聊天/组挂载/子 agent 清单。

### G1 任务卡（10 个）

| 工具 | 跑位 | 数据边界 | 闸 | 强制层 |
|---|---|---|---|---|
| `query_tasks` / `query_single_task` | 宿主进程内 | 读本机 DB | 不在任何子 agent profile 白名单（主 agent 专属；子 agent 靠 read_own_card 读自己的任务卡） | 无 |
| `create_task` / `complete_task` / `edit_task` / `add_subtask` / `toggle_subtask` / `remove_subtask` / `link_file_to_task` | 宿主进程内 | 写本机 DB | **主状态写全部不在子 agent 白名单**（dispatch 1.6 兜底） | 无 |
| `delete_task` | 宿主进程内 | 移回收站，可恢复 | 删前弹确认，60s 无响应默认拒（`SPEC.md:303`） | 无 |

### G2 本地文件读（5 个）

| 工具 | 跑位 | 数据边界 | 闸 | 强制层 |
|---|---|---|---|---|
| `read_text_file` / `grep_files` / `list_files` | 宿主进程内 | **读白名单内任意路径**：桌面/下载/文档 + 任务卡绑定文件夹 + 设置页 `allowedDirs` | `bot_fs::resolve_with_perm`：白名单外 `ask` 弹确认 / `yolo` 放行 | 无（文件系统隔离不存在） |
| `extract_document` | 宿主进程内 | 同上；PDF 走 `pypdf`/PyMuPDF | 同上 | 无 |
| `ocr_image` | 宿主进程内（macOS Vision / Windows PP-OCRv6 本地推理） | 只收**本地路径**，网络路径在入口直接拒 | 同上 + **隐私红线：图片绝不上传外网**（`ocr.rs:3-5`、`schemas.rs:66`） | 无（但这条红线靠「不实现网络路径」成立） |

### G3 本地文件写（7 个）

| 工具 | 跑位 | 数据边界 | 闸 | 强制层 |
|---|---|---|---|---|
| `edit_file` / `write_file` | 宿主进程内 | **可写白名单**：AI_Gen_Files + 任务卡绑定文件夹 + `allowedDirs`。桌面/下载/文档**只读不可写** | 白名单外按 perm_mode 两分支（ask 弹确认 / yolo 放行）；覆盖已有文件弹确认（含 yolo） | 无 |
| `manage_file` | 宿主进程内 | copy/move/delete；源在读白名单、目标在可写白名单 | delete 删前弹确认（60s 默认拒）；目标已存在不覆盖；符号链接不跟随 | 无（delete 走系统回收站，可恢复） |
| `unpack_archive` / `pack_archive` | 宿主进程内 | 解压目标默认可写目录 | 条目路径逐条校验（`..` / 绝对路径 / 盘符 / 软链跳过并列出）；单文件 64MB / 整包 256MB / 条目 5000 上限 | 无 |
| `copy_file_to_clipboard` | 宿主进程内 | 读白名单内文件 → 系统剪贴板 | 读白名单 | 无 |
| `write_artifact_file` | 宿主进程内 | 产物目录 | 子 agent 专属 | 无 |

### G4 文档产出（5 个）

| 工具 | 跑位 | 数据边界 | 闸 | 强制层 |
|---|---|---|---|---|
| `create_word` / `create_word_revisions` / `create_excel` / `create_ppt` / `create_pdf` | 宿主进程内 | 产物落 AI_Gen_Files | 修订模式写副本不覆盖原文件；Excel = 开头按文本保存（公式注入防护，schema 承诺与实现同口径） | 无 |

### G5 联网（2 个现有）

| 工具 | 跑位 | 数据边界 | 闸 | 强制层 |
|---|---|---|---|---|
| `web_search` | 宿主进程内（reqwest） | **产品自有出口**：DeepSeek / Tavily / Brave API（三选一互斥，双开报 Conflict），或 Bing + 百度网页抓取 | 结果体 2MB 线；输出 6000 字 | 无（目的地是产品/用户配的 provider） |
| `fetch_url` | 宿主进程内（reqwest） | **任意公网 http/https** | ① 公网闸 `check_public_url`（协议 + 主机 + DNS 全部 IP 都要公网，含环回/私网/链路本地 `169.254.x`）；② 钉 IP 防 DNS TOCTOU；③ 不跟随自动重定向、手动逐跳校验 Location；④ 内容类型闸（只收 html/xml/text，**JSON/PDF 被拒**）；⑤ 10MB 传输闸（流式封顶，不信 Content-Length）；⑥ 30K 字切片 + offset 续读 | **无目的地白名单（2026-10-31 拍板 D1 不做）**——GET 查询串外传是已知缺口，靠提示词防线 + 在场可见性兜底；Jina 兜底采用时记 `web.jina_fallback` |
| `http_request` | 宿主进程内（reqwest，`bot_web/http.rs` + `bot/tools/http.rs`） | 任意公网 http/https（POST/PUT/PATCH/DELETE/HEAD + 请求体 + 自定义头）；`saveAs` 写 AI_Gen_Files | ① 公网闸（同 fetch_url）；② **目的地闸每跳都判**（`bot_web/destination.rs`：产品自有出口 / allowedDomains 白名单 + provider + MCP 端点 → 放行；白名单外 ask 弹窗、批准仅本会话；子 agent 与无人值守直接拒）；③ 重定向手动逐跳 + https→http 降级拒；④ 响应头凭据类（set-cookie 等）只回名；⑤ `keyring:`/`env:` 凭据引用真值不过模型；⑥ args_preview 特例裁 method+host+path | 弹窗授权是 UI 层强制；审计 `bot.http_request` 只记 host/method/status/bytes/dest |

### G6 Python 执行（2 个工具 + 1 类程序）

| 能力 | 跑位 | 数据边界 | 闸 | 强制层 |
|---|---|---|---|---|
| `run_python` | **py 沙箱子进程**（macOS 再包一层 sandbox-exec） | **用户权限读任意文件**；**不联网**（macOS seatbelt `(deny network*)` 内核级全拒；Windows 提示词软约束）；可起子进程（被 NPROC 限量，macOS 下子进程同断网）；临时目录内写 | ① `ensure_py_enabled`（设置页开关默认关闭，yolo 免开关）；② 提示词红线；③ 沙箱临时目录只加读侧 | **有（资源维度）**：AS（timeout×8MB，钳 256MB–2GB）、CPU（timeout+10s）、NPROC（用户进程基数+64）、时长（默认 120s / 上限 600s）、输出 64KB、进程组连坐杀、Windows Job Object；**macOS 另有网络面强制**（2026-10-31）：seatbelt 自证探测 + fail-closed（闸不证明生效就拒跑，`py/seatbelt.rs`），apps 同享。**无文件隔离** |
| `ast_inspect` | 同一 py 沙箱 | 读 `.py` 文件（路径先过白名单闸），**只解析不执行** | 同上 | 同上（但它没有出网需求，禁网是零成本） |
| apps 上架程序 | 同一 py 沙箱（`apps/mod.rs:151`） | 同 `run_python` | 同一 Python 开关（`apps/commands.rs:64`：「同一执行面同一口径」） | 同上，超时上限 1800s（`runtime.rs:42`） |

### G7 技能（4 个）

| 工具 | 跑位 | 数据边界 | 闸 | 强制层 |
|---|---|---|---|---|
| `use_skill` | 宿主进程内 | 读已装技能（技能内可用工具受 `allowed-tools` 声明限制） | dispatch 0.55 + 0.6（`use_skill` 两处豁免） | 无 |
| `create_skill` | 宿主进程内 | 写技能目录 | **准入核**（frontmatter / intents 危险词 / intents 模式可编译且不过宽 / `mode=auto` 必须含 `## Step N:` 块）+ **用户确认** | 无 |
| `install_skill` | 宿主进程内（**reqwest 下载，不 spawn git**） | 写技能目录 | 同准入核 + 用户确认；来源限 GitHub / SkillHub / zip 直链 | 无（下载内容不校验签名） |
| `search_skills` | 宿主进程内 | 出网到 SkillHub | — | 无 |

### G8 子 agent（4 个）

| 工具 | 跑位 | 数据边界 | 闸 | 强制层 |
|---|---|---|---|---|
| `spawn_subagent` / `check_subagent` / `cancel_subagent` | 宿主进程内（起子会话） | 子 agent 拿到的工具 = profile ∩ per-onion `allowed` | dispatch 1.6 兜底（**递归禁用**：子 agent 调 spawn/check/cancel 一律拒） | 无 |
| `read_own_card` | 宿主进程内 | 读自己的任务卡 | 子 agent 专属 | 无 |
| `submit_result` | 宿主进程内（纯校验） | 参数即收尾 JSON（status/summary 校验，其余键透传） | 子 agent 专属 + 模型循环终局分支（成功即回合结束）+ 收尾窗放行 + onion 交集豁免 | 收尾分类器按结构识别 |
| `resume_subagent` | 宿主进程内（事务：行翻 queued + 派发待办同事务） | 读 sidecar（session_history.json）校验原料 | 主 agent 专属（子 agent 递归禁用同款）+ 仅 budget_exceeded 行 + sidecar 可装载 | reopen_subagent_for_resume（终态转移的唯一显式例外） |


### G9 桌面与系统（15 个）

| 工具 | 跑位 | 数据边界 | 闸 | 强制层 |
|---|---|---|---|---|
| `list_windows` / `activate_window` / `ui_inspect` / `ui_click` / `ui_type` / `wait_for_element` | 宿主进程内（**驱动别的应用**） | **能操作已登录窗口**——点「发送 / 提交 / 支付 / 删除」 | ① 独立开关「允许机器人操作桌面界面」默认关闭；② 这类按钮前弹确认，用户拒绝不重试；③ 密码 / 验证码不代填；④ 确认通过后先把目标窗口置回前台再注入（确认弹窗挂在主窗口里，会抢走前台）；⑤ Chromium 系应用读树按需开启网页无障碍树（AXEnhancedUserInterface，应用会话级）；⑥ `ui_click` 对不支持 AXPress 的控件（网页静态文字 / 文本框）退回坐标点击（要求窗口在前台）；⑦ `activate_window` 的 NSRunningApplication.activate 不生效时回退 AXFrontmost + AXRaise 并复核前台 | 无 |
| `screenshot` | **子进程**：macOS `screencapture` / Windows `silent_cmd` 拉 PowerShell | 主显示器全屏 | 屏幕录制权限；PNG 落 AI_Gen_Files；语音会话下任一可见窗口命中遮蔽名单整屏拒绝（`blocked_visible_app`，fail-closed），视觉降级（不能看图）时采集前拒绝并审计 `vc.capture_skipped reason=vision_fallback` | 无（命令名固定，不是模型给的） |
| `open_url` | 宿主进程内 | 把链接丢给系统浏览器（仅公网 http/https） | 公网地址 | 无 |
| `open_app` | 宿主进程内 | 按系统显示名解析桌面应用并调用系统默认方式打开（macOS 标准目录扫描 + `mdfind` 中文显示名回退；Windows 开始菜单快捷方式解析）；不接受路径或参数，不执行任意命令 | 交互关闭（`interactive=false`）拒绝；名称含路径分隔符拒绝；语音会话按输入名与解析得到的应用名各过一遍遮蔽名单（fail-closed）；审计 `desktop.open_app` | 无（仅打开已安装应用） |
| `reveal_path` | 宿主进程内 | 在访达/资源管理器显示文件 | 白名单目录内 | 无 |
| `clipboard_write` | 宿主进程内 | 写系统剪贴板 | — | 无 |
| `ui_key` / `ui_scroll` | 宿主进程内（**驱动别的应用**：按键 / 滚轮注入） | 前台窗口焦点控件注入白名单键（enter=确认/发送；find/selectAll=Cmd/Ctrl 组合键）；窗口中心滚动 | ① 同组独立开关；② 白名单外应用弹确认；语音会话里回车一律确认（VOICE-CONTROL 方案 §4.6）；③ 前台判定 fail-closed + 注入持全局互斥；④ 确认通过后先把目标窗口置回前台再注入 | 无 |
| `ui_batch` | 宿主进程内（**按顺序逐步驱动别的应用**，不是并发） | 一批最多 12 个确定性动作：`activate_window` / `ui_click` / `ui_type` / `ui_key` / `ui_scroll` / `ui_mouse` / `wait_for_element`；同一时刻只有一个前台窗口，注入持全局互斥；整屏坐标模式（顶层或步骤无 windowId / `screen`）只允许 `ui_mouse` 步骤、不写 windowId，其他动作缺可用 windowId 预检拒绝 | ① **全量预检**：缺参 / 超 12 步 / 不支持的动作 / `ui_type` 带换行 / `ui_key` 非白名单键 / `ui_scroll` 方向非法 / `ui_mouse` 手势或按键非白名单、count 非 1-3、scroll 缺方向或方向非法、坐标越界（drag 另须 toX/toY）、非 `ui_mouse` 步骤无可用 windowId，任一项即整批拒绝、零执行零步骤事件；② **每步仍逐道过单工具全部闸**（独立总开关、窗口身份、危险确认、前台闸、敏感控件禁打、语音会话范围与动作预算）；③ 首错或被拒即停，余步标 `skipped`；④ 批内步骤关闭逐步动作反馈，整批结束对最后成功步骤窗口附一次树差分 + settle 终帧内存截图（模型能看图且本轮动作截图额度未用尽时；每轮动作后上限 4 张；最后成功步骤为整屏模式时无窗口可附、跳过终帧反馈）；每步状态经 `bot-ui-step` 广播（`running` / `ok` / `warn` / `failed` / `denied` / `skipped`），整体状态按结果映射 | 无（不新增动作通道，承接单工具已有的确认与闸） |
| `ui_mouse` | 宿主进程内（**驱动别的应用**：坐标级鼠标注入 + 独立可见 agent 光标浮层 `vc-cursor`） | 两种坐标模式：带 `windowId` 为窗口内归一化坐标 x/y 0-1000（右上/右下界收敛到窗口内最后一像素，执行前与注入锁内按窗口实时矩形换算屏幕坐标）；不传 `windowId` / 空串 / `"screen"` 为整屏坐标模式（整屏 0-1000，基准 macOS 主显示器 / Windows 虚拟桌面，可点桌面、菜单栏、Dock 等窗口外目标）；手势 move / click（`button`=left/right/middle，`count`=1-3 含双击、三击）/ drag（`button` 默认 left，另带 toX/toY）/ scroll（`direction`=up/down，`lines` 1-30 默认 5，在落点滚轮滚动）；光标浮层 96×96 透明置顶（蓝色大号箭头 #2563eb 填充 + 3px 白描边 + 阴影，热点偏移 30,28，Windows 按 DPI 缩放；点击涟漪 24×24 蓝色描边锚在热点）、点击穿透、不抢焦点、动作结束后保持完整可见 3 秒（涟漪播完）再隐藏、退出销毁，状态含 active / click / right-click / middle-click / scroll-up / scroll-down / drag-start / drag / drag-end / idle（idle 在隐藏时广播，空闲态不淡没箭头） | ① 复用四道闸（独立总开关、窗口级授权、危险确认、遮蔽名单与敏感控件）；② 窗口模式目标窗口必须在前台（入口与锁内各一次 fail-closed），确认后先回置前台；整屏模式不要求前台，系统级命中取归属应用：命中自身进程窗口拒绝，命中应用过遮蔽名单（未命中时按前台应用 fail-closed，名单读取失败拒绝），锁内按整屏实时矩形重算并复核自身窗口 / 遮蔽名单 / 命中签名（pid+role+title+description）一致后才注入；③ 确认策略按会话与设置分档：普通聊天会话保持原口径（窗口模式按应用级白名单 trusted 免确认 / 未信任确认，整屏模式一律 `screen_target` 确认）；语音会话默认只保留不可逆与未信任应用确认——move 一律免确认，click / drag / scroll 可信应用免确认、未信任应用确认 `untrusted_app`（可「始终信任此应用」），click 命中不可逆词表控件优先 `irreversible_action`（高危），无标题控件与落点未识别不再单独确认（命中无标签非可交互容器时仍按控件树解析到具体可交互叶子用于不可逆判定与成功文案）；整屏模式语音按命中应用信任名单判定（`app_name_is_trusted`）：move 免确认、click 不可逆优先 `irreversible_action` / 可信免确认 / 未信任 `untrusted_app`（可始终信任）/ 命中未知 `screen_target`、scroll 同命中可信逻辑、drag 起终点均命中且可信才免确认（任一端未信任 `untrusted_app`、缺命中 `screen_target`）；语音设置开启「鼠标操作免确认」后语音会话 ui_mouse 全部手势（含整屏、拖拽、不可逆）免确认；④ 窗口模式 click / drag 计语音改动预算并留前后截图与树差分/动作后截图（每轮上限 4 张），scroll 不计预算、不留前后追踪截图但同样接树差分/动作后截图，move 不计预算不截图；整屏模式 click / drag 同样计预算并留前后截图但不附树差分/动作后截图，move / scroll 不计预算不截屏；⑤ 注入持全局互斥；审计事件 `ui.mouse`（click 带 button/count，drag 带 button/toX/toY，scroll 带 direction/lines；整屏模式 window 为 `screen`、app 为命中应用或「屏幕」） | 无（整屏模式操作自身窗口被拒、命中应用走遮蔽名单；语音默认按不可逆与未信任应用确认，整屏命中可信免确认 / 未信任可始终信任 / 未知 `screen_target`，设置「鼠标操作免确认」开启后全免；非语音整屏仍一律确认） |

### G10 受管服务（3 个）

| 工具 | 跑位 | 数据边界 | 闸 | 强制层 |
|---|---|---|---|---|
| `start_service` / `stop_service` / `list_services` | **独立子进程**，长驻 | **跑用户指定的命令**（白名单启动器） | ① 启动器白名单；② cwd 过 `bot_fs` 路径闸；③ **端口/监听地址闸**：默认只许 loopback，放开非 loopback 要单独开关；④ 资源观测告警（RSS/CPU 超阈值出声，不自动杀） | **无 rlimit**（SPEC 明写「不继承 run_python 的 rlimit」——Linux 上 `RLIMIT_AS=480MB` 会让 node 启动即失败）。Windows 侧复用 `py::runtime::win_job` 的 `create_kill_on_close()`，但那只保证「宿主一死就杀光」，无内存/CPU 限额 |

### G11 记忆 / 计划 / 问答（7 个）

| 工具 | 跑位 | 数据边界 | 闸 | 强制层 |
|---|---|---|---|---|
| `remember_fact` / `recall_facts` / `record_lesson` | 宿主进程内 | 写/读本机 DB | 子 agent 白名单 | 无 |
| `get_current_time` / `update_plan` / `lookup_receipt` / `ask_user` | 宿主进程内 | 无外部副作用 | 子 agent 白名单（`update_plan` 等） | 无 |

### G12 提醒（3 个）

| 工具 | 跑位 | 数据边界 | 闸 | 强制层 |
|---|---|---|---|---|
| `schedule_reminder` / `list_reminders` / `cancel_reminder` | 宿主进程内 | 写 DB + 到点发系统通知 | — | 无。**提醒到点只说话，不执行任何内容**；执行是定时作业那条路 |

### G13 程序管理（4 个）

| 工具 | 跑位 | 数据边界 | 闸 | 强制层 |
|---|---|---|---|---|
| `apps_list` | 宿主进程内 | 读程序登记表 | — | 无 |
| `apps_create` / `apps_update_files` | 宿主进程内（写脚本） | 写程序目录 | 写路径无 Python 开关闸（写 .py 不执行）；开关闸挂执行面 `apps_run`（`apps/commands.rs:64`） | 无 |
| `apps_invoke` | 宿主进程内（程序 runner，无网沙箱同 apps） | 运行已登记程序，产物写 `output/<run_id>/` | `ensure_py_enabled` 执行闸（与 `apps_run` 同口径）；仅受理一次性 batch 程序（归档与 `session` 常驻会话程序拒，后者指引去工作台）；停止令牌取自 `ctx.stop`，`/stop` 可中断在途程序 | 结果附结构化 `app-result` 卡片随 `bot-tool-done` 与回合落库；无网络 |

### 语音专属（1 个，不进工具组）

| 工具 | 跑位 | 数据边界 | 闸 | 强制层 |
|---|---|---|---|---|
| `hand_off_to_chat` | 宿主进程内（用户确认后新建聊天会话并后台起聊天回合） | 写本机 DB（新建 `session_kind='chat'` 会话）+ 后台调聊天模型（模型可见完整聊天工具面） | 仅语音档 schema 可见（`VOICE_ONLY_TOOLS`，聊天/组挂载/子 agent 清单不露）；工具本体守卫要求调用会话是 `VC_SESSIONS` 在册语音会话，非语音硬拒并记 `voice.handoff_denied`；每轮语音指令最多转交 1 次（`VC_MAX_HANDOFFS_PER_TURN`，超限直接拒并记 `voice.handoff_denied` reason=turn_limit）；转交前强制走 `bot_slash::ask_user_confirm`（语音会话置前 + 系统通知 + 浮窗待确认；确认详情展示任务预览与是否附带上下文；拒绝/超时/主窗口不可见记 `voice.handoff_rejected`，批准后才扣额度并建会话）；`request` 必填（4000 字符上限）、`context` 可选（2000 字符上限）按字符裁剪；建会话失败向模型返回错误并记 `voice.handoff_failed`，后台回合失败（含 busy）只记 `voice.handoff_failed`（语音回合已收尾） | 语音会话确认闸（主窗口置前/系统通知/浮窗待确认）；后台聊天回合走聊天档自身安全闸与确认 |

## 四、事实表 B：py 沙箱的能力矩阵

| 维度 | 管不管 | 实现 | 备注 |
|---|---|---|---|
| 内存 | ✅ | `RLIMIT_AS` = timeout×8MB，钳 256MB–2GB（`runtime.rs:58`） | Windows 走 Job Object |
| CPU | ✅ | `RLIMIT_CPU` = timeout+10s（`runtime.rs:65`） | |
| 进程数 | ⚠️ 限量非禁止 | `RLIMIT_NPROC` = 用户进程基数 + 64（`runtime.rs:69-80`） | **按用户计数**；单个子进程照样起得来（`curl` 能跑） |
| 时长 | ✅ | 默认 120s / 上限 600s；apps 1800s | 超时强杀进程组 |
| 输出量 | ✅ | 64KB | |
| 落盘位置 | ⚠️ 弱 | 独立临时目录（`py_runs_root()` = temp/wmessage-py-runs/<uuid>） | 目录只加**读侧**白名单——模型不能往沙箱里写；但沙箱外任何可写路径都能写 |
| 文件系统 | ❌ | 无 | 以当前用户权限读任意文件 |
| 网络 | ❌→✅（macOS） | 无 → seatbelt（2026-10-31，`py/seatbelt.rs`：deny network* + 自证探测 + fail-closed） | Windows 可直连任意地址（软约束）；macOS 内核级全拒含 loopback |
| 子进程 | ❌ | 无禁止 | 被 NPROC / CPU / 进程组连坐间接约束 |
| 系统设置 | ❌ | 无 | 提示词说「绝不」，技术层不管 |

**探测与降级的诚实性**（值得单独记）：`SETRLIMIT_PROBE_SCRIPT` 逐资源探测可用性，探针取值
就是生产上限（由 argv 从 Rust 常量传入，不在脚本文本里写死），探测值被拒 → 从严判
Unavailable 留痕（丢限额但诚实），绝不误判「可用」静默失效（`runtime.rs:688-694`）。

## 五、强制缺口清单（按「能力面 × 强制缺口」排）

| 能力 | 能力面 | 强制层 | 缺口 |
|---|---|---|---|
| `run_python` | 读任意文件、执行任意代码 | 资源限额 + macOS seatbelt 网络面（2026-10-31） | **无文件隔离、无子进程禁止**（网络面 macOS 已关、Windows 软约束） |
| `start_service` | 起长驻进程、可监听端口 | 端口闸 + 资源告警 | **无 rlimit**——长驻进程不受内存/CPU 限额约束 |
| MCP stdio 服务器 | 跑用户配置的程序 | 启动器白名单 + cwd 路径闸 | **无 rlimit、无 seccomp**；程序本体由用户在设置页指定 |
| `ui_click` | 操作已登录窗口（发送 / 支付 / 删除） | 危险按钮弹确认 | **确认可被跳过**（提示词说「不反复重试」，但闸本身拦不住一次误点） |
| `install_skill` | 下载并落盘可执行内容 | 准入核 + 用户确认 | 无签名校验；准入核查的是意图模式不是代码行为 |
| `fetch_url` | 任意公网 + 查询串外传 | 公网闸（挡私网/环回/元数据） | **无目的地白名单（D1 拍板不做）**——GET 查询串可夹带数据，已知缺口靠提示词防线兜底 |
| `write_file` / `edit_file` | 写白名单外路径 | perm_mode 两分支（ask 弹确认 / yolo 放行） | ask 模式下靠弹窗，非强制 |
| `write_artifact_file` / `create_*` | 产物落盘 | 路径限定在 AI_Gen_Files | 范围本身窄，风险低 |

**这张表的读法**：`run_python` 是**唯一被限额的那条**，也是**能力最窄的那条**（只能用
stdlib）。按「能力面 × 强制缺口」排，真正排在前面的是 `start_service` 与 MCP stdio——它们
既没有 rlimit，也没有能力维度的限制。

## 六、从这张表得出的三条结论

1. **只有 py 执行这一条路径有 OS 级强制。** 资源维度全平台；**网络维度自 2026-10-31 起
   macOS 也有**（seatbelt，本仓第一条能力维度的沙箱）；文件 / 进程维度仍无。Windows 三维全靠软约束 + 资源限额。
2. **闸的分布是分散的，闸序是集中的。** dispatch 管「能不能调」，工具本体管「能碰什么」。
   新增一个能碰同类资源的工具时，旧闸不会自动套用——这是口径漂移的结构性来源，也解释了
   为什么「主聊天提示词改了、子 agent 漏改」这类问题会反复出现。
3. **fail-open 有两处，必须记住**：① L4 钩子返 Err / panic → 放行（只记审计）；② 受管
   服务不继承 rlimit（刻意为之：否则会误杀构建中的 dev server）。两处都是有意设计，但都
   意味着「闸看起来在，实际不兜底」。

## 七、核查口径与已知空白

- 工具清单以 `bot::registry::TOOLS_TABLE` 为准（76 条，其中 `submit_result` 不入休眠组）；本文按 13 组归类（另列语音专属 1 个），组内同名工具
  共用一行闸与边界。
- 闸序以 `bot/dispatch.rs` 的 `execute_tool_impl` 为准；早退**构造处 8**（dispatch 生产段
  `ToolResult::denied(`）由 `dispatch/pre_tool_hook_tests.rs` 的计数断言锁住，早退**路径
  9 条**——多出的 1 条是 0.57 在 `bot/registry/groups.rs:238` 跨文件构造。
- **已对齐（2026-10-31）**：MCP http 端点 host 与 provider base_url 已并入目的地闸的
  统一判定源（`bot_web/destination.rs::user_configured_hosts`）——用户配的出口天然属
  信任域，不再另立第二套账。
- **语音起点上下文预取**（2026-12-26，`vc/context.rs` / `vc/runner.rs`）：
  **语音编排变化、工具/闸序不变**——语音起点用流式 VAD `SpeechStart` 在产品侧单飞预取前台窗口
  上下文（只缓存 Ready、只存内存、TTL 30 秒），`begin_vc_turn` 消费前重读遮蔽名单并复检窗口
  身份与 ≤5 秒年龄，命中不调用 `assemble`、不重复截图，失败/过期/换窗/名单拒绝回落 `assemble`；
  审计 `vc.prefetch { turn, result, age_ms }`；无新增工具，不改 dispatch 闸序、预算、确认与遮蔽名单口径。
- **语音实时聆听内核与流式临时字**（2026-12-26，`voice/listen.rs` / `voice/asr_lane.rs`）：
  **语音编排变化、工具/闸序不变**——录音期新增流式 VAD 分段与单线程串行 ASR 队列
  （临时字只发浮窗 `vc-partial`，不落库、不写审计文本、不进快车道/工具参数/确认；终稿继续
  走既有 `vc-transcript-ready` 与语音回合入口）；无新增工具、无工具表与 dispatch 闸序变化。
- **语音免提会话与开口打断**（2026-12-26，`voice/session.rs` / `voice/mod.rs` / `bot/mcp/elicit.rs`）：
  **语音编排变化、工具/闸序不变**——新增免提会话命令 `vc_handsfree_start` / `vc_handsfree_stop` /
  `vc_session_state`，门控与按住说话同源；持续聆听自动断句，静置 30s / 单句 30s / 门控失效由看门狗
  关麦；免提中开口打断旧轮走既有 `bot_stop_for_voice` 并在旧轮未清空时单槽待发（latest-wins，
  等待上限 10s 超时错误卡 `turn_pending`）；旧轮停止时确认按拒绝收尾、提问发
  `bot-ask-resolved expired`（确认卡显示期间开口改由语音确认逐次应答，不打断旧轮；语音不明确按拒绝）；无新增工具、不改 dispatch 闸序、预算、确认与遮蔽
  名单口径。
- **语音鼠标抢占、本地停止词与延迟诊断**（2026-12-26，`vc/override.rs` / `vc/latency.rs` /
  `voice/session.rs`）：**语音编排变化、工具/闸序不变**——D-9 鼠标抢占仅在已绑定在途语音回合、
  无工具执行且无确认/提问等待时 250ms 轮询光标，位移严格 >24px 调既有 `bot_stop_for_voice`
  并广播 `vc-paused`、审计 `vc.paused`，工具/等待结束恢复采样先重置基线并丢弃一帧；
  本地停止词在已绑定在途回合或本条 utterance 的开口打断语境（`barge_stops` 归因旧回合）时对白名单（停/停下/停止/取消/算了/别动了）归一后整句精确匹配，
  直接停止当前轮并发 `vc-stop-requested`、审计 `vc.stop_word`，不建 turnId/不落行/不调模型/不走快车道；
  延迟埋点只在内存采集时间戳与计数，每轮结束写 `vc.latency`（不含转录/标题/截图路径/界面内容），
  新增只读 `vc_diagnostics_get` 与设置页只读诊断行；另 `ui::macos::scroll_at` 移动指针后等待 30ms
  再发滚轮、整屏命中读取失败按落点是否本应用普通层级窗口分类、确认卡语音答复期前端显示正在听/
  识别中与临时字（不改变工具/闸序）；无新增工具、不改 dispatch 闸序、预算、确认与遮蔽名单口径。
- **语音提问卡字母分类与语音作答**（2026-12-31，`voice/ask.rs` / `ask_engine.rs` / `bot/mcp/elicit.rs`）：
  **语音编排变化、工具/闸序不变**——提问卡选项字母徽标由前端按数组下标派生（不改 `ask_user`
  schema、`bot-ask` / `bot-ask-resolved` 载荷与 `ask_respond` / `elicit_respond` 签名）；仅当会话
  存在在途语音回合时在 `ask_user` / MCP elicitation 发 `bot-ask` 前登记待答语音提问，PTT 按下 /
  免提开口先转录音或早退不打断，终稿在确认卡与本地停止词之后解析作答（假设→字母→序号→选项原文
  →不明确；不明确 PTT 保留提问、免提强制打断派发；停止词优先），审计 `vc.ask_voice` 只记结构字段；
  无新增工具、不改 dispatch 闸序、预算、确认与遮蔽名单口径。
- **语音操控本地命令快车道**（2026-12-25，`vc/fastpath.rs`）：语音回合进入模型循环前
  整句命中「切窗口 / 滚动」时，不调模型，先经 `fast_path_preflight` 预检（整句解析、UI 总
  开关、per-tool 规则 deny/ask 回落）再调用 `dispatch::execute_tool_fast_path` 走完整
  dispatch（与正常工具同源：0 `tool.call` 记账、0.5 L4 `pre_tool` 钩子、0.55 技能
  `allowed-tools`、0.57 休眠组、0.6 per-tool 规则、0.58 语音范围闸、入参 JSON 闸与
  `tool.return` 配对，trace span 带 `fastpath-<turnId>`），只把 `feedback` 置 false 关闭
  动作反馈；`bot_chat` 在尝试快车道之前已创建 `StopGuard` 与语音计时器，落行前停止输出
  「⏹ 已停止」并记 `vc.fast_path result=stopped`（零工具执行），命中后调
  `retitle_voice_session` 自动改写标题并保持落行/广播同正常回合。仍是「不调模型」，但
  不再绕过 dispatch 链。
- **语音操控操控模型与视觉探针**（2026-12-25，`vc/model.rs`）：操控模型设置读写走配置写锁
  （`vc_voice_model_get/set`，审计 `vc.voice_model_change`）；视觉探针是独立 HTTP 调用
  （`vc_probe_model(modelId?, force?)` / 自动判定，复用共享 LLM 客户端与既有鉴权/厂商验证
  解析），探针发两张内置数字图并按顺序核对 7 与 3（拒绝词优先，1024 tokens 预算、20 秒超时；
  Anthropic 协议显式关闭思考，上游拒绝 `thinking.type=disabled` 时去字段重试一次；无正文错误
  带块类型与 `stop_reason`），`force=true`
  手动重测忽略缓存、成功覆写旧缓存、失败保留旧缓存；不在 dispatch 链、不落 `tool.call` /
  `tool.return`；降级只改本轮消息装配（不附截图、追加〔视觉降级〕说明），不新增动作通道；
  探针只发内置测试图，不发用户屏幕截图。语音会话视觉降级时另有两道兜底：`screenshot`
  采集前拒绝并审计 `vc.capture_skipped reason=vision_fallback`，模型循环注入图片前清空
  `images` / `inline_images` 并追加降级说明与审计 `tool_image.skip`（detail 以
  `vision_fallback：` 开头）。
- **工具附图循环裁剪与语音入参脱敏**（2026-12-25，`bot_model_loop/core.rs` /
  `bot/dispatch.rs`）：模型循环内工具附图消息聊天档只保留最近 2 条（`MAX_LOOP_TOOL_IMAGE_MESSAGES`）、
  语音档只保留最近 1 条（`VOICE_MAX_LOOP_TOOL_IMAGE_MESSAGES`，`tool_image_keep_for(profile)` 按档案取），
  更早的替换为「〔较早的工具截图已省略，避免重复发送〕」纯文本占位，历史用户附件不受影响；
  路径图超过单张 3 MiB 且文件 ≤32 MiB（`TOOL_IMAGE_READ_LIMIT_BYTES`）时经
  `bot_chat/media.rs::tool_image_part_from_file` 用 `scale_png_within_budget` 缩到宽 ≤1280 且
  ≤`MAX_IMAGE_BYTES` 再注入（整屏大图不再因超限被 `tool_image.skip`）；语音会话的 `screenshot`
  工具附图改用 `voice_tool_image_part_from_file`：无论原图大小先缩到最宽 1024 且
  ≤`VC_SHOT_MAX_BYTES`（1.5MiB）再附，原图仍保留在落盘路径，聊天档口径不变；
  语音会话的 `ui_type` 文本、`ui_batch` 步骤文本与 `hand_off_to_chat` 任务/背景在 `tool.call`
  入参预览、裸 JSON 闸日志、trace span、`bot-tool-running` / `bot-tool-done` 与主循环审计中
  统一脱敏为「〔语音输入已脱敏〕」，实际执行与模型可见结果仍用原文。2027-01-01 起语音会话
  可挂内置 Playwright 浏览器工具白名单（`vc::scope::VC_PLAYWRIGHT_TOOLS`，只认
  `builtin-playwright`）：工具 schema 动态段只过滤输出白名单（`mcp_tools_json_body_for_voice`），
  语音回合按需发现只拉起内置服务器（`ensure_voice_browser_tools_known`）；`execute_mcp_tool`
  在首调确认与目的地闸之后、远端调用之前加 `voice_mcp_action_gate`——非白名单 MCP 硬拒，
  变更类动作按服务器 annotations 走 `bot_slash::ask_user_confirm` 语音浮窗确认（详情把口述内容
  放在「输入：」/「选择：」后供 `private_safe_detail` 脱敏）并在批准后 `vc::consume_mutating`
  计改动预算，只读工具直接放行；MCP 浏览器入参的 `text` / `textGone` / `regex` / `value` / `values`（含
  `fields[].value`）与 `ui_type` 等同一口径脱敏。
- `src-tauri/src/.mimosa/` 是钩子基线快照（已 gitignore），里面留着旧文案属正常，核查时
  要排除。

## 八、维护规则

这张表会过期。改动下列任一项时**必须同步本文**：

- 工具表增删（`registry/schemas.rs` 的 `TOOLS_TABLE`）
- 闸序变更（`bot/dispatch.rs` 的 `execute_tool_impl`）
- 某个工具的跑位改变（从 in-process 变成起进程，或反过来）
- 某个工具新增/移除闸（尤其是「这个工具能碰什么」那一层）
- py 沙箱的任一限额值或探测口径变更（`py/runtime.rs`）

同步时只改事实，不改判断；判断留在方案文档里。
