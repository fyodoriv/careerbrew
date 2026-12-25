//! Native boundaries whose caller supplies transport or saved-input options.
use careerbrew_sources::{http, mail};

#[test]
fn connector_redirects_respect_scheme_origin_port_and_all_token_headers() {
    let start = "https://jira.example.com/from";
    let same = "https://jira.example.com:443/to";
    let changed_port = "https://jira.example.com:0/to";
    let changed_host = "https://wiki.example.com/to";
    let downgrade = "http://jira.example.com/to";
    let allowed = ["example.com".to_owned()];
    for name in ["Authorization", "PRIVATE-TOKEN", "Cookie"] {
        let headers = [name.to_owned()];
        assert_eq!(
            http::redirect(start, same, &headers, Some(&allowed)).unwrap(),
            same
        );
        for target in [changed_port, changed_host] {
            let error = http::redirect(start, target, &headers, Some(&allowed)).unwrap_err();
            assert!(error.message.contains("carries a token"), "{error:?}");
        }
        let error = http::redirect(start, downgrade, &headers, Some(&allowed)).unwrap_err();
        assert!(error.message.contains("plain HTTP"), "{error:?}");
    }
    assert_eq!(
        http::redirect(start, changed_host, &[], Some(&allowed)).unwrap(),
        changed_host
    );
    let error = http::redirect(start, downgrade, &[], Some(&allowed)).unwrap_err();
    assert!(error.message.contains("plain HTTP"), "{error:?}");
    let error = http::redirect(
        start,
        "https://elsewhere.example.org/to",
        &[],
        Some(&allowed),
    )
    .unwrap_err();
    assert!(error.message.contains("allowed_hosts"), "{error:?}");
}

#[test]
fn interview_subjects_keep_real_invites_and_drop_marketing() {
    let cases = [
        (true, "Your interviews are scheduled"),
        (true, "Interviewing with us: schedule"),
        (true, "Interview invite"),
        (true, "Recruiter call"),
        (true, "Phone screen"),
        (true, "Technical screen"),
        (true, "On-site schedule"),
        (true, "Coding challenge"),
        (true, "Job offer"),
        (true, "Your offer letter"),
        (false, "Our best offer"),
        (false, "Product availability update"),
        (false, "Try Recruiter Lite free"),
        (false, "Next steps on your application"),
        (false, "Limited time offer"),
        (false, "New product availability"),
        (false, "Recruiter newsletter"),
        (false, "Next steps"),
        (false, "Your weekly digest"),
        (false, "Free trial"),
    ];
    let rows = cases
        .iter()
        .enumerate()
        .map(|(index, (_, subject))| mail::Message {
            id: index.to_string(),
            sender: String::new(),
            subject: (*subject).to_owned(),
            received: String::new(),
            account: "fixture".to_owned(),
        })
        .collect::<Vec<_>>();
    let groups = mail::classify(&rows);
    let expected = cases
        .iter()
        .zip(&rows)
        .filter(|((invite, _), _)| *invite)
        .map(|(_, row)| row.id.as_str())
        .collect::<Vec<_>>();
    assert_eq!(groups["interview"], serde_json::json!(expected));
}
