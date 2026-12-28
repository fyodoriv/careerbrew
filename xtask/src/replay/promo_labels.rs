//! The one change of the promotion document after the recording (#5): each
//! evidence line now ends with its claim state. The replay and the component
//! parity test share this file.

const LABEL: &str = " [self-reported]";
/// The evidence lines of the synthetic promotion case. None has a proof.
const LABELLED: usize = 12;

/// The recorded wording of the document, whose lines end with `newline`. It
/// changes nothing unless exactly the dated evidence lines carry the label, so
/// any other label, count or place stays and fails the comparison.
pub(crate) fn recorded_wording(text: &str, newline: &str) -> String {
    let mut found = 0;
    let lines = text
        .split(newline)
        .map(|line| {
            let evidence = ["- 20", "-  ", "- not a time "]
                .iter()
                .any(|start| line.starts_with(start));
            match line.strip_suffix(LABEL) {
                Some(rest) if evidence => {
                    found += 1;
                    rest
                }
                _ => line,
            }
        })
        .collect::<Vec<_>>();
    if found == LABELLED {
        lines.join(newline)
    } else {
        text.to_owned()
    }
}

#[test]
fn only_the_labels_of_all_evidence_lines_are_taken_back() {
    let old = ["- 2026-10-22 Launch", "-  Undated", "- not a time Jobs"].repeat(4);
    let new = old
        .iter()
        .map(|line| format!("{line}{LABEL}"))
        .collect::<Vec<_>>();
    for newline in ["\n", r"\n"] {
        let (old, new) = (old.join(newline), new.join(newline));
        assert_eq!(recorded_wording(&new, newline), old);
        assert_eq!(recorded_wording(&old, newline), old);
        for changed in [
            new.replacen(LABEL, "", 1),
            new.replacen(LABEL, " [done, led]", 1),
            format!("{new}{newline}- 2026-01-01 One more{LABEL}"),
        ] {
            assert_eq!(recorded_wording(&changed, newline), changed);
        }
        // Another change stays, so the digest still differs.
        let edited = new.replacen("Launch", "Land", 1);
        assert_ne!(recorded_wording(&edited, newline), old);
        let looks = format!("{new}{newline}- Owned a feature{LABEL}");
        assert!(recorded_wording(&looks, newline).ends_with(LABEL));
    }
}
