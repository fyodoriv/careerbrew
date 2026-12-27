//! Native Graph requests and Linux read counts. These tests use no recorded answers.
use super::*;

/// Python reads days separately. One shared Graph reply must keep today's
/// results even when the next day's calendar cannot be parsed.
#[test]
fn malformed_graph_times_tomorrow_keep_todays_completed_meeting() {
    strict(NOW);
    for (start, end) in [
        ("bad-start", "2026-12-01T07:30:00Z"),
        ("2026-12-01T07:00:00Z", "bad-end"),
        ("bad-start", "bad-end"),
    ] {
        let mut h = subscription_home("graph-day-error", "calendar", STALE_SOURCE);
        with_env(&mut h, "TZ", "UTC");
        let http = h.home.join("http");
        let host = http.join("graph.microsoft.com");
        std::fs::create_dir_all(&host).unwrap();
        let reply = host.join("v1.0_me_calendarView.json");
        let response = serde_json::json!({"value":[
            {"subject":"Broken future meeting","start":{"dateTime":start},"end":{"dateTime":end}},
            {"subject":"Completed today","start":{"dateTime":"2026-11-30T07:00:00Z"},"end":{"dateTime":"2026-11-30T07:30:00Z"}}
        ]});
        std::fs::write(&reply, response.to_string()).unwrap();
        std::fs::write(
            h.data.join("day/calendars.yaml"),
            "calendars:\n- {kind: graph, token: 'env:CB_SAMPLE'}\n",
        )
        .unwrap();
        with_env(&mut h, "CAREERBREW_HTTP_FIXTURES", http.to_str().unwrap());
        with_env(&mut h, "CB_SAMPLE", "synthetic");
        #[cfg(target_os = "linux")]
        let reads = count_reads(&reply);
        let result = observe_current(&h, ARGS, &Side::Native);
        assert_eq!(result.code, Some(0));
        #[cfg(target_os = "linux")]
        assert_eq!(reads(), 1);
        let rows = std::fs::read_to_string(h.data.join("day/2026-11-30.jsonl")).unwrap();
        assert_eq!(rows.matches("Completed today").count(), 1);
        assert!(!rows.contains("Broken future meeting"));
        let events = std::fs::read_to_string(h.data.join("logs/events.jsonl")).unwrap();
        assert!(events.contains("calendar.error"));
        private_logs(&h, &["Broken future meeting", "bad-start", "bad-end"]);
    }
}

// The Graph fixture transport reads its reply once per GET. Count both open
// and close so Linux cannot coalesce consecutive opens of the same file.
#[cfg(target_os = "linux")]
fn count_reads(path: &std::path::Path) -> impl FnOnce() -> usize {
    use std::io::Read;
    use std::os::fd::FromRawFd;
    let name = std::ffi::CString::new(path.as_os_str().as_encoded_bytes()).unwrap();
    // SAFETY: the new descriptor has one owner and name is NUL terminated.
    let mut file = unsafe {
        let fd = libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC);
        assert!(fd >= 0);
        let file = std::fs::File::from_raw_fd(fd);
        assert!(
            libc::inotify_add_watch(fd, name.as_ptr(), libc::IN_OPEN | libc::IN_CLOSE_NOWRITE) >= 0
        );
        file
    };
    move || {
        let mut buf = [0; 4096];
        let n = match file.read(&mut buf) {
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => return 0,
            Err(e) => panic!("cannot count fixture reads: {e}"),
        };
        n / (2 * std::mem::size_of::<libc::inotify_event>())
    }
}

fn graph_home(id: &'static str, manifest: &str) -> (Home, std::path::PathBuf) {
    let mut h = subscription_home(id, "calendar", STALE_SOURCE);
    with_env(&mut h, "TZ", "UTC");
    let plugin = h.data.join("plugins/demo");
    std::fs::create_dir_all(&plugin).unwrap();
    std::fs::write(
        h.data.join("plugins.lock.json"),
        r#"{"plugins":{"demo":{"name":"demo","version":"1","origin":"plugin:demo"}}}"#,
    )
    .unwrap();
    std::fs::write(
        plugin.join("careerbrew-plugin.yaml"),
        format!("name: demo\nversion: '1'\n{manifest}\n"),
    )
    .unwrap();
    let http = h.home.join("http");
    let graph = http.join("graph.microsoft.com");
    std::fs::create_dir_all(&graph).unwrap();
    with_env(&mut h, "CAREERBREW_HTTP_FIXTURES", http.to_str().unwrap());
    // Evidence and the calendar have different Graph queries. Only the
    // calendar asks for busy times.
    std::fs::write(graph.join("v1.0_me_calendarView.json"), r#"{"value":[]}"#).unwrap();
    let reply = graph.join("v1.0_me_calendarView@showAs.json");
    let meeting = serde_json::json!({"value":[{
        "id":"sample","subject":"Completed plugin meeting","showAs":"busy",
        "start":{"dateTime":"2026-11-30T07:00:00Z"},
        "end":{"dateTime":"2026-11-30T07:30:00Z"}
    }]});
    std::fs::write(&reply, meeting.to_string()).unwrap();
    (h, reply)
}

#[test]
fn startup_polls_plugin_outlook_without_a_calendar_file() {
    strict(NOW);
    let (mut h, _reply) = graph_home(
        "plugin-calendar",
        "provides: {evidence_sources: sources.yaml}\npolicy: {allowed_connectors: [outlook]}",
    );
    std::fs::write(
        h.data.join("plugins/demo/sources.yaml"),
        "sources: [{kind: outlook, token: 'env:CB_GRAPH'}]\n",
    )
    .unwrap();
    with_env(&mut h, "CB_GRAPH", "canary-graph-bearer");
    let config = h.data.join("day/calendars.yaml");
    if config.exists() {
        std::fs::remove_file(config).unwrap();
    }
    #[cfg(target_os = "linux")]
    let reads = count_reads(&_reply);
    let got = observe_current(&h, ARGS, &Side::Native);
    assert_eq!(got.code, Some(0), "{:?}", got.events);
    let rows = std::fs::read_to_string(h.data.join("day/2026-11-30.jsonl")).unwrap();
    assert_eq!(rows.matches("outlook:sample").count(), 1);
    assert!(rows.contains("Completed plugin meeting"));
    #[cfg(target_os = "linux")]
    assert_eq!(reads(), 1);
    private_logs(&h, &["canary-graph-bearer"]);
}

#[test]
fn all_graph_addresses_are_checked_before_any_calendar_command() {
    strict(NOW);
    let link = "{kind: ics, url: 'op://sample/ics/link'}";
    for api in [
        "https://faß.example.invalid/v1.0",
        "https://calendar.example.invalid/v1.0?query",
    ] {
        let graph = format!("{{kind: graph, api: '{api}', token: 'op://sample/graph/token'}}");
        for (first, second) in [(link, graph.as_str()), (graph.as_str(), link)] {
            let id = "calendar-address-preflight";
            let mut h = subscription_home(id, "calendar", STALE_SOURCE);
            let (url, requests) = subscription_server(false);
            with_env(&mut h, "CB_LINK", &url);
            fake_tools(
                &mut h,
                &[("op", r#"echo read >> "$HOME/reads"; echo "$CB_LINK""#)],
            );
            std::fs::write(
                h.data.join("day/calendars.yaml"),
                format!("calendars:\n- {first}\n- {second}\n"),
            )
            .unwrap();
            let before = data_tree(&h.data);
            for args in [ARGS, &["day", "plan"][..]] {
                let got = observe_current(&h, args, &Side::Native);
                assert_eq!(got.code, Some(64), "{args:?} {first}");
                assert_eq!(before, data_tree(&h.data));
                assert!(!h.home.join("reads").exists(), "{args:?} {first}");
                assert_eq!(requests.try_iter().count(), 0);
            }
        }
    }
}

#[test]
fn startup_checks_the_configured_graph_host_and_uses_its_path() {
    strict(NOW);
    let (mut h, default_reply) = graph_home(
        "custom-graph-host",
        "policy: {allowed_hosts: [calendar.example.invalid]}",
    );
    let host = h.home.join("http/calendar.example.invalid");
    std::fs::create_dir_all(&host).unwrap();
    let reply = host.join("beta_me_calendarView.json");
    std::fs::copy(&default_reply, &reply).unwrap();
    std::fs::write(
        h.data.join("day/calendars.yaml"),
        "calendars:\n- {kind: graph, api: 'https://calendar.example.invalid/beta///', token: 'env:CB_GRAPH'}\n",
    ).unwrap();
    with_env(&mut h, "CB_GRAPH", "canary-graph-bearer");
    #[cfg(target_os = "linux")]
    let reads = (count_reads(&reply), count_reads(&default_reply));
    let got = observe_current(&h, ARGS, &Side::Native);
    assert_eq!(got.code, Some(0), "{:?}", got.events);
    #[cfg(target_os = "linux")]
    assert_eq!((reads.0(), reads.1()), (1, 0));
    let rows = std::fs::read_to_string(h.data.join("day/2026-11-30.jsonl")).unwrap();
    assert_eq!(rows.matches("outlook:sample").count(), 1);
    private_logs(&h, &["canary-graph-bearer"]);
}

#[test]
fn denied_graph_never_reads_a_token_or_hides_a_healthy_subscription() {
    strict(NOW);
    let graph = "{kind: graph, token: 'op://sample/graph/token'}";
    let ics = "{kind: ics, url: 'env:CB_LINK'}";
    for (first, second) in [(graph, ics), (ics, graph)] {
        let (mut h, _reply) = graph_home(
            "graph-host-denied",
            "policy: {allowed_hosts: [calendar.example.invalid]}",
        );
        fake_tools(
            &mut h,
            &[(
                "op",
                r#"echo read >> "$HOME/reads"; echo canary-graph-bearer"#,
            )],
        );
        let link = h.home.join("healthy.ics");
        std::fs::write(&link,"BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:one\r\nSUMMARY:Healthy subscription\r\nDTSTART:20261130T070000Z\r\nDTEND:20261130T073000Z\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n").unwrap();
        let url = format!("file://{}", link.display());
        with_env(&mut h, "CB_LINK", &url);
        std::fs::write(
            h.data.join("day/calendars.yaml"),
            format!("calendars:\n- {first}\n- {second}\n"),
        )
        .unwrap();
        #[cfg(target_os = "linux")]
        let reads = count_reads(&_reply);
        let got = observe_current(&h, ARGS, &Side::Native);
        assert_eq!(got.code, Some(0), "{:?}", got.events);
        assert!(!h.home.join("reads").exists());
        #[cfg(target_os = "linux")]
        assert_eq!(reads(), 0);
        let rows = std::fs::read_to_string(h.data.join("day/2026-11-30.jsonl")).unwrap();
        assert_eq!(rows.matches("Healthy subscription").count(), 1);
        assert!(!rows.contains("outlook:sample"));
        let events = std::fs::read_to_string(h.data.join("logs/events.jsonl"))
            .unwrap()
            .to_ascii_lowercase();
        assert!(events.lines().any(|row| row.contains("calendar.error")
            && row.contains("graph")
            && row.contains("connectorerror")));
        private_logs(&h, &[&url, "canary-graph-bearer"]);
    }
}

#[test]
fn one_read_per_calendar_and_credential_even_when_rebuilding() {
    strict(NOW);
    for graph in [false, true] {
        for args in [ARGS, &["__day-watch", "--interval=1", "--turns=1"][..]] {
            let mut h = subscription_home("shared-calendar", "calendar", STALE_SOURCE);
            // A bounded watcher still obeys the saved switch. Init leaves it off.
            if args[0] == "__day-watch" {
                std::fs::write(h.data.join("day/watch.json"), r#"{"state":"on"}"#).unwrap();
            }
            let (url, requests) = subscription_server(false);
            with_env(&mut h, "CB_LINK", &url);
            with_env(&mut h, "CB_GRAPH", "canary-graph-bearer");
            fake_tools(
                &mut h,
                &[(
                    "op",
                    r#"case "$2" in
  op://sample/ics/link) echo ics >> "$HOME/reads"; echo "$CB_LINK";;
  op://sample/graph/token) echo graph >> "$HOME/reads"; echo "$CB_GRAPH";;
  *) exit 1;;
esac"#,
                )],
            );
            let source = if graph {
                "kind: graph, token: 'op://sample/graph/token'"
            } else {
                "kind: ics, url: 'op://sample/ics/link'"
            };
            std::fs::write(
                h.data.join("day/calendars.yaml"),
                format!("calendars:\n- {{{source}}}\n"),
            )
            .unwrap();
            let http = h.home.join("http");
            let host = http.join("graph.microsoft.com");
            std::fs::create_dir_all(&host).unwrap();
            let reply = host.join("v1.0_me_calendarView.json");
            std::fs::write(&reply, r#"{"value":[]}"#).unwrap();
            if graph {
                with_env(&mut h, "CAREERBREW_HTTP_FIXTURES", http.to_str().unwrap());
            }
            #[cfg(target_os = "linux")]
            let graph_reads = count_reads(&reply);
            let out = observe_current(&h, args, &Side::Native);
            assert_eq!(out.code, Some(0), "{args:?}");
            assert_eq!(requests.try_iter().count(), usize::from(!graph), "{args:?}");
            #[cfg(target_os = "linux")]
            if graph {
                assert_eq!(graph_reads(), 1, "{args:?}");
            }
            let reads = std::fs::read_to_string(h.home.join("reads")).unwrap();
            assert_eq!(reads.trim(), if graph { "graph" } else { "ics" });
            let events = std::fs::read_to_string(h.data.join("logs/events.jsonl")).unwrap();
            assert!(events.contains("day.cycle"));
            assert!(!events.contains("calendar.error"));
            private_logs(&h, &[&url, "canary-graph-bearer"]);
        }
    }
}
