//! 数据访问抽象（数据层）
//!
//! 本地 HTTP API 模块组入口（仅数据层）。完整模块组：
//! - `api_server`   : 服务生命周期 / 端口绑定
//! - `api_auth`     : token 管理 / 鉴权 / 开关持久化
//! - `api_handlers` : endpoint handlers + tauri commands
//! - `api`（此处）  : `TaskStore` trait + `MemStore` + `TauriStore`
//!
//! 数据层只暴露 trait + 实现，handler / server 通过 `Arc<dyn TaskStore>` 注入，
//! 方便单测用 `MemStore`、生产用 `TauriStore`（走 SQLite）。
//!
//! A5：EventHub 从 API server 移到 store 层。SSE 中枢成为 store 的一部分，
//! 写路径走 `notify_change()` 广播，与 API 生命周期解耦。
//! 测试构造 `MemStore` 时仍可自传 hub（与生产解耦不强迫）。

use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Manager};

use crate::api_server::{ApiState, EventHub};
use crate::db;

/// HTTP 服务端口（仅回环；与 `api_server` / `api_handlers` 共享）
pub const API_PORT: u16 = 4763;

/// 任务变更 SSE 事件载荷（API 写路径与 API 外写路径共用同一形状）
pub(crate) fn task_changed_event(op: &str, task: &db::Task) -> serde_json::Value {
    serde_json::json!({
        "type": "tasks-changed",
        "op": op,
        "task": crate::task_out::TaskOut::from_task(task),
    })
}

/// 应用内任务写路径落库成功后调用：若本地 HTTP API 正在运行，
/// 向当前 SSE 中枢广播一条与 API 写路径同形状的 tasks-changed 事件。
/// API 未启用（ApiState 无存活实例）时静默 no-op。
///
/// 调用方必须在数据库写锁释放后调用（本函数取 ApiState 锁并做事件广播的落盘 I/O），
/// 且 API 写路径不得再调本函数（TauriStore 直写走 `db_upsert_store`，由
/// `after_change` → `notify_change` 唯一广播一次）。
pub fn broadcast_task_change<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    op: &str,
    task: &db::Task,
) {
    let Some(hub) = active_event_hub(app) else {
        return;
    };
    hub.broadcast(task_changed_event(op, task));
}

/// 取当前应用实例里活着的 API SSE 中枢（克隆 Arc 后立即释放 ApiState 锁）
fn active_event_hub<R: tauri::Runtime>(app: &tauri::AppHandle<R>) -> Option<Arc<EventHub>> {
    let state = app.try_state::<ApiState>()?;
    let g = crate::db::lock::lock_or_recover(&state.0, "api::active_event_hub");
    let running = g.as_ref()?;
    let alive = running
        .handle
        .as_ref()
        .map(|h| !h.is_finished())
        .unwrap_or(false);
    if !alive {
        return None;
    }
    Some(running.hub.clone())
}

/// 任务存储抽象：抽象层便于单测，`MemStore` 是内存实现（测试用），
/// `TauriStore` 是生产实现（走 SQLite，与看板同一份数据）。
///
/// `event_hub()`：返回 store 内嵌的 SSE 中枢引用（SSE 客户端注册 / 广播均通过 store）。
/// `notify_change()`：写操作完成后调用，store 内部广播 SSE（保证前端看板实时更新）。
///
/// 调用线程约定：sync 方法经 `block_on` 桥接 async db fn，
/// **调用方必须不在 tokio runtime 线程上**（编译期无法表达；TauriStore 内有
/// 运行时检查兜底，违反即 panic 并点名本约定）。handler 全在 tiny_http
/// per-request std::thread 里跑，满足约定。
pub trait TaskStore: Send + Sync {
    fn load(&self) -> Result<Vec<db::Task>, String>;
    fn upsert(&self, tasks: Vec<db::Task>) -> Result<(), String>;
    fn event_hub(&self) -> &Arc<EventHub>;
    fn notify_change(&self, op: &str, task: &db::Task) {
        self.event_hub().broadcast(task_changed_event(op, task));
    }
}

/// 内存存储实现：测试 / 单测用，加锁模拟并发写。
///
/// `hub` 字段：可外部传入（测试复用固定 hub）或构造时 `EventHub::new()`。
#[allow(dead_code)] // 仅在测试模块（api_handlers::tests）构造
pub struct MemStore {
    pub tasks: Mutex<Vec<db::Task>>,
    pub hub: Arc<EventHub>,
}

impl TaskStore for MemStore {
    fn load(&self) -> Result<Vec<db::Task>, String> {
        let mut g = self.tasks.lock().unwrap().clone();
        // 与生产 load_all 的 `ORDER BY ord, rowid` 同序：None 排在有线之后、
        // 同序键按插入序（stable sort 保 push 顺序 = rowid 语义）。不排序的话
        // handler 输出顺序随插入/替换历史漂移，同一份测试在两种 store 下结果不同。
        g.sort_by(|a, b| match (a.order, b.order) {
            (Some(x), Some(y)) => x.partial_cmp(&y).unwrap_or(std::cmp::Ordering::Equal),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => std::cmp::Ordering::Equal,
        });
        Ok(g)
    }
    fn upsert(&self, tasks: Vec<db::Task>) -> Result<(), String> {
        let mut g = self.tasks.lock().unwrap();
        // 先整批比对基线、全部通过后再统一写回：同批混有冲突行时不得
        // 把前面几行先落库（部分提交），批量写必须原子成败
        for t in &tasks {
            // 与 db.rs upsert 的基线比对对齐——忽略
            // expected_updated_at 会让 API 层 409 冲突路径在 MemStore 下不可测（测试基建空洞）
            if let Some(expected) = t.expected_updated_at {
                // 与 db 层 rmw_conflict 同一判定：内存快照先把「行在否 + updated_at」
                // 折成 Option<Option<i64>>（None = 行不存在）
                let cur = g.iter().find(|x| x.id == t.id).map(|x| x.updated_at);
                if db::rmw_conflict(expected, cur) {
                    return Err(format!(
                        "{}：任务 {} 读快照后已被其他写者修改或删除，本次整行写回被拒",
                        db::CONFLICT_ERR_PREFIX,
                        t.id
                    ));
                }
            }
        }
        for t in tasks {
            if let Some(i) = g.iter().position(|x| x.id == t.id) {
                g[i] = t;
            } else {
                g.push(t);
            }
        }
        Ok(())
    }
    fn event_hub(&self) -> &Arc<EventHub> {
        &self.hub
    }
}

/// 生产实现：走 SQLite（与看板同一份数据）
///
/// `hub` 与 store 同生命周期：API 启动时构造 TauriStore 时新建，
/// API 停止时 store 引用释放，hub 自然回收（SyncSender 持有者清零后 channel drop）。
pub struct TauriStore<R: tauri::Runtime = tauri::Wry> {
    pub app: AppHandle<R>,
    pub hub: Arc<EventHub>,
}

/// sync 桥接约定（见 TaskStore trait doc）的运行时强制。
/// `block_on` 只在非 runtime 线程安全；在 tokio runtime 线程上误调用会
/// panic/死锁且原生消息不指因——先显式检查，panic 消息直接点名约定。
fn assert_sync_bridge_caller() {
    if tokio::runtime::Handle::try_current().is_ok() {
        panic!(
            "TaskStore::load/upsert 是 sync 桥接（block_on），禁止在 tokio runtime \
             线程上调用；调用方必须在普通 std::thread（tiny_http worker）里"
        );
    }
}

impl<R: tauri::Runtime> TaskStore for TauriStore<R> {
    fn load(&self) -> Result<Vec<db::Task>, String> {
        // db_load/db_upsert 改 async 了；TaskStore trait 仍是 sync（handler 在 per-request
        // std::thread 里跑，不在 tokio runtime 上 → block_on 不会死锁）。
        // 该约定已显式化（trait doc）并由 assert_sync_bridge_caller
        // 运行时强制——runtime 线程误调用立即 panic 并点名约定。
        assert_sync_bridge_caller();
        tauri::async_runtime::block_on(async { db::db_load_for(&self.app).await })
            .map_err(|e| e.to_string())
    }
    fn upsert(&self, tasks: Vec<db::Task>) -> Result<(), String> {
        assert_sync_bridge_caller();
        tauri::async_runtime::block_on(async { db::db_upsert_store(&self.app, tasks).await })
            .map_err(|e| e.to_string())
    }
    fn event_hub(&self) -> &Arc<EventHub> {
        &self.hub
    }
}

#[cfg(test)]
mod tests {
    /// runtime 线程上误调 sync 桥接 → 必须 panic 且消息点名约定（C5-AP-07）
    #[tokio::test]
    async fn sync_bridge_check_panics_on_runtime_thread() {
        let res = std::panic::catch_unwind(super::assert_sync_bridge_caller);
        let Err(payload) = res else {
            panic!("runtime 线程上调用检查必须 panic");
        };
        let msg = payload
            .downcast_ref::<String>()
            .map(|s| s.as_str())
            .or_else(|| payload.downcast_ref::<&str>().copied())
            .unwrap_or("");
        assert!(msg.contains("sync 桥接"), "panic 消息须点名约定: {msg}");
        assert!(msg.contains("tokio runtime"), "panic 消息须点名场景: {msg}");
    }

    /// 非 runtime 线程（普通 std::thread）→ 检查放行
    #[test]
    fn sync_bridge_check_allows_plain_thread() {
        super::assert_sync_bridge_caller();
    }

    /// TauriStore（API 写路径）直写只落库不广播 SSE：
    /// 广播必须由 after_change → notify_change 唯一发一次，否则 UI 写路径桥接上线后
    /// 同一次 POST/PUT/DELETE 会出现两条 tasks-changed。
    #[test]
    fn tauri_store_upsert_does_not_broadcast_sse() {
        use super::*;
        let app = tauri::test::mock_app();
        let handle = app.handle().clone();
        let hub = EventHub::new();
        let store = TauriStore {
            app: handle.clone(),
            hub: hub.clone(),
        };
        let id = format!("api-store-{}", uuid::Uuid::new_v4().simple());
        let task = db::Task {
            plan_start: None,
            plan_end: None,
            parent_id: None,
            id: id.clone(),
            title: "API 直写免广播".into(),
            due: None,
            note: None,
            tags: None,
            files: None,
            column: db::TaskStatus::Todo,
            subtasks: None,
            completed_at: None,
            archived: None,
            deleted_at: None,
            collapsed: None,
            order: Some(1.0),
            updated_at: Some(1_000),
            bot_assigned: None,
            assignee: None,
            result: None,
            depends_on: None,
            model: None,
            owner_id: None,
            created_at: Some(1_000),
            expected_updated_at: None,
        };
        store.upsert(vec![task.clone()]).expect("直写落库应成功");
        assert_eq!(
            hub.last_id(),
            0,
            "TauriStore.upsert 不得自行广播（由 handler after_change 唯一发）"
        );
        // 广播口径与 API 写路径一致：显式 notify_change 才会出事件
        store.notify_change("created", &task);
        assert_eq!(hub.last_id(), 1, "notify_change 应广播一条");
        let _ = tauri::async_runtime::block_on(db::db_delete_for(&handle, vec![id]));
    }
}
