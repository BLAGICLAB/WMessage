import { describe, expect, it } from "vitest";
import { TtsSentenceBuffer, cleanMarkdown } from "./ttsText";

describe("cleanMarkdown", () => {
  it("去图片与裸链接、链接保留文字、去结构标记与强调符号", () => {
    const raw =
      "## 标题\n- **条目**：看 [文档](https://example.com/a) 和 ![示意图](https://x/y.png)\n> 引用 https://example.com/b";
    const out = cleanMarkdown(raw);
    expect(out).not.toContain("http");
    expect(out).not.toContain("**");
    expect(out).not.toContain("#");
    expect(out).not.toContain("示意图");
    expect(out).toContain("标题");
    expect(out).toContain("条目");
    expect(out).toContain("文档");
    expect(out).toContain("引用");
  });

  it("表格分隔行与分隔线丢弃、竖线变空格、纯符号清空", () => {
    const raw = "| 列A | 列B |\n| --- | --- |\n| 甲 | 乙 |\n---";
    const out = cleanMarkdown(raw);
    expect(out).not.toContain("---");
    expect(out).not.toContain("|");
    expect(out).toContain("列A");
    expect(out).toContain("甲 乙");
    expect(cleanMarkdown("**  ---  `` ")).toBe("");
  });
});

describe("TtsSentenceBuffer", () => {
  it("按中文标点切句并保留后引号", () => {
    const buf = new TtsSentenceBuffer();
    expect(buf.push("你好。世界！")).toEqual(["你好。", "世界！"]);
    expect(buf.push("他说：“好。”然后")).toEqual(["他说：“好。”"]);
    expect(buf.flush()).toEqual(["然后"]);
    expect(buf.flush()).toEqual([]);
  });

  it("跳过跨 delta 分片的代码围栏（``` 与 ~~~）", () => {
    const buf = new TtsSentenceBuffer();
    const out: string[] = [];
    out.push(...buf.push("前文。\n"));
    out.push(...buf.push("``"));
    out.push(...buf.push("`ts\nconst a = 1;\n```\n后文。"));
    expect(out).toEqual(["前文。", "后文。"]);
    out.push(...buf.push("\n~~~"));
    out.push(...buf.push("py\nprint(1)\n~~~\n结尾。"));
    expect(out).toEqual(["前文。", "后文。", "结尾。"]);
    expect(buf.flush()).toEqual([]);
  });

  it("未闭合代码围栏在 flush 时丢弃", () => {
    const buf = new TtsSentenceBuffer();
    expect(buf.push("开头。\n```\nconst x = 1")).toEqual(["开头。"]);
    expect(buf.flush()).toEqual([]);
  });

  it("超长无标点文本在软分隔处或上限处切分", () => {
    const buf = new TtsSentenceBuffer();
    const long = "甲".repeat(200);
    expect(buf.push(long)).toEqual(["甲".repeat(160)]);
    expect(buf.flush()).toEqual(["甲".repeat(40)]);

    const buf2 = new TtsSentenceBuffer();
    const withComma = `${"乙".repeat(100)}，${"丙".repeat(100)}`;
    expect(buf2.push(withComma)).toEqual([`${"乙".repeat(100)}。`]);
    expect(buf2.flush()).toEqual(["丙".repeat(100)]);
  });

  it("首句在分句处短切并改成句号，后续只按句切分", () => {
    const buf = new TtsSentenceBuffer();
    expect(buf.push("我们可以先检查配置文件，")).toEqual([
      "我们可以先检查配置文件。",
    ]);
    expect(buf.push("然后重启应用看看效果。")).toEqual([
      "然后重启应用看看效果。",
    ]);

    const buf2 = new TtsSentenceBuffer();
    expect(buf2.push("第一句前半，后半。第二句前半，后半。")).toEqual([
      "第一句前半。",
      "后半。",
      "第二句前半，后半。",
    ]);
  });

  it("首句短切跳过过短分句与 Markdown 链接内标点", () => {
    const buf = new TtsSentenceBuffer();
    expect(buf.push("好的，我来处理。")).toEqual(["好的，我来处理。"]);

    const buf2 = new TtsSentenceBuffer();
    expect(
      buf2.push("[文档，说明](https://example.com/a)很好看。"),
    ).toEqual(["文档，说明很好看。"]);
  });

  it("流式长句到阈值后在分句处预切，整句一次到达时保持整句", () => {
    const head = `${"一".repeat(24)}，`;
    const tail = "二".repeat(24);
    const streaming = new TtsSentenceBuffer();
    expect(streaming.push(head + tail)).toEqual([`${"一".repeat(24)}。`]);
    expect(streaming.flush()).toEqual([tail]);

    const whole = new TtsSentenceBuffer();
    expect(whole.push(`${head}${tail}。`)).toEqual([`${head}${tail}。`]);
  });

  it("纯符号句子清洗后为空串时不吐出", () => {
    const buf = new TtsSentenceBuffer();
    expect(buf.push("**。")).toEqual([]);
    expect(buf.flush()).toEqual([]);
  });
});
