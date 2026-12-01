//! rust-28b native handlers: parity with the Python CLI in synthetic homes
//! for "day.start" (the `--fix --update-only` refusal) and
//! "machine.new-user" (no company plugin installed). Every form that runs
//! git, a refresh or a plugin install must refuse, so Python runs it.
mod common;

use common::*;

const NOW: &str = "2026-11-20T09:00:00";
const ZONE: (&str, &str) = ("settings.yaml", "timezone: Etc/UTC\n");
/// The marker that keeps a data folder plaintext (`Store::encryption_enabled`).
const PLAIN: (&str, &str) = (".plaintext", "");

fn home(id: &'static str, files: &'static [(&'static str, &'static str)]) -> Home {
    prepare_setup(&Setup {
        id,
        cli: &[],
        files,
    })
}

#[test]
fn day_start_refuses_fix_with_update_only() {
    strict(NOW);
    let h = home("rust28b-day-start", &[ZONE, PLAIN]);
    let args = ["day", "start", "--fix", "--update-only"];
    assert_same(&h, &args, true, "day.start fix update-only");
    let args = ["day", "start", "--update-only", "--fix", "--json"];
    assert_same(&h, &args, true, "day.start json");
    // The day start itself runs git and a sign-in probe: Python only.
    assert_refused(&h, &["day", "start", "--json"], "day.start plain");
    assert_refused(&h, &["day", "start", "--update-only"], "day.start update");
}

#[test]
fn machine_new_user_with_no_plugin() {
    strict(NOW);
    for (id, files) in [
        ("rust28b-new-user-plain", &[ZONE, PLAIN][..]),
        ("rust28b-new-user-sealed", &[ZONE][..]),
    ] {
        let h = home(id, files);
        assert_same(&h, &["machine", "new-user"], true, "machine.new-user");
        let args = [
            "machine",
            "new-user",
            "--email",
            "a@example.com",
            "--name",
            "Synthetic Person",
            "--repos",
            "/nonexistent-synthetic",
        ];
        assert_same(&h, &args, true, "machine.new-user args");
    }
}

#[test]
fn machine_new_user_refuses_a_plugin() {
    strict(NOW);
    let h = home("rust28b-new-user-install", &[ZONE, PLAIN]);
    let args = ["machine", "new-user", "--plugin", "/nonexistent-synthetic"];
    assert_refused(&h, &args, "machine.new-user plugin");
    let h = home(
        "rust28b-new-user-lock",
        &[ZONE, PLAIN, ("plugins.lock.json", "{\"plugins\": {}}")],
    );
    assert!(!assert_same(
        &h,
        &["machine", "new-user"],
        false,
        "machine.new-user lock"
    ));
}
