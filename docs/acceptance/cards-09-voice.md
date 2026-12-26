# ACC-P · 语音操控（L2 实机卡）

> 覆盖 `SPEC.md`「6. 数据、集成与平台」新增的语音操控 13 条功能（6-142 ~ 6-154），对应矩阵 `docs/acceptance/matrix.csv` 的 D6 域（ACC-P-36 ~ ACC-P-48）。
> 判据写法与证据规范见 `docs/ACCEPTANCE-PLAN-2026-10-30.md`；审计事件名取自 `docs/acceptance/event-names.md` 白名单。
> 数据目录（macOS）：`~/Library/Application Support/com.renshi.wmessage/`。下文的 `<data_dir>` 指该目录；模型目录也可用环境变量 `WMESSAGE_VOICE_MODEL_DIR` 覆盖。
> 日志检索统一写法：`grep -F "<事件名>" "<data_dir>/bot.log" | tail -20`。
> 2026-12-25 实机说明（如实披露）：隔离 HOME 轮的失败限制（`AVCaptureDevice` 0 个、钥匙串不能授权 UI 自动化）见 `docs/VOICE-AUDIT-2026-12-25.md` §7.4；随后真实数据目录实机已走通真实麦克风录音/ASR、语音回合、确认窗与 `ui_batch`（部分判据），结果与未覆盖项见 `docs/realmachine-voice-2026-12-25.md`。

### ACC-P-36 · 语音操控开关、浮窗与隐私遮蔽

- **SPEC**：6-142
- **层级**：L1+L2（L1 自动化 + L2 实机）
- **前置**：应用已启动；设置页「语音操控」分区可见；若有输入设备已授予麦克风权限；需要验证录音的步骤另需麦克风
- **步骤**：
  1. 设置页 → 语音操控，点开开关：确认桌面右下角出现语音胶囊浮窗；再点关闭：确认应用不崩溃、浮窗消失、`bot.log` 出现 `vc.enable_toggle | enabled=false`。
  2. 重新开启开关，按住默认热键（macOS 默认 Ctrl+V、Windows 默认 Ctrl+Q）开始录音，观察录音条计时与波形；松开进入识别；确认回合已绑定会话后按同热键可触发停止（未绑定回合忽略按下；守卫创建前到达的停止请求在 10 秒暂存窗口内被消费，`PENDING_STOP_TTL_MS`）。
  3. 录音中关闭开关：确认浮窗消失、重新开启后无残留录音条与波形（采集被取消）。
  4. 设置页 → 语音操控 → 「隐私与留痕」遮蔽名单填入当前前台应用名并保存；切到该应用后按热键：确认浮窗给出遮蔽提示、不启动录音（`bot.log` 有 `vc.blocked_app_skip`），且保存名单有 `vc.blocklist_change`；再让机器人尝试 `list_windows` / `screenshot` / `ui_click` 等工具：确认窗口列表隐藏该应用窗口（提示「另有 N 个窗口在遮蔽名单里，已隐藏」），窗口操作/截图被拒且 `bot.log` 有 `vc.blocked_app_skip`；切到另一个不在名单里的应用（使遮蔽应用只在后台仍有可见窗口），再让机器人调 `screenshot` 整屏截图：确认仍被拒并留 `vc.blocked_app_skip`（via=screenshot）；手工把 `voice-blocklist.json` 写坏后按热键或调工具均被拒（fail-closed，按热键留 `vc.blocklist_unavailable`），保存一份合法名单可修复文件；清空名单后按热键可正常进入录音。
  5. 在 `<data_dir>/AI_Gen_Files/` 放若干 `wm-ui-*.png`、`wm-screen-*.png` 与一个其它文件，点「清除留痕截图」：确认卡片占用计数归零、仅 `wm-ui-*.png` 与 `wm-screen-*.png` 被删除、其它文件保留，`bot.log` 有 `vc.trace_shots_clear`。
  6. 退出应用（⌘Q）并重新启动：确认退出过程不崩溃、浮窗恢复。
- **判据**：
  1. 【可观测】关闭开关后进程存活、浮窗销毁且不留残余窗口；⌘Q 退出不产生新的 abrt/SIGABRT 崩溃报告（F-01 修复：`grep -n "teardown_on_exit" src-tauri/src/lib.rs src-tauri/src/voice/pill.rs` 与 `grep -n "restore" src-tauri/src/voice/pill_native.rs` 命中）。
  2. 【可审计】开关切换落 `vc.enable_toggle`；改热键落 `vc.hotkey_change`；切换完成后自动收起落 `vc.auto_collapse_change`，且热键配置损坏时保留原字符串不静默重置默认（`grep -n "stored_hotkey_raw" src-tauri/src/voice/hotkey.rs`）。
  3. 【可核对】浮窗六态与确认卡接线：`grep -n "vc-confirm\|vc-confirm-resolved" src-tauri/src/bot_slash.rs src/components/VoiceControl/useVcPillState.ts` 双向命中；前端 `VcPill` 在收到 `vc-confirm`（或进入回合时由 `vc_pending_confirms` 重查还原）时在浮窗内显示确认卡「待确认：<工具>」（分级徽标、触发原因、可滚动详情、拒绝 / 始终信任 / 确认按钮，可直接点击操作），确认结束收 `vc-confirm-resolved` 清除；浮窗停止走 `grep -n "vc_stop" src-tauri/src/startup/commands.rs src/components/VoiceControl/VcPillWindow.tsx` 命中且返回 0 时恢复可再点；`ui_type` 原始输入只进确认弹窗（主窗口确认框或语音浮窗确认卡）供用户确认，审计/通知/跳过留痕走脱敏详情（`grep -n "private_safe_detail" src-tauri/src/bot_slash.rs src-tauri/src/bot_slash/confirm_meta.rs`）。
  4. 【可核对】遮蔽名单落盘 `<data_dir>/voice-blocklist.json`（整名匹配、大小写不敏感）；名单读不出来 fail-closed（`vc.blocklist_unavailable`）；命中时按下热键不开麦克风、不读控件树也不截图，工具层窗口闸/截图/动作反馈/窗口列表同样拦截（`vc.blocked_app_skip` 审计）；整屏 `screenshot` 按任一可见窗口命中名单即拒（后台窗口也拦，`grep -n "blocked_visible_app" src-tauri/src/vc/blocklist.rs src-tauri/src/bot_desktop.rs` 命中），名单读取失败同样拒绝截图；名单保存留 `vc.blocklist_change`。
  5. 【可观测】留痕截图占用行与磁盘一致，一键清除只动 `AI_Gen_Files/wm-ui-*.png` 与 `wm-screen-*.png`、返回删除张数并留 `vc.trace_shots_clear` 审计。
- **证据**：浮窗待命/录音/待确认/错误态截图 + 设置页「隐私与留痕」卡截图 + `bot.log` 相关事件 grep + `<data_dir>/AI_Gen_Files` 清除前后清单 + 崩溃报告目录无新增
- **失败处置**：关闭仍崩溃先查 `close_window` 是否在 `destroy()` 前调用 `pill_native::restore`（`grep -n "restore" src-tauri/src/voice/pill.rs`）；事件 grep 不到先确认卡片是否过期（事件名在源码改名会由 `audit_acceptance_matrix.py` 拦下）
- **缺口补验**：**L1 已过 + 部分实机（2026-12-25 修复轮 + 真实数据目录）**：L1 已过（`vc::config`、`voice::hotkey`、`vc::blocklist`、`vc::trace_shots`、`bot_ui::tests`、`bot_desktop::tests`、`VoiceControlSection.test.tsx`、`VcPill.test.tsx`、`VcPillWindow.test.tsx`、`useVcPillState.test.ts`）；已实机复验（隔离 HOME）：开关关闭/⌘Q 退出不崩溃（F-01）、设置页隐私与留痕卡保存名单与清除留痕（F-14 界面）；2026-12-25 真实数据目录实机：真实录音态浮窗出现「录音中 0:00 松开发送」（录屏 part-026 帧，`docs/realmachine-voice-2026-12-25.md`），3 轮语音识别成文；仍未实机：完整波形/计时与 60 秒自动收口、同热键停止、录音中关闭开关取消采集、遮蔽名单按下热键与工具层拦截（本轮 `voice-blocklist.json` 不存在）、留痕截图清除复测；P2/P3 整改补可见窗口拦截与 `wm-screen-*.png` 清理（`vc::blocklist` 6 例、`vc::trace_shots` 4 例）。

### ACC-P-37 · 语音模型、音频采集与本地识别

- **SPEC**：6-143
- **层级**：L1+L2（L1 自动化 + L2 实机/手动）
- **前置**：可联网下载模型，或已把三份模型放进 `<data_dir>/voice-models/` / 指定的 `WMESSAGE_VOICE_MODEL_DIR`
- **步骤**：
  1. 设置页 → 语音操控，看三份模型状态行（Silero VAD / SenseVoice-Small / tokens）与汇总就绪状态；触发一次模型下载，观察下载进度与 `.part` 临时文件。
  2. 校验三份文件落位，模拟一次下载失败/损坏（如手工截断）后重试，确认 `.part` 被清理且可重试成功。
  3. 准备 48kHz（或其它受支持采样格式）音频输入，录音后确认重采样到 16k 进入 VAD/ASR 链路，无异常杂音/丢尾。
  4. 在仓库跑黄金向量测试与真模型手动冒烟（可指定 `WMESSAGE_VOICE_MODEL_DIR`）。
  5. 制造一次引擎加载失败（如临时改坏模型路径），恢复后再识别，确认不是永久缓存失败。
- **判据**：
  1. 【可核对】三份模型状态来自 `vc_model_status`，`ready` 仅在 silero + sensevoice + sensevoiceTokens 全就绪时为真；目录解析支持 `WMESSAGE_VOICE_MODEL_DIR` 覆盖（`grep -n "WMESSAGE_VOICE_MODEL_DIR" src-tauri/src/voice/models.rs`）。
  2. 【可核对】下载走 `.part` 流式写盘并同步计算 sha256，校验通过后改名、失败清理残留（`cargo test --lib voice::models` 通过）。
  3. 【可核对】`cargo test --lib voice::asr::tests::golden_fbank_lfr_cmvn_matches_reference` 通过（10 组黄金向量，独立参考脚本 `scripts/gen-voice-asr-golden.py`）；手动：`WMESSAGE_VOICE_MODEL_DIR=<模型目录> cargo test --lib voice::vad::tests::vad_trims_silence_on_synth_audio -- --ignored` 与 `... voice::asr::tests::real_model_pipeline_smoke -- --ignored` 通过。
  4. 【可核对】音频采集支持 cpal 常见采样格式转 f32，非 16k 输入经 6 阶 Butterworth 低通 + 跨回调状态化重采样（`StreamResampler`），分块与整段结果一致且无逐回调丢尾样（`cargo test --lib voice::audio` 通过）。
  5. 【可观测】ASR 引擎只缓存成功加载结果，失败后模型就绪/重试可再次尝试（`grep -n "ENGINE" src-tauri/src/voice/asr.rs` 对照单测 `engine_cache_only_stores_successful_loads`）。
- **证据**：模型状态卡截图 + `<data_dir>/voice-models` 文件清单与大小 + 下载失败重试日志 + 黄金向量/真模型冒烟测试输出
- **失败处置**：模型状态不对先看 `vc_model_status` 返回与 `voice-models/` 实际文件；真模型冒烟报「模型未下载」时设置 `WMESSAGE_VOICE_MODEL_DIR` 指向已下载目录；黄金向量失败先重跑 `python3 scripts/gen-voice-asr-golden.py` 对照 fixture 是否被改动
- **缺口补验**：**L1 已过 + 部分实机（2026-12-25）**：L1 已过（`voice::models`、`voice::audio`、`voice::asr` 黄金向量；真模型 VAD/ASR 冒烟在隔离模型目录实测通过）；2026-12-25 真实数据目录实机：真实麦克风 3 轮语音均识别成文且 `vc.turn_start chars=9/21/5` 与文本长度一致，录屏 part-026 帧见「录音中 0:00 松开发送」，证明真实采集/识别链路走通（详见 `docs/realmachine-voice-2026-12-25.md`）；仍待补：设置页下载流程与失败/损坏重试观察、60 秒自动收口实机观察。

### ACC-P-38 · 语音会话执行口径与确认底线

- **SPEC**：6-144
- **层级**：L1+L2（L1 自动化 + L2 实机）
- **前置**：UI 自动化总开关已开、语音操控已开、模型就绪、麦克风可用；准备一个可信应用窗口与一个含「发送 / 删除 / Place order」等不可逆控件或无标题控件的界面
- **步骤**：
  1. 按住热键说一条桌面操作指令，松开识别后进入语音回合；观察 `bot.log` 出现 `vc.turn_start`，无截图时出现 `vc.capture_skipped`，模型看到前台窗口上下文。再测焦点在 wmessage 自身窗口（主窗口或「语音操控」设置窗）时按住热键说「打开浏览器」：确认不再报「看不到前台窗口」，`bot.log` 出现 `vc.capture_skipped | reason=own_window`，模型收到无上下文说明并按指令用 `open_url` 等完成。
  2. 让语音会话尝试调用桌面组之外的工具（如文件/网络类）：确认被范围闸拒绝，`bot.log` 有 `vc.scope_denied`。
  3. 在可信应用内对不可逆控件（含英文短语 `Place order`）或无标题控件触发点击/输入：确认弹确认卡只在语音浮窗内呈现——主窗口不被带到前台也不弹 ConfirmMap，系统通知出现，浮窗显示确认卡「待确认：<工具>」与分级/原因/详情（`vc-confirm` 携带完整详情与 `kind/reason/severity/trustApp`），`bot.log` 有 `vc.confirm_required`；确认卡按原因显示分级与原因行——不可逆动作 / 回车为「高危」，名单外应用 / 无标题控件为「需确认」；名单外应用确认卡可点「始终信任「<应用名>」」把系统上报应用名/应用标识写入名单（语音底线仍照旧叠加）；`ui_type` 的语音确认卡显示完整原始输入，而系统通知、审计与跳过留痕只显示脱敏详情（「输入内容已隐去（在确认弹窗中查看）」）；拒绝后动作未执行且浮窗确认卡清除（`vc-confirm-resolved`）；全程主窗口 ConfirmMap 不出现（`bot_pending_confirms` 不含语音会话）。
  4. 连续语音两轮：前一轮结束后立刻开始新轮（或观察同一会话迟到事件），确认浮窗不把旧回合 delta/终稿渗入新回合；检查流日志信封含 `voiceTurnId`。
  5. 运行中同热键停止：已绑定语音回合按同热键触发停止（守卫创建前到达的请求 10 秒内暂存消费；未绑定回合忽略按下）；浮窗停止按钮调 `vc_stop`，返回 0 时恢复可再次点击；运行中超 180 秒由超时看门狗强制停止并留 `vc.turn_timeout`（可用单测/缩短时钟验证，实机如能等待则等待）。
  6. 语音会话里让模型调 `ui_type`、`ui_batch`（含 `ui_type` 步骤）与 `hand_off_to_chat`：确认 `bot-tool-running.args_preview`、`bot-tool-done.args`、`tool.call` 入参预览、trace span 与主循环审计事件中这些工具的识别文本参数统一显示为「〔语音输入已脱敏〕」，实际执行、模型可见结果与落盘凭证仍是原文；`bot.log` 与 trace 里搜不到完整的识别输入文本。
- **判据**：
  1. 【可审计】语音回合开始/无截图/跳过上下文分别有 `vc.turn_start` / `vc.capture_skipped`（`reason` 为 `screenshot_unavailable` / `own_window` / `no_foreground`）；焦点在 wmessage 自身窗口或桌面无外部窗口不阻断回合（不再报「看不到前台窗口」）；非桌面工具被拒有 `vc.scope_denied`。
  2. 【可核对】确认底线：不可逆词表大小写不敏感含英文短语（`place order` 等）、判定材料含控件 title/description/role/value、不可信应用或无标题控件一律确认；确认原因与分级按 `confirm_reasons_follow_confirm_policy`（不可逆 / 回车为 high，名单外应用 / 无标题控件为 normal），`cargo test --lib vc::policy`、`cargo test --lib bot_ui::tests` 与 `npx vitest run src/components/ConfirmMap/ConfirmMap.test.tsx src/components/VoiceControl/VcPill.test.tsx` 通过。
  3. 【可观测】语音会话确认只由语音浮窗呈现：先查 `vc-pill` 可见性（不可见则拒绝且不发 `vc-confirm`），再入确认表并 `emit_to("vc-pill", "vc-confirm", ...)`（载荷含 `id/tool/detail/kind/reason/severity/trustApp/sessionId/turnId`，详情为完整文本供确认卡展示）并发系统通知（脱敏详情），留 `vc.confirm_required`；语音会话不置前主窗口、不广播 `bot-confirm`（主窗口 ConfirmMap 不弹）；确认结束发 `vc-confirm-resolved`；`vc_pending_confirms`（只含语音会话）与 `bot_pending_confirms`（只含普通会话）按呈现宿主分流；`grep -n "notify_voice_confirm\|get_webview_window(host_window)\|private_safe_detail\|vc-confirm-resolved\|vc_pending_confirms" src-tauri/src/bot_slash.rs src-tauri/src/bot_slash/confirm_meta.rs` 命中且宿主可见性检查在发通知与发事件之前；`cargo test --lib -- voice_confirm pending_confirms` 通过。
  4. 【可核对】计划超时 `VC_TURN_TIMEOUT_SECS=180`、改动动作上限 `VC_MAX_MUTATING_ACTIONS=12` 在 `src-tauri/src/bot/constants.rs` 与 SOP 常量表一致；到点停止留 `vc.turn_timeout`（`grep -n "vc.turn_timeout" src-tauri/src/bot_slash.rs`）；`vc_stop` 命令与 `VoiceTurnGuard` 收尾清理暂存停止请求有测试（`cargo test --lib -- voice:: bot_slash::`）。
  5. 【可核对】信封 `voiceTurnId` 围栏：`cargo test --lib bot::stream_log`、`cargo test --lib voice::`、`npx vitest run src/components/VoiceControl/useVcPillState.test.ts src/components/VoiceControl/VcPill.test.tsx` 通过。
  6. 【可核对】语音输入脱敏：`cargo test --lib bot::dispatch` 通过（`redact_voice_args_masks_dictated_text_only` 覆盖 `ui_type` 的 `text`、`ui_batch` 步骤的 `text`、`hand_off_to_chat` 的 `request` 与 `context` 替换及其它工具原样）；`grep -n "redact_voice_args" src-tauri/src/bot/dispatch.rs src-tauri/src/bot_model_loop/core.rs` 命中；实际执行与模型可见结果仍用原文。
- **证据**：`bot.log` 事件 grep + 语音浮窗确认卡（分级 / 原因 / 详情 / 按钮）与系统通知截图 + 流日志 `voiceTurnId` 片段 + 拒绝后界面无变化截图
- **失败处置**：确认不弹先查是否语音会话（`is_vc_session`）与呈现宿主可见性（语音查 `vc-pill`，普通查 `main`）；主窗口误弹查 `bot-confirm` 是否只在普通分支广播、`bot_pending_confirms` 是否过滤 `voice`；范围闸放行错先核对 `src-tauri/src/bot/dispatch.rs` 闸序；事件 grep 不到先跑 `python3 -m pytest tests-audit/audit_acceptance_matrix.py -q` 排除卡片过期
- **缺口补验**：**L1 已过 + 部分实机（2026-12-25 真实数据目录）**：L1 已过（`vc::policy`、`vc::runner`、`vc::context`（含 `own_window`/`no_foreground` 跳过）、`bot_ui::tests`、`bot_desktop::tests`、`bot_slash::`（含 `voice_confirm_tests` 3 例、`pending_confirms_split_voice_and_main_hosts`）、`stream_log::`、`voice::`、`useVcPillState.test.ts`、`VcPill.test.tsx`（含确认卡分级/始终信任/文件访问/提交失败/重查还原）、`VcPillWindow.test.tsx`（`bot_confirm_response` 链路））；实机已验证（`docs/realmachine-voice-2026-12-25.md`，记录早于本轮「确认只显示在语音浮窗并可操作」改造，当时为新旧口径对照：主窗口置前 + 确认窗 + 浮窗「待确认：…（请到主窗口确认）」）：步骤 1 焦点在 wmessage 主窗口说「你好，打开浏览器。」→ `vc.capture_skipped | reason=own_window` → `vc.turn_start` → `open_url https://www.bing.com` → 回复成功（自身窗口误报修复复验通过）；步骤 2 `web_search` 被范围闸拒（`pre_execute.deny` + `vc.scope_denied | tool=web_search`），模型改用桌面工具完成「看新闻」；步骤 3 部分：4 次 `vc.confirm_required`（`ui_scroll` ×1、`ui_click` ×3），录屏帧确认当时主窗口置前 + 确认窗 + 浮窗待确认，批准后动作执行、浮窗待确认清除（part-024/025/027/030 帧）；步骤 4 部分：三轮语音连续执行无串轮；步骤 5 未测。本轮改造待实机复验：语音浮窗确认卡呈现与按钮操作（拒绝 / 确认 / 始终信任 / 文件访问三选一）、主窗口不置前不弹窗、`vc-confirm` 分级元数据、`ui_type` 完整详情仅进确认卡而审计/通知脱敏、`vc_pending_confirms` 重查还原。仍待实机：系统通知横幅、`ui_type` 脱敏（本轮无 ui_type 调用）、拒绝路径、`vc-confirm-resolved` 前端事件直接观测、同热键/`vc_stop` 停止、180 秒超时；实测新发现「关闭网页」失败（VC-19）与外部 Chrome 前台 `reason=screenshot_unavailable`（VC-20）。

### ACC-P-39 · 桌面动作批次 ui_batch

- **SPEC**：6-145
- **层级**：L1+L2（L1 自动化 + L2 实机）
- **前置**：UI 自动化总开关已开；准备一个前台目标窗口；可经由普通聊天或语音会话让模型生成 `ui_batch` 调用
- **步骤**：
  1. 让模型对已看清目标的窗口下发一批 2–3 步确定性动作（如 activate_window → ui_click → ui_type）：观察逐步执行与浮窗「批量操作 i/n」字幕，事件 `bot-ui-step` 先 running 后终态。
  2. 下发一批含非法步骤（如 13 步、未知 action、ui_type 带换行、缺 windowId）：确认整批预检失败、零动作执行、零步骤事件。
  3. 下发一批首步会被拒绝（如不可信应用未确认或敏感控件）：确认首步拒绝后余步标记 skipped，批次停住不再执行后续步骤。
  4. 确认批内步骤不各自触发动作反馈、整批结束只对最后成功步骤窗口附一次树差分 + settle 终帧截图（模型能看图且本轮额度未用尽；见 6-150 / ACC-P-44）；`ui_batch` 在工具表中登记为变更类且 schema 含 1..12 步。
- **判据**：
  1. 【可核对】`cargo test --lib bot_ui::batch::tests` 通过（预检整批拒绝零执行、schema/注册表契约、拒绝零步骤事件、步进事件与首错停止）。
  2. 【可观测】实机浮窗出现「批量操作 i/n」字幕，事件 `bot-ui-step` 载荷含 `index/total/action/status/detail`，`grep -n "bot-ui-step" src-tauri/src/bot_ui/batch.rs` 命中。
  3. 【可核对】每步经既有总开关 / 窗口闸 / 确认底线 / 前台 / 敏感控件 / 语音预算校验，首错或被拒即停且余步 `skipped`；批内步骤关闭逐步反馈，整批结束只对最后成功窗口附一次动作反馈（详见 6-150 / ACC-P-44）。
  4. 【可核对】`ui_batch` 已登记进 `TOOLS_TABLE`（mutating）与工具 schema，`grep -n "ui_batch" src-tauri/src/bot/registry/schemas.rs src-tauri/src/bot/registry/handlers.rs` 命中。
- **证据**：浮窗批量字幕截图 + `bot.log` / `bot-ui-step` 事件片段 + 非法批次拒绝文本 + 批次结果工具输出
- **失败处置**：批次不执行先看总开关与窗口授权开场白；步骤事件缺失先核对 `src-tauri/src/bot_ui/batch.rs` 事件载荷字段；schema 失败跑 `cargo test --lib bot_ui::batch::tests::schema_and_registry_registration_match_batch_contract`
- **缺口补验**：**L1 已过 + 部分实机（2026-12-25 真实数据目录）**：L1 已过（`bot_ui::batch::tests` 6 例、`useVcPillState.test.ts` 批量字幕）；实机已验证（`docs/realmachine-voice-2026-12-25.md`）：语音「看新闻」轮触发 2 次 `ui_batch`——批 1 两步（`activate_window` + `ui_scroll`）经确认后 2/2 完成，录屏 part-024 20.9s 帧见浮窗「批量操作 1/2：切换窗口…」；批 2 首步 `ui_click` 目标「不用了」找不到被拒，第 2 步 `skipped`（已执行 1 步），验证首错即停与余步 skipped；仍待实机：非法批次（13 步/未知 action/换行/缺 windowId）整批预检拒绝、批量终帧附图（6-150）、`bot-ui-step` 前端事件运行时观测（L1 背书）。

### ACC-P-40 · 语音操控独立 Agent 身份与独立会话

- **SPEC**：6-146
- **层级**：L1+L2（L1 自动化 + L2 实机）
- **前置**：语音操控与 UI 自动化总开关已开、语音模型就绪；准备模型库条目与一份可写 `voiceModelId` 的 `bot-config.json`
- **步骤**：
  1. 只开语音操控（不打开任何聊天会话），按热键说一条桌面指令：确认识别后自动创建或复用独立语音会话（初始占位标题「语音操控」，首轮转录落库前自动改写为转录首个非空行、超 20 字符第 20 位用省略号；库中 `bot_sessions.session_kind='voice'`），聊天列表不出现该会话，当前聊天会话不被占用或污染；10 分钟空闲内重复语音复用同一会话，超时或会话行被删后下一次语音新建。
  2. 语音回合观察模型可用工具：只有桌面组 + `ask_user` / `get_current_time` / `activate_tools` / `hand_off_to_chat`；文件/网络/任务/子 agent 类工具与 MCP 工具不在 schema 里，强行下发也被范围闸拒绝（`vc.scope_denied`）。打开聊天工具休眠组开关时，语音桌面工具仍可直接调用。
  3. 让语音会话执行两步桌面操作：确认模型按「看后动、一步一动作」走（多步用 `ui_batch`）、回复简短纯文本；语音请求里不出现聊天记忆/摘要/技能清单/计划/子 agent 摘要；历史只带最近 10 条且以用户消息开头。
  4. 在 `bot-config.json` 设置 `voiceModelId` 为模型库中已验证可用的条目并发起一次语音：`bot.log` 出现 `voice.model_override`，请求改走该模型；再改成不存在的 id 或未验证厂商条目：`bot.log` 分别出现 `voice.model_resolve_failed` / `voice.model_vendor_not_verified`，语音回退主模型仍能完成；设置页保存一次配置后磁盘 `voiceModelId` 不被清掉。
  5. 普通聊天会话发消息：仍走聊天档（`SYSTEM_PROMPT`、记忆/摘要/技能/计划照旧），且不会因为存在语音会话而串历史。
- **判据**：
  1. 【可核对】语音档提示词与工具面：`cargo test --lib bot::agent_profile`、`cargo test --lib prompts::voice`、`cargo test --lib bot::registry::registry_tests`、`cargo test --lib bot::registry::groups` 通过；`grep -n "VOICE_SYSTEM_PROMPT" src-tauri/src/prompts/voice.rs src-tauri/src/bot/agent_profile.rs src-tauri/src/bot_chat/flow.rs` 命中。
  2. 【可核对】语音会话独立：`cargo test --lib db::bot_sessions`、`cargo test --lib db::tests::pragmas`、`cargo test --lib vc::runner` 通过（`session_kind='voice'` 持久化且不进聊天列表、旧库补列幂等、空闲窗口复用与轮换、默认占位标题只改写一次且仅 voice 会话）；`grep -n "retitle_voice_session\|voice_session_title" src-tauri/src/vc/runner.rs src-tauri/src/vc/fastpath.rs` 命中；`grep -n "vc_voice_session" src-tauri/src/startup/commands.rs src-tauri/src/vc/runner.rs src/components/VoiceControl/useVcVoiceSend.ts` 命中。
  3. 【可核对】语音模型覆盖：`cargo test --lib bot_model_loop::shell::voice_model_tests` 通过；`grep -n "voice.model_override\|voice.model_resolve_failed\|voice.model_vendor_not_verified" src-tauri/src/bot_model_loop/shell.rs` 命中；设置保存保留 `voiceModelId` 由 `cargo test --lib bot::config::commands` 覆盖。
  4. 【可核对】前端语音发送不依赖聊天会话：`npx vitest run src/components/ChatPanel/ChatPanel.voice.test.tsx` 通过（独立会话发送、未开聊天会话也可发、会话准备失败 `no_session`、并发 `busy`、后端 `busy`、抛错 `failed`、旧载荷忽略）。
- **证据**：`bot.log` 事件 grep（`voice.model_override` 等）+ 语音会话行（`session_kind='voice'`）与聊天列表对比截图 + 语音/聊天请求日志对比 + `bot-config.json` 保留 `voiceModelId` 片段
- **失败处置**：语音工具面没收窄先看 `bot/registry/schemas.rs` 的 `tools_json_for` 与 `agent_profile.rs`；语音串到聊天会话先查前端是否走 `useVcVoiceSend.ts` 的 `vc_voice_session`；模型覆盖没生效先看 `bot.log` 三条 `voice.model_*` 事件与模型库条目厂商是否已验证
- **缺口补验**：**L1 已过**（`bot::agent_profile`、`prompts::voice`、`bot::registry::registry_tests`、`bot::registry::groups`、`bot_model_loop::shell::voice_model_tests`、`db::bot_sessions`、`db::tests::pragmas`、`vc::runner`、`ChatPanel.voice.test.tsx`）；缺实机：真实语音轮走独立会话与 `voiceModelId` 覆盖、聊天列表隐藏与 10 分钟轮换观察

### ACC-P-41 · 语音操控任务转交与语音记录

- **SPEC**：6-147
- **层级**：L1+L2（L1 自动化 + L2 实机）
- **前置**：语音操控与 UI 自动化总开关已开、语音模型就绪、聊天模型配置可用；可观察 `bot.log` 与主窗口界面
- **步骤**：
  1. 检查工具面：语音会话 schema 含 `hand_off_to_chat`，聊天会话 schema、组挂载与子 agent 白名单不含该工具；普通聊天会话里强制下发 `hand_off_to_chat` 应被拒并落 `voice.handoff_denied`。
  2. 语音会话里说一件桌面做不了的复杂任务（如查网上资料整理成文档 / 建任务卡）：确认模型调用 `hand_off_to_chat` 后先弹语音浮窗确认卡（不置前主窗口）——详情清楚展示任务预览与「附带上下文：是（N 字屏幕/对话背景）/否」，浮窗转确认卡且 `bot.log` 出现 `vc.confirm_required`；先在确认卡点「拒绝」：`bot.log` 出现 `voice.handoff_rejected`、不建会话、不扣每轮额度，语音回合如实回复已取消；再发起一次并点「确认」：`bot.log` 出现 `voice.handoff_to_chat`（带源语音会话与目标聊天会话 id），主窗口聊天列表出现新会话「语音转交：…」但不自动切走当前视图/会话；语音回合立即回复「已交给聊天助手，完成后可在聊天里查看」。同一轮语音指令里模型若再次调用 `hand_off_to_chat`：不再弹确认卡，直接被拒并落 `voice.handoff_denied`（reason=turn_limit）。
  3. 打开该新聊天会话（或等其后台完成）：确认任务正文与补充背景已写入首条用户消息，聊天助手按聊天档（完整提示与工具面）继续执行并落库；若建会话失败会向语音模型返回转交失败并落 `voice.handoff_failed`；若后台回合失败或 busy，`bot.log` 出现 `voice.handoff_failed`（只审计，不返回给已收尾的语音回合）。
  4. 主窗口左侧导航进入「语音记录」：确认列出 `session_kind='voice'` 会话（倒序、不混入聊天会话），点选可看该会话的用户指令与助手回复；新消息到达时只有 `bot-msg-upserted` 携带 `sessionKind='voice'` 才刷新列表与当前详情（聊天会话的 upsert 事件不触发刷新）；列表或详情失败时显示错误与「重试」按钮，点重试重新加载；无语音记录时显示「暂无语音记录」空态；点「删除这条」经确认后删除当前记录（取消则不动）并清空详情，点「清空全部」经确认后按条数清空全部语音记录，`bot.log` 均出现 `vc.voice_records_delete`（单删 `scope=single/removed=1/session`，清空 `scope=all/removed=N`，仅 `removed>0` 审计），语音回合进行中删除/清空被拒（`VC_BUSY`）且失败文案含原因。
  5. 语音胶囊执行中/完成态点「在主窗口查看」：确认主窗口被唤回并切到「语音记录」页且自动选中该语音会话（`vc-open-record` 事件带 `sessionId`）；从其他视图再次点胶囊可重复定位。
- **判据**：
  1. 【可核对】`cargo test --lib bot::tools::handoff`、`cargo test --lib vc::tests::handoff_budget_enforces_and_resets`、`cargo test --lib bot::agent_profile`、`cargo test --lib bot::registry::registry_tests`、`cargo test --lib bot::registry::groups` 通过；`grep -n "hand_off_to_chat" src-tauri/src/bot/registry/schemas.rs src-tauri/src/bot/registry/handlers.rs src-tauri/src/prompts/voice.rs src-tauri/src/vc/scope.rs` 命中且 `grep -n "VOICE_ONLY_TOOLS" src-tauri/src/bot/registry/schemas.rs src-tauri/src/bot/agent_profile.rs` 命中。
  2. 【可审计】转交成功落 `voice.handoff_to_chat`、建会话/后台失败落 `voice.handoff_failed`、非语音强调用或超每轮上限落 `voice.handoff_denied`、用户拒绝/确认未通过落 `voice.handoff_rejected`（`grep -n "voice.handoff_to_chat\|voice.handoff_failed\|voice.handoff_denied\|voice.handoff_rejected" src-tauri/src/bot/tools/handoff.rs` 命中）；新聊天会话广播 `chat-session-added` 且前端只入列（`grep -n "chat-session-added" src-tauri/src/bot/tools/handoff.rs src/components/ChatPanel/ChatPanel.tsx` 命中）。
  3. 【可核对】语音记录后端命令与前端页：`cargo test --lib db::bot_sessions`（8 例）、`npx vitest run src/components/VoiceControl/VoiceRecordsPage.test.tsx`（10 例）通过；`grep -n "vc_voice_sessions_load\|vc_voice_record_delete\|vc_voice_records_clear" src-tauri/src/startup/commands.rs src-tauri/src/db/bot_sessions.rs src/components/VoiceControl/VoiceRecordsPage.tsx` 命中。
  4. 【可核对】胶囊「在主窗口查看」发 `vc-open-record` 打开语音记录并定位：`cargo test --lib voice::pill`、`npx vitest run src/App.navigation.test.tsx` 通过；`grep -n "vc-open-record" src-tauri/src/voice/pill.rs src/App.tsx` 命中。
  5. 【可核对】转交前确认与每轮 1 次上限：`cargo test --lib bot::tools::handoff` 通过（确认详情展示任务与上下文有无/字数、超限短路、未确认拒绝不扣额度、源码守卫「查额度 → 确认 → 扣额度 → 建会话」顺序）；`cargo test --lib vc::tests::handoff_budget_enforces_and_resets` 通过；`grep -n "ask_user_confirm\|VC_MAX_HANDOFFS_PER_TURN\|voice.handoff_rejected" src-tauri/src/bot/tools/handoff.rs src-tauri/src/bot/constants.rs` 命中。
  6. 【可核对】语音记录删除/清空与刷新过滤：`cargo test --lib db::tests::session` 通过（`voice_records_delete_and_clear_only_touch_voice_sessions`：非 voice 删除被拒、单删/清空只删 voice 会话并级联消息、聊天会话与消息保留）；`cargo test --lib db::bot_sessions` 通过（新命令注册、默认标题只改 voice 占位）；`npx vitest run src/components/VoiceControl/VoiceRecordsPage.test.tsx` 通过（确认/取消/失败/清空/重试、只响应 `sessionKind='voice'` 事件）；`grep -n "vc.voice_records_delete" src-tauri/src/db/bot_sessions.rs` 与 `grep -n "sessionKind" src-tauri/src/bot_chat.rs src/components/VoiceControl/VoiceRecordsPage.tsx` 命中。
- **证据**：语音转交轮 `bot.log` 事件 grep（含 `vc.confirm_required`/`voice.handoff_rejected`/`voice.handoff_to_chat`）+ 语音浮窗确认卡详情截图（任务与是否附带上下文）+ 新聊天会话首条消息与聊天列表截图 + 语音记录页列表/详情截图（含胶囊定位后）+ 非语音强调用与超每轮上限被拒日志/单测输出
- **失败处置**：转交不生效先确认当前回合是语音会话（`is_vc_session` 在册）与模型工具 schema 是否含 `hand_off_to_chat`；确认卡未弹先查 `call_hand_off_to_chat` 是否传 `ctx.interactive`、会话是否在 `VC_SESSIONS` 在册与语音浮窗 `vc-pill` 是否可见；同轮第二次未被拒查 `vc/mod.rs` 的 `handoff_counts` 与 `reset_turn_budget`/`unregister_vc_session` 清账；新会话未入列查 `chat-session-added` 广播与 ChatPanel 订阅；语音记录页空白先看 `vc_voice_sessions_load` 是否注册与返回；胶囊点按未定位先查 `vc_pill_open_main` 是否发 `vc-open-record` 与 App 监听
- **缺口补验**：**L1 已过**（`bot::tools::handoff` 10 例、`vc::tests` 转交每轮预算、`prompts::voice`、`bot::agent_profile`、`bot::registry::registry_tests`、`bot::registry::groups`、`db::bot_sessions` 8 例、`db::tests::session` 4 例、`voice::pill`、`VoiceRecordsPage.test.tsx` 10 例、`ChatPanel.voice.test.tsx`、`App.navigation.test.tsx`、`VcPill.test.tsx`（确认卡）/`VcPillWindow.test.tsx`（应答链路））；缺实机：语音记录页单删/清空确认与失败路径、真实语音轮调用 `hand_off_to_chat` 时语音浮窗确认卡（任务与是否附带上下文、不置前主窗口）与拒绝/批准两条路径、同轮第二次转交被拒、转交并在聊天后台完成、聊天列表入列与后台失败 `voice.handoff_failed` 观察、语音记录页与胶囊定位实机验证、非语音强调用拒绝实机复验

### ACC-P-42 · 语音操控本地命令快车道

- **SPEC**：6-148
- **层级**：L1+L2（L1 自动化 + L2 实机）
- **前置**：语音操控与 UI 自动化总开关已开、语音模型与聊天模型可用；至少有一个外部应用窗口；可观察 `bot.log`、浮窗与语音记录页
- **步骤**：
  1. 语音说一句整句切换窗口（如「切到 Chrome」「回到 Finder」「切换到微信窗口」）：确认浮窗直接给出「已切换到…」完成态，不出现模型请求/思考过程；`bot.log` 出现 `vc.turn_start`（带 `fast=true`）、快车道经 dispatch 的 `tool.call` / `tool.return` 配对（`tool_call_id=fastpath-<turnId>`）与 `vc.fast_path`（`command=switch_window`），当前语音会话出现用户行与助手行且标题自动改为该句首个非空行（≤20 字），语音记录页可见。
  2. 语音说滚动指令（「往下滚」「往下滚动 10 行」「上一页」「滚到底」）：确认前台外部窗口中心按对应行数滚动（默认 5 行、一页 20 行、到底/到顶 30 行、单次上限 30 行），`bot.log` 出现 `vc.fast_path`（`command=scroll`）；无前台外部窗口时回落模型回合。
  3. 语音说一句不命中整句的指令（如「帮我打开计算器」「往下滚然后点击确定」）：确认走正常语音模型回合（不出现 `fast=true`，有模型请求与工具调用路径）。
  4. 制造两扇同名应用窗口且都不在前台，语音说「切到该应用」：确认快车道不执行、回落模型回合；关闭 UI 自动化总开关后说「往下滚」：确认按错误码 `VC_UI_AUTOMATION_OFF` 拒绝且不登记语音会话；在设置页把 `ui_scroll` 的 per-tool 规则设为 `deny` 后说「往下滚」：确认快车道回落模型并由正常工具闸按规则拒绝（`tool_rule.hit`）。
  5. 前台窗口在遮蔽名单内时说「往下滚」：确认仍按工具层遮蔽拦截并审计 `vc.blocked_app_skip`，不绕过遮蔽名单。
  6. 快车道命中后在落行前按同热键停止（或单测模拟停止位）：确认输出「⏹ 已停止」、`vc.fast_path` 的 `result=stopped` 且不执行工具；快车道执行中途停止时由预先创建的 `StopGuard` 与语音计时器覆盖；观察 trace 记录（span 带 `fastpath-<turnId>` 且 `turn` 为空），确认快车道不再绕过 `tool.call` / `tool.return`。
- **判据**：
  1. 【可核对】`cargo test --lib vc::fastpath` 通过（9 例：切窗口/滚动中英文与中文数字解析、默认 5 行/一页 20 行/上限 30 行、完全相等 > 应用包含 > 标题包含、平票唯一前台破平局、滚动取前台窗口、规则 deny/ask 回落、未命中与 UI 总开关未开分支、停止位零副作用回落、接线守卫断言 `execute_tool_fast_path` / `StopGuard` / `retitle_voice_session` 与顺序）；`grep -n "parse_fast_command\|try_voice_fast_path" src-tauri/src/vc/fastpath.rs src-tauri/src/bot_chat.rs` 命中。
  2. 【可核对】快车道不读屏不调模型：`cargo test --lib vc::runner` 通过（9 例）；`grep -n "begin_vc_fast_turn" src-tauri/src/vc/runner.rs src-tauri/src/vc/fastpath.rs` 命中，`grep -n "retitle_voice_session" src-tauri/src/vc/runner.rs src-tauri/src/vc/fastpath.rs` 命中，且 `grep -n "try_voice_fast_path\|begin_vc_turn\|StopGuard::new\|start_voice_turn_timer" src-tauri/src/bot_chat.rs` 可见 `StopGuard`/计时器与快车道都排在正常语音回合装配之前。
  3. 【可核对】经完整 dispatch 复用全链闸与审计：`grep -n "execute_tool_fast_path" src-tauri/src/vc/fastpath.rs src-tauri/src/bot/dispatch.rs` 命中；`grep -n "VcUiAutomationOff" src-tauri/src/vc/fastpath.rs` 命中；per-tool 规则预检 `grep -n "tool_rule_for\|rule_permits_fast_path" src-tauri/src/vc/fastpath.rs` 命中且 deny/ask 回落由 `cargo test --lib vc::fastpath` 覆盖；`grep -n "tool.call\|tool.return" src-tauri/src/bot/dispatch.rs` 命中（快车道走 dispatch 同源钩子/规则/trace）；未命中/找不到/有歧义返回 `None` 且不登记会话由同组测试覆盖。
  4. 【可审计】命中执行落 `vc.fast_path`（`grep -n "vc.fast_path" src-tauri/src/vc/fastpath.rs` 命中）；回合终态与落行同正常回合同序（`grep -n "finish_completed_unconditional\|emit_row_upserted" src-tauri/src/vc/fastpath.rs src-tauri/src/voice/mod.rs` 命中）；自动标题改写与落行前停止（`grep -n "retitle_voice_session" src-tauri/src/vc/fastpath.rs`、`grep -n "已停止" src-tauri/src/vc/fastpath.rs` 命中）。
- **证据**：浮窗与语音记录页截图 + `bot.log` 中 `vc.turn_start`/`vc.fast_path` grep + 未命中回落模型回合日志 + 关闭 UI 总开关错误码
- **失败处置**：说了指令仍进模型先查整句是否命中（长句、带宾语「把页面往下滚」或多步指令当前回落模型）与 `bot_chat` 是否带 `voiceTurnId`；命中但窗口没动看 `vc.fast_path` 的 `result` 与工具层拒绝/遮蔽原因；滚动找不到目标确认有前台外部窗口（不含 wmessage 自身窗口）
- **缺口补验**：**L1 已过**（`vc::fastpath` 9 例、`vc::runner` 9 例、`voice::tests::voice_turn_guard`、`bot_chat::user_turn_tests`）；缺实机：真实语音走快车道切窗口/滚动不调模型、未命中与窗口歧义回落模型、UI 总开关未开 `VC_UI_AUTOMATION_OFF` 拒绝、快车道落行前/执行中停止与 trace 记录

### ACC-P-43 · 语音操控操控模型设置与视觉探针

- **SPEC**：6-149
- **层级**：L1+L2（L1 自动化 + L2 实机）
- **前置**：语音操控已开、UI 自动化总开关已开、麦克风与语音模型就绪、模型库至少有一个能看图的视觉模型与一个不能看图的模型；可观察 `bot.log`、设置页、`bot-config.json`、语音胶囊浮窗与语音记录页
- **步骤**：
  1. 设置页 → 语音操控 → 「操控模型与视觉探针」：确认下拉首项为「跟随主模型」并列出模型库条目（停用条目禁用且带「已停用」）；选择一个非空条目：确认 `bot-config.json` 的 `voice_model_id` 写入该条目 id、`bot.log` 出现 `vc.voice_model_change`；再选回「跟随主模型」确认键值清空；把 `voice_model_id` 手工改成库中不存在的 id 后打开设置页：确认显示「当前条目已不存在（id）」且对不存在/停用条目的保存被拒（`InvalidArgument`，`field=entryId`）；重复保存当前已选条目不再新增 `vc.voice_model_change`。
  2. 点「测试视觉能力」：设置页每次手动测试都传 `force=true`（忽略缓存重探）。对能看图的模型确认结果文案显示能看图（测试图为两张数字图片 7 与 3），`bot.log` 出现 `vc.probe_model`（`source=manual`、`sees_image=true`、`cached=false`）；在模型未改动的条件下由自动路径（如触发一次语音回合）验证缓存命中时审计 `cached=true`；手动再点一次应重新探测（结果不标「（缓存）」且审计仍 `cached=false`）；换不能看图的模型确认显示「不能看图：…」；制造一次网络/HTTP 失败（如临时把该厂商 base URL 改成不可达地址或断网）确认探针报错（`role=alert` 文案含失败原因），恢复后再点可重新探测成功且不沿用失败缓存；若此前已有成功缓存，重测失败时旧缓存保留。
  3. 把操控模型设为探针判定不能看图的模型，按住热键说一条真实语音指令（如「打开设置」）：确认本轮不向模型附加截图、`bot.log` 出现 `vc.probe_model`（`source=auto`）与 `vc.vision_fallback`，模型仍凭控件树文本完成或如实汇报；浮窗执行中卡片与完成卡片显示「当前模型（…）不支持看图，本轮只用控件树文本」，会话末条用户消息带〔视觉降级〕说明。
  4. 把操控模型切回能看图的模型（或「跟随主模型」）再发起一次语音：确认恢复附带截图、不再出现 `vc.vision_fallback` 与降级说明；新一轮语音开始时上一轮降级说明已清空。
  5. 制造一次探针失败（不可达 base URL 或超时）后发起语音：确认本轮保守降级且浮窗显示「视觉探针失败（…），本轮只用控件树文本」，恢复后下一轮自动重试探测并恢复正常；再把 `voice_model_id` 指向缺 key 或厂商未验证的条目：确认目标解析失败保持原行为（照常尝试附图，不发降级说明）。
- **判据**：
  1. 【可核对】`cargo test --lib vc::model` 通过（12 例：双图 7/3 严格顺序回复判定（拒绝词优先、错答/漏答/顺序反判否定）、条目顺序与停用标记、非法/停用条目拒绝、探针缓存键归一化、force 重测忽略缓存且成功覆写/失败保留旧缓存、8 秒超时、OpenAI/Anthropic 双图请求与响应解析、失败不缓存、降级决策与说明、三命令注册/接线/事件字面量）；`cargo test --lib bot_chat::inject` 通过（10 例，含末条用户消息文本与多模态形态追加降级说明）；`grep -n "vc_voice_model_get\|vc_voice_model_set\|vc_probe_model" src-tauri/src/vc/model.rs src-tauri/src/startup/commands.rs src/components/VoiceControl/VoiceControlSection.tsx` 命中。
  2. 【可审计】改操控模型落 `vc.voice_model_change`、每次探测落 `vc.probe_model`、自动降级落 `vc.vision_fallback`（`grep -n "vc.voice_model_change\|vc.probe_model\|vc.vision_fallback" src-tauri/src/vc/model.rs` 命中）；设置保存保留 `voice_model_id`（`grep -n "voice_model_id" src-tauri/src/bot/config/commands/sanitize.rs src-tauri/src/vc/model.rs` 命中）。
  3. 【可观测】降级说明同时落审计与前端广播：`grep -n "vc-vision-fallback" src-tauri/src/vc/model.rs src/components/VoiceControl/useVcPillState.ts` 命中；浮窗执行中与完成卡片都渲染说明（`grep -n "visionNote" src/components/VoiceControl/useVcPillState.ts src/components/VoiceControl/VcPill.tsx` 命中），且仅同会话同 turn 生效、保留到完成卡片、新一轮清空（`npx vitest run src/components/VoiceControl/useVcPillState.test.ts src/components/VoiceControl/VcPill.test.tsx` 通过）。
  4. 【可核对】截图判定接线在取到待附截图之后：`grep -n "decide_voice_shot\|append_last_user_note\|take_pending_shot" src-tauri/src/bot_chat/flow.rs` 命中（三者行号依次递增）；两种降级文案由 `grep -n "当前模型\|视觉探针失败\|只用控件树文本" src-tauri/src/vc/model.rs` 命中。
  5. 【可核对】设置页操控模型与视觉探针卡：`npx vitest run src/components/VoiceControl/VoiceControlSection.test.tsx` 通过（25 例：下拉列出跟随主模型与条目、选择触发 `vc_voice_model_set`、点「测试视觉能力」传 `force=true`、探针结果不展示「（缓存）」、探针能/不能看图、探针失败提示与加载失败重试）；`grep -n "force: true" src/components/VoiceControl/VoiceControlSection.tsx` 命中；`npx tsc --noEmit` 通过。
- **证据**：设置页操控模型下拉与探针结果截图 + `bot-config.json` 中 `voice_model_id` 片段 + `bot.log` 中 `vc.voice_model_change` / `vc.probe_model` / `vc.vision_fallback` grep + 不能看图模型语音回合请求（无图片部件）与浮窗降级说明截图
- **失败处置**：探针结果不对先核对内置探针图与回复判定（`cargo test --lib vc::model`）；一直不降级先查 `voice_model_id` 是否指向可用条目、厂商是否已验证（解析失败按原行为附图）与缓存命中；浮窗不显示说明先查 `vc-vision-fallback` 的 `sessionId` / `voiceTurnId` 是否与当前回合匹配
- **缺口补验**：**L1 已过**（`vc::model` 12 例、`bot_chat::inject` 10 例、`VoiceControlSection.test.tsx` 25 例、`useVcPillState.test.ts`、`VcPill.test.tsx`、`npx tsc --noEmit`）；缺实机：设置页选模型与探针能/不能看图（含双图 7/3、force 重探不显示缓存与失败保留旧缓存）、真实语音回合不能看图自动降级只用树文本与浮窗说明、探针失败降级与恢复重试、解析失败保持原行为、设置保存不丢 `voice_model_id`

### ACC-P-44 · 语音操控动作后截屏看图

- **SPEC**：6-150
- **层级**：L1+L2（L1 自动化 + L2 实机）
- **前置**：语音操控已开、UI 自动化总开关已开；桌面至少有一个可接管的外部应用窗口；已选定操控模型（能看图模型与不能看图模型各一）；可观察语音回合消息/模型请求、`bot.log` 与 `<data_dir>/AI_Gen_Files/`
- **步骤**：
  1. 对可接管的外部窗口发起一条会改变界面的语音指令（如点击/输入/滚动），确认动作成功后工具结果带控件树差分，且模型能看到动作后窗口截图并据此核对结果（与预期不符时如实说明）；`<data_dir>/AI_Gen_Files/` 不再新增 `wm-ui-vc-settle-*.png`（旧 settle 文件仍可被「清除留痕截图」清掉）。
  2. 对树无明显变化但界面有视觉变化的动作重复观察：确认树有变化时也照样附动作后截图（差分文本同时保留）；普通聊天会话不附内存动作截图，只保留既有留痕行为。
  3. 一轮语音内连续执行 5 个以上改动类动作：确认前 4 张动作后截图附带，第 5 次起工具结果出现「本轮动作后截图已达上限（4 张）」说明且只给树差分；新一轮语音额度清零后恢复附图。
  4. 用 `ui_batch` 执行多步动作：确认批内步骤不各自触发 settle 截图（耗时不被逐步拖慢），整批结束只对最后成功步骤窗口附一次终帧；把操控模型切到不能看图模型再发起动作：确认不附图、视觉降级说明只提示一次且仍给树差分；让模型在该语音会话调 `screenshot`：确认采集前被拒并审计 `vc.capture_skipped reason=vision_fallback`（不落盘）；其它工具若仍返回附图，模型循环兜底清空图片并在结果末尾追加〔视觉降级〕说明、审计 `tool_image.skip`（detail 以 `vision_fallback：` 开头）；制造探针失败时同样只给差分并带失败原因。
  5. 说一句命中本地命令快车道的整句（如「切到 X」「往下滚」）：确认不调模型、不触发探针也不附动作截图；观察较大窗口的动作截图：宽度不超过 1280 像素且单张不超过 1.5 MiB，超字节上限时自动逐级缩宽，仍超或编码失败则放弃该张。
  6. 在普通聊天或语音会话中连续多次调用带图工具（`screenshot` 或动作后截图）：确认模型循环内较早的工具附图消息只保留最近 2 条，更早的替换为「〔较早的工具截图已省略，避免重复发送〕」纯文本占位，历史里用户自带的图片附件不受影响。
  7. 整屏截图文件超过单张 3 MiB（如全屏 `screenshot` 或整屏模式 `ui_mouse` 的留痕截图）被工具作为路径图返回时：确认模型循环按上限 32 MiB 读入并经 `scale_png_within_budget` 缩到宽 ≤1280 且 ≤3 MiB 再附图（模型能看到缩宽后的截图），不再因原图超限被 `tool_image.skip` 跳过；超过 32 MiB 或非图片文件仍跳过并审计 `tool_image.skip`。
- **判据**：
  1. 【可核对】动作后差分与终帧双给、图片缩放与字节上限：`cargo test --lib vc::context` 通过（14 例：树语义差分、settle 终帧、`action_feedback` 参数分支、`scale_png_within_budget` 缩宽与字节上限）；`grep -n "scale_png_within_budget\|VC_SHOT_MAX_BYTES" src-tauri/src/vc/context.rs` 命中；`grep -n "ensure_voice_shot_decision\|action_shot_available\|consume_action_shot" src-tauri/src/bot_ui.rs` 命中。
  2. 【可核对】每轮动作截图额度与视觉门控缓存：`cargo test --lib vc::tests::action_shot_budget_enforces_and_resets` 与 `cargo test --lib vc::model` 通过（12 例，含会话决策缓存与接线守卫）；`grep -n "VC_MAX_ACTION_SHOTS_PER_TURN\|consume_action_shot\|clear_session_shot_decision" src-tauri/src/vc/mod.rs` 命中；`grep -n "ensure_voice_shot_decision\|clear_session_shot_decision\|SESSION_SHOT_DECISIONS" src-tauri/src/vc/model.rs` 命中。
  3. 【可核对】内存直传不落盘、五工具与批量/快车道接线：`cargo test --lib bot_ui` 通过（含 `action_feedback_is_inline_and_wired_to_actions` 守卫）；`grep -n "with_inline_images\|inline_images" src-tauri/src/bot/registry.rs src-tauri/src/bot_model_loop/core.rs` 命中；`grep -n "wm-ui-vc-settle" src-tauri/src/bot_ui.rs` 无命中；`grep -n "vc_action_feedback" src-tauri/src/bot_ui.rs src-tauri/src/bot_ui/batch.rs` 命中；`grep -n "execute_tool_fast_path" src-tauri/src/vc/fastpath.rs src-tauri/src/bot/dispatch.rs` 命中（快车道走 dispatch 并置 `feedback=false`）。
  4. 【可核对】模型循环统一注入路径图与内存 PNG（含路径图超限降采样）：`cargo test --lib bot_model_loop::tests::tool_window` 通过（11 例，含 `encode_tool_images_handles_paths_and_inline_pngs` 与 `prune_old_tool_images_keeps_latest_and_spares_history_attachments`）、`cargo test --lib bot_chat::image_attach` 通过（7 例，含 `image_part_from_png_bytes` 空/超限/成功与 `tool_image_part_downscales_oversized_screenshot`：>3MiB 整屏 PNG 缩到 ≤3MiB、宽 ≤1280，非图片/缺失/超 32MiB 返回 None）；`grep -n "encode_tool_images\|image_part_from_png_bytes\|tool_image_part_from_file\|inline_images" src-tauri/src/bot_model_loop/core.rs src-tauri/src/bot_chat.rs src-tauri/src/bot_chat/media.rs` 命中。
  5. 【可核对】提示词与接线守卫：`cargo test --lib prompts::voice` 通过（短提示字数与锚点 3 例）；`grep -n "动作后若附来界面截图" src-tauri/src/prompts/voice.rs` 命中；`grep -n "action_feedback_is_inline_and_wired_to_actions" src-tauri/src/bot_ui/tests.rs` 命中。
  6. 【可核对】语音会话视觉兜底与循环内图片裁剪：`cargo test --lib bot_desktop` 通过（13 例，含 `screenshot_respects_blocklist_and_vision_fallback`）；`cargo test --lib bot_model_loop::tests::tool_window` 通过（11 例，含 `prune_old_tool_images_keeps_latest_and_spares_history_attachments`）；`grep -n "voice_vision_blocked" src-tauri/src/vc/model.rs src-tauri/src/bot_model_loop/core.rs` 命中；`grep -n "vision_fallback" src-tauri/src/bot_desktop.rs src-tauri/src/bot_model_loop/core.rs` 命中；`grep -n "prune_old_tool_images" src-tauri/src/bot_model_loop/core.rs` 命中。
- **证据**：真实语音动作前后模型请求附图与工具结果截图 + `<data_dir>/AI_Gen_Files/` 无新增 settle 文件清单 + 第 5 张超额说明与批量终帧截图 + 不能看图降级说明截图 + 整屏大图缩宽后附图截图 + 快车道不触发探针/截图的日志
- **失败处置**：动作后没图先看 `vc_action_feedback` 的视觉门控是否返回 `decision.attach=false` 或本轮额度耗尽，并在 `bot.log` 查 `vc.vision_fallback`；图未到模型查 `bot_model_loop/core.rs` 的 `inline_images` 注入与 `image_part_from_png_bytes` 上限（`cargo test --lib bot_chat::image_attach`）；路径图整屏大图仍被 `tool_image.skip` 跳过查 `tool_image_part_from_file` 的 32 MiB 读取上限与 `scale_png_within_budget` 缩宽结果；截图过大或落盘查 `scale_png_within_budget` 与 `VC_SHOT_MAX_BYTES`；批量只见逐步图查 `execute_step` 是否误传 `feedback=true`；普通聊天误附图查 `is_vc_session` 与 `feedback` 传参
- **缺口补验**：**L1 已过**（`vc::context` 14 例、`vc::model` 12 例、`vc::tests` 5 例、`bot_ui::tests` 23 例、`bot_ui::batch` 6 例、`bot_model_loop::tests::tool_window` 11 例、`bot_chat::image_attach` 7 例、`bot_desktop` 13 例、`prompts::voice` 3 例；`cargo fmt --check` 与 `cargo clippy --all-targets -- -D warnings` 通过）；缺实机：真实语音动作后内存截图附给模型视觉核对（树有变化仍附图）、每轮 4 张超额提示与新一轮重置、批量只附终帧一张、不能看图/探针失败只提示一次、快车道不触发探针与截图、截图缩宽与不落盘（`AI_Gen_Files` 无新增 settle 文件）、整屏大图超 3MiB 经工具附图缩宽后模型可见

### ACC-P-45 · 语音操控 agent 专用鼠标（ui_mouse 与光标浮层）

- **SPEC**：6-151
- **层级**：L1+L2（L1 自动化 + L2 实机）
- **前置**：语音操控与 UI 自动化总开关已开；macOS 已授予「辅助功能」权限；桌面有可接管的外部应用窗口（前台窗口为目标窗口）；桌面可见菜单栏 / Dock / 桌面图标（整屏模式验证用）；可观察 `bot.log`、语音浮窗与屏幕光标
- **步骤**：
  1. 语音说「把鼠标移到这个窗口中间 / 点一下某处 / 右键点某处 / 双击某处 / 从 A 拖到 B / 在窗口内向下滚几行」（或让模型调 `ui_mouse`）：确认独立于用户系统指针的 agent 光标浮层出现并沿缓动路径移动到起点/终点；`move` 只移动不点击、不扣语音改动预算、不附动作后截图；`click` 支持 `button=left|right|middle` 与 `count=1..3`（1 单击 / 2 双击 / 3 三击），显示对应 `click` / `right-click` / `middle-click` 涟漪并完成按下+抬起（连击重复触发同状态涟漪）；`drag` 支持任意键按住拖到终点后抬起，显示 drag-start / drag / drag-end 涟漪；`scroll` 在落点按 `direction=up|down` 定点滚动 `lines` 行（默认 5，收敛 1–30），显示 `scroll-up` / `scroll-down` 涟漪。
  2. 在语音会话里让模型点击**可信应用中的无标题控件**或不可逆控件（如发送/支付，含右键/中键/连击）：确认弹语音浮窗确认卡（click 按落点命中走统一确认底线，确认详情写明按键与连击）；点 `drag`（任意键）：确认无论应用是否可信都弹确认；点 `move` 或 `scroll`：可信应用免确认、名单外应用仍确认；拒绝后动作不执行且不扣预算；未识别落点（命中读取失败）按无标题控件保守确认。
  3. 连续执行超过 12 个 click / drag 或拖拽中途停止：确认第 13 个起被语音改动预算拒绝（每次 click / drag 调用计 1 次，连击仍计 1 次；move / scroll 不计）；拖拽中途失败仍会抬起按键并把光标状态收回到 idle，不残留按下的鼠标键。
  4. 目标窗口切到后台后调 `ui_mouse`：确认入口即被前台闸拒绝（fail-closed），不会把鼠标事件落到别的前台窗口；确认弹窗批准后窗口被挤到后台时，注入前先回置前台再复核前台与窗口矩形（窗口移动后按实时矩形重算起终点）。
  5. 用 `ui_batch` 的 `steps` 混入 `ui_mouse`（move / click / drag / scroll）：确认预检校验 `gesture` 白名单（move/click/drag/scroll）、`x`/`y` 0–1000、drag 的 `toX`/`toY`、`button` 白名单（left/right/middle）、`count` 1–3 整数、scroll 的 `direction`（必填 up/down）与 `lines`（1–30），非法参数整批拒绝；合法步骤按顺序经与单工具相同的闸、确认与预算执行，首错或被拒即停余步 skipped；顶层或步骤不传 `windowId` 或传 `"screen"` 时只允许 `ui_mouse` 步骤（该步骤不写 windowId），其他动作缺可用 windowId 预检整批拒绝；最后成功步骤为整屏模式时整批结束跳过终帧反馈。
  6. 关闭 UI 自动化总开关或把目标应用加入遮蔽名单：确认 `ui_mouse` 与 `ui_batch` 内步骤均被拒；退出应用（⌘Q）确认不崩溃且 `vc-cursor` 浮窗随退出销毁；重新进入后首次动作按需重建浮窗。
  7. 说「点一下桌面上的某个图标 / 顶部菜单栏的某个菜单 / Dock 里的某个图标」（或让模型调 `ui_mouse` 且不传 `windowId` 或传 `screen`）：确认模型走整屏坐标模式（坐标按整屏 0–1000 换算，基准与整屏截图同口径），不要求目标窗口在前台，动作落在窗口外目标上；确认卡展示触发原因「整屏坐标（窗口外目标）操作」且**没有**「始终信任此应用」按钮（确认通过前不执行）；整屏模式 click / drag 仍扣语音改动类动作预算并留前后截图，但不附窗口树差分与内存动作截图，move / scroll 不扣预算不截屏。
  8. 整屏坐标模式下命中本应用（wmessage）自己的窗口：确认被拒并提示整屏模式不能操作自身窗口；把某应用加入遮蔽名单后整屏点它：确认被拒并审计 `vc.blocked_app_skip`（via=screen_hit）；整屏落点未命中任何元素且当前前台应用在遮蔽名单时也拒绝（via=screen_fallback）；确认通过后（等锁或确认期间）落点应用 / 控件标题变化时注入前放弃并提示重新确认。
- **判据**：
  1. 【可核对】坐标换算、手势/按键白名单与平台原语（含整屏模式）：`cargo test --lib ui::mouse` 通过（`ui::mouse` 6 例：手势名白名单、按键白名单解析（大小写/空白容错）、归一化换算/边界/越界/无效矩形、缓动路径、双平台原语守卫（含 `primary_screen_frame` / `screen_hit_test` 与 macOS 系统级命中锚点）、1 例手动 `#[ignore]` 整屏命中真机冒烟；该过滤同时带出 `bot_ui::mouse` 9 例）；`grep -n "reject_own_window" src-tauri/src/ui/mouse.rs` 命中；`grep -n "pub fn window_frame(\|pub fn hit_test(\|pub fn cursor_position(\|pub fn press_button_at(\|pub fn scroll_at(\|pub fn primary_screen_frame(\|pub fn screen_hit_test(" src-tauri/src/ui/macos.rs src-tauri/src/ui/windows.rs` 命中（`primary_screen_frame` / `screen_hit_test` 在 `ui/windows.rs`）；`grep -n "CGDisplayBounds\|CGMainDisplayID\|new_system_wide\|copy_element_at_position\|node_from_element" src-tauri/src/ui/mouse.rs src-tauri/src/ui/macos.rs` 命中。
  2. 【可核对】四道闸、确认底线、整屏确认与预算反馈：`cargo test --lib bot_ui::mouse` 通过（9 例：参数校验（含省略/空/`"screen"` 解析为整屏）、确认策略、确认详情、前台 fail-closed、视觉状态契约、整屏模式恒确认与 `screen_target` / 语音不可逆 `irreversible_action`、整屏命中签名变化检测、闸与浮层接线守卫）；`grep -n "node_needs_confirm(trusted, vc, node)\|consume_mutating(session_id)\|mouse_foreground_verdict" src-tauri/src/bot_ui/mouse.rs` 命中；`grep -n "gate_window(app, &wid)\|gate_window_unchanged(&wid, &w)\|restore_foreground_after_confirm(&wid_for_blocking)" src-tauri/src/bot_ui/mouse.rs` 命中；`grep -n "vc_action_feedback\|trace_shot" src-tauri/src/bot_ui/mouse.rs` 命中；`grep -n "screen_hit_test(\|screen_mouse_confirm_decision(\|CONFIRM_REASON_SCREEN_TARGET\|verify_screen_point(" src-tauri/src/bot_ui/mouse.rs` 命中；`grep -n "screen_target" src-tauri/src/vc/policy.rs src-tauri/src/bot_slash/confirm_meta.rs src/components/ConfirmMap/ConfirmMap.tsx src/components/VoiceControl/VcPill.tsx` 命中；`cargo test --lib vc::tests` 通过（6 例，含改动预算与 ui_mouse 接线守卫）；`npx vitest run src/components/ConfirmMap/ConfirmMap.test.tsx src/components/VoiceControl/VcPill.test.tsx` 通过（2 文件 55 例，含 `screen_target` 展示触发原因且无「始终信任此应用」）。
  3. 【可核对】注册表、语音范围与提示：`cargo test --lib bot::registry::registry_tests`、`cargo test --lib bot::agent_profile`、`cargo test --lib prompts::voice` 通过（含整屏锚点「不传 windowId 或传 screen」「按整屏换算」）；`grep -n "ui_mouse" src-tauri/src/bot/registry/schemas.rs src-tauri/src/bot/registry/groups.rs src-tauri/src/bot/registry/handlers.rs src-tauri/src/vc/scope.rs` 命中；`grep -n "button\|count\|scroll\|screen" src-tauri/src/bot/registry/schemas.rs` 命中；`grep -n "ui_mouse\|不传 windowId 或传 screen" src-tauri/src/prompts/voice.rs` 命中。
  4. 【可核对】批次接入：`cargo test --lib bot_ui::batch` 通过（8 例：预检拒绝（含非法 button/count/scroll 参数）、解析与参数传递（含 button/count/direction/lines 与整屏步骤不写 windowId）、整屏预检仅允许 ui_mouse、schema 与注册表契约）；`grep -n "ui_mouse" src-tauri/src/bot_ui/batch.rs` 命中。
  5. 【可核对】agent 光标浮层与退出清理：`cargo test --lib voice::cursor` 通过（2 例：透明置顶穿透浮窗属性与退出/capability/前端接线）；`npx vitest run src/components/VoiceControl/VcCursorWindow.test.tsx` 通过（5 例：默认 active、点击涟漪、拖拽状态链与 idle、右键/中键/滚轮涟漪、未知状态忽略）；`grep -n "vc-cursor-visual\|set_ignore_cursor_events\|NSStatusWindowLevel\|WS_EX_NOACTIVATE" src-tauri/src/voice/cursor.rs src/components/VoiceControl/VcCursorWindow.tsx` 命中；`grep -n "vc-cursor" src-tauri/capabilities/default.json src/main.tsx` 命中；`grep -n "voice::cursor::teardown_on_exit" src-tauri/src/lib.rs` 命中。
  6. 【可审计】动作成功后 `bot.log` 出现 `ui.mouse`（含 window / gesture / x / y / app；整屏模式 window=`screen`、app 为命中应用名或「屏幕」；click 另含 button / count，drag 另含 button / toX / toY，scroll 另含 direction / lines）；`grep -n "ui.mouse" src-tauri/src/bot_ui/mouse.rs` 命中。
- **证据**：真实语音触发 move / click（左/右/中键与连击）/ drag / scroll 的录屏（独立 agent 光标与各类涟漪）+ 语音浮窗确认卡截图（click 无标题/不可逆与 drag 一律确认、scroll 名单外确认、整屏 `screen_target` 无始终信任）+ 整屏点桌面/菜单栏/Dock 录屏与 `ui.mouse window=screen` grep + 自身窗口与遮蔽应用拒绝记录 + `ui_batch` 混入 ui_mouse 的逐步结果 + 后台窗口被拒与退出无崩溃记录
- **失败处置**：坐标落偏先查 `normalized_point_to_screen` 与注入锁内 `window_frame` 的实时矩形重算（`src-tauri/src/ui/mouse.rs` / `src-tauri/src/bot_ui/mouse.rs`）；整屏模式落偏查 `primary_screen_frame`（macOS `CGDisplayBounds` / Windows 虚拟桌面）与 `screen_hit_test`；点击没命中控件查 `hit_test` 的 `ElementFromPoint`（Windows）或 `AXUIElementCopyElementAtPosition`（macOS）；整屏命中恒失败或无应用名先查辅助功能 / UIA 权限与 AX 错误是否被 fail-closed 转成 Err；整屏确认后总放弃查 `screen_hit_key` 签名比对与 `verify_screen_point`（落点控件或应用变化即放弃）；右键/中键/拖拽/滚轮没生效查 `ui/macos.rs` 的 `mouse_button_events`（CGEvent 按键映射与 `CGMouseButton`）与 `ui/windows.rs` 的 `mouse_button_flags` / `scroll_at`（MOUSEEVENTF_* 标志与 WHEEL 增量）；光标浮层不显示先查 `voice/cursor.rs` 的 `begin` / `show_or_create` 是否被 `main` 窗口存在性短路或原生化失败回退日志；后台窗口仍注入查 `mouse_foreground_verdict` 与 `restore_foreground_after_confirm` 接线
- **缺口补验**：**L1 已过**（`ui::mouse` 6 例（含 1 例手动忽略真机冒烟，已在本机 macOS 实测通过：主屏 1920×1080、顶部菜单栏命中 `AXMenuBar`）、`bot_ui::mouse` 9 例、`voice::cursor` 2 例、`bot_ui::batch` 8 例、`bot_ui::tests` 23 例、`vc::tests` 6 例、`bot::registry::registry_tests`、`bot::agent_profile`、`prompts::voice` 3 例、`bot_slash::confirm_meta` 2 例、`VcCursorWindow.test.tsx` 5 例、`ConfirmMap.test.tsx` 与 `VcPill.test.tsx` 2 文件 55 例；`npx tsc --noEmit`、`npx oxlint src`、`cargo clippy --all-targets -- -D warnings` 通过；Windows 目标交叉检查 `cargo check --target x86_64-pc-windows-gnu --lib` 通过，仅既有平台专属 dead_code 告警）；缺实机：真实语音触发 ui_mouse 的移动/左键/右键/中键/连击/拖拽/定点滚动与光标浮层各类涟漪、语音确认卡路径（click 底线 / drag 一律 / move·scroll 白名单）、预算与动作截图（click·drag 扣预算留前后截图，scroll 不扣预算留树差分）、ui_batch 内 ui_mouse、后台窗口拒绝、整屏坐标模式点桌面图标/菜单栏/Dock、整屏确认卡 `screen_target` 与无始终信任、整屏命中自身窗口拒绝、命中遮蔽名单应用拒绝、确认后落点变化放弃、ui_batch 内整屏 ui_mouse 步骤、Windows 实机未验证

### ACC-P-46 · 语音实时聆听内核与流式临时字

- **SPEC**：6-152
- **层级**：L1+L2（L1 自动化 + L2 实机）
- **前置**：语音操控开关已开；三模型已就绪且已授予麦克风权限；可观察语音浮窗录音条与 `bot.log`；需要 ASR 压测的步骤另需真实麦克风或注入帧测试环境
- **步骤**：
  1. 按住热键开始录音并说一句超过 1.2 秒的话，观察录音条下方出现 `aria-live="polite"` 临时字条并约每 550ms 刷新；松手后进入识别，确认终稿替换临时字、浮窗离开录音态后临时字清空，原有「按住说话 → 松手 → 识别 → 发送 → 终稿」PTT 流程与文案不变；空语音、取消（`vc_cancel`）、60 秒自动收口、模型缺失 `vad_unavailable`、ASR 超时/不可用 `asr_unavailable` 的错误口径保持原样。
  2. 按住热键后不出声或只出静音：确认不产生终稿、不出现临时字；说话开头很快（首字紧贴按键前沿）：确认 400ms 预录保留、不截首字。
  3. 录音中出现临时字后立刻松手或取消：确认终稿到达即清空临时字；取消、识别错误、开始新录音后无迟到 `vc-partial` 串入；人为制造乱序/重复 `seq` 或错句 `utteranceId` 时前端丢弃，不覆盖已有文字与最终转录。
  4. 逐句检查隔离边界：临时字只在语音浮窗展示，不写入数据库、不写入审计文本、不进入快车道匹配/工具参数/确认/回复区、不落磁盘；`bot.log` 无临时字内容；后端仅一处 `emit_partial` 出口且只发 `vc-pill`。
  5. 运行时打开 `voice/listen.rs` 的单元测试与慢 ASR 模拟（可注入 `TranscribeFn` 桩）：确认 partial 在途时 final 丢弃排队 partial 并在在途结束后优先执行，终稿不被拖慢、不报「上一次语音识别尚未完成」；单次 partial 超 400ms 间隔翻倍、上限 2 秒，连续 2 次超 1200ms 本轮停用；连续 20 次录音启停/取消无残留线程与句柄增长。
- **判据**：
  1. 【可核对】流式分段内核：`cargo test --lib voice::listen` 通过（13 例：默认常量对齐、2 帧起点与 400ms 预录不截首字、700ms 静音断句、30 秒上限、PTT 手动收口且静音不产句、取消清缓冲、barge-in 3 帧只触发一次、partial 1200ms 起始与 550ms 节拍、VAD 缺失 `vad_unavailable`、worker 起点/取消、20 次启停无残留、无帧缺模型）；`grep -n "pub(crate) const PRE_ROLL_MS\|pub(crate) const ONSET_FRAMES\|pub(crate) const ENDPOINT_SILENCE_MS\|pub(crate) const HANDSFREE_MAX_UTTERANCE_MS\|pub(crate) const PARTIAL_MIN_SPEECH_MS\|pub(crate) const PARTIAL_INTERVAL_MS" src-tauri/src/voice/listen.rs` 命中；`grep -n "fn manual_finalize\|fn push(\|fn active_pcm" src-tauri/src/voice/listen.rs` 命中；`grep -n "pub(crate) fn score_chunk" src-tauri/src/voice/vad.rs` 命中。
  2. 【可核对】串行 ASR 队列与终稿优先：`cargo test --lib voice::asr_lane` 通过（9 例：单次超 400ms 间隔翻倍并连续 2 次超 1200ms 停用、间隔上限 2 秒、仅连续 severe 才停用、final 丢弃排队 partial 并在在途 partial 后执行、partial 单飞时最新覆盖、突发第二条 partial 仍按间隔、输入截到最近 12 秒尾部窗口、finals 串行不报 busy、partial 错误吞掉且 cancel 丢弃排队）；`grep -n "PartialThrottle\|fn submit_partial\|fn cancel_partials\|fn submit_final\|PARTIAL_WINDOW_SAMPLES" src-tauri/src/voice/asr_lane.rs` 命中。
  3. 【可核对】临时字单出口与隔离守卫：`cargo test --lib voice::tests` 通过（2 例：临时字载荷 `utteranceId` 驼峰序列化、生产源码 `asr::transcribe(` 只在 ASR 队列闭包一处调用且临时字只发 `vc-pill`）；`grep -n "fn emit_partial\|is_current_utterance" src-tauri/src/voice/mod.rs` 命中；`grep -n "vc-partial" src-tauri/src/voice/mod.rs src/components/VoiceControl/useVcPillState.ts` 双文件命中；`grep -n "partial_is_isolated_to_pill_and_asr_is_serialized\|partial_event_payload_serializes_camel_case" src-tauri/src/voice/tests.rs` 命中。
  4. 【可核对】前端临时字投影与清理：`npx vitest run src/components/VoiceControl/vcPillReducer.test.ts src/components/VoiceControl/VcPill.test.tsx src/components/VoiceControl/useVcPillState.test.ts src/components/VoiceControl/VcPillWindow.test.tsx` 通过（4 文件 70 例，含 `vcPillReducer` 4 例：首条绑定句 id 同句 seq 递增刷新不改 transcript、乱序重复 seq 与错句空文本丢弃、非录音态拒收迟到临时字、终稿/离开录音/新一轮/收起清空；`VcPill` 录音条临时字 `aria-live` 展示与终稿清空/乱序错句丢弃）；`grep -n "case \"partial\"" src/components/VoiceControl/vcPillReducer.ts` 命中；`grep -n "aria-live\|识别中的临时文字" src/components/VoiceControl/VcPill.tsx` 命中；`grep -n "export \* from \"./vcPillReducer\"" src/components/VoiceControl/useVcPillState.ts` 命中。
  5. 【可核对】既有语音回归与静态门禁：`cargo test --lib voice::` 通过（120 passed / 2 ignored 既有真模型冒烟）；`cargo fmt --manifest-path src-tauri/Cargo.toml --check`、`cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings`、`npx tsc --noEmit`、`npx oxlint src`、`npx knip --no-progress`、`cargo check --manifest-path src-tauri/Cargo.toml --target x86_64-pc-windows-gnu --lib` 通过。
- **证据**：真实麦克风按住说话录屏（录音条临时字刷新 → 松手终稿替换）+ 浮窗截图 + `bot.log` 无临时字内容与既有 PTT 事件对照 + `cargo test --lib voice::` 输出 + 前端 vitest 输出
- **失败处置**：临时字不出现先查 `voice/mod.rs` 的 `listen_event_sink` / `listen_partial_sink` 是否绑定当前句、`CURRENT_UTTERANCE` 是否在 `SpeechEnd`/`UtteranceEnded` 被清空及 `AsrLane` 是否被慢任务阻塞；终稿报「上一次语音识别尚未完成」查 `voice/asr.rs` 是否仍有绕过 `AsrLane` 的直接调用（`grep -n "asr::transcribe(" src-tauri/src/voice/mod.rs` 应只命中队列闭包）；首字被截查 `PRE_ROLL_FRAMES` 环填充时机与 `Segmenter::push` 起点前帧保存；断句不准查 `ENDPOINT_SILENCE_FRAMES` 与 `TAIL_PAD_SAMPLES` 换算；前端不刷新或串句查 `vcPillReducer.ts` 的 `partial` 分支与 `useVcPillState.ts` 的 `vc-partial` 载荷校验
- **缺口补验**：**L1 已过**（`voice::listen` 13 例、`voice::asr_lane` 9 例、`voice::tests` 2 例、`voice::` 合计 120 passed / 2 ignored、`vcPillReducer.test.ts` 4 例、`VcPill.test.tsx` / `useVcPillState.test.ts` / `VcPillWindow.test.tsx` 与 `vcPillReducer.test.ts` 共 4 文件 70 例；`cargo fmt --check`、`cargo clippy --all-targets -- -D warnings`、`npx tsc --noEmit`、`npx oxlint src`、`npx knip --no-progress`、Windows 目标交叉检查 `cargo check --target x86_64-pc-windows-gnu --lib` 通过）；缺实机：真实麦克风边说边出临时字（首条中位 ≤1.5s、刷新 500–600ms、同句 seq 单调）、终稿 30 次连测 0 次 busy、松手/断句→终稿时延、慢 ASR 降频/停用不影响终稿、取消与错误后无迟到临时字、连续 20 次录音无残留线程、Windows 实机未验证


### ACC-P-47 · 语音起点上下文预取与安全消费

- **SPEC**：6-153
- **层级**：L1+L2（L1 自动化 + L2 实机）
- **前置**：语音操控与 UI 自动化总开关已开；三模型已就绪且已授予麦克风权限；前台有非 wmessage 的可接管外部应用窗口（Finder / Safari / 文本编辑器等）；可观察 `bot.log`、语音浮窗与语音记录；预取命中效果需真实麦克风配合
- **步骤**：
  1. 先切到外部应用窗口（如 Finder），按住热键开始说话并在约 0.5 秒时确认已过语音起点，观察后端在起点确认后单飞发起一次预取（同句后续句内停顿不重复触发）；不说话或只有环境静音的时段确认不触发任何 `list_windows` / `inspect_tree` / 截图；松手出终稿后 `bot.log` 出现一条 `vc.prefetch`（`result=hit`、`age_ms` 合理），并确认没有二次装配（对照 `vc.turn_start` 与 trace）。
  2. 在外部应用窗口说完一句 ≥1.5 秒的指令并放行：确认本轮模型收到的屏幕上下文与预取窗口一致、截图正常（≤1280 宽、≤1.5MiB），且不再走 `context::assemble` 重复截图；统计多次 ≥1.5 秒语音轮的 `vc.prefetch result=hit` 命中率与语音起点→上下文可用耗时，按目标阈值记录实测分布（命中率 ≥80%、p50 ≤500ms）。
  3. 制造失效：语音起点后立刻切换前台窗口（改变 id/app/title）、或静置数秒让预取超过 5 秒、或预取后把前台应用加入遮蔽名单、或把焦点切到 wmessage 自身窗口 / 桌面无外部窗口、或在预取后关闭 UI 自动化总开关：确认旧预取一概不被消费，`bot.log` 依次给出 `vc.prefetch result=mismatch|stale|blocked|miss` 等回落记录，随后按现有 `context::assemble` 逻辑处理（无外部窗口 `vc.capture_skipped reason=own_window/no_foreground`、名单命中阻断本轮、UI 总开关关闭拒绝进入）；遮蔽名单文件写坏时预取消费按 fail-closed 阻断且不消费旧图。
  4. 取消 / 停止 / 结束与跨句隔离：录音中取消或收口失败后确认当前句预取被作废（迟到预取结果不留在回合槽）；语音回合正常结束或 `vc_turn_end` 后确认该 turnId 预取槽被清掉；上一句预取不会被下一句/下一回合消费（新句覆盖旧句），同一句重复起点只触发一次；关闭语音操控开关后确认所有预取槽清空、重新开启无旧图残留。
  5. 隐私与回归：全程确认 `vc.prefetch` 审计只含 `turn` / `result` / `age_ms`，`bot.log` 与审计不含控件树、截图内容、窗口标题或转录文本；`AI_Gen_Files/` 无预取新增图片；视觉探针缓存、`decide_voice_shot` 降级、动作后截图、`stage_pending_shot` 与既有预算行为原样通过。
- **判据**：
  1. 【可核对】预取状态机与冒险面单测：`cargo test --lib vc::context::tests` 通过（21 例，其中预取 7 例：消费复检身份一致 + age ≤5s 才命中、换窗 / 无 focused / 名单命中 / 超 5 秒拒绝；句级槽同句单飞、新句覆盖旧句并作废旧句在途结果；终稿按匹配 utteranceId 迁入 turnId 槽且错句/错回合不泄漏、clear 可清；回合槽 30 秒 TTL 只清过期项；在途预取等待上限 400ms 超时按 error 回落且槽位一次性清掉；Skipped/Failed 不缓存直接按 miss/error 回落不读界面；预取段只存内存且仅由 SpeechStart 分支一处触发）；`grep -n "const PREFETCH_MAX_AGE\|const PREFETCH_TTL\|const PREFETCH_WAIT\|fn recheck_prefetch_ready\|fn claim_utterance_slot" src-tauri/src/vc/context.rs` 命中；`grep -n "pub(crate) fn start_prefetch\|pub(crate) fn migrate_prefetch_to_turn\|pub(crate) fn cancel_active_prefetch\|pub(crate) fn clear_turn_prefetch\|pub(crate) fn clear_all_prefetch\|pub(crate) async fn resolve_prefetch" src-tauri/src/vc/context.rs` 命中。
  2. 【可核对】消费接线与审计：`cargo test --lib vc::runner::tests` 通过（含 `begin_registers_and_guard_carries_cleanup` 断言 begin 调 `resolve_prefetch`、命中分支不含 `assemble(` / `capture_window_png`、回落分支调用 `context::assemble(app).await?`、守卫 Drop 调 `clear_turn_prefetch`；`prefetch_audit_carries_only_turn_result_and_age` 断言审计字段仅 `turn`/`result`/`age_ms` 且不含界面内容；`guard_drop_unregisters_session_and_clears_staged_slots` 实测 Drop 清掉回合预取槽；`empty_transcript_is_rejected_without_registration` 断言拒绝路径清槽）；`grep -n "context::resolve_prefetch(app, turn_id)\|vc.prefetch\|clear_turn_prefetch" src-tauri/src/vc/runner.rs` 命中；`grep -n "begin_vc_turn(app, sid, turn_id, &content)" src-tauri/src/bot_chat.rs` 命中；`cargo test --lib bot_chat::user_turn_tests` 通过（15 例，既有顺序不回退）。
  3. 【可核对】生命周期与快车道清理：`cargo test --lib voice::tests` 通过（23 例，其中 `prefetch_lifecycle_hooks_present` 锁终稿迁槽、失败/取消作废当前句、`discard_tracked_turn` / `vc_turn_end` / `clear_tracked_turn` 清槽）；`grep -n "context::start_prefetch(\|migrate_prefetch_to_turn(&utterance_id, &turn_id)\|cancel_active_prefetch()\|clear_all_prefetch()" src-tauri/src/voice/mod.rs` 命中；`grep -n "clear_turn_prefetch(turn_id)" src-tauri/src/vc/fastpath.rs` 命中；`cargo test --lib vc::fastpath::tests` 通过（快车道命中即丢弃该回合预取）。
  4. 【可核对】整体回归与静态门禁：`cargo test --lib vc::` 通过（85 例）；`cargo test --lib voice::` 通过（121 passed / 2 ignored 既有真模型冒烟）；`cargo fmt --manifest-path src-tauri/Cargo.toml --check`、`cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings`、`cargo check --manifest-path src-tauri/Cargo.toml --target x86_64-pc-windows-gnu --lib` 通过。
- **证据**：真实麦克风语音起点到终稿录屏（含预取命中/回落对照）+ `bot.log` 的 `vc.prefetch` 与 `vc.turn_start` / `vc.capture_skipped` grep（各结果至少各 1 条）+ 命中率与起点→上下文时延统计表（样本量、目标 vs 实测）+ `AI_Gen_Files/` 无新增截图清单 + 定向与全量测试输出
- **失败处置**：起点预取未触发查 `voice/mod.rs` 的 `listen_event_sink` 是否在 `SpeechStart` 分支调用 `start_prefetch`、prefetch 任务是否因 `ui_enabled` 为假跳过、以及句级槽是否被同句重复起点吞掉；命中率低查 `begin_vc_turn` 的 `resolve_prefetch` 结果（`stale` 查 5 秒阈值与采样时延、`mismatch` 查窗口标题是否常变或焦点切换、`blocked` 查遮蔽名单、`error` 查 400ms 等待或 `assemble` 失败）；旧预取被误消费查 `migrate_prefetch_to_turn` 的 utteranceId 匹配与 `clear_turn_prefetch` 接线；重复截图查 `begin_vc_turn` 命中分支是否误调 `assemble`；槽位残留查 `vc_turn_end` / 守卫 Drop / `cancel_sync` / `clear_tracked_turn` 清理链路
- **缺口补验**：**L1 已过**（`vc::context::tests` 21 例（含预取 7 例）、`vc::runner::tests` 含预取接线与审计/守卫 Drop/空转录拒绝、`vc::fastpath::tests` 含清预取守卫、`voice::tests` 23 例（含生命周期守卫）、`bot_chat::user_turn_tests` 15 例、`vc::` 85 passed、`voice::` 121 passed / 2 ignored；`cargo fmt --check`、`cargo clippy --all-targets -- -D warnings`、`cargo check --target x86_64-pc-windows-gnu --lib` 通过）；缺实机：真实麦克风起点确认后 ≤150ms 发起预取且静音期零 `list_windows` / `inspect_tree` / 截图、≥1.5 秒语音轮命中率 ≥80%、语音起点→上下文可用 p50 ≤500ms、命中轮零重复装配/截图、换窗/过期/名单新增/自身窗口/UI 开关关闭 100% 不消费旧预取并按原口径处理、取消/停止/结束/关闭开关无预取残留、审计与日志无界面内容与转录文本、预取截图无落盘、跨句隔离并发与乱序实测、Windows 实机未验证

### ACC-P-48 · 语音免提会话与开口打断

- **SPEC**：6-154
- **层级**：L1+L2（L1 自动化 + L2 实机）
- **前置**：语音操控开关与 UI 自动化总开关已开；三模型已就绪且已授予麦克风权限；可观察语音浮窗与 `bot.log`；实机步骤需真实麦克风与外部前台应用窗口
- **步骤**：
  1. 待命态浮窗：确认原设置圆钮可点开设置，其旁出现「免提」入口；点按「免提」后确认浮窗常显「免提中」常驻条（波形、提示）且麦克风指示点亮，`bot.log` 出现 `vc.handsfree_start`；不按任何热键直接说一句并静候约 0.7 秒，确认自动断句并发起一轮对话（`vc-transcript-ready` → `vc-turn-accepted` → `bot_chat`），连续说 3 条不同指令无需按键均正确回复并留语音记录。
  2. 停止 / 结束 / 热键 / 取消语义：模型处理中在免提常驻条点「停止」：确认仅停止当前轮、常驻条仍在（保持免提）且麦克风不关闭；再进入一轮并点「结束免提」：确认停止当前轮、免提条消失、`bot.log` 出现 `vc.handsfree_stop reason=user`；重新进入免提后按全局热键：确认退出免提并关麦且不产生新录音（`vc.handsfree_stop reason=hotkey`）；免提中开口后立即触发 `vc_cancel`：确认当前句丢弃、免提保持。
  3. 静置与健康检查：进入免提后保持静音 30 秒（30–31 秒内）确认自动退出并关麦（`vc.handsfree_stop reason=idle_timeout`），期间有在途回合时不退出；单句连续说超过 30 秒确认强制收口继续免提、`bot.log` 有 `vc.utterance_truncated` 且浮窗出现「单句已达 30 秒上限，已自动发送」提示；运行中关闭语音操控开关或把前台切到遮蔽名单应用/写坏名单文件，确认 ≤1 秒内退出免提并关麦（reason=disabled/error）。
  4. 开口打断：免提中让模型进入 thinking/working（如切窗口、滚动或较长回复），模型无工具执行时开口说话，确认约 96ms 起点后旧轮被停止（`bot.log` 出现 `vc.barge_in`、浮窗显示「正在听你改口…」），旧轮终态后新指令自动进入 `bot_chat` 并回复（无 busy 拒绝、无丢失）；重复 3 次连续打断确认旧轮迟到 delta/终稿不污染新轮，浮窗「你说」与回复归属正确；若旧轮尚在「转录已发出未绑定」窗口内开口打断，确认绑定后立即停止旧轮（`stop_when_bound`）；旧轮 10 秒仍未收敛时确认浮窗出现错误卡「上一轮还在停止中，请再说一次」，`bot.log` 有 `vc.barge_in_dropped reason=timeout`。
  5. 确认 / 提问与红队：制造需确认动作并让浮窗显示待确认卡，开口说话：确认旧轮停止、确认按拒绝收尾且语音没有确认入口（`vc-confirm-resolved` 正常清除），新指令继续执行；提问卡显示时开口说话：确认提问被取消（`bot-ask-resolved expired`）且不被当作已回答；浮窗确认/提问卡在免提下仍可用鼠标点击确认/选项完成；检查 `bot.log` 全程无「语音确认」路径、遮蔽名单命中不打开麦克风；连续启停免提 20 次无残留线程/句柄/事件。
- **判据**：
  1. 【可核对】免提会话状态机与看门狗：`cargo test --lib voice::session` 通过（9 例：常量与停止原因契约、事件载荷 camelCase、静置到期与忙判定、激活重置与停止幂等、看门狗 30 秒静置停会话关麦、待发槽 latest-wins 并在旧轮清空后 flush、待发超时丢弃并审计 `vc.barge_in_dropped` timeout、开口打断绑定回合立即停止与未绑定标记 `stop_when_bound`、20 次启停无残留）；`grep -n "HANDSFREE_IDLE_TIMEOUT\|PENDING_WAIT\|WATCHDOG_TICK\|HEALTH_CHECK_EVERY\|TRUNCATE_NOTICE" src-tauri/src/voice/session.rs` 命中；`grep -n "pub(crate) fn capture_gate\|pub(crate) fn stop_with_phase\|pub(crate) fn on_barge_in\|pub(crate) fn discard_current\|fn watchdog_loop" src-tauri/src/voice/session.rs` 命中。
  2. 【可核对】命令与生命周期接线：`cargo test --lib voice::tests` 通过（22 例，含 `handsfree_session_lifecycle_is_wired` 锁命令注册/热键停止免提/capture_gate 同源顺序与 fail-closed/语音禁止确认/elicit 停止取消，含 `voice_stop_rejects_pending_confirm_for_session` 实测确认等待按拒绝收尾）；`grep -n "vc_handsfree_start\|vc_handsfree_stop\|vc_session_state" src-tauri/src/startup/commands.rs` 命中；`grep -n "stop_handsfree_for_exit" src-tauri/src/lib.rs src-tauri/src/voice/mod.rs` 命中；`grep -n "is_session_stopped" src-tauri/src/bot_slash.rs src-tauri/src/bot/mcp/elicit.rs` 命中；`cargo test --lib voice::` 通过（132 passed / 2 ignored 既有真模型冒烟）。
  3. 【可核对】前后端待发队列与浮窗投影：`npx vitest run src/components/VoiceControl/vcPillReducer.test.ts src/components/VoiceControl/useVcVoiceSend.test.ts src/components/VoiceControl/VcPill.test.tsx src/components/VoiceControl/VcPillWindow.test.tsx` 通过（4 文件 65 例：reducer `vc-session`/`barge_in`/免提 partial 重绑/错误覆盖/收起保留；`useVcVoiceSend` 免提排队自动发送/latest-wins/10 秒超时/PTT busy/会话结束清理；`VcPill` 免提入口与常驻条/停止保持免提/「正在听你改口…」/提问确认卡可应答；`VcPillWindow` 调 `vc_handsfree_start` 与 `vc_handsfree_stop` 及快照恢复）；`grep -n "vc-session\|vc-barge-in\|vc_session_state" src/components/VoiceControl/useVcPillState.ts` 命中；`grep -n "vc-session" src/components/VoiceControl/useVcVoiceSend.ts` 命中；`grep -n "vc_handsfree_start\|vc_handsfree_stop" src/components/VoiceControl/VcPillWindow.tsx` 命中；`grep -n "vc-barge-in\|vc-session" src-tauri/src/voice/session.rs` 命中。
  4. 【可注册】事件白名单与静态门禁：`docs/acceptance/event-names.md` 含 `vc.handsfree_start` / `vc.handsfree_stop` / `vc.barge_in` / `vc.barge_in_dropped` / `vc.utterance_truncated` / `vc-session` / `vc-barge-in`；`cargo fmt --manifest-path src-tauri/Cargo.toml --check`、`cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings`、`npx tsc --noEmit`、`npx oxlint src`、`npx knip --no-progress`、`cargo check --manifest-path src-tauri/Cargo.toml --target x86_64-pc-windows-gnu --lib` 通过；`cargo test --lib bot_chat::user_turn_tests` 通过（15 例，守卫顺序不回退）；`cargo test --lib vc::` 通过（85 例）。
- **证据**：真实麦克风免提全链录屏（进入免提 → 连续 3 轮自动断句 → 开口打断「正在听你改口…」→ 停止保持免提 → 结束免提 → 30 秒静置自动退出）+ 确认/提问被语音打断按拒绝与取消的 `bot.log` 片段（`vc.barge_in` / `vc.barge_in_dropped` / `vc.handsfree_start` / `vc.handsfree_stop` / `vc.utterance_truncated`）+ 浮窗截图 + 连续启停与打断统计表 + 定向与全量测试输出
- **失败处置**：免提无法进入先查 `voice/session.rs::capture_gate` 的前置顺序与失败审计（`vc.blocked_app_skip` / `vc.blocklist_unavailable`），再看 `vc_handsfree_start` 是否因 `VcBusy` 被现有录音/收口占用；静置不退出查 `session.rs::watchdog_loop_with` 的 busy 判定（speech_active/finals_in_flight/pending/TurnTracker 当前回合）与 `HANDSFREE_IDLE_TIMEOUT`；开口打断不停旧轮查 `on_barge_in` 是否命中 `mark_stop_target`（已绑定走 `bot_stop_for_voice`，未绑定走 `bind_tracked_turn` 的 `stop_when_bound`）及聆听内核 `BargeIn` 3 帧阈值；新句被 busy 拒绝查后端 `PendingTranscript` 等待链（`wait_turn_change` / `end_tracked_turn` / `vc_turn_end` / `discard_tracked_turn` 唤醒）与前端 `useVcVoiceSend` 的 `pendingRef`/`handsFreeRef` 订阅时序；确认/提问未取消查 `bot/mcp/elicit.rs` 的 `is_session_stopped` 轮询与确认表移除路径；退出崩溃或残留查 `cleanup_on_exit_with` 首步 `stop_handsfree_for_exit` 与 `stop_with_phase` 的 worker cancel/join
- **缺口补验**：**L1 已过**（`voice::session` 9 例、`voice::tests` 22 例（含新增 2 例）、`voice::listen` 13 例、`voice::` 132 passed / 2 ignored、`vc::` 85 passed、`vc::blocklist` 6 例、`bot_chat::user_turn_tests` 15 例、前端 `src/components/VoiceControl` 8 文件 126 例 + `ChatPanel.voice.test.tsx` 8 例；`cargo fmt --check`、`cargo clippy --all-targets -- -D warnings`、`npx tsc --noEmit`、`npx oxlint src`、`npx knip --no-progress`、Windows 目标交叉检查 `cargo check --target x86_64-pc-windows-gnu --lib` 通过）；缺实机：真实麦克风免提进入/退出/热键/30 秒静置与关麦时序、自动断句连续 3 轮、开口打断 ≤300ms 发起停止与 20 次 ≥95% 无 busy、10 秒超时错误卡、确认按拒绝与提问取消实测、取消保免提、暂时静音/环境噪声不误触发、连续启停 20 次无残留、Windows 实机未验证
