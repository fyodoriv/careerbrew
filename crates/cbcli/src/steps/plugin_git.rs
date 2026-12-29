//! Git-backed plugin installs. A signed release hands only the verified
//! commit to the existing plugin installer.
use super::{plugin_install, Ctx};
use crate::handover::blame;
use crate::Outcome;
use careerbrew_vault::canon::Canon;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const VERIFY_ERROR: &str = "release verification failed (fix: supply an SSH-signed tag and its trusted public key or allowed-signers file)";
const INSTALL_ERROR: &str = "could not install the plugin safely; check its manifest, settings and installed copy before retrying";

/// Git for a signed release: only the file, https and ssh transports.
fn git(dir: &Path, args: &[&str]) -> Option<Output> {
    let release = [
        "-c",
        "protocol.allow=never",
        "-c",
        "protocol.file.allow=always",
        "-c",
        "protocol.https.allow=always",
        "-c",
        "protocol.ssh.allow=always",
    ];
    run_git(dir, &release, args)
}

/// A plain clone keeps git's own transport policy, as Python's `_fetch` does.
fn clone(dir: &Path, source: &str, checkout: &str) -> Option<Output> {
    run_git(dir, &[], &["clone", "--depth", "1", "--", source, checkout])
}

fn clone_error(output: &Output, terms: &[String]) -> String {
    let stderr = String::from_utf8_lossy(&output.stderr);
    let detail =
        careerbrew_policy::outputs::cut(careerbrew_policy::text::strip(&stderr), 200, terms);
    format!("could not clone plugin source (fix: check the URL and your git access): {detail}")
}

#[cfg(all(test, unix))]
#[test]
fn clone_errors_hide_terms_on_the_stderr_boundary() {
    use std::os::unix::process::ExitStatusExt;
    let output = Output {
        status: std::process::ExitStatus::from_raw(256),
        stdout: Vec::new(),
        stderr: format!("{} Zorblatt", "q".repeat(195)).into_bytes(),
    };
    let error = clone_error(&output, &["Zorblatt".into()]);
    assert!(error.contains("qqqq") && !error.contains("Zorb"));
}

fn run_git(dir: &Path, policy: &[&str], args: &[&str]) -> Option<Output> {
    let mut cmd = Command::new("git");
    cmd.current_dir(dir)
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("LC_ALL", "C")
        .env("GIT_NO_REPLACE_OBJECTS", "1")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_CONFIG_COUNT", "0")
        .args(["-c", "core.hooksPath=/dev/null"])
        .args(policy)
        .args(args)
        .stdin(Stdio::null());
    for key in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_COMMON_DIR",
        "GIT_INDEX_FILE",
        "GIT_OBJECT_DIRECTORY",
        "GIT_ALTERNATE_OBJECT_DIRECTORIES",
        "GIT_CONFIG_PARAMETERS",
    ] {
        cmd.env_remove(key);
    }
    cmd.output().ok()
}

fn successful(dir: &Path, args: &[&str]) -> Option<Output> {
    git(dir, args).filter(|result| result.status.success())
}

fn valid_tag(tag: &str) -> bool {
    tag.starts_with(|c: char| c.is_ascii_alphanumeric())
        && tag
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._/-".contains(&b))
}

fn allowed_signers(signer: &str, scratch: &Path) -> Option<(PathBuf, String)> {
    let public_key =
        regex::Regex::new(r"^((?:ssh-|ecdsa-|sk-)[^\s]+ [A-Za-z0-9+/]+=*)(?: [^\r\n]*)?$").ok()?;
    if let Some(found) = public_key.captures(signer) {
        let key = found.get(1)?.as_str();
        let path = scratch.join("allowed_signers");
        std::fs::write(&path, format!("release {key}\n")).ok()?;
        return Some((path, key.to_owned()));
    }
    let expanded = crate::events::expand_user(signer, std::env::var("HOME").ok())?;
    let path = std::fs::canonicalize(expanded).ok()?;
    path.is_file()
        .then(|| Some((path.clone(), path.to_str()?.to_owned())))?
}

fn verified_checkout(
    source: &str,
    tag: &str,
    signer: &str,
    scratch: &Path,
) -> Option<Vec<(&'static str, String)>> {
    if !valid_tag(tag) {
        return None;
    }
    let (allowed, signer) = allowed_signers(signer, scratch)?;
    let checkout = scratch.join("plugin");
    std::fs::create_dir(&checkout).ok()?;
    let reference = format!("refs/tags/{tag}");
    successful(&checkout, &["check-ref-format", &reference])?;
    successful(&checkout, &["init", "--quiet", "--template="])?;
    successful(
        &checkout,
        &[
            "fetch",
            "--depth=1",
            "--no-tags",
            "--",
            source,
            &format!("{reference}:{reference}"),
        ],
    )?;
    let metadata = successful(
        &checkout,
        &[
            "for-each-ref",
            "--format=%(objecttype)%00%(tag)%00%(objectname)",
            &reference,
        ],
    )?;
    let metadata = std::str::from_utf8(&metadata.stdout).ok()?.trim_end();
    let mut fields = metadata.split('\0');
    if fields.next()? != "tag" || fields.next()? != tag {
        return None;
    }
    let oid = fields.next()?;
    if fields.next().is_some()
        || !matches!(oid.len(), 40 | 64)
        || !oid.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return None;
    }
    let setting = format!("gpg.ssh.allowedSignersFile={}", allowed.to_str()?);
    let checked = successful(
        &checkout,
        &[
            "-c",
            &setting,
            "-c",
            "gpg.openpgp.program=false",
            "-c",
            "gpg.x509.program=false",
            "-c",
            "gpg.ssh.program=ssh-keygen",
            "verify-tag",
            oid,
        ],
    )?;
    let stderr = std::str::from_utf8(&checked.stderr).ok()?;
    let signature = regex::Regex::new(
        r#"(?m)^Good "git" signature for [^\r\n]+ with [^\s]+ key (SHA256:[A-Za-z0-9+/]+)$"#,
    )
    .ok()?;
    let fingerprint = signature.captures(stderr)?.get(1)?.as_str();
    successful(
        &checkout,
        &["checkout", "--detach", &format!("{oid}^{{commit}}")],
    )?;
    std::fs::remove_dir_all(checkout.join(".git")).ok()?;
    Some(vec![
        ("tag", tag.to_owned()),
        ("tag_oid", oid.to_owned()),
        ("signer", signer),
        ("signer_fingerprint", fingerprint.to_owned()),
    ])
}

pub(super) struct Existing<'a> {
    pub name: &'a str,
    pub first: &'a str,
    pub pin: Option<&'a str>,
}

pub(super) struct Release<'a> {
    pub tag: &'a str,
    pub signer: &'a str,
}

fn remote_protocol(source: &str) -> Option<&str> {
    if let Some((protocol, _)) = source.split_once("://") {
        return Some(protocol);
    }
    let (host, path) = source.split_once(':')?;
    if !host.starts_with('-')
        && host.bytes().any(|byte| byte.is_ascii_alphanumeric())
        && host
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b".@_-".contains(&byte))
        && !path.is_empty()
    {
        return Some("ssh");
    }
    None
}

fn git_available(source: &str) -> Option<()> {
    let path = std::env::var_os("PATH")?;
    if !std::env::split_paths(&path).all(|part| part.is_absolute())
        || std::env::var_os("GIT_EXEC_PATH").is_some()
    {
        return None;
    }
    let protocol = remote_protocol(source)?;
    // A plain clone takes any transport, under git's own protocol policy.
    if std::env::var("GIT_ALLOW_PROTOCOL")
        .is_ok_and(|allowed| !allowed.split(':').any(|item| item == protocol))
    {
        return blame("Git settings block this transport");
    }
    Some(())
}

pub(super) fn prepare_new_user(
    ctx: &Ctx,
    source: &str,
    must_finish: &mut bool,
) -> Option<Result<plugin_install::Prepared, Outcome>> {
    let vault = careerbrew_vault::transfer::Context::from_env().ok()?;
    if vault.root != ctx.root {
        return None;
    }
    let terms = ctx.say_terms()?;
    let failed = |message: &str| {
        let error = super::rust14::cli_error(ctx, "machine.new-user", "pluginerror", message);
        super::said(error, &terms, super::Said::One).map(Err)
    };
    let store = vault.store();
    let scratch = tempfile::Builder::new()
        .prefix("careerbrew-plugin-")
        .tempdir()
        .ok()?;
    let checkout = scratch.path().canonicalize().ok()?.join("plugin");
    // This is the user's interactive clone. Like Python, inherit their Git
    // configuration, working directory and input. Capture the error text.
    let child = Command::new("git")
        .args(["clone", "--depth", "1", "--", source])
        .arg(&checkout)
        .stdin(Stdio::inherit())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .ok()?;
    *must_finish = true;
    let output = child.wait_with_output().ok()?;
    if !output.status.success() {
        return failed(&clone_error(&output, &terms));
    }
    let installed = plugin_install::read_installed(&ctx.root, &store)?;
    if let Some(message) =
        plugin_install::source_refusal(&store, &checkout, None, &installed.plugins)
    {
        return failed(&message);
    }
    let source_path = checkout.to_str()?;
    if let Err(message) = plugin_install::add_settings_preflight(ctx, &store, &checkout)? {
        return Some(Err(super::rust05::settings_refusal(message)));
    }
    let prepared = plugin_install::prepare_source(
        ctx,
        &store,
        source_path,
        false,
        None,
        plugin_install::SourceMode::Git {
            include_history: true,
            deploy: true,
        },
    )?;
    let mut prepared = prepared.with_installed(ctx, &store, installed)?;
    if let Err(message) = prepared.plan_deployment(&vault) {
        return failed(&message);
    }
    prepared.terms_after(ctx)?;
    Some(Ok(prepared.with_checkout(source, scratch)))
}

struct Checkout {
    scratch: tempfile::TempDir,
    root: PathBuf,
    release_fields: Vec<(Canon, Canon)>,
}

fn prepare_checkout(
    terms: &[String],
    source: &str,
    release: Option<&Release<'_>>,
    pin: Option<&str>,
) -> Option<Result<Checkout, String>> {
    git_available(source)?;
    if let Some(release) = release {
        // Python fetches a release only over these three transports.
        if !matches!(remote_protocol(source)?, "file" | "https" | "ssh") {
            return Some(Err(VERIFY_ERROR.into()));
        }
        let signer = release.signer;
        let public_key = signer.split_once(' ').is_some_and(|(kind, _)| {
            kind.starts_with("ssh-") || kind.starts_with("ecdsa-") || kind.starts_with("sk-")
        });
        if !public_key && !Path::new(signer).is_absolute() && !signer.starts_with("~/") {
            return None;
        }
    }
    // Checkout is preparation only. Keep it outside the vault so a source
    // that needs Python does not leave any native data changes behind.
    let scratch = tempfile::Builder::new()
        .prefix("careerbrew-plugin-")
        .tempdir()
        .ok()?;
    let checkout = scratch.path().join("plugin");
    let release_fields = if let Some(release) = release {
        let Some(fields) = verified_checkout(source, release.tag, release.signer, scratch.path())
        else {
            return Some(Err(VERIFY_ERROR.into()));
        };
        if let Some(pin) = pin {
            if !fields
                .iter()
                .any(|(key, value)| *key == "tag_oid" && value == pin)
            {
                return Some(Err(
                    "installed release tag moved (fix: choose a new signed tag with plugin update)"
                        .into(),
                ));
            }
        }
        fields
    } else {
        let cloned = clone(scratch.path(), source, checkout.to_str()?)?;
        if !cloned.status.success() {
            return Some(Err(clone_error(&cloned, terms)));
        }
        Vec::new()
    };
    let checkout = std::fs::canonicalize(&checkout).ok()?;
    let release_fields = release_fields
        .into_iter()
        .map(|(key, value)| (Canon::Str(key.into()), Canon::Str(value)))
        .collect();
    Some(Ok(Checkout {
        scratch,
        root: checkout,
        release_fields,
    }))
}

pub(super) enum RefreshError {
    Checkout(String),
    Settings(String),
}

pub(super) fn prepare_refresh(
    ctx: &Ctx,
    store: &careerbrew_vault::store::Store,
    source: &str,
    allow_exec: bool,
    existing: Existing<'_>,
    release: Option<Release<'_>>,
) -> Option<Result<plugin_install::Prepared, RefreshError>> {
    let checkout =
        match prepare_checkout(&ctx.say_terms()?, source, release.as_ref(), existing.pin)? {
            Ok(checkout) => checkout,
            Err(message) => return Some(Err(RefreshError::Checkout(message))),
        };
    if let Err(message) = plugin_install::add_settings_preflight(ctx, store, &checkout.root)? {
        return Some(Err(RefreshError::Settings(message)));
    }
    // A plain source whose manifest was renamed is a new plugin.
    let renamed = release.is_none()
        && plugin_install::manifest_name(store, &checkout.root)
            .is_some_and(|name| name != existing.name);
    let prepared = plugin_install::prepare_source(
        ctx,
        store,
        checkout.root.to_str()?,
        allow_exec,
        (!renamed).then_some((existing.name, existing.first)),
        plugin_install::SourceMode::Git {
            include_history: release.is_none(),
            deploy: true,
        },
    )?;
    Some(Ok(prepared.with_release_checkout(
        source,
        checkout.scratch,
        checkout.release_fields,
    )))
}

pub(super) fn install(
    ctx: &Ctx,
    command: &str,
    source: &str,
    allow_exec: bool,
    existing: Option<Existing<'_>>,
    release: Option<Release<'_>>,
) -> Option<Outcome> {
    if !super::unowned::review_clock_ok() {
        return None;
    }
    if release.is_none() {
        let local = crate::events::expand_user(source, std::env::var("HOME").ok())?;
        if Path::new(&local).is_dir() {
            return None;
        }
    }
    let terms = ctx.say_terms()?;
    let failed = |message: &str| {
        super::said(
            super::rust14::cli_error(ctx, command, "pluginerror", message),
            &terms,
            super::Said::One,
        )
    };
    let checkout = match prepare_checkout(
        &terms,
        source,
        release.as_ref(),
        existing.as_ref().and_then(|old| old.pin),
    )? {
        Ok(checkout) => checkout,
        Err(message) => return failed(&message),
    };
    let vault = careerbrew_vault::transfer::Context::from_env().ok()?;
    let store = vault.store();
    let lock_path = careerbrew_setup::plugins::lock_path(&ctx.root);
    let _guard = careerbrew_vault::lock::acquire_parent(&lock_path).ok()?;
    if command == "plugin.add" {
        super::rust07::finish_removal(ctx, &vault)?;
    }
    let mut installed = plugin_install::read_installed(&ctx.root, &store)?;
    let current_plugins = installed.plugins.clone();
    // A plain source whose manifest was renamed is a new plugin.
    let renamed = release.is_none()
        && existing.as_ref().is_some_and(|old| {
            plugin_install::manifest_name(&store, &checkout.root)
                .is_some_and(|name| name != old.name)
        });
    let refresh = if let Some(old) = &existing {
        let index = installed
            .plugins
            .iter()
            .position(|plugin| plugin.name == old.name)?;
        let prior = &installed.plugins[index];
        if prior.entry.get("source")?.as_str()? != source
            || (old.pin.is_some() && prior.entry.get("tag_oid")?.as_str() != old.pin)
        {
            return failed("plugin lock changed during the release check; retry the command");
        }
        if renamed {
            None
        } else {
            installed.plugins.remove(index);
            Some((old.name, old.first))
        }
    } else {
        None
    };
    let expected = release.as_ref().and(existing.as_ref()).map(|old| old.name);
    if let Some(message) =
        plugin_install::source_refusal(&store, &checkout.root, expected, &installed.plugins)
    {
        return failed(&message);
    }
    if let Err(message) = plugin_install::add_settings_preflight(ctx, &store, &checkout.root)? {
        return Some(super::rust05::settings_refusal(message));
    }
    let mut prepared = plugin_install::prepare_source(
        ctx,
        &store,
        checkout.root.to_str()?,
        allow_exec,
        refresh,
        plugin_install::SourceMode::Git {
            include_history: release.is_none(),
            deploy: true,
        },
    )?;
    let replaced = if existing.is_some() && !renamed {
        true
    } else {
        match prepared.replace_installed(ctx, &mut installed)? {
            Ok(replaced) => replaced,
            Err(message) => return failed(message),
        }
    };
    let mut prepared = prepared.with_installed(ctx, &store, installed)?;
    let deployment = if replaced {
        prepared.plan_redeployment(&vault, &current_plugins)
    } else {
        prepared.plan_deployment(&vault)
    };
    if let Err(message) = deployment {
        return failed(&message);
    }
    let Some(after) = prepared.terms_after(ctx) else {
        return failed("could not read the plugin terms; check the terms file and local data key before retrying");
    };
    let line = match command {
        "plugin.refresh" => format!("refreshed 1 plugin(s): {}", existing.as_ref()?.name),
        "plugin.update" => format!("updated plugin {} to {}", prepared.name, release?.tag),
        _ => format!(
            "added plugin {} {} (plugin:{}), exec_allowed={}",
            prepared.name,
            prepared.version,
            prepared.name,
            if allow_exec { "True" } else { "False" }
        ),
    };
    let stdout = super::say_text(&line, &after);
    if prepared
        .apply_git(ctx, source, checkout.release_fields.into_iter())
        .is_none()
    {
        return failed(INSTALL_ERROR);
    }
    super::unowned::ok(stdout, 0)
}
