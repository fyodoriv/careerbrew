"""US-131: the rules that read a posting. Each of the seven mistakes below was made by a one-off script (issue #1215).

Every posting here is synthetic.
"""

from __future__ import annotations

import time

import pytest

from careerbrew.jobs import profession_rules as rules

AI = ["ai engineer", "machine learning engineer"]


def job(**kw):
    return {"id": "x", "source": "ashby", "company": "Example Co", "title": "AI Engineer", "location": "Toronto, Canada", "workplace": "", "text": "", "salary": None, "pay_tiers": [], **kw}


# ---------- mistake 1: the board said remote on a hybrid job ----------


def test_the_workplace_field_decides_before_the_word_remote():
    row = job(workplace="hybrid", location="Remote - Canada")
    assert rules.workplace(row) == "hybrid"
    assert rules.place_ok(row, "CA", "remote") == (False, "hybrid")
    assert rules.place_ok(row, "CA", "hybrid")[0]


def test_an_unstated_workplace_is_never_counted_as_remote():
    assert rules.workplace(job()) == ""
    assert not rules.place_ok(job(), "CA", "remote")[0]
    assert rules.place_ok(job(), "CA", "any")[0]


@pytest.mark.parametrize(
    ("location", "ok"),
    [("Remote - Canada", True), ("Remote, North America", True), ("Remote - US & Canada", True), ("Remote - US", False), ("Remote, EMEA", False), ("Remote", False)],
)
def test_a_remote_job_must_name_the_country_or_a_region_that_holds_it(location, ok):
    assert rules.place_ok(job(location=location, workplace="remote"), "CA", "remote")[0] is ok


@pytest.mark.parametrize(
    ("location", "countries"),
    [
        ("Toronto, ON, CA", {"CA"}),
        ("London, ON, Canada", {"CA"}),
        ("London, Ontario", {"CA"}),
        ("London, UK", {"GB"}),
        ("Berlin, DE", {"DE"}),
        ("Wilmington, DE", {"US"}),
        ("Bangalore, IN", {"IN"}),
        ("Indianapolis, Indiana", {"US"}),
        ("Vancouver, WA", {"US"}),
        ("San Francisco, CA", {"US"}),
        ("San Francisco, CA, Toronto, ON", {"US", "CA"}),
        ("New York, NY; Toronto, ON", {"US", "CA"}),
        ("Vancouver (BC), Canada", {"CA"}),
        ("Markham, ON or Remote", {"CA"}),
        ("Remote - Ontario", {"CA"}),
        ("Guelph, ON N1G 2W1", {"CA"}),
        ("Palo Alto, CA or Remote", {"US"}),
        ("Seattle, Toronto, US-Remote", {"US", "CA"}),
        ("Austria", set()),
    ],
)
def test_a_place_code_is_read_beside_its_city(location, countries):
    assert rules.countries_in(location) == countries


@pytest.mark.parametrize(
    ("text", "ok"),
    [
        ("This remote role is open to candidates residing in the US.", False),
        ("Applicants must be authorized to work in the United States.", False),
        ("Applicants must be authorized to work in the U.S.", False),
        ("You must be based in Germany or France.", False),
        ("US residents only", False),
        ("US-based candidates only", False),
        ("U.S. citizens only", False),
        ("You must be a U.S. citizen", False),
        ("Must be located in the US to join our global team", False),
        ("The person must be on US soil, which means the 50 states.", False),
        ("This role is open to candidates in the US and Canada.", True),
        ("Must be authorized to work in the US. For Canada, you must be eligible to work in Canada.", True),
        ("Open to candidates located in North America.", True),
        ("We help customers based in the US.", True),
        # These lines talk about pay, notices or customers, not about who can apply.
        ("For candidates based in the US, the base salary range is $150,000 - $190,000.", True),
        ("Notice to residents of New York City: we use a tool to sort applications.", True),
        ("Applicants residing in the United States can request an accommodation.", True),
        ("Our customers must be based in the US", True),
        ("US based applicants only $139,000 - $189,000", True),
        ("The pay range is for US residents only", True),
        # The asked country stands in the second half or on the next line.
        ("You must live in the US; or in Canada", True),
        ("You must live in one of the following:\n- United States\n- Canada", True),
        ("Must be located in one of the following places:\nUnited States\nCanada", True),
        ("Canada or US residents only", True),
        # Other ways to say the same limit.
        ("We are looking for candidates based in the US", False),
        ("We are looking to speak to candidates who are based in India", False),
        ("Remote location for candidates to be based in the Germany region only", False),
        ("We can only consider candidates residing in the US.", False),
        ("Candidates based in the US only.", False),
        ("Only residents of the United States can apply.", False),
        ("This position is restricted to candidates located in the United States.", False),
        ("We are only able to hire in the United States.", False),
        ("We are only able to hire in the United States and Canada.", True),
        # A region that does not hold the asked country is a limit too.
        ("You must be based in Europe.", False),
        ("You must be based in the EU.", False),
        ("You must be based in North America.", True),
        ("You must be in or near Atlanta", False),
        # Pay, moving help and wishes are not limits.
        ("For candidates located in the US: $125,000-205,000 USD", True),
        ("For candidates based in the United States, the pay range for this position is expected to be wide", True),
        ("The pay range is for candidates based in the US only.", True),
        ("Relocation assistance is available for candidates currently based in the U.S.", True),
        ("The range provided applies to candidates located in the United Kingdom", True),
        ("We prefer candidates based in GMT to GMT+3 or UK", True),
        ("We are prioritizing candidates located in the U.S.", True),
        ("Ideally, we are looking for candidates based in the US", True),
        ("This role is open to candidates based in North America and Europe", True),
        # A time zone, a meeting and a duty are not a place to live.
        ("You must be on call for US customers.", True),
        ("You must be in a timezone that overlaps with US Eastern time.", True),
        ("You must be present in US team meetings.", True),
        ("We are looking for someone in Poland, Sweden, or Eastern US time zones", True),
        ("You must be on call for US customers, and you must be authorized to work in the US.", False),
        ("", True),
    ],
)
def test_the_text_about_who_can_apply_beats_the_label(text, ok):
    got = rules.place_ok(job(location="Remote - Canada", workplace="remote", text=text), "CA", "remote")
    assert got[0] is ok
    assert got[1].startswith(rules.ASK_FIRST) is not ok


def test_home_based_is_remote():
    assert rules.place_ok(job(location="Home based - Worldwide"), "CA", "remote")[0]


def test_a_range_is_written_the_same_way_everywhere():
    est = {"label": "estimate", "low": 0.005, "high": 0.125}
    assert rules.range_text(est) in rules.verdict_text("AI engineer", est, {"country": "CA", "place": "remote", "weeks": 26})


# ---------- mistake 2: pay was read only from the text ----------


def test_pay_reads_the_board_field_and_the_text_and_keeps_currency_and_region():
    row = job(
        pay_tiers=[{"region": "Canada", "currency": "CAD", "min": 150000, "max": 190000}, {"region": "San Francisco", "currency": "USD", "min": 210000, "max": 260000}],
        text="In the UK the range is £90,000 - £120,000.",
    )
    ranges = rules.pay_ranges(row)
    assert {(r["currency"], r["low"], r["high"], r["from"]) for r in ranges} == {("CAD", 150000, 190000, "board"), ("USD", 210000, 260000, "board"), ("GBP", 90000, 120000, "text")}
    here = rules.pay_here(ranges, "CA")
    assert here and (here["currency"], here["low"]) == ("CAD", 150000)


@pytest.mark.parametrize(
    "text",
    [
        "Salary range (US): USD 200,000 - 240,000. Salary range (Canada): CAD 150,000 - 190,000.",
        "Salary range (Canada): CAD 150,000 - 190,000. Salary range (US): USD 200,000 - 240,000.",
        "USD 200,000 - 240,000 in the US; CAD 150,000 - 190,000 in Canada",
        "US: $200,000 - $240,000 USD, Canada: $150,000 - $190,000 CAD",
        "USD 200,000 - 240,000. Canada: CAD 150,000 - 190,000",
        "USD 200,000 - 240,000 in the US and CAD 150,000 - 190,000 in Canada",
        "Based in Toronto. Our head office is in San Francisco. Pay: CAD 150,000 - 190,000.",
        # The label stands on the line above the range.
        "Pay for people in the US:\n$200,000 - $240,000 USD\nPay for people in Canada:\n$150,000 - $190,000 CAD\nTotal rewards\nWe offer more.",
        # Other ways to write one range.
        "US roles: between $200,000 USD and $240,000 USD. Canada roles: between $150,000 CAD and $190,000 CAD.",
        "Canada: a minimum yearly salary of $150,000 CAD, a midpoint of $170,000, and a maximum salary of $190,000 CAD.",
        # A "$" beside one country is that country's dollar.
        "Canada pay range: $150,000 - $190,000 per year",
        "Yearly base pay (excluding equity and bonus): $150,000 - $190,000 CAD",
    ],
)
def test_two_ranges_on_one_line_keep_their_own_region(text):
    here = rules.pay_here(rules.pay_ranges(job(text=text)), "CA")
    assert here and (here["currency"], here["low"], here["high"]) == ("CAD", 150000, 190000)


def test_pay_for_another_region_is_never_used():
    row = job(pay_tiers=[{"region": "San Francisco, US", "currency": "USD", "min": 210000, "max": 260000}])
    assert rules.pay_here(rules.pay_ranges(row), "CA") is None


def test_a_bare_dollar_sign_names_no_currency_and_total_pay_stays_apart_from_base():
    assert rules.pay_ranges(job(text="Pay: $150,000 - $190,000"))[0]["currency"] == ""
    total = rules.pay_ranges(job(text="On-target earnings: CA$200,000 - CA$240,000 OTE"))
    assert total[0]["basis"] == "total"
    assert rules.pay_here(total, "CA", "base") is None


def test_numbers_that_are_not_pay_are_not_read_as_pay():
    assert rules.pay_ranges(job(text="We serve 50,000 - 90,000 users in 2024-2026 and raised $20 - $30 million.")) == []
    assert rules.pay_ranges(job(text="New hire equity: $16,000 - $24,000 USD")) == []
    assert rules.pay_ranges(job(text="A budget of $15,000 USD and $20,000 USD for travel")) == []
    assert rules.pay_ranges(job(text="We serve 10,000 to 20,000 customers in CAD markets")) == []
    assert rules.pay_ranges(job(text="A team of 10,000 to 20,000 happy people, paid in USD")) == []
    assert rules.pay_ranges(job(text="Yearly pay in CAD: 150,000 to 190,000. People like it here.")), "the next sentence counts nothing"


@pytest.mark.parametrize("text", ["7" * 200_000, "7," * 100_000, "777," * 50_000, "7" + " " * 200_000, "$7 " * 60_000], ids=["digits", "commas", "groups", "spaces", "amounts"])
def test_a_very_long_line_is_read_fast(text):
    """The time grows with the length, not with its square. A limit in seconds fails on a slow machine."""

    def seconds(line: str) -> float:
        start = time.process_time()
        rules.pay_ranges(job(text=line))
        return time.process_time() - start

    short = max(seconds(text[: len(text) // 8]), 0.05)
    assert seconds(text) < 24 * short, "8 times the text takes about 8 times the time; its square is 64 times"


def test_pay_converts_through_one_rates_table():
    assert rules.convert(150, "CAD", "USD", {"CAD": 1.5, "USD": 1.2, "EUR": 1.0}) == pytest.approx(120)
    assert rules.convert(150, "CAD", "XXX", {"CAD": 1.5}) is None


# ---------- mistake 3: "Master's or PhD" was read as a PhD ----------


@pytest.mark.parametrize(
    ("text", "level"),
    [
        ("Master's or PhD in Computer Science", 3),
        ("PhD / master in AI", 3),
        ("Bachelor's, Master's or PhD in a quantitative field", 2),
        ("PhD in Computer Science required", 4),
        ("A PhD is highly recommended", 0),
        ("Bachelor's degree or equivalent experience", 0),
        ("Nice to have:\n- PhD in Machine Learning", 0),
        ("Requirements\n- 5 years of Python\nPreferred Qualifications\n- Master's or PhD in Statistics", 0),
        ("Requirements\n- 5 years of Python\nWhat would make you stand out\n- Master's degree in Statistics", 0),
        ("Nice to have:\n- Rust\nRequirements:\n- Master's degree in Statistics", 3),
        ("Bachelor's degree required, PhD preferred", 2),
        ("You will master our data plan and work with the scrum master", 0),
        # The full stop of an abbreviation does not end the sentence.
        ("Ph.D. in Computer Science preferred", 0),
        ("M.Sc. or Ph.D. preferred", 0),
        ("B.Sc. or equivalent experience", 0),
        ("Requires a B.S. A PhD is a plus.", 2),
        ("Ph.D. in Physics required. Dental plan.", 4),
        ("M.S. in Computer Science required", 3),
        ("B.S. in Computer Science required", 2),
        # A soft word inside a requirement does not start a "nice to have" part.
        ("5 years of Python (Go preferred)\nPhD in Computer Science", 4),
        ("Preferred Experience and Skills\n- PhD in Statistics", 0),
        # People with a degree are not a requirement.
        ("We are a team of PhD researchers", 0),
        ("We help high school students\nMaster's degree required", 3),
        ("PhD. in CS preferred", 0),
        ("BSc. or equivalent experience", 0),
        ("Ph.D. researchers", 0),
        ("Read https://example.com/your-phd-in-practice, then apply", 0),
        # These lines start the optional part.
        *(
            (f"{h}\n- PhD in Statistics", 0)
            for h in (
                "Preferred Technical and Professional Experience",
                "Additional Preferred Qualifications",
                "Preferred Skills & Abilities",
                "Nice to have, but not required",
                "What sets you apart:",
                "Desired",
                "An ideal candidate also has:",
            )
        ),
        # These lines end it.
        *((f"Nice to have\n- Rust\n{h}\n- Master's degree in Statistics", 3) for h in ("Education", "Required skills", "Required Experience", "What we're looking for", "Skills")),
        # "Required" in the line itself beats a soft heading, and a wish about the subject is not one about the degree.
        ("Desirable skills:\n- Bachelor's degree required, with a technical background preferred", 2),
        ("Bachelor's degree, preferably in engineering", 2),
        ("BS or MS in Computer Science or equivalent technical field", 2),
        ("Bachelor's degree or foreign equivalent in Statistics", 2),
        # Another way in, beside the degree.
        ("Bachelor's degree in Statistics, or a related field; or equivalent experience", 0),
        ("5 years of experience, or a PhD", 0),
        ("8 years of experience with a Bachelor's degree; or 6 years with a Master's degree; or equivalent experience", 0),
        ("A relevant PhD can count for up to 2 years of experience", 0),
        ("Undergraduate degree or a strong story about your alternative path", 0),
        ("7 years of experience in analytics or growth, with a degree in Statistics", 2),
        ("A strong record in high school and university", 0),
        ("You write audit files (POA&Ms, control lists)", 0),
        ("J.D. and an active license", 3),
        # "MS" is a master's only beside a degree word.
        ("We hire in these states: MN, MS, MO, MT", 0),
        ("Experience with MX, MS, and MR devices", 0),
        ("You know MS, SQL and Python", 0),
        ("Office tools (Word, MS)", 0),
        ("Scrum Master or similar certification", 0),
        ("MS, PhD in Statistics", 3),
        ("MS/PhD in Statistics", 3),
        ("BS, MS, or PhD in Statistics", 2),
        ("MS in Statistics", 3),
        # Wishes, and help with a degree.
        *(
            (f"{h}\n- Master's degree in Statistics", 0)
            for h in (
                "While it's not required, it's an added plus if you also have:",
                "Ideally you'd have:",
                "Strong candidates may also have:",
                "What we'd love to see:",
            )
        ),
        ("Benefits:\n- Support for a master's degree", 0),
        ("Benefits:\n- Master's degree in Statistics", 3),  # some boards put every line under one heading
        ("Desirable skills:\n- You know our tools and the main parts of the field (and want to learn more):\n- Master's degree in Statistics", 0),
        ("BA/BS in Statistics, or a related degree, MS a strong plus", 2),
        ("A master's degree is a strong plus", 0),
        ("PhD in Statistics is a big plus", 0),
        ("We don't require a bachelor's degree.", 0),
        ("You don't need a college degree to apply.", 0),
        ("Tuition reimbursement for a bachelor's or master's degree", 0),
        ("Rust is a plus\nMaster's degree in Statistics", 3),
        ("A bachelor's degree plus 5 years of experience", 2),
        # One line can deny one degree and ask for another.
        ("No PhD required, but a bachelor's degree is required.", 2),
        ("We don't require a PhD, but you need a bachelor's degree", 2),
    ],
)
def test_education_is_the_lowest_level_that_is_really_required(text, level):
    assert rules.LEVELS[rules.education(text)["level"]] == rules.LEVELS[level]


def test_the_education_quote_holds_the_degree_in_a_one_line_posting():
    assert "PhD" in rules.education("word " * 400 + "PhD in Physics required")["quote"]


def test_the_education_quote_shows_the_heading_that_made_it_optional():
    assert rules.education("Preferred Skills & Abilities\n- PhD in Statistics")["quote"] == "Preferred Skills & Abilities: PhD in Statistics"


def test_the_education_quote_shows_the_whole_line():
    line = "Ph.D. in Computer Science preferred, or 5 years of experience"
    assert rules.education(line)["quote"] == line


# ---------- mistake 4: Hacker News matches were counted as openings ----------


def post(text, company="Example Co", month="2026-12"):
    return {"month": month, "url": "https://example.com/1", "company": company, "title": "", "text": text}


def test_a_hiring_post_is_read_with_its_place():
    row = rules.hn_row(post("Example Co | AI Engineer | Remote (Canada) | Full-time\nWe build tools."), AI)
    assert row and rules.place_ok(row, "CA", "remote")[0]


@pytest.mark.parametrize(
    "text",
    [
        "SEEKING WORK | Remote\nI am an AI engineer.\nWilling to relocate: no\nResume: https://example.com",
        "Example Co | Account Executive | Remote (Canada)\nYou sell our platform to AI engineers.",
        "Example Co | Product Designer | Remote (Canada)\nYou work closely with our AI engineers.",
    ],
    ids=["job-seeker", "customers", "colleagues"],
)
def test_a_post_that_only_mentions_the_profession_is_not_an_opening(text):
    assert rules.hn_row(post(text), AI) is None


@pytest.mark.parametrize("place", ["San Francisco | ONSITE", "Remote (US only)", "Berlin | REMOTE (EU)"])
def test_a_post_for_another_place_is_not_an_opening_here(place):
    row = rules.hn_row(post(f"Example Co | AI Engineer | {place} | Full-time"), AI)
    assert row and not rules.place_ok(row, "CA", "remote")[0]


# ---------- mistake 5: "eval" matched inside "Retrieval" ----------


def test_a_keyword_never_matches_inside_another_word():
    assert not rules.phrases_re(["eval"]).search("Retrieval Engineer")
    assert rules.phrases_re(["eval"]).search("LLM evals engineer")
    assert not rules.title_matches("Email Engineer", ["ai", "ml engineer"])


@pytest.mark.parametrize("title", ["AI Engineer Intern", "Recruiter, AI Engineers", "AI Engineer Sales Lead"])
def test_a_title_for_another_job_does_not_match(title):
    assert not rules.title_matches(title, AI)


# ---------- mistake 6: the likelihood named a condition that no input modelled ----------

INPUTS = {
    "country": "CA",
    "place": "remote",
    "hours_week": 6,
    "weeks": 26,
    "hours_application": 2,
    "jobs_low": 10,
    "jobs_high": 40,
    "offer_rate_low": 0.01,
    "offer_rate_high": 0.04,
    "switch_low": 0.5,
    "switch_high": 1.0,
}


def test_the_verdict_names_a_condition_only_when_an_input_models_it():
    bare = rules.verdict_text("AI engineer", rules.estimate(INPUTS), INPUTS)
    assert bare.startswith("Estimate: ")
    assert "pay" not in bare
    assert "education" not in bare
    assert "accept the education you have now" in rules.verdict_text("AI engineer", rules.estimate(INPUTS), {**INPUTS, "education": "bachelor"})
    full = {**INPUTS, "pay_floor": 1, "education": "bachelor"}
    assert "floor" in rules.verdict_text("AI engineer", rules.estimate(full), full)
    assert rules.unmodelled("a remote job that pays above the floor", INPUTS) == ["pay"]


def test_the_range_is_arithmetic_and_falls_when_there_are_fewer_jobs_than_applications():
    est = rules.estimate(INPUTS)
    assert (est["planned"], est["n_low"], est["n_high"], est["limited_by_jobs"]) == (78, 10, 40, True)
    assert est["low"] == pytest.approx(1 - (1 - 0.005) ** 10, abs=0.001)
    assert est["high"] == pytest.approx(1 - (1 - 0.04) ** 40, abs=0.001)
    assert rules.estimate({**INPUTS, "jobs_low": 500, "jobs_high": 900})["low"] > est["low"]


def test_the_stop_line_is_the_number_of_silent_applications():
    assert rules.stop_line(0.05, 0.15) == 22
    assert rules.stop_line(0, 0) is None


# ---------- mistake 7: a count was shown with no saved check ----------


def rows(n):
    return [{"id": f"r{i:03}"} for i in range(n)]


def test_a_sample_is_seeded_and_has_at_most_30_rows():
    a = rules.sample(rows(200), "openings", "seed")
    assert len(a) == rules.SAMPLE_SIZE == 30
    assert a == rules.sample(list(reversed(rows(200))), "openings", "seed")
    assert a != rules.sample(rows(200), "openings", "other")


def test_a_count_with_an_unfinished_sample_is_not_checked_and_has_no_value():
    picked = rules.sample(rows(200), "openings", "seed")
    for r in picked[:29]:
        r["label"] = "right"
    c = rules.checked(200, picked)
    assert (c["status"], c["value"]) == ("not checked", None)
    assert rules.count_text(c).startswith("not checked")


def test_a_finished_sample_corrects_the_count():
    picked = rules.sample(rows(200), "openings", "seed")
    for i, r in enumerate(picked):
        r["label"] = "wrong" if i < 3 else "right"
    c = rules.checked(200, picked)
    assert (c["status"], c["value"]) == ("checked", 180)
    assert c["low"] < 180 < c["high"] <= 200


@pytest.mark.parametrize(("wrong", "status"), [(5, "checked"), (6, "too many wrong")])
def test_six_wrong_rows_of_30_stop_the_count(wrong, status):
    picked = [{**r, "label": "wrong" if i < wrong else "right"} for i, r in enumerate(rules.sample(rows(200), "openings", "seed"))]
    c = rules.checked(200, picked)
    assert c["status"] == status
    assert (c["value"] is None) == (status != "checked")
    if status != "checked":
        assert rules.count_text(c) == "not shown (6 of 30 sample rows wrong)"


def test_a_small_set_that_was_fully_read_gives_an_exact_count():
    picked = [{**r, "label": "right" if i else "wrong"} for i, r in enumerate(rules.sample(rows(5), "openings", "s"))]
    c = rules.checked(5, picked)
    assert (c["value"], c["low"], c["high"]) == (4, 4, 4)


# ---------- a middle pay that rests on one employer, and one job under two titles ----------


@pytest.mark.parametrize(
    ("middles", "note"),
    [
        ([], ""),
        ([("One", 100.0), ("One", 120.0)], "one employer only: One"),
        ([("One", 95.0), ("Two", 95.0), ("Big", 105.0), ("Big", 105.0)], "without Big: 95, -5.0%"),
        ([("One", 96.0), ("Two", 100.0), ("Three", 104.0)], ""),
    ],
)
def test_the_note_names_the_employer_that_moves_the_middle_by_five_percent(middles, note):
    assert rules.leans_on(middles) == note


def test_the_place_in_a_title_does_not_make_a_second_job():
    same = {rules.title_key(t) for t in ("AI Engineer", "AI Engineer (Canada)", "AI Engineer - New York, NY", "Remote AI engineer, Toronto")}
    assert same == {"ai engineer"}
    assert rules.title_key("Senior AI Engineer") != rules.title_key("AI Engineer")
    assert rules.title_key("C++ AI Engineer") != rules.title_key("C AI Engineer")
