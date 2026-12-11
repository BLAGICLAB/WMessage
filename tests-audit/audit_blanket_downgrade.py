#!/usr/bin/env python3
"""ACC-E-04（SPEC 3-60）L0 门禁项的自动化锚点。

- 判据 4 反向注入：临时造一个含 blanket 降级的新增行（未跟踪 .rs 文件），
  直跑 `scripts/check-blanket-downgrade.sh`（test-fast.sh 步骤 0.5 的独立形态），
  断言它被拦下（退出码非 0）；带 `audit-ok` 的同行放行——证明防线有牙齿。
- 判据 5 audit-ok 逐条核查：源码里同时含 `audit-ok` 与 blanket 模式的**代码行**，
  每一行都必须带说明文字（token 之外还有理由）。

探针文件走 try/finally 清理——残留会让后续门禁误红。
"""

import pathlib
import subprocess
import uuid

import pytest

ROOT = pathlib.Path(__file__).resolve().parent.parent
CHECK = ROOT / "scripts" / "check-blanket-downgrade.sh"
PROBE_DIR = ROOT / "src-tauri" / "src"


def run_check() -> subprocess.CompletedProcess:
    return subprocess.run(
        ["bash", str(CHECK)], capture_output=True, text=True, timeout=120
    )


@pytest.fixture()
def probe_file():
    """在 src-tauri/src 下放一个未跟踪的探针 .rs；用完即删（含崩溃路径）。"""
    path = PROBE_DIR / f"__downgrade_probe_{uuid.uuid4().hex[:8]}.rs"
    yield path
    if path.exists():
        path.unlink()


def test_reverse_injection_is_blocked(probe_file: pathlib.Path):
    probe_file.write_text(
        'fn _probe() { let _ = crate::error::CommandError::from("x"); }\n',
        encoding="utf-8",
    )
    r = run_check()
    assert r.returncode != 0, "blanket 降级的新增行必须被防线拦下（防线空转）"
    assert "CommandError::from" in r.stdout, "拦下时必须打印命中行"


def test_audit_ok_line_passes(probe_file: pathlib.Path):
    probe_file.write_text(
        'fn _probe() { let _ = crate::error::CommandError::from("x"); } '
        '// audit-ok: 探针行——本文件随测试即删，非业务代码\n',
        encoding="utf-8",
    )
    r = run_check()
    assert r.returncode == 0, f"行内带 audit-ok 的行必须放行：{r.stdout}"


def test_clean_worktree_passes():
    r = run_check()
    assert r.returncode == 0, f"干净工作区必须通过（当前命中见输出）：{r.stdout}"


def test_every_audit_ok_blanket_line_carries_rationale():
    """判据 5 的自动化形态：audit-ok + blanket 模式的代码行必须有说明。

    纯注释行（不含 blanket 模式）不算——防线只看代码行。
    """
    pat_ok = "audit-ok"
    import re

    blanket = re.compile(r"CommandError::from\(|: CommandError = .*\.into\(\)")
    offenders = []
    for rs in (ROOT / "src-tauri" / "src").rglob("*.rs"):
        for i, line in enumerate(rs.read_text(encoding="utf-8").splitlines(), 1):
            if pat_ok in line and blanket.search(line):
                rationale = line.split(pat_ok, 1)[1].strip(" ：:")
                if len(rationale) < 6:
                    offenders.append(f"{rs.relative_to(ROOT)}:{i}: {line.strip()}")
    assert not offenders, (
        "audit-ok 放行行必须写明为什么该是内部故障：\n" + "\n".join(offenders)
    )
