//! 薄壳装配层：构造 LlmHttp 与依赖后进入核心循环。
//!
//! 本文件由 bot_model_loop.rs 拆分而来（纯搬移，行为零变化）。

use super::{
    apply_output_cap, decide_selfcheck, run_model_loop_core, wrap_tool_output, LlmHttp, LoopTrace,
    ModelLoopDeps, ModelTimingEvent, SelfcheckDecision,
};
use crate::bot_chat::TaskRef;
use crate::bot_slash::StopGuard;
use crate::error::CommandError;
use futures_util::FutureExt;
use tauri::AppHandle;
use tauri::Emitter;

/// 在途登记的 RAII 收尾：drop 即 `stream_log::finish`（含早退与 panic 展开路径）。
/// begin/finish 手工成对挡不住 panic——展开会跳过收尾点，会话在注册表里永久
/// 在途（sweep 对未收尾条目不过期），前端重挂载会把一个永远等不到终态的回合
/// 标成在途回放，「正在思考」永不复位。正常路径先显式 finish 再 defuse，
/// 收尾时序与原先完全一致。
struct StreamFinishGuard(Option<String>);

impl StreamFinishGuard {
    fn defuse(&mut self) {
        self.0 = None;
    }
}

impl Drop for StreamFinishGuard {
    fn drop(&mut self) {
        if let Some(sid) = self.0.take() {
            crate::bot::stream_log::finish(&sid);
        }
    }
}

/// 模型循环的 panic 隔离：panic 归一成普通失败（subagent_runner 同范式），
/// 并补发 `bot-turn-status` 失败终态——panic 会跳过 core 出口的状态映射，
/// 交互轮前端只能靠 invoke 兜底或看门狗 recovery，当场给终态才是正路。
pub async fn catch_model_loop_panic<T>(
    app: &AppHandle,
    session_id: Option<&str>,
    what: &str,
    fut: impl std::future::Future<Output = Result<T, CommandError>>,
) -> Result<T, CommandError> {
    match std::panic::AssertUnwindSafe(fut).catch_unwind().await {
        Ok(r) => r,
        Err(panic) => {
            let msg = crate::audit::panic_payload_msg(panic.as_ref());
            crate::audit_event!(
                app,
                crate::audit::AuditLevel::Error,
                "model_loop_panic",
                "where" => what,
                "detail" => crate::bot::truncate_for_log(&msg, 200)
            );
            if let Some(sid) = session_id {
                crate::bot::stream_log::emit_recorded(
                    app,
                    Some(sid),
                    "bot-turn-status",
                    serde_json::json!({
                        "status": "failed",
                        "detail": "内部错误：模型循环异常终止",
                        "startedAt": crate::bot::stream_log::run_started_at(sid),
                    }),
                );
                crate::voice::note_bot_turn_status(app, Some(sid), "failed");
            }
            Err(crate::bot::subagent_runner::panic_to_command_error(&msg))
        }
    }
}

/// 本轮工具循环的轮数上限：Skill 自报 max_rounds 只许**收紧**（取 min），
/// 没自报 → 安全网常量（constants::MAX_ROUNDS）。
/// frontmatter 是任务画像不是权限：让声明值抬高轮数等于给技能开后门。
pub(crate) fn resolve_max_rounds(skill_max_rounds: Option<usize>, safety_net: usize) -> usize {
    skill_max_rounds
        .map(|n| safety_net.min(n))
        .unwrap_or(safety_net)
}

/// 空 replan 出口：无计划/测试调用方直驱 run_model_loop_core 时传入，
/// 永不重规划。pub：bot_plan 模块未对集成测试公开，PlanState 在 tests/ 不可命名，
/// 以 fn item 形式传入绕开闭包参数类型标注问题。
pub async fn noop_replan(
    _plan: crate::bot_plan::PlanState,
    _reason: String,
) -> Option<Vec<String>> {
    None
}

/// 模型工具循环薄壳：只做 AppHandle 依赖装配——
/// 读配置/Key、构 HTTP 客户端、把事件 emit / 审计 / skill_finish / execute_tool /
/// replan 包成回调，实际循环逻辑全在 run_model_loop_core（可注入 mock server 集成测试）。
/// 全局共享 LLM HTTP 客户端（OnceLock 连接池复用）——每轮模型循环新建
/// Client 会各建连接池/TLS 握手，且旧 Client drop 后连接粗暴关闭。**无默认总
/// 超时**：流式路径逐 chunk idle 超时（stream_chunk_idle_timeout），非流式调用方
/// （摘要/Planner）在 RequestBuilder 上挂 per-request timeout。
pub fn shared_llm_client() -> &'static reqwest::Client {
    static CLIENT: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .connect_timeout(std::time::Duration::from_secs(15))
            // 断流重发的可靠性：池里躺久的 keep-alive 连接可能早已死亡
            //（对端掐了但本端不知道，断流重发一撞上就是连败——reqwest #2956
            // 同形态）。tcp_keepalive 让本端先发现死连接；pool_idle_timeout
            // 限制闲置连接可躺的时长，把「重试撞死连接」的概率压到接近零
            .tcp_keepalive(std::time::Duration::from_secs(15))
            .pool_idle_timeout(std::time::Duration::from_secs(30))
            .build()
            .expect("共享 LLM 客户端构建失败（builder 配置静态合法，失败即 bug）")
    })
}

/// 语音档模型覆盖判定（纯函数，单测锚点）：
/// 只有语音回合且配置了非空 `voiceModelId` 才尝试解析；普通聊天 / 未配置
/// 返回 None（跟随主模型）。配置了则按模型库条目整组解析并过厂商验证门，
/// 返回 `Some(SelfcheckDecision)` 交调用方决定采用或审计回落。
pub(crate) fn resolve_voice_model(
    profile: crate::bot::agent_profile::AgentProfile,
    voice_model_id: Option<&str>,
    models_by_provider: Option<&crate::bot::config::ModelsByProvider>,
    no_auth_vendors: &[String],
    verified_vendors: &[String],
) -> Option<SelfcheckDecision> {
    if !profile.is_voice() {
        return None;
    }
    let entry_id = voice_model_id.map(str::trim).filter(|s| !s.is_empty())?;
    Some(decide_selfcheck(
        crate::bot::resolve_model_override(models_by_provider, entry_id, None, no_auth_vendors),
        verified_vendors,
    ))
}

/// 语音回合模型往返计时回调：仅语音回合（Some(turnId)）构造回调，聊天回合 None
fn voice_timing_for(
    turn_id: Option<String>,
) -> Option<Box<dyn Fn(ModelTimingEvent) + Send + Sync>> {
    let turn_id = turn_id?;
    Some(Box::new(move |event| match event {
        ModelTimingEvent::RequestStarted => crate::vc::latency::note_llm_call(&turn_id),
        ModelTimingEvent::FirstOutput => crate::vc::latency::note_model_first(&turn_id),
        ModelTimingEvent::RoundFinished(ms) => crate::vc::latency::note_model_round(&turn_id, ms),
        ModelTimingEvent::FirstTool => crate::vc::latency::note_first_tool(&turn_id),
    }))
}

/// 采样温度的优先级：**配置档 > 模型条目**。
///
/// 与「权限只收紧、运行时优先」那条相反且是刻意的——采样温度不是权限，
/// 放宽收紧都不构成安全问题；用户在设置页给模型配了 temperature=0.9 又写了
/// 一份 `temperature: 0` 的配置档，他要的是后者（更具体的意图）。
///
/// 独立成函数而不是内联 `.or()`：内联的话优先级方向只能靠读代码确认，
/// 测试只能去扫源码——而**测试就住在同一个文件里**，裸写字面量会自匹配，
/// 断言会在实现被改反时照样通过（本守卫第一版就是这么假绿的）。
pub fn resolve_temperature(config: Option<f64>, entry: Option<f64>) -> Option<f64> {
    config.or(entry)
}

/// 执行档的推理强度：语音档固定关闭（压过调用方覆盖），聊天档沿用调用方
/// 覆盖或后台默认档——聊天档语义零变化。
fn resolve_effort_level(
    profile: crate::bot::agent_profile::AgentProfile,
    reasoning_override: Option<&str>,
) -> crate::bot::reasoning::EffortLevel {
    if profile.is_voice() {
        crate::bot::reasoning::EffortLevel::Off
    } else {
        crate::bot::reasoning::EffortLevel::from_cfg(
            reasoning_override.or(Some(crate::bot::reasoning::EffortLevel::DEFAULT_EFFORT)),
        )
    }
}

/// 执行档的输出上限：语音档只收紧到 `VOICE_MAX_TOKENS`（条目更小保留条目值），
/// 聊天档原样返回。
fn resolve_profile_max_tokens(
    profile: crate::bot::agent_profile::AgentProfile,
    entry_max_tokens: u32,
) -> u32 {
    if profile.is_voice() {
        entry_max_tokens.min(crate::bot::constants::VOICE_MAX_TOKENS)
    } else {
        entry_max_tokens
    }
}

// 主循环本体：入口装配（deps / 出口分流）+ 轮次循环 + 每轮七类钩子接线。
// 长度本身就是这些接线堆在一起的结果，拆函数会把「钩子相对答案定稿的位置」
// 这条不变量摊散到多个文件里——而那正是上面 post_turn_layer_tests 要守的。
#[allow(clippy::too_many_lines)]
pub async fn run_model_loop(
    app: AppHandle,
    msgs: Vec<serde_json::Value>,
    max_rounds: usize,
    stop: &StopGuard,
    plan_state: Option<&mut crate::bot_plan::PlanState>,
    // 推理强度单次覆盖（RE-1）：聊天 bot_chat 传入具体档位（off/low/medium/high）；
    // None = 任务执行/定时等后台链路，回落 bot-config.json 的全局默认。
    // 抽象档位 → 线上参数的按模型映射在 bot/reasoning.rs。
    reasoning_override: Option<String>,
    // per-onion 配置档的采样温度（子 agent 用；None = 用模型条目的 temperature）。
    //
    // **配置档压过条目级**，理由见 `resolve_temperature`。刻意只传 temperature
    // 不传 top_p：yaml 没这个字段，传了也只会多一条没有来源的覆盖路径。
    temperature_override: Option<f64>,
    // 失败路径的执行明细出口（可选）：`Err` 时把已跑出的轮数/工具数/tokens
    // 交回调用方。返回值里的 LoopTrace 只在 Ok 时才有，失败轨迹（熔断历史路径、
    // API 报错、流式中断）会整段丢掉 stats，trace 于是记成 turns=0——
    // 实测一次跑满 50 轮撞熔断的 255 秒执行，trace 里 turns=0/tools=0/tokens=0。
    // 想要失败轨迹也落库的调用方（trace 管道）传 Some 即可。
    failed_trace_out: Option<&std::sync::Arc<std::sync::Mutex<Option<LoopTrace>>>>,
) -> Result<(String, Vec<TaskRef>, Vec<serde_json::Value>, LoopTrace), CommandError> {
    let cfg = crate::bot::bot_get_config(app.clone()).await?;
    // 执行档：语音回合可选独立操控模型（voiceModelId），未配置时与聊天一致
    // 跟随主模型。配置了但解析失败 / 厂商未验证：响亮审计并回落主模型。
    let profile = crate::bot::agent_profile::AgentProfile::for_session(stop.session_id());
    let voice_entry = cfg
        .voice_model_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let voice_override = resolve_voice_model(
        profile,
        voice_entry,
        cfg.models_by_provider.as_ref(),
        &cfg.no_auth_vendors,
        &cfg.verified_vendors,
    )
    .and_then(|decision| match decision {
        SelfcheckDecision::Use(r) => {
            crate::audit::write_event(
                &app,
                crate::audit::AuditLevel::Info,
                "voice.model_override",
                &[
                    ("entry", voice_entry.unwrap_or_default().to_string()),
                    ("model", r.model.clone()),
                ],
            );
            Some(r)
        }
        SelfcheckDecision::ResolveFailed(e) => {
            crate::audit::write_event(
                &app,
                crate::audit::AuditLevel::Warn,
                "voice.model_resolve_failed",
                &[
                    ("entry", voice_entry.unwrap_or_default().to_string()),
                    ("err", e),
                ],
            );
            None
        }
        SelfcheckDecision::VendorNotVerified { vendor, reason } => {
            crate::audit::write_event(
                &app,
                crate::audit::AuditLevel::Warn,
                "voice.model_vendor_not_verified",
                &[
                    ("entry", voice_entry.unwrap_or_default().to_string()),
                    ("vendor", vendor),
                    ("err", reason),
                ],
            );
            None
        }
    });
    // 请求装配前厂商可用性守卫：全局 active 条目带厂商且未通过连接测试 → 响亮拦截，不带未验证 key 出门换 401。
    // 「设为当前使用」入口已挡未验证厂商，这里兜存量坏指针 / 测试失败撤绿 /
    // Base URL 改动失效三种来源；聊天与任务执行（🤖/⏰/📦/逐步）共用本循环，
    // 一处拦截全链路生效。语音覆盖命中时主模型不参与本次请求，不拿主模型
    // 的厂商/鉴权状态连坐（覆盖条目已过同一道验证门，key 也按条目解析）。
    let serving_vendor = crate::bot::active_model_entry(
        cfg.api_provider.as_deref(),
        cfg.active_model_id.as_ref(),
        cfg.models_by_provider.as_ref(),
    )
    .and_then(|e| e.vendor.clone());
    if voice_override.is_none() {
        crate::bot::ensure_vendor_verified(serving_vendor.as_deref(), &cfg.verified_vendors)?;
    }
    // 免鉴权感知的鉴权解析：返回空串 = active 厂商在免鉴权名单（本地模型服务），
    // 请求侧跳过鉴权头；其余空 key 已在 read_llm_auth 内收敛成 ApiKeyMissing
    let api_key = match &voice_override {
        Some(r) => r.api_key.clone(),
        None => crate::bot::read_llm_auth(
            cfg.api_provider.as_deref(),
            cfg.active_model_id.as_ref(),
            cfg.models_by_provider.as_ref(),
            &cfg.no_auth_vendors,
        )?,
    };
    // 共享客户端（连接池复用）；总超时取消，流式路径逐 chunk idle 超时兜底
    let client = shared_llm_client().clone();
    // None/非法值 → Openai（旧行为零影响）
    let provider = match &voice_override {
        Some(r) => crate::bot::ApiProvider::from_cfg(Some(r.api_provider.as_str())),
        None => crate::bot::ApiProvider::from_cfg(cfg.api_provider.as_deref()),
    };
    // 条目级推理参数按生效条目解析（语音覆盖用覆盖条目，否则按 active 条目）；
    // 全局 max_tokens 键已退役：None = 常量默认；条目级覆盖仍生效
    let inference = match &voice_override {
        Some(r) => r.inference.clone(),
        None => crate::bot::effective_inference(
            cfg.api_provider.as_deref(),
            None,
            cfg.active_model_id.as_ref(),
            cfg.models_by_provider.as_ref(),
        ),
    };
    let model_for_reasoning = voice_override
        .as_ref()
        .map(|r| r.model.clone())
        .unwrap_or_else(|| cfg.model.clone());
    // 终稿自检侧调模型槽位：cfg 给了模型库条目 id 就整组解析（base_url/
    // model/协议/key）；解析失败 → 响亮审计 + 回落主循环内自检，不阻断。
    // 必须在主 http 构造前完成——那里会 move cfg 的字段。
    let selfcheck_http = cfg.selfcheck_model_id.as_ref().and_then(|entry_id| {
        let resolved = crate::bot::resolve_model_override(
            cfg.models_by_provider.as_ref(),
            entry_id,
            None,
            &cfg.no_auth_vendors,
        );
        match decide_selfcheck(resolved, &cfg.verified_vendors) {
            SelfcheckDecision::Use(r) => Some(LlmHttp {
                client: shared_llm_client().clone(),
                base_url: r.base_url,
                api_key: r.api_key,
                model: r.model,
                provider: crate::bot::ApiProvider::from_cfg(Some(r.api_provider.as_str())),
                // 判定 prompt 要求「仅回答 Y/N」——32 token 足够首字符判定
                max_tokens: 32,
                reasoning: crate::bot::reasoning::ReasoningWire::None,
                temperature: None,
                top_p: None,
                system_prompt: None,
            }),
            SelfcheckDecision::ResolveFailed(e) => {
                crate::audit::write_event(
                    &app,
                    crate::audit::AuditLevel::Warn,
                    "final_selfcheck.model_resolve_failed",
                    &[("entry", entry_id.clone()), ("err", e)],
                );
                None
            }
            SelfcheckDecision::VendorNotVerified { vendor, reason } => {
                crate::audit::write_event(
                    &app,
                    crate::audit::AuditLevel::Warn,
                    "final_selfcheck.vendor_not_verified",
                    &[
                        ("entry", entry_id.clone()),
                        ("vendor", vendor),
                        ("err", reason),
                    ],
                );
                None
            }
        }
    });
    let (base_url, model) = match &voice_override {
        Some(r) => (r.base_url.clone(), r.model.clone()),
        None => (cfg.base_url.clone(), cfg.model.clone()),
    };
    // 语音档的推理强度与输出上限只在这里统一生效：固定 off 压过调用方覆盖，
    // max_tokens 只收紧；聊天档原样沿用调用方参数与条目配置。
    let effort_level = resolve_effort_level(profile, reasoning_override.as_deref());
    let profile_max_tokens = resolve_profile_max_tokens(profile, inference.max_tokens);
    let http = LlmHttp {
        client,
        base_url,
        api_key,
        model,
        provider,
        max_tokens: profile_max_tokens,
        temperature: resolve_temperature(temperature_override, inference.temperature),
        top_p: inference.top_p,
        system_prompt: inference.system_prompt,
        // 推理强度：抽象档位按模型族映射到线上参数（语音档固定 off）。
        // budget < max_tokens 夹紧用的是收紧后的上限
        //（缺省档 "medium" 与 reasoning.rs 解析兜底同源，SPEC 公示为后台默认档）
        reasoning: crate::bot::reasoning::resolve(
            provider,
            &model_for_reasoning,
            effort_level,
            profile_max_tokens,
        ),
    };
    // 会话隔离：流式事件（bot-chat-delta 等）只由交互实例广播；
    // 非交互链路（interactive=false：程序页运行 / eval / 退出清理）不发流——
    // 否则后台执行的输出会串进用户当前会话的 streaming 气泡。
    // 定时作业是有人在场（interactive=true），流照发到自己的会话。Skill 归属同理按 session 过滤。
    let stream_to_main = stop.is_interactive();
    let session_id: Option<&str> = stop.session_id();
    // 语音回合在进入循环前已由 VoiceTurnFence 绑定：只有语音回合挂模型往返计时，
    // 聊天回合不写 vc.latency。
    let model_timing = voice_timing_for(session_id.and_then(crate::voice::active_voice_turn));
    // 在途登记：这一轮开始。客户端重挂载后靠它知道「有回合正在跑」——
    // 没有登记，客户端根本不会去问回放，在途回复就只剩最终正文。
    // 收尾由 stream_guard 兜底（drop 即 finish）：往后任何早退或 panic 展开
    // 都不会再把会话留在「永久在途」里；core 返回处仍显式 finish + defuse，
    // 保持既有收尾时序。
    let mut stream_guard = StreamFinishGuard(None);
    if stream_to_main {
        if let Some(sid) = session_id {
            crate::bot::stream_log::begin(sid);
            // 终稿聚合器同步清场：上一轮崩溃残留不得串进本轮落库事实
            crate::bot::turn_record::begin(sid);
            stream_guard.0 = Some(sid.to_string());
        }
    }
    // 流式事件出口统一收口（会话隔离）：非交互实例（后台定时任务）
    // 不发任何流式增量，防后台执行输出串进用户当前会话的 streaming 气泡。
    // 会话号（信封）由 emit_recorded 统一盖章，这里不自带——
    // 盖章权分散到各调用点，漏一处就静默丢事件。信封必须有会话号：
    // 事件不带会话标记时，两个会话并行跑 A 的流式增量会串进 B 正在显示的气泡。
    let emit = |event: &str, payload: serde_json::Value| {
        // 子 agent 进展心跳：任何流式事件（增量 / 工具开始 / 工具返回）都算有进展，
        // 停滞判定读它。非子 agent 会话这一步静默。
        crate::tool_guard::touch_subagent_progress(session_id);
        // 工具在跑标记：watcher 据此在工具执行期挂起停滞判定（与停滞阈值
        // 零余量的长工具不再有误杀窗）。非子 agent 会话静默。
        if event == "bot-tool-running" {
            crate::tool_guard::set_subagent_tool_in_flight(session_id, true);
        } else if event == "bot-tool-done" {
            crate::tool_guard::set_subagent_tool_in_flight(session_id, false);
        }
        if stream_to_main {
            // 终稿聚合记账与广播同源同点：事件发出去的同时记进本轮落库事实，
            // 发射点全集即此处 + bot-file-changed（自盖章单独 push）
            if let Some(sid) = session_id {
                crate::bot::turn_record::push_event(sid, event, &payload);
            }
            // 走统一出口：分配序号 + 写会话缓冲 + 广播。
            // 序号让客户端能按 seq 补齐（补齐与实时可能重叠，靠序号去重）。
            crate::bot::stream_log::emit_recorded(&app, session_id, event, payload);
        }
    };
    // 执行明细采集（薄壳层，真实分发路径零改动）——
    // 轮数：循环自报真实轮次（rounds_used，每轮末置位）；请求数：audit 闭包数
    // llm.request 事件。两者口径不同，必须分开存——见 LoopTrace 字段注释。
    // （声明在 deps 之前：deps 的 audit 闭包要引用请求数计数器）
    let rounds_used = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let request_count = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let request_for_audit = request_count.clone();
    // 缓存命中/写入累计（仅 Anthropic 协议会变；OpenAI 协议保持 0）。
    // 前端水位条按「读/写」两档单列展示，不折进输入输出，也不算命中率
    let prompt_tokens = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
    let completion_tokens = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
    let cache_read_tokens = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
    let cache_creation_tokens = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
    let usage_pt = prompt_tokens.clone();
    let usage_ct = completion_tokens.clone();
    let usage_cr = cache_read_tokens.clone();
    let usage_cc = cache_creation_tokens.clone();
    let tool_trace: std::sync::Arc<std::sync::Mutex<u32>> =
        std::sync::Arc::new(std::sync::Mutex::new(0));
    let tool_trace_for_exec = tool_trace.clone();
    // 上下文压缩 sidecar 目录（AI_Gen_Files/conv-history）；gen_dir 失败时降级 None
    let conv_sidecar_path = crate::db::gen_dir(&app)
        .ok()
        .map(|d| d.join("conv-history"));
    // 触发词表：cfg 是 View，「没配过 → 内置默认」的回落已在 bot_get_config
    // 组装时做完，这里拿到的就是当前生效表。剔空白项——盘上留个空串会让人
    // 以为它还在起作用，其实判定时永远不命中。
    let guard_claim_keywords: Vec<String> = cfg
        .guard_claim_keywords
        .iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();

    // 交付件就绪探测（verifier 收尾提醒的数据源）：只有注册了非零需自评判据数
    // 的子 agent 会话才探测，主聊天与普通子 agent 恒 None（零开销）。
    // mtime 下限取闭包构造时刻——本轮开跑之前落盘的 verif*.json 一律不算交付件，
    // 防的是 gen 根目录里跨会话滞留的同名旧报告冒充本次产出（实机发生过）。
    let deliverable_ready_box = stop
        .session_id()
        .and_then(|sid| crate::tool_guard::subagent_ctx(Some(sid)))
        .and_then(|ctx| {
            let required = ctx.acceptance_criteria_count;
            if required == 0 {
                return None;
            }
            let app = app.clone();
            let artifact_dir = ctx.artifact_dir.clone();
            let started = std::time::SystemTime::now();
            Some(Box::new(move || {
                let gen_dir = crate::db::gen_dir(&app).ok();
                crate::bot::subagent_runner::verifier_deliverable_nudge(
                    &artifact_dir,
                    gen_dir.as_deref(),
                    required,
                    started,
                )
            })
                as Box<dyn Fn() -> Option<String> + Send + Sync>)
        });
    // 工具重复调用闸的转问出口：闭 app 副本直调 ask_engine，等待时长用闸的
    // 短超时（卡死场景无人应答就按假设快速落地，不挂 24h）。子 agent 与
    // 未注册链路引擎侧自然回落 warn，core 据此降级为拒文。
    let repeat_ask = |question: &str,
                      why: &str,
                      options: &[String],
                      assumption: &str|
     -> std::pin::Pin<
        Box<dyn std::future::Future<Output = crate::bot::registry::ToolResult> + Send>,
    > {
        let app = app.clone();
        let payload = serde_json::json!({
            "question": question,
            "why": why,
            "options": options,
            "assumption": assumption,
        })
        .to_string();
        Box::pin(async move {
            crate::ask_engine::engine_ask_user(
                &app,
                stop.session_id(),
                &payload,
                std::time::Duration::from_secs(crate::bot::constants::REPEAT_GATE_ASK_TIMEOUT_SECS),
                Some(stop),
            )
            .await
        })
    };
    let deps = ModelLoopDeps {
        // 熔断上限：None = 安全网常量（主/子同一套）；Some 只剩 eval
        // 用例与单测直驱注入一条路。
        fuse_cap_override: None,
        conv_sidecar_dir: conv_sidecar_path.as_deref(),
        // 终稿自检轮次间隔：cfg 有值用之（已落盘前钳 0..=100），None = 默认 8。
        // 0 = 关闭 final 自检的 kill switch 直接透传。
        final_selfcheck_round_gap: cfg.final_selfcheck_round_gap,
        final_selfcheck_http: selfcheck_http.as_ref(),
        on_round: &|rounds| {
            rounds_used.store(rounds, std::sync::atomic::Ordering::Relaxed);
            // 子 agent 会话：同步写进 tool_guard 的轮数仪表，供 check_subagent 的
            // progress 报「已跑 N / 预算 M 轮」。主 agent 此前只能靠轮询猜
            // 子 agent 有没有在推进——一个跑满预算的子任务在 UI 上和刚启动的长得一样。
            if let Some(ctx) = crate::tool_guard::subagent_ctx(stop.session_id()) {
                ctx.used_rounds
                    .store(rounds, std::sync::atomic::Ordering::Relaxed);
            }
        },
        turn_status: Some(&|status, detail| {
            let status_str = status.as_str();
            emit(
                "bot-turn-status",
                serde_json::json!({
                    "status": status_str,
                    "detail": detail,
                    // 本轮起点：前端回合秒表按真实起点算——回灌接回时用
                    // 「本地此刻」当起点，秒表会从零开始（回复其实已跑了一会儿）
                    "startedAt": session_id.and_then(crate::bot::stream_log::run_started_at),
                }),
            );
            crate::voice::note_bot_turn_status(&app, session_id, status_str);
        }),
        model_timing: model_timing.as_deref(),
        guard_claim_keywords: &guard_claim_keywords,
        // 本会话调用过的工具名（点名判据的排除集）：查库失败返 None
        // （= 查不到 → core 侧整档让开，查不到证据不等于有罪）。
        session_tools: Some(&|sid: Option<&str>| {
            let sid = sid?;
            let conn = match crate::db::open_db(&app) {
                Ok(c) => c,
                Err(e) => {
                    crate::audit::write_event(
                        &app,
                        crate::audit::AuditLevel::Warn,
                        "bot.session_tools_open_fail",
                        &[("error", e)],
                    );
                    return None;
                }
            };
            match crate::db::trace::session_tool_names(&conn, sid) {
                Ok(names) => Some(names),
                Err(e) => {
                    crate::audit::write_event(
                        &app,
                        crate::audit::AuditLevel::Warn,
                        "bot.session_tools_query_fail",
                        &[("error", e)],
                    );
                    None
                }
            }
        }),
        deliverable_ready: deliverable_ready_box.as_deref(),
        repeat_ask: Some(&repeat_ask),
        // 落盘凭证查询：返回「查不到凭证」的候选路径。查库失败一律返回空
        // （= 全部放行）——查不到证据不等于有罪，宁可漏判不可误伤。
        file_receipts: Some(&|sid: Option<&str>, paths: &[String]| {
            // 没有会话 id 就不查：查不到证据不等于有罪，宁可漏判不可误伤。
            if sid.is_none() || paths.is_empty() {
                return Vec::new();
            }
            let conn = match crate::db::open_db(&app) {
                Ok(c) => c,
                Err(e) => {
                    crate::audit::write_event(
                        &app,
                        crate::audit::AuditLevel::Warn,
                        "bot.file_receipts_open_fail",
                        &[("error", e)],
                    );
                    return Vec::new();
                }
            };
            // 「本次提问跑过自己就能写盘的工具」这道让开在 core 侧判（提问级，
            // 不再是会话级）：一次 run_python 只让开那一轮，不是整个会话。
            let written = match crate::db::trace::file_paths_with_receipt(&conn, paths) {
                Ok(v) => v,
                Err(e) => {
                    crate::audit::write_event(
                        &app,
                        crate::audit::AuditLevel::Warn,
                        "bot.file_receipts_query_fail",
                        &[("error", e)],
                    );
                    return Vec::new();
                }
            };
            paths
                .iter()
                .filter(|p| !written.iter().any(|w| w.eq_ignore_ascii_case(p)))
                .cloned()
                .collect()
        }),
        emit: &emit,
        audit: &|level, event, kv| {
            // llm.request 事件计数 = 请求数（trace request_count 的数据源）。
            // **不是轮数**：一轮里可能重试、可能撞 max_tokens 续写、可能有终稿自检。
            if event == "llm.request" {
                request_for_audit.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            }
            // llm.usage 累计（trace 汇总的 tokens 数据源）+  水位条事件
            //（仅交互实例推前端；前端按会话累计配合 contextK 显示水位。
            // 两协议都到这里：Anthropic 由 message_start/message_delta 带上，
            // OpenAI 由末块 usage 带上（请求侧带 stream_options.include_usage，
            // 网关不认时降级不统计，见 stream_options_unsupported 审计事件））
            if event == "llm.usage" {
                let mut input_opt: Option<u64> = None;
                let mut output_opt: Option<u64> = None;
                let mut cache_read_opt: Option<u64> = None;
                let mut cache_creation_opt: Option<u64> = None;
                for (k, v) in &kv {
                    match *k {
                        "input_tokens" => input_opt = v.parse::<u64>().ok(),
                        "output_tokens" => output_opt = v.parse::<u64>().ok(),
                        "cache_read_tokens" => cache_read_opt = v.parse::<u64>().ok(),
                        "cache_creation_tokens" => cache_creation_opt = v.parse::<u64>().ok(),
                        _ => {}
                    }
                }
                if let (Some(i), Some(o)) = (input_opt, output_opt) {
                    usage_pt.fetch_add(i, std::sync::atomic::Ordering::Relaxed);
                    usage_ct.fetch_add(o, std::sync::atomic::Ordering::Relaxed);
                    let cr = cache_read_opt.unwrap_or(0);
                    let cc = cache_creation_opt.unwrap_or(0);
                    if cr > 0 {
                        usage_cr.fetch_add(cr, std::sync::atomic::Ordering::Relaxed);
                    }
                    if cc > 0 {
                        usage_cc.fetch_add(cc, std::sync::atomic::Ordering::Relaxed);
                    }
                    if stream_to_main {
                        let _ = app.emit_to(
                            "main",
                            "bot-usage-delta",
                            serde_json::json!({
                                "sessionId": session_id,
                                "inputTokens": i,
                                "outputTokens": o,
                                "cacheReadTokens": cr,
                                "cacheCreationTokens": cc,
                            }),
                        );
                    }
                }
            }
            crate::audit::write_event(&app, level, event, &kv)
        },
        skill_finish: &|ok, reason| crate::bot_skills::skill_finish(&app, ok, reason, session_id),
        // 阶段 3.3（口径：只读走注入）：核心每轮要读「本会话活动技能快照」决定是否短路，
        // 但**不给它表**——写生命周期（收尾/暂停/清理）一律留在核心之外或既有回调里。
        active_skill_run: &|session_id| crate::bot_skills::active_skill_run_for(&app, session_id),
    };
    // 僵尸终态清理上移到薄壳（口径：写操作不该在模型循环核心）：
    // 上轮遗留的 Completed/Failed/Terminated run 会在第 0 轮被 advance 短路（agent 假死根因）。
    // 位置与原核心内调用等价——都发生在进入轮循环之前。
    crate::bot_skills::clear_terminal_skill_runs(&app, session_id);
    // 工具结果回填上限（字节口径，constants::TOOL_OUTPUT_BYTES 即硬顶）。
    // 与 per-tool 预算取小后才是本次回灌的实际天花板，见 effective_output_cap。
    let tool_output_cap: Option<usize> = Some(crate::bot::constants::TOOL_OUTPUT_BYTES);
    let execute_tool = |name: String, args: String, trace: crate::bot::ToolCallTrace| {
        let app = app.clone();
        let sink = tool_trace_for_exec.clone();
        async move {
            let out = crate::bot::execute_tool_traced(&app, &name, &args, Some(stop), &trace).await;
            // 三层漏斗（owner 各不相同，缺一不可）：
            //   L1 per-tool 预算（ToolDef.max_output_bytes，最紧）——超了就把完整结果
            //      转存成溢出文件，回灌节选 + 指针；模型按需 read_text_file 分页读回。
            //   L2 全局常量 cap（TOOL_OUTPUT_BYTES = 128KB）——兜住 per-tool 预算
            //      被调得比它大的那三个长输出工具。
            //   L3 db::SPAN_TEXT_MAX——在 trace 侧，只管存多少进 SQLite，不管这里。
            // trace span 仍存原文（钳在 L3），整轮回放的证据不因回灌节选而丢失。
            let text = apply_output_cap(&app, tool_output_cap, &name, out.text).await;
            // 执行过的工具（Ok/Warn/Error）回灌统一加数据声明包裹；Denied 的
            // 拒文是系统写给模型的指引，不是工具带回的数据，不包。包裹在发射
            // 时现算——trace 侧已按 L3 存档原文（execute_tool_traced 在上一步），
            // 凭证召回拿到的仍是未包裹原文。
            let text = if out.status == crate::bot::registry::ToolStatus::Denied {
                text
            } else {
                wrap_tool_output(&name, text)
            };
            if let Ok(mut n) = sink.lock() {
                *n += 1;
            }
            // 截断只换 text，其余字段（refs/status/images/file_changes/card）原样透传
            crate::bot::registry::ToolResult {
                text,
                refs: out.refs,
                status: out.status,
                images: out.images,
                file_changes: out.file_changes,
                card: out.card,
                inline_images: out.inline_images,
            }
        }
    };
    let replan = |plan: crate::bot_plan::PlanState, reason: String| {
        let app = app.clone();
        async move { crate::bot_plan::replan(&app, &plan, &reason).await }
    };
    // MCP 工具按需发现（放在拼装工具清单之前）：
    // 外部 MCP 服务器平时静默待命、不连着——但模型要看得见它的工具才能调它。
    // 快照缺失时在这里按需发现一次（连上→列工具→断开→落盘快照），此后不再连。
    // 子 agent 会话不参与：它们的工具面是静态白名单，不挂 MCP 工具（§5.1 边界）。
    let is_subagent = stop
        .session_id()
        .and_then(|sid| crate::tool_guard::subagent_ctx(Some(sid)))
        .is_some();
    // 语音档只挂内置 Playwright 白名单，按需发现也只拉起内置服务器
    if !is_subagent {
        if profile.is_voice() {
            crate::bot::mcp::manager::shared()
                .ensure_voice_browser_tools_known(&app)
                .await;
        } else {
            crate::bot::mcp::manager::shared()
                .ensure_tools_known(&app)
                .await;
        }
    }
    let out = run_model_loop_core(
        &http,
        msgs,
        max_rounds,
        stop,
        plan_state,
        &deps,
        execute_tool,
        replan,
    )
    .await;
    // 在途收尾：core 返回即回合结束（正常完成 / 熔断 / 停止 / API 报错都在这归一）。
    // 缓冲不立刻丢——刚跑完就重连的客户端还要补齐最后一段（保留期到了才清扫）。
    if stream_to_main {
        if let Some(sid) = session_id {
            crate::bot::stream_log::finish(sid);
        }
    }
    stream_guard.defuse();
    // 执行明细无论成败都要组装：熔断走 Ok 但 API 失败/流式中断走 Err，
    // 早先用 `.map()` 只在成功时填 LoopTrace，于是跑满 50 轮被熔断的那次
    // trace 落库 turns=0、tools=0、tokens=0（实测 255 秒的执行记成 0 轮）。
    // 计数器在闭包里一路累加，出错不丢——这里只是把它们读出来。
    let loop_trace = LoopTrace {
        turn_count: rounds_used.load(std::sync::atomic::Ordering::Relaxed) as u32,
        request_count: request_count.load(std::sync::atomic::Ordering::Relaxed) as u32,
        tool_calls: tool_trace.lock().map_or(0, |n| *n),
        prompt_tokens: prompt_tokens.load(std::sync::atomic::Ordering::Relaxed),
        completion_tokens: completion_tokens.load(std::sync::atomic::Ordering::Relaxed),
        cache_read_tokens: cache_read_tokens.load(std::sync::atomic::Ordering::Relaxed),
        cache_write_tokens: cache_creation_tokens.load(std::sync::atomic::Ordering::Relaxed),
        model: Some(http.model.clone()),
    };
    match out {
        Ok(v) => Ok((v.0, v.1, v.2, loop_trace)),
        Err(e) => {
            if let Some(slot) = failed_trace_out {
                if let Ok(mut g) = slot.lock() {
                    *g = Some(loop_trace);
                }
            }
            Err(e)
        }
    }
}

#[cfg(test)]
mod voice_model_tests {
    use super::*;
    use crate::bot::agent_profile::AgentProfile;
    use crate::bot::config::{ModelEntry, ModelsByProvider};

    fn entry(id: &str, vendor: Option<&str>, enabled: bool) -> ModelEntry {
        ModelEntry {
            id: id.into(),
            label: "语音模型".into(),
            base_url: "https://voice.example/v1".into(),
            model: "voice-fast".into(),
            vendor: vendor.map(str::to_string),
            enabled,
            context_k: None,
            temperature: None,
            top_p: None,
            max_tokens: None,
            system_prompt: None,
        }
    }

    fn models(entries: Vec<ModelEntry>) -> ModelsByProvider {
        ModelsByProvider {
            openai: entries,
            anthropic: vec![],
        }
    }

    /// 非语音回合即使配了 voiceModelId 也不生效（聊天永远跟随主模型）
    #[test]
    fn chat_profile_never_uses_voice_override() {
        let m = models(vec![entry("v1", Some("Local"), true)]);
        let no_auth = vec!["Local".to_string()];
        let verified = vec!["Local".to_string()];
        assert!(resolve_voice_model(
            AgentProfile::Chat,
            Some("v1"),
            Some(&m),
            &no_auth,
            &verified
        )
        .is_none());
    }

    /// 语音回合未配置 voiceModelId / 空串 → None（跟随主模型）
    #[test]
    fn voice_profile_without_id_falls_back_to_main() {
        let m = models(vec![]);
        assert!(resolve_voice_model(AgentProfile::Voice, None, Some(&m), &[], &[]).is_none());
        assert!(
            resolve_voice_model(AgentProfile::Voice, Some("   "), Some(&m), &[], &[]).is_none()
        );
    }

    /// 语音回合配了已验证/免鉴权条目 → Use，整组字段来自该条目（含条目级推理参数）
    #[test]
    fn voice_profile_uses_verified_entry() {
        let mut e = entry("v1", Some("Local"), true);
        e.temperature = Some(0.2);
        e.max_tokens = Some(2048);
        let m = models(vec![e]);
        let d = resolve_voice_model(
            AgentProfile::Voice,
            Some("v1"),
            Some(&m),
            &["Local".to_string()],
            &["Local".to_string()],
        )
        .expect("配置了 voiceModelId 必须给出判定");
        match d {
            SelfcheckDecision::Use(r) => {
                assert_eq!(r.model, "voice-fast");
                assert_eq!(r.base_url, "https://voice.example/v1");
                assert_eq!(r.api_provider, "openai");
                assert_eq!(r.inference.temperature, Some(0.2));
                assert_eq!(r.inference.max_tokens, 2048);
            }
            _ => panic!("已验证条目应放行"),
        }
    }

    /// 条目不存在 / 已停用 / 厂商未验证 → 拒绝判定（调用方审计后回落主模型）
    #[test]
    fn voice_profile_rejects_missing_disabled_or_unverified_entry() {
        let missing = models(vec![]);
        assert!(matches!(
            resolve_voice_model(AgentProfile::Voice, Some("gone"), Some(&missing), &[], &[]),
            Some(SelfcheckDecision::ResolveFailed(_))
        ));
        let disabled = models(vec![entry("off", None, false)]);
        assert!(matches!(
            resolve_voice_model(AgentProfile::Voice, Some("off"), Some(&disabled), &[], &[]),
            Some(SelfcheckDecision::ResolveFailed(_))
        ));
        // 免鉴权条目（不触 keyring）但厂商不在 verified_vendors → VendorNotVerified
        let unverified = models(vec![entry("v2", Some("Remote"), true)]);
        assert!(matches!(
            resolve_voice_model(
                AgentProfile::Voice,
                Some("v2"),
                Some(&unverified),
                &["Remote".to_string()],
                &[],
            ),
            Some(SelfcheckDecision::VendorNotVerified { .. })
        ));
    }
}

#[cfg(test)]
mod voice_timing_tests {
    use super::*;

    #[test]
    fn chat_turn_gets_no_model_timing_callback() {
        assert!(voice_timing_for(None).is_none());
    }

    #[test]
    fn voice_callback_records_model_timing_into_latency_turn() {
        let _tracker = crate::voice::tracker_test_lock();
        let uid = format!("u-shell-timing-{}", std::process::id());
        let tid = format!("t-shell-timing-{}", std::process::id());
        crate::vc::latency::on_speech_start(&uid);
        crate::vc::latency::mark_endpoint(&uid);
        crate::vc::latency::mark_final(&uid);
        crate::vc::latency::begin_turn(&tid, &uid);
        crate::vc::latency::note_bind(&tid, "sess-shell-timing");
        let cb = voice_timing_for(Some(tid.clone())).expect("语音回合必须构造计时回调");
        cb(ModelTimingEvent::RequestStarted);
        std::thread::sleep(std::time::Duration::from_millis(5));
        cb(ModelTimingEvent::FirstOutput);
        cb(ModelTimingEvent::RoundFinished(40));
        cb(ModelTimingEvent::FirstTool);
        cb(ModelTimingEvent::RequestStarted);
        cb(ModelTimingEvent::RoundFinished(25));
        cb(ModelTimingEvent::FirstOutput);
        let app = tauri::test::mock_app();
        crate::vc::latency::finish_turn(app.handle(), &tid, "completed");
        let rec = crate::vc::latency::recent()
            .into_iter()
            .find(|r| r.turn == tid)
            .expect("回合延迟记录必须写入");
        assert_eq!(rec.llm_calls, 2, "每次请求轮计一次");
        assert_eq!(rec.model_ms, 65, "请求段累计");
        assert!(
            rec.model_first_ms >= 5,
            "首输出相对绑定起点计时：{}",
            rec.model_first_ms
        );
        assert!(
            rec.first_tool_ms >= rec.model_first_ms,
            "首个工具调用不早于首个输出"
        );
    }

    /// 聊天回合不接线：壳层必须用 active_voice_turn 的结果构造计时回调
    #[test]
    fn model_timing_is_gated_by_active_voice_turn_in_shell() {
        let src = include_str!("shell.rs");
        let prod = src.split("#[cfg(test)]").next().expect("生产段存在");
        let setup = prod
            .split("let model_timing =")
            .nth(1)
            .and_then(|s| s.split(';').next())
            .expect("壳层必须构造 model_timing");
        assert!(
            setup.contains(concat!("active_voice_", "turn")),
            "计时回调必须由 active_voice_turn 门控：{setup}"
        );
        assert!(
            setup.contains(concat!("voice_timing_", "for(")),
            "计时回调必须经 voice_timing_for 装配：{setup}"
        );
    }
}

#[cfg(test)]
mod voice_profile_tests {
    use super::*;
    use crate::bot::agent_profile::AgentProfile;
    use crate::bot::config::types::ApiProvider;
    use crate::bot::reasoning::{resolve, EffortLevel, ReasoningWire};

    fn wire(
        profile: AgentProfile,
        provider: ApiProvider,
        model: &str,
        override_effort: Option<&str>,
    ) -> ReasoningWire {
        let level = resolve_effort_level(profile, override_effort);
        let max_tokens =
            resolve_profile_max_tokens(profile, crate::bot::constants::MAX_TOKENS_DEFAULT);
        resolve(provider, model, level, max_tokens)
    }

    /// 语音档固定 off：五族 wire 与设计预期一致（未知族仍 None）
    #[test]
    fn voice_profile_forces_off_effort_across_model_families() {
        let openai = ApiProvider::Openai;
        let anthropic = ApiProvider::Anthropic;
        assert_eq!(
            wire(AgentProfile::Voice, openai, "glm-4.6", Some("high")),
            ReasoningWire::GlmThinking(false)
        );
        assert_eq!(
            wire(AgentProfile::Voice, openai, "glm-5.3-flash", Some("high")),
            ReasoningWire::None
        );
        assert_eq!(
            wire(AgentProfile::Voice, openai, "gpt-5", Some("high")),
            ReasoningWire::OpenAiEffort("minimal".into())
        );
        assert_eq!(
            wire(
                AgentProfile::Voice,
                anthropic,
                "claude-sonnet-4-5",
                Some("high")
            ),
            ReasoningWire::None
        );
        assert_eq!(
            wire(AgentProfile::Voice, openai, "deepseek-flash", Some("high")),
            ReasoningWire::None
        );
    }

    /// 语音档忽略调用方覆盖（含非法值）；聊天档沿用覆盖，缺省仍为 medium
    #[test]
    fn voice_effort_ignores_override_and_chat_keeps_override_or_default() {
        for input in [
            None,
            Some("off"),
            Some("low"),
            Some("medium"),
            Some("high"),
            Some("垃圾值"),
        ] {
            assert_eq!(
                resolve_effort_level(AgentProfile::Voice, input),
                EffortLevel::Off,
                "语音档必须固定 off：{input:?}"
            );
        }
        assert_eq!(
            resolve_effort_level(AgentProfile::Chat, None),
            EffortLevel::Medium
        );
        assert_eq!(
            resolve_effort_level(AgentProfile::Chat, Some("high")),
            EffortLevel::High
        );
        assert_eq!(
            resolve_effort_level(AgentProfile::Chat, Some("off")),
            EffortLevel::Off
        );
        assert_eq!(
            resolve_effort_level(AgentProfile::Chat, Some("垃圾值")),
            EffortLevel::Medium
        );
    }

    /// 聊天档同参数 wire 不变（默认 medium），显式覆盖仍照常生效
    #[test]
    fn chat_profile_wire_is_unchanged_for_same_inputs() {
        let openai = ApiProvider::Openai;
        let anthropic = ApiProvider::Anthropic;
        assert_eq!(
            wire(AgentProfile::Chat, openai, "glm-4.6", None),
            ReasoningWire::GlmThinking(true)
        );
        assert_eq!(
            wire(AgentProfile::Chat, openai, "glm-5.3-flash", None),
            ReasoningWire::OpenAiEffort("high".into())
        );
        assert_eq!(
            wire(AgentProfile::Chat, openai, "gpt-5", None),
            ReasoningWire::OpenAiEffort("medium".into())
        );
        assert_eq!(
            wire(AgentProfile::Chat, anthropic, "claude-sonnet-4-5", None),
            ReasoningWire::AnthropicBudget(4096)
        );
        assert_eq!(
            wire(AgentProfile::Chat, openai, "deepseek-flash", None),
            ReasoningWire::None
        );
        assert_eq!(
            wire(AgentProfile::Chat, openai, "glm-4.6", Some("off")),
            ReasoningWire::GlmThinking(false)
        );
    }

    /// 语音档只收紧 max_tokens（条目更小保留）；聊天档 4096/1024/默认都不变
    #[test]
    fn voice_max_tokens_only_tightens_and_chat_is_untouched() {
        assert_eq!(crate::bot::constants::VOICE_MAX_TOKENS, 2048);
        assert_eq!(resolve_profile_max_tokens(AgentProfile::Voice, 4096), 2048);
        assert_eq!(resolve_profile_max_tokens(AgentProfile::Voice, 1024), 1024);
        assert_eq!(
            resolve_profile_max_tokens(
                AgentProfile::Voice,
                crate::bot::constants::MAX_TOKENS_DEFAULT
            ),
            2048
        );
        assert_eq!(resolve_profile_max_tokens(AgentProfile::Chat, 4096), 4096);
        assert_eq!(resolve_profile_max_tokens(AgentProfile::Chat, 1024), 1024);
        assert_eq!(
            resolve_profile_max_tokens(
                AgentProfile::Chat,
                crate::bot::constants::MAX_TOKENS_DEFAULT
            ),
            crate::bot::constants::MAX_TOKENS_DEFAULT
        );
    }

    /// 源码守卫：off 与 clamp 必须写在 shell.rs 且受 profile.is_voice() 门控
    #[test]
    fn voice_off_and_clamp_are_gated_in_shell() {
        let src = include_str!("shell.rs");
        let prod = src.split("#[cfg(test)]").next().expect("生产段存在");
        let effort = prod
            .split("fn resolve_effort_level(")
            .nth(1)
            .and_then(|s| s.split("\n}").next())
            .expect("resolve_effort_level 必须存在");
        assert!(
            effort.contains(concat!("profile.is_", "voice()")),
            "语音档门控必须写在 resolve_effort_level：{effort}"
        );
        assert!(
            effort.contains(concat!("EffortLevel::", "Off")),
            "语音档必须固定 Off：{effort}"
        );
        let clamp = prod
            .split("fn resolve_profile_max_tokens(")
            .nth(1)
            .and_then(|s| s.split("\n}").next())
            .expect("resolve_profile_max_tokens 必须存在");
        assert!(
            clamp.contains(concat!("profile.is_", "voice()")),
            "语音档门控必须写在 resolve_profile_max_tokens：{clamp}"
        );
        assert!(
            clamp.contains(concat!("VOICE_MAX_", "TOKENS")),
            "clamp 必须引用 VOICE_MAX_TOKENS：{clamp}"
        );
        let assembly = prod
            .split("let effort_level =")
            .nth(1)
            .and_then(|s| s.split(';').next())
            .expect("壳层必须装配 effort_level");
        assert!(
            assembly.contains("resolve_effort_level(profile"),
            "壳层必须用 profile 解析推理档：{assembly}"
        );
        let tokens = prod
            .split("let profile_max_tokens =")
            .nth(1)
            .and_then(|s| s.split(';').next())
            .expect("壳层必须装配 profile_max_tokens");
        assert!(
            tokens.contains("resolve_profile_max_tokens(profile"),
            "壳层必须用 profile 收紧输出上限：{tokens}"
        );
        let http_block = prod
            .split("let http = LlmHttp {")
            .nth(1)
            .and_then(|s| s.split("};").next())
            .expect("LlmHttp 装配块必须存在");
        assert!(
            http_block.contains("max_tokens: profile_max_tokens"),
            "LlmHttp 必须使用收紧后的上限：{http_block}"
        );
        assert!(
            http_block.contains("effort_level,"),
            "推理档解析必须传入 resolve：{http_block}"
        );
        assert!(
            http_block.matches("profile_max_tokens").count() >= 2,
            "推理档夹紧也必须使用收紧后的上限：{http_block}"
        );
    }
}
