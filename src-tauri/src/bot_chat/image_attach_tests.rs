// 测试：图片附件纯函数 + 主编编排纯函数

use super::*;

#[test]
fn attach_image_from_block() {
    let dir = std::env::temp_dir().join(format!("wm_img_{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(&dir).unwrap();
    let png = dir.join("a.png");
    std::fs::write(&png, [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A]).unwrap(); // PNG 魔数
    let content = format!("[附件文件]\n- {}\n\n提取图片里的文字", png.display());
    // 白名单根目录传入（测试用临时目录充当白名单根）
    let (v, skipped) = attach_images_in(std::slice::from_ref(&dir), &content);
    assert_eq!(skipped, 0);
    let arr = v.as_array().expect("应返回多模态数组");
    assert_eq!(arr.len(), 2);
    assert_eq!(arr[1]["type"], "image_url");
    let url = arr[1]["image_url"]["url"].as_str().unwrap();
    assert!(url.starts_with("data:image/png;base64,"), "url: {url}");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn attach_image_outside_whitelist_skipped() {
    // 白名单外的图片路径被跳过（防 [附件文件] 块污染外泄）
    let dir = std::env::temp_dir().join(format!("wm_img_{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(&dir).unwrap();
    let png = dir.join("a.png");
    std::fs::write(&png, [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A]).unwrap();
    let content = format!("[附件文件]\n- {}\n\n看看", png.display());
    let other_root = std::env::temp_dir().join("wm_img_other_root");
    let (v, skipped) = attach_images_in(&[other_root], &content);
    assert_eq!(skipped, 1, "白名单外图片应被跳过");
    assert!(v.is_string(), "全部跳过时退回纯文本");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn non_image_returns_plain_text() {
    let (v, _) = attach_images_in(&[], "普通消息 [附件文件]\n- /tmp/x.docx\n\n润色一下");
    assert!(v.is_string(), "无图片时应返回纯文本字符串");
}

#[test]
fn missing_image_file_skipped() {
    let (v, _) = attach_images_in(
        &[std::path::PathBuf::from("/tmp")],
        "[附件文件]\n- /tmp/not_exists_xyz.png\n\n看看",
    );
    assert!(v.is_string(), "图片不存在时退回纯文本");
}

#[test]
fn oversized_image_never_read_into_memory() {
    // 超限大文件（几 GB 全景图、改名 png 的视频）在读之前就该被 metadata 拒掉，
    // 不能整文件进堆（单条消息最多 4 张 × 最后 3 条消息，峰值 4×3×文件大小）。
    let dir = std::env::temp_dir().join(format!("wm_img_big_{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(&dir).unwrap();
    let big = dir.join("huge.png");
    let f = std::fs::File::create(&big).unwrap();
    f.set_len(super::MAX_IMAGE_BYTES as u64 + 1).unwrap();
    drop(f);
    let content = format!("[附件文件]\n- {}\n\n看看", big.display());
    let (v, skipped) = attach_images_in(std::slice::from_ref(&dir), &content);
    assert_eq!(skipped, 0, "超限不算白名单违规，只是不附图");
    assert!(v.is_string(), "超限图片不进多模态数组");
    // 工具回传侧同口径：超限 → None
    assert!(
        super::media::image_part_from_file(&big).is_none(),
        "工具图片回传对超限文件同样不读"
    );
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn tool_image_part_downscales_oversized_screenshot() {
    use base64::Engine as _;
    // 整屏截图常超过单图上限：工具附图路径要缩到上限内，不能静默跳过
    let (w, h) = (1200u32, 800u32);
    let mut state = 0x9E37_79B9u32;
    let img = image::RgbaImage::from_fn(w, h, |_, _| {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        image::Rgba([state as u8, (state >> 8) as u8, (state >> 16) as u8, 255])
    });
    let mut cur = std::io::Cursor::new(Vec::new());
    img.write_to(&mut cur, image::ImageFormat::Png).unwrap();
    let raw = cur.into_inner();
    assert!(raw.len() > super::MAX_IMAGE_BYTES, "造图必须超过单图上限");
    let dir = std::env::temp_dir().join(format!("wm_img_scale_{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("screen.png");
    std::fs::write(&p, &raw).unwrap();
    assert!(
        super::media::image_part_from_file(&p).is_none(),
        "原样读取仍按上限拒绝（附件口径不变）"
    );
    let part =
        super::media::tool_image_part_from_file(&p).expect("超限截图必须缩到上限内并附给模型");
    assert_eq!(part["type"], "image_url");
    let url = part["image_url"]["url"].as_str().unwrap();
    let b64 = url
        .strip_prefix("data:image/png;base64,")
        .unwrap_or_else(|| panic!("url 应为 PNG data URL：{url}"));
    let bytes = B64.decode(b64).expect("base64 应可解码");
    assert!(
        bytes.len() <= super::MAX_IMAGE_BYTES,
        "缩图后 {} 字节必须不超过上限",
        bytes.len()
    );
    let dim = image::load_from_memory(&bytes).expect("缩图仍是合法 PNG");
    assert!(dim.width() <= 1280);
    let voice_part = super::media::voice_tool_image_part_from_file(&p)
        .expect("语音档超限截图也必须缩到语音预算内");
    let voice_url = voice_part["image_url"]["url"].as_str().unwrap();
    let voice_b64 = voice_url
        .strip_prefix("data:image/png;base64,")
        .unwrap_or_else(|| panic!("url 应为 PNG data URL：{voice_url}"));
    let voice_bytes = B64.decode(voice_b64).expect("base64 应可解码");
    assert!(
        voice_bytes.len() <= crate::bot::constants::VC_SHOT_MAX_BYTES,
        "语音档缩图 {} 字节必须不超过 VC_SHOT_MAX_BYTES",
        voice_bytes.len()
    );
    let voice_dim = image::load_from_memory(&voice_bytes).expect("缩图仍是合法 PNG");
    assert!(voice_dim.width() <= 1024);
    let txt = dir.join("note.txt");
    std::fs::write(&txt, b"hello").unwrap();
    assert!(super::media::tool_image_part_from_file(&txt).is_none());
    assert!(super::media::tool_image_part_from_file(&dir.join("missing.png")).is_none());
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn voice_tool_image_part_shrinks_wide_screenshot_budget() {
    use base64::Engine as _;
    // 语音档 screenshot 图不论聊天档是否原样可附，都先缩到最宽 1024 / 语音字节上限。
    let (w, h) = (1400u32, 900u32);
    let img = image::RgbaImage::from_fn(w, h, |x, y| {
        image::Rgba([(x % 256) as u8, (y % 256) as u8, ((x + y) % 256) as u8, 255])
    });
    let mut cur = std::io::Cursor::new(Vec::new());
    img.write_to(&mut cur, image::ImageFormat::Png).unwrap();
    let raw = cur.into_inner();
    assert!(
        raw.len() <= super::MAX_IMAGE_BYTES,
        "造图需在聊天档原样上限内（{} 字节）",
        raw.len()
    );
    let dir = std::env::temp_dir().join(format!("wm_img_voice_{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("screen.png");
    std::fs::write(&p, &raw).unwrap();
    let chat = super::media::tool_image_part_from_file(&p).expect("聊天档工具图正常编码");
    let chat_url = chat["image_url"]["url"].as_str().unwrap();
    let chat_b64 = chat_url
        .strip_prefix("data:image/png;base64,")
        .unwrap_or_else(|| panic!("url 应为 PNG data URL：{chat_url}"));
    let chat_bytes = B64.decode(chat_b64).expect("base64 应可解码");
    let chat_img = image::load_from_memory(&chat_bytes).expect("合法 PNG");
    assert_eq!(chat_img.width(), w, "聊天档正常大小原样保留宽");
    let voice = super::media::voice_tool_image_part_from_file(&p).expect("语音档工具图重编码");
    let voice_url = voice["image_url"]["url"].as_str().unwrap();
    let voice_b64 = voice_url
        .strip_prefix("data:image/png;base64,")
        .unwrap_or_else(|| panic!("url 应为 PNG data URL：{voice_url}"));
    let voice_bytes = B64.decode(voice_b64).expect("base64 应可解码");
    assert!(
        voice_bytes.len() <= crate::bot::constants::VC_SHOT_MAX_BYTES,
        "语音档缩图 {} 字节必须不超过 VC_SHOT_MAX_BYTES",
        voice_bytes.len()
    );
    let voice_img = image::load_from_memory(&voice_bytes).expect("合法 PNG");
    assert!(
        voice_img.width() <= 1024,
        "语音档缩图宽 {} 必须 ≤1024",
        voice_img.width()
    );
    let txt = dir.join("note.txt");
    std::fs::write(&txt, b"hello").unwrap();
    assert!(super::media::voice_tool_image_part_from_file(&txt).is_none());
    assert!(
        super::media::voice_tool_image_part_from_file(&dir.join("missing.png")).is_none(),
        "缺失文件跳过"
    );
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn png_bytes_part_checks_bounds_and_builds_data_url() {
    assert!(
        super::media::image_part_from_png_bytes(&[]).is_none(),
        "空字节不得构建 image_url"
    );
    let oversized = vec![0u8; super::MAX_IMAGE_BYTES + 1];
    assert!(
        super::media::image_part_from_png_bytes(&oversized).is_none(),
        "超限字节不得构建 image_url"
    );
    let png = [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A];
    let part = super::media::image_part_from_png_bytes(&png).expect("合法 PNG 字节应转成 part");
    assert_eq!(part["type"], "image_url");
    let url = part["image_url"]["url"].as_str().unwrap();
    assert!(url.starts_with("data:image/png;base64,"), "url: {url}");
}
