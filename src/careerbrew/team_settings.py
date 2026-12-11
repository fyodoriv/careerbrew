"""Schedule defaults supplied by installed team-aware plugins."""

from pathlib import Path
from typing import Any

import yaml

from . import config, config_io, plugins

SCHEDULE_KEYS = frozenset({"work_start", "work_end", "work_days", "work_wrap_minutes", "standup_time", "standup_days", "standup_minutes", "standup_tz", "standup_window"})


def _schedule(values: dict, source: str) -> dict[str, tuple[Any, str]]:
    result = {}
    for key in SCHEDULE_KEYS.intersection(values):
        raw = values[key]
        if isinstance(raw, list):
            raw = ",".join(map(str, raw))
        result[key] = (config.DEFAULTS[key][1](str(raw)), source)
    return result


def layers(selection: str | None, *, require_team: bool = False) -> dict[str, tuple[Any, str]]:
    defaults = {}
    matches = []
    if plugins.lock_path().is_file():
        for entry in plugins.installed():
            manifest = entry["manifest"]
            if "team_settings" not in manifest:
                continue
            defaults.update(_schedule(manifest.get("settings_defaults") or {}, "plugin"))
            if selection is not None:
                teams = yaml.safe_load((Path(entry["root"]) / manifest["team_settings"]).read_text(encoding="utf-8"))
                if selection in teams:
                    matches.append(teams[selection])
    if len(matches) > 1 or (require_team and not matches):
        raise ValueError("team name must match exactly one installed plugin (fix: choose a unique team from the plugin's team settings file)")
    if matches:
        defaults.update(_schedule(matches[0], "team"))
    return defaults


def select(name: str) -> None:
    with config._settings_lock():
        layers(name, require_team=True)
        data = config_io.read_settings()
        data["selected_team"] = name
        config_io.write_settings(data)
