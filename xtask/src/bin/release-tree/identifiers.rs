//! S22 identifies and counts machine and account references in the selected tree.
use super::{allow_rules, Finding, Tree, ALLOW, BAD_ALLOW};
use fancy_regex::{Regex, RegexBuilder};
use ruff_python_ast::{
    visitor::{walk_expr, Visitor},
    Expr,
};
use ruff_text_size::Ranged;
use sha2::{Digest, Sha256};
use std::{collections::BTreeSet, net::Ipv6Addr, sync::LazyLock};

const HOST_END: &str = concat!(r"(?:loc", "al|lan|inter", r"nal|ts\.net|home\.arpa)");
const LABEL_FIRST: &[&str] = &[
    "ai", "app", "co", "com", "dev", "io", "me", "net", "org", "uk",
];
const FILE_LAST: &[&str] = &[
    "bak", "cfg", "cjs", "conf", "css", "env", "err", "example", "html", "ini", "js", "json",
    "jsx", "lock", "log", "md", "mjs", "out", "py", "rs", "sample", "sh", "template", "toml", "ts",
    "tsx", "txt", "xml", "yaml", "yml",
];
const DOMAIN_LAST: &[&str] = &["com", "dev", "io", "net", "org"];
const HOST_CODE: &[&str] = &[
    "cls",
    "config",
    "env",
    "self",
    "settings",
    "storage",
    "this",
    "threading",
];
const CODE_FIRST: &[&str] = &[
    "api",
    "args",
    "cfg",
    "config",
    "console",
    "crate",
    "docs",
    "document",
    "env",
    "json",
    "os",
    "path",
    "process",
    "pytest",
    "re",
    "self",
    "settings",
    "shutil",
    "std",
    "subprocess",
    "super",
    "sys",
    "this",
    "window",
    "www",
];
const SAFE_UUIDS: &[&str] = &[
    concat!("123e4567-e89b-12d3-", "a456-426614174000"),
    concat!("123e4567-e89b-12d3-", "a456-426655440000"),
];
const PATTERNS: &[(&str, &str)] = &[
    (
        "host",
        r#"(?i)(?<![A-Za-z0-9])[A-Za-z0-9][A-Za-z0-9-]*(?:\.[A-Za-z0-9-]+)*\.@HOST_END@(?![A-Za-z0-9]|_\w*\(|\.(?:bak|cfg|cjs|conf|css|env|err|example|html|ini|js|json|jsx|lock|log|md|mjs|out|py|rs|sample|sh|template|toml|ts|tsx|txt|xml|yaml|yml)(?![A-Za-z0-9]))"#,
    ),
    (
        "ip",
        r#"(?<![\d.])0*(?:10\.\d{1,3}|192\.0*168|169\.0*254|172\.0*(?:1[6-9]|2\d|3[01])|100\.0*(?:6[4-9]|[7-9]\d|1[01]\d|12[0-7]))\.\d{1,3}\.\d{1,3}(?!\d|\.\d)"#,
    ),
    (
        "ip6",
        r#"(?<![\w.])(?<!::)(?:[0-9A-Fa-f]{1,4})?(?::[0-9A-Fa-f]{0,4}){2,7}(?:(?<=:)\d{1,3}(?:\.\d{1,3}){3}|(?:\.\d{1,3}){3})?(?![0-9A-Za-z:]|\.\w)"#,
    ),
    (
        "mac",
        r#"(?<![0-9A-Fa-f-])(?<!\b[0-9A-Fa-f]{2}[:-])[0-9A-Fa-f]{2}(?P<sep>[:-])[0-9A-Fa-f]{2}(?:(?P=sep)[0-9A-Fa-f]{2}){4}(?![0-9A-Fa-f:-])|(?<![0-9A-Fa-f.-])(?<![0-9A-Fa-f]:)(?<!::)(?:[0-9A-Fa-f]{1,2}:){5}[0-9A-Fa-f]{1,2}(?![0-9A-Fa-f:-])|(?<![\w.])[0-9A-Fa-f]{4}\.[0-9A-Fa-f]{4}\.[0-9A-Fa-f]{4}(?!\w|\.\w)|(?<![A-Za-z])(?i:mac|ether|ethernet|hwaddr|hw[ _-]addr|bssid|lladdr)[A-Za-z_ -]{0,12}(?: ?\([^)\n]{0,16}\))?[\"'=:\s]{1,4}[\"']?(?P<t>[0-9A-Fa-f]{12}|\d{4}\.\d{4}\.\d{4})(?![0-9A-Fa-f])"#,
    ),
    (
        "uuid",
        r#"(?<![0-9A-Fa-f-])[0-9A-Fa-f]{8}-[0-9A-Fa-f]{4}-[0-9A-Fa-f]{4}-[0-9A-Fa-f]{4}-[0-9A-Fa-f]{12}(?![0-9A-Fa-f-])"#,
    ),
    (
        "label",
        r#"(?<![\w.-])(?:com|org|net|io|dev|me|app|co|ai|uk)\.[A-Za-z0-9_-]+\.[A-Za-z0-9_-]+(?:\.[A-Za-z0-9_-]+)*(?![\w-])"#,
    ),
    (
        "id",
        r#"(?i)(?:project|dashboard|account|workspace|tenant|organi[sz]ation|org|property)(?:[ _-]?id)?[\"'=:/# ]{1,4}\d{5,}"#,
    ),
    (
        "key",
        r#"\bph[cx]_[A-Za-z0-9]{16,}|\bG-[A-Z0-9]{8,}\b|\bUA-\d{4,}-\d+\b"#,
    ),
    (
        "phone",
        r#"(?<![\w.+-])(?:\+\d{1,3}[ .-]?)?(?:\(\d{3}\) ?|\d{3}[.-])\d{3}[.-]\d{4}(?![\w-])|(?<![\w.+-])\+\d{1,3}[ .-]?\(?\d{3}\)?[ .-]?\d{3}[ .-]?\d{4}(?!\w)"#,
    ),
    ("notion", r#"notion\.(?:so|site)/[^\s)\"'>]*[0-9a-f]{32}"#),
    (
        "gdoc",
        r#"(?:docs|drive)\.google\.com/[^\s)\"'>]*/d/[A-Za-z0-9_-]{25,}"#,
    ),
];
const LAUNCHD_LINE: &str =
    r#"(?i)launchctl|launchd|launchagent|launchdaemon|\.plist|bundle[ _-]?id|<key>Label</key>"#;
const LAUNCHD_LABEL: &str = r#"(?<![\w.-])[a-z][a-z0-9-]*(?:\.[A-Za-z0-9_-]+){2,}(?![\w-])"#;

static RULES: LazyLock<Vec<(&str, Regex)>> = LazyLock::new(|| {
    PATTERNS
        .iter()
        .map(|(name, source)| {
            (
                *name,
                RegexBuilder::new(&source.replace("@HOST_END@", HOST_END))
                    .backtrack_limit(512_000_000)
                    .build()
                    .expect("fixed identifier rule"),
            )
        })
        .collect()
});
static HOST: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(&format!(r"(?i)^(.*)\.{HOST_END}$")).expect("fixed hostname rule"));
static LAUNCH_CONTEXT: LazyLock<Regex> = LazyLock::new(|| Regex::new(LAUNCHD_LINE).unwrap());
static LAUNCH_NAME: LazyLock<Regex> = LazyLock::new(|| Regex::new(LAUNCHD_LABEL).unwrap());
static HOST_SUFFIX: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"^_\w*").unwrap());
static FLOAT_NAME: LazyLock<regex::Regex> =
    LazyLock::new(|| regex::Regex::new(r"^f(?:32|64)::[a-f]+$").unwrap());
static PHONE_EXAMPLE: LazyLock<regex::Regex> =
    LazyLock::new(|| regex::Regex::new(r"555[ .-]?01[0-9]{2}$").unwrap());

fn safe_ip6(text: &str) -> bool {
    let Ok(addr) = text.parse::<Ipv6Addr>() else {
        return true;
    };
    if let Some(ip) = addr.to_ipv4_mapped() {
        return matches!(
            ip.octets(),
            [127, ..] | [192, 0, 2, _] | [198, 51, 100, _] | [203, 0, 113, _] | [0, 0, 0, 0]
        );
    }
    let [a, b, ..] = addr.segments();
    addr.is_loopback()
        || addr.is_unspecified()
        || (a == 0x2001 && b == 0x0db8)
        || (a == 0x3fff && b < 0x1000)
        || !text.bytes().any(|b| b.is_ascii_digit())
        || FLOAT_NAME.is_match(text)
}

fn safe_mac(text: &str, context: bool) -> bool {
    let groups: Vec<_> = text.split([':', '-']).collect();
    let digits = if groups.len() == 6 {
        groups
            .iter()
            .map(|g| format!("{g:0>2}"))
            .collect::<String>()
    } else {
        text.replace('.', "")
    };
    let pairs: Vec<_> = digits.as_bytes().chunks(2).collect();
    let digits_only = digits.bytes().all(|b| b.is_ascii_digit());
    pairs.iter().all(|p| *p == pairs[0])
        || digits.starts_with("00005e0053")
        || (groups.len() == 6 && groups.iter().any(|g| g.len() == 1) && digits_only)
        || (text.contains('.')
            && !context
            && (digits_only || digits.bytes().all(|b| b.is_ascii_alphabetic())))
}

fn safe(rule: &str, found: &str, context: bool) -> Result<bool, fancy_regex::Error> {
    let text = found.to_ascii_lowercase();
    Ok(match rule {
        "host" => HOST.captures(&text)?.is_some_and(|m| {
            let before = m[1].rsplit('.').next().unwrap_or_default();
            before == "example" || HOST_CODE.contains(&before)
        }),
        "ip6" => safe_ip6(&text),
        "mac" => safe_mac(&text, context),
        "uuid" => {
            SAFE_UUIDS.contains(&text.as_str())
                || text
                    .bytes()
                    .filter(|&b| b != b'-')
                    .collect::<BTreeSet<_>>()
                    .len()
                    <= 2
                || text
                    .split('-')
                    .all(|s| s.bytes().all(|b| b == s.as_bytes()[0]))
        }
        "label" => {
            let mut parts: Vec<_> = text.trim_end_matches(".plist").split('.').collect();
            let first = parts[0];
            let last = parts[parts.len() - 1];
            let cleared = parts.contains(&"example")
                || (!LABEL_FIRST.contains(&first)
                    && (!context || CODE_FIRST.contains(&first) || DOMAIN_LAST.contains(&last)));
            if FILE_LAST.contains(&last) {
                parts.pop();
            }
            cleared || parts.len() < 3
        }
        "phone" => PHONE_EXAMPLE.is_match(&text),
        _ => false,
    })
}

#[derive(Default)]
struct AttributeEnds(BTreeSet<usize>);
impl<'a> Visitor<'a> for AttributeEnds {
    fn visit_expr(&mut self, expr: &'a Expr) {
        if let Expr::Attribute(attr) = expr {
            self.0.insert(attr.range().end().to_usize());
        }
        walk_expr(self, expr);
    }
}

fn python_attribute_ends(data: &[u8]) -> AttributeEnds {
    let mut ends = AttributeEnds::default();
    if let Some(parsed) = std::str::from_utf8(data)
        .ok()
        .and_then(|s| ruff_python_parser::parse_module(s).ok())
    {
        for stmt in &parsed.syntax().body {
            ends.visit_stmt(stmt);
        }
    }
    ends
}

fn identifiers(
    data: &[u8],
    python: bool,
    mut found: impl FnMut(usize, &[u8]),
) -> Result<(), &'static str> {
    // Byte patterns see non-ASCII bytes as non-word characters. Keep their offsets.
    let ascii;
    let text = if data.is_ascii() {
        std::str::from_utf8(data).unwrap()
    } else {
        ascii = data
            .iter()
            .map(|b| if b.is_ascii() { char::from(*b) } else { '\x7f' })
            .collect::<String>();
        &ascii
    };
    let mut attributes = None;
    for (index, (rule, pattern)) in RULES.iter().enumerate() {
        let mut scan = |line: &str, start: usize| -> Result<(), &'static str> {
            for hit in pattern.captures_iter(line) {
                let hit = hit.map_err(|_| *rule)?;
                let inner = hit.name("t");
                let matched = inner.or_else(|| hit.get(0)).unwrap();
                let end = start + matched.end();
                if python
                    && *rule == "host"
                    && HOST_SUFFIX.find(&text[end..]).is_some_and(|suffix| {
                        attributes
                            .get_or_insert_with(|| python_attribute_ends(data))
                            .0
                            .contains(&(end + suffix.end()))
                    })
                {
                    continue;
                }
                if !safe(rule, matched.as_str(), inner.is_some()).map_err(|_| *rule)? {
                    found(index, &data[start + matched.start()..end]);
                }
            }
            Ok(())
        };
        // Only a MAC prefix can contain a newline. Bound the other rules to
        // one line so a large file cannot spend their whole search budget.
        if *rule == "mac" {
            scan(text, 0)?;
        } else {
            let mut start = 0;
            for line in text.split_inclusive('\n') {
                scan(line, start)?;
                start += line.len();
            }
        }
    }
    let label = RULES.iter().position(|(rule, _)| *rule == "label").unwrap();
    let known = &RULES[label].1;
    let mut start = 0;
    for line in text.split_inclusive('\n') {
        if LAUNCH_CONTEXT.is_match(line).map_err(|_| "label")? {
            for hit in LAUNCH_NAME.find_iter(line) {
                let hit = hit.map_err(|_| "label")?;
                let covered = known
                    .find(hit.as_str())
                    .map_err(|_| "label")?
                    .is_some_and(|m| m.start() == 0 && m.end() == hit.as_str().len());
                if !covered && !safe("label", hit.as_str(), true).map_err(|_| "label")? {
                    found(label, &data[start + hit.start()..start + hit.end()]);
                }
            }
        }
        start += line.len();
    }
    Ok(())
}

pub(super) fn check(tree: &Tree) -> Finding {
    let Some(rules) = allow_rules(tree, "S22") else {
        return ("error", 0, BAD_ALLOW.into());
    };
    let mut keys = BTreeSet::new();
    for (path, rest) in rules {
        let Some((value, _)) = rest
            .split_once(char::is_whitespace)
            .filter(|(value, reason)| value.contains(':') && !reason.trim().is_empty())
        else {
            return (
                "error",
                0,
                "an allow line has no file, no `<rule>:<text>` or no reason".into(),
            );
        };
        keys.insert((path.to_owned(), value.to_owned()));
    }
    let mut used = BTreeSet::new();
    let mut tally = [0; PATTERNS.len()];
    for (path, file) in &tree.files {
        let scan = |index: usize, matched: &[u8]| {
            let rule = PATTERNS[index].0;
            let literal = format!("{rule}:{}", String::from_utf8_lossy(matched));
            let hash = format!("{rule}:sha256:{:x}", Sha256::digest(matched));
            let mut covered = false;
            for word in [&literal, &hash] {
                if let Some(key) = keys.get(&(path.clone(), word.clone())) {
                    used.insert(key.clone());
                    covered = true;
                }
            }
            tally[index] += usize::from(!covered);
        };
        let mut scan = scan;
        let sanitized;
        let data = if path == ALLOW {
            sanitized = file
                .bytes
                .split(|b| *b == b'\n')
                .map(|line| {
                    line.split(|b| *b == b' ')
                        .enumerate()
                        .filter_map(|(n, word)| {
                            (n != 2 || !line.starts_with(b"S22 ")).then_some(word)
                        })
                        .collect::<Vec<_>>()
                        .join(&b' ')
                })
                .collect::<Vec<_>>()
                .join(&b'\n');
            &sanitized
        } else {
            &file.bytes
        };
        let result = identifiers(path.as_bytes(), false, &mut scan).and_then(|()| {
            if data.contains(&0) {
                Ok(())
            } else {
                identifiers(data, path.ends_with(".py"), &mut scan)
            }
        });
        if let Err(rule) = result {
            return (
                "error",
                0,
                format!("an identifier rule could not read its input: {rule}"),
            );
        }
    }
    if keys.len() != used.len() {
        return (
            "error",
            keys.len() - used.len(),
            "an allow line matches nothing in its file".into(),
        );
    }
    let hits = tally.iter().sum();
    let note = PATTERNS
        .iter()
        .zip(tally)
        .map(|((name, _), n)| format!("{name}={n}"))
        .collect::<Vec<_>>()
        .join(" ");
    (
        if hits == 0 { "pass" } else { "fail" },
        hits,
        format!("{note} allowed={}", keys.len()),
    )
}
