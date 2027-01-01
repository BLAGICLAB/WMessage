use super::catalog::{build_mounted_tools, classify_mutating, registry, MAX_TOTAL_MOUNTED_TOOLS};
use super::*;
use rmcp::model::Tool;
use serde_json::json;

/// 配置严格读取探针三态：坏文件响亮 Err（不得伪装成「服务器已删除」）、
/// 无文件/空文件当无配置（首次安装语义）、好文件解出服务器列表。
/// 这是 M261 判据 2 的防线（实机抓到过伪装形态）。
#[test]
fn load_mcp_servers_strict_three_states() {
    let dir = tempfile::tempdir().unwrap();
    // 坏文件 → Err（响亮）
    let bad = dir.path().join("cfg.json");
    std::fs::write(&bad, "{ broken").unwrap();
    let err = load_mcp_servers_strict(bad).unwrap_err();
    assert!(
        err.contains("配置解析失败"),
        "坏文件必须报配置读取失败而不是当空：{err}"
    );
    // 无文件 → Ok 空（首次安装）
    assert!(
        load_mcp_servers_strict(dir.path().join("missing.json"))
            .unwrap()
            .is_empty(),
        "无文件 = 无配置（首次安装语义）"
    );
    // 好文件（带一台服务器）→ 解出列表
    let good = dir.path().join("good.json");
    std::fs::write(
        &good,
        r#"{"schemaVersion":2,"mcpServers":[{"id":"s1","name":"fs","transport":"stdio","enabled":true}]}"#,
    )
    .unwrap();
    let servers = load_mcp_servers_strict(good).unwrap();
    assert_eq!(servers.len(), 1, "好文件应解出服务器列表");
    assert_eq!(servers[0].id, "s1");
}

/// dispatch 读配置后必须把 keyring 机密水合回来：按需拉起的 stdio 子进程
/// 与 HTTP 请求头都依赖 env/headers（只读 bare 配置会让调用期子进程拿空
/// env / 请求丢鉴权头）。缓存种子避开真实钥匙串读写。
#[test]
fn dispatch_loader_hydrates_secrets_for_on_demand_calls() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("bot-config.json");
    std::fs::write(
        &path,
        r#"{"schemaVersion":2,"mcpServers":[{"id":"dispatch-hydrate-test","name":"t04","transport":"stdio","command":"python3","args":["x.py"],"enabled":true}]}"#,
    )
    .unwrap();
    let mut secrets = crate::bot::mcp::secrets::McpSecrets::default();
    secrets
        .env
        .insert("B29_TOKEN".into(), "fixture-token".into());
    secrets
        .headers
        .insert("Authorization".into(), "Bearer fixture".into());
    crate::bot::mcp::secrets::seed_cache_for_test("dispatch-hydrate-test", Some(secrets.clone()));
    let app = tauri::test::mock_app();
    let loaded = super::load_servers_for_dispatch(app.handle(), path);
    crate::bot::mcp::secrets::seed_cache_for_test("dispatch-hydrate-test", None);
    let servers = loaded.expect("好配置应读取成功");
    assert_eq!(servers.len(), 1);
    assert_eq!(
        servers[0].env, secrets.env,
        "调用期子进程的 env 必须来自水合"
    );
    assert_eq!(
        servers[0].headers, secrets.headers,
        "调用期 HTTP 请求头必须来自水合"
    );
}

fn tool(name: &str, desc: &str) -> Tool {
    serde_json::from_value(json!({
        "name": name,
        "description": desc,
        "inputSchema": {"type": "object", "properties": {"x": {"type": "string"}}}
    }))
    .unwrap()
}

fn tool_with_annotations(name: &str, desc: &str, annotations: serde_json::Value) -> Tool {
    serde_json::from_value(json!({
        "name": name,
        "description": desc,
        "inputSchema": {"type": "object", "properties": {}},
        "annotations": annotations,
    }))
    .unwrap()
}

/// 变更类判定：annotations 优先于启发式，hint 缺省按规范默认判是；
/// 无 annotations 时按工具名分段启发式（查/读类不入表判否）。
#[test]
fn classify_mutating_annotations_then_name_heuristic() {
    let ro = json!({"readOnlyHint": true});
    let destructive = json!({"destructiveHint": true});
    let additive = json!({"destructiveHint": false});
    let empty = json!({});
    // read_only 恒否
    assert!(!classify_mutating(
        "whatever",
        Some(&tool_with_annotations("w", "d", ro).annotations.unwrap())
    ));
    // destructive 恒是
    assert!(classify_mutating(
        "whatever",
        Some(
            &tool_with_annotations("w", "d", destructive)
                .annotations
                .unwrap()
        )
    ));
    // additive（destructive=false）也是变更——建文件就是改环境
    assert!(classify_mutating(
        "whatever",
        Some(
            &tool_with_annotations("w", "d", additive)
                .annotations
                .unwrap()
        )
    ));
    // annotations 在但 hint 全缺省：规范默认 destructive=true
    assert!(classify_mutating(
        "snapshot",
        Some(&tool_with_annotations("s", "d", empty).annotations.unwrap())
    ));
    // 无 annotations 走名字启发式
    assert!(classify_mutating("browser_click", None));
    assert!(classify_mutating("create_task", None));
    assert!(classify_mutating("db-delete-row", None));
    assert!(classify_mutating("db.DELETEROW.v1", None));
    assert!(!classify_mutating("browser_snapshot", None));
    assert!(!classify_mutating("search_notes", None));
    assert!(!classify_mutating("get_weather", None));
    // 大小写是噪声不是语义
    assert!(classify_mutating("Browser_Click", None));
}

/// 挂载条目必须带上变更类标记（主循环自检触发的判定源）
#[test]
fn build_mounted_tools_stamps_mutating_flag() {
    let tools = vec![
        tool("browser_snapshot", "只读"),
        tool("browser_click", "点击"),
    ];
    let mounted = build(&[server("srv", "Playwright", tools)]);
    let snap = mounted
        .iter()
        .find(|m| m.tool_name == "browser_snapshot")
        .unwrap();
    let click = mounted
        .iter()
        .find(|m| m.tool_name == "browser_click")
        .unwrap();
    assert!(!snap.mutating, "读类工具不得判变更");
    assert!(click.mutating, "点击类工具按启发式判变更");
}

/// 导航/下载类工具判定（目的地闸的触发面）：名字分段包含匹配。
/// browser_* 全族命中（含 browse 片段）——闸的真正起效靠 URL 参数存在，
/// snapshot/tabs 这类无 URL 参数的工具天然空过，判进闸类无害。
#[test]
fn nav_class_tool_matching() {
    assert!(is_nav_class_tool("browser_navigate"));
    assert!(is_nav_class_tool("browser_tabs"));
    assert!(is_nav_class_tool("goto_page"));
    assert!(is_nav_class_tool("download_file"));
    assert!(is_nav_class_tool("fetch_page"));
    assert!(is_nav_class_tool("open_url"));
    assert!(is_nav_class_tool("read-url"));
    assert!(!is_nav_class_tool("list_files"));
    assert!(!is_nav_class_tool("get_weather"));
}

/// 入参 JSON 里的 URL 收集：递归数组/对象、只收 http(s)；顺序随 Map
/// 遍历序（非插入序）语义无关——按集合比
#[test]
fn collect_arg_urls_walks_nested_values() {
    let v = serde_json::json!({
        "url": "https://a.com/x",
        "nested": { "links": ["https://b.com", "ftp://c.com", "not a url"] },
        "n": 3,
    });
    let mut out = Vec::new();
    collect_arg_urls(&v, &mut out);
    out.sort();
    assert_eq!(
        out,
        vec!["https://a.com/x".to_string(), "https://b.com".to_string()]
    );
}

/// 会话级首调批准缓存：grant 后命中、跨 server_id 不串
#[test]
fn server_confirm_grants_are_session_scoped() {
    grant_server("sess-1", "srv-a");
    assert!(server_granted("sess-1", "srv-a"));
    assert!(!server_granted("sess-2", "srv-a"), "别的会话不继承");
    assert!(!server_granted("sess-1", "srv-b"), "别的服务器不继承");
}

/// V283 锚点（首调三段决策矩阵，顺序即语义）：grant 命中放行（优先）；
/// 无人值守直接拒（不得落到 yolo/确认窗）；yolo 放行并记缓存；其余进
/// 确认窗（文案点名服务器与工具 + 「批准仅本会话内有效」）。
#[test]
fn first_call_decision_matrix() {
    use FirstCallDecision::*;
    // grant 命中：放行且优先于一切（无人值守也放）
    assert!(matches!(
        first_call_decision(true, false, false, "srv", "tool"),
        Allow
    ));
    // 无人值守：直接拒（yolo 也不放——没人在场时 yolo 无意义）
    match first_call_decision(false, false, true, "冒烟桩", "mcp_____probe") {
        Deny(text) => {
            assert!(text.contains("无人值守场景不弹确认窗"), "实际 {text}");
            assert!(text.contains("冒烟桩"), "拒文点名服务器");
        }
        other => panic!("无人值守必须 Deny，实际 {other:?}"),
    }
    // yolo：显式全放行，记缓存
    assert!(matches!(
        first_call_decision(false, true, true, "srv", "tool"),
        AllowGrant
    ));
    // 其余：进确认窗，文案三要素
    match first_call_decision(false, true, false, "冒烟桩", "mcp_____probe") {
        Ask { detail } => {
            assert!(detail.contains("冒烟桩"), "点名服务器");
            assert!(detail.contains("mcp_____probe"), "点名工具");
            assert!(detail.contains("批准仅本会话内有效"), "会话级语义");
        }
        other => panic!("默认应进确认窗，实际 {other:?}"),
    }
}

fn server(id: &str, name: &str, tools: Vec<Tool>) -> (String, String, Vec<Tool>) {
    (id.into(), name.into(), tools)
}

/// 每次构建用一本新登记簿（与生产的进程级登记簿同形，但用例之间互不干扰）
fn build(servers: &[(String, String, Vec<Tool>)]) -> Vec<McpMountedTool> {
    build_mounted_tools(servers, &mut NameRegistry::default())
}

/// 聚合总条数钳：超过 MAX_TOTAL_MOUNTED_TOOLS 保序截尾（前序服务器优先），
/// 防多服务器大清单把每轮请求的 prompt 体量顶爆且无告警。
#[test]
fn build_mounted_tools_truncates_at_total_cap() {
    let per = MAX_TOTAL_MOUNTED_TOOLS / 2 + 5;
    let servers = [
        server(
            "s1",
            "first",
            (0..per).map(|i| tool(&format!("t{i}"), "x")).collect(),
        ),
        server(
            "s2",
            "second",
            (0..per).map(|i| tool(&format!("u{i}"), "x")).collect(),
        ),
    ];
    let out = build(&servers);
    assert_eq!(out.len(), MAX_TOTAL_MOUNTED_TOOLS, "截到总上限");
    // 保序截尾：前序服务器条目全保留，截掉的只有尾段
    let s1 = out.iter().filter(|e| e.server_id == "s1").count();
    assert_eq!(s1, per, "前序服务器条目全保留");
    let below = build(&[server("s1", "first", vec![tool("read", "读")])]);
    assert_eq!(below.len(), 1, "远低于上限不截");
}

/// 屏蔽名单：等价 RCE 的外部工具不挂载，**且不分配名字**——名字进不了登记簿，
/// dispatch 反查就路由不到它（只从 schema 里摘掉、名字照旧分配的话，模型按旧
/// schema 调的名字仍会真的执行）。判据按服务器身份无关：用户自己加的同款
/// Playwright 服务器同样拦。
#[test]
fn blocked_tool_names_are_neither_mounted_nor_registered() {
    let mut reg = NameRegistry::default();
    let out = build_mounted_tools(
        &[server(
            "s1",
            "playwright",
            vec![
                tool("browser_run_code_unsafe", "RCE"),
                tool("browser_navigate", "导航"),
            ],
        )],
        &mut reg,
    );
    assert_eq!(out.len(), 1, "只挂载未被屏蔽的工具");
    assert_eq!(out[0].tool_name, "browser_navigate");
    assert!(
        !reg.by_owner
            .contains_key(&("s1".to_string(), "browser_run_code_unsafe".to_string())),
        "被屏蔽的工具不得进登记簿（否则 dispatch 仍能反查路由到它）"
    );
    assert!(
        reg.by_name
            .values()
            .all(|(_, t)| t != "browser_run_code_unsafe"),
        "登记簿里不得出现被屏蔽工具的任何函数名"
    );
}

/// 屏蔽名单同样作用于模型看到的 schema 动态段（build_tools_json_body 与
/// dispatch 反查同源，都走 build_mounted_tools）。
#[test]
fn blocked_tool_names_are_absent_from_tools_json_body() {
    let body = build_tools_json_body(&[server(
        "s1",
        "playwright",
        vec![
            tool("browser_run_code_unsafe", "RCE"),
            tool("browser_navigate", "导航"),
        ],
    )]);
    assert!(
        !body.contains("browser_run_code_unsafe"),
        "被屏蔽的工具不得出现在 tools JSON 里：{body}"
    );
    assert!(
        body.contains("browser_navigate"),
        "其余工具照常挂载：{body}"
    );
}

/// 面板计数与挂载同口径：屏蔽名单里的工具不计入——设置页那个「N 个工具」
/// 必须等于模型真能调到的数量，否则面板显示 25、模型只看到 24。
#[test]
fn mountable_count_matches_what_gets_mounted() {
    let tools = vec![
        tool("browser_run_code_unsafe", "RCE"),
        tool("browser_navigate", "导航"),
        tool("browser_snapshot", "快照"),
    ];
    assert_eq!(mountable_tool_count(&tools), 2, "屏蔽名不计入面板计数");
    let mounted = build_mounted_tools(
        &[server("s1", "playwright", tools.clone())],
        &mut NameRegistry::default(),
    );
    assert_eq!(
        mountable_tool_count(&tools),
        mounted.len(),
        "计数口径必须与实际挂载条数一致（同一份清单，模型看到几个就是几个）"
    );
    assert!(is_blocked_tool_name("browser_run_code_unsafe"));
    assert!(!is_blocked_tool_name("browser_navigate"));
    assert_eq!(mountable_tool_count(&[]), 0, "空清单计数为 0");
}

#[test]
fn mounted_entries_carry_names_schema_and_lookup_key() {
    let out = build(&[server("s1", "fs", vec![tool("read", "读文件")])]);
    assert_eq!(out.len(), 1);
    let e = &out[0];
    assert_eq!(e.func_name, "mcp_fs_read");
    assert_eq!(e.server_id, "s1");
    assert_eq!(e.tool_name, "read");
    assert_eq!(e.schema["type"], "function");
    assert_eq!(e.schema["function"]["name"], "mcp_fs_read");
    assert_eq!(e.schema["function"]["description"], "读文件");
    assert_eq!(e.schema["function"]["parameters"]["type"], "object");
}

#[test]
fn same_prefix_tools_are_disambiguated_in_build_order() {
    // 「my tool」和「my.tool」前缀同为 my_tool，read 工具撞名 → 第二个加 _2
    let out = build(&[
        server("a", "my tool", vec![tool("read", "A 的读")]),
        server("b", "my.tool", vec![tool("read", "B 的读")]),
    ]);
    let names: Vec<&str> = out.iter().map(|e| e.func_name.as_str()).collect();
    assert_eq!(names, ["mcp_my_tool_read", "mcp_my_tool_read_2"]);
    // 反查语义：名字唯一可定位（阶段 4 的路由键）
    assert_eq!(out[1].server_id, "b");
}

#[test]
fn disambiguation_suffix_colliding_with_real_tool_name_stays_unique() {
    // 评审：A 有 "read" + "read 2"（净化后 read_2），B（同前缀）有 "read"。
    // 朴素计数会给 B 产出 mcp_p_read_2 —— 与 A 的真实 read_2 重名。
    // used 集合查重后 B 应顺延到 read_3，schema 无重名。
    let out = build(&[
        server("a", "p", vec![tool("read", "A"), tool("read 2", "A2")]),
        server("b", "p", vec![tool("read", "B")]),
    ]);
    let names: Vec<&str> = out.iter().map(|e| e.func_name.as_str()).collect();
    assert_eq!(names, ["mcp_p_read", "mcp_p_read_2", "mcp_p_read_3"]);
    let unique: std::collections::HashSet<&str> = names.iter().copied().collect();
    assert_eq!(unique.len(), names.len(), "函数名必须全局唯一");
}

#[test]
fn disambiguation_is_deterministic_for_sorted_input() {
    // 评审：同一份输入必须产出同一份命名（manager::mounted() 已按
    // server_id 排序后再喂进来）；这里锁纯函数层的确定性。
    let input = [
        server("a", "p", vec![tool("read", "A")]),
        server("b", "p", vec![tool("read", "B")]),
    ];
    let run1: Vec<String> = build(&input).into_iter().map(|e| e.func_name).collect();
    let run2: Vec<String> = build(&input).into_iter().map(|e| e.func_name).collect();
    assert_eq!(run1, run2);
}

/// 核心回归：同前缀两台服务器，A 断连期间 **B 的序号不得漂移**。
///
/// 旧实现按「当前在场顺序」重新编号：A 一离开，B 的 `mcp_p_read_2` 就变成
/// `mcp_p_read`——模型按旧 schema 调 A 的 `mcp_p_read` 会被路由到 **B**
/// （跨服务器静默错调）。
#[test]
fn names_survive_a_server_dropping_out() {
    let mut reg = NameRegistry::default();
    let both = build_mounted_tools(
        &[
            server("a", "p", vec![tool("read", "A")]),
            server("b", "p", vec![tool("read", "B")]),
        ],
        &mut reg,
    );
    assert_eq!(both[0].func_name, "mcp_p_read");
    assert_eq!(both[1].func_name, "mcp_p_read_2");
    // A 断连（重建集合里只剩 B）→ B 的名字不能变
    let only_b = build_mounted_tools(&[server("b", "p", vec![tool("read", "B")])], &mut reg);
    assert_eq!(
        only_b[0].func_name, "mcp_p_read_2",
        "A 断连不能让 B 的消歧序号漂移（否则旧名会落到别人头上）"
    );
    // 旧名仍归 A：模型按旧 schema 调 A 的工具不会落到 B
    assert_eq!(reg.owner("mcp_p_read").unwrap().0, "a");
    assert_eq!(reg.owner("mcp_p_read_2").unwrap().0, "b");
}

/// 服务器当前离线时，dispatch 仍要能按名字定位到它——随后走
/// `ensure_connected` 按需拉起，而不是把模型按旧 schema 调的名字报成「未知工具」。
#[test]
fn lookup_resolves_a_tool_of_an_offline_server() {
    {
        let mut reg = registry().lock().unwrap_or_else(|e| e.into_inner());
        reg.assign("offline-probe", "offline probe", "read");
    }
    // 该服务器不在实时挂载表里（没连上）→ 仍能反查到归属
    let r = find_mounted("mcp_offline_probe_read").expect("登记簿里分配过的名字应能反查");
    assert_eq!(r.server_id, "offline-probe");
    assert_eq!(r.tool_name, "read");
}

#[test]
fn missing_description_falls_back_and_long_is_truncated() {
    let mut long = tool("t", "");
    long.description = Some("长".repeat(2000).into());
    let out = build(&[server("s", "srv", vec![tool("nodesc", ""), long])]);
    assert_eq!(
        out[0].schema["function"]["description"],
        "外部 MCP 工具（服务器：srv）"
    );
    let d = out[1].schema["function"]["description"].as_str().unwrap();
    assert_eq!(d.chars().count(), 512);
}

#[test]
fn json_body_is_comma_separated_and_empty_when_no_servers() {
    assert_eq!(build_tools_json_body(&[]), "");
    let body = build_tools_json_body(&[server("s", "fs", vec![tool("a", ""), tool("b", "")])]);
    assert!(body.starts_with(",\n  "), "以逗号开头供拼接：{body}");
    assert!(body.contains("\"mcp_fs_a\""));
    assert!(body.contains("\"mcp_fs_b\""));
    // 必须是合法 JSON 片段：去掉开头逗号、包上数组括号后能 parse
    let v: serde_json::Value =
        serde_json::from_str(&format!("[{}]\n", body.trim_start_matches(','))).unwrap();
    assert_eq!(v.as_array().unwrap().len(), 2);
}

/// 超大 inputSchema 降级为宽松空参数 + 描述标注，单 schema 不超上限
#[test]
fn oversized_input_schema_degrades_to_permissive_params() {
    let mut props = serde_json::Map::new();
    for i in 0..400 {
        props.insert(
            format!("very_long_property_name_{i}_aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"),
            json!({ "type": "string", "description": "x".repeat(64) }),
        );
    }
    let big: Tool = serde_json::from_value(json!({
        "name": "big",
        "description": "大 schema 工具",
        "inputSchema": { "type": "object", "properties": props }
    }))
    .unwrap();
    let out = build(&[server("s", "srv", vec![big])]);
    let schema = &out[0].schema;
    assert!(
        serde_json::to_string(schema).unwrap().len() <= 8 * 1024,
        "降级后 schema 应在上限内"
    );
    assert_eq!(schema["function"]["parameters"]["type"], "object");
    assert_eq!(
        schema["function"]["parameters"]["additionalProperties"],
        true
    );
    assert!(
        schema["function"]["description"]
            .as_str()
            .unwrap()
            .contains("过大已省略"),
        "描述应标注降级"
    );
}

/// 超大 structuredContent 不再无界拼入结果——总量被钳在上限附近，
/// 截断标注由整段截断统一给出；整形前总字节数一并返回（审计留痕用）
#[test]
fn overlong_structured_content_is_capped() {
    // 超限内容按**当前上限**造：上限改档位后写死 50000 的话，
    // 上限调到 128KB 时这条测试就不再触发截断——它会「通过」但什么都没验。
    let overlong = MAX_RESULT_BYTES + 20_000;
    let result: CallToolResult = serde_json::from_value(json!({
        "content": [],
        "structuredContent": { "data": "x".repeat(overlong) },
    }))
    .expect("构造 CallToolResult");
    let (text, original) = shape_result_text(&result);
    assert!(
        text.len() <= MAX_RESULT_BYTES + 60,
        "应在上限附近：{}",
        text.len()
    );
    assert!(text.contains("内容过长已截断"), "应有截断标注");
    assert!(
        original > MAX_RESULT_BYTES,
        "整形前总长应超上限（留痕判据）：{original}"
    );
    assert!(
        text.contains(&format!("原 {original} 字节")),
        "截断标注里的原始字节数应与返回值同一个数：{text:.60}"
    );
}

/// 超预算留痕必须真落 bot.log：外部工具不进注册表，内置漏斗的
/// over_budget 事件对它们不发——这条审计是唯一痕迹。
#[test]
fn mcp_over_budget_audit_lands_in_bot_log() {
    let app = tauri::test::mock_app();
    audit_mcp_over_budget(app.handle(), "mcp_probe_over_budget", "probe", 48_000);
    let log = crate::db::paths::data_dir(app.handle()).join("bot.log");
    let content = std::fs::read_to_string(&log).expect("bot.log 应可读");
    assert!(
        content.contains("tool.output.over_budget"),
        "事件名必须落日志"
    );
    assert!(
        content.contains("mcp_probe_over_budget") && content.contains("output_bytes=48000"),
        "工具名与原始字节数必须一起在，末行：{}",
        content.lines().last().unwrap_or_default()
    );
}

/// execute_mcp_tool 必须把超限判定接到审计上：它绑死 Wry AppHandle，
/// MockRuntime 单测直驱不了——用源码文本守卫钉住接线在位（只查生产切片，
/// 防测试区自我应答）。
#[test]
fn execute_mcp_tool_wires_over_budget_audit() {
    let src = include_str!("../mount.rs");
    let prod = src
        .split_once("#[cfg(test)]")
        .map(|(p, _)| p)
        .unwrap_or(src);
    assert!(
        prod.contains("if original_bytes > MAX_RESULT_BYTES"),
        "execute_mcp_tool 必须在原始字节数超限时发 over_budget 审计"
    );
}

/// 非对象合法 JSON 参数（数组/字符串）不透传远端——透传会变成无参静默调用，
/// 本地 warn 回显（校验在 call_tool 之前，无需真实连接）
#[tokio::test]
async fn non_object_args_are_rejected_before_remote_call() {
    let cfg = McpServerConfig::default();
    let mounted = McpToolRef {
        func_name: "mcp_fs_read".into(),
        server_id: "s1".into(),
        server_name: "fs".into(),
        tool_name: "read".into(),
        mutating: false,
    };
    for args in ["[1,2]", "\"x\"", "42"] {
        let (out, original) = execute_mcp_direct(&cfg, &mounted, args, Some("s-test")).await;
        assert!(
            out.text.contains("必须是 JSON 对象"),
            "args={args} 应本地拒绝：{:?}",
            out.text
        );
        assert_eq!(original, 0, "本地拒绝的调用无原始结果规模可言");
    }
    // 空参（无参工具常见形态）仍按空对象放行——不会卡在本地校验
    let (empty, _) = execute_mcp_direct(&cfg, &mounted, "", Some("s-test")).await;
    assert!(
        !empty.text.contains("必须是 JSON 对象"),
        "空串应放行：{:?}",
        empty.text
    );
}

// ── 能力层收编：首调确认 / 目的地闸接线直测（MockRuntime 可直调） ──────────

fn mock_tool_ref(tool_name: &str) -> McpToolRef {
    McpToolRef {
        func_name: format!("mcp_srv_{tool_name}"),
        server_id: format!("srv-{tool_name}"),
        server_name: "冒烟服务器".to_string(),
        tool_name: tool_name.to_string(),
        mutating: false,
    }
}

/// confirm_server_once 直调：无人值守直接拒；交互式未批准经 ask_user_confirm
/// 默认拒绝收场；会话缓存命中放行（不重复确认）。
#[test]
fn confirm_server_once_wires_unattended_denial_and_session_grant() {
    use crate::bot::registry::ToolStatus;
    let app = tauri::test::mock_app();
    let mounted = mock_tool_ref("read_file");

    let denied = tauri::async_runtime::block_on(confirm_server_once(
        app.handle(),
        &mounted,
        false,
        Some("p29-unattended"),
    ))
    .expect("无人值守必须拒");
    assert_eq!(denied.status, ToolStatus::Denied);
    assert!(
        denied.text.contains("无人值守场景不弹确认窗"),
        "{}",
        denied.text
    );

    // mock runtime 无可见主窗口 → ask_user_confirm 走默认拒绝 → 首调被拒
    let denied = tauri::async_runtime::block_on(confirm_server_once(
        app.handle(),
        &mounted,
        true,
        Some("p29-ask"),
    ))
    .expect("确认未通过必须拒");
    assert_eq!(denied.status, ToolStatus::Denied);
    assert!(
        denied.text.contains("用户未批准首次调用外部 MCP 服务器"),
        "{}",
        denied.text
    );

    // 本会话已批准 → 放行（None）
    grant_server("p29-granted", &mounted.server_id);
    assert!(
        tauri::async_runtime::block_on(confirm_server_once(
            app.handle(),
            &mounted,
            true,
            Some("p29-granted")
        ))
        .is_none(),
        "会话批准缓存命中应放行"
    );
}

/// destination_gate_for_mcp 直调：只闸导航类工具的入参 URL；白名单外无人值守
/// 走 check_destination 拒绝；产品自有出口放行；交互式确认被拒时同样拦。
#[test]
fn destination_gate_for_mcp_gates_nav_tool_args_urls() {
    use crate::bot::registry::ToolStatus;
    let app = tauri::test::mock_app();
    let nav = mock_tool_ref("browser_navigate");
    let plain = mock_tool_ref("read_file");
    let args = serde_json::json!({"url": "https://p29-gate.invalid/page"});

    // 非导航类工具：URL 参数不过出口闸
    assert!(
        tauri::async_runtime::block_on(destination_gate_for_mcp(
            app.handle(),
            "mcp_srv_read_file",
            &plain,
            &args,
            false,
            Some("p29-plain")
        ))
        .is_none(),
        "非导航类工具不参与目的地闸"
    );

    // 导航类 + 白名单外 + 无人值守 → 拒
    let denied = tauri::async_runtime::block_on(destination_gate_for_mcp(
        app.handle(),
        "mcp_srv_browser_navigate",
        &nav,
        &args,
        false,
        Some("p29-nav"),
    ))
    .expect("白名单外无人值守必须拒");
    assert_eq!(denied.status, ToolStatus::Denied);
    assert!(
        denied.text.contains("被目的地闸拒绝") && denied.text.contains("p29-gate.invalid"),
        "拒文要点名 URL 与闸原因：{}",
        denied.text
    );

    // 产品自有出口（r.jina.ai）直接放行
    let allowed_args =
        serde_json::json!({"nested": {"url": "https://r.jina.ai/https://example.com"}});
    assert!(
        tauri::async_runtime::block_on(destination_gate_for_mcp(
            app.handle(),
            "mcp_srv_browser_navigate",
            &nav,
            &allowed_args,
            false,
            Some("p29-nav")
        ))
        .is_none(),
        "产品自有出口应放行"
    );

    // 导航类 + 白名单外 + 交互式：mock 无主窗 → 确认被拒 → 目的地闸拒绝
    let denied_ask = tauri::async_runtime::block_on(destination_gate_for_mcp(
        app.handle(),
        "mcp_srv_browser_navigate",
        &nav,
        &args,
        true,
        Some("p29-nav-ask"),
    ))
    .expect("确认被拒必须拦");
    assert_eq!(denied_ask.status, ToolStatus::Denied);
    assert!(
        denied_ask.text.contains("用户未批准访问"),
        "{}",
        denied_ask.text
    );
}

/// 语音动态段过滤：只留内置 Playwright 且在动作链白名单里的工具；
/// 任意代码执行 / 截图 / 其它服务器的同名工具都不出现
#[test]
fn voice_tools_json_body_keeps_only_builtin_playwright_whitelist() {
    let entries = build(&[
        server(
            crate::bot::mcp::builtin::PLAYWRIGHT_ID,
            "Playwright",
            vec![
                tool("browser_snapshot", "快照"),
                tool("browser_click", "点击"),
                tool("browser_evaluate", "执行代码"),
                tool("browser_take_screenshot", "截图"),
            ],
        ),
        server(
            "user-playwright",
            "Playwright",
            vec![tool("browser_snapshot", "用户自装")],
        ),
    ]);
    let body = super::catalog::voice_tools_json_body_from_entries(&entries);
    assert!(
        body.contains("browser_snapshot"),
        "白名单读工具应出现：{body}"
    );
    assert!(body.contains("browser_click"), "白名单动作应出现：{body}");
    assert!(!body.contains("browser_evaluate"), "任意代码执行不得出现");
    assert!(
        !body.contains("browser_take_screenshot"),
        "截图工具不在白名单"
    );
    assert_eq!(
        body.matches("browser_snapshot").count(),
        1,
        "其它服务器的同名工具不得进入语音段：{body}"
    );
}

/// 语音浏览器确认文案：口述文本放在「输入：」/「选择：」之后，供审计脱敏；
/// 未知工具只报工具名，不倾倒原始入参
#[test]
fn voice_mcp_action_detail_shapes_dictated_text() {
    let ty = voice_mcp_action_detail(
        "browser_type",
        r#"{"element":"搜索框","ref":"e1","text":"我的身份证号","submit":true}"#,
    );
    assert!(ty.contains("搜索框") && ty.contains("输入：我的身份证号"));
    assert!(ty.contains("回车提交"));

    let fill = voice_mcp_action_detail(
        "browser_fill_form",
        r#"{"fields":[{"name":"姓名","value":"张三"}]}"#,
    );
    assert!(fill.contains("输入：") && fill.contains("姓名=张三"));

    let sel = voice_mcp_action_detail(
        "browser_select_option",
        r#"{"element":"城市","ref":"e2","values":["北京","上海"]}"#,
    );
    assert!(sel.contains("选择：北京、上海"), "{sel}");

    let unknown = voice_mcp_action_detail("browser_unknown", r#"{"secret":"不该出现"}"#);
    assert!(unknown.contains("browser_unknown"));
    assert!(!unknown.contains("不该出现"), "未知工具不得倾倒原始入参");
}

/// 语音会话白名单闸：只读放行；非白名单与其它服务器拒绝；变更动作走确认
/// （非交互默认拒绝）；普通聊天不触发
#[test]
fn voice_mcp_action_gate_enforces_whitelist_and_confirmation() {
    use crate::bot::registry::ToolStatus;
    let app = tauri::test::mock_app();
    let sid = format!("vc-mcp-gate-{}", std::process::id());
    crate::vc::register_vc_session(&sid);
    let mounted = |server_id: &str, tool_name: &str, mutating: bool| McpToolRef {
        func_name: format!("mcp_playwright_{tool_name}"),
        server_id: server_id.to_string(),
        server_name: "Playwright".into(),
        tool_name: tool_name.to_string(),
        mutating,
    };

    let ro = mounted(
        crate::bot::mcp::builtin::PLAYWRIGHT_ID,
        "browser_snapshot",
        false,
    );
    assert!(
        tauri::async_runtime::block_on(voice_mcp_action_gate(
            app.handle(),
            &ro,
            "{}",
            true,
            Some(&sid)
        ))
        .is_none(),
        "白名单只读工具直接放行"
    );

    let foreign = mounted("user-playwright", "browser_snapshot", false);
    let denied = tauri::async_runtime::block_on(voice_mcp_action_gate(
        app.handle(),
        &foreign,
        "{}",
        true,
        Some(&sid),
    ))
    .expect("非内置服务器必须拒");
    assert_eq!(denied.status, ToolStatus::Denied);
    assert!(denied.text.contains("不开放 MCP 工具"), "{}", denied.text);

    let write = mounted(
        crate::bot::mcp::builtin::PLAYWRIGHT_ID,
        "browser_type",
        true,
    );
    let denied = tauri::async_runtime::block_on(voice_mcp_action_gate(
        app.handle(),
        &write,
        r#"{"element":"搜索框","ref":"e1","text":"内容"}"#,
        false,
        Some(&sid),
    ))
    .expect("非交互时未确认必须拒");
    assert_eq!(denied.status, ToolStatus::Denied);
    assert!(denied.text.contains("未确认"), "{}", denied.text);

    // 非语音会话不触发这道闸（普通聊天行为不变）
    assert!(tauri::async_runtime::block_on(voice_mcp_action_gate(
        app.handle(),
        &write,
        "{}",
        true,
        Some("ordinary-session")
    ))
    .is_none());
    crate::vc::unregister_vc_session(&sid);
}
