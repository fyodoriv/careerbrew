//! Component-only settings file IO over the invocation-scoped storage provider.
//! Schema, validation and settings locks remain outside this module.

use crate::atomic::StoreError;
use crate::canon::Canon;
use crate::store::Store;
use num_bigint::BigInt;
use std::path::{Path, PathBuf};

/// Command readers share a typed view of one settings document. Never use it
/// for read-modify-write: edits read the original text under the settings lock.
pub struct View {
    pub path: PathBuf,
    pub original: String,
    pub values: Canon,
}

thread_local! {
    static CURRENT: std::cell::RefCell<Option<View>> = const { std::cell::RefCell::new(None) };
}

/// Limit the view to this call, including nested invocations and unwinding.
pub fn with_view<T>(view: Option<View>, run: impl FnOnce() -> T) -> T {
    struct Restore(Option<View>);
    impl Drop for Restore {
        fn drop(&mut self) {
            CURRENT.set(self.0.take());
        }
    }
    let _restore = Restore(CURRENT.replace(view));
    run()
}

pub(crate) fn view(path: &Path, text: &str) -> Option<Canon> {
    CURRENT.with_borrow(|active| {
        active
            .as_ref()
            .filter(|v| v.path == path && v.original == text)
            .map(|v| v.values.clone())
    })
}

pub fn settings_path(root: &Path) -> PathBuf {
    root.join("settings.yaml")
}

/// Read the raw settings without creating a lock or key before a rewrite.
/// Missing settings are empty. An I/O or decoding failure leaves the caller's
/// existing handover path in charge.
pub fn rewrite_preflight(root: &Path, store: &Store) -> Option<Result<(), String>> {
    let text = store
        .read_text(&settings_path(root), Some(""), false)
        .ok()??;
    Some(crate::json_yaml::settings_rewrite_format(&text))
}

fn empty_map() -> Canon {
    Canon::Map(Vec::new())
}

fn truthy(value: &Canon) -> bool {
    match value {
        Canon::Null => false,
        Canon::Bool(value) => *value,
        Canon::Int(value) => *value != BigInt::from(0),
        Canon::Float(value) => *value != 0.0,
        Canon::Str(value) => !value.is_empty(),
        Canon::Date(_) | Canon::DateTime(_) => true,
        Canon::List(items) => !items.is_empty(),
        Canon::Map(items) => !items.is_empty(),
    }
}

/// The saved overrides. Missing, empty and other falsy YAML values read as an
/// empty map, matching `store.read_yaml(path, {}) or {}`.
pub fn read_settings(store: &Store) -> Result<Canon, StoreError> {
    let value = store.read_yaml(&settings_path(&store.root), empty_map(), true)?;
    Ok(if truthy(&value) { value } else { empty_map() })
}

pub fn write_settings(store: &Store, value: &Canon) -> Result<(), StoreError> {
    store.write_yaml(&settings_path(&store.root), value)
}
