# wmessage Rust Bot 架构说明

> 项目形态：Tauri 2 桌面应用（任务看板 + AI 助手）。单 crate（`src-tauri/`，lib 名 `wmessage_lib`），`main.rs` 仅 6 行调 `wmessage_lib::run()`。Rust 业务源码共 435 个文件、约 20.8 万行，全在 `src-tauri/src/`；同 crate 里另有 `src-tauri/tests/` 10 个集成测试 target（19 个源文件——llm_integration 拆成目录形态 `tests/llm_integration/`）与 `examples/` 1 个。`src-tauri/vendor/tiny_http` 是 vendored 补丁依赖，非业务代码。

## 1. 文件结构 + 职责

```
src-tauri/src/
├── main.rs (6行)        入口，调 wmessage_lib::run()
├── lib.rs (820)          模块总表、Tauri 插件注册、退出清理（setup 拆至 startup/）
├── startup/mod.rs (49)   启动装配编排：按原 setup 顺序调用 services / background 各阶段
├── startup/services.rs (239) 同步初始化：整库恢复替换、日志、全局状态、物化、调度器、API 自动恢复、快捷键/托盘（W/N/T 单源 + PTT 注册）
├── startup/background.rs (266) 后台任务：清扫、迁移链、自检、元数据同步、journal replay、派发器
├── startup/commands.rs (256) invoke_handler 命令注册清单（generate_handler!）
├── app_state.rs (336)   运行期全局状态单一入口 `AppState`（startup/services.rs `app.manage` 注入）：
│                        16 张执行期表 + 「全局状态总表」文档；详见 §2.1
│                        （原 consts.rs 已并入 app_consts 命令、本节不列）
├── error.rs             CommandError 结构化错误（code=CommandErrorCode 枚举/message/recoverable），全命令统一
├── paths.rs             数据目录解析（app_data_dir，测试进程隔离 temp）
├── audit.rs             审计事件写 bot.log（audit_event! 宏、write_event、error_kv 带 code）
│   ├── audit/tests.rs   审计单测（日志写入 / 级别映射 / 错误分类 / panic 钩子）
│   ├── audit/error_class_tests.rs  错误文本→错误码分类单测
│   ├── audit/freeform_freeze.rs    free-form 审计入口冻结守卫（`audit_log(` 白名单）
│                        ——口径：生产切片 = 全文剔除全部 `#[cfg(test)]` 块，与代码
│                        位置无关；测试专用文件按 `#[cfg(test)] mod X;` 声明识别
├── profile.rs           个人资料：用户/机器人 头像 + 姓名（预设 ID 制：16 张内置头像全链路只传 ID，
│                        不再 base64 走 IPC；profile.json 原子写 + 损坏备份）
├── mutation.rs          任务变更来源枚举 MutationOrigin（Main/Bot/Api/Migration），tasks-updated 事件分流
├── llm_text.rs          LLM 输出文本小工具：strip_fences 剥 ```json 围栏
│                        （task_autotag / memory::extract / memory::consolidate 共用）
│
│─ 数据层
├── db/                  SQLite（wmessage.db）+ 迁移 + 产物 + 工作区（按表分文件）
│   ├── db/mod.rs      模块声明 + 公共 re-export + open_db / ensure_columns
│   ├── db/backup.rs   整库备份恢复（在线快照 zip + manifest + 启动顶端原子替换）+ 聊天/作业 JSON 导出
│   ├── db/integrity.rs 数据库完整性启动自检（quick_check / 打开失败 → 服务告警）
│   ├── db/tests.rs + db/tests/{backup,pragmas,schema_tx,migrate_json,files,history,session,upsert,work_items}.rs
│   │                   db 层单测（备份恢复 / PRAGMA / schema 事务与版本戳 / 迁移 /
│   │                   任务文件 / bot_history / upsert 语义）——原内联在 mod.rs 尾部，
│   │                   拆分时逐字搬移；按主题切成七个子文件，门面只留共用辅助与
│   │                   mod 声明；仍是 db 的直接子模块，`super::` 语义不变
│   ├── db/ws_tests.rs  工作区（workspace / bind_files）单测
│   ├── db/reset_tests.rs  reset 命令单测
│   ├── db/atomic_write_tests.rs  原子写单测
│   ├── db/tasks.rs (1065) Task / Subtask / TaskFile；task_patch 写口校验截止与排期时间格式
│   │                     （截止只认 YYYY-MM-DD 与 YYYY-MM-DDTHH:mm，解析不了的一律拒）
│   ├── db/tasks_patch.rs (338)  task_patch / task_set_column 的锁内纯逻辑段（字段白名单应用器 +
│   │                     锁内读改写段）；与 db/tasks.rs **同层**，`super::` 语义不变
│   ├── db/tasks_transfer.rs (313) 导出/导入纯逻辑段（路径闸门 check_export_path + v2 信封组装 +
│   │                     导入事务 + bounded 读）；与 db/tasks.rs **同层**，`super::` 语义不变
│   ├── db/tasks/task_set_column_tests.rs (122)  列状态迁移单测
│   ├── db/tasks/task_patch_tests.rs (354)       定向补丁单测
│   ├── db/tasks/task_status_tests.rs (56)       TaskStatus 线格式单测
│   ├── db/tasks/owner_graph_tests.rs (348)       归属归一 + 导入导出信封单测
│   └── db/tasks/import_bounded_tests.rs (23)    导入文件 bounded 读单测
│   ├── bot_sessions.rs   BotSession / 会话归属
│   ├── bot_history.rs (762)   会话聊天记录（断代删除已退役，整段覆盖/追加/upsert/drop/
│   │                     replace_summary/drop_after 六内核 + 身份两索引迁移）
│   ├── bot_history/tests.rs (803)   聊天记录层单测（截断审计 / 事务原子性 / 身份数据面锚点 / 接线守卫）
│   ├── migrations.rs     数据库迁移（历史顶层 migration.rs 已并入）
│   ├── paths.rs          data_dir()/gen_dir()（AI_Gen_Files）
│   ├── skill_out.rs      技能产物输出
│   ├── subagents.rs      子 agent 编排持久化（SubagentRow / 六态状态机 transition_allowed /
│   │                     无独立预算，轮数/工具数与主会话共用安全网；spawn 插 queued 行，check 幂等轮询）
│   ├── people.rs         成员注册表（多人任务汇总的归属人字典；people_list 命令 +
│   │                     upsert 最新名覆盖 + 占位兜底，见 docs/archive/TASK-GRAPH-DESIGN-2026-10-05.md §1）
│   ├── reminders.rs      机器人提醒（reminders 表）：到点发系统通知，不建卡不执行；
│   │                     定时串与作业同格式，触发点计算共用 bot_scheduler
│   ├── schedule_jobs.rs (534)  内容型定时作业（T1）：XXL-JOB 式调度日志——重试/自动暂停/
│   │                     错过消费 + scheduled_job_runs 执行历史；定时单源本表
│   │                     （open_db 迁移把旧 tasks.schedule 迁入并清空任务卡侧）
│   ├── schedule_jobs/queries.rs (318)  定时作业读写查询（作业/执行记录/已结束聚合/删除与孤儿清扫）
│   ├── schedule_jobs/validate.rs (80)  定时作业校验（内容长度/kind/appParams 规范化/目标程序校验）
│   ├── schedule_jobs/tests.rs (482)  定时作业单测（留档回收 / 作业快照 / 老库补列 / 重试策略）
│   ├── db/tx.rs         with_write_conn 的加事务层（with_tx）：闭包 Err 即整体回滚；
│   │                     同步闭包 + 禁再取锁（std Mutex 非重入）+ 禁外部副作用
│   ├── db/work_items.rs 工作单元 work_items：主 agent 在干的活（每会话一行 upsert，stage 二分
│   │                     person/working）；轮循环机械开票、ask 挂起、双清扫（启动 + tick 陈旧）
│   ├── db/effects.rs    通用持久化副作用队列 effect_queue（语义对拍 superagent effects.ts）：
│   │                     同 kind+key 一行、再入队保队位重置计次、CAS 收尾、成功删行、
│   │                     kind 健康度统计；派发器在 bot/effects.rs
│   ├── db/trace.rs (1138)   执行痕迹三表 exec_traces/exec_spans/file_changes（Agent 透明化
│   │                     设计 §4.1）：append-only 观测面 + 钳制单源（SPAN_TEXT_MAX 16KB /
│   │                     MAX_DIFF_LINES）+ 保留期清理 retire_traces_before（僵尸 running 同删）；
│   │                     保留期边界（TRACE_RETENTION_MIN/MAX_DAYS）与词元统计可查窗口
│   │                     （USAGE_STATS_MAX_DAYS）各一份常量，命令与设置页公示共用
│   │                     痕迹表也是幻觉守卫的证据源：file_paths_with_receipt（某路径历史上
│   │                     有没有工具写过，按 path COLLATE NOCASE 走索引）/
│   │                     不可证伪写入通道（run_python / MCP 这类自己就能写盘、
│   │                     无从确证的工具）不再查库：让开口径从会话级改成提问级，
│   │                     判在模型循环侧（本次提问跑过就让开那一轮）/
│   │                     session_tool_names（本会话调用过 / 成功过的工具名，两档 →
│   │                     点名判据的排除集：跨提问的重述是真话；派过子 agent 的会话
│   │                     整档让开——子 agent 的 span 记在子 trace 下，join 不成立）
│   ├── db/trace_query.rs (221)   痕迹查询面：摘要列表 trace_query / 单条 trace_get_row +
│   │                     会话 span spans_for_trace + 会话工具名 session_tool_names
│   ├── db/trace_usage.rs (218)  词元统计聚合面：按日 / 按模型 / 按模型×按日三档
│   ├── db/trace_session.rs (417) 本会话文件改动面（聊天侧栏「文件」）：清单 / 详情 /
│   │                     累计 diff（累计口径 vs 逐次降级口径）
│   ├── db/trace/tests.rs (1466)  痕迹层单测（三表写入 / 保留期 / 词元统计 / 查询面）
│   ├── db/trace_session/session_file_changes_tests.rs (319) 本会话文件改动单测
│   ├── db/apps.rs        程序 apps 表 CRUD + app_runs 运行史 + app_versions 版本快照
│   │                     （滚动保留最近 100 版，见 docs/APPS-DESIGN-2026-10-15.md §5）
│   └── workspace.rs      workspace / bind_files
├── task_out.rs          对外 TaskOut（Task flatten + status），api/api_handlers 共享
├── trace_sink.rs        执行痕迹采集管道（Agent 透明化设计 §4.2）：dispatch 工具调用 →
│                        mpsc 后台攒批落库（writer 长连接 + DB_WRITE_LOCK）；trace 生命周期
│                        begin/end_trace（run_task_in_chat_with 首尾）+ TraceCapture 挂钩
├── task_autotag.rs      归档自动打标（一次性 LLM ≤3 标签回写 tags；守卫链幂等 +
│                        校验链截断不整包拒 + 失败静默审计，见任务图谱设计 §2）
├── tag_similar.rs       标签近义（embed 引擎逐标签向量 + 余弦 ≥0.78 对返回；
│                        进程级向量缓存 + 审计，图谱同义聚簇锚点用，任务图谱设计 §3）
│
│─ 模型元数据 meta/（原独立 Python 服务 model-meta-service 的内嵌版，127.0.0.1:8765 已退役）
├── meta/mod.rs          MetaProvider/MetaModel/MetaModelJoined + meta_provider/meta_model
│                        双表 CRUD（DDL 在 db/migrations.rs ensure_meta_tables，open_db 幂等建表）+
│                        8 个 meta_* 命令；user_custom 行永不被同步覆盖（ON CONFLICT WHERE 守卫）
└── meta/sync.rs         models.dev 同步：parse_models_dev 纯函数 + sync_models_dev
                         （shared_llm_client + 30s 超时；startup/background.rs 后台 spawn，失败仅审计不阻断）
│
│─ 本地 HTTP API（127.0.0.1 微服务，与 bot 解耦，只操作任务数据）
├── api.rs               trait TaskStore + MemStore(测试) + TauriStore(生产)
├── api_server.rs        HTTP server 生命周期、端口绑定、EventHub（SSE 中枢）
├── api_auth.rs          Bearer token（runtime/flags/api-token.txt）、开关持久化（runtime/flags/api-enabled.flag）；
│                        token 文件为空则原子覆写自愈（否则 create_new 恒撞 AlreadyExists，api_start 起不来）
├── api_handlers/        REST /api/tasks CRUD + SSE + api_start/stop 等命令
│   ├── api_handlers/mod.rs  模块声明 + 路由分发
│   ├── api_handlers/handlers.rs      HTTP 路由层
│   ├── api_handlers/commands.rs  tauri 命令层
│   ├── body.rs          请求/响应模型
│   ├── api_handlers/sse.rs  SSE 事件流
│   ├── ratelimit.rs     限流
│   ├── util.rs          工具函数
│   ├── api_handlers/validate.rs      入参校验
│   └── api_handlers/types.rs    共享类型
│
│─ Bot 核心（编排 → 决策 → 工具分发）
├── bot_chat.rs (911)    入口编排门面：bot_chat / bot_compact / bot_execute_task 命令 + 公共类型
│                        （bot_chat 接收可选 voiceTurnId：会话守卫后先 begin_vc_turn、
│                        绑定在途语音回合，再落用户行）
│                        （ChatMsg/TaskRef/BotChatResult）+ 子模块转出（旧路径 1:1 保持）
│   ├── bot_chat/flow.rs (991)   聊天主流程：bot_chat_inner 主体 + 技能路由 + ChatGuard 防重入；
│   │                      按 AgentProfile 切换提示/历史窗口/记忆与计划等聊天装配
│   │                         （请求装配时取语音屏幕上下文并注入，截图并进末条消息）
│   ├── bot_chat/exec.rs (575)   任务执行面：批量执行 + ExecGuard + run_task_in_chat 全链路
│   ├── bot_chat/media.rs (216)  多模态图片组装：base64 入模 + 扩展名白名单 + 附件索引 +
│                        工具附图超限降采样（tool_image_part_from_file：>3MiB 且 ≤32MiB 缩到宽 ≤1280、≤3MiB；
│                        语音档 screenshot 走 voice_tool_image_part_from_file：最宽 1024、≤VC_SHOT_MAX_BYTES）
│   ├── bot_chat/summary.rs (326) 历史摘要面：截断点选择 + 摘要请求 + 压缩
│   ├── bot_chat/inject.rs (134)  上下文注入面：摘要/记忆/语音屏幕上下文并入末条消息（保缓存前缀稳定）
│   ├── bot_chat/report.rs (182) 子任务汇报轮：回传结果 + 门控 + 历史映射
│   ├── bot_chat/input.rs (118)  输入规范化面：不可见字符清洗 + 路由前判定 + 恢复提示
│   ├── bot_chat/bot_chat_pure_helpers_tests.rs (754) 纯函数与接线守卫单测
│   ├── bot_chat/inject_tests.rs (195)                 注入面单测（注入位置 + 前缀稳定性 + 屏幕上下文）
│   ├── bot_chat/image_attach_tests.rs (206)            图片附件与内存 PNG 转换单测（含工具附图超限降采样与语音档 screenshot 预算）
│   ├── bot_chat/command_error_mapping_tests.rs (22)    命令错误映射单测
│   └── bot_chat/chat_exec_guard_tests.rs (55)          ChatGuard / ExecGuard 语义单测
│─ 提示词 prompts/（AI 应用的业务逻辑，与代码同等对待；统一从 `crate::prompts::NAME` 取）
├── prompts/mod.rs        模块声明 + `crate::prompts::NAME` 统一出口 + prompt 清单锁测试
│   ├── prompts/subagent.rs 子 Agent 编排提示词（设计 §8）：主 agent 派发职责段/
│   │                     子 agent 通用段/research·coder·general 三 profile/收尾
│   │                     JSON schema 提示；镜像资产 docs/prompts/subagent/
│   prompts/system.rs       SYSTEM_PROMPT（主聊天规则底座 + 安全红线）
│   prompts/voice.rs        VOICE_SYSTEM_PROMPT（语音操控专用短提示：看后动、分步执行、只做桌面事、网页用内置浏览器、简短回复；open_app / ui_click 优先、可语音说确认或取消）
│   prompts/summary.rs      SUMMARY_SYSTEM_PROMPT（截断即摘要 ≤200 字）/ COMPACT_SYSTEM_PROMPT（/compact ≤300 字）
│   prompts/execute.rs      EXECUTE_SYSTEM_PROMPT（任务卡执行）/ STEPWISE_ADDENDUM（逐步执行附加段）
│   prompts/planner.rs      PLANNER_PROMPT / REPLANNER_PROMPT（bot_plan 动态计划，只输出 JSON）
│   prompts/consolidate.rs  CONSOLIDATE_PROMPT（记忆整理，只输出 JSON ops）
│   prompts/extract.rs      EXTRACT_PROMPT（U16 会话收尾记忆抽取，只输出 JSON 数组）
├── bot_model_loop.rs (131) LLM 流式调用+工具循环的**门面**：只留 mod 声明 + re-export
│                        （旧路径 `crate::bot_model_loop::X` 1:1 保持）；实现全在
│                        bot_model_loop/ 子模块
├── bot_model_loop/        模型循环子模块（按职责拆分；门面作唯一枢纽，子模块间零直接依赖）：
│                        **无墙钟**：时间兜底只在工具级超时（LLM 首包/流空闲、Python、MCP），
│                        不在会话或子 agent 上设截止时间；LlmHttp / ModelLoopDeps 依赖注入在 types.rs；
│                        llm.usage 薄壳累计 + bot-usage-delta 水位条事件在 shell.rs
│                        （TOOLS schema 已移出，见 bot/registry.rs）
│   ├── bot_model_loop/stream.rs (435)   SSE 解析层：parse_sse_chunk / feed_think（思考块拆分）/
│   │                                    tool_call 增量累积 / token usage 归一
│   ├── bot_model_loop/core.rs (1473)     核心循环：run_model_loop_core（可注入 mock）+
│   │                                    dispatch_round（工具分发/回灌）；附图统一编码路径图与内存 PNG（inline_images，
│   │                                    语音档 screenshot 路径图走更紧的语音截图预算；语音档工具附图保留 1 条、聊天档 2 条）；
│   │                                    每轮请求开始/结束成对上报 ModelTimingEvent，首个真实 tool.call 前报 FirstTool 一次
│   ├── bot_model_loop/shell.rs (1199)    薄壳装配层：run_model_loop（构造 LlmHttp + ModelLoopDeps；
│   │                                    语音回合按 voiceModelId 解析覆盖模型，无效则审计并回退主模型；
│   │                                    语音调用 ensure_voice_browser_tools_known 只发现内置 MCP；
│   │                                    仅活动语音回合装配 ModelTimingEvent 回调写入 vc::latency，聊天回合回调为 None；
│   │                                    语音档固定推理档 off、max_tokens 收紧到 VOICE_MAX_TOKENS，聊天档原样）
│   ├── bot_model_loop/request.rs (804)  请求装配层：请求体构造 / 429·超限重试 / 轮前准备与压缩
│   ├── bot_model_loop/sse.rs (902)      SSE 流消费层：逐 chunk 读取 / 空闲超时 / 流内错误 /
│   │                                    读流首个内容事件报 FirstOutput 一次（stream_round 尾部冲刷补报）
│   ├── bot_model_loop/guard.rs (722)    防幻觉守卫层：终稿声称与实际动作对账（guard_collect/
│   │                                    guard_verdict）+ 自检回复判定 + 工具自检侧调路由
│   ├── bot_model_loop/finalize.rs (392) 收尾层：无工具收尾 / 自检侧调（decide_selfcheck）/ 出口闸
│   ├── bot_model_loop/fuse.rs (163)     熔断层：单轮 Function 调用上限 / 收尾窗阶梯判定（gate_call，
│   │                                    工具轴 95% + 轮数轴「剩 3 轮」两路进窗）/ 收尾轮数出口 /
│   │                                    轮数熔断 / 软警告注入
│   ├── bot_model_loop/repeat_gate.rs (163) 工具重复调用闸：同参连击指纹计数 / 第 3 次拦截拒文 /
│   │                                    可提问语境转问（ask 卡）降级链 / 豁免表（纯读轮询）
│   ├── bot_model_loop/types.rs (383)    共享类型：ModelLoopDeps / ModelTimingEvent / 请求状态机 / 流结构 / 数据类
│   ├── bot_model_loop/output.rs (236)   工具结果回灌体积漏斗：per-tool 预算与全局 cap 取小、
│   │                                    超限转存溢出文件 + 只回灌节选与指针
│   ├── bot_model_loop/context.rs (260)  上下文瘦身层：超限判定 / 历史裁剪 / 索引重排修正 /
│   │                                    轮内工具结果滑动窗 / 用户意图抽取
│   ├── bot_model_loop/evidence.rs (324)  证据来源层：从消息抽文本·来源，数字是否可溯源
│   ├── bot_model_loop/tests.rs (76)     单元测试六桶的入口 + prod_src() 生产代码全景扫描源
│   ├── bot_model_loop/tests/guard.rs (1498)   幻觉守卫 / 熔断 / 接线类测试
│   ├── bot_model_loop/tests/parse.rs (596)   SSE 解析 / 增量累积 / schema 测试
│   ├── bot_model_loop/tests/config.rs (644) 推理参数 / 思考 / 上下文超限 / 侧调门测试
│   ├── bot_model_loop/tests/tool_window.rs (408) 轮内工具结果滑动窗与工具图片编码测试（含语音档 screenshot 附图预算与附图保留条数）
│   ├── bot_model_loop/tests/fail_hint.rs (58)   工具失败「换策略」提示按工具分流的单测
│   ├── bot_model_loop/tests/intent.rs (113)  侧调自检测试（路由阈值两态 / 用户意图抽取）
│   ├── bot_model_loop/tests/sse.rs (432)    读流层测试（叫停后不推流 / 正文照旧记账 / FirstOutput 仅报一次含尾部补发、空流不补报）
│   ├── bot_model_loop/tests/repeat_gate.rs (248) 重复闸测试（指纹连击 / 第 3 次拦截 / 转问三态 /
│   │                                    豁免表 / 与收尾窗叠加）
├── bot.rs (217)         bot 族唯一对外门面：跨族 re-export（BotChatResult/TaskRef/ChatMsg/
│                        model_loop/StopGuard/StopToken/AuditLevel/db::* 等）+ 子模块声明；
│                        语音参数脱敏（ui_type / ui_batch.steps / hand_off_to_chat 的文本与 MCP 浏览器入参）；
│                        **跨族引用一律走 `crate::bot::`**，族外不得直接摸
│                        `crate::bot_chat::` 这类深层路径（tests-audit/audit_bot_namespace.py
│                        守卫，族内互引豁免）
├── bot/agent_profile.rs (219) Agent 身份档（Chat / Voice）：提示词选择、聊天上下文开关、
│                        工具放行范围、历史窗口裁剪；语音会话由 vc::is_vc_session 判档
├── bot/params.rs        参数表（缩表版）：只剩仍有卡外消费者的三行（Python 超时 /
│                        痕迹保留期 / 记忆抽取限频），bot_effective_params 命令供
│                        数据管理卡 / 记忆区 / Python 确认框取数；Agent 运行参数全
│                        常量化后无表可维护，verifier 重试与 final 自检间隔保留为
│                        bot-config.json 手改键。测试在 bot/params/tests.rs。
├── bot/constants.rs     Agent 风控工程常量（开发者维护，设置页不暴露）：安全网（轮数 200 /
│                        工具 400）、历史预算 128K、上下文硬顶 200K、回填 128KB、上下文/IO 闸、
│                        熔断阶梯（工具轴 90% 软告警 / 95% 收尾窗 / 收尾轮数用尽硬停；轮数轴 90% 软告警 /
│                        剩 3 轮收尾窗 / max_rounds 硬停）、流程风控常量、
│                        技能配额、子 agent 并发、语音风控（含语音输出上限 VOICE_MAX_TOKENS=2048）
│                        ——改风控策略只改这一处。
│                        只读行不作为设置项露出，但**可被设置页文案引用**（值从表里取）：
│                        如 trace.retention_days 的可填范围、memory.extract_min_interval_secs
│                        的抽取限频——文案里的数不留手写副本
├── bot/registry.rs (270)  **工具单源真相（阶段 2）** 的门面：类型（ToolCtx 含 feedback / session_id / ToolStatus /
│                        ToolResult / ToolDef）+ 逐项 re-export——实现按面拆到下面三个子模块，
│                        `crate::bot::registry::X` 旧路径与旧可见性保持不变
│   ├── bot/registry/schemas.rs (1480)  76 个 SCHEMA_* 字面量 + TOOLS_TABLE（name/schema/mutating/call；
│   │                                    语音档按 AgentProfile 收窄工具清单且只挂内置 Playwright 白名单，
│   │                        数目以 BUILTIN_TOOL_COUNT 为准，子 agent 专属/语音专属工具见 SUBAGENT_ONLY_TOOLS / VOICE_ONLY_TOOLS）→
│   │                        TOOLS JSON（tools_json）/ MUTATING_TOOLS / dispatch 查表三处全派生
│   ├── bot/registry/handlers.rs (654)   76 个 call_* 一行转发（ToolCtx + args → 工具实现）
│   ├── bot/registry/claims.rs (816)     声明判据面：模型「声称做了」的提取与判定
│   │                        （变更声称 / 执行声称 / 数值 / 文档路径 / 工具点名）
│   ├── bot/registry/mentioned_tool_names_tests.rs (77)  工具点名整词匹配单测
│   ├── bot/registry/claimed_executed_tools_tests.rs (63) 执行声称单测
│   ├── bot/registry/result_claim_tests.rs (142)  结果值抽取与回声判定单测
│   └── bot/registry/registry_tests.rs (1469)  工具表基线守卫（表长 / 条目顺序 / schema 字面量 /
│                        profile 白名单 / tools JSON 形状）+ TOOLS_TABLE 无 cfg-gated 条目守卫
├── bot/dispatch.rs (1356)  工具调度核心 execute_tool / execute_tool_impl：**TOOLS_TABLE 查表**（非 match）+
│                        pre_execute 洋葱入口 + skill_on_step 钩子 + tool.return 结构化审计；
│                        工具调用预算的阶梯不在这里（单点在模型循环层 fuse::gate_call），
│                        dispatch 只留执行计数仪表，不设预算闸、不设墙钟
│   ├── bot/dispatch/commit_and_report_tests.rs (73)   写库失败口径单测：status 与文本同答案 +
│   │                        fail_prefix 可被 classify_tool_failure 认出（7 处任务卡工具）
│   ├── bot/dispatch/early_return_events_tests.rs (109) 早退事件序列单测：规则闸 deny 与 skill
│   │                        熔断两条路径的 tool.return 配平 + trace 键集
│   ├── bot/dispatch/invalid_args_tests.rs (123)        入参 JSON 闸单测：空参/非对象 JSON 放行、
│   │                        坏 JSON 拒绝并回可解释文案 + 闸位接线守卫（源码文本）
│   ├── bot/dispatch/pre_tool_hook_tests.rs (543)      pre_tool 钩子接线守卫（语句存在 + 三点相对位置）+
│                        panic 隔离守卫 + 收尾窗放行清单漂移 + 门禁早退 Denied 口径（9 处）
│   └── bot/dispatch/allowed_tools_tests.rs (113)      allowed-tools 交互路径闸：集合内外/未声明/跨会话
│                        判定单测（mock handle + 真注册表）+ 接线守卫（闸在规则表之前）
├── bot/hooks.rs           L4 pre_tool 钩子扩展点（design ONION-HOOKS-DESIGN-2026-10-16 §四）：
│                        HookRegistry 进程级注册（OnceLock 单例，同层内按注册序；层序只由
│                        dispatch 调用栈保证，注册表无任何层序配置入口）+ HookLayer 会话级禁用 +
│                        ToolCallView 只读视图（字段全是共享借用，L4 无法改写入参）+ 内置观察钩子
│                        （builtin_observer，计数 + bot.log 留痕）。接线点唯一：
│                        dispatch.rs::run_pre_tool_layer（三道闸之前）
├── bot/eval.rs           提示词评估层（cfg(test) 手动评估器，不进门禁）：真模型 × 生产
│                        SYSTEM_PROMPT+MAIN_AGENT_ADDENDUM × 记录型 stub 工具，13 条纪律
│                        用例（参数被拒不降级/拒绝不重试/失败不谎报/产物带路径/来源引用/
│                        记忆纪律/小任务不派子 agent/溢出指针读回/格式重试/熔断如实收尾）；
│                        配置快照 src-tauri/eval-bot-config.json（gitignore）+ key 走 keyring
├── bot/mcp/             外部 MCP 服务器接入（stdio/HTTP，设置页 McpPanel 管理）：
│   ├── bot/mcp/mod.rs   模块声明
│   ├── bot/mcp/config.rs        McpServerConfig/校验（stdio 启动器白名单、URL 公网闸、
│   │                            normalize/timeout 钳制）+ 工具命名 mcp_tool_name/tool_prefix
│   ├── bot/mcp/manager.rs (868)   McpManager（OnceLock 单例）：**按需启停**（静默待命 /
│   │                            调用期拉起 / 调用完回收；ensure_connected/call_tool/retire）、
│   │                            指纹懒重连、stderr 环形缓冲、stdio 白名单构造经 procs 共享、
│   │                            子进程资源采样（5s TTL 缓存，口径同 bot/procs：
│   │                            RSS / CPU / 监听 socket，整棵进程树合计）；
│   │                            生命周期与配置重载拆在同目录子模块
│   ├── bot/mcp/manager/lifecycle.rs (509)  连接生命周期：按需连接 / 工具发现 / 调用回收 / 标记失败与退出清理（语音发现只筛内置服务器）
│   ├── bot/mcp/manager/config.rs (137)     配置重载合流去抖 / reload_from_config / 槽位对齐 apply_config
│   ├── bot/mcp/manager/send_probe.rs        Send/Sync 断言 + stdio 允许清单与共享构造一致性
│   ├── bot/mcp/manager/fingerprint_tests.rs  配置指纹稳定性（含 env/headers 变化换指纹）
│   ├── bot/mcp/manager/http_gate.rs         HTTP 分支两道闸单测（字面量闸 + DNS 闸 + 钉 IP）
│   ├── bot/mcp/manager/e2e_stdio.rs         stdio 真进程端到端（连接/发现/调用/回收/长行截断）
│   ├── bot/mcp/manager/mark_down_tests.rs   槽位缺失不插回 Down 残影（已禁用/已删服务器不得显示 down）
│   ├── bot/mcp/manager/read_error.rs        读侧失败原因槽（每台服务器一个）：读侧写「响应超单行上限」
│   │                            这类具体原因，命令层据此给模型可行动文案（rmcp 只折成
│   │                            TransportClosed 不带原因——模型会误以为服务器挂了）
│   ├── bot/mcp/manager/slot_tests.rs        槽位判据单测（Connecting 停滞 40s 窗 + 工具代数必须前进）
│   ├── bot/mcp/tool_cache.rs    工具清单磁盘快照（mcp-tool-cache.json）：按服务器 id 存
│   │                            「配置指纹 + 工具清单」——按需启停下「工具可见性」与
│   │                            「活连接」解耦的载体（没有它，模型看不见未连接的服务器）
│   ├── bot/mcp/mount.rs (627)   挂载层：连接快照 → 工具 schema 段（撞名消歧/条数/schema 体积/mutating 分类/首调确认+目的地闸（能力层）
│   │                            + 语音动作闸 voice_mcp_action_gate：非白名单 MCP 拒绝，变更动作走语音确认并计预算
│   │                            上限）+ dispatch miss 反查 execute_mcp_tool（带超时/结果整形）；
│   │                            函数名走进程级登记簿（名字 ↔ 服务器跨断连稳定，不随重连漂移）；
│   │                            外部工具结果超限（MAX_RESULT_BYTES 30K）同发
│   │                            tool.output.over_budget（server 字段区分来源）——超长输出必须
│   │                            留痕；但外部工具**不进**幻觉守卫（claims_mutation 只从内置
│   │                            注册表派生，外部落盘行为宿主不可知，无从给判据）
│   ├── bot/mcp/mount/catalog.rs (415)  工具分类与挂载条目构建（NameRegistry 名字登记簿 / schema 整形 / 动态 tools JSON 段 / 语音白名单缓存）
│   ├── bot/mcp/mount/tests.rs (882)  挂载层单测（工具分类 / 撞名消歧 / schema 体积 / 超限审计接线 / 语音白名单与动作闸）
│   ├── bot/mcp/secrets.rs       B4-6 机密存储：env/headers blob 走 keyring `mcp:<id>` 条目
│   │                            （Linux 降级单文件 0600）+ 进程内缓存 + load_config 水合 +
│   │                            迁移判据；配置永不明文（skip_serializing 收口）
│   ├── bot/mcp/commands/keychain_offmain_tests.rs
│   │                            守卫：MCP 机密读写不得发生在主线程（路径敏感证明——
│   │                            从命令出发逐跳找 spawn_blocking 落点，证明不了就判红）
│   ├── bot/mcp/commands.rs      设置页 tauri 命令：mcp_server_save/delete/toggle、
│   │                            mcp_status（回 builtin 标志 + 子进程 pid/内存/CPU/运行时长/
│   │                            监听 socket）、mcp_server_tools（写路径 CONFIG_WRITE_LOCK 全程持锁；
│   │                            内置条目 delete 拦截）
│   ├── bot/mcp/stdio_transport.rs  stdio 子进程传输（读侧行长上限 + 子进程生命周期托管）：
│   │                            LineCappedReader 每行最多转发 1MB（超出的丢弃，rmcp 的
│   │                            read_until 无上限 → 外部服务器一条长行就能撑爆宿主）；
│   │                            CappedChildProcess 托管子进程（关 stdin → 3s 优雅退出 →
│   │                            超时强杀），不依赖 rmcp 的 TokioChildProcess
│   └── bot/mcp/builtin.rs       内置条目（Playwright 浏览器）：playwright-mcp/ 包目录解析
│                                （env → exe 同目录 → 资源目录 → 仓库根）+ Chromium 内核定位
│                                + 启动时缺失才补写配置（默认停用）
├── bot/procs.rs (1334)      进程树公共模块（受管服务层与 MCP stdio 共用）：
│                        纯进程操作，不碰任何上层登记表——只依赖 pid 空间与系统进程表：
│                        进程快照（pid/ppid/启动标识/RSS/CPU 时间，Linux 读 /proc、
│                        macOS 调 ps）+ ppid 树子孙收集 + 增量比对（PID 复用识别）
│                        + 停止阶梯 stop_tree（SIGINT→100ms→SIGTERM→400ms→SIGKILL，
│                        每级发信号前拍一张快照增量收集子孙，最后统一杀）
│                        + CPU 占用率公式 cpu_usage_pct（两个上层共用一条）
│                        + 启动器白名单逐臂字面量构造 build_whitelisted_command
│                        （与子进程环境白名单裁剪 apply_child_env_allowlist 共处）
│                        + 监听 socket 枚举 listening_sockets（Linux 读 /proc/<pid>/fd
│                        的 inode 配 /proc/net/tcp{,6}、udp{,6}；macOS 走 lsof；
│                        **Windows 没有**——现有进程快照层在 Windows 上本就退化）
│                        + 平台能力声明 listening_supported（Windows 为 false——
│                        判定层据此返回 Unsupported 而非 Ok）
│   └── bot/procs/tests.rs (677)  进程树纯函数单测：快照解析 / 树收集 / PID 复用 /
│                        整组杀护栏 / 资源采样 / socket 解析（/proc/net 与 lsof 两套格式）
│                        + 真子进程监听端口集成测试（验平台路径真能读到）
│                        + 控制台程序静默标志守卫（扫 src/ 全树的生产切片）
├── bot/test_files.rs (147) 源码结构识别（两个扫源码的门禁共用）：测试专用文件按
│                        `#[cfg(test)] mod X;` 声明识别 + 生产切片剔除内联
│                        `#[cfg(test)]` 块。判据不看文件名也不看代码位置——
│                        位置启发式会把「测试块在前、生产代码在后」的文件整段漏扫
├── bot/services.rs (498) 受管长驻服务层（宿主托管的长驻进程：node MCP server / dev server / watcher）：
│                        **门面**——实现按面拆到下面六个子模块，这里只留类型 / 常量 / use /
│                        逐项转出（`crate::bot::services::X` 旧路径与旧可见性保持不变）
│                        登记表（AppState.services）+ 状态机（Starting/Running/Stopping/Exited/Failed）
│                        + 宿主直接 spawn（不继承 run_python 的 rlimit）+ stdout/stderr 落 O_APPEND 文件
│                        + 停止信号阶梯（SIGINT→100ms→SIGTERM→400ms→SIGKILL）+ ppid 树子孙回收
│                        （带 starttime 防 PID 复用）+ 资源观测（整棵进程树 RSS / CPU，
│                        只告警不杀）。与 py/runtime.rs 是两层：前者有界作业、
│                        连坐杀组；本层长驻、宿主知道它、能停它、退出时收干净
│                        + 服务告警进通知中心（资源告警 / 端口违规，条件消失自动撤收）
│   ├── bot/services/gate.rs (681)  端口/监听地址闸（P2-③）：判据 L1 默认只许 loopback
│   │                        （放开靠独立开关）/ L2 禁占宿主保留端口 / L3 禁特权端口；
│   │                        判定三态 Ok / Violated / **Unsupported**（Windows 没判≠没事）；
│   │                        **采集金丝雀**：API server 开着时宿主必在监听 API_PORT——
│   │                        采样自称成功却看不见它 = 采集失明（lsof 权限不足一类），
│   │                        与采集失败同路处理（不判/保留集不动）+ 转折审计
│   │                        service.listening_canary_failed；API 没开时无基准不判
│   │                        （不制造误报源）；
│   │                        违规记在**正交字段** last_violation（不复用状态机）+
│   │                        审计 service.port_violation + 面板红色徽章 + 通知中心一条；
│   │                        启动期加密采样（0/0.5/1/2/5/10s）+ 30s 巡检，发现即终止
│   ├── bot/services/logs.rs (193)  日志与输出上限面：服务日志目录 / append 写 /
│   │                        尾部读（字节与行两种口径）+ 截断到 OUTPUT_CAP_BYTES +
│   │                        每 30s 一轮的输出上限巡检
│   ├── bot/services/observe.rs (303) 资源观测面：合计口径判定（阈值 / 持续 / 去重）+
│   │                        采样一轮（整棵进程树 RSS / CPU）+ 告警落审计 + 系统通知
│   ├── bot/services/serialize.rs (114) 序列化面：服务条目 → JSON（给模型看）+
│   │                        受管服务全景快照（合计 RSS / 合计告警 / 本平台能否采样；
│   │                        采不到时给 null 而不是 0——「没判」不是「没占用」）
│   ├── bot/services/start.rs (517) 启动面：白名单构造委托 procs 共享（源码层不存在「变量 → 进程名」
│   │                        的路径）+ 登记表占位（查与占在同一把锁里完成）+
│   │                        就绪等待（stdout 匹配正则 / 无 pattern 时的短存活确认）+
│   │                        就绪失败归因（端口违规 > 非法正则 > 进程自己退 > 等超时；
│   │                        退出码取**停止前**的快照——停了之后读到的都是我们 kill 的那个）
│   ├── bot/services/stop.rs (257) 停止面：降级信号阶梯（SIGINT → SIGTERM → SIGKILL）+
│   │                        脱离进程组的子孙回收（带 starttime 防 PID 复用）+
│   │                        退出确认（停不掉就报失败并把状态放回原样，不写 Exited——
│   │                        写了等于把它从退出清理里摘掉，而它还在跑）
│   ├── bot/services/watchdog.rs (298)  服务层「宿主死了服务也得死」看门狗：
│   │                            unix 用管道 EOF（宿主一死 → 写端关闭 → 助手 TERM 服务整组）；
│   │                            Windows 复用 py/runtime.rs 的 Job Object（KILL_ON_JOB_CLOSE）
│   ├── bot/services/tests.rs (62)    服务层单测的**门面**：按主题拆到下面七个测试子文件，
│   │                        这里只留共用辅助（找一个能长驻的启动器）与 mod 声明
│   ├── bot/services/tests/adjudicate.rs (168) 就绪失败的归因（先判后停）：退出码取停止前的快照、
│   │                        端口违规文案压过超时、非法 readyPattern 不报成超时、
│   │                        审计行分得清「我们杀的」与「它自己退的」
│   ├── bot/services/tests/canary.rs (293) 采集金丝雀：采样自称成功却看不见宿主必在监听的端口
│   │                        = 采集失明；盲 / 空的区分、转折审计、巡检先过金丝雀再进判定
│   ├── bot/services/tests/integration.rs (406) 集成用例：真起一个受管服务、真停它、
│   │                        setsid 逃逸子孙回收、不继承 run_python 的 rlimit
│   ├── bot/services/tests/logs.rs (72) 日志截断：截断后保尾、低于上限不动、
│   │                        append 续写不留空洞
│   ├── bot/services/tests/observe.rs (385) 资源观测：合计口径判定（阈值 / 持续 / 去重）+
│   │                        采样一轮、告警落审计与通知中心、采不到 ≠ 没占用
│   ├── bot/services/tests/port_gate.rs (173) 端口 / 监听地址闸：flag 解析、loopback 判定、
│   │                        L1-L3 判据、动态保留集
│   └── bot/services/tests/state.rs (113) 启动白名单与状态机：白名单逐臂构造 +
│   │                        只有活着的状态算占名额
├── bot/config/          BotConfig/ApiProvider/PermMode/KeySlot（bot-config.json，key 走系统 keyring）；
│   ├── bot/config/mod.rs  模块声明
│   ├── bot/config/schema.rs        bot-config.json schemaVersion 迁移 + 双协议派生
│   │                               （derive_legacy_fields_from_active / active_model_entry
│   │                               / effective_inference 条目级推理参数解析）+ resolve_max_tokens
│   ├── bot/config/types.rs  ApiProvider / PermMode / KeySlot
│   ├── bot/config/io.rs    配置读写 + 默认值 + read_memory_control（U15 记忆开关轻量读取）
│   ├── keyring.rs        API key 走系统 keyring
│   ├── bot/config/commands.rs (743)  bot_get_config / bot_set_config
│   ├── bot/config/commands/sanitize.rs (188)  配置落盘清洗 / 保留字段回填 / 厂商验证失效 / 参数钳制
│   ├── bot/config/commands/preserve_tests.rs (201)  保存回填与厂商校验失效单测
│   ├── bot/config/commands/test_connection_tests.rs (20)  连接测试结果序列化单测
│   ├── bot/config/commands/boot_keychain_off_main_thread_tests.rs (69)  钥匙串读离主线程源码守卫
│   ├── bot/config/commands/tool_rule_sanitize_tests.rs (34)  tool_rules 清洗单测
│   ├── bot/config/commands/no_auth_vendors_tests.rs (105)  免鉴权厂商与 UI 信任应用清洗单测
│   ├── bot/config/commands/perm_mode_tests.rs (105)  授权档归一与 Agent 参数钳制单测
│   ├── bot/config/commands/active_switch_audit_tests.rs (107)  主动模型切换审计字段与跨协议切换回归单测
│   ├── bot/reasoning.rs  推理强度线上参数映射（RE-1）：EffortLevel 档位 →
│   │                     按模型族/协议的 ReasoningWire（OpenAI effort/GLM thinking/
│   │                     Anthropic budget），resolve 装配 + describe 审计展示
│   └── audit.rs         audit_log
├── bot/tools.rs (104)      工具实现门面：27 个 tool_* 逐项转出（crate::bot::tools::X 旧路径 1:1 保持）
│   ├── bot/tools/task.rs (1238)   任务面：查询族（view/过滤/渲染/query）+ 管理族（增删改/子任务/绑文件）
│   ├── bot/tools/doc.rs (901)     文档面：提取文档 / Word·Excel·PPT·PDF 生成 / 联网搜索 / 抓页 / 自由 Python
│   ├── bot/tools/service.rs (270) 受管服务面：start/stop/list 长驻进程 + 集成测试钩子
│   ├── bot/tools/common.rs (154)  公共杂项面：时间工具 / files 参数解析与安全校验 / 审计补充 kv / 改库广播
│   ├── bot/tools/handoff.rs (538) 语音转交面：hand_off_to_chat（仅语音档；用户确认 + 每轮 1 次上限；新建聊天会话并后台起聊天回合）
│   ├── bot/tools/trace.rs (246)    凭证召回面：按 tool_call_id/span_id/trace_id 调回历史工具结果（只读、零新表）
│   ├── bot/tools/trace_detail_tests.rs  凭证回显上限跟存档字节上限对齐 + 字符边界截断单测
│   ├── bot/tools/http.rs (669)     专用 HTTP 工具面：http_request（方法/请求体/自定义头/下载落产物目录；
│   │                                目的地闸每跳都判、凭据引用真值不过模型、args_preview 裁 method+host）
│   ├── bot/tools/plan.rs (164)      计划面：update_plan 整表替换写会话内计划状态 + 广播 bot-plan 事件
│   ├── bot/tools/task_files_arg_tests.rs (241)     files 参数解析与安全校验单测
│   ├── bot/tools/query_tasks_tests.rs (153)        查询族纯函数单测
│   ├── bot/tools/n3_toolpolish_tests.rs (108)       N3 工具升级纯函数单测
│   ├── bot/tools/tool_extract_document_tests.rs (64) 文档提取输出格式化单测
│   ├── bot/tools/tool_web_search_arg_tests.rs (45) 搜索 count 钳制单测
│   ├── bot/tools/sync_syscall_off_runtime_tests.rs (98) 同步 syscall 不得裸跑的源码守卫
│   ├── bot/tools/tool_due_format_tests.rs (35)      due 参数闸单测
│   ├── bot/tools/edit_task_plan_tests.rs (281)   edit_task 排期（planStart/planEnd）读写纯函数单测
│   ├── bot/tools/phase4_facts_tests.rs (24)         时间/事实类单测
│   ├── bot/tools/trace_tests.rs (251)             凭证召回工具单测（查回一致/查不到/只读无副作用）
│   ├── bot/tools/tool_run_python_tests.rs (89)   run_python 代码来源 / 退出码判定纯函数单测
│   ├── bot/tools/background_dialog_tests.rs (24)    后台执行不得弹框的源码守卫
├── bot/plan_state.rs (309)  Agent 计划状态（会话内 transient）：update_plan 的参数校验与状态存取
│                        （整表替换、三态 pending/in_progress/completed、至多一条 in_progress）→
│                        进程内会话表 → bot-plan 事件；bot_plan_state 命令给面板取当前快照
├── bot/effects.rs       统一持久化副作用队列的派发器（表见 db/effects.rs）：单 tokio 任务
│                        轮询 effect_queue，per-kind 并发槽 + 指数退避 + 超限停投递并审计；
│                        收尾 CAS（kind+key+seq+generation）成功删行；入队方 commit 后 kick 唤醒。
│                        kind 三种：notify（8 处系统通知）/ subagent_finalize（终态落库，
│                        runner 具化 Wry 故派发器链路具化）/ subagent_dispatch（runner 补派，
│                        僵尸清扫对派发待办在队列的 queued 行豁免）
├── bot/stream_log.rs (637) 会话级流式事件的统一出口 emit_recorded：**盖信封**（载荷顶层的
│                        sessionId 由本函数统一注入，调用方不许自带同名键——盖章权分散到
│                        各发射点时漏一处就静默丢事件）→ 分配序号（会话内跨轮次连续，
│                        客户端据此去重）→ 写会话回放缓冲（2 万条 / 8MB 双上限，
│                        收尾后保留 120s 惰性清扫，游标老于窗口如实报 truncated）
│                        → 广播；在途登记 begin/finish 挂在模型循环装配层（core 返回即回合结束）；
│                        客户端不在场时靠 bot_inflight_list / bot_stream_replay 按 seq 补齐
├── bot_anthropic.rs     Anthropic 协议适配（纯函数）：OpenAI ↔ /v1/messages 双向转换、auth 头、prompt caching
├── bot_anthropic/tests.rs  协议转换单测（body 构造 / 工具槽位映射 / 思考块 / SSE 事件解析）
├── bot_plan.rs          PREVR 动态规划：复杂任务先生成计划注入 prompt，失败 Replan（≤2 次）
├── bot_scheduler.rs (55)   定时任务卡调度门面（mod 声明 + 导出）；实现拆在 bot_scheduler/ 子模块：
│                        SchedGuard 防重入；完成发系统通知；
│                        机器人总开关关着时到点的作业判 Held（不派发、水位不推进，
│                        恢复后仍在补跑窗口内）——否则每 30s 空转一轮、每天几千条跳过审计；
│                        程序型作业（kind=app）不调用大模型，不受总开关约束，走 app_job.rs
├── bot_scheduler/app_job.rs (354)    程序型定时作业执行：到点直接跑程序（不建卡不调模型），
│                        与内容型共用收尾（历史留档 / 失败重试 / 自动暂停 / 一次性消费）
├── bot_scheduler/schedule_time.rs (302)  触发时刻计算与到点判定（格式解析 / DST 解析 / occurrence / classify_due / SchedGuard）
├── bot_scheduler/job_run.rs (791)    作业执行与收尾（通知 / 建卡执行 / finalize_job_run / 并发闸与重试 / 单轮扫描）
├── bot_scheduler/commands.rs (386)   预演闸与排期窗口 + 立即执行 / 启动调度 / 列表 / 暂停恢复命令
├── bot_scheduler/sched_tests.rs        调度主逻辑单测（occurrence / 触发 / 作业执行 / 收尾）
├── bot_scheduler/sched_guard_tests.rs   SchedGuard 防重入单测
├── bot_scheduler/plan_window_tests.rs   计划窗口单测
├── bot_scheduler/preview_gate_tests.rs  预演档闸单测（闸只拦到点触发，手动「立即执行」不拦）
├── bot_reminders.rs (621) 机器人提醒 schedule_reminder/list_reminders/cancel_reminder：
│                        到点发系统通知（只说话，不建卡不执行内容）；when 支持绝对时间 /
│                        今天 HH:MM / 相对 +30m；repeat none/daily/weekly/monthly；
│                        定时串与触发点计算复用 bot_scheduler（occurrence_after），
│                        存储与触发路径独立（reminders 表）；与作业同一个 30s tick
├── due_notify.rs        任务卡截止系统通知：30s 扫描活跃任务（仿 bot_scheduler），截止前 1h 一条、
│                        截止时刻一条（超 24h 老任务不补发，防升级/重启后轰炸）；通知失败只记日志
├── bot_slash.rs (1494) + bot_slash/confirm_meta.rs (264)
│                        StopGuard/StopRegistry（/stop 按执行实例隔离；注册表已迁 app_state::AppState，
│                        见 §2.1）、危险操作确认（分级 / 触发原因 /「始终信任此应用」写入：普通会话由主窗口
│                        ConfirmMap 呈现，语音会话只由语音浮窗 `vc-pill` 确认卡呈现并直接应答，宿主可见性
│                        分别查 `main` / `vc-pill`；confirm_meta 另放脱敏详情、等待应答与在途确认按宿主分流）、
│                        机器人总开关
├── exec_steps.rs        任务卡逐步执行模式：多子任务逐个做、用户确认「继续/重做/停」
├── bot/subagent_digest.rs (609) 子 agent 摘要与验收判据：build_subagent_digest / subagent_digest_block（父会话注入段）
│                        / mark_digested（已消化记账）+ 机器判据（file_exists / file_nonempty
│                        走服务端核验，不与模型自报的 met 混算）+ 父会话回报门控
├── bot/subagent_repair.rs (1011) 收尾 JSON 的本地修复与结果判定：结构化输出三段修复的第二段（尾逗号 / 截断闭合，
│                        零 token 零延迟）+ parse_final_json + classify_outcome + 熔断出口恢复链
│                        recover_fused_exit（剥标记 → 盘上 verdict → 强制交卷轮 → 原会话续跑一次）
├── bot/subagent_runner.rs (1337) + bot/subagent_runner/reporting.rs (319) 子 agent 执行体：run_subagent（建会话 → 工具循环 → 收尾落库）+ 取消 watcher
│                        + panic 隔离 + 任务包装渲染
├── bot/subagent_spawn.rs (453) 子 agent 派发：入参校验 / 建行 / 并发闸 SubagentGate（per-session 2 /
│                        global 3，闸满排队）
├── bot/subagent_tools.rs (619) 子 agent 的五个 LLM 工具：tool_spawn_subagent / tool_check_subagent /
│                        tool_cancel_subagent / tool_write_artifact_file / tool_read_own_card
├── bot_orchestrator.rs (757) 子 Agent 编排器门面（方案 B，SUBA 设计 2026-09-27）：类型与生命周期
│                        核心 + 子模块 re-export；受管子 agent 的
│                        spawn/check/cancel 生命周期状态机 + 无任务卡（子 agent 不再建卡，行上
│                        只存 parent_session_id 指向派发会话，遗留可空 task_id 不再写入）+ acceptance
│                        落行上 acceptance_json；与 bot_execute_task（单发子 agent）入口/存储/事件
│                        各自独立；LLM 工具暴露/runner（SUBA-2）与停滞超时/并发排队（SUBA-3）
│                        按设计 §11 分批接入；
│                        **收尾契约**（2026-10-23；预算钳制入口已随子 agent 预算退役）：收尾 JSON 三段修复
│                        （本地修复 + 补答一次）+ digest 补渲染（残留产出 / 机检未过项）+
│                        机器可判定条目的派发期形状校验
│                        采样接线（run_task_in_chat 闭包喂 maybe_record_trace）
│   └── orchestrator_tests/  编排器测试模块（门面只留生产码，测试按职责拆三份）
│       ├── orchestrator_tests.rs (114) 共享夹具：orch_prod_src（源码全景）/ test_conn /
│       │                          parent_card / fake_state / digest_row / req / OK_RESULT
│       ├── orchestrator_tests/lifecycle.rs (714) 生命周期与接线守卫：panic 隔离 / 收尾事件唤醒 /
│       │                          wait 策略 / 摘要注入位置
│       ├── orchestrator_tests/outcome.rs (640) 收尾契约与摘要：机器判据 / digest 幂等 / 汇报轮顺序 /
│       │                          包装渲染
│       └── orchestrator_tests/spawn.rs (1257) 派发与并发闸：建行 / 幂等 / 队列位次
├── bot_artifacts.rs     产物登记：link_file_to_task → 收尾按 TaskExecOrigin 分流 →
│                        落「通知中心」artifact_bind 消息（原 artifact-batch-ready 挂件弹窗已下线）→
│                        通知页勾选 → confirm_artifact_batch 落库 + notif_resolve_artifact 回写
├── notifications.rs (1027) Agent 通知中心：notifications 表持久化消息（INSERT OR IGNORE 幂等，
│                        memory_proposal / artifact_bind / task_question 三类决策事件 +
│                        service_alert 一类服务告警——只告知不决策，条件消失时按
│                        (serviceId, alertType, warning) 三元组自动撤收）+
│                        notifications_list/pending_count/resolve/clear_done 四命令 +
│                        notifications-changed 广播；双向同步（mem approve/reject、
│                        confirm_artifact_batch 尾部回写消息状态）
├── bot_ui.rs (1385) + bot_ui/tests.rs (812) + bot_ui/trust.rs (159)
│                        桌面 UI 自动化工具层（六件套 + 按键 / 滚动 / 批次执行 / agent 鼠标，
│                        共 10 件）：list_windows / activate_window /
│                        ui_inspect / ui_click / ui_type / wait_for_element /
│                        ui_key（白名单键名，回车=确认）/ ui_scroll（窗口中心滚动）/ ui_batch / ui_mouse。
│                        四道闸——独立总开关（ui::ui_enabled，默认关闭）/ 窗口级授权
│                        （动作必带 windowId 且窗口真实存在）/ 危险动作确认
│                        （发送、提交、支付、删除类点击前弹窗，60s 无响应默认拒绝；
│                        判不出的（无标题按钮）一律确认）/ 敏感控件禁打（密码、验证码类不代填）；
│                        闸门与实际动作之间还夹两道——窗口身份（pid+标题）比对，
│                        变了就不动；控件身份（NodeIdentity）比对，对不上就不动；
│                        确认通过后先把目标窗口置回前台，再走注入前的前台闸（确认弹窗
│                        挂在主窗口里，点「允许」会把前台抢走）；关键词匹配同一口径覆盖
│                        标题 / 角色 / 标识 / 描述 / 当前值（网页静态文字文案在值里）；
│                        注入全程持全局互斥；每次动作留审计 +
│                        动作前后各一张截图（落 AI_Gen_Files）；语音会话动作后另给树差分 +
│                        settle 终帧截图（内存直传、按字节上限缩宽、每轮上限 4 张）；
│                        信任匹配在 bot_ui/trust.rs（应用名 / 应用标识精确匹配 + 设置页候选
│                        ui_trusted_app_candidates）；确认分级在 vc/policy.rs + bot_slash/confirm_meta.rs
├── bot_ui/mouse.rs (1252) + bot_ui/mouse_tests.rs (859) ui_mouse 坐标级 agent 鼠标：move / click / drag / scroll；窗口内命中无标签容器时按控件树解析到具体可交互叶子（用于不可逆判定与成功文案）
│                        参数校验与四道闸复用（窗口 / 前台 fail-closed / 确认 / 遮蔽名单）+ 确认策略分档：
│                        普通会话按应用级白名单（整屏一律 screen_target 确认）；语音会话默认只留不可逆与
│                        未信任应用确认（move 一律免确认，click / drag / scroll 可信应用免确认、未信任确认，
│                        click 命中不可逆词表优先 irreversible_action，无标题控件不再单独确认；整屏按命中
│                        应用 app_name_is_trusted 判定，未信任可用「始终信任此应用」，命中未知 fail-closed
│                        screen_target；drag 起终点均命中且可信才免确认）；语音设置 mouseAutoApprove 开启后
│                        语音会话内全部手势免确认）+ 确认后计改动预算与动作反馈（click / drag 计预算留前后
│                        截图，scroll 不计预算留树差分反馈，move 不计预算零截图）+ 注入锁内实时窗口/整屏
│                        矩形换算起终点 + 坐标鼠标事件执行与光标浮层状态驱动（click/right-click/middle-click/
│                        scroll-up/scroll-down/drag-start/drag/drag-end）+ 整屏坐标模式（不传 windowId / 空 /
│                        "screen"：整屏 0-1000 归一化、不要求前台，系统级命中按命中应用过遮蔽名单、
│                        命中自身 pid 拒绝、命中读取失败时按落点是否在本进程普通层级窗口内区分自身窗口拒绝与读取失败、锁内按命中签名复核后再注入）
├── bot_ui/batch.rs (1132) ui_batch 批次执行器：全量预检（缺参 / 超 12 步 / 未知动作 / 换行 /
│                        非白名单键 / 非法 button / count / scroll 参数任一即整批拒绝、零执行零步骤事件）→ 按顺序逐步调用单工具
│                        （每步仍逐道过总开关 / 窗口 / 确认 / 前台 / 敏感控件 / 语音预算闸；
│                        不是并发——注入持全局互斥）→ 首错或被拒即停、余步标 skipped；
│                        每步广播 bot-ui-step（running/ok/warn/failed/denied/skipped），
│                        批内步骤关闭逐步反馈，整批结束对最后成功步骤窗口附一次树差分 +
│                        settle 终帧内存截图（模型能看图且本轮额度未用尽时）；整屏坐标步骤
│                        只允许 ui_mouse（不写 windowId，最后成功步骤为整屏时跳过终帧反馈）
├── ui/                 桌面 UI 自动化跨平台层（数据模型 + 总开关 + 平台分发）
│   ├── ui/mod.rs (1418) UiWindow / UiNode / NodeIdentity 数据模型 + 键名白名单（UiKey /
│   │                 parse_ui_key，不接受任意组合键）+ 总开关（ui_get_enabled /
│   │                 ui_set_enabled：flag 内容必须与系统凭据存储里的随机令牌对得上才算开启，
│   │                 unix 建即 0600；切换写 ui_automation_toggle、启动自检写
│   │                 ui_automation_flag_rejected 审计）+ 本进程前台判定（own_window_is_foreground）+
│   │                 平台分发（list_windows / activate_window / inspect_tree / press_node /
│   │                 focus_node / type_text / send_key / scroll_window）+ 前台窗口判定（window_is_foreground）+
│   │                 自操作拦截（不列自己的窗口、不许操作自己的窗口）
│   ├── ui/mouse.rs (715) agent 鼠标跨平台原语与坐标换算：UiRect / 手势解析 /
│   │                 按键白名单（UiMouseButton left/right/middle）+ 归一化 0-1000 坐标校验与
│   │                 实时窗口矩形换算屏幕坐标 / ease_path 缓动路径 + 平台分发（window_frame /
│   │                 hit_test / cursor_position / move_cursor_to / press_button_at /
│   │                 release_button_at / drag_button_to / scroll_at / primary_screen_frame /
│   │                 screen_hit_test，ScreenHit 带命中节点 / pid / 应用名）；两平台后端均提供
│   │                 窗口矩形、落点命中与 CGEvent / SendInput 任意键鼠标事件与定点滚轮；
│   │                 macOS 整屏命中走 AXUIElementCopyElementAtPosition（NoValue → None，
│   │                 其它错误 fail-closed；读取失败时以 CGWindowList 判落点是否本应用普通
│   │                 层级窗口 point_in_own_window，供自身窗口拒绝分类）
│   ├── ui/macos.rs (1456) macOS 后端：AX 读 UI 树（AXWindows / AXChildren / AXPress，
│   │                 AXValue 取坐标）+ CGEvent 注入（Unicode 键盘事件 / kVK 键码键 /
│   │                 Cmd 组合键 / 窗口中心滚轮（先移动指针并等待系统路由落定再发滚轮））；Chromium 系应用读树前按需置
│   │                 AXEnhancedUserInterface 并等 AXWebArea 出现；AXPress 不支持
│   │                 （ActionUnsupported）的控件退回坐标兜底点击（要求窗口在前台、
│   │                 落点在窗口范围内）；activate 不生效时回退 AXFrontmost + AXRaise
│   │                 并复核 window_is_foreground；
│   │                 需本进程获「辅助功能」权限（AXIsProcessTrusted）；
│   │                 前台窗口按 NSWorkspace 实测（不恒为 false）；
│   │                 node_from_element 抽给系统级整屏命中复用
│   └── ui/windows.rs (900) Windows 后端：UIAutomation 读控件树（Invoke 模式优先，
│                     无 Invoke 才退回坐标点击）+ SendInput 注输入（Unicode / VK 键码 /
│                     Ctrl 组合键 / MOUSEEVENTF_WHEEL 滚轮）；
│                     控件值读 UIA ValuePattern（密码框不读，避免读出明文）；
│                     主屏矩形取虚拟桌面（SM_XVIRTUALSCREEN 等）+ 整屏命中走
│                     ElementFromPoint（按 pid 归属应用名）；
│                     COM 生命周期同线程成对（CoInitializeEx / CoUninitialize）
├── vc/                 语音操控（会话登记 + 确认策略内核；音频内核按 VOICE-INPUT 方案另批落地）
│   ├── vc/config.rs (239) 功能开关（vc-enabled.flag，0600；vc_get/set_enabled 命令 +
│   │                 开启先注册 PTT 再落 flag / 关闭先删 flag 再注销的热键事务 +
│   │                 vc.enable_toggle 审计 + 桌面浮窗 pill::sync 同步——胶囊即时显隐）
│   ├── vc/mod.rs (452) 语音会话进程级登记（VC_SESSIONS：register / unregister /
│   │                 is_vc_session）+ 改动类动作预算（reset / consume，
│   │                 VC_MAX_MUTATING_ACTIONS，确认过了才计）+ 动作后截图每轮预算
│   │                 （action_shot_available / consume_action_shot，VC_MAX_ACTION_SHOTS_PER_TURN）
│   │                 + 转交每轮预算（handoff_available / consume_handoff，
│   │                 VC_MAX_HANDOFFS_PER_TURN；重置与注销同时清账）+ 最小只读诊断命令
│   │                 vc_diagnostics_get（VcDiagnostics：开关/UI 总开关/模型/麦克风/热键/免提
│   │                 状态 + 最近延迟，不读屏不写库）
│   ├── vc/policy.rs (384) 纯函数：不可逆动作词表（中文子串 + 英文整词）、回车判定、
│   │                 语音会话确认口径（白名单之下，可信应用里的不可逆动作仍确认）
│   ├── vc/scope.rs (169) 语音会话工具范围（纯函数）：桌面组 + ask_user / time / activate_tools / hand_off_to_chat
│   │                 + 内置 Playwright 浏览器工具白名单（mcp_tool_allowed_in_vc）
│   ├── vc/context.rs (1410) 屏幕上下文装配：前台窗口控件树 → ui_inspect 同款行文本
│   │                 （容器裁剪 + 150 行 / 6000 字符显式截断）+ 前台窗口截图（内存、缩放）
│   │                 + 树语义差分与 settle 终帧双给（内存直传、单张 ≤VC_SHOT_MAX_BYTES、
│   │                 超限逐级缩宽最低 480）+ 截图与上下文文本的内存槽（stage/take/discard，
│   │                 读后即焚）+ format_screen_context（含 ui_batch 批处理指引）+
│   │                 无外部前台窗口时返回 Skipped（own_window / no_foreground）并给 format_skipped_context
│   │                 （指引 list_windows/activate_window、打开应用用 open_app、桌面 / 菜单栏 / Dock 目标先 screenshot 再用 ui_mouse 整屏坐标、open_url）
│   │                 + 语音起点上下文预取（句级单槽 / 回合槽、单句单飞、只缓存 Ready、30s TTL、
│   │                 消费前重读遮蔽名单并复检窗口身份与 ≤5s 年龄、在途最多等 400ms 回落 assemble）
│   ├── vc/blocklist.rs (343) 遮蔽名单：名单内应用在前台时不开麦克风、不读树不截图
│   │                 （voice-blocklist.json；vc_blocklist_get / vc_blocklist_set）；
│   │                 整屏截图按「任一可见窗口命中」拒绝（含非前台窗口）
│   ├── vc/trace_shots.rs (224) 动作留痕截图（AI_Gen_Files/wm-ui-*.png，含旧 settle 文件）占用统计与一键清除
│   │                 （vc_trace_shots_info / vc_trace_shots_clear；wm-screen-*.png 同纳清理）
│   ├── vc/fastpath.rs (977) 语音回合本地命令快车道：整句匹配切窗口（切换到/切到/回到/激活/聚焦…）
│   │                 与滚动（上/下滚可选行数与单位，中文数字，默认 5 行 / 一页 20 行 / 上限 30 行）→
│   │                 对应工具规则 deny/ask 回落模型 → 解析窗口目标（应用/标题精确 > 应用包含 >
│   │                 标题包含，平票仅唯一前台可破局）→ 经 execute_tool_fast_path 走完整 dispatch
│   │                 （钩子/规则/tool.call/return/trace，feedback=false，调用边界持 D-9 工具活动守卫）
│   │                 直接执行（不读屏不截图、不调模型）→ 落行与广播事件同正常回合同序、审计 vc.fast_path；
│   │                 停止发生在落行后输出「⏹ 已停止/stopped」；命中即丢弃该回合预取；命中后按转录首行
│   │                 改语音会话自动标题；未命中/枚举失败/窗口歧义返回 None 零副作用回落模型 +
│   │                 normalize_transcript（pub(crate)）与本地停止词白名单 is_local_stop_phrase
│   ├── vc/override.rs (596) D-9 鼠标抢占：PreemptDetector 仅在已绑定在途语音回合、无工具执行
│   │                 （ToolActivityGuard）且无确认/提问等待（UserWaitGuard）时 250ms 轮询
│   │                 ui::mouse::cursor_position()，欧氏位移严格 >24px 触发一次：bot_stop_for_voice +
│   │                 vc-paused 发 vc-pill + vc.paused 审计 { turn, session, reason=mouse }；门控关闭
│   │                 重置基线并丢弃恢复后首帧；回合终态/关闭开关/免提退出停轮询线程并 join
│   ├── vc/latency.rs (793) 语音回合延迟埋点与最近延迟环形缓冲（≤10 条，重启清空）：仅内存记录
│   │                 句级/回合级时间戳与计数（不含转录文本/窗口标题/截图路径/界面内容）；
│   │                 每轮结束（完成/停止/失败/被丢弃）写 vc.latency 审计（turn/session/status/
│   │                 endpoint_to_final_ms/final_to_bind_ms/prefetch/prefetch_age_ms/context_ms/
│   │                 turn_total_ms/stop_to_terminal_ms/partial_first_ms/partial_count/
│   │                 model_first_ms/model_ms/first_tool_ms/llm_calls；模型段由 note_model_first/
│   │                 note_model_round/note_first_tool/note_llm_call 写入，首输出与首工具取首次，
│   │                 未绑定回落到终稿时刻，未知 turn 静默忽略）
│   ├── vc/model.rs (1391) 操控模型与视觉探针：voice_model_id 读写（vc_voice_model_get /
│   │                 vc_voice_model_set，配置写锁 + 条目校验 + 同值幂等；vc.voice_model_change）→
│   │                 内置双图 7/3 PNG 探针（vc_probe_model，OpenAI / Anthropic 图文请求、
│   │                 1024 tokens 预算、20s 超时、Anthropic 显式关闭思考且被 400 拒绝时
│   │                 回退重试一次、无正文错误带块类型与 stop_reason；拒绝词优先且要求
│   │                 按序答出 7、3、进程内按协议|URL|模型缓存、失败不缓存、手动 force
│   │                 重测成功才覆写缓存；vc.probe_model）→
│   │                 语音会话视觉降级判定 voice_vision_blocked 供截图工具与模型循环兜底 →
│   │                 decide_voice_shot 自动判定（不能看图/探针失败本轮不附截图并向末条用户消息
│   │                 追加〔视觉降级〕说明，广播 vc-vision-fallback 并审计 vc.vision_fallback；
│   │                 目标解析失败保持原行为）；会话级判定缓存 ensure_voice_shot_decision
│   │                 （动作后反馈复用，不重复探针/审计；注销会话时清理）
│   └── vc/runner.rs (687) 一轮语音指令 begin_vc_turn：前置检查（非空转录 / UI 总开关）→
│                     消费 turnId 预取（命中不调 assemble / 过期换窗名单拒绝回落 assemble）→
│                     登记语音会话 → 清零动作预算 → 暂存截图与上下文文本（无外部前台窗口跳过
│                     上下文并说明），审计 vc.prefetch；各分支把 prefetch 结论/年龄与上下文装配
│                     耗时记入 vc/latency 计时；Err 零副作用，guard Drop 注销会话、
│                     清两槽并清回合预取槽；vc_voice_session 独立语音会话（10 分钟空闲
│                     复用/轮换，session_kind='voice'，不进聊天列表；默认标题「语音操控」在
│                     首个非空行转录时改写，≤20 字；forget_voice_session(_slot) 供删除记录清槽）
├── voice/               语音内核（采集 → VAD → 识别 → 转录）
│   ├── voice/mod.rs (1475) 状态机 idle→recording→finalizing→idle + vc_press / vc_release /
│   │                 vc_cancel / vc_state / vc_session_state / vc_handsfree_start /
│   │                 vc_handsfree_stop 命令 + vc-state / vc-transcript-ready（{turnId,text}）
│   │                 事件；按下时把浮窗锚定到鼠标屏；PTT 事件串行队列（重复按下幂等）；
│   │                 在途语音回合登记（同热键按下停止；后端 bind_tracked_turn 与
│   │                 vc_turn_bind/end 双绑定；stop_when_bound 标记绑定即停；Condvar
│   │                 唤醒待发工作线程；绑定后启动 D-9 鼠标抢占轮询，终态/守卫 Drop/关闭开关/
│   │                 丢弃回合停轮询）+ 20Hz 电平广播 vc-level；录音期接入流式聆听
│   │                 worker，临时字只经 emit_partial 发 vc-pill 的 vc-partial（当前句
│   │                 单槽守卫，不落库/审计，记延迟 partial 计数），终稿经全局 ASR 队列串行识别；
│   │                 PTT 终稿先判本地停止词（已绑定在途或开口打断语境整句命中即停、不建 turnId），
│   │                 再做 SpeechStart 起点计时/屏幕上下文预取、终稿迁入 turnId 槽、延迟计时
│   │                 （begin_turn / mark_endpoint / mark_final / finish_turn）与取消/失败/收尾清槽；
│   │                 免提会话入口（capture_gate 与 press_sync 同源前置、热键免提分支停轮
│   │                 退出、取消只丢当前句），退出清理首步 stop_handsfree_for_exit；
│   │                 待答语音提问（ask 模块）：在途回合挂待答提问且无待确认卡时按下转录音
│   │                 并置作答意图，终稿在停止词之后接 resolve_voice_ask（作答/保留/丢弃）
│   ├── voice/test_hooks.rs (97) 测试专用钩子：假录音会话安装/清理、在途回合快照与登记、跨模块测试串行锁、停止路径采集锁探针、收口超时覆写
│   ├── voice/ask.rs (533) 语音作答提问卡内核：登记表（仅 active_voice_turn 有值时登记，
│   │                 守卫 Drop 按 qid 幂等注销）/ 作答意图 arm（90s TTL）/ 解析
│   │                 parse_voice_ask_reply（假设→字母→序号→原文→Unclear）/
│   │                 resolve_voice_ask 四态与 vc.ask_voice 审计（只记结构字段）/
│   │                 提交走 ask_engine::reply_task_question 或 elicit_respond
│   ├── voice/ask_tests.rs (771) 语音作答解析全表 / 登记资格 / 四态 / 审计脱敏 / PTT 接线守卫单测（独立测试子模块）
│   ├── voice/session.rs (1090) 免提会话状态（active/generation/cancel_epoch/last_voice_at/
│   │                 speech_active/finals_in_flight/单槽 PendingTranscript/barge_stops（utterance → 被打断旧回合））；
│   │                 capture_gate 同源前置（开关/UI 总开关/模型/权限/遮蔽名单 fail-closed）；
│   │                 30s 静置看门狗（250ms tick、每 4 tick 健康复检、忙则续期）与超长截断
│   │                 提示（vc.utterance_truncated）；开口打断（3 帧 BargeIn 确认、已绑定
│   │                 立即 bot_stop_for_voice、未绑定 stop_when_bound、vc.barge_in 审计与
│   │                 vc-barge-in 发 vc-pill）；新终稿旧轮未清空时单槽待发 latest-wins
│   │                 与 10s 超时 turn_pending 错误卡（vc.barge_in_dropped）；本地停止词
│   │                 try_local_stop_word（停止词语境 = 已绑定在途回合或开口打断 barge_stops
│   │                 归因旧回合；整句命中白名单 停/停下/停止/取消/算了/别动了 → 旧回合仍
│   │                 绑定则 bot_stop_for_voice + vc-stop-requested，审计 vc.stop_word，不建新回合）；
│   │                 延迟埋点（终稿/丢弃句/停止）；停止/退出/取消清理
│   │                 （含停 D-9 轮询）与 vc-session 广播（vc.handsfree_start/stop 审计）；
│   │                 待答语音提问：on_barge_in 挂待答提问只置作答意图早退（不打断、不发
│   │                 vc.barge_in），complete_final 在停止词后接 resolve_voice_ask
│   │                 （作答/失效清 barge_stops 丢弃，Unclear 强制打断后照旧派发新指令）
│   ├── voice/session_tests.rs (872) 免提会话 / 开口打断 / 本地停止词与延迟埋点 / 待答语音提问免提接线单测（独立测试子模块）
│   ├── voice/tests.rs (1400) 状态机 / 命令 / 事件 / 在途回合 / 临时字单出口与识别串行 / 预取生命周期 / 免提生命周期与语音确认 / 停止锁序与取消单终态 / 收口超时分离 / 本地停止词拦截 / 待答语音提问接线守卫 / 延迟接线等单测（独立测试子模块）
│   ├── voice/hotkey.rs (938) 按住说话两键热键：平台默认（macOS ⌃V / Windows Ctrl+Q）与预设、
│   │                 校验（W/N/T 单源冲突、系统保留键）、vc-settings.json 持久化（含
│   │                 autoCollapse 自动收起与 mouseAutoApprove 鼠标操作免确认开关）、事务式注册/切换/回滚、
│   │                 vc_hotkey_get / vc_hotkey_set / vc_auto_collapse_get / vc_auto_collapse_set /
│   │                 vc_mouse_auto_approve_get / vc_mouse_auto_approve_set +
│   │                 vc.hotkey_change / vc.auto_collapse_change / vc.mouse_auto_approve_change 审计
│   ├── voice/hotkey_tests.rs (524) 热键注册 / 校验 / 持久化 / 回滚单测（独立测试子模块）
│   ├── voice/permission.rs (249) 麦克风 TCC 授权：AVCaptureDevice 查询/请求 + 系统设置跳转
│   │                 （vc_mic_permission / vc_request_mic_permission / vc_open_mic_settings）
│   ├── voice/pill.rs (590) 桌面胶囊浮窗：透明置顶小窗随开关创建/销毁（vc-pill label），
│   │                 MAX 420×420；按锚定显示器工作区右下角定位（按下热键取鼠标所在屏，
│   │                 换屏强制重定位）；vc_pill_resize 收拢 + vc_pill_open_settings /
│   │                 vc_pill_open_main（带 sessionId 发 vc-open-record 打开语音页并定位该会话）；先隐藏完成原生改造再显示
│   ├── voice/pill_native.rs (308) 浮窗原生增强：macOS 改 NSPanel 子类（NonactivatingPanel +
│   │                 全屏附属 + 不抢键盘焦点 + SPI _setPreventsActivation 同步 WindowServer
│   │                 非激活标记）、Windows WS_EX_NOACTIVATE/TOOLWINDOW + TOPMOST；
│   │                 失败仅告警回退普通置顶浮窗
│   ├── voice/cursor.rs (369) agent 光标浮窗（vc-cursor label，入口 window=vc-cursor）：
│   │                 96×96 透明置顶（蓝色大号箭头 #2563eb + 白描边，热点偏移 30,28，Windows 按 DPI 缩放）、
│   │                 点击穿透、不抢焦点；首次动作按需创建后复用、动作结束后保持可见 3s
│   │                 （涟漪播完、idle 延迟到隐藏时广播）再隐藏不销毁（代次防新动作被旧定时器收掉）；macOS 设
│   │                 NSStatusWindowLevel + 全空间附属，Windows 加 NOACTIVATE/TOOLWINDOW；
│   │                 退出直接销毁；vc-cursor-visual 广播 active / click / right-click /
│   │                 middle-click / scroll-up / scroll-down / drag 状态
│   ├── voice/models.rs (538) 三模型实测 URL+sha256 + 按需下载 + 进度事件（就绪校验按文件戳缓存）
│   ├── voice/audio.rs (761) cpal 采集（建流在专属线程内，kill drop 即停）+ 16k 重采样 +
│   │                 固定 512 样本整帧重分块（跨回调余样留存）+ 独立原子槽实时电平峰值（不消费 PCM 帧）
│   ├── voice/vad.rs (153) Silero VAD 流式包装（512 窗 + 64 样本上下文 + 流式 score_chunk；
│   │                 逐块概率供 listen.rs 分段，无整段静音裁剪）
│   ├── voice/listen.rs (1159) 流式聆听内核：32ms 帧分段状态机（400ms 预录不截首字、
│   │                 2 帧起点 / 3 帧 barge、免提 700ms 静音断句 + 300ms 尾音、单句 30s 上限、
│   │                 PTT 松手手动收口）、独立采集线程轮询命令与 200ms 尾帧排空、免提取消
│   │                 当前句 DiscardCurrent、PartialScheduler（1200ms 起始 / 550ms 节拍）
│   ├── voice/asr_lane.rs (608) 全局单线程 ASR 队列：partial 单飞合并最新 + 12s 尾窗、
│   │                 PartialThrottle 降频/停用、final 丢弃排队 partial 并优先于在途后续执行、
│   │                 串行 finals 不报 busy；临时字只经回调发 vc-pill
│   ├── voice/asr.rs (1011) Kaldi 兼容 fbank + LFR + CMVN + 四输入 ONNX 推理 + CTC 解码（切片 2）
│   ├── voice/tts/mod.rs (968) 语音回复（本地朗读）：voice-tts.json 持久化（含 engine 与 naturalVoice 档位）、音色过滤排序、
│   │                 tts_get_settings / tts_set_settings / tts_voices / tts_speak / tts_stop、
│   │                 自然档路由与失败回退说明（natural_fallback）、vc-tts-state 事件、
│   │                 录音前 stop_for_capture 与退出 shutdown、采集期门控与停止代数（9 单测）
│   ├── voice/tts/macos.rs (372) AVSpeechSynthesizer 后端：主线程调度、delegate 句数回收、音色枚举与语速映射
│   ├── voice/tts/windows.rs (556) SAPI 5 SpVoice 后端：独立 COM STA 线程排队、GetStatus 轮询、音色枚举与 LCID 区域转换
│   ├── voice/tts/moss/mod.rs (322) 自然音色档协调：模型状态/下载/删除、降级原因、
│   │                 tts_natural_status / tts_natural_voices / tts_natural_download / tts_natural_remove、
│   │                 停止代数与停播/卸载
│   ├── voice/tts/moss/model.rs (636) MOSS 8 文件清单（716,921,866 字节）与 sha256、ModelScope/hf-mirror
│   │                 逐份下载（.part 流式校验）、就绪校验缓存、tts-natural-progress 广播与删除
│   ├── voice/tts/moss/runtime.rs (1123) ort 推理链：prefill → fixed frame → decode_step → codec decode_full、
│   │                 内置 tokenizer（官方 nmt_nfkc Precompiled 归一化）、18 个内置音色选择（默认 Junhao）与校验、文本轻清洗（句末软标点改句号/逐块规范化）与 75 token 长句切分、RTF 预算与取消检查
│   ├── voice/tts/moss/worker.rs (168) 合成线程：懒加载与卸载模型、模型目录/音色变化时重载、失败/过慢降级回退
│   └── voice/tts/moss/player.rs (425) cpal 播放线程：设备格式转换/重采样、句级 idle 通知、
│                     空闲 3 秒释放设备与停播确认
├── bot_desktop.rs (1231) 电脑辅助 Tier1（N4，看 / 打开 / 把东西递到用户手上）：reveal_path
│                        （opener 定位，白名单闸）/ open_url（公网闸 ensure_public_http_url）/ open_app（系统显示名解析应用并打开，语音会话过遮蔽名单）/
│                        clipboard_write（官方 clipboard-manager v2）/ copy_file_to_clipboard
│                        （文件进系统剪贴板，读白名单闸，复用 platform::copy_file 的
│                        NSPasteboard / CF_HDROP）/ screenshot（遮蔽名单按任一可见窗口拒整屏；
│                        语音会话视觉降级拒绝并审计 vc.capture_skipped reason=vision_fallback；macOS screencapture -x /
│                        Windows PowerShell，落 AI_Gen_Files）；
│                        鼠标键盘注入不在本模块——见 bot_ui.rs / ui/（独立总开关）
├── bot_skills/recommend.rs 语义化技能推荐（N7-②）：技能描述 embed（bge-small-zh 复用
│                        memory/embed）+ 余弦排序截断 top5，embed 不可用降级全清单；
│                        只影响 SkillCatalog 呈现顺序，不接管 IntentRule 路由
├── ask_engine.rs        任务执行问答引擎：ask_user 工具（通知队列 wfq:{qid} + oneshot
│                        等待 + 假设兜底 + 预算扣减/回冲）+ ask_respond 应答命令；
│                        reply_task_question 同步提交内核（命令与语音作答共用）；
│                        engine_ask_user 发 bot-ask 前仅在途语音回合登记待答语音提问；
│                        原.workflow_questions，随画布退役中立化保留（手动执行任务卡共用）
│
│─ Bot 工具实现（被 bot.rs 分发调用）
├── bot_fs.rs (579)       路径白名单 + perm_mode(ask/yolo) 两档授权闸；
│                        per-tool 规则表（lookup_tool_rule / tool_rule_for）+ 读闸
│                        （resolve_with_perm / allowed_dirs）；子模块转出（旧路径 1:1 保持）
│   ├── bot_fs/edit.rs (672)      文件编辑面：写闸 + 三级匹配内核 + edit_file/write_file
│   │                             （N6，Aider 式三级匹配：精确→空白容错→reflection；
│   │                             写白名单≠读白名单：可写根=AI_Gen_Files+任务卡绑定文件夹+
│   │                             allowedDirs；白名单外 perm_mode 两分支/覆盖确认含 yolo）
│   ├── bot_fs/read.rs (780)      读取面：glob / 目录遍历 / 二进制判定 / inode 复核 +
│   │                             只读工具 read_text_file/grep_files/list_files
│   ├── bot_fs/receipt.rs (176)   文件变更凭证面：unified diff / sha256 / before 快照 / 回执
│   ├── bot_fs/tests.rs (912)     读写闸与编辑内核单测
│   ├── bot_fs/file_change_tests.rs (218) 变更凭证单测
│   ├── bot_fs/read_path_single_open_tests.rs (70) 读路径只开一次 fd 的源码守卫
│   └── bot_fs/tool_rule_tests.rs (108)      per-tool 规则表单测
├── bot_archive.rs (1058) + bot_archive/tests.rs   归档工具 unpack_archive/pack_archive：zip / tar / tar.gz 的解包与打包
│                        （纯 Rust：zip + tar + flate2，不依赖本机 Python）；压缩包是外部
│                        输入——条目名带 .. / 绝对路径 / 盘符 / 软链一律跳过并列出，单文件
│                        64MB、整包 256MB、条目 5000 条上限（超限报「疑似压缩炸弹」），放大比
│                        200:1 封顶；已存在的文件不覆盖（跳过并列出）；解包只认源在读白名单、
│                        落点在写白名单
├── bot_manage_file.rs (537) 文件复制/移动/删除 manage_file：copy 复制（源保留）/
│                        move 移动（同卷 rename、跨卷复制后源入回收站）/ delete 删除
│                        （进系统回收站，删前弹窗确认、60s 无响应默认拒）；源走读
│                        白名单、目标走写白名单；目标已存在一律不覆盖；目录树里的
│                        软链既不跟随也不复制
├── bot_web.rs + bot_web/search.rs + bot_web/html.rs + bot_web/fetch.rs
│                        联网工具：web_search（DeepSeek/Tavily/Brave 三选一可配，
│                        Bing/百度抓取兜底）+ fetch_url（HTML→文本、GBK、SSRF 防护、
│                        钉 IP；「DeepSeek 抓取」开关开启时优先走 DeepSeek Fetch）。
│                        **门面**——实现按面拆到三个子模块（search 搜索 / html 页面解析 /
│                        fetch 抓取与公网闸），门面只留类型 / 常量 / 共享工具 / 逐项转出
├── bot_web/destination.rs 目的地闸：产品自有出口 vs 用户目的地分层（allowed_domains
│                        白名单 + 白名单外按次弹窗、仅本会话生效、每跳都判）
├── bot_web/http.rs        专用 HTTP 工具内核（方法/请求体/自定义头/下载落产物目录；
│                        凭据引用真值不过模型、响应头凭据类只回名）
├── bot_web/tests.rs     联网单测（各搜索后端解析 / URL 闸 / 正文抽取）
├── bot_py.rs (47) + bot_py/tests.rs (957) + bot_py/tests_ops.rs (498) + bot_py/exiting_tests.rs + bot_py/platform_tests.rs
│                        Python 子进程执行：runtime/flags/py-enabled.flag 开关、独立临时目录、超时/内存/CPU 限额
│                        （rlimit / Job Object）、固定脚本模板（`py/scripts/*.py`：extract/make_docx/xlsx/
│                        pdf/pptx/harvest_proto/docx_revisions，Rust 侧 include_str! 载入）、
│                        自由脚本 run_python
│                        出网面（macOS seatbelt）：`py/seatbelt.rs` —— `(deny network*)` 前缀通配
│                        拒 socket 全家（outbound/inbound/bind）+ 自证探测 + fail-closed 无放行开关
├── env_probe.rs         本机运行环境探测（设置页「本机运行环境」卡的数据源，env_check 命令）：
│                        Python 包（18 个：办公文档族 + 数据/图表/抓取/模板）/
│                        Node 全局包（3 个：pptxgenjs 是内置技能依赖，mermaid-cli /
│                        agent-canvas 是 Python 组覆盖不到的图表能力）/
│                        运行时与启动器（16 个，含 MCP stdio 启动器白名单全量 +
│                        dotnet/git/libreoffice）。
│                        **find_spec 只找不执行**——import 一遍 pandas/matplotlib 就是
│                        秒级，18 个包串起来会撞穿 3s 探针超时，超时被杀的探针输出为空，
│                        面板会把「装了」全报成「缺」；命令定位走 PATH + 平台前缀
│                        （macOS brew 前缀、Windows 的 .cmd）
│                        **缺项安装指引也在这里出**（前端只渲染）：macOS 走 brew
│                        （formula / cask），Windows 走 winget——包 ID 取自官方
│                        manifest 仓库的 PackageIdentifier 字段（OpenJS.NodeJS.LTS
│                        不存在、Microsoft.DotNet.SDK 要带版本段）；pipx 不在 winget
│                        源里 → Windows 走官方文档的 pip 装法。平台知识只此一处
├── ocr.rs               ocr_image：macOS Vision / Windows PP-OCRv6 ONNX；纯本地不上网；
│                        输入有字节与像素上限（解码前只读文件头，解码炸弹面）
├── ort_env.rs (259)    ort 动态库预检：load-dynamic 的「缺 dll/缺依赖 → panic + 毒化全局
│                        Mutex」拦在触碰 ort 之前——真加载一次拿 Win32 错误码分类（126=
│                        缺 VC++ 运行库）+ 永久降级闸，记忆/OCR 两侧共用；非 Windows
│                        build 期链接恒过，catch_unwind 兜底两侧引擎加载
├── overflow.rs          工具大结果溢出存储：`data_dir/overflow/<日期>/<uuid>.txt` 转存 +
│                        回灌指针文案 + 保留期清扫（30 天，启动一次 + 每天一次）。
│                        配套 `bot_fs::allowed_dirs` 把本目录放进读白名单（模型靠它分页读回），
│                        回灌上限常量 TOOL_OUTPUT_BYTES（128KB 即硬顶，不可配）
├── bing.rs              必应每日一图（首页小部件数据源）：cn.bing.com 官方 API + 按日落
│                        `{data_dir}/runtime/bing/`（图片先 / 元数据后提交标记；保留 7 天，
│                        过期随拉取清理）；base64 data URL 单 IPC 返回（免配 asset 协议）；
│                        大图先查长度再流式读，边读边计数（超限即中止）
│─ 技能系统 bot_skills/（技能 = 数据目录 skills/<name>/SKILL.md，YAML frontmatter）
├── bot_skills/mod.rs            门面：全量 re-export 子模块
├── bot_skills/parse.rs + bot_skills/parse/tests.rs   SKILL.md frontmatter/正文解析 → SkillMeta（mode/intents/steps）；
│                                兼 frontmatter 写侧（enabled 键改写，与解析器同口径）
├── bot_skills/state.rs          SkillRun 运行实例 + 状态机
│                                （Loaded/Running/Paused/Finished/Failed/Terminated）、
│                                SKILL_RUNS 表（已迁 app_state::AppState，访问器需 AppHandle）
├── bot_skills/runtime.rs + bot_skills/runtime/tests.rs   生命周期：start_skill 预审/启动、暂停/确认/推进、skill_finish 收尾；
│                                暂停态也算超时（等确认等到超时的按失败收，
│                                否则同名技能被一直占着，别人起不来）
├── bot_skills/scheduler.rs + bot_skills/scheduler/tests.rs   DSL 步骤调度器 run_skill_scheduler + DslOutcome
│                                （Done/AwaitUser/FailedButRecoverable → LLM 兜底）
├── bot_skills/vars.rs           步骤变量替换（${stepN.field} / ${prev…} 嵌套路径）
├── bot_skills/manage.rs         技能安装/列表/删除/启停（enabled 落盘到生效副本的 SKILL.md），
│                                路由表重建触发点
├── bot_skills/manage/create.rs  create_skill 链路：准入核（description 必填 / 危险词 /
│                                intents 宽度闸）+ 落盘（整文件集提交 + 失败清理）+ 工具口
├── bot_skills/manage/tests.rs   技能管理单测（扫描去重 / 导入准入 / 会话档路由钉死 / 路由宽度闸）
├── bot_skills/remote.rs         远程技能源：install_skill（GitHub 仓库 / 腾讯 SkillHub / zip 直链 →
│                                下载 → 解包 → 定位 SKILL.md → 落盘 + 重建路由）与 search_skills
│                                （SkillHub 公开搜索 API）；下载走公网闸逐跳校验重定向，解包复用
│                                bot_archive 的限额闸（zip slip / 软链 / zip bomb），落盘失败回滚
├── bot_skills/builtin.rs        内置技能预装：`assets/skills/` include_bytes! 烘进二进制，启动时
│                                物化到 builtin_skills/（与用户 skills 同父不同名，导入/删除语义互不干扰）；
│                                物化幂等（Seeded/Updated/Unchanged）；覆盖时保留用户关掉的开关；
│                                资产清单当前为空（pptx-design 已退役）——启动时先清退役副本
│                                （物化目录里不在清单中的子目录全删，否则残留副本=删不掉的僵尸技能）；
│                                搜索优先级：用户 > 内置 > dev mock
├── bot_skills/files.rs          open_file_path/delete_bound_file 路径白名单校验（防 XSS→RCE）
│
│─ 程序 apps/（聊天里写好的确定性小程序：落盘 app.py + manifest，点一下就跑）
│                         设计见 docs/APPS-DESIGN-2026-10-15.md / docs/APP-DEV-CONVENTIONS.md
├── apps/mod.rs          runner：跑 `{data_dir}/apps/<id>/<script_path>`（脚本路径只放行
│                        app 目录下的单个文件名）、抓 stdout 的 `##RESULT## {json}` 哨兵、
│                        产物落 `output/<run_id>/`、摘要 300 字截断；app_runs 运行史回写
│                        （失败路径都回写终态；进程崩在写回之前留下的 running 僵尸行
│                        由清扫标成失败）
├── apps/commands.rs     程序页 tauri 命令：list_active/list_archived/create/run/archive/
│                        unarchive/publish/delete/runs_list/versions_list/version_restore/
│                        clear_input/import_inputs/open_output（可选 runId 直达本次产物）/
│                        session_action/session_cancel/session_open_file
├── apps/manage.rs       领域核 + 三个 bot 工具（apps_list / apps_create / apps_update_files，
│                        整文件集提交）+ manifest 校验 + 版本快照/回滚/滚动 100 版
├── apps/manage/tests.rs apps 领域单测（manifest 校验 / 版本快照 / 回滚 / 文件集提交）
├── apps/manage/runtime_tests.rs (286) runtime 字段单测（老库迁移缺省 / 非法值拒绝 /
│                        版本快照与回滚恢复）
├── apps/session.rs (1171) 程序 session 运行时：常驻 Python 子进程 + stdin/stdout
│                        NDJSON 协议 v1（SessionMachine / 单行 64KB 限长 / 连续坏行
│                        终止 / UI 预算 / 超时停止收尾；与 batch 共用 py 沙箱启动路径；
│                        交互式动作队列、会话级取消令牌、声明式 UI 事件名）
├── apps/ui.rs (324)     声明式会话 UI 宿主侧清洗：8 节点白名单 / `file.path` 越界替换 /
│                        可转发动作集收集（卡片子节点递归）/ 动作名校验
├── apps/invoke.rs (494) 聊天内运行程序：apps_invoke 工具（仅一次性 batch / 归档与会话程序拒 /
│                        Python 执行闸同 apps_run）+ 结构化结果卡 `app-result`
│                        （result 对象超 4KB 折 null 并标截断，不落绝对路径）
├── apps/package.rs (1107) 程序包：导出打 zip（manifest.json + app.py + 可选 data/）、
│                        载入校验（条目白名单 / 包级限额 / sha256 / 格式版本）、
│                        预览、导入落草稿（复用 create_app_core，失败回滚不留半份）、
│                        依赖扫描（ast 扫 import + 环境探针映射）；三个 tauri 命令
├── apps/package/tests.rs (648) 程序包锚点单测（导出往返 / 白名单 / zip slip / 改包 /
│                        id 冲突 / 孤儿目录 / 回滚 / 依赖分类）
│
│─ 路由/守卫
├── intent_router.rs     前置意图路由 RouteAction（Skill/ExecuteTasks/PassThrough）；
│                        L1 正则硬锁（技能 frontmatter intents 驱动，LLM 不参与选 Skill）；
│                        bot_chat pre-step 直调（原 MiddlewareRegistry 洋葱链 2026-10-08 拆除）
├── tool_guard.rs        会话上下文注册表：任务卡执行流程识别 + 子 agent 白名单数据源
│
└─ 记忆系统 memory/（v2，语义嵌入）
├── memory/mod.rs            门面：injection_block 聊天注入记忆块（U15 注入总闸）、
│                            save_summary（阶段摘要入库）、工具 tool_remember_fact/
│                            recall_facts/record_lesson（U15 主动记忆门禁）、MemoryControl
├── memory/store.rs          mem_items 表 CRUD、500 条上限、余弦语义去重（合并/提示）
├── memory/embed.rs          bge-small-zh-v1.5 ONNX 本地嵌入（OnceCell 懒加载，失败全局降级关键词模式）
├── memory/rank.rs           混合打分 0.55 语义 + 0.20 关键词 + 0.15 重要度 + 0.10 新近度
├── memory/consolidate.rs    定时记忆整理：LLM 反思合并/裁决矛盾，10 分钟扫一次
├── memory/panel.rs          设置页记忆库命令：mem_list（混合检索纯读不刷访问计数）/
│                            mem_update（content 变更重算嵌入）/ mem_delete / mem_stats
│                            （统计 + 嵌入引擎状态），MemItemView 不含向量本体；
│                            mem_export/mem_import（JSON 带向量，导入走语义去重只增不删）
├── memory/extract.rs + memory/extract/tests.rs   U16 自动记忆抽取：bot_chat 收尾触发（fire-and-forget，仅交互
│                            会话 + 30 分钟限频）→ LLM 抽取 → parse_extract 容错解析 →
│                            auto 直接入库 / confirm 进 mem_pending 待确认队列
│                            （mem_pending_list/approve/reject，approve 走语义去重入库）；
│                            U19 写入时冲突裁决（两段式）：相似候选（cos≥dedupHint，
│                            只查抽取域 kind）→ LLM 逐条裁决 new/update/skip——改口
│                            update_by_id 更新原条目不堆积，坏输出回退全 new
└── memory/tests.rs + memory/consolidate/tests.rs   记忆单测（假向量，不依赖 ONNX）
```

## 2. 关键类型 / trait 位置

| 类型 | 位置 |
|---|---|
| `RouteAction` / `IntentRule` | intent_router.rs:23 / :185 |
| `TaskStore` trait / `MemStore` / `TauriStore` | api.rs:78 / :91 / :148 |
| `Task` / `Subtask` / `TaskFile` | db/tasks.rs:153 / :22 / :34 |
| `BotSession` | db/bot_sessions.rs:24 |
| `CommandError` / `CommandErrorCode` / `CommandResult` | error.rs:151 / :36 |
| `ChatMsg` / `TaskRef` / `BotChatResult` / `TaskExecOrigin` | bot_chat.rs:39 / :111 / :119 / bot_chat/exec.rs:138 |
| `BotConfig` / `ApiProvider` / `PermMode` / `KeySlot` | bot/config/types.rs:78 / :357 / :381 / :42 |
| `LlmHttp` / `ModelLoopDeps` / `ParsedChunk` | bot_model_loop/types.rs:82 / :110 / :40 |
| `SkillRun` / `SkillState` | bot_skills/state.rs |
| `SkillMeta` | bot_skills/parse.rs |
| `DslOutcome` | bot_skills/scheduler.rs |
| `MemItem` | memory/store.rs |
| `MetaProvider` / `MetaModel` / `MetaModelJoined` / `MetaSyncResult` | meta/mod.rs |
| `StopGuard` | bot_slash.rs（注册表 `StopMap` 见 app_state.rs） |
| 确认请求表 `ConfirmMap` | app_state.rs（`confirms(app)` 访问器；普通会话→主窗口 ConfirmMap，语音会话→`vc-pill` 确认卡，按 `voice` 分流） |
| `AppState` / `TOOLS_TABLE` / `ToolDef` | app_state.rs:114 / bot/registry/schemas.rs:383 / bot/registry.rs:184 |

### 2.1 运行期全局状态（阶段 3 收口，2026-09-13）

单一入口 **`app_state.rs`**：`AppState` 由 `startup/services.rs` setup `app.manage(AppState::default())` 注入，
各模块用 `try_state` 取值（缺失则退回进程级兜底实例，语义不变）。已收口 **15 张执行期表**：

| 字段 | 原位置 | 持有者 / 清理 |
|---|---|---|
| `skill_runs` | bot_skills/state.rs | 状态机 + `skill_terminate_all` / `clear_terminal_skill_runs` |
| `stop_registry` | bot_slash.rs | `StopGuard::drop`（Arc 句柄） |
| `confirm_requests` | bot_slash.rs | 前端应答 / 60s 超时 |
| `chat_running` | bot_chat/flow.rs | `ChatGuard::drop`（Arc 句柄） |
| `exec_running` | bot_chat/exec.rs | `ExecGuard::drop`（Arc 句柄） |
| `sched_running` | bot_scheduler.rs | `SchedGuard::drop`（Arc 句柄） |
| `pending` | exec_steps.rs | 用户应答 / 超时 |
| `artifact_registry` | bot_artifacts.rs | 流程收尾 clear |
| `services` | bot/services.rs | 受管服务状态机 + `stop_service` / 退出时 `services::stop_all` |
| `services_usage` | bot/services/observe.rs | 资源观测的**合计**口径（合计 RSS + 合计告警去重）——跨服务属性，没有归属条目 |
| `question_waiters` | ask_engine.rs | ask_user 提问等待通道（应答/超时清理） |
| `ask_contexts` | ask_engine.rs | 会话提问上下文（bot_chat 建立会话时注册、收尾注销） |
| `subagent_stops` | subagent 运行时 | 子 agent 取消令牌表（runner 注册、收尾删除） |
| `trace_registry` | trace_sink | 运行中 trace 注册表（建 trace 注册、收尾注销） |
| `apps_sessions` | apps/mod.rs | 程序 session 活动会话表（`run_session` 登记、`SessionLifecycleGuard::drop` 注销并广播 closed） |

刻意**留档不收口**：`NEXT_STOP_ID`（id 发号器，进程级）、`SESSION_ORIGINS`（session 元数据，
「写一次/读一处/随 session 消亡」，理由与三条测量结论见 `app_state.rs` 总表与 `tool_guard.rs:45`）、
`ROUTES` / API 专属 4 项 / 不可变缓存（理由见 `app_state.rs` 模块头）。
测试隔离：相关用例各自 `manage` 独立实例；两把测试串行锁（`SKILL_RUNS_TEST_LOCK` / `STOP_TEST_LOCK`）
已随迁移撤除。

## 3. 主调用链（收到消息 → 回复）

```
前端 invoke bot_chat(messages, session_id)                [bot_chat.rs]
 → require_bot_enabled + ChatGuard 会话防重入
 → ① exec_steps::resume（有挂起子任务则本条是执行应答，优先返回）
 → ② bot::read_bypass_llm_switch（旧链路降级开关）
 → ③ pre-step 路由（intent_router 固定两步直调）      [intent_router.rs]
     is_chat_execute_trigger → RouteAction::ExecuteTasks → chat_execute_tasks
         （每卡走 run_task_in_chat → run_model_loop，最多 200 轮工具循环）
     route_user_input 正则命中 → bot_skills::start_skill
         ├─ mode=auto → run_skill_scheduler（DSL 逐步执行，
         │   FailedButRecoverable 时带 recovery_hint 落入 ⑤ 让 LLM 兜底）
         └─ mode=interactive → 技能正文拼进 system prompt，继续 ⑤
 → ⑤ bot_model_loop::run_model_loop                      [bot_model_loop.rs]
     薄壳装配 LlmHttp（bot_get_config + keyring key + ApiProvider）+ ModelLoopDeps
     → run_model_loop_core 循环：
         SSE 流式请求（OpenAI，或经 bot_anthropic 转 Anthropic /v1/messages）
         流式片段 emit bot-chat-delta 事件给前端
         模型返回 tool_calls → bot::execute_tool_traced → execute_tool_impl   [bot/dispatch.rs]
             （turn + tool_call_id 随调用下传：tool.call / tool.return / 早退事件都带
               session_id / turn / tool_call_id，可按轮或按 id 整轮回放）
             L4 pre_tool 钩子层（bot/hooks.rs，进程级注册 + 会话级开关；只读，
                 只能拒绝/放行，fail-open）→ per-tool 规则闸（deny/ask）+
                 skill_on_step 钩子 → 子 agent 白名单闸 → 入参 JSON 闸
             **TOOLS_TABLE 查表**分发内置工具，工具执行完、L5 post_tool 钩子层
                 （可改结果，fail-open）之后，才进审计 preview 与结果回灌
                 （拦截职责在工具内部与规则表，原原子黑名单/pre-execute 链已拆除）
             **TOOLS_TABLE 查表**分发内置工具（数目见 registry::BUILTIN_TOOL_COUNT，bot/registry.rs 单一来源）：
                 bot/tools.rs 内部 tool_* / bot_fs / bot_web / bot_py / ocr / memory / bot_skills::use_skill
             后置结构化审计 tool.return + skill_on_step_post
         工具结果回灌 msgs 续聊，直到无 tool_calls 或熔断（MAX_FUNCTION_CALLS_PER_REQUEST）
     bot_plan：复杂任务前置 Planner 注入计划；连续失败触发 Replan
     技能状态：核心只**读**「活动技能快照」（deps.active_skill_run 注入回调），
               收尾/入口清理等写操作留在核心之外（见 §2.1）
 → 记忆：组装 prompt 时 memory::injection_block 注入 top 记忆；
   compact 时 memory::save_summary（阶段摘要入库）
 → 返回 BotChatResult{text, task_refs}
```

旁路入口：

- `bot_scheduler::start_scheduler`：30s 扫定时任务 → 同一 `run_task_in_chat` 路径（interactive=false，绕开 exec_steps）
- `bot_slash::bot_stop`：置位 StopGuard 中断在途循环
- 本地 HTTP API（api_* 四件套）与 bot 解耦，只操作任务数据

## 4. 模块依赖主干

```
bot_chat(编排) → bot_model_loop(决策) → bot::execute_tool(分发；表在 bot/registry.rs)
    → bot/tools.rs 内部 tool_* / bot_fs / bot_web / bot_py / ocr / memory / bot_skills(实现)
bot_anthropic  只被 bot_model_loop 边界调用
app_state  运行期表容器（startup/services.rs 注入；各层 try_state 取）
db / audit / paths / error   全员共享底座
```

## 5. 配置 / prompt / 资源文件

- **运行时数据目录**（`paths::probe_log_dir` 判定，数据目录恒为 `app_data_dir()`，测试进程隔离到 temp）：
  `wmessage.db`（SQLite）、`bot-config.json`（bot 配置，API key 已迁系统 keyring，自带 `schemaVersion`）、`bot.log`（审计）、`runtime/flags/`（`api-token.txt` / `api-enabled.flag` / `py-enabled.flag` / `bot-enabled.flag` 等运行期文件，根目录不再散落）、`profile.json` + `profile/`、`cleanup-rules.json`、`skills/<name>/SKILL.md`（用户技能）、`AI_Gen_Files/`（AI 产物唯一入口 `db::gen_dir`）
- **Prompt 集中在 `src-tauri/src/prompts/`**（`&'static str` 编译期常量，无 IO 无状态）：
  `system.rs`（`SYSTEM_PROMPT`）、`summary.rs`（`SUMMARY_SYSTEM_PROMPT` / `COMPACT_SYSTEM_PROMPT`）、
  `execute.rs`（`EXECUTE_SYSTEM_PROMPT` / `STEPWISE_ADDENDUM`）、
  `planner.rs`（`PLANNER_PROMPT` / `REPLANNER_PROMPT`）、`consolidate.rs`、
  `extract.rs` / `selfcheck.rs` / `subagent.rs`；统一从
  `crate::prompts::NAME` 取。**不是** `.md` 资源文件（`.md` + `include_str!` 会引入真实换行 =
  改提示词字节内容，属需单独评估的改动；若将来要换实现，调用方路径不变）。
  工具 schema 单一来源 `TOOLS_TABLE`（bot/registry/schemas.rs:383）→ `tools_json()`（:1106，编译期常量原文拼接）
- **打包资源**（tauri.conf.json resources）：
  `bge-small-zh-v1.5/`（嵌入模型 tokenizer+ONNX，项目根）、`pp-ocr-v6/`（Windows OCR 模型，scripts/fetch_ocr_models.sh 下载）、`src-tauri/icons/`、权限文件 `src-tauri/capabilities/default.json`（opener scope 收窄，有回归测试锁死）
- **设计文档**：`docs/`（BOT-MEMORY-V2-DESIGN.md、SKILL-RUNTIME.md、SKILL-DSL.md、TASK-CHAT-EXECUTION-DESIGN.md、ARCH-REFACTOR-PLAN.md 及多份审计报告）
- **Rust 侧测试**：`src-tauri/tests/`（llm_integration、task_chat_exec、mock_llm 等，走 `run_model_loop_core` 可注入路径）

## 6. Agent 运行步骤及逻辑图（Mermaid）

### 6.1 主流程（bot_chat 五步）

```mermaid
flowchart TD
    A[前端 invoke bot_chat<br/>messages + session_id] --> B{bot 总开关?<br/>require_bot_enabled}
    B -- 关 --> B1[返回拒绝]
    B -- 开 --> C{ChatGuard<br/>会话防重入}
    C -- 已在聊 --> C1[返回繁忙]
    C -- 空闲 --> D{① exec_steps::resume<br/>有挂起子任务?}
    D -- 有 --> D1[本条作为执行应答<br/>继续/重做/停] --> Z
    D -- 无 --> E{② bypass_llm 开关?}
    E -- 开 --> E1[旧链路降级处理] --> Z
    E -- 关 --> F[③ pre-step 路由<br/>intent_router 固定两步直调]

    F --> G{is_chat_execute_trigger<br/>命中任务卡?}
    G -- ExecuteTasks --> G1[chat_execute_tasks<br/>每卡 run_task_in_chat<br/>interactive=true] --> L
    G -- 通过 --> H{route_user_input<br/>L1 正则硬锁}
    H -- 命中技能 --> I{技能 mode?}
    I -- auto --> J[run_skill_scheduler<br/>DSL 逐步执行]
    J --> J1{DslOutcome}
    J1 -- Done/AwaitUser --> Z
    J1 -- FailedButRecoverable --> K[带 recovery_hint<br/>落入步骤⑤ LLM 兜底]
    I -- interactive --> K2[技能正文拼入 system prompt] --> L
    H -- PassThrough --> L

    L[⑤ bot_model_loop::run_model_loop<br/>装配 LlmHttp + ModelLoopDeps] --> M[run_model_loop_core 循环<br/>≤200 轮]
    M --> N{bot_plan: 复杂任务?}
    N -- 是 --> N1[Planner 生成计划注入 prompt]
    N -- 否 --> O
    N1 --> O[SSE 流式请求 LLM<br/>OpenAI 或 bot_anthropic 转 Anthropic]
    O --> O1[流式片段 emit bot-chat-delta → 前端]
    O --> P{返回 tool_calls?}
    P -- 有 --> Q[bot::execute_tool → execute_tool_impl<br/>前置闸（工具内部按 session 判）+ skill 钩子]
    Q --> R[TOOLS_TABLE 查表分发内置工具（数目见 registry::BUILTIN_TOOL_COUNT）:<br/>bot/tools.rs 内部 tool_* / bot_fs /<br/>bot_web / bot_py / ocr / memory / bot_skills]
    R --> R1[L5 post_tool 钩子层（可改结果）] --> R1b[后置审计 tool.return] --> R2[结果回灌 msgs] --> M
    P -- 无 --> S{熔断或结束}
    S --> S1[L6 post_turn 钩子层（可改最终回复）]
    S1 --> T{连续失败?}
    T -- 是 --> T1[bot_plan Replan ≤2 次] --> M
    T -- 否 --> U[返回 BotChatResult<br/>text + task_refs]
    U --> Z([结束])

    M -.->|任意时刻| ST[/stop: StopGuard 置位<br/>中断在途循环/]
    ST --> Z
```

### 6.2 记忆与调度旁路

```mermaid
flowchart LR
    subgraph 记忆 memory/
        M1[injection_block<br/>组装 prompt 时注入 top 记忆] 
        M2[embed.rs bge-small-zh ONNX<br/>失败降级关键词]
        M3[rank.rs 混合打分<br/>0.55语义+0.20关键词+0.15重要度+0.10新近]
        M4[consolidate.rs 每10分钟<br/>LLM 反思合并/裁决矛盾]
        M1 --> M2 --> M3
        M4 --> M2
    end

    subgraph 定时调度 bot_scheduler
        S1[30s 扫描 schedule<br/>每日/每周/at:] --> S2[到点 run_task_in_chat<br/>interactive=false 绕开 exec_steps]
        S2 --> S3[完成发系统通知]
    end

    subgraph 本地 API 与 bot 解耦
        H1[api_server 127.0.0.1<br/>Bearer token] --> H2[api_handlers<br/>/api/tasks CRUD + SSE]
        H2 --> H3[(db/ SQLite)]
    end

    BC[bot_chat 主流程] --> M1
    BC2[bot_compact] --> M5[save_summary 阶段摘要]
    S2 -.同一执行路径.-> BC
```

### 6.3 分层依赖

```mermaid
flowchart TD
    编排[bot_chat 编排层] --> 决策[bot_model_loop 决策层<br/>+ bot_anthropic 协议适配]
    决策 --> 分发[bot/dispatch.rs execute_tool 分发层<br/>表在 bot/registry.rs]
    分发 --> 工具[工具实现层<br/>bot_fs / bot_web / bot_py / ocr / memory / bot_skills]
    闸[intent_router / tool_guard<br/>前置路由 / 会话闸] -.切入.-> 编排
    闸 -.切入.-> 分发
    底座[共享底座 db / audit / paths / error] -.被全员依赖.-> 编排
    底座 -.-> 决策
    底座 -.-> 工具
```

## 6.4 源文件清单（完整列表，由 `tests-audit/audit_module_map.py` 对拍）

`src-tauri/src/` 实际 435 个 `.rs` 文件（按模块分组）。本节由 `audit_module_map.py`
对拍：每条必须指向真实文件，每个源文件必须在本节列出。新增模块请同步登记。

### 顶层
- `api.rs`
- `api_auth.rs`
- `api_server.rs`
- `app_state.rs`
- `ask_engine.rs`
- `audit.rs`
- `audit/error_class_tests.rs`
- `audit/freeform_freeze.rs`
- `audit/tests.rs`
- `bing.rs`
- `bot.rs`
- `bot/agent_profile.rs`
- `bot/gate/auto_classifier.rs`
- `bot/gate/mod.rs`
- `bot/instructions.rs`
- `bot/mcp/elicit.rs`
- `bot/mcp/oauth.rs`
- `bot/registry/groups.rs`
- `bot/turn_record.rs`
- `bot/turn_record/tests.rs`
- `bot_anthropic.rs`
- `bot_anthropic/tests.rs`
- `bot_archive.rs`
- `bot_archive/tests.rs`
- `bot_artifacts.rs`
- `bot_chat.rs`
- `bot_chat/bot_chat_pure_helpers_tests.rs`
- `bot_chat/chat_exec_guard_tests.rs`
- `bot_chat/command_error_mapping_tests.rs`
- `bot_chat/exec.rs`
- `bot_chat/flow.rs`
- `bot_chat/image_attach_tests.rs`
- `bot_chat/input.rs`
- `bot_chat/media.rs`
- `bot_chat/report.rs`
- `bot_chat/summary.rs`
- `bot_chat/summary_reuse_tests.rs`
- `bot_chat/user_turn_tests.rs`
- `bot_desktop.rs`
- `bot_fs.rs`
- `bot_fs/edit.rs`
- `bot_fs/file_change_tests.rs`
- `bot_fs/read.rs`
- `bot_fs/read_path_single_open_tests.rs`
- `bot_fs/receipt.rs`
- `bot_fs/tests.rs`
- `bot_fs/tool_rule_tests.rs`
- `bot_manage_file.rs`
- `bot_model_loop.rs`
- `bot_model_loop/context.rs`
- `bot_model_loop/core.rs`
- `bot_model_loop/evidence.rs`
- `bot_model_loop/finalize.rs`
- `bot_model_loop/fuse.rs`
- `bot_model_loop/guard.rs`
- `bot_model_loop/output.rs`
- `bot_model_loop/request.rs`
- `bot_model_loop/repeat_gate.rs`
- `bot_model_loop/shell.rs`
- `bot_model_loop/sse.rs`
- `bot_model_loop/stream.rs`
- `bot_model_loop/tests.rs`
- `bot_model_loop/tests/fail_hint.rs`
- `bot_model_loop/tests/config.rs`
- `bot_model_loop/tests/tool_window.rs`
- `bot_model_loop/tests/guard.rs`
- `bot_model_loop/tests/parse.rs`
- `bot_model_loop/tests/request.rs`
- `bot_model_loop/tests/repeat_gate.rs`
- `bot_model_loop/tests/sse.rs`
- `bot_model_loop/types.rs`
- `bot_onions.rs`
- `bot_orchestrator.rs`
- `bot_plan.rs`
- `bot_py.rs`
- `bot_py/exiting_tests.rs`
- `bot_py/platform_tests.rs`
- `bot_py/tests.rs`
- `bot_py/tests_ops.rs`
- `bot_reminders.rs`
- `bot_scheduler.rs`
- `bot_scheduler/app_job.rs`
- `bot_scheduler/commands.rs`
- `bot_scheduler/job_run.rs`
- `bot_scheduler/schedule_time.rs`
- `bot_scheduler/plan_window_tests.rs`
- `bot_scheduler/preview_gate_tests.rs`
- `bot_scheduler/sched_guard_tests.rs`
- `bot_scheduler/sched_tests.rs`
- `bot_slash.rs`
- `bot_slash/confirm_meta.rs`
- `bot_ui.rs`
- `bot_ui/batch.rs`
- `bot_ui/mouse.rs`
- `bot_ui/mouse_tests.rs`
- `bot_ui/trust.rs`
- `bot_ui/tests.rs`
- `bot_web.rs`
- `vc/config.rs`
- `vc/mod.rs`
- `vc/blocklist.rs`
- `vc/trace_shots.rs`
- `vc/policy.rs`
- `vc/scope.rs`
- `vc/context.rs`
- `vc/fastpath.rs`
- `vc/latency.rs`
- `vc/model.rs`
- `vc/override.rs`
- `vc/runner.rs`
- `voice/ask.rs`
- `voice/ask_tests.rs`
- `voice/asr.rs`
- `voice/asr_lane.rs`
- `voice/audio.rs`
- `voice/cursor.rs`
- `voice/hotkey.rs`
- `voice/hotkey_tests.rs`
- `voice/listen.rs`
- `voice/mod.rs`
- `voice/models.rs`
- `voice/permission.rs`
- `voice/pill.rs`
- `voice/pill_native.rs`
- `voice/session.rs`
- `voice/session_tests.rs`
- `voice/tests.rs`
- `voice/test_hooks.rs`
- `voice/tts/macos.rs`
- `voice/tts/mod.rs`
- `voice/tts/windows.rs`
- `voice/tts/moss/mod.rs`
- `voice/tts/moss/model.rs`
- `voice/tts/moss/runtime.rs`
- `voice/tts/moss/worker.rs`
- `voice/tts/moss/player.rs`
- `voice/vad.rs`
- `bot_web/destination.rs`
- `bot_web/fetch.rs`
- `bot_web/html.rs`
- `bot_web/http.rs`
- `bot_web/search.rs`
- `bot_web/tests.rs`
- `due_notify.rs`
- `error.rs`
- `exec_steps.rs`
- `intent_router.rs`
- `lib.rs`
- `llm_text.rs`
- `main.rs`
- `mutation.rs`
- `notifications.rs`
- `env_probe.rs`
- `ocr.rs`
- `ort_env.rs`
- `overflow.rs`
- `paths.rs`
- `profile.rs`
- `prompt_builder.rs`
- `startup/background.rs`
- `startup/commands.rs`
- `startup/mod.rs`
- `startup/services.rs`
- `tag_similar.rs`
- `task_autotag.rs`
- `task_out.rs`
- `tool_guard.rs`
- `trace_sink.rs`

### `api_handlers/`
- `api_handlers/body.rs`
- `api_handlers/commands.rs`
- `api_handlers/handlers.rs`
- `api_handlers/mod.rs`
- `api_handlers/ratelimit.rs`
- `api_handlers/sse.rs`
- `api_handlers/types.rs`
- `api_handlers/util.rs`
- `api_handlers/validate.rs`

### `apps/`
- `apps/commands.rs`
- `apps/invoke.rs`
- `apps/manage.rs`
- `apps/manage/runtime_tests.rs`
- `apps/manage/tests.rs`
- `apps/mod.rs`
- `apps/package.rs`
- `apps/package/tests.rs`
- `apps/session.rs`
- `apps/ui.rs`

### `bot/`
- `bot/compaction.rs`
- `bot/config/audit.rs`
- `bot/config/commands.rs`
- `bot/config/commands/sanitize.rs`
- `bot/config/commands/preserve_tests.rs`
- `bot/config/commands/test_connection_tests.rs`
- `bot/config/commands/boot_keychain_off_main_thread_tests.rs`
- `bot/config/commands/tool_rule_sanitize_tests.rs`
- `bot/config/commands/no_auth_vendors_tests.rs`
- `bot/config/commands/perm_mode_tests.rs`
- `bot/config/commands/active_switch_audit_tests.rs`
- `bot/config/io.rs`
- `bot/config/keyring.rs`
- `bot/config/mod.rs`
- `bot/config/schema.rs`
- `bot/config/types.rs`
- `bot/corrections.rs`
- `bot/dispatch.rs`
- `bot/effects.rs`
- `bot/dispatch/commit_and_report_tests.rs`
- `bot/dispatch/early_return_events_tests.rs`
- `bot/dispatch/invalid_args_tests.rs`
- `bot/dispatch/pre_tool_hook_tests.rs`
- `bot/dispatch/allowed_tools_tests.rs`
- `bot/eval.rs`
- `bot/format.rs`
- `bot/hooks.rs`
- `bot/log_sanitize.rs`
- `bot/mcp/builtin.rs`
- `bot/mcp/commands.rs`
- `bot/mcp/commands/keychain_offmain_tests.rs`
- `bot/mcp/config.rs`
- `bot/mcp/manager.rs`
- `bot/mcp/manager/config.rs`
- `bot/mcp/manager/lifecycle.rs`
- `bot/mcp/manager/e2e_stdio.rs`
- `bot/mcp/manager/fingerprint_tests.rs`
- `bot/mcp/manager/mark_down_tests.rs`
- `bot/mcp/manager/read_error.rs`
- `bot/mcp/manager/slot_tests.rs`
- `bot/mcp/manager/http_gate.rs`
- `bot/mcp/manager/send_probe.rs`
- `bot/mcp/mod.rs`
- `bot/mcp/mount.rs`
- `bot/mcp/mount/catalog.rs`
- `bot/mcp/mount/tests.rs`
- `bot/mcp/secrets.rs`
- `bot/mcp/stdio_transport.rs`
- `bot/mcp/tool_cache.rs`
- `bot/constants.rs`
- `bot/params.rs`
- `bot/params/tests.rs`
- `bot/procs.rs`
- `bot/procs/tests.rs`
- `bot/test_files.rs`
- `bot/reasoning.rs`
- `bot/subagent_digest.rs`
- `bot/subagent_repair.rs`
- `bot/subagent_runner.rs`
- `bot/subagent_runner/reporting.rs`
- `bot/subagent_spawn.rs`
- `bot/subagent_tools.rs`
- `bot/registry.rs`
- `bot/registry/claimed_executed_tools_tests.rs`
- `bot/registry/claims.rs`
- `bot/registry/handlers.rs`
- `bot/registry/mentioned_tool_names_tests.rs`
- `bot/registry/registry_tests.rs`
- `bot/registry/result_claim_tests.rs`
- `bot/registry/schemas.rs`
- `bot/services.rs`
- `bot/services/gate.rs`
- `bot/services/logs.rs`
- `bot/services/observe.rs`
- `bot/services/serialize.rs`
- `bot/services/start.rs`
- `bot/services/stop.rs`
- `bot/services/tests.rs`
- `bot/services/tests/adjudicate.rs`
- `bot/services/tests/canary.rs`
- `bot/services/tests/integration.rs`
- `bot/services/tests/logs.rs`
- `bot/services/tests/observe.rs`
- `bot/services/tests/port_gate.rs`
- `bot/services/tests/state.rs`
- `bot/services/watchdog.rs`
- `bot/stream_log.rs`
- `bot/tags_consolidate.rs`
- `bot/plan_state.rs`
- `bot/tools.rs`
- `bot/tools/background_dialog_tests.rs`
- `bot/tools/common.rs`
- `bot/tools/doc.rs`
- `bot/tools/handoff.rs`
- `bot/tools/edit_task_plan_tests.rs`
- `bot/tools/http.rs`
- `bot/tools/n3_toolpolish_tests.rs`
- `bot/tools/phase4_facts_tests.rs`
- `bot/tools/plan.rs`
- `bot/tools/query_tasks_tests.rs`
- `bot/tools/service.rs`
- `bot/tools/sync_syscall_off_runtime_tests.rs`
- `bot/tools/task.rs`
- `bot/tools/task_files_arg_tests.rs`
- `bot/tools/tool_due_format_tests.rs`
- `bot/tools/tool_run_python_tests.rs`
- `bot/tools/tool_extract_document_tests.rs`
- `bot/tools/tool_web_search_arg_tests.rs`

### `bot_orchestrator/`
- `bot_orchestrator/orchestrator_tests.rs`
- `bot_orchestrator/orchestrator_tests/lifecycle.rs`
- `bot_orchestrator/orchestrator_tests/outcome.rs`
- `bot_orchestrator/orchestrator_tests/spawn.rs`

### `bot_skills/`
- `bot_skills/builtin.rs`
- `bot_skills/files.rs`
- `bot_skills/manage.rs`
- `bot_skills/manage/create.rs`
- `bot_skills/manage/tests.rs`
- `bot_skills/mod.rs`
- `bot_skills/parse.rs`
- `bot_skills/parse/tests.rs`
- `bot_skills/recommend.rs`
- `bot_skills/remote.rs`
- `bot_skills/remote/tests.rs`
- `bot_skills/runtime.rs`
- `bot_skills/runtime/tests.rs`
- `bot_skills/scheduler.rs`
- `bot_skills/scheduler/tests.rs`
- `bot_skills/state.rs`
- `bot_skills/vars.rs`

### `db/`
- `db/apps.rs`
- `db/backup.rs`
- `db/atomic_write_tests.rs`
- `db/bot_history.rs`
- `db/bot_history/tests.rs`
- `db/bot_sessions.rs`
- `db/effects.rs`
- `db/integrity.rs`
- `db/integrity/tests.rs`
- `db/lock.rs`
- `db/migrations.rs`
- `db/mod.rs`
- `db/paths.rs`
- `db/people.rs`
- `db/reminders.rs`
- `db/reset_tests.rs`
- `db/schedule_jobs.rs`
- `db/schedule_jobs/queries.rs`
- `db/schedule_jobs/tests.rs`
- `db/schedule_jobs/validate.rs`
- `db/skill_out.rs`
- `db/subagents.rs`
- `db/tasks.rs`
- `db/tasks/import_bounded_tests.rs`
- `db/tasks/owner_graph_tests.rs`
- `db/tasks/task_patch_tests.rs`
- `db/tasks/task_set_column_tests.rs`
- `db/tasks/task_status_tests.rs`
- `db/tasks_patch.rs`
- `db/tasks_transfer.rs`
- `db/tests.rs`
- `db/tests/backup.rs`
- `db/tests/files.rs`
- `db/tests/history.rs`
- `db/tests/migrate_json.rs`
- `db/tests/pragmas.rs`
- `db/tests/schema_tx.rs`
- `db/tests/session.rs`
- `db/tests/work_items.rs`
- `db/tests/upsert.rs`
- `db/trace.rs`
- `db/tx.rs`
- `db/work_items.rs`
- `db/trace/tests.rs`
- `db/trace/tests_sweep.rs`
- `db/trace_query.rs`
- `db/trace_session.rs`
- `db/trace_session/session_file_changes_tests.rs`
- `db/trace_usage.rs`
- `db/workspace.rs`
- `db/ws_tests.rs`

### `memory/`
- `memory/consolidate.rs`
- `memory/consolidate/tests.rs`
- `memory/embed.rs`
- `memory/extract.rs`
- `memory/extract/tests.rs`
- `memory/mod.rs`
- `memory/panel.rs`
- `memory/rank.rs`
- `memory/store.rs`
- `memory/tests.rs`

### `meta/`
- `meta/mod.rs`
- `meta/sync.rs`

### `migration/`
- `migration/commands.rs`
- `migration/journal.rs`
- `migration/mod.rs`
- `migration/ops.rs`
- `migration/recovery.rs`
- `migration/rules.rs`
- `migration/run.rs`
- `migration/scan.rs`
- `migration/sources.rs`
- `migration/types.rs`

### `platform/`
- `platform/copy_file.rs`
- `platform/mod.rs`
- `platform/zone_id.rs`
- `platform/zone_id_guard_tests.rs`

### `prompts/`
- `prompts/consolidate.rs`
- `prompts/execute.rs`
- `prompts/extract.rs`
- `prompts/mod.rs`
- `prompts/planner.rs`
- `prompts/selfcheck.rs`
- `prompts/subagent.rs`
- `prompts/summary.rs`
- `prompts/system.rs`
- `prompts/voice.rs`

### `py/`
- `py/ast.rs`
- `py/audit.rs`
- `py/commands.rs`
- `py/document.rs`
- `py/document/download_mark_guard_tests.rs`
- `py/document/extract_script_e2e_tests.rs`
- `py/document/fake_success_guard_tests.rs`
- `py/document/out_path_tests.rs`
- `py/document/pptx_template_tests.rs`
- `py/document/script_stderr_guard_tests.rs`
- `py/document/word_template_params_tests.rs`
- `py/document/word_template_tests.rs`
- `py/env.rs`
- `py/gate.rs`
- `py/harvest.rs`
- `py/io.rs`
- `py/mod.rs`
- `py/procs.rs`
- `py/rlimit.rs`
- `py/runtime.rs`
- `py/seatbelt.rs`
- `py/win_job.rs`

### `ui/`
- `ui/macos.rs`
- `ui/mod.rs`
- `ui/mouse.rs`
- `ui/windows.rs`
- `bot_chat/inject.rs`
- `bot_chat/inject_tests.rs`
- `bot/tools/trace.rs`
- `bot/tools/trace_detail_tests.rs`
- `bot/tools/trace_tests.rs`
- `bot_model_loop/tests/intent.rs`
