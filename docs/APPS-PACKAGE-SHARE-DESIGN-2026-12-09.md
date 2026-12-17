# 程序打包分发方案（导出 / 导入一个 zip，微信发给同事一键装）

> **状态**：批 1–5 代码与文档已落地（2026-12-09）；**实机已部分验证**（2026-12-13 M272/M273 + 2026-12-17 M295，见 §九 实机进度）——`includeData=true`、缺 `openpyxl` 提示、超大件坏包、导入草稿试跑产物一致与 Windows W35 跨平台仍未验。
> **一句话**：程序页加「导出程序」（打成一个 zip，可选是否带 `data/`）与「导入程序」（选 zip → 预览 → 确认 → 装成**草稿**），让上架的程序能通过微信发一个文件装到同事的 wmessage 里，全程不碰数据目录、不用聊天重建。
>
> **需求出处**：2026-12-09 用户提出——自己开发的程序用得不错，想通过微信/拷贝发给同事并安装到他的 wmessage。已确认三件事：对象是**上架的程序（apps）**；对方是 **Windows 安装版、版本相同**；交付形态是**微信发一个文件、对方一键导入**。

## 一、现状：这条路今天不存在

| 事实 | 出处 |
|---|---|
| 程序的全部 Tauri 命令里没有 export / import / pack，只有 list / run / clear_input / import_inputs / create / open_output / archive / unarchive / delete / runs_list / versions_list / version_restore | `src-tauri/src/apps/commands.rs` |
| 唯一「造程序」的口是 bot 工具 `apps_create` / `apps_update_files`（聊天即 IDE）——同事只能让模型**重抄一遍**脚本，抄出来的必然漂 | `src-tauri/src/apps/manage.rs:896`、`:998` |
| 页面「上架程序」是**手工登记**：脚本必须已经落在 `{data_dir}/apps/<id>/app.py`，命令只登记元数据并检查脚本可读 | `src-tauri/src/apps/commands.rs:218`、`:238`；`src-tauri/src/apps/mod.rs:406` |
| `import_inputs` 是把文件复制进**已存在**程序的 `input/`，与安装程序无关 | `src-tauri/src/apps/manage.rs:449` |

**今天唯一的土办法**：把 `{data_dir}/apps/<id>/` 打包发过去，同事解压到自己的数据目录，再在程序页手填一遍元数据（上架弹窗）。三处摩擦：数据目录要自己找（`%APPDATA%\com.renshi.wmessage\apps\`）、元数据手抄、`data/` 里的敏感数据人工把关。

## 二、事实基线（可复用的现成件）

| 件 | 事实 | 出处 |
|---|---|---|
| 程序 = 库行 + 磁盘 | `apps` 表 12 字段（id/name/description/icon/input_schema/script_path/manual/status/enabled_at/created_at/updated_at/timeout_secs）；磁盘 `{data_dir}/apps/<id>/` 下 `app.py` + `data/` `input/` `output/` `runs.jsonl` | `src-tauri/src/db/apps.rs:17`、`:64`；`docs/APPS-DESIGN-2026-10-15.md` §2 |
| **导入核现成** | `create_app_core` 已含：id 校验、重名拒（`ensure_app_absent`）、manifest 五项校验、input_schema 校验、脚本校验、`data/` 越权校验、建契约目录、写文件集、**落库为 draft** + 版本快照同一事务 | `src-tauri/src/apps/manage.rs:536`、`:521`、`:272`、`:349` |
| 限额现成 | 脚本 ≤100K 字符；附加文件 ≤10 个 / 单个 ≤200KB / 合计 ≤1MB，且只允许写在 `data/` 之下 | `src-tauri/src/apps/manage.rs:120`、`:272` |
| manifest 约束 | name ≤200 / description ≤500 / icon ≤8 / manual ≤8000 字符；status 三态 draft/enabled/archived | `src-tauri/src/apps/commands.rs:492` |
| 版本快照 | 每次创建/更新/回滚存一份完整内容（脚本全文 + manifest），滚动保留 100 版 | `src-tauri/src/db/apps.rs:47`；`src-tauri/src/apps/manage.rs:587` |
| 归档库 | `zip 2`（deflate）/ `tar` / `flate2` / `sha2` / `base64` 已在依赖里 | `src-tauri/Cargo.toml:131`、`:74`、`:78` |
| 解包限额闸 | `bot_archive` 已有 zip slip / 软链 / 压缩炸弹口径（单文件 64MB、整包 256MB、条目 5000） | `src-tauri/src/bot_archive.rs` |
| 技能安装样板 | 来源解析 → 体积闸 → 逐跳重定向校验 → 解包限额 → 定位目录 → 准入核 → 排他占位落盘 → 失败回滚 | `src-tauri/src/bot_skills/remote.rs` |
| 版本守卫先例 | 记忆导入遇到「格式版本过新」直接拒收并提示升级应用 | `src-tauri/src/memory/panel.rs:300` 起 |
| 依赖探测现成 | 环境探针有 Python 包清单（pip 名 ↔ import 名双列，18 个包）与「缺项安装命令」生成 | `src-tauri/src/env_probe.rs:135`、`:147` |
| 运行环境 | 程序跑**本机系统 Python**（Windows 探 `python`/`python3`/`py -3`，补 `.exe/.cmd`） | `src-tauri/src/py/env.rs:45` |

## 三、拍板登记

| 编号 | 决策 | 理由 |
|---|---|---|
| D-1 | 交付物是**一个 zip**（文件名 `<id>-v<版本号>.zip`），不用自定义扩展名 | 微信对 `.zip` 最稳；自定义后缀容易被当未知文件拦下或被改名 |
| D-2 | **`data/` 默认不进包**，导出弹窗显式勾选并写明「可能含敏感数据（如人员对照表）」 | 设计里 `data/` 就是常驻敏感数据（姓名-身份证对照表）；`input/`（用户原件）与 `output/`（产物）**永不进包** |
| D-3 | 导入一律装成**草稿**，不上架、不自动运行 | 导入 = 在对方机器上跑任意 Python（沙箱限资源与生命周期，不管文件系统；Windows 无出网硬闸）。草稿可试跑，满意再由用户上架 |
| D-4 | 导入必须**两段式**：先预览（不落盘）→ 用户确认 → 才落盘 | 预览要展示脚本全文、说明书、`data/` 清单、依赖与 id 冲突；「先看后装」是这条链路的信任基础 |
| D-5 | **同 id 已存在 → 默认拒绝**，预览阶段就提示；提供「改名导入（`<id>-2`）」作为次选 | 与 `ensure_app_absent` 同口径；覆盖式更新会静默毁掉对方已有程序，本轮不做 |
| D-6 | 依赖**只提示不自动装**：预览与导入后对照环境探针，缺包给一条 pip 命令 | 在别人机器上 `pip install` 是对方的信任决定，不该由一个文件替它做 |
| D-7 | 不做签名 / 来源认证 | 同事之间靠微信传输 + 人工确认；无账号体系，做签名等于造一套没有信任锚的 PKI |
| D-8 | 对方平台不同**只提示不拦**（记录导出端平台） | 已确认双方同版本 Windows；跨平台差异（路径 / GBK 编码）由试跑暴露，硬拦会挡住「其实能跑」的情况 |
| D-9 | 包内 `app.py` 与 `data/**` 逐文件带 sha256，导入端校验，不符整包拒 | 微信传输损坏 / 被改包的最低成本防线 |

## 四、包格式

```
<id>-v<版本号>.zip
├── manifest.json     # 格式版本 + 程序 manifest + 导出信息 + 文件清单 + 依赖
├── app.py            # 脚本本体
└── data/…            # 可选（默认不含）
```

`manifest.json`：

```json
{
  "format": "wmessage-app-package",
  "formatVersion": 1,
  "exportedAt": 1796793000000,
  "exportedBy": { "appVersion": "0.5.0", "platform": "windows" },
  "app": {
    "id": "salary-match", "name": "工资单匹配", "description": "…", "icon": "📦",
    "inputSchema": "{\"kind\":\"folder\"}", "scriptPath": "app.py",
    "manual": "…", "timeoutSecs": 300, "version": 7
  },
  "includesData": false,
  "files": [
    { "path": "app.py", "bytes": 2048, "sha256": "…" },
    { "path": "data/人员对照表.csv", "bytes": 5120, "sha256": "…" }
  ],
  "deps": { "python": ["openpyxl"], "unknownImports": ["myutils"] }
}
```

**白名单式条目约束**（导出端只写这三类，导入端遇到第四类即拒）：
`manifest.json` / `app.py` / `data/**`（相对路径逐组件字符集同 `validate_extra_files`）。
`input/`、`output/`、`runs.jsonl`、绝对路径、`..`、软链、特殊文件——全部拒。

**两级限额**：
- 包级（防炸弹）：单文件 ≤64MB、整包 ≤256MB、条目 ≤5000（沿用 `bot_archive` 口径）。
- 程序级（防越权与膨胀）：交给 `create_app_core` 现成校验（脚本 100K 字符、`data/` ≤10 个 / 单个 200KB / 合计 1MB、manifest 各字段上限）。**导入端不另立一套限额**——两套口径必然漂。

## 五、导出（批 1 + 批 3）

新命令 `apps_export_package(id, includeData, targetPath)`（`targetPath` 由前端 save dialog 选定）：

1. 读 `apps` 行 + `app_versions` 最新版本号 + 磁盘 `app.py`。
2. `includeData=true` 时收 `data/**`：**只收普通文件**，软链跳过、特殊文件拒绝（与 `copy_dir_all` / `import_inputs_core` 同口径）；逐个算 sha256。
3. 依赖扫描（批 3）：用既有 py 沙箱跑一段 stdlib `ast` 脚本扫 `import`（与 `ast_inspect` 同路，零新增依赖），按 `env_probe::PY_PACKAGES` 的 import 名 → pip 名映射；映射不到的进 `unknownImports`（可能是本地模块或未登记的包，如实列出不猜）。
4. 写 zip 到 `targetPath` 旁临时文件再 rename（原子落盘，别留半个包）。
5. 审计事件 `apps.package_exported`（id / version / includesData / 文件数 / 字节数）。

**不导出**：运行历史、版本快照、`input/`、`output/`。

## 六、导入（批 2 + 批 3）

**第一段 · 预览** `apps_inspect_package(path)` —— 不落任何盘，返回：

- 格式与格式版本（过新 → 拒收并提示升级应用，学 `import_rejects_future_version`）
- 程序 manifest（名称/说明/图标/说明书/输入声明/超时）、脚本全文
- `data/` 文件清单（路径 + 字节数）与 `includesData`
- 依赖：需要的 pip 包 + 本机缺哪些 + 一条安装命令（环境探针复用）
- **id 是否已被占用**（占用则给「改名导入」建议 id）
- 校验结果：sha256 是否全对、条目是否越权、限额是否超

**第二段 · 落盘** `apps_import_package(path, idOverride?)`：

1. 解包到系统临时目录（不进数据目录），逐条过白名单 + sha256 + 包级限额。
2. 调 `create_app_core(dir, conn, id, name, …, files, manual, timeout, now)`——**校验、契约目录、落库 draft、版本快照同事务，全复用**；`idOverride` 用于改名导入。
3. 失败即清理：临时目录必删；`create_app_core` 写文件集半途失败时**导入层负责 `remove_dir_all(dir)`**（核本身不回滚文件，靠调用方兜底——见 `manage.rs` 模块头「库是真相源」注）。
4. 装完调 `preflight_script` 复核脚本可读非空。
5. 审计事件 `apps.package_imported` / `apps.package_rejected`（拒因进审计）。

**导入后的用户路径**：程序页出现一张带「草稿」徽章的卡 → 放输入 → 试跑 → 满意后上架。缺依赖时卡上/预览里给 pip 命令。

## 七、前端（批 4）

- 程序卡新增「导出」按钮 → 弹窗：一个勾选框（是否含 `data/`，默认关，文案点明敏感）+ 保存位置（默认文件名 `<id>-v<版本号>.zip`）。
- 程序页顶部新增「导入程序」按钮 → 选 zip → **预览弹窗**（脚本全文可滚动、`data/` 清单、依赖缺失提示、id 冲突提示）→「导入为草稿」确认按钮（确认文案写明「这个程序会在你的电脑上执行 Python 脚本」）。
- 不做拖拽导入（YAGNI，第二处入口出现前不抽象）。

## 八、批次切分（每批一个逻辑变更一个 commit）

| 批 | 内容 | 锚点测试 |
|---|---|---|
| 1 | 包格式 + 导出核（纯函数：manifest 构建 / 写 zip）+ `apps_export_package` | 含 data 与不含 data 两种；`input/`/`output/` 不进包；软链与特殊文件被拒/跳过；sha256 与清单一致；重名文件与超限 |
| 2 | 导入核（解包 + 白名单 + sha + 限额 + `create_app_core` + 失败清理）+ `apps_inspect_package` / `apps_import_package` | zip slip（`..`/绝对路径/软链）全拒；改一个字节 → sha 不符整包拒；超限拒；id 冲突拒与改名导入各一条；失败不留半份目录；格式版本过新拒 |
| 3 | 依赖扫描（ast 扫 import + 探针映射 + 缺包提示） | import 名→pip 名映射（docx→python-docx、cv2→opencv-python、PIL→Pillow）；未知 import 列入 unknownImports 不猜；本机缺包时给命令 |
| 4 | 前端导出弹窗 + 导入预览弹窗 | 勾选默认关；预览必展示脚本全文；id 冲突时按钮走改名导入；确认文案含「执行 Python 脚本」 |
| 5 | SPEC.md 功能条目 + `docs/acceptance/matrix.csv` 与卡片同步 + 审计事件白名单 + 实机冒烟卡 | 门禁 `audit_acceptance_matrix.py` / `audit_doc_claims.py` 绿 |

## 九、验收判据（实机冒烟）

1. 导出 zip → 微信发文件 → 对方导入 → 草稿试跑，产物与本机一致。
2. `includeData` 两种都跑一遍；不含 data 时对方缺数据文件，脚本按契约响亮报错（不是静默产出）。
3. 对方机器缺 `openpyxl` 时，预览与导入后都给出 pip 命令，且**没有**自动安装。
4. 坏包三连：改一个字节 / 加一条 `../` 条目 / 塞一个 300MB 文件——全部拒收，且数据目录里**没有**半份程序。
5. id 冲突：默认拒收；改名导入后两程序并存互不覆盖。
6. 全程未打开过数据目录、未让模型重抄脚本。

**实机进度（2026-12-17）**：判据 1 已验导出→预览→改名导入成草稿（M272/M273）与 runtime 往返（M295），「导入后草稿试跑产物一致」未单独复测；判据 2 仅验 `includeData=false`，`true` 未测；判据 3 仅验标准库预览，缺 `openpyxl` 的 pip 提示未构造；判据 4 已验改一字节与 `../` 条目两连拒（300MB 超大件未构造，同构闸由 L1 背书）；判据 5 已验同 id 默认拒+改名导入；判据 6 导出/导入全程 UI 操作、未碰数据目录、未走聊天重抄。Windows 跨平台导入（W35，随 C-2 挂账）未跑。

## 十、不做清单

- 不做签名 / 来源认证 / 发布源（同事之间靠微信 + 人工确认）。
- 不做「覆盖更新已有程序」（更新走对方自己改，或后续另立）。
- 不做自动 `pip install`；不做随包携带依赖。
- 不打包 `input/` `output/` 运行历史与版本快照。
- 不做批量导入、不做程序与技能的混合包。
- 不做跨应用版本自动迁移；格式版本过新一律拒收。
- 不做拖拽导入、不做导入后自动运行。

## 十一、拍板确认（2026-12-09 用户确认，原「待拍板」四项）

| 项 | 结论 | 落地口径 |
|---|---|---|
| 导出是否允许带 `data/` | **允许**，勾选默认关 | 同 D-2：导出弹窗给勾选框，默认不勾，文案点明可能含敏感数据 |
| id 冲突是否给「改名导入」 | **给** | 同 D-5：默认拒绝不改写；预览里给建议 id（`<id>-2`），用户点「改名导入」才落盘 |
| 脚本全文是否在预览里展示 | **展示** | 预览弹窗内可滚动区域放 `app.py` 全文——装完才知道跑了什么不可接受 |
| 是否用自定义后缀（`.wmapp`） | **不用** | 同 D-1：只用 `.zip`，文件名 `<id>-v<版本号>.zip` |

## 十二、实施结果与偏离登记（2026-12-09）

**落地位置**

| 件 | 位置 |
|---|---|
| 内核（包格式 / 导出 / 载入校验 / 预览 / 导入 / 依赖扫描 / 三个命令） | `src-tauri/src/apps/package.rs`（锚点测试 `package/tests.rs` 21 条） |
| 环境探针新增公开助手 | `src-tauri/src/env_probe.rs`：`pip_name_for_import` / `pip_install_command` |
| 导入层复用的符号链接闸 | `src-tauri/src/apps/manage.rs::reject_symlink_target` 提为 `pub(crate)` |
| 前端桥 | `src/lib/apps.ts`：`exportAppPackage` / `inspectAppPackage` / `importAppPackage` 及类型 |
| 前端弹窗 | `src/components/AppsPage/AppPackageDialogs.tsx`（测试 8 条）+ `AppsPage.tsx` 接线 |
| SPEC | 「程序」条目追加「导出 / 导入程序包」段 |

**偏离登记**

1. **`data/` 不走 `validate_extra_files`**：那道闸管的是 AI 写进来的附加文件（ASCII 路径、≤10 个 / 200KB / 合计 1MB），而用户手工放进 `data/` 的常驻数据常是中文文件名、几十个文件——用那道闸会变成「能导出、装不进」。改为：导入时 `create_app_core` 的 `files` 传空，`data/` 由导入层按**包级限额 + 自有路径安全闸**（单分量、无 `..`、无绝对路径、无控制字符与 Windows 保留字符，放行中文名）逐条落盘。
2. **两条前置闸在任何写动作之前过**：同 id 已有程序 → 拒（否则回滚会误删对方已有程序的库行与目录，测试抓到过）；目录已存在但无库行（孤儿目录）→ 拒，不覆盖里面可能是用户自己的文件。
3. **回滚只在「本次已落库行」之后删行**：`create_app_core` 阶段失败只清刚建的目录（库写是单事务，没落行）。
4. **依赖扫描在导入端重跑一遍**：清单里的 `deps` 是导出机的结论，预览以本机重扫为准；扫描跑不成（无 Python / 沙箱开关关闭）时 `scanned: false`，预览如实说「没能扫描依赖」，不猜。
5. **未新增 `apps_package_version` 命令**：前端用既有 `apps_versions_list` 取版本号，少一个要对拍的命令。
6. **实机冒烟卡**：12-13 方案的 M272/M273 与 12-16 方案的 M293/M295 已覆盖程序包导出/导入主路径、文件夹模式清空导入与 runtime 往返（2026-12-13/17 实机）；§九 残余未验项留本文跟踪（见 §九 实机进度）。
7. **事件名未进 `docs/acceptance/event-names.md`**：该表是卡片判据白名单，既有的 `apps.*` 事件也不在其中，保持一致。
