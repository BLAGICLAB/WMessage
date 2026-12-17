# APP-DEV-CONVENTIONS：程序模块开发规范

> 「程序」（apps）= 大模型**开发时**写好的确定性小程序（脚本 + 输入声明），用户运行时
> 点一下跑，不连大模型。本文是 AI 上架工具时的代码规范——M2 起由 LLM 调用
> `apps_create` 上架时按此执行，M1 手工造工具时同样适用。
>
> 设计上下文：[APPS-DESIGN-2026-10-15.md](./APPS-DESIGN-2026-10-15.md)、
> [APPS-WORKSPACE-REDESIGN-2026-12-15.md](./APPS-WORKSPACE-REDESIGN-2026-12-15.md)（运行方式 v2）。

## 1. 目录结构（每个 app 一个子目录）

```
{data_dir}/apps/<id>/
├── app.py             # M1 恒为 app.py（script_path 字段）
├── manifest.json      # 可选：完整 manifest 的 JSON 副本（与库表镜像）
├── data/              # 常驻数据（人员变动才更新；姓名-身份证对照表等）
│   └── ...
├── input/             # 每次运行前放入（本月工资单等）
│   └── ...
└── output/            # 运行产物（脚本写入；运行器按 run_id 建子目录防覆盖）
    └── <run_id>/      # 每次运行由运行器创建，路径经 argv[2] 传给脚本
        ├── ...
```

`##RESULT##` 哨兵仅写 stdout（运行器只扫 stdout）。

`data_dir` 在 macOS 是 `~/Library/Application Support/wmessage/`、Windows 绿色版跟随
exe 根（便携模式）。app 目录与 `data/ input/ output/` 三个契约子目录由 `apps_create`
命令**原子化建好**——AI 写代码时不要手工 `mkdir`，命令会建；`apps_update_files`、
版本回滚与每次运行前都会幂等补齐（已存在的目录与用户放进去的文件原样不动）。

**文件夹模式的 `input/` 由程序页填**：用户点「运行」时先清空 `input/`（条目进系统
回收站，可恢复），再弹原生对话框多选文件，**复制**进去（原件不动）才启动脚本。
所以脚本不要假设 `input/` 里的旧文件还在——每次运行看到的都是本次导入的那批；
重名 / 符号链接 / 非文件会整批拒绝（不留导了一半的状态）。表单模式不碰 `input/`。

## 2. manifest 字段（apps 表的契约）

字段名（camelCase）即后端 `db::apps::App` 字段名（serde camelCase 直出）：

| 字段 | 类型 | 约束 | 说明 |
|---|---|---|---|
| `id` | string | **必填**，路径分量，不能含 `/` `\` `..` | 同上：程序目录名 |
| `name` | string | ≤ 200 字符 | 列表卡片标题 |
| `description` | string | ≤ 500 字符 | 列表卡片副标题 |
| `icon` | string | ≤ 8 字符（emoji；表单输入框限 4） | 列表卡片图标 |
| `inputSchema` | JSON 字符串 | **必填**合法 JSON | 见 §3 |
| `scriptPath` | string | M1 恒 `app.py` | 相对 app 目录的脚本路径 |
| `manual` | string | ≤ 8000 字符 | 程序页的「管理/说明」用 |
| `status` | enum | `draft` / `enabled` / `archived` | 上架时建议直接 `enabled` |
| `timeoutSecs` | 整数秒 | 可选；≤ 1800（超出钳到上限） | 声明这个程序单次运行需要多久；不声明 = 运行时用内置默认 120s |
| `runtime` | enum | 可选；`batch`（缺省）/ `session`，其他值拒收 | 运行方式：`batch` 一次性脚本（默认，老程序与老包无需带）；`session` 常驻多轮交互（NDJSON 协议，见 §4.5） |

`enabled_at` / `created_at` / `updated_at` 由命令自动写，不要在 manifest 里给。

**`timeoutSecs` 什么时候必须声明**：耗时随输入规模增长的活（转写长录音、装依赖、
批处理）——登记时就知道它要跑多久，不声明就会被内置默认的 120s 从中间掐掉。

`runtime` 是**内容契约**：随版本快照保存与回滚恢复；老数据/老包缺该字段一律按 `batch`。
声明式 UI 渲染与宿主 `action` 回传已在批 2 落地（见 §4.5）；老程序/老包无 `runtime`
仍按 `batch` 运行。

## 3. inputSchema 两种模式

**文件夹模式**（最简，推荐先从这开始）：
```json
{"kind":"folder"}
```
约定 `data/ input/ output/` 三个子目录，脚本自己读。

**表单模式**：
```json
{
  "kind": "form",
  "fields": [
    {
      "key": "month",
      "label": "月份",
      "type": "date",         // text | number | date
      "required": true,
      "placeholder": "2026-10"
    },
    {
      "key": "threshold",
      "label": "阈值",
      "type": "number"
    }
  ]
}
```
打开程序进入工作台后，左侧输入区按 `fields` 顺序渲染（必填为空当场拦截，
`number` 校验后按数字写入，空可选字段不写入）；点运行把收集到的字段拼成 JSON
写 `params.json`（落在脚本进程 cwd 下）→ 脚本读。

## 4. 脚本契约（运行器校验）

脚本写在 `app.py`，python 3，**零依赖**为佳。运行时由 `py::run_python` 子进程启动，
**`sys.argv[1]` = app 目录绝对路径、`sys.argv[2]` = 本次运行的产物目录
`output/<run_id>/`（运行器已建好，产物直接写这里）**（runner 传入——子进程 cwd
在临时 run 目录，脚本解析 `data/ input/` 一律基于 argv[1]，产物写 argv[2]，
不要依赖 cwd 找它们）、`PATH` 继承、默认 120s 超时（可在 manifest 用
`timeoutSecs` 声明，上限 30 分钟）。以下约定保证运行器能
稳定采集结果：

### 4.1 开头校验段（强制）

```python
# 头三件事：参数/文件存在/列名齐全
import sys, os, json
# 表单模式：params.json 由运行器写在脚本进程 cwd 下；文件夹模式无此文件
params = {}
if os.path.exists("params.json"):
    with open("params.json", "r", encoding="utf-8") as f:
        params = json.load(f)
# 校验 input/ 列名/存在性
required = {"姓名列", "身份证列"}
if not os.path.exists(sys.argv[1] + "/input/本月.xlsx"):
    print("❌ input/本月.xlsx 不存在", file=sys.stderr)
    sys.exit(2)
```

**为什么强制**：输入格式漂移是程序最常见的死法，对得上就过、对不上**响亮报错**
而不是静默跑出空结果。脚本里用 stderr 写「❌ + 中文 + 简短原因」，运行器会捕
获并写进 `app_runs.summary`。

### 4.2 收尾 `##RESULT##` 哨兵（强制）

脚本**最后一行**必须是 `##RESULT## <JSON>`，运行器会按**倒序找最后一条**匹配。

```python
# 推荐结构
out_dir = sys.argv[2]  # 本次运行产物目录，运行器已建好
result = {
    "summary": "匹配 42 条，未匹配 3 条",   # 必填；通知用
    "matched": 42,                            # 可选
    "unmatched_count": 3,                    # 可选
    "unmatched_path": out_dir + "/未匹配.csv",  # 可选
    # ... 任意字段
}
print("##RESULT## " + json.dumps(result, ensure_ascii=False))
```

**规则**：
- 只取**最后一条**哨兵（前面打印的 `##RESULT## ...` 行会被忽略）
- 哨兵必须是合法 JSON，否则运行器取不到 summary、summary 字段会兜底为整段文本
- 哨兵前**必须有换行**——直接 print 在别的内容后面会粘到同行导致解析失败
- 想给用户看的长信息写 `summary`（≤300 字符会被通知面板截取），详细产物写产物文件

### 4.3 不要做

- ❌ 联网（默认信任单用户本机；联网要走专门授权）
- ❌ `input/ output/` 之外写文件（破坏目录契约）
- ❌ 长时间死循环或阻塞（按声明的时长强杀，未声明则按内置默认 120s，上限 30 分钟）
- ❌ 在 `app.py` 里硬编码敏感数据（身份证号、工资数等）——放在 `data/` 配文件里
- ❌ `print` 大量调试信息到 stdout（>64KB 会被截断；调试写 stderr）

### 4.4 失败语义

| 退出码 | 语义 | 运行器处理 |
|---|---|---|
| `0` | 成功，stdout 找哨兵 | status=ok |
| `2` | 输入校验失败（缺文件/列名） | status=failed，stderr 写 summary |
| 其他非 0 | 运行时错误 | status=failed，stderr 写 summary |
| 超时（声明值；未声明则 120s） | 强杀 | status=timeout，summary 写明超时时长 |

### 4.5 session 运行方式（NDJSON 协议 v1）

`runtime = "session"` 的程序是**常驻 Python 子进程**，与 batch 走同一套沙箱
（无网络、环境变量白名单、资源限额、进程组回收、`timeoutSecs` 硬上限）。
通信走 stdin/stdout，**每行一个 JSON 对象，写完必须 `flush()`**；stderr 仍是
诊断日志，不参与协议解析。

消息（v1，全量替换式 UI）：

```json
// 宿主 → 程序（启动后立即发）
{"type":"init","protocol":1,"params":{"month":"2026-10"},"appDir":"...","outputDir":"..."}
// 程序 → 宿主
{"type":"ready","protocol":1}
{"type":"ui","nodes":[{"type":"text","text":"第 1 题：..."}]}
// 宿主 → 程序（批 2 起：用户动作回传；批 1 宿主不回发）
{"type":"action","action":"answer","payload":{"answer":"B"}}
// 程序 → 宿主（三种结束方式）
{"type":"done","summary":"答对 4 题","result":{"score":4,"total":5}}
{"type":"error","message":"参数缺失"}
```

脚本骨架：

```python
import sys, json
params = json.loads(open("params.json", encoding="utf-8").read() or "{}")

def emit(obj):
    sys.stdout.write(json.dumps(obj, ensure_ascii=False) + "\n")
    sys.stdout.flush()

emit({"type": "ready", "protocol": 1})
emit({"type": "ui", "nodes": [{"type": "text", "text": "处理中..."}]})
for line in sys.stdin:
    msg = json.loads(line)
    if msg.get("type") == "action":
        emit({"type": "done", "summary": "完成", "result": {"value": msg.get("payload")}})
        break
```

**规则与限额**（批 1 落地值，违反按失败处理）：

- 单行超过 **64KB** 立即终止会话并记 `failed`（`truncated=true`）；
- 非法 JSON 行忽略并计数，**连续 3 行**非法终止会话（中间出现合法 JSON 清零）；
- `ready` 的 `protocol` 必须等于 `1`，否则拒收；未知 `type` 合法 JSON 忽略；
- 空行跳过；`ui` 消息累计超过 **256KB** 终止会话（防刷屏，`truncated=true`）；
- `done` → 运行成功（`result` 为对象时合成 `resultJson` 并补 `summary` 键，
  否则包成 `{summary, result}`）；`error` → 运行失败并把 `message` 写进摘要；
- 程序退出未发 `done`/`error` → 失败（摘要带 exit code 与 stderr 末行）；
- 超时/被停止：强杀整棵进程组，按 `timeout` / `stopped` 落运行行；
- 宿主收到 `done` 后给程序 300ms 自行退出窗口，超时即强杀进程组。

**交互语义（批 2 落地）**：

- 节点白名单 8 种：`text`（`text`）、`input`（`id`,`label`,`kind`=`text`/`number`/`select`,
  `options?`,`placeholder?`,`value?`）、`button`（`id`,`label`,`action`,`disabled?`,
  `primary?`）、`card`（`title?`,`children`）、`table`（`columns:[{key,label}]`,`rows`）、
  `list`（`items`）、`progress`（`value` 0–1,`label?`）、`file`（`path`,`label?`）。
  宿主按数据渲染、文本转义，不解析 HTML、不执行任意 JS；未知节点降级为
  `[不支持的节点类型：…]` 文本提示，不影响其余节点。
- 动作名：`button`/`input` 的 `action` 非空取它，否则取节点 `id`（trim 后 1–64
  字符）；只接受当前 UI 声明过的动作（只从 `button`/`input` 递归 `card.children`
  收集），否则命令报参数错误。
- 触发与 `payload`：`button` 点击、`input` 回车（text/number）、`select` 变更
  都会发送动作；`payload` = 当前 UI 树所有 `input` 的扁平值对象
  `{"<inputId>": value}`（`number` 合法数字转数字，其余为字符串；初始值取节点
  `value`；空字符串照样带上）。
- `file.path` 只能指向本次 `output/<run_id>/` 下的相对路径：空/绝对路径/`..`/
  symlink 逃逸一律拒绝——宿主后端先替换为拒绝文本节点（不回显原路径）并写审计；
  用户点击时经 `apps_session_open_file` 再校验一次 + canonicalize 复验后打开。
- 会话结束（`done`/`error`/进程退出/超时/停止）后宿主广播 `closed` 事件，工作台
  界面置终态（显示「会话已结束」并禁用输入与动作按钮，产物文件仍可打开）；
  工作台会话卡或「会话启动中…」可点「画中画」把会话收进应用程序右下角浮窗：离开
  工作台/程序页卸载时已收进画中画的会话不取消，小窗内同样可交互并随事件更新，
  「返回工作台」收起小窗并回到原程序工作台（不取消会话），「关闭」运行中即取消
  会话并关闭（已结束仅关闭）；停止按钮 / 离开工作台 / 页面卸载（未收进画中画时）
  会取消会话（置位会话级取消令牌，进程组被杀），应用退出走既有 stop 注册表兜底。
- 宿主 → 前端的事件与命令属于宿主内部桥（`apps-session` 事件、
  `apps_session_action` / `apps_session_cancel` / `apps_session_open_file`），
  程序只需按上面的 stdin/stdout NDJSON 协议收发，不要依赖宿主内部能力。

`batch` 脚本仍按 §4.1–§4.4 的 `##RESULT##` 哨兵约定，`session` 不用哨兵。

## 5. M1 与 M2 边界

**M1（当前）**：
- 上架**手工**完成——你（或我）写 `app.py`、写 manifest 草稿、在程序页填表单上架
- Tauri 命令已就位：`apps_list_active` / `apps_list_archived` / `apps_create` /
  `apps_run` / `apps_session_action` / `apps_session_cancel` /
  `apps_session_open_file` / `apps_archive` / `apps_unarchive` / `apps_publish` /
  `apps_delete` / `apps_runs_list` / `apps_versions_list` /
  `apps_version_restore` / `apps_clear_input` / `apps_import_inputs` /
  `apps_open_output`（可选 `runId`：该次运行产物目录存在则直达
  `output/<run_id>/`，缺省开 `output/` 根）/ `apps_export_package` /
  `apps_inspect_package` / `apps_import_package`（选文件走
  `pick_files_dialog`）
- 程序页「删除」= 归档（可逆）：`apps_archive` 只改生命周期状态，脚本与数据不动；
  「已归档」视图走 `apps_list_archived`，恢复走 `apps_unarchive` → 草稿态。
  已归档程序既不能运行（`apps_run` 拒）也不开放修改（`apps_update_files`
  拒绝），要改先恢复
- 约束验证：脚本可读+非空（且必须是 app 目录下的单个文件名）、id 路径分隔符检查、
  status 枚举

**M2（2026-10-15 已落地）**：
- 四个 bot 工具进 TOOLS_TABLE：`apps_list`（列非归档程序防重名）/ `apps_create`
  （落库**草稿** + 文件集落盘）/ `apps_update_files`（整文件集修改，定名取「整文件
  集提交」语义）/ `apps_invoke`（聊天里运行一次性
  batch 程序，与 `apps_run` 共用无网沙箱与 Python 执行闸；归档与 `session` 常驻会话
  程序拒；结果附 `app-result` 卡片给聊天内嵌渲染；params 为表单字段对象，文件夹模式不传）
- 运行程序的三条渠道：程序页工作台 + 画中画小窗（唯一能交互 `session` 程序的容器）、
  聊天 `apps_invoke`（仅一次性 batch，确定性、不调用大模型）、定时程序型作业（`kind=app`，
  到点直接运行程序，仅一次性 batch，不建任务卡不调用大模型）
- AI 改写时**整文件集提交**（不只单字段），避免与 LLM 增量编辑的复杂合并：
  `script` 传了就整体重写 `app.py`（不收 diff/片段），其余字段不传 = 保持不变
- 脚本类型校验：`inputSchema.form.fields` 类型必须是 `text` / `number` / `date`
  三选一；§2 的 manifest 长度契约在 Tauri `apps_create` 与两个 bot 工具三口同校验
- 试跑闭环：草稿在程序页可见（草稿徽章）且可运行，`apps_run` 只拒绝 archived；
  上架 = AI 在用户明确满意后调 `apps_update_files` 传 `status="enabled"`
- 附加文件边界：bot 工具只允许写 `data/` 之下（input/ 归用户、output/ 归运行）
- 版本快照：程序本体（manifest 五项 + `app.py` 全文）在创建/更新/回滚时自动存
  `app_versions` 表，每程序滚动保留 100 版；程序页「历史 → 版本」页签可回滚——
  回滚 = 旧内容整体写回（生命周期状态保留），本身记为新版本、可再回滚撤销。
  拍板口径：快照表而非 git（Windows 绿色版不带 git、`data/` 敏感数据不进历史）；
  知识库级多文件语料将来走「独立数据目录 + 按需 git」，与本表正交
- 摘要截断：summary > 300 字符截断 + 标记截断，提示用户去 `output/<run_id>/` 看完整产物
- **单次运行时长是程序的属性**（2026-10-20 加）：manifest 增 `timeoutSecs`，登记时声明
  「这个程序正常要跑多久」；运行取值 = 调用方显式值 > 程序声明 > 内置默认 120s，
  一律钳到全局天花板 30 分钟。理由：耗时随输入规模增长的活（转写长录音、装依赖）
  在固定墙钟下是被硬杀的，不是被「保护」住的。程序页卡片显示声明值；
  版本回滚只回内容、不动这个运行预算
- **运行记录按失败种类如实上报**（2026-10-20 加）：`app_runs.status` 区分
  `ok` / `failed` / `timeout` / `stopped`——超时那次程序明明跑起来了，记成
  「运行启动失败」是说谎；失败也记真实耗时（被砍掉的那次跑了多久，是用户最该
  看见的数字）

## 6. 真机验收清单（M1 后）

- [ ] 上架一个空 `app.py`（只 print `##RESULT## {"summary":"hi"}`），程序页点运行能看到「任务完成」通知
- [ ] `id` 含 `/` 或 `..` 在上架时被拒（前端表单校验 + 后端命令 reject 双重）
- [ ] 删掉 app.py 后点运行，错误信息明确（`脚本文件不存在：…`）
- [ ] 历史面板能展示最近 10 条运行，包含耗时和 summary

## 7. 真机验收清单（M2 后）

- [ ] 挂件聊天里说「帮我做一个 X」，AI 用 read_text_file 读样例、ask_user 问规格、产出 `app.py` + manifest 并调 `apps_create` 上架
- [ ] 试跑：先用真实数据抽验失败一次 → AI 改脚本 → 试跑通过 → 上架
- [ ] 修改：聊天里说「字段名改了 X」，AI 调 `apps_update_files` 改整文件集

---

**M1 阶段 AI 不上架**——设计这条契约是为 M2 留好接口形状，避免到时候改 schema。
M1 期间上程序由人或脚本直接调 `apps_create`，参照本规范即可。
