//! MCP 配置重载与槽位对齐：设置页连发经单飞 worker 合流，重载只对齐槽位
//! 不预连子进程（按需启停：进程留到模型真正调用工具时再拉起）。

use tauri::Emitter;

use super::*;

impl McpManager {
    /// 配置重载合流去抖：设置页连点保存 / delete / toggle 每次都触发对齐，
    /// 无去抖时连发 N 次就是 N 个并发 apply（各自读盘各自对齐槽位，互相踩踏）。
    /// 单飞 worker + 队列排干：同批触发合并为一次 apply（apply 只读盘上最新
    /// 配置，中间代次的句柄丢弃不影响结果）。通道满 / worker 死退回逐发——
    /// 去抖是优化，不是正确性依赖。
    pub(crate) fn request_reload(&self, app: tauri::AppHandle) {
        let tx = self.reload_tx.get_or_init(|| {
            let (tx, rx) = tokio::sync::mpsc::channel::<tauri::AppHandle>(64);
            tauri::async_runtime::spawn(Self::reload_worker(shared(), rx));
            tx
        });
        if tx.try_send(app.clone()).is_err() {
            tauri::async_runtime::spawn(async move {
                shared().reload_from_config(&app).await;
            });
        }
    }

    async fn reload_worker(
        this: &'static Self,
        mut rx: tokio::sync::mpsc::Receiver<tauri::AppHandle>,
    ) {
        while let Some(app) = rx.recv().await {
            while rx.try_recv().is_ok() {
                // 排干同批积压
            }
            this.reload_from_config(&app).await;
        }
    }

    /// 按配置全量对齐（启动 / 配置变更后调用）。
    ///
    /// **不预连任何子进程**：打开启用开关只是「允许机器人用这台服务器」，
    /// 进程留到模型真要调用它的工具时才拉起（`call_tool`），调用完即回收。
    /// 工具清单来自盘上快照（`tool_cache`）——没有活连接也能挂给模型。
    ///
    /// 单台失败只记审计，不影响其他服务器（失败隔离）。
    /// 具体形态 `AppHandle`（= Wry）：load_config 是具体签名，本方法仅生产路径调用。
    pub async fn reload_from_config(&self, app: &tauri::AppHandle) {
        let dir = crate::db::data_dir(app);
        *self.cwd.lock().unwrap_or_else(|e| e.into_inner()) = Some(dir.clone());
        *self.cache_dir.lock().unwrap_or_else(|e| e.into_inner()) = Some(dir.clone());
        let servers = crate::bot::config::io::load_config(app)
            .mcp_servers
            .unwrap_or_default();
        // 盘上工具快照（指纹一致才有效——配置变了这份就是陈旧的）
        let cache = super::tool_cache::ToolCache::load(&dir);
        let disconnected = self.apply_config(&servers, &cache).await;
        for id in disconnected {
            crate::audit::write_event(
                app,
                crate::audit::AuditLevel::Info,
                "mcp.disconnected",
                &[("id", id.clone())],
            );
        }
        let _ = app.emit("mcp-status-changed", ());
    }

    /// 按配置对齐槽位（无 IO / 无 AppHandle，单测直打）。
    ///
    /// - 启用中的服务器 → **静默待命**（不连！工具清单取自盘上快照）
    /// - 不再启用 / 已删除的 → 断开并摘槽
    /// - 指纹变了 → 断开旧连接（换了一代连接，stderr 尾巴也一并清掉）
    ///
    /// 返回被摘掉的服务器 id（调用方记审计）。
    pub async fn apply_config(
        &self,
        servers: &[McpServerConfig],
        cache: &super::tool_cache::ToolCache,
    ) -> Vec<String> {
        // 启用中的配置快照：按需发现工具时用（那一刻进程内没有 AppHandle 上下文）
        let enabled: Vec<McpServerConfig> = servers.iter().filter(|s| s.enabled).cloned().collect();
        *self.enabled.lock().unwrap_or_else(|e| e.into_inner()) = enabled.clone();
        let mut want: HashMap<&str, &McpServerConfig> = HashMap::new();
        for s in enabled.iter() {
            want.insert(s.id.as_str(), s);
        }
        // 断开：槽位里有、但配置里不再启用（或整体不存在）的 id
        let stale: Vec<String> = self
            .slots()
            .keys()
            .filter(|id| !want.contains_key(id.as_str()))
            .cloned()
            .collect();
        for id in &stale {
            self.disconnect(id).await;
        }
        // 静默待命：启用中的服务器转 Idle（工具清单取自盘上快照）
        for (id, cfg) in want {
            let fp = fingerprint(cfg);
            // 活连接且指纹一致 → 保留（调用进行中，调用完它自己回收）
            if matches!(
                self.slots().get(id),
                Some(Slot::Connected { fingerprint, .. }) if *fingerprint == fp
            ) {
                continue;
            }
            // 其余情形（无槽 / 指纹变了 / Down / Idle）→ 断开旧的再转 Idle
            let old = self.slots().remove(id);
            if old.is_some() {
                // 换了一代连接：旧进程的 stderr 尾巴不能混进新一代的诊断
                self.prune_stderr(id);
            }
            Self::close_old(old).await;
            let (tools, discovered) = match cache.entry(id, fp) {
                Some(e) => (e.tools.clone(), true),
                None => (Vec::new(), false),
            };
            self.slots().insert(
                id.to_string(),
                Slot::Idle {
                    name: cfg.name.clone(),
                    tools,
                    discovered,
                },
            );
            // 配置刚变过 = 用户显式动作 → 发现冷却解除（下次可直接重试）
            self.discovery_retry_at
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(id);
        }
        // 配置对齐会摘槽 / 换指纹 / 用盘上快照重建 Idle：任何一项都改变
        // 可挂载清单，必须让 mount 动态段缓存失效。
        self.touch_tools_generation();
        stale
    }
}
