# 语音操控模块审计与 macOS 实机测试报告（2026-12-25）

> 审计对象：`src-tauri/src/voice/`、`src-tauri/src/vc/`、前端 `src/components/VoiceControl/` 及其与
> `bot_chat` / `bot_ui` / `bot_model_loop` / 设置页的接线。
> 基线：HEAD `be28a9a1`（`feat(vc): ui_batch 确定性动作批次与生产语音回合接入`）；工作区另有 5 份
> 2026-12-17/12-22 未跟踪文档（`CODE-REFINEMENT-PLAN`、`LAN-COLLAB-*`、`VOICE-INPUT-*`），本轮未改动。
> 性质：**只读审计**（2026-12-25 初轮未修源码）；同日**首轮修复**已按本报告 F-01~F-18 实施并提交 `f0f94543`（逐项改动、门禁与实机复验记录见 §7.1~§7.4）；随后**第二轮多角度全面复核**（三路只读 verifier，综合 5.7/10、FAIL，4 条 P1 + 15 条 P2/P3）的修复已实施并提交（2026-12-25），逐项见 §7.5；实机测试中即时发现并修复项见 §7.6，真实数据目录实机结果见 §7.7。
> 挂账：本报告全部发现与两轮修复状态登记在 `docs/OUTSTANDING-LEDGER-2026-11-21.md` §二「语音操控专项（VC-1~VC-18）」与 §三。

## 0. 结论摘要

语音模块已从骨架推进到「真实采集 → VAD → SenseVoice ONNX 识别 → 聊天链 → 浮窗投影」的生产接线，
编译、lint、现有单测与前端组件测试全部通过，macOS 实机也能启动、创建原生浮窗、注册并触发全局热键、
显示真实模型就绪状态。但本轮审计与实机发现 **1 条 P0（关闭语音操控开关直接导致进程崩溃）**、
**6 条 P1**（录音上限/取消、finalizing 竞态、停止竞态、不可逆确认底线、确认弹窗体验）、
7 条 P2 与 4 条 P3，其中多条与设计文档/开发计划声称已落地的口径不符。

| 级别 | 数量 | 编号 |
|---|---|---|
| P0 | 1 | F-01 |
| P1 | 6 | F-02 ~ F-07 |
| P2 | 7 | F-08 ~ F-14 |
| P3 | 4 | F-15 ~ F-18 |

**门禁/测试结果（本轮实际执行）**：

- `cd src-tauri && cargo test --lib voice::` → **68 passed, 1 ignored**；`cargo test --lib vc::` → **29 passed**。
- `cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings` → **通过（exit 0）**。
- `npx tsc --noEmit` → **通过（exit 0）**；`npx oxlint src/components/VoiceControl src/components/ChatPanel src/components/SettingsPage` → **exit 0**（仅仓库既有 warning，未逐一清理）。
- `npx vitest run src/components/VoiceControl src/components/SettingsPage/__tests__` → **4 个文件 / 62 tests passed**。
- 12 个 `tests-audit` pytest → **71 passed**；独立守卫脚本（`audit_no_eval.py` / `audit-card-greps.py` / `gen-acceptance-queue.py --check` / `tool-hotspots.py`）此前基线复跑均 exit 0。
- 说明：**未跑全量** `bash scripts/test-all.sh` / 全量 nextest / 全量 vitest（本轮为只读定向审计，非提交前门禁）；Windows 编译与实机未验证。

**macOS 实机结果概要（详见 §4）**：启动、隔离 HOME 模型就绪、浮窗原生窗口（layer=25、52×52 右下角）、
热键注册与前置失败错误卡片（312×44）均通过；**关闭语音操控开关 2/2 复现进程 abort 崩溃（P0）**；
因本机当前无麦克风输入设备（`AVCaptureDevice` 0 个、`system_profiler` 只有扬声器）、且未对真实登录钥匙串
代授权，本轮未验证真实录音/波形/VAD/ASR 与 UI 自动化开启后的完整语音回合。

---

## 1. 审计范围与已读文件

- Rust 内核：`src-tauri/src/voice/{mod,audio,vad,asr,models,permission,hotkey,pill,pill_native}.rs`（全读；行数分别为
  689 / 316 / 218 / 710 / 404 / 249 / 1264 / 497 / 258）。
- 语音会话层：`src-tauri/src/vc/{mod,config,runner,scope,policy,context}.rs`（全读；191 / 197 / 221 / 80 / 172 / 544）。
- 接线：`lib.rs` 热键 handler、`startup/{commands,services}.rs`、`bot_chat.rs`、`bot_chat/flow.rs`、
  `bot/dispatch.rs` 0.58 范围闸、`bot_model_loop/shell.rs`、`bot_ui.rs`、`bot_ui/batch.rs`、`bot_slash.rs`、
  `bot/constants.rs`、`ui/mod.rs` + `ui/macos.rs` 相关、`db/trace.rs`、`error.rs`、`prompts/system.rs`。
- 前端：`src/components/VoiceControl/{VcPill.tsx,VcPillWindow.tsx,useVcPillState.ts,vcBridge.ts,VoiceControlSection.tsx}`
  及测试、`ChatPanel` 语音发送链、`useSettingsToggles.ts`、`SettingsPage` 深链入口。
- 文档契约：`docs/VOICE-CONTROL-DESIGN-2026-12-23.md`、`docs/VOICE-CONTROL-DEVPLAN-2026-12-24.md`、
  `docs/VOICE-CONTROL-HOTKEY-OVERLAY-REDESIGN-2026-12-24.md`、`docs/VOICE-INPUT-DESIGN-2026-12-17.md`、
  `SPEC.md`、`docs/acceptance/*`、`docs/agent-audit-sop-zcode.md`。

---

## 2. 发现明细（带 file:line 与原文 Receipt）

### P0

#### F-01（P0）关闭语音操控开关时 macOS 进程 abort 崩溃（实机 2/2 复现）

- 位置：
  - `src-tauri/src/vc/config.rs:60-86`（关闭分支删 flag → 注销热键 → 清 tracker → 审计 → `pill::sync`）
  - `src-tauri/src/voice/pill.rs:163-180`（`sync` 经 `run_on_main_thread` 调 `close_window`）
  - `src-tauri/src/voice/pill.rs:234-242`（`close_window` 内 `window.destroy()`）
  - 前端 `src/components/SettingsPage/useSettingsToggles.ts:257-282`（关闭开关不弹二次确认，直接 `invoke("vc_set_enabled", {enabled:false})`）
- 原文 Receipt：
  ```rust
  // src-tauri/src/vc/config.rs:86
  crate::voice::pill::sync(app);

  // src-tauri/src/voice/pill.rs:171-177
  if let Err(e) = app.run_on_main_thread(move || {
      if enabled {
          show_window(&app_for_main);
      } else {
          close_window(&app_for_main);
      }
  }) { ... }

  // src-tauri/src/voice/pill.rs:234-238
  fn close_window<R: tauri::Runtime>(app: &AppHandle<R>) {
      if let Some(window) = app.get_webview_window(PILL_LABEL) {
          if let Err(e) = window.destroy() {
              log::warn!(target: "voice::pill", "销毁语音胶囊浮窗失败：{e}");
          }
      }
  ```
- 实机证据：隔离 HOME 实例（HEAD `be28a9a1` debug 二进制 + Vite dev，macOS 26.7.3 / 25G342）在设置 › 语音操控
  点击「已开启」关闭开关：
  - `runtime/flags/vc-enabled.flag` 被删除，`bot.log` 记录 `[2026-12-25 04:31:39.012] INFO | vc.enable_toggle | enabled=false | user=renshi`
    （第二轮同：`04:32:28.481`），随后 stderr 出现
    `fatal runtime error: Rust cannot catch foreign exceptions, aborting`，进程以 Abort trap: 6 退出。
  - 系统崩溃报告 `~/Library/Logs/DiagnosticReports/wmessage-2026-12-25-043217.ips` 与 `wmessage-2026-12-25-043229.ips`
    （副本已存 `~/smokedata-voice-audit-1225/`）：`exception EXC_CRASH / SIGABRT`、`termination
    Abort trap: 6`，故障线程在 `__rust_foreign_exception ← __rust_panic_cleanup ← catch_unwind ←
    tao control_flow_end_handler ← CoreFoundation CFRunLoopObserver`。
- 影响：用户关闭语音操控 = 整个应用直接崩溃退出，未保存的对话/任务状态有丢失风险；作为对照，同一开关「开启」路径正常
  （写 flag、审计 `enabled=true`、浮窗重建 52×52）。此现象与 `docs/VOICE-CONTROL-DEVPLAN-2026-12-24.md:122`「关闭开关…浮窗销毁」
  的实机记录矛盾，应视为回归或环境相关缺陷，修复后须复验。
- 说明：本轮未进一步定位是 `window.destroy()` 自身抛 ObjC 异常还是其触发的 Rust panic 在 tao 观察者回调中跨 FFI；
  建议优先排查「`run_on_main_thread` 闭包内同步 `destroy` 浮窗 WebView」路径（如先 hide/延后销毁或改用安全关闭 API）。

### P1

#### F-02（P1）60 秒录音上限未自动收口

- 位置：`src-tauri/src/voice/mod.rs:34-35`（注释）、`:346-348`（唯一使用点）、`:506-508`（测试）。
- 原文 Receipt：
  ```rust
  // src-tauri/src/voice/mod.rs:34-35
  /// 单段录音上限（秒）：到点自动收口（voice-input 方案同口径）
  const MAX_RECORD_SECS: u64 = 60;

  // src-tauri/src/voice/mod.rs:346-348（release_sync 内）
  if active.started_at.elapsed().as_secs() >= MAX_RECORD_SECS {
      log::warn!(target: "voice", "录音达到 {MAX_RECORD_SECS}s 上限，自动收口");
  }
  ```
- 问题：`MAX_RECORD_SECS` 只在**松开热键**后判断并打一条 warn，没有定时器自动停止采集、没有截断 PCM，也不会广播
  finalizing/自动 release；测试 `:506-508` 仅断言常量等于 60（`assert_eq!(MAX_RECORD_SECS, 60);`）。模块头注释
  `:19` 也写「60 秒上限自动收口」。
- 影响：长按（或热键卡住）超过 60 秒时录音流与 PCM 缓冲无限增长、进入 ASR 的音频超长；违反 `VOICE-INPUT-DESIGN`
  的 60 秒上限契约，且实机录音条计时会持续超过 1 分钟。
- 建议：按下起启动 60 秒计时器，到点自动停止流并走 finalizing/截断，或至少在采集线程侧硬截断并广播收口。

#### F-03（P1）关闭语音操控开关不取消进行中的录音

- 位置：`src-tauri/src/vc/config.rs:60-73`、`:86`；对照 `src-tauri/src/voice/mod.rs:410-424`（`cancel_sync`）。
- 原文 Receipt：
  ```rust
  // src-tauri/src/vc/config.rs:59-73
  match std::fs::remove_file(&path) { ... }
  // flag 已删：注销按住说话热键（失败只记日志，保证关闭后不残留）
  crate::voice::hotkey::unregister_current(app);
  // 关闭时清掉在途语音回合登记，避免重新开启后热键被旧状态占住
  crate::voice::clear_tracked_turn();
  ```
- 问题：关闭分支只删 flag、注销热键、清在途回合登记，**没有**清 `ACTIVE` / 调 `cancel_sync` / 停电平线程 / 关采集流。
  `cancel_sync`（`:410-424`）只由 `vc_cancel` 命令触发；而热键已注销后松开事件不会再到达，`release_sync` 也不会被调用。
- 影响：录音进行中关闭开关，麦克风采集线程、20Hz 电平线程与 `ACTIVE` 会一直保留到进程退出（且 F-01 崩溃直接带走进程）；
  浮窗被销毁后用户没有任何取消入口；属于隐私（麦克风持续采集）与资源泄漏问题，即使修好 F-01 仍会存在。
- 建议：关闭分支在注销热键/销毁浮窗前调用取消逻辑（丢弃 PCM、停流、停电平、发 cancelled/idle），并增加关闭时正在录音的用例。

#### F-04（P1）finalizing 阶段可重入且状态会被旧收口覆盖

- 位置：`src-tauri/src/voice/mod.rs:330-335`（release 先拿走 ACTIVE）、`:382-393`（ASR 成功后才有 TurnTracker）、
  `:276-317`（press 只看 ACTIVE）、`:470-483`（vc_state 只分 Recording/Idle）；
  前端 `src/components/VoiceControl/useVcPillState.ts:260-263`。
- 原文 Receipt：
  ```rust
  // src-tauri/src/voice/mod.rs:330-335
  fn release_sync<R: tauri::Runtime>(app: &AppHandle<R>) -> CommandResult<VcPhase> {
      let active = {
          let mut guard = ACTIVE.lock().expect("语音会话锁");
          guard.take()
      };
      ...
      let phase = VcPhase::Finalizing;
      emit_state(app, &phase);

  // src-tauri/src/voice/mod.rs:382-393
  turn_tracker().track(&turn_id, Instant::now());
  let payload = VcTranscriptReady { turn_id, text: transcript };
  let _ = app.emit("vc-transcript-ready", payload);
  let phase = VcPhase::Idle;
  Ok(finish(app, phase))

  // src-tauri/src/voice/mod.rs:276-284（press_sync 中）
  {
      let guard = ACTIVE.lock().expect("语音会话锁");
      if guard.is_some() { ... }
  }
  ```
  ```ts
  // src/components/VoiceControl/useVcPillState.ts:260-263
  if (p.phase === "idle") {
    if (state.phase === "recording" || state.phase === "finalizing") {
      return fresh();
    }
  ```
- 问题：`release_sync` 一进入就把 `ACTIVE` 取空并同步执行 VAD 裁剪 + ASR（首次加载模型可达秒级），但新的在途回合
  `turn_tracker().track(...)` 直到识别成功后（`:382`）才登记。这段时间内再按热键：`decide_press` 返回 `Record`，
  前置通过后 `ACTIVE` 为空 → `start_capture()` 开新录音并广播 `Recording`。随后旧 release 结束广播
  `vc-transcript-ready`（旧 turn）与 `Idle`；前端收到 `idle` 时若正处于 `recording/finalizing` 会 `fresh()` 清掉新录音 UI，
  但后端新采集仍在运行。此外 `vc_state`（`:470-483`）在 finalizing 期间也返回 `Idle`，浮窗重载/对齐状态不准确。
- 影响：快速连按/识别耗时较长时出现「旧转录发出 + 新录音隐形继续/状态错乱」，用户按新热键可能收不到录音条/取消入口。
- 建议：引入独立 `FINALIZING` 状态阻止或显式取消新 press；在 `release_sync` 入口即保留 turn/占用标记；`vc_state` 返回真实阶段。

#### F-05（P1）同热键停止在 StopGuard 注册前失效

- 位置：
  - 前端 `src/components/ChatPanel/useChatSessionActions.ts:313-319`（`emitVcTurnAccepted` 在 invoke 之前）、`:335`（`invoke("bot_chat", { voiceTurnId ... })`）
  - 后端 `src-tauri/src/bot_chat.rs:242-256`（`begin_vc_turn` + `bind_tracked_turn`）、`src-tauri/src/vc/runner.rs:29-77`（`begin_vc_turn` 内先 `context::assemble()` 才登记）、`src-tauri/src/vc/context.rs:36-72`（窗口枚举/树读取/截图）
  - `src-tauri/src/bot_chat/flow.rs:371`（`StopGuard::new` 才注册）
  - `src-tauri/src/voice/mod.rs:240-245`（同热键停止）、`src-tauri/src/bot_slash.rs:251-268`（`flag_session_stopped` 只遍历已有 guard）
- 原文 Receipt：
  ```ts
  // useChatSessionActions.ts:313-319
  emitVcTurnAccepted({ turnId: voiceTurn.turnId, sessionId: sid, text: voiceTurn.text });
  voiceAccepted = true;
  ...
  // :335
  voiceTurnId: voiceTurn?.turnId ?? null,
  ```
  ```rust
  // voice/mod.rs:240-245
  PressDecision::Stop(session_id) => {
      let _ = app.emit_to("vc-pill", "vc-stop-requested", ());
      crate::bot::bot_stop(app.clone(), Some(session_id))
          .map_err(|e| CommandError::Internal(format!("停止语音回合失败：{e}")))?;
      return Ok(VcPhase::Idle);
  }

  // bot_slash.rs:255-266
  let mut n = 0;
  for (flag, interactive, sid2) in m.values() {
      if *interactive && sid2.as_deref() == session_id {
          flag.store(true, std::sync::atomic::Ordering::SeqCst);
          n += 1;
      }
  }
  Ok(n)
  ```
- 问题：前端在真正调用 `bot_chat` 之前就把 turn 绑定给浮窗/tracker；后端要等 `bot_chat` 进来后先做完
  `begin_vc_turn`（读 UI 开关、`assemble()` 枚举窗口 + AX 树 + 截图，可能是秒级）才在 `flow.rs:371` 创建 `StopGuard`。
  此窗口内再按同一热键：`decide_press` 返回 `Stop(session_id)`，先发 `vc-stop-requested`（浮窗切「正在停止…」），再调
  `bot_stop` 查注册表但尚未有 StopGuard → 返回 0，`Ok` 不报错；实际回合照常跑，tracker 也不清（`BotStop` 没有告知 stop 未生效）。
- 影响：用户在语音回合刚开始时按停止键，界面显示正在停止但机器人继续执行；需再按一次（此时 guard 已存在）才停；安全停止承诺打折。
- 建议：为 session/turn 增加「待停止」标志让 StopGuard 创建时消费；或在 `begin_vc_turn` 前先创建 StopGuard/占位；`bot_stop` 返回 0 时给浮窗明确提示并不要仅靠事件表达停止成功。

#### F-06（P1）不可逆动作确认底线偏离设计（缺少 Place order、无标题/角色/取值判定）

- 设计口径：`docs/VOICE-CONTROL-DESIGN-2026-12-23.md:209`「无标题控件 名单外必确认；可信应用内免确认 → **一律确认**」；
  `:216`「判定材料：控件标题 / 描述 / **角色** 命中词元表……英文：… Publish、**Place order**」；
  `:92/:470` D-6 一律确认。
- 实现 Receipt：
  ```rust
  // src-tauri/src/vc/policy.rs:23-41
  const IRREVERSIBLE_WORDS_EN: &[&str] = &[
      "send", "submit", "confirm", "pay", "purchase", "buy", "delete",
      "remove", "transfer", "authorize", "sign", "publish",
  ];

  // src-tauri/src/vc/policy.rs:57-59
  pub fn node_action_text(node: &UiNode) -> String {
      format!("{} {}", node.title, node.description)
  }

  // src-tauri/src/bot_ui.rs:643-648（ui_type 同款 :790-795）
  let needs_confirm = click_needs_confirm(trusted)
      || (vc
          && crate::vc::policy::action_is_irreversible(&crate::vc::policy::node_action_text(
              &node,
          )));
  ```
- 问题：
  1. 英文词表缺 `place order`（`contains_word` 按整词切分，`"Place Order"` 拆成 `place`/`order` 均不命中），
     而中文词表有对应「下单」；设计明确列出 `Place order`。
  2. `node_action_text` 只拼 `title + description`，未含 `role` 与 `value`（设计点名「标题 / 描述 / 角色」），
     控件的可访问名称常存在于 `value`（如输入框/下拉项）。
  3. **无标题控件一律确认**未实现：`bot_ui.rs:643` 的判定是 `click_needs_confirm(trusted) || (vc && 词表命中)`；
     可信应用内无标题（title/description 为空）或仅有 value 文案的可逆控件会被判为免确认，而设计对此类控件在语音会话
     要求一律确认。
- 影响：语音会话在可信应用里可能无确认执行「Place order」、无标题图标按钮等动作；违背 D-6 与设置页文案
  `src/components/VoiceControl/VoiceControlSection.tsx:309`「发送、支付、删除类动作每次都会弹窗确认」。
- 建议：补齐英文短语匹配（含空格短语）、将 `role`/`value` 纳入判定材料、在语音会话对 `title.trim().is_empty()` 的控件
  强制确认，并加对应单测（可信应用 + 无标题 + Place order）。

#### F-07（P1）需要确认时不把主窗口置前、不发系统通知；主窗口隐藏直接拒绝

- 设计口径：`docs/VOICE-CONTROL-DESIGN-2026-12-23.md:150`「需要确认时：主窗口被带到前台 + 系统通知；胶囊转「待确认」」；
  `:451` R8「确认时主窗口到前台 + 系统通知」；`:234` 同款。
- 实现 Receipt：
  ```rust
  // src-tauri/src/bot_slash.rs:350-366
  let main_visible = app
      .get_webview_window("main")
      .and_then(|w| w.is_visible().ok())
      .unwrap_or(false);
  if !main_visible {
      crate::bot::audit_log(app, &format!("confirm_skipped | {tool} | {} | 主窗口不可见，默认拒绝", ...));
      return deny;
  }
  ```
  - `rg -n 'bring_main_to_front|notification' src-tauri/src/bot_slash.rs src-tauri/src/bot_ui.rs src-tauri/src/voice src-tauri/src/vc`
    只命中 `src-tauri/src/voice/pill.rs:314,329`（打开设置/主窗口的主动点击），确认路径 **无** 置前与通知调用。
  - `vc-confirm` 事件未实现（设计 `:334` 自认「规划中未实现：… vc-confirm、vc-error…」）。
- 影响：用户按住说话让机器人在前台应用执行动作时，若主窗口被隐藏/最小化，遇到危险动作确认会被 `confirm_skipped`
  默认拒绝（即使系统本可把窗口叫到前台并通知用户）；主窗口只是被遮挡时也无系统通知/浮窗待确认提示，用户可能错过
  60 秒超时拒绝。语音免提场景的确认体验与安全承诺不成立。
- 建议：voice 会话确认路径把主窗口带到前台并触发系统通知（已有 notification 插件）；浮窗增加待确认态或至少告知结果；
  在 `ask_confirm_inner` 之前对 voice session 做置前+通知处理。

### P2

#### F-08（P2）3 分钟语音回合超时预算未实现（设计与开发计划均宣称存在）

- 设计：`docs/VOICE-CONTROL-DESIGN-2026-12-23.md:91`「一轮最多 12 个改动类动作、**最长 3 分钟**」；`:374` 同款。
- 开发计划：`docs/VOICE-CONTROL-DEVPLAN-2026-12-24.md:74`
  「`src-tauri/src/bot/constants.rs`：`VC_MAX_MUTATING_ACTIONS=12` / `VC_TURN_TIMEOUT_SECS=180`（SOP 常量表同步）」。
- 实际 Receipt：
  ```rust
  // src-tauri/src/bot/constants.rs:335
  pub const VC_MAX_MUTATING_ACTIONS: u32 = 12;
  ```
  `rg -n 'VC_TURN_TIMEOUT|TURN_TIMEOUT_SECS' src-tauri/src docs/agent-audit-sop-zcode.md docs/VOICE-CONTROL-DEVPLAN-2026-12-24.md`
  仅命中 devplan 那一行；源码、SOP 常量表均无 `VC_TURN_TIMEOUT_SECS`，全仓无任何语音回合超时检查/强制停止/审计。
- 影响：一轮语音指令可无限运行（仅靠 12 次动作预算 + 模型循环自身上限）；设计/计划的 3 分钟上限与 SOP 同步为不实记录。
- 建议：实现按回合的 180s 计时并接入停止/审计，或如实从设计/计划/SOP 中撤回该承诺。

#### F-09（P2）语音错误码未落地：前置失败统一 Internal

- 设计：`docs/VOICE-CONTROL-DESIGN-2026-12-23.md:341` 列出
  `VcDisabled`、`VcUiAutomationOff`、`VcMicDenied`、`VcModelUnavailable`、`VcBusy`、`VcHotkeyTaken`。
- 实际：`src-tauri/src/error.rs:84,145,239,274` 只有 `VcHotkeyTaken`（Rust enum/TS 码/构造器）；`rg 'VcDisabled|VcUiAutomationOff|VcMicDenied|VcModelUnavailable|VcBusy' src-tauri/src` 无命中。
- 前置错误构造 Receipt：
  ```rust
  // src-tauri/src/voice/mod.rs:221-232
  fn precondition_fail<R: tauri::Runtime>(app: &AppHandle<R>, code: &str, message: &str) -> CommandError {
      let phase = VcPhase::Error { code: code.into(), message: message.to_string() };
      emit_state(app, &phase);
      CommandError::Internal(message.to_string())
  }
  // :285-286
  let job = audio::start_capture().map_err(|e| CommandError::Internal(format!("打开麦克风失败：{e}")))?;
  ```
- 影响：`vc_press` / `vc_set_enabled` / 模型下载等错误对前端均为 `INTERNAL`，无法按错误码展示差异化引导或做重试策略；
  `audit_error_codes` 对拍只校验已存在枚举，不会发现设计里承诺的 5 个码缺失。
- 建议：按设计补 5 个错误码并在 `press_sync`/`start_capture`/模型命令映射，同步 TS `errorHandler.ts` 与测试。

#### F-10（P2）音频采集仅支持 F32、降采样缺抗混叠且逐回调丢尾样

- 位置：`src-tauri/src/voice/audio.rs:72-95`（格式分支）、`:154-175`（重采样）。
- 原文 Receipt：
  ```rust
  // audio.rs:72, 93-95
  cpal::SampleFormat::F32 => device.build_input_stream(...)
  other => {
      return Err(format!("不支持的麦克风采样格式（{other}）：需要 f32 输入"));
  }
  // audio.rs:154-155（注释）
  /// 降采样不做抗混叠滤波：语音频带 ≤8kHz，16k 采样的奈奎斯特正好覆盖，
  /// 识别特征提取端（fbank）也只取 ≤8kHz 的 mel 频带。
  // audio.rs:156-169
  pub(crate) fn resample_to_16k(input: &[f32], from_rate: u32) -> Vec<i16> {
      ...
      let out_len = ((input.len() as f64) / ratio).floor() as usize;
      for i in 0..out_len { let pos = i as f64 * ratio; ... a + (b - a) * frac ... }
  }
  ```
- 问题：
  1. 只接 `F32`；大量设备/平台（Windows WASAPI 常见 I16、蓝牙 HFP、部分 CoreAudio 设备）默认输入为 I16/U16/I32，直接报错不可用。
  2. 48k→16k 直接线性插值抽取，无低通抗混叠；8k 以上能量会折叠进语音带，注释把「16k 奈奎斯特 8k」误当成「不需要滤掉原信号 >8k 成分」。
  3. `resample_to_16k` 在每个 cpal 回调上独立做 `floor(len/ratio)`，每回调丢掉小数尾样（如 48k 下 512 帧→170 而非 170.67，
     约 0.39% 时间缺失；44.1k 设备同样存在且每次回调相位重置造成周期性抖动）。
- 影响：跨平台兼容性/识别准确率下降（尤其非 macOS 或 48k 外设）；注释论证会误导后来者。
- 建议：支持 I16/U16/I32 转 F32；改为带抗混叠低通的状态化重采样（跨回调保留余样与相位，或引入成熟重采样库并评估依赖理由）。

#### F-11（P2）模型下载/校验/引擎缓存的内存与失败恢复问题

- 位置：`src-tauri/src/voice/models.rs:98-129`、`:209-268`、`:272-320`；`src-tauri/src/voice/asr.rs:387-421`。
- 原文 Receipt：
  ```rust
  // models.rs:98-117
  fn spec_ready(...) -> bool {
      ...
      let Ok(bytes) = std::fs::read(&path) else { return false; };
      let mut hasher = sha2::Sha256::new();
      hasher.update(&bytes);
  // models.rs:220-224
  // 半份文件先写 .part，校验通过才改名——中断不留「存在但坏」的假模型
  let mut downloaded: Option<Vec<u8>> = None;
  // models.rs:291
  let mut out: Vec<u8> = Vec::with_capacity(expect_bytes as usize);
  // models.rs:246-255 全量下载到内存并校验后才 write_flag_file(&part, &bytes)
  // asr.rs:387-390
  static ENGINE: OnceLock<Result<AsrEngine, String>> = OnceLock::new();
  fn engine<R: tauri::Runtime>(app: &AppHandle<R>) -> Result<&'static AsrEngine, String> {
      ENGINE.get_or_init(|| { ... })
          .as_ref().map_err(|e| e.clone())
  }
  ```
- 问题：
  1. `fetch_model` 注释称「流式下载、边收边发进度、半份文件先写 .part」，实际 239MB 全程缓存在 `Vec<u8>`（并预分配），
     下载完成后才一次性写 `.part` → 内存峰值翻倍、下载中断不会留下 `.part`，且与注释承诺不符。
  2. `spec_ready` 首次校验（缓存未命中，包括首次按热键）把整份 239MB `std::fs::read` 进内存再 sha256；设置页状态查询、
     按热键前置都可能在这里阻塞并产生 239MB 临时峰值。
  3. `ENGINE: OnceLock<Result<...>>` 把**首次加载失败**（例如 ORT preflight 临时异常、词表/模型读取失败）永久缓存到进程退出；
     用户重新下载模型后仍然只得到同一个 `Err`，必须重启应用。
- 影响：低内存机器/首次启动抖动/瞬时失败不可恢复；下载可靠性差。
- 建议：下载改真正流式写 `.part` 并增量算 hash（失败保留/清理 `.part`）；`spec_ready` 用流式读 hash；`ENGINE` 只缓存成功结果，
  失败返回可重试（或提供显式重载）。

#### F-12（P2）ASR 无黄金向量/真模型回归测试；VAD 忽略测试在当前测试环境无法运行

- 设计/输入方案：`docs/VOICE-INPUT-DESIGN-2026-12-17.md:398`
  「**Phase 0 必须用参考实现生成 10 条黄金 fbank 向量做单测**，不能凭文档猜参数」；`:475` 要求黄金向量对拍覆盖
  fbank/LFR/CMVN + 空输入/不足一帧/长度对齐。
- 实际 Receipt：
  - `src-tauri/src/voice/asr.rs:504-695` 测试只有矩阵形状、mel 往返、Hamming 窗、帧数公式、LFR/CMVN 形状、CTC 解码与
    `load_tokens` 等；`:692-695` 的 `transcribe_uses_engine_and_full_inputs` 是 `let src = include_str!("asr.rs");`
    字符串守卫，不是真模型推理测试；全仓无黄金 fixture、无真实 ONNX 推理测试。
  - `src-tauri/src/voice/vad.rs:198-200`：
    ```rust
    fn vad_trims_silence_on_synth_audio() {
        let app = tauri::test::mock_app();
        let mut vad = VadSession::load(app.handle()).expect("VAD 模型应已下载");
    ```
    运行 `cargo test --lib voice::vad -- --ignored` 实测失败：`panicked at src/voice/vad.rs:200:54: VAD 模型应已下载:
    "VAD 模型未下载：请到 设置 › 语音操控 下载语音模型"`（`mock_app` 的数据目录与真实数据目录不同，测试说明「先在设置里点下载」
    无法直接满足）。
- 影响：DSP 公式方向/参数/CER 回归无自动化保护（识别链错误只能靠人工听），VAD 真模型冒烟形同虚设；
  与方案要求的 Phase 0 对拍未闭环。
- 建议：按方案提交小型黄金向量 fixture 与对拍单测；为真模型测试提供可配置模型目录（环境变量/测试参数）并接入可选 CI/手工脚本。

#### F-13（P2）语音操控未进 SPEC / 验收矩阵 / 验收卡 / 队列；文档账实不符

- 设计同步要求：`docs/VOICE-CONTROL-DESIGN-2026-12-23.md:495-505`「落地时须同步：1. `SPEC.md`…新增功能条目
  （语音操控、`ui_key` / `ui_scroll`、应用级白名单之上的语音确认底线）；`docs/acceptance/matrix.csv` 加行；新卡文件。…」。
- 实际：
  - `rg -n '语音' SPEC.md` 仅 `:325` 一处（既有桌面自动化条目里提「语音操控会话」底线），没有语音操控功能条目、
    热键/浮窗/模型下载/`ui_batch` 条目。
  - `rg -n '语音|voice|vc-' docs/acceptance/matrix.csv docs/acceptance/cards-*.md docs/acceptance/realmachine-queue.md` → **零命中**。
  - `docs/VOICE-CONTROL-DEVPLAN-2026-12-24.md:253-256` 自认 `ui_batch` 真实桌面动作与「生产语音全链路」尚未实机走通。
  - 另见 F-08：devplan `:74` 声称 `VC_TURN_TIMEOUT_SECS=180` 已落地且 SOP 同步，SOP 常量表无此常量。
- 影响：语音模块不受 SPEC/矩阵/门禁追踪，后续验收队列无法覆盖；文档宣称与代码账实不一致会误导审计与发布。
- 建议：补齐 SPEC 功能条目、矩阵行与验收卡（含实机判据），修正 devplan/SOP 的失实记录；`ui_batch`/语音全链路实机项进入待验队列。

#### F-14（P2）设计承诺未闭合：遮蔽名单、鼠标抢占、留痕一键清除、操控模型/诊断等

- 设计口径与实现现状（部分已被设置页文案标注为「随内核收尾批次提供」）：
  1. **遮蔽名单**：设计 `docs/VOICE-CONTROL-DESIGN-2026-12-23.md:31,89`（名单内应用处在前台时不读树、不截图并提示）；
     `vc/context.rs:36-72` 直接取 `focused` 窗口，无任何名单判定；`src/components/VoiceControl/VoiceControlSection.tsx:714`
     自认「遮蔽名单、操控模型与诊断随内核收尾批次提供」。
  2. **D-9 鼠标抢占**：设计 `:476` 推荐「做」；`rg -n 'preempt|抢占|pause_override' src-tauri/src/vc src-tauri/src/voice src/components/VoiceControl`
     无实现（仅命中热键校验注释里的「抢占」字面）。
  3. **D-10 留痕截图一键清除**：设计 `:376,422,453,474` 要求「留痕截图可一键清除 / 设置页显示占用体积」；实际动作留痕
     截图写入 `AI_Gen_Files/wm-ui-*.png`（`src-tauri/src/bot_ui.rs:410`、`:449` 的 `wm-ui-vc-settle-*.png`），
     只有数据库 trace 清理 `trace_clear_before`（`src-tauri/src/db/trace.rs:779`），没有任何命令/UI 清理这些 PNG 文件。
     设置页 `VoiceControlSection.tsx:715` 却写「动作留痕截图可一键清除」，实机首页截图下确实存在 `AI_Gen_Files/wm-ui-before-*.png`。
  4. **D-11 操控模型 + 视觉探针**、**R6 诊断卡**、`vc-partial` / `vc-caption` / `vc-confirm` / `vc-error` 事件均未实现
     （设计 `:334` 自认规划中）。
- 影响：隐私/安全预算承诺（遮蔽、抢占、清除留痕）没有对应功能；设置页文案过度承诺；后续若按设计验收会直接判缺项。
- 建议：将本轮 Cu 未实现项按批次明确登记挂账/排期，至少先实现/撤回设置页「一键清除」与「遮蔽名单」文案承诺，避免误导用户。

### P3

#### F-15（P3）过时源码注释与产品口径

- `src-tauri/src/voice/mod.rs:10-12`：
  ```rust
  //! **切片边界**：`asr::transcribe` 在 DSP 落地前恒 Err（见 asr.rs）——按下 /
  //! 采集 / VAD / 事件链路全部真实可用，识别未就绪时胶囊转错误态并给出
  ```
  实际 ASR DSp 已落地（`asr.rs` 含完整 fbank/LFR/CMVN/ONNX/CTC），注释过期。
- `src-tauri/src/vc/mod.rs:11-15`：
  ```rust
  //! **音频内核未实施**：采集 / VAD / 识别按 ...
  //! 生产上没有任何入口能开启语音会话——登记表在册即生效...
  //! 没有音频内核时登记表恒为空，语音会话口径自然不触发...
  ```
  实际 `voice/` 音频内核与 `bot_chat(voiceTurnId)` 生产入口已接线（`bot_chat.rs:242-256`）。
- `src-tauri/src/vc/config.rs:6-8` 仍写「（胶囊显隐 + 未来的热键入口）」，热键入口已落地（`hotkey.rs`）。
- 影响：审阅者/后来模型会被注释带偏；建议同步更新。

#### F-16（P3）停止/忽略路径反馈不一致

- `src-tauri/src/voice/mod.rs:239`：`PressDecision::IgnorePendingTurn => return Ok(VcPhase::Idle)`，在 10 秒待绑定窗口内按热键
  静默返回 Idle，无任何浮窗提示（用户以为没反应）。
- `src-tauri/src/voice/mod.rs:241-243`：先 `emit_to("vc-pill", "vc-stop-requested", ())` 再 `bot_stop(...)?`；若 `bot_stop`
  返回 Err，浮窗已经通过 `useVcPillState.ts:388-390` 切到「正在停止…」，但实际停止失败且没有纠错。
- 建议：忽略态给轻提示；停止事件放到 `bot_stop` 成功（或至少返回后按结果更新）再发。

#### F-17（P3）浮窗 reducer 仅按 sessionId 过滤 `bot_delta` / `bot_upserted`，缺少 turn 级围栏

- `src/components/VoiceControl/useVcPillState.ts:220-221`：
  ```ts
  function matchesSession(state: VcPillState, sessionId: string): boolean {
    return state.sessionId !== null && state.sessionId === sessionId;
  }
  ```
  `:392-411`（`bot_delta`）与 `:550-563`（`bot_upserted`）都只用 sessionId 过滤；`turnId` 仅用于 turn 级事件
  （transcript/accepted/failed/handshake）。同一聊天会话连续两次语音轮时，若上一轮迟到的 `bot-chat-delta`/`bot-msg-upserted`
  在新轮 `working` 期间到达且 `seq` 检查不拦住（新轮 `lastDeltaSeq` 被重置），可能渗入新轮 reply。
- 影响：低概率内容串轮（取决于事件时序）；建议事件信封带 turnId 或由前端记录本轮起始 seq/turn 围栏。

#### F-18（P3）损坏热键配置下切换「完成后自动收起」会静默重置热键为默认

- `src-tauri/src/voice/hotkey.rs:799-816`：`set_auto_collapse_with` 用 `let sc = configured_shortcut(app, Platform::current());`
  然后 `write_settings(app, sc, enabled)?`；`configured_shortcut` 在配置损坏/非法时回落平台默认（`:445-480` 只打 warn 日志），
  于是仅切换自动收起也会把原热键字段覆写为默认，UI 没有「配置损坏已回落」的显式提示。
- 影响：低概率——配置已损坏时用户失去恢复自定义键位的机会且无感知。建议写设置时保留原热键字符串或显式提示回落。

---

## 3. 门禁与测试执行记录

| 检查 | 命令 | 结果 |
|---|---|---|
| Rust 语音内核单测 | `cd src-tauri && cargo test --lib voice::` | 68 passed, 1 ignored |
| Rust 语音会话单测 | `cd src-tauri && cargo test --lib vc::` | 29 passed |
| Clippy | `cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings` | exit 0 |
| TS 类型 | `npx tsc --noEmit` | exit 0 |
| 前端定向测试 | `npx vitest run src/components/VoiceControl src/components/SettingsPage/__tests__` | 4 files / 62 passed |
| 前端 lint | `npx oxlint src/components/VoiceControl src/components/ChatPanel src/components/SettingsPage` | exit 0（既有 warning 未清） |
| 守卫 pytest | 12 个 `tests-audit/*.py`（error_codes / module_map / tauri_bridge / doc_claims / bot_namespace / file_size / constants_single_source / acceptance_matrix / sop_baseline / config_write_migration / blanket_downgrade / csp_config） | 71 passed |
| 独立守卫 | `audit_no_eval.py` / `audit-card-greps.py` / `gen-acceptance-queue.py --check` / `tool-hotspots.py` | exit 0（245 files in no_eval） |
| 音频单测定向 | `cargo test --lib voice::audio::tests::input_device_enumeration_works` / `start_capture_reports_missing_device` | 各 1 passed |
| VAD 真模型冒烟 | `cargo test --lib voice::vad -- --ignored` | **FAILED**：`VAD 模型未下载`（mock_app 数据目录，见 F-12） |

未执行：`bash scripts/test-all.sh`、全量 `cargo nextest`、全量 `npm test`、Windows 交叉编译。本轮为只读审计，
未修任何代码，工作区在审计后除本报告与台账/地图文档外无改动。

---

## 4. macOS 实机测试记录

### 4.1 环境与方法

- 机器/系统：macOS 26.7.3（25G342），arm64，单显示器 1920×1080。
- 构建：HEAD `be28a9a1` 的已有 debug 二进制 `src-tauri/target/debug/wmessage`（Dec 25 03:48 构建，233,663,240 字节）
  + 本地 Vite dev（`npm run dev`，`http://localhost:1420`）。
- 隔离环境：`HOME=/tmp/wm-voice-audit`（不触碰真实数据目录）；复制真实模型三件
  （VAD 1,250,932 B / SenseVoice 239,233,841 B / tokens 315,894 B）、`vc-settings.json`
  `{"version":2,"hotkey":"control+KeyQ","autoCollapse":true}`、`vc-enabled.flag`。
- 真实数据核验：测试后真实 `~/Library/Application Support/com.renshi.wmessage/bot.log`（mtime 仍 Dec 24 23:32:21）、
  `vc-settings.json`（Dec 24 22:34:48）、真实 `~/Library/Keychains/login.keychain-db`（mtime 仍 Dec 25 01:17:11）
  与默认/搜索列表均未变化。
- 输入设备现状：`system_profiler SPAudioDataType` 仅列「Mac mini扬声器」（默认输出，无输入）；`swift` 枚举
  `AVCaptureDevice.devices(for: .audio)` 返回 **audio devices: 0**；`ffmpeg -f avfoundation -list_devices` 无音频输入。
- 钥匙串说明：隔离 HOME 初始无默认钥匙串，为通过 UI 自动化前置尝试创建隔离钥匙串并写入 `wmessage.bot.v1 /
  ui-automation-token`；系统弹出「wmessage 想要访问你的钥匙串中的密钥 “wmessage.bot.v1”」授权框时**全部点击拒绝/取消**，
  未输入任何真实登录密码、未授权访问真实登录钥匙串；最终测试改用不带 `ui-enabled.flag` 的隔离实例（`ui_enabled` 在 flag
  缺失时直接 return false，不触发钥匙串读取）。真实钥匙串默认项/列表/mtime 均未变。
- 操作工具：`CGWindowListCopyWindowInfo` Swift 脚本枚举窗口层级/尺寸；`CGEvent` 合成 Ctrl+KeyQ 长按；`screencapture`
  抓窗口/全屏截图；c(`cliclick`) 点击设置页控件。曾因 cliclick 参数格式把 Ctrl 留在按下态导致一次右键菜单，随后已释放
  修饰键（`CGEventSource.flagsState` 复核 ctrl=false）并重新验证，未计入应用缺陷。

### 4.2 实机结果

| # | 项目 | 结果 | 证据 |
|---|---|---|---|
| 1 | 隔离实例启动、原生浮窗创建、右下角锚定 | **PASS**：`CGWindowList` 见 `owner=wmessage name=语音操控 layer=25 pid=… x=1848 y=926 w=52 h=52`（主窗口 layer=0）；关闭/开启后重建同位置 | `evidence/settings-page3.png`、`evidence/enable-confirm.png`、`evidence/enabled-state.png` |
| 2 | 设置 › 语音操控页面真实数据展示 | **PASS**：开启语音操控「已开启」；「允许机器人操作桌面界面 未开启」；麦克风权限「已授权」；热键 `⌃Q·当前`、状态「已注册」、应用级警告「⌃Q 在终端里是流控恢复键（XON）…」；完成后自动收起「已开启」；本地模型三行「已就绪」且汇总「全部就绪」（Silero VAD 1.2MB / SenseVoice 239MB / tokens 0.3MB） | `evidence/voice-settings2.png`、`evidence/voice-settings-models.png` |
| 3 | 全局热键触发 + 前置失败错误卡片 | **PASS**：合成 Ctrl+KeyQ 长按 → `error.log` 记录 `[2026-12-25 04:33:08.443] WARN | voice | msg=PTT 热键处理失败：内部错误：语音操控以「允许机器人操作桌面界面」为前置：请先在 设置 › 机器人 开启`；浮窗由 52×52(X=1848,Y=926) 变为 312×44(X=1588,Y=934) 显示错误条并保持右下角锚定 | `evidence/full-pill-error.png`、`evidence/pill-error-closeup.png`（312×44） |
| 4 | 开启语音操控（二次确认 → flag → 热键 → 浮窗） | **PASS**：确认弹窗文案「开启后（语音内核就绪后）…确认开启？」→ 确定后 `runtime/flags/vc-enabled.flag`（0600，内容 `1`）、`bot.log` `vc.enable_toggle | enabled=true | user=renshi`、浮窗重建 52×52 | `evidence/enable-confirm.png`、`evidence/enabled-state.png` |
| 5 | **关闭语音操控开关** | **FAIL / P0**：点击「已开启」→ `vc.enable_toggle | enabled=false` 落日志、flag 删除；随后 stderr `fatal runtime error: Rust cannot catch foreign exceptions, aborting`，进程 abort trap 6；两次独立复现（`04:31:39`、`04:32:28`），系统 `.ips` 已存证 | `bot.log`、`error.log`、两份 `wmessage-2026-12-25-*.ips`（副本在 `~/smokedata-voice-audit-1225/`） |
| 6 | 浮窗点击唤回主窗口（`vc_pill_open_main`） | **未取得有效证据**：点击试验受残留 Ctrl 修饰键干扰，打开的是 WebView 右键菜单（Reload/Inspect Element）；未做干净二次验证，列为未覆盖 | `full5.png`（菜单可见） |
| 7 | 真实麦克风录音、波形、VAD、ASR 识别 | **未执行**：本机 0 个音频输入设备（仅输出扬声器）；无法走到 `audio::start_capture` 成功路径。另静音/无设备时的错误文案路径也未在开启 UI 自动化后验证 | 见 §4.1 |
| 8 | UI 自动化开启后的完整前置链 / 真实语音回合 LLM / `ui_batch` / 停止热键 / 提问卡 / 自动收起到待命 | **未执行**：隔离 HOME 无可用钥匙串，且按约定未对真实登录钥匙串授权；无 LLM 会话配置；无输入设备。本轮以代码审查 + 组件/单测覆盖部分状态机，不冒充实机通过 | 见 §4.4 |
| 9 | 多显示器/混合 DPI、Windows 全部项目 | **未验证**（本机单屏，无 Windows 环境） | — |

### 4.3 证据清单（已持久化副本）

- 目录：`~/smokedata-voice-audit-1225/`（副本，避免 `/tmp` 清理）
  - `bot.log`、`error.log`：隔离实例日志（含 04:33:08 PTT 前置失败与 04:31:39/04:32:28 `vc.enable_toggle enabled=false` 后崩溃记录）。
  - `wmessage-2026-12-25-043217.ips`、`wmessage-2026-12-25-043229.ips`：系统崩溃报告（EXC_CRASH/SIGABRT，Abort trap 6，
    栈顶 `__rust_foreign_exception`/tao runloop observer）。
  - `evidence/voice-settings2.png`、`voice-settings-models.png`：语音设置页与模型「全部就绪」。
  - `evidence/enable-confirm.png`、`enabled-state.png`、`repro-voice-page.png`：开启确认 / 开启完成 / 关闭后页面。
  - `evidence/full-pill-error.png`、`pill-error-closeup.png`：热键前置失败错误卡片（312×44）。
  - `evidence/settings-page3.png`：设置页入口（用于坐标定位）。
- 原始隔离 HOME 与临时脚本在 `/tmp/wm-voice-audit`（可随时清理；证据已复制）。

### 4.4 实机未覆盖与限制（如实声明）

1. **无音频输入设备**：`AVCaptureDevice` 0 个、`system_profiler` 只有 Mac mini 扬声器，故无法验证真实录音、波形电平、
   VAD 裁剪、SenseVoice ONNX 推理、识别耗时、60 秒上限（F-02 只能源码确认）与麦克风设备错误链。虽然设置页显示麦克风
   「已授权」（权限状态由 TCC 状态查询，不等于存在设备），也不代表采集可用。
2. **未启用 UI 自动化总开关**：开启需要系统凭据存储令牌匹配；隔离 HOME 的钥匙串尝试触发系统授权框后按约定拒绝，
   未改动真实钥匙串。因此本次没有走到模型就绪之后的热键路径、`begin_vc_turn`/`bot_chat` 语音回合、`ui_batch`、
   确认弹窗与同热键停止等实机链路；这些仍只有单测/组件测试/源码审查背书。
3. **macOS 26.7.3 / arm64 / 单屏 / debug 构建 + Vite dev**：未验证发布打包版、Intel Mac、Windows、多屏/混合 DPI。
4. **崩溃根因范围**：F-01 已稳定复现 2/2 并拿到系统栈，但本轮未进一步判定「`window.destroy()` 抛 ObjC 异常」还是
   「tao observer 内 panic 跨 FFI」的具体根因；修复轮需在同类环境复验关闭开关 + 重开 + 录音中关闭（F-03）路径。

---

## 5. 与设计与开发计划的差异速览

| 设计/计划承诺 | 实际状态 | 发现 |
|---|---|---|
| 一轮最长 3 分钟（`VOICE-CONTROL-DESIGN:91`；devplan:74 称已落 `VC_TURN_TIMEOUT_SECS=180`） | 未实现，SOP 也无 | F-08 |
| 不可逆：可信应用仍确认、无标题一律确认、含角色/Place order（`:209,:216`） | 英文缺 Place order、无标题/角色/取值未判 | F-06 |
| 确认时主窗口到前台 + 系统通知 + 胶囊待确认（`:150,:451`） | 仅主窗口可见才弹确认，否则直接拒绝；无置前/通知 | F-07 |
| 错误码 `VcDisabled/VcUiAutomationOff/VcMicDenied/VcModelUnavailable/VcBusy`（`:341`） | 全部未实现，统一 Internal；仅 `VcHotkeyTaken` | F-09 |
| 遮蔽名单、D-9 鼠标抢占、D-10 留痕一键清除、D-11 操控模型+探针、诊断卡、`vc-partial`/`vc-confirm` 等 | 未实现；UI 文案已自认部分后移，但「动作留痕截图可一键清除」仍写进设置页 | F-14 |
| SPEC/矩阵/卡/队列同步（`:495-506`） | SPEC 仅 `:325` 提到底线；矩阵/卡/队列零语音条目 | F-13 |
| 60 秒自动收口（`voice/mod.rs:19,34`） | 仅松开时 warn，无自动停 | F-02 |
| 下载「流式、半份先写 .part」注释 | 全量 Vec 缓冲后写盘；哈希整文件读入 | F-11 |
| 语音全链路 / `ui_batch` 实机验证（devplan §10 未覆盖段落） | 仍未覆盖；本次新增发现关闭开关崩溃 | §4 |

---

## 6. 后续建议（下一轮修复顺序）

1. **先止血 P0**：修 F-01（关闭开关崩溃）并补实机复验（关闭/开启/录音中关闭）。
2. **P1 安全/状态**：F-02 60s 自动收口 → F-03 关闭取消录音 → F-04 finalizing 互斥 → F-05 停止竞态 → F-06 确认底线 → F-07 确认置前/通知。
3. **P2 账实与质量**：F-08 超时预算（或撤回承诺）→ F-13 SPEC/矩阵/卡同步 → F-09 错误码 → F-10 音频兼容/重采样 → F-11 模型下载/引擎重试 → F-12 黄金向量与真模型测试 → F-14 未闭合设计项排期/文案校正。
4. **P3 清理**：过时注释、反馈一致性、reducer turn 围栏、损坏配置保护。
5. 有麦克风的 macOS 环境或 Windows 机器就绪后，按 §4.4 补齐真实录音/识别/语音回合/`ui_batch` 实机项。

---

---

## 7. 2026-12-25 修复轮记录（F-01 ~ F-18）

> 性质：修复轮（已合入 `f0f94543`；用户要求「修复」）。源码注释遵守仓库约定（不写审计编号/日期/拍板记录）；行为变更补测试并跑定向 + 全量门禁；实机在隔离 HOME `/tmp/wm-voice-audit` 进行（未触碰真实数据目录与真实钥匙串）。

### 7.1 逐项修复状态

**P0**

- **F-01（P0）关闭开关崩溃 —— ✅ 已修 + 实机复验通过**
  - `voice/pill_native.rs` 记录替换前的原类（`ORIGINAL_CLASS`）并新增幂等 `restore(window)` 还原 isa；`voice/pill.rs::close_window` 与新增 `teardown_on_exit(app)` 均先 restore 再 `window.destroy()`；`lib.rs` 的 `RunEvent::ExitRequested` 在 `main.destroy()` 前调用 `voice::pill::teardown_on_exit(app)`。
  - 回归测试：`pill::tests::close_restores_native_class_before_destroy`（`voice::pill` 9 passed）。
  - 实机（隔离 HOME，debug 重建）：开启语音操控出现 52×52 layer=25 浮窗 → 点击关闭：`vc.enable_toggle | enabled=false`、flag 删除、浮窗销毁、进程存活、stderr 0 条 `OBJC_EXCEPTION`/fatal、无新崩溃 `.ips` → 再次开启成功 → 在浮窗开启态 ⌘Q 退出：`app_exit_cleanup` 正常落日志、无崩溃；证据 `~/smokedata-voice-audit-1225/fix-2026-12-25/`（`fix-enabled.png`、`fix-blocklist-saved.png`、`bot.log`、`app-fix.out`、`app-fix2.out`）。

**P1**

- **F-02（P1）60 秒录音上限 —— ✅ 已修（L1；真实麦克风实机待补）**：`voice/mod.rs` 新增 60 秒看门狗线程（`recv_timeout(MAX_RECORD_SECS)` + `truncate_to_record_limit`）自动截断并收口；`RECORD_SEQ` 防止旧计时器误停新录音；`Active` 带 `timer_stop`。测试 `max_record_window_matches_the_design`、`record_limit_truncates_pcm_only_after_deadline`。
- **F-03（P1）关闭开关不取消录音 —— ✅ 已修（L1；实机待补）**：`vc/config.rs` 关闭分支在注销热键前调用 `voice::cancel_active(app)`（清 ACTIVE、停采集/电平线程、清 tracker）；测试 `watchdog_finalize_guard_and_disable_cancel_are_wired` 源码守卫。
- **F-04（P1）finalizing 可重入/旧收口覆盖 —— ✅ 已修（L1）**：`voice/mod.rs` 增加 `FINALIZING` 互斥与 `CANCEL_FINALIZE` 取消令牌、`FinalizeGuard`、`current_phase()`（finalizing 优先）、新回合/取消路径使旧收口失效；测试 `watchdog_finalize_guard_and_disable_cancel_are_wired`、`current_phase_reports_finalizing_and_recording`。
- **F-05（P1）同热键停止竞态 —— ✅ 已修（L1）**：`app_state.rs` 增加 `PendingStopMap`/`pending_stops`（执行期表 15→16，注释同步）；`bot_slash.rs` 新增 `PENDING_STOP_TTL_MS=10_000`、`record_pending_stop`/`take_pending_stop`（10 秒待绑定窗口）、`StopGuard::new` 消费 pending、`bot_stop_for_voice`；`bot_chat.rs` 在 `ChatGuard::acquire` 之后创建 `StopGuard::new(app, true, session_id)` 并归一化 `voice_turn_id`；`bot_chat/flow.rs::bot_chat_guarded` 改为接收外部 `StopGuard`（`bot_chat_inner` 自取）。测试 `bot_slash::` 18 passed、`bot_chat::user_turn_tests` 14 passed。
- **F-06（P1）不可逆确认底线 —— ✅ 已修（L1）**：`vc/policy.rs` 不可逆词表加入 `place order` 并支持连续词窗口短语；`node_action_text` 合并 title/description/role/value；新增 `node_needs_confirm(trusted, vc_session, &node)`（未信任或无标题或不可逆即需确认）；`bot_ui.rs` 的 `ui_click`/`ui_type` 改用共享判定（敏感控件禁填独立不变）。测试 `english_phrases_and_extra_node_fields_are_checked`、`vc_confirm_requires_untitled_and_irreversible_controls`、`ui_click_and_type_use_shared_vc_confirm_policy`。
- **F-07（P1）确认时不置前/不通知/浮窗无待确认 —— ✅ 已修（L1；实机全链待补）**：`bot_slash.rs::ask_confirm_inner` 对语音会话在可见性检查前：`bring_main_to_front` → 审计 `vc.confirm_required` → `notify_voice_confirm`（现有 notification 插件，标题「语音操控需要确认」）→ 向 `vc-pill` 发 `vc-confirm {id,tool,detail}`；前端 `useVcPillState` 订阅 `vc-confirm` 并置 `confirm` 状态，`VcPill` 处理中卡片切「语音操控：待确认」（显示 `待确认：<工具>`，按钮保留「在主窗口查看」），工具完成/停止/终态/终稿清除待确认。测试 `voice_confirm_brings_main_front_and_audits`、`voice_confirm_wires_front_notification_and_pill_event`、`useVcPillState.test.ts`、`VcPill.test.tsx`。

**P2**

- **F-08（P2）180 秒回合超时 —— ✅ 已修（L1）**：`bot/constants.rs` 新增 `VC_TURN_TIMEOUT_SECS=180`（SOP §2.1 常量表与 `audit_sop_baseline.py` 对拍）；`bot_slash.rs` 新增 `VoiceTurnTimer`/`start_voice_turn_timer`，超时后 `token.stop()` + 审计 `vc.turn_timeout` + `vc-stop-requested`；`bot_chat.rs` 启动计时器并与 `StopGuard` 同生命周期；devplan 失实记录已改正。
- **F-09（P2）语音错误码 —— ✅ 已修（L1）**：`error.rs` 增 `VcDisabled`/`VcUiAutomationOff`/`VcMicDenied(String)`/`VcModelUnavailable(String)`/`VcBusy(String)`（枚举/ALL/as_str/message/is_recoverable）；`voice/mod.rs::precondition_fail` 按失败类别返回稳定错误码与行动文案；`voice/models.rs` 未知模型→`VcModelUnavailable`、下载中→`VcBusy`；`src/lib/errorHandler.ts` union/ALL/hint 同步；`error::tests` 32 passed、`errorHandler.test.ts` 通过、`audit_error_codes.py` 4 passed。
- **F-10（P2）音频格式/抗混叠/重采样 —— ✅ 已修（L1）**：`voice/audio.rs` 泛型支持 cpal 常见采样格式转 f32；新增 RBJ 低通 `Biquad` + 6 阶 Butterworth Q 表（中段用 `FRAC_1_SQRT_2`）抗混叠 + 跨回调保留缓冲/相位的 `StreamResampler`，`resample_to_16k` 测试包装；测试 11 passed（分块与整段逐样本一致、48k→16k 整 16000 样本、440Hz 不衰减、10kHz 衰减、全格式接线）。
- **F-11（P2）模型下载/校验/引擎缓存 —— ✅ 已修（L1）**：`voice/models.rs` 流式写 `.part` 边下边算 sha256，校验通过改名、失败清残留；`spec_ready` 改流式哈希；`voice/asr.rs` 引擎缓存改为 `OnceLock<Mutex<Option<Arc<AsrEngine>>>>`，只缓存成功加载、失败可重试。
- **F-12（P2）黄金向量/真模型测试 —— ✅ 已修（L1 + 手动真模型）**：新增 `scripts/gen-voice-asr-golden.py`（独立 numpy 参考实现）与 `src-tauri/tests/fixtures/voice_asr_golden.json`（10 组合成音频的 fbank/LFR/CMVN 期望，容差 rel≤1e-3）；`voice/asr.rs` 黄金测试与 ignored 真模型冒烟；`voice/models.rs` 支持 `WMESSAGE_VOICE_MODEL_DIR` 覆盖模型目录；隔离模型目录实跑 `voice::vad::tests::vad_trims_silence_on_synth_audio -- --ignored` 与 `voice::asr::tests::real_model_pipeline_smoke -- --ignored` 均 ok。
- **F-13（P2）SPEC/矩阵/卡/队列与文档账实 —— ✅ 已修（门禁通过）**：`SPEC.md` §6 末尾新增 4 条功能（6-142 语音操控与浮窗/遮蔽、6-143 语音模型与识别、6-144 语音会话执行口径与确认底线、6-145 `ui_batch`）；`docs/acceptance/cards-09-voice.md` 新增 ACC-P-36~39；`matrix.csv` 新增 4 行（D6 / L1+L2 / 未验，缺口含「缺实机：」）；`gen-acceptance-queue.py` 重新生成实机队列；`event-names.md` 补 5 个审计事件（`vc.blocked_app_skip`/`vc.blocklist_change`/`vc.confirm_required`/`vc.trace_shots_clear`/`vc.turn_timeout`）与前端 `vc-confirm`（计数 316）；`VOICE-CONTROL-DEVPLAN-2026-12-24.md` 更正批 2 中 `VC_TURN_TIMEOUT_SECS`、`BotConfig.voiceControl`/`vc_settings_get/set`、错误码与未实现项登记的失实/计划口径；`docs/agent-audit-sop-zcode.md` 与 `docs/rust-bot-architecture.md` 同步新常量与新文件；`audit_acceptance_matrix.py` 9 passed、`audit_sop_baseline.py` + `audit_module_map.py` 16 passed。
- **F-14（P2）未闭合设计项 —— 🟡 部分闭环**：
  - ✅ 遮蔽名单：新增 `vc/blocklist.rs`（`voice-blocklist.json`，trim/去空/忽略大小写去重、整名大小写不敏感匹配、缺失/损坏按空名单）；命令 `vc_blocklist_get/set` 注册；`voice/mod.rs::press_sync` 在麦克风权限检查后、ACTIVE 锁前查前台命中（命中留 `vc.blocked_app_skip` 审计并返回 `blocked_app` 错误，不开麦克风）；`vc/context.rs::assemble` 装配前再查一次拦截；保存变更原子写盘并留 `vc.blocklist_change` 审计。
  - ✅ 留痕截图：新增 `vc/trace_shots.rs`（统计/清除 `AI_Gen_Files/wm-ui-*.png`，跳过目录与非匹配文件，清除>0 留 `vc.trace_shots_clear` 审计）；命令 `vc_trace_shots_info/clear` 注册；设置页新增「隐私与留痕」卡（名单编辑保存 + 占用显示 + 一键清除 + 结果提示），口径说明如实更新。
  - 实机（隔离 HOME）：保存名单 `Finder` → `voice-blocklist.json` 落盘 + `vc.blocklist_change | count=1`，重启回显「生效 1 个应用」；放入 `wm-ui-test-fix.png`（1234B）重启显示「1 张 · 1.2 KB」→ 点清除后「0 张 · 0 B / 已清除 1 张留痕截图」、`vc.trace_shots_clear | removed=1 | bytes=1234`、同目录 `keep-fix.txt` 保留；证据 `fix-privacy-card.png`、`fix-relaunch-privacy.png`、`fix-shots-cleared.png`。
  - 仍挂账（未实现，见台账 §二 E）：D-9 鼠标抢占、D-11 操控模型 + 视觉探针、R6 诊断卡、`vc-partial` / `vc-caption` / `vc-error`。

**P3**

- **F-15（P3）过时注释 —— ✅ 已修**：`voice/mod.rs` 切片边界注释改为 DSP/ASR 已落地口径；`vc/mod.rs` 去掉「音频内核未实施/登记表恒空」过期描述；`vc/config.rs` 去掉「未来的热键入口」并更新职责说明。
- **F-16（P3）停止/忽略反馈 —— ✅ 已修（L1）**：`IgnorePendingTurn` 广播 `VcPhase::Error { code: "turn_pending", ... }` 并返回；`Stop` 先 `bot_stop_for_voice` 成功（stopped>0 或待绑定消费）才发 `vc-stop-requested`，失败返回错误不伪造「正在停止…」；相关测试 `watchdog_finalize_guard_and_disable_cancel_are_wired`、`press_and_release_wire_turn_tracking`。
- **F-17（P3）turn 级围栏 —— ✅ 已修（L1）**：`voice/mod.rs` 新增 `VOICE_TURNS` 映射、`VoiceTurnFence::{bind,Drop}`（只清仍指向自己的映射）与 `active_voice_turn(session_id)`；`bot/stream_log.rs::emit_recorded` 在信封按活动语音回合注入 `voiceTurnId`（先于 record，回放同构）；`bot_chat.rs` 在 `begin_vc_turn` 后绑定围栏覆盖终稿行发射；前端 `useVcPillState.ts` 的 `bot_delta`/`bot_upserted` 增加 `voiceTurnId` 可选字段与 `matchesTurn` 围栏（无信封普通打字保持兼容），两处监听提取字段；测试 `voice_turn_fence_maps_and_clears_only_own_turn`、`stream_log::tests::emit_recorded_stamps_active_voice_turn`、`useVcPillState.test.ts`「voiceTurnId 围栏」。
- **F-18（P3）损坏热键配置保护 —— ✅ 已修（L1）**：`voice/hotkey.rs` 新增 `stored_hotkey_raw`/`write_settings_raw`，`set_auto_collapse_with` 改读原始热键字符串（即使无法识别也原样保留；仅文件缺失/JSON 不可解析才回落默认）；测试 `auto_collapse_toggle_preserves_unparseable_hotkey`（`voice::hotkey` 14 passed）。

### 7.2 修复轮门禁结果

- `cargo fmt --manifest-path src-tauri/Cargo.toml --all -- --check` ✅
- `cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings` ✅（修掉 `resample_to_16k` dead_code 与 `approx_constant`）
- `npx tsc --noEmit` ✅；`npx oxlint src` ✅（仅仓库既有 warning）
- `cargo nextest run --manifest-path src-tauri/Cargo.toml --no-fail-fast -j num-cpus` ✅ **3100 passed / 15 skipped**
- `npm test` ✅ **150 文件 / 1566 tests passed**
- `python3 -m pytest tests-audit/audit_*.py -q` ✅ **71 passed**（含 acceptance_matrix 9、sop_baseline+module_map 16、error_codes 4、doc_claims、file_size 等）
- 独立守卫：`python3 tests-audit/audit_no_eval.py` ✅、`python3 scripts/audit-card-greps.py` ✅（378 条判据 / 待查 0）、`python3 scripts/gen-acceptance-queue.py --check` ✅、`python3 scripts/tool-hotspots.py` ✅
- 真模型手动冒烟（隔离 `WMESSAGE_VOICE_MODEL_DIR`）：`voice::vad::tests::vad_trims_silence_on_synth_audio -- --ignored` ✅、`voice::asr::tests::real_model_pipeline_smoke -- --ignored` ✅

### 7.3 修复轮 macOS 实机复验（隔离 HOME `/tmp/wm-voice-audit`，debug 重建 + Vite dev）

- **F-01**：开启「语音操控」→ 确认弹窗 → `vc.enable_toggle | enabled=true | user=renshi`、`vc-enabled.flag`（0600）、浮窗 `语音操控` 52×52 layer=25 出现；点「已开启」关闭 → `vc.enable_toggle | enabled=false`、flag 删除、浮窗销毁、进程存活、stderr 无 `OBJC_EXCEPTION`/`fatal runtime error`、无新增崩溃 `.ips`；再次开启成功；浮窗开启态 ⌘Q 退出 → `app_exit_cleanup | api_stopped=true ... | exec_drained=true`，进程干净退出、无新增崩溃报告。启动前清掉了历史遗留的旧崩溃提示与旧钥匙串弹窗（以 AX 按「忽略」「拒绝」关闭，未授权任何密钥访问）。
- **F-14**：设置页「隐私与留痕」卡显示遮蔽名单 textarea、保存名单、动作留痕截图占用行与清除按钮、口径说明（如实标注操控模型与诊断随后续批次提供）；输入 `Finder` 保存 → `voice-blocklist.json` 为 `{"apps":["Finder"]}`、`vc.blocklist_change | count=1 | user=renshi`、界面「生效 1 个应用 已保存」；重启后名单回显、占用行显示「1 张 · 1.2 KB」（放入的 `wm-ui-test-fix.png` 1234B）；点清除 → `vc.trace_shots_clear | removed=1 | bytes=1234 | user=renshi`、界面 0 张 · 0 B 与「已清除 1 张留痕截图」，同目录 `keep-fix.txt` 未删。证据目录 `~/smokedata-voice-audit-1225/fix-2026-12-25/`。
- 测试后清理：隔离 HOME 的 `vc-enabled.flag`、`voice-blocklist.json`、`AI_Gen_Files/keep-fix.txt` 已移除；隔离实例已退出；未触碰真实数据目录与真实钥匙串。

### 7.4 修复轮仍未实机覆盖（如实声明）

1. 本机仍无音频输入设备（`AVCaptureDevice` 0 个）：真实录音 / 波形 / VAD / ASR / 60 秒自动收口 / 关闭开关取消录音（F-02、F-03、F-10 采集链）未实机执行，仅 L1 测试与黄金向量/真模型冒烟背书。
2. 隔离 HOME 钥匙串不能完成 UI 自动化总开关授权（未触碰真实钥匙串）：UI 自动化开启后的语音回合、确认置前 + 系统通知 + 浮窗待确认（F-07 前端待确认态）、范围闸、180 秒超时、`ui_batch` 真机字幕与 D-9/D-11 等仍未实机走通；F-07 与 F-14 的前端部分由组件/reducer 测试与实机界面检查覆盖，但端到端确认流未执行。
3. 多屏/混合 DPI、Windows 全部项未验证。
4. 首轮修复提交 `f0f94543`；第二轮复核修复已实施提交（2026-12-25）并完成真实数据目录实机（§7.7）。

> 附：初轮只读审计不修改源码；修复轮状态与余项见上文 §7 与 `docs/OUTSTANDING-LEDGER-2026-11-21.md` §二 E / §三。

### 7.5 第二轮多角度全面复核与修复（2026-12-25 提交）

> 触发：首轮修复提交 `f0f94543` 后，三路独立只读 verifier 对实现与并发、音频与隐私安全、前端契约与验收文档全面复核，综合 **5.7/10、FAIL**（4 条 P1 + 15 条 P2/P3）。用户要求「先修复，我再实机测试」；修复已实施提交（2026-12-25），用户实机验证见 §7.6/§7.7。

**P1（4 条）**

- TurnTracker 早退泄漏与终态收敛：`voice/mod.rs` 新增 `VoiceTurnGuard`（覆盖 `begin_vc_turn` 早退与异常返回，收尾在途登记、清暂存停止请求、补发 `bot-turn-status`），`bot_chat.rs` 入口挂守卫，`session_id` 缺失分支 `discard_tracked_turn`；测试 `voice_turn_guard_converges_terminal_status`、`vc_turn_end_clears_pending_stop_for_bound_session`。
- Windows 采集流未启动：`voice/audio.rs::build_input_stream` 建流后显式 `stream.play()`（CoreAudio 幂等，WASAPI 默认暂停）；源码守卫测试 `capture_stream_must_call_play_after_build`。
- 遮蔽名单下沉到工具层并 fail-closed：`vc/blocklist.rs` 读取/解析失败返回 Err（保存可修复损坏文件）；`bot_ui.rs` 窗口闸 `gate_window`/`trace_shot`/`vc_action_feedback`/`tool_list_windows` 与 `bot_desktop.rs::tool_screenshot` 全拦截；`press_sync` 名单不可用写 `vc.blocklist_unavailable` 审计并拒绝录音；测试 `blocklist_round_trips_and_audits_only_on_change`、`every_ui_tool_gate_checks_blocklist_fail_closed`、`screenshot_respects_blocklist_fail_closed` 等。
- 确认详情脱敏：`bot_slash.rs::private_safe_detail` 把 `ui_type` 输入正文截为「输入内容已隐去（仅主窗口确认框可见）」；原始详情只进主窗口确认框（`PendingConfirmRequest` 与 `bot-confirm`），审计/系统通知/浮窗 `vc-confirm` 用安全文案；测试 `ui_type_detail_is_masked_outside_confirm_dialog` 等。

**P2/P3（按面汇总）**

- 采集/收口竞态：`CaptureState` + `FinalizeGuard` 同锁代际守卫；`finalize_capture` 后台收口，`release_sync` 不再阻塞热键；`vc_state` 改同步只读快照；ASR 限时 30 秒（`ASR_TIMEOUT_SECS`/`run_with_timeout`）；取消收口竞态收敛；热键与开关共用 `hotkey::op_lock`，关闭时停活跃语音回合并清暂存停止请求/在途登记。
- 停止链路：新增 `vc_stop` 命令替代浮窗直调 `bot_stop`；`bot_stop_for_voice` 仅在途登记绑定该会话时暂存停止请求；`clear_pending_stop` 在 `vc_turn_end`/守卫收尾/关闭开关清理；前端 `stopping` 独立字段、`stop_failed` 恢复，清理 `vcBridge.ts` 空 catch。
- 前端状态机与契约：`turn_accepted` 乱序（先于 transcript）直接进 working；`snapshot_phase` 仅本地 idle 应用防挂载竞态；`vc-confirm-resolved` 按 id 清除待确认并校验 session/turnId 归属；`errorOpensSettings` 白名单（`no_speech`/`turn_pending` 不推设置页）；设置页读写失败显式错误与「重试」，空文本读取失败时禁止覆盖保存。
- 隐私与上下文：`vc/context.rs` 的 `action_feedback` 缺动作后树不 diff、`tree_diff` 按出现次数配对重复键、`format_tree` 按字符计数；`vc/policy.rs::contains_word` 把 `_` 当词边界；`vc/trace_shots.rs` 不跟随符号链接；`voice/asr.rs` 校验词表格式/CMVN 维度/空词表/并发识别（`try_lock`）；`voice/models.rs` 下载标记改 RAII `DownloadGuard` 并去除 `expect`；`lib.rs` 退出路径补 `teardown_on_exit` 幂等兜底。
- 文档/门禁：`tests-audit/audit_module_map.py` 修复同行多文件条目漏检并校验 §6.4 文件数；架构文档行数/文件数、SPEC、验收卡/矩阵/队列、事件名（`vc-confirm-resolved`/`vc.blocklist_unavailable`）、设计文档、台账同步。

**门禁结果（2026-12-25 第二轮修复后）**

- `cd src-tauri && cargo fmt --all -- --check` ✅；`cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings` ✅
- `cargo nextest run --manifest-path src-tauri/Cargo.toml --no-fail-fast -j num-cpus` ✅ **3114 passed / 15 skipped**
- `npx tsc --noEmit` ✅；`npx oxlint src` ✅（仅仓库既有 warning）；`npx knip --no-progress` ✅；`npx vitest run` ✅ **150 文件 / 1577 passed**
- `tests-audit/audit_*.py` 12 文件 ✅ **71 passed**；`python3 tests-audit/audit_no_eval.py` ✅；`python3 scripts/audit-card-greps.py` ✅（380 条判据 / 待查 0）；`python3 scripts/gen-acceptance-queue.py --check` ✅；`python3 scripts/tool-hotspots.py` ✅

**当时仍未实机（用户接手验证；其中真实录音/ASR、语音回合、确认窗与 `ui_batch` 已在 2026-12-25 真实数据目录实机覆盖，见 §7.7）**：真实麦克风录音/波形/VAD/ASR、同热键与浮窗停止链路、确认置前+系统通知+脱敏+`vc-confirm-resolved`、遮蔽名单按下热键与工具层拦截、Windows 采集流 `play()` 实机；本轮仅 L1 自动化与源码守卫背书。


### 7.6 实机测试即时修复（2026-12-25，用户真实数据目录；已实机复验通过）

- **界面/前台：焦点在 wmessage 自身窗口时语音回合报「看不到前台窗口」—— ✅ 已修 + 实机复验通过（2026-12-25 06:57:14）**
  - 现象：用户在真实环境（`~/Library/Application Support/com.renshi.wmessage/`）按住热键说「打开浏览器」，聊天里回「⚠️ 内部错误：看不到前台窗口（清单里没有标注「（前台）」的窗口）。确认桌面没有锁屏后重试。」；当时前台是 wmessage 自己的窗口（主窗口 /「语音操控」设置窗）。
  - 根因：`list_windows` 按安全约定剔除本进程窗口；`vc/context.rs::assemble` 只看 `wins` 里的 `focused` 项，焦点在本进程窗口时必然找不到，被当成故障硬拒；而同场景属于常态（用户在 wmessage 里说话、说「打开浏览器」）。
  - 修法：`ui::own_window_is_foreground()`（macOS 比对 `NSWorkspace.frontmostApplication` 与 `std::process::id()`；Windows 比对 `GetForegroundWindow` 归属 pid 与本进程）区分自身窗口；`vc/context.rs::assemble` 返回 `ContextOutcome::Ready` / `ContextOutcome::Skipped(SkipReason::{OwnWindow,NoForeground})`；无外部前台窗口时不读自身界面、不报错，`vc/runner.rs` 照常登记会话并暂存 `format_skipped_context`（告知模型本轮无屏幕上下文，可先用 `list_windows`/`activate_window` 或直接 `open_url`），审计 `vc.capture_skipped`（`reason=own_window` / `no_foreground`；有窗口但截图失败仍记 `reason=screenshot_unavailable`）。
  - 测试：`vc::context::tests::missing_foreground_reason_distinguishes_own_window`、`skipped_context_explains_reason_and_next_step`、`assemble_skips_when_no_external_foreground_window`、`vc::runner::tests::begin_registers_and_guard_carries_cleanup`（补跳过分支断言）、`ui::tests::own_window_foreground_checks_platform_frontmost`；`cargo nextest run vc:: ui::` 112 passed / 3021 skipped。
  - 文档同步：SPEC 6-144、`docs/VOICE-CONTROL-DESIGN-2026-12-23.md` §4.4/事件表、`docs/acceptance/cards-09-voice.md` ACC-P-38、`matrix.csv` 6-144、架构行数与总行数（18.3 万）、本报告与台账 §三。
  - **实机复验（2026-12-25 真实数据目录）**：06:57:14 焦点在 wmessage 主窗口说「你好，打开浏览器。」→ `bot.log` 记录 `vc.capture_skipped | session=3ba895cd… | reason=own_window` → `vc.turn_start | chars=9` → `tool.call open_url {"url":"https://www.bing.com"}` → `desktop.open_url https://www.bing.com/` → 回复「已用默认浏览器打开必应首页…」成功（trace 909，turns=1/tools=1/ms=2818）；随后 06:57:29 外部 Chrome 前台（`reason=screenshot_unavailable`）与 06:58:56（`reason=own_window`）也均正常进入回合，未再出现「看不到前台窗口」。证据：`docs/realmachine-voice-2026-12-25.md`、录屏目录 `~/smokedata-voice-audit-1225/live-test-20261225-0650/`。

### 7.7 真实数据目录实机测试结果（2026-12-25 06:45–07:07）

> 完整逐轮记录、帧证据与未覆盖清单见 `docs/realmachine-voice-2026-12-25.md`；以下为概要。第二轮复核修复 + §7.6 修复在真实数据目录跑完整语音会话，录屏 42 段、日志无崩溃。

- **录屏校验**：`part-001.mov` ~ `part-042.mov` 共 42 段 / 1257.36s / 约 3.6 GB，`ffprobe` 全部可读（ok=42 / bad=0）；关键帧归档 `.../live-test-20261225-0650/verify-frames/`。
- **日志校验**：`bot.log` 共 1784 行（本轮 06:29–07:05 共 410 行）；`error.log` 同时段 8 条 WARN、0 ERROR；`DiagnosticReports` 无新增 `wmessage-*.ips`（最新 04:44 历史报告）；无 `vc.turn_timeout` / `vc.blocked_app_skip` / `vc.blocklist_*` / `vc.trace_shots_clear` 事件，`voice-blocklist.json` 不存在。
- **已实机覆盖**：
  1. §7.6 自身窗口修复复验通过（06:57:14「你好，打开浏览器。」→ `vc.capture_skipped reason=own_window` → `open_url` 必应成功）。
  2. 真实麦克风录音与本地识别 3 轮全部成文（「你好，打开浏览器。」chars=9、「我想看看今天的新闻，帮我搜一下今天的新闻。」chars=21、「关闭网页。」chars=5），录屏 part-026 26s 帧见浮窗「录音中 0:00 松开发送」。
  3. 语音范围闸：`web_search` 被拒（`pre_execute.deny` + `vc.scope_denied | tool=web_search`），模型改用桌面工具完成「看新闻」。
  4. 确认底线部分：4 次 `vc.confirm_required`（`ui_scroll` ×1、`ui_click` ×3），录屏帧确认主窗口置前、确认窗、浮窗「待确认：ui_scroll / ui_click（请到主窗口确认）」，批准后动作执行、浮窗待确认清除回到「正在思考」（part-024/025/027/030 帧）。
  5. `ui_batch`：语音轮触发 2 批——批 1 两步（`activate_window` + `ui_scroll`）确认后 2/2 完成，浮窗帧见「批量操作 1/2：切换窗口…」；批 2 首步 `ui_click` 找不到控件被拒、余步 `skipped`。
  6. 三轮语音连续执行无串轮；普通打字会话与语音事件无混杂。
- **实测新发现（未修，记录台账）**：
  - **VC-19（P2）**：语音「关闭网页」未达成——模型三次点击落到 chrome://settings 侧栏并多开设置标签页；确认窗与窗口身份复核正常拒绝/拦截（日志 WARN「窗口已经不是刚才那扇窗了」），无安全绕过。
  - **VC-20（P2）**：外部 Chrome 前台时出现 `vc.capture_skipped | reason=screenshot_unavailable`（控件树可用但 turn-start 窗口截图缺失，模型用 `screenshot` 工具成功整屏截图）；根因未排查。
- **仍未实机**：遮蔽名单按下热键/工具层拦截与坏文件 fail-closed、留痕截图清除、录音中关闭开关取消采集、60 秒自动收口、同热键/浮窗 `vc_stop` 停止、180 秒超时、`ui_type` 脱敏与确认拒绝路径、系统通知横幅、`vc-confirm-resolved` 直接观测、非法批次整批预检、仅保留最后执行步骤截图、设置页模型下载/坏文件恢复、Windows `play()`、多屏/混合 DPI（仍转 C-15 与 ACC-P-36~39 缺口）。
