//! The Python that reads the argparse tree. The parser is Python code until
//! rust-26 makes the registry generate it, so only this read stays in Python.
//! `crates/cbcli/tests/step_registry.rs` includes this file too.

/// Definitions only: `export()`, `render()` and `_group_flag()`.
pub const EXPORT: &str = r#"
import argparse, json, os, sys
from typing import Any

COLUMNS = 80


def _help_texts(parser: argparse.ArgumentParser, path: tuple[str, ...] = ()) -> dict[str, str]:
    out = {" ".join(path): parser.format_help()}
    for a in parser._actions:
        if isinstance(a, argparse._SubParsersAction):
            for name, sp in a.choices.items():
                out.update(_help_texts(sp, (*path, name)))
    return out


def _group_flag(action: argparse.Action) -> str:
    flags = action.option_strings
    if len(flags) != 1 or not flags[0].startswith("--"):
        raise ValueError(f"exclusive group member {action.dest!r} must have exactly one long option")
    return flags[0]


def export() -> dict[str, Any]:
    """The registry, built in memory at a pinned help width."""
    from careerbrew import actions
    from careerbrew.cli import build_parser

    saved = {k: os.environ.get(k) for k in ("COLUMNS", "LINES")}
    os.environ["COLUMNS"], os.environ["LINES"] = str(COLUMNS), "24"  # argparse reads the width from COLUMNS
    try:
        rows = json.loads(json.dumps(actions.registry_rows()))
        parser = build_parser()
        help_texts = _help_texts(parser)
        leaves = actions._leaves(parser)
        exclusive = {".".join(path): [{"required": group.required, "flags": [_group_flag(a) for a in group._group_actions]} for group in leaf._mutually_exclusive_groups] for path, leaf in leaves if leaf._mutually_exclusive_groups}
        # Public rows expose only "many". Keep parser details out of the web forms.
        list_options: dict[str, dict[str, str]] = {}
        for path, leaf in leaves:
            for action in leaf._actions:
                if isinstance(action, argparse._ExtendAction) and action.nargs == "+":
                    mode = "extend"
                elif isinstance(action, argparse._AppendAction) and action.nargs is None:
                    mode = "append"
                else:
                    continue
                list_options.setdefault(".".join(path), {})[action.dest] = mode
    finally:
        for k, v in saved.items():
            if v is None:
                os.environ.pop(k, None)
            else:
                os.environ[k] = v
    return {
        "meta": {"python": f"{sys.version_info.major}.{sys.version_info.minor}", "columns": COLUMNS, "rows": len(rows), "list_options": list_options},
        "notes": {
            "terminal_only": actions.TERMINAL_ONLY,
            "confirm": actions.CONFIRM,
            "yes_from_confirm": sorted(actions.YES_FROM_CONFIRM),
            "agent_notes": actions.AGENT_NOTES,
        },
        "rows": rows,
        "exclusive": exclusive,
        "help": help_texts,
    }


def render(registry: dict[str, Any]) -> str:
    return json.dumps(registry, indent=1) + "\n"
"#;
