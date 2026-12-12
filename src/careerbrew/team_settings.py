"""Workflow defaults supplied by installed team-aware plugins."""

from pathlib import Path
from typing import Any

from . import config, config_io, plugins

WORKFLOW_KEYS = frozenset(
    {
        "feed_ask_overdue_hours",
        "ladder",
        "notify_min_priority",
        "pm_report_title",
        "project_priority",
        "standup_days",
        "standup_me",
        "standup_minutes",
        "standup_proof_minutes",
        "standup_time",
        "standup_tz",
        "standup_window",
        "target_level",
        "work_days",
        "work_end",
        "work_start",
        "work_wrap_minutes",
    }
)


def _defaults(values: dict[str, Any], source: str) -> dict[str, tuple[Any, str]]:
    if not isinstance(values, dict):
        raise plugins.PluginError("plugin settings_defaults must be a mapping")
    result = {}
    for key in WORKFLOW_KEYS.intersection(values):
        raw = values[key]
        if isinstance(raw, list) and all(isinstance(item, (str, int)) for item in raw):
            raw = ",".join(map(str, raw))
        if not isinstance(raw, (str, int)) or isinstance(raw, bool):
            raise plugins.PluginError(f"invalid {source} default for {key} (fix: edit the plugin settings and refresh it)")
        try:
            result[key] = (config.DEFAULTS[key][1](str(raw)), source)
        except ValueError:
            raise plugins.PluginError(f"invalid {source} default for {key} (fix: edit the plugin settings and refresh it)") from None
    return result


def layers(selection: str | None, *, require_team: bool = False) -> dict[str, tuple[Any, str]]:
    if selection is not None and not isinstance(selection, str):
        raise plugins.PluginError("invalid saved team (fix: select a team again)")
    defaults = {}
    matches = []
    if plugins.lock_path().is_file():
        entries = {entry["name"]: entry for entry in plugins.installed()}
        for name in plugins.refresh_order(entries):
            entry = entries[name]
            manifest = entry["manifest"]
            if "team_settings" not in manifest:
                continue
            defaults.update(_defaults(manifest.get("settings_defaults") or {}, "plugin"))
            if selection is not None:
                teams = plugins.read_team_settings(Path(entry["root"]), manifest["team_settings"])
                if teams is None:
                    raise plugins.PluginError("invalid team settings file (fix: repair the plugin and refresh it)")
                if selection in teams:
                    matches.append(teams[selection])
    if len(matches) > 1 or (require_team and not matches):
        raise ValueError("team name must match exactly one installed plugin (fix: choose a unique team from the plugin's team settings file)")
    if matches:
        defaults.update(_defaults(matches[0], "team"))
    return defaults


def select(name: str) -> None:
    with config._settings_lock():
        layers(name, require_team=True)
        data = config_io.read_settings()
        data["selected_team"] = name
        config_io.write_settings(data)
