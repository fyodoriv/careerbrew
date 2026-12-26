//! `indie run` with a hand-written session alias, against recorded Python
//! answers (#2088): the alias cases of `tests/unit/test_indie.py`. Synthetic
//! data only.
mod common;
#[allow(dead_code)]
#[path = "common/oracle.rs"]
mod oracle;

use common::*;
use oracle::{assert_same, prepare_setup};

const NOW: &str = "2026-11-20T09:00:00";
/// The marker that keeps a data folder plaintext.
const PLAIN: (&str, &str) = (".plaintext", "");

/// An alias that names no model falls back to opus with a warning, also when
/// it is empty.
#[test]
fn indie_run_warns_about_a_hand_written_session_alias() {
    strict(NOW);
    let cases: [(&'static str, &'static [(&str, &str)]); 5] = [
        (
            "indie-alias-null",
            &[
                (
                    "settings.yaml",
                    "timezone: Etc/UTC\nindie_session_model: null\n",
                ),
                PLAIN,
            ],
        ),
        (
            "indie-alias-empty",
            &[
                (
                    "settings.yaml",
                    "timezone: Etc/UTC\nindie_session_model: ''\n",
                ),
                PLAIN,
            ],
        ),
        (
            "indie-alias-blank",
            &[
                (
                    "settings.yaml",
                    "timezone: Etc/UTC\nindie_session_model: '  '\n",
                ),
                PLAIN,
            ],
        ),
        (
            "indie-alias-padded",
            &[
                (
                    "settings.yaml",
                    "timezone: Etc/UTC\nindie_session_model: ' opus '\n",
                ),
                PLAIN,
            ],
        ),
        (
            "indie-alias-word",
            &[
                (
                    "settings.yaml",
                    "timezone: Etc/UTC\nindie_session_model: None\n",
                ),
                PLAIN,
            ],
        ),
    ];
    for (id, files) in cases {
        let home = prepare_setup(&Setup {
            id,
            cli: &[],
            files,
        });
        assert_same(&home, &["indie", "run", "--json"], true, id);
    }
}
