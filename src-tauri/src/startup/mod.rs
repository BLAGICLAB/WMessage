//! 应用启动装配：`lib.rs::run()` 的 setup 块拆入本模块。
//!
//! 顺序即约束：同步初始化与后台任务按原 setup 顺序分阶段调用，
//! 阶段内部保留原有捕获与顺序（含恢复替换最先、僵尸清扫先于派发器等）。

mod background;
mod commands;
mod services;

pub(crate) use commands::invoke_handler;
#[cfg(test)]
pub(crate) use services::app_shortcut;
pub(crate) use services::is_reserved_app_shortcut;

/// setup 入口：按原 setup 顺序依次执行各阶段。
pub fn init(app: &tauri::App) {
    services::init_base(app);
    background::spawn_early(app);
    services::init_services(app);
    background::spawn_background(app);
    services::init_ui(app);
}

#[cfg(test)]
mod tests {
    /// 回归锚点：HTTP MCP 的 OAuth Bearer 挂载与 elicitation 桥接都依赖
    /// `elicit` 的进程级 app 注册。只在首次 execute_mcp_tool 里登记时，
    /// 「登录后立即发现 / 设置页展开工具 / 模型循环按需发现」在首次工具
    /// 调用之前 `app_handle()` 为 None → 请求不带 Authorization → 401
    /// （登录成功却 mcp.discover_failed）。启动早期必须先登记 app。
    #[test]
    fn spawn_early_registers_elicit_app_before_mcp_host() {
        let src = include_str!("background.rs");
        let body = src
            .split("pub(super) fn spawn_early")
            .nth(1)
            .expect("spawn_early 应存在");
        let set_app = body
            .find("elicit::set_app(app.handle().clone())")
            .expect("spawn_early 必须登记 elicit app");
        let host = body
            .find("manager::shared()")
            .expect("spawn_early 应初始化 MCP 宿主");
        assert!(
            set_app < host,
            "elicit app 登记必须早于 MCP 宿主初始化/重载"
        );
    }
}
