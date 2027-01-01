/** 系统音色朗读的文本准备：Markdown 清洗 + 流式按句切分。 */

/** 单句上限（按码点）：超长无标点文本在软分隔符处切，避免一句朗读过长 */
const MAX_SENTENCE_CHARS = 160;
/** 软切下限：避免在极短位置（如第 1 个逗号）切出碎句 */
const SOFT_MIN_CUT = 40;
/** 首句短切：在首个分句处提前开播（按码点，过短如“好的，”不切） */
const FIRST_SHORT_MIN_CHARS = 4;
const FIRST_SHORT_MAX_CHARS = 16;
/** 流式预切：未等到句末标点时，积累到阈值就在分句处先切一段送入合成 */
const PRE_SYNTH_CUT_CHARS = 48;
const PRE_SYNTH_MIN_CUT = 16;

const TERMINATORS = new Set(["。", "！", "？", "!", "?", "；", ";", "\n"]);
const TAIL_PUNCT = new Set(["。", "！", "？", "!", "?", "；", ";"]);
const CLOSERS = new Set(["”", "’", "」", "』", "）", ")", "】", "》", "\"", "'"]);
const SOFT_BREAKS = new Set(["，", ",", "、", "：", ":", " ", "\t"]);
const SOFT_END_PUNCT = new Set(["，", ",", "、", "：", ":"]);
const RULE_LINE = /^\s*([-*_])(?:\s*\1){2,}\s*$/;

function isTableDivider(line: string): boolean {
  if (!line.includes("-")) return false;
  const cells = line
    .replace(/^\s*\|/, "")
    .replace(/\|\s*$/, "")
    .split("|");
  return cells.every((cell) => /^:?-{2,}:?$/.test(cell.trim()));
}

/** 清掉不适合朗读的 Markdown 标记；纯符号/空白返回空串 */
export function cleanMarkdown(raw: string): string {
  let text = raw;
  // 图片不朗读；链接保留文字、去掉地址；裸链接不朗读
  text = text.replace(/!\[[^\]]*\]\([^)]*\)/g, " ");
  text = text.replace(/\[([^\]]*)\]\([^)]*\)/g, "$1");
  text = text.replace(/https?:\/\/[^\s)\]」』】>]+/g, " ");
  text = text
    .split(/\r?\n/)
    .filter((line) => !isTableDivider(line) && !RULE_LINE.test(line))
    .map((line) =>
      line
        .replace(/^\s{0,3}#{1,6}\s+/, "")
        .replace(/^\s{0,3}>\s?/, "")
        .replace(/^\s*(?:[-*+]|\d+[.)])\s+/, "")
        .replace(/^\[[ xX]\]\s+/, ""),
    )
    .join("\n");
  // 表格竖线变空格，强调/行内代码标记去掉
  text = text.replace(/\|/g, " ");
  text = text
    .replace(/```+/g, "")
    .replace(/`/g, "")
    .replace(/\*\*|__|~~|\*/g, "");
  text = text.replace(/\s+/g, " ").trim();
  if (!/[\p{L}\p{N}]/u.test(text)) return "";
  return text;
}

type LineStartDecision =
  | { kind: "wait" }
  | { kind: "normal" }
  | { kind: "fence"; offset: number; char: "`" | "~"; len: number };

/** 行首围栏判定：最多 3 个前导空格后连续 ≥3 个 ` 或 ~ 视为开围栏 */
function lineStartDecision(raw: string): LineStartDecision {
  let i = 0;
  while (i < raw.length && raw[i] === " " && i < 4) i++;
  if (i > 3) return { kind: "normal" };
  if (i >= raw.length) return { kind: "wait" };
  const ch = raw[i];
  if (ch !== "`" && ch !== "~") return { kind: "normal" };
  let run = 0;
  while (i + run < raw.length && raw[i + run] === ch) run++;
  if (run >= 3) {
    return { kind: "fence", offset: i + run, char: ch, len: run };
  }
  if (i + run >= raw.length) return { kind: "wait" };
  return { kind: "normal" };
}

function isClosingFence(line: string, ch: string, minLen: number): boolean {
  let i = 0;
  while (i < line.length && line[i] === " " && i <= 3) i++;
  if (i > 3) return false;
  let run = 0;
  while (i + run < line.length && line[i + run] === ch) run++;
  if (run < minLen) return false;
  return /^[ \t]*$/.test(line.slice(i + run));
}

type SentencePiece = { text: string; rest: string; endedLine: boolean };

/** 分句断点：全角逗号/冒号，或后跟空白的半角逗号/冒号（避开 URL 的 https:） */
function isClauseBreak(chars: string[], index: number): boolean {
  const ch = chars[index];
  if (ch === "，" || ch === "：") return true;
  if (ch === "," || ch === ":") {
    const next = chars[index + 1];
    return next !== undefined && /\s/.test(next);
  }
  return false;
}

/** 预切断点：分句标点或空白 */
function isPreSynthBreak(chars: string[], index: number): boolean {
  const ch = chars[index];
  return isClauseBreak(chars, index) || ch === " " || ch === "\t";
}

/** 切出的片段若以逗号/冒号/顿号收尾，改成句号，保证每个朗读片段都是完整句 */
function withSentenceEnd(text: string): string {
  const chars = Array.from(text);
  for (let i = chars.length - 1; i >= 0; i--) {
    const ch = chars[i];
    if (CLOSERS.has(ch)) continue;
    if (SOFT_END_PUNCT.has(ch)) chars[i] = "。";
    break;
  }
  return chars.join("");
}

/** 流式句子缓冲：跳过 ``` / ~~~ 代码围栏（跨 delta 分片），按标点/换行切句 */
export class TtsSentenceBuffer {
  private raw = "";
  private inFence = false;
  private fenceChar = "";
  private fenceLen = 3;
  private fenceAtLineStart = true;
  private atLineStart = true;
  private firstShortPending = true;

  /** 喂入一段流式增量，返回已切出的可朗读句子（已清洗、非空） */
  push(delta: string): string[] {
    if (delta) this.raw += delta.replace(/\r\n?/g, "\n");
    return this.drain();
  }

  /** 轮次结束：把剩余文本冲刷为句子并重置状态（未闭合的代码围栏丢弃） */
  flush(): string[] {
    const out = this.push("\n");
    this.reset();
    return out;
  }

  reset(): void {
    this.raw = "";
    this.inFence = false;
    this.fenceChar = "";
    this.fenceLen = 3;
    this.fenceAtLineStart = true;
    this.atLineStart = true;
    this.firstShortPending = true;
  }

  private drain(): string[] {
    const out: string[] = [];
    for (;;) {
      if (this.inFence) {
        if (!this.fenceAtLineStart) {
          // 开围栏行的剩余部分（信息串）整段丢弃
          const nl = this.raw.indexOf("\n");
          if (nl < 0) {
            this.raw = "";
            return out;
          }
          this.raw = this.raw.slice(nl + 1);
          this.fenceAtLineStart = true;
          continue;
        }
        const nl = this.raw.indexOf("\n");
        if (nl < 0) return out;
        const line = this.raw.slice(0, nl);
        this.raw = this.raw.slice(nl + 1);
        if (isClosingFence(line, this.fenceChar, this.fenceLen)) {
          this.inFence = false;
          this.atLineStart = true;
        }
        continue;
      }
      if (this.raw.length === 0) return out;
      if (this.atLineStart) {
        const decision = lineStartDecision(this.raw);
        if (decision.kind === "wait") return out;
        if (decision.kind === "fence") {
          this.raw = this.raw.slice(decision.offset);
          this.inFence = true;
          this.fenceChar = decision.char;
          this.fenceLen = decision.len;
          this.fenceAtLineStart = false;
          this.atLineStart = false;
          continue;
        }
        this.atLineStart = false;
      }
      if (this.firstShortPending) {
        const short = this.takeShortFirst(this.raw);
        if (short) {
          this.raw = short.rest;
          const cleaned = cleanMarkdown(short.text);
          if (cleaned) {
            out.push(withSentenceEnd(cleaned));
            this.firstShortPending = false;
          }
          continue;
        }
      }
      const piece = this.takeSentence();
      if (!piece) return out;
      this.raw = piece.rest;
      if (piece.endedLine) this.atLineStart = true;
      const cleaned = cleanMarkdown(piece.text);
      if (cleaned) {
        out.push(withSentenceEnd(cleaned));
        this.firstShortPending = false;
      }
    }
  }

  /** 首句短切：在首个分句标点处先吐一段，跳过过短分句与 Markdown 方括号内标点 */
  private takeShortFirst(raw: string): SentencePiece | null {
    const chars = Array.from(raw);
    const limit = Math.min(chars.length, FIRST_SHORT_MAX_CHARS);
    let bracketDepth = 0;
    for (let i = 0; i < limit; i++) {
      const ch = chars[i];
      if (ch === "[") bracketDepth++;
      else if (ch === "]" && bracketDepth > 0) bracketDepth--;
      if (bracketDepth > 0 || !isClauseBreak(chars, i)) continue;
      if (i + 1 < FIRST_SHORT_MIN_CHARS) continue;
      let end = i + 1;
      while (end < chars.length && CLOSERS.has(chars[end])) end++;
      return {
        text: chars.slice(0, end).join(""),
        rest: chars.slice(end).join(""),
        endedLine: false,
      };
    }
    return null;
  }

  private takeSentence(): SentencePiece | null {
    const raw = this.raw;
    let termIdx = -1;
    for (let i = 0; i < raw.length; i++) {
      if (TERMINATORS.has(raw[i])) {
        termIdx = i;
        break;
      }
    }
    if (termIdx >= 0) {
      const head = raw.slice(0, termIdx);
      if (Array.from(head).length <= MAX_SENTENCE_CHARS) {
        if (raw[termIdx] === "\n") {
          return {
            text: head,
            rest: raw.slice(termIdx + 1),
            endedLine: true,
          };
        }
        let end = termIdx + 1;
        while (
          end < raw.length &&
          (TAIL_PUNCT.has(raw[end]) || CLOSERS.has(raw[end]))
        ) {
          end++;
        }
        return {
          text: raw.slice(0, end),
          rest: raw.slice(end),
          endedLine: false,
        };
      }
    }
    const chars = Array.from(raw);
    if (termIdx < 0 && chars.length >= PRE_SYNTH_CUT_CHARS) {
      let bracketDepth = 0;
      let cut = -1;
      const scanLimit = Math.min(chars.length, PRE_SYNTH_CUT_CHARS);
      for (let i = 0; i < scanLimit; i++) {
        const ch = chars[i];
        if (ch === "[") bracketDepth++;
        else if (ch === "]" && bracketDepth > 0) bracketDepth--;
        if (bracketDepth > 0) continue;
        if (isPreSynthBreak(chars, i) && i + 1 >= PRE_SYNTH_MIN_CUT) cut = i;
      }
      if (cut >= 0) {
        let end = cut + 1;
        while (end < chars.length && CLOSERS.has(chars[end])) end++;
        return {
          text: chars.slice(0, end).join(""),
          rest: chars.slice(end).join(""),
          endedLine: false,
        };
      }
    }
    if (chars.length < MAX_SENTENCE_CHARS) return null;
    let cut = MAX_SENTENCE_CHARS;
    for (let j = MAX_SENTENCE_CHARS - 1; j >= SOFT_MIN_CUT; j--) {
      if (SOFT_BREAKS.has(chars[j])) {
        cut = j + 1;
        break;
      }
    }
    return {
      text: chars.slice(0, cut).join(""),
      rest: chars.slice(cut).join(""),
      endedLine: false,
    };
  }
}
