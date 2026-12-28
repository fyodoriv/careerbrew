//! A row one command saved is still there after any other command (#3061).
//! Each case starts the second writer between the read and the write of the
//! first one, or stops the first one there.

mod port_home;

use port_home::Home;
use std::os::unix::fs::PermissionsExt;

const NOW: &str = "2026-12-01T17:00:00+00:00";
const SETTINGS: (&str, &str) = ("settings.yaml", "timezone: Etc/UTC\n");

#[test]
fn an_edit_keeps_what_another_command_saved_while_the_editor_was_open() {
    let home = Home::new(&[SETTINGS, ("goals.yaml", "goals: []\n")]);
    let target = home.data.join("goals.yaml");
    let editor = home.base.join("editor.sh");
    let script = format!(
        "#!/bin/sh\nprintf 'goals: [theirs]\\n' > '{}'\nprintf 'goals: [mine]\\n' > \"$1\"\n",
        target.display()
    );
    std::fs::write(&editor, script).unwrap();
    std::fs::set_permissions(&editor, std::fs::Permissions::from_mode(0o755)).unwrap();
    let envs = [("EDITOR", editor.to_str().unwrap())];
    let (code, said) = home.tty(NOW, &envs, &["data", "edit", "goals.yaml"]);
    assert_eq!(home.read("goals.yaml"), "goals: [theirs]\n", "{said}");
    assert!(said.contains("changed while the editor was open"), "{said}");
    assert_eq!(code, 1, "{said}");
}
