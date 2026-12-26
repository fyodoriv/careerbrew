//! Negative controls shared by terminal writers.
use crate::common::{self, Setup, Side};
use crate::{oracle, terminal};

pub fn check_refusals(setup: &Setup, commands: &[&[&str]]) {
    for (file, contents) in [
        ("plugins.lock.json", r#"{"plugins":{}}"#),
        ("plugins.lock.json", "{"),
        ("machine.yaml", "role: unknown\n"),
        ("machine.yaml", "role: ["),
        ("encoding", "latin-1"),
    ] {
        let mut home = oracle::prepare_setup(setup);
        if file == "encoding" {
            common::with_env(&mut home, "PYTHONIOENCODING", contents);
        } else {
            std::fs::write(home._dir.path().join("snap/data").join(file), contents).unwrap();
        }
        common::restore(&home);
        let mut before = Vec::new();
        common::walk(&home.data, &home.data, &mut before);
        before.sort();
        for args in commands {
            let got = common::native_terminal(&home, args);
            // A lock with no plugin in it can be served: then Python decides.
            if contents == r#"{"plugins":{}}"# && got.code != Some(64) {
                // A new pairing key is random, so leave its line out.
                let mask = |mut got: common::Observed| {
                    if args.first() == Some(&"pair") {
                        assert!(got.stdout.starts_with("pairing key"), "{got:?}");
                        got.stdout = got.stdout.lines().next().unwrap().to_owned();
                    }
                    oracle::result(&got)
                };
                let key = format!("writer/{}", oracle::next_case());
                let expected = oracle::answer(&key, oracle::start(&home, args), || {
                    mask(common::observe_tty(&home, args, &Side::Python))
                });
                assert_eq!(
                    mask(terminal::observe_tty(&home, args, &Side::Native)),
                    expected
                );
                continue;
            }
            assert_eq!(got.code, Some(64), "{args:?} {file}");
            assert!(got.events.is_empty(), "{args:?} {file}");
            assert!(got.stdout.lines().all(
                |line| line.starts_with("native: unsupported") || line.starts_with("refused: ")
            ));
            assert_eq!(got.files, before, "{args:?} {file}");
            assert!(!home.home.join(".config/careerbrew/pair.key").exists());
        }
    }
}
