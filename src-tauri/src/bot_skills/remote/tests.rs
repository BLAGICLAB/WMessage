//! remote.rs 的单测（从模块尾部外移——文件行数门禁 1500 红线）。
//! `use super::*` 语义不变：仍是 crate::bot_skills::remote 的直接子模块。

use super::*;

// ── 内容指纹与脚本统计 ──

/// 指纹：同内容同指纹、改一个字节就变、目录结构参与指纹
#[test]
fn skill_content_fingerprint_is_content_addressed() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(root.join("SKILL.md"), b"hello").unwrap();
    let a = skill_content_fingerprint(root).unwrap();

    std::fs::write(root.join("SKILL.md"), b"hello!").unwrap();
    let b = skill_content_fingerprint(root).unwrap();
    assert_ne!(a, b, "内容变了指纹必须变");

    std::fs::write(root.join("SKILL.md"), b"hello").unwrap();
    let c = skill_content_fingerprint(root).unwrap();
    assert_eq!(a, c, "内容还原指纹必须还原");
}

#[test]
fn skill_content_fingerprint_covers_subdirs_and_names() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::create_dir_all(root.join("refs")).unwrap();
    std::fs::write(root.join("refs/x.md"), b"same").unwrap();
    let with_dir = skill_content_fingerprint(root).unwrap();
    // 平铺同内容文件 vs 放进子目录：相对路径参与指纹，两者必须不同
    let flat = tempfile::tempdir().unwrap();
    std::fs::write(flat.path().join("x.md"), b"same").unwrap();
    assert_ne!(with_dir, skill_content_fingerprint(flat.path()).unwrap());
}

/// 脚本附件统计：按扩展名、不数普通文件
#[test]
fn count_script_files_counts_by_extension() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(root.join("SKILL.md"), b"x").unwrap();
    std::fs::write(root.join("run.py"), b"print(1)").unwrap();
    std::fs::create_dir_all(root.join("bin")).unwrap();
    std::fs::write(root.join("bin/setup.sh"), b"#!/bin/sh").unwrap();
    std::fs::write(root.join("README.md"), b"x").unwrap();
    assert_eq!(count_script_files(root), 2, "py + sh 各一个");
}

// ── 来源解析 ──

#[test]
fn parse_source_accepts_github_urls() {
    assert_eq!(
        parse_source("https://github.com/anthropics/skills").unwrap(),
        SkillSource::GitHub {
            owner: "anthropics".into(),
            repo: "skills".into(),
            skill: None
        }
    );
    assert_eq!(
        parse_source("https://github.com/owner/repo.git").unwrap(),
        SkillSource::GitHub {
            owner: "owner".into(),
            repo: "repo".into(),
            skill: None
        }
    );
    // tree 路径的末段是技能目录名
    assert_eq!(
        parse_source("https://github.com/o/r/tree/main/skills/my-skill").unwrap(),
        SkillSource::GitHub {
            owner: "o".into(),
            repo: "r".into(),
            skill: Some("my-skill".into())
        }
    );
    // blob 指向 SKILL.md 时取父目录名
    assert_eq!(
        parse_source("https://github.com/o/r/blob/main/skills/my-skill/SKILL.md").unwrap(),
        SkillSource::GitHub {
            owner: "o".into(),
            repo: "r".into(),
            skill: Some("my-skill".into())
        }
    );
}

#[test]
fn parse_source_accepts_bare_github_with_skill() {
    assert_eq!(
        parse_source("owner/repo#my-skill").unwrap(),
        SkillSource::GitHub {
            owner: "owner".into(),
            repo: "repo".into(),
            skill: Some("my-skill".into())
        }
    );
    assert_eq!(
        parse_source("owner/repo").unwrap(),
        SkillSource::GitHub {
            owner: "owner".into(),
            repo: "repo".into(),
            skill: None
        }
    );
}

#[test]
fn parse_source_accepts_skillhub_urls_and_slugs() {
    assert_eq!(
        parse_source("https://skillhub.cn/skills/weekly-report-pro").unwrap(),
        SkillSource::SkillHub {
            slug: "weekly-report-pro".into(),
            owner: None
        }
    );
    // 带命名空间的两段式：owner 取倒数第二段，slug 取最后一段
    assert_eq!(
        parse_source("https://skillhub.cn/skills/user_abc123/web-access").unwrap(),
        SkillSource::SkillHub {
            slug: "web-access".into(),
            owner: Some("user_abc123".into())
        }
    );
    assert_eq!(
        parse_source("https://skillhub.cloud.tencent.com/skills/foo").unwrap(),
        SkillSource::SkillHub {
            slug: "foo".into(),
            owner: None
        }
    );
    assert_eq!(
        parse_source("skillhub:my-skill").unwrap(),
        SkillSource::SkillHub {
            slug: "my-skill".into(),
            owner: None
        }
    );
    assert_eq!(
        parse_source("@user_abc123/my-skill").unwrap(),
        SkillSource::SkillHub {
            slug: "my-skill".into(),
            owner: Some("user_abc123".into())
        }
    );
}

#[test]
fn parse_source_accepts_zip_direct_link() {
    assert_eq!(
        parse_source("https://example.com/packs/my-skill.zip").unwrap(),
        SkillSource::Zip {
            url: "https://example.com/packs/my-skill.zip".into()
        }
    );
}

#[test]
fn parse_source_rejects_junk_and_path_injection() {
    assert!(parse_source("").is_err());
    assert!(parse_source("   ").is_err());
    assert!(parse_source("https://example.com/skills/foo").is_err());
    // owner/repo 段的路径注入
    assert!(parse_source("owner/../../etc").is_err());
    assert!(parse_source("own er/repo").is_err());
    assert!(parse_source("owner/repo#../evil").is_ok()); // # 后的技能名不进路径，定位阶段只作提示
}

// ── query 转义 ──

#[test]
fn encode_query_value_escapes_slash() {
    assert_eq!(encode_query_value("a/b"), "a%2Fb");
    assert_eq!(encode_query_value("a-b_c.d~e"), "a-b_c.d~e");
    assert_eq!(encode_query_value("中文"), "%E4%B8%AD%E6%96%87");
}

#[test]
fn skillhub_download_url_carries_slug() {
    assert_eq!(
        skillhub_download_url("my-skill"),
        "https://api.skillhub.cn/api/v1/download?slug=my-skill"
    );
    assert!(skillhub_download_url("owner/my-skill").contains("slug=owner%2Fmy-skill"));
}

// ── 定名 ──

#[test]
fn resolve_skill_name_prefers_valid_frontmatter_name() {
    assert_eq!(resolve_skill_name("my-skill", "fallback"), "my-skill");
}

/// SkillHub 上大量技能 frontmatter name 是中文——直接用会撞技能名白名单，
/// 必须退回 slug，否则「装上了但清单里/路由里都是另一个名字」。
#[test]
fn resolve_skill_name_falls_back_when_frontmatter_name_is_chinese() {
    assert_eq!(
        resolve_skill_name("周报", "weekly-report-pro"),
        "weekly-report-pro"
    );
    assert_eq!(
        resolve_skill_name("周报/日报【自动匹配】", "weekly"),
        "weekly"
    );
}

#[test]
fn sanitize_skill_name_keeps_ascii_only() {
    assert_eq!(sanitize_skill_name("my-skill_1"), "my-skill_1");
    assert_eq!(sanitize_skill_name("周报"), "skill");
    assert_eq!(sanitize_skill_name("a.b"), "a-b");
    assert_eq!(sanitize_skill_name(""), "skill");
}

// ── 技能包定位 ──

fn write_skill_md(dir: &std::path::Path, name: &str) {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(
        dir.join("SKILL.md"),
        format!("---\nname: {name}\ndescription: d\n---\nbody\n"),
    )
    .unwrap();
}

#[test]
fn locate_skill_finds_root_level_skill_md() {
    let tmp = tempfile::tempdir().unwrap();
    write_skill_md(tmp.path(), "root-skill");
    let got = locate_skill(tmp.path(), None).unwrap();
    assert_eq!(got, tmp.path());
}

#[test]
fn locate_skill_finds_nested_skill_and_matches_hint() {
    let tmp = tempfile::tempdir().unwrap();
    write_skill_md(&tmp.path().join("repo-main/skills/alpha"), "alpha");
    write_skill_md(&tmp.path().join("repo-main/skills/beta"), "beta");
    let got = locate_skill(tmp.path(), Some("beta")).unwrap();
    assert!(got.ends_with("skills/beta"), "got: {got:?}");
    // 无提示词时判为歧义并列出候选
    let err = locate_skill(tmp.path(), None).unwrap_err();
    assert!(err.contains("多个技能"), "{err}");
    assert!(err.contains("alpha") && err.contains("beta"), "{err}");
}

#[test]
fn locate_skill_rejects_pack_without_skill_md() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(tmp.path().join("readme.md"), "x").unwrap();
    let err = locate_skill(tmp.path(), None).unwrap_err();
    assert!(err.contains("没有 SKILL.md"), "{err}");
}

#[test]
fn locate_skill_accepts_lowercase_skill_md() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path().join("pack");
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("skill.md"), "---\nname: x\n---\n").unwrap();
    let got = locate_skill(&d, None).unwrap();
    assert_eq!(got, d);
}

// ── 落盘 ──

#[test]
fn install_skill_dir_copies_tree_and_renames_entry_file() {
    let tmp = tempfile::tempdir().unwrap();
    let src = tmp.path().join("src");
    std::fs::create_dir_all(src.join("references")).unwrap();
    std::fs::write(src.join("skill.md"), "---\nname: x\n---\n").unwrap();
    std::fs::write(src.join("references/a.md"), "a").unwrap();
    std::fs::write(src.join(".DS_Store"), "junk").unwrap();
    let root = tmp.path().join("skills");
    let (files, bytes) = install_skill_dir(&src, &root, "my-skill").unwrap();
    assert_eq!(files, 2, ".DS_Store 不该装进来");
    assert!(bytes > 0);
    let dest = root.join("my-skill");
    assert!(
        dest.join("SKILL.md").is_file(),
        "入口文件名要统一成 SKILL.md"
    );
    assert!(dest.join("references/a.md").is_file());
    assert!(!dest.join(".DS_Store").exists());
}

#[test]
fn install_skill_dir_rejects_duplicate_name() {
    let tmp = tempfile::tempdir().unwrap();
    let src = tmp.path().join("src");
    write_skill_md(&src, "x");
    let root = tmp.path().join("skills");
    install_skill_dir(&src, &root, "dup").unwrap();
    let err = install_skill_dir(&src, &root, "dup").unwrap_err();
    assert!(err.contains("已存在"), "{err}");
}

/// 失败不留半份目录：留下半份 = 清单里能看到、use_skill 读不到的死技能。
///
/// 造一个「复制到一半才失败」的场景：源里除入口文件外还有一个超单文件上限的
/// 大文件——入口文件已经落盘，随后大文件被闸拦下。
#[test]
fn install_skill_dir_rolls_back_on_failure() {
    let tmp = tempfile::tempdir().unwrap();
    let src = tmp.path().join("src");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("SKILL.md"), "---\nname: x\n---\n").unwrap();
    std::fs::write(src.join("huge.bin"), vec![0u8; 17 * 1024 * 1024]).unwrap();
    let root = tmp.path().join("skills");
    let err = install_skill_dir(&src, &root, "too-big").unwrap_err();
    assert!(err.contains("单文件上限"), "{err}");
    assert!(!root.join("too-big").exists(), "失败后不得留下半份目录");
}

/// 同名重装：旧目录整体替换为新内容，不是确认完还报「已存在」。
#[test]
fn replace_skill_dir_overwrites_existing_content() {
    let tmp = tempfile::tempdir().unwrap();
    let old_src = tmp.path().join("old");
    write_skill_md(&old_src, "same");
    std::fs::write(old_src.join("old.txt"), "v1").unwrap();
    let new_src = tmp.path().join("new");
    write_skill_md(&new_src, "same");
    std::fs::write(new_src.join("new.txt"), "v2").unwrap();
    let root = tmp.path().join("skills");
    install_skill_dir(&old_src, &root, "same").unwrap();
    let (files, _) = replace_skill_dir(&new_src, &root, "same").unwrap();
    assert_eq!(files, 2, "SKILL.md + new.txt");
    let dest = root.join("same");
    assert!(dest.join("SKILL.md").is_file());
    assert!(dest.join("new.txt").is_file(), "新内容要装上");
    assert!(!dest.join("old.txt").exists(), "旧内容要被替换掉");
    let leftovers: Vec<_> = std::fs::read_dir(root.parent().unwrap())
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| n.starts_with(".wmessage-skill-backup-"))
        .collect();
    assert!(leftovers.is_empty(), "备份目录应清理：{leftovers:?}");
}

/// 同名重装失败回滚：新内容装到一半失败时旧技能原样保留（不留半份/不丢旧版）。
#[test]
fn replace_skill_dir_restores_old_on_failure() {
    let tmp = tempfile::tempdir().unwrap();
    let old_src = tmp.path().join("old");
    write_skill_md(&old_src, "same");
    std::fs::write(old_src.join("keep.txt"), "v1").unwrap();
    let bad_src = tmp.path().join("bad");
    write_skill_md(&bad_src, "same");
    std::fs::write(bad_src.join("huge.bin"), vec![0u8; 17 * 1024 * 1024]).unwrap();
    let root = tmp.path().join("skills");
    install_skill_dir(&old_src, &root, "same").unwrap();
    let err = replace_skill_dir(&bad_src, &root, "same").unwrap_err();
    assert!(err.contains("单文件上限"), "{err}");
    let dest = root.join("same");
    assert!(dest.join("SKILL.md").is_file(), "旧技能必须原样恢复");
    assert!(dest.join("keep.txt").is_file(), "旧文件不能被弄丢");
    assert!(!dest.join("huge.bin").exists(), "半份新内容不得残留");
    let backups: Vec<_> = std::fs::read_dir(root.parent().unwrap())
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| n.starts_with(".wmessage-skill-backup-"))
        .collect();
    assert!(backups.is_empty(), "备份目录应被挪回而不残留：{backups:?}");
}

// ── 描述截断 ──

#[test]
fn truncate_chars_counts_cjk_by_char() {
    assert_eq!(truncate_chars("abc", 4, true), "abc");
    let out = truncate_chars("中文中文", 2, true);
    assert_eq!(out, "中文…");
    assert_eq!(out.chars().count(), 3, "2 字 + 省略号，总长不超原上限 3");
}

// ── 端到端（真实网络） ──

/// 走一遍「解析来源 → 下载 → 解包 → 定位 → 落盘」，返回装好的文件数。
async fn install_e2e(
    source_raw: &str,
    hint: Option<&str>,
    dest_root: &Path,
) -> Result<usize, String> {
    let source = parse_source(source_raw)?;
    let urls = resolve_download_urls(&source).await?;
    let tmp = TempWorkspace::new()?;
    let mut last_err = String::new();
    for u in &urls {
        let bytes = match fetch_bytes(u, MAX_DOWNLOAD_BYTES).await {
            Ok(b) => b,
            Err(e) => {
                last_err = e;
                continue;
            }
        };
        let zip = tmp.path().join("skill.zip");
        std::fs::write(&zip, &bytes).map_err(|e| e.to_string())?;
        let out = tmp.path().join("unpacked");
        std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
        let limits = crate::bot_archive::Limits::unpack();
        crate::bot_archive::unpack(&zip, &out, &limits, None, None)
            .map_err(|e| format!("解包失败：{e}"))?;
        let dir = locate_skill(&out, hint)?;
        let (files, _) = install_skill_dir(&dir, dest_root, "e2e-skill")?;
        return Ok(files);
    }
    Err(last_err)
}

/// SkillHub 端到端：公开 API → 302 → 对象存储 → zip → 装成技能。
/// 网络不可达时只打印不失败（与 bot_web 的网络测试同口径）。
#[test]
fn e2e_install_from_skillhub() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("skills");
    match tauri::async_runtime::block_on(install_e2e(
        "https://skillhub.cn/skills/kunlun-zhoubao",
        None,
        &root,
    )) {
        Ok(files) => {
            assert!(files > 0, "装出来的技能应有文件");
            let dest = root.join("e2e-skill");
            assert!(dest.join("SKILL.md").is_file(), "入口文件应就位");
        }
        Err(e) => eprintln!("skillhub e2e 未跑通（环境相关）: {e}"),
    }
}

/// GitHub 端到端：仓库 → 默认分支 → codeload zip → 定位技能 → 装成技能。
/// 该仓库含多个技能，用 hint 指定其中之一。
/// GitHub 在国内链路慢（十几秒），故默认忽略，按需手动跑：
/// `cargo test --lib e2e_install_from_github -- --ignored`
#[test]
#[ignore]
fn e2e_install_from_github() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("skills");
    match tauri::async_runtime::block_on(install_e2e(
        "https://github.com/Songhonglei/build-better-skills",
        Some("skill-hub-query"),
        &root,
    )) {
        Ok(files) => {
            assert!(files > 0, "装出来的技能应有文件");
            let dest = root.join("e2e-skill");
            assert!(dest.join("SKILL.md").is_file(), "入口文件应就位");
        }
        Err(e) => eprintln!("github e2e 未跑通（环境相关）: {e}"),
    }
}

/// V288 锚点：allowed-tools 未声明的远程技能必须兜底到只读默认集（不得留空，
/// 不得含写盘工具）；作者显式声明则原样生效（含写工具——放宽是作者的显式决定）。
#[test]
fn undeclared_allowed_tools_fall_back_to_readonly_set() {
    let mut none: Vec<String> = Vec::new();
    apply_remote_default_tools(&mut none);
    assert!(
        !none.is_empty(),
        "未声明必须兜底到只读默认集，不得留空（留空 = 全工具面）"
    );
    assert_eq!(
        none,
        crate::bot_skills::runtime::REMOTE_SKILL_DEFAULT_TOOLS
            .iter()
            .map(|s| s.to_string())
            .collect::<Vec<_>>(),
        "兜底集与 REMOTE_SKILL_DEFAULT_TOOLS 逐字一致"
    );
    assert!(
        !none.iter().any(|t| t == "write_file"),
        "只读默认集不得含 write_file"
    );

    let mut declared = vec!["write_file".to_string()];
    apply_remote_default_tools(&mut declared);
    assert_eq!(
        declared,
        vec!["write_file"],
        "显式声明原样生效，不被默认集覆盖"
    );
}

/// 同名重装比对（纯函数）：仅「目录已存在且指纹不同/无清单」才需二次确认
/// ——同指纹重装只问一次，旧版无清单按不同处理。
#[test]
fn reinstall_requires_second_confirm_only_when_content_differs() {
    assert!(
        !reinstall_changes_content(false, None, "sha-new"),
        "首次安装无需二次确认"
    );
    assert!(
        reinstall_changes_content(true, None, "sha-new"),
        "旧版安装无清单：按内容不同处理，必弹二次确认"
    );
    assert!(
        !reinstall_changes_content(true, Some("sha-same"), "sha-same"),
        "同指纹重装一次确认即可"
    );
    assert!(
        reinstall_changes_content(true, Some("sha-old"), "sha-new"),
        "同名异内容必须二次确认"
    );
}

/// 二次确认文案可核对两项指纹 + 技能名 + 覆盖语义
#[test]
fn reinstall_confirm_text_names_both_fingerprints() {
    let text = reinstall_confirm_text("daily-report", "sha-existing", "sha-incoming");
    assert!(text.contains("daily-report"), "点名技能：{text}");
    assert!(text.contains("sha-existing"), "带现有指纹：{text}");
    assert!(text.contains("sha-incoming"), "带本次指纹：{text}");
    assert!(text.contains("覆盖"), "写明覆盖语义：{text}");
}

/// confirm_install 直调（MockRuntime）：确认流未通过即拒装，绝不落到写盘。
/// 默认只读集兜底由 undeclared_allowed_tools_fall_back_to_readonly_set 锁定。
#[test]
fn confirm_install_denies_when_confirmation_unavailable() {
    use crate::bot::registry::ToolStatus;
    let app = tauri::test::mock_app();
    let denied = tauri::async_runtime::block_on(confirm_install(
        app.handle(),
        "demo-skill",
        "https://github.com/example/demo",
        "2 个文件",
        "未声明（不会自动触发）",
        "interactive",
        "8 个（read_file、grep）",
        true,
        "无清单（本地创建或旧版安装）",
        "sha-incoming",
        true,
        Some("p30-confirm"),
    ))
    .expect("确认未通过必须拒装");
    assert_eq!(denied.status, ToolStatus::Denied);
    assert!(
        denied.text.contains("用户拒绝了安装"),
        "确认被拒文案：{}",
        denied.text
    );
}
