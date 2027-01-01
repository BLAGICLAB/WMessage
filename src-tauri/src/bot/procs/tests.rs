//! 进程树模块的纯函数测试。
//!
//! 这一层被受管服务层与 MCP stdio 连接共用，所以它的行为必须独立于上层
//! 登记表：快照解析、ppid 树收集、PID 复用识别、整组杀护栏。

use super::*;
use std::collections::HashSet;
// HashMap 只在 unix 专属的增量比对用例里用到（Windows 没有那套函数）
#[cfg(unix)]
use std::collections::HashMap;

fn snap(pid: u32, ppid: u32, st: &str) -> ProcSnapshot {
    ProcSnapshot {
        pid,
        ppid,
        starttime: st.to_string(),
        rss_bytes: 0,
        cpu_seconds: 0.0,
    }
}

/// 带资源数据的快照行（资源观测用）。
fn snap_rss(pid: u32, ppid: u32, st: &str, rss_bytes: u64, cpu_seconds: f64) -> ProcSnapshot {
    ProcSnapshot {
        pid,
        ppid,
        starttime: st.to_string(),
        rss_bytes,
        cpu_seconds,
    }
}

// ── 进程树收集 ──

#[test]
fn descendants_collects_multi_level_tree() {
    let s = vec![
        snap(100, 1, "t100"),
        snap(101, 100, "t101"),
        snap(102, 101, "t102"),
        snap(103, 102, "t103"),
        snap(200, 1, "t200"),
    ];
    let d = descendants(&s, 100);
    let pids: HashSet<u32> = d.keys().copied().collect();
    assert_eq!(pids, HashSet::from([101, 102, 103]));
    assert!(!pids.contains(&100), "root 自身不算后代");
    assert!(!pids.contains(&200), "无祖先关系的进程不进集合");
    assert_eq!(d.get(&103).map(String::as_str), Some("t103"));
}

#[test]
fn descendants_of_leaf_is_empty() {
    let s = vec![snap(100, 1, "t100"), snap(101, 100, "t101")];
    assert!(descendants(&s, 101).is_empty());
}

#[test]
fn descendants_tolerates_cycle() {
    // 坏数据：a 的父亲是 b，b 的父亲是 a。收集必须终止，不能死循环
    let s = vec![snap(10, 20, "t10"), snap(20, 10, "t20")];
    let d = descendants(&s, 10);
    assert_eq!(d.len(), 2);
}

#[test]
fn descendants_of_unknown_root_is_empty() {
    let s = vec![snap(100, 1, "t100")];
    assert!(descendants(&s, 999).is_empty());
}

#[test]
fn descendants_refuses_pid_zero_and_pid_one_as_tree_root() {
    // pid 0 是「调用方进程组」的哨兵，pid 1 是 init/launchd——
    // **全机进程都是 pid 1 的后代**。以它们为根，收到的就是「整台机器」。
    let s = vec![
        snap(1, 0, "t1"),
        snap(100, 1, "t100"),
        snap(101, 100, "t101"),
    ];
    assert!(descendants(&s, 0).is_empty(), "pid 0 不能当树根");
    assert!(descendants(&s, 1).is_empty(), "pid 1 不能当树根");
    // 正常根照常工作（别把闸修过头）
    assert_eq!(descendants(&s, 100).len(), 1);
}

/// pid 0 的停止不许牵连任何进程——**回归测试**。
///
/// 修复之前：`stop_tree(0, …)` 拿 pid 0 当树根，`descendants` 于是把
/// launchd 的整棵子树（= 机器上每个用户进程）当成「我们的后代」，
/// 随后逐个 SIGKILL——连测试进程自己一起死（表现为整片测试被 SIGKILL）。
#[cfg(unix)]
#[test]
fn stop_tree_with_pid_zero_kills_nothing() {
    // 哨兵：修复前会被这棵树误杀
    let mut sentinel = std::process::Command::new("sleep")
        .arg("30")
        .spawn()
        .expect("应能起哨兵进程");
    let sentinel_pid = sentinel.id();

    let Ok(tree) = stop_tree(0, 0, |_| false) else {
        eprintln!("[skip] 本平台没有停止手段");
        let _ = sentinel.kill();
        let _ = sentinel.wait();
        return;
    };
    assert_eq!(
        tree.method, "no_process",
        "pid 0 是占位条目，必须判为「没有进程可停」"
    );

    assert!(
        pid_exists(sentinel_pid),
        "pid 0 的停止不许牵连任何进程（修复前这里会把整台机器的用户进程杀掉）"
    );
    let _ = sentinel.kill();
    let _ = sentinel.wait();
}

// ── 增量比对与 PID 复用 ──

// 增量比对与整组杀护栏是 unix 信号阶梯的一部分——Windows 上没有这两套函数。
#[cfg(unix)]
/// 事先采集的后代在组长消失后仍要补杀：组长被回收 → 它从进程表消失，
/// 整组杀的护栏（核启动标识）判不出「还是我们那个」，整组杀不发；而孙进程
/// （npx 拉起的 node）此时已 reparent 到 pid 1，按 ppid 链再也收集不到——
/// 事先采集的名单是唯一的补救依据。
#[cfg(unix)]
#[test]
fn precollected_descendants_stay_killable_after_leader_is_gone() {
    let mut known: HashMap<u32, String> = HashMap::new();
    known.insert(200u32, "T-node".to_string());
    // 最终快照：组长（100）已被回收消失，孙进程还在
    let mut final_map: HashMap<u32, &str> = HashMap::new();
    final_map.insert(200u32, "T-node");
    let (to_kill, gone) = killable_now(&known, &final_map);
    assert_eq!(to_kill, vec![200], "事先采集的孙进程必须仍在补杀名单里");
    assert!(gone.is_empty(), "孙进程还在，不该被判 gone：{gone:?}");
}

/// pid 被复用（启动标识变了）→ 不杀：宁可漏杀也不误杀用户别的进程
#[cfg(unix)]
#[test]
fn reused_pid_is_never_killed() {
    let mut known: HashMap<u32, String> = HashMap::new();
    known.insert(200u32, "T-old".to_string());
    let mut final_map: HashMap<u32, &str> = HashMap::new();
    final_map.insert(200u32, "T-new");
    let (to_kill, gone) = killable_now(&known, &final_map);
    assert!(to_kill.is_empty(), "pid 复用后不得补杀：{to_kill:?}");
    assert_eq!(gone.len(), 1);
}

#[cfg(unix)]
#[test]
fn diff_reports_newly_appeared_descendants() {
    let prev: HashMap<u32, String> = HashMap::new();
    let cur: HashMap<u32, String> = HashMap::from([(101, "t101".to_string())]);
    let scan = diff_descendants(&prev, &cur);
    assert_eq!(scan.added.len(), 1);
    assert!(scan.reused.is_empty());
}

#[cfg(unix)]
#[test]
fn diff_flags_pid_reuse_instead_of_treating_it_as_new() {
    // 同一个 pid，启动标识变了 → 被复用 → 剔除不杀
    let prev: HashMap<u32, String> = HashMap::from([(101, "old".to_string())]);
    let cur: HashMap<u32, String> = HashMap::from([(101, "new".to_string())]);
    let scan = diff_descendants(&prev, &cur);
    assert!(scan.added.is_empty());
    assert_eq!(scan.reused.len(), 1);
    assert_eq!(scan.reused[0].0, 101);
}

#[cfg(unix)]
#[test]
fn diff_ignores_unchanged_process() {
    let prev: HashMap<u32, String> = HashMap::from([(101, "t101".to_string())]);
    let cur: HashMap<u32, String> = HashMap::from([(101, "t101".to_string())]);
    let scan = diff_descendants(&prev, &cur);
    assert!(scan.added.is_empty());
    assert!(scan.reused.is_empty());
}

// ── 快照解析 ──

#[test]
fn ps_lstart_parser_splits_pid_ppid_and_five_lstart_tokens() {
    // ps -o pid= -o ppid= -o lstart= -o rss= -o time= 的行：lstart 恒为 5 段
    let text = "  100     1 Wed Oct 21 18:15:00 2026  20480 00:01:30\n  101   100 Wed Oct 21 18:15:01 2026  10240 00:00:05\n";
    let s = parse_ps_rows(text);
    assert_eq!(s.len(), 2);
    assert_eq!(s[0].pid, 100);
    assert_eq!(s[0].ppid, 1);
    assert_eq!(s[0].starttime, "Wed Oct 21 18:15:00 2026");
    assert_eq!(s[1].ppid, 100);
    // rss 是 KB → 字节
    assert_eq!(s[0].rss_bytes, 20480 * 1024);
    // time 是累计 CPU 时间 → 秒
    assert!((s[0].cpu_seconds - 90.0).abs() < 0.01);
    assert!((s[1].cpu_seconds - 5.0).abs() < 0.01);
}

#[test]
fn ps_lstart_parser_skips_malformed_lines() {
    let text = "garbage\n  100     1 Wed Oct 21 18:15:00 2026  20480 00:01:30\n";
    let s = parse_ps_rows(text);
    assert_eq!(s.len(), 1);
    assert_eq!(s[0].pid, 100);
}

#[test]
fn ps_time_parser_handles_hms_ms_and_days() {
    assert!((parse_ps_time("00:01:30").unwrap() - 90.0).abs() < 0.01);
    assert!((parse_ps_time("01:30").unwrap() - 90.0).abs() < 0.01);
    assert!((parse_ps_time("1-00:00:00").unwrap() - 86400.0).abs() < 0.01);
    assert!((parse_ps_time("00:00:01.50").unwrap() - 1.5).abs() < 0.01);
    assert!(parse_ps_time("").is_none());
    assert!(parse_ps_time("abc").is_none());
}

#[test]
fn proc_stat_parser_handles_spaces_in_comm() {
    // comm 字段在括号里且可能含空格 → 必须从最后一个 ')' 之后切
    let stat = "3210 (my proc (x)) S 100 3210 3210 0 -1 4194304 100 0 0 0 \
                10 5 0 0 20 0 3 0 987654 12345678 4242 18446744073709551615 \
                1 1 0 0 0 0 0 0 0 0 0 0 0 0 0 17 0 0 0 0 0 0";
    let s = parse_proc_stat(3210, stat).expect("应能解析");
    assert_eq!(s.pid, 3210);
    assert_eq!(s.ppid, 100);
    assert_eq!(s.starttime, "987654");
    // utime=10 + stime=5 tick（100 tick = 1s）→ 0.15s
    assert!((s.cpu_seconds - 0.15).abs() < 0.001);
    // rss 以页计（页大小随平台：macOS arm64 是 16KB，Linux x64 是 4KB）
    assert_eq!(s.rss_bytes / page_size(), 4242);
}

// ── 资源采样 ──

#[test]
fn tree_sample_sums_whole_process_tree() {
    // 组长 100MB/1s + 子进程 50MB/2s + 孙子 25MB/3s
    let s = vec![
        snap_rss(100, 1, "t100", 100 * 1024 * 1024, 1.0),
        snap_rss(101, 100, "t101", 50 * 1024 * 1024, 2.0),
        snap_rss(102, 101, "t102", 25 * 1024 * 1024, 3.0),
        snap_rss(200, 1, "t200", 999 * 1024 * 1024, 9.0),
    ];
    let sample = tree_sample(&s, 100).expect("组长在快照里");
    assert_eq!(sample.rss_bytes, 175 * 1024 * 1024);
    assert!((sample.cpu_seconds - 6.0).abs() < 0.001);
    // 组长不在快照里 → 采不到
    assert!(tree_sample(&s, 999).is_none());
}

// ── 整组杀护栏 ──

// 整组杀护栏跟着 unix 信号阶梯走（Windows 没有「整组杀」这回事）。
#[cfg(unix)]
#[test]
fn group_kill_allowed_only_for_same_leader_process() {
    let mut map: HashMap<u32, &str> = HashMap::new();
    map.insert(100, "t100");
    // 启动标识一致 → 组长还是那个进程 → 允许整组杀
    assert!(group_kill_allowed(&map, 100, Some("t100")));
    // 启动标识变了 → pid 已被复用 → 不许整组杀
    assert!(!group_kill_allowed(&map, 100, Some("t-other")));
    // 组长已不在快照里（走了且被回收）→ 无法核验 → 不许整组杀
    assert!(!group_kill_allowed(&map, 100, None));
    assert!(!group_kill_allowed(&map, 999, Some("t100")));
}

#[cfg(unix)]
#[test]
fn send_signal_rejects_pid_zero() {
    // kill(0, sig) 的语义是"给调用方的整个进程组发信号"——发出去就是宿主自杀。
    // 登记表占位条目（spawn 还没成功）pid 就是 0，必须拒掉。
    assert!(!send_signal(0, libc::SIGINT));
    assert!(!send_signal(0, libc::SIGKILL));
    assert!(!signal_group(0, libc::SIGKILL));
}

// ── 监听 socket ──

/// `/proc/net/tcp` 的一行（表头 + 数据行）。
const PROC_NET_TCP: &str = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n   0: 00000000:1F90 00000000:0000 0A 00000000:00000000 00:00000000 00000000     0        0 26231 1 0000000000000000 100 0 0 10 0\n   1: 0100007F:1F91 00000000:0000 0A 00000000:00000000 00:00000000 00000000     0        0 26232 1 0000000000000000 100 0 0 10 0\n   2: 0100007F:1F92 0100007F:D431 01 00000000:00000000 00:00000000 00000000     0        0 26233 1 0000000000000000 100 0 0 10 0\n";

#[test]
fn parse_proc_net_reads_listening_sockets_only() {
    let rows = parse_proc_net(PROC_NET_TCP, SocketProtocol::Tcp);
    // 只有 LISTEN（0A）那两行；ESTABLISHED（01）不算监听
    assert_eq!(rows.len(), 2);
    let (inode, sock) = &rows[0];
    assert_eq!(*inode, 26231);
    assert_eq!(sock.protocol, SocketProtocol::Tcp);
    // 00000000 小端反序 → 0.0.0.0（通配 = 非 loopback，L1 的判据）
    assert_eq!(sock.address, "0.0.0.0");
    assert_eq!(sock.port, 8080);
    // 0100007F 小端反序 → 127.0.0.1
    assert_eq!(rows[1].1.address, "127.0.0.1");
    assert_eq!(rows[1].1.port, 8081);
}

#[test]
fn parse_proc_net_reads_ipv6_loopback() {
    // 内核按 __be32 打印，**每 4 字节组内是反的**（组间顺序不变）：
    // ::1 的地址字节是 15 个 0 + 1，最后一组打印成 "01000000"（不是 "00000001"）。
    // 同一机制的旁证：fe80:: 的第一组打印成 "000080FE"。
    let text = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n   0: 00000000000000000000000001000000:1F92 00000000000000000000000000000000:0000 0A 00000000:00000000 00:00000000 00000000     0        0 9 1 0000000000000000 100 0 0 10 0\n";
    let rows = parse_proc_net(text, SocketProtocol::Tcp);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].1.address, "::1");
    assert_eq!(rows[0].1.port, 8082);
}

#[test]
fn parse_proc_net_keeps_udp_bound_ports() {
    // UDP 没有 LISTEN 态：绑定即占用端口，st=07（UDP）也要收
    let text = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n   0: 00000000:14E9 00000000:0000 07 00000000:00000000 00:00000000 00000000     0        0 7 1 0000000000000000 100 0 0 10 0\n";
    let rows = parse_proc_net(text, SocketProtocol::Udp);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].1.protocol, SocketProtocol::Udp);
    assert_eq!(rows[0].1.address, "0.0.0.0");
    assert_eq!(rows[0].1.port, 5353);
}

#[test]
fn parse_proc_net_skips_malformed_lines() {
    let text =
        "not a socket table\n   0: broken\n   1: 00000000:ZZZZ 00000000:0000 0A 0 0 0 0 0 0\n";
    assert!(parse_proc_net(text, SocketProtocol::Tcp).is_empty());
}

#[test]
fn parse_lsof_line_splits_address_and_port() {
    let line = "ControlCe 616 renshi    9u  IPv4  0x379717086c3df0f      0t0  TCP *:7000 (LISTEN)";
    let (pid, sock) = parse_lsof_line(line, SocketProtocol::Tcp).expect("应解析出监听 socket");
    assert_eq!(pid, 616);
    // 通配地址要按 IPv4/IPv6 分开记——判 loopback 靠这个
    assert_eq!(sock.address, "0.0.0.0");
    assert_eq!(sock.port, 7000);
    assert_eq!(sock.protocol, SocketProtocol::Tcp);
}

#[test]
fn parse_lsof_line_keeps_ipv6_wildcard_distinct() {
    let line = "ControlCe 616 renshi   10u  IPv6 0x24ea8df863a2157b      0t0  TCP *:7000 (LISTEN)";
    let (_, sock) = parse_lsof_line(line, SocketProtocol::Tcp).expect("应解析出监听 socket");
    assert_eq!(sock.address, "::");
    assert_eq!(sock.port, 7000);
}

#[test]
fn parse_lsof_line_reads_loopback_addresses() {
    let (pid, v4) = parse_lsof_line(
        "node 900 me 20u IPv4 0x1 0t0 TCP 127.0.0.1:5231 (LISTEN)",
        SocketProtocol::Tcp,
    )
    .expect("应解析出监听 socket");
    assert_eq!(pid, 900);
    assert_eq!(v4.address, "127.0.0.1");
    assert_eq!(v4.port, 5231);

    let (_, v6) = parse_lsof_line(
        "node 900 me 21u IPv6 0x2 0t0 TCP [::1]:5231 (LISTEN)",
        SocketProtocol::Tcp,
    )
    .expect("应解析出监听 socket");
    assert_eq!(v6.address, "::1");
    assert_eq!(v6.port, 5231);
}

#[test]
fn parse_lsof_line_reads_udp() {
    let (_, sock) = parse_lsof_line(
        "node 900 me 22u IPv4 0x3 0t0 UDP *:5353",
        SocketProtocol::Udp,
    )
    .expect("应解析出 UDP socket");
    assert_eq!(sock.protocol, SocketProtocol::Udp);
    assert_eq!(sock.address, "0.0.0.0");
    assert_eq!(sock.port, 5353);
}

#[test]
fn parse_lsof_line_ignores_non_network_and_mismatched_proto() {
    assert!(parse_lsof_line("node 900 me cwd DIR 0x1 0t0 /tmp", SocketProtocol::Tcp).is_none());
    // 协议对不上（这条是 UDP 行，按 TCP 问）→ 不认
    assert!(parse_lsof_line(
        "node 900 me 22u IPv4 0x3 0t0 UDP *:5353",
        SocketProtocol::Tcp
    )
    .is_none());
}

/// 真子进程：起一个绑在 127.0.0.1 的 TCP 监听，验平台路径能采到。
///
/// 这是**平台级**验证——解析函数的单测锁不住「lsof / /proc 能不能真读到」，
/// 平台路径错了一直要到 P2-③ 挂闸时才发现就晚了。
#[cfg(unix)]
#[test]
fn listening_sockets_finds_a_real_child_listener() {
    use std::io::{BufRead, BufReader};
    use std::process::{Command, Stdio};

    let probe = Command::new("python3")
        .arg("-c")
        .arg(
            "import socket,time\n\
             s=socket.socket()\n\
             s.bind(('127.0.0.1',0))\n\
             s.listen(8)\n\
             print(s.getsockname()[1],flush=True)\n\
             time.sleep(30)\n",
        )
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn();
    let Ok(mut child) = probe else {
        eprintln!("[skip] 无 python3，跳过监听 socket 集成测试");
        return;
    };
    let pid = child.id();
    let mut line = String::new();
    if let Some(out) = child.stdout.take() {
        let _ = BufReader::new(out).read_line(&mut line);
    }
    let Ok(port) = line.trim().parse::<u16>() else {
        let _ = child.kill();
        let _ = child.wait();
        eprintln!("[skip] 子进程没报出端口（{line:?}），跳过");
        return;
    };

    // 采到为止（子进程刚起来时 lsof 可能还没看到）
    let mut found = false;
    for _ in 0..40 {
        let socks = listening_sockets(&[pid]);
        let mine = socks.by_pid.get(&pid).cloned().unwrap_or_default();
        if mine
            .iter()
            .any(|s| s.port == port && s.address == "127.0.0.1")
        {
            found = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    let socks = listening_sockets(&[pid]);
    let _ = child.kill();
    let _ = child.wait();

    assert!(
        found,
        "应采到子进程的监听 socket 127.0.0.1:{port}，实际采到 {socks:?}"
    );
    // 采样必须**成功**：这台机器上 lsof / /proc 能读到，才说明 complete=true。
    // 采不到（complete=false）时判定层会当「没判」——采到 socket 却报采失败，
    // 同样是错的。
    assert!(
        socks.complete,
        "这台机器能采到监听 socket，采样状态不应是失败：{socks:?}"
    );
}

/// 没有任何 pid 时不做事（登记表的占位条目 pid 就是 0）。
#[test]
fn listening_sockets_of_empty_input_is_empty() {
    assert!(listening_sockets(&[]).by_pid.is_empty());
    assert!(listening_sockets(&[0]).by_pid.is_empty());
}

/// 组长 + 后代的 pid 列表（树口径）。
#[test]
fn tree_pids_covers_root_and_descendants() {
    let s = vec![
        snap(100, 1, "t100"),
        snap(101, 100, "t101"),
        snap(102, 101, "t102"),
        snap(200, 1, "t200"),
    ];
    let mut pids = tree_pids(&s, 100);
    pids.sort_unstable();
    assert_eq!(pids, vec![100, 101, 102]);
}

#[test]
fn parse_lsof_line_survives_a_process_named_like_the_protocol() {
    // 进程名撞上 "TCP"：命令列不能被当成协议列（位置假设会错行）
    let line = "TCP 900 me 20u IPv4 0x1 0t0 TCP 127.0.0.1:5231 (LISTEN)";
    let (pid, sock) = parse_lsof_line(line, SocketProtocol::Tcp).expect("应解析出监听 socket");
    assert_eq!(pid, 900);
    assert_eq!(sock.address, "127.0.0.1");
    assert_eq!(sock.port, 5231);
}

/// lsof 跑通但**没有匹配项**时，stdout 为空、stderr 也为空——那是「采空但采成功」，
/// 不是「采集失败」。
///
/// 旧实现把「stdout 为空」当失败（空 = 采集器不可用），于是采集器一失灵，
/// 采样结果就被折叠成「没人监听」，L1 闸静默失效。空与失败必须分开。
#[cfg(target_os = "macos")]
#[test]
fn lsof_empty_output_means_no_match_not_failure() {
    // 一个不存在的 pid：lsof 跑得起来、没有任何匹配项
    let out = run_lsof("999999", &["-iTCP", "-sTCP:LISTEN"]);
    assert!(
        out.is_some(),
        "lsof 跑通了（只是没匹配项）应返 Some，不是 None"
    );
    assert!(out.unwrap().is_empty(), "没有匹配项时 stdout 应为空");
}

/// 递归收集目录下的 .rs 文件。
fn collect_rs(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            collect_rs(&p, out);
        } else if p.extension().and_then(|s| s.to_str()) == Some("rs") {
            out.push(p);
        }
    }
}

/// Windows 上 GUI 宿主拉起「控制台程序」会闪一个控制台窗口——用户桌面黑框，还抢焦点。
///
/// 真实漏过一次：Windows 截屏（`bot_desktop.rs`）拉 powershell 抓屏时没带
/// `CREATE_NO_WINDOW`，而 UI 自动化是「每个动作前后各一张」→ **一次操作闪两个黑框**。
///
/// 本用例防的是**类**而不是那一个点：凡是**生产代码**里构造控制台程序的源码文件，
/// 都必须有静默处理（`bot::procs::silent_cmd` 或 `creation_flags`）。
/// 口径按**文件**而不是按函数——标志位常在构造点之外才补上（`services.rs` 的
/// `build_command` 只造命令、标志在起进程前才加），按函数切会误判。
#[test]
fn files_spawning_console_programs_have_a_silent_path() {
    const CONSOLE_PROGRAMS: &[&str] = &[
        "powershell",
        "cmd",
        "taskkill",
        "ps",
        "lsof",
        "npx",
        "bunx",
        "uvx",
        "pipx",
        "node",
        "deno",
        "python",
        "python3",
        "docker",
        "podman",
    ];
    let src_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    collect_rs(&src_root, &mut files);
    assert!(!files.is_empty(), "应扫到 src-tauri/src 下的源码文件");

    // 测试专用文件（`#[cfg(test)] mod X;` 声明出来的子模块文件）整份是测试
    // 代码，自己拉进程不算生产路径。判据是模块声明而不是文件名或代码位置：
    // `bot/mcp/manager/e2e_stdio.rs` 是测试专用但名字里没有 "test"，
    // 而「首个 #[cfg(test)] 之前的部分」那种位置启发式会把「测试块在前、
    // 生产代码在后」的文件整段漏掉。
    let test_only = crate::bot::test_files::test_only_files(&src_root);

    for f in files {
        let rel = f
            .strip_prefix(&src_root)
            .unwrap_or(&f)
            .to_string_lossy()
            .replace('\\', "/");
        if test_only.contains(&rel) {
            continue;
        }
        let text = std::fs::read_to_string(&f).unwrap_or_default();
        // 只看生产代码：剔除全部 #[cfg(test)] 块
        let prod = crate::bot::test_files::prod_slice(&text);
        let spawns_console = CONSOLE_PROGRAMS
            .iter()
            .any(|p| prod.contains(&format!("Command::new(\"{p}\")")));
        if !spawns_console {
            continue;
        }
        assert!(
            prod.contains("silent_cmd") || prod.contains("creation_flags"),
            "{} 在生产代码里拉起控制台程序却没有静默标志：Windows 上会闪控制台窗口 \
             （用 bot::procs::silent_cmd 或 bot::procs::CREATE_NO_WINDOW）",
            f.display()
        );
    }
}

/// 采集失败与「采空」必须分开：lsof **起不来**（exec 不了）时，采样要报
/// `complete=false`——判定层据此判「没判」。把它折叠成「采空但采成功」
/// 就是旧行为（采集器一坏，端口闸判成了没事）。
///
/// 怎么造「lsof 起不来」：本机 lsof 可用时本用例**跳过**（跳过条件判的是
/// **环境**而不是采样结果——用结果判该不该跑会把失败藏进 skip 里）；
/// 要真跑它，用 `bash scripts/sandbox-lsof-test.sh`：沙箱只对这个进程掐掉
/// lsof 的 exec，不改系统文件、不用 sudo。
#[cfg(target_os = "macos")]
#[test]
fn listening_sample_reports_failure_when_lsof_cannot_run() {
    use std::process::Command;
    let runnable = ["lsof", "/usr/sbin/lsof"]
        .iter()
        .any(|bin| Command::new(bin).arg("-v").output().is_ok());
    if runnable {
        eprintln!(
            "[skip] 本机 lsof 可用，造不出「采集失败」；跑 bash scripts/sandbox-lsof-test.sh"
        );
        return;
    }
    // lsof exec 不了 → 采样必须报失败
    let sample = listening_sockets(&[std::process::id()]);
    assert!(
        !sample.complete,
        "lsof exec 不了 → 采样必须报 complete=false（不能折叠成「采空但采成功」）：{sample:?}"
    );
    assert!(
        sample.by_pid.is_empty(),
        "采不到时不该编出 socket 归属：{:?}",
        sample.by_pid
    );
}

/// 白名单判据本身：判据是变量**名字**，所以钉的是名字面量——解释器地基放行，
/// 用户 shell 里的密钥、代理与解释器注入类变量一律不带。
#[test]
fn child_env_allowlist_keeps_essentials_and_drops_secrets() {
    for ok in [
        "PATH", "HOME", "TMPDIR", "TEMP", "TMP", "LANG", "LC_ALL", "LC_CTYPE", "LANGUAGE",
    ] {
        assert!(child_env_allowed(ok), "{ok} 是解释器地基，必须放行");
    }
    for bad in [
        "AWS_SECRET_ACCESS_KEY",
        "ANTHROPIC_API_KEY",
        "OPENAI_API_KEY",
        "GITHUB_TOKEN",
        "DATABASE_URL",
        "HTTP_PROXY",
        "HTTPS_PROXY",
        "NODE_OPTIONS",
        "PYTHONPATH",
    ] {
        assert!(!child_env_allowed(bad), "{bad} 不得进子进程可见范围");
    }
}

/// 应用侧：裁剪后命令上显式设的变量恰是「父环境 ∩ 白名单」。断言必须带
/// 「PATH 在」这一条——只断言「没有白名单外变量」的话，裁剪调用被整段删掉会表现为
/// 空集而照样通过。
///
/// `env_clear()` 这一半在这里**不可见**（`get_envs()` 只报显式设过的项），它由
/// `bot/services/tests/integration.rs` 的真进程用例钉住。
#[test]
fn apply_child_env_allowlist_sets_exactly_the_whitelisted_parent_vars() {
    use std::process::Command;
    let mut cmd = Command::new("true");
    apply_child_env_allowlist(&mut cmd);
    let got: std::collections::BTreeSet<String> = cmd
        .get_envs()
        .filter_map(|(k, v)| v.map(|_| k.to_string_lossy().into_owned()))
        .collect();
    let expected: std::collections::BTreeSet<String> = std::env::vars_os()
        .filter_map(|(k, _)| k.to_str().map(str::to_string))
        .filter(|k| child_env_allowed(k))
        .collect();
    assert!(got.contains("PATH"), "白名单变量必须回填：{got:?}");
    assert_eq!(got, expected, "显式设的变量必须恰是父环境 ∩ 白名单");
}
