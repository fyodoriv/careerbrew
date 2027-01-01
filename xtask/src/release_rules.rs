//! Path rules shared by release-tree and the draft gate.
pub const LIST: &str = "config/public-release-exclude.txt";
pub fn covers(rule: &str, path: &str) -> bool {
    if rule.ends_with('/') {
        path.starts_with(rule)
    } else {
        path == rule
    }
}
pub fn matches(rules: &[String], path: &str) -> bool {
    rules.iter().any(|rule| covers(rule, path))
}

pub fn parse(list: &str) -> (Vec<String>, Vec<String>) {
    let (mut drop, mut keep) = (vec![], vec![]);
    for rule in list
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.starts_with('#'))
    {
        if let Some(path) = rule.strip_prefix('!') {
            keep.push(path.trim().to_string())
        } else {
            drop.push(rule.to_string())
        }
    }

    (drop, keep)
}
