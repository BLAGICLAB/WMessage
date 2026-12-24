# ACC-P · 语音操控（L2 实机卡）

> 覆盖 `SPEC.md`「6. 数据、集成与平台」新增的语音操控 4 条功能（6-142 ~ 6-145），对应矩阵 `docs/acceptance/matrix.csv` 的 D6 域（ACC-P-36 ~ ACC-P-39）。
> 判据写法与证据规范见 `docs/ACCEPTANCE-PLAN-2026-10-30.md`；审计事件名取自 `docs/acceptance/event-names.md` 白名单。
> 数据目录（macOS）：`~/Library/Application Support/com.renshi.wmessage/`。下文的 `<data_dir>` 指该目录；模型目录也可用环境变量 `WMESSAGE_VOICE_MODEL_DIR` 覆盖。
> 日志检索统一写法：`grep -F "<事件名>" "<data_dir>/bot.log" | tail -20`。
> 2026-12-25 修复轮限制（如实披露）：本机无音频输入设备（`AVCaptureDevice` 0 个），隔离 HOME 钥匙串不能完成 UI 自动化授权弹窗——涉及真实录音 / 完整语音回合的判据需在有麦克风与已授权环境补跑。

### ACC-P-36 · 语音操控开关、浮窗与隐私遮蔽

- **SPEC**：6-142
- **层级**：L1+L2（L1 自动化 + L2 实机）
- **前置**：应用已启动；设置页「语音操控」分区可见；若有输入设备已授予麦克风权限；需要验证录音的步骤另需麦克风
- **步骤**：
  1. 设置页 → 语音操控，点开开关：确认桌面右下角出现语音胶囊浮窗；再点关闭：确认应用不崩溃、浮窗消失、`bot.log` 出现 `vc.enable_toggle | enabled=false`。
  2. 重新开启开关，按住默认热键（macOS 默认 Ctrl+V、Windows 默认 Ctrl+Q）开始录音，观察录音条计时与波形；松开进入识别；确认同热键在待绑定窗口（10 秒）内停止未绑定回合。
  3. 录音中关闭开关：确认浮窗消失、重新开启后无残留录音条与波形（采集被取消）。
  4. 设置页 → 语音操控 → 「隐私与留痕」遮蔽名单填入当前前台应用名并保存；切到该应用后按热键：确认浮窗给出遮蔽提示、不启动录音（`bot.log` 有 `vc.blocked_app_skip`），且保存名单有 `vc.blocklist_change`；清空名单后按热键可正常进入录音。
  5. 在 `<data_dir>/AI_Gen_Files/` 放若干 `wm-ui-*.png` 与一个其它文件，点「清除留痕截图」：确认卡片占用计数归零、仅 `wm-ui-*.png` 被删除、其它文件保留，`bot.log` 有 `vc.trace_shots_clear`。
  6. 退出应用（⌘Q）并重新启动：确认退出过程不崩溃、浮窗恢复。
- **判据**：
  1. 【可观测】关闭开关后进程存活、浮窗销毁且不留残余窗口；⌘Q 退出不产生新的 abrt/SIGABRT 崩溃报告（F-01 修复：`grep -n "teardown_on_exit" src-tauri/src/lib.rs src-tauri/src/voice/pill.rs` 与 `grep -n "restore" src-tauri/src/voice/pill_native.rs` 命中）。
  2. 【可审计】开关切换落 `vc.enable_toggle`；改热键落 `vc.hotkey_change`；切换完成后自动收起落 `vc.auto_collapse_change`，且热键配置损坏时保留原字符串不静默重置默认（`grep -n "stored_hotkey_raw" src-tauri/src/voice/hotkey.rs`）。
  3. 【可核对】浮窗六态与待确认态接线：`grep -n "vc-confirm" src-tauri/src/bot_slash.rs src/components/VoiceControl/useVcPillState.ts` 双向命中；前端 `VcPill` 在收到 `vc-confirm` 时显示「待确认：<工具>」。
  4. 【可核对】遮蔽名单落盘 `<data_dir>/voice-blocklist.json`（整名匹配、大小写不敏感）；命中时按下热键不开麦克风、不读控件树也不截图（`vc.blocked_app_skip` 审计）；名单保存留 `vc.blocklist_change`。
  5. 【可观测】留痕截图占用行与磁盘一致，一键清除只动 `AI_Gen_Files/wm-ui-*.png`、返回删除张数并留 `vc.trace_shots_clear` 审计。
- **证据**：浮窗待命/录音/待确认/错误态截图 + 设置页「隐私与留痕」卡截图 + `bot.log` 相关事件 grep + `<data_dir>/AI_Gen_Files` 清除前后清单 + 崩溃报告目录无新增
- **失败处置**：关闭仍崩溃先查 `close_window` 是否在 `destroy()` 前调用 `pill_native::restore`（`grep -n "restore" src-tauri/src/voice/pill.rs`）；事件 grep 不到先确认卡片是否过期（事件名在源码改名会由 `audit_acceptance_matrix.py` 拦下）
- **缺口补验**：**待验证（2026-12-25 修复轮）**：L1 已过（`vc::config`、`voice::hotkey`、`vc::blocklist`、`vc::trace_shots`、`VoiceControlSection.test.tsx`、`VcPill.test.tsx`、`useVcPillState.test.ts`）；实机待补：真实录音波形与同热键停止、关闭开关/退出崩溃复验、遮蔽名单命中与留痕清除界面操作（本机无麦克风、隔离钥匙串不能完成 UI 自动化授权）。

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
- **缺口补验**：**待验证（2026-12-25 修复轮）**：L1 已过（`voice::models`、`voice::audio`、`voice::asr` 黄金向量；真模型 VAD/ASR 冒烟在隔离模型目录实测通过）；实机待补：设置页下载流程真实观察与 48kHz 实机设备录音（本机无音频输入设备）。

### ACC-P-38 · 语音会话执行口径与确认底线

- **SPEC**：6-144
- **层级**：L1+L2（L1 自动化 + L2 实机）
- **前置**：UI 自动化总开关已开、语音操控已开、模型就绪、麦克风可用；准备一个可信应用窗口与一个含「发送 / 删除 / Place order」等不可逆控件或无标题控件的界面
- **步骤**：
  1. 按住热键说一条桌面操作指令，松开识别后进入语音回合；观察 `bot.log` 出现 `vc.turn_start`，无截图时出现 `vc.capture_skipped`，模型看到前台窗口上下文。
  2. 让语音会话尝试调用桌面组之外的工具（如文件/网络类）：确认被范围闸拒绝，`bot.log` 有 `vc.scope_denied`。
  3. 在可信应用内对不可逆控件（含英文短语 `Place order`）或无标题控件触发点击/输入：确认弹确认窗，同时主窗口被带到前台、系统通知出现、浮窗切「待确认」（`vc-confirm`），`bot.log` 有 `vc.confirm_required`；拒绝后动作未执行。
  4. 连续语音两轮：前一轮结束后立刻开始新轮（或观察同一会话迟到事件），确认浮窗不把旧回合 delta/终稿渗入新回合；检查流日志信封含 `voiceTurnId`。
  5. 运行中同热键停止：确认在待绑定 10 秒窗口内可取消未绑定回合；运行中超 180 秒由超时看门狗强制停止并留 `vc.turn_timeout`（可用单测/缩短时钟验证，实机如能等待则等待）。
- **判据**：
  1. 【可审计】语音回合开始/无截图分别有 `vc.turn_start` / `vc.capture_skipped`；非桌面工具被拒有 `vc.scope_denied`。
  2. 【可核对】确认底线：不可逆词表大小写不敏感含英文短语（`place order` 等）、判定材料含控件 title/description/role/value、不可信应用或无标题控件一律确认（`cargo test --lib vc::policy` 与 `cargo test --lib bot_ui::tests` 通过）。
  3. 【可观测】语音会话确认前主窗口置前 + 系统通知 + 浮窗待确认，留 `vc.confirm_required`；`grep -n "notify_voice_confirm\\|bring_main_to_front" src-tauri/src/bot_slash.rs` 命中且顺序在可见性检查之前。
  4. 【可核对】计划超时 `VC_TURN_TIMEOUT_SECS=180`、改动动作上限 `VC_MAX_MUTATING_ACTIONS=12` 在 `src-tauri/src/bot/constants.rs` 与 SOP 常量表一致；到点停止留 `vc.turn_timeout`（`grep -n "vc.turn_timeout" src-tauri/src/bot_slash.rs`）。
  5. 【可核对】信封 `voiceTurnId` 围栏：`cargo test --lib bot::stream_log`、`cargo test --lib voice::`、`npx vitest run src/components/VoiceControl/useVcPillState.test.ts` 通过。
- **证据**：`bot.log` 事件 grep + 确认窗/通知/浮窗待确认截图 + 流日志 `voiceTurnId` 片段 + 拒绝后界面无变化截图
- **失败处置**：确认不弹先查是否语音会话（`is_vc_session`）与主窗口可见性；范围闸放行错先核对 `src-tauri/src/bot/dispatch.rs` 闸序；事件 grep 不到先跑 `python3 -m pytest tests-audit/audit_acceptance_matrix.py -q` 排除卡片过期
- **缺口补验**：**待验证（2026-12-25 修复轮）**：L1 已过（`vc::policy`、`vc::runner`、`vc::context`、`bot_ui::tests`、`bot_slash::`、`stream_log::`、`voice::`、`useVcPillState.test.ts`）；实机待补：真实语音触发确认/待确认浮窗、范围闸与 180 秒超时实机观察（本机无麦克风与隔离钥匙串限制）。

### ACC-P-39 · 桌面动作批次 ui_batch

- **SPEC**：6-145
- **层级**：L1+L2（L1 自动化 + L2 实机）
- **前置**：UI 自动化总开关已开；准备一个前台目标窗口；可经由普通聊天或语音会话让模型生成 `ui_batch` 调用
- **步骤**：
  1. 让模型对已看清目标的窗口下发一批 2–3 步确定性动作（如 activate_window → ui_click → ui_type）：观察逐步执行与浮窗「批量操作 i/n」字幕，事件 `bot-ui-step` 先 running 后终态。
  2. 下发一批含非法步骤（如 13 步、未知 action、ui_type 带换行、缺 windowId）：确认整批预检失败、零动作执行、零步骤事件。
  3. 下发一批首步会被拒绝（如不可信应用未确认或敏感控件）：确认首步拒绝后余步标记 skipped，批次停住不再执行后续步骤。
  4. 确认批次结束只保留最后执行步骤的截图；`ui_batch` 在工具表中登记为变更类且 schema 含 1..12 步。
- **判据**：
  1. 【可核对】`cargo test --lib bot_ui::batch::tests` 通过（预检整批拒绝零执行、schema/注册表契约、拒绝零步骤事件、步进事件与首错停止）。
  2. 【可观测】实机浮窗出现「批量操作 i/n」字幕，事件 `bot-ui-step` 载荷含 `index/total/action/status/detail`，`grep -n "bot-ui-step" src-tauri/src/bot_ui/batch.rs` 命中。
  3. 【可核对】每步经既有总开关 / 窗口闸 / 确认底线 / 前台 / 敏感控件 / 语音预算校验，首错或被拒即停且余步 `skipped`；仅保留最后执行步骤的截图。
  4. 【可核对】`ui_batch` 已登记进 `TOOLS_TABLE`（mutating）与工具 schema，`grep -n "ui_batch" src-tauri/src/bot/registry/schemas.rs src-tauri/src/bot/registry/handlers.rs` 命中。
- **证据**：浮窗批量字幕截图 + `bot.log` / `bot-ui-step` 事件片段 + 非法批次拒绝文本 + 批次结果工具输出
- **失败处置**：批次不执行先看总开关与窗口授权开场白；步骤事件缺失先核对 `src-tauri/src/bot_ui/batch.rs` 事件载荷字段；schema 失败跑 `cargo test --lib bot_ui::batch::tests::schema_and_registry_registration_match_batch_contract`
- **缺口补验**：**待验证（2026-12-25 修复轮）**：L1 已过（`bot_ui::batch::tests` 6 例、`useVcPillState.test.ts` 批量字幕）；实机待补：真实桌面窗口里触发语音指令 `ui_batch` 连续直跑与浮窗逐步字幕（当前环境无麦克风且无法完成 UI 自动化授权）。
