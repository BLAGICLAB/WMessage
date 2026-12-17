//! 守卫：MCP 机密读写不得发生在主线程。
//!
//! 背景：macOS 钥匙串操作会弹授权框（重建二进制后签名变化 → ACL 失效），
//! 而 SecKeychain* 是同步阻塞调用——主线程上等弹窗 = run loop 停住，
//! WebKit 连首帧都提交不了（实测：DOM 有内容、画面全白、0% CPU、零错误面、
//! 无任何提示）。
//!
//! 判据（结构性，不靠字面量）：
//! - 找出每个「碰机密」的调用点（机密后端 / 迁移入口 / 令牌存取 / 读盘水合）；
//! - 该调用点所在函数必须能**证明**自己跑在 blocking 线程上：要么调用点
//!   字面上落在某个 `spawn_blocking(...)` 的实参区间内，要么它的调用者
//!   把它放进 `spawn_blocking(...)` 的实参区间内（逐层上溯）；
//! - 证明不了 = 判红。
//!
//! 不按「命令是 async」放行：async 只保证不在主线程，但照样占住 tokio
//! 工作线程等授权弹窗；blocking 才是「弹窗照弹、界面不冻」的完整口径
//! （与 `bot_get_config` 的既有守卫同款）。
//!
//! 判据只扫生产段（`#[cfg(test)]` 之后不算）——测试自己会调机密后端，
//! 扫进去等于自己判自己红。

use std::collections::HashSet;

/// 直接（或经跨文件入口）碰系统凭据存储的调用点。
///
/// - `store/read/purge_server_secrets`：MCP 机密后端
/// - `migrate_mcp_server_secrets_locked`：明文 → 凭据存储的迁移入口
/// - `load_config`：读盘时水合机密（内部会读钥匙串）
/// - `raw_read/raw_write/raw_delete`：OAuth 令牌存取
const SECRET_APIS: &[&str] = &[
    "store_server_secrets",
    "read_server_secrets",
    "purge_server_secrets",
    "migrate_mcp_server_secrets_locked",
    "load_config",
    "raw_read",
    "raw_write",
    "raw_delete",
];

// ── 源码扫描小工具 ───────────────────────────────────────────────────

/// 去掉注释与字符串字面量（保留字符位置不变），避免文案里的词干扰结构判据。
fn code_only(src: &str) -> String {
    let chars: Vec<char> = src.chars().collect();
    let mut out = String::with_capacity(src.len());
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            '/' if chars.get(i + 1) == Some(&'/') => {
                while i < chars.len() && chars[i] != '\n' {
                    i += 1;
                }
            }
            '/' if chars.get(i + 1) == Some(&'*') => {
                i += 2;
                while i + 1 < chars.len() && !(chars[i] == '*' && chars[i + 1] == '/') {
                    i += 1;
                }
                i = (i + 2).min(chars.len());
            }
            '"' => {
                i += 1;
                while i < chars.len() {
                    if chars[i] == '\\' {
                        i += 2;
                        continue;
                    }
                    if chars[i] == '"' {
                        i += 1;
                        break;
                    }
                    i += 1;
                }
                out.push('"');
            }
            '\'' => {
                // 字符字面量 'x' / '\n' 跳过；生命周期 'a 不算（后面没引号收尾）
                let is_char = chars.get(i + 1) == Some(&'\\')
                    || (chars.get(i + 2) == Some(&'\'')
                        && chars.get(i + 1).is_some_and(|c| *c != '\''));
                if is_char {
                    i += 1;
                    while i < chars.len() {
                        if chars[i] == '\\' {
                            i += 2;
                            continue;
                        }
                        if chars[i] == '\'' {
                            i += 1;
                            break;
                        }
                        i += 1;
                    }
                    out.push('\'');
                } else {
                    out.push('\'');
                    i += 1;
                }
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    out
}

/// 配对括号：src[open] 是 '(' → 返回配对 ')' 的下标
fn match_paren(src: &str, open: usize) -> Option<usize> {
    let bytes = src.as_bytes();
    let mut depth = 0i32;
    for (i, &c) in bytes[open..].iter().enumerate() {
        match c {
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(open + i);
                }
            }
            _ => {}
        }
    }
    None
}

/// 配对花括号：src[open] 是 '{' → 返回配对 '}' 的下标
fn match_brace(src: &str, open: usize) -> Option<usize> {
    let bytes = src.as_bytes();
    let mut depth = 0i32;
    for (i, &c) in bytes[open..].iter().enumerate() {
        match c {
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(open + i);
                }
            }
            _ => {}
        }
    }
    None
}

/// 函数表条目
struct FnInfo {
    name: String,
    /// `async fn` = true（异步命令体不在主线程上跑）
    is_async: bool,
    /// 是否 tauri 命令（`#[tauri::command]` 紧邻其前）
    is_command: bool,
    /// 函数体起点（含 '{'）在扫描文本中的绝对下标
    body_start: usize,
    /// 函数体终点（含 '}'）在扫描文本中的绝对下标
    body_end: usize,
}

/// 扫描源码里的函数定义。
fn parse_fns(src: &str) -> Vec<FnInfo> {
    let mut out = Vec::new();
    let bytes = src.as_bytes();
    let mut i = 0;
    // 上一函数体结束处——用来判断 `#[tauri::command]` 是不是本函数的属性
    let mut prev_end = 0usize;
    while let Some(rel) = src[i..].find("fn ") {
        let at = i + rel;
        let name_start = at + 3;
        let name: String = src[name_start..]
            .chars()
            .take_while(|c| c.is_alphanumeric() || *c == '_')
            .collect();
        let boundary_ok =
            at == 0 || !(bytes[at - 1].is_ascii_alphanumeric() || bytes[at - 1] == b'_');
        if !boundary_ok || name.is_empty() || name.starts_with(|c: char| c.is_ascii_digit()) {
            i = at + 3;
            continue;
        }
        // 函数体起点：签名后第一个 '{'
        let Some(rel_brace) = src[name_start..].find('{') else {
            i = at + 3;
            continue;
        };
        let body_start = name_start + rel_brace;
        let Some(body_end) = match_brace(src, body_start) else {
            i = at + 3;
            continue;
        };
        let head = src[..at].trim_end();
        let is_command = src[prev_end..at].contains("#[tauri::command]");
        out.push(FnInfo {
            name,
            is_async: head.ends_with("async"),
            is_command,
            body_start,
            body_end,
        });
        prev_end = body_end + 1;
        i = body_end + 1;
    }
    out
}

/// 函数体内 `spawn_blocking(...)` 的实参区间（绝对下标，半开区间）
fn spawn_blocking_ranges(src: &str, f: &FnInfo) -> Vec<(usize, usize)> {
    let body = &src[f.body_start..=f.body_end];
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(rel) = body[i..].find("spawn_blocking(") {
        let at = i + rel;
        let open = f.body_start + at + "spawn_blocking".len();
        if let Some(close) = match_paren(src, open) {
            out.push((open + 1, close));
        }
        i = at + "spawn_blocking(".len();
    }
    out
}

/// 函数体内调用 `callee(` 的绝对下标
fn call_positions(src: &str, f: &FnInfo, callee: &str) -> Vec<usize> {
    let body = &src[f.body_start..=f.body_end];
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(rel) = body[i..].find(callee) {
        let at = i + rel;
        let after = at + callee.len();
        let is_call = body[after..].starts_with('(');
        let boundary_ok = at == 0 || {
            let b = body.as_bytes()[at - 1];
            !(b.is_ascii_alphanumeric() || b == b'_')
        };
        if is_call && boundary_ok {
            out.push(f.body_start + at);
        }
        i = after;
    }
    out
}

// ── 判定 ────────────────────────────────────────────────────────────

/// 调用图邻接表：调用者下标 → [(被调者下标, 调用点绝对下标)]
type Adjacency = Vec<Vec<(usize, usize)>>;

fn build_adjacency(src: &str, fns: &[FnInfo]) -> Adjacency {
    let mut adj: Adjacency = vec![Vec::new(); fns.len()];
    for (idx, f) in fns.iter().enumerate() {
        for (oidx, other) in fns.iter().enumerate() {
            if other.name == f.name {
                continue;
            }
            for pos in call_positions(src, f, &other.name) {
                adj[idx].push((oidx, pos));
            }
        }
    }
    adj
}

/// 路径敏感遍历：从每个 tauri 命令出发，路径上必须有一跳是「调用点字面上
/// 落在某个 `spawn_blocking(...)` 的实参区间内」——那一跳之后的调用全部跑在
/// blocking 线程上；一条跳都没有的路径 = 机密调用可能发生在主线程。
///
/// 路径敏感是必须的：「这个函数被别处 offload 过」不等于「这条路径也被
/// offload 过」——少一条跳，某个命令就退回主线程了。
fn unproven_secret_calls(src: &str, label: &str) -> Vec<String> {
    let code = code_only(src);
    let prod = code
        .split_once("#[cfg(test)]")
        .map(|(a, _)| a)
        .unwrap_or(&code);
    let fns = parse_fns(prod);
    let adj = build_adjacency(prod, &fns);
    let mut bad = Vec::new();
    for (cmd_idx, cmd) in fns.iter().enumerate() {
        if !cmd.is_command {
            continue;
        }
        // 状态：(函数下标, 路径上是否已有 offload 跳)
        let mut stack: Vec<(usize, bool)> = vec![(cmd_idx, false)];
        let mut seen: HashSet<(usize, bool)> = HashSet::new();
        while let Some((idx, off)) = stack.pop() {
            if !seen.insert((idx, off)) {
                continue;
            }
            let f = &fns[idx];
            let ranges = spawn_blocking_ranges(prod, f);
            for api in SECRET_APIS {
                for pos in call_positions(prod, f, api) {
                    let inside = ranges.iter().any(|(a, b)| pos >= *a && pos <= *b);
                    if !(off || inside) {
                        bad.push(format!(
                            "{label}: 命令 {} 走到 {} 里的 {api}(...) 时无法证明离开主线程",
                            cmd.name, f.name
                        ));
                    }
                }
            }
            for (callee_idx, pos) in &adj[idx] {
                let hop = off || ranges.iter().any(|(a, b)| *pos >= *a && *pos <= *b);
                stack.push((*callee_idx, hop));
            }
        }
    }
    bad
}

/// 同步 tauri 命令（= 主线程执行）可达的函数里有没有碰机密的。
///
/// 命令层一律走「async 命令 + blocking 内核」，所以同步命令连「绕一圈
/// spawn_blocking」都不接受——口径单一，审计时不必逐条推敲线程归属。
fn sync_command_reaches_secret(src: &str, fns: &[FnInfo], adj: &Adjacency) -> Vec<String> {
    let mut bad = Vec::new();
    for (cmd_idx, cmd) in fns.iter().enumerate() {
        if !cmd.is_command || cmd.is_async {
            continue;
        }
        let mut seen: HashSet<usize> = HashSet::new();
        let mut stack = vec![cmd_idx];
        while let Some(cur) = stack.pop() {
            if !seen.insert(cur) {
                continue;
            }
            let cur_fn = &fns[cur];
            for api in SECRET_APIS {
                if !call_positions(src, cur_fn, api).is_empty() {
                    bad.push(format!(
                        "同步命令 {} 直接碰到机密后端 {api}(...)——主线程上等钥匙串授权弹窗 = 界面冻住",
                        cmd.name
                    ));
                }
            }
            for (callee_idx, _) in &adj[cur] {
                stack.push(*callee_idx);
            }
        }
    }
    bad
}

// ── 用例 ────────────────────────────────────────────────────────────

#[test]
fn mcp_command_layer_never_touches_keychain_from_the_main_thread() {
    let mut bad = unproven_secret_calls(include_str!("../commands.rs"), "mcp/commands.rs");
    bad.extend(unproven_secret_calls(
        include_str!("../oauth.rs"),
        "mcp/oauth.rs",
    ));
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn mcp_sync_commands_never_reach_the_keychain() {
    for (label, src) in [
        ("mcp/commands.rs", include_str!("../commands.rs")),
        ("mcp/oauth.rs", include_str!("../oauth.rs")),
    ] {
        let code = code_only(src);
        let prod = code
            .split_once("#[cfg(test)]")
            .map(|(a, _)| a)
            .unwrap_or(&code);
        let fns = parse_fns(prod);
        let adj = build_adjacency(prod, &fns);
        let bad = sync_command_reaches_secret(prod, &fns, &adj);
        assert!(bad.is_empty(), "{label}\n{}", bad.join("\n"));
    }
}

#[test]
fn startup_mcp_materialize_runs_off_the_main_thread() {
    let code = code_only(include_str!("../../../startup/background.rs"));
    let at = code
        .find("bot::mcp::builtin::materialize_at_startup")
        .expect("启动期应补写内置 MCP 条目");
    let head = &code[..at];
    let sb = head
        .rfind("spawn_blocking")
        .expect("启动期补写必须走 spawn_blocking（主线程上等钥匙串授权弹窗 = 启动白屏）");
    let between = &code[sb..at];
    assert!(
        !between.contains('}'),
        "内置 MCP 补写必须整段在 spawn_blocking 闭包里（闭包外 = 主线程）：{between}"
    );
}
