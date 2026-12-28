//! `plugin new` and `connect --ref` say what is wrong instead of
//! "unsupported" (#3097). Synthetic homes; no Python, no network.
mod port_home;
use port_home::{Home, Ran};
use std::os::unix::fs::PermissionsExt;

const NOW: &str = "2026-12-03T10:00:00";

fn new_plugin(home: &Home, company: &str, more: &[&str]) -> Ran {
    let mut args = vec!["plugin", "new", company, "--no-prompt"];
    args.extend(more);
    home.run_with(NOW, &[], &args)
}

fn made(home: &Home, company: &str) {
    let (code, out, err) = new_plugin(home, company, &[]);
    assert_eq!(code, 0, "{out}{err}");
}

fn lock_entry(home: &Home, name: &str) -> serde_json::Value {
    let lock: serde_json::Value = serde_json::from_str(&home.read("plugins.lock.json")).unwrap();
    lock["plugins"][name].clone()
}

/// Installs a hand-written plugin `acme` with one ladder.
fn install_acme(home: &Home, ladder_id: &str) {
    let source = home.base.join("acme");
    std::fs::create_dir_all(&source).unwrap();
    std::fs::write(
        source.join("careerbrew-plugin.yaml"),
        "name: acme\nversion: '1'\nprovides:\n  ladders: ladder.yaml\n",
    )
    .unwrap();
    std::fs::write(source.join("ladder.yaml"), format!("id: {ladder_id}\n")).unwrap();
    let source = source.to_str().unwrap();
    let (code, out, err) = home.run_with(NOW, &[], &["plugin", "add", source]);
    assert_eq!(code, 0, "{out}{err}");
}

/// A change of job: the first plugin has a policy and settings defaults.
#[test]
fn a_second_plugin_is_created_beside_the_first() {
    let home = Home::new(&[]);
    made(&home, "Samplekit");
    let first = lock_entry(&home, "samplekit");
    made(&home, "Otherco");
    assert_eq!(lock_entry(&home, "samplekit"), first);
    assert_eq!(lock_entry(&home, "otherco")["name"], "otherco");
    for name in ["samplekit", "otherco"] {
        assert!(home.data.join("plugins").join(name).is_dir(), "{name}");
    }
}

/// The command file lists the commands of installed plugins. A scaffold has
/// none, so `plugin new` leaves the file as `plugin add` wrote it.
#[test]
fn another_plugins_command_file_stays_right() {
    let home = Home::new(&[]);
    let bin = home.base.join("bin");
    let source = home.base.join("acme");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::create_dir_all(source.join("commands")).unwrap();
    std::fs::write(bin.join("agentbrew"), "#!/bin/sh\nexit 0\n").unwrap();
    std::fs::set_permissions(
        bin.join("agentbrew"),
        std::fs::Permissions::from_mode(0o700),
    )
    .unwrap();
    std::fs::write(
        source.join("careerbrew-plugin.yaml"),
        "name: acme\nversion: '1'\nprovides: {commands: commands/sample.md}\n",
    )
    .unwrap();
    std::fs::write(source.join("commands/sample.md"), "# Synthetic command\n").unwrap();
    let path = format!("{}:/usr/bin:/bin", bin.display());
    let commands = home.base.join("commands");
    let envs = [
        ("PATH", path.as_str()),
        ("CAREERBREW_COMMANDS_DIR", commands.to_str().unwrap()),
    ];
    let source = source.to_str().unwrap();
    let (code, out, err) = home.run_with(NOW, &envs, &["plugin", "add", source]);
    assert_eq!(code, 0, "{out}{err}");
    let before = home.read("agentbrew/Agentfile.yaml");
    assert!(before.contains("acme/commands/sample.md"), "{before}");

    let args = ["plugin", "new", "Samplekit", "--no-prompt"];
    let (code, out, err) = home.run_with(NOW, &envs, &args);
    assert_eq!(code, 0, "{out}{err}");
    assert_eq!(home.read("agentbrew/Agentfile.yaml"), before);
    let manifest = home.read("plugins/samplekit/careerbrew-plugin.yaml");
    assert!(!manifest.contains("commands"), "{manifest}");
}

#[test]
fn a_true_conflict_names_both_plugins_and_the_field() {
    let home = Home::new(&[]);
    install_acme(&home, "samplekit-eng");
    let (code, out, err) = new_plugin(&home, "Samplekit", &[]);
    assert_eq!(code, 2, "{out}{err}");
    assert_eq!(
        out,
        "error: plugin samplekit conflicts with acme: ladder id samplekit-eng (fix: choose another name, or `careerbrew plugin remove acme`)\n"
    );
    assert!(!home.base.join("careerbrew-plugins").exists());

    let (code, out, err) = new_plugin(&home, "Acme", &[]);
    assert_eq!(code, 2, "{out}{err}");
    assert_eq!(
        out,
        "error: plugin acme conflicts with the installed plugin acme: name acme (fix: choose another name, or `careerbrew plugin remove acme`)\n"
    );
    assert!(!home.base.join("careerbrew-plugins").exists());
}

#[test]
fn a_home_folder_outside_ascii_works() {
    let mut home = Home::new(&[]);
    let user = home.base.join("José");
    home.data = user.join(".careerbrew");
    home.write(".plaintext", "");
    let envs = [("HOME", user.to_str().unwrap())];
    let args = ["plugin", "new", "Samplekit", "--no-prompt"];
    let (code, out, err) = home.run_with(NOW, &envs, &args);
    assert_eq!(code, 0, "{out}{err}");
    assert!(out.contains("José"), "{out}");
    // The folder now holds files, and the message names it.
    let (code, out, err) = home.run_with(NOW, &envs, &args);
    assert_eq!(code, 2, "{out}{err}");
    assert!(out.contains("José"), "{out}");
    assert!(out.contains("is not empty"), "{out}");
}

/// The computer runs on UTC; 10:00 in Tokyo is 01:00 UTC. A name in other
/// letter case is read only where the disk ignores case, else UTC is used.
#[test]
fn any_valid_time_zone_works() {
    let folded = std::path::Path::new("/usr/share/zoneinfo/asia/tokyo").is_file();
    for (zone, tokyo) in [("Asia/Tokyo", true), ("asia/tokyo", folded)] {
        let home = Home::new(&[("settings.yaml", &format!("timezone: {zone}\n"))]);
        made(&home, "Samplekit");
        let hour = if tokyo { "01" } else { "10" };
        assert_eq!(
            lock_entry(&home, "samplekit")["installed_at"],
            format!("2026-12-03T{hour}:00:00+00:00"),
            "{zone}"
        );
    }
}

#[test]
fn a_left_over_staging_folder_is_left_alone() {
    let home = Home::new(&[("plugins/.staging/half-copied.txt", "left over\n")]);
    made(&home, "Samplekit");
    assert_eq!(home.read("plugins/.staging/half-copied.txt"), "left over\n");
    assert!(!home.data.join("plugins/samplekit/half-copied.txt").exists());
    // The run's own folder is gone.
    for entry in std::fs::read_dir(home.data.join("plugins")).unwrap() {
        let name = entry.unwrap().file_name().into_string().unwrap();
        assert!(!name.starts_with(".staging-"), "{name}");
    }
}

/// `connect github --ref REF` against recorded answers under `fixtures`.
fn connect(home: &Home, reference: &str, more: &[&str]) -> Ran {
    let fixtures = home.base.join("fixtures");
    let path = format!("{}:/usr/bin:/bin", home.base.join("bin").display());
    let envs = [
        ("CAREERBREW_HTTP_FIXTURES", fixtures.to_str().unwrap()),
        ("PATH", path.as_str()),
        ("SYNTHETIC_TOKEN", "synthetic-token-value"),
        ("LOGNAME", "synthetic"),
    ];
    let mut args = vec![
        "connect",
        "github",
        "--user",
        "synthetic",
        "--ref",
        reference,
    ];
    args.extend(more);
    let ran = home.run_with(NOW, &envs, &args);
    assert!(!ran.1.contains("synthetic-token-value"), "{}", ran.1);
    ran
}

fn nothing_saved(home: &Home) {
    assert!(!home.data.join("work/connectors.yaml").exists());
}

#[test]
fn connect_says_the_address_needs_https() {
    let home = Home::new(&[]);
    let more = ["--api", "github.example.com/api/v3"];
    let (code, out, err) = connect(&home, "env:SYNTHETIC_TOKEN", &more);
    assert_eq!(code, 1, "{out}{err}");
    assert!(out.contains("needs an https:// address"), "{out}{err}");
    nothing_saved(&home);
}

#[test]
fn connect_says_a_web_page_is_not_an_answer_it_can_read() {
    let home = Home::new(&[]);
    let folder = home.base.join("fixtures/github.example.com");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("api_v3_user.json"), "<html>sign in</html>").unwrap();
    let more = ["--api", "https://github.example.com/api/v3"];
    let (code, out, err) = connect(&home, "env:SYNTHETIC_TOKEN", &more);
    assert_eq!(code, 1, "{out}{err}");
    assert!(
        out.contains("answer careerbrew cannot read, so nothing was saved"),
        "{out}{err}"
    );
    nothing_saved(&home);
}

#[test]
fn connect_names_the_password_program_it_cannot_run() {
    let home = Home::new(&[]);
    // A file that cannot be started stands in for a broken `op`.
    let bin = home.base.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::write(bin.join("op"), "#!/nonexistent/interpreter\n").unwrap();
    std::fs::set_permissions(bin.join("op"), std::fs::Permissions::from_mode(0o755)).unwrap();
    let (code, out, err) = connect(&home, "op://vault/item/field", &[]);
    assert_eq!(code, 2, "{out}{err}");
    // The token steps print first, then why nothing was saved.
    assert!(
        out.ends_with("\nerror: op could not be run, so nothing was saved (fix: install or unlock the password program, then run connect again)\n"),
        "{out}{err}"
    );
    nothing_saved(&home);
}
