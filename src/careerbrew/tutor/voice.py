"""Voice practice: transcribe a spoken answer on this machine, then grade it by the rubric.

- Speech-to-text runs locally only. The engine is the `stt_command` setting: a command
  with an `{audio}` placeholder that prints the transcript to stdout (for example
  whisper.cpp: `whisper-cli -nt -np -m ~/models/ggml-base.en.bin -f {audio}`).
  With no setting, careerbrew uses `whisper-cli` when it is on PATH and `stt_model` is set.
- Audio that is not WAV is converted to 16 kHz mono WAV with ffmpeg when it is installed.
- No engine? Type the answer instead (`--text`); grading is the same.
- Grading is deterministic: a criterion is met when the transcript names one of its cues
  (`cues:` in the rubric file, else the long words of the criterion text). A hyphen and a
  space match each other ("brute-force" says "brute force"). A cue does not count when a
  negation comes before it in the same clause ("no edge case", "I can't say if it returns")
  or "nothing" or "none" follows it ("I learned nothing").
- The keyword grade is only a proposal (#770): `answer` records nothing. The person (or the
  agent, after it asks them) checks the criteria and `confirm` records the attempt.
- The audio and the transcript are not stored; only the confirmed attempt row (criteria met) is.

Lifecycle: no state of its own; audio goes to a temp dir that is removed after each call.
"""

from __future__ import annotations

import re
import shlex
import shutil
import subprocess
import tempfile
from pathlib import Path
from typing import Any

from .. import config, events
from . import engine

# A word that negates the cues after it in its clause; any word that ends in "n't" does too.
NEGATIONS = frozenset({"no", "not", "never", "nothing", "none", "nor", "neither", "without", "cannot", "dont", "cant", "didnt", "doesnt", "isnt", "wasnt", "wont", "idk"})
# A word right after a cue that negates it: "I learned nothing".
AFTER = frozenset({"nothing", "none"})
# A clause ends at a joining word, or after a space-separated chunk that ends in punctuation
# (so the dot in "40.5%" ends nothing).
JOINS = frozenset({"but", "and", "so", "then", "yet"})
WORD = re.compile(r"[a-z0-9%()^']+")
SOURCES = ("audio", "typed")
STOP = {"about", "after", "their", "there", "these", "which", "would", "could", "should", "before", "least", "where", "while", "named"}


class VoiceError(RuntimeError):
    pass


def stt_command() -> str:
    cmd = str(config.get("stt_command") or "")
    if cmd:
        return cmd
    model = str(config.get("stt_model") or "")
    if not model:
        return ""
    if not shutil.which("whisper-cli"):
        raise VoiceError("whisper-cli is not on PATH. Install whisper.cpp (brew install whisper-cpp) or fix PATH.")
    path = Path(model).expanduser()
    if not path.is_file():
        raise VoiceError("stt_model must point to an existing model file. Run `careerbrew config set stt_model <file>`.")
    return f"whisper-cli -nt -np -m {shlex.quote(str(path))} -f {{audio}}"


def available() -> bool:
    try:
        return bool(stt_command())
    except VoiceError:
        return False


def _to_wav(src: Path, tmp: Path) -> Path:
    if src.suffix.lower() == ".wav" or not shutil.which("ffmpeg"):
        return src
    out = tmp / "answer.wav"
    done = subprocess.run(["ffmpeg", "-loglevel", "error", "-y", "-i", str(src), "-ar", "16000", "-ac", "1", str(out)], capture_output=True, timeout=120)
    return out if done.returncode == 0 else src  # the engine may still read the original format


def transcribe(audio: Path) -> str:
    """Run the local speech-to-text command on one audio file and return the text."""
    cmd = stt_command()
    if not cmd:
        raise VoiceError("no local speech-to-text engine: install whisper.cpp and run `careerbrew config set stt_model <path to ggml model>`, or type your answer with --text")
    if not audio.is_file():
        raise VoiceError(f"no audio file at {audio}")
    with tempfile.TemporaryDirectory(prefix="careerbrew-voice-") as tmp:
        wav = _to_wav(audio, Path(tmp))
        argv = [part.replace("{audio}", str(wav)) for part in shlex.split(cmd)]
        try:
            done = subprocess.run(argv, capture_output=True, text=True, timeout=300)
        except FileNotFoundError:
            raise VoiceError(f"speech-to-text command not found: {argv[0]} (check `careerbrew config`)") from None
    if done.returncode != 0:
        raise VoiceError(f"speech-to-text failed (exit {done.returncode}); run the stt_command by hand to see why")
    text = " ".join(re.sub(r"\[[^\]]*\]", " ", done.stdout).split())
    if not text:
        raise VoiceError("the transcript is empty; speak closer to the microphone, or type your answer")
    return text


def cues(criterion: dict[str, Any]) -> list[str]:
    if criterion.get("cues"):
        return [str(c).lower() for c in criterion["cues"]]
    return [w for w in re.findall(r"[a-z][a-z-]{4,}", str(criterion["text"]).lower()) if w not in STOP]


def _rubric(item_id: str) -> dict[str, Any]:
    items = engine.items()
    if item_id not in items:
        raise KeyError(f"unknown item {item_id} (see `careerbrew drill list`)")
    return engine.rubrics()[items[item_id]["rubric"]]


def _norm(text: str) -> str:
    """Lowercase, one apostrophe, and a hyphen read as a space."""
    return text.lower().replace("\u2019", "'").replace("-", " ")


def clauses(text: str) -> list[str]:
    """The answer split into clauses, each one the clause's words joined by one space."""
    out: list[str] = []
    words: list[str] = []
    for chunk in _norm(text).split():
        for word in WORD.findall(chunk):
            if word in JOINS:
                out.append(" ".join(words))
                words = []
            else:
                words.append(word)
        if chunk[-1] in ".,;:!?":
            out.append(" ".join(words))
            words = []
    out.append(" ".join(words))
    return out


def _negates(word: str) -> bool:
    return word in NEGATIONS or word.endswith("n't")


def affirms(clause: str, cue: str) -> bool:
    """True when the clause says the cue at least once with no negation on it."""
    cue = _norm(cue)
    if not cue:
        return False
    pre = r"(?<![a-z0-9])" if cue[:1].isalnum() else ""
    post = r"(?![a-z0-9])" if cue[-1:].isalnum() else ""
    for m in re.finditer(pre + re.escape(cue) + post, clause):
        before, after = clause[: m.start()].split(), clause[m.end() :].split()
        if any(_negates(w) for w in before) or (after and after[0] in AFTER):
            continue
        return True
    return False


def grade(item_id: str, text: str) -> list[str]:
    """Return the ids of the rubric criteria the answer meets."""
    rubric = _rubric(item_id)
    parts = clauses(text)
    return [c["id"] for c in rubric["criteria"] if any(affirms(part, cue) for cue in cues(c) for part in parts)]


def _says(said: str, cue: str) -> bool:
    pre = r"(?<![a-z0-9])" if cue[:1].isalnum() else ""
    post = r"(?![a-z0-9])" if cue[-1:].isalnum() else ""
    return re.search(pre + re.escape(cue) + post, said) is not None


def answer(item_id: str, text: str | None = None, audio: Path | None = None, seconds: int | None = None) -> dict[str, Any]:
    """Grade one spoken (audio) or typed (text) answer as a proposal; nothing is recorded.

    `confirm` records the attempt once the person checked the proposed criteria.
    """
    if audio is not None:
        text, source = transcribe(audio), "audio"
    elif text and text.strip():
        source = "typed"
    else:
        raise VoiceError("give an answer: --audio <file> or --text <answer>")
    criteria = _rubric(item_id)["criteria"]
    met = grade(item_id, text)
    missed = [c for c in criteria if c["id"] not in met]
    score = round(len(met) / len(criteria), 3)
    events.emit("tutor.voice", status=source, words=len(text.split()), score=score)
    return {
        "transcript": text,
        "source": source,
        "item": item_id,
        "met": met,
        "missed": [c["id"] for c in missed],
        "seconds": seconds,
        "recorded": False,
        "feedback": [f"Practice: {c['text']}" for c in missed],
    }


def record_command(item_id: str, met: list[str], seconds: int | None = None) -> str:
    """The command that records a checked proposal."""
    cmd = f"careerbrew drill answer {item_id} --met {','.join(met) or chr(34) * 2}"
    return cmd + (f" --seconds {seconds}" if seconds is not None else "")


def confirm(item_id: str, met: list[str], source: str, seconds: int | None = None) -> dict[str, Any]:
    """Record a voice attempt with the criteria the person confirmed."""
    if source not in SOURCES:
        raise VoiceError(f"source must be one of {', '.join(SOURCES)}")
    row = engine.record(item_id, met, seconds=seconds, graded_by=f"voice-{source}")
    return {"row": row, "feedback": engine.feedback(row)}
