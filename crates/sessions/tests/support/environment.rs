use std::ffi::OsString;

/// Restore the test process environment, including keys originally absent.
pub struct RestoreEnv(Vec<(&'static str, Option<OsString>)>);

impl RestoreEnv {
    pub fn capture(names: &[&'static str]) -> Self {
        Self(
            names
                .iter()
                .map(|&name| (name, std::env::var_os(name)))
                .collect(),
        )
    }
}

impl Drop for RestoreEnv {
    fn drop(&mut self) {
        for (name, value) in &self.0 {
            match value {
                Some(value) => std::env::set_var(name, value),
                None => std::env::remove_var(name),
            }
        }
    }
}
