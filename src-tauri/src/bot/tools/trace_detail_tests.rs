//! lookup_receipt 回显的上限必须跟着存档字节上限走（V254 的防线）。
//!
//! 存档原文按 `SPAN_TEXT_MAX`（16KB）截断，回显若比存档还小，模型拿到的是
//! 「被截过的那份」却以为拿到全文——尾部内容永远召不回来（上下文里表现为
//! 「模型引用了存档尾部的数 → 被判无出处」）。
use super::*;

#[test]
fn receipt_detail_budget_matches_archive_byte_cap() {
    assert_eq!(
        DETAIL_CHARS,
        crate::db::trace::SPAN_TEXT_MAX,
        "回显上限必须等于存档字节上限（回显比存档小 → 尾部内容永久召不回）"
    );
}

#[test]
fn truncate_chars_keeps_char_boundary_and_marks_cut() {
    let long = "字".repeat(10);
    let out = truncate_chars(&long, 3, true);
    assert_eq!(out.chars().count(), 4, "截 3 字 + 省略号标记");
    assert!(out.ends_with('…'), "截断要留标记（模型知道这是截断的）");
    assert_eq!(truncate_chars("短", 3, true), "短", "未超限原样返回");
}
