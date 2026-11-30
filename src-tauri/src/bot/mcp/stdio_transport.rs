//! stdio MCP 子进程传输：读侧带行长上限（外部服务器不能靠一条长行撑爆宿主）。
//!
//! 为什么不用 rmcp 自带的 `TokioChildProcess`：它的读侧
//! （rmcp `transport/async_rw.rs` 的 `read_until(b'\n', &mut line_buf)`）
//! **没有行长上限**——`line_buf` 一直追加到遇见换行符为止。外部 MCP 服务器
//! （第三方 npm 包，不可信）打印一条不带换行的长行（进度条 / base64 / 崩溃
//! dump）→ 宿主内存无界增长 → 宿主 OOM。rmcp 的 codec 虽有 `max_length`，
//! 但它只用于**写侧**，读侧不生效。
//!
//! 这里改用 rmcp 的 `AsyncRwTransport`（同一个 crate；`transport-child-process`
//! 特性已隐含开启 `transport-async-rw`，**不引新依赖、不 vendor 整包**），
//! 读侧套一层 [`LineCappedReader`]：**每行最多转发 `cap` 字节**，超出的部分
//! 直接丢弃（不缓冲），换行符照常转发 → rmcp 拿到一条被截短的行，按它既有的
//! 口径「非法 JSON 逐行忽略」跳过，会话继续，内存有界。
//!
//! 被截掉的行若是待应答的响应（自身超限，或被没换行收尾的噪声粘进了同一
//! 行），跳过它等于那条请求永远等不到应答——读侧改为响亮失败并把原因写进
//! 连接级共享的原因槽（`ReadErrorSlot`），调用方拿到可行动的错误，
//! 而不是干等满超时。
//!
//! 子进程生命周期仍由本模块托管，与 rmcp 原实现同口径：传输关闭时先关
//! stdin（让服务器看见 EOF 自己退），给 3s 优雅退出窗口，超时强杀；传输被
//! 丢弃时同步强杀，不留孤儿进程。

use std::collections::VecDeque;
use std::future::Future;
use std::io;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::Duration;

use rmcp::service::{RxJsonRpcMessage, TxJsonRpcMessage};
use rmcp::transport::async_rw::AsyncRwTransport;
use rmcp::transport::Transport;
use rmcp::RoleClient;
use tokio::io::{AsyncRead, AsyncReadExt, ReadBuf};
use tokio::process::{Child, ChildStdin, ChildStdout};

/// stdout 单行上限（字节）：超出的部分丢弃，该行按「解析失败」被 rmcp 忽略。
pub const MAX_STDOUT_LINE: usize = 1024 * 1024;

/// stderr 单行保留上限（字节）：**只留尾部**（超长行的末尾通常才是真正的
/// 错误信息；前面的进度条/base64 没有诊断价值）。
pub const MAX_STDERR_LINE: usize = 4000;

/// 关闭传输时给子进程的优雅退出窗口（秒）：关 stdin 后等它自己退。
const GRACEFUL_SHUTDOWN_SECS: u64 = 3;

/// 行长上限读侧：每行最多转发 `cap` 字节，超出部分丢弃（不缓冲、不分配）。
///
/// 丢弃而不是报错，是为了保住会话：服务器刷一条超长行后**仍能正常应答**，
/// 只是那条行本身被跳过。整条连接因此不会因为外部服务器的一次坏输出而断。
///
/// 两种情况例外——它们都意味着「某条请求永远等不到应答」，跳过只会让调用方
/// 干等到超时，所以改为读侧响亮失败，让错误立刻暴露：
/// - 被截断的行本身是 JSON-RPC 消息（响应/通知）；
/// - 被截断的行以噪声开头，但**丢弃区里出现了 JSON-RPC 消息的起始标记**——
///   服务器的非协议输出没有换行收尾，把随后的应答粘进了同一行，应答整体
///   落在被丢弃的尾部。
/// 其余噪声行（进度条/日志）维持跳过语义，会话不断。
pub struct LineCappedReader<R> {
    inner: R,
    cap: usize,
    /// 当前行已转发的字节数（不含换行符）
    line_used: usize,
    /// 当前行已超限：后续字节丢弃直到换行
    dropping: bool,
    /// 已处理、待转发的字节
    pending: Vec<u8>,
    /// 是否已报过「超长行」提示（每连接只报一次，免得被刷屏）
    reported: bool,
    /// 当前行的前缀字节（判定「这行是不是 JSON-RPC 消息」用）
    prefix: Vec<u8>,
    /// 待应答的消息已被行长闸毁掉 → 下一次读响亮失败，`Some` 即原因文案。
    /// 置位后不复位：错误交给 rmcp 时若读future 已被取消，下一次读还要能再报。
    fail_reason: Option<&'static str>,
    /// 丢弃区里「消息起始标记」已匹配到的字节数（流式匹配，不缓冲）
    dropped_match: usize,
    /// 读侧失败原因的可写槽（连接级共享）：读侧把 io 错误交给 rmcp 后，
    /// rmcp 只把失败折成 `TransportClosed`——**具体原因在这一层丢失**，
    /// 命令层看到的只剩「连接已断开」。把原因写进这个槽，命令层才能给
    /// 模型一条可行动的文案（「返回体太大，请缩小」而不是「服务器挂了」）。
    read_error: ReadErrorSlot,
}

/// 读侧失败原因槽：连接级共享（读侧写、命令层读）。
pub type ReadErrorSlot = std::sync::Arc<std::sync::Mutex<Option<String>>>;

/// 新建一个空的读侧失败原因槽（连接建立时创建一次）。
pub fn new_read_error_slot() -> ReadErrorSlot {
    std::sync::Arc::new(std::sync::Mutex::new(None))
}

/// 读侧失败原因：待应答的响应自身超过行长上限。
/// （写进槽 + 作为 io 错误文案，两处同一串）
pub const READ_ERROR_TRUNCATED_MESSAGE: &str =
    "MCP 服务器响应超过单行上限已被截断——请让该工具返回更小的结果";

/// 读侧失败原因：服务器的非协议输出没有换行收尾，把随后的响应粘进了同一行，
/// 整行超限后响应落在被丢弃的尾部。
pub const READ_ERROR_GLUED_MESSAGE: &str =
    "MCP 服务器的非协议输出与 JSON-RPC 响应粘在同一行（输出未以换行收尾），\
     响应被行长上限截掉——请让该服务器把日志写到 stderr，或以换行收尾";

/// JSON-RPC 消息的起始标记。主流序列化器都是紧排（`{"jsonrpc":"2.0",…`），
/// 所以这 10 个字节足以认出一条消息的开头；只用于**丢弃区**里找被截掉的响应。
const MESSAGE_START: &[u8] = br#"{"jsonrpc""#;

/// 标记的流式匹配（一次一字节、不缓冲）：`matched` 是截至上一个字节已匹配的
/// 标记前缀长度（必须小于标记长度），返回算上 `b` 之后的匹配长度；等于
/// `MESSAGE_START.len()` 即命中。
///
/// 失配只需回退到 0 或 1：标记里 `{` 只出现在首字节，所以任何长度 ≥ 2 的
/// 前缀都不可能同时是已读入内容的后缀。
fn message_start_advance(matched: usize, b: u8) -> usize {
    if b == MESSAGE_START[matched] {
        matched + 1
    } else if b == MESSAGE_START[0] {
        1
    } else {
        0
    }
}

impl<R> LineCappedReader<R> {
    /// 截断判定用的行前缀字节数：够装下 JSON-RPC 消息的 tag 字段
    const PREFIX_PROBE: usize = 64;

    pub fn new(inner: R, cap: usize, read_error: ReadErrorSlot) -> Self {
        Self {
            inner,
            cap,
            line_used: 0,
            dropping: false,
            pending: Vec::new(),
            reported: false,
            prefix: Vec::new(),
            fail_reason: None,
            dropped_match: 0,
            read_error,
        }
    }

    /// 读侧响亮失败：记下原因（首个原因优先）、清掉还没转发的半截行——残缺
    /// 的行交给 rmcp 也只会被当噪声跳过，不如直接失败。原因同时落进共享槽，
    /// 命令层据此给模型可行动的文案（rmcp 自己只会报「连接已断开」）。
    fn fail(&mut self, reason: &'static str) {
        self.pending.clear();
        if self.fail_reason.is_some() {
            return;
        }
        self.fail_reason = Some(reason);
        let mut slot = self.read_error.lock().unwrap_or_else(|e| e.into_inner());
        if slot.is_none() {
            *slot = Some(reason.to_string());
        }
    }

    /// 把刚读到的一块字节过一遍行长闸：超限部分丢弃，换行符照常转发。
    fn ingest(&mut self, bytes: &[u8]) {
        for &b in bytes {
            if b == b'\n' {
                // 诊断延到本行结束再打：粘行的判定要看到整行才知道（此刻只
                // 知道前缀像噪声，行尾可能藏着被截掉的响应）
                if self.dropping && !self.reported {
                    self.reported = true;
                    eprintln!(
                        "[mcp] 服务器输出超长行（>{} 字节）已截断——{}",
                        self.cap,
                        match self.fail_reason {
                            Some(READ_ERROR_GLUED_MESSAGE) => {
                                "该行的尾部有 JSON-RPC 消息（服务器输出未以换行收尾），读侧按失败处理"
                            }
                            Some(_) => "该行是等待应答消息，读侧按失败处理（请缩小返回体）",
                            None => "该行被跳过，后续消息照常处理",
                        }
                    );
                }
                self.pending.push(b);
                self.line_used = 0;
                self.dropping = false;
                self.prefix.clear();
                self.dropped_match = 0;
                continue;
            }
            if self.dropping {
                // 丢弃区里认响应的开头：噪声没以换行收尾时，随后的响应与它
                // 粘成同一行、整体落在被丢弃的尾部——不认的话这条请求永远
                // 等不到应答，只能干等满超时。只扫丢弃区：没被截的行里带
                // 前缀的 JSON 日志与「噪声粘响应」在字节上同形，扫进去会
                // 把今天能正常工作的服务器判死
                let matched = message_start_advance(self.dropped_match, b);
                if matched == MESSAGE_START.len() {
                    self.fail(READ_ERROR_GLUED_MESSAGE);
                    self.dropped_match = 0;
                } else {
                    self.dropped_match = matched;
                }
                continue;
            }
            if self.prefix.len() < Self::PREFIX_PROBE {
                self.prefix.push(b);
            }
            if self.line_used < self.cap {
                self.pending.push(b);
                self.line_used += 1;
            } else {
                self.dropping = true;
                // 截断的是 JSON-RPC 消息 → 对应请求永远等不到应答，只能等
                // 超时；改走失败路径让错误立刻暴露。噪声行维持跳过语义
                //（会话不断）。每行独立判 looks_like_jsonrpc——reported 只
                // 门控 eprintln 刷屏，不门控判定：先前截到一条噪声行把
                // reported 置位后，后续被截的待应答消息必须照常置失败，
                // 否则调用方干等到超时（恰是 c18c295d 要根治的「永远等不到
                // 应答」场景换了个马甲）
                if looks_like_jsonrpc(&self.prefix) {
                    self.fail(READ_ERROR_TRUNCATED_MESSAGE);
                }
            }
        }
    }
}

/// 行首是否为 JSON-RPC 消息（内部标签序列化后形如 `{"jsonrpc":"2.0",…`）。
/// 只看前缀：消息体多大与判定无关。
fn looks_like_jsonrpc(prefix: &[u8]) -> bool {
    let text = String::from_utf8_lossy(prefix);
    let trimmed = text.trim_start();
    trimmed.starts_with("{\"jsonrpc\"")
        || (trimmed.starts_with('{') && trimmed.contains("\"jsonrpc\""))
}

impl<R: AsyncRead + Unpin> AsyncRead for LineCappedReader<R> {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let me = self.get_mut();
        loop {
            if buf.remaining() == 0 {
                return Poll::Ready(Ok(()));
            }
            if !me.pending.is_empty() {
                let n = me.pending.len().min(buf.remaining());
                buf.put_slice(&me.pending[..n]);
                me.pending.drain(..n);
                return Poll::Ready(Ok(()));
            }
            // 待应答的消息被行长闸毁掉了：请求永远等不到应答，响亮失败
            if let Some(reason) = me.fail_reason {
                return Poll::Ready(Err(io::Error::new(io::ErrorKind::InvalidData, reason)));
            }
            let mut chunk = [0u8; 8192];
            let mut rb = ReadBuf::new(&mut chunk);
            match Pin::new(&mut me.inner).poll_read(cx, &mut rb) {
                Poll::Pending => return Poll::Pending,
                Poll::Ready(Err(e)) => return Poll::Ready(Err(e)),
                Poll::Ready(Ok(())) => {
                    let filled = rb.filled().len();
                    if filled == 0 {
                        // EOF：没有待转发字节 = 真的读完了
                        return Poll::Ready(Ok(()));
                    }
                    me.ingest(&chunk[..filled]);
                }
            }
        }
    }
}

/// stdio 子进程传输：读侧带行长上限 + 子进程生命周期托管。
pub struct CappedChildProcess {
    /// 子进程句柄（None = 已收尾）
    child: Option<Child>,
    inner: AsyncRwTransport<RoleClient, LineCappedReader<ChildStdout>, ChildStdin>,
}

impl CappedChildProcess {
    /// 用已 spawn 的子进程与其管道搭传输。`stdout` / `stdin` 必须来自
    /// `Stdio::piped()` 的子进程。`read_error` 是连接级共享的失败原因槽：
    /// 读侧把原因写进去，命令层据此给模型可行动的文案。
    pub fn new(
        child: Child,
        stdout: ChildStdout,
        stdin: ChildStdin,
        cap: usize,
        read_error: ReadErrorSlot,
    ) -> Self {
        let reader = LineCappedReader::new(stdout, cap, read_error);
        let inner = AsyncRwTransport::new_client(reader, stdin);
        Self {
            child: Some(child),
            inner,
        }
    }
}

impl Transport<RoleClient> for CappedChildProcess {
    type Error = io::Error;

    fn send(
        &mut self,
        item: TxJsonRpcMessage<RoleClient>,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send + 'static {
        self.inner.send(item)
    }

    fn receive(&mut self) -> impl Future<Output = Option<RxJsonRpcMessage<RoleClient>>> + Send {
        self.inner.receive()
    }

    async fn close(&mut self) -> Result<(), Self::Error> {
        // 拍快照要在关 stdin **之前**：组长一旦退出会从进程表消失（被回收后），
        // 整组杀的护栏（核启动标识）判不出「还是我们那个」，整组杀不发；
        // 而它的孙进程（npx → node 这类包装器拉起的真实服务器）此时已被
        // reparent 到 pid 1，按 ppid 链再也收集不到——事先采集的名单是
        // 唯一的补救依据。
        let snapshot = self.child.as_ref().and_then(|c| {
            let pid = c.id()?;
            (pid > 1).then(crate::bot::procs::take_snapshot)
        });
        // 先关 stdin：MCP 服务器看见 EOF 会自己退（rmcp 原实现同口径）
        self.inner.close().await?;
        if let Some(mut child) = self.child.take() {
            let pid = child.id();
            // 优雅窗：关 stdin 后等它自己退
            let exited = matches!(
                tokio::time::timeout(Duration::from_secs(GRACEFUL_SHUTDOWN_SECS), child.wait())
                    .await,
                Ok(Ok(_))
            );
            if !exited {
                // 没自己退：树杀（用事先拍到的快照逐个补杀孙进程）
                if let Some(pid) = pid {
                    let _ = tokio::task::spawn_blocking(move || {
                        crate::bot::procs::stop_tree_with_snapshot(
                            pid,
                            pid as i32,
                            snapshot,
                            |grace| crate::bot::procs::wait_pid_exit(pid, grace),
                        )
                    })
                    .await;
                }
                let _ = child.start_kill();
                let _ = child.wait().await;
            }
        }
        Ok(())
    }
}

/// 树杀兜底（异步收尾）：直接子进程死后，它拉起的真实服务器进程（npx → node）
/// 会被 reparent 继续跑、占端口——按组补杀孙进程。fire-and-forget 挪 blocking
/// 线程，与 manager 的正常回收路径 stop_stdio_tree 同一底层。
///
/// 快照在调用线程同步拍：拍与杀必须分开两拍——拍在组长还活着时（那时
/// 它和它的孙进程都还在进程表里），杀在后台做。放进同一个后台任务就
/// 等于把两拍又并回一起，组长可能先死，拍到的快照里已经没有它。
fn kill_descendants_async(pid: Option<u32>) {
    let Some(pid) = pid else {
        return;
    };
    if pid <= 1 {
        return;
    }
    let snapshot = crate::bot::procs::take_snapshot();
    let handle = tauri::async_runtime::spawn_blocking(move || {
        let _ =
            crate::bot::procs::stop_tree_with_snapshot(pid, pid as i32, Some(snapshot), |grace| {
                crate::bot::procs::wait_pid_exit(pid, grace)
            });
    });
    drop(handle); // fire-and-forget：收尾自管，JoinHandle 显式丢弃（不阻塞 Drop 上下文）
}

impl Drop for CappedChildProcess {
    fn drop(&mut self) {
        // 传输被丢弃（服务异常退出 / 槽位清理）时同步强杀，不留孤儿进程。
        // 用 start_kill（同步 SIGKILL）而不是 rmcp 的 tokio::spawn(kill)：
        // 后者在没有运行时的 Drop 里会 panic。
        if let Some(mut child) = self.child.take() {
            let pid = child.id();
            // 顺序：先拍快照（组长此刻还在），再杀组长，最后异步树杀。
            // 反过来就漏：组长被 SIGKILL 后随即被回收，它就从进程表消失，
            // 组杀护栏判不出「还是我们那个」，整组杀不发；孙进程此时已
            // reparent，按 ppid 链也收集不到——npx 死了 node 活着占端口
            // 的孤儿就是这么漏过去的。
            // 错误路径（握手超时 / 传输 drop）此前只杀直接子进程——包装器
            // 拉起的服务器进程成孤儿占端口；与 close 同款树杀兜底。
            // spawn_blocking 在运行时存活期（AppHandle 常驻）内总是可用。
            kill_descendants_async(pid);
            let _ = child.start_kill();
        }
    }
}

/// stderr 后台收割：按字节块读，**不整行分配**；每行只留尾部
/// [`MAX_STDERR_LINE`] 字节，进环形缓冲（满则挤掉最老的一行）。
pub async fn harvest_stderr<R: AsyncRead + Unpin>(
    stderr: R,
    ring: Arc<Mutex<VecDeque<String>>>,
    max_lines: usize,
) {
    let mut reader = stderr;
    let mut chunk = vec![0u8; 8192];
    // 行缓冲用双端队列：超限时丢最老的一个字节是 O(1)，
    // 用 Vec + drain 会让一条超长行退化成 O(n²)
    let mut line: VecDeque<u8> = VecDeque::new();
    let mut truncated = false;
    loop {
        let n = match reader.read(&mut chunk).await {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        for &b in &chunk[..n] {
            if b == b'\n' {
                push_line(&mut line, &ring, max_lines, truncated);
                line.clear();
                truncated = false;
            } else {
                line.push_back(b);
                if line.len() > MAX_STDERR_LINE {
                    line.pop_front();
                    truncated = true;
                }
            }
        }
    }
    // 进程退出时最后一行可能没有换行符
    if !line.is_empty() {
        push_line(&mut line, &ring, max_lines, truncated);
    }
}

/// 一行进环形缓冲（超限行加 '…' 前缀标明被截过）。
fn push_line(
    line: &mut VecDeque<u8>,
    ring: &Arc<Mutex<VecDeque<String>>>,
    max_lines: usize,
    truncated: bool,
) {
    let bytes = line.make_contiguous();
    let mut s = String::from_utf8_lossy(bytes).into_owned();
    if truncated {
        s.insert(0, '…');
    }
    let mut ring = ring.lock().unwrap_or_else(|e| e.into_inner());
    if ring.len() >= max_lines {
        ring.pop_front();
    }
    ring.push_back(s);
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::AsyncWriteExt;

    /// 一条不带换行的超长行：读侧只能转发 cap 字节，其余丢弃。
    /// 这就是「外部服务器一条长行撑爆宿主内存」被堵住的那一刀。
    #[tokio::test]
    async fn long_line_without_newline_is_truncated() {
        let data = vec![b'x'; 100_000];
        let mut reader = LineCappedReader::new(&data[..], 1024, new_read_error_slot());
        let mut out = Vec::new();
        reader.read_to_end(&mut out).await.unwrap();
        assert_eq!(out.len(), 1024, "超长行只能转发 cap 字节");
        assert!(out.iter().all(|&b| b == b'x'));
    }

    /// 正常行原样转发；超长行被截断后，后续行照常送达（会话不断）。
    #[tokio::test]
    async fn short_lines_survive_a_truncated_neighbour() {
        let mut data = Vec::new();
        data.extend_from_slice(b"{\"id\":1}\n");
        data.extend(vec![b'x'; 5000]);
        data.push(b'\n');
        data.extend_from_slice(b"{\"id\":2}\n");
        let mut reader = LineCappedReader::new(&data[..], 1024, new_read_error_slot());
        let mut out = Vec::new();
        reader.read_to_end(&mut out).await.unwrap();
        let text = String::from_utf8(out).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0], "{\"id\":1}");
        assert_eq!(lines[1].len(), 1024, "超长行截到 cap 字节");
        assert_eq!(lines[2], "{\"id\":2}");
    }

    /// stderr 侧：超长行只留尾部，且不整行分配（内存有界）。
    #[tokio::test]
    async fn stderr_keeps_only_the_tail_of_a_long_line() {
        let (mut w, r) = tokio::io::duplex(1024);
        let ring = Arc::new(Mutex::new(VecDeque::new()));
        let h = tokio::spawn(harvest_stderr(r, ring.clone(), 20));
        w.write_all(&vec![b'z'; 100_000]).await.unwrap();
        w.write_all(b"\n").await.unwrap();
        w.write_all(b"boom\n").await.unwrap();
        drop(w);
        h.await.unwrap();
        let ring = ring.lock().unwrap();
        assert_eq!(ring.len(), 2);
        assert!(ring[1].contains("boom"));
        assert!(ring[0].starts_with('…'), "截过的行要标出来");
        assert!(ring[0].ends_with('z'), "留的是尾部");
        assert!(
            ring[0].len() <= MAX_STDERR_LINE + 4,
            "行长度必须有界：{}",
            ring[0].len()
        );
    }

    /// 环形缓冲满了挤掉最老的一行。
    #[tokio::test]
    async fn stderr_ring_keeps_the_newest_lines() {
        let ring = Arc::new(Mutex::new(VecDeque::new()));
        for i in 0..5 {
            let mut line = VecDeque::new();
            line.extend(format!("line{i}").bytes());
            push_line(&mut line, &ring, 3, false);
        }
        let ring = ring.lock().unwrap();
        assert_eq!(ring.len(), 3);
        assert_eq!(ring.front().unwrap(), "line2");
        assert_eq!(ring.back().unwrap(), "line4");
    }

    /// 被截断的是 JSON-RPC 消息行（响应/通知）→ 读侧响亮失败。
    /// 跳过它等于对应请求永远等不到应答，调用方只能干等到超时。
    #[tokio::test]
    async fn truncated_jsonrpc_message_fails_fast() {
        let mut data = Vec::new();
        data.extend_from_slice(b"{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{\"content\":\"");
        data.extend(vec![b'x'; 5000]);
        data.push(b'\n');
        let mut reader = LineCappedReader::new(&data[..], 1024, new_read_error_slot());
        let mut out = Vec::new();
        let err = reader.read_to_end(&mut out).await.unwrap_err();
        assert!(
            err.to_string().contains("超过单行上限"),
            "截断响应行必须报出可读原因：{err}"
        );
    }

    /// 截断的是噪声行（服务器刷的进度/日志）→ 仍按原设计跳过，
    /// 会话不断、后续消息照常送达。
    #[tokio::test]
    async fn truncated_noise_line_is_still_skipped() {
        let mut data = Vec::new();
        data.extend_from_slice(b"{\"id\":1}\n");
        data.extend(vec![b'x'; 5000]);
        data.push(b'\n');
        data.extend_from_slice(b"{\"id\":2}\n");
        let mut reader = LineCappedReader::new(&data[..], 1024, new_read_error_slot());
        let mut out = Vec::new();
        reader.read_to_end(&mut out).await.unwrap();
        let text = String::from_utf8(out).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0], "{\"id\":1}");
        assert_eq!(lines[1].len(), 1024, "超长噪声行截到 cap 字节");
        assert_eq!(lines[2], "{\"id\":2}");
    }

    /// 截断的具体原因必须落进共享槽：rmcp 只把这次失败折成
    /// `TransportClosed`（不带原因），命令层要靠这个槽才能告诉模型
    /// 「返回体太大，请缩小」而不是笼统的「连接已断开」。
    #[tokio::test]
    async fn truncated_jsonrpc_records_the_reason_in_the_shared_slot() {
        let mut data = Vec::new();
        data.extend_from_slice(b"{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{\"content\":\"");
        data.extend(vec![b'x'; 5000]);
        data.push(b'\n');
        let slot = new_read_error_slot();
        let mut reader = LineCappedReader::new(&data[..], 1024, slot.clone());
        let mut out = Vec::new();
        let _ = reader.read_to_end(&mut out).await;
        let recorded = slot.lock().unwrap_or_else(|e| e.into_inner()).clone();
        assert_eq!(
            recorded.as_deref(),
            Some(READ_ERROR_TRUNCATED_MESSAGE),
            "截断原因必须写进共享槽（否则命令层只能给笼统的「连接已断开」）"
        );
    }

    /// 噪声行被跳过时**不得**写失败原因：跳过后会话不断，没有失败可言
    /// （原因槽留给真失败用）。
    #[tokio::test]
    async fn skipped_noise_line_records_no_failure_reason() {
        let mut data = Vec::new();
        data.extend(vec![b'x'; 5000]);
        data.push(b'\n');
        data.extend_from_slice(b"{\"id\":2}\n");
        let slot = new_read_error_slot();
        let mut reader = LineCappedReader::new(&data[..], 1024, slot.clone());
        let mut out = Vec::new();
        reader.read_to_end(&mut out).await.unwrap();
        let recorded = slot.lock().unwrap_or_else(|e| e.into_inner()).clone();
        assert!(
            recorded.is_none(),
            "噪声行只是被跳过，不是失败：不该写失败原因（recorded={recorded:?}）"
        );
    }

    /// 连续场景（V256 的防线）：先一条超长**噪声行**（置 reported），**再**一条
    /// 被截的 JSON-RPC 消息——后者必须照样快速失败，不能因为 reported 已置位
    /// 而被静默跳过（那会让调用方干等到超时：恰是「永远等不到应答」换了个
    /// 马甲）。reported 只门控 eprintln 刷屏，不门控判定。
    #[tokio::test]
    async fn truncated_jsonrpc_after_noise_line_still_fails_fast() {
        let mut data = Vec::new();
        // 噪声行：无换行的超长行（置 reported）
        data.extend(vec![b'n'; 5000]);
        data.push(b'\n');
        // 随后一条被截的 JSON-RPC 消息
        data.extend_from_slice(b"{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{\"content\":\"");
        data.extend(vec![b'x'; 5000]);
        data.push(b'\n');
        let mut reader = LineCappedReader::new(&data[..], 1024, new_read_error_slot());
        let mut out = Vec::new();
        let err = reader.read_to_end(&mut out).await.unwrap_err();
        assert!(
            err.to_string().contains("超过单行上限"),
            "噪声行之后的 JSON-RPC 截断仍须快速失败，不能干等超时：{err}"
        );
    }

    /// 噪声**不带换行**收尾时，随后的 JSON-RPC 应答与它粘成同一行：整行超过
    /// 上限后，应答整体落在被丢弃的尾部——rmcp 把截短的行当噪声跳过，这条
    /// 请求永远等不到应答，只能干等满超时。读侧必须在丢弃区里认出应答的
    /// 起始标记并快速失败。
    #[tokio::test]
    async fn reply_glued_to_unterminated_noise_fails_fast() {
        let mut data = Vec::new();
        data.extend(vec![b'x'; 5000]); // 噪声：没有换行
        data.extend_from_slice(b"{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{}}\n");
        let slot = new_read_error_slot();
        let mut reader = LineCappedReader::new(&data[..], 1024, slot.clone());
        let mut out = Vec::new();
        let err = reader.read_to_end(&mut out).await.unwrap_err();
        assert!(
            err.to_string().contains("同一行"),
            "粘行应答必须快速失败并说出真实原因：{err}"
        );
        assert_eq!(
            slot.lock().unwrap_or_else(|e| e.into_inner()).as_deref(),
            Some(READ_ERROR_GLUED_MESSAGE),
            "原因要落进共享槽（命令层据此给模型可行动文案）"
        );
    }

    /// 丢弃区里只有「长得像」的片段（缺右引号 / 大小写不同 / 缺左花括号 /
    /// 半截）时不得误判：这行仍按噪声跳过，后续行照常送达、原因槽保持空。
    #[tokio::test]
    async fn lookalike_fragments_in_dropped_noise_do_not_fail() {
        let mut data = Vec::new();
        data.extend(vec![b'x'; 1500]);
        data.extend_from_slice(
            br#" {"jsonrpc {"JSONRPC" "jsonrpc" {{"jsonrp {"jsonrpc x{"jsonrpc"#,
        );
        data.extend(vec![b'x'; 100]);
        data.push(b'\n');
        data.extend_from_slice(b"{\"id\":2}\n");
        let slot = new_read_error_slot();
        let mut reader = LineCappedReader::new(&data[..], 1024, slot.clone());
        let mut out = Vec::new();
        reader.read_to_end(&mut out).await.unwrap();
        let text = String::from_utf8(out).unwrap();
        assert!(
            text.lines().any(|l| l == "{\"id\":2}"),
            "像标记的片段不是响应开头，会话不该断：{text}"
        );
        assert!(
            slot.lock().unwrap_or_else(|e| e.into_inner()).is_none(),
            "没有响应被截掉，不该有失败原因"
        );
    }

    /// 标记骑在读块边界上（读侧一次最多取 8192 字节）且前面紧挨着另一个 `{`
    /// （匹配失配后要能从那个 `{` 重新起匹配）——两样叠加也必须认出来。
    #[tokio::test]
    async fn glued_marker_is_found_across_read_chunk_boundary() {
        let mut data = Vec::new();
        data.extend(vec![b'x'; 8189]);
        // 第二个 `{` 落在下标 8190、引号落在 8191（第一块的最后两字节），
        // 其余 8 个字节在下一块
        data.extend_from_slice(b"{{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{}}\n");
        let mut reader = LineCappedReader::new(&data[..], 1024, new_read_error_slot());
        let mut out = Vec::new();
        let err = reader.read_to_end(&mut out).await.unwrap_err();
        assert!(
            err.to_string().contains("同一行"),
            "跨读块边界的标记也必须命中：{err}"
        );
    }

    /// 流式匹配器与朴素子串搜索逐一对拍：失配回退写错会漏判或越界，
    /// 而漏判在这里的代价是「调用方干等满超时」。
    #[test]
    fn message_start_matcher_agrees_with_naive_search() {
        fn stream_hits(s: &[u8]) -> usize {
            let (mut matched, mut hits) = (0usize, 0usize);
            for &b in s {
                matched = message_start_advance(matched, b);
                if matched == MESSAGE_START.len() {
                    hits += 1;
                    matched = 0;
                }
            }
            hits
        }
        fn naive_hits(s: &[u8]) -> usize {
            s.windows(MESSAGE_START.len())
                .filter(|w| *w == MESSAGE_START)
                .count()
        }
        // 手工挑的边角：自重叠、嵌套半截、连续两次命中
        for s in [
            &b"{{\"jsonrpc\""[..],
            &b"{\"json{\"jsonrpc\""[..],
            &b"{\"jsonrpc"[..],
            &b"{\"jsonrp{\"jsonrpc\""[..],
            &b"{{{\":\"jsonrpc\""[..],
            &b"{\"jsonrpc\"{\"jsonrpc\""[..],
            &b"{\"jsonrpcc"[..],
            &b"\"\"{{\"jsonrpc\"\""[..],
            &b"{{{{{{{:"[..],
        ] {
            assert_eq!(
                stream_hits(s),
                naive_hits(s),
                "{:?}",
                String::from_utf8_lossy(s)
            );
        }
        // 短串全枚举（字母表取标记自身的字符 + 噪声字符）
        let alphabet: &[u8] = b"{\"jsonrpcx: \n";
        let mut buf = Vec::new();
        fn enumerate(
            alphabet: &[u8],
            depth: usize,
            buf: &mut Vec<u8>,
            check: &mut dyn FnMut(&[u8]),
        ) {
            if depth == 0 {
                check(buf);
                return;
            }
            for &c in alphabet {
                buf.push(c);
                enumerate(alphabet, depth - 1, buf, check);
                buf.pop();
            }
        }
        let mut checked = 0usize;
        enumerate(alphabet, 6, &mut buf, &mut |s| {
            assert_eq!(
                stream_hits(s),
                naive_hits(s),
                "{:?}",
                String::from_utf8_lossy(s)
            );
            checked += 1;
        });
        assert_eq!(
            checked,
            alphabet.len().pow(6),
            "短串应全枚举（字母表 {alphabet:?}）"
        );
        // 长串抽样：用「标记本身 + 它的各种前缀/半截 + 噪声碎片」按确定性
        // 步长拼装，专门制造自重叠、连续命中、命中后紧跟半截这类边角
        // （步长与片段数互质，覆盖面可复现）
        let pieces: &[&[u8]] = &[
            MESSAGE_START,
            b"{",
            b"{\"",
            b"{\"jsonrpc",
            b"jsonrpc\"",
            b"{{\"jsonrpc\"",
            b"\"jsonrpc\"",
            b"}",
            b"x",
            b" ",
            b"{{",
            b"\"\"",
        ];
        let mut long = Vec::new();
        let mut with_hit = 0usize;
        for i in 0..20_000usize {
            long.clear();
            let count = (i % 12) + 1;
            for k in 0..count {
                long.extend_from_slice(pieces[(i * 7 + k * 5) % pieces.len()]);
            }
            let (s, n) = (stream_hits(&long), naive_hits(&long));
            assert_eq!(s, n, "{:?}", String::from_utf8_lossy(&long));
            if n > 0 {
                with_hit += 1;
            }
        }
        assert!(
            with_hit > 1000,
            "抽样应真的大量命中（否则这条对拍没覆盖到命中路径）：{with_hit}"
        );
    }
}
