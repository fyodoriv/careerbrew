//! US-130. The log is authoritative. The plan is published last and records
//! how many answers this data folder has finished applying.
use crate::{
    cards,
    fsrs::{self, CardState},
    write_json, Result, TutorError,
};
use careerbrew_setup::value::{from_canon, to_canon};
use chrono::{DateTime, Datelike, Duration, FixedOffset, NaiveDate};
use serde_json::{json, Value};
use std::path::Path;

type Time = DateTime<FixedOffset>;
const LOG: &str = "tutor/study-log.jsonl";
const MODEL: &str = "tutor/study-model.json";
const STATE: &str = "tutor/study-state.json";
const PLAN: &str = "tutor/study-plan.json";
const GROUPS: [&str; 4] = ["screen", "behavioral", "design", "coding"];
const START: [f64; 4] = [0., 1., 0., 0.];

fn damaged(path: &str) -> TutorError {
    TutorError::value(format!("US-130: check {path} before continuing."))
}
fn invalid() -> TutorError {
    damaged(LOG)
}
fn read(root: &Path, file: &str, default: Value) -> Result<Value> {
    crate::context()?
        .store()
        .read_json(&root.join(file), to_canon(&default), false)
        .map(|v| from_canon(&v))
        .map_err(|_| damaged(file))
}
fn append(root: &Path, row: &Value) -> Result<()> {
    crate::context()?
        .store()
        .append_checked_jsonl(&root.join(LOG), &[to_canon(row)])
        .map_err(|_| invalid())?;
    Ok(())
}
fn round(p: f64) -> f64 {
    (p * 10000.).round() / 10000.
}
fn predict(w: [f64; 4], x: [f64; 4]) -> f64 {
    let z = w.iter().zip(x).map(|(a, b)| a * b).sum::<f64>();
    (1. / (1. + (-z).exp())).clamp(0.01, 0.99)
}
struct Pair {
    ask: Value,
    answer: Value,
    at: Time,
    y: f64,
}
struct Session {
    done: Vec<Pair>,
    closed: Vec<String>,
    open: Option<Value>,
    w: [f64; 4],
    at: Time,
    start: Option<NaiveDate>,
}
fn time(row: &Value) -> Result<Time> {
    row["at"]
        .as_str()
        .ok_or_else(invalid)?
        .parse()
        .map_err(|_| invalid())
}
fn vector(v: &Value) -> Result<[f64; 4]> {
    serde_json::from_value(v.clone()).map_err(|_| invalid())
}
impl Session {
    fn question_id(&self) -> String {
        format!("s{}", self.done.len() + self.closed.len() + 1)
    }

    fn load_start(&mut self, root: &Path) -> Result<()> {
        let settings = read(root, "jobs/search.json", json!({}))?;
        self.start = settings["started"]
            .as_str()
            .map(str::parse)
            .transpose()
            .map_err(|_| damaged("jobs/search.json"))?;
        Ok(())
    }

    fn load(root: &Path, at: Time) -> Result<Self> {
        let mut s = Self {
            done: vec![],
            closed: vec![],
            open: None,
            w: START,
            at,
            start: None,
        };
        let rows = crate::context()?
            .store()
            .read_jsonl(&root.join(LOG), false)
            .map_err(|_| invalid())?;
        for raw in rows {
            let row = from_canon(&raw);
            time(&row)?;
            if row["id"] != s.question_id() {
                return Err(invalid());
            }
            if row["kind"] == "ask" && s.open.is_none() {
                vector(&row["x"])?;
                let key = row["item"].as_str().ok_or_else(invalid)?;
                if !matches!(key.split_once(':'),Some(("card"|"screen",id)) if !id.is_empty())
                    || !GROUPS.iter().any(|g| row["group"] == *g)
                    || ["p", "p_fsrs"]
                        .iter()
                        .any(|k| !row[*k].as_f64().is_some_and(|p| (0.0..=1.0).contains(&p)))
                {
                    return Err(invalid());
                }
                s.open = Some(row);
            } else if row["kind"] == "answer" {
                s.record(row)?
            } else if row["kind"] == "close"
                && row["reason"]
                    .as_str()
                    .is_some_and(|r| !r.trim().is_empty() && r.len() <= 256)
                && s.open.take().is_some()
            {
                s.closed.push(s.question_id());
            } else {
                return Err(invalid());
            }
        }
        Ok(s)
    }
    fn record(&mut self, answer: Value) -> Result<()> {
        let ask = self.open.take().ok_or_else(invalid)?;
        let y = if answer["correct"].as_bool().ok_or_else(invalid)? {
            1.
        } else {
            0.
        };
        let x = vector(&ask["x"])?;
        let err = y - predict(self.w, x);
        for (w, feature) in self.w.iter_mut().zip(x) {
            *w = ((*w + 0.05 * err * feature) * 1e6).round() / 1e6;
        }
        self.done.push(Pair {
            ask,
            at: time(&answer)?,
            answer,
            y,
        });
        Ok(())
    }
    fn model(&self) -> Value {
        json!({"n":self.done.len(),"w":self.w})
    }

    fn rate(&self, g: &str) -> f64 {
        let mut hits = 1.;
        let mut total = 2.;
        for r in &self.done {
            if r.ask["group"] == g && r.at >= self.at - Duration::days(30) {
                hits += r.y;
                total += 1.;
            }
        }
        hits / total
    }
    fn plan(&self) -> Value {
        let day = self.start.map(|d| (self.at.date_naive() - d).num_days());
        let (phase, mix) = match day {
            Some(50..) => ("loops", [15., 20., 35., 30.]),
            Some(15..) => ("applying", [30., 20., 30., 20.]),
            _ => ("screen-first", [60., 20., 10., 10.]),
        };
        let week: Vec<_> = self
            .done
            .iter()
            .filter(|r| r.at > self.at - Duration::days(7))
            .collect();
        let weights = std::array::from_fn::<_, 4, _>(|i| mix[i] * (2. - self.rate(GROUPS[i])));
        let mut plan =
            json!({"phase":day.map(|_|phase),"n":self.done.len(),"target":{},"share_week":{}});
        for (g, w) in GROUPS.iter().zip(weights) {
            plan["target"][*g] = json!(round(w / weights.iter().sum::<f64>()));
            plan["share_week"][*g] = json!(
                week.iter().filter(|r| r.ask["group"] == *g).count() as f64
                    / week.len().max(1) as f64
            );
        }
        plan
    }
    fn stats(&self) -> Value {
        let n = self.done.len();
        let score = |key: &str| {
            self.done
                .iter()
                .map(|r| (r.ask[key].as_f64().unwrap() - r.y).powi(2))
                .sum::<f64>()
                / n as f64
        };
        let mut out = json!({"answered":n,"open":usize::from(self.open.is_some()),"model":self.model(),"plan":self.plan(),"reasons":{}});
        let reviews: Vec<_> = self
            .done
            .iter()
            .filter(|r| r.ask["answers_before"].as_u64().unwrap_or(0) > 0)
            .collect();
        out["reviews"] = json!(reviews.len());
        let seconds: u64 = self
            .done
            .iter()
            .filter(|r| {
                let d = r.at.with_timezone(self.at.offset()).date_naive();
                d.weekday().number_from_monday() <= 5
                    && (0..14).contains(&(self.at.date_naive() - d).num_days())
            })
            .filter_map(|r| r.answer["seconds"].as_u64())
            .sum();
        let mut metric = |k: &str, v: Option<Value>, reason: &str| {
            if v.is_none() {
                out["reasons"][k] = json!(reason);
            }
            out[k] = v.unwrap_or(Value::Null);
        };
        let reason = "Answer a question first.";
        metric("brier", (n > 0).then(|| json!(round(score("p")))), reason);
        metric(
            "brier_fsrs",
            (n > 0).then(|| json!(round(score("p_fsrs")))),
            reason,
        );
        metric(
            "skill",
            (n > 0 && score("p_fsrs") > 0.)
                .then(|| json!(round(1. - score("p") / score("p_fsrs")))),
            "Need a nonzero FSRS error.",
        );
        metric(
            "retention_at_review",
            (!reviews.is_empty()).then(|| {
                json!(round(
                    reviews.iter().map(|r| r.y).sum::<f64>() / reviews.len() as f64
                ))
            }),
            "Review an item first.",
        );
        metric(
            "reviews_week",
            (n > 0).then(|| {
                json!(self
                    .done
                    .iter()
                    .filter(|r| r.at > self.at - Duration::days(7) && r.at <= self.at)
                    .count())
            }),
            reason,
        );
        metric(
            "minutes_per_workday",
            (seconds > 0).then(|| json!(round(seconds as f64 / 600.))),
            "No timed weekday answers in the past 14 days.",
        );
        out
    }

    fn next(&mut self, root: &Path, public: &Path, screen: &Path) -> Result<Value> {
        if let Some(q) = &self.open {
            let (source, id) = q["item"].as_str().unwrap().split_once(':').unwrap();
            let item = if source == "screen" {
                prompts(screen)?.into_iter().find(|v| v["id"] == id)
            } else if cards::study_suspended(root)?.contains(id) {
                None
            } else {
                cards::study_cards(root, public)?.remove(id)
            };
            if let Some(item) = item {
                return Ok(Self::question(q.clone(), item, true));
            }
        }
        self.load_start(root)?;
        let states = screen_states(root)?;
        let mut pool = vec![];
        let suspended = cards::study_suspended(root)?;
        let deck = cards::study_states(root)?;
        for item in prompts(screen)? {
            let id = item["id"].as_str().ok_or_else(|| damaged("screen.yaml"))?;
            pool.push((
                format!("screen:{id}"),
                "screen",
                item.clone(),
                states.get(id).map(CardState::from_json).transpose()?,
            ));
        }
        for (id, item) in cards::study_cards(root, public)? {
            if suspended.contains(&id) {
                continue;
            }
            let group = match crate::text(item.get("topic")).to_lowercase().as_str() {
                "behavioral" | "behavioural" | "leadership" | "lead" => "behavioral",
                "design" | "system design" => "design",
                _ => "coding",
            };
            pool.push((format!("card:{id}"), group, item, deck.get(&id).cloned()));
        }
        if pool.is_empty() {
            return Err(TutorError::value("US-130: no matching study question. Add a card or run careerbrew cards unsuspend <id>."));
        }
        if let Some(q) = &self.open {
            let reason = if q["item"]
                .as_str()
                .and_then(|key| key.strip_prefix("card:"))
                .is_some_and(|id| suspended.contains(id))
            {
                "suspended"
            } else {
                "removed"
            };
            let id = self.question_id();
            append(
                root,
                &json!({"kind":"close","id":id,"at":self.at.to_rfc3339(),"reason":reason}),
            )?;
            self.closed.push(id);
            self.open = None;
        }
        let plan = self.plan();
        let gap =
            |g: &str| plan["target"][g].as_f64().unwrap() - plan["share_week"][g].as_f64().unwrap();
        let priority = |s: &Option<CardState>| match s {
            Some(c) if c.due <= self.at => 0,
            None => 1,
            _ => 2,
        };
        let (key, g, item, state) = pool
            .into_iter()
            .min_by(|a, b| {
                gap(b.1)
                    .total_cmp(&gap(a.1))
                    .then_with(|| priority(&a.3).cmp(&priority(&b.3)))
                    .then_with(|| {
                        a.3.as_ref()
                            .map(|c| c.due)
                            .cmp(&b.3.as_ref().map(|c| c.due))
                    })
            })
            .expect("nonempty pool");
        let mut streak = 0;
        let mut n = 0;
        let mut lapse = false;
        for r in self.done.iter().filter(|r| r.ask["item"] == key) {
            n += 1;
            if r.y > 0. {
                streak += 1;
            } else {
                lapse |= streak > 0;
                streak = 0;
            }
        }
        let p = state
            .as_ref()
            .filter(|s| s.stability.is_some())
            .map_or_else(|| self.rate(g), |s| fsrs::retrievability(s, self.at))
            .clamp(0.02, 0.98);
        let x = [
            1.,
            (p / (1. - p)).ln(),
            streak.min(3) as f64 / 3.,
            if lapse { 1. } else { 0. },
        ];
        let ask = json!({"kind":"ask","id":self.question_id(),"at":self.at.to_rfc3339(),"item":key,"source":if g=="screen"{"screen"}else{"card"},"group":g,"topic":item["topic"],"phase":plan["phase"],"answers_before":n,"p":round(predict(self.w,x)),"p_fsrs":round(p),"x":x});
        append(root, &ask)?;
        Ok(Self::question(ask, item, false))
    }
    fn question(mut q: Value, item: Value, repeat: bool) -> Value {
        q["repeat"] = json!(repeat);
        for k in ["question", "explain", "rubric", "answer"] {
            q[k] = item[k].clone();
        }
        q
    }
}
pub struct Grade<'a> {
    pub id: &'a str,
    pub correct: bool,
    pub confidence: i64,
    pub seconds: Option<i64>,
}

fn prompts(path: &Path) -> Result<Vec<Value>> {
    let bad = || damaged("screen.yaml");
    let data = crate::read_yaml_abs(path, json!({"items":[]})).map_err(|_| bad())?;
    data["items"].as_array().cloned().ok_or_else(bad)
}

fn screen_states(root: &Path) -> Result<Value> {
    let states = read(root, STATE, json!({}))?;
    for v in states.as_object().ok_or_else(|| damaged(STATE))?.values() {
        CardState::from_json(v).map_err(|_| damaged(STATE))?;
    }
    Ok(states)
}

fn finish(root: &Path, s: &Session) -> Result<()> {
    let Some(pair) = s.done.last() else {
        return Ok(());
    };
    let answer = &pair.answer;
    let (source, id) = pair.ask["item"].as_str().unwrap().split_once(':').unwrap();
    let next = CardState::from_json(&answer["next"]).map_err(|_| invalid())?;
    if source == "card" {
        let row = &answer["review"];
        if row["card"] != id
            || row["study_id"] != pair.ask["id"]
            || row["rating"] != answer["rating"]
        {
            return Err(invalid());
        }
        let files = cards::deck();
        let history = cards::reviews(root).map_err(|_| damaged(files.reviews))?;
        if history.iter().any(|r| !r.is_object()) {
            return Err(damaged(files.reviews));
        }
        if !history.iter().any(|r| r["study_id"] == row["study_id"]) {
            cards::publish(root, &files, &next, row, Some(&answer["previous"]))?;
        }
    } else {
        let mut states = screen_states(root)?;
        if states[id] != answer["next"] {
            states[id] = answer["next"].clone();
            write_json(root, STATE, &states)?;
        }
    }
    write_json(root, MODEL, &s.model())?;
    write_json(root, PLAN, &s.plan())
}

pub fn run(
    root: &Path,
    public: &Path,
    screen: &Path,
    stats: bool,
    grade: Option<Grade>,
) -> Result<Value> {
    let unknown = || TutorError::value("Unknown question. Run careerbrew study next.");
    if let Some(grade) = &grade {
        if !(1..=4).contains(&grade.confidence)
            || grade.seconds.is_some_and(|v| !(1..=14400).contains(&v))
        {
            return Err(TutorError::value(
                "Use confidence 1 to 4 and seconds 1 to 14400.",
            ));
        }
        if !root.join(LOG).exists() {
            return Err(unknown());
        }
    }
    let at = crate::now()
        .with_timezone(&crate::astimezone_zone())
        .fixed_offset();
    // The ordinary card reviewer holds this same directory across its writes.
    let _lock = if stats {
        None
    } else {
        Some(careerbrew_vault::lock::acquire_parent(&root.join(LOG))?)
    };
    let mut s = Session::load(root, at)?;
    if stats {
        s.load_start(root)?;
        return Ok(s.stats());
    }
    let model = read(root, MODEL, json!({"n":0,"w":START}))?;
    if vector(&model["w"]).is_err() || model["n"].as_u64().is_none_or(|n| n > s.done.len() as u64) {
        return Err(damaged(MODEL));
    }
    let plan = read(root, PLAN, json!({"n":0,"target":{},"share_week":{}}))?;
    let applied = plan["n"].as_u64().ok_or_else(|| damaged(PLAN))?;
    if applied > s.done.len() as u64
        || !plan["target"].is_object()
        || !plan["share_week"].is_object()
    {
        return Err(damaged(PLAN));
    }
    if applied < s.done.len() as u64 || grade.is_some() {
        s.load_start(root)?;
    }
    if applied < s.done.len() as u64 {
        finish(root, &s)?;
    }
    if grade
        .as_ref()
        .is_some_and(|g| s.closed.iter().any(|id| id == g.id))
    {
        return Err(TutorError::value(
            "This question was closed. Run careerbrew study next.",
        ));
    }
    let Some(grade) = grade else {
        return s.next(root, public, screen);
    };
    if s.done.iter().any(|p| p.ask["id"] == grade.id) {
        return Err(TutorError::value("This question already has an answer."));
    }
    let ask = s
        .open
        .as_ref()
        .filter(|q| q["id"] == grade.id)
        .ok_or_else(unknown)?;
    let rating = match (grade.correct, grade.confidence) {
        (false, _) => "again",
        (_, 4) => "easy",
        (_, 3) => "good",
        _ => "hard",
    };
    let (source, id) = ask["item"].as_str().unwrap().split_once(':').unwrap();
    let available = if source == "card" {
        cards::study_cards(root, public)?.contains_key(id)
    } else {
        prompts(screen)?.iter().any(|item| item["id"] == id)
    };
    if !available {
        return Err(TutorError::value(
            "Run careerbrew study next because this item is unavailable.",
        ));
    }
    let (next, review, previous) = if source == "card" {
        cards::study_suspended(root)?;
        cards::study_states(root)?;
        let (state, mut row, previous) = cards::prepare::<true>(
            root,
            &cards::deck(),
            ask["topic"].as_str().unwrap_or_default(),
            id,
            rating,
            at.to_utc().fixed_offset(),
            grade.seconds,
        )?;
        row["study_id"] = json!(grade.id);
        (state, row, previous)
    } else {
        let old = screen_states(root)?
            .get(id)
            .map(CardState::from_json)
            .transpose()?;
        (
            fsrs::fuzz(
                fsrs::next_state(old.as_ref(), fsrs::rating_of(rating)?, at)?,
                at,
            )?,
            Value::Null,
            Value::Null,
        )
    };
    let row = json!({"kind":"answer","id":grade.id,"correct":grade.correct,"confidence":grade.confidence,"seconds":grade.seconds,"rating":rating,"at":at.to_rfc3339(),"next":next.to_json(),"review":review,"previous":previous});
    append(root, &row)?;
    s.record(row)?;
    finish(root, &s)?;
    Ok(json!({"id":grade.id,"rating":rating,"due":next.due.to_rfc3339(),"plan":s.plan()}))
}
