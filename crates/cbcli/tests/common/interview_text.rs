//! Intentional difference (#784). Restore only the changed wording for
//! comparisons with recorded guides and web responses.
pub fn recorded(text: &str) -> String {
    let mut text = text.to_owned();
    for (now, then) in [
        (
            "Join on time. A short delay can count as a missed interview.",
            "Be on time. GitLab waits only 5 minutes before it marks a no-show.",
        ),
        (
            "Some assessments also check work style or values.",
            "Work style or values fit, in some OAs (for example Amazon's Work Style Survey).",
        ),
        (
            "How clearly you explain your decisions in writing.",
            "Clear written communication of decisions (for example GitLab's async merge request review).",
        ),
        (
            "varies (check the time limit in the brief)",
            "varies (GitLab suggests up to 60 minutes for its async review)",
        ),
        (
            "Some companies forbid AI tools. Ask the recruiter which tools you may use.",
            "Ask the recruiter if AI tools are allowed. Some companies expect them; Stripe and Amazon forbid them.",
        ),
        (
            "Ask how the match affects your offer and its timing.",
            "At Google this step can decide whether and when you get an offer.",
        ),
        (
            "Ask when to provide references.",
            "GitLab lists references as a formal stage before the offer.",
        ),
        (
            "Offers use market pay, not pay history. After 5 minutes, GitLab marks a no-show (official).",
            "Offers use market pay, not pay history (official).",
        ),
    ] {
        text = text.replace(now, then);
    }
    text
}
