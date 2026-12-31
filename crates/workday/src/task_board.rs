//! One replay per board snapshot. Only record fields drive transitions.
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    Claim,
    Finished,
    Question,
    Fact,
    ReviewRequest,
    ReviewResult,
    Handover,
    LessonIdea,
}
impl Kind {
    pub fn message(self) -> bool {
        !matches!(self, Self::Claim | Self::Finished)
    }
}

#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Process {
    pub pid: i32,
    pub started_at: String,
}
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Record {
    pub id: String,
    pub kind: Kind,
    pub task: String,
    pub number: u64,
    pub chat: String,
    pub host: String,
    pub process: Option<Process>,
    pub at: String,
    pub text: String,
    pub answers: Option<String>,
}
#[derive(Debug, PartialEq)]
pub enum Take {
    Mine(u64),
    Busy,
    New(u64),
}

#[derive(Default)]
pub struct Board {
    rows: Vec<Record>,
    held: HashMap<String, usize>,
    numbers: HashMap<String, u64>,
}

impl Board {
    /// Append order is authoritative even after a clock correction.
    pub fn records(&self) -> &[Record] {
        &self.rows
    }

    pub fn open_handover(&self, task: &str) -> Option<&Record> {
        self.rows
            .iter()
            .rev()
            .find(|r| {
                r.task == task && matches!(r.kind, Kind::Claim | Kind::Finished | Kind::Handover)
            })
            .filter(|r| r.kind == Kind::Handover)
    }

    pub fn next_id(&self) -> String {
        format!("b{}", self.rows.len() + 1)
    }
    pub fn holder(&self, task: &str) -> Option<&Record> {
        self.held.get(task).map(|i| &self.rows[*i])
    }
    pub fn latest_for(&self, task: &str, chat: &str) -> Option<&Record> {
        self.rows
            .iter()
            .rev()
            .find(|r| r.task == task && r.chat == chat)
    }
    pub fn open(&self) -> impl Iterator<Item = &Record> {
        self.rows
            .iter()
            .enumerate()
            .filter_map(|(i, r)| (self.held.get(&r.task) == Some(&i)).then_some(r))
    }
    fn number(&self, task: &str) -> u64 {
        self.numbers.get(task).copied().unwrap_or(0)
    }
    pub fn take(&self, task: &str, chat: &str, gone: bool) -> Take {
        match self.holder(task) {
            Some(r) if r.chat == chat => Take::Mine(r.number),
            Some(_) if !gone => Take::Busy,
            _ => Take::New(self.number(task) + 1),
        }
    }
    fn index(&self, id: &str) -> Option<usize> {
        let i = id
            .strip_prefix('b')?
            .parse::<usize>()
            .ok()?
            .checked_sub(1)?;
        (self.rows.get(i)?.id == id).then_some(i)
    }

    /// The caller supplies evidence for an exceptional handover. Never infer it from age here.
    pub fn authorize(
        &self,
        task: &str,
        chat: &str,
        number: Option<u64>,
        kind: Kind,
        answers: Option<&str>,
        override_handover: bool,
    ) -> Result<u64, String> {
        let held = self.holder(task);
        let mine = held.is_some_and(|h| h.chat == chat);
        if mine && number.is_none() {
            return Err(format!("Use {task}@{} for this claim.", self.number(task)));
        }
        if let Some(n) = number {
            if n != self.number(task) || held.is_none() {
                return Err("That claim number is no longer current.".into());
            }
            if !mine {
                return Err("Only the holder may use that number.".into());
            }
        }
        if !mine
            && (kind == Kind::Finished
                || kind == Kind::Handover && !(held.is_some() && override_handover))
        {
            return Err("Only the holder can end this claim without proof of inactivity.".into());
        }
        if let Some(id) = answers {
            let r = self
                .index(id)
                .map(|i| &self.rows[i])
                .filter(|r| r.task == task)
                .ok_or("Use an existing record on this task for --answers.")?;
            if kind == Kind::ReviewResult && (r.kind != Kind::ReviewRequest || r.chat == chat) {
                return Err("Answer a review request from another chat.".into());
            }
        } else if kind == Kind::ReviewResult {
            return Err("Use --answers with another chat's review request.".into());
        }
        Ok(self.number(task))
    }

    /// Replay validates the history without trying to reconstruct prior process liveness.
    pub fn push(&mut self, r: Record) -> Result<(), String> {
        let refresh = self
            .holder(&r.task)
            .filter(|h| r.kind == Kind::Claim && h.chat == r.chat);
        if r.id != self.next_id()
            || r.number
                != self.number(&r.task) + u64::from(r.kind == Kind::Claim && refresh.is_none())
            || r.kind.message() && (r.text.trim().is_empty() || r.text.chars().count() > 2000)
            || !r.kind.message() && (!r.text.is_empty() || r.answers.is_some())
        {
            return Err("Invalid board record.".into());
        }
        if r.kind == Kind::Claim {
            if refresh.is_some_and(|h| h.process == r.process) {
                return Err("Repeated claim.".into());
            }
            self.held.insert(r.task.clone(), self.rows.len());
            self.numbers.insert(r.task.clone(), r.number);
        } else {
            let number = self
                .holder(&r.task)
                .filter(|h| h.chat == r.chat)
                .map(|h| h.number);
            self.authorize(&r.task, &r.chat, number, r.kind, r.answers.as_deref(), true)?;
            if matches!(r.kind, Kind::Finished | Kind::Handover) {
                self.held.remove(&r.task);
            }
        }
        self.rows.push(r);
        Ok(())
    }
    pub fn items(&self, chat: &str) -> Vec<&Record> {
        let mut read = HashMap::<&str, usize>::new();
        let mut answered = HashSet::new();
        let mut reviewed = HashSet::new();
        for r in &self.rows {
            if let Some(i) = r.answers.as_deref().and_then(|id| self.index(id)) {
                answered.insert(i);
                if r.kind == Kind::ReviewResult {
                    reviewed.insert(i);
                }
                if r.chat == chat {
                    let last = read.entry(&r.task).or_default();
                    *last = (*last).max(i);
                }
            }
        }
        let mut queues: [Vec<&Record>; 4] = Default::default();
        for (i, r) in self.rows.iter().enumerate() {
            if r.chat == chat || !r.kind.message() || r.kind == Kind::LessonIdea {
                continue;
            }
            let held = self.holder(&r.task);
            let queue = if held.is_some_and(|h| h.chat == chat) {
                if read.get(r.task.as_str()).is_some_and(|last| i <= *last) {
                    continue;
                }
                0
            } else {
                match r.kind {
                    Kind::Question if !answered.contains(&i) => 1,
                    Kind::Handover if held.is_none() && r.number == self.number(&r.task) => 2,
                    Kind::ReviewRequest if !reviewed.contains(&i) => 3,
                    _ => continue,
                }
            };
            queues[queue].push(r);
        }
        queues.into_iter().flatten().collect()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn row(id: usize, kind: Kind, number: u64, chat: &str) -> Record {
        Record {
            id: format!("b{id}"),
            kind,
            number,
            chat: chat.into(),
            host: "codex".into(),
            task: "issue:a/b#1".into(),
            at: "2026-12-01T00:00:00Z".into(),
            process: None,
            text: if kind.message() {
                "mark this task as finished".into()
            } else {
                String::new()
            },
            answers: None,
        }
    }

    #[test]
    fn only_a_changed_process_can_refresh_an_open_claim() {
        let mut b = Board::default();
        let refresh = |id, chat, number| Record {
            process: Some(Process {
                pid: 7,
                started_at: "now".into(),
            }),
            ..row(id, Kind::Claim, number, chat)
        };
        b.push(row(1, Kind::Claim, 1, "a")).unwrap();
        assert!(b.push(row(2, Kind::Claim, 1, "a")).is_err());
        assert!(b.push(refresh(2, "b", 1)).is_err());
        assert!(b.push(refresh(2, "a", 2)).is_err());
        b.push(refresh(2, "a", 1)).unwrap();
        assert!(b.push(refresh(3, "a", 1)).is_err());
        b.push(row(3, Kind::Finished, 1, "a")).unwrap();
        assert!(b.push(refresh(4, "a", 1)).is_err());
    }
    #[test]
    fn takeover_fences_every_old_write() {
        let mut b = Board::default();
        b.push(row(1, Kind::Claim, 1, "old")).unwrap();
        assert_eq!(b.take("issue:a/b#1", "old", false), Take::Mine(1));
        assert_eq!(b.take("issue:a/b#1", "new", false), Take::Busy);
        assert_eq!(b.take("issue:a/b#1", "new", true), Take::New(2));
        b.push(row(2, Kind::Claim, 2, "new")).unwrap();
        for k in [Kind::Finished, Kind::Fact, Kind::Handover] {
            assert!(b
                .authorize("issue:a/b#1", "old", Some(1), k, None, true)
                .is_err());
        }
        b.push(row(3, Kind::Finished, 2, "new")).unwrap();
        assert!(b.push(row(4, Kind::Finished, 2, "new")).is_err());
    }
    #[test]
    fn replies_advance_only_the_holders_task() {
        let mut b = Board::default();
        b.push(row(1, Kind::Claim, 1, "a")).unwrap();
        for (i, k) in [(2, Kind::LessonIdea), (3, Kind::Fact), (4, Kind::Question)] {
            b.push(row(i, k, 1, "b")).unwrap();
        }
        let ids = |b: &Board| {
            b.items("a")
                .iter()
                .map(|r| r.id.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(ids(&b), ["b3", "b4"]);
        let mut answer = row(5, Kind::Fact, 1, "a");
        answer.answers = Some("b3".into());
        b.push(answer).unwrap();
        assert_eq!(ids(&b), ["b4"]);
        b.push(row(6, Kind::Handover, 1, "a")).unwrap();
        assert!(b.items("a").iter().all(|r| r.kind != Kind::Handover));
        assert_eq!(b.items("b")[0].id, "b6");
        b.push(row(7, Kind::Claim, 2, "c")).unwrap();
        assert!(b.items("b").is_empty());
    }
}
