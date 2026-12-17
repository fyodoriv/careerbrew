//! Open asks response bodies. One cache per server, dropped with its State.
//! Requests and the warmer share one rebuild lock for this view.

use crate::{json, token, version, work_rest};
use careerbrew_vault::transfer::Context;
use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub(crate) const PATH: &str = "/api/feed/asks";
pub(crate) const POLL: Duration = Duration::from_secs(2);
const MAX_ENTRIES: usize = 64;

#[derive(Default)]
pub(crate) struct AsksCache(Mutex<VecDeque<Entry>>);

struct Entry {
    target: String,
    minute: String,
    version: String,
    built: Instant,
    ttl: Duration,
    body: Vec<u8>,
}

impl AsksCache {
    pub(crate) fn respond(&self, ctx: &Context, target: &str) -> Option<(Vec<u8>, bool)> {
        let mut entries = self.0.lock().expect("open asks response cache");
        let version = version::cache_version(&ctx.root);
        Self::response(&mut entries, ctx, target, version)
    }

    pub(crate) fn warm_if_changed(&self, ctx: &Context, last: &mut Option<String>) {
        let mut entries = self.0.lock().expect("open asks response cache");
        let version = version::cache_version(&ctx.root);
        if last.as_ref() == Some(&version) {
            return;
        }
        *last = Some(version.clone());
        if token::cache_seconds(ctx) > 0 {
            let _ = Self::response(&mut entries, ctx, PATH, version);
        }
    }

    fn response(
        entries: &mut VecDeque<Entry>,
        ctx: &Context,
        target: &str,
        version: String,
    ) -> Option<(Vec<u8>, bool)> {
        let ttl = Duration::from_secs(token::cache_seconds(ctx));
        let minute = token::local_now(ctx)
            .format("%Y-%m-%dT%H:%M%:z")
            .to_string();
        if let Some(entry) = entries.iter().find(|e| {
            !ttl.is_zero()
                && e.target == target
                && e.version == version
                && e.minute == minute
                && e.built.elapsed() < e.ttl
        }) {
            return Some((entry.body.clone(), true));
        }
        let body = json::dumps(&work_rest::feed_asks(ctx)?).into_bytes();
        if !ttl.is_zero() {
            entries.retain(|e| e.target != target);
            entries.push_back(Entry {
                target: target.to_owned(),
                minute,
                version,
                built: Instant::now(),
                ttl,
                body: body.clone(),
            });
            if entries.len() > MAX_ENTRIES {
                entries.pop_front();
            }
        }
        Some((body, false))
    }

    pub(crate) fn clear(&self) {
        self.0.lock().expect("open asks response cache").clear();
    }
}
