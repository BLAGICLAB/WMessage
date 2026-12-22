use super::*;

fn sample_params() -> WordTemplateParams {
    let style = |align: &str, indent: f64| WordTextStyle {
        font_east: "仿宋".into(),
        font_ascii: "仿宋".into(),
        size_half: 32,
        bold: false,
        align: align.into(),
        line_rule: "auto".into(),
        line_line: 360,
        indent_chars: indent,
        before: 0,
        after: 0,
    };
    WordTemplateParams {
        version: 1,
        title: style("center", 0.0),
        body: style("both", 2.0),
        h1: style("left", 0.0),
        h2: style("left", 0.0),
        h3: style("left", 0.0),
    }
}

#[test]
fn params_serde_roundtrip_snake_keys() {
    // 旁车 json / 提取脚本 stdout / 生成入参三方同键（snake_case），
    // 字段名改写会让任何一方静默拿默认值
    let p = sample_params();
    let s = serde_json::to_string(&p).unwrap();
    assert!(s.contains("\"font_east\""), "键名不得改写：{s}");
    assert!(s.contains("\"indent_chars\""), "键名不得改写：{s}");
    let back: WordTemplateParams = serde_json::from_str(&s).unwrap();
    assert_eq!(back, p);
}

#[test]
fn update_renames_docx_json_and_default_marker() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    std::fs::write(dir.join("a.docx"), b"x").unwrap();
    std::fs::write(template_params_path_in(dir, "a"), "{}").unwrap();
    std::fs::write(default_marker_path(dir), "a").unwrap();

    word_template_params_update_in(dir, "a", "b", &sample_params()).unwrap();

    assert!(dir.join("b.docx").exists(), "docx 未改名");
    assert!(!dir.join("a.docx").exists());
    assert!(dir.join("b.json").exists(), "旁车参数未随新名落盘");
    assert!(!template_params_path_in(dir, "a").exists(), "旧旁车残留");
    assert_eq!(
        std::fs::read_to_string(default_marker_path(dir)).unwrap(),
        "b",
        "_default 标记未连带"
    );
    // 落盘的参数可读回且保真
    assert_eq!(
        word_template_params_load_in(dir, "b").unwrap(),
        sample_params()
    );
}

#[test]
fn update_without_rename_keeps_files() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    std::fs::write(dir.join("a.docx"), b"x").unwrap();
    let mut params = sample_params();
    params.body.size_half = 28;
    word_template_params_update_in(dir, "a", "a", &params).unwrap();
    assert!(dir.join("a.docx").exists());
    assert_eq!(
        word_template_params_load_in(dir, "a")
            .unwrap()
            .body
            .size_half,
        28
    );
}

#[test]
fn update_rejects_bad_input() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    std::fs::write(dir.join("a.docx"), b"x").unwrap();
    std::fs::write(dir.join("b.docx"), b"x").unwrap();
    // 空名 / 非法字符 / 不存在的旧模板 / 同名冲突
    assert!(word_template_params_update_in(dir, "a", "  ", &sample_params()).is_err());
    assert!(word_template_params_update_in(dir, "a", "x/y", &sample_params()).is_err());
    assert!(word_template_params_update_in(dir, "a", "..x", &sample_params()).is_err());
    assert!(word_template_params_update_in(dir, "nope", "c", &sample_params()).is_err());
    assert!(word_template_params_update_in(dir, "a", "b", &sample_params()).is_err());
    // 上面全部失败：文件未被误动
    assert!(dir.join("a.docx").exists() && dir.join("b.docx").exists());
}

// ── 旁车缺失自愈与双层落盘 ──

#[test]
fn template_sidecar_pairs_with_docx_and_self_heals() {
    let tmp = tempfile::tempdir().unwrap();
    let docx = tmp.path().join("公文模板.docx");
    std::fs::write(&docx, b"x").unwrap();
    let tpl = docx.to_string_lossy().to_string();
    // 旁车与 docx 同名同目录
    assert_eq!(
        template_sidecar_path(&tpl),
        tmp.path().join("公文模板.json")
    );
    assert!(
        read_template_sidecar(&tpl).is_none(),
        "旁车缺失 → None（走现场重提取分支）"
    );

    let mut params = sample_params();
    params.body.size_half = 28;
    assert!(
        write_template_sidecar(&tpl, &params).is_none(),
        "提取结果写回旁车成功"
    );
    assert!(tmp.path().join("公文模板.json").is_file());
    assert_eq!(read_template_sidecar(&tpl).unwrap(), params);

    // 旁车损坏同样按缺失处理，重提取后覆盖恢复
    std::fs::write(tmp.path().join("公文模板.json"), "{ broken").unwrap();
    assert!(read_template_sidecar(&tpl).is_none());
    params.title.size_half = 44;
    assert!(write_template_sidecar(&tpl, &params).is_none());
    assert_eq!(read_template_sidecar(&tpl).unwrap(), params);

    // 只删旁车保留 docx：下一次提取并落回旁车
    std::fs::remove_file(tmp.path().join("公文模板.json")).unwrap();
    assert!(tmp.path().join("公文模板.docx").exists());
    assert!(read_template_sidecar(&tpl).is_none());
    assert!(write_template_sidecar(&tpl, &sample_params()).is_none());
    assert_eq!(read_template_sidecar(&tpl).unwrap(), sample_params());
}

#[test]
fn write_template_sidecar_reports_failure() {
    let tmp = tempfile::tempdir().unwrap();
    let tpl = tmp.path().join("missing-dir").join("t.docx");
    let err = write_template_sidecar(&tpl.to_string_lossy(), &sample_params());
    assert!(err.is_some(), "写盘失败必须返回原因供调用方记审计");
}

#[test]
fn doc_make_word_wires_sidecar_saved_and_harvested_branches() {
    let src = include_str!("../document.rs");
    let body = src
        .split_once("pub async fn doc_make_word(")
        .expect("doc_make_word 应存在")
        .1
        .split_once("pub async fn doc_make_word_revisions(")
        .expect("doc_make_word 应有下界")
        .0;
    let read = body
        .find("read_template_sidecar(tp)")
        .expect("先读存量旁车");
    let saved = body.find("\"params: saved\"").expect("存量旁车命中分支");
    let harvest = body
        .find("harvest_template_params(&app, Path::new(tp))")
        .expect("缺失时现场重提取");
    let write = body
        .find("write_template_sidecar(tp, &v)")
        .expect("提取结果写回旁车");
    let harvested = body.find("\"params: harvested\"").expect("重提取分支");
    assert!(read < saved, "先读旁车再报 saved");
    assert!(saved < harvest && harvest < write && write < harvested);
    assert!(
        body.contains("doc_make_word 旁车参数落盘失败"),
        "落盘失败要记审计且不阻断生成"
    );
}

#[cfg(unix)]
fn python_docx_ready() -> bool {
    std::process::Command::new("python3")
        .args(["-c", "import docx"])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

/// 真 python 提取脚本 e2e：造一份带标题/正文排版的 .docx → 跑
/// HARVEST_PROTO_SCRIPT 得到参数 → 落旁车 → 删旁车 → 重跑并落回（自愈）。
#[cfg(unix)]
#[test]
fn harvest_script_roundtrip_with_sidecar_self_heal_e2e() {
    if !python_docx_ready() {
        eprintln!("[skip] 无 python3 / python-docx，跳过模板提取 e2e");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let docx = tmp.path().join("样式模板.docx");
    let make_docx = r#"import sys, docx
from docx.enum.text import WD_ALIGN_PARAGRAPH
from docx.shared import Pt
d = docx.Document()
t = d.add_paragraph('文档主标题')
t.alignment = WD_ALIGN_PARAGRAPH.CENTER
r = t.runs[0]
r.bold = True
r.font.size = Pt(22)
d.add_heading('一级标题', level=1)
b = d.add_paragraph('这是一段正文内容，用来让提取器识别正文字号与首行缩进。')
b.paragraph_format.first_line_indent = Pt(24)
d.save(sys.argv[1])"#;
    let st = std::process::Command::new("python3")
        .args(["-c", make_docx, &docx.to_string_lossy()])
        .status()
        .expect("python3 应可执行");
    assert!(st.success(), "造模板 .docx 失败");
    let tpl = docx.to_string_lossy().to_string();
    let run_harvest = || -> WordTemplateParams {
        std::fs::write(
            tmp.path().join("params.json"),
            serde_json::json!({ "template": tpl }).to_string(),
        )
        .unwrap();
        std::fs::write(tmp.path().join("harvest.py"), HARVEST_PROTO_SCRIPT).unwrap();
        let out = std::process::Command::new("python3")
            .arg("harvest.py")
            .current_dir(tmp.path())
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "提取脚本应成功：{}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_str(String::from_utf8_lossy(&out.stdout).trim())
            .expect("提取输出应能解析为 WordTemplateParams")
    };
    let first = run_harvest();
    assert_eq!(
        first.title.size_half, 44,
        "主标题字号应提取到（22pt = 44 半磅）"
    );
    assert!(first.title.bold, "主标题加粗应提取到");
    assert!(write_template_sidecar(&tpl, &first).is_none());
    assert_eq!(read_template_sidecar(&tpl).unwrap(), first);

    // 只删旁车 json（保留 docx）：提取链路重跑并落回旁车
    std::fs::remove_file(tmp.path().join("样式模板.json")).unwrap();
    assert!(read_template_sidecar(&tpl).is_none());
    let again = run_harvest();
    assert_eq!(again, first, "同一模板两次提取结果一致");
    assert!(write_template_sidecar(&tpl, &again).is_none());
    assert_eq!(read_template_sidecar(&tpl).unwrap(), first);
    assert!(docx.exists(), "模板 docx 始终保留");
}
