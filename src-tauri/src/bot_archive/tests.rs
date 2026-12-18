//! 归档工具的纯函数与集成测试。

use super::*;

fn tmpdir() -> tempfile::TempDir {
    tempfile::tempdir().unwrap()
}

/// 造一个 zip：条目名 → 内容（内容为 None 表示目录项）。
fn make_zip(path: &Path, entries: &[(&str, Option<&[u8]>)]) {
    let f = File::create(path).unwrap();
    let mut zw = zip::ZipWriter::new(f);
    let opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for (name, content) in entries {
        match content {
            Some(bytes) => {
                zw.start_file(*name, opts).unwrap();
                zw.write_all(bytes).unwrap();
            }
            None => {
                zw.add_directory(*name, opts).unwrap();
            }
        }
    }
    zw.finish().unwrap();
}

/// 造一个 zip，里面放一个符号链接条目。
///
/// zip crate 的 writer 造不出软链条目——`unix_permissions()` 只保留权限位、
/// 丢掉文件类型位（它自己的测试就钉着这条：「unix_permissions() throws away
/// upper bits」）。所以这里先造普通条目，再手工补中央目录里的外部属性
/// （偏移 38 处的 4 字节 = 类型位|权限位 << 16），还原真实世界里
/// `zip -y` 造出来的软链条目。
fn make_zip_with_symlink(path: &Path, link_name: &str, target: &str) {
    let mut buf: Vec<u8> = Vec::new();
    {
        let mut zw = zip::ZipWriter::new(std::io::Cursor::new(&mut buf));
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        zw.start_file(link_name, opts).unwrap();
        zw.write_all(target.as_bytes()).unwrap();
        zw.finish().unwrap();
    }
    let cd = buf
        .windows(4)
        .position(|w| w == b"PK\x01\x02")
        .expect("中央目录头应存在");
    let attrs: u32 = 0o120777u32 << 16; // S_IFLNK | 0777
    buf[cd + 38..cd + 42].copy_from_slice(&attrs.to_le_bytes());
    std::fs::write(path, &buf).unwrap();
}

/// 造一个 tar.gz：条目名 → 内容。
fn make_targz(path: &Path, entries: &[(&str, &[u8])]) {
    let f = File::create(path).unwrap();
    let enc = flate2::write::GzEncoder::new(f, flate2::Compression::default());
    let mut builder = tar::Builder::new(enc);
    for (name, content) in entries {
        let mut header = tar::Header::new_gnu();
        header.set_size(content.len() as u64);
        header.set_mode(0o644);
        header.set_cksum();
        builder.append_data(&mut header, *name, *content).unwrap();
    }
    builder.into_inner().unwrap().finish().unwrap();
}

/// 造一个 tar.gz，条目名与类型可任意指定（绕开 Builder 对路径的规范化，
/// 用于链接条目与恶意路径用例）。
fn make_targz_raw(path: &Path, entries: &[(&str, tar::EntryType, &[u8], Option<&str>)]) {
    let f = File::create(path).unwrap();
    let enc = flate2::write::GzEncoder::new(f, flate2::Compression::default());
    let mut builder = tar::Builder::new(enc);
    for (name, kind, content, link) in entries {
        let mut header = tar::Header::new_gnu();
        header.set_size(content.len() as u64);
        header.set_mode(0o644);
        header.set_entry_type(*kind);
        if let Some(target) = link {
            header.set_link_name(*target).unwrap();
        }
        let bytes = name.as_bytes();
        assert!(bytes.len() < 100, "raw 名称需短于 100 字节");
        {
            let old = header.as_old_mut();
            old.name = [0u8; 100];
            old.name[..bytes.len()].copy_from_slice(bytes);
        }
        header.set_cksum();
        builder.append(&header, *content).unwrap();
    }
    builder.into_inner().unwrap().finish().unwrap();
}

// ── 路径安全 ──────────────────────────────────────────────────────────

#[test]
fn safe_rel_path_rejects_escapes() {
    assert!(safe_rel_path("../evil.txt").is_none(), ".. 必须拒");
    assert!(
        safe_rel_path("a/../../evil.txt").is_none(),
        "中间 .. 必须拒"
    );
    assert!(safe_rel_path("/etc/passwd").is_none(), "绝对路径必须拒");
    assert!(safe_rel_path("C:\\Windows\\evil").is_none(), "盘符必须拒");
    assert!(safe_rel_path("c:evil").is_none(), "相对盘符也必须拒");
    assert!(safe_rel_path("//server/share/x").is_none(), "UNC 必须拒");
    assert!(
        safe_rel_path("\\\\server\\share\\x").is_none(),
        "反斜杠 UNC 必须拒"
    );
    assert!(
        safe_rel_path("a\\..\\..\\evil").is_none(),
        "反斜杠 .. 必须拒"
    );
    assert!(safe_rel_path("bad\0name").is_none(), "NUL 必须拒");
    assert!(safe_rel_path("bad\nname").is_none(), "控制字符必须拒");
    assert!(safe_rel_path("").is_none());
    assert!(safe_rel_path(".").is_none());
}

#[test]
fn symlink_mode_detection() {
    assert!(is_symlink_mode(Some(0o120777)));
    assert!(is_symlink_mode(Some(0o120000)));
    assert!(!is_symlink_mode(Some(0o100644)), "普通文件不是软链");
    assert!(!is_symlink_mode(Some(0o40755)), "目录不是软链");
    assert!(!is_symlink_mode(None), "无 unix 权限位即无软链");
}

#[test]
fn safe_rel_path_accepts_normal_names() {
    assert_eq!(safe_rel_path("a/b/c.txt"), Some(PathBuf::from("a/b/c.txt")));
    assert_eq!(safe_rel_path("./a.txt"), Some(PathBuf::from("a.txt")));
    assert_eq!(safe_rel_path("a//b.txt"), Some(PathBuf::from("a/b.txt")));
    // 反斜杠当分隔符处理
    assert_eq!(safe_rel_path("a\\b.txt"), Some(PathBuf::from("a/b.txt")));
    // 目录项（尾部斜杠）
    assert_eq!(safe_rel_path("dir/"), Some(PathBuf::from("dir")));
}

// ── 解包 ──────────────────────────────────────────────────────────────

#[test]
fn unpack_writes_files_and_dirs() {
    let d = tmpdir();
    let zip = d.path().join("a.zip");
    make_zip(
        &zip,
        &[
            ("top.txt", Some(b"hello")),
            ("sub/", None),
            ("sub/inner.txt", Some(b"inner")),
        ],
    );
    let dest = d.path().join("out");
    std::fs::create_dir_all(&dest).unwrap();
    let outcome = unpack(&zip, &dest, &Limits::unpack(), None, None).unwrap();
    assert_eq!(outcome.written.len(), 2);
    assert!(outcome.skipped.is_empty(), "{:?}", outcome.skipped);
    assert_eq!(
        std::fs::read(dest.join("top.txt")).unwrap(),
        b"hello".to_vec()
    );
    assert_eq!(
        std::fs::read(dest.join("sub/inner.txt")).unwrap(),
        b"inner".to_vec()
    );
}

#[test]
fn unpack_zip_slip_never_writes_outside_dest() {
    let d = tmpdir();
    let zip = d.path().join("evil.zip");
    make_zip(
        &zip,
        &[
            ("../escaped.txt", Some(b"pwned")),
            ("ok.txt", Some(b"fine")),
        ],
    );
    let dest = d.path().join("out");
    std::fs::create_dir_all(&dest).unwrap();
    let outcome = unpack(&zip, &dest, &Limits::unpack(), None, None).unwrap();
    assert_eq!(outcome.written.len(), 1, "只应写出 ok.txt");
    assert!(!d.path().join("escaped.txt").exists(), "逃逸文件必须不存在");
    assert_eq!(outcome.skipped.len(), 1);
    assert_eq!(
        outcome.skipped[0].1,
        "条目路径不安全（含 .. / 绝对路径 / 盘符 / 控制字符），已跳过"
    );
}

#[test]
fn unpack_rejects_unsafe_entry_names_with_exact_reason_for_zip_and_tar() {
    let d = tmpdir();
    let unsafe_reason = "条目路径不安全（含 .. / 绝对路径 / 盘符 / 控制字符），已跳过";
    let zip = d.path().join("unsafe.zip");
    make_zip(
        &zip,
        &[
            ("../escape.txt", Some(b"x")),
            ("/etc/passwd", Some(b"x")),
            ("C:\\Windows\\evil.txt", Some(b"x")),
            ("bad\nname.txt", Some(b"x")),
            ("ok.txt", Some(b"fine")),
        ],
    );
    let tgz = d.path().join("unsafe.tar.gz");
    make_targz_raw(
        &tgz,
        &[
            ("../escape.txt", tar::EntryType::Regular, b"x", None),
            ("/etc/passwd", tar::EntryType::Regular, b"x", None),
            ("C:\\Windows\\evil.txt", tar::EntryType::Regular, b"x", None),
            ("bad\nname.txt", tar::EntryType::Regular, b"x", None),
            ("ok.txt", tar::EntryType::Regular, b"fine", None),
        ],
    );
    for (name, src) in [("zip", &zip), ("tar.gz", &tgz)] {
        let dest = d.path().join(format!("out-{name}"));
        std::fs::create_dir_all(&dest).unwrap();
        let outcome = unpack(src, &dest, &Limits::unpack(), None, None).unwrap();
        assert_eq!(outcome.written.len(), 1, "{name}: {:?}", outcome.skipped);
        assert!(dest.join("ok.txt").exists(), "{name}");
        assert_eq!(outcome.skipped.len(), 4, "{name}: {:?}", outcome.skipped);
        for (_, why) in &outcome.skipped {
            assert_eq!(why, unsafe_reason, "{name}");
        }
        assert!(!d.path().join("escape.txt").exists());
        assert!(!dest.join("escape.txt").exists());
    }
}

#[test]
fn unpack_skips_symlink_entries() {
    let d = tmpdir();
    let zip = d.path().join("link.zip");
    make_zip_with_symlink(&zip, "link", "/etc/passwd");
    let dest = d.path().join("out");
    std::fs::create_dir_all(&dest).unwrap();
    let outcome = unpack(&zip, &dest, &Limits::unpack(), None, None).unwrap();
    assert!(outcome.written.is_empty(), "软链不得落盘");
    assert_eq!(outcome.skipped.len(), 1);
    assert_eq!(
        outcome.skipped[0].1,
        "符号链接条目未解压（防止链接把文件引到目标目录外）"
    );
}

#[test]
fn unpack_tar_skips_symlink_and_hardlink_entries() {
    let d = tmpdir();
    let tgz = d.path().join("links.tar.gz");
    make_targz_raw(
        &tgz,
        &[
            ("sym", tar::EntryType::Symlink, b"", Some("/etc/passwd")),
            ("hard", tar::EntryType::Link, b"", Some("real.txt")),
            ("ok.txt", tar::EntryType::Regular, b"fine", None),
        ],
    );
    let dest = d.path().join("out");
    std::fs::create_dir_all(&dest).unwrap();
    let outcome = unpack(&tgz, &dest, &Limits::unpack(), None, None).unwrap();
    assert_eq!(outcome.written.len(), 1, "{:?}", outcome.skipped);
    assert_eq!(outcome.skipped.len(), 2);
    for (_, why) in &outcome.skipped {
        assert_eq!(why, "链接条目未解压（防止链接把文件引到目标目录外）");
    }
    assert!(!dest.join("sym").exists());
    assert!(!dest.join("hard").exists());
}

#[test]
fn unpack_skips_existing_targets_without_overwriting() {
    let d = tmpdir();
    let zip = d.path().join("a.zip");
    make_zip(&zip, &[("keep.txt", Some(b"from-zip"))]);
    let dest = d.path().join("out");
    std::fs::create_dir_all(&dest).unwrap();
    std::fs::write(dest.join("keep.txt"), b"original").unwrap();
    let outcome = unpack(&zip, &dest, &Limits::unpack(), None, None).unwrap();
    assert!(outcome.written.is_empty());
    assert_eq!(outcome.skipped.len(), 1);
    assert_eq!(
        outcome.skipped[0].1,
        "目标已存在，未覆盖（要覆盖请先删除同名文件）"
    );
    assert_eq!(
        std::fs::read(dest.join("keep.txt")).unwrap(),
        b"original".to_vec(),
        "已有文件不得被覆盖"
    );
}

#[test]
fn unpack_tar_skips_existing_targets_without_overwriting() {
    let d = tmpdir();
    let tgz = d.path().join("a.tar.gz");
    make_targz(&tgz, &[("keep.txt", b"from-tar")]);
    let dest = d.path().join("out");
    std::fs::create_dir_all(&dest).unwrap();
    std::fs::write(dest.join("keep.txt"), b"original").unwrap();
    let outcome = unpack(&tgz, &dest, &Limits::unpack(), None, None).unwrap();
    assert!(outcome.written.is_empty());
    assert_eq!(outcome.skipped.len(), 1);
    assert_eq!(
        outcome.skipped[0].1,
        "目标已存在，未覆盖（要覆盖请先删除同名文件）"
    );
    assert_eq!(
        std::fs::read(dest.join("keep.txt")).unwrap(),
        b"original".to_vec()
    );
}

#[test]
fn unpack_enforces_total_size_cap() {
    let d = tmpdir();
    let big = vec![7u8; 2 * 1024 * 1024];
    let zip = d.path().join("bomb.zip");
    make_zip(&zip, &[("big.bin", Some(&big))]);
    let tgz = d.path().join("bomb.tar.gz");
    make_targz(&tgz, &[("big.bin", &big)]);
    for (name, src) in [("zip", &zip), ("tar.gz", &tgz)] {
        let dest = d.path().join(format!("out-{name}"));
        std::fs::create_dir_all(&dest).unwrap();
        let mut limits = Limits::unpack();
        limits.max_total_bytes = 1024 * 1024; // 1MB 顶
        let err = unpack(src, &dest, &limits, None, None).unwrap_err();
        assert_eq!(
            err.to_string(),
            "解压总量超过 1MB 上限，已中止（疑似压缩炸弹）",
            "{name}"
        );
    }
}

#[test]
fn unpack_skips_entries_over_declared_size_limit() {
    let d = tmpdir();
    let big = vec![0u8; 1024 * 1024 + 1];
    let zip = d.path().join("big.zip");
    make_zip(&zip, &[("big.bin", Some(&big))]);
    let tgz = d.path().join("big.tar.gz");
    make_targz(&tgz, &[("big.bin", &big)]);
    for (name, src) in [("zip", &zip), ("tar.gz", &tgz)] {
        let dest = d.path().join(format!("out-{name}"));
        std::fs::create_dir_all(&dest).unwrap();
        let mut limits = Limits::unpack();
        limits.max_entry_bytes = 1024 * 1024; // 1MB 顶
        let outcome = unpack(src, &dest, &limits, None, None).unwrap();
        assert!(outcome.written.is_empty(), "{name}");
        assert_eq!(outcome.skipped.len(), 1, "{name}");
        assert_eq!(
            outcome.skipped[0].1, "声明大小 1048577 超过单文件 1MB 上限，已跳过",
            "{name}"
        );
    }
}

#[test]
fn write_entry_rejects_actual_bytes_over_limit() {
    let d = tmpdir();
    let final_path = d.path().join("out.bin");
    let mut limits = Limits::unpack();
    limits.max_entry_bytes = 1024 * 1024; // 1MB 顶
                                          // 声明大小可撒谎：读取端按实际字节数卡上限
    let mut reader = std::io::Cursor::new(vec![0u8; 1024 * 1024 + 1]);
    let err = write_entry(&mut reader, &final_path, &limits).unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::InvalidData);
    assert_eq!(
        err.to_string(),
        "解压后大小超过 1MB 上限（声明的大小不可信），已跳过"
    );
    assert!(!final_path.exists(), "超限条目不得落盘");
    let leftovers = std::fs::read_dir(d.path())
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().starts_with(".wm-archive-"))
        .count();
    assert_eq!(leftovers, 0, "超限时应清理临时文件");
}

#[test]
fn unpack_rejects_excessive_expansion_ratio() {
    let d = tmpdir();
    // 展开量需超过 RATIO_FLOOR_BYTES(64MB)，压缩后极小 → 放大比远超 200:1
    let big = vec![0u8; (RATIO_FLOOR_BYTES + 1024 * 1024) as usize];
    let zip = d.path().join("ratio.zip");
    make_zip(&zip, &[("big.bin", Some(&big))]);
    let tgz = d.path().join("ratio.tar.gz");
    make_targz(&tgz, &[("big.bin", &big)]);
    for (name, src) in [("zip", &zip), ("tar.gz", &tgz)] {
        let dest = d.path().join(format!("out-{name}"));
        std::fs::create_dir_all(&dest).unwrap();
        let mut limits = Limits::unpack();
        limits.max_entry_bytes = big.len() as u64 + 1; // 让单文件闸放行，专测放大比
        let err = unpack(src, &dest, &limits, None, None).unwrap_err();
        assert_eq!(
            err.to_string(),
            format!(
                "解压放大比超过 {}:1，已中止（疑似压缩炸弹）",
                MAX_EXPANSION_RATIO
            ),
            "{name}"
        );
    }
}

#[test]
fn unpack_enforces_entry_count_cap() {
    let d = tmpdir();
    let zip = d.path().join("many.zip");
    let names: Vec<(String, Vec<u8>)> = (0..10)
        .map(|i| (format!("f{i}.txt"), vec![1u8, 2]))
        .collect();
    let refs: Vec<(&str, Option<&[u8]>)> = names
        .iter()
        .map(|(n, c)| (n.as_str(), Some(c.as_slice())))
        .collect();
    make_zip(&zip, &refs);
    let dest = d.path().join("out");
    std::fs::create_dir_all(&dest).unwrap();
    let mut limits = Limits::unpack();
    limits.max_entries = 3;
    let outcome = unpack(&zip, &dest, &limits, None, None).unwrap();
    assert_eq!(outcome.written.len(), 3, "条目数必须被卡住");
    assert!(outcome.skipped.iter().any(|(n, _)| n == "…"));
}

#[test]
fn unpack_tar_enforces_entry_count_cap() {
    let d = tmpdir();
    let tgz = d.path().join("many.tar.gz");
    let contents: Vec<Vec<u8>> = (0..10).map(|_| vec![1u8, 2]).collect();
    let names: Vec<String> = (0..10).map(|i| format!("f{i}.txt")).collect();
    let entries: Vec<(&str, &[u8])> = names
        .iter()
        .zip(contents.iter())
        .map(|(n, c)| (n.as_str(), c.as_slice()))
        .collect();
    make_targz(&tgz, &entries);
    let dest = d.path().join("out");
    std::fs::create_dir_all(&dest).unwrap();
    let mut limits = Limits::unpack();
    limits.max_entries = 3;
    let outcome = unpack(&tgz, &dest, &limits, None, None).unwrap();
    assert_eq!(outcome.written.len(), 3, "条目数必须被卡住");
    assert_eq!(outcome.skipped.len(), 1);
    assert_eq!(outcome.skipped[0].0, "…");
    assert_eq!(outcome.skipped[0].1, "条目数超过 3 上限，其余条目未处理");
}

#[test]
fn unpack_targz_reads_entries() {
    let d = tmpdir();
    let tgz = d.path().join("a.tar.gz");
    make_targz(&tgz, &[("x.txt", b"content"), ("y/z.txt", b"deep")]);
    let dest = d.path().join("out");
    std::fs::create_dir_all(&dest).unwrap();
    let outcome = unpack(&tgz, &dest, &Limits::unpack(), None, None).unwrap();
    assert_eq!(outcome.written.len(), 2, "{:?}", outcome.skipped);
    assert_eq!(
        std::fs::read(dest.join("y/z.txt")).unwrap(),
        b"deep".to_vec()
    );
}

#[test]
fn detect_format_by_magic_bytes() {
    let d = tmpdir();
    let zip = d.path().join("x.zip");
    make_zip(&zip, &[("a.txt", Some(b"a"))]);
    assert_eq!(detect_format(&zip).unwrap(), ArchiveFormat::Zip);
    let tgz = d.path().join("x.tar.gz");
    make_targz(&tgz, &[("a.txt", b"a")]);
    assert_eq!(detect_format(&tgz).unwrap(), ArchiveFormat::TarGz);
    // 后缀骗人：以 .zip 结尾的 gzip 仍按文件头认
    let lying = d.path().join("lying.zip");
    std::fs::copy(&tgz, &lying).unwrap();
    assert_eq!(detect_format(&lying).unwrap(), ArchiveFormat::TarGz);
}

// ── 打包 ──────────────────────────────────────────────────────────────

#[test]
fn pack_zip_then_unpack_roundtrip() {
    let d = tmpdir();
    let src = d.path().join("proj");
    std::fs::create_dir_all(src.join("sub")).unwrap();
    std::fs::write(src.join("a.txt"), b"alpha").unwrap();
    std::fs::write(src.join("sub/b.txt"), b"beta").unwrap();
    let out = d.path().join("out.zip");
    let outcome = pack(&src, &out, ArchiveFormat::Zip, &Limits::pack(), None).unwrap();
    assert_eq!(outcome.entries, 2);
    let dest = d.path().join("unpacked");
    std::fs::create_dir_all(&dest).unwrap();
    let back = unpack(&out, &dest, &Limits::unpack(), None, None).unwrap();
    assert_eq!(back.written.len(), 2, "{:?}", back.skipped);
    // 目录名随包带出（zip -r 口径）：解出来是 proj/
    assert_eq!(
        std::fs::read(dest.join("proj/a.txt")).unwrap(),
        b"alpha".to_vec()
    );
    assert_eq!(
        std::fs::read(dest.join("proj/sub/b.txt")).unwrap(),
        b"beta".to_vec()
    );
}

#[test]
fn pack_targz_then_unpack_roundtrip() {
    let d = tmpdir();
    let src = d.path().join("data");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("x.txt"), b"payload").unwrap();
    let out = d.path().join("out.tar.gz");
    let outcome = pack(&src, &out, ArchiveFormat::TarGz, &Limits::pack(), None).unwrap();
    assert_eq!(outcome.entries, 1);
    let dest = d.path().join("unpacked");
    std::fs::create_dir_all(&dest).unwrap();
    let back = unpack(&out, &dest, &Limits::unpack(), None, None).unwrap();
    assert_eq!(back.written.len(), 1, "{:?}", back.skipped);
    assert_eq!(
        std::fs::read(dest.join("data/x.txt")).unwrap(),
        b"payload".to_vec()
    );
}

#[test]
fn pack_refuses_output_inside_source() {
    let d = tmpdir();
    let src = d.path().join("proj");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("a.txt"), b"a").unwrap();
    let out = src.join("self.zip");
    let err = pack(&src, &out, ArchiveFormat::Zip, &Limits::pack(), None).unwrap_err();
    assert!(err.to_string().contains("内部"), "{err}");
}

#[test]
fn pack_skips_symlinks_in_source() {
    let d = tmpdir();
    let src = d.path().join("proj");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("real.txt"), b"real").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink("/etc/passwd", src.join("link.txt")).unwrap();
    let out = d.path().join("out.zip");
    let outcome = pack(&src, &out, ArchiveFormat::Zip, &Limits::pack(), None).unwrap();
    assert_eq!(outcome.entries, 1, "软链不得进包");
    assert!(
        outcome.skipped.iter().any(|(_, why)| why.contains("软链")),
        "{:?}",
        outcome.skipped
    );
}

#[test]
fn pack_single_file_keeps_file_name() {
    let d = tmpdir();
    let file = d.path().join("note.txt");
    std::fs::write(&file, b"note").unwrap();
    let out = d.path().join("out.zip");
    pack(&file, &out, ArchiveFormat::Zip, &Limits::pack(), None).unwrap();
    let dest = d.path().join("unpacked");
    std::fs::create_dir_all(&dest).unwrap();
    let back = unpack(&out, &dest, &Limits::unpack(), None, None).unwrap();
    assert_eq!(back.written.len(), 1);
    assert_eq!(
        std::fs::read(dest.join("note.txt")).unwrap(),
        b"note".to_vec()
    );
}

#[test]
fn format_from_path_reads_suffix() {
    assert_eq!(
        format_from_path(Path::new("a.tar.gz")),
        ArchiveFormat::TarGz
    );
    assert_eq!(format_from_path(Path::new("a.tgz")), ArchiveFormat::TarGz);
    assert_eq!(format_from_path(Path::new("a.zip")), ArchiveFormat::Zip);
    assert_eq!(format_from_path(Path::new("a.bin")), ArchiveFormat::Zip);
}

#[test]
fn sanitize_dir_name_strips_separators() {
    assert_eq!(sanitize_dir_name("a/b"), "a_b");
    assert_eq!(sanitize_dir_name("  "), "archive");
    assert_eq!(sanitize_dir_name(".."), "archive");
    assert!(sanitize_dir_name(&"x".repeat(200)).chars().count() <= 60);
}

// ── 接线守卫 ────────────────────────────────────────────────────────

/// 两个归档工具必须真在工具表里、且标成「会改状态」。
///
/// `mutating: false` 的后果不是「少一个标记」——变更声称守卫（模型说
/// 「已解压」时的那道闸）靠 `mutating` 决定认不认这次工具调用。标错就
/// 变成：模型如实汇报被当成凭空声称。
#[test]
fn archive_tools_are_registered_as_mutating() {
    use crate::bot::registry::TOOLS_TABLE;
    for name in ["unpack_archive", "pack_archive"] {
        let t = TOOLS_TABLE
            .iter()
            .find(|t| t.name == name)
            .unwrap_or_else(|| panic!("工具表里应有 {name}"));
        assert!(t.mutating, "{name} 会写盘，必须标 mutating");
        assert!(
            !t.claims_patterns.is_empty(),
            "{name} 必须有关键词——否则模型如实说「已解压」会被守卫当成编造"
        );
    }
}

/// pack 输出已存在必须过覆盖确认（与 write_file 同口径）：File::create
/// 截断写，若不拦就静默毁掉已有包——unpack 不覆盖、manage_file 目标存在拒、
/// 文档产物自动加 (n)，全家族唯独 pack 曾是裸覆盖。
#[test]
fn pack_archive_confirms_before_overwriting_existing_output() {
    let src = include_str!("../bot_archive.rs");
    let body = src
        .split("pub(crate) async fn tool_pack_archive")
        .nth(1)
        .expect("tool_pack_archive 应存在");
    let confirm = body
        .find("ask_user_confirm(")
        .expect("pack 输出已存在必须走 ask_user_confirm 覆盖确认");
    let pack_call = body.find("Limits::pack()").expect("打包执行点应存在");
    assert!(
        confirm < pack_call,
        "覆盖确认必须在打包执行之前（确认发生在 File::create 截断之前）"
    );
    assert!(body.contains("覆盖未获确认"), "被拒不覆盖且响亮回文");
    // 条件真值也要钉：只扫字面的话，「把条件改假」（如 if false && out_exists）
    // 仍能过闸——ask_user_confirm 在、顺序也在，但永远不会被调用，等于没确认。
    // 断言「存在性判定与确认调用同在一个 if 分支内」。
    let branch = body
        .find("if out_exists")
        .expect("应有「输出已存在」的判定分支");
    assert!(
        branch < confirm,
        "存在性判定应在覆盖确认之前（判定被改假 = 确认永不触发）"
    );
    let branch_body = &body[branch..confirm];
    assert!(
        !branch_body.contains("if false"),
        "存在性判定不得被写成恒假（确认就永不触发了）"
    );
}

/// 档位归属：research 是只读档（不装归档工具），coder / general 装。
#[test]
fn archive_tools_land_in_coder_and_general_profiles_only() {
    use crate::bot::registry::{CODER_TOOLS, GENERAL_TOOLS, RESEARCH_TOOLS};
    for name in ["unpack_archive", "pack_archive"] {
        assert!(CODER_TOOLS.contains(&name), "coder 档应有 {name}");
        assert!(GENERAL_TOOLS.contains(&name), "general 档应有 {name}");
        assert!(
            !RESEARCH_TOOLS.contains(&name),
            "research 是只读档，不该装 {name}"
        );
    }
}
