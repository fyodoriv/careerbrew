"""Teach me offers drills, gives design cards on time, and finishes a step from an agent (#1310, #1329, #1330)."""

import datetime as dt
import fcntl
import json
import re
import shutil
import threading
import time

import pytest
import yaml

from careerbrew import approvals, calendar, cli, goals, paths, server, store, teacher
from careerbrew.jobs import search
from careerbrew.tutor import cards, engine, exercises

AREAS = yaml.safe_load((paths.REPO_ROOT / "knowledge/curricula/ai-engineering/areas.yaml").read_text(encoding="utf-8"))["areas"]
PATTERNS = [a["pattern"] for a in AREAS if a["pattern"]]
TAGS = [a["card_tag"] for a in AREAS]
DESIGN = next(a["card_tag"] for a in AREAS if not a["pattern"])
JOB_WORDS = re.compile(r"interview|recruiter|hiring|résumé|job search|job hunt|job offer|linkedin|applicant", re.IGNORECASE)


@pytest.fixture(autouse=True)
def course(home, monkeypatch):
    monkeypatch.setenv("CAREERBREW_NOW", "2027-01-04T09:00+00:00")  # a Monday
    monkeypatch.setenv("CAREERBREW_PUBLIC_CARDS", str(paths.REPO_ROOT / "knowledge" / "cards"))
    monkeypatch.delenv("CAREERBREW_EXERCISES")
    paths.data_root().mkdir(parents=True, exist_ok=True)


def _goal(minutes=600):
    goals.set_upcoming({"kind": "learn", "title": "AI engineering", "topics": ["ai engineering"], "minutes_per_day": minutes})


def _corporate():
    store.write_yaml(paths.data_root() / "machine.yaml", {"role": "corporate"})


def _confirm(*patterns):
    store.write_json(teacher._state_path(), {"confirmed_patterns": list(patterns)})


def _row(kind, outcome, ref, at="2027-01-04T09:00:00+00:00", seconds=0):
    store.append_jsonl(teacher._log_path(), [{"at": at, "kind": kind, "outcome": outcome, "seconds": seconds, "ref": ref, "rules": "x"}])


def _plan(item):
    weeks = [{"date": "2027-01-04", "main": f"drill {item}"}]
    store.write_json(paths.sub("out", "reports") / "job-switch-2027-01-04.json", {"version": 1, "weeks": weeks})


def _given(step):
    if step["kind"] == "lesson":
        return {"confirm": "yes"}
    if step["kind"] == "card":
        return {"rating": "easy"}
    if step["kind"] == "exercise":
        return {"code": exercises.get(step["exercise"]["id"])["solution"]}
    if step["kind"] == "drill":
        return {"answer": "a synthetic answer", "met": [c["id"] for c in step["drill"]["criteria"]]}
    return {}


def _finish(step, seconds=60):
    return teacher.finish(teacher.step_id(step), _given(step), seconds)


def test_the_first_drill_comes_after_the_days_exercise_and_is_scored_once(monkeypatch):
    _goal()
    _confirm(*PATTERNS)
    step = teacher.next_step()
    for _ in range(6):
        if step["kind"] == "drill":
            break
        _finish(step)
        step = teacher.next_step()
    assert step["kind"] == "drill"
    assert step["drill"]["topic"] in engine.AI_DRILL_TOPICS and step["drill"]["criteria"]
    assert any(r["kind"] == "exercise" for r in teacher.log()), "exercises come first"
    before = teacher.summary()["minutes"]
    monkeypatch.setenv("CAREERBREW_NOW", "2027-01-04T09:20+00:00")  # the time passes, so it can be claimed
    _finish(step, seconds=600)
    assert teacher.summary()["minutes"] == before + 10
    assert [a["item"] for a in engine.attempts()] == [step["drill"]["id"]]
    assert teacher.next_step()["kind"] != "drill", "one AI drill a week"


def _until_drill():
    step = teacher.next_step()
    for _ in range(12):
        if step["kind"] == "drill":
            break
        _finish(step)
        step = teacher.next_step()
    return step


def test_the_drill_the_plan_names_this_week_is_offered_once():
    _goal()
    _plan("ai-sd-evals-1")
    _confirm(*PATTERNS)
    step = _until_drill()
    assert (step["kind"], step["drill"]["id"]) == ("drill", "ai-sd-evals-1"), "the plan's drill, after the exercise"
    _finish(step)
    assert [(a["item"], a["score"]) for a in engine.attempts()] == [("ai-sd-evals-1", 1.0)]
    assert teacher.next_step()["kind"] != "drill"


def test_a_drill_that_did_not_fit_is_first_on_the_next_day(monkeypatch):
    _goal(minutes=30)
    _plan("ai-sd-evals-1")
    _confirm(PATTERNS[0])
    _row("exercise", "pass", "x", at="2027-01-04T09:00:00+00:00", seconds=1500)
    monkeypatch.setenv("CAREERBREW_NOW", "2027-01-05T09:00+00:00")
    assert teacher.next_step()["kind"] == "drill"


def test_a_drill_that_did_not_fit_on_the_last_day_of_a_week_is_first_in_the_next(monkeypatch):
    _goal(minutes=30)
    _plan("ai-sd-evals-1")  # named for the earlier week
    _confirm(PATTERNS[0])
    _row("exercise", "pass", "x", at="2027-01-10T09:00:00+00:00", seconds=1500)
    monkeypatch.setenv("CAREERBREW_NOW", "2027-01-11T09:00+00:00")
    step = teacher.next_step()
    assert (step["kind"], step.get("drill", {}).get("id")) == ("drill", "ai-sd-evals-1")


def test_a_corporate_machine_never_reads_the_plan_and_gets_only_ai_drills(monkeypatch):
    _corporate()
    _goal()
    _plan("sd-rate-limiter")
    _confirm(*PATTERNS)
    items = engine.items()
    served = []
    for week in range(20):
        day = dt.date(2027, 1, 4) + dt.timedelta(weeks=week)
        monkeypatch.setenv("CAREERBREW_NOW", f"{day}T09:00+00:00")
        if picked := teacher._week_drill(goals.load()["upcoming"]):
            served.append(picked[0]["id"])
            engine.record(picked[0]["id"], [], seconds=60)
    assert served and {items[i]["topic"] for i in served} <= set(engine.AI_DRILL_TOPICS)


def test_the_work_lane_serves_the_whole_ai_course_and_nothing_else(monkeypatch, tmp_path):
    """A learner who answers everything meets every AI area and no other subject, and one hard drill blocks nothing."""
    _corporate()
    goals.set_upcoming({"kind": "grow", "title": "Grow into AI engineering", "topics": ["ai engineering"], "minutes_per_day": 600})
    course = [e for e in exercises.load() if e["pattern"] in PATTERNS]
    left = {next(e["id"] for e in course if e["pattern"] == p) for p in PATTERNS}
    for file in (paths.REPO_ROOT / "knowledge" / "exercises").glob("*.yaml"):  # one exercise an area, and a puzzle that must stay out
        if yaml.safe_load(file.read_text(encoding="utf-8"))["id"] in {*left, "contains-duplicate"}:
            shutil.copy(file, tmp_path)
    monkeypatch.setenv("CAREERBREW_EXERCISES", str(tmp_path))
    store.write_json(teacher._state_path(), {"retry_later": ["contains-duplicate"]})  # a puzzle that is due for another try
    store.append_jsonl(paths.sub("tutor", "exercise-attempts.jsonl"), [{"exercise": "contains-duplicate", "at": "2026-12-01T09:00:00+00:00", "correct": False, "score": 0.0, "seconds": 60}])
    seen = {"lesson": set(), "exercise": set(), "drill": set(), "card": set()}
    drills = {d for a in AREAS for d in a["drills"] if not d.startswith("ai-deep-")}  # those prepare an interview
    hard = "ai-debug-rag-1"
    for day in range(2 * len(drills) + 7):
        monkeypatch.setenv("CAREERBREW_NOW", f"{dt.date(2027, 1, 4) + dt.timedelta(days=day)}T09:00+00:00")
        while (step := teacher.next_step())["kind"] != "done":
            kind = step["kind"]
            if kind == "card":
                seen[kind] |= set(step["card"]["tags"])
            else:
                seen[kind].add(step["pattern"] if kind == "lesson" else step[kind]["id"])
            pattern = step.get("pattern") or (step.get("exercise") or {}).get("pattern")
            assert pattern is None or pattern in PATTERNS, step["title"]
            given = {"answer": "I do not know", "met": []} if (step.get("drill") or {}).get("id") == hard else _given(step)
            teacher.finish(teacher.step_id(step), given, 1)
        if seen["drill"] == drills:
            break
    assert seen["drill"] == drills, "every drill but the past-project ones is served, system design too"
    assert seen["lesson"] == set(PATTERNS)
    assert seen["exercise"] == left
    assert set(TAGS) <= seen["card"]


def test_the_first_design_drill_opens_the_design_cards():
    _goal()
    _plan("ai-sd-evals-1")
    _confirm(PATTERNS[0])  # the other lessons are open, so only the drill can start system design
    step = _until_drill()
    assert step["kind"] == "drill"
    assert not any(DESIGN in cards.all_cards()[r["ref"]]["tags"] for r in teacher.log() if r["kind"] == "card")
    done = _finish(step)
    following = done["next"]
    for _ in range(3):
        if DESIGN in ((following.get("card") or {}).get("tags") or []):
            return
        following = _finish(following)["next"]
    pytest.fail("no design card within 3 steps of the first design drill")


def test_finish_refuses_a_stale_id_and_writes_nothing():
    _goal()
    step = teacher.next_step()
    sid = teacher.step_id(step)
    _finish(step)
    rows = teacher.log()
    with pytest.raises(ValueError, match="is not the current step"):
        teacher.finish(sid, {"confirm": "yes"}, 60)
    assert teacher.log() == rows


def test_two_finishes_of_one_step_record_it_once(monkeypatch):
    _goal()
    sid = teacher.step_id(teacher.next_step())
    write = teacher.complete

    def slow(*args, **kwargs):
        time.sleep(0.5)  # both calls pass their check before either writes, unless one lock holds them
        return write(*args, **kwargs)

    monkeypatch.setattr(teacher, "complete", slow)
    refused = []

    def run():
        try:
            teacher.finish(sid, {"confirm": "yes"}, 60)
        except ValueError as error:
            refused.append(str(error))

    threads = [threading.Thread(target=run) for _ in range(2)]
    for t in threads:
        t.start()
    for t in threads:
        t.join()

    assert len(teacher.log()) == 1
    assert len(refused) == 1 and "is not the current step" in refused[0]


@pytest.mark.parametrize(
    ("now", "saved", "claimed", "credited"),
    [
        ("2027-01-04T09:00", "", 86_400, 7_200),  # two hours at most
        ("2027-01-04T00:10", "", 3_600, 600),  # not before today
        ("2027-01-04T09:00", "2027-01-04T08:55:00+00:00", 3_600, 300),  # not before the last saved step
    ],
)
def test_a_claimed_time_is_cut_to_what_can_be_true(now, saved, claimed, credited, monkeypatch):
    (paths.data_root() / "settings.yaml").write_text("timezone: UTC\n", encoding="utf-8")
    monkeypatch.setenv("CAREERBREW_NOW", f"{now}+00:00")
    _goal()
    if saved:
        _row("card", "good", "x", at=saved)
    step = teacher.next_step()

    teacher.finish(teacher.step_id(step), _given(step), claimed)

    assert teacher.log()[-1]["seconds"] == credited


@pytest.mark.parametrize(
    ("start", "submit", "credited"),
    [
        ("2027-01-04T09:00", "2027-01-04T12:00", 7_200),  # a card falls due during three hours of work
        ("2027-01-04T23:54", "2027-01-05T00:02", 120),  # the step crosses midnight, where a skipped lesson comes back
    ],
)
def test_a_long_step_is_still_recognised_and_only_part_of_it_is_credited(start, submit, credited, monkeypatch):
    (paths.data_root() / "settings.yaml").write_text("timezone: UTC\n", encoding="utf-8")
    monkeypatch.setenv("CAREERBREW_NOW", f"{start}+00:00")
    _goal()
    teacher.finish(teacher.step_id(teacher.next_step()), {}, 0, skip=True)
    step = teacher.next_step()
    card = cards.next_new([TAGS[0]])
    assert card
    cards.review(card["id"], "again", at=calendar.now_utc())  # due again within minutes
    monkeypatch.setenv("CAREERBREW_NOW", f"{submit}+00:00")
    claimed = int((dt.datetime.fromisoformat(submit) - dt.datetime.fromisoformat(start)).total_seconds())

    teacher.finish(teacher.step_id(step), _given(step), claimed)

    assert (teacher.log()[-1]["ref"], teacher.log()[-1]["seconds"]) == (step["pattern"], credited)


def test_a_long_claim_cannot_finish_a_step_after_todays_time_is_spent():
    _goal(minutes=10)
    sid = teacher.step_id(teacher.next_step())
    _row("card", "good", "x", at="2027-01-04T08:00:00+00:00", seconds=600)

    with pytest.raises(ValueError, match="is not the current step"):
        teacher.finish(sid, {"confirm": "yes"}, 86_400)

    assert len(teacher.log()) == 1


def test_reading_the_input_does_not_hold_the_lock(monkeypatch):
    _goal()
    sid = teacher.step_id(teacher.next_step())

    class Stdin:
        def read(self):
            with (paths.data_root() / ".teach-complete.lock").open("a") as other:
                fcntl.flock(other, fcntl.LOCK_EX | fcntl.LOCK_NB)  # raises when the finish holds it
            return "in my own words"

    monkeypatch.setattr("sys.stdin", Stdin())

    teacher.finish(sid, {"confirm": "yes"}, 60, files={"explain": "-"})

    assert teacher.explanations()[-1]["text"] == "in my own words"


def test_a_skipped_lesson_earns_no_time_and_comes_back_the_next_day(monkeypatch):
    _goal()
    first = teacher.next_step()

    done = teacher.finish(teacher.step_id(first), {}, 14_400, skip=True)

    assert teacher.log()[-1]["seconds"] == 0 and not search.hour_rows()
    assert done["next"].get("pattern") != first["pattern"]
    monkeypatch.setenv("CAREERBREW_NOW", "2027-01-05T09:00+00:00")
    assert teacher.next_step().get("pattern") == first["pattern"]


def test_a_corporate_machine_shows_only_cards_of_the_ai_areas(monkeypatch):
    _corporate()
    _goal()
    cards.review("kb-182800cfcc4c", "again")  # a behavioural card, due again within the day
    monkeypatch.setenv("CAREERBREW_NOW", "2027-01-06T09:00+00:00")

    step = teacher.next_step()

    assert step["kind"] != "card" or set(step["card"]["tags"]) & set(TAGS)


def test_a_bad_date_in_an_old_attempt_does_not_stop_teaching():
    _goal()
    store.append_jsonl(engine._attempts_path(), [{"item": "x", "at": "bad-date"}])

    assert teacher.next_step()["kind"] == "lesson"


def test_a_refusal_reads_no_file_and_creates_no_folder(tmp_path):
    _goal()
    sid = teacher.step_id(teacher.next_step())
    missing = {"code": str(tmp_path / "missing.py")}

    with pytest.raises(ValueError, match="--confirm"):
        teacher.finish(sid, {}, 60, files=missing)
    with pytest.raises(ValueError, match="is not the current step"):
        teacher.finish("lesson:none", {}, 60, files=missing)

    assert not (paths.data_root() / "teach").exists()


def test_finish_names_the_right_flag():
    _goal()
    step = teacher.next_step()
    with pytest.raises(ValueError, match="--confirm"):
        teacher.finish(teacher.step_id(step), {"rating": "good"}, 60)
    assert not teacher.log()


def test_a_card_that_falls_due_while_you_work_does_not_refuse_the_step(monkeypatch):
    _goal()
    _finish(teacher.next_step())  # the lesson
    exercise = teacher.next_step()
    assert exercise["kind"] == "exercise"
    sid = teacher.step_id(exercise)
    card = cards.next_new([TAGS[0]])
    assert card
    cards.review(card["id"], "again", at=calendar.now_utc())  # due again within minutes
    monkeypatch.setenv("CAREERBREW_NOW", "2027-01-04T09:40+00:00")
    assert teacher.next_step()["kind"] == "card", "the card is due now"
    teacher.finish(sid, _given(exercise), 40 * 60)
    assert teacher.log()[-1]["kind"] == "exercise"


def test_cli_finishes_a_lesson_with_its_time(capsys):
    _goal()
    assert cli.main(["teach", "next", "--json"]) in (0, None)
    step = json.loads(capsys.readouterr().out)
    assert cli.main(["teach", "complete", step["id"], "--confirm", "yes", "--seconds", "600", "--json"]) in (0, None)
    done = json.loads(capsys.readouterr().out)
    assert done["next"]["id"] == f"exercise:{done['next']['exercise']['id']}"
    assert teacher.summary()["minutes"] == 10


LATER = "That is fine. Read it once more, then explain it in your own words; it will come back tomorrow.\n"
AGAIN = "next: Lesson: graphs\nid: lesson:graphs#1\n"


# The same cases as `teach_complete_answers_like_python` in the Rust tests.
@pytest.mark.parametrize(
    ("rest", "code", "out"),
    [
        (["lesson:graphs", "--confirm", "yes", "--seconds", "60"], 0, "Confirmed. Now try it on a real problem.\nnext: Count the land masses\nid: exercise:number-of-islands\n"),
        (["lesson:graphs", "--confirm", "not-yet", "--seconds", "60"], 0, LATER + AGAIN),
        (["lesson:graphs", "--skip", "--seconds", "5"], 0, "Skipped for now.\nnext: Lesson: arrays and hashing\nid: lesson:arrays-and-hashing\n"),
        (["lesson:graphs#3", "--confirm", "yes", "--seconds", "60"], 2, "error: lesson:graphs#3 is not the current step; it is lesson:graphs. Run `careerbrew teach next --json`.\n"),
        (["lesson:graphs", "--rating", "good", "--seconds", "60"], 2, "error: a lesson step takes --confirm and --explain-file, not --rating\n"),
        (["lesson:graphs", "--confirm", "yes", "--seconds", "86401"], 2, "error: --seconds must be from 0 to 86400\n"),
    ],
)
def test_cli_complete_prints_what_the_native_command_prints(rest, code, out, capsys):
    (paths.data_root() / "settings.yaml").write_text("timezone: UTC\ncards_new_per_day: 0\n", encoding="utf-8")
    goals.set_upcoming({"kind": "learn", "title": "Learn graphs", "topics": ["graphs"], "minutes_per_day": 10})

    assert (cli.main(["teach", "complete", *rest]) or 0) == code

    assert capsys.readouterr().out == out
    assert bool(store.read_jsonl(teacher._log_path())) == (code == 0)


def test_the_cli_and_the_web_app_end_in_the_same_step_with_the_same_hours(tmp_path, monkeypatch, capsys):
    """#1310: a lesson, an exercise and a card, once through `POST /api/teach/complete` and once through `teach complete`."""

    def run(home, finish):
        monkeypatch.setenv("CAREERBREW_HOME", str(tmp_path / home))
        _goal()
        kinds = []
        for minute in (0, 20, 40):
            monkeypatch.setenv("CAREERBREW_NOW", f"2027-01-04T09:{minute:02}+00:00")
            step = teacher.next_step()
            kinds.append(step["kind"])
            finish(step)
        return kinds, teacher.step_id(teacher.next_step()), sum(float(r["hours"]) for r in search.hour_rows())

    def web(step):
        step["started"] = (dt.datetime.now(dt.UTC) - dt.timedelta(seconds=600)).isoformat()
        server.post("/api/teach/complete", {"step": step, "result": _result(step)})

    def terminal(step):
        args = ["teach", "complete", teacher.step_id(step), "--seconds", "600"]
        if step["kind"] == "lesson":
            args += ["--confirm", "yes"]
        elif step["kind"] == "card":
            args += ["--rating", "easy"]
        else:
            code = tmp_path / "solution.py"
            code.write_text(_given(step)["code"], encoding="utf-8")
            args += ["--code-file", str(code)]
        assert cli.main(args) in (0, None), capsys.readouterr().err

    by_web, by_cli = run("web", web), run("cli", terminal)
    assert by_web[0] == ["lesson", "exercise", "card"]
    assert by_cli == by_web
    assert by_cli[2] == 0.5


def _scan(value, hits, where):
    if isinstance(value, dict):
        for key, inner in value.items():
            _scan(inner, hits, f"{where}.{key}")
    elif isinstance(value, list):
        for inner in value:
            _scan(inner, hits, where)
    elif isinstance(value, str) and (found := JOB_WORDS.search(value)):
        hits.add(f"{where}: {value[max(0, found.start() - 40) : found.end() + 20]!r}")


def _result(step):
    """What the web app sends for a step done right."""
    given = _given(step)
    return {"confirmed": True} if step["kind"] == "lesson" else given


def test_the_whole_course_on_a_corporate_machine(monkeypatch):
    """Walks every step: every card of each area is out by the last exercise, a second card never breaks the limit, no job-search wording."""
    _corporate()
    _goal(minutes=90)
    seconds = {"lesson": 600, "card": 60, "exercise": 1200}
    ai = {e["id"] for e in exercises.load() if e["pattern"] in PATTERNS}
    solved, seen, hits, crossed, days = set(), {tag: set() for tag in TAGS}, set(), set(), 0
    day = dt.date(2027, 1, 4)
    while solved != ai and days < 120:
        now = dt.datetime.combine(day, dt.time(13, 0), tzinfo=dt.UTC)
        monkeypatch.setenv("CAREERBREW_NOW", now.isoformat())
        step, spent, previous = teacher.next_step(), 0, ""
        for _ in range(60):
            _scan(step, hits, step["kind"])
            kind = step["kind"]
            if kind == "done" or solved == ai:
                break
            took = step["drill"]["minutes"] * 60 if kind == "drill" else seconds.get(kind, 30)
            now += dt.timedelta(seconds=took)
            monkeypatch.setenv("CAREERBREW_NOW", now.isoformat())
            step["started"] = (dt.datetime.now(dt.UTC) - dt.timedelta(seconds=took)).isoformat()
            done = teacher.complete(step, _result(step))
            _scan(done["message"], hits, f"reply.{kind}")
            if kind == "card":
                for tag in set(step["card"].get("tags") or []) & set(TAGS):
                    seen[tag].add(step["card"]["id"])
                if previous == "card" and spent < 90 * 60 <= spent + took:
                    crossed.add(day)
            if kind == "exercise" and step["exercise"]["id"] in ai and teacher.log()[-1]["outcome"] == "pass":
                solved.add(step["exercise"]["id"])
            spent, previous, step = spent + took, kind, done["next"]
        days += 1
        day += dt.timedelta(days=1)
    assert solved == ai
    deck = yaml.safe_load((paths.REPO_ROOT / "knowledge" / "cards" / "ai-engineering.yaml").read_text(encoding="utf-8"))["cards"]
    assert {tag: len(ids) for tag, ids in seen.items()} == {tag: sum(tag in c["tags"] for c in deck) for tag in TAGS}
    assert len(crossed) <= days / 10
    assert not hits, "\n".join(sorted(hits))


def test_at_work_an_approval_and_the_goals_title_stay_out_of_the_lesson():
    _corporate()
    goals.set_upcoming({"kind": "grow", "title": "Canary goal title", "topics": ["ai engineering"], "minutes_per_day": 10})
    approvals.request("Canary approval", "canary detail")
    lesson = teacher.next_step()
    assert lesson["kind"] not in ("approve", "done") and "anary" not in json.dumps(lesson)
    lesson["started"] = "2020-01-01T00:00:00+00:00"  # the step took longer than the day's minutes
    done = teacher.complete(lesson, {"confirmed": True, "rating": "easy"})
    after = teacher.next_step()
    assert after["kind"] == "done" and "for today." in after["why"]
    assert "anary" not in json.dumps([done, after])
