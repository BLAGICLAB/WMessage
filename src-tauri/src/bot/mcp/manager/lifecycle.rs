//! MCP 连接生命周期：按需连接 / 工具发现 / 调用回收 / 槽位失败标记。
//!
//! 方法挂在 `McpManager` 上（字段与共享 helper 留在 `manager.rs`），
//! 本子模块沿用父模块经 `super::*` 引入的类型、常量与工具函数。

use rmcp::model::{CallToolRequestParams, CallToolResponse, CallToolResult};

use super::*;

impl McpManager {
    /// 确保该服务器已连接且连接对应的正是当前配置（指纹一致）。
    /// 幂等：已连接且同指纹 → no-op。失败返回错误文案（槽位转 Down）。
    ///
    /// 这是「拉起一条活连接」的底层原语——按需启停下它只在两处被调用：
    /// 工具调用（`call_tool`）与工具发现（`discover_tools`）。
    /// **重载不再调用它**（打开开关不启进程）。
    pub async fn ensure_connected(&self, cfg: &McpServerConfig) -> Result<(), String> {
        let fp = fingerprint(cfg);
        if let Some(Slot::Connected { fingerprint, .. }) = self.slots().get(&cfg.id) {
            if *fingerprint == fp {
                return Ok(());
            }
        }
        // 配置变了 / Down / 无槽：断旧（cancel 触发优雅退出，不阻塞等待；
        // 子进程由传输 Drop 兜底 kill）再连新。并发同 id 的极端情况：两线程
        // 各自 spawn，后插入者覆盖槽位，旧连接 Arc 落地即被 kill（瞬态自愈）。
        // stderr 旧尾巴同步清掉（评审 M-17）：同 id 重连复用环形缓冲，
        // 不清会把旧进程的诊断输出混进新进程的错误文案。
        let old = self.slots().remove(&cfg.id);
        // 先落 Connecting 占位：spawn 最长 20s，这段窗口里槽位不能「不存在」，
        // 否则 tools_known 误判为未发现、发现路径会对同一台服务器再 spawn 一个子进程
        self.slots().insert(
            cfg.id.clone(),
            Slot::Connecting {
                since_ms: crate::db::now_ms(),
            },
        );
        self.prune_stderr(&cfg.id);
        Self::close_old(old).await;
        let result = match self.spawn_service(cfg).await {
            Ok((service, tools, pid)) => {
                self.slots().insert(
                    cfg.id.clone(),
                    Slot::Connected {
                        fingerprint: fp,
                        name: cfg.name.clone(),
                        tools,
                        service,
                        pid,
                        started_at_ms: crate::db::now_ms(),
                    },
                );
                Ok(())
            }
            Err(e) => {
                self.slots()
                    .insert(cfg.id.clone(), Slot::Down { error: e.clone() });
                Err(e)
            }
        };
        self.touch_tools_generation();
        result
    }

    /// 断开并移除槽位（幂等：无槽 no-op）。取消令牌触发优雅退出，
    /// 子进程由 TokioChildProcess Drop 兜底 kill（不孤儿）。
    /// 锁内只做 remove，guard 先落地再 await（guard 过 await = future 非 Send）。
    pub async fn disconnect(&self, id: &str) {
        let old = self.slots().remove(id);
        self.prune_stderr(id);
        // 停用 / 删除 = 用户显式动作 → 发现冷却一并解除（下次可直接重试）
        self.discovery_retry_at
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(id);
        Self::close_old(old).await;
        self.touch_tools_generation();
    }

    /// 为某台服务器按需发现一次工具清单（设置页「查看工具」触发）。
    ///
    /// 服务器不在启用列表里 → 不做（禁用 / 已删除的服务器没有工具可看）。
    pub async fn discover_tools_for<R: tauri::Runtime>(&self, app: &tauri::AppHandle<R>, id: &str) {
        let cfg = self
            .enabled
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .find(|c| c.id == id)
            .cloned();
        let Some(cfg) = cfg else { return };
        self.discover_tools(app, &cfg).await;
    }

    /// 工具发现失败后的冷却期是否未过（未过则本轮不重试）。
    pub(super) fn discovery_cooling(&self, id: &str) -> bool {
        let retry_at = self
            .discovery_retry_at
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        match retry_at.get(id) {
            Some(at) => crate::db::now_ms() < *at,
            None => false,
        }
    }

    /// 本轮需要按需发现的启用服务器：工具清单未知、且不在失败冷却期内。
    pub(super) fn servers_needing_discovery(&self) -> Vec<McpServerConfig> {
        self.enabled
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .filter(|cfg| !self.tools_known(&cfg.id) && !self.discovery_cooling(&cfg.id))
            .cloned()
            .collect()
    }

    /// 按需发现工具清单：**只有快照缺失的启用服务器才连一次**。
    ///
    /// 由主 agent 会话进入模型循环前调用（子 agent 工具面静态、不挂 MCP 工具，
    /// 不该在这里拉起服务器）。发现完立刻断开连接——工具清单已落盘，
    /// 之后不必再连；模型真要调用时再按需拉起。
    pub async fn ensure_tools_known<R: tauri::Runtime>(&self, app: &tauri::AppHandle<R>) {
        // 待发现的并行连：串行时一台坏服务器拖 20s（连接+列工具各 10s）×N 台，
        // 回合首 token 被拖到分钟级。各台发现互不依赖，内部超时结构不变。
        let targets = self.servers_needing_discovery();
        let futures: Vec<_> = targets
            .iter()
            .map(|cfg| self.discover_tools(app, cfg))
            .collect();
        futures_util::future::join_all(futures).await;
    }

    /// 语音回合按需发现：只拉起内置 MCP 服务器（内置 Playwright），
    /// 用户自装的其它 MCP 服务器不进入语音档，也不该为此消耗启动耗时。
    pub async fn ensure_voice_browser_tools_known<R: tauri::Runtime>(
        &self,
        app: &tauri::AppHandle<R>,
    ) {
        let targets = self.servers_needing_voice_discovery();
        let futures: Vec<_> = targets
            .iter()
            .map(|cfg| self.discover_tools(app, cfg))
            .collect();
        futures_util::future::join_all(futures).await;
    }

    /// 语音回合待发现目标：在常规待发现集合上只保留内置服务器。
    fn servers_needing_voice_discovery(&self) -> Vec<McpServerConfig> {
        self.servers_needing_discovery()
            .into_iter()
            .filter(|cfg| crate::bot::mcp::builtin::is_builtin_id(&cfg.id))
            .collect()
    }

    /// 工具发现：连上 → 列工具 → 断开 → 落盘快照 → 槽位转静默待命。
    ///
    /// 失败时槽位转 Down 并进入冷却（冷却期内不再重试）——没有冷却的话，
    /// 一台坏服务器会让**每一轮对话**都去连一遍（连接超时 10s 起步），
    /// 整轮提问被拖死。
    async fn discover_tools<R: tauri::Runtime>(
        &self,
        app: &tauri::AppHandle<R>,
        cfg: &McpServerConfig,
    ) {
        // 与 call_tool 共用同一把 per-server 闸：spawn 在途 / 调用进行中时，
        // 发现要么在闸上等、要么拿到闸后看见活连接直接返回——同一台服务器
        // 任何时刻只会有一个子进程，发现结束的 Idle 插入也不会覆盖在途连接。
        let call_lock = self.call_lock(&cfg.id);
        let _serial = call_lock.lock().await;
        // 有活连接在跑（调用进行中）→ 不动它：活连接的工具清单就是最新的，
        // 覆盖槽位会把在途调用的连接抽走。
        if matches!(self.slots().get(&cfg.id), Some(Slot::Connected { .. })) {
            return;
        }
        let fp = fingerprint(cfg);
        // 换了一代进程：旧进程的 stderr 尾巴不能混进新一代的诊断
        self.prune_stderr(&cfg.id);
        match self.spawn_service(cfg).await {
            Ok((service, tools, pid)) => {
                // 这一条连接只为拿工具清单而存在：发现完即断
                Self::close_old(Some(Slot::Connected {
                    fingerprint: fp,
                    name: cfg.name.clone(),
                    tools: tools.clone(),
                    service,
                    pid,
                    started_at_ms: crate::db::now_ms(),
                }))
                .await;
                if let Err(e) = self.write_tool_cache(cfg, fp, &tools) {
                    crate::audit::write_event(
                        app,
                        crate::audit::AuditLevel::Warn,
                        "mcp.tool_cache_write_failed",
                        &[("id", cfg.id.clone()), ("err", e)],
                    );
                }
                let tool_count = tools.len();
                // 发现期间用户可能禁用/删掉了这台服务器：配置变更已把槽位
                // 摘掉，这里再插 Idle 就是把它复活成幽灵条目（每轮清单都
                // 出现，调用却被磁盘配置的 enabled 闸拒）。插之前核对快照。
                if !self.server_still_enabled(&cfg.id) {
                    crate::audit::write_event(
                        app,
                        crate::audit::AuditLevel::Info,
                        "mcp.tools_discovered_but_disabled",
                        &[
                            ("id", cfg.id.clone()),
                            ("name", cfg.name.clone()),
                            ("tools", tool_count.to_string()),
                        ],
                    );
                    self.touch_tools_generation();
                    return;
                }
                self.slots().insert(
                    cfg.id.clone(),
                    Slot::Idle {
                        name: cfg.name.clone(),
                        tools,
                        discovered: true,
                    },
                );
                self.discovery_retry_at
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(&cfg.id);
                crate::audit::write_event(
                    app,
                    crate::audit::AuditLevel::Info,
                    "mcp.tools_discovered",
                    &[
                        ("id", cfg.id.clone()),
                        ("name", cfg.name.clone()),
                        ("tools", tool_count.to_string()),
                    ],
                );
            }
            Err(e) => {
                let e = self.format_with_stderr_tail(&cfg.id, e);
                self.slots()
                    .insert(cfg.id.clone(), Slot::Down { error: e.clone() });
                self.discovery_retry_at
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .insert(
                        cfg.id.clone(),
                        crate::db::now_ms() + DISCOVERY_RETRY_COOLDOWN_MS,
                    );
                crate::audit::write_event(
                    app,
                    crate::audit::AuditLevel::Warn,
                    "mcp.discover_failed",
                    &[
                        ("id", cfg.id.clone()),
                        ("name", cfg.name.clone()),
                        ("err", e),
                    ],
                );
            }
        }
        // 槽位/工具清单变了：mount 侧动态段缓存以代数失效，不 bump 的话
        // 模型仍看到上一代清单（新发现的工具要等到下次无关调用才出现）。
        self.touch_tools_generation();
    }

    /// 工具清单落盘（快照 = 「工具可见性」与「活连接」解耦的载体）。
    ///
    /// 读-改-写全程持 `cache_lock`：模型循环的按需发现与设置页点「工具」可能
    /// 同时写同一份文件，不互斥会互相覆盖条目（丢一份 = 下次多发现一次）。
    ///
    /// 落盘失败不影响本次会话（内存里已有清单，模型照样看得见）——由调用方
    /// 记审计。
    pub(super) fn write_tool_cache(
        &self,
        cfg: &McpServerConfig,
        fp: u64,
        tools: &[Tool],
    ) -> Result<(), String> {
        let Some(dir) = self
            .cache_dir
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
        else {
            return Err("数据目录未初始化".into());
        };
        let _g = self.cache_lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut cache = super::tool_cache::ToolCache::load(&dir);
        cache.put(&cfg.id, fp, &cfg.name, tools.to_vec());
        cache.save(&dir)
    }

    /// 调用完回收活连接：进程停掉，槽位转回静默待命（工具清单留着）。
    ///
    /// 「调用完即关」是按需启停的核心：子进程不跨调用存活，下一次调用重新拉起。
    /// 期间若 reload 写入了新槽（配置变了），不覆盖它。
    async fn retire(&self, id: &str, fp: u64) {
        let old = {
            let mut slots = self.slots();
            match slots.get(id) {
                Some(Slot::Connected { fingerprint, .. }) if *fingerprint == fp => slots.remove(id),
                _ => None,
            }
        };
        let Some(slot) = old else { return };
        let Slot::Connected { name, tools, .. } = &slot else {
            return;
        };
        let name = name.clone();
        let tools = tools.clone();
        Self::close_old(Some(slot)).await;
        let mut slots = self.slots();
        if !slots.contains_key(id) {
            slots.insert(
                id.to_string(),
                Slot::Idle {
                    name,
                    tools,
                    discovered: true,
                },
            );
        }
    }

    /// 断开一个连接：先走信号阶梯把子进程树停干净，再取消令牌让 rmcp 收尾。
    ///
    /// 顺序不能反：rmcp 的 `TokioChildProcess` Drop 只会 fire-and-forget 一个
    /// SIGKILL——没有优雅退出窗口、不回收脱离进程组的子孙，而且那个 kill 是
    /// `tokio::spawn` 出去的，应用正在退出时它可能根本没来得及跑（子进程留成孤儿）。
    /// 阶梯先跑完，Drop 的 kill 就只是对死进程的一记空操作。
    pub(super) async fn close_old(slot: Option<Slot>) -> bool {
        if let Some(Slot::Connected { service, pid, .. }) = slot {
            let stopped = match pid {
                Some(pid) => {
                    stop_stdio_tree(pid).await;
                    true
                }
                // HTTP 连接没有本地子进程
                None => false,
            };
            service.cancellation_token().cancel();
            return stopped;
        }
        false
    }

    /// 调用外部工具（阶段 4 dispatch 消费）。
    ///
    /// **按需启停**：这一刻才拉起子进程（此前服务器静默待命、没有进程在跑），
    /// 调用结束立刻回收——进程不跨调用存活。
    ///
    /// 同一台服务器的并发调用串行（`call_lock`）：活连接一次只服务一个调用方。
    /// 入口先 ensure_connected（懒重连：Down / 配置已变都会在这里重建），
    /// 再带超时调用。
    /// 连接级失败（TransportClosed/Send）→ 槽位转 Down，返回明确错误文案，
    /// 下次调用自动重连；**同一调用不原地重试**（外部工具可能有副作用，防双执行）。
    pub async fn call_tool(
        &self,
        cfg: &McpServerConfig,
        tool: &str,
        args: serde_json::Value,
    ) -> Result<CallToolResult, String> {
        let call_lock = self.call_lock(&cfg.id);
        let _serial = call_lock.lock().await;
        // OAuth（D-6）：token 临近过期 → 主动刷新（刷新即 retire，下次调用
        // 用新令牌重建连接；default_headers 建时定死，刷新不重连不生效）。
        // app 取自 elicit 桥接的进程级注册（未注册 = 早期/测试路径，跳过 OAuth）。
        let oauth_app = crate::bot::mcp::elicit::app_handle();
        if let Some(app) = oauth_app {
            match crate::bot::mcp::oauth::ensure_fresh_token(app, cfg).await {
                Ok(true) => {
                    let fp = fingerprint(cfg);
                    self.retire(&cfg.id, fp).await;
                }
                Ok(false) => {}
                Err(e) => return Err(e),
            }
        }
        let fp = fingerprint(cfg);
        self.ensure_connected(cfg).await?;
        let service = self.connected_service(&cfg.id, fp)?;
        let result = self.invoke_tool(&service, cfg, tool, &args).await;
        // 401/403 文本兜底（D-6）：主动刷新漏网时 refresh 一次并重连重试；
        // refresh 也失败 → 清 token 要求重登（fail-closed）
        let result = match (&result, oauth_app) {
            (Err(text), Some(app)) if text.contains("401") || text.contains("403") => {
                if crate::bot::mcp::oauth::maybe_refresh_on_auth_error(app, cfg, text).await {
                    let fp = fingerprint(cfg);
                    self.retire(&cfg.id, fp).await;
                    self.ensure_connected(cfg).await?;
                    match self.connected_service(&cfg.id, fp) {
                        Ok(service) => self.invoke_tool(&service, cfg, tool, &args).await,
                        Err(e) => Err(e),
                    }
                } else {
                    result
                }
            }
            _ => result,
        };
        // 调用完即回收：子进程不跨调用存活（下一次调用重新拉起）
        self.retire(&cfg.id, fp).await;
        self.touch_tools_generation();
        result
    }

    /// 带超时的工具调用内核（连接级失败 → 槽位转 Down）。
    async fn invoke_tool(
        &self,
        service: &Arc<ClientService>,
        cfg: &McpServerConfig,
        tool: &str,
        args: &serde_json::Value,
    ) -> Result<CallToolResult, String> {
        let mut params = CallToolRequestParams::new(tool.to_string());
        params.arguments = args.as_object().cloned();
        let timeout = Duration::from_secs(cfg.effective_timeout_secs());
        match tokio::time::timeout(timeout, service.call_tool_once(params)).await {
            Err(_) => Err(format!("工具调用超时（{}s）：{tool}", timeout.as_secs())),
            Ok(Err(rmcp::ServiceError::TransportClosed)) => {
                self.mark_down(&cfg.id, fingerprint(cfg), "连接已断开".into());
                // 读侧把具体原因留在槽里（rmcp 只折成 TransportClosed，不带
                // 原因）：有原因就用它当主文案——「返回体太大，请缩小」比
                // 「连接已断开」可行动得多（模型据此改返回体，而不是重试
                // 一个必然再失败的调用）。
                let reason = self.read_errors.take(&cfg.id);
                let msg = read_error::transport_closed_message(reason);
                Err(self.format_with_stderr_tail(&cfg.id, msg))
            }
            Ok(Err(e @ rmcp::ServiceError::TransportSend(_))) => {
                self.mark_down(&cfg.id, fingerprint(cfg), e.to_string());
                Err(self.format_with_stderr_tail(
                    &cfg.id,
                    format!("MCP 服务器连接异常（已标记，下次调用自动重连）：{e}"),
                ))
            }
            Ok(Err(e)) => Err(e.to_string()),
            Ok(Ok(CallToolResponse::Complete(result))) => Ok(result),
            Ok(Ok(_)) => {
                Err("服务器返回了未完成的调用状态（input_required/task），暂不支持".into())
            }
        }
    }

    /// 连接级失败标记 Down。带调用方所见连接的指纹：槽位 Connected 但指纹已变
    /// = 连接已被重建（新代），本次失败属陈旧代，不得覆盖新槽。
    pub(super) fn mark_down(&self, id: &str, fp: u64, error: String) {
        let mut slots = self.slots();
        // 槽位不存在（用户禁用/删除触发 apply_config 摘槽，在途调用随后
        // TransportClosed 失败走到这里）：插回只会复活状态残影——面板对
        // 已禁用服务器显示 "down"，与 c18c295d 修掉的 discover 侧 Idle
        // 复活同族。已有槽（Connected 同代 / Down 刷错误 / Connecting
        // 翻失败）照常落 Down。
        if !slots.contains_key(id) {
            return;
        }
        if let Some(Slot::Connected { fingerprint, .. }) = slots.get(id) {
            if *fingerprint != fp {
                return;
            }
        }
        slots.insert(id.to_string(), Slot::Down { error });
    }

    /// 退出清理：停掉本地子进程树 + 取消全部连接令牌并清空槽位。
    ///
    /// 返回停掉的本地子进程数（HTTP 连接没有子进程，不计）。
    pub async fn shutdown(&self) -> usize {
        let slots: Vec<(String, Slot)> = self.slots().drain().collect();
        let mut stopped = 0usize;
        for (id, slot) in slots {
            // stderr 尾巴一并清（ 评审：per-id 路径 disconnect/ensure_connected
            // 都 prune，批量 shutdown 漏了会留残留诊断，下个同 id 服务器错配）
            self.prune_stderr(&id);
            if Self::close_old(Some(slot)).await {
                stopped += 1;
            }
        }
        self.touch_tools_generation();
        stopped
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 语音按需发现只筛内置服务器，用户自装服务器不进入目标列表
    #[test]
    fn voice_discovery_targets_only_builtin_server() {
        let mgr = McpManager::default();
        let make = |id: &str, name: &str| McpServerConfig {
            id: id.into(),
            name: name.into(),
            transport: "stdio".into(),
            enabled: true,
            ..Default::default()
        };
        *mgr.enabled.lock().unwrap_or_else(|e| e.into_inner()) = vec![
            make(crate::bot::mcp::builtin::PLAYWRIGHT_ID, "Playwright"),
            make("user-playwright", "Playwright"),
        ];
        let targets = mgr.servers_needing_voice_discovery();
        assert_eq!(targets.len(), 1);
        assert_eq!(targets[0].id, crate::bot::mcp::builtin::PLAYWRIGHT_ID);
    }
}
