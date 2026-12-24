//! `careerbrew.tutor.voice` and `cli.cmd_drill_speak`.
//!
//! Speech-to-text runs only the configured local command. The audio copy and
//! its temporary folder are removed after each call. The transcript stays in memory.
//! Practice records go through the [`Practice`] seam (rust-21 owns the native
//! teacher; the default backs onto the rust-20 tutor engine).

use crate::{data_root, field, py_str, repo_root, shlex, truthy, Error, Result};
use careerbrew_policy::text;
use careerbrew_vault::canon::Canon;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// A word that negates the cues after it in its clause (#770); any word
/// that ends in "n't" does too.
pub const NEGATIONS: [&str; 17] = [
    "no", "not", "never", "nothing", "none", "nor", "neither", "without", "cannot", "dont", "cant",
    "didnt", "doesnt", "isnt", "wasnt", "wont", "idk",
];
/// A word right after a cue that negates it: "I learned nothing".
pub const AFTER: [&str; 2] = ["nothing", "none"];
/// A word that ends a clause.
pub const JOINS: [&str; 5] = ["but", "and", "so", "then", "yet"];
/// The sources a confirmed voice attempt may name.
pub const SOURCES: [&str; 2] = ["audio", "typed"];

pub const STOP: [&str; 14] = [
    "about", "after", "their", "there", "these", "which", "would", "could", "should", "before",
    "least", "where", "while", "named",
];

fn voice_error(message: impl Into<String>) -> Error {
    Error::new("VoiceError", message)
}

/// The practice records voice grading reads and writes.
pub trait Practice {
    fn items(&self) -> Result<BTreeMap<String, Value>>;
    fn rubrics(&self) -> Result<BTreeMap<String, Value>>;
    fn record(
        &self,
        item: &str,
        met: &[String],
        seconds: Option<i64>,
        graded_by: &str,
    ) -> Result<Value>;
    fn feedback(&self, row: &Value) -> Result<Vec<String>>;
}

/// The rust-20 tutor engine over the data root and this checkout.
pub struct TutorPractice {
    root: PathBuf,
    repo: PathBuf,
    knowledge: Vec<(String, PathBuf)>,
    rubric_files: Vec<(String, PathBuf)>,
}

impl TutorPractice {
    pub fn open() -> Result<Self> {
        Self::open_at(repo_root())
    }

    /// The tutor over this checkout's banks and rubrics.
    pub fn open_at(repo: PathBuf) -> Result<Self> {
        let root = data_root()?;
        let knowledge = careerbrew_tutor::engine::resources(&root, &repo, "knowledge")?
            .into_iter()
            .filter(|(origin, _)| origin != "base")
            .collect();
        let rubric_files = careerbrew_tutor::engine::resources(&root, &repo, "rubrics")?;
        Ok(Self {
            root,
            repo,
            knowledge,
            rubric_files,
        })
    }

    /// Save under the lock that protects the caller's eligibility check.
    pub fn record_locked(
        &self,
        schedule: careerbrew_tutor::engine::LockedSchedule<'_>,
        item: &str,
        met: &[String],
        seconds: Option<i64>,
        graded_by: &str,
    ) -> Result<Value> {
        Ok(careerbrew_tutor::engine::record_locked(
            schedule,
            &self.repo,
            &self.knowledge,
            &self.rubric_files,
            item,
            met,
            careerbrew_tutor::engine::Attempt {
                seconds,
                at: careerbrew_tutor::engine::now(),
                graded_by,
            },
        )?)
    }

    /// The keys of item `id` in the order its file writes them.
    pub fn item_keys(&self, id: &str) -> Result<Vec<String>> {
        Ok(careerbrew_tutor::engine::item_keys(
            &self.root,
            &self.repo,
            &self.knowledge,
            id,
        )?)
    }

    /// `server.drill_view`'s item and its rubric's criteria (`id` and
    /// `text`): the next drill for a `level` target, or None when nothing
    /// is left. A rubric Python would fail on is an error.
    pub fn next_drill(&self, level: &str) -> Result<Option<(Value, Vec<Value>)>> {
        let topics = careerbrew_tutor::engine::target_topics(level);
        let Some(item) = careerbrew_tutor::engine::next_item(
            &self.root,
            &self.repo,
            &self.knowledge,
            &topics,
            careerbrew_tutor::engine::now(),
        )?
        else {
            return Ok(None);
        };
        let name = field(&item, "rubric").map(py_str).unwrap_or_default();
        let rows = self
            .rubrics()?
            .get(&name)
            .and_then(|rubric| field(rubric, "criteria"))
            .and_then(Value::as_array)
            .cloned()
            .ok_or_else(|| Error::key(&name))?;
        let criteria = rows
            .iter()
            .map(|row| match (field(row, "id"), field(row, "text")) {
                (Some(id), Some(text)) => Ok(json!({"id": id, "text": text})),
                _ => Err(Error::key("criteria")),
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(Some((item, criteria)))
    }
}

impl Practice for TutorPractice {
    fn items(&self) -> Result<BTreeMap<String, Value>> {
        Ok(careerbrew_tutor::engine::items(
            &self.root,
            &self.repo,
            &self.knowledge,
        )?)
    }

    fn rubrics(&self) -> Result<BTreeMap<String, Value>> {
        Ok(careerbrew_tutor::engine::rubrics(
            &self.root,
            &self.repo,
            &self.rubric_files,
        )?)
    }

    fn record(
        &self,
        item: &str,
        met: &[String],
        seconds: Option<i64>,
        graded_by: &str,
    ) -> Result<Value> {
        let schedule = careerbrew_tutor::engine::lock_schedule(&self.root)?;
        self.record_locked(schedule, item, met, seconds, graded_by)
    }

    fn feedback(&self, row: &Value) -> Result<Vec<String>> {
        Ok(careerbrew_tutor::engine::feedback(
            &self.root,
            &self.repo,
            &self.knowledge,
            &self.rubric_files,
            row,
        )?)
    }
}

fn setting(key: &str) -> Result<String> {
    let context = careerbrew_tutor::context()?;
    let settings = careerbrew_vault::settings::read_settings(&context.store())?;
    let settings = careerbrew_setup::value::from_canon(&settings);
    Ok(field(&settings, key)
        .filter(|value| truthy(Some(value)))
        .map(py_str)
        .unwrap_or_default())
}

/// `shutil.which(name)` over `PATH`.
pub fn which(name: &str) -> Option<PathBuf> {
    let path = std::env::var("PATH").unwrap_or_else(|_| "/bin:/usr/bin".into());
    for dir in path.split(':') {
        let dir = if dir.is_empty() { "." } else { dir };
        let candidate = Path::new(dir).join(name);
        let Ok(meta) = std::fs::metadata(&candidate) else {
            continue;
        };
        if meta.is_file() && meta.permissions().mode() & 0o111 != 0 {
            let ok = std::ffi::CString::new(candidate.to_string_lossy().as_bytes())
                .map(|raw| unsafe { libc::access(raw.as_ptr(), libc::X_OK) } == 0)
                .unwrap_or(false);
            if ok {
                return Some(candidate);
            }
        }
    }
    None
}

pub fn stt_command() -> Result<String> {
    let command = setting("stt_command")?;
    if !command.is_empty() {
        return Ok(command);
    }
    whisper_command(&setting("stt_model")?)
}

pub fn whisper_command(model: &str) -> Result<String> {
    if model.is_empty() {
        return Ok(String::new());
    }
    if which("whisper-cli").is_none() {
        return Err(voice_error("whisper-cli is not on PATH. Install whisper.cpp (brew install whisper-cpp) or fix PATH."));
    }
    let path = crate::expand_user(model);
    if !path.is_file() {
        return Err(voice_error("stt_model must point to an existing model file. Run `careerbrew config set stt_model <file>`."));
    }
    let expanded = crate::pure_path(&path.to_string_lossy());
    Ok(format!(
        "whisper-cli -nt -np -m {} -f {{audio}}",
        shlex::quote(&expanded)
    ))
}

struct Ran {
    code: i32,
    stdout: Vec<u8>,
    stderr: Vec<u8>,
}

/// `bytes.decode("utf-8")`, failing with Python's `UnicodeDecodeError` text.
pub fn decode_utf8(bytes: Vec<u8>) -> Result<String> {
    let error = match String::from_utf8(bytes) {
        Ok(text) => return Ok(text),
        Err(error) => error,
    };
    let bytes = error.as_bytes();
    let start = error.utf8_error().valid_up_to();
    let (length, reason) = match error.utf8_error().error_len() {
        None => (bytes.len() - start, "unexpected end of data"),
        Some(length) if matches!(bytes[start], 0x80..=0xC1 | 0xF5..=0xFF) => {
            (length, "invalid start byte")
        }
        Some(length) => (length, "invalid continuation byte"),
    };
    let message = if length == 1 {
        format!(
            "'utf-8' codec can't decode byte 0x{:02x} in position {start}: {reason}",
            bytes[start]
        )
    } else {
        format!(
            "'utf-8' codec can't decode bytes in position {start}-{}: {reason}",
            start + length - 1
        )
    };
    Err(Error::new("UnicodeDecodeError", message))
}

fn run(argv: &[String], limit: Duration) -> std::io::Result<Ran> {
    let mut child = Command::new(&argv[0])
        .args(&argv[1..])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let mut stdout = child.stdout.take().expect("piped stdout");
    let mut stderr = child.stderr.take().expect("piped stderr");
    let out = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = std::io::Read::read_to_end(&mut stdout, &mut bytes);
        bytes
    });
    let err = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = std::io::Read::read_to_end(&mut stderr, &mut bytes);
        bytes
    });
    let start = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if start.elapsed() > limit {
            let _ = child.kill();
            let _ = child.wait();
            return Err(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                "speech command timed out",
            ));
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    let stdout = out.join().unwrap_or_default();
    let stderr = err.join().unwrap_or_default();
    use std::os::unix::process::ExitStatusExt;
    let code = status
        .code()
        .unwrap_or_else(|| -status.signal().unwrap_or(0));
    Ok(Ran {
        code,
        stdout,
        stderr,
    })
}

fn suffix_lower(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    match name.rfind('.') {
        Some(at) if at > 0 && at + 1 < name.len() => name[at..].to_lowercase(),
        _ => String::new(),
    }
}

fn to_wav(src: &Path, tmp: &Path) -> Result<PathBuf> {
    if suffix_lower(src) == ".wav" || which("ffmpeg").is_none() {
        return Ok(src.to_path_buf());
    }
    let out = tmp.join("answer.wav");
    let argv = [
        "ffmpeg",
        "-loglevel",
        "error",
        "-y",
        "-i",
        &src.to_string_lossy(),
        "-ar",
        "16000",
        "-ac",
        "1",
        &out.to_string_lossy(),
    ]
    .map(str::to_owned);
    let done = run(&argv, Duration::from_secs(120))?;
    Ok(if done.code == 0 {
        out
    } else {
        src.to_path_buf()
    })
}

pub fn transcribe(audio: &Path) -> Result<String> {
    transcribe_with(audio, &stt_command()?)
}

/// Use the command validated by the caller before starting any child.
pub fn transcribe_with(audio: &Path, command: &str) -> Result<String> {
    if command.is_empty() {
        return Err(voice_error("no local speech-to-text engine: install whisper.cpp and run `careerbrew config set stt_model <path to ggml model>`, or type your answer with --text"));
    }
    if !audio.is_file() {
        return Err(voice_error(format!(
            "no audio file at {}",
            crate::pure_path(&audio.to_string_lossy())
        )));
    }
    let tmp = tempfile::Builder::new()
        .prefix("careerbrew-voice-")
        .tempdir()?;
    let done = {
        let wav = to_wav(audio, tmp.path())?;
        let wav = wav.to_string_lossy().into_owned();
        let argv = shlex::split(command)?
            .into_iter()
            .map(|part| part.replace("{audio}", &wav))
            .collect::<Vec<_>>();
        if argv.is_empty() {
            return Err(Error::new("IndexError", "list index out of range"));
        }
        match run(&argv, Duration::from_secs(300)) {
            // `subprocess.run(text=True)` decodes stdout, then stderr, before
            // the caller sees the exit code.
            Ok(done) => {
                let stdout = decode_utf8(done.stdout)?;
                decode_utf8(done.stderr)?;
                (done.code, stdout)
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Err(voice_error(format!(
                    "speech-to-text command not found: {} (check `careerbrew config`)",
                    argv[0]
                )));
            }
            Err(error) => return Err(error.into()),
        }
    };
    tmp.close()?;
    let (code, stdout) = done;
    if code != 0 {
        return Err(voice_error(format!(
            "speech-to-text failed (exit {code}); run the stt_command by hand to see why"
        )));
    }
    let bracket = regex::Regex::new(r"\[[^\]]*\]").expect("valid pattern");
    let joined = text::split(&bracket.replace_all(&stdout, " ")).join(" ");
    if joined.is_empty() {
        return Err(voice_error(
            "the transcript is empty; speak closer to the microphone, or type your answer",
        ));
    }
    Ok(joined)
}

pub fn cues(criterion: &Value) -> Vec<String> {
    if let Some(cues) = field(criterion, "cues").filter(|value| truthy(Some(value))) {
        let items = cues.as_array().cloned().unwrap_or_default();
        return items.iter().map(|cue| text::lower(&py_str(cue))).collect();
    }
    let words = regex::Regex::new(r"[a-z][a-z-]{4,}").expect("valid pattern");
    let body = text::lower(&field(criterion, "text").map(py_str).unwrap_or_default());
    words
        .find_iter(&body)
        .map(|found| found.as_str().to_owned())
        .filter(|word| !STOP.contains(&word.as_str()))
        .collect()
}

fn ascii_word(c: Option<char>) -> bool {
    c.is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
}

/// `_says`: the cue with word boundaries on its alphanumeric ends.
pub fn says(said: &str, cue: &str) -> bool {
    let pre = cue.chars().next().is_some_and(text::is_alnum);
    let post = cue.chars().last().is_some_and(text::is_alnum);
    let mut from = 0;
    while let Some(at) = said[from..].find(cue).map(|n| n + from) {
        let before = said[..at].chars().last();
        let after = said[at + cue.len()..].chars().next();
        if (!pre || !ascii_word(before)) && (!post || !ascii_word(after)) {
            return true;
        }
        let step = said[at..].chars().next().map_or(1, char::len_utf8);
        from = at + step;
        if from > said.len() {
            break;
        }
    }
    cue.is_empty()
}

/// `_norm`: lowercase, one apostrophe, and a hyphen read as a space.
fn norm(said: &str) -> String {
    text::lower(said).replace('\u{2019}', "'").replace('-', " ")
}

/// `clauses`: the answer split into clauses, each one its words joined by
/// one space. A clause ends at a joining word, or after a chunk that ends in
/// punctuation.
pub fn clauses(said: &str) -> Vec<String> {
    let word = regex::Regex::new(r"[a-z0-9%()^']+").expect("valid pattern");
    let normal = norm(said);
    let mut out = Vec::new();
    let mut words: Vec<&str> = Vec::new();
    for chunk in text::split(&normal) {
        for found in word.find_iter(chunk) {
            if JOINS.contains(&found.as_str()) {
                out.push(words.join(" "));
                words.clear();
            } else {
                words.push(found.as_str());
            }
        }
        if chunk.chars().last().is_some_and(|c| ".,;:!?".contains(c)) {
            out.push(words.join(" "));
            words.clear();
        }
    }
    out.push(words.join(" "));
    out
}

fn negates(word: &str) -> bool {
    NEGATIONS.contains(&word) || word.ends_with("n't")
}

/// `affirms`: the clause says the cue at least once with no negation on it.
pub fn affirms(clause: &str, cue: &str) -> bool {
    let cue = norm(cue);
    if cue.is_empty() {
        return false;
    }
    let pre = cue.chars().next().is_some_and(text::is_alnum);
    let post = cue.chars().last().is_some_and(text::is_alnum);
    let mut from = 0;
    while let Some(at) = clause[from..].find(&cue).map(|n| n + from) {
        let end = at + cue.len();
        let before = clause[..at].chars().last();
        let after = clause[end..].chars().next();
        if (!pre || !ascii_word(before)) && (!post || !ascii_word(after)) {
            let negated = text::split(&clause[..at]).into_iter().any(negates)
                || text::split(&clause[end..])
                    .first()
                    .is_some_and(|next| AFTER.contains(next));
            if !negated {
                return true;
            }
            from = end;
        } else {
            from = at + clause[at..].chars().next().map_or(1, char::len_utf8);
        }
        if from > clause.len() {
            break;
        }
    }
    false
}

fn rubric(practice: &dyn Practice, item_id: &str) -> Result<Value> {
    let items = practice.items()?;
    let Some(item) = items.get(item_id) else {
        return Err(Error::key(&format!(
            "unknown item {item_id} (see `careerbrew drill list`)"
        )));
    };
    let rubrics = practice.rubrics()?;
    let rubric_id = field(item, "rubric").map(py_str).unwrap_or_default();
    rubrics
        .get(&rubric_id)
        .cloned()
        .ok_or_else(|| Error::key(&rubric_id))
}

fn criteria(rubric: &Value) -> Vec<Value> {
    field(rubric, "criteria")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

pub fn grade(practice: &dyn Practice, item_id: &str, answer: &str) -> Result<Vec<String>> {
    let rubric = rubric(practice, item_id)?;
    Ok(grade_criteria(&criteria(&rubric), answer))
}

fn grade_criteria(all: &[Value], answer: &str) -> Vec<String> {
    let parts = clauses(answer);
    all.iter()
        .filter(|c| {
            cues(c)
                .iter()
                .any(|cue| parts.iter().any(|part| affirms(part, cue)))
        })
        .map(|c| field(c, "id").map(py_str).unwrap_or_default())
        .collect()
}

/// `answer`: a proposed grade for one spoken or typed answer; nothing is
/// recorded until [`confirm`] (#770).
pub fn answer(
    practice: &dyn Practice,
    item_id: &str,
    typed: Option<&str>,
    audio: Option<&Path>,
    seconds: Option<i64>,
) -> Result<Value> {
    let (said, source) = if let Some(audio) = audio {
        (transcribe(audio)?, "audio")
    } else if let Some(typed) = typed.filter(|t| !text::strip(t).is_empty()) {
        (typed.to_owned(), "typed")
    } else {
        return Err(voice_error(
            "give an answer: --audio <file> or --text <answer>",
        ));
    };
    let all = criteria(&rubric(practice, item_id)?);
    let (out, fields) = proposal(&all, item_id, said, source, seconds);
    careerbrew_tutor::emit(&data_root()?, "tutor.voice", fields)?;
    Ok(out)
}

/// Invocation-only answer and the content-free fields for its one event.
pub fn proposal(
    all: &[Value],
    item_id: &str,
    said: String,
    source: &'static str,
    seconds: Option<i64>,
) -> (Value, Vec<(&'static str, Canon)>) {
    let met = grade_criteria(all, &said);
    let missed = all
        .iter()
        .filter(|c| !met.contains(&field(c, "id").map(py_str).unwrap_or_default()))
        .collect::<Vec<_>>();
    let score = careerbrew_projects::python_round(met.len() as f64 / all.len() as f64, 3);
    let fields = vec![
        ("status", Canon::Str(source.into())),
        ("words", Canon::Int(text::split(&said).len().into())),
        ("score", Canon::Float(score)),
    ];
    let missed_ids = missed
        .iter()
        .map(|c| field(c, "id").map(py_str).unwrap_or_default())
        .collect::<Vec<_>>();
    let feedback = missed
        .iter()
        .map(|c| {
            format!(
                "Practice: {}",
                field(c, "text").map(py_str).unwrap_or_default()
            )
        })
        .collect::<Vec<_>>();
    (
        json!({
            "transcript": said, "source": source, "item": item_id, "met": met,
            "missed": missed_ids, "seconds": seconds, "recorded": false, "feedback": feedback,
        }),
        fields,
    )
}

/// `record_command`: the command that records a checked proposal.
pub fn record_command(item_id: &str, met: &[String], seconds: Option<i64>) -> String {
    let joined = met.join(",");
    let met = if joined.is_empty() { "\"\"" } else { &joined };
    let mut out = format!("careerbrew drill answer {item_id} --met {met}");
    if let Some(seconds) = seconds {
        out.push_str(&format!(" --seconds {seconds}"));
    }
    out
}

/// `confirm`: record a voice attempt with the criteria the person confirmed.
pub fn confirm(
    practice: &dyn Practice,
    item_id: &str,
    met: &[String],
    source: &str,
    seconds: Option<i64>,
) -> Result<Value> {
    if !SOURCES.contains(&source) {
        return Err(voice_error(format!(
            "source must be one of {}",
            SOURCES.join(", ")
        )));
    }
    let row = practice.record(item_id, met, seconds, &format!("voice-{source}"))?;
    let feedback = practice.feedback(&row)?;
    Ok(json!({"row": row, "feedback": feedback}))
}

/// `cli.cmd_drill_speak --aloud`: the system voice reads the question when
/// `say` is on PATH. Its exit code does not matter (`check=False`); after
/// 120 s the child is killed and the error is Python's `TimeoutExpired`.
pub fn read_aloud(prompt: &str) -> Result<()> {
    if which("say").is_none() {
        return Ok(());
    }
    let mut child = Command::new("say").arg(prompt).spawn()?;
    let start = Instant::now();
    loop {
        if child.try_wait()?.is_some() {
            return Ok(());
        }
        if start.elapsed() > Duration::from_secs(120) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(Error::new(
                "TimeoutExpired",
                format!(
                    "Command '[{}, {}]' timed out after 120 seconds",
                    crate::py_repr_str("say"),
                    crate::py_repr_str(prompt)
                ),
            ));
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// `cli.cmd_drill_speak` without the worked-lesson view: (exit code,
/// printed text).
pub fn drill_speak(
    practice: &dyn Practice,
    item_id: &str,
    typed: Option<&str>,
    audio: Option<&str>,
    seconds: Option<i64>,
    aloud: bool,
) -> Result<(i32, String)> {
    let terms = careerbrew_feed::sources::redaction_terms(&data_root()?)?;
    let mut printed = String::new();
    let mut say = |line: &str| {
        printed.push_str(&careerbrew_policy::redact(line, &terms));
        printed.push('\n');
    };
    let items = practice.items()?;
    let Some(item) = items.get(item_id) else {
        say(&format!(
            "unknown item {item_id} (see `careerbrew drill list`)"
        ));
        return Ok((1, printed));
    };
    let prompt = field(item, "prompt").map(py_str).unwrap_or_default();
    say(&format!("Question: {prompt}"));
    if aloud {
        read_aloud(&prompt)?;
    }
    let audio = audio.map(crate::expand_user);
    let out = match answer(practice, item_id, typed, audio.as_deref(), seconds) {
        Ok(out) => out,
        Err(error) if error.class == "VoiceError" => {
            say(&format!("error: {}", error.message));
            return Ok((1, printed));
        }
        Err(error) => return Err(error),
    };
    print_proposal(&out, item_id, seconds, say);
    Ok((0, printed))
}

pub fn print_proposal(out: &Value, item_id: &str, seconds: Option<i64>, mut say: impl FnMut(&str)) {
    if out["source"] == "audio" {
        say(&format!("Transcript: {}", py_str(&out["transcript"])));
    }
    let met = out["met"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .map(py_str)
        .collect::<Vec<_>>();
    let joined = met.join(", ");
    say(&format!(
        "Proposed: {}",
        if joined.is_empty() { "none" } else { &joined }
    ));
    for line in out["feedback"].as_array().cloned().unwrap_or_default() {
        say(&py_str(&line));
    }
    say("Not recorded: the keyword grade is a proposal. Check each criterion, then record it:");
    say(&format!("  {}", record_command(item_id, &met, seconds)));
}
