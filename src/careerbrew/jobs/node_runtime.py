"""Node engine range for the pinned career-ops release, shared with setup and doctor."""

from __future__ import annotations

import re
import subprocess
import sys
from collections.abc import Callable
from typing import Any

MIN_LTS = (22, 13)
MIN_LATER = (23, 4)
REQUIREMENT = f"Node {MIN_LTS[0]}.{MIN_LTS[1]}+ on 22.x, or {MIN_LATER[0]}.{MIN_LATER[1]}+"


def node_version(runner: Callable[..., Any] = subprocess.run) -> tuple[int, int] | None:
    try:
        result = runner(["node", "--version"], capture_output=True, text=True, check=False)
    except OSError:
        return None
    match = re.fullmatch(r"v?(\d+)\.(\d+)\.\d+", result.stdout.strip())
    if result.returncode or not match:
        return None
    return int(match[1]), int(match[2])


def supported(version: tuple[int, int] | None) -> bool:
    return version is not None and (version[0] == MIN_LTS[0] and version >= MIN_LTS or version >= MIN_LATER)


if __name__ == "__main__":
    print(REQUIREMENT)
    sys.exit(0 if sys.argv[1:] == ["--requirement"] or supported(node_version()) else 1)
