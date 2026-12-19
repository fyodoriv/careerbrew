//! Cached native responses. Each server owns its entries and rebuild locks;
//! requests and the warmer share them until that server stops.

use crate::json::{self, J};
use crate::{token, version, work_rest};
use careerbrew_vault::transfer::Context;
use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub(crate) const POLL: Duration = Duration::from_secs(2);
const MAX_ENTRIES: usize = 64;

#[derive(Clone, Copy)]
pub(crate) enum View {
    Asks,
    Projects,
    Priority,
    Agents,
    Jobs,
    Actions,
}

impl View {
    const ASKS: &str = "/api/feed/asks";
    const COUNT: usize = Self::Actions as usize + 1;

    pub(crate) fn from_path(path: &str) -> Option<Self> {
        match path {
            Self::ASKS => Some(Self::Asks),
            "/api/work/projects" => Some(Self::Projects),
            "/api/priority" => Some(Self::Priority),
            "/api/agents" => Some(Self::Agents),
            "/api/jobs" => Some(Self::Jobs),
            "/api/actions" => Some(Self::Actions),
            _ => None,
        }
    }

    fn clock(self, ctx: &Context) -> String {
        let now = token::local_now(ctx);
        match self {
            Self::Asks | Self::Priority | Self::Agents => {
                now.format("%Y-%m-%dT%H:%M%:z").to_string()
            }
            Self::Projects | Self::Jobs | Self::Actions => now.date_naive().to_string(),
        }
    }
}

#[derive(Default)]
pub(crate) struct ResponseCache {
    entries: Mutex<Entries>,
    rebuild: [Mutex<()>; View::COUNT],
}

#[derive(Default)]
struct Entries {
    rows: VecDeque<Entry>,
    generation: u64,
}

struct Entry {
    target: String,
    clock: String,
    version: String,
    built: Instant,
    ttl: Duration,
    body: Vec<u8>,
}

impl ResponseCache {
    pub(crate) fn respond(
        &self,
        ctx: &Context,
        view: View,
        target: &str,
        build: impl FnOnce() -> Option<J>,
    ) -> Option<(Vec<u8>, bool)> {
        let ttl = Duration::from_secs(token::cache_seconds(ctx));
        if ttl.is_zero() {
            return build().map(|data| (json::dumps(&data).into_bytes(), false));
        }
        let _rebuild = self.rebuild[view as usize]
            .lock()
            .expect("response cache rebuild");
        self.response(
            ctx,
            view,
            target,
            version::cache_version(&ctx.root),
            ttl,
            build,
        )
    }

    pub(crate) fn warm_if_changed(&self, ctx: &Context, last: &mut Option<String>) {
        let _rebuild = self.rebuild[View::Asks as usize]
            .lock()
            .expect("open asks warmer");
        let version = version::cache_version(&ctx.root);
        if last.as_ref() == Some(&version) {
            return;
        }
        *last = Some(version.clone());
        let ttl = Duration::from_secs(token::cache_seconds(ctx));
        if !ttl.is_zero() {
            let _ = self.response(ctx, View::Asks, View::ASKS, version, ttl, || {
                work_rest::feed_asks(ctx)
            });
        }
    }

    fn response(
        &self,
        ctx: &Context,
        view: View,
        target: &str,
        version: String,
        ttl: Duration,
        build: impl FnOnce() -> Option<J>,
    ) -> Option<(Vec<u8>, bool)> {
        let clock = view.clock(ctx);
        let generation = {
            let entries = self.entries.lock().expect("response cache entries");
            if let Some(entry) = entries.rows.iter().find(|e| {
                e.target == target
                    && e.version == version
                    && e.clock == clock
                    && e.built.elapsed() < e.ttl
            }) {
                return Some((entry.body.clone(), true));
            }
            entries.generation
        };
        let body = json::dumps(&build()?).into_bytes();
        let mut entries = self.entries.lock().expect("response cache entries");
        // An action can clear the cache while this view is building.
        if entries.generation == generation {
            entries.rows.retain(|e| e.target != target);
            entries.rows.push_back(Entry {
                target: target.to_owned(),
                clock,
                version,
                built: Instant::now(),
                ttl,
                body: body.clone(),
            });
            if entries.rows.len() > MAX_ENTRIES {
                entries.rows.pop_front();
            }
        }
        Some((body, false))
    }

    pub(crate) fn clear(&self) {
        let mut entries = self.entries.lock().expect("response cache entries");
        entries.rows.clear();
        entries.generation = entries.generation.wrapping_add(1);
    }
}
