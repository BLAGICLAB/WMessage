# AGENTS.md — AI 代理工作约定

给在本仓库工作的编码代理。基线全文见 `SPEC.md`「开发基线」，本文件只放
每次干活都要的第一屏；改了门禁或约定时同步这里（本文件过长即失职）。

## 地图

- `docs/testing.md` — 门禁清单、失败修法、豁免方式
- `docs/rust-bot-architecture.md` — 模块树，现行架构以此为准
- `SPEC.md` — 现行产品规格（功能规格全景）+ 开发基线（准绳）；功能变更随提交更新它
- `DEVLOG.md` — 只写「为什么换方向」；git log 是事实记录
- `docs/archive/graph-audit-2026-10-19.md` — 图谱多角度审计报告（发现项已于 2026-10-21 全部处理，归档备查）
- `docs/agent-audit-2026-10-19.md` — Agent 内核审计的发现清单、已修状态与未修待办
- `docs/agent-audit-2026-10-21.md` — Agent 全量多角度审计报告（Skill/MCP/工具/服务/子 agent/痕迹/契约/门禁七链；1 P0 + 15 P1 + 7 P2，修复按 §六 优先级推进）
- `docs/agent-audit-2026-11-21.md` — Agent 四盲区审计与补强报告（输入面/Prompt Injection、崩溃一致性、留存与增长、22 笔回审；0 阻断 / 4 高 / 8 中 / 10 低，修复 10 笔全落地，登记项与挂账台账在 §五；SOP 已收编 K/L/M 三维——下次审计按 A~M 十三维跑）
- `docs/OUTSTANDING-LEDGER-2026-11-21.md` — **挂账总账（唯一台账）**：往期所有轮次遗留事项收拢于此，分待拍板/待修/待实机/文档账实四组逐条带出处；每轮跑完把闭环项挪 §三（须带证据）、新挂账记 §二——新挂账只记这里，各报告原文以本表为准
- `docs/realmachine-regression-test.md` — 实机变异测试方案：34 项双平台场景卡 + 9 项 Windows 专章（提示词 + 判据 + 变异注入复验），覆盖 2026-10-19 ~ 10-22 这批改动的跨模块接缝；探针 `scripts/regression-probe.sh`（unix）/ `.ps1`（Windows）
- `docs/realmachine-rerun-2026-10-22.md` — 复验手册：换 exe → 先跑修过的那 7 项 → 再跑 S 序列剩余项（含跑法、分段顺序、结果回填口径）
- `docs/realmachine-mutation-test-2026-10-23.md` — 实机变异测试方案：39 项双平台场景卡 + 3 项 Windows 专章，覆盖 2026-10-23 这批 68 个提交（提示词 + 判据 + 变异注入锚点）；实机发现清单在附录 D（D-1 自窗口崩溃 + D-2 聚焦失效 + D-3 密码框敏感闸 + D-4 深度钳制，均已修并实机复验）；已纳入 `audit_doc_claims.py` 对拍门禁
- `docs/realmachine-mutation-test-2026-10-24.md` — 实机变异测试方案：35 项双平台场景卡（M40–M74）+ 3 项 Windows 专章（W04–W06），覆盖 2026-10-23 20:02 → 10-24 10:51 这批 51 个提交（提示词 + 判据 + 变异注入锚点 + 审计事件名总表）；变异编号 V26–V75 接上一份的 V01–V25；已纳入 `audit_doc_claims.py` 对拍门禁
- `docs/realmachine-smoke-test-2026-10-25.md` — 实机冒烟测试方案：18 项主卡（M75–M92）+ 3 项 Windows 专章（W10–W12），覆盖 2026-10-24 10:51 → 10-25 15:36 这批 116 个提交（提示词 + 判据 + 变异注入锚点 V76–V96 + 事件名总表 + 未覆盖诚实清单）；主卡含 P1–P8 八项上下文/工具调用优化的逐条验收；66 个 refactor 由纯搬移核对器兜底、可见性与接线落到两张抽样卡；已纳入 `audit_doc_claims.py` 对拍门禁
- `docs/realmachine-smoke-test-2026-11-03.md` — 实机冒烟测试方案：21 项主卡（M116–M136）+ 3 项 Windows 专章（W16–W18），覆盖 2026-11-02 05:31 → 11-03 08:42 这批 8 个提交（Agent 运行时改造批 1–4 + 全面审计修复：写路径原子化 / Effects 统一副作用队列 / 子 agent 终态派发收编 / 作业并发闸 / 活动页 trace 标题）；变异注入锚点 V136–V144（接 10-29 方案的 V97–V135）；含结果回填位（逐卡 / 变异 / 未覆盖 / 台账）+ 库证查询模板；已纳入 `audit_doc_claims.py` 对拍门禁
- `docs/realmachine-smoke-test-2026-11-04.md` — 实机冒烟测试方案：26 项主卡（M137–M162）+ 3 项 Windows 专章（W19–W21），覆盖 2026-11-04 07:50 → 08:26 这批 4 个提交（Agent 运行时改造批 5–8：工作单元 work_items 每会话一行 / 机器可判据随计划落行 / 「需要人处理」聚合面查询时聚合 / 定时作业预演档 mode 三态）+ D-1/D-3 修复回归两张卡；变异注入锚点 V145–V157（接 11-03 方案的 V136–V144）；含 §十一 读码预判风险面 8 条（R-1 手动「立即执行」疑点、R-7 极短回合残行、R-8 崩溃后待答行永久报警等）、库证查询模板 10 条 + 结果回填位；已纳入 `audit_doc_claims.py` 对拍门禁
- `docs/realmachine-smoke-test-2026-11-07.md` — 实机冒烟测试方案（**方案，未跑**）：19 项主卡（M163–M181）+ 3 项 Windows 专章（W22–W24），覆盖两轮改造——真源化批 1–6（`68cc5561..e8ca6118`：用户行落库/终稿聚合与重启还原/busy 零落行/retry 与 compact 新链路/失败行/exec 重建投影）+ 差距收编批 1–7（`29eee5b9..16895019`：指令文件端到端与截断/回合回滚三态弹层与漂移闸/分组挂载开关两侧/分类器三分支与连拦/elicitation 真 server/OAuth 全流程/eval 实机）；**即六张 ACC 卡（P-16~P-21）等的缺口补验**，执行后回填矩阵；变异注入锚点 V158–V171（接 11-04 的 V145–V157；V163 漂移闸、V168 分类器 fail-open、V170 OAuth state 三条必须 KILLED）；含跑法口径（两枚灰度开关备份还原）、库证模板、回填位与读码预判风险面；已纳入 `audit_doc_claims.py` 对拍门禁
- `docs/realmachine-smoke-test-2026-11-15.md` — 实机冒烟测试方案（**方案，未跑**）：22 项主卡（M182–M203）+ 3 项 Windows 专章（W25–W27），覆盖 v0.3.0 后七批 46 提交（`1b102e90..ab30e13c`，2026-11-08 23:49 → 11-15 09:16）——旅游计划修复批（check 钳制+心跳+/stop 级联/汇报轮提问/搜索引擎互斥/窄栏换行）/ 模型库抗抖+离线种子 / 子 agent 全链收官（交付件齐即收尾/熔断恢复链/submit_result 交卷/resume_subagent 跨进程续跑/会话闸与豁免收口）/ 定时提醒（reminders 表+四命令+页签+通知授权提示）/ 流断流修复（分层文案+err_chain+开思考重发+清场+重试按钮+ort 预检）/ 重复调用死循环闸（同参 3 连调拦截+转问 ask 卡三态+提示词三处点名）；变异注入锚点 V172–V192（接 11-07 的 V158–V171；V183 续跑配置档、V192 转问超时回落两条必须 KILLED）；**11-08 白天四批（三档退役/底栏图标化/授权两档/ask 卡重塑）无冒烟卡覆盖，缺口在案**；已纳入 `audit_doc_claims.py` 对拍门禁（并补登 11-07 方案）
- `docs/realmachine-smoke-test-2026-11-28.md` — 实机冒烟测试方案（**已跑，含 11-29 ~ 12-01 补跑**：36 张主卡全部有结果行——PASS 24 / 部分 8 / 部分（变异面闭环）3 / M261 三判据有实机结论；变异台账逐行 35 条 = 27 KILLED + 1 登记未判（V230）+ 7 存活（11-29 已补锚点闭环）+ 0 SURVIVED，V234 台账无判定行；F-新7 与 P0 白屏双因均已修并实机复验，证据在 §十九 / §十九之二；**逐条判定以 §十九 结果表与变异执行台账为准**，头部摘要停在 11-28 快照不随补跑更新）：36 张主卡（M231–M266）+ 3 项 Windows 专章（W30–W32），覆盖 v0.4.0 → v0.5.0 全部 76 提交（`88df2441..2b56a5fe`，2026-11-19 → 11-28）八批——架构面重构八条（run_subagent 拆九阶段等，M266 总回归）/ 工具全面审计 42 条 12 笔（熔断恢复链累积历史、数值闸句段粒度、URL 凭据段落库面收口、pack_archive 覆盖确认等）/ 四盲区审计 10 笔（回灌数据声明包裹、子任务回报降级 user、技能正文自钳）/ 挂账 B 组收口（汇报轮身份、总开关禁用+提示、权限一次性披露、睡眠双时钟、MCP 五小件）/ **自定义厂商与本地模型服务**（免鉴权名单）/ 挂账 A 组收口（提醒留档行+72h 回收、已结束作业区、检查更新 15s 超时）/ 确认弹窗 a11y；变异锚点 V223–V258（接 11-18-full 的 V172–V222；V223/V227/V230/V235/V241/V244/V248/V250 八条必须 KILLED）；基线即 v0.5.0 冻结点，回填按 D-7 纪律（矩阵+卡面同批）；桩基础设施 `smokedata/`（stub-server + click 助手，非仓资产）；已纳入 `audit_doc_claims.py` 对拍门禁
- `docs/module-audit-2026-10-22.md` — 分模块代码审计账本（15 模块 / 6 批；批 1 已出 M5 五条 P1）——与实机卡片互补：卡片验「行为对不对」，审计查「闸漏不漏」
- `docs/realmachine-*` 其余 12 份（此前地图未登）——**方案 4 份**：`smoke-test-2026-10-24.md`（首批冒烟，只验 M47/M48/M61 静态面，M40–M74 行为面交 10-24 变异方案、50 条变异未做）、`smoke-test-2026-10-29.md`（M93–M115 + W13–W15）、`smoke-test-2026-11-18.md`（M204–M223 + W28–W29 + V193–V215）、`smoke-test-2026-11-18-full.md`（M182–M230 + W25–W29 + V172–V222；**并入 11-15 与 11-18 两份的卡**，那两份的卡号被它覆盖，查卡先看这份）；**报告 8 份**：`fulltest-2026-10-24.md`、`mutation-report-2026-10-25.md`、`smoke-report-2026-10-{25,29}.md`、`smoke-report-2026-11-{03,04,07,15}.md`——实机结论与发现清单在报告里，方案只写判据
- `docs/realmachine-overflow-test.md` — 实机验收方案：工具大结果溢出回灌（边界三连 / 指针读回 / 保留期清扫 / 转存失败兜底）
- `docs/SUBAGENT-HANDOFF-BUDGET-REDESIGN-2026-10-23.md` — 子 agent ↔ 主 agent 衔接与墙钟治理改造方案（预算单一钳制 / 软墙钟收尾窗 / 熔断留产 / 收尾契约三段修复 / digest 补渲染）；含业界口径、不做清单、偏离登记；**其墙钟部分已被 2026-10-28 预算简化方案取代**（全链路撤墙钟，见下方 AGENT-BUDGET-SIMPLIFICATION 条目）

- `docs/SUBAGENT-EFFICIENCY-TRANSPARENCY-DESIGN-2026-10-24.md` — 子 agent 效率与透明度改造（已落地）：小文件一次读完红线 / 预算触顶收尾窗只拒读放行写 / read_own_card 实时余量 / 右侧栏动作流实时上屏 / usage 三列记账；含实机账（PPT 素材稿 100 调用零产出）与实施偏离登记
- `docs/MCP-ON-DEMAND-LIFECYCLE-DESIGN-2026-10-24.md` — MCP 外部服务器按需启停方案（静默待命 / 调用期拉起 / 调用完回收 / 工具清单落盘解耦可见性）+ 业界口径调研（VS Code autostart、mcp-proxy lazy、rho lazy）+ 踩坑记录
- `docs/SKILL-ENABLE-TOGGLE-DESIGN-2026-10-24.md` — 技能启用开关方案（拨杆 UI / 状态写技能自身 frontmatter 的 enabled 键 / 关掉即三闸全拦 / 内置技能跨版本保留禁用态）+ 业界口径调研（Claude Code 的 frontmatter 属性与 skillOverrides、VS Code 1.109 同源）+ 踩坑记录
- `docs/AGENT-REMEDIATION-PLAN-2026-10-24.md` — Agent 评分整改方案（2026-10-24 评分 8.2/10 的 13 项 → 12 批次 + 1 拍板项）：eval 层 / 巨型函数拆分 / 溢出漏斗存活变异补测 / 实机脚本进仓 / 审计 API 与双路径收敛 / MCP 审计口径 / 留底加固 / Windows 验证口径 / 模块审计补批；含不做清单、逐批验收与偏离登记
- `docs/FILE-SPLIT-PLAN-2026-10-25.md` — 18 个超限大文件的拆分计划（12 批）：A 类测试外移 8 条 / B 类生产切分 7 条 / C 类特殊形态 3 条；含实测基线、三条门禁约束（行数棘轮 / 模块地图 / 命名空间）、冻结守卫与 `pub(super)` 下移陷阱、并行 worktree 策略与逐批收尾清单
- `docs/FILE-SPLIT-ROUND2-2026-10-25.md` — 第二轮：贴线（1300–1500）的 10 个文件拆分计划——6 条测试外移 / 2 条纯测试文件按节切 / 2 条生产切分；含逐文件切法、执行顺序依赖与本轮特有的四个坑
- `docs/FILE-SPLIT-FRONTEND-2026-10-25.md` — 第三轮（前端，**已执行完毕**）：5 个大文件（SettingsPage 4068 / ChatPanel.test 3105 / SettingsPage.test 2985 / ChatPanel 2270 / GraphCanvas 1245）的逐文件切法——A 类纯搬移 / B 类搬移+接线六条白名单 / 前端版核对器规格 / effect 顺序与 mock 作用域等十个坑 / 可粘贴的提示词；§十二 进度回填与 §十三 落地结果（含偏离登记与「exhaustive-deps 认作用域不认值」等五条教训）
- `docs/CONTEXT-TOOLCALL-OPTIMIZATION-DESIGN-2026-10-25.md` — 上下文成本与工具调用优化方案（8 项 P1–P8，5 个批次）：缓存前缀解封 / 截断滞回 / `lookup_receipt` 召回工具 / 并行调用引导 / schema 示例 / 思考段回灌开关 / 轮内工具结果滑动窗；含业界实证口径（Anthropic PTC -37%、Context Editing +29%）、不做清单与逐项验收口径
- `docs/AGENT-BUDGET-SIMPLIFICATION-DESIGN-2026-10-28.md` — Agent 预算与风控简化方案（**已执行完毕**，7 批 + 批 7 两段，2026-10-29 收官）：取代「三档 × 六预算 × 60/20/15 + 墙钟」模型——无墙钟 / 无档位 / 子 agent 无独立预算（停滞超时 600s 接替）/ 安全网常量 200 轮 400 工具主子共用 / 回填 128KB 固定 / 参数卡退役、参数表缩三行 / 回灌「发了就回」；§10 八条拍板记录与业界口径调研（Claude Code / Cursor / Gemini CLI / OpenAI SDK / LangGraph / AutoGen / Devin）在录
- `docs/WORK-ITEM-REDESIGN-PLAN-2026-11-04.md` — 工作项粒度重构方案（**方案，未实施**）：把 `work_items` 从「每会话一行」改为「**每回合一行**」（一次干活的尝试 = 一行），并把任务卡执行 / 定时作业执行一并纳入开票（今天这两条链路根本不开票）；四诉求全收——同会话两活分别可追踪 / 一条消息一条流水 / 失败信号不被新消息抹掉 / 聚合面见会话内所有未决事项；含行模型与统一键 `(session_id, turn_seq)`、DDL 与迁移口径（复用 `ensure_columns`）、三处寻址穿线（StopGuard 加字段 → `ask_user` 挂起按行 id）、未决/已作废两段式聚合口径、任务卡与作业接入（`kind` ← `TaskExecOrigin`、`origin_ref` ← job_id 需新穿参数）、五批切分 + 偏离登记五条 + 待拍板四项；**取代**运行时改造方案 §7.2 / §7.3 / §7.6
- `docs/WINDOWS-INSTALLER-DESIGN-2026-11-05.md` — Windows 安装版落地方案（**代码侧已落地 2026-11-05**，B5 实机验证待做）：Windows 分发从绿色 zip 改 NSIS 安装版（currentUser → `%LOCALAPPDATA%\wmessage`）；拍板四条（.NET 侧车继续 self-contained / OCR + 向量模型随包装 / 数据目录统一 app_data ⇒ 便携模式退役 / 不做老数据迁移）；落地含 resources 改 map 形式 + Windows 资源拆 `tauri.windows.conf.json` 平台配置、`_up_` 目录真 bug 顺手修、暂存铺装脚本（dotnet 侧车 + NuGet 取 onnx dll）、便携分支退役与 fallback WARN 收口；mac 打包版模型解析不命中为已知现状在案
- `docs/APPS-PACKAGE-SHARE-DESIGN-2026-12-09.md` — 程序打包分发方案（**代码已落地 2026-12-09，实机未验**）：程序页「导出程序」打成一个 zip（`data/` 默认不进包）+「导入程序」两段式（预览不落盘 → 确认 → 装成**草稿**），让上架的程序能微信发一个文件装到同事的 wmessage；导入核复用 `create_app_core`（自带 id/重名/manifest/schema/脚本/data 校验 + 落库 draft + 版本快照同事务），解包限额沿用 `bot_archive` 口径，依赖扫描走 ast + 环境探针映射（只提示不自动 pip）；拍板九条（D-1~D-9）+ 五批切分 + 实机验收六条 + 不做清单；四项拍板已确认，落地在 `apps/package.rs` + `AppsPage/AppPackageDialogs.tsx`，§十二 记七条偏离（data/ 不走 AI 附加文件闸 / 孤儿目录与同 id 前置拒 / 回滚只在落库后删行 / 依赖在导入端重扫）
- `docs/BOT-EVENT-ENVELOPE-DESIGN-2026-10-27.md` — 流式事件信封方案：会话号只在统一出口盖章（`emit_recorded` 唯一盖章处，调用方不许自带同名键）+ 计划状态外置到模块级 store；含业界口径调研（ACP / CloudEvents / Kafka headers / 行业 AI 流式）、根因链、踩坑记录与落地结果表
- `docs/ASK-USER-CHAT-MULTICHOICE-RESEARCH-2026-10-30.md` — ask_user 聊天放开 + 选择题提问调研（**方案 B 已落地**，拍板七项全按推荐）：五家大厂口径（Claude Code AskUserQuestion / Codex request_user_input / Cursor / Cline-Roo / Kiro）+ MCP elicitation + 现状盘点（聊天曾被 schema 描述与引擎双闸挡死）+ 三方案对比；§十一 落地结果（bot-ask/bot-ask-resolved 事件、AskReply 动作随行、useSyncExternalStore 空态引用坑）
- `docs/ASK-CARD-UI-REDESIGN-RESEARCH-2026-11-08.md` — ask_user 选择卡 UI 重设计调研（**已落地 2026-11-08**，U1–U9 按推荐）：现状 12 条视觉问题（含选中态凹凸语义与设计系统相反）+ 大厂 UI 口径（Claude Code 实机抓屏 / Codex 源码快照 / Gemini 源码 / Zed / Roo / Lovable / Devin / claude.ai）+ 位置光谱与八条共识 + 反模式表；落地为共用作答区 `AskAnswerFields`（单选行 + 「其他回答」行）+ 终态折叠「问题 → 答案」，纯前端；§十 偏离七条（含 MCP 终态语义修正、`--border` 变量未定义）与实机待验
- `docs/RUN-PYTHON-NETWORK-POLICY-2026-10-30.md` — run_python 联网口径方案（**已落地 2026-10-31**，由整合方案实施）：初稿主张「可联网 + 联网优先专用工具」被三处硬伤推翻（优先序是弱约束且自开「批量请求」口子 / schema 里的「可联网」是许可证不是披露 / 失败模式不对称且定时作业无人值守）；必要性论证（bot 需要联网 ≠ run_python 需要联网）+ **子 agent 三段式分工这条硬依据**（联网本属 recon 阶段，coder/executor 无联网工具，`run_python` 在执行阶段开的是暗道）+ OCR 隐私红线与脚本联网不能同时成立；6 条拍板（不联网 / 联网能力收进专用工具 / 目的地=白名单+白名单外按次弹窗 / apps 契约改交付约定 / 超时统一 120s / 技术闸另立项目）；**三处覆盖硬要求**（主聊天提示词 + 子 agent profile + 工具描述，只改主聊天则暗道留着）；能力前置 C1–C4（POST/JSON/鉴权头、下载到产物目录、目的地白名单与按次授权、工具形态待拍板）+ 五批提交切分 + 五个锚点测试；超时漂移共 7 处（含 `SCHEMA_AST_INSPECT` 这处模型直接读的文案）
- `docs/HTTP-REQUEST-TOOL-DESIGN-2026-10-30.md` — 专用 HTTP 工具与目的地机制方案（**已落地 2026-10-31**，由整合方案实施；D1 最终拍板：不做）：新起 `http_request` 工具（方法/请求体/自定义头/下载落产物目录，`fetch_url` 保持读正文语义不动）+ 目的地闸（产品自有出口 vs 用户目的地分层；用户目的地走 `allowed_domains` 白名单 + 白名单外按次弹窗、批准粒度域名×会话（10-31 整合方案 B5 取代本档的「仅本次生效」）、复用授权档（2026-11-08 起两档：ask/yolo））；含凭据处理硬要求（不回显/不进审计/不进产物）+ 代码落点（`bot_web/destination.rs`、`bot_web/http.rs`、`bot/tools/http.rs`）+ 审计事件 + 五批切分 + 七个锚点测试；**待拍板 D1：`fetch_url` 是否也纳入目的地闸**（推荐纳入，否则 GET 查询串外传是已知缺口）
- `docs/TOOL-EXECUTION-FACT-SHEET-2026-10-30.md` — 架构事实表（**现状盘点，非方案**）：69 个工具逐条的跑位 / 数据边界 / 闸 / 强制层（13 组）+ 闸序（dispatch 的 8 级：tool.call 记账 → L4 pre_tool 钩子 → 技能 allowed-tools → 休眠组兜底闸 → per-tool 规则表 → skill 熔断 → 子 agent 白名单 → 入参 JSON；工具本体闸在 dispatch 之后、各工具自实现，不计入这 8 级；早退 9 条 = dispatch 内 8 个 `ToolResult::denied(` 构造处 + `bot/registry/groups.rs` 跨文件 1 处）+ py 沙箱能力矩阵（管资源与生命周期、不管能力）+ **强制缺口清单**（按「能力面 × 强制缺口」排：start_service 与 MCP stdio 排在 run_python 前面）+ 三条结论（本仓尚无能力维度沙箱 / 闸序集中但边界分散是口径漂移的结构性来源 / 两处 fail-open）；含维护规则（改工具表、闸序、跑位、闸、沙箱限额任一项须同步本文）
- `docs/agent-audit-sop-zcode.md` — Agent 代码审计 SOP（**投喂 ZCode 专用**，现行）：只审 Agent 核心链路（`src-tauri/src/bot*` / `py/` / `prompts/`），四段式（体检 → 深度审计 A~J 十维 → **复核** → 修复）+ 假阳性清单 + 验收动作；**基线表由门禁 `tests-audit/audit_sop_baseline.py` 与 `bot/constants.rs` 对拍维护**（改常量不改表 → 门禁红），SOP 不得再靠人抄「定稿值」——旧版正因抄了已撤销的三档预算/墙钟而产出 12 条假发现
- `docs/ACCEPTANCE-PLAN-2026-10-30.md` — 整体验收工作方案（**现行**）：四层验收模型（门禁 / 单测 / 实机 / 发布）+ SPEC 全部 114 条功能的追踪矩阵（`docs/acceptance/matrix.csv`）+ 逐条验收卡（`docs/acceptance/cards-*.md`，每功能一张）+ 事件名白名单（`docs/acceptance/event-names.md`）+ Windows 专章（`cards-90-windows.md`）；门禁 `tests-audit/audit_acceptance_matrix.py` 对拍 SPEC ↔ 矩阵 ↔ 卡片（改了 SPEC 功能条目必须同步矩阵与卡）
- `docs/AGENT-SANDBOX-NETWORK-RESEARCH-2026-10-30.md` — 大厂代码执行类工具的联网与安全边界调研（**调研存档**，为整合方案的外部依据）：控制点分层（执行环境出网/目的地策略/运行期授权/凭据信任域）＋四家官方文档对照（Claude Code 沙箱默认关、Codex permission profiles、Gemini profile 矩阵与沙箱扩张请求、VS Code 企业托管设置）＋失效证据（Ona 三层绕过链、PromptArmor 注入、Cursor YOLO）＋沙箱基础设施网络策略语义（allow 恒优先 deny、白名单须配兜底拒绝、只控 TCP、缺 sidecar 时静默失效、凭据代持注入）＋能力分离与出网 DLP；含一手/二手证据分层与时效边界
- `docs/RUN-PYTHON-SECURITY-REFIT-PLAN-2026-10-31.md` — run_python 安全改造与整理能力整合方案（**已执行完毕**，2026-10-31，3992a26c..批 6 六批全落地，cargo 2204 + 前端 1182 绿；整合上游四文档并修订之，冲突处以本文为准）：三处上游修订（回灌定死 30K 切片/目的地闸重定向每跳都判/凭据三小件——set-cookie 脱敏、CRLF 靠 reqwest 类型解析、`args_preview` 对 http_request 裁成 method+host）＋六项新增（授权粒度=host×会话防审批疲劳终点 yolo/macOS seatbelt 出网硬闸提级——deny 出入站、自证式探测、fail-closed 无放行开关、apps 同享乘数/`keyring:` 前缀凭据引用一期做/无人值守快速拒/子 agent 白名单外直接拒不弹窗/MCP 出口并入判定表）＋整理能力四接缝（saveAs 直读/产出收口引导/64KB 大清单引导/档位 research+general）＋拍板项 B1–B9＋七批切分与 23 条锚点测试；D1（fetch_url 接闸）拍板不做、SPEC 记缺口；偏离登记五条与实机抽验清单在文末 §十二
- `docs/MSG-IDENTITY-PERSISTENCE-DESIGN-2026-11-06.md` — 聊天消息身份落库改造方案（**已作废 2026-11-06，被 BACKEND-TRUTH 方案取代**）：快照混合方案的现状事实、数据面、出生点清单、turn_seq 联动规则与后续梯队登记表仍被新方案引用
- `docs/BACKEND-TRUTH-PERSISTENCE-DESIGN-2026-11-06.md` — 聊天持久化真源化方案（**实施中，批 1–4 已落地**，B 阶段收官：汇报竞态在写权层面不可再构造）：Claude Code 式「持久层唯一事实、前端投影」——后端独占写权（用户行/回合终稿落库 + drop/replace_summary 定向操作），前端改为 load 一次 + `bot-msg-upserted/dropped` 事件投影，`bot_history_save` 断代删除；根治汇报轮 stale 快照竞态、busy 孤立用户消息、多窗口一致（只做扇出就绪）；数据面继承身份方案（msg_id/ord/created_at 首插/两索引），回合终稿聚合（thinking/tools/fileChanges）是新代码面；拍板 T1–T4、六批串行 28 条锚点、风险与不做清单在文
- `docs/AGENT-GAP-CLOSURE-DESIGN-2026-11-07.md` — Agent 差距收编方案（**已实施 2026-11-07**，D-1～D-7 全做）：大厂对比调研（Claude Code / Codex / Gemini CLI / Cursor / Cline / OpenHands）产出七项——checkpoint 回合级快照回滚（快照层已有，扩覆盖面 + 三态恢复 + 清扫）/ 用户指令文件 `instructions.md` 进 system / 工具分组按需挂载（`activate_tools`，复议 10-25 旧拍板的轻量版）/ 分类器兜底（灰度，2026-11-08 起挂 ask 档）/ eval 一键脚本 / MCP elicitation 接 ask 卡 / MCP OAuth；七批串行 + 每批锚点测试 + 不做清单与实施内待拍板四项在文
- `docs/STREAM-BREAK-RECOVERY-AND-WINDOWS-RUNTIME-FIX-2026-11-14.md` — Windows 流式断流「内部错误」修复方案（**已实施**：0cefe322..169a660b 六批 2026-11-14 落地，实机 M197/M199/M230 已验；剩 Windows 侧复验并入 Windows 总缺口）：实机日志诊断出的三层叠加——传输层响应体截断（reqwest `Kind::Decode`，真因被 `e.to_string()` 丢掉）／重发判据被思考增量毒化（`emitted_any` 恒真，`llm.stream_retry` 在开思考时是死代码）／读侧失败 blanket `Internal`（`recoverable=false`，用户只见「内部错误」）；含 7 个修复项 F-1～F-7 + 6 批切分 + 9 条锚点 + 5 项待拍板；附带定位 Windows 专属缺陷：`onnxruntime.dll` **在安装目录里但缺 MSVC 运行库**（PE 导入表要 VCRUNTIME140/MSVCP140 系）→ ort `expect` panic → 全局 Mutex 中毒 → 记忆子系统整进程失效，方案给「真加载自检（`LoadLibraryExW` 取 Win32 错误码）+ `catch_unwind` + 永久降级」三道防线
- `docs/SINGLE-BOX-HARDENING-PLAN-2026-12-10.md` — 单机版加固与验证收口方案（**批 0 四条 P0 已执行完**，批 1–批 4 未开始）：批 0 = 屏蔽等价 RCE 的 `browser_run_code_unsafe`（挂载层硬屏蔽、无 opt-out）/ `start_service` 与看门狗助手裁剪子进程环境 / UI 自动化总开关改系统凭据存储的随机令牌 + 启动校验 / `atomic_write` 补 fsync 并与配置写盘收敛同一内核；批 1 数据兜底与崩溃恢复（整库备份恢复 / 导出覆盖面 / schema 版本戳与 DDL 入事务 / 一致性自检 / 死代码与头注释 / 迁移失败文案 / journal_replay 提前）、批 2 能力面收敛（MCP 的 mutating 分类 / 入参脱敏 / 目的地闸 / 确认弹窗 / 规则表可用性，远程技能包指纹与准入，UI 自动化改应用级白名单）、批 3 验证债收口（台账补登三条 / 4 个审计脚本未接门禁 / 实机欠账）、批 4 可感知性与性能；含暂缓项、不做清单与取证边界（批 0 后六条仍待实机）；**各条证据的行号是取证当时口径，批 0 改过的文件按现码复核**；本文件不是台账，遗留只记 `docs/OUTSTANDING-LEDGER-2026-11-21.md`

## 命令

- 快检：`bash scripts/test-fast.sh`（pre-commit 自动跑，按改动智能跳过）
- 全量：`bash scripts/test-all.sh`（pre-push 自动跑：cargo nextest + vitest）
- Rust 单测：`cd src-tauri && cargo test --lib`；lint：`cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings`（**已在快门禁内**；clippy 是唯一能发现「测试压根没被收集运行」的信号，没装 = 门禁失败，不静默 skip）
- 前端：`npm test`；lint：`npx oxlint src`；类型：`npx tsc --noEmit`
- 文件行数：`python3 -m pytest tests-audit/audit_file_size.py -q`（已在全量门禁内；**前后端统一口径**——扫描 `src-tauri/` 的 `.rs` 与仓库根 `src/` 的 `.ts/.tsx`，上限同为 1500）
- 验收对拍：`python3 -m pytest tests-audit/audit_acceptance_matrix.py -q`（已在全量门禁内；查 SPEC 功能条目 ↔ 追踪矩阵 ↔ 验收卡三方是否还对得住——**改 SPEC 功能条目时必须同步矩阵与卡**）
- 审计 SOP 基线对拍：`python3 -m pytest tests-audit/audit_sop_baseline.py -q`（已在全量门禁内；查 `docs/agent-audit-sop-zcode.md` 的常量表 ↔ `bot/constants.rs` 双向一致 + 结构计数 + 事件名 + §3.1 模块地图行数列 ↔ 实际文件行数——**改风控常量必须同步 SOP 的表**、**改文件行数必须同步 §3.1 的行数列**，否则审计者对着过期规格审，产出全是假发现）
- 拆大文件后核「纯搬移」：Rust 用 `python3 scripts/verify_pure_move.py <原文件> --manifest <清单> --base-dir <目录>`（清单每行 `<相对路径>:<起>-<止>`，行号指原文件；`--strip-prefix 'pub(super) '` 声明可见性改写，`--allow-chunk` 声明已知获准改动）；前端用 `python3 scripts/verify_pure_move_tsx.py <原文件> --manifest <清单> --base-dir <目录>`（逐行 lstrip 后必须完全相同；前端无格式化器，比 Rust 版更硬）

## 硬性禁令（门禁会拦，人也退）

- 注释不带工单号/日期决策/拍板记录（`W8-ATTACH`、`OCR C5`、`B0-1`、`AUDIT-*`、「拍板」）——这些只进 DEVLOG；不画横幅分隔线。注释只写代码说不出的约束。
- 不吞错误：禁空 catch、禁 `unwrap()`/`expect()` 绕错、禁 `as any` 逃逸类型——要么处理要么上抛。
- 不留死代码：本次改动孤儿化的函数/导入/依赖随同一提交删除；未要求的无关遗留不顺手重构。
- 不加投机抽象：trait/中间件/config 开关等，第二个调用方出现前不抽象（YAGNI）。
- 新文件 ≤1500 行：超了先拆子模块；存量超限文件的白名单（`tests-audit/audit_file_size.py` 的 `WHITELIST`）已清空——现在任何文件超 1500 行都当场 fail（真出现存量超限文件时再登记，只许变小不许变大）。
- 密钥只走系统 keyring / 环境变量，不进源码、不进仓库。

## 工作方式

- 动手前工作区是干净 commit（checkpoint）；小步提交，一个逻辑变更一个 commit。
- 行为变更换测试；修 bug 先写复现测试再修。
- 新增依赖先给一行理由：stdlib / 现有依赖为何不行。
- 提交前人眼看一遍 diff——门禁只懂规则，不懂意图。
- **不主动出 Windows 包**：修完先让用户在现有环境过一遍，有问题他们直接反馈；出包只在明确要求时做。出包不只是几分钟的事，换 exe 还牵连 SHA256 与路径两处记账（写进手册后很快又会过期）。
