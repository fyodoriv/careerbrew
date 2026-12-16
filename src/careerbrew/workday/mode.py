"""Which tracks `/work` runs today: the one main command reads the machine and settings (US-124).

`/work` is careerbrew's one entry point. It replaced the older indie, corporate and learn entry
commands; each of those is now a track of `/work`. `decide` is pure: it takes
supplied facts only. `current` reads the facts (machine role, installed plugins, job-search
state) and changes nothing. `careerbrew day run --json` prints the result as `mode`.
`/work` passes its own words in `CAREERBREW_WORK_ARGS` (an environment variable, so the
CLI parser and its action registry stay unchanged).

Tracks, in the order they run:

- `corporate-setup`: a corporate machine with no working company plugin. Get the machine
  ready and build the plugin first; the work day needs the plugin's steps.
- `work-day`: a corporate machine. The ordered work-day steps from careerbrew, settings and plugins.
- `job-switch`: a personal machine with an active job search (a job-search or interview goal
  ahead, or `careerbrew jobs search-start` was run). An education session for the switch.
- `indie`: a personal machine. Personal repos as income bets.
- `learn`: only when asked (`/work learn <topic>`). Learn a project or a topic so it sticks.
- `plan`: only when asked (`/work plan <plan>`), personal machine only. Work a multi-repo plan with
  one Orca worker per agent host; workers stop at a green PR and this session merges.

Job-hunt data never goes on a corporate machine, so `job-switch` is never chosen there.

Beside the tracks, `study` (US-130) says whether `/work` opens its one study session: on every
personal machine, whatever the tracks or the argument. The session teaches on a cadence with
`skills/careerbrew-study-coach/SKILL.md`; never on a corporate machine.
"""

from __future__ import annotations

from typing import Any

SKILLS = "$(careerbrew where)/skills"
TRACKS: dict[str, dict[str, Any]] = {
    "corporate-setup": {
        "skills": [f"{SKILLS}/careerbrew-corporate-setup/SKILL.md", f"{SKILLS}/careerbrew-corporate-plugin/SKILL.md"],
        "start": "careerbrew machine ready",
        "done_when": "the summary line of `careerbrew machine ready` says `corporate readiness: N/N`",
    },
    "work-day": {
        "skills": [f"{SKILLS}/careerbrew-work-day/SKILL.md"],
        "start": "careerbrew day start",
        "done_when": "`careerbrew day end` ran and `careerbrew day loop end` exits 0",
    },
    "job-switch": {
        "skills": [
            f"{SKILLS}/careerbrew-switch-strategy/SKILL.md",
            f"{SKILLS}/careerbrew-study-plan/SKILL.md",
            f"{SKILLS}/careerbrew-interview-drill/SKILL.md",
        ],
        "start": "careerbrew jobs week",
        "done_when": "one study block is taught and graded (a drill or card review, which careerbrew times itself); `careerbrew jobs hours <h>` logged only untimed work (reading, calls)",
    },
    "indie": {
        "skills": [f"{SKILLS}/careerbrew-indie/SKILL.md"],
        "start": "careerbrew indie run --json",
        "done_when": "`careerbrew indie end` ran and `careerbrew indie review` wrote its page",
    },
    "learn": {
        "skills": [f"{SKILLS}/careerbrew-learn-project/SKILL.md"],
        "start": "careerbrew learn list",
        "done_when": "`careerbrew learn status <project>` shows the session's known % and the next review",
    },
    "plan": {
        "skills": [f"{SKILLS}/careerbrew-work-plan/SKILL.md"],
        "start": "careerbrew where",
        "done_when": "each host has one worker on a ready task or a stated reason for none, and each green worker PR is merged or sent back with review notes",
    },
}
# `/work <argument>`: the first word names one track to run alone.
ARGUMENTS: dict[str, str] = {
    "setup": "corporate-setup",
    "corporate": "corporate-setup",
    "work": "work-day",
    "day": "work-day",
    "job": "job-switch",
    "study": "job-switch",
    "interview": "job-switch",
    "indie": "indie",
    "learn": "learn",
    "plan": "plan",
}
STUDY = {
    "session": "study",
    "skills": [f"{SKILLS}/careerbrew-study-coach/SKILL.md"],
    "start": "careerbrew study next --json",
    "cadence_minutes": 30,
    "done_when": "the work day ends; `careerbrew study stats` shows today's answers",
}
# Words that pass through to the running track (the skill reads `$ARGUMENTS`), never pick one.
PASS_THROUGH = ("end of day", "review")


def decide(*, role: str, plugins: int, plugin_problem: bool, job_search: bool, argument: str = "") -> dict[str, Any]:
    """The tracks to run, each with why; an argument that names a track runs that one alone.

    `plugins` is the count of installed company plugins that passed their check; `plugin_problem`
    is True when an installed plugin was refused. Facts only: no file, network or setting read.
    """
    corporate = role == "corporate"
    chosen: list[tuple[str, str]] = []
    skipped: list[dict[str, str]] = []
    if corporate:
        if plugins == 0 or plugin_problem:
            why = "an installed plugin was refused; repair it" if plugin_problem else "no company plugin is installed"
            chosen.append(("corporate-setup", f"corporate machine and {why}"))
        else:
            skipped.append({"track": "corporate-setup", "why": "a company plugin is installed"})
        chosen.append(("work-day", "corporate machine: the work day runs the plugin's steps"))
        skipped.append({"track": "indie", "why": "corporate machine: personal projects never run here"})
        skipped.append({"track": "job-switch", "why": "corporate machine: job-hunt data never goes on employer hardware"})
    else:
        skipped.append({"track": "corporate-setup", "why": "personal machine"})
        skipped.append({"track": "work-day", "why": "personal machine: no company steps"})
        if job_search:
            chosen.append(("job-switch", "a job search is active: study comes first"))
        else:
            skipped.append({"track": "job-switch", "why": "no active job search (no job-search or interview goal ahead, no `jobs search-start`)"})
        chosen.append(("indie", "personal machine: personal repos are income bets"))
    skipped.append({"track": "learn", "why": "runs only when asked: `/work learn <topic>`"})
    skipped.append({"track": "plan", "why": "runs only when asked: `/work plan <plan>`"})

    words = argument.strip().lower().split()
    first = words[0].strip(".,;:!?") if words else ""  # `/work indie.` names the indie track too
    asked = ARGUMENTS.get(first) if first else None
    refused = ""
    if asked:
        if asked in ("job-switch", "indie", "plan") and corporate:
            refused = f"`{first}` is personal-only and this machine's role is corporate"
        else:
            chosen = [(asked, f"asked for: `/work {argument.strip()}`")]
            skipped = []
    tracks = [{"id": t, "why": why, **TRACKS[t]} for t, why in chosen]
    study = {"runs": not corporate, "why": "corporate machine: job-hunt data never goes on employer hardware" if corporate else "personal machine: every /work run keeps one study session for the job switch", **STUDY}
    return {
        "role": role,
        "tracks": tracks,
        "study": study,
        "skipped": skipped,
        "argument": argument.strip(),
        "refused": refused,
        "arguments": dict(ARGUMENTS),
        "pass_through": list(PASS_THROUGH),
    }


def job_search_active() -> bool:
    """True when a job-search or interview goal is ahead (or undated), or the search start is set."""
    from .. import goals
    from ..calendar import now
    from ..jobs import search

    if search.settings()["started"]:
        return True
    today = now().date().isoformat()
    queue = [g for g in goals.load()["queue"] if isinstance(g, dict)]  # a malformed row never breaks the plan
    return any(g.get("kind") in goals.JOB_HUNT_KINDS and (not g.get("date") or str(g["date"]) >= today) for g in queue)


ARGS_ENV = "CAREERBREW_WORK_ARGS"


def current(argument: str | None = None) -> dict[str, Any]:
    """Read the facts and decide. Reads only; a refused plugin counts as a problem, never as a crash.

    With no `argument`, the words `/work` was given come from `CAREERBREW_WORK_ARGS`.
    """
    import os

    from .. import machine, plugins

    if argument is None:
        argument = os.environ.get(ARGS_ENV, "")

    role = machine.role()
    problem = False
    try:
        count = len(plugins.installed())
    except plugins.PluginError:  # a refused manifest means the plugin needs repair, not a broken plan
        count, problem = 0, True
    searching = role != "corporate" and job_search_active()
    return decide(role=role, plugins=count, plugin_problem=problem, job_search=searching, argument=argument)
