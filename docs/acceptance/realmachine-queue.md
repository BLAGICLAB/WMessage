# 实机队列（未验行的实机欠账）

> **这是什么**：验收矩阵里「未验」且验收层含 L1 的行，逐条核过 L1 之后剩下的**实机欠账**
> 排队表。每行给：矩阵功能 ID（回填用）、验收卡号（**卡里的步骤/判据/证据才是可跑的**）、
> 实机要点（从矩阵「缺实机」段摘出）、以及 L1 是否也有缺。
>
> **怎么用**：按卡号逐张跑——卡里已写好前置 / 步骤 / 判据 / 证据 / 失败处置。跑完把结论回填到
> `docs/acceptance/matrix.csv` 对应行的「缺口说明」，并**同批回写该卡的「缺口补验」段**
> （D-7 纪律：矩阵写已验、卡面写未验，两处互相矛盾正是那个缺陷）。
>
> **本文件是矩阵的投影**：由 `python3 scripts/gen-acceptance-queue.py` 生成——矩阵一改就重新生成，
> 否则两处会互相矛盾（门禁以 `--check` 形态比对，过期即红）。
>
> 口径：矩阵未验行 18 条，实机要点可摘出的 14 条；其中 **L1 全过（只缺实机）14 条**、
> **L1 也有缺 0 条**——后者实机之前先补自动化，否则跑出来的结论没有长期约束力。
> 另有**仅 L2 的未验行 0 条**在文末第二张表（无 L1 可先核，直接按卡面跑）。

## P 族 · 编排与平台（14 行）

| 功能 ID | 验收卡 | 实机要点 | L1 |
|---|---|---|---|
| 6-142 | ACC-P-36 | 完整波形/计时与 60 秒自动收口、录音中关闭开关取消采集、多屏/混合 DPI、Windows；本轮只读审计整改 L1 已过（vcPillReducer/VcPill 轻提示、voice::tests 锁序探针与 DropStale、空取消静默、收口中取消单终态、收口超时分离报 vad_unavailable、voice:: 196 passed / 2 ignored），新增交互待实机 | 全过 |
| 6-143 | ACC-P-37 | 设置页模型下载与失败/坏文件重试真实观察（本轮未执行改坏模型文件）、PTT 60 秒自动收口、Windows | 全过 |
| 6-144 | ACC-P-38 | 系统通知横幅、「始终信任」按钮实机点击、文件访问确认卡三选一、vc-confirm-resolved 前端事件直接观测、范围闸 vc.scope_denied（P1-7 未触发，L1 覆盖）、新增语音浏览器白名单 L1（vc::scope/bot::mcp::mount/bot::mcp::manager::lifecycle/bot::registry::registry_tests）通过；实机未验：开启内置 Playwright 后真实搜索/填表、浏览器动作确认卡与语音确认、改动预算；Windows；本轮只读审计整改 L1 已过（voice::ask 无会话 Stale 审计、bot::stream_log 清扫后续 seq、confirm_meta hand_off_to_chat 脱敏、voice:: 196 passed / 2 ignored、vc:: 105 passed），待实机 | 全过 |
| 6-145 | ACC-P-39 | 非法批次（13 步/未知 action/换行/缺 windowId）整批预检拒绝、仅保留末步截图、批量终帧附图（6-150）、bot-ui-step 运行时观测、Windows | 全过 |
| 6-147 | ACC-P-41 | 清空全部与失败路径、单删失败路径、同轮第二次转交被拒（L1 覆盖）、voice.handoff_failed 后台失败观察、非语音强调用拒绝复验、Windows | 全过 |
| 6-148 | ACC-P-42 | 同名窗口歧义回落模型、UI 总开关未开 VC_UI_AUTOMATION_OFF 拒绝、快车道落行前/执行中停止与 fastpath-<turnId> trace 记录、Windows | 全过 |
| 6-149 | ACC-P-43 | 不能看图模型探针与真实语音自动降级只用树文本、探针失败降级与恢复重试、解析失败保持原行为、坏/未验证条目解析失败与 voiceModelId 保存不丢、Windows | 全过 |
| 6-150 | ACC-P-44 | 每轮 4 张超额提示与新一轮重置、批量只附终帧、不能看图/探针失败只提示一次、快车道不触发探针与截图、整屏大图超 3MiB 经工具附图缩宽后模型可见（2027-01-01 批 3 起语音 screenshot 附图先缩到最宽 1024/≤VC_SHOT_MAX_BYTES（原图落盘留档），语音档循环附图保留 1 条，聊天档口径不变，见 6-155；L2 抽查确认 1024 下屏幕文字与整屏落点仍可读）、Windows | 全过 |
| 6-151 | ACC-P-45 | 右键/中键/连击/拖拽/定点滚动及各类涟漪、语音确认卡不可逆控件高危/可信应用无标题与拖拽滚动免确认/「鼠标操作免确认」开关、click·drag 扣预算与 scroll 不扣预算、ui_batch 内 ui_mouse、非前台窗口拒绝、命中遮蔽名单应用拒绝、screen_target（L1 覆盖）、确认后落点变化放弃、设置页开关切换与重启持久化、Windows 实机未验证 | 全过 |
| 6-152 | ACC-P-46 | 首条临时字中位 ≤1.5s 与刷新 500–600ms 量化、同句 seq 单调、慢 ASR 降频/停用、终稿与 partial 并发 30 次无 busy、取消/错误后无迟到 partial、连续录音 20 次无残留、Windows 实机未验证 | 全过 |
| 6-153 | ACC-P-47 | 起点后 ≤150ms 发起预取且静音期零读屏量化、≥1.5 秒语音轮命中率 ≥80%、起点→上下文可用 p50 ≤500ms、换窗/过期/名单新增/自身窗口/UI 开关关闭 100% 不消费旧预取、取消/停止/结束/关闭开关无预取残留、审计与日志无界面内容、预取截图无落盘、跨句并发乱序、Windows 实机未验证 | 全过 |
| 6-154 | ACC-P-48 | 打断 ≤300ms 量化、等待旧轮 10 秒超时错误卡、连续启停 20 次与新旧轮并发 20 次 ≥95% 无 busy、3 分钟静音 0 误触发、取消保持免提边界、暂静音/环境噪声不误触发、Windows 实机未验证；2026-12-31 6-156 修订提问卡语音作答口径：在途语音回合挂出的待答提问在 PTT 按下/免提开口时先按语音作答解析（字母/序号/原文/假设），不明确或说新指令才打断并让提问 expired，见 ACC-P-50；本轮只读审计整改 L1：voice::listen 14 passed（5 秒收口超时静默分离）、voice::session::tests 17 passed（停止先取当前句保留 stopped 延迟账）、voice::tests 31 passed（停止锁序探针、空取消静默、收口中取消单终态、收口超时 detach 报 vad_unavailable）、useVcVoiceSend 挂载恢复免提态（相关 4 文件 80 例）、voice:: 196 passed / 2 ignored、vc:: 105 passed，待实机复测 | 全过 |
| 6-155 | ACC-P-49 | P3-5 修复后实机复测、诊断行错误态、Windows 实机未验证；本轮只读审计整改 L1：vc::r#override 10 passed（录音/收口期间 D-9 门控关闭）、DropStale 交回 caller 清预取并补记 dropped 延迟、voice::tests 31 passed（停止锁序探针/取消单终态/收口超时分离）、vc:: 105 passed、voice:: 196 passed / 2 ignored，待实机复测；2026-12-31 语音模型往返优化批 1（只观测不改行为）：vc.latency 扩为 16 字段（新增 model_first_ms/model_ms/first_tool_ms/llm_calls），ModelLoopDeps 增加 model_timing 回调且仅语音回合接线；L1 已过（vc::latency 7 例、vc:: 107 passed、bot_model_loop:: 201 passed、llm_integration 模型段时序 2 例、voice:: 196 passed / 2 ignored、前端 VoiceControl 14 文件 193 例与改动 4 文件 108 例、cargo fmt --check、cargo clippy --all-targets -- -D warnings、npx tsc --noEmit、npx oxlint src、tests-audit）；实机待跑（方案 §6.4），Windows 未验证；2026-12-31 语音模型往返优化批 2（仅语音档）：shell.rs 语音档推理档固定 off（压过调用方覆盖）且有效 max_tokens 只收紧到 VOICE_MAX_TOKENS=2048（条目更小保留；Anthropic 请求体与思考预算按收紧值；聊天档原样）；L1 已过（bot_model_loop:: 207 passed 含 shell 语音档 5 例与 sse 空流首输出用例、vc:: 107 passed、voice:: 196 passed / 2 ignored、bot/constants.rs 与 SOP 常量表对拍、cargo fmt --check、cargo clippy --all-targets -- -D warnings、npx tsc --noEmit、npx oxlint src、tests-audit）；实机待跑（方案 §6.4：五族 reasoning kv 与 Anthropic max_tokens 上限；deepseek 未知族 off 仍 none）；2027-01-01 语音模型往返优化批 3（候选 1~2，用户授权越过 §6.4 门槛）：候选 1 语音会话 screenshot 落盘图附图前统一按语音截图预算缩到最宽 1024 且 ≤VC_SHOT_MAX_BYTES（1.5MiB），聊天档仍走原 tool_image_part_from_file 口径（≤3MiB 原样、超限 ≤1280/3MiB）；候选 2 语音档循环内工具附图只保留最近 1 条（VOICE_MAX_LOOP_TOOL_IMAGE_MESSAGES=1；聊天档仍 2 条 MAX_LOOP_TOOL_IMAGE_MESSAGES=2，旧图替换为占位文本，历史用户附件不受影响）；候选 3（上下文截图预算 1280/1.5MiB 降档）因缺实机截图 L2 视觉核对未做，候选 4（树文本/工具 schema）按方案暂不动；L1 已过（bot_chat::image_attach_tests 8 例、bot_model_loop:: 211 passed 含 tool_window 15 例、vc:: 107 passed、voice:: 196 passed / 2 ignored、cargo fmt --check、cargo clippy --all-targets -- -D warnings、npx tsc --noEmit、npx oxlint src、tests-audit）；实机待跑（语音 screenshot 附图宽 ≤1024、附图保留 1 条、聊天对照不变，L2 抽查确认 1024 下屏幕文字与整屏落点仍可读；候选 3 另需 L2 可读性抽查），Windows 未验证 | 全过 |
| 6-156 | ACC-P-50 | macOS 真实麦克风 PTT/免提各 4 类作答（字母/序号/原文/假设/不明确/停止词）、MCP elicitation 语音作答、提问识别期失效竞态、录音状态条与 420×420 高度实测、Windows 实机未验证；本轮只读审计整改 L1：voice::ask 13 passed（无在途会话消费作答意图判 Stale）、bot::mcp::elicit 10 passed（宿主按语音会话查 vc-pill）、voice:: 196 passed / 2 ignored、VoiceControl 14 文件 192 例，待实机 | 全过 |

