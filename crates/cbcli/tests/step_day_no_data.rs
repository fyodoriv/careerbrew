//! `day plan` and `day next` in a home with no data folder yet (#2512). The
//! saved files are sealed, so their contents are compared decrypted.
mod common;
// Only the recorded answers and `snapshot` are used here.
#[allow(dead_code)]
#[path = "common/oracle.rs"]
mod oracle;

use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use common::{observe, repo, strict, Home, Setup, Side};
use oracle::prepare_setup;
use serde_json::{json, Value};

fn bare_home() -> Home {
    let home = prepare_setup(&Setup {
        id: "day-no-data",
        cli: &[],
        files: &[],
    });
    for data in [home.data.clone(), home._dir.path().join("snap/data")] {
        if data.exists() {
            std::fs::remove_dir_all(data).unwrap();
        }
    }
    home
}

fn result(home: &Home, args: &[&str], side: &Side) -> Value {
    let got = observe(home, args, side);
    let folder = home._dir.path();
    let real = folder.canonicalize().unwrap();
    let normalize = |text: &str| {
        text.replace(real.to_str().unwrap(), "<root>")
            .replace(folder.to_str().unwrap(), "<root>")
            .replace(repo().to_str().unwrap(), "<repo>")
    };
    let mut files = oracle::snapshot(&home.data, Path::new(&home.key), normalize, |_, text| text);
    // The events are compared with their times left out.
    files.as_object_mut().unwrap().remove("logs/events.jsonl");
    let mode = std::fs::metadata(&home.data)
        .ok()
        .map(|data| data.permissions().mode() & 0o777);
    json!({
        "code": got.code,
        "stdout": got.stdout,
        "events": got.events,
        "files": files,
        "mode": mode,
    })
}

#[test]
fn day_plan_and_next_make_the_data_folder_as_python_does() {
    strict("2026-11-20T09:00:00");
    for args in [["day", "plan"], ["day", "next"]] {
        let home = bare_home();
        let start = oracle::start(&home, &args);
        let want = oracle::answer(&args.join("-"), start, || {
            result(&home, &args, &Side::Python)
        });
        assert_eq!(want["mode"], 0o700, "{args:?}: {want}");
        assert_eq!(result(&home, &args, &Side::Native), want, "{args:?}");
    }
}
