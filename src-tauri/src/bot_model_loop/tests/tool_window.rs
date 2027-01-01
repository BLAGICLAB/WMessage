//! 轮内工具结果滑动窗的单元测试（裁剪口径 + 护栏 + 一次性）。
//!
//! 四件验收对应四个用例：触发裁剪、护栏不越界、桩子可召回、未超阈值零改写。

use crate::bot_model_loop::{
    apply_tool_window, compact_before_round, prune_old_tool_images, tool_result_chars,
    ModelLoopDeps, TOOL_IMAGE_NOTE, TOOL_WINDOW_KEEP_RECENT, TOOL_WINDOW_TRIGGER_CHARS,
};
use crate::bot_slash::StopGuard;

/// 造一条「工具调用 → 工具结果」的消息对。
fn tool_pair(id: &str, name: &str, result: &str) -> Vec<serde_json::Value> {
    vec![
        serde_json::json!({
            "role": "assistant",
            "content": serde_json::Value::Null,
            "tool_calls": [{"id": id, "type": "function",
                            "function": {"name": name, "arguments": "{}"}}]
        }),
        serde_json::json!({"role": "tool", "tool_call_id": id, "content": result}),
    ]
}

fn tool_content(m: &serde_json::Value) -> &str {
    m.get("content")
        .and_then(|c| c.as_str())
        .unwrap_or_default()
}

/// ① 超阈值触发裁剪：最近 K 条之外的结果换成桩子。
#[test]
fn window_replaces_old_tool_results_with_stubs() {
    let mut msgs = vec![serde_json::json!({"role": "user", "content": "干活"})];
    for i in 0..10 {
        msgs.extend(tool_pair(
            &format!("call_{i}"),
            "grep_files",
            &format!("第 {i} 次的结果"),
        ));
    }
    let trimmed = apply_tool_window(&mut msgs, TOOL_WINDOW_KEEP_RECENT);
    assert_eq!(trimmed, 10 - TOOL_WINDOW_KEEP_RECENT, "只裁窗口外的");
    // 最老的一条成了桩子
    assert!(
        tool_content(&msgs[2]).contains("⚠️ 已省略以控制上下文"),
        "老结果应换成桩子：{}",
        tool_content(&msgs[2])
    );
    // 最近 K 条原样
    let last_tool = msgs.len() - 1;
    assert_eq!(tool_content(&msgs[last_tool]), "第 9 次的结果");
}

/// 护栏②：最近 K 条永不裁（即使它们很旧）。
#[test]
fn window_keeps_the_most_recent_results() {
    let mut msgs = vec![serde_json::json!({"role": "user", "content": "干活"})];
    for i in 0..8 {
        msgs.extend(tool_pair(
            &format!("call_{i}"),
            "read_text_file",
            "很长的结果",
        ));
    }
    apply_tool_window(&mut msgs, TOOL_WINDOW_KEEP_RECENT);
    let contents: Vec<&str> = msgs
        .iter()
        .filter(|m| m.get("role").and_then(|r| r.as_str()) == Some("tool"))
        .map(tool_content)
        .collect();
    assert_eq!(contents.len(), 8, "桩子仍是 tool 消息（协议配对不能断）");
    let kept = &contents[contents.len() - TOOL_WINDOW_KEEP_RECENT..];
    assert!(
        kept.iter().all(|c| *c == "很长的结果"),
        "窗口内的结果必须原样：{kept:?}"
    );
    let cut = &contents[..contents.len() - TOOL_WINDOW_KEEP_RECENT];
    assert!(
        cut.iter().all(|c| c.contains("已省略")),
        "窗口外的必须换成桩子：{cut:?}"
    );
}

/// 护栏②：只裁 tool 结果消息，user/assistant 文本一个字节不动。
#[test]
fn window_never_touches_user_or_assistant_text() {
    let mut msgs = vec![serde_json::json!({"role": "user", "content": "用户的原话"})];
    msgs.extend(tool_pair("call_1", "read_text_file", "结果一"));
    msgs.push(serde_json::json!({"role": "assistant", "content": "模型说的话"}));
    msgs.extend(tool_pair("call_2", "read_text_file", "结果二"));
    msgs.push(serde_json::json!({"role": "assistant", "content": "又说了一句"}));
    msgs.extend(tool_pair("call_3", "read_text_file", "结果三"));
    let texts_before: Vec<serde_json::Value> = msgs
        .iter()
        .filter(|m| m.get("role").and_then(|r| r.as_str()) != Some("tool"))
        .cloned()
        .collect();
    apply_tool_window(&mut msgs, 1);
    let texts_after: Vec<serde_json::Value> = msgs
        .iter()
        .filter(|m| m.get("role").and_then(|r| r.as_str()) != Some("tool"))
        .cloned()
        .collect();
    assert_eq!(texts_before, texts_after, "user/assistant 文本一律不动");
}

/// 护栏④：带图片的消息整体跳过（图片挂在 user 消息的多模态数组上）。
#[test]
fn window_skips_multimodal_messages() {
    let mut msgs = vec![serde_json::json!({"role": "user", "content": "干活"})];
    msgs.extend(tool_pair("call_1", "screenshot", "结果一"));
    msgs.push(serde_json::json!({
        "role": "user",
        "content": [
            {"type": "text", "text": "〔系统附图〕"},
            {"type": "image_url", "image_url": {"url": "data:image/png;base64,AAAA"}}
        ]
    }));
    msgs.extend(tool_pair("call_2", "read_text_file", "结果二"));
    let image_before = msgs[3].clone();
    apply_tool_window(&mut msgs, 0);
    assert_eq!(msgs[3], image_before, "多模态消息不能被碰");
}

/// 桩子带工具名与调用 id，并指路 lookup_receipt。
#[test]
fn stub_carries_tool_name_and_call_id() {
    let mut msgs = vec![serde_json::json!({"role": "user", "content": "干活"})];
    msgs.extend(tool_pair("call_xyz", "grep_files", "一堆匹配行"));
    apply_tool_window(&mut msgs, 0);
    let stub = tool_content(&msgs[2]);
    assert!(stub.contains("grep_files"), "桩子要写清是哪个工具：{stub}");
    assert!(stub.contains("call_xyz"), "桩子要给出调用 id：{stub}");
    assert!(
        stub.contains("lookup_receipt"),
        "桩子要指路怎么调回原文：{stub}"
    );
}

/// 桩子不带原文（原文只在痕迹表里）。
#[test]
fn stub_drops_the_original_text() {
    let mut msgs = vec![serde_json::json!({"role": "user", "content": "干活"})];
    msgs.extend(tool_pair(
        "call_1",
        "read_text_file",
        "原始内容不该留在上下文里",
    ));
    apply_tool_window(&mut msgs, 0);
    assert!(!tool_content(&msgs[2]).contains("原始内容"));
}

/// ④ 未超阈值：累计量算出来不到阈值就是零改写（触发判定在调用方，这里测口径）。
#[test]
fn tool_result_chars_counts_only_tool_messages() {
    let mut msgs = vec![serde_json::json!({"role": "user", "content": "0123456789"})];
    msgs.extend(tool_pair("call_1", "read_text_file", "12345"));
    // user 的 10 个字符不计入，tool 的 5 个字符计入
    assert_eq!(tool_result_chars(&msgs), 5);
    assert!(
        tool_result_chars(&msgs) < TOOL_WINDOW_TRIGGER_CHARS,
        "没超阈值就不该触发"
    );
}

/// 触发阈值落在实测 p90 附近（24K 字符 ≈ 9% 的提问会触发）。
#[test]
fn trigger_threshold_is_near_the_measured_p90() {
    assert_eq!(TOOL_WINDOW_TRIGGER_CHARS, 24_000);
    assert_eq!(TOOL_WINDOW_KEEP_RECENT, 6);
}

/// 一次性门不得被「跨阈值但裁无可裁」的轮空消费：首批大结果跨过阈值但
/// 候选 ≤ keep_recent（一条裁不了）时，flag 不应置位——否则同一 trace 里
/// 后续更大的批次永远失去裁剪机会（实机变异 V76 的返工路径）。
#[test]
fn one_shot_gate_survives_a_threshold_crossing_without_trim() {
    let app = tauri::test::mock_app();
    let stop = StopGuard::new(app.handle(), false, None);
    let emit = |_: &str, _: serde_json::Value| {};
    let audit = |_: crate::audit::AuditLevel, _: &str, _: Vec<(&'static str, String)>| {};
    let skill_finish = |_: bool, _: &str| String::new();
    let no_skill_run = |_: Option<&str>| None;
    let on_round = |_: usize| {};
    let no_keywords: Vec<String> = Vec::new();
    let deps = ModelLoopDeps {
        fuse_cap_override: None,
        emit: &emit,
        audit: &audit,
        skill_finish: &skill_finish,
        active_skill_run: &no_skill_run,
        conv_sidecar_dir: None,
        final_selfcheck_round_gap: Some(0),
        final_selfcheck_http: None,
        on_round: &on_round,
        turn_status: None,
        model_timing: None,
        deliverable_ready: None,
        repeat_ask: None,
        session_tools: None,
        guard_claim_keywords: &no_keywords,
        file_receipts: None,
    };

    let big = "x".repeat(9_000);
    let mut msgs = vec![serde_json::json!({"role": "user", "content": "干活"})];
    for i in 0..3 {
        msgs.extend(tool_pair(&format!("call_{i}"), "read_text_file", &big));
    }
    // 3 条 × 9000 字符 = 27000 > 阈值，但候选 3 ≤ keep_recent：裁无可裁
    let mut flag = false;
    compact_before_round(&mut msgs, &[], &deps, &stop, 0, &mut flag);
    assert!(!flag, "裁无可裁的跨阈值轮不得烧掉一次性门");
    assert!(
        !tool_content(&msgs[2]).contains("已省略"),
        "没裁就不该有桩子"
    );

    // 追加 4 条 → 候选 7 > keep_recent：这一轮必须能启动窗口
    for i in 3..7 {
        msgs.extend(tool_pair(
            &format!("call_{i}"),
            "read_text_file",
            &format!("第 {i} 次的结果"),
        ));
    }
    compact_before_round(&mut msgs, &[], &deps, &stop, 1, &mut flag);
    assert!(flag, "窗口真正裁剪后 flag 才置位");
    assert!(
        tool_content(&msgs[2]).contains("已省略"),
        "最老的结果应被裁成桩子：{}",
        tool_content(&msgs[2])
    );
}

/// 工具结果的内存图片：路径图与语音动作后的内存 PNG 走同一编码入口，
/// 空/超限/缺失条目返回 None（调用方跳过，不阻断其它图）。
#[test]
fn encode_tool_images_handles_paths_and_inline_pngs() {
    let dir = std::env::temp_dir().join(format!("wm_enc_{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("shot.png");
    std::fs::write(&path, [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A]).unwrap();
    let missing = dir.join("missing.png");
    let oversized = vec![0u8; crate::bot_chat::MAX_IMAGE_BYTES + 1];
    let out = crate::bot_model_loop::core::encode_tool_images(
        &[
            path.to_string_lossy().to_string(),
            missing.to_string_lossy().to_string(),
        ],
        &[vec![1, 2, 3], Vec::new(), oversized],
        false,
    );
    assert_eq!(out.len(), 5, "两张路径图 + 三张内存图都要出现");
    assert!(out[0].1.is_some(), "合法路径 PNG 必须编码成功");
    assert!(out[1].1.is_none(), "缺失文件跳过");
    assert_eq!(out[2].0, "内存截图#1");
    assert!(out[2].1.is_some(), "合法内存 PNG 必须编码成功");
    assert_eq!(out[3].0, "内存截图#2");
    assert!(out[3].1.is_none(), "空内存字节跳过");
    assert_eq!(out[4].0, "内存截图#3");
    assert!(out[4].1.is_none(), "超限内存字节跳过");
    let url = out[2].1.as_ref().unwrap()["image_url"]["url"]
        .as_str()
        .unwrap();
    assert!(url.starts_with("data:image/png;base64,"), "url: {url}");
    std::fs::remove_dir_all(&dir).ok();
}

/// 语音档 screenshot 工具图走语音截图预算（宽 ≤1024），聊天档原样不动。
#[test]
fn encode_tool_images_voice_screenshot_uses_tight_budget() {
    use base64::Engine as _;
    let dir = std::env::temp_dir().join(format!("wm_enc_voice_{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("screen.png");
    let img = image::RgbaImage::from_fn(1100, 100, |x, y| {
        image::Rgba([(x % 256) as u8, (y % 256) as u8, 0, 255])
    });
    let mut cur = std::io::Cursor::new(Vec::new());
    img.write_to(&mut cur, image::ImageFormat::Png).unwrap();
    std::fs::write(&path, cur.into_inner()).unwrap();
    let path_s = path.to_string_lossy().to_string();
    let width_of = |voice: bool| -> u32 {
        let out = crate::bot_model_loop::core::encode_tool_images(
            std::slice::from_ref(&path_s),
            &[],
            voice,
        );
        let url = out[0].1.as_ref().expect("合法 PNG 应编码")["image_url"]["url"]
            .as_str()
            .unwrap();
        let b64 = url.strip_prefix("data:image/png;base64,").unwrap();
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(b64)
            .expect("base64 可解码");
        image::load_from_memory(&bytes).expect("合法 PNG").width()
    };
    assert_eq!(width_of(false), 1100, "聊天档不改动原图宽");
    let voice_w = width_of(true);
    assert!(
        voice_w <= 1024,
        "语音档 screenshot 图宽 {voice_w} 必须 ≤1024"
    );
    std::fs::remove_dir_all(&dir).ok();
}

/// 语音档 screenshot 预算接线只作用于语音 profile 的 screenshot 工具。
#[test]
fn core_wires_voice_screenshot_budget() {
    let core = super::prod_file_with("fn encode_tool_images");
    for needle in [
        "name == \"screenshot\"",
        "AgentProfile::for_session(stop.session_id())",
        "voice_tool_image_part_from_file",
    ] {
        assert!(
            core.contains(needle),
            "core.rs 缺语音档 screenshot 预算接线：{needle}"
        );
    }
}

/// 语音档只保留最近 1 条工具附图、聊天档仍保留 2 条；裁剪口径按 profile 分流。
#[test]
fn voice_profile_keeps_only_latest_tool_image() {
    use crate::bot::agent_profile::AgentProfile;
    assert_eq!(
        crate::bot_model_loop::core::tool_image_keep_for(AgentProfile::Chat),
        2
    );
    assert_eq!(
        crate::bot_model_loop::core::tool_image_keep_for(AgentProfile::Voice),
        1
    );
    let tool_image = || {
        serde_json::json!({
            "role": "user",
            "content": [
                {"type": "text", "text": TOOL_IMAGE_NOTE},
                {"type": "image_url", "image_url": {"url": "data:image/png;base64,TOOL"}}
            ]
        })
    };
    let mut msgs = vec![tool_image(), tool_image()];
    prune_old_tool_images(
        &mut msgs,
        crate::bot_model_loop::core::tool_image_keep_for(AgentProfile::Voice),
    );
    assert_eq!(
        msgs[0]["content"], "〔较早的工具截图已省略，避免重复发送〕",
        "语音档较早附图换成占位文本"
    );
    assert!(msgs[1]["content"].is_array(), "语音档最近 1 张保留");
}

/// 语音档附图保留条数按会话 profile 接入裁剪调用点。
#[test]
fn core_wires_voice_tool_image_retention() {
    let core = super::prod_file_with("fn tool_image_keep_for");
    for needle in [
        "prune_old_tool_images(msgs, tool_image_keep_for(profile))",
        "AgentProfile::for_session(stop.session_id())",
    ] {
        assert!(
            core.contains(needle),
            "core.rs 缺语音档附图保留条数接线：{needle}"
        );
    }
}

/// 轮内工具截图裁剪：只保留最近 N 条工具附图消息，旧图换成占位文本；
/// 聊天历史用户自带的图片附件不得被误裁。
#[test]
fn prune_old_tool_images_keeps_latest_and_spares_history_attachments() {
    let history_attachment = serde_json::json!({
        "role": "user",
        "content": [
            {"type": "text", "text": "用户上传的截图"},
            {"type": "image_url", "image_url": {"url": "data:image/png;base64,HISTORY"}}
        ]
    });
    let tool_image = || {
        serde_json::json!({
            "role": "user",
            "content": [
                {"type": "text", "text": TOOL_IMAGE_NOTE},
                {"type": "image_url", "image_url": {"url": "data:image/png;base64,TOOL"}}
            ]
        })
    };
    let mut msgs = vec![history_attachment.clone()];
    for _ in 0..3 {
        msgs.push(tool_image());
    }
    prune_old_tool_images(&mut msgs, 2);
    assert_eq!(
        msgs[0], history_attachment,
        "聊天历史附件不是工具附图，必须原样保留"
    );
    assert_eq!(msgs[1]["content"], "〔较早的工具截图已省略，避免重复发送〕");
    assert!(msgs[2]["content"].is_array(), "最近第 1 张工具图保留");
    assert!(msgs[3]["content"].is_array(), "最近第 2 张工具图保留");
    // 未超过保留数时零改写
    let before = msgs.clone();
    prune_old_tool_images(&mut msgs, 2);
    assert_eq!(msgs, before);
}
