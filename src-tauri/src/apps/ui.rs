//! 程序 session 声明式 UI 的宿主侧清洗：安全边界 + 可转发动作集。
//!
//! 设计稿：`docs/APPS-WORKSPACE-REDESIGN-2026-12-15.md` §3.3。
//! 节点白名单 8 种（text / input / button / card / table / list / progress /
//! file）；这里只做安全相关处理，渲染在宿主前端按数据做（不解析 HTML、不执行
//! 任意代码）。核心两条：
//! - `file.path` 只允许本次 `output/<run_id>/` 内的相对路径，越界节点被替换为
//!   拒绝提示（不把越界路径交给前端）；
//! - 动作只转发当前 UI 声明过的（button/input 的 `action`，缺省用节点 `id`）。

use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};

use serde_json::{json, Map, Value};

/// 动作名长度上限（字符）
pub const MAX_ACTION_NAME_CHARS: usize = 64;

/// 越界 file 节点被替换后的提示文本（不把原始路径回显给前端）
pub const REJECTED_FILE_TEXT: &str = "⛔ 已拒绝越界的文件路径";

/// 清洗一整个 `nodes` 数组：非数组 → 空数组并记一次拒绝；非对象/缺 type 的节点
/// 剔除并记拒绝；`card.children` 递归清洗；`file.path` 越界替换为拒绝提示。
/// 返回 `(清洗后的 nodes, 被拒/被替换的节点数)`。
pub fn sanitize_nodes(nodes: &Value, output_dir: &Path) -> (Value, usize) {
    let Some(arr) = nodes.as_array() else {
        return (Value::Array(Vec::new()), 1);
    };
    let mut rejected = 0usize;
    let out = arr
        .iter()
        .filter_map(|node| sanitize_node(node, output_dir, &mut rejected))
        .collect();
    (Value::Array(out), rejected)
}

fn sanitize_node(node: &Value, output_dir: &Path, rejected: &mut usize) -> Option<Value> {
    let Some(obj) = node.as_object() else {
        *rejected += 1;
        return None;
    };
    let Some(ty) = obj.get("type").and_then(|t| t.as_str()) else {
        *rejected += 1;
        return None;
    };
    match ty {
        "file" => Some(sanitize_file_node(obj, output_dir, rejected)),
        "card" => {
            let mut cloned = obj.clone();
            if let Some(children) = obj.get("children") {
                let (clean, n) = sanitize_nodes(children, output_dir);
                *rejected += n;
                cloned.insert("children".to_string(), clean);
            }
            Some(Value::Object(cloned))
        }
        // 白名单其余类型与未知类型原样保留：未知节点由前端降级为纯文本
        _ => Some(node.clone()),
    }
}

fn sanitize_file_node(obj: &Map<String, Value>, output_dir: &Path, rejected: &mut usize) -> Value {
    let raw = obj.get("path").and_then(|p| p.as_str());
    match raw.map(|r| validate_output_rel_path(output_dir, r)) {
        Some(Ok(normalized)) => {
            let mut cloned = obj.clone();
            cloned.insert("path".to_string(), Value::String(normalized));
            Value::Object(cloned)
        }
        _ => {
            *rejected += 1;
            json!({ "type": "text", "text": REJECTED_FILE_TEXT })
        }
    }
}

/// 校验 `file.path`：只允许相对路径、无 `..`、无绝对/盘符前缀；解析结果（含已存在
/// 祖先的 canonicalize）必须落在 `output_dir` 内。通过返回规范化后的相对路径
/// （正斜杠分隔），供前端展示与再次打开时复用。
pub fn validate_output_rel_path(output_dir: &Path, raw: &str) -> Result<String, String> {
    if raw.trim().is_empty() {
        return Err("文件路径为空".into());
    }
    if raw.contains('\0') {
        return Err("文件路径包含非法字符".into());
    }
    let p = Path::new(raw);
    if p.is_absolute() {
        return Err("不允许绝对路径".into());
    }
    let mut parts: Vec<&str> = Vec::new();
    for comp in p.components() {
        match comp {
            Component::Normal(seg) => {
                let s = seg
                    .to_str()
                    .ok_or_else(|| "文件路径不是合法 UTF-8".to_string())?;
                parts.push(s);
            }
            Component::CurDir => {}
            Component::ParentDir => return Err("不允许 .. 路径片段".into()),
            Component::RootDir | Component::Prefix(_) => return Err("不允许绝对路径".into()),
        }
    }
    if parts.is_empty() {
        return Err("文件路径为空".into());
    }
    let rel = parts.join("/");
    ensure_within_output(output_dir, &output_dir.join(&rel))?;
    Ok(rel)
}

/// 校验候选路径（含未创建文件）在 output_dir 内：从最深已存在祖先 canonicalize，
/// 必须以 canonical 的 output_dir 为前缀——拦掉 symlink 逃逸。
fn ensure_within_output(output_dir: &Path, candidate: &Path) -> Result<(), String> {
    let canon_out =
        std::fs::canonicalize(output_dir).map_err(|_| "产物目录不存在或不可访问".to_string())?;
    let mut probe: PathBuf = candidate.to_path_buf();
    loop {
        if probe.exists() {
            let canon =
                std::fs::canonicalize(&probe).map_err(|e| format!("解析文件路径失败：{e}"))?;
            if !canon.starts_with(&canon_out) {
                return Err("文件路径越界（不在本次产物目录内）".into());
            }
            return Ok(());
        }
        match probe.parent() {
            Some(parent) if parent != probe => probe = parent.to_path_buf(),
            _ => return Err("文件路径无法解析".into()),
        }
    }
}

/// 节点声明的动作名：`action` 非空取它，否则取 `id`；超长/空返回 None。
pub fn action_name_of(node: &Map<String, Value>) -> Option<String> {
    let pick = |key: &str| {
        node.get(key)
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
    };
    let name = pick("action").or_else(|| pick("id"))?;
    if name.chars().count() > MAX_ACTION_NAME_CHARS {
        return None;
    }
    Some(name.to_string())
}

/// 收集当前 UI 树里声明过的动作名（只递归 card.children，未知节点不渲染也不收）。
pub fn collect_allowed_actions(nodes: &Value) -> HashSet<String> {
    let mut out = HashSet::new();
    let Some(arr) = nodes.as_array() else {
        return out;
    };
    for node in arr {
        collect_node_actions(node, &mut out);
    }
    out
}

fn collect_node_actions(node: &Value, out: &mut HashSet<String>) {
    let Some(obj) = node.as_object() else {
        return;
    };
    match obj.get("type").and_then(|t| t.as_str()) {
        Some("button") | Some("input") => {
            if let Some(name) = action_name_of(obj) {
                out.insert(name);
            }
        }
        Some("card") => {
            if let Some(Value::Array(children)) = obj.get("children") {
                for child in children {
                    collect_node_actions(child, out);
                }
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn out_dir() -> (tempfile::TempDir, PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        let out = tmp.path().join("output").join("7");
        std::fs::create_dir_all(&out).unwrap();
        (tmp, out)
    }

    #[test]
    fn collect_actions_from_buttons_and_inputs_with_id_fallback() {
        let nodes = json!([
            {"type": "text", "text": "hi"},
            {"type": "button", "id": "go", "label": "开始"},
            {"type": "button", "id": "b2", "action": "  submit  ", "label": "提交"},
            {"type": "input", "id": "answer", "kind": "select", "options": ["A", "B"]},
            {"type": "card", "title": "组", "children": [
                {"type": "input", "id": "name", "action": "rename"}
            ]},
            {"type": "future", "id": "ignored", "action": "nope"}
        ]);
        let actions = collect_allowed_actions(&nodes);
        assert!(actions.contains("go"));
        assert!(actions.contains("submit"), "action 字段 trim 后生效");
        assert!(actions.contains("answer"), "input 缺省用 id");
        assert!(actions.contains("rename"));
        assert!(!actions.contains("ignored"), "未知节点不产生可转发动作");
    }

    #[test]
    fn action_name_rejects_empty_and_overlong() {
        let mut m = Map::new();
        assert_eq!(action_name_of(&m), None);
        m.insert("id".into(), json!("   "));
        assert_eq!(action_name_of(&m), None);
        m.insert("id".into(), json!("a".repeat(MAX_ACTION_NAME_CHARS + 1)));
        assert_eq!(action_name_of(&m), None);
    }

    #[test]
    fn file_node_with_relative_path_inside_output_is_normalized() {
        let (_tmp, out) = out_dir();
        let nodes = json!([
            {"type": "file", "path": "./sub//report.csv", "label": "报表"},
            {"type": "card", "title": "产物", "children": [
                {"type": "file", "path": "data/a.txt"}
            ]}
        ]);
        let (clean, rejected) = sanitize_nodes(&nodes, &out);
        assert_eq!(rejected, 0);
        assert_eq!(clean[0]["path"], "sub/report.csv");
        assert_eq!(clean[1]["children"][0]["path"], "data/a.txt");
    }

    #[test]
    fn file_node_outside_output_is_replaced_with_refusal_text() {
        let (_tmp, out) = out_dir();
        let bad_paths = [
            "../secret.txt",
            "/etc/passwd",
            "sub/../../escape.txt",
            "",
            ".",
        ];
        for bad in bad_paths {
            let nodes = json!([{"type": "file", "path": bad, "label": "x"}]);
            let (clean, rejected) = sanitize_nodes(&nodes, &out);
            assert_eq!(rejected, 1, "越界路径必须被拒：{bad}");
            let node = &clean[0];
            assert_eq!(node["type"], "text");
            assert_eq!(node["text"], REJECTED_FILE_TEXT);
            assert!(
                !node.to_string().contains(bad) || bad.is_empty(),
                "拒绝节点不带回原始路径：{node}"
            );
        }
        // 缺 path / path 非字符串同样拒
        for node in [
            json!({"type": "file"}),
            json!({"type": "file", "path": 123}),
        ] {
            let (clean, rejected) = sanitize_nodes(&json!([node]), &out);
            assert_eq!(rejected, 1);
            assert_eq!(clean[0]["type"], "text");
        }
    }

    #[cfg(unix)]
    #[test]
    fn file_node_rejects_symlink_escape() {
        let (tmp, out) = out_dir();
        let outside = tmp.path().join("outside");
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("secret.txt"), "secret").unwrap();
        std::os::unix::fs::symlink(&outside, out.join("link")).unwrap();

        // 已存在目标通过 symlink 逃逸
        let (clean, rejected) =
            sanitize_nodes(&json!([{"type": "file", "path": "link/secret.txt"}]), &out);
        assert_eq!(rejected, 1);
        assert_eq!(clean[0]["type"], "text");

        // 尚不存在的文件经 symlink 父目录逃逸也要拦
        let (clean, rejected) =
            sanitize_nodes(&json!([{"type": "file", "path": "link/new.txt"}]), &out);
        assert_eq!(rejected, 1);
        assert_eq!(clean[0]["type"], "text");
    }

    #[test]
    fn malformed_nodes_and_children_are_rejected_safely() {
        let (_tmp, out) = out_dir();
        let (clean, rejected) = sanitize_nodes(&json!({"not": "array"}), &out);
        assert_eq!(rejected, 1);
        assert_eq!(clean, json!([]));

        let (clean, rejected) = sanitize_nodes(
            &json!([
                "str",
                42,
                {"no_type": true},
                {"type": "card", "children": {"not": "array"}}
            ]),
            &out,
        );
        assert_eq!(rejected, 4);
        assert_eq!(clean.as_array().unwrap().len(), 1);
        assert_eq!(clean[0]["type"], "card");
        assert_eq!(clean[0]["children"], json!([]));
    }

    #[test]
    fn unknown_node_type_is_preserved_for_frontend_degradation() {
        let (_tmp, out) = out_dir();
        let nodes = json!([{"type": "chart", "series": [1, 2]}]);
        let (clean, rejected) = sanitize_nodes(&nodes, &out);
        assert_eq!(rejected, 0);
        assert_eq!(clean, nodes);
    }
}
