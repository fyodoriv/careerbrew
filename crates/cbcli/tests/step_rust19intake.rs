mod common;
#[path = "common/oracle.rs"]
mod oracle;
use common::*;
use oracle::{assert_same, compare_live, prepare_setup};
use std::fs;

const CLAIM: &str = r#"{"claim":"Built a test suite!", "project":"Sample","date":"2026-11-19","status":"merged","role":"led","verdict":"pass","round":2}"#;
const LINK: &str = r#"{"claim":"Published a demo","url":"https://EXAMPLE.com/demo/#demo","fetched_at":"2026-11-20T08:45:01Z"}"#;

#[test]
fn route302_new_proofs() {
    strict("2026-11-20T09:00:00+00:00");
    for files in [
        &[
            (".plaintext", ""),
            (
                "work/proofs/records.jsonl",
                "{\"id\":\"p0000000000\",\"claim\":\"Older\",\"sources\":[]}\n",
            ),
        ][..],
        &[],
        &[
            (".plaintext", ""),
            ("profile.yaml", "sensitive: [added, imported, saved]\n"),
        ],
    ] {
        let h = prepare_setup(&Setup {
            id: "intake",
            cli: &[],
            files,
        });
        let dir = h._dir.path().join("cache");
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("b.jsonl"), format!("\n{LINK}\n")).unwrap();
        fs::write(dir.join("a.jsonl"), format!("{CLAIM}\n")).unwrap();
        let file = h._dir.path().join("save.json");
        fs::write(&file, format!(r#"{{"proofs":[{CLAIM},{LINK}]}}"#)).unwrap();
        let mut save = vec!["work", "proofs", "save", "--file", file.to_str().unwrap()];
        let mut import = vec!["work", "proofs", "import", dir.to_str().unwrap()];
        for args in [&mut save, &mut import] {
            let (summary, _) = compare_live(&h, args, true, "proof summary");
            if files.iter().any(|(file, _)| *file == "profile.yaml") {
                assert!(summary
                    .stdout
                    .starts_with("proofs [REDACTED]: 2 [REDACTED],"));
            }
            args.push("--json");
            assert_same(
                &h,
                args,
                true,
                if args[2] == "save" {
                    "work.proofs.save"
                } else {
                    "work.proofs.import"
                },
            );
        }
        // The second item is unchanged. Count it without duplicating the first.
        fs::write(&file, format!("[{CLAIM},{CLAIM}]")).unwrap();
        assert_same(&h, &save, true, "merge");
        fs::write(
            dir.join("c.jsonl"),
            r#"{"claim":"Read the file","file":"copy.txt"}"#,
        )
        .unwrap();
        assert_same(&h, &import, false, "snapshot");
    }
}

#[test]
fn proof_yaml_and_home_cache_merge_with_the_existing_store() {
    strict("2026-11-20T09:00:00+00:00");
    let home = common::prepare_step(
        &Setup {
            id: "proof-yaml-cache",
            cli: &[],
            files: &[(".plaintext", ""), ("settings.yaml", "timezone: Etc/UTC\n")],
        },
        tempfile::tempdir().unwrap(),
        |home, _| {
            let cache = home.home.join("cache");
            fs::create_dir(&cache).unwrap();
            fs::write(home.home.join("seed.json"), format!("[{CLAIM}]")).unwrap();
            let seed = common::python(home, &["work", "proofs", "save", "--file", "~/seed.json"])
                .env("CAREERBREW_NATIVE", "off")
                .output()
                .unwrap();
            assert!(seed.status.success(), "{seed:?}");
            fs::write(
                home.home.join("proofs.yaml"),
                "claims:\n- claim: Built a test suite!\n  project: Sample\n  date: '2026-11-19'\n  status: merged\n  role: led\n  verdict: pass\n  round: 2\n",
            )
            .unwrap();
            fs::write(cache.join("index.yaml"), format!("items: [{LINK}]\n")).unwrap();
            fs::write(cache.join("next.jsonl"), format!("{CLAIM}\n")).unwrap();
        },
    );
    common::assert_same(
        &home,
        &[
            "work",
            "proofs",
            "save",
            "--file",
            "~/proofs.yaml",
            "--json",
        ],
        true,
        "save YAML against existing proof",
    );
    common::assert_same(
        &home,
        &["work", "proofs", "import", "~/cache", "--json"],
        true,
        "import from a home-relative indexed cache",
    );
}
