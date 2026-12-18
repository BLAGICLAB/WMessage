#!/usr/bin/env python3
"""生产 CSP 配置守卫：指令分号、关键收紧项与验证覆盖配置同步。

背景（2026-12-18 全量审计发现）：`tauri.conf.json` 的 `font-src 'self' object-src 'none'`
缺一个分号，`object-src 'none'` 被并入 `font-src` 的源列表而静默失效，回落到
`default-src 'self'`。配置文本不是源码，clippy/tsc 都不看它——本守卫守住三条：
1. 指令名合法（指令名不可能是源 token；出现 `-src` 等粘连即缺分号）；
2. 关键收紧指令独立在场：`object-src 'none'` / `base-uri 'self'` / `frame-ancestors 'none'`；
3. 生产 CSP 不含 `unsafe-eval`，且 `tauri.csp-verify.json` 与生产 CSP 保持一致。

执行：python3 -m pytest tests-audit/audit_csp_config.py -v
"""

from pathlib import Path
import json
import re

ROOT = Path(__file__).resolve().parent.parent
CONF = ROOT / "src-tauri/tauri.conf.json"
VERIFY = ROOT / "src-tauri/tauri.csp-verify.json"

DIRECTIVE_RE = re.compile(r"^[a-z][a-z-]*$")
# 必须独立成条的关键收紧指令（值是源列表）
REQUIRED = {
    "object-src": ["'none'"],
    "base-uri": ["'self'"],
    "frame-ancestors": ["'none'"],
}


def prod_csp() -> str:
    conf = json.loads(CONF.read_text(encoding="utf-8"))
    return conf["app"]["security"]["csp"]


def parse_csp(csp: str) -> dict[str, list[str]]:
    directives: dict[str, list[str]] = {}
    for raw in csp.split(";"):
        part = raw.strip()
        if not part:
            continue
        tokens = part.split()
        name = tokens[0]
        assert DIRECTIVE_RE.match(name), (
            f"CSP 指令名非法：{name!r}——多半是上一条指令缺分号，"
            f"两条指令粘成了一串 token"
        )
        directives[name] = tokens[1:]
    return directives


def test_csp_directives_are_separated_and_well_formed():
    directives = parse_csp(prod_csp())
    for name, sources in directives.items():
        for token in sources:
            assert not token.endswith("-src"), (
                f"CSP {name} 的源列表里出现指令名 {token!r}："
                f"{name} 前一条指令缺少分号（分号缺失会让后一条指令并入前一条源列表）"
            )
            assert token not in REQUIRED and token not in ("base-uri", "frame-ancestors"), (
                f"CSP {name} 的源列表里粘连了指令名 {token!r}——检查分号分隔"
            )


def test_required_hardening_directives_are_present():
    directives = parse_csp(prod_csp())
    for name, expected in REQUIRED.items():
        assert directives.get(name) == expected, (
            f"生产 CSP 缺少独立指令 {name} {' '.join(expected)}"
            f"（实际解析为 {directives.get(name)!r}）"
        )


def test_prod_csp_has_no_unsafe_eval():
    assert "unsafe-eval" not in prod_csp(), (
        "生产 CSP 不得放行 unsafe-eval（见 tests-audit/audit_no_eval.py 契约）"
    )


def test_verify_overlay_matches_prod_csp():
    verify = json.loads(VERIFY.read_text(encoding="utf-8"))
    assert verify["app"]["security"]["csp"] == prod_csp(), (
        "tauri.csp-verify.json 与 tauri.conf.json 的生产 CSP 不同步："
        "验证覆盖配置过期会让 CSP 验证结论失真"
    )
