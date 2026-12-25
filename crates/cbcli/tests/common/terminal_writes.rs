//! Negative controls shared by terminal writers.
use crate::common::{self, Setup};

pub fn check_refusals(setup: &Setup, commands: &[&[&str]]) {
    for (file, contents) in [
        ("plugins.lock.json", r#"{"plugins":{}}"#),
        ("plugins.lock.json", "{"),
        ("machine.yaml", "role: unknown\n"),
        ("machine.yaml", "role: ["),
        ("encoding", "latin-1"),
    ] {
        let mut home = common::prepare_setup(setup);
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
                let [mut python, mut native] = [common::Side::Python, common::Side::Native]
                    .map(|side| common::observe_tty(&home, args, &side));
                if args.first() == Some(&"pair") {
                    for seen in [&mut python, &mut native] {
                        assert!(seen.stdout.starts_with("pairing key"), "{seen:?}");
                        seen.stdout = seen.stdout.lines().next().unwrap().to_owned();
                    }
                }
                assert_eq!(native, python, "{args:?} {file}");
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
