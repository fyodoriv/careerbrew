"""The native day run prints the same session contracts as Python (issue #882).

#572 added the `/goal` lines to `sessions.SHARED_CONTRACT`; #537 merged later
with a Rust copy of the old text, so `day run --json` differed by its
`sessions` field and `step_rust28b2` failed on main. The Rust parity case
catches that only in the slow native part; this test reads both sources and
fails in the fast checks part, before any cargo build.
"""

import json
import re
from pathlib import Path

import pytest

from careerbrew.work import sessions

ROOT = Path(__file__).resolve().parents[2]
NATIVE = ROOT / "crates/cbcli/src/steps/rust29o_day_run.rs"


def _rust_const(source: str, name: str) -> str | None:
    """The value of `const NAME: &str = "...";` (a one-line literal; its escapes are JSON's)."""
    match = re.search(rf'^const {name}: &str = (".*");$', source, re.M)
    return json.loads(match.group(1)) if match else None


@pytest.mark.parametrize("name", ["CONTRACT", "SHARED_CONTRACT"])
def test_the_native_day_run_holds_the_python_session_contract(name):
    native = _rust_const(NATIVE.read_text(encoding="utf-8"), name)
    assert native is not None, f"{NATIVE.name} no longer defines {name} as a one-line literal; update this test"
    assert native == getattr(sessions, name), f"{name} in {NATIVE.name} drifted from src/careerbrew/work/sessions.py"


def test_the_reader_finds_a_drifted_constant():
    source = 'const SHARED_CONTRACT: &str = "old \\"text\\"\\n";\n'
    assert _rust_const(source, "SHARED_CONTRACT") == 'old "text"\n'
    assert _rust_const(source, "CONTRACT") is None
