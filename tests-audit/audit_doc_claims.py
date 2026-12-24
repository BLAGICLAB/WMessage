#!/usr/bin/env python3
"""回归卡片判据 ↔ 源码同源对拍（实机验收文档的「审计事件名」那一层）：

- 真相源：`src-tauri/src/**/*.rs` + `src/**/*.{ts,tsx}`
- 被查文档：`docs/realmachine-regression-test.md`、`docs/realmachine-rerun-2026-10-22.md`、
  `docs/realmachine-mutation-test-2026-10-23.md`、`docs/realmachine-mutation-test-2026-10-24.md`、
  `docs/realmachine-smoke-test-2026-10-25.md`、`docs/realmachine-smoke-test-2026-10-29.md`、
  `docs/realmachine-smoke-test-2026-11-03.md`、`docs/realmachine-smoke-test-2026-11-04.md`、
  `docs/WORK-ITEM-REDESIGN-PLAN-2026-11-04.md`、
  `docs/agent-audit-sop-zcode.md`（审计 SOP）

**为什么要有这道闸**：实机卡片的判据大半落在「审计里出现哪条事件」上。
卡片写的事件名一旦和代码分家（改名、删除、压根没写过），执行者在机器上
grep 不到那一行，只能靠猜来判断是「应用坏了」还是「文档过期」——
附录 D-3 就是这么被实机否证的（读了一半调用链，把「没走到那行代码」
误判成「那行代码有 bug」）。所以文档里引用的每个审计事件名都必须
在源码里真的存在。

**只查事件名这一层**：中文期望文案大量是「运行时拼出来的」（`format!` 组合、
占位符替换），整句比对会得到一堆假失败——那类文本按「判据原文在文档里、
实现改了由代码自身的单测钉住」处理，不在本闸硬对。

执行：python3 -m pytest tests-audit/audit_doc_claims.py -v
"""

from pathlib import Path
import re

import pytest

ROOT = Path(__file__).resolve().parent.parent
# 验收方案新起的卡集：glob 收进去，新增卡文件自动进对拍范围（漏加 = 事件名分家不被拦）
ACCEPTANCE_DOCS = sorted((ROOT / "docs/acceptance").glob("cards-*.md"))
DOCS = [
    ROOT / "docs/realmachine-regression-test.md",
    ROOT / "docs/realmachine-rerun-2026-10-22.md",
    ROOT / "docs/realmachine-mutation-test-2026-10-23.md",
    ROOT / "docs/realmachine-mutation-test-2026-10-24.md",
    ROOT / "docs/realmachine-smoke-test-2026-10-25.md",
    ROOT / "docs/realmachine-smoke-test-2026-10-29.md",
    ROOT / "docs/realmachine-smoke-test-2026-11-03.md",
    ROOT / "docs/realmachine-smoke-test-2026-11-04.md",
    ROOT / "docs/realmachine-smoke-test-2026-11-07.md",
    ROOT / "docs/realmachine-smoke-test-2026-11-15.md",
    ROOT / "docs/realmachine-smoke-test-2026-11-18.md",
    ROOT / "docs/realmachine-smoke-test-2026-11-18-full.md",
    ROOT / "docs/realmachine-smoke-test-2026-11-28.md",
    ROOT / "docs/realmachine-smoke-test-2026-12-13.md",
    ROOT / "docs/realmachine-smoke-test-2026-12-16.md",
    ROOT / "docs/realmachine-c13-smoke-test-2026-12-19.md",
    ROOT / "docs/realmachine-c11-batch1-2026-12-19.md",
    ROOT / "docs/realmachine-c11-batch2-2026-12-19.md",
    ROOT / "docs/realmachine-c11-batch3-2026-12-19.md",
    ROOT / "docs/realmachine-c11-batch4-2026-12-19.md",
    ROOT / "docs/realmachine-c11-batch5-2026-12-19.md",
    ROOT / "docs/realmachine-c11-batch6-2026-12-19.md",
    ROOT / "docs/realmachine-c11-batch7-2026-12-19.md",
    ROOT / "docs/realmachine-c11-batch8-2026-12-20.md",
    ROOT / "docs/realmachine-c11-batch9-2026-12-20.md",
    ROOT / "docs/realmachine-c11-batch10-2026-12-20.md",
    ROOT / "docs/realmachine-c11-batch11-2026-12-20.md",
    ROOT / "docs/realmachine-c11-batch12-2026-12-20.md",
    ROOT / "docs/realmachine-c11-batch13-2026-12-20.md",
    ROOT / "docs/realmachine-c11-batch14-2026-12-20.md",
    ROOT / "docs/realmachine-c11-batch15-2026-12-20.md",
    ROOT / "docs/realmachine-c11-batch16-2026-12-20.md",
    ROOT / "docs/realmachine-c11-batch17-2026-12-21.md",
    ROOT / "docs/realmachine-c11-batch18-2026-12-21.md",
    ROOT / "docs/realmachine-c11-batch19-2026-12-21.md",
    ROOT / "docs/realmachine-c11-batch20-2026-12-21.md",
    ROOT / "docs/realmachine-c11-batch21-2026-12-21.md",
    ROOT / "docs/realmachine-c11-batch22-2026-12-22.md",
    ROOT / "docs/realmachine-c11-batch23-2026-12-22.md",
    ROOT / "docs/realmachine-c11-batch24-2026-12-22.md",
    ROOT / "docs/realmachine-c11-batch25-2026-12-22.md",
    ROOT / "docs/realmachine-c11-batch26-2026-12-22.md",
    ROOT / "docs/realmachine-c11-batch27-2026-12-22.md",
    ROOT / "docs/realmachine-c11-batch28-2026-12-23.md",
    ROOT / "docs/realmachine-c11-batch29-2026-12-23.md",
    ROOT / "docs/realmachine-c11-batch30-2026-12-23.md",
    ROOT / "docs/realmachine-c11-batch31-2026-12-23.md",
    ROOT / "docs/realmachine-c11-batch32-2026-12-23.md",
    ROOT / "docs/realmachine-c11-batch33-2026-12-23.md",
    ROOT / "docs/realmachine-c11-batch34-2026-12-24.md",
    ROOT / "docs/realmachine-windows-v070-2026-12-24.md",
    ROOT / "docs/realmachine-voice-2026-12-25.md",
    ROOT / "docs/WORK-ITEM-REDESIGN-PLAN-2026-11-04.md",
    ROOT / "docs/ACCEPTANCE-PLAN-2026-10-30.md",
    ROOT / "docs/agent-audit-sop-zcode.md",
    ROOT / "docs/STREAM-BREAK-RECOVERY-AND-WINDOWS-RUNTIME-FIX-2026-11-14.md",
    *ACCEPTANCE_DOCS,
]
SRC_DIRS = [ROOT / "src-tauri/src", ROOT / "src"]

# 文件名 / 主机名 / 领域名词——长得像 `a.b` 但不是审计事件
FILE_EXTS = (
    ".rs",
    ".dll",
    ".exe",
    ".py",
    ".json",
    ".ps1",
    ".sh",
    ".md",
    ".toml",
    ".ts",
    ".tsx",
    ".js",
    ".html",
    ".png",
    ".db",
    ".flag",
    ".zip",
    ".log",
)
# 逐条写明理由：这些 token 形似事件名，实则不是事件
NOT_EVENTS = {
    "http.server": "Python 标准库模块名（python -m http.server）",
    "urllib.request": "Python 标准库模块名（run_python 联网探测示例里的 import）",
    "meta.rollback": "技能 frontmatter 的字段名，不是审计事件",
    "subagent.max_wall_secs": "已退役的参数表键（墙钟整套取消），只在历史实机方案里出现",
    "loop.tool_window_trigger_chars": "已删的参数表只读行（随参数卡退役），只在历史实机方案里出现",
    "loop.tool_window_keep_recent": "已删的参数表只读行（随参数卡退役），只在历史实机方案里出现",
    "loop.history_truncate_target_pct": "已删的参数表键（Agent 参数全常量化），只在历史实机方案里出现",
    "loop.reasoning_echo_enabled": "已删的参数表键（回灌改「发了就回」），只在历史实机方案里出现",
    "loop.in_turn_context_edit": "已删的参数表键（滑动窗恒开），只在历史实机方案里出现",
    "loop.history_budget_chars": "已删的参数表键（历史预算 128K 常量化），只在历史实机方案里出现",
    "microsoft.ml.onnxruntime": "NuGet 包名（onnxruntime 依赖缺失诊断的引用），不是审计事件",
}

EVENT_RE = re.compile(r"^[a-z][a-z0-9_]*(\.[a-z0-9_]+)+$")


def source_blob() -> str:
    parts = []
    for d in SRC_DIRS:
        for p in d.rglob("*"):
            if p.suffix in (".rs", ".ts", ".tsx") and p.is_file():
                parts.append(p.read_text(errors="ignore"))
    return "\n".join(parts)


def event_candidates() -> list[tuple[str, int, str]]:
    """文档里形如 `a.b` 的审计事件名候选：(文档名, 行号, token)"""
    out = []
    for doc in DOCS:
        for lineno, line in enumerate(doc.read_text().splitlines(), 1):
            for span in re.findall(r"`([^`\n]+)`", line):
                if not EVENT_RE.match(span):
                    continue
                if span.endswith(FILE_EXTS) or "www." in span:
                    continue
                if span in NOT_EVENTS:
                    continue
                out.append((doc.name, lineno, span))
    return out


def in_source(token: str, blob: str) -> bool:
    if token in blob:
        return True
    # 运行时拼出来的事件名（如 `manage_file.{action}`）：前缀一致即算命中
    parts = token.split(".")
    for i in range(len(parts) - 1, 0, -1):
        if f"{'.'.join(parts[:i])}.{{" in blob:
            return True
    return False


def test_event_names_exist_in_source():
    blob = source_blob()
    cands = event_candidates()
    assert cands, "没解析到任何审计事件名——文档的引用写法变了吗？"
    missing = [(d, n, t) for d, n, t in cands if not in_source(t, blob)]
    if missing:
        detail = "\n".join(f"  {d}:{n}  {t}" for d, n, t in missing)
        pytest.fail(
            "文档引用的审计事件名在源码里不存在：\n"
            f"{detail}\n"
            "（要么代码改了名——改文档；要么文档写了从未存在的事件——核对来源）"
        )
