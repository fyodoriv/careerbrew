//! `day suggest` (`cmd_day_suggest`, `inbox.suggest`): a plugin adds its own
//! suggestion. A child of `rust16.rs`.
use super::*;

/// The missing-plugin and missing-flag errors, and the write for an
/// installed plugin. None refuses, before any write but the inbox lock.
pub(super) fn run(args: &Parsed, ctx: &Ctx, terms: &[String]) -> Option<Outcome> {
    let plugin = args.text("plugin")?;
    let command = "day.suggest";
    let is_installed = || {
        Some(
            careerbrew_setup::redaction::installed()?
                .iter()
                .any(|p| p.name == plugin),
        )
    };
    let missing_plugin = || {
        pin_local_clock(&ctx.root)?;
        let message = format!("plugin {plugin} is not installed (see `careerbrew plugin list`)");
        let outcome = super::super::rust14::cli_error(ctx, command, "inboxerror", &message);
        super::super::said(outcome, terms, Said::One)
    };
    if !is_installed()? {
        return missing_plugin();
    }
    let root = ctx.root.as_path();
    let (now, _) = inbox_now(root)?;
    let mut given = [""; 6];
    for (slot, name) in given
        .iter_mut()
        .zip(["what", "why", "accept", "ref", "task", "link"])
    {
        *slot = args.text(name).unwrap_or("");
    }
    let new = match inbox::suggestion(plugin, given, &now, terms).ok()? {
        Ok(new) => new,
        Err(missing) => {
            let message =
                format!("a suggestion needs {missing}: say what it is, why, and what Accept does");
            return ctx.python_error(command, "inboxerror", &message);
        }
    };
    let context = inbox_vault()?;
    let store = context.store();
    std::fs::create_dir_all(root.join("day")).ok()?;
    let _lock = careerbrew_vault::lock::acquire_exact(&root.join("day/inbox.lock")).ok()?;
    // Purge can finish while the suggestion waits for the Inbox.
    match is_installed() {
        Some(true) => {}
        Some(false) => return missing_plugin(),
        None => return inbox_not_saved(ctx, command, ErrorKind::Other, terms),
    }
    let path = root.join("day/suggestions.jsonl");
    if std::fs::symlink_metadata(&path).is_ok_and(|meta| !meta.is_file()) {
        return None;
    }
    let old = store
        .read_text(&path, None, false)
        .ok()?
        .unwrap_or_default();
    let key = |row: &Canon| (get(row, "origin").cloned(), get(row, "ref").cloned());
    let mut rows = String::new();
    for line in careerbrew_policy::text::splitlines(&old) {
        if line.chars().all(py_space) {
            continue;
        }
        let row = careerbrew_vault::json_yaml::json_read(line).ok()?;
        if !plain_canon(&row) || !matches!(row, Canon::Map(_)) {
            return None;
        }
        if key(&row) != key(&new.row) {
            rows.push_str(&careerbrew_vault::json_yaml::json_line(&row).ok()?);
        }
    }
    rows.push_str(&careerbrew_vault::json_yaml::json_line(&new.row).ok()?);
    let items = inbox::load(&store, root).ok()?.1;
    let (items, status) = inbox::offer(&items, &new.item, &new.id, now).ok()?;
    let body = inbox::inbox_json(&items).ok()?;
    let id = &new.id;
    let line = if status == "decided" {
        format!("{id} was already decided; it does not come back (see: careerbrew day suggestions --plugin {plugin})")
    } else {
        format!("suggested {id} ({status}, plugin {plugin}): it waits in the inbox until the owner accepts or dismisses it")
    };
    let line = say_one(&line, terms)?;
    // Writes start here: a failure is reported, never handed to Python.
    let written = store.write_text(&path, &rows).and_then(|()| {
        if status == "decided" {
            return Ok(());
        }
        store.write_text(&root.join("day/inbox.json"), &body)
    });
    if written.is_err() {
        return inbox_not_saved(ctx, command, ErrorKind::Other, terms);
    }
    let _ = careerbrew_feed::emit(
        &ctx.root,
        "day.inbox.suggest",
        vec![
            ("source_kind", Canon::Str("plugin".to_owned())),
            ("status", Canon::Str(status.to_owned())),
        ],
    );
    Some(out(line, 0))
}
