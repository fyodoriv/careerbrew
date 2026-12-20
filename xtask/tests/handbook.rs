#[path = "support/oracle.rs"]
mod oracle;
#[path = "support/repository_gate.rs"]
mod repository_gate;
use serde_json::{json, Value};
use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Output, Stdio},
};

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap()
}
fn native() -> Command {
    Command::new(env!("CARGO_BIN_EXE_handbook"))
}

// Only the generator attribution and repair instructions name the replacement command.
fn reference_output(dir: &Path) -> Output {
    let mut output = oracle::expected("handbook", dir);
    output.stdout = String::from_utf8(output.stdout)
        .unwrap()
        .replace(
            "scripts/gen-handbook-manifest.py",
            "cargo xtask handbook generate",
        )
        .into_bytes();
    output
}

#[test]
fn generator_rejects_bad_arguments_offline() {
    for (args, code) in [
        (vec!["--help"], 0),
        (vec!["--ref"], 2),
        (vec!["--other"], 2),
        (vec!["--ref", "bad", "--check"], 1),
        (vec!["--ref=bad"], 1),
    ] {
        let temp = tempfile::tempdir().unwrap();
        let out = native()
            .env_clear()
            .current_dir(temp.path())
            .arg("generate")
            .args(args)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(code), "{out:?}");
        assert_eq!(fs::read_dir(temp.path()).unwrap().count(), 0);
    }
}

/// On a synthetic repo the native output must equal what the retired
/// `scripts/check-handbook-coverage.py` printed (`fixtures/oracle`), directly
/// and as the gate's `handbook` step; on this repo the check must pass.
fn compare(root: &Path, gaps: bool, ok: bool) {
    let args = if gaps { vec!["--gaps"] } else { vec![] };
    if root == self::root() {
        let out = native().current_dir(root).args(args).output().unwrap();
        assert_eq!(out.status.success(), ok, "{out:?}");
        return;
    }
    let reference = reference_output(root);
    assert_eq!(reference.status.success(), ok, "{reference:?}");
    if !gaps {
        repository_gate::compare(root, "handbook", false, &reference);
    }
    assert_eq!(
        native().current_dir(root).args(args).output().unwrap(),
        reference
    )
}
#[test]
fn pinned_handbook() {
    compare(root(), true, true)
}

#[test]
fn coverage_controls() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let write = |name: &str, text: &str| {
        let p = dir.join(name);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
    };
    compare(dir, false, false);
    let rev = "a".repeat(40);
    let man = json!({"revision":rev,"count":1,"items":[{"id":"item","kind":"guide","site_url":"url","in_sidebar":false}]});
    write(
        "knowledge/research/tech-interview-handbook-manifest.json",
        &man.to_string(),
    );
    write("skills/test/SKILL.md", "test");
    write("knowledge/cards/test.yaml", "criterion: example\n");
    let item = json!({"id":"item","section":"unit","url":"url","access":"unlisted","decision":"include","reason":"test","consumers":["test"],"cards":"public","deck":"test","coverage":"partial","evidence":[{"path":"knowledge/cards","match":"^criterion:"}]});
    let cov = json!({"source":{"revision":rev},"follow_up_task":"test-id","follow_up_issue":1,"items":[item]});
    let save = |v: &Value| {
        write(
            "knowledge/research/tech-interview-handbook-coverage.yaml",
            &v.to_string(),
        )
    };
    save(&cov);
    compare(dir, false, true);
    compare(dir, true, true);
    for field in [
        "id",
        "url",
        "access",
        "section",
        "reason",
        "decision",
        "coverage",
        "consumers",
        "deck",
        "cards",
        "evidence",
    ] {
        let mut invalid = cov.clone();
        invalid["items"][0].as_object_mut().unwrap().remove(field);
        save(&invalid);
        compare(dir, false, false);
    }
    for change in [
        json!({"id":"other"}),
        json!({"access":"public","url":"wrong","reason":"x".repeat(161)}),
        json!({"consumers":["unknown"],"cards":"private","coverage":"gap"}),
        // Retired tests/unit/test_handbook_coverage.py: an included item needs a consumer, public
        // cards need a real deck, and private cards take no public deck.
        json!({"consumers":[]}),
        json!({"deck":"no-such-deck"}),
        json!({"cards":"private"}),
        json!({"evidence":[{"path":"knowledge/cards","match":"["},{"path":"knowledge/cards","match":"missing"},{"path":"private","match":"criterion"},{"path":"../","match":"criterion"}]}),
        json!({"evidence":[{"path":"knowledge/cards","match":"."},{"path":"knowledge/cards","match":".*"},{"path":"knowledge/cards","match":r"\S"}]}),
    ] {
        let mut invalid = cov.clone();
        invalid["items"][0]
            .as_object_mut()
            .unwrap()
            .extend(change.as_object().unwrap().clone());
        save(&invalid);
        compare(dir, false, false);
    }
    save(&json!({"source":{"revision":"bad"},"follow_up_issue":true,"items":[item,item]}));
    compare(dir, false, false);
    #[cfg(unix)]
    {
        let mut malicious = cov.clone();
        write("private/note", "criterion: hidden");
        std::os::unix::fs::symlink("../private", dir.join("knowledge/alias")).unwrap();
        malicious["items"][0]["evidence"][0]["path"] = json!("knowledge/alias");
        save(&malicious);
        let out = native().current_dir(dir).output().unwrap();
        assert!(!out.status.success());
        assert!(String::from_utf8(out.stdout)
            .unwrap()
            .contains("has no line matching"));
    }
}

fn run(cmd: &mut Command, input: &Value) -> Output {
    let mut child = cmd
        .current_dir(root())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.to_string().as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}

#[test]
fn manifest_bytes_and_rejections() {
    let paths = [
        "apps/website/blog/2020-05-28-x.md",
        "apps/website/contents/folder/page.mdx",
        "apps/website/contents/intro.md",
        "apps/website/contents/_folder/ignore.md",
        "apps/website/experimental/draft.md",
        "apps/website/README.md",
        "README.md",
        "node_modules/readme.md",
        "plain.txt",
        "apps/website/blog/post.md",
    ];
    let tree: Vec<_> = paths
        .iter()
        .map(|p| json!({"path":p,"sha":"blob","type":"blob"}))
        .collect();
    let mut data = json!({"revision":"b".repeat(40),"tree":tree,"sidebar":"['folder/other']","truncated":false,"pages":{
        (paths[0]):"", (paths[1]):"---\nid: other\nslug: 'topic'\n---\nbody",
        (paths[2]):"---\nslug: /\n---\n",(paths[9]):"---\nslug: custom\n---\n"
    }});
    let compare = |data: &Value, ok: bool| {
        // What the retired scripts/gen-handbook-manifest.py `render(build())`
        // printed for the same tree (fixtures/oracle).
        let reference = reference_output(root());
        assert_eq!(reference.status.success(), ok, "{reference:?}");
        assert_eq!(run(native().arg("manifest"), data), reference);
    };
    compare(&data, true);
    data["truncated"] = json!(true);
    compare(&data, false);
    data["truncated"] = json!(false);
    data["tree"]
        .as_array_mut()
        .unwrap()
        .push(json!({"path":"README.mdx","sha":"x","type":"blob"}));
    compare(&data, false);
}

#[test]
fn committed_manifest_contains_only_pinned_metadata() {
    let read = |suffix: &str| {
        fs::read_to_string(root().join(format!(
            "knowledge/research/tech-interview-handbook-{suffix}"
        )))
        .unwrap()
    };
    let manifest: Value = serde_json::from_str(&read("manifest.json")).unwrap();
    let coverage = yaml_rust2::YamlLoader::load_from_str(&read("coverage.yaml")).unwrap();
    let revision = coverage[0]["source"]["revision"].as_str().unwrap();
    assert_eq!(manifest["revision"], revision);
    let keys = [
        "id",
        "path",
        "blob",
        "kind",
        "github_url",
        "site_url",
        "in_sidebar",
    ];
    for item in manifest["items"].as_array().unwrap() {
        assert_eq!(item.as_object().unwrap().len(), keys.len());
        assert!(keys.iter().all(|k| item.get(*k).is_some()));
        let path = item["path"].as_str().unwrap();
        assert_eq!(
            item["github_url"],
            format!("https://github.com/yangshun/tech-interview-handbook/blob/{revision}/{path}")
        );
    }
}

#[test]
fn manifest_page_ids_kinds_and_routes() {
    let paths = [
        "apps/website/contents/algorithms/array.md",
        "apps/website/README.md",
        "README.md",
        "apps/website/contents/_courses/AlgorithmCourses.md",
        "apps/website/contents/algorithms/__template__.md",
        "apps/website/blog/2020-05-28-x.md",
        "apps/website/contents/resume-old.md",
        "apps/website/contents/algorithms/tree.md",
        "apps/website/contents/example.md",
    ];
    let tree: Vec<_> = paths
        .iter()
        .map(|path| json!({"type":"blob","path":path,"sha":"blob"}))
        .collect();
    let snapshot = json!({"revision":"a".repeat(40),"tree":tree,"truncated":false,"sidebar":"['a']","pages":{
        (paths[0]):"", (paths[5]):"", (paths[6]):"---\nslug: resume-overview\n---\n",
        (paths[7]):"---\nid: tree\n---\n",(paths[8]):"---\nid: a\nslug: /b\ntitle: T\n---\nbody"
    }});
    let output = run(native().arg("manifest"), &snapshot);
    assert!(output.status.success(), "{output:?}");
    let data: Value = serde_json::from_slice(&output.stdout).unwrap();
    let page = |i: usize| {
        data["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["path"] == paths[i])
            .unwrap()
    };
    assert_eq!(page(0)["id"], "tih-algorithms-array");
    assert_eq!(page(1)["id"], "tih-apps-website-readme");
    assert_eq!(page(2)["id"], "tih-readme");
    assert_eq!(page(3)["kind"], "partial");
    assert_eq!(page(4)["kind"], "partial");
    assert_eq!(page(5)["kind"], "blog");
    for (i, route) in [
        (5, "blog/2020/05/28/x"),
        (6, "resume-overview"),
        (7, "algorithms/tree"),
        (8, "b"),
    ] {
        assert_eq!(
            page(i)["site_url"],
            format!("https://www.techinterviewhandbook.org/{route}/")
        );
    }
    assert_eq!(page(8)["in_sidebar"], true);
}
