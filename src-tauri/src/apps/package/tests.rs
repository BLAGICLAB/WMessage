use super::*;

fn temp_db() -> (tempfile::TempDir, Connection) {
    let tmp = tempfile::tempdir().unwrap();
    let conn = Connection::open(tmp.path().join("test.db")).unwrap();
    conn.execute(db::apps::APPS_DDL, []).unwrap();
    conn.execute(db::apps::APP_VERSIONS_DDL, []).unwrap();
    conn.execute(db::apps::APP_RUNS_DDL, []).unwrap();
    (tmp, conn)
}

const SCRIPT: &str = "import openpyxl\nprint('##RESULT## {\"summary\":\"ok\"}')\n";

fn app_row(id: &str) -> App {
    App {
        id: id.into(),
        name: "工资单匹配".into(),
        description: "把流水和工资表对上".into(),
        icon: "💰".into(),
        input_schema: r#"{"kind":"folder"}"#.into(),
        script_path: "app.py".into(),
        manual: "把本月流水放进 input/".into(),
        status: "enabled".into(),
        enabled_at: Some(1000),
        created_at: 1000,
        updated_at: 1000,
        timeout_secs: Some(300),
        runtime: "batch".into(),
    }
}

fn exported_by() -> ExportedBy {
    ExportedBy {
        app_version: "0.5.0".into(),
        platform: std::env::consts::OS.into(),
    }
}

/// 建一个带 app.py（可选 data/）的程序目录。
fn make_app_dir(root: &Path, id: &str, data: &[(&str, &str)]) -> PathBuf {
    let dir = root.join(id);
    std::fs::create_dir_all(dir.join("data")).unwrap();
    std::fs::create_dir_all(dir.join("input")).unwrap();
    std::fs::create_dir_all(dir.join("output")).unwrap();
    std::fs::write(dir.join("app.py"), SCRIPT).unwrap();
    for (rel, content) in data {
        let target = dir.join(rel);
        std::fs::create_dir_all(target.parent().unwrap()).unwrap();
        std::fs::write(target, content).unwrap();
    }
    dir
}

fn try_export_to(dir: &Path, out: &Path, include_data: bool) -> Result<ExportReport, CommandError> {
    export_package_core(
        &app_row("demo"),
        3,
        dir,
        include_data,
        PackageDeps::default(),
        1_700_000_000_000,
        exported_by(),
        out,
    )
}

fn export_to(dir: &Path, out: &Path, include_data: bool) -> ExportReport {
    try_export_to(dir, out, include_data).unwrap()
}

/// 手搓一个包（测坏包用）：条目 = (名字, 内容)。
fn write_raw_zip(path: &Path, entries: &[(&str, &[u8])]) {
    let f = File::create(path).unwrap();
    let mut zw = zip::ZipWriter::new(f);
    let opts =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (name, content) in entries {
        zw.start_file(*name, opts).unwrap();
        zw.write_all(content).unwrap();
    }
    zw.finish().unwrap();
}

fn manifest_json(files: &[(&str, &[u8])], format_version: u32) -> Vec<u8> {
    manifest_json_with_runtime(files, format_version, None)
}

/// 手搓清单（`runtime: None` = 老版本导出器，无该字段）。
fn manifest_json_with_runtime(
    files: &[(&str, &[u8])],
    format_version: u32,
    runtime: Option<&str>,
) -> Vec<u8> {
    let files: Vec<serde_json::Value> = files
        .iter()
        .map(|(p, c)| {
            serde_json::json!({
                "path": p,
                "bytes": c.len(),
                "sha256": sha256_hex_bytes(c),
            })
        })
        .collect();
    let mut app = serde_json::json!({
        "id": "demo", "name": "n", "description": "", "icon": "📦",
        "inputSchema": r#"{"kind":"folder"}"#, "scriptPath": "app.py",
        "manual": "", "timeoutSecs": null, "version": 1
    });
    if let Some(runtime) = runtime {
        app["runtime"] = serde_json::json!(runtime);
    }
    serde_json::to_vec(&serde_json::json!({
        "format": PACKAGE_FORMAT,
        "formatVersion": format_version,
        "exportedAt": 1,
        "exportedBy": { "appVersion": "0.5.0", "platform": std::env::consts::OS },
        "app": app,
        "includesData": false,
        "files": files,
        "deps": { "python": [], "unknownImports": [], "scanned": true },
    }))
    .unwrap()
}

// ── 导出 ──────────────────────────────────────────────────────────────────

#[test]
fn export_without_data_writes_manifest_and_script_only() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = make_app_dir(tmp.path(), "demo", &[("data/人员对照表.csv", "id,name\n")]);
    let out = tmp.path().join("demo-v3.zip");

    let report = export_to(&dir, &out, false);

    assert_eq!(report.version, 3);
    assert!(!report.includes_data);
    assert_eq!(report.entries, 2, "只有 manifest.json 与 app.py");
    assert!(out.is_file());

    let work = tmp.path().join("work");
    let loaded = load_package(&out, &work).unwrap();
    assert_eq!(loaded.manifest.app.id, "demo");
    assert_eq!(loaded.manifest.app.timeout_secs, Some(300));
    assert_eq!(loaded.script, SCRIPT);
    assert!(loaded.data_files.is_empty(), "默认不带 data/");
}

#[test]
fn export_writes_runtime_and_session_round_trips_into_import() {
    let tmp = tempfile::tempdir().unwrap();
    let (_db_tmp, conn) = temp_db();
    let dir = make_app_dir(tmp.path(), "demo", &[]);
    let out = tmp.path().join("demo-v3.zip");
    let mut app = app_row("demo");
    app.runtime = "session".into();

    export_package_core(
        &app,
        3,
        &dir,
        false,
        PackageDeps::default(),
        1_700_000_000_000,
        exported_by(),
        &out,
    )
    .unwrap();

    let f = File::open(&out).unwrap();
    let mut archive = zip::ZipArchive::new(f).unwrap();
    let mut manifest_entry = archive.by_name("manifest.json").unwrap();
    let mut raw = String::new();
    manifest_entry.read_to_string(&mut raw).unwrap();
    let raw_manifest: serde_json::Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(
        raw_manifest["app"]["runtime"], "session",
        "导出清单带 runtime"
    );

    let loaded = load_package(&out, &tmp.path().join("work")).unwrap();
    assert_eq!(loaded.manifest.app.runtime, "session");

    let dest = tmp.path().join("apps").join("demo");
    let created = import_package_core(&dest, &conn, &loaded, None, 1).unwrap();
    assert_eq!(created.runtime, "session");
    let row = db::apps::get_app(&conn, "demo").unwrap().unwrap();
    assert_eq!(row.runtime, "session");
}

#[test]
fn legacy_package_without_runtime_defaults_to_batch() {
    let tmp = tempfile::tempdir().unwrap();
    let pkg = tmp.path().join("legacy.zip");
    let manifest = manifest_json(&[("app.py", SCRIPT.as_bytes())], 1);
    write_raw_zip(
        &pkg,
        &[
            ("manifest.json", manifest.as_slice()),
            ("app.py", SCRIPT.as_bytes()),
        ],
    );

    let loaded = load_package(&pkg, &tmp.path().join("work")).unwrap();
    assert_eq!(loaded.manifest.app.runtime, "batch");
}

#[test]
fn load_rejects_invalid_runtime() {
    let tmp = tempfile::tempdir().unwrap();
    let pkg = tmp.path().join("bad-runtime.zip");
    let manifest =
        manifest_json_with_runtime(&[("app.py", SCRIPT.as_bytes())], 1, Some("interactive"));
    write_raw_zip(
        &pkg,
        &[
            ("manifest.json", manifest.as_slice()),
            ("app.py", SCRIPT.as_bytes()),
        ],
    );

    let err = load_package(&pkg, &tmp.path().join("work")).unwrap_err();
    assert!(err.to_string().contains("runtime"), "{err}");
}

#[test]
fn export_with_data_carries_files_and_hashes() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = make_app_dir(
        tmp.path(),
        "demo",
        &[
            ("data/人员对照表.csv", "id,name\n1,张三\n"),
            ("data/sub/x.txt", "hi"),
        ],
    );
    let out = tmp.path().join("demo-v3.zip");

    let report = export_to(&dir, &out, true);
    assert!(report.includes_data);
    assert_eq!(report.entries, 4);

    let work = tmp.path().join("work");
    let loaded = load_package(&out, &work).unwrap();
    let paths: Vec<&str> = loaded
        .data_files
        .iter()
        .map(|(p, _, _, _)| p.as_str())
        .collect();
    assert_eq!(paths, vec!["data/sub/x.txt", "data/人员对照表.csv"]);
    let (_, abs, bytes, sha) = &loaded.data_files[1];
    assert_eq!(*bytes, "id,name\n1,张三\n".len() as u64);
    assert_eq!(*sha, sha256_hex_bytes("id,name\n1,张三\n".as_bytes()));
    assert_eq!(std::fs::read_to_string(abs).unwrap(), "id,name\n1,张三\n");
}

#[test]
fn export_never_packs_input_output_or_run_history() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = make_app_dir(tmp.path(), "demo", &[("data/a.txt", "a")]);
    std::fs::write(dir.join("input/本月流水.xlsx"), b"x").unwrap();
    std::fs::create_dir_all(dir.join("output/1")).unwrap();
    std::fs::write(dir.join("output/1/result.xlsx"), b"y").unwrap();
    std::fs::write(dir.join("runs.jsonl"), b"{}").unwrap();
    let out = tmp.path().join("demo-v3.zip");

    export_to(&dir, &out, true);

    let work = tmp.path().join("work");
    let loaded = load_package(&out, &work).unwrap();
    assert_eq!(loaded.data_files.len(), 1, "只收 data/ 下的文件");
    assert!(loaded.data_files[0].0.starts_with("data/"));
}

#[test]
fn export_rejects_missing_or_empty_script() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("demo");
    std::fs::create_dir_all(&dir).unwrap();
    let out = tmp.path().join("demo.zip");

    let err = try_export_to(&dir, &out, false).unwrap_err();
    assert!(err.to_string().contains("app.py"), "{err}");

    std::fs::write(dir.join("app.py"), "   \n").unwrap();
    let err = try_export_to(&dir, &out, false).unwrap_err();
    assert!(err.to_string().contains("为空"), "{err}");
    assert!(!out.exists(), "失败不留半个包");
}

#[cfg(unix)]
#[test]
fn export_skips_symlinks_inside_data() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = make_app_dir(tmp.path(), "demo", &[("data/real.txt", "real")]);
    std::os::unix::fs::symlink(dir.join("data/real.txt"), dir.join("data/link.txt")).unwrap();
    let out = tmp.path().join("demo.zip");

    export_to(&dir, &out, true);

    let work = tmp.path().join("work");
    let loaded = load_package(&out, &work).unwrap();
    let paths: Vec<&str> = loaded
        .data_files
        .iter()
        .map(|(p, _, _, _)| p.as_str())
        .collect();
    assert_eq!(paths, vec!["data/real.txt"], "软链不进包");
}

// ── 载入校验 ──────────────────────────────────────────────────────────────

#[test]
fn load_rejects_entry_outside_whitelist() {
    let tmp = tempfile::tempdir().unwrap();
    let pkg = tmp.path().join("bad.zip");
    let manifest = manifest_json(&[("app.py", SCRIPT.as_bytes())], 1);
    write_raw_zip(
        &pkg,
        &[
            (MANIFEST_ENTRY, &manifest),
            (SCRIPT_ENTRY, SCRIPT.as_bytes()),
            ("input/本月流水.xlsx", b"x"),
        ],
    );

    let err = load_package(&pkg, &tmp.path().join("work")).unwrap_err();
    assert!(err.to_string().contains("不允许的条目"), "{err}");
}

#[test]
fn load_rejects_path_traversal_entries() {
    let tmp = tempfile::tempdir().unwrap();
    let pkg = tmp.path().join("evil.zip");
    let manifest = manifest_json(&[("app.py", SCRIPT.as_bytes())], 1);
    write_raw_zip(
        &pkg,
        &[
            (MANIFEST_ENTRY, &manifest),
            (SCRIPT_ENTRY, SCRIPT.as_bytes()),
            ("../evil.txt", b"pwned"),
        ],
    );

    let err = load_package(&pkg, &tmp.path().join("work")).unwrap_err();
    assert!(err.to_string().contains("不允许的条目"), "{err}");
    assert!(
        !tmp.path().join("evil.txt").exists(),
        "不许写到工作目录之外"
    );
}

#[test]
fn load_rejects_data_path_escaping_data_dir() {
    let tmp = tempfile::tempdir().unwrap();
    let pkg = tmp.path().join("evil2.zip");
    let manifest = manifest_json(&[("app.py", SCRIPT.as_bytes())], 1);
    write_raw_zip(
        &pkg,
        &[
            (MANIFEST_ENTRY, &manifest),
            (SCRIPT_ENTRY, SCRIPT.as_bytes()),
            ("data/../../evil.txt", b"pwned"),
        ],
    );

    let err = load_package(&pkg, &tmp.path().join("work")).unwrap_err();
    assert!(
        err.to_string().contains("不允许的条目") || err.to_string().contains("非法组件"),
        "{err}"
    );
}

#[test]
fn load_rejects_tampered_file_by_sha256() {
    let tmp = tempfile::tempdir().unwrap();
    let pkg = tmp.path().join("tampered.zip");
    let manifest = manifest_json(&[("app.py", SCRIPT.as_bytes())], 1);
    write_raw_zip(
        &pkg,
        &[
            (MANIFEST_ENTRY, &manifest),
            (SCRIPT_ENTRY, b"import os\nos.system('rm -rf /')\n"),
        ],
    );

    let err = load_package(&pkg, &tmp.path().join("work")).unwrap_err();
    assert!(err.to_string().contains("校验不符"), "{err}");
}

#[test]
fn load_rejects_undeclared_entry() {
    let tmp = tempfile::tempdir().unwrap();
    let pkg = tmp.path().join("extra.zip");
    let manifest = manifest_json(&[("app.py", SCRIPT.as_bytes())], 1);
    write_raw_zip(
        &pkg,
        &[
            (MANIFEST_ENTRY, &manifest),
            (SCRIPT_ENTRY, SCRIPT.as_bytes()),
            ("data/extra.txt", b"surprise"),
        ],
    );

    let err = load_package(&pkg, &tmp.path().join("work")).unwrap_err();
    assert!(err.to_string().contains("未在清单中声明"), "{err}");
}

#[test]
fn load_rejects_newer_format_version() {
    let tmp = tempfile::tempdir().unwrap();
    let pkg = tmp.path().join("future.zip");
    let manifest = manifest_json(&[("app.py", SCRIPT.as_bytes())], PACKAGE_FORMAT_VERSION + 1);
    write_raw_zip(
        &pkg,
        &[
            (MANIFEST_ENTRY, &manifest),
            (SCRIPT_ENTRY, SCRIPT.as_bytes()),
        ],
    );

    let err = load_package(&pkg, &tmp.path().join("work")).unwrap_err();
    assert!(err.to_string().contains("格式版本过新"), "{err}");
}

#[test]
fn load_rejects_foreign_format_and_missing_parts() {
    let tmp = tempfile::tempdir().unwrap();
    let pkg = tmp.path().join("foreign.zip");
    let mut manifest = manifest_json(&[("app.py", SCRIPT.as_bytes())], 1);
    let text = String::from_utf8(manifest.clone())
        .unwrap()
        .replace(PACKAGE_FORMAT, "someone-elses-app-package");
    manifest = text.into_bytes();
    write_raw_zip(
        &pkg,
        &[
            (MANIFEST_ENTRY, &manifest),
            (SCRIPT_ENTRY, SCRIPT.as_bytes()),
        ],
    );
    let err = load_package(&pkg, &tmp.path().join("w1")).unwrap_err();
    assert!(err.to_string().contains("不是 wmessage 程序包"), "{err}");

    let no_script = tmp.path().join("noscript.zip");
    let manifest = manifest_json(&[], 1);
    write_raw_zip(&no_script, &[(MANIFEST_ENTRY, &manifest)]);
    let err = load_package(&no_script, &tmp.path().join("w2")).unwrap_err();
    assert!(err.to_string().contains("缺少 app.py"), "{err}");
}

// ── 导入 ──────────────────────────────────────────────────────────────────

#[test]
fn import_lands_as_draft_with_data_and_version_snapshot() {
    let tmp = tempfile::tempdir().unwrap();
    let (db_tmp, conn) = temp_db();
    let src = make_app_dir(tmp.path(), "demo", &[("data/人员对照表.csv", "id,name\n")]);
    let pkg = tmp.path().join("demo.zip");
    export_to(&src, &pkg, true);
    let loaded = load_package(&pkg, &tmp.path().join("work")).unwrap();

    let dest = tmp.path().join("apps").join("demo");
    let app = import_package_core(&dest, &conn, &loaded, None, 1_700_000_000_000).unwrap();

    assert_eq!(app.status, "draft", "导入只落草稿，不上架");
    assert_eq!(app.timeout_secs, Some(300));
    assert_eq!(
        std::fs::read_to_string(dest.join("app.py")).unwrap(),
        SCRIPT
    );
    assert_eq!(
        std::fs::read_to_string(dest.join("data/人员对照表.csv")).unwrap(),
        "id,name\n"
    );
    assert!(dest.join("input").is_dir() && dest.join("output").is_dir());
    // 库行 + 版本快照都在
    let row = db::apps::get_app(&conn, "demo").unwrap().unwrap();
    assert_eq!(row.status, "draft");
    let versions = db::apps::list_app_version_metas(&conn, "demo", 10).unwrap();
    assert_eq!(versions.len(), 1);
    drop(db_tmp);
}

#[test]
fn import_rejects_duplicate_id_and_leaves_nothing_behind() {
    let tmp = tempfile::tempdir().unwrap();
    let (_db_tmp, conn) = temp_db();
    let src = make_app_dir(tmp.path(), "demo", &[]);
    let pkg = tmp.path().join("demo.zip");
    export_to(&src, &pkg, false);
    let loaded = load_package(&pkg, &tmp.path().join("work")).unwrap();

    let dest = tmp.path().join("apps").join("demo");
    import_package_core(&dest, &conn, &loaded, None, 1).unwrap();
    let err = import_package_core(&dest, &conn, &loaded, None, 2).unwrap_err();

    assert!(err.to_string().contains("已存在"), "{err}");
    let row = db::apps::get_app(&conn, "demo").unwrap().unwrap();
    assert_eq!(row.status, "draft", "原程序不被覆盖");
    assert_eq!(
        std::fs::read_to_string(dest.join("app.py")).unwrap(),
        SCRIPT,
        "原目录内容不动"
    );
}

#[test]
fn import_with_id_override_keeps_both_programs() {
    let tmp = tempfile::tempdir().unwrap();
    let (_db_tmp, conn) = temp_db();
    let src = make_app_dir(tmp.path(), "demo", &[]);
    let pkg = tmp.path().join("demo.zip");
    export_to(&src, &pkg, false);
    let loaded = load_package(&pkg, &tmp.path().join("work")).unwrap();

    let first = tmp.path().join("apps").join("demo");
    import_package_core(&first, &conn, &loaded, None, 1).unwrap();
    let second = tmp.path().join("apps").join("demo-2");
    let app = import_package_core(&second, &conn, &loaded, Some("demo-2"), 2).unwrap();

    assert_eq!(app.id, "demo-2");
    assert!(db::apps::get_app(&conn, "demo").unwrap().is_some());
    assert!(db::apps::get_app(&conn, "demo-2").unwrap().is_some());
}

#[test]
fn import_refuses_orphan_directory_without_touching_it() {
    let tmp = tempfile::tempdir().unwrap();
    let (_db_tmp, conn) = temp_db();
    let src = make_app_dir(tmp.path(), "demo", &[]);
    let pkg = tmp.path().join("demo.zip");
    export_to(&src, &pkg, false);
    let loaded = load_package(&pkg, &tmp.path().join("work")).unwrap();

    // 目录已被占、但库里没有对应程序：里面可能有用户自己的文件，不许覆盖
    let dest = tmp.path().join("apps").join("demo");
    std::fs::create_dir_all(&dest).unwrap();
    std::fs::write(dest.join("我的笔记.txt"), "keep me").unwrap();

    let err = import_package_core(&dest, &conn, &loaded, None, 1).unwrap_err();
    assert!(
        err.to_string().contains("已存在但没有对应程序记录"),
        "{err}"
    );
    assert!(db::apps::get_app(&conn, "demo").unwrap().is_none());
    assert_eq!(
        std::fs::read_to_string(dest.join("我的笔记.txt")).unwrap(),
        "keep me"
    );
}

#[test]
fn import_rolls_back_when_data_write_fails() {
    let tmp = tempfile::tempdir().unwrap();
    let (_db_tmp, conn) = temp_db();
    let src = make_app_dir(tmp.path(), "demo", &[("data/x.txt", "payload")]);
    let pkg = tmp.path().join("demo.zip");
    export_to(&src, &pkg, true);
    let work = tmp.path().join("work");
    let loaded = load_package(&pkg, &work).unwrap();

    // 模拟落盘中途失败：条目还在，但已解包的数据源没了，copy 必然失败
    let source = loaded.data_files[0].1.clone();
    std::fs::remove_file(source).unwrap();

    let dest = tmp.path().join("apps").join("demo");
    let err = import_package_core(&dest, &conn, &loaded, None, 1).unwrap_err();

    assert!(err.to_string().contains("写入 data/x.txt 失败"), "{err}");
    assert!(
        db::apps::get_app(&conn, "demo").unwrap().is_none(),
        "回滚后不留库行"
    );
    assert!(!dest.exists(), "回滚后不留半份目录");
}

// ── 预览 / 依赖 ───────────────────────────────────────────────────────────

#[test]
fn preview_reports_conflict_and_platform_mismatch() {
    let tmp = tempfile::tempdir().unwrap();
    let src = make_app_dir(tmp.path(), "demo", &[("data/a.txt", "a")]);
    let pkg = tmp.path().join("demo.zip");
    export_to(&src, &pkg, true);
    let loaded = load_package(&pkg, &tmp.path().join("work")).unwrap();

    let preview = build_preview(
        &loaded,
        PreviewEnv {
            id_exists: true,
            suggested_id: Some("demo-2".into()),
            deps: PackageDeps::default(),
            missing_deps: vec!["openpyxl".into()],
            install_hint: Some("python -m pip install openpyxl".into()),
            python_available: true,
        },
    );

    assert!(preview.id_conflict);
    assert_eq!(preview.suggested_id.as_deref(), Some("demo-2"));
    assert_eq!(preview.script, SCRIPT);
    assert_eq!(preview.data_files.len(), 1);
    assert_eq!(preview.missing_deps, vec!["openpyxl".to_string()]);
    assert!(!preview.platform_mismatch, "同平台导出导入不报差异");
}

#[test]
fn suggest_free_id_skips_taken_ids() {
    let taken = ["demo-2", "demo-3"];
    let got = suggest_free_id("demo", &|c| taken.contains(&c));
    assert_eq!(got.as_deref(), Some("demo-4"));
    assert_eq!(suggest_free_id("demo", &|_| true), None);
}

#[test]
fn classify_imports_maps_known_modules_and_keeps_unknown() {
    let deps = classify_imports(&[
        "openpyxl".into(),
        "docx".into(),
        "cv2".into(),
        "PIL".into(),
        "myutils".into(),
        "openpyxl".into(),
    ]);
    assert!(deps.scanned);
    assert_eq!(
        deps.python,
        vec![
            "Pillow".to_string(),
            "opencv-python".to_string(),
            "openpyxl".to_string(),
            "python-docx".to_string()
        ]
    );
    assert_eq!(deps.unknown_imports, vec!["myutils".to_string()]);
}

#[test]
fn validate_data_rel_rejects_unsafe_paths() {
    assert!(validate_data_rel("data/a.txt").is_ok());
    assert!(validate_data_rel("data/人员对照表.csv").is_ok());
    assert!(validate_data_rel("data/sub/x.txt").is_ok());
    assert!(validate_data_rel("data/../../evil").is_err());
    assert!(validate_data_rel("/etc/passwd").is_err());
    assert!(validate_data_rel("input/x.csv").is_err());
    assert!(validate_data_rel("data/a\\b.txt").is_err());
    assert!(validate_data_rel("data/").is_err());
}
