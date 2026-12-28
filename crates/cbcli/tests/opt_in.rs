//! The native opt-in rule deliberately differs from Python truthiness (#2890).
mod port_home;

use port_home::Home;

#[test]
fn only_boolean_true_opts_in() {
    for (key, command, off) in [
        (
            "metrics_share",
            ["metrics", "weekly"],
            "metrics sharing is off",
        ),
        ("notify_events", ["notify", "status"], "notifications: off"),
        ("jobs_scan_daily", ["ops", "status"], "daily scan: off"),
    ] {
        let mut disabled = None;
        let home = Home::new(&[("metrics-share.json", r#"{"machine_id":"0123456789abcdef"}"#)]);
        for value in [
            "false", "'false'", "'no'", "'off'", "0", "1", "[]", "'true'", "null", "{a: 1}", "true",
        ] {
            let settings = format!("timezone: Etc/UTC\n{key}: {value}\n");
            home.write("settings.yaml", &settings);
            let export = home.base.join("export");
            let (code, out, err) = home.run_with(
                "2026-11-20T09:00:00+00:00",
                &[("CAREERBREW_METRICS_DIR", export.to_str().unwrap())],
                &command,
            );
            // A synthetic home has no installed job scanner.
            assert_eq!(
                code,
                i32::from(key == "jobs_scan_daily"),
                "{settings}{out}{err}"
            );
            assert_eq!(out.contains(off), value != "true", "{settings}{out}");
            assert_eq!(export.exists(), key == "metrics_share" && value == "true");
            assert_eq!(home.read("settings.yaml"), settings);
            if value == "false" {
                disabled = Some(out.clone());
            }
            if matches!(value, "true" | "false") {
                assert!(err.is_empty(), "{settings}{err}");
            } else {
                assert_eq!(disabled.as_ref(), Some(&out), "{settings}");
                assert_eq!(err.lines().count(), 1, "{settings}{err}");
                assert!(
                    err.contains(&format!("careerbrew config set {key} true")),
                    "{err}"
                );
            }
        }
    }
}
