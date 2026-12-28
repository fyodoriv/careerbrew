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
    made(&home, "Otherco");
    let lock = home.read("plugins.lock.json");
    for name in ["samplekit", "otherco"] {
        assert!(home.data.join("plugins").join(name).is_dir(), "{name}");
        assert!(lock.contains(&format!("\"{name}\"")), "{lock}");
    }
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

/// The computer runs on UTC. A name in other letter case is valid too.
#[test]
fn any_valid_time_zone_works() {
    for zone in ["Asia/Tokyo", "asia/tokyo"] {
        let home = Home::new(&[("settings.yaml", &format!("timezone: {zone}\n"))]);
        made(&home, "Samplekit");
    }
}

#[test]
fn a_left_over_staging_folder_is_replaced() {
    let home = Home::new(&[("plugins/.staging/half-copied.txt", "left over\n")]);
    made(&home, "Samplekit");
    assert!(!home.data.join("plugins/.staging").exists());
    assert!(!home.data.join("plugins/samplekit/half-copied.txt").exists());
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
