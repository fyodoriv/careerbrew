//! Classify public postings with the same rules as the Python report.
use super::{
    public::{Meaning, Occupation},
    rules::{self, Country, ASK_FIRST},
};
use careerbrew_day::{splitlines, strip};
use careerbrew_vault::helpers::digest;
use fancy_regex::{Captures, Regex};
use indexmap::IndexMap;
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::LazyLock,
};

macro_rules! pattern {
    ($name:ident, $text:literal, $case:literal) => {
        static $name: LazyLock<Regex> = LazyLock::new(|| compile($text, $case));
    };
}

pattern!(
    WHO,
    r#"\bopen (?:only )?to (?:candidates|applicants|residents|people|those)\b(?:\bU\.S\.(?:A\.)?|[^.;\n]){0,120}|\bmust (?:currently )?(?:reside|live|be (?:currently )?(?:based|located|residing|a resident)|be (?:legally )?(?:authori[sz]ed|eligible) to work|be (?:physically )?(?:present )?(?:in|on)|be an?\s(?:\S+\s){0,3}(?:citizen|national|permanent resident))\b(?:\bU\.S\.(?:A\.)?|[^.;\n]){0,120}(?:;\s*or\b(?:\bU\.S\.(?:A\.)?|[^.;\n]){0,120})?|\b(?:only|exclusively) (?:be )?(?:hiring|considering|accepting)\b(?:\bU\.S\.(?:A\.)?|[^.;\n]){0,120}|(?:\bU\.S\.(?:A\.)?|[^.;\n]){0,60}\b(?:residents|citizens|candidates|applicants) only\b(?!\s*:?\s*(?:[$€£\d]|CAD|USD))"#,
    true
);
pattern!(
    WHO_ELSE,
    r#"(?:\blooking (?:for|to (?:speak|talk|connect) (?:to|with)|to hire)\s(?:\S+\s){0,3}?(?:candidates|applicants|residents|citizens|people|those|individuals|someone)\s(?:who (?:are|is|live|reside)\s+)?(?:currently )?(?:based|located|living|residing|in|of)\b|\b(?:candidates|applicants|residents|citizens|people|those|individuals|someone) to be (?:based|located|residing) in\b|\bonly (?:be )?(?:able to )?(?:consider|hire|accept|employ|recruit)\b|\bonly (?:candidates|applicants|residents|citizens|people|those|individuals|someone)\s(?:who (?:are|is|live|reside)\s+)?(?:currently )?(?:based|located|living|residing|in|of)\b|\b(?:restricted|limited) to\s(?:\S+\s){0,2}?(?:candidates|applicants|residents|citizens|people|those|individuals|someone)\b)(?:\bU\.S\.(?:A\.)?|[^.;\n]){0,120}|\b(?:candidates|applicants|residents|citizens|people|those|individuals|someone)\s(?:who (?:are|is|live|reside)\s+)?(?:currently )?(?:based|located|living|residing|in|of)\s[^.;\n]{2,60}?\sonly\b(?!\s*:?\s*(?:[$€£\d]|CAD|USD))"#,
    true
);
pattern!(
    ASIDE,
    r#"\b(?:pay|salary|compensation|range|benefits?|bonus|relocation|visas?|sponsorship|prefer\w*|ideal\w*|prioriti\w+)\b"#,
    true
);
pattern!(
    NOT_A_PLACE,
    r#"\b(?:in|on|within)\s+(?:call\b|(?:(?!(?:for|to|during|and|with|by)\b)\S+\s+){0,5}(?:time[- ]?zones?|hours|meetings?|calls|shifts?)\b)[^,;]*"#,
    true
);
pattern!(
    REGION,
    r#"\b(?:in|within|from|of)\s+(?:the\s+|mainland\s+|continental\s+)?(?:(?i:\beurope(?:an union)?\b|\bemea\b)|\bEU\b|(?i:\bnorth america\b|\bnamer\b|\bamericas\b|\bus ?(?:/|&|and) ?can(?:ada)?\b)|(?i:apac|latam|latin america)\b)"#,
    false
);
pattern!(
    NOT_YOU,
    r#"\b(?:customers?|clients?|users?|partners?|vendors?|suppliers?|data|servers?|members)\s*$"#,
    true
);
pattern!(
    ABOUT_PAY,
    r#"\b(?:pay|salary|compensation|range|benefits?)\b"#,
    true
);
pattern!(
    PURPOSE,
    r#"(?s:\bto (?:join|support|help|serve|collaborate|partner|work (?:with|closely))\b.*)"#,
    true
);
pattern!(
    WELCOME,
    r#"[^.;\n]{0,80}\b(?:applicants|candidates|residents|citizens)\b[^.;\n]{0,40}?\b(?:are|is)\s+(?:also\s+)?(?:welcome|eligible)\b"#,
    true
);
pattern!(
    NOT_WELCOME,
    r#"\b(?:no|not|unless|only|except)\b|n['’]t\b"#,
    true
);
// A welcome for some other job does not open this one.
pattern!(
    ELSEWHERE,
    r#"\b(?:other|another|different|future|upcoming|later)\s+(?:[\w-]+\s+){0,2}?(?:roles?|positions?|teams?|openings?|jobs?|opportunit(?:y|ies)|postings?|vacanc(?:y|ies))\b"#,
    true
);
// Where a title turns from the job to its team.
pattern!(TEAM_BREAK, r#"[,|(:]|\s[-–—]\s"#, false);
pattern!(SENTENCE_END, r#"(?<!\bU\.S)\.\s|[;\n]"#, false);
pattern!(ANY_DEGREE, r#"\bdegree (?:in|or equivalent)\b"#, true);
pattern!(
    SOFT,
    r#"prefer(?!ably (?:in|with|from)\b)|recommend|\balternative (?:\w+ )?path\b|\bor experience\b|\boptional|nice[- ]to[- ]have|\bbonus\b|\ba (?:(?:strong|big|huge|definite|major|real|great|significant|added|nice|distinct|large) )?plus\b|\bis plus\b|\bideal|\basset\b|\badvantage|desir|not (?:required|necessary)|\bno\b[^.]{0,20}\brequired|(?<!foreign )\bequivalent\b(?! (?:bachelor|master|ph\.?d|[bm]\.?\s?(?:s|a|sc)\b|(?:(?!experience|work)[\w.]+ ){0,2}(?:degree|field|discipline)\b))|\bcounts? (?:for|as|towards?)\b|\bor (?:related|relevant|comparable|similar)\b[^.]{0,30}\bexperience|\bin lieu\b|\b(?:do(?:es)? not|do(?:es)?n[’']?t) (?:\w+ )?(?:require|need)\b(?=[^.;,]{0,60}\b(?:degree|diploma|bachelor|master|ph\.?\s?d))"#,
    true
);
pattern!(MUST, r#"\b(?:is |are )?required\b|\bmust have\b"#, true);
pattern!(
    SOFT_HEAD,
    r#"\A(?:\W*(?:(?:additional|other|some|our|your|examples of)\s+)?(?:nice[- ]to[- ]haves?|bonus(?: points)?|preferred|desired|desirable|good to have|pluses|extra credit|even better|great if|ideal candidate also)\b\D*|\D*\b(?:nice[- ]to[- ]haves?|bonus(?: points)?|preferred|desired|desirable|good to have|pluses|extra credit|even better|great if|ideal candidate also|stand out|sets? you apart|plus|ideally|(?:may|might) also have|love to see)\b\D*:|\D*\b(?:stand out|sets? you apart)\b\D*)\z"#,
    true
);
pattern!(
    HEAD,
    r#":\s*$|^(?:(?:minimum|basic|key|required|core|technical|essential|your|the|our)\s+)*(?:requirements?|qualifications?|skills?|experience|education|knowledge|abilities|background|responsibilities)(?:\s*(?:,|&|/|and)\s*(?:requirements?|qualifications?|skills?|experience|education|knowledge|abilities|background|responsibilities))*\s*$|^(?:benefits|compensation|about\b.*|what (?:you|we)\b.*|who (?:you|we) are|logistics|you (?:have|bring|will)\b.*|must[- ]haves?)\s*$"#,
    true
);
pattern!(
    DEGREE_HELP,
    r#"\b(?:tuition|reimburse\w*|scholarships?)\b"#,
    true
);
pattern!(
    BENEFITS,
    r#"\A(?:(?:our |the )?(?:benefits|perks)\b.{0,30})\z"#,
    true
);
pattern!(
    SUPPORT,
    r#"\b(?:support|help|assistance|fund(?:ing|ed)?|sponsor\w*|pursu\w+|cover\w*)\b"#,
    true
);
pattern!(
    CLAUSE,
    r#";(?!\s*or\b)|(?<=[a-z)]\.)(?<!\.[a-z]\.)(?<!\. [a-z]\.)(?<!\.sc\.)\s+(?=(?-i:[^a-z]))|(?<=\.)\s+(?=(?-i:An?|The|We|You|Our|This|It)\s)|,\s+(?=(?:and |but )?(?:an? )?(?:ph\.?\s?d|master|advanced|m\.?s\b)[^,;.]*(?:prefer|plus|bonus|ideal|asset))|,?\s+but\s+(?=[^.;]{0,60}\b(?:degree|diploma|bachelor|master|ph\.?\s?d))"#,
    true
);
pattern!(FIRM, r#"\bdegree (?:is )?required\b"#, true);
pattern!(
    WISH_IN_BRACKETS,
    r#"\(([^()]*(?:prefer|plus|bonus|ideal|asset)[^()]*)\)"#,
    true
);
pattern!(
    YEARS_OR,
    r#"\byears?\b.*\bor\b(?:[^,;—]{0,30}| \d+\+? years?\b[^;]*)$"#,
    true
);
pattern!(
    RANGE,
    r#"((?:CA\$|C\$|US\$|(?:CAD|USD|EUR|GBP|AUD|SEK|PLN|INR|CDN)\s?\$?|[$€£]))?\s?(?<!\d)(\d{1,3}(?:,\d{3}){1,3}(?:\.\d{1,2})?|\d{1,9}(?:\.\d{1,2})?)\s?(k)?\s{0,9}((?:CA\$|C\$|US\$|(?:CAD|USD|EUR|GBP|AUD|SEK|PLN|INR|CDN)\s?\$?|[$€£]))?\s{0,9}(?:-|–|—|to|and(?=\s*(?:CA\$|C\$|US\$|(?:CAD|USD|EUR|GBP|AUD|SEK|PLN|INR|CDN)\s?\$?|[$€£])\s?(?:\d{1,3}(?:,\d{3}){1,3}(?:\.\d{1,2})?|\d{1,9}(?:\.\d{1,2})?)(?!\s?k?\s*[-–—]))|,?\s*(?:an?\s)?mid-?point of (?:CA\$|C\$|US\$|(?:CAD|USD|EUR|GBP|AUD|SEK|PLN|INR|CDN)\s?\$?|[$€£])?\s?(?:\d{1,3}(?:,\d{3}){1,3}(?:\.\d{1,2})?|\d{1,9}(?:\.\d{1,2})?)\s?(?:CAD|USD|EUR|GBP|AUD|SEK|PLN|INR|CDN)?\s*,?\s*and an?\smaximum(?:\s\w+){0,2} of)\s{0,9}((?:CA\$|C\$|US\$|(?:CAD|USD|EUR|GBP|AUD|SEK|PLN|INR|CDN)\s?\$?|[$€£]))?\s?(\d{1,3}(?:,\d{3}){1,3}(?:\.\d{1,2})?|\d{1,9}(?:\.\d{1,2})?)\s?(k)?\s{0,9}(CAD|USD|EUR|GBP|AUD|SEK|PLN|INR|CDN)?\b"#,
    true
);
pattern!(SENTENCE, r#"(?:(?<!\bU\.S)\.|[;|])\s"#, false);
pattern!(
    NOT_PAY,
    r#"(?<!excluding )\b(?:equity|sign(?:ing|[- ]on) bonus|stipend|refresh|target variable)\b[^.;]{0,40}$"#,
    true
);
// A salary label that stands right before the range, so the amounts are
// salary even after the word "equity" (#1276) ...
pattern!(
    SALARY_NAMED,
    r#"\b(?:salary|base(?: pay| salary)?|pay (?:range|band|scale))(?: range)?(?: for this (?:role|position))?(?: is| of)?(?: from| between)?\s*(?:\([^)]{0,30}\))?\s*[:=]?\s*(?:CAD|USD)?\s*$"#,
    true
);
// ... unless the label only says what the equity is measured against.
pattern!(
    ON_TOP,
    r#"\b(?:to|of|on|than|above|beyond|besides|over) (?:(?:a|an|the|your|our) )?(?:\w+ )?(?:salary|base|pay)\b[^.;]{0,30}$"#,
    true
);
pattern!(
    ONE_TIME,
    r#"\b(?:sign(?:ing|[- ]on) bonus|stipend|refresh|target variable)\b[^.;]{0,40}$"#,
    true
);
// A sentence that ties the job to a place (#1276). Read only when the
// location names two countries or more.
pattern!(
    TIE,
    r#"\b(?:this|the) (?:(?:remote|hybrid|full[- ]time) )?(?:role|position|job|opportunity) (?:is|will be) (?:(?:fully remote|remote|hybrid|primarily|currently),? (?:(?:and|but) )?)?(?:based|located|situated) (?:out of|in|within) (?:\bU\.S\.(?:A\.)?|[^.;\n]){2,80}|\bthis is an? [^.;\n]{2,30}?-based (?:role|position|job)\b"#,
    true
);
pattern!(
    COUNTED,
    r#"\s?(?:[\w-]+\s){0,2}(?:customers?|clients?|users?|employees|people|members|companies|businesses|merchants)\b"#,
    true
);
pattern!(
    TOTAL,
    r#"\bOTE\b|on[- ]target|total (?:target )?(?:cash|comp|reward|pay)"#,
    true
);
pattern!(
    DEGREE_4,
    r#"(?:\bph\.?\s?d\b\.?|\bdoctorate\b|\bdoctoral degree\b)(?!\.?(?:[’']s)?[\s-]+(?:level\s+)?(?:students?|researchers?|scientists?|engineers?|interns?|teachers?|learners?|experts?)\b)"#,
    true
);
pattern!(
    DEGREE_3,
    r#"(?:(?<!scrum[ -])\bmaster(?:[’']?s)\b(?!\s+(?:service|plan|data|agreement))|(?<!scrum[ -])\bmaster(?= (?:degree|in|of|or)\b)|(?<=/ )master\b|\bM\.?Sc\b\.?|(?<![ap]\.)(?<!\bDr\. )(?<!\bMr\. )(?<!\bMs\. )(?<!\bProf\. )\bM\.\s?[SA]\b\.?|(?-i:\bB[SA](?:\s?[/,]\s?(?:or )?|\s+or\s+)MS\b)|(?-i:\bMS\b)(?=\s*(?:[/,]?\s*(?:or )?(?:ph\.?\s?d|doctora|B[SA]\b)|or\b|in\b|degree|(?:is )?required\b))|\b(?:advanced|graduate|post-?graduate|law|medical|J\.?D\.?) degree\b|\bdegree from [^.;]{0,20}\blaw school\b|\bJ\.D\b\.?|\bjuris doctor\b)(?!\.?(?:[’']s)?[\s-]+(?:level\s+)?(?:students?|researchers?|scientists?|engineers?|interns?|teachers?|learners?|experts?)\b)"#,
    true
);
pattern!(
    DEGREE_2,
    r#"(?:\bbachelor(?:[’']?s)?\b|\bB\.?Sc\b\.?|\bB\.\s?[SA]\b\.?|(?-i:\bB[SA]\b)(?=\s*(?:[/,)]|or\b|in\b|degree|(?:is )?required\b))|\b(?:undergraduate|college|university|four-year|4-year) degree\b|\bor (?:an)?other (?:\w+ )?degree\b)(?!\.?(?:[’']s)?[\s-]+(?:level\s+)?(?:students?|researchers?|scientists?|engineers?|interns?|teachers?|learners?|experts?)\b)"#,
    true
);
pattern!(
    DEGREE_1,
    r#"(?:\bhigh school\b(?! (?:and|to|through) (?:university|college))|\bsecondary school diploma\b|\bGED\b|\bassociate(?:[’']?s)? degree\b|\bcollege diploma\b)(?!\.?(?:[’']s)?[\s-]+(?:level\s+)?(?:students?|researchers?|scientists?|engineers?|interns?|teachers?|learners?|experts?)\b)"#,
    true
);
pattern!(APAC, r#"\bapac\b"#, true);
pattern!(
    WORLD,
    r#"(?i:\bworldwide\b|\bglobal(?:ly)?\b|\banywhere\b(?! in))"#,
    false
);
pattern!(
    NORTH_AMERICA,
    r#"(?i:\bnorth america\b|\bnamer\b|\bamericas\b|\bus ?(?:/|&|and) ?can(?:ada)?\b)"#,
    false
);
pattern!(
    EUROPE,
    r#"(?i:\beurope(?:an union)?\b|\bemea\b)|\bEU\b"#,
    false
);
pattern!(
    ANYWHERE,
    r#"(?i:\bworldwide\b|\banywhere\b(?! in)|\bglobal (?:candidates|applicants|talent)\b)"#,
    false
);
pattern!(
    CURRENCY_CODE,
    r#"CAD|USD|EUR|GBP|AUD|SEK|PLN|INR|CDN"#,
    true
);
pattern!(
    NEAR_CURRENCY,
    r#"\b(?:CAD|USD|EUR|GBP|AUD|SEK|PLN|INR|CDN)\b"#,
    false
);
pattern!(HYBRID, r#"\bhybrid\b"#, true);
pattern!(REMOTE, r#"\bremote\b|\bhome[- ]based\b"#, true);
pattern!(
    NOT_REMOTE,
    r#"\b(?:no|not|non)[ -]remote\b|\bremote\W{0,3}no\b"#,
    true
);
pattern!(ONSITE, r#"\bon-?site\b|\bin[- ]office\b"#, true);
pattern!(URL, r#"https?://\S+"#, false);
pattern!(NO, r#"\bno\b"#, true);
// Keep the connector separate so an unsupported unit cannot fall back to yearly pay.
pattern!(
    UNIT,
    r#"^(?:per\b|an?\b|/)[ \t–—-]*(?:calendar[ \t]+)?([\p{L}-]+)\b"#,
    true
);
pattern!(
    PERIOD_AFTER,
    r#"^(?:(?:gross|net)\b[ \t()\[\],–—;|-]*)*(hourly|daily|weekly|monthly|yearly|annual|annually)\b(?=[ \t]*(?:$|[^\w \t]|(?:gross|net|salary|pay|rate|before)\b))"#,
    true
);
pattern!(
    PERIOD_BEFORE,
    r#"(?<!bi-)(?<!semi-)\b(?:hourly|daily|weekly|monthly|yearly|annual|annually)\b"#,
    true
);
pattern!(
    PAY_NOUN,
    r#"\b(?:salary|pay|wages?|rate|compensation)\b"#,
    true
);
pattern!(
    MODIFIERS,
    r#"^(?:[ \t]+(?!(?:and|bonus)\b)\p{L}+){0,2}[ \t]+$"#,
    true
);
pattern!(LABEL_END, r#"^[^.!?;|\r\n\d]*(?:\.|\r?\n)?[ \t]*$"#, false);
pattern!(TWO_AMOUNTS, r#"\d\D* and \D*\d"#, false);
pattern!(
    BONUS_RANGE,
    r#"\b(?:hourly|daily|weekly|monthly|yearly|annual) bonus(?: range)?\s*[:=]?\s*$"#,
    true
);
pattern!(BETWEEN, r#"\bbetween\W*$"#, true);
pattern!(SOFTWARE, r#"\s+software$"#, false);
pattern!(
    SEEKER,
    r#"(?m:^\W*(?:seeking (?:work|a (?:job|role|position)|freelance)|looking for (?:work|a (?:job|role|position))|available for (?:work|hire))|willing to relocate\s*:|r[eé]sum[eé](?:/cv)?\s*:)"#,
    true
);
pattern!(
    AUDIENCE,
    r#"\b(?:work(?:s|ing)?(?: closely)? with|alongside|support(?:s|ing)?|(?:tools?|platform|software|product|built|made) for|sell(?:s|ing)? to|used by|help(?:s|ing)?|your|our|team of)\s+(?:\w+\s+){0,2}$"#,
    true
);

fn compile(pattern: &str, ignore_case: bool) -> Regex {
    let pattern = if ignore_case {
        format!("(?i:{pattern})")
    } else {
        pattern.to_owned()
    };
    Regex::new(&pattern).unwrap_or_else(|error| panic!("{pattern}: {error}"))
}

fn has(regex: &Regex, text: &str) -> bool {
    regex.is_match(text).unwrap_or(false)
}

fn field<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or_default()
}

fn cut(word: &str, count: usize) -> &str {
    &word[..forward(word, 0, count)]
}

fn back(text: &str, at: usize, count: usize) -> usize {
    text[..at]
        .char_indices()
        .rev()
        .nth(count - 1)
        .map_or(0, |(i, _)| i)
}

fn forward(text: &str, at: usize, count: usize) -> usize {
    text[at..]
        .char_indices()
        .nth(count)
        .map_or(text.len(), |(i, _)| at + i)
}

fn collapse(text: &str, count: usize) -> String {
    let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
    cut(&words, count).into()
}

fn workplace(row: &Value) -> &'static str {
    match field(row, "workplace").to_lowercase().as_str() {
        "remote" => return "remote",
        "hybrid" => return "hybrid",
        "onsite" => return "onsite",
        _ => {}
    }
    let blob = format!("{} | {}", field(row, "location"), field(row, "title"));
    if has(&HYBRID, &blob) {
        "hybrid"
    } else if has(&REMOTE, &blob) && !has(&NOT_REMOTE, &blob) {
        "remote"
    } else if has(&ONSITE, &blob) {
        "onsite"
    } else {
        ""
    }
}

fn region_matches(text: &str, country: &Country) -> bool {
    match country.code {
        "CA" | "US" => has(&NORTH_AMERICA, text),
        "GB" | "DE" | "FR" | "NL" | "IE" | "ES" | "SE" | "PL" => has(&EUROPE, text),
        "AU" | "IN" => has(&APAC, text),
        _ => unreachable!("validated country"),
    }
}

// Whether the words before a range say the amounts are no salary.
fn not_salary(before: &str) -> bool {
    has(&NOT_PAY, before)
        && (has(&ONE_TIME, before) || has(&ON_TOP, before) || !has(&SALARY_NAMED, before))
}

// The sentence that ties the job to other places than `country`, unless one
// such sentence names it.
fn tied_elsewhere(text: &str, country: &Country) -> Option<String> {
    let mut outside = None;
    for m in TIE.find_iter(text).filter_map(Result::ok) {
        let said = m.as_str();
        let named = rules::countries_in(said);
        if named.contains(country.code) || region_matches(said, country) || has(&ANYWHERE, said) {
            return None;
        }
        if outside.is_none() && !named.is_empty() {
            outside = Some(collapse(said, 300));
        }
    }
    outside
}

fn eligible(text: &str, country: &Country, two_places: bool) -> String {
    let weak = WHO_ELSE.find_iter(text).filter_map(Result::ok).filter(|m| {
        let preceding = &text[back(text, m.start(), 120)..m.start()];
        let preceding = SENTENCE_END
            .split(preceding)
            .filter_map(Result::ok)
            .last()
            .unwrap_or("");
        !has(&ASIDE, preceding)
    });
    let mut outside = None;
    for m in WHO.find_iter(text).filter_map(Result::ok).chain(weak) {
        let mut words = NOT_A_PLACE.replace_all(m.as_str(), "").into_owned();
        if has(&NOT_YOU, &text[back(text, m.start(), 30)..m.start()])
            || (words.to_lowercase().ends_with(" only") && has(&ABOUT_PAY, &words))
        {
            continue;
        }
        if words.trim_end().ends_with(':') || text[m.end()..forward(text, m.end(), 2)].trim() == ":"
        {
            words.push_str(&text[m.end()..forward(text, m.end(), 300)]);
        }
        let said = PURPOSE.replace_all(&words, "");
        let named = rules::countries_in(&said);
        if named.contains(country.code) || region_matches(&said, country) || has(&ANYWHERE, &said) {
            return String::new();
        }
        if outside.is_none() && (!named.is_empty() || has(&REGION, &said)) {
            outside = Some(collapse(&said, 300));
        }
    }
    if two_places && outside.is_none() {
        outside = tied_elsewhere(text, country);
    }
    let welcomed = || {
        WELCOME.find_iter(text).filter_map(Result::ok).any(|m| {
            // The match stops at "welcome": the rest of the sentence may limit it.
            let rest = SENTENCE_END.split(&text[m.end()..]).find_map(Result::ok);
            !has(&NOT_WELCOME, m.as_str())
                && !has(&ELSEWHERE, m.as_str())
                && !has(&ELSEWHERE, rest.unwrap_or(""))
                && rules::countries_in(m.as_str()).contains(country.code)
        })
    };
    if outside.is_some() && welcomed() {
        return String::new();
    }
    outside.unwrap_or_default()
}

fn place_ok(row: &Value, country: &Country, place: &str, kind: &str) -> (bool, String) {
    let kind = if kind.is_empty() { "onsite" } else { kind };
    let location = field(row, "location");
    if !(rules::countries_in(location).contains(country.code)
        || kind == "remote" && (region_matches(location, country) || has(&WORLD, location)))
    {
        return (false, "another country, or none named".into());
    }
    let wanted = if place == "office" { "onsite" } else { place };
    if wanted != "any" && kind != wanted {
        return (false, kind.into());
    }
    let two_places = rules::countries_in(location).len() >= 2;
    let said = eligible(field(row, "text"), country, two_places);
    if said.is_empty() {
        (true, String::new())
    } else {
        (false, format!("{ASK_FIRST}{said}"))
    }
}

fn degree_matches(text: &str) -> impl Iterator<Item = (usize, usize)> + '_ {
    [&DEGREE_1, &DEGREE_2, &DEGREE_3, &DEGREE_4]
        .into_iter()
        .enumerate()
        .filter_map(|(level, regex)| {
            let found = regex.find(text).ok().flatten()?;
            Some((level + 1, found.start()))
        })
}

fn education(text: &str) -> Value {
    let mut required: Option<(usize, String)> = None;
    let mut wished = String::new();
    let mut heading = "";
    let mut soft_part = false;
    let text = URL.replace_all(text, "");
    for raw in &splitlines(&text) {
        let line = raw.trim_matches([' ', '\t', '•', '*', '-', '–', '·']);
        let named = has(&ANY_DEGREE, line) || degree_matches(line).next().is_some();
        let length = line.chars().count();
        if !named && length <= 120 {
            let soft = (length <= 70 || line.ends_with(':')) && has(&SOFT_HEAD, line);
            if soft || length <= 70 && has(&HEAD, line) {
                heading = line.trim_end_matches([':', ' ']);
                soft_part = soft;
            }
            continue;
        }
        if !named {
            continue;
        }
        let mut rest = line.to_owned();
        let mut wishes = Vec::new();
        for m in WISH_IN_BRACKETS.captures_iter(line).filter_map(Result::ok) {
            let wish = group(&m, 1);
            if degree_matches(wish).next().is_some() {
                rest = rest.replace(group(&m, 0), "");
                wishes.push(wish);
            }
        }
        for clause in CLAUSE.split(&rest).filter_map(Result::ok).chain(wishes) {
            let any = ANY_DEGREE.find(clause).ok().flatten().map(|m| m.start());
            let levels = degree_matches(clause).collect::<Vec<_>>();
            let Some(level) = levels
                .iter()
                .map(|(level, _)| *level)
                .min()
                .or(any.map(|_| 2))
            else {
                continue;
            };
            if has(&DEGREE_HELP, clause) || (has(&BENEFITS, heading) && has(&SUPPORT, clause)) {
                continue;
            }
            let first = levels
                .iter()
                .map(|(_, i)| *i)
                .chain(any)
                .min()
                .unwrap_or_default();
            let at = forward(
                line,
                line.find(clause).unwrap_or_default(),
                clause[..first].chars().count(),
            );
            let start = if length > 300 { back(line, at, 120) } else { 0 };
            let quote = strip(cut(&line[start..], 300));
            let quote = if heading.is_empty() {
                quote.to_owned()
            } else {
                format!("{heading}: {quote}")
            };
            if (soft_part && !has(&MUST, clause))
                || (has(&SOFT, clause) && (!has(&FIRM, clause) || has(&NO, clause)))
                || has(&YEARS_OR, &clause[..first])
            {
                if wished.is_empty() {
                    wished = quote;
                }
            } else if required.as_ref().is_none_or(|(found, _)| level < *found) {
                required = Some((level, quote));
            }
        }
    }
    match required {
        Some((level, quote)) => json!({"level":level,"quote":quote,"wished":false}),
        None => json!({"level":0,"wished":!wished.is_empty(),"quote":wished}),
    }
}

fn group<'a>(m: &Captures<'a>, index: usize) -> &'a str {
    m.get(index).map_or("", |m| m.as_str())
}

fn money(m: &Captures<'_>) -> bool {
    [1, 4, 5, 8]
        .iter()
        .any(|&index| !group(m, index).is_empty())
}

fn currency(m: &Captures<'_>, near: &str) -> String {
    let normalize = |code: &str| match code.to_uppercase().as_str() {
        "CDN" => "CAD".into(),
        code => code.to_owned(),
    };
    for i in [8, 5, 1, 4] {
        let mark = group(m, i);
        if let Some(code) = CURRENCY_CODE.find(mark).ok().flatten() {
            return normalize(code.as_str());
        }
        let code = match mark.trim().to_lowercase().as_str() {
            "ca$" | "c$" => "CAD",
            "us$" => "USD",
            "€" => "EUR",
            "£" => "GBP",
            _ => continue,
        };
        return code.into();
    }
    let codes: BTreeSet<_> = NEAR_CURRENCY
        .find_iter(near)
        .filter_map(Result::ok)
        .map(|m| normalize(m.as_str()))
        .collect();
    if codes.len() == 1 {
        codes.into_iter().next().unwrap_or_default()
    } else {
        String::new()
    }
}

fn pay_region(before: &str, after: &str, currency: &str) -> (String, bool) {
    let earlier: Vec<_> = SENTENCE.split(before).filter_map(Result::ok).collect();
    let (own, earlier) = earlier.split_last().unwrap_or((&"", &[]));
    let behind = SENTENCE
        .split(after)
        .filter_map(Result::ok)
        .next()
        .unwrap_or("");
    let values = [(*own, false), (behind, true)]
        .into_iter()
        .chain(earlier.iter().rev().map(|piece| (*piece, false)));
    for (piece, is_after) in values {
        let found: Vec<_> = rules::countries_in(piece)
            .into_iter()
            .filter_map(rules::country)
            .collect();
        if found.is_empty()
            || (earlier.contains(&piece)
                && !currency.is_empty()
                && found.iter().all(|item| item.currency != currency))
        {
            continue;
        }
        let region = found
            .iter()
            .map(|item| item.name)
            .collect::<Vec<_>>()
            .join(", ");
        return (region, is_after);
    }
    (String::new(), false)
}

fn parse_amount(group: &str) -> Option<f64> {
    group.replace(',', "").parse().ok()
}

fn annual_scale(unit: &str) -> Option<f64> {
    match unit.to_ascii_lowercase().as_str() {
        "hourly" | "hour" | "hr" => Some(2080.),
        "daily" | "day" => Some(260.),
        "weekly" | "week" => Some(52.),
        "monthly" | "month" => Some(12.),
        "yearly" | "year" | "yr" | "annual" | "annually" | "annum" => Some(1.),
        _ => None,
    }
}

fn plausible_pay(low: f64, high: f64) -> bool {
    low >= 10_000. && low <= high && high <= 3_000_000.
}

fn pay_scale(before: &str, after: &str, high: f64) -> Option<f64> {
    let separators = [' ', '\t', '(', ')', '[', ']', ',', '-', '–', '—', ';', '|'];
    let mut suffix = after.trim_start_matches(separators);
    if high < 30_000. {
        if let Some(next) = suffix
            .strip_prefix("\r\n")
            .or_else(|| suffix.strip_prefix('\n'))
        {
            suffix = next.trim_start_matches(separators);
        }
    }
    for pattern in [&*UNIT, &*PERIOD_AFTER] {
        if let Some(unit) = pattern.captures(suffix).ok()? {
            return annual_scale(group(&unit, 1));
        }
    }

    // Only the last pay noun can bind a label to this range. Never carry
    // a period across an earlier amount, a conjunction or another sentence.
    if let Some(period) = PERIOD_BEFORE.find_iter(before).last().transpose().ok()? {
        let tail = &before[period.end()..];
        if tail.trim_matches([' ', '\t', ':']).is_empty() {
            return annual_scale(period.as_str());
        }
        if let Some(noun) = PAY_NOUN.find_iter(tail).last().transpose().ok()? {
            if has(&MODIFIERS, &tail[..noun.start()]) && has(&LABEL_END, &tail[noun.end()..]) {
                return annual_scale(period.as_str());
            }
        }
    }
    Some(1.)
}

fn text_pay(text: &str) -> Vec<Value> {
    let matches: Vec<_> = RANGE.captures_iter(text).filter_map(Result::ok).collect();
    let marks: Vec<_> = matches
        .iter()
        .filter(|m| money(m))
        .filter_map(|m| m.get(0))
        .collect();
    let mut read = 0;
    let mut out = Vec::new();
    for m in &matches {
        let Some(hit) = m.get(0) else { continue };
        let start = marks
            .iter()
            .rev()
            .find(|o| o.end() <= hit.start())
            .map_or(0, |o| o.end());
        let fresh = read > start;
        let start = start.max(read);
        let end = marks
            .iter()
            .find(|o| o.start() >= hit.end())
            .map_or(text.len(), |o| o.start());
        let before_limit = back(text, hit.start(), 90);
        let before_start = start.max(before_limit).min(hit.start());
        let mut before = text[before_start..hit.start()]
            .rsplit('\n')
            .next()
            .unwrap_or("");
        if strip(before).is_empty() {
            let label_start = start.max(back(text, hit.start(), 250)).min(hit.start());
            before = text[label_start..hit.start()]
                .trim_end()
                .rsplit('\n')
                .next()
                .unwrap_or("");
        }
        let mut after = text[hit.end()..end.min(forward(text, hit.end(), 40))]
            .split('\n')
            .next()
            .unwrap_or("");
        if start > 0 && !fresh && start >= before_limit {
            before = SENTENCE
                .split(before)
                .filter_map(Result::ok)
                .last()
                .unwrap_or("");
        }
        if end < text.len() && after.trim_end().ends_with(':') {
            after = "";
        }
        let near = format!("{before}{}{after}", hit.as_str());
        if !money(m)
            && (!has(&NEAR_CURRENCY, &near)
                || COUNTED
                    .find(after)
                    .ok()
                    .flatten()
                    .is_some_and(|m| m.start() == 0))
        {
            continue;
        }
        if has(&TWO_AMOUNTS, hit.as_str())
            && !hit.as_str().to_lowercase().contains("maximum")
            && !has(&BETWEEN, before)
        {
            continue;
        }
        let (Some(mut low), Some(mut high)) =
            (parse_amount(group(m, 2)), parse_amount(group(m, 6)))
        else {
            continue;
        };
        if !group(m, 3).is_empty() || (!group(m, 7).is_empty() && low < 1000.) {
            low *= 1000.;
        }
        if !group(m, 7).is_empty() {
            high *= 1000.;
        }
        // RANGE can consume whitespace at both ends, including a newline.
        let left = hit.end() - hit.as_str().trim_start().len();
        let right = hit.start() + hit.as_str().trim_end().len();
        let prefix = &text[back(text, left, 250)..left];
        let suffix = &text[right..end.min(forward(text, right, 250))];
        let Some(scale) = pay_scale(prefix, suffix, high) else {
            continue;
        };
        low *= scale;
        high *= scale;
        if !plausible_pay(low, high) || not_salary(before) || has(&BONUS_RANGE, before) {
            continue;
        }
        let mut currency = currency(m, &near);
        let (region, is_after) = pay_region(before, after, &currency);
        if currency.is_empty() && hit.as_str().contains('$') {
            let own = SENTENCE
                .split(before)
                .filter_map(Result::ok)
                .last()
                .unwrap_or("");
            let named = rules::countries_in(own);
            if named.len() == 1 {
                if let Some(code) = named.first().and_then(|code| rules::country(code)) {
                    if code.currency.ends_with('D') {
                        currency = code.currency.into();
                    }
                }
            }
        }
        if is_after {
            read = hit.end() + after.len();
        }
        let basis = if has(&TOTAL, &near) { "total" } else { "base" };
        out.push(json!({
            "currency":currency,"low":low.round_ties_even() as i64,"high":high.round_ties_even() as i64,
            "region":region,"basis":basis,"from":"text","quote":collapse(&near, 200)
        }));
    }
    out
}

fn pay(row: &Value) -> Vec<Value> {
    let fields: Vec<_> = row["pay_tiers"]
        .as_array()
        .filter(|values| !values.is_empty())
        .map_or_else(
            || {
                row.get("salary")
                    .filter(|salary| !salary.is_null())
                    .map(|salary| vec![("", salary)])
                    .unwrap_or_default()
            },
            |tiers| {
                tiers
                    .iter()
                    .map(|tier| (field(tier, "region"), tier))
                    .collect()
            },
        );
    let mut out: Vec<_> = fields
        .into_iter()
        .filter_map(|(region, field)| {
            let min = field["min"].as_f64().filter(|n| *n != 0.);
            let max = field["max"].as_f64().filter(|n| *n != 0.);
            let (low, high) = (
                min.or(max)?.round_ties_even() as i64,
                max.or(min)?.round_ties_even() as i64,
            );
            Some(
                json!({"currency":field["currency"].as_str().unwrap_or("").to_uppercase(),
            "low":low,"high":high,"region":region,"basis":"base","from":"board",
            "quote":format!("board pay field {region}").trim()}),
            )
        })
        .collect();
    let extra: Vec<_> = text_pay(field(row, "text"))
        .into_iter()
        .filter(|candidate| {
            !out.iter().any(|p| {
                ["currency", "low", "high"]
                    .iter()
                    .all(|k| p[k] == candidate[k])
            })
        })
        .collect();
    out.extend(extra);
    out
}

fn tool_pattern(name: &str) -> Option<Regex> {
    const SHORT: &[&str] = &[
        "Excel",
        "PowerPoint",
        "Azure",
        "Kafka",
        "Spark",
        "Hadoop",
        "Airflow",
        "Photoshop",
        "Illustrator",
        "Kubernetes",
    ];
    let named = SOFTWARE.replace_all(name, "");
    let base = strip(&named);
    let words: Vec<_> = base.split_whitespace().collect();
    let mut names = vec![base.to_owned()];
    if let Some(last) = words.last() {
        if words.len() > 2
            && (2..=6).contains(&last.len())
            && last.bytes().all(|b| b.is_ascii_uppercase())
        {
            names.push(words[..words.len() - 1].join(" "));
            names.push((*last).to_owned());
        }
        if words.len() == 2 && SHORT.contains(last) {
            names.push((*last).to_owned());
        }
    }
    let parts = names
        .into_iter()
        .filter(|n| n.chars().count() > 1)
        .map(|name| {
            let except = if name == "Go" {
                r"(?!-| to\b| the\b| above\b| beyond\b| through\b| live\b)"
            } else {
                ""
            };
            format!(r"(?<!\w){}(?!\w){except}", regex::escape(&name))
        })
        .collect::<Vec<_>>();
    (!parts.is_empty()).then(|| compile(&parts.join("|"), false))
}

fn hn_post(row: &Value, phrases: &Regex) -> Option<Value> {
    let decoded = html_escape::decode_html_entities(field(row, "text"));
    let text = strip(&decoded);
    let lines = splitlines(text);
    let header = lines
        .iter()
        .map(|line| strip(line))
        .find(|line| !line.is_empty())
        .unwrap_or("");
    let company = field(row, "company");
    let company = if company.is_empty() {
        strip(header.split_once('|')?.0)
    } else {
        company
    };
    if company.is_empty() || has(&SEEKER, text) {
        return None;
    }
    let hit = phrases.find_iter(text).filter_map(Result::ok).find(|hit| {
        !has(&AUDIENCE, &text[back(text, hit.start(), 60)..hit.start()])
            && !URL
                .find_iter(text)
                .filter_map(Result::ok)
                .any(|link| link.range().contains(&hit.start()))
    })?;
    let start = text[..hit.start()].rfind('\n').map_or(0, |i| i + 1);
    let end = text[hit.end()..]
        .find('\n')
        .map_or(text.len(), |i| hit.end() + i);
    let line = strip(&text[start..end]);
    let title = line
        .split('|')
        .find(|p| p.contains(hit.as_str()))
        .map_or(line, strip);
    Some(
        json!({"source":"hackernews","company":company,"title":cut(title, 120),
        "url":field(row, "url"),"location":header,"workplace":"","text":text}),
    )
}

pub(super) fn rows(
    reply: &Value,
    meanings: &[Meaning],
    table: &BTreeMap<String, Occupation>,
    country: &Country,
    place: &str,
) -> Option<Vec<Value>> {
    const OTHER_ROLES: &[&str] = &[
        "intern",
        "internship",
        "co-op",
        "recruiter",
        "account executive",
        "trainer",
        "annotator",
    ];
    // These also name the team an engineer works for.
    const TEAMS: &[&str] = &["sales", "customer success", "marketing"];
    let phrases: Vec<_> = meanings.iter().flat_map(|m| m.titles.iter()).collect();
    let asked = careerbrew_tutor::casefold(
        &phrases
            .iter()
            .map(|p| p.as_str())
            .collect::<Vec<_>>()
            .join(" "),
    );
    let phrases_re = |texts: Vec<&str>| {
        let words = texts
            .into_iter()
            .filter(|p| !strip(p).is_empty())
            .map(super::public::phrase_pattern)
            .collect::<Vec<_>>();
        if words.is_empty() {
            compile("(?!)", true)
        } else {
            compile(&words.join("|"), true)
        }
    };
    let requested = phrases_re(phrases.iter().map(|p| p.as_str()).collect());
    let not_asked = |words: &[&'static str]| {
        words
            .iter()
            .copied()
            .filter(|p| !asked.contains(p))
            .collect::<Vec<_>>()
    };
    let other = phrases_re(not_asked(OTHER_ROLES));
    let team = phrases_re(not_asked(TEAMS));
    let every: Vec<_> = meanings
        .iter()
        .flat_map(|m| {
            m.titles
                .iter()
                .map(|t| (t.chars().count(), m.slug.as_str(), phrases_re(vec![t])))
        })
        .collect();
    let tools: BTreeMap<_, _> = meanings
        .iter()
        .filter_map(|m| table.get(&m.soc))
        .flat_map(|job| &job.tools)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .filter_map(|name| Some((name, tool_pattern(name)?)))
        .collect();
    let hn = reply["hn"]
        .as_array()?
        .iter()
        .filter_map(|post| hn_post(post, &requested))
        .collect::<Vec<_>>();
    let mut result = IndexMap::new();
    for posting in reply["postings"].as_array()?.iter().chain(&hn) {
        let title = posting["title"].as_str()?;
        let Some(job) = requested.find(title).ok().flatten() else {
            continue;
        };
        // "Data Scientist, Marketing" is the job; "Marketing Data Scientist"
        // and "AI Engineer Sales Lead" are not.
        let own = match TEAM_BREAK.find(&title[job.end()..]).ok().flatten() {
            Some(cut) => &title[..job.end() + cut.start()],
            None => title,
        };
        if has(&other, title) || has(&team, own) {
            continue;
        }
        let slug = every
            .iter()
            .filter(|(_, _, regex)| has(regex, title))
            .map(|(size, slug, _)| (*size, *slug))
            .max()
            .map_or("", |(_, slug)| slug);
        let text = if field(posting, "source") == "hackernews" {
            ""
        } else {
            field(posting, "text")
        };
        let kind = workplace(posting);
        let (open, why) = place_ok(posting, country, place, kind);
        let id = digest(
            &["url", "title", "company"]
                .map(|key| careerbrew_setup::value::to_canon(&posting[key])),
        )
        .ok()?;
        let id = &id[..12];
        let named: Vec<_> = tools
            .iter()
            .filter(|(_, re)| has(re, text))
            .map(|(tool, _)| tool)
            .collect();
        let row = json!({
            "id":id,"meaning":slug,"source":cut(field(posting,"source"),300),
            "company":cut(field(posting,"company"),300),"title":cut(title,300),
            "url":cut(field(posting,"url"),300),"location":cut(field(posting,"location"),300),
            "workplace":kind,"posted_ms":posting["posted_ms"],"open_here":open,
            "why_not":why,"has_text":!strip(text).is_empty(),"education":education(text),
            "pay":pay(posting),"tools":named
        });
        result.insert(id.to_owned(), row);
    }
    Some(result.into_values().collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn row(location: &str, workplace: &str, text: &str) -> Value {
        json!({"title": "AI Engineer", "location": location, "workplace": workplace, "text": text})
    }

    #[test]
    fn the_workplace_field_comes_first_and_a_remote_job_must_name_the_country() {
        let canada = rules::country("CA").unwrap();
        // location, workplace field, asked place, read workplace, open
        for (location, field, place, read, open) in [
            ("Remote - Canada", "hybrid", "remote", "hybrid", false),
            ("Remote - Canada", "hybrid", "hybrid", "hybrid", true),
            ("Toronto, Canada", "", "remote", "", false),
            ("Toronto, Canada", "", "any", "", true),
            ("Remote - Canada", "remote", "remote", "remote", true),
            ("Remote, North America", "remote", "remote", "remote", true),
            ("Remote - US & Canada", "remote", "remote", "remote", true),
            ("Remote - US", "remote", "remote", "remote", false),
            ("Remote, EMEA", "remote", "remote", "remote", false),
            ("Remote", "remote", "remote", "remote", false),
            ("Home based - Worldwide", "", "remote", "remote", true),
        ] {
            let job = row(location, field, "");
            assert_eq!(workplace(&job), read, "{location} {field}");
            let got = place_ok(&job, canada, place, workplace(&job));
            assert_eq!(got.0, open, "{location} {field} {place}: {}", got.1);
            if (location, field, place) == ("Remote - Canada", "hybrid", "remote") {
                assert_eq!(got.1, "hybrid");
            }
        }
    }

    #[test]
    fn a_place_code_is_read_beside_its_city() {
        for (location, countries) in [
            ("Toronto, ON, CA", "CA"),
            ("London, ON, Canada", "CA"),
            ("London, Ontario", "CA"),
            ("London, UK", "GB"),
            ("Berlin, DE", "DE"),
            ("Wilmington, DE", "US"),
            ("Bangalore, IN", "IN"),
            ("Indianapolis, Indiana", "US"),
            ("Vancouver, WA", "US"),
            ("San Francisco, CA", "US"),
            ("San Francisco, CA, Toronto, ON", "CA US"),
            ("New York, NY; Toronto, ON", "CA US"),
            ("Vancouver (BC), Canada", "CA"),
            ("Markham, ON or Remote", "CA"),
            ("Remote - Ontario", "CA"),
            ("Guelph, ON N1G 2W1", "CA"),
            ("Palo Alto, CA or Remote", "US"),
            ("Seattle, Toronto, US-Remote", "CA US"),
            ("Austria", ""),
        ] {
            let got: Vec<_> = rules::countries_in(location).into_iter().collect();
            assert_eq!(got.join(" "), countries, "{location}");
        }
    }

    #[test]
    fn the_text_about_who_can_apply_beats_the_label() {
        let canada = rules::country("CA").unwrap();
        let open = [
            "This role is open to candidates in the US and Canada.",
            "Must be authorized to work in the US. For Canada, you must be eligible to work in Canada.",
            "Open to candidates located in North America.",
            "We help customers based in the US.",
            "For candidates based in the US, the base salary range is $150,000 - $190,000.",
            "Notice to residents of New York City: we use a tool to sort applications.",
            "Applicants residing in the United States can request an accommodation.",
            "Our customers must be based in the US",
            "US based applicants only $139,000 - $189,000",
            "The pay range is for US residents only",
            "You must live in the US; or in Canada",
            "You must live in one of the following:\n- United States\n- Canada",
            "Must be located in one of the following places:\nUnited States\nCanada",
            "Canada or US residents only",
            "We are only able to hire in the United States and Canada.",
            "You must be based in North America.",
            "For candidates located in the US: $125,000-205,000 USD",
            "For candidates based in the United States, the pay range for this position is expected to be wide",
            "The pay range is for candidates based in the US only.",
            "Relocation assistance is available for candidates currently based in the U.S.",
            "The range provided applies to candidates located in the United Kingdom",
            "We prefer candidates based in GMT to GMT+3 or UK",
            "We are prioritizing candidates located in the U.S.",
            "Ideally, we are looking for candidates based in the US",
            "This role is open to candidates based in North America and Europe",
            "You must be on call for US customers.",
            "You must be in a timezone that overlaps with US Eastern time.",
            "You must be present in US team meetings.",
            "We are looking for someone in Poland, Sweden, or Eastern US time zones",
            "",
        ];
        let limited = [
            "This remote role is open to candidates residing in the US.",
            "Applicants must be authorized to work in the United States.",
            "Applicants must be authorized to work in the U.S.",
            "You must be based in Germany or France.",
            "US residents only",
            "US-based candidates only",
            "U.S. citizens only",
            "You must be a U.S. citizen",
            "Must be located in the US to join our global team",
            "The person must be on US soil, which means the 50 states.",
            "We are looking for candidates based in the US",
            "We are looking to speak to candidates who are based in India",
            "Remote location for candidates to be based in the Germany region only",
            "We can only consider candidates residing in the US.",
            "Candidates based in the US only.",
            "Only residents of the United States can apply.",
            "This position is restricted to candidates located in the United States.",
            "We are only able to hire in the United States.",
            "You must be based in Europe.",
            "You must be based in the EU.",
            "You must be in or near Atlanta",
            "You must be on call for US customers, and you must be authorized to work in the US.",
        ];
        for (texts, want) in [(&open[..], true), (&limited[..], false)] {
            for text in texts {
                let job = row("Remote - Canada", "remote", text);
                let got = place_ok(&job, canada, "remote", "remote");
                assert_eq!(got.0, want, "{text}: {}", got.1);
                assert_eq!(got.1.starts_with(ASK_FIRST), !want, "{text}: {}", got.1);
            }
        }
    }

    #[test]
    fn posted_pay_keeps_region_currency_and_basis() {
        use super::super::model::{Band, Row};

        let mut job = row("Remote - Canada", "remote", "");
        job["pay_tiers"] = json!([
            {"region":"Canada","currency":"CAD","min":150000,"max":190000},
            {"region":"San Francisco, US","currency":"USD","min":210000,"max":260000}
        ]);
        job["text"] = json!("In the UK the range is £90,000 - £120,000.");
        let ranges = pay(&job);
        let found: Vec<_> = ranges
            .iter()
            .map(|r| json!([r["currency"], r["low"], r["high"], r["from"]]))
            .collect();
        assert_eq!(
            found,
            [
                json!(["CAD", 150000, 190000, "board"]),
                json!(["USD", 210000, 260000, "board"]),
                json!(["GBP", 90000, 120000, "text"])
            ]
        );
        let select = |ranges: Vec<Value>| {
            let pay: Vec<Band> = ranges
                .into_iter()
                .map(|band| serde_json::from_value(band).unwrap())
                .collect();
            let posting = Row {
                pay,
                ..serde_json::from_value(json!({
                    "id":"one", "meaning":"ai", "company":"Synthetic", "title":"Engineer",
                    "url":"", "location":"Canada", "workplace":"remote", "open_here":true,
                    "why_not":"", "has_text":true, "education":{"level":0,"quote":""},
                    "pay":[], "tools":[]
                }))
                .unwrap()
            };
            posting
                .pay_here(rules::country("CA").unwrap(), "base")
                .map(|band| json!([band.currency, band.low, band.high]))
        };
        let canada = json!(["CAD", 150000, 190000]);
        assert_eq!(select(ranges), Some(canada.clone()));
        job["pay_tiers"].as_array_mut().unwrap().remove(0);
        assert_eq!(select(pay(&job)), None);
        for text in [
            "Salary range (US): USD 200,000 - 240,000. Salary range (Canada): CAD 150,000 - 190,000.",
            "Salary range (Canada): CAD 150,000 - 190,000. Salary range (US): USD 200,000 - 240,000.",
            "USD 200,000 - 240,000 in the US; CAD 150,000 - 190,000 in Canada",
            "US: $200,000 - $240,000 USD, Canada: $150,000 - $190,000 CAD",
            "USD 200,000 - 240,000. Canada: CAD 150,000 - 190,000",
            "USD 200,000 - 240,000 in the US and CAD 150,000 - 190,000 in Canada",
            "Based in Toronto. Our head office is in San Francisco. Pay: CAD 150,000 - 190,000.",
            "Pay for people in the US:\n$200,000 - $240,000 USD\nPay for people in Canada:\n$150,000 - $190,000 CAD\nTotal rewards\nWe offer more.",
            "US roles: between $200,000 USD and $240,000 USD. Canada roles: between $150,000 CAD and $190,000 CAD.",
            "Canada: a minimum yearly salary of $150,000 CAD, a midpoint of $170,000, and a maximum salary of $190,000 CAD.",
            "Canada pay range: $150,000 - $190,000 per year",
            "Yearly base pay (excluding equity and bonus): $150,000 - $190,000 CAD",
        ] {
            assert_eq!(select(text_pay(text)), Some(canada.clone()), "{text}");
        }
        assert_eq!(text_pay("Pay: $150,000 - $190,000")[0]["currency"], "");
        let total = text_pay("On-target earnings: CA$200,000 - CA$240,000 OTE");
        assert_eq!(total[0]["basis"], "total");
        assert_eq!(select(total), None);
    }

    #[test]
    fn pay_period_review_cases() {
        let mut failures = Vec::new();
        let yearly = Some((150000, 190000));
        let monthly = Some((144000, 180000));
        let hourly = Some((156000, 197600));
        let modest = Some((25000, 29000));
        for (text, expected) in [
            ("Monthly base salary: CAD 12,000 - 15,000", monthly),
            ("$75 - $95 (day shift)", None),
            ("$75 - $95. Join our weekly demo day.", None),
            (
                "Salary: $28,000 - $29,500. We hold weekly team meetings.",
                Some((28000, 29500)),
            ),
            ("$12,000 - $15,000 monthly, plus annual bonus", monthly),
            ("CAD 30,000 - 40,000 monthly", Some((360000, 480000))),
            (
                "We offer semi-monthly pay and a base salary of $150,000 - $190,000",
                yearly,
            ),
            ("Salary: €25,000 - €29,000", modest),
            ("$150,000 - $190,000, an equal opportunity employer", yearly),
            ("$150,000 - $190,000, a competitive package", yearly),
            ("$150,000 - $190,000 - a great chance", yearly),
            ("$150,000 - $190,000, a weekly team lunch", yearly),
            ("$150,000 - $190,000 / OTE", yearly),
            ("$150,000 - $190,000 per location", yearly),
            ("$12,000 - $15,000 monthly plus bonus", monthly),
            ("$12,000 - $15,000 monthly base", monthly),
            ("$12,000 - $15,000 monthly depending on experience", monthly),
            ("$75 - $95 hourly DOE", hourly),
            ("$75 - $95 hr", hourly),
            ("$75 - $95 hour", hourly),
            ("$75 - $95/hrs", hourly),
            (
                "We run a monthly compensation review, the range is $150,000 - $190,000",
                yearly,
            ),
            (
                "Our weekly pay cycle applies to the range $150,000 - $190,000",
                yearly,
            ),
            (
                "We run a monthly compensation review, the range is $25,000 - $29,000",
                modest,
            ),
            (
                "Our weekly pay cycle applies to the range $25,000 - $29,000",
                modest,
            ),
            (
                "We offer semi-monthly pay and a base salary of $25,000 - $29,000",
                modest,
            ),
            ("Hourly rate: $75 - $95", hourly),
            ("Weekly pay: $2,500 - $3,500", Some((130000, 182000))),
            ("Daily rate: €400 - €600", Some((104000, 156000))),
            ("$400 - $600 per day", Some((104000, 156000))),
            ("$2,500 - $3,500 weekly", Some((130000, 182000))),
            ("$2,500 - $3,500 / week", Some((130000, 182000))),
            ("$12,000 - $15,000 per project", None),
            ("Annual salary: $25,000 - $29,000", modest),
            ("$25,000 - $29,000 per year", modest),
            ("$1,000 - $1,500 weekly wellness allowance", None),
            (
                "Monthly salary range (gross): €4,000 - €5,500",
                Some((48000, 66000)),
            ),
            ("$25,000 - $29,000 / OTE", modest),
            (
                "$28,000 - $29,500, a weekly team lunch",
                Some((28000, 29500)),
            ),
            (
                "$28,000 - $29,500 Weekly team lunches",
                Some((28000, 29500)),
            ),
            ("Bi-weekly pay: $4,000 - $5,000", None),
            ("Weekly hours: 40. Salary: $25,000 - $29,000", modest),
            ("Monthly bonus, salary $25,000 - $29,000", modest),
        ] {
            let actual: Vec<_> = text_pay(text)
                .iter()
                .map(|p| (p["low"].as_i64().unwrap(), p["high"].as_i64().unwrap()))
                .collect();
            if actual.as_slice() != expected.as_slice() {
                failures.push(format!("{text:?}: expected {expected:?}, got {actual:?}"));
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }

    #[test]
    fn yearly_ranges_and_punctuated_periods_keep_their_amounts() {
        let yearly = json!([[150000, 190000]]);
        let monthly = json!([[144000, 180000]]);
        let mut failures = Vec::new();
        for (text, expected) in [
            (
                "The annual salary range in the U.S. is $150,000 - $190,000",
                yearly.clone(),
            ),
            ("Annual salary range:\n$150,000 - $190,000", yearly.clone()),
            (
                "We hold daily standups. Salary: $150,000 - $190,000",
                yearly.clone(),
            ),
            (
                "Annual bonus. Base salary: CAD 150,000 - 190,000",
                yearly.clone(),
            ),
            (
                "Yearly: CAD 150,000 - 190,000, USD 160,000 - 200,000",
                json!([[150000, 190000], [160000, 200000]]),
            ),
            ("Base and bonus: $150,000 - $190,000", yearly.clone()),
            ("(CAD 12,000 - 15,000) per month", monthly.clone()),
            ("CAD 12,000 - 15,000, monthly", monthly.clone()),
            ("$75 - $95, hourly", json!([[156000, 197600]])),
            ("$150,000 - $190,000 per calendar year", yearly.clone()),
            ("$150,000 - $190,000 per-year", yearly.clone()),
            ("Monthly gross salary: CAD 12,000 - 15,000", monthly.clone()),
            (
                "The monthly net salary will be CAD 12,000 - 15,000",
                monthly.clone(),
            ),
            (
                "Monthly salary starting at CAD 12,000 - 15,000",
                monthly.clone(),
            ),
            ("CAD 12,000 - 15,000; monthly", monthly.clone()),
            ("CAD 12,000 - 15,000 | Monthly", monthly.clone()),
            ("Monthly salary. CAD 12,000 - 15,000", monthly.clone()),
            ("Monthly salary:\nCAD 12,000 - 15,000", monthly.clone()),
            ("CAD 12,000 - 15,000\nMonthly", monthly),
            ("$150,000 - $190,000 (day shift)", yearly.clone()),
            ("$150,000 - $190,000, weekly team lunch", yearly.clone()),
            (
                "Salary paid bi-weekly.\n$150,000 - $190,000",
                yearly.clone(),
            ),
            (
                "Monthly bonus CAD 500, salary CAD 150,000 - 190,000",
                yearly,
            ),
            // "day" describes a shift. The range alone is below the yearly minimum.
            ("$75 - $95 (day shift)", json!([])),
            ("$75 - $95. Join our weekly demo day.", json!([])),
            (
                "Salary: $28,000 - $29,500. We hold weekly team meetings.",
                json!([[28000, 29500]]),
            ),
            (
                "$12,000 - $15,000 monthly, plus annual bonus",
                json!([[144000, 180000]]),
            ),
            ("CAD 30,000 - 40,000 monthly", json!([[360000, 480000]])),
            (
                "We offer semi-monthly pay and a base salary of $150,000 - $190,000",
                json!([[150000, 190000]]),
            ),
            (
                "Weekly pay, base salary $150,000 - $190,000",
                json!([[150000, 190000]]),
            ),
            ("Salary: €25,000 - €29,000", json!([[25000, 29000]])),
            ("€2,000 - €2,800 gross monthly", json!([[24000, 33600]])),
            (
                "Hourly rate: $75 - $95 with annual bonus",
                json!([[156000, 197600]]),
            ),
            ("$25,000 - $30,000, monthly", json!([[300000, 360000]])),
            ("$25,000 - $29,999, monthly", json!([[300000, 359988]])),
            (
                "Monthly gross salary CAD 30,000 - 40,000",
                json!([[360000, 480000]]),
            ),
            ("CAD 30,000 - 40,000/month", json!([[360000, 480000]])),
            ("CAD 12,000 - 15,000", json!([[12000, 15000]])),
            ("CAD 12,000 - 15,000, hourly", json!([])),
            (
                "Monthly salary.\nOther details.\nCAD 12,000 - 15,000",
                json!([[12000, 15000]]),
            ),
        ] {
            let actual = Value::Array(
                text_pay(text)
                    .iter()
                    .map(|p| json!([p["low"], p["high"]]))
                    .collect(),
            );
            if actual != expected {
                failures.push(format!("{text:?}: expected {expected}, got {actual}"));
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }

    #[test]
    fn unrelated_schedules_and_sentence_boundaries_do_not_rescale_pay() {
        for text in [
            "Daily standups and weekly meetings, base salary CAD 150,000 - 190,000",
            "Monthly bonus. Salary CAD 150,000 - 190,000",
            "Monthly bonus CAD 500. Base salary CAD 150,000 - 190,000",
            "Salary CAD 150,000 - 190,000. Monthly meetings.",
            "Salary CAD 150,000 - 190,000\nMonthly",
            "Salary CAD 150,000 - 190,000, weekly standups",
        ] {
            let pay = text_pay(text);
            assert_eq!(pay.len(), 1, "{text}");
            assert_eq!(pay[0]["low"], 150000, "{text}");
            assert_eq!(pay[0]["high"], 190000, "{text}");
        }
        let pay = text_pay("CAD 12,000 - 15,000 — monthly");
        assert_eq!(pay[0]["low"], 144000);
        assert_eq!(pay[0]["high"], 180000);
    }

    #[test]
    fn salary_period_belongs_to_one_range() {
        for (text, low, high) in [
            ("Monthly base salary: CAD 12,000 - 15,000", 144000, 180000),
            ("Hourly US$50 - US$75", 104000, 156000),
            ("Daily €400 - €500", 104000, 130000),
            ("Weekly £2000 - £3000", 104000, 156000),
            ("Annual CA$150k - CA$190k", 150000, 190000),
            (
                "Monthly bonus CAD 1,000 - 2,000 and yearly salary CAD 150,000 - 190,000",
                150000,
                190000,
            ),
            (
                "Monthly bonus CAD 500 and yearly salary CAD 150,000 - 190,000",
                150000,
                190000,
            ),
            ("Yearly pay CAD 12,000 - 15,000 per month", 144000, 180000),
            ("Monthly CAD 144,000 - 180,000 per year", 144000, 180000),
            (
                "Monthly bonus CAD 500, salary CAD 12,000 - 15,000",
                12000,
                15000,
            ),
            ("Monthly or yearly CAD 12,000 - 15,000", 12000, 15000),
            ("Monthly: CAD 30,000 - 40,000", 360000, 480000),
            ("Monthly salary: CAD 30,000 - 40,000 per year", 30000, 40000),
            ("CAD 30,000 - 40,000\nMonthly", 30000, 40000),
            ("CAD 30,000 - 40,000 monthly before taxes", 360000, 480000),
            ("Semi-monthly pay CAD 30,000 - 40,000", 30000, 40000),
            ("Bi-weekly salary CAD 30,000 - 40,000", 30000, 40000),
        ] {
            let pay = text_pay(text);
            assert_eq!(pay.len(), 1, "{text}");
            assert_eq!(
                (&pay[0]["low"], &pay[0]["high"]),
                (&json!(low), &json!(high)),
                "{text}"
            );
        }
        let list = text_pay("Monthly CAD 12,000 - 15,000, CAD 16,000 - 18,000");
        assert_eq!(list.len(), 2);
        assert_eq!(
            (&list[0]["low"], &list[0]["high"]),
            (&json!(144000), &json!(180000))
        );
        assert_eq!(
            (&list[1]["low"], &list[1]["high"]),
            (&json!(16000), &json!(18000))
        );
        for text in [
            "CAD 12,000 - 15,000 per quarter",
            "CAD 12,000 - 15,000 a quarter",
            "CAD 12,000 - 15,000 an interval",
            "CAD 12,000 - 15,000/quarter",
        ] {
            assert!(text_pay(text).is_empty(), "{text}");
        }
    }

    #[test]
    fn counts_equity_and_budgets_are_not_salary() {
        for text in [
            "We serve 50,000 - 90,000 users in 2024-2026 and raised $20 - $30 million.",
            "New hire equity: $16,000 - $24,000 USD",
            "A budget of $15,000 USD and $20,000 USD for travel",
            "We serve 10,000 to 20,000 customers in CAD markets",
            "A team of 10,000 to 20,000 happy people, paid in USD",
        ] {
            assert!(text_pay(text).is_empty(), "{text}");
        }
        assert_eq!(
            text_pay("Yearly pay in CAD: 150,000 to 190,000. People like it here.").len(),
            1
        );
    }

    #[test]
    fn a_salary_label_shows_the_range_after_the_word_equity() {
        for text in [
            "We offer equity and the salary range is $150,000 - $190,000 CAD",
            "In addition to equity, the base salary is $150,000 - $190,000 CAD",
            "Benefits: equity, salary range: $150,000 - $190,000 CAD",
            "Equity for all. Equity and base pay of CAD 150,000 to 190,000",
            "Equity plus base salary: $150,000 - $190,000 CAD",
        ] {
            assert_eq!(text_pay(text).len(), 1, "{text}");
        }
        // The amounts are still the equity's, or one payment's.
        for text in [
            "Competitive salary and equity: $16,000 - $24,000",
            "Equity on top of your salary: $16,000 - $24,000",
            "Equity in addition to the base salary: $16,000 - $24,000",
            "Equity (on top of salary): $16,000 - $24,000",
            "Equity based on salary: $16,000 - $24,000",
            "Equity worth a share of base pay: $16,000 - $24,000",
            "Equity compensation: $16,000 - $24,000",
            "Sign-on bonus and salary: $16,000 - $24,000",
            "Equity refresh for your salary band: $16,000 - $24,000",
        ] {
            assert!(text_pay(text).is_empty(), "{text}");
        }
    }

    #[test]
    fn with_two_countries_in_the_label_the_text_can_tie_the_job_to_one() {
        let canada = rules::country("CA").unwrap();
        let us = rules::country("US").unwrap();
        let label = "Remote - US; Toronto, Canada";
        for text in [
            "This role is based in San Francisco, CA.",
            "The position is located in the United States.",
            "This is a US-based role.",
        ] {
            let job = row(label, "remote", text);
            let got = place_ok(&job, canada, "remote", "remote");
            assert!(!got.0 && got.1.starts_with(ASK_FIRST), "{text}: {got:?}");
            assert!(place_ok(&job, us, "remote", "remote").0, "{text}");
            // One country in the label: the sentence about the office stays unread.
            let one = row("Remote - Canada", "remote", text);
            assert!(place_ok(&one, canada, "remote", "remote").0, "{text}");
        }
        for text in [
            "",
            "This role is based in Toronto, Canada or New York, NY.",
            "This role is based in New York, but candidates in Canada are welcome to apply.",
            "This role is based in a hybrid team.",
            "This role is not based in the US.",
            "This is a remote-based role.",
            "Our company is based in the United States.",
            "The role is based in the US. The position is based in Canada for Canadians.",
        ] {
            let job = row(label, "remote", text);
            assert!(place_ok(&job, canada, "remote", "remote").0, "{text}");
        }
    }

    #[test]
    fn long_nonpay_lines_have_bounded_parse_cost() {
        use std::time::{Duration, Instant};

        // Build the regex once before timing the cases.
        assert_eq!(text_pay("Salary: CAD 150,000 - 190,000").len(), 1);
        for text in [
            "7".repeat(200_000),
            "7,".repeat(100_000),
            "777,".repeat(50_000),
            format!("7{}", " ".repeat(200_000)),
            "$7 ".repeat(60_000),
        ] {
            let start = Instant::now();
            assert!(text_pay(&text[..text.len() / 8]).is_empty());
            let short = start.elapsed().max(Duration::from_millis(50));
            let start = Instant::now();
            assert!(text_pay(&text).is_empty());
            assert!(
                start.elapsed() < short * 24,
                "long nonpay line took too long"
            );
        }
    }

    #[test]
    fn an_education_quote_keeps_the_degree_and_its_context() {
        let long = format!("{}PhD in Physics required", "word ".repeat(400));
        assert!(education(&long)["quote"].as_str().unwrap().contains("PhD"));
        for (text, quote) in [
            (
                "Preferred Skills & Abilities\n- PhD in Statistics",
                "Preferred Skills & Abilities: PhD in Statistics",
            ),
            (
                "Ph.D. in Computer Science preferred, or 5 years of experience",
                "Ph.D. in Computer Science preferred, or 5 years of experience",
            ),
        ] {
            assert_eq!(education(text)["quote"], quote);
        }
    }

    #[test]
    fn education_uses_the_lowest_required_level_across_posting_formats() {
        let cases: Vec<(String, usize)> = serde_json::from_str(include_str!(
            "../../tests/fixtures/profession-education-2088.json"
        ))
        .unwrap();
        for (text, level) in cases {
            assert_eq!(education(&text)["level"], level, "{text}");
        }
    }

    #[test]
    fn hiring_posts_require_a_matching_role_and_keep_the_place() {
        let canada = rules::country("CA").unwrap();
        let meanings = [Meaning {
            name: "AI Engineer".into(),
            titles: vec!["ai engineer".into(), "eval".into()],
            soc: String::new(),
            slug: "ai".into(),
        }];
        let post =
            |text: &str| json!({"company":"Synthetic","text":text,"url":"https://example.com/1"});
        let open = |reply| rows(&reply, &meanings, &BTreeMap::new(), canada, "remote").unwrap();
        let good = "Synthetic | AI Engineer | Remote (Canada) | Full-time\nWe build tools.";
        let result = open(json!({"hn":[post(good)], "postings":[]}));
        assert_eq!(result.len(), 1);
        assert_eq!(result[0]["open_here"], true);
        for place in [
            "San Francisco | ONSITE",
            "Remote (US only)",
            "Berlin | REMOTE (EU)",
        ] {
            let line = format!("Synthetic | AI Engineer | {place} | Full-time");
            let result = open(json!({"hn":[post(line.as_str())], "postings":[]}));
            assert_eq!(result.len(), 1, "{place}");
            assert_eq!(result[0]["open_here"], false, "{place}");
        }
        for text in [
            "SEEKING WORK | Remote\nI am an AI engineer.\nResume: https://example.com",
            "Synthetic | Account Executive | Remote (Canada)\nYou sell our platform to AI engineers.",
            "Synthetic | Product Designer | Remote (Canada)\nYou work closely with our AI engineers.",
        ] {
            assert!(open(json!({"hn":[post(text)], "postings":[]})).is_empty(), "{text}");
        }
        for title in [
            "Retrieval Engineer",
            "Email Engineer",
            "AI Engineer Intern",
            "Recruiter, AI Engineers",
            "AI Engineer Sales Lead",
        ] {
            assert!(
                open(json!({"hn":[], "postings":[{"title":title}]})).is_empty(),
                "{title}"
            );
        }
        let posting = json!({"title":"LLM evals engineer","company":"Synthetic",
            "url":"https://example.com/1","location":"Remote - Canada","source":"synthetic"});
        assert_eq!(open(json!({"hn":[], "postings":[posting]})).len(), 1);
    }

    // #1223: the tests below name inputs the Python rules misread. The native
    // answer differs from the Python one on purpose.

    fn titles_kept(titles: &[&str]) -> Vec<String> {
        let meanings = [Meaning {
            name: "Work".into(),
            titles: ["data scientist", "machine learning engineer", "ai engineer"]
                .map(String::from)
                .to_vec(),
            soc: String::new(),
            slug: "work".into(),
        }];
        let postings: Vec<_> = titles
            .iter()
            .enumerate()
            .map(|(i, title)| {
                json!({"title":title,"company":"Sample","url":format!("https://example.com/{i}"),
                    "location":"Canada","workplace":"remote","text":""})
            })
            .collect();
        let canada = rules::country("CA").unwrap();
        let reply = json!({"postings":postings,"hn":[]});
        rows(&reply, &meanings, &BTreeMap::new(), canada, "any")
            .unwrap()
            .iter()
            .map(|row| field(row, "title").to_owned())
            .collect()
    }

    #[test]
    fn a_team_named_after_a_separator_is_not_another_job() {
        let kept = [
            "Data Scientist, Marketing",
            "Machine Learning Engineer, Sales Platform",
            "AI Engineer (Customer Success)",
            "AI Engineer - Marketing",
        ];
        let dropped = [
            "AI Engineer Sales Lead",
            "Marketing Data Scientist",
            "Data Scientist, Intern",
            "AI Engineer - Recruiter",
            "Sales, AI Engineer",
        ];
        assert_eq!(titles_kept(&kept), kept);
        assert_eq!(titles_kept(&dropped), Vec::<String>::new());
    }

    #[test]
    fn a_job_title_inside_a_link_is_not_an_opening() {
        let phrases = compile(r"(?<!\w)ai[\s/-]+engineer(?!\w)", true);
        let post =
            |text: &str| json!({"company":"Sample","url":"https://news.example.com/1","text":text});
        let link = post("Sample | Remote\nRead https://example.com/blog/ai-engineer today");
        assert_eq!(hn_post(&link, &phrases), None);
        let both = post("Sample | Remote\nhttps://example.com/ai-engineer\nAI Engineer | Canada");
        assert_eq!(hn_post(&both, &phrases).unwrap()["title"], "AI Engineer");
    }

    #[test]
    fn a_bare_required_degree_is_read_and_a_time_or_a_name_is_not() {
        for (text, level) in [
            ("BS required", 2),
            ("BA is required", 2),
            ("MS required", 3),
            ("Join us at 6 p.m. a few days a week", 0),
            ("Ask for Dr. M. A. Jones", 0),
            ("M.S. in Computer Science", 3),
            ("B.A. or equivalent experience required", 0),
        ] {
            assert_eq!(education(text)["level"], level, "{text}");
        }
    }

    #[test]
    fn a_later_sentence_that_welcomes_your_country_opens_the_job() {
        let canada = rules::country("CA").unwrap();
        for welcome in [
            "US residents only. Canadian applicants are welcome.",
            "US residents only. Candidates in Canada are also eligible.",
            "US residents only. Canadian applicants are also welcome.",
            "US residents only. Canadian candidates are welcome to apply.",
        ] {
            assert_eq!(eligible(welcome, canada, false), "", "{welcome}");
        }
        for closed in [
            "US residents only.",
            "US residents only. No Canadian applicants are eligible.",
            "US residents only. Canadian applicants are not eligible.",
            "US residents only. German applicants are welcome.",
            "US residents only. Canadian applicants are welcome to apply for other roles.",
        ] {
            assert_ne!(eligible(closed, canada, false), "", "{closed}");
        }
    }
}
