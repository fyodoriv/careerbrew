//! `config/direct-cuts.csv`: a new direct cut cannot slip in (#2924).
//! A direct cut can leave part of a private term, so a new one needs
//! `careerbrew_policy::outputs::cut` or a row here that says why not.
//! It counts `.chars().take(` and `.truncate(`; a search cannot tell a list
//! from a text, so a list cut needs a row too.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

/// The direct cuts of one source text, also when rustfmt splits the chain.
fn cuts(source: &str) -> usize {
    let joined: String = source.chars().filter(|c| !c.is_whitespace()).collect();
    let count = |needle| joined.matches(needle).count();
    // `OpenOptions::truncate` takes a flag and cuts no text.
    count("chars().take(") + count(".truncate(")
        - count(".truncate(true)")
        - count(".truncate(false)")
}

#[test]
fn no_source_file_gains_a_direct_cut() {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("repo root");
    let table = fs::read_to_string(repo.join("config/direct-cuts.csv")).expect("direct-cuts.csv");
    let allowed: BTreeMap<&str, usize> = table
        .lines()
        .skip(1)
        .map(|line| {
            let mut fields = line.splitn(3, ',');
            let file = fields.next().expect("file");
            let count = fields.next().and_then(|n| n.parse().ok()).expect(line);
            let reason = fields.next().unwrap_or_default();
            assert!(reason.split_whitespace().count() >= 5, "no reason: {file}");
            (file, count)
        })
        .collect();
    let mut grown = Vec::new();
    let pattern = repo.join("crates/*/src/**/*.rs");
    for path in glob::glob(pattern.to_str().expect("utf-8 path")).expect("pattern") {
        let path = path.expect("source path");
        let found = cuts(&fs::read_to_string(&path).expect("source"));
        let name = path.strip_prefix(repo).expect("in repo").to_string_lossy();
        let listed = allowed.get(name.as_ref()).copied().unwrap_or(0);
        if found > listed {
            grown.push(format!("{name}: {found} direct cuts, {listed} listed"));
        }
    }
    assert!(
        grown.is_empty(),
        "cut with careerbrew_policy::outputs::cut, or list the file in \
         config/direct-cuts.csv with a reason:\n{}",
        grown.join("\n")
    );
}

#[test]
fn a_split_chain_counts_as_one_cut() {
    assert_eq!(cuts("a.chars()\n    .take(3)"), 1);
    assert_eq!(cuts("text.truncate(3); options.truncate(true)"), 1);
}
