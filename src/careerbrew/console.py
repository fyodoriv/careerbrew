"""The `careerbrew` console script: answer `--version` and `where` before the CLI loads (issue #938).

`careerbrew.cli` imports every command module. That takes hundreds of milliseconds warm, and seconds after a
`git pull` makes Python compile the changed modules again. These two answers need only the package version and the
checkout path, so they never import it. Every other argv runs `cli.main` as before.
"""

from __future__ import annotations

import sys


def main() -> int:
    rest = sys.argv[1:]
    if rest == ["--version"]:  # the same line argparse prints for `careerbrew --version`
        from . import __version__

        print(f"careerbrew {__version__}")
        return 0
    if rest == ["where"]:  # the shell launcher's checkout lookup (scripts/install-launcher.sh)
        from .paths import REPO_ROOT

        print(REPO_ROOT)
        return 0
    from .cli import main as cli_main

    return cli_main()
