//! 程序 session 运行时：常驻 Python 子进程 + stdin/stdout NDJSON 协议 v1。
//!
//! 设计稿：`docs/APPS-WORKSPACE-REDESIGN-2026-12-15.md` §3.3。
//! 进程侧与 batch 共用 `py::runtime` 的同一套沙箱启动路径（seatbelt 出网硬闸 /
//! 环境裁剪 / 资源限额 / 进程组回收），这里只负责协议循环与收尾：
//!
//! 宿主 → 程序：`init`、`action`
//! 程序 → 宿主：`ready`、`ui`、`done`、`error`
//!
//! 每行一条 JSON（必须 flush）；stderr 仍是诊断日志，不参与协议解析。

use std::collections::HashSet;
use std::io::{Read, Write};
use std::path::Path;
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::bot::StopToken;
use crate::error::CommandError;
use crate::py::runtime::{self, PyFailKind, OUTPUT_CAP};

/// 本机实现的协议版本
pub const PROTOCOL_VERSION: u32 = 1;
/// 协议单行上限（字节）：超限终止会话并记失败
pub const MAX_LINE_BYTES: usize = 64 * 1024;
/// UI 消息累计上限（字节）：防刷屏，超限终止会话
pub const MAX_UI_BYTES: usize = 256 * 1024;
/// 连续非法 JSON 行达到这个数就终止（单行坏行忽略并计数，不让一个坏行拖死整会话）
pub const MAX_CONSECUTIVE_INVALID_LINES: usize = 3;

/// 会话 UI 事件名（后端 → 前端：ui 全量替换 / closed 置终态）
pub const APPS_SESSION_EVENT: &str = "apps-session";

/// 会话失败种类：决定运行行状态与调用方返回路径
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionFailKind {
    /// 没能跑起来（无 Python / spawn 失败 / 闸拒绝）
    StartFailed,
    /// 跑起来了但超时被强杀
    Timeout,
    /// 跑起来了但被停止
    Stopped,
    /// 协议/脚本失败（程序报 error、连续坏行、单行超限、提前退出等）
    Script,
}

/// 会话正常结束（收到 done）
#[derive(Debug)]
pub struct SessionOutcome {
    pub summary: Option<String>,
    pub result: Option<Value>,
    pub stderr: String,
    pub truncated: bool,
    pub duration_ms: u128,
}

/// 会话失败
#[derive(Debug)]
pub struct SessionError {
    pub kind: SessionFailKind,
    pub msg: String,
    pub stderr: String,
    pub truncated: bool,
    pub duration_ms: u128,
}

/// 宿主在收到 ui 后回发给程序的动作（缺省 action 名由节点 id 定，批 2 接渲染器）
#[derive(Debug, Clone, PartialEq)]
pub struct SessionAction {
    pub action: String,
    pub payload: Value,
}

impl SessionAction {
    pub fn to_json_line(&self) -> String {
        json!({"type": "action", "action": self.action, "payload": self.payload}).to_string()
    }
}

/// 校验并包装前端回传的动作：只转发当前 UI 声明过的动作，整行不超协议单行上限。
pub fn prepare_action(
    allowed: &HashSet<String>,
    action: &str,
    payload: Value,
) -> Result<SessionAction, CommandError> {
    let action = action.trim();
    if action.is_empty() || action.chars().count() > super::ui::MAX_ACTION_NAME_CHARS {
        return Err(CommandError::InvalidArgument {
            field: "action".into(),
            value: action.chars().take(80).collect(),
            reason: format!("动作名需 1–{} 个字符", super::ui::MAX_ACTION_NAME_CHARS),
        });
    }
    if !allowed.contains(action) {
        return Err(CommandError::InvalidArgument {
            field: "action".into(),
            value: action.to_string(),
            reason: "动作未在当前界面声明".into(),
        });
    }
    let action = SessionAction {
        action: action.to_string(),
        payload,
    };
    if action.to_json_line().len() > MAX_LINE_BYTES {
        return Err(CommandError::InvalidArgument {
            field: "payload".into(),
            value: String::new(),
            reason: format!("动作消息超过 {MAX_LINE_BYTES} 字节上限"),
        });
    }
    Ok(action)
}

/// 协议解析状态机产出的下一步
#[derive(Debug, PartialEq)]
pub enum SessionStep {
    /// 继续读下一行
    Continue,
    /// 收到 ui 消息（宿主决定是否回发动作）
    Ui(Value),
    /// 收到 done
    Done {
        summary: Option<String>,
        result: Option<Value>,
    },
    /// 协议/程序失败：`truncated` 标出是否由超限引发
    Fail { msg: String, truncated: bool },
}

/// 纯协议状态机（不碰 IO，单测直打）：逐行喂入 stdout 文本
pub struct SessionMachine {
    consecutive_invalid: usize,
    ui_bytes: usize,
    max_consecutive_invalid: usize,
    max_ui_bytes: usize,
}

impl SessionMachine {
    pub fn new() -> Self {
        Self::with_limits(MAX_UI_BYTES, MAX_CONSECUTIVE_INVALID_LINES)
    }

    fn with_limits(max_ui_bytes: usize, max_consecutive_invalid: usize) -> Self {
        Self {
            consecutive_invalid: 0,
            ui_bytes: 0,
            max_consecutive_invalid,
            max_ui_bytes,
        }
    }

    /// 喂一行 stdout；返回下一步。空行跳过；非法 JSON 计数、连续超阈值终止。
    pub fn feed_line(&mut self, line: &str) -> SessionStep {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            return SessionStep::Continue;
        }
        let v: Value = match serde_json::from_str(trimmed) {
            Ok(v @ Value::Object(_)) => v,
            _ => return self.invalid_line(),
        };
        let Some(ty) = v.get("type").and_then(|t| t.as_str()) else {
            return self.invalid_line();
        };
        self.consecutive_invalid = 0;
        match ty {
            "ready" => {
                let protocol = v.get("protocol").and_then(|p| p.as_u64()).unwrap_or(0);
                if protocol != u64::from(PROTOCOL_VERSION) {
                    return SessionStep::Fail {
                        msg: format!(
                            "会话协议版本不支持：{protocol}（本机支持 {PROTOCOL_VERSION}）"
                        ),
                        truncated: false,
                    };
                }
                SessionStep::Continue
            }
            "ui" => {
                // 累计的是原始行长度（含空白与节点内容），防刷屏上限
                self.ui_bytes = self.ui_bytes.saturating_add(line.len());
                if self.ui_bytes > self.max_ui_bytes {
                    return SessionStep::Fail {
                        msg: format!(
                            "会话 UI 消息总量超过 {} 字节上限，已终止",
                            self.max_ui_bytes
                        ),
                        truncated: true,
                    };
                }
                SessionStep::Ui(v)
            }
            "done" => {
                let summary = v
                    .get("summary")
                    .and_then(|s| s.as_str())
                    .map(|s| s.to_string());
                let result = v.get("result").filter(|r| !r.is_null()).cloned();
                SessionStep::Done { summary, result }
            }
            "error" => {
                let msg = v
                    .get("message")
                    .and_then(|m| m.as_str())
                    .unwrap_or("程序报告了错误")
                    .to_string();
                SessionStep::Fail {
                    msg,
                    truncated: false,
                }
            }
            // 未知类型：合法 JSON 但本机不认，忽略（向前兼容），且已清零连续非法计数
            _ => SessionStep::Continue,
        }
    }

    fn invalid_line(&mut self) -> SessionStep {
        self.consecutive_invalid += 1;
        if self.consecutive_invalid >= self.max_consecutive_invalid {
            return SessionStep::Fail {
                msg: format!(
                    "连续 {} 行协议消息不是合法 JSON，会话已终止",
                    self.consecutive_invalid
                ),
                truncated: false,
            };
        }
        SessionStep::Continue
    }
}

impl Default for SessionMachine {
    fn default() -> Self {
        Self::new()
    }
}

/// stdout 读取线程发给主循环的事件
#[derive(Debug, PartialEq)]
enum LineEvent {
    Line(String),
    TooLong,
    Eof(Option<String>),
}

/// 按行读取（逐块扫描换行，不整行无界 allocate）：单行超过 `max_bytes` 即产出
/// TooLong 并停止读取；EOF 时补发最后一行（若无换行）与 Eof。
fn read_lines_capped<R: Read>(
    mut reader: R,
    max_bytes: usize,
    mut emit: impl FnMut(LineEvent) -> bool,
) {
    let mut buf: Vec<u8> = Vec::new();
    let mut chunk = [0u8; 8192];
    let mut read_err: Option<String> = None;
    'outer: loop {
        let n = match reader.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) => {
                read_err = Some(e.to_string());
                break;
            }
        };
        let mut start = 0usize;
        for i in 0..n {
            if chunk[i] != b'\n' {
                continue;
            }
            let seg = &chunk[start..i];
            if buf.len() + seg.len() > max_bytes {
                let _ = emit(LineEvent::TooLong);
                break 'outer;
            }
            buf.extend_from_slice(seg);
            if buf.last() == Some(&b'\r') {
                buf.pop();
            }
            let line = String::from_utf8_lossy(&buf).into_owned();
            buf.clear();
            if !emit(LineEvent::Line(line)) {
                return;
            }
            start = i + 1;
        }
        let seg = &chunk[start..n];
        if buf.len() + seg.len() > max_bytes {
            let _ = emit(LineEvent::TooLong);
            return;
        }
        buf.extend_from_slice(seg);
    }
    if !buf.is_empty() {
        if buf.len() > max_bytes {
            let _ = emit(LineEvent::TooLong);
            return;
        }
        if buf.last() == Some(&b'\r') {
            buf.pop();
        }
        let _ = emit(LineEvent::Line(String::from_utf8_lossy(&buf).into_owned()));
    }
    let _ = emit(LineEvent::Eof(read_err));
}

enum LoopEnd {
    Done {
        summary: Option<String>,
        result: Option<Value>,
    },
    Script {
        msg: String,
        truncated: bool,
    },
    Exited(Option<i32>),
    Timeout,
    Stopped,
}

#[derive(Default)]
struct StderrCapture {
    text: String,
    truncated: bool,
}

fn write_line(stdin: &mut std::process::ChildStdin, line: &str) -> Result<(), String> {
    stdin
        .write_all(line.as_bytes())
        .map_err(|e| e.to_string())?;
    stdin.write_all(b"\n").map_err(|e| e.to_string())?;
    stdin.flush().map_err(|e| e.to_string())
}

fn fail_kind_from_py(kind: PyFailKind) -> SessionFailKind {
    match kind {
        PyFailKind::StartFailed => SessionFailKind::StartFailed,
        PyFailKind::Timeout => SessionFailKind::Timeout,
        PyFailKind::Stopped => SessionFailKind::Stopped,
        PyFailKind::Runtime => SessionFailKind::Script,
    }
}

fn handle_line(
    line: &str,
    machine: &mut SessionMachine,
    host: &mut dyn FnMut(&Value) -> Option<SessionAction>,
    stdin: &mut std::process::ChildStdin,
) -> Option<LoopEnd> {
    match machine.feed_line(line) {
        SessionStep::Continue => None,
        SessionStep::Ui(v) => {
            let action = host(&v)?;
            match write_line(stdin, &action.to_json_line()) {
                Ok(()) => None,
                Err(e) => Some(LoopEnd::Script {
                    msg: format!("发送动作失败：{e}"),
                    truncated: false,
                }),
            }
        }
        SessionStep::Done { summary, result } => Some(LoopEnd::Done { summary, result }),
        SessionStep::Fail { msg, truncated } => Some(LoopEnd::Script { msg, truncated }),
    }
}

fn join_io_threads(
    out: std::thread::JoinHandle<()>,
    err: std::thread::JoinHandle<()>,
    audit: &mut dyn FnMut(&str),
) {
    let slot_out: Mutex<Option<String>> = Mutex::new(None);
    let slot_err: Mutex<Option<String>> = Mutex::new(None);
    crate::py::io::join_reader_threads(out, err, (&slot_out, &slot_err), audit);
}

fn take_stderr(capture: &Arc<Mutex<StderrCapture>>) -> (String, bool) {
    let guard = crate::db::lock::lock_or_recover(capture.as_ref(), "apps::session stderr");
    (
        crate::py::io::truncate_output(guard.text.clone()),
        guard.truncated,
    )
}

fn too_long_end() -> LoopEnd {
    LoopEnd::Script {
        msg: format!("协议单行超过 {MAX_LINE_BYTES} 字节上限，会话已终止"),
        truncated: true,
    }
}

/// 主循环的会话状态：只负责事件泵与 stop/timeout 判定，不碰进程收尾
struct LoopCtx<'a> {
    proc: &'a mut runtime::PySessionProc,
    host: &'a mut dyn FnMut(&Value) -> Option<SessionAction>,
    actions: Option<&'a mpsc::Receiver<SessionAction>>,
    audit: &'a mut dyn FnMut(&str),
    stop: Option<&'a StopToken>,
    cancel: Option<&'a StopToken>,
    timeout_dur: Duration,
    started: Instant,
    machine: SessionMachine,
    stdin: std::process::ChildStdin,
    exited: Option<std::process::ExitStatus>,
    exit_drain_deadline: Option<Instant>,
    channel_done: bool,
}

impl LoopCtx<'_> {
    fn note_exit(&mut self, st: std::process::ExitStatus) {
        self.exited = Some(st);
        self.exit_drain_deadline = Some(Instant::now());
    }

    fn poll_exit(&mut self) -> Option<LoopEnd> {
        match self.proc.try_wait() {
            Ok(Some(st)) => {
                self.note_exit(st);
                None
            }
            Ok(None) => None,
            Err(e) => Some(LoopEnd::Script {
                msg: format!("等待会话进程状态失败：{e}"),
                truncated: false,
            }),
        }
    }

    fn handle_line_event(&mut self, line: &str) -> Option<LoopEnd> {
        handle_line(line, &mut self.machine, &mut *self.host, &mut self.stdin)
    }

    /// 进程已退出后：把管道里残余的行读完再结算（别丢掉紧跟 done 的那一行）
    fn drain_exited(&mut self, rx: &mpsc::Receiver<LineEvent>) -> Option<LoopEnd> {
        match rx.recv_timeout(Duration::from_millis(50)) {
            Ok(LineEvent::Line(line)) => {
                if let Some(end) = self.handle_line_event(&line) {
                    return Some(end);
                }
            }
            Ok(LineEvent::TooLong) => return Some(too_long_end()),
            Ok(LineEvent::Eof(err)) => {
                self.channel_done = true;
                if let Some(e) = err {
                    (self.audit)(&format!("session err | kind=stdout_read | {e}"));
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => self.channel_done = true,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
        if self.channel_done {
            return Some(LoopEnd::Exited(self.exited.and_then(|s| s.code())));
        }
        let deadline = *self
            .exit_drain_deadline
            .get_or_insert_with(|| Instant::now() + Duration::from_secs(2));
        if Instant::now() > deadline {
            return Some(LoopEnd::Exited(self.exited.and_then(|s| s.code())));
        }
        None
    }

    /// 把前端回传队列里的动作逐条写给程序；接收端已断开（会话收尾）则忽略。
    fn flush_actions(&mut self) -> Option<LoopEnd> {
        let rx = self.actions?;
        loop {
            match rx.try_recv() {
                Ok(action) => {
                    if let Err(e) = write_line(&mut self.stdin, &action.to_json_line()) {
                        return Some(LoopEnd::Script {
                            msg: format!("发送动作失败：{e}"),
                            truncated: false,
                        });
                    }
                }
                Err(mpsc::TryRecvError::Empty | mpsc::TryRecvError::Disconnected) => return None,
            }
        }
    }

    fn drive_loop(&mut self, rx: &mpsc::Receiver<LineEvent>) -> LoopEnd {
        loop {
            if self.stop.is_some_and(|s| s.stopped()) || self.cancel.is_some_and(|s| s.stopped()) {
                return LoopEnd::Stopped;
            }
            if self.started.elapsed() > self.timeout_dur {
                return LoopEnd::Timeout;
            }
            if let Some(end) = self.flush_actions() {
                return end;
            }
            if self.exited.is_some() {
                if let Some(end) = self.drain_exited(rx) {
                    return end;
                }
                continue;
            }
            if self.channel_done {
                if let Some(end) = self.poll_exit() {
                    return end;
                }
                if self.exited.is_none() {
                    std::thread::sleep(Duration::from_millis(50));
                }
                continue;
            }
            match rx.recv_timeout(Duration::from_millis(50)) {
                Ok(LineEvent::Line(line)) => {
                    if let Some(end) = self.handle_line_event(&line) {
                        return end;
                    }
                }
                Ok(LineEvent::TooLong) => return too_long_end(),
                Ok(LineEvent::Eof(err)) => {
                    self.channel_done = true;
                    if let Some(e) = err {
                        (self.audit)(&format!("session err | kind=stdout_read | {e}"));
                    }
                    if let Ok(Some(st)) = self.proc.try_wait() {
                        self.note_exit(st);
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    if let Some(end) = self.poll_exit() {
                        return end;
                    }
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => self.channel_done = true,
            }
        }
    }
}

struct IoThreads {
    out: std::thread::JoinHandle<()>,
    err: std::thread::JoinHandle<()>,
    stderr: Arc<Mutex<StderrCapture>>,
}

fn settle_session(
    mut proc: runtime::PySessionProc,
    end: LoopEnd,
    threads: IoThreads,
    timeout_eff: u64,
    started: Instant,
    audit: &mut dyn FnMut(&str),
) -> Result<SessionOutcome, SessionError> {
    let succeeded = matches!(end, LoopEnd::Done { .. });
    if succeeded {
        // 给程序一点自行退出的时间；不退就杀进程组（名额与子进程都要收干净）
        let grace = Instant::now() + Duration::from_millis(300);
        loop {
            match proc.try_wait() {
                Ok(Some(_)) => break,
                Ok(None) if Instant::now() < grace => {
                    std::thread::sleep(Duration::from_millis(20));
                }
                _ => {
                    proc.terminate();
                    break;
                }
            }
        }
    } else {
        proc.terminate();
    }
    join_io_threads(threads.out, threads.err, audit);
    let (stderr_text, stderr_truncated) = take_stderr(&threads.stderr);
    proc.finish(succeeded, audit);
    let duration_ms = started.elapsed().as_millis();

    match end {
        LoopEnd::Done { summary, result } => Ok(SessionOutcome {
            summary,
            result,
            stderr: stderr_text,
            truncated: stderr_truncated,
            duration_ms,
        }),
        LoopEnd::Timeout => Err(SessionError {
            kind: SessionFailKind::Timeout,
            msg: format!("会话超时（{timeout_eff}s）已强制终止"),
            stderr: stderr_text,
            truncated: stderr_truncated,
            duration_ms,
        }),
        LoopEnd::Stopped => Err(SessionError {
            kind: SessionFailKind::Stopped,
            msg: "已停止".to_string(),
            stderr: stderr_text,
            truncated: stderr_truncated,
            duration_ms,
        }),
        LoopEnd::Script { msg, truncated } => Err(SessionError {
            kind: SessionFailKind::Script,
            msg,
            stderr: stderr_text,
            truncated: truncated || stderr_truncated,
            duration_ms,
        }),
        LoopEnd::Exited(code) => {
            let mut msg = format!(
                "会话进程提前退出（exit code={}），未收到 done/error",
                code.map(|c| c.to_string()).unwrap_or_else(|| "无".into())
            );
            if let Some(line) = super::last_stderr_line(&stderr_text) {
                msg.push_str(&format!("：{line}"));
            }
            Err(SessionError {
                kind: SessionFailKind::Script,
                msg,
                stderr: stderr_text,
                truncated: stderr_truncated,
                duration_ms,
            })
        }
    }
}

/// 跑一次 session 程序：建常驻进程 → 发 init → 循环处理 ui/action → done/error，
/// 或超时/停止/进程提前退出。`host` 在收到每条 `ui` 时调用（可立即返回一个动作）；
/// `actions` 为交互式回传队列（循环每轮非阻塞取出写给程序）；`cancel` 是会话级
/// 取消令牌（页离开/停止按钮），与 `stop` 任一置位都按已停止收尾。
#[allow(clippy::too_many_arguments)]
pub fn run(
    script_text: &str,
    params: Option<&str>,
    app_dir: &Path,
    output_dir: &Path,
    timeout_secs: Option<u64>,
    stop: Option<&StopToken>,
    cancel: Option<&StopToken>,
    host: &mut dyn FnMut(&Value) -> Option<SessionAction>,
    actions: Option<&mpsc::Receiver<SessionAction>>,
    audit: &mut dyn FnMut(&str),
) -> Result<SessionOutcome, SessionError> {
    let params_json: Value = match params {
        Some(raw) => match serde_json::from_str(raw) {
            Ok(v) => v,
            Err(e) => {
                return Err(SessionError {
                    kind: SessionFailKind::Script,
                    msg: format!("会话参数不是合法 JSON：{e}"),
                    stderr: String::new(),
                    truncated: false,
                    duration_ms: 0,
                })
            }
        },
        None => json!({}),
    };
    let args = vec![
        app_dir.to_string_lossy().to_string(),
        output_dir.to_string_lossy().to_string(),
    ];
    let mut proc = runtime::spawn_python_session(
        script_text,
        params,
        &args,
        timeout_secs,
        crate::bot::constants::APPS_MAX_TIMEOUT_SECS,
        stop,
        audit,
    )
    .map_err(|e| SessionError {
        kind: fail_kind_from_py(e.kind),
        msg: e.msg,
        stderr: String::new(),
        truncated: false,
        duration_ms: 0,
    })?;
    let timeout_eff = proc.timeout_secs();
    let (Some(mut stdin_opt), Some(stdout), Some(stderr)) =
        (proc.take_stdin(), proc.take_stdout(), proc.take_stderr())
    else {
        proc.terminate();
        proc.finish(false, audit);
        return Err(SessionError {
            kind: SessionFailKind::StartFailed,
            msg: "会话管道初始化失败".into(),
            stderr: String::new(),
            truncated: false,
            duration_ms: 0,
        });
    };

    let started = Instant::now();
    let init = json!({
        "type": "init",
        "protocol": PROTOCOL_VERSION,
        "params": params_json,
        "appDir": app_dir.to_string_lossy(),
        "outputDir": output_dir.to_string_lossy(),
    });
    if let Err(e) = write_line(&mut stdin_opt, &init.to_string()) {
        drop(stdin_opt);
        proc.terminate();
        proc.finish(false, audit);
        return Err(SessionError {
            kind: SessionFailKind::Script,
            msg: format!("发送 init 失败：{e}"),
            stderr: String::new(),
            truncated: false,
            duration_ms: started.elapsed().as_millis(),
        });
    }

    let (tx, rx) = mpsc::channel::<LineEvent>();
    let out_handle = std::thread::spawn(move || {
        read_lines_capped(stdout, MAX_LINE_BYTES, |ev| tx.send(ev).is_ok());
    });
    let stderr_capture = Arc::new(Mutex::new(StderrCapture::default()));
    let capture_for_thread = stderr_capture.clone();
    let err_handle = std::thread::spawn(move || {
        let (b, tr, _e) = crate::py::io::read_capped_drain(stderr, OUTPUT_CAP + 1024);
        let text = String::from_utf8_lossy(&b).into_owned();
        let mut guard =
            crate::db::lock::lock_or_recover(capture_for_thread.as_ref(), "apps::session stderr");
        guard.text = text;
        guard.truncated = tr;
    });

    let end = {
        let mut ctx = LoopCtx {
            proc: &mut proc,
            host: &mut *host,
            actions,
            audit: &mut *audit,
            stop,
            cancel,
            timeout_dur: Duration::from_secs(timeout_eff),
            started,
            machine: SessionMachine::new(),
            stdin: stdin_opt,
            exited: None,
            exit_drain_deadline: None,
            channel_done: false,
        };
        ctx.drive_loop(&rx)
    };
    let threads = IoThreads {
        out: out_handle,
        err: err_handle,
        stderr: stderr_capture,
    };
    settle_session(proc, end, threads, timeout_eff, started, audit)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn python_available() -> bool {
        crate::py::env::cached_python()
            .or_else(crate::py::env::detect_python)
            .is_some()
    }

    fn run_script_full(
        script: &str,
        timeout: Option<u64>,
        stop: Option<&StopToken>,
        cancel: Option<&StopToken>,
        host: &mut dyn FnMut(&Value) -> Option<SessionAction>,
        actions: Option<&mpsc::Receiver<SessionAction>>,
    ) -> Result<SessionOutcome, SessionError> {
        let tmp = tempfile::tempdir().unwrap();
        let app_dir = tmp.path().join("app");
        let out_dir = tmp.path().join("out");
        std::fs::create_dir_all(&app_dir).unwrap();
        std::fs::create_dir_all(&out_dir).unwrap();
        let mut audit = |_line: &str| {};
        run(
            script,
            Some(r#"{"month":"2026-10"}"#),
            &app_dir,
            &out_dir,
            timeout,
            stop,
            cancel,
            host,
            actions,
            &mut audit,
        )
    }

    fn run_script(
        script: &str,
        timeout: Option<u64>,
        stop: Option<&StopToken>,
        host: &mut dyn FnMut(&Value) -> Option<SessionAction>,
    ) -> Result<SessionOutcome, SessionError> {
        run_script_full(script, timeout, stop, None, host, None)
    }

    #[test]
    fn machine_parses_protocol_messages_and_ignores_unknown_types() {
        let mut m = SessionMachine::new();
        assert_eq!(m.feed_line(""), SessionStep::Continue);
        assert_eq!(
            m.feed_line(r#"{"type":"ready","protocol":1}"#),
            SessionStep::Continue
        );
        assert_eq!(
            m.feed_line(r#"{"type":"future","x":1}"#),
            SessionStep::Continue,
            "未知类型是合法 JSON，向前兼容忽略"
        );
        assert_eq!(
            m.feed_line(r#"{"type":"ui","nodes":[{"type":"text","text":"hi"}]}"#),
            SessionStep::Ui(json!({"type":"ui","nodes":[{"type":"text","text":"hi"}]}))
        );
        assert_eq!(
            m.feed_line(r#"{"type":"done","summary":"好","result":{"score":2}}"#),
            SessionStep::Done {
                summary: Some("好".into()),
                result: Some(json!({"score":2}))
            }
        );
        assert_eq!(
            m.feed_line(r#"{"type":"error","message":"参数缺失"}"#),
            SessionStep::Fail {
                msg: "参数缺失".into(),
                truncated: false
            }
        );
    }

    #[test]
    fn machine_rejects_unsupported_protocol_version() {
        let mut m = SessionMachine::new();
        assert_eq!(
            m.feed_line(r#"{"type":"ready","protocol":2}"#),
            SessionStep::Fail {
                msg: "会话协议版本不支持：2（本机支持 1）".into(),
                truncated: false,
            }
        );
    }

    #[test]
    fn machine_terminates_after_consecutive_invalid_and_resets_on_valid() {
        let mut m = SessionMachine::new();
        assert_eq!(m.feed_line("not json"), SessionStep::Continue);
        assert_eq!(m.feed_line("[]"), SessionStep::Continue);
        // 合法 JSON（即使未知类型）会清零连续计数
        assert_eq!(m.feed_line(r#"{"type":"future"}"#), SessionStep::Continue);
        assert_eq!(m.feed_line("bad-1"), SessionStep::Continue);
        assert_eq!(m.feed_line("bad-2"), SessionStep::Continue);
        assert_eq!(
            m.feed_line("bad-3"),
            SessionStep::Fail {
                msg: "连续 3 行协议消息不是合法 JSON，会话已终止".into(),
                truncated: false,
            }
        );
    }

    #[test]
    fn machine_enforces_ui_byte_budget() {
        let mut m = SessionMachine::with_limits(10, 3);
        assert_eq!(
            m.feed_line(r#"{"type":"ui","pad":"1234567890"}"#),
            SessionStep::Fail {
                msg: "会话 UI 消息总量超过 10 字节上限，已终止".into(),
                truncated: true,
            }
        );
    }

    #[test]
    fn read_lines_capped_splits_lines_and_flags_overlong() {
        let mut evs = Vec::new();
        read_lines_capped(Cursor::new(b"a\r\nb\n\nlast".to_vec()), 10, |e| {
            evs.push(e);
            true
        });
        assert_eq!(
            evs,
            vec![
                LineEvent::Line("a".into()),
                LineEvent::Line("b".into()),
                LineEvent::Line("".into()),
                LineEvent::Line("last".into()),
                LineEvent::Eof(None),
            ]
        );

        let mut evs = Vec::new();
        read_lines_capped(Cursor::new(vec![b'x'; 11]), 10, |e| {
            evs.push(e);
            true
        });
        assert_eq!(evs, vec![LineEvent::TooLong]);

        // 恰好等于上限放行
        let mut evs = Vec::new();
        read_lines_capped(Cursor::new(b"0123456789\n".to_vec()), 10, |e| {
            evs.push(e);
            true
        });
        assert_eq!(
            evs,
            vec![LineEvent::Line("0123456789".into()), LineEvent::Eof(None)]
        );
    }

    #[test]
    fn run_completes_ndjson_exchange_and_forwards_action() {
        if !python_available() {
            return;
        }
        let _gate_lock = crate::py::runtime::gate_test_lock();
        let script = r#"
import json, sys
def send(obj):
    print(json.dumps(obj, ensure_ascii=False), flush=True)
init = json.loads(sys.stdin.readline())
assert init["type"] == "init" and init["protocol"] == 1
assert init["params"]["month"] == "2026-10"
assert init["appDir"] and init["outputDir"]
send({"type": "ready", "protocol": 1})
send({"type": "ui", "nodes": [{"type": "text", "text": "第 1 题"}]})
action = json.loads(sys.stdin.readline())
assert action["type"] == "action" and action["action"] == "answer"
send({"type": "done", "summary": "答对 1 题", "result": {"score": 1, "answer": action["payload"]["value"]}})
"#;
        let mut seen_ui: Vec<Value> = Vec::new();
        let mut host = |ui: &Value| {
            seen_ui.push(ui.clone());
            Some(SessionAction {
                action: "answer".into(),
                payload: json!({"value": "B"}),
            })
        };
        let out = run_script(script, Some(20), None, &mut host).expect("会话应正常结束");
        assert_eq!(out.summary.as_deref(), Some("答对 1 题"));
        assert_eq!(out.result.as_ref().unwrap()["score"], 1);
        assert_eq!(out.result.as_ref().unwrap()["answer"], "B");
        assert_eq!(seen_ui.len(), 1);
        assert_eq!(seen_ui[0]["nodes"][0]["text"], "第 1 题");
    }

    #[test]
    fn run_delivers_queued_action_from_channel() {
        if !python_available() {
            return;
        }
        let _gate_lock = crate::py::runtime::gate_test_lock();
        let script = r#"
import json, sys
def send(obj):
    print(json.dumps(obj, ensure_ascii=False), flush=True)
sys.stdin.readline()
send({"type": "ready", "protocol": 1})
send({"type": "ui", "nodes": [{"type": "button", "id": "go", "label": "开始"}]})
action = json.loads(sys.stdin.readline())
send({"type": "done", "summary": "收到动作", "result": {"action": action["action"], "value": action["payload"]["value"]}})
"#;
        let (tx, rx) = mpsc::channel::<SessionAction>();
        let mut sent = false;
        let mut host = |ui: &Value| {
            if !sent && ui.get("nodes").is_some() {
                sent = true;
                tx.send(SessionAction {
                    action: "go".into(),
                    payload: json!({"value": "B"}),
                })
                .unwrap();
            }
            None
        };
        let out = run_script_full(script, Some(20), None, None, &mut host, Some(&rx))
            .expect("队列动作应送达程序");
        assert_eq!(out.summary.as_deref(), Some("收到动作"));
        let result = out.result.expect("应有 result");
        assert_eq!(result["action"], "go");
        assert_eq!(result["value"], "B");
    }

    #[test]
    fn run_stops_on_cancel_token() {
        if !python_available() {
            return;
        }
        let _gate_lock = crate::py::runtime::gate_test_lock();
        let script = r#"
import json, sys, time
sys.stdin.readline()
print(json.dumps({"type": "ready", "protocol": 1}), flush=True)
print(json.dumps({"type": "ui", "nodes": [{"type": "text", "text": "等一下"}]}), flush=True)
time.sleep(10)
"#;
        let cancel = StopToken::new_for_test();
        let cancel_for_host = cancel.clone();
        let mut host = |ui: &Value| {
            if ui.get("type").and_then(|t| t.as_str()) == Some("ui") {
                cancel_for_host.stop();
            }
            None
        };
        let started = Instant::now();
        let err = run_script_full(script, Some(20), None, Some(&cancel), &mut host, None)
            .expect_err("取消令牌置位后应停止");
        assert_eq!(err.kind, SessionFailKind::Stopped);
        assert!(started.elapsed() < Duration::from_secs(3), "取消应快速生效");
    }

    #[test]
    fn prepare_action_only_forwards_declared_actions_within_size() {
        let mut allowed = HashSet::new();
        allowed.insert("answer".to_string());
        let a = prepare_action(&allowed, " answer ", json!({"value": "B"})).unwrap();
        assert_eq!(a.action, "answer");
        let line = a.to_json_line();
        assert!(line.contains("\"action\":\"answer\""), "{line}");
        assert!(line.contains("\"value\":\"B\""), "{line}");

        let err = prepare_action(&allowed, "hack", json!({})).unwrap_err();
        assert!(
            err.message().contains("未在当前界面声明"),
            "{}",
            err.message()
        );
        let big = json!({"blob": "x".repeat(MAX_LINE_BYTES)});
        let err = prepare_action(&allowed, "answer", big).unwrap_err();
        assert!(err.message().contains("上限"), "{}", err.message());
        let err = prepare_action(&allowed, "", json!({})).unwrap_err();
        assert!(err.message().contains("动作名"), "{}", err.message());
    }

    #[test]
    fn run_ignores_single_bad_line_then_completes() {
        if !python_available() {
            return;
        }
        let _gate_lock = crate::py::runtime::gate_test_lock();
        let script = r#"
import json, sys
sys.stdin.readline()
print("not-json", flush=True)
print(json.dumps({"type": "ready", "protocol": 1}), flush=True)
print(json.dumps({"type": "done", "summary": "ok"}), flush=True)
"#;
        let out = run_script(script, Some(20), None, &mut |_| None).expect("单行坏行应被忽略");
        assert_eq!(out.summary.as_deref(), Some("ok"));
    }

    #[test]
    fn run_fails_on_overlong_line() {
        if !python_available() {
            return;
        }
        let _gate_lock = crate::py::runtime::gate_test_lock();
        let script = r#"
import json, sys, time
sys.stdin.readline()
print(json.dumps({"type": "ready", "protocol": 1}), flush=True)
sys.stdout.write('{"type":"ui","pad":"' + 'x' * 70000 + '"}\n')
sys.stdout.flush()
time.sleep(10)
"#;
        let started = Instant::now();
        let err = run_script(script, Some(20), None, &mut |_| None).expect_err("超长行必须失败");
        assert_eq!(err.kind, SessionFailKind::Script);
        assert!(err.truncated, "超限失败要标记 truncated");
        assert!(err.msg.contains("超过"), "原因要写清：{}", err.msg);
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "超长行应立即终止而不是等到超时"
        );
    }

    #[test]
    fn run_times_out() {
        if !python_available() {
            return;
        }
        let _gate_lock = crate::py::runtime::gate_test_lock();
        let script = r#"
import json, sys, time
sys.stdin.readline()
print(json.dumps({"type": "ready", "protocol": 1}), flush=True)
time.sleep(10)
"#;
        let err = run_script(script, Some(1), None, &mut |_| None).expect_err("应超时");
        assert_eq!(err.kind, SessionFailKind::Timeout);
        assert!(err.msg.contains("超时"), "{}", err.msg);
        assert!(err.duration_ms >= 1000);
    }

    #[test]
    fn run_stops_on_token() {
        if !python_available() {
            return;
        }
        let _gate_lock = crate::py::runtime::gate_test_lock();
        let script = r#"
import json, sys, time
sys.stdin.readline()
print(json.dumps({"type": "ready", "protocol": 1}), flush=True)
time.sleep(10)
"#;
        let token = StopToken::new_for_test();
        let token2 = token.clone();
        let stopper = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(150));
            token2.stop();
        });
        let started = Instant::now();
        let err = run_script(script, Some(20), Some(&token), &mut |_| None).expect_err("应被停止");
        stopper.join().unwrap();
        assert_eq!(err.kind, SessionFailKind::Stopped);
        assert!(started.elapsed() < Duration::from_secs(3), "停止应快速生效");
    }

    #[test]
    fn session_shares_sandbox_env_allowlist() {
        if !python_available() {
            return;
        }
        let _gate_lock = crate::py::runtime::gate_test_lock();
        const CANARY: &str = "WM_SESSION_HOST_SECRET";
        std::env::set_var(CANARY, "leak-me");
        let script = format!(
            r#"
import json, os, sys
sys.stdin.readline()
print(json.dumps({{"type": "ready", "protocol": 1}}), flush=True)
result = {{"leak": "{CANARY}" in os.environ, "path": bool(os.environ.get("PATH"))}}
print(json.dumps({{"type": "done", "summary": "env", "result": result}}), flush=True)
"#
        );
        let out = run_script(&script, Some(20), None, &mut |_| None).expect("会话应完成");
        std::env::remove_var(CANARY);
        let result = out.result.expect("应有 result");
        assert_eq!(result["leak"], false, "宿主密钥不得进 session 子进程");
        assert_eq!(result["path"], true, "PATH 等地基变量必须还在");
    }

    #[test]
    fn app_runs_record_kind_and_terminal_status() {
        use crate::db::apps as db_apps;
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch(&format!(
            "{}{}{}",
            db_apps::APPS_DDL,
            db_apps::APP_RUNS_DDL,
            db_apps::APP_VERSIONS_DDL
        ))
        .unwrap();
        let run_id = db_apps::record_app_run(&conn, "a", 10, "running", "gen", "session").unwrap();
        db_apps::finish_app_run(&conn, run_id, 2000, 1990, "timeout", Some("会话超时")).unwrap();
        let rows = db_apps::list_app_runs(&conn, "a", 10).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].kind, "session");
        assert_eq!(rows[0].status, "timeout");
        assert_eq!(rows[0].summary.as_deref(), Some("会话超时"));
        // 老式插入不带 kind 时按默认 batch 读
        conn.execute(
            "INSERT INTO app_runs (app_id, started_at, status) VALUES ('old', 1, 'ok')",
            [],
        )
        .unwrap();
        let old = db_apps::list_app_runs(&conn, "old", 10).unwrap();
        assert_eq!(old[0].kind, "batch");
    }
}
