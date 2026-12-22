//! Lossless py-fsrs state codec and an f64 port of py-fsrs 6.3.2's scheduler
//! with the default parameters.
//!
//! The `fsrs` crate computes in f32, so its memory values differ from the
//! ones Python writes. This port is the one copy for the CLI and the web app.

use crate::{stamp_state, Result, TutorError};
use chrono::{DateTime, Duration, FixedOffset, Utc};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::Read;
use std::sync::{Mutex, PoisonError};

/// py-fsrs `DEFAULT_PARAMETERS`.
const W: [f64; 21] = [
    0.212, 1.2931, 2.3065, 8.2956, 6.4133, 0.8334, 3.0194, 0.001, 1.8722, 0.1666, 0.796, 1.4835,
    0.0614, 0.2629, 1.6483, 0.6014, 1.8729, 0.5425, 0.0912, 0.0658, 0.1542,
];
pub const DESIRED_RETENTION: f64 = 0.9;
pub const LEARNING_STEPS: [i64; 2] = [60, 600];
pub const RELEARNING_STEPS: [i64; 1] = [600];
pub const MAXIMUM_INTERVAL: i64 = 36_500;
pub const STABILITY_MIN: f64 = 0.001;
pub const DAY: i64 = 86_400;
const DAY_MICROS: i64 = DAY * 1_000_000;
/// py-fsrs `FUZZ_RANGES`: (start, end, factor).
const FUZZ_RANGES: [(f64, f64, f64); 3] = [
    (2.5, 7.0, 0.15),
    (7.0, 20.0, 0.1),
    (20.0, f64::INFINITY, 0.05),
];

/// Where `cards::review` and `engine::record` take py-fsrs's fuzz draw.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fuzz {
    /// py-fsrs's default `Scheduler()`: one `random()` draw per Review interval.
    Random,
    /// `Scheduler(enable_fuzzing=False)`, as the fixed differential vectors use.
    Off,
    /// One fixed draw in `[0, 1)` for every Review interval (a synthetic control).
    Draw(f64),
}

/// Process-scope fuzz source. Only the rust-20 synthetic transport changes
/// it, for its own invocation, as the Python oracle replaces `Scheduler`
/// for its process. Every other process keeps `Random` until it exits.
static FUZZ: Mutex<Fuzz> = Mutex::new(Fuzz::Random);

/// Set the process-scope fuzz source (see `FUZZ`).
pub fn set_fuzz(fuzz: Fuzz) {
    *FUZZ.lock().unwrap_or_else(PoisonError::into_inner) = fuzz;
}

fn fuzz_source() -> Fuzz {
    *FUZZ.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A uniform draw in `[0, 1)` with 53 random bits, like Python's `random()`.
pub fn random_unit() -> Result<f64> {
    let mut bytes = [0u8; 8];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut source| source.read_exact(&mut bytes))
        .map_err(|_| TutorError::new("OSError", "no random source for FSRS fuzz"))?;
    Ok((u64::from_le_bytes(bytes) >> 11) as f64 / (1u64 << 53) as f64)
}

/// py-fsrs `_get_fuzz_range`: the whole-day bounds around `days`.
pub fn fuzz_range(days: i64) -> (i64, i64) {
    let mut delta = 1.0;
    for (start, end, factor) in FUZZ_RANGES {
        delta += factor * ((days as f64).min(end) - start).max(0.0);
    }
    let max_ivl = ((days as f64 + delta).round_ties_even() as i64).min(MAXIMUM_INTERVAL);
    let min_ivl = ((days as f64 - delta).round_ties_even() as i64).max(2);
    (min_ivl.min(max_ivl), max_ivl)
}

/// py-fsrs `_get_fuzzed_interval` in whole days. An interval under 2.5 days
/// stays as it is. A draw near 1 can round to `max + 1`, as in py-fsrs.
pub fn fuzzed_days(days: i64, draw: f64) -> i64 {
    if (days as f64) < 2.5 {
        return days;
    }
    let (min_ivl, max_ivl) = fuzz_range(days);
    let value = draw * (max_ivl - min_ivl + 1) as f64 + min_ivl as f64;
    (value.round_ties_even() as i64).min(MAXIMUM_INTERVAL)
}

/// py-fsrs's fuzz step: a state that ends in Review gets its interval from
/// `at` fuzzed with the process-scope source (see `FUZZ`).
pub fn fuzz(state: CardState, at: DateTime<FixedOffset>) -> Result<CardState> {
    if state.phase != Phase::Review {
        return Ok(state);
    }
    let draw = match fuzz_source() {
        Fuzz::Off => return Ok(state),
        Fuzz::Draw(draw) => draw,
        Fuzz::Random => random_unit()?,
    };
    Ok(fuzz_with(state, at, draw))
}

/// `fuzz` with a draw the caller made.
pub fn fuzz_with(mut state: CardState, at: DateTime<FixedOffset>, draw: f64) -> CardState {
    // `timedelta.days` floors; a Review interval is whole days anyway.
    let days = whole_days(at, state.due);
    if state.phase == Phase::Review && (days as f64) >= 2.5 {
        state.due = at + Duration::days(fuzzed_days(days, draw));
    }
    state
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Learning,
    Review,
    Relearning,
}

impl Phase {
    pub fn code(self) -> u64 {
        match self {
            Phase::Learning => 1,
            Phase::Review => 2,
            Phase::Relearning => 3,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Phase::Learning => "Learning",
            Phase::Review => "Review",
            Phase::Relearning => "Relearning",
        }
    }

    fn from(value: u64) -> Result<Self> {
        match value {
            1 => Ok(Phase::Learning),
            2 => Ok(Phase::Review),
            3 => Ok(Phase::Relearning),
            _ => Err(TutorError::value("unknown FSRS state")),
        }
    }
}

#[derive(Clone, Debug)]
pub struct CardState {
    pub card_id: u64,
    pub phase: Phase,
    pub step: Option<usize>,
    pub stability: Option<f64>,
    pub difficulty: Option<f64>,
    pub due: DateTime<FixedOffset>,
    pub last_review: Option<DateTime<FixedOffset>>,
}

impl CardState {
    pub fn new(card_id: u64, at: DateTime<FixedOffset>) -> Self {
        Self {
            card_id,
            phase: Phase::Learning,
            step: Some(0),
            stability: None,
            difficulty: None,
            due: at,
            last_review: None,
        }
    }

    /// Match py-fsrs: allocate from wall-clock milliseconds and wait 1 ms so
    /// two cards created in one review batch cannot share an id. The supplied
    /// review clock still controls due and last_review.
    pub fn generated(at: DateTime<FixedOffset>) -> Self {
        let id = Utc::now().timestamp_millis() as u64;
        std::thread::sleep(std::time::Duration::from_millis(1));
        Self::new(id, at)
    }

    pub fn from_json(value: &Value) -> Result<Self> {
        let card_id = value
            .get("card_id")
            .and_then(Value::as_u64)
            .ok_or_else(|| TutorError::value("FSRS state lacks card_id"))?;
        let phase = Phase::from(
            value
                .get("state")
                .and_then(Value::as_u64)
                .ok_or_else(|| TutorError::value("FSRS state lacks state"))?,
        )?;
        let step = match value.get("step") {
            Some(Value::Null) => None,
            Some(Value::Number(number)) => Some(
                number
                    .as_u64()
                    .map(|step| step as usize)
                    .ok_or_else(|| TutorError::value("FSRS state has invalid step"))?,
            ),
            _ => return Err(TutorError::value("FSRS state has invalid step")),
        };
        let number = |key: &str| -> Result<Option<f64>> {
            let raw = value
                .get(key)
                .ok_or_else(|| TutorError::value(format!("FSRS state lacks {key}")))?;
            let falsy = match raw {
                Value::Null => true,
                Value::Bool(value) => !value,
                Value::Number(number) => number.as_f64() == Some(0.0),
                Value::String(text) => text.is_empty(),
                _ => false,
            };
            if falsy {
                return Ok(None);
            }
            let parsed = match raw {
                Value::Number(number) => number.as_f64(),
                Value::String(text) => text.parse::<f64>().ok(),
                Value::Bool(value) => Some(if *value { 1.0 } else { 0.0 }),
                _ => None,
            }
            .filter(|number| number.is_finite());
            parsed
                .map(Some)
                .ok_or_else(|| TutorError::value(format!("FSRS state has invalid {key}")))
        };
        let due = value
            .get("due")
            .and_then(Value::as_str)
            .and_then(|stamp| DateTime::parse_from_rfc3339(stamp).ok())
            .ok_or_else(|| TutorError::value("FSRS state lacks a valid due time"))?;
        let last_review = match value.get("last_review") {
            Some(Value::Null) => None,
            Some(Value::String(stamp)) => Some(
                DateTime::parse_from_rfc3339(stamp)
                    .map_err(|_| TutorError::value("FSRS state has invalid last_review"))?,
            ),
            _ => return Err(TutorError::value("FSRS state has invalid last_review")),
        };
        Ok(Self {
            card_id,
            phase,
            step,
            stability: number("stability")?,
            difficulty: number("difficulty")?,
            due,
            last_review,
        })
    }

    pub fn to_json(&self) -> Value {
        json!({
            "card_id": self.card_id,
            "state": self.phase.code(),
            "step": self.step,
            "stability": self.stability,
            "difficulty": self.difficulty,
            "due": stamp_state(self.due),
            "last_review": self.last_review.map(stamp_state),
        })
    }
}

pub fn states_json(states: &BTreeMap<String, CardState>) -> Value {
    Value::Object(
        states
            .iter()
            .map(|(id, state)| (id.clone(), state.to_json()))
            .collect(),
    )
}

pub fn rating_of(value: &str) -> Result<u32> {
    match value {
        "again" => Ok(1),
        "hard" => Ok(2),
        "good" => Ok(3),
        "easy" => Ok(4),
        _ => Err(TutorError::value(format!(
            "rating must be one of ['again', 'hard', 'good', 'easy'], not {value:?}"
        ))),
    }
}

pub fn rating_name(rating: u32) -> &'static str {
    match rating {
        1 => "again",
        2 => "hard",
        3 => "good",
        _ => "easy",
    }
}

pub fn score_to_rating(score: f64) -> u32 {
    if score < 0.5 {
        1
    } else if score < 0.7 {
        2
    } else if score < 0.9 {
        3
    } else {
        4
    }
}

fn decay() -> f64 {
    -W[20]
}

fn factor() -> f64 {
    DESIRED_RETENTION.powf(1.0 / decay()) - 1.0
}

/// `math.e ** x`: CPython calls C `pow`, not `exp`.
fn e_pow(x: f64) -> f64 {
    std::f64::consts::E.powf(x)
}

fn clamp_stability(value: f64) -> f64 {
    value.max(STABILITY_MIN)
}

fn initial_difficulty(rating: u32) -> f64 {
    W[4] - e_pow(W[5] * f64::from(rating - 1)) + 1.0
}

fn next_interval(stability: f64) -> i64 {
    let days = (stability / factor()) * (DESIRED_RETENTION.powf(1.0 / decay()) - 1.0);
    (days.round_ties_even() as i64).clamp(1, MAXIMUM_INTERVAL)
}

fn short_term_stability(stability: f64, rating: u32) -> f64 {
    let mut increase = e_pow(W[17] * (f64::from(rating) - 3.0 + W[18])) * stability.powf(-W[19]);
    if rating >= 2 {
        increase = increase.max(1.0);
    }
    clamp_stability(stability * increase)
}

fn next_difficulty(difficulty: f64, rating: u32) -> f64 {
    let easy = initial_difficulty(4);
    let delta = -(W[6] * (f64::from(rating) - 3.0));
    let damped = difficulty + (10.0 - difficulty) * delta / 9.0;
    (W[7] * easy + (1.0 - W[7]) * damped).clamp(1.0, 10.0)
}

fn next_stability(difficulty: f64, stability: f64, retrievability: f64, rating: u32) -> f64 {
    let value = if rating == 1 {
        let long = W[11]
            * difficulty.powf(-W[12])
            * ((stability + 1.0).powf(W[13]) - 1.0)
            * e_pow((1.0 - retrievability) * W[14]);
        let short = stability / e_pow(W[17] * W[18]);
        long.min(short)
    } else {
        let hard = if rating == 2 { W[15] } else { 1.0 };
        let easy = if rating == 4 { W[16] } else { 1.0 };
        stability
            * (1.0
                + e_pow(W[8])
                    * (11.0 - difficulty)
                    * stability.powf(-W[9])
                    * (e_pow((1.0 - retrievability) * W[10]) - 1.0)
                    * hard
                    * easy)
    };
    clamp_stability(value)
}

/// `(to - from).days` as Python's `timedelta` gives it (floor).
fn whole_days(from: DateTime<FixedOffset>, to: DateTime<FixedOffset>) -> i64 {
    // Both ends are whole microseconds, and no real span overflows.
    to.signed_duration_since(from)
        .num_microseconds()
        .unwrap_or(i64::MAX)
        .div_euclid(DAY_MICROS)
}

pub fn next_state(
    old: Option<&CardState>,
    rating: u32,
    at: DateTime<FixedOffset>,
) -> Result<CardState> {
    schedule(old, rating, at, &LEARNING_STEPS, &RELEARNING_STEPS)
}

pub(crate) fn next_drill_state(
    old: Option<&CardState>,
    rating: u32,
    at: DateTime<FixedOffset>,
) -> Result<CardState> {
    schedule(old, rating, at, &[], &[])
}

fn schedule(
    old: Option<&CardState>,
    rating: u32,
    at: DateTime<FixedOffset>,
    learning: &[i64],
    relearning: &[i64],
) -> Result<CardState> {
    if !(1..=4).contains(&rating) {
        return Err(TutorError::value("unknown FSRS rating"));
    }
    let mut phase = old.map_or(Phase::Learning, |state| state.phase);
    let mut step = old.map_or(Some(0), |state| state.step);
    let memory = old.and_then(|state| state.stability.zip(state.difficulty));
    let (stability, difficulty) = match (old, memory) {
        (Some(state), Some((stability, difficulty))) => {
            let same_day = state
                .last_review
                .is_some_and(|last| whole_days(last, at) < 1);
            let stability = if same_day {
                short_term_stability(stability, rating)
            } else {
                next_stability(difficulty, stability, retrievability(state, at), rating)
            };
            (stability, next_difficulty(difficulty, rating))
        }
        _ => (
            clamp_stability(W[rating as usize - 1]),
            initial_difficulty(rating).clamp(1.0, 10.0),
        ),
    };
    let review_wait = next_interval(stability) * DAY;
    let wait = match phase {
        Phase::Learning | Phase::Relearning => {
            let steps: &[i64] = if phase == Phase::Learning {
                learning
            } else {
                relearning
            };
            let current = step.unwrap_or(0);
            let graduates = (current >= steps.len() && rating >= 2)
                || rating == 4
                || (rating == 3 && current + 1 == steps.len());
            if steps.is_empty() || graduates {
                phase = Phase::Review;
                step = None;
                review_wait
            } else {
                match rating {
                    1 => {
                        step = Some(0);
                        steps[0]
                    }
                    2 if current == 0 && steps.len() == 1 => steps[0] * 3 / 2,
                    2 if current == 0 => (steps[0] + steps[1]) / 2,
                    2 => steps[current],
                    _ => {
                        step = Some(current + 1);
                        steps[current + 1]
                    }
                }
            }
        }
        Phase::Review if rating == 1 && !relearning.is_empty() => {
            phase = Phase::Relearning;
            step = Some(0);
            relearning[0]
        }
        Phase::Review => review_wait,
    };
    Ok(CardState {
        card_id: old.map_or(0, |state| state.card_id),
        phase,
        step,
        stability: Some(stability),
        difficulty: Some(difficulty),
        due: at + Duration::seconds(wait),
        last_review: Some(at),
    })
}

pub fn retrievability(state: &CardState, at: DateTime<FixedOffset>) -> f64 {
    let Some(last) = state.last_review else {
        return 0.0;
    };
    let Some(stability) = state.stability else {
        return 0.0;
    };
    let elapsed = whole_days(last, at).max(0) as f64;
    (1.0 + factor() * elapsed / stability).powf(decay())
}
