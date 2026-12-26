//! Old task proposals whose ids are not `t` plus digits (#2088). The Python
//! answers are recorded on Linux. Synthetic data only.
mod common;
#[allow(dead_code)]
#[path = "common/oracle.rs"]
mod oracle;
#[allow(dead_code)]
#[path = "common/seed.rs"]
mod seed;
#[allow(dead_code)]
#[path = "common/terminal.rs"]
mod terminal;

use common::*;
use oracle::assert_same;

fn home(id: &'static str, tasks: &'static str) -> Home {
    let mut home = seed::prepare_setup(&Setup {
        id,
        cli: &[],
        files: vec![
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\n"),
            ("work/tasks.yaml", tasks),
        ]
        .leak(),
    });
    native_checkout(&mut home);
    home
}

/// Without a business grant a pipe hides these ids; the owner terminal shows
/// them. Both save the same inbox.
#[test]
fn day_inbox_lists_a_proposal_with_any_text_id() {
    strict("2026-11-20T09:00:00+00:00");
    for (id, tasks) in [
        (
            "ids-words",
            "tasks:\n- {id: old-7, title: Synthetic old task, status: proposed, source: agent, why: synthetic reason, impact: 3, urgency: 3, estimate_h: 1}\n- {id: T9, title: Synthetic capital task, status: proposed, source: agent, why: another reason, impact: 3, urgency: 3, estimate_h: 1}\n- {id: t, title: Synthetic bare task, status: proposed, source: agent, why: third reason, impact: 3, urgency: 3, estimate_h: 1}\n",
        ),
        (
            "ids-unicode",
            "tasks:\n- {id: 't١', title: Synthetic digit task, status: proposed, source: agent, why: synthetic reason, impact: 3, urgency: 3, estimate_h: 1}\n- {id: 'план a', title: Synthetic spaced task, status: proposed, source: agent, why: another reason, impact: 3, urgency: 3, estimate_h: 1}\n",
        ),
        (
            "ids-group",
            "tasks:\n- {id: a-1, title: Synthetic first task, status: proposed, source: agent, why: one reason, impact: 3, urgency: 3, estimate_h: 1}\n- {id: a-2, title: Synthetic second task, status: proposed, source: agent, why: one reason, impact: 3, urgency: 3, estimate_h: 1}\n- {id: a-3, title: Synthetic third task, status: proposed, source: agent, why: one reason, impact: 3, urgency: 3, estimate_h: 1}\n",
        ),
    ] {
        let home = home(id, tasks);
        let args = ["day", "inbox"];
        assert_same(&home, &args, true, id);
        terminal::assert_same_tty(&home, &args, id);
    }
}
