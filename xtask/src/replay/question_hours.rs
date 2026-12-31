//! The work-session case saves one question. Both rust-15 comparisons
//! use the wording recorded before the question windows (#3160).
pub(crate) fn recorded(text: &str) -> String {
    text.replacen(
        "the main session asks it at 09:00 or 16:00 (careerbrew day question due)",
        "the main session asks it in the one batched ask (careerbrew day question recheck)",
        1,
    )
}
