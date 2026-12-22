"""Words that give away a job search, for any text meant for use at work (issue 1331).

The list is data: `config/work-safe-words.yaml`.
"""

import functools
import re
import unicodedata

import yaml

from .. import paths


def _pattern(phrase: str) -> re.Pattern[str]:
    words = r"[\s_-]+".join(re.escape(w) for w in re.split(r"[\s_-]+", unicodedata.normalize("NFC", phrase)))
    return re.compile(rf"(?<![^\W_]){words}(?:s|es)?(?![^\W_])", re.IGNORECASE)


@functools.lru_cache(maxsize=1)
def _lists() -> tuple[tuple[tuple[str, re.Pattern[str]], ...], tuple[re.Pattern[str], ...]]:
    data = yaml.safe_load((paths.config_dir() / "work-safe-words.yaml").read_text(encoding="utf-8"))
    allowed = [_pattern(w) for w in data["allowed"]] + [re.compile(p, re.IGNORECASE | re.MULTILINE) for p in data["allowed_patterns"]]
    return tuple((w, _pattern(w)) for w in data["blocked"]), tuple(allowed)


def find(text: str) -> list[str]:
    """The blocked words and phrases in the text, in list order; an empty list means the text is safe to use at work."""
    blocked, allowed = _lists()
    left = unicodedata.normalize("NFC", text)
    for pattern in allowed:
        left = pattern.sub(" | ", left)  # a mark, so the words around it never join into a phrase
    return [word for word, pattern in blocked if pattern.search(left)]
