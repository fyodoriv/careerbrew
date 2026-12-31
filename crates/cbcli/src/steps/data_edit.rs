//! `data edit` in a terminal (`cli.cmd_data_edit`, #1835): a plaintext copy
//! in a private folder of the data root, the owner's editor, one format
//! check, then an encrypted save. Every file is compared and saved under its
//! lock, so a change made while the editor was open stays.
use super::{rust24, Ctx};
use crate::Outcome;
use std::io::Write as _;
use std::os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _, PermissionsExt as _};
use std::path::Path;

fn answer(line: String, code: i32) -> Outcome {
    Outcome {
        stdout: format!("{line}\n"),
        stderr: String::new(),
        code,
        emit_event: code != 2,
    }
}

/// An error line after the editor step. Python never runs from here.
fn stop(ctx: &Ctx, class: &str, message: &str, code: i32) -> Option<Outcome> {
    let mut out = ctx.python_error("data.edit", class, message)?;
    out.code = code;
    Some(out)
}

/// The editor shares the terminal, so Ctrl-C reaches it and this process.
/// Ignore it here while the editor runs, or the plaintext copy would stay.
fn wait_for(mut child: std::process::Child) -> std::io::Result<std::process::ExitStatus> {
    // SAFETY: `signal` sets and restores a disposition; no handler runs.
    let old = [libc::SIGINT, libc::SIGQUIT]
        .map(|signal| (signal, unsafe { libc::signal(signal, libc::SIG_IGN) }));
    let status = child.wait();
    for (signal, handler) in old {
        // SAFETY: restores the value `signal` returned above.
        unsafe { libc::signal(signal, handler) };
    }
    status
}

/// Text as Python's `read_text` gives it (universal newlines).
fn universal(text: String) -> String {
    if text.contains('\r') {
        text.replace("\r\n", "\n").replace('\r', "\n")
    } else {
        text
    }
}

fn yaml(target: &Path) -> bool {
    matches!(
        target.extension().and_then(|suffix| suffix.to_str()),
        Some("yaml" | "yml")
    )
}

fn readable(target: &Path, text: &str) -> bool {
    match target.extension().and_then(|suffix| suffix.to_str()) {
        Some("yaml" | "yml") => careerbrew_vault::json_yaml::yaml_read(text).is_ok(),
        // The YAML reader drops one mark itself; `json_read` takes none.
        Some("json") => {
            careerbrew_vault::json_yaml::json_read(text.strip_prefix('\u{feff}').unwrap_or(text))
                .is_ok()
        }
        _ => true,
    }
}

/// The files that texts send a person to before they exist (#3188), each
/// with its empty valid form: comments only, with one example to copy.
pub(super) fn starting_text(name: &str) -> Option<&'static str> {
    Some(match name {
        super::week_directions::FILE => concat!(
            "# List directions in priority order. Remove the leading # and space to start.\n",
            "# - name: Reliability\n",
            "#   projects: [synthetic-importer]\n",
            "#   words: [retry]\n",
        ),
        "jobs/preferences-2027.yaml" => concat!(
            "# Your pay and hours now. Remove the `#` and use your numbers.\n",
            "# current_pay_cad_year: 100000\n",
            "# current_hours_week: 40\n",
        ),
        "jobs/target.yaml" => concat!(
            "# Your job-switch timing, in weeks. Remove the `#` to change one.\n",
            "# notice_weeks: 2\n",
            "# max_gap_weeks: 0\n",
            "# negotiate_weeks: 1\n",
            "# loop_weeks: 3\n",
            "# response_weeks: 2\n",
        ),
        "jobs/market.yaml" => concat!(
            "# Your own market rows. Sections: pay, postings, hiring, permits.\n",
            "# pay:\n",
            "#   - {id: my-offer, city: toronto, role: ai-engineer, level: staff,\n",
            "#      currency: CAD, low: 200000, mid: 200000, high: 200000,\n",
            "#      salary_only: true, basis: offer}\n",
        ),
        super::work_rank::FILE => concat!(
            "# Remove the leading # and space. Use a name from project_priority.\n",
            "# Set kind to goal or upkeep. Describe your goal in your own words.\n",
            "# enabled: true\n",
            "# projects:\n",
            "#   sample: {kind: goal, goal: Make imports more reliable}\n",
        ),
        "work/feed-rules.yaml" => concat!(
            "# Your feed rules. They run before the built-in rules.\n",
            "# rules:\n",
            "#   - {name: alerts, when: {source: slack, channel: 'alerts-*'}, triage: noise}\n",
            "#   - {name: family, when: {text: [dentist]}, personal: true}\n",
        ),
        _ => return None,
    })
}

/// `name` is a plain relative path that `data_file_found` accepted as a file,
/// or a file with a [`starting_text`] that is not there.
/// None hands over, and only before the first write.
pub(super) fn edit(ctx: &Ctx, name: &str) -> Option<Outcome> {
    let editor = match std::env::var_os("EDITOR") {
        Some(value) => value.into_string().ok()?,
        None => "vi".to_owned(),
    };
    let argv = match careerbrew_voice::shlex::split(&editor) {
        Ok(argv) if !argv.is_empty() => argv,
        Ok(_) => {
            return stop(
                ctx,
                "valueerror",
                "EDITOR is empty, so set it to your editor or unset it",
                2,
            )
        }
        Err(error) => return stop(ctx, "valueerror", &error.message, 2),
    };
    let terms = ctx.say_terms()?;
    let root = ctx.root.canonicalize().ok()?;
    let target = root.join(name);
    let vault = rust24::vault_context()?;
    let store = vault.store();
    let original = store.read_text(&target, None, true).ok()?;
    let read_bets = || {
        let empty = careerbrew_vault::canon::Canon::Map(Vec::new());
        store.read_yaml(&target, empty, false).ok()
    };
    let old_bets = name.ends_with("bets.yaml").then(read_bets).flatten();
    let start = match original {
        Some(_) => "",
        None => starting_text(name).unwrap_or(""),
    };
    // Python edits and saves a file with a second byte-order mark.
    if yaml(&target)
        && original
            .as_deref()
            .is_some_and(careerbrew_vault::json_yaml::stray_mark)
    {
        return None;
    }
    let scratch = ctx.root.join(".edit");
    if scratch.symlink_metadata().is_ok_and(|meta| !meta.is_dir()) {
        return stop(
            ctx,
            "oserror",
            ".edit in the data folder is not a folder, so remove it and try again",
            2,
        );
    }
    // A key that cannot be made would lose the edit after the editor closes.
    store.prepare_write_key().ok()?;

    let unwritable = "the private editing folder cannot be written; check its permissions";
    if std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&scratch)
        .is_err()
    {
        return stop(ctx, "oserror", unwritable, 2);
    }
    let Ok(folder) = tempfile::Builder::new().prefix("tmp").tempdir_in(&scratch) else {
        return stop(ctx, "oserror", unwritable, 2);
    };
    let tmp = folder.path().join(target.file_name()?);
    let copied = std::fs::set_permissions(folder.path(), std::fs::Permissions::from_mode(0o700))
        .and_then(|()| {
            let mut file = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&tmp)?;
            file.write_all(original.as_deref().unwrap_or(start).as_bytes())
        });
    if copied.is_err() {
        return stop(ctx, "oserror", unwritable, 2);
    }
    let status = std::process::Command::new(&argv[0])
        .args(&argv[1..])
        .arg(&tmp)
        .spawn()
        .and_then(wait_for);
    match status {
        Ok(status) if status.success() => {}
        Ok(_) => {
            return stop(
                ctx,
                "calledprocesserror",
                "the editor stopped with an error, so nothing was saved",
                1,
            )
        }
        Err(error) => {
            let class = match error.kind() {
                std::io::ErrorKind::NotFound => "filenotfounderror",
                std::io::ErrorKind::PermissionDenied => "permissionerror",
                _ => "oserror",
            };
            let text = error.to_string();
            let text = text.split(" (os error").next().unwrap_or_default();
            let number = error.raw_os_error().unwrap_or_default();
            let message = format!("[Errno {number}] {text}: '{}'", argv[0]);
            return stop(ctx, class, &message, 2);
        }
    }
    let Ok(bytes) = std::fs::read(&tmp) else {
        return stop(
            ctx,
            "oserror",
            "the edited copy cannot be read, so nothing was saved",
            2,
        );
    };
    let Ok(text) = String::from_utf8(bytes) else {
        return stop(
            ctx,
            "unicodedecodeerror",
            "the edited file is not UTF-8 text, so nothing was saved",
            2,
        );
    };
    let text = universal(text);
    if !readable(&target, &text) {
        // As in Python, the plaintext copy goes with its folder: nothing
        // under `.edit/` is ever sealed, so no rejected text stays there.
        let message = if yaml(&target) && careerbrew_vault::json_yaml::stray_mark(&text) {
            "the edited file holds a second byte-order mark, so nothing was saved: delete the mark"
        } else {
            "the edited file is not valid YAML or JSON, so nothing was saved"
        };
        return stop(ctx, "valueerror", message, 2);
    }

    // An empty file can differ from no file, so an untouched form makes none.
    if original.is_none() && !start.is_empty() && text == start {
        return Some(answer(
            format!("nothing changed, so {name} was not made"),
            0,
        ));
    }
    if target
        .parent()
        .is_some_and(|parent| std::fs::create_dir_all(parent).is_err())
    {
        return stop(
            ctx,
            "oserror",
            "the file could not be saved; check the data folder and try again",
            2,
        );
    }

    let save = || store.write_text(&target, &text).is_ok();
    let is_target =
        |path: &Path| target == path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    // Under the file's lock: saved only when nothing saved it meanwhile.
    let save_unchanged = || {
        let unchanged = store
            .read_text(&target, None, false)
            .is_ok_and(|now| now == original);
        unchanged.then(save)
    };
    let projects = root.join("work").join("projects.yaml");
    let bets = root.join("indie").join("bets.yaml");
    let is_bets = is_target(&bets);
    let (what, saved) = if is_target(&projects) {
        let kept = || {
            let there = projects.canonicalize().is_ok_and(|now| now == target);
            there.then(save_unchanged).flatten()
        };
        ("projects", rust24::under_lock(ctx, kept))
    } else if is_bets {
        let lock = super::rust25::lock_bets(&root);
        ("bets", lock.map(|_bets| save_unchanged()))
    } else if is_target(&root.join("profile.yaml")) {
        // The lock of `data set profile.yaml`, imports and new-user setup.
        let held = root.join(".profile-set.lock");
        let lock = careerbrew_vault::lock::with_exact_lock(&held, save_unchanged);
        (name, lock.ok())
    } else if is_target(&root.join("prep").join("stories.yaml"))
        || is_target(&root.join("work").join("connectors.yaml"))
    {
        // The folder lock of `prep story` and of the connector writers, so
        // neither writer loses the other's change.
        let lock = careerbrew_vault::lock::acquire_parent(&target);
        (name, lock.ok().map(|_folder| save_unchanged()))
    } else if is_target(&root.join("work").join("feed-rules.yaml")) {
        // The lock of an accepted suggestion, which adds a rule.
        let held = careerbrew_feed::feed::feed_dir(&root).join(".lock");
        let lock = careerbrew_vault::lock::with_exact_lock(&held, save_unchanged);
        (name, lock.ok())
    } else {
        let lock = careerbrew_vault::lock::with_lock(&target, save_unchanged);
        (name, lock.ok())
    };
    match saved {
        Some(Some(true)) => {}
        Some(None) => {
            let line = format!("{what} changed while the editor was open. Reopen the file and apply your edit again.");
            let line = super::say_text(&line, &terms);
            return Some(answer(line.trim_end_matches('\n').to_owned(), 1));
        }
        _ => {
            return stop(
                ctx,
                "oserror",
                "the file could not be saved; check the data folder and try again",
                2,
            )
        }
    }
    let sealed = if store.encryption_enabled() {
        " (encrypted)"
    } else {
        ""
    };
    let mut said = format!("saved {name}{sealed}");
    let new_bets = is_bets.then(read_bets).flatten();
    if let (Some(old), Some(new)) = (&old_bets, &new_bets) {
        let changed = super::rust25::changed_lines(old, new);
        if !changed.is_empty() {
            said.push_str(&format!(
                "\nchanged the measure command or a line of bet {}",
                changed.join(", ")
            ));
        }
    }
    let line = super::say_text(&said, &terms);
    Some(answer(line.trim_end_matches('\n').to_owned(), 0))
}
