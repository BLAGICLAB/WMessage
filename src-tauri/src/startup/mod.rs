//! 应用启动装配：`lib.rs::run()` 的 setup 块拆入本模块。
//!
//! 顺序即约束：同步初始化与后台任务按原 setup 顺序分阶段调用，
//! 阶段内部保留原有捕获与顺序（含恢复替换最先、僵尸清扫先于派发器等）。

mod background;
mod commands;
mod services;

pub(crate) use commands::invoke_handler;

/// setup 入口：按原 setup 顺序依次执行各阶段。
pub fn init(app: &tauri::App) {
    services::init_base(app);
    background::spawn_early(app);
    services::init_services(app);
    background::spawn_background(app);
    services::init_ui(app);
}
