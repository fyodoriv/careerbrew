"""Pure rules for the profession-switch report (US-131): what a posting says, and the arithmetic on top of it.

No file, no network, no clock. `profession.py` does the reading and the saving.

A posting is the row that `career_ops_postings.mjs` returns: company, title, location, workplace, text,
salary, pay_tiers. Each keyword rule here can be wrong, so each one gets a seeded sample (`sample`) that a
person or an agent labels; until then its count shows as "not checked" (`checked`).
"""

from __future__ import annotations

import html
import math
import random
import re
import statistics
from collections.abc import Iterable, Sequence
from typing import Any

SAMPLE_SIZE = 30
ASK_FIRST = "ask first: "  # open here by its label, but the text names other countries
WRONG_MAX = 6  # this many wrong rows in one sample: the count is not shown (the pivot line of US-131)
HOURS_YEAR = 2080  # an hourly wage times this is a full-time year
NONE, DIPLOMA, BACHELOR, MASTER, PHD = range(5)
LEVELS = ("none", "diploma", "bachelor", "master", "phd")
PLACES = ("remote", "hybrid", "office", "any")

# ---------- words ----------


def _phrase(phrase: str) -> str:
    return r"(?<!\w)" + r"[\s/-]+".join(re.escape(w) for w in phrase.split()) + r"(?:e?s)?(?!\w)"


def phrases_re(phrases: Iterable[str]) -> re.Pattern[str]:
    """Whole words only: "eval" never matches inside "Retrieval"."""
    return re.compile("|".join(_phrase(p) for p in phrases if p.strip()) or r"(?!)", re.I)


NOT_THE_ROLE = ("intern", "internship", "co-op", "recruiter", "sales", "account executive", "customer success", "marketing", "trainer", "annotator")


def title_matches(title: str, phrases: Sequence[str]) -> bool:
    """The title names the job, and no word that makes it another job (a word the target itself uses is fine)."""
    asked = " ".join(phrases).casefold()
    other = [w for w in NOT_THE_ROLE if w not in asked]
    return bool(phrases_re(phrases).search(title)) and not phrases_re(other).search(title)


# ---------- place ----------

_WORLD = r"(?i:\bworldwide\b|\bglobal(?:ly)?\b|\banywhere\b(?! in))"
_NORTH_AMERICA = r"(?i:\bnorth america\b|\bnamer\b|\bamericas\b|\bus ?(?:/|&|and) ?can(?:ada)?\b)"
_EUROPE = r"(?i:\beurope(?:an union)?\b|\bemea\b)|\bEU\b"
_STATES = frozenset("AL AK AZ AR CA CO CT DE FL GA HI ID IL IN IA KS KY LA ME MD MA MI MN MS MO MT NE NV NH NJ NM NY NC ND OH OK OR PA RI SC SD TN TX UT VT VA WA WV WI WY DC".split())
_PROVINCES = frozenset("ON BC QC AB MB SK NS NB NL PE".split())
_STATE_NAMES = "alabama|alaska|arizona|arkansas|california|colorado|connecticut|delaware|florida|georgia|hawaii|idaho|illinois|indiana|iowa|kansas|kentucky|louisiana|maine|maryland|massachusetts|michigan|minnesota|mississippi|missouri|montana|nebraska|nevada|new hampshire|new jersey|new mexico|north carolina|north dakota|ohio|oklahoma|oregon|pennsylvania|rhode island|south carolina|south dakota|tennessee|texas|utah|vermont|virginia|washington|west virginia|wisconsin|wyoming"
_PROVINCE_NAMES = "ontario|qu[eé]bec|british columbia|alberta|manitoba|saskatchewan|nova scotia|new brunswick"
# code: (name, currency, its names, its cities, regions that hold the country for a remote job)
COUNTRIES: dict[str, tuple[str, str, str, str, str]] = {
    "CA": ("Canada", "CAD", r"(?i:\bcanad(?:a|ian)\b)|\bCAN\b", "toronto|vancouver|montr[eé]al|calgary|ottawa|waterloo|kitchener|edmonton|winnipeg|halifax|mississauga", _NORTH_AMERICA),
    "US": ("United States", "USD", r"(?i:\bunited states\b)|\bUSA?\b|\bU\.S\.", "new york|san francisco|seattle|austin|boston|chicago|los angeles|denver|atlanta", _NORTH_AMERICA),
    "GB": ("United Kingdom", "GBP", r"(?i:\bunited kingdom\b|\bengland\b|\bscotland\b|\bwales\b)|\bUK\b", "london|manchester|edinburgh|bristol", _EUROPE),
    "DE": ("Germany", "EUR", r"(?i:\bgermany\b|\bdeutschland\b)", "berlin|munich|münchen|hamburg|frankfurt|cologne|köln", _EUROPE),
    "FR": ("France", "EUR", r"(?i:\bfrance\b)", "paris|lyon|toulouse", _EUROPE),
    "NL": ("Netherlands", "EUR", r"(?i:\bnetherlands\b)", "amsterdam|rotterdam|utrecht", _EUROPE),
    "IE": ("Ireland", "EUR", r"(?i:\bireland\b)", "dublin", _EUROPE),
    "ES": ("Spain", "EUR", r"(?i:\bspain\b)", "madrid|barcelona", _EUROPE),
    "SE": ("Sweden", "SEK", r"(?i:\bsweden\b)", "stockholm|gothenburg|göteborg|malmö", _EUROPE),
    "PL": ("Poland", "PLN", r"(?i:\bpoland\b)", "warsaw|krak[oó]w", _EUROPE),
    "AU": ("Australia", "AUD", r"(?i:\baustralia\b)", "sydney|melbourne|brisbane|perth", r"(?i:\bapac\b)"),
    "IN": ("India", "INR", r"(?i:\bindia\b)", "bangalore|bengaluru|hyderabad|mumbai|delhi|pune", r"(?i:\bapac\b)"),
}
_NAMES = {code: re.compile(c[2]) for code, c in COUNTRIES.items()}
_CITIES = {code: re.compile(rf"\b(?:{c[3]})\b", re.I) for code, c in COUNTRIES.items()}
_CODE = re.compile(r"\s*(?!US-)([A-Z]{2})\b")  # "US-Remote" is a place of its own
_STATE_NAME, _PROVINCE_NAME = (re.compile(rf"\b(?:{names})\b", re.I) for names in (_STATE_NAMES, _PROVINCE_NAMES))


def _one_place(parts: Sequence[str]) -> set[str]:
    """The countries of one place such as ["Toronto", "ON", "CA"]: a country name decides, then a code read beside its city, then the city."""
    text = ", ".join(parts)
    if named := {code for code, rx in _NAMES.items() if rx.search(text)}:
        return named
    cities = {code for code, rx in _CITIES.items() if rx.search(text)}
    codes = [m.group(1) for p in parts[1:] if (m := _CODE.match(p))]
    if _PROVINCE_NAME.search(text):
        return {"CA"}
    if own := {c for c in codes if c in cities}:  # "Berlin, DE" is Germany; "Wilmington, DE" is Delaware
        return own
    if any(c in _PROVINCES for c in codes):  # "Toronto, ON, CA"
        return {"CA"}
    if any(c in _STATES for c in codes) or _STATE_NAME.search(text):
        return {"US"}
    return {c for c in codes if c in COUNTRIES} or cities


def countries_in(text: str) -> set[str]:
    """Every country a location names. "New York, NY; Toronto, ON" names two."""
    out: set[str] = set()
    for segment in re.split(r"[;|·•\n]|\s/\s", text):
        place: list[str] = []
        for part in segment.split(","):
            # A code, a state, a province or a country belongs to the city before it; anything else starts a new place.
            belongs = _CODE.match(part) or _STATE_NAME.match(part.strip()) or _PROVINCE_NAME.match(part.strip()) or any(re.match(rf"(?:{rx.pattern})(?!-)", part.strip()) for rx in _NAMES.values())
            if place and not belongs:
                out |= _one_place(place)
                place = []
            place.append(part)
        out |= _one_place(place)
    return out


def workplace(row: dict[str, Any]) -> str:
    """remote, hybrid, onsite, or "" when the posting does not say. The board's own field decides when it is set."""
    field = str(row.get("workplace") or "").lower()
    if field in ("remote", "hybrid", "onsite"):
        return field
    blob = f"{row.get('location') or ''} | {row.get('title') or ''}"
    if re.search(r"\bhybrid\b", blob, re.I):
        return "hybrid"
    if re.search(r"\bremote\b|\bhome[- ]based\b", blob, re.I) and not re.search(r"\b(?:no|not|non)[ -]remote\b|\bremote\W{0,3}no\b", blob, re.I):
        return "remote"
    return "onsite" if re.search(r"\bon-?site\b|\bin[- ]office\b", blob, re.I) else ""


def in_country(location: str, country: str, remote: bool) -> bool:
    """The location names the country or, for a remote job, a region that holds it."""
    return country in countries_in(location) or bool(remote and re.search(f"{COUNTRIES[country][4]}|{_WORLD}", location))


_TAIL = r"(?:\bU\.S\.(?:A\.)?|[^.;\n]){0,120}"  # to the end of the sentence; "U.S." does not end one
_WHO = re.compile(
    r"\bopen (?:only )?to (?:candidates|applicants|residents|people|those)\b"
    + _TAIL
    + r"|\bmust (?:currently )?(?:reside|live|be (?:currently )?(?:based|located|residing|a resident)|be (?:legally )?(?:authori[sz]ed|eligible) to work|be (?:physically )?(?:present )?(?:in|on)|be an?\s(?:\S+\s){0,3}(?:citizen|national|permanent resident))\b"
    + _TAIL
    + rf"(?:;\s*or\b{_TAIL})?"
    + r"|\b(?:only|exclusively) (?:be )?(?:hiring|considering|accepting)\b"
    + _TAIL
    # "US-based candidates only", but not a pay label: "US based applicants only $1 - $2".
    + r"|(?:\bU\.S\.(?:A\.)?|[^.;\n]){0,60}\b(?:residents|citizens|candidates|applicants) only\b(?!\s*:?\s*(?:[$€£\d]|CAD|USD))",
    re.I,
)
_THEM = r"(?:candidates|applicants|residents|citizens|people|those|individuals|someone)"
_LIVE = r"(?:who (?:are|is|live|reside)\s+)?(?:currently )?(?:based|located|living|residing|in|of)"
# Weaker ways to say it. The words before them decide: a line about pay, moving help or a wish is no limit (`_ASIDE`).
_WHO_ELSE = re.compile(
    rf"(?:\blooking (?:for|to (?:speak|talk|connect) (?:to|with)|to hire)\s(?:\S+\s){{0,3}}?{_THEM}\s{_LIVE}\b"
    rf"|\b{_THEM} to be (?:based|located|residing) in\b"
    r"|\bonly (?:be )?(?:able to )?(?:consider|hire|accept|employ|recruit)\b"
    rf"|\bonly {_THEM}\s{_LIVE}\b"
    rf"|\b(?:restricted|limited) to\s(?:\S+\s){{0,2}}?{_THEM}\b)" + _TAIL + rf"|\b{_THEM}\s{_LIVE}\s[^.;\n]{{2,60}}?\sonly\b(?!\s*:?\s*(?:[$€£\d]|CAD|USD))",
    re.I,
)
_ASIDE = re.compile(r"\b(?:pay|salary|compensation|range|benefits?|bonus|relocation|visas?|sponsorship|prefer\w*|ideal\w*|prioriti\w+)\b", re.I)
# "must be on call for US customers", "must be in a US time zone": a duty or an hour, not a place to live.
_NOT_A_PLACE = re.compile(r"\b(?:in|on|within)\s+(?:call\b|(?:(?!(?:for|to|during|and|with|by)\b)\S+\s+){0,5}(?:time[- ]?zones?|hours|meetings?|calls|shifts?)\b)[^,;]*", re.I)
# A region the applicant must live in, when no country is named: "must be based in Europe".
_REGION = re.compile(rf"\b(?:in|within|from|of)\s+(?:the\s+|mainland\s+|continental\s+)?(?:{_EUROPE}|{_NORTH_AMERICA}|(?i:apac|latam|latin america)\b)")
_NOT_YOU = re.compile(r"\b(?:customers?|clients?|users?|partners?|vendors?|suppliers?|data|servers?|members)\s*$", re.I)  # "our customers must be based in the US"
_ABOUT_PAY = re.compile(r"\b(?:pay|salary|compensation|range|benefits?)\b", re.I)
_PURPOSE = re.compile(r"\bto (?:join|support|help|serve|collaborate|partner|work (?:with|closely))\b.*", re.I | re.S)  # "... to join our global team" says nothing about where you live
_ANYWHERE = r"(?i:\bworldwide\b|\banywhere\b(?! in)|\bglobal (?:candidates|applicants|talent)\b)"


_SENTENCE_END = re.compile(r"(?<!\bU\.S)\.\s|[;\n]")


def who_can_apply(text: str, country: str) -> str:
    """The sentence that opens the job to other countries only, or "". A board label can say Canada while the text says US residents."""
    text, said = text or "", []
    for m in (*_WHO.finditer(text), *(m for m in _WHO_ELSE.finditer(text) if not _ASIDE.search(_SENTENCE_END.split(text[max(0, m.start() - 120) : m.start()])[-1]))):
        words = _NOT_A_PLACE.sub("", m.group(0))
        if _NOT_YOU.search(text[max(0, m.start() - 30) : m.start()]) or (words.lower().endswith(" only") and _ABOUT_PAY.search(words)):
            continue
        if words.rstrip().endswith(":") or text[m.end() : m.end() + 2].strip() == ":":
            words += text[m.end() : m.end() + 300]  # the places are the lines of a list
        said.append(_PURPOSE.sub("", words))
    named = [s for s in said if countries_in(s) or _REGION.search(s)]
    here = any(country in countries_in(s) or re.search(f"{COUNTRIES[country][4]}|{_ANYWHERE}", s) for s in said)
    return "" if here or not named else " ".join(named[0].split())[:300]


def place_ok(row: dict[str, Any], country: str, place: str) -> tuple[bool, str]:
    """Whether the job is open here, and why not. An unstated workplace counts as an office job, never as remote."""
    kind = workplace(row) or "onsite"
    if not in_country(str(row.get("location") or ""), country, kind == "remote"):
        return False, "another country, or none named"
    want = {"remote": ("remote",), "hybrid": ("hybrid",), "office": ("onsite",)}.get(place)
    if want is not None and kind not in want:
        return False, kind
    said = who_can_apply(str(row.get("text") or ""), country)
    return (False, f"{ASK_FIRST}{said}") if said else (True, "")


_PLACE_WORDS = re.compile(
    "|".join([*(rf"{c[2]}|(?i:\b(?:{c[3]})\b)" for c in COUNTRIES.values()), rf", (?:{'|'.join(sorted(_STATES | _PROVINCES))})\b", rf"(?i:\b(?:{_PROVINCE_NAMES})\b)", _WORLD, _NORTH_AMERICA, _EUROPE, r"(?i:\b(?:remote|hybrid|on-?site)\b)"])
)


def title_key(title: str) -> str:
    """The title without its place, so "AI Engineer (Canada)" and "AI Engineer, New York" are one job."""
    return " ".join(re.findall(r"[\w+#]+", _PLACE_WORDS.sub(" ", title).casefold()))


# ---------- Hacker News ----------

_SEEKER = re.compile(r"^\W*(?:seeking (?:work|a (?:job|role|position)|freelance)|looking for (?:work|a (?:job|role|position))|available for (?:work|hire))|willing to relocate\s*:|r[eé]sum[eé](?:/cv)?\s*:", re.I | re.M)
_AUDIENCE = re.compile(r"\b(?:work(?:s|ing)?(?: closely)? with|alongside|support(?:s|ing)?|(?:tools?|platform|software|product|built|made) for|sell(?:s|ing)? to|used by|help(?:s|ing)?|your|our|team of)\s+(?:\w+\s+){0,2}$", re.I)


def hn_row(post: dict[str, Any], phrases: Sequence[str]) -> dict[str, Any] | None:
    """One hiring post as a posting row, or None: a job seeker, no company name, or the words name a customer or a colleague."""
    text = html.unescape(str(post.get("text") or "")).strip()
    header = next((ln.strip() for ln in text.splitlines() if ln.strip()), "")
    company = str(post.get("company") or "") or (header.split("|")[0].strip() if "|" in header else "")
    if not company or _SEEKER.search(text):
        return None
    hit = next((m for m in phrases_re(phrases).finditer(text) if not _AUDIENCE.search(text[max(0, m.start() - 60) : m.start()])), None)
    if hit is None:
        return None
    line = text[text.rfind("\n", 0, hit.start()) + 1 : (text.find("\n", hit.end()) + 1 or len(text) + 1) - 1].strip()
    title = next((p.strip() for p in line.split("|") if hit.group(0) in p), line)
    if not title_matches(title[:120], phrases):
        return None
    return {"source": "hackernews", "company": company, "title": title[:120], "url": post.get("url") or "", "location": header, "workplace": "", "text": text, "month": post.get("month") or ""}


# ---------- education ----------

# "PhD researchers" and "high school students" are people, not a requirement.
_PEOPLE = r"(?!\.?(?:[’']s)?[\s-]+(?:level\s+)?(?:students?|researchers?|scientists?|engineers?|interns?|teachers?|learners?|experts?)\b)"
_DEGREE = {
    level: re.compile(rf"(?:{words}){_PEOPLE}", re.I)
    for level, words in {
        PHD: r"\bph\.?\s?d\b\.?|\bdoctorate\b|\bdoctoral degree\b",
        MASTER: r"(?<!scrum[ -])\bmaster(?:[’']?s)\b(?!\s+(?:service|plan|data|agreement))|(?<!scrum[ -])\bmaster(?= (?:degree|in|of|or)\b)|(?<=/ )master\b|\bM\.?Sc\b\.?|\bM\.\s?[SA]\b\.?|(?-i:\bB[SA](?:\s?[/,]\s?(?:or )?|\s+or\s+)MS\b)|(?-i:\bMS\b)(?=\s*(?:[/,]?\s*(?:or )?(?:ph\.?\s?d|doctora|B[SA]\b)|or\b|in\b|degree))|\b(?:advanced|graduate|post-?graduate|law|medical|J\.?D\.?) degree\b|\bdegree from [^.;]{0,20}\blaw school\b|\bJ\.D\b\.?|\bjuris doctor\b",
        BACHELOR: r"\bbachelor(?:[’']?s)?\b|\bB\.?Sc\b\.?|\bB\.\s?[SA]\b\.?|(?-i:\bB[SA]\b)(?=\s*(?:[/,)]|or\b|in\b|degree))|\b(?:undergraduate|college|university|four-year|4-year) degree\b|\bor (?:an)?other (?:\w+ )?degree\b",
        DIPLOMA: r"\bhigh school\b(?! (?:and|to|through) (?:university|college))|\bsecondary school diploma\b|\bGED\b|\bassociate(?:[’']?s)? degree\b|\bcollege diploma\b",
    }.items()
}
_ANY_DEGREE = re.compile(r"\bdegree (?:in|or equivalent)\b", re.I)  # no level named: a bachelor's
_SOFT = re.compile(
    r"prefer(?!ably (?:in|with|from)\b)|recommend|\balternative (?:\w+ )?path\b|\bor experience\b|\boptional|nice[- ]to[- ]have|\bbonus\b|\ba (?:(?:strong|big|huge|definite|major|real|great|significant|added|nice|distinct|large) )?plus\b|\bis plus\b|\bideal|\basset\b|\badvantage|desir|not (?:required|necessary)|\bno\b[^.]{0,20}\brequired|(?<!foreign )\bequivalent\b(?! (?:bachelor|master|ph\.?d|[bm]\.?\s?(?:s|a|sc)\b|(?:(?!experience|work)[\w.]+ ){0,2}(?:degree|field|discipline)\b))|\bcounts? (?:for|as|towards?)\b|\bor (?:related|relevant|comparable|similar)\b[^.]{0,30}\bexperience|\bin lieu\b"
    # "We don't require a degree"
    r"|\b(?:do(?:es)? not|do(?:es)?n[’']?t) (?:\w+ )?(?:require|need)\b(?=[^.;,]{0,60}\b(?:degree|diploma|bachelor|master|ph\.?\s?d))",
    re.I,
)
_MUST = re.compile(r"\b(?:is |are )?required\b|\bmust have\b", re.I)  # said in the line itself, this beats a soft heading
_SOFT_WORDS = r"nice[- ]to[- ]haves?|bonus(?: points)?|preferred|desired|desirable|good to have|pluses|extra credit|even better|great if|ideal candidate also"
# A heading that starts the optional part: it opens with a soft word, or says what makes a person stand out. No digit,
# so "5 years of Python (Go preferred)" is not one.
_SOFT_HEAD = re.compile(
    rf"\W*(?:(?:additional|other|some|our|your|examples of)\s+)?(?:{_SOFT_WORDS})\b\D*|\D*\b(?:{_SOFT_WORDS}|stand out|sets? you apart|plus|ideally|(?:may|might) also have|love to see)\b\D*:|\D*\b(?:stand out|sets? you apart)\b\D*", re.I
)
_PART = r"requirements?|qualifications?|skills?|experience|education|knowledge|abilities|background|responsibilities"
_HEAD = re.compile(
    rf":\s*$|^(?:(?:minimum|basic|key|required|core|technical|essential|your|the|our)\s+)*(?:{_PART})(?:\s*(?:,|&|/|and)\s*(?:{_PART}))*\s*$"
    r"|^(?:benefits|compensation|about\b.*|what (?:you|we)\b.*|who (?:you|we) are|logistics|you (?:have|bring|will)\b.*|must[- ]haves?)\s*$",
    re.I,
)
# Help with a degree is a benefit, not a requirement. Under "Benefits" more words say so; the heading alone does not, because some boards put every line under it.
_DEGREE_HELP = re.compile(r"\b(?:tuition|reimburse\w*|scholarships?)\b", re.I)
_BENEFITS = re.compile(r"(?:our |the )?(?:benefits|perks)\b.{0,30}", re.I)
_SUPPORT = re.compile(r"\b(?:support|help|assistance|fund(?:ing|ed)?|sponsor\w*|pursu\w+|cover\w*)\b", re.I)
# The full stop of "Ph.D." or "M.Sc." ends a sentence only before a word that starts one.
_CLAUSE = re.compile(
    r";(?!\s*or\b)|(?<=[a-z)]\.)(?<!\.[a-z]\.)(?<!\. [a-z]\.)(?<!\.sc\.)\s+(?=(?-i:[^a-z]))|(?<=\.)\s+(?=(?-i:An?|The|We|You|Our|This|It)\s)|,\s+(?=(?:and |but )?(?:an? )?(?:ph\.?\s?d|master|advanced|m\.?s\b)[^,;.]*(?:prefer|plus|bonus|ideal|asset))"
    r"|,?\s+but\s+(?=[^.;]{0,60}\b(?:degree|diploma|bachelor|master|ph\.?\s?d))",  # "No PhD required, but a bachelor's degree is"
    re.I,
)


_FIRM = re.compile(r"\bdegree (?:is )?required\b", re.I)  # "Bachelor's degree required, technical background preferred"
# "Bachelor's degree (Master's preferred)": the words in brackets are a wish of their own.
_WISH_IN_BRACKETS = re.compile(r"\(([^()]*(?:prefer|plus|bonus|ideal|asset)[^()]*)\)", re.I)
_YEARS_OR = re.compile(r"\byears?\b.*\bor\b(?:[^,;—]{0,30}| \d+\+? years?\b[^;]*)$", re.I)  # "5 years of experience, or a PhD": the years alone are enough


def _around(line: str, clause: str, first: int) -> str:
    """The line that holds the degree, so a reader sees what stands around it. At most 300 characters: some boards return a whole posting as one line."""
    at = max(0, line.find(clause)) + first
    return line[max(0, at - 120) if len(line) > 300 else 0 :][:300].strip()


def _clauses(line: str) -> list[str]:
    """The parts of a line that each say one thing about education."""
    wishes = [w for w in _WISH_IN_BRACKETS.findall(line) if any(rx.search(w) for rx in _DEGREE.values())]
    rest = line
    for w in wishes:
        rest = rest.replace(f"({w})", "")
    return [*_CLAUSE.split(rest), *wishes]


def education(text: str) -> dict[str, Any]:
    """The lowest education a posting requires, and the words that say so.

    "Master's or PhD" is one requirement: a master's. A degree under a "nice to have" heading, or beside
    "preferred", "highly recommended" or "or equivalent experience", is not required.
    """
    required: list[tuple[int, str]] = []
    wished = ""
    heading, soft_part = "", False
    for line in (ln.strip(" \t•*-–·") for ln in re.sub(r"https?://\S+", "", text or "").splitlines()):
        named = any(rx.search(line) for rx in (_ANY_DEGREE, *_DEGREE.values()))
        if not named and len(line) <= 120:
            soft = (len(line) <= 70 or line.endswith(":")) and bool(_SOFT_HEAD.fullmatch(line))
            if soft or (len(line) <= 70 and _HEAD.search(line)):
                heading, soft_part = line.rstrip(": "), soft
            continue
        for clause in _clauses(line) if named else ():
            levels = [level for level, rx in _DEGREE.items() if rx.search(clause)] or ([BACHELOR] if _ANY_DEGREE.search(clause) else [])
            if not levels or _DEGREE_HELP.search(clause) or (_BENEFITS.fullmatch(heading) and _SUPPORT.search(clause)):
                continue
            first = min(m.start() for rx in (_ANY_DEGREE, *(_DEGREE[level] for level in levels)) if (m := rx.search(clause)))
            quote = f"{heading}: {_around(line, clause, first)}" if heading else _around(line, clause, first)
            if (soft_part and not _MUST.search(clause)) or (_SOFT.search(clause) and not (_FIRM.search(clause) and not re.search(r"\bno\b", clause, re.I))) or _YEARS_OR.search(clause[:first]):
                wished = wished or quote
            else:
                required.append((min(levels), quote))
    level, quote = min(required, key=lambda r: r[0]) if required else (NONE, wished)
    return {"level": level, "quote": quote, "wished": bool(wished) and not required}


# ---------- pay ----------

_SYMBOL = {"ca$": "CAD", "c$": "CAD", "us$": "USD", "€": "EUR", "£": "GBP"}
_CODES = r"CAD|USD|EUR|GBP|AUD|SEK|PLN|INR|CDN"
_CUR = rf"(?:CA\$|C\$|US\$|(?:{_CODES})\s?\$?|[$€£])"
# Every repeat has a limit, so a posting that is one endless line of digits or spaces is still read fast.
_NUM = r"\d{1,3}(?:,\d{3}){1,3}(?:\.\d{1,2})?|\d{1,9}(?:\.\d{1,2})?"
# "a minimum salary of $1, a midpoint of $2, and a maximum salary of $3" is one range too.
_TO_MAX = rf",?\s*(?:an?\s)?mid-?point of {_CUR}?\s?(?:{_NUM})\s?(?:{_CODES})?\s*,?\s*and an?\smaximum(?:\s\w+){{0,2}} of"
_RANGE = re.compile(rf"({_CUR})?\s?(?<!\d)({_NUM})\s?(k)?\s{{0,9}}({_CUR})?\s{{0,9}}(?:-|–|—|to|and(?=\s*{_CUR}\s?(?:{_NUM})(?!\s?k?\s*[-–—]))|{_TO_MAX})\s{{0,9}}({_CUR})?\s?({_NUM})\s?(k)?\s{{0,9}}({_CODES})?\b", re.I)
_SENTENCE = re.compile(r"(?:(?<!\bU\.S)\.|[;|])\s")
_NOT_PAY = re.compile(r"(?<!excluding )\b(?:equity|sign(?:ing|[- ]on) bonus|stipend|refresh|target variable)\b[^.;]{0,40}$", re.I)
_COUNTED = re.compile(r"\s?(?:[\w-]+\s){0,2}(?:customers?|clients?|users?|employees|people|members|companies|businesses|merchants)\b", re.I)  # "10,000 to 20,000 happy customers"
_TOTAL = re.compile(r"\bOTE\b|on[- ]target|total (?:target )?(?:cash|comp|reward|pay)", re.I)


def _currency(m: re.Match[str], near: str) -> str:
    for mark in (m.group(8), m.group(5), m.group(1), m.group(4)):
        code = re.search(_CODES, mark or "", re.I)
        found = code.group(0).upper() if code else _SYMBOL.get((mark or "").strip().lower(), "")
        if found:
            return "CAD" if found == "CDN" else found
    codes = {("CAD" if c.upper() == "CDN" else c.upper()) for c in re.findall(rf"\b(?:{_CODES})\b", near)}
    return codes.pop() if len(codes) == 1 else ""  # a bare "$" names no currency


def _pay_region(before: str, after: str, currency: str) -> tuple[str, bool]:
    """The countries that the words nearest to a range name, and whether they stand after it.

    First the words before it in its own sentence, then the words after it, then earlier sentences. An earlier
    sentence never gives a range in one country's currency to another country ("Our office is in Austin. Pay: CAD 1 - 2").
    """
    own, *earlier = reversed(_SENTENCE.split(before))
    behind = _SENTENCE.split(after)[0]
    for piece, is_after in ((own, False), (behind, True), *((p, False) for p in earlier)):
        found = countries_in(piece)
        if piece in earlier and currency and all(COUNTRIES[c][1] != currency for c in found):
            continue
        if found:
            return ", ".join(COUNTRIES[c][0] for c in sorted(found)), is_after
    return "", False


def _text_pay(text: str) -> list[dict[str, Any]]:
    out = []
    matches = list(_RANGE.finditer(text or ""))
    money = [m for m in matches if any(m.group(i) for i in (1, 4, 5, 8))]
    read = 0  # the words up to here gave an earlier range its region
    for m in matches:
        # Words on the far side of another range belong to that range.
        start = max((o.end() for o in money if o.end() <= m.start()), default=0)
        fresh = read > start
        start = max(start, read)
        end = min((o.start() for o in money if o.start() >= m.end()), default=len(text))
        before, after = text[max(start, m.start() - 90) : m.start()], text[m.end() : min(end, m.end() + 40)]
        label = text[max(start, m.start() - 250) : m.start()].rstrip()  # a range alone on its line has its label on the line above
        before = before.rsplit("\n", 1)[-1] if before.rsplit("\n", 1)[-1].strip() else label.rsplit("\n", 1)[-1]
        after = after.split("\n", 1)[0]
        if start and not fresh and start >= m.start() - 90:
            before = _SENTENCE.split(before)[-1]  # "... in the US; CAD 1 - 2": the first words end the other range
        if end < len(text) and after.rstrip().endswith(":"):
            after = ""  # "..., Canada:" names the next range
        near = before + m.group(0) + after
        if not any(m.group(i) for i in (1, 4, 5, 8)) and not re.search(rf"\b(?:{_CODES})\b", near):
            continue
        if not any(m.group(i) for i in (1, 4, 5, 8)) and _COUNTED.match(after):
            continue
        if re.search(r"\d\D* and \D*\d", m.group(0)) and "maximum" not in m.group(0).lower() and not re.search(r"\bbetween\W*$", before, re.I):
            continue  # two amounts, not a range
        low, high = (float(m.group(i).replace(",", "")) for i in (2, 6))
        low, high = low * (1000 if m.group(3) or m.group(7) and low < 1000 else 1), high * (1000 if m.group(7) else 1)
        unit = re.match(r"\W*(?:(?:per|an?|/)\W*)?(hour|hr|month)", after, re.I)
        times = {"hour": HOURS_YEAR, "hr": HOURS_YEAR, "month": 12}[unit.group(1).lower()] if unit else 1
        low, high = low * times, high * times
        if not 10_000 <= low <= high <= 3_000_000 or _NOT_PAY.search(before):
            continue
        currency = _currency(m, near)
        region, is_after = _pay_region(before, after, currency)
        if not currency and "$" in m.group(0) and len(named := countries_in(_SENTENCE.split(before)[-1])) == 1:
            own = COUNTRIES[named.pop()][1]  # "Canada pay range: $1 - $2": a "$" beside one country is its own dollar
            currency = own if own.endswith("D") else ""
        if is_after:
            read = m.end() + len(after)
        out.append({"currency": currency, "low": round(low), "high": round(high), "region": region, "basis": "total" if _TOTAL.search(near) else "base", "from": "text", "quote": " ".join(near.split())[:200]})
    return out


def pay_ranges(row: dict[str, Any]) -> list[dict[str, Any]]:
    """Every yearly pay range of a posting: the board's own pay field first, then the text. Each keeps its currency and region."""
    fields = [(t.get("region") or "", t) for t in row.get("pay_tiers") or []]
    if not fields and row.get("salary"):
        fields = [("", row["salary"])]
    out = []
    for region, f in fields:
        low, high = f.get("min") or f.get("max"), f.get("max") or f.get("min")
        if low and high:
            out.append({"currency": str(f.get("currency") or "").upper(), "low": round(low), "high": round(high), "region": region, "basis": "base", "from": "board", "quote": f"board pay field {region}".strip()})
    seen = {(p["currency"], p["low"], p["high"]) for p in out}
    return out + [p for p in _text_pay(str(row.get("text") or "")) if (p["currency"], p["low"], p["high"]) not in seen]


def pay_here(ranges: Sequence[dict[str, Any]], country: str, basis: str = "base") -> dict[str, Any] | None:
    """The range that applies in this country: its region names the country, else its currency is the country's, else
    a range with a currency and no region. A range for another region is never used."""
    own = COUNTRIES[country][1]
    usable = [r for r in ranges if r["basis"] == basis and r["currency"]]
    for test in (
        lambda r: country in countries_in(r["region"]),
        lambda r: r["currency"] == own and not countries_in(r["region"]),
        lambda r: not r["region"],
    ):
        hit = next((r for r in usable if test(r)), None)
        if hit:
            return hit
    return None


def version_rank(row: dict[str, Any], country: str) -> tuple[bool, bool, bool]:
    """Of one job posted once per country, the version for this country ranks highest: its own pay, then its place, then any pay."""
    own = COUNTRIES[country][1]
    here = [p for basis in ("base", "total") if (p := pay_here(row["pay"], country, basis))]
    return any(p["currency"] == own or country in countries_in(p["region"]) for p in here), country in countries_in(row["location"]), bool(here)


LEANS_PCT = 5  # leaving out one employer moves the middle pay by this much or more: say so


def leans_on(middles: Sequence[tuple[str, float]]) -> str:
    """The note for a middle pay that rests on one employer, or "". `middles` holds (company, middle of its range), one per job."""
    names = sorted({c for c, _ in middles})
    if len(names) == 1:
        return f"one employer only: {names[0]}"
    if not names:
        return ""
    full = statistics.median(v for _, v in middles)
    without = {name: statistics.median(v for c, v in middles if c != name) for name in names}
    name = max(names, key=lambda n: abs(without[n] - full))
    moved = (without[name] / full - 1) * 100
    return f"without {name}: {without[name]:,.0f}, {moved:+.1f}%" if abs(moved) >= LEANS_PCT else ""


def convert(amount: float, currency: str, to: str, per_base: dict[str, float]) -> float | None:
    """`per_base` is a rates table: units of each currency for one unit of the same base currency."""
    if currency == to:
        return amount
    return amount / per_base[currency] * per_base[to] if currency in per_base and to in per_base else None


# ---------- samples ----------


def sample(rows: Sequence[dict[str, Any]], rule: str, seed: str) -> list[dict[str, Any]]:
    """The seeded sample of one rule: the same rows for the same seed, whatever order they came in."""
    ordered = sorted(rows, key=lambda r: r["id"])
    picked = ordered if len(ordered) <= SAMPLE_SIZE else random.Random(f"{seed}:{rule}").sample(ordered, SAMPLE_SIZE)  # noqa: S311 (a repeatable sample, not a secret)
    return [{**r, "label": ""} for r in picked]


def wilson(k: float, n: int, z: float = 1.96) -> tuple[float, float]:
    """The 95% range of a share seen k times in n (Wilson 1927)."""
    if n <= 0:
        return 0.0, 1.0
    p, zz = k / n, z * z / n
    mid, half = (p + zz / 2) / (1 + zz), z * math.sqrt(p * (1 - p) / n + zz / (4 * n)) / (1 + zz)
    return max(0.0, mid - half), min(1.0, mid + half)


def checked(found: int, rows: Sequence[dict[str, Any]], limit: float = WRONG_MAX) -> dict[str, Any]:
    """A count with its check. Until every sampled row has a label, the status is "not checked" and there is no value."""
    right, labelled = sum(r["label"] == "right" for r in rows), sum(r["label"] in ("right", "wrong") for r in rows)
    base = {"found": found, "sampled": len(rows), "labelled": labelled, "right": right}
    status = "not checked" if labelled < len(rows) or found and not rows else "too many wrong" if labelled - right >= limit else ""
    if status:
        return {**base, "status": status, "value": None, "low": None, "high": None, "share_low": None}
    if len(rows) == found:  # every row was read: the count is exact
        return {**base, "status": "checked", "value": right, "low": right, "high": right, "share_low": right / found if found else 1.0}
    share, (low, high) = right / len(rows), wilson(right, len(rows))
    return {**base, "status": "checked", "value": round(found * share), "low": math.floor(found * low), "high": math.ceil(found * high), "share_low": low}


def count_text(c: dict[str, Any], reopened: int = 0, ask: int = 0) -> str:
    """The count in words. Jobs to "ask first" make it a range: the low end leaves them out, the high end counts them."""
    if c["status"] == "too many wrong":
        return f"not shown ({c['labelled'] - c['right']} of {c['sampled']} sample rows wrong)"
    if c["status"] != "checked":
        return f"not checked ({c['labelled']} of {c['sampled']} sample rows labeled)"
    value = c["value"] + reopened
    notes = [f"{c['right']} of {c['sampled']} sample rows right"] * bool(c["sampled"] or not (reopened or ask)) + [f"{reopened} open again after your mark"] * bool(reopened) + [f"{ask} ask first"] * bool(ask)
    return f"{value}{f' to {value + ask}' if ask else ''} ({'; '.join(notes)})"


# ---------- likelihood ----------


def at_least_one(p: float, n: float) -> float:
    return 1 - (1 - p) ** n


# Each condition the verdict may state, the input that models it, and the words that state it in free text.
CONDITIONS: dict[str, tuple[str, re.Pattern[str]]] = {
    "place": ("place", re.compile(r"\b(?:remote|hybrid|office|on-?site|canada|country)\b", re.I)),
    "education": ("education", re.compile(r"\b(?:education|degree|bachelor|master|ph\.?d|diploma)", re.I)),
    "pay": ("pay_floor", re.compile(r"\b(?:pay|pays|paid|salary|earn|floor|income)\b|[$€£]", re.I)),
    "time": ("weeks", re.compile(r"\b(?:weeks?|months?|years?|hours?)\b", re.I)),
}


def unmodelled(text: str, inputs: dict[str, Any]) -> list[str]:
    """The conditions a verdict text states that no input models."""
    return [name for name, (key, words) in CONDITIONS.items() if words.search(text) and inputs.get(key) in (None, "")]


def estimate(inputs: dict[str, Any]) -> dict[str, Any]:
    """The chance of at least one offer: 1 - (1 - p) ** n, at the low and the high end of every input.

    p is the past offer rate per application times a factor for the change of profession. n is the smaller of
    the applications the hours allow and the jobs that exist, so few jobs lower the range.
    """
    planned = math.floor(inputs["hours_week"] * inputs["weeks"] / inputs["hours_application"])
    n_low, n_high = min(planned, inputs["jobs_low"]), min(planned, inputs["jobs_high"])
    low = at_least_one(inputs["offer_rate_low"] * inputs["switch_low"], n_low)
    high = at_least_one(inputs["offer_rate_high"] * inputs["switch_high"], n_high)
    return {"label": "estimate", "low": round(low, 3), "high": round(high, 3), "planned": planned, "n_low": n_low, "n_high": n_high, "limited_by_jobs": n_high < planned or n_low < planned, "formula": "1 - (1 - p) ** n"}


def range_text(est: dict[str, Any]) -> str:
    """The range as every page and the command line write it, so two places never round it differently."""
    return f"{est['low']:.0%} to {est['high']:.0%}"


def verdict_text(name: str, est: dict[str, Any], inputs: dict[str, Any]) -> str:
    """The verdict sentence, one clause for each condition that has an input and none for the rest."""
    where = COUNTRIES[inputs["country"]][0]
    kind = {"any": "any workplace", "office": "in an office"}.get(inputs["place"], inputs["place"])
    clauses = [f"{where}, {kind}", f"within {inputs['weeks']:g} weeks"]
    if inputs.get("education"):
        clauses.append("counting only jobs that accept the education you have now")
    if inputs.get("pay_floor"):
        clauses.append("posted base pay at or above your floor")
    text = f"Estimate: {range_text(est)} chance of at least one offer as {name} ({'; '.join(clauses)})."
    if missing := unmodelled(text.replace(name, ""), inputs):
        raise ValueError(f"the verdict states {', '.join(missing)} but no input models it")
    return text


def stop_line(screen_low: float, screen_high: float) -> int | None:
    """Applications with no interview after which the middle of the range is under 10% likely to be true."""
    p = (screen_low + screen_high) / 2
    return math.ceil(math.log(0.1) / math.log(1 - p)) if 0 < p < 1 else None
