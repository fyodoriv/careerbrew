//! Read-only decisions for one board snapshot. Only a proven exit permits a return.
use crate::task_board::{Board, Kind, Process};

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Alive,
    Gone,
    Unknown,
}

impl State {
    pub fn should_return(self) -> bool {
        self == Self::Gone
    }
}

#[derive(Debug)]
pub struct Return<'a> {
    pub task: &'a str,
    pub number: u64,
    pub chat: &'a str,
    pub host: &'a str,
    pub latest: Option<&'a str>,
}

impl<'a> Return<'a> {
    /// Recheck the holder and process under the writer lock before using this row.
    /// Authorize the other chat without a supplied number and compare the returned number.
    pub fn handover(&self) -> (Kind, &'a str, u64, &'static str) {
        (
            Kind::Handover,
            self.task,
            self.number,
            "The worker process ended. Return this task to the queue.",
        )
    }
}

#[derive(Default)]
pub struct Plan<'a> {
    /// One result per open claim, in board order.
    pub states: Vec<State>,
    pub unknown: usize,
    pub returns: Vec<Return<'a>>,
}

pub fn inspect(board: &Board, mut lookup: impl FnMut(&Process) -> State) -> Plan<'_> {
    let mut plan = Plan::default();
    for claim in board.open() {
        let state = claim.process.as_ref().map_or(State::Unknown, &mut lookup);
        plan.states.push(state);
        if state == State::Unknown {
            plan.unknown += 1;
        }
        if state.should_return() {
            plan.returns.push(Return {
                task: &claim.task,
                number: claim.number,
                chat: &claim.chat,
                host: &claim.host,
                latest: board
                    .records()
                    .iter()
                    .rev()
                    .find(|row| {
                        row.task == claim.task && row.chat == claim.chat && row.kind.message()
                    })
                    .map(|row| row.id.as_str()),
            });
        }
    }
    plan
}

#[cfg(test)]
mod tests {
    use super::{inspect, State};
    use crate::task_board::{Board, Kind, Process, Record, Take};

    fn row(board: &Board, i: i32, kind: Kind, chat: &str, number: u64) -> Record {
        Record {
            id: board.next_id(),
            kind,
            task: format!("issue:sample/one#{i}"),
            number,
            chat: chat.into(),
            host: "codex".into(),
            process: Some(Process {
                pid: i,
                started_at: "start".into(),
            }),
            at: "2026-12-01T09:00:00Z".into(),
            text: String::new(),
            answers: None,
        }
    }

    #[test]
    fn quiet_for_thirty_hours_and_unknown_are_safe() {
        let mut board = Board::default();
        for i in 1..=3 {
            let mut claim = row(&board, i, Kind::Claim, "a", 1);
            claim.at = "2026-11-30T06:00:00Z".into();
            if i == 2 {
                claim.process = None;
            }
            board.push(claim).unwrap();
        }
        let plan = inspect(&board, |p| {
            if p.pid == 1 {
                State::Alive
            } else {
                State::Unknown
            }
        });
        assert!(plan.returns.is_empty());
        assert_eq!(plan.unknown, 2);
    }

    #[test]
    fn refreshed_claim_keeps_the_latest_message() {
        let mut board = Board::default();
        board.push(row(&board, 1, Kind::Claim, "a", 1)).unwrap();
        let mut fact = row(&board, 1, Kind::Fact, "a", 1);
        fact.text = "synthetic progress".into();
        board.push(fact).unwrap();
        let mut refresh = row(&board, 1, Kind::Claim, "a", 1);
        refresh.process.as_mut().unwrap().pid = 2;
        board.push(refresh).unwrap();
        let plan = inspect(&board, |_| State::Gone);
        assert_eq!(plan.returns.len(), 1);
        assert_eq!(plan.returns[0].latest, Some("b2"));
    }

    fn planted(timer: bool) {
        let mut board = Board::default();
        for i in 1..=16 {
            let chat = format!("worker-{i}");
            board.push(row(&board, i, Kind::Claim, &chat, 1)).unwrap();
            let mut fact = row(&board, i, Kind::Fact, &chat, 1);
            fact.text = "synthetic progress".into();
            // At noon, two dead workers and eight living ones wrote a minute ago.
            if matches!(i, 4 | 5 | 9..=16) {
                fact.at = "2026-12-01T11:59:00Z".into();
            }
            board.push(fact).unwrap();
        }
        let plan = inspect(&board, |p| {
            let gone = if timer {
                board
                    .latest_for(
                        &format!("issue:sample/one#{}", p.pid),
                        &format!("worker-{}", p.pid),
                    )
                    .unwrap()
                    .at
                    .as_str()
                    < "2026-12-01T10:00:00Z"
            } else {
                p.pid <= 5
            };
            if gone {
                State::Gone
            } else {
                State::Alive
            }
        });
        let mut repairs = Vec::new();
        for item in plan.returns {
            assert_eq!(item.host, "codex");
            let last = board.latest_for(item.task, item.chat).unwrap();
            assert_eq!(item.latest, Some(last.id.as_str()));
            let (kind, task, number, text) = item.handover();
            assert_eq!(kind, Kind::Handover);
            assert!(!text.contains("synthetic progress"));
            let i = last.process.as_ref().unwrap().pid;
            assert_eq!(
                board.authorize(task, "watch", None, kind, None, true),
                Ok(number)
            );
            let mut repair = row(&board, i, kind, "watch", number);
            assert_eq!(repair.task, task);
            repair.text = text.into();
            repairs.push(repair);
        }
        for mut repair in repairs {
            repair.id = board.next_id();
            board.push(repair).unwrap();
        }
        for i in 1..=16 {
            let task = format!("issue:sample/one#{i}");
            let old = format!("worker-{i}");
            let (chat, number) = if i <= 5 {
                let new = format!("new-{i}");
                assert_eq!(
                    board.take(&task, &new, false),
                    Take::New(2),
                    "dead claim still held"
                );
                board.push(row(&board, i, Kind::Claim, &new, 2)).unwrap();
                assert!(board
                    .authorize(&task, &old, Some(1), Kind::Finished, None, false)
                    .is_err());
                (new, 2)
            } else {
                (old, 1)
            };
            board
                .push(row(&board, i, Kind::Finished, &chat, number))
                .unwrap();
            assert_eq!(
                board
                    .records()
                    .iter()
                    .filter(|r| r.task == task && r.kind == Kind::Finished)
                    .count(),
                1
            );
        }
        assert_eq!(board.open().count(), 0);
    }

    #[test]
    fn five_replacements_finish_once() {
        planted(false);
    }

    #[test]
    #[should_panic(expected = "dead claim still held")]
    fn silence_misses_recent_deaths() {
        planted(true);
    }
}
