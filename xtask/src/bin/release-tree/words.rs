//! S16 and S20. Plugin names and the owner's place live only in this run. Print counts, never a word.
use super::{guards, identity, Finding, Tree};
use careerbrew_policy::text;
use regex::Regex;
use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    path::Path,
    process::{Command, ExitCode},
};

const CLI: &str = "scripts/native.sh";
const HOME_OVERRIDDEN: &str = "the data home is overridden: run with the default home, or pass --allow-home-override when that is intended";
// Words of a plugin name that say nothing about the company.
const GENERIC: &str = "careerbrew plugin plugins corporate corp company work internal private tool tools data team test example sample";
const ZONE: &str = r"^[A-Za-z_]+(?:/[A-Za-z0-9_+-]+)+$";
const ZONE_TABLES: &str = "/usr/share/zoneinfo";
// Country code of the tz tables -> other forms that people write and that are no common word.
// Each form is written backwards here, so this file never matches its own check.
const COUNTRY_FORMS: [(&str, &[&str]); 27] = [
    (
        "US",
        &[
            "ASU",
            ".S.U",
            ".A.S.U",
            "aciremA fo setatS detinU",
            "aciremA",
        ],
    ),
    (
        "GB",
        &[
            "RBG",
            "KU",
            ".K.U",
            "modgniK detinU",
            "niatirB taerG",
            "dnalgnE",
            "dnaltocS",
            "selaW",
        ],
    ),
    ("AU", &["SUA"]),
    ("NZ", &["LZN", "aoraetoA"]),
    ("DE", &["UED", "dnalhcstueD"]),
    ("FR", &["ARF"]),
    ("ES", &["PSE"]),
    ("IT", &["ATI"]),
    ("NL", &["DLN", "dnalloH"]),
    ("JP", &["NPJ", "noppiN"]),
    ("CN", &["NHC", "CRP"]),
    ("KR", &["ROK", "aeroK htuoS", "aeroK fo cilbupeR"]),
    ("RU", &["SUR", "noitaredeF naissuR"]),
    ("UA", &["RKU"]),
    ("PL", &["LOP"]),
    ("SE", &["EWS"]),
    ("CH", &["EHC", "ziewhcS", "essiuS"]),
    ("AT", &["TUA"]),
    ("BR", &["ARB", "lisarB"]),
    ("MX", &["XEM"]),
    ("AE", &["EAU", ".E.A.U", "setarimE"]),
    ("IL", &["RSI"]),
    ("SG", &["PGS"]),
    ("TR", &["RUT"]),
    ("PT", &["TRP"]),
    ("CZ", &["EZC", "aihcezC"]),
    ("IN", &["DNI"]),
];

fn error(note: &str) -> Finding {
    ("error", 0, note.into())
}

fn found(hits: usize, note: String) -> Finding {
    (if hits == 0 { "pass" } else { "fail" }, hits, note)
}

/// The output of the checkout's own CLI. None when it is missing or fails. The caller never prints it.
fn cli(args: &[&str]) -> Option<String> {
    if !guards::executable(Path::new(CLI)) {
        return None;
    }
    let out = Command::new(CLI)
        .env_remove("CAREERBREW_NATIVE_BIN")
        .args(args)
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

fn home_kind() -> &'static str {
    if env::var_os("CAREERBREW_HOME").is_some() {
        "overridden"
    } else {
        "default"
    }
}

/// S16: files whose path or text holds an installed plugin name, or a company word of one.
fn plugins(tree: &Tree, project: &str) -> Finding {
    let Some(listed) = cli(&["plugin", "list"]) else {
        return error("the careerbrew CLI is missing or failed");
    };
    let names: Vec<&str> = text::splitlines(&listed)
        .into_iter()
        .take_while(|line| !line.starts_with("effective policy:"))
        .filter(|line| text::strip(line) != "no plugins installed")
        .filter_map(|line| text::split(line).first().copied())
        .collect();
    if names.is_empty() {
        // An empty list means something only in the owner's data folder, which holds a profile.
        if cli(&["data", "show", "profile.yaml", "--keys"]).is_none() {
            let note = "no profile in this data folder: run from the owner's checkout";
            return ("unmeasured", 0, note.into());
        }
        let home = home_kind();
        let note = format!("names=0: the owner's data folder holds no plugin; home={home}");
        return ("pass", 0, note);
    }
    if names.iter().any(|name| text::len(name) < 3) {
        return error("a plugin name is shorter than 3 characters");
    }
    let project = text::lower(project);
    let lowered: Vec<String> = names.iter().map(|name| text::lower(name)).collect();
    let words: BTreeSet<&str> = lowered
        .iter()
        .flat_map(|name| name.split(['-', '_', '.']))
        .filter(|w| text::len(w) >= 4 && *w != project && !GENERIC.split(' ').any(|g| g == *w))
        .collect();
    let terms = lowered
        .iter()
        .map(String::as_str)
        .chain(words.iter().copied())
        .map(|t| {
            let parts: Vec<_> = t.split(' ').map(regex::escape).collect();
            parts.join("[ _-]")
        })
        .collect::<Vec<_>>()
        .join("|");
    let Ok(pattern) = regex::bytes::Regex::new(&format!(
        r"(?:^|(?-u:[^a-z0-9]))(?:{terms})(?:$|(?-u:[^a-z0-9]))"
    )) else {
        // A regex error quotes the pattern, so never pass it on.
        return error("plugin names too large");
    };
    let hits = tree
        .files
        .iter()
        .filter(|(path, file)| {
            pattern.is_match(text::lower(path).as_bytes())
                || (!file.bytes.contains(&0) && pattern.is_match(&file.bytes.to_ascii_lowercase()))
        })
        .count();
    let note = format!(
        "names={} words={} home={}",
        names.len(),
        words.len(),
        home_kind()
    );
    found(hits, note)
}

struct Place {
    zone: String,
    city: String,
    country: String,
    code: String,
}

/// The zone comes from PUBLIC_READINESS_ZONE, then the `timezone` setting, then the system.
fn owner_place() -> Result<Place, &'static str> {
    let shape = Regex::new(ZONE).unwrap();
    let mut zone = env::var("PUBLIC_READINESS_ZONE").unwrap_or_default();
    if zone.is_empty() {
        let settings = cli(&["config", "show"]).unwrap_or_default();
        let columns = Regex::new(r"\s{2,}").unwrap();
        for line in text::splitlines(&settings) {
            let cells: Vec<_> = columns.split(text::strip(line)).collect();
            if cells[0] == "timezone" && cells.len() > 1 && shape.is_match(cells[1]) {
                zone = cells[1].to_owned();
            }
        }
    }
    if zone.is_empty() {
        let local = fs::canonicalize("/etc/localtime").unwrap_or_default();
        if let Some((_, name)) = local.to_string_lossy().split_once("zoneinfo/") {
            zone = name.to_owned();
        }
    }
    if !shape.is_match(&zone) {
        return Err("the time zone names no place");
    }
    let table = |name: &str| fs::read_to_string(Path::new(ZONE_TABLES).join(name));
    let (Ok(zones), Ok(names)) = (table("zone.tab"), table("iso3166.tab")) else {
        return Err("the time zone tables are missing");
    };
    let code = zones
        .lines()
        .filter(|line| !line.starts_with('#'))
        .find(|line| line.split('\t').nth(2) == Some(zone.as_str()))
        .and_then(|line| line.split('\t').next());
    let countries: BTreeMap<&str, &str> = names
        .lines()
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| {
            let mut cells = line.split('\t');
            Some((cells.next()?, cells.next()?))
        })
        .collect();
    let Some((code, country)) = code.and_then(|c| Some((c, countries.get(c)?))) else {
        return Err("the time zone tables do not name the country of the zone");
    };
    let city = zone
        .rsplit('/')
        .next()
        .unwrap_or_default()
        .replace('_', " ");
    let brackets = Regex::new(r"\s*\(.*?\)").unwrap();
    let country = text::strip(&brackets.replace_all(country, "")).to_owned();
    if text::len(&city) < 3 || text::len(&country) < 3 {
        return Err("the city or the country name is shorter than 3 characters");
    }
    let code = code.to_owned();
    Ok(Place {
        zone,
        city,
        country,
        code,
    })
}

/// A word of three letters matches in capitals only. A code of two letters matches only where the
/// text speaks of a place: after `<Word>, `, as the value of a key such as country, or in a locale tag.
fn exact_patterns(words: &[&str], codes: &[&str]) -> Option<Vec<regex::bytes::Regex>> {
    let (start, end) = (r"(?:^|[^A-Za-z0-9])", r"(?:$|[^A-Za-z0-9])");
    let upper = |word: &str| regex::escape(&word.to_ascii_uppercase());
    let words = words
        .iter()
        .map(|word| format!("(?-u){start}{}{end}", upper(word)));
    let codes = codes.iter().map(|code| {
        let c = format!("{}{end}", upper(code));
        let key = r#"(?i:country|region|location|locale|nationality|based[ _]in)[A-Za-z_ -]{0,12}["'=:\s]{1,4}"#;
        format!("(?-u)[A-Za-z]{{2,}}, {c}|{key}{c}|{start}[a-z]{{2}}[-_]{c}")
    });
    words
        .chain(codes)
        .map(|p| regex::bytes::Regex::new(&p).ok())
        .collect()
}

/// S20: files that name the owner's time zone, its city, the country, or a term the owner gave.
fn place(tree: &Tree) -> Finding {
    let source = match env::var_os("PUBLIC_READINESS_ZONE") {
        Some(zone) if !zone.is_empty() => "env",
        _ => "machine",
    };
    let place = match owner_place() {
        Ok(place) => place,
        Err(note) => return error(note),
    };
    // More words of the owner's place, for this run only. Never printed.
    let given = env::var("PUBLIC_READINESS_PLACE_TERMS").unwrap_or_default();
    let extra: Vec<&str> = given
        .split(',')
        .map(text::strip)
        .filter(|w| !w.is_empty())
        .collect();
    if extra.iter().any(|w| text::len(w) < 3) {
        return error("a place term is shorter than 3 characters");
    }
    let forms: Vec<String> = COUNTRY_FORMS
        .iter()
        .filter(|(code, _)| *code == place.code)
        .flat_map(|(_, forms)| forms.iter().map(|f| f.chars().rev().collect()))
        .collect();
    let of_length = |n: usize| {
        forms
            .iter()
            .map(String::as_str)
            .filter(move |f| text::len(f) == n)
    };
    // The owner's own terms and every long word match in any letter case. A short form keeps its case.
    let long = forms
        .iter()
        .map(String::as_str)
        .filter(|f| text::len(f) > 3);
    let terms = [&place.zone, &place.city, &place.country]
        .into_iter()
        .map(String::as_str)
        .chain(long)
        .chain(extra.iter().copied())
        .map(|t| {
            let folded = identity::fold(t);
            let parts: Vec<_> = folded.split(' ').map(regex::escape).collect();
            parts.join("[ _-]?")
        })
        .collect::<Vec<_>>()
        .join("|");
    let short: Vec<&str> = of_length(3).collect();
    let mut codes = vec![place.code.as_str()];
    codes.extend(of_length(2));
    let wide = Regex::new(&format!(
        r"(?:^|[^\p{{L}}\p{{N}}])(?:{terms})(?:$|[^\p{{L}}\p{{N}}])"
    ));
    let (Ok(wide), Some(exact)) = (wide, exact_patterns(&short, &codes)) else {
        return error("place terms too large");
    };
    let hits = tree
        .files
        .iter()
        .filter(|(path, file)| {
            let data: &[u8] = if file.bytes.contains(&0) {
                b""
            } else {
                &file.bytes
            };
            wide.is_match(&identity::fold(path))
                || wide.is_match(&identity::fold(&String::from_utf8_lossy(data)))
                || exact
                    .iter()
                    .any(|p| p.is_match(path.as_bytes()) || p.is_match(data))
        })
        .count();
    let note = format!("zone={source} extra={} home={}", extra.len(), home_kind());
    found(hits, note)
}

pub fn findings(
    tree: &Tree,
    project: &str,
    allow_override: bool,
) -> BTreeMap<&'static str, Finding> {
    // The CLI reads the data folder. A folder that the caller's shell picked is not trusted silently.
    if home_kind() == "default" || allow_override {
        BTreeMap::from([("S16", plugins(tree, project)), ("S20", place(tree))])
    } else {
        let skipped = || ("unmeasured", 0, HOME_OVERRIDDEN.to_owned());
        BTreeMap::from([("S16", skipped()), ("S20", skipped())])
    }
}

pub fn run(tree: &Tree, project: &str, allow_override: bool) -> std::io::Result<ExitCode> {
    let findings = findings(tree, project, allow_override);
    let failed = findings.values().any(|(status, _, _)| *status != "pass");
    println!("{}", serde_json::to_string(&findings)?);
    Ok(ExitCode::from(u8::from(failed)))
}
