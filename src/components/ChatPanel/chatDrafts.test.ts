import { beforeEach, describe, expect, it, vi } from "vitest";
import { readChatDrafts, writeChatDrafts, type ChatDraft } from "./chatDrafts";

const KEY = "wmessage-chat-drafts";

beforeEach(() => {
  localStorage.clear();
});

describe("chatDrafts（按会话落盘的输入区草稿）", () => {
  it("写盘剪掉空草稿，非空草稿保留 text/files/refs 三段并可原样读回", () => {
    const drafts = new Map<string, ChatDraft>([
      ["empty", { text: "", files: [], refs: [] }],
      [
        "s1",
        {
          text: "没发出去的半句话",
          files: ["/tmp/a.docx"],
          refs: [{ id: "t1", title: "写周报" }],
        },
      ],
      ["s2", { text: "", files: ["/tmp/b.png"], refs: [] }],
    ]);
    writeChatDrafts(drafts);

    const raw = localStorage.getItem(KEY);
    expect(raw).not.toBeNull();
    expect(JSON.parse(raw as string)).toEqual({
      s1: {
        text: "没发出去的半句话",
        files: ["/tmp/a.docx"],
        refs: [{ id: "t1", title: "写周报" }],
      },
      s2: { text: "", files: ["/tmp/b.png"], refs: [] },
    });
    const back = readChatDrafts();
    expect(back.size).toBe(2);
    expect(back.has("empty")).toBe(false);
    expect(back.get("s1")).toEqual({
      text: "没发出去的半句话",
      files: ["/tmp/a.docx"],
      refs: [{ id: "t1", title: "写周报" }],
    });
    expect(back.get("s2")).toEqual({
      text: "",
      files: ["/tmp/b.png"],
      refs: [],
    });
  });

  it("坏 JSON 或非对象内容归一到空表，不抛错", () => {
    localStorage.setItem(KEY, "{oops");
    expect(readChatDrafts().size).toBe(0);
    localStorage.setItem(KEY, "null");
    expect(readChatDrafts().size).toBe(0);
    localStorage.setItem(KEY, "[]");
    expect(readChatDrafts().size).toBe(0);
    localStorage.removeItem(KEY);
    expect(readChatDrafts().size).toBe(0);
  });

  it("脏字段归一：非字符串 text 回空、files 过滤非字符串、refs 过滤缺 id/title 的项", () => {
    localStorage.setItem(
      KEY,
      JSON.stringify({
        s1: {
          text: 42,
          files: ["/a", 3, null, "/b"],
          refs: [
            { id: "t1", title: "写周报" },
            null,
            { id: 5, title: "数字 id" },
            { id: "t2" },
          ],
        },
        s2: "形状完全不对",
        s3: { text: "留着", files: "不是数组", refs: {} },
      }),
    );
    const back = readChatDrafts();
    expect(back.get("s1")).toEqual({
      text: "",
      files: ["/a", "/b"],
      refs: [{ id: "t1", title: "写周报" }],
    });
    expect(back.has("s2")).toBe(false);
    expect(back.get("s3")).toEqual({ text: "留着", files: [], refs: [] });
  });

  it("写入失败（配额满等）静默跳过，不把异常抛进输入区", () => {
    const spy = vi.spyOn(localStorage, "setItem").mockImplementation(() => {
      throw new Error("QuotaExceededError");
    });
    try {
      expect(() =>
        writeChatDrafts(
          new Map([["s1", { text: "写不进去", files: [], refs: [] }]]),
        ),
      ).not.toThrow();
      expect(spy).toHaveBeenCalledTimes(1);
    } finally {
      spy.mockRestore();
    }
  });
});
