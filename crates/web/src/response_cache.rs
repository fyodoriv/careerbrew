//! Cached native responses. Each server owns its entries and rebuild locks;
//! requests and the warmer share them until that server stops.

use crate::{
    day_views, focus_views, jobs_views, json, plan_views, reads, today_view, token, version, views,
    work_page, work_rest, work_views,
};
use careerbrew_career::promo;
use careerbrew_vault::transfer::Context;
use chrono::{DateTime, FixedOffset};
use std::collections::VecDeque;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

pub(crate) const POLL: Duration = Duration::from_secs(2);
const MAX_ENTRIES: usize = 64;

type BuildResult = Result<Vec<u8>, (u16, String)>;
type CachedResult = Result<(Vec<u8>, bool), (u16, String)>;

#[derive(Clone, Copy)]
pub(crate) enum View {
    Asks,
    Projects,
    Work,
    DayLog,
    /// The job search command center.
    Search,
    Week,
    Today,
    /// The whole Dashboard.
    Dashboard,
    /// One of `plan_views::BLOCKS`.
    Plan(&'static str),
    /// One of `focus_views::BLOCKS`.
    Focus(&'static str),
    Priority,
    Agents,
    Jobs,
    Actions,
}

impl View {
    const ASKS: &str = "/api/feed/asks";
    const PROJECTS: &str = "/api/work/projects";
    const WORK: &str = "/api/work";
    const DAY_LOG: &str = "/api/daylog";
    const SEARCH: &str = "/api/jobs/search";
    const WEEK: &str = "/api/week";
    const TODAY: &str = "/api/today";
    const DASHBOARD: &str = "/api/focus";
    const PRIORITY: &str = "/api/priority";
    const AGENTS: &str = "/api/agents";
    const JOBS: &str = "/api/jobs";
    const ACTIONS: &str = "/api/actions";

    pub(crate) fn from_path(path: &str) -> Option<Self> {
        match path {
            Self::ASKS => Some(Self::Asks),
            Self::PROJECTS => Some(Self::Projects),
            Self::WORK => Some(Self::Work),
            Self::DAY_LOG => Some(Self::DayLog),
            Self::SEARCH => Some(Self::Search),
            Self::WEEK => Some(Self::Week),
            Self::TODAY => Some(Self::Today),
            Self::DASHBOARD => Some(Self::Dashboard),
            Self::PRIORITY => Some(Self::Priority),
            Self::AGENTS => Some(Self::Agents),
            Self::JOBS => Some(Self::Jobs),
            Self::ACTIONS => Some(Self::Actions),
            _ => {
                let block = path.strip_prefix("/api/focus/")?;
                if let Some(planned) = plan_views::BLOCKS.iter().find(|b| **b == block) {
                    return Some(Self::Plan(planned));
                }
                let block = focus_views::BLOCKS.iter().find(|b| **b == block)?;
                Some(Self::Focus(block))
            }
        }
    }

    fn clock(self, ctx: &Context) -> String {
        let now = token::local_now(ctx);
        match self {
            Self::Asks
            | Self::DayLog
            | Self::Week
            | Self::Today
            | Self::Dashboard
            | Self::Plan(_)
            | Self::Priority
            | Self::Agents => now.format("%Y-%m-%dT%H:%M%:z").to_string(),
            Self::Work if ctx.root.join("drafts/waiting").exists() => {
                now.format("%Y-%m-%dT%H:%M%:z").to_string()
            }
            // The bets name the career gain tools, so an edit refreshes the list.
            Self::Actions => format!(
                "{} {:?}",
                now.date_naive(),
                std::fs::metadata(ctx.root.join("indie/bets.yaml"))
                    .and_then(|bets| bets.modified())
                    .ok()
            ),
            Self::Projects | Self::Work | Self::Search | Self::Focus(_) | Self::Jobs => {
                now.date_naive().to_string()
            }
        }
    }

    fn build(
        self,
        cache: &ResponseCache,
        ctx: &Context,
        request: plan_views::Request<'_, '_>,
        target: &str,
        search_terms: &[String],
    ) -> Option<BuildResult> {
        let dist = request.dist;
        let data = match self {
            Self::Asks => work_rest::feed_asks(ctx, target),
            Self::Projects => work_views::work_projects(ctx),
            Self::Work => work_page::work(ctx),
            Self::DayLog => return day_views::daylog_get(ctx),
            Self::Search => jobs_views::search(ctx, dist, search_terms),
            Self::Week => {
                let terms = match careerbrew_setup::redaction::terms_for_print(&ctx.root) {
                    Ok(terms) => terms,
                    Err(reason) => return Some(Err((500, reason))),
                };
                match plan_views::asked_days(target, &terms)? {
                    Ok(days) => plan_views::week(ctx, request, days),
                    Err(error) => return Some(Err((400, error))),
                }
            }
            Self::Today => today_view::today(ctx, request),
            Self::Dashboard => plan_views::request_all(ctx, request),
            Self::Plan(block) => {
                let (key, at, _) = cache.focus_build(ctx)?;
                let block = plan_views::request_block(ctx, request, block, at)?;
                if let Some((tasks, meetings)) = block.plan {
                    cache.planned(ctx, &key, tasks, meetings);
                }
                Some(block.body)
            }
            Self::Focus(block) => {
                // The stale block reads no assessment and takes no shared build.
                let shared = match block {
                    "stale" => Assessment::default(),
                    _ => cache.focus_build(ctx)?.2,
                };
                focus_views::shared_block(ctx, block, &shared)
            }
            Self::Priority => return encoded(work_views::get(ctx, Self::PRIORITY)?),
            Self::Agents => return encoded(views::agents_get(ctx)?),
            Self::Jobs => return encoded(jobs_views::read(ctx, dist, Self::JOBS)?),
            Self::Actions => reads::actions_get(&ctx.root),
        }?;
        Some(Ok(json::dumps(&data).into_bytes()))
    }
}

/// A view that may answer an API error, as the bytes the cache keeps.
fn encoded(answer: reads::Answer) -> Option<BuildResult> {
    Some(answer.map(|data| json::dumps(&data).into_bytes()))
}

/// Python's `WARM_WRITERS` and `WARM_READERS`: the work views a page opens
/// first (issue #142). A writer's rebuild can write new results, which moves
/// the version every other key holds, so the writers go first.
pub(crate) const WARM_WRITERS: &[&str] = &[View::DAY_LOG, View::TODAY];
pub(crate) const WARM_READERS: &[&str] = &[
    View::ASKS,
    "/api/week?days=7",
    View::WORK,
    "/api/focus/now",
    "/api/focus/today",
    "/api/focus/week",
    "/api/focus/month",
    "/api/focus/quarter",
    "/api/focus/year",
    "/api/focus/company",
    "/api/focus/tomorrow",
    "/api/focus/stale",
];

/// True for a view the warmer keeps built. A changed query is another view.
pub(crate) fn warmed(target: &str) -> bool {
    WARM_WRITERS
        .iter()
        .chain(WARM_READERS)
        .any(|view| *view == target)
}

#[derive(Default)]
pub(crate) struct ResponseCache {
    entries: Mutex<Entries>,
    /// The data version the warmer last built; `None` before it ran.
    warmed: Mutex<Option<String>>,
    warming: AtomicBool,
    asks_rebuild: Mutex<()>,
    projects_rebuild: Mutex<()>,
    work_rebuild: Mutex<()>,
    daylog_rebuild: Mutex<()>,
    search_rebuild: Mutex<()>,
    week_rebuild: Mutex<()>,
    today_rebuild: Mutex<()>,
    shared: Mutex<Option<FocusBuild>>,
    focus_rebuild: Mutex<()>,
    priority_rebuild: Mutex<()>,
    agents_rebuild: Mutex<()>,
    jobs_rebuild: Mutex<()>,
    actions_rebuild: Mutex<()>,
}

/// Python's one `focus.Build` for a minute and data version: when its first
/// block asked, whether its Today build logged `day.plan`, and the promotion
/// assessment its ladder blocks share.
struct FocusBuild {
    key: String,
    at: DateTime<FixedOffset>,
    logged: bool,
    assessment: Assessment,
}

/// One ladder assessment of a shared build, made by its first ladder block.
pub(crate) type Assessment = Arc<OnceLock<Option<promo::Assessment>>>;

/// Python's `Build._once("assessment")`: the first ask makes it and the other
/// threads of the build wait for it.
pub(crate) fn made_once(
    assessment: &Assessment,
    make: impl FnOnce() -> Option<promo::Assessment>,
) -> Option<&promo::Assessment> {
    assessment.get_or_init(make).as_ref()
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
    started: Instant,
    built: Instant,
    ttl: Duration,
    body: Vec<u8>,
}

impl ResponseCache {
    pub(crate) fn respond(
        &self,
        ctx: &Context,
        view: View,
        dist: &Path,
        target: &str,
    ) -> Option<CachedResult> {
        self.respond_with_version(ctx, view, dist, target, version::cache_version)
    }

    fn respond_with_version(
        &self,
        ctx: &Context,
        view: View,
        dist: &Path,
        target: &str,
        read_version: impl FnOnce(&Path) -> String,
    ) -> Option<CachedResult> {
        let ttl = Duration::from_secs(token::cache_seconds(ctx));
        let lock = match view {
            View::Asks => &self.asks_rebuild,
            View::Projects => &self.projects_rebuild,
            View::Work => &self.work_rebuild,
            View::DayLog => &self.daylog_rebuild,
            View::Search => &self.search_rebuild,
            View::Week => &self.week_rebuild,
            View::Today => &self.today_rebuild,
            View::Dashboard | View::Plan(_) => &self.focus_rebuild,
            View::Focus(_) => &self.focus_rebuild,
            View::Priority => &self.priority_rebuild,
            View::Agents => &self.agents_rebuild,
            View::Jobs => &self.jobs_rebuild,
            View::Actions => &self.actions_rebuild,
        };
        // Never associate terms read before a wait with a newer version.
        let mut rebuild = (!ttl.is_zero()).then(|| lock.lock().expect("response cache rebuild"));
        let version = rebuild.as_ref().map(|_| read_version(&ctx.root));
        // Even a hit must stop when the terms become unreadable.
        let search_terms = if matches!(view, View::Search) {
            match careerbrew_setup::redaction::terms_for_print(&ctx.root) {
                Ok(terms) => terms,
                Err(reason) => return Some(Err((500, reason))),
            }
        } else {
            Vec::new()
        };
        match version {
            Some(version) => {
                let request = plan_views::Request {
                    dist,
                    rebuild: Some((lock, &mut rebuild)),
                };
                self.response(ctx, view, (request, target), version, ttl, &search_terms)
            }
            None => Some(
                crate::server::once(|| {
                    view.build(
                        self,
                        ctx,
                        plan_views::Request {
                            dist,
                            rebuild: None,
                        },
                        target,
                        &search_terms,
                    )
                })?
                .map(|body| (body, false)),
            ),
        }
    }

    pub(crate) fn warm_if_changed(&self, ctx: &Context, last: &mut Option<String>) {
        let _rebuild = self.asks_rebuild.lock().expect("open asks warmer");
        let version = version::cache_version(&ctx.root);
        if last.as_ref() == Some(&version) {
            return;
        }
        *last = Some(version.clone());
        let ttl = Duration::from_secs(token::cache_seconds(ctx));
        if !ttl.is_zero() {
            let _ = self.response(
                ctx,
                View::Asks,
                (
                    plan_views::Request {
                        dist: Path::new(""),
                        rebuild: None,
                    },
                    View::ASKS,
                ),
                version.clone(),
                ttl,
                &[],
            );
        }
        if let Ok(mut warmed) = self.warmed.lock() {
            *warmed = Some(version);
        }
    }

    /// Builds each warm view for data that is new since `last`: how many it
    /// rebuilt and how many failed. A view the front cannot build counts as
    /// failed; its request still hands over. `None` when nothing was to do.
    pub(crate) fn warm_views_if_changed(
        &self,
        ctx: &Context,
        dist: &Path,
        last: &mut Option<String>,
    ) -> Option<(i64, i64)> {
        let mut version = version::cache_version(&ctx.root);
        if last.as_ref() == Some(&version) {
            return None;
        }
        let (mut rebuilt, mut failed) = (0, 0);
        let on = token::cache_seconds(ctx) != 0;
        if on {
            let mut build = |target: &str| {
                let path = target.split('?').next().unwrap_or(target);
                if let Some(view) = View::from_path(path) {
                    match self.respond(ctx, view, dist, target) {
                        Some(Ok((_, hit))) => rebuilt += i64::from(!hit),
                        // A hand-over builds nothing: the view failed.
                        Some(Err(_)) | None => failed += 1,
                    }
                }
            };
            // Until the writers write nothing more.
            for _ in 0..3 {
                WARM_WRITERS.iter().for_each(|target| build(target));
                let after = version::cache_version(&ctx.root);
                let settled = after == version;
                version = after;
                if settled {
                    break;
                }
            }
            WARM_READERS.iter().for_each(|target| build(target));
        }
        *last = Some(version.clone());
        if let Ok(mut warmed) = self.warmed.lock() {
            *warmed = Some(version);
        }
        on.then_some((rebuilt, failed))
    }

    pub(crate) fn warmer_starts(&self) {
        self.warming.store(true, Ordering::SeqCst);
    }

    /// `ResponseCache.warm_state`: `off` with no warmer, `busy` while new
    /// data waits for it, `done` when it built the current version.
    pub(crate) fn warm_state(&self, ctx: &Context) -> &'static str {
        match self.warmed.lock().ok().and_then(|w| w.clone()) {
            // Python's warmer is busy from its start to the first build.
            None if self.warming.load(Ordering::SeqCst) => "busy",
            None => "off",
            Some(built) if built == version::cache_version(&ctx.root) => "done",
            Some(_) => "busy",
        }
    }

    fn response(
        &self,
        ctx: &Context,
        view: View,
        (request, target): (plan_views::Request<'_, '_>, &str),
        version: String,
        ttl: Duration,
        search_terms: &[String],
    ) -> Option<CachedResult> {
        let clock = view.clock(ctx);
        self.cached((target, clock, version, ttl), || {
            crate::server::once(|| view.build(self, ctx, request, target, search_terms))
        })
    }

    /// The kept answer for this key, else what `build` makes now. A build
    /// during which the cache is cleared answers its request and is not kept.
    fn cached(
        &self,
        (target, clock, version, ttl): (&str, String, String, Duration),
        build: impl FnOnce() -> Option<BuildResult>,
    ) -> Option<CachedResult> {
        let generation = {
            let entries = self.entries.lock().expect("response cache entries");
            if let Some(entry) = entries.rows.iter().find(|e| {
                e.target == target
                    && e.version == version
                    && e.clock == clock
                    && e.built.elapsed() < e.ttl
            }) {
                return Some(Ok((entry.body.clone(), true)));
            }
            entries.generation
        };
        let started = Instant::now();
        let body = match build()? {
            Ok(body) => body,
            Err(error) => return Some(Err(error)),
        };
        self.keep(
            generation,
            Entry {
                target: target.to_owned(),
                clock,
                version,
                started,
                built: Instant::now(),
                ttl,
                body: body.clone(),
            },
        );
        Some(Ok((body, false)))
    }

    /// Stores a build, unless the cache was cleared since `generation`: an
    /// action can clear it while a view is building.
    fn keep(&self, generation: u64, entry: Entry) {
        let mut entries = self.entries.lock().expect("response cache entries");
        // A second miss can finish first while the planner waits for a link.
        if entries.generation == generation
            && !entries
                .rows
                .iter()
                .any(|old| old.target == entry.target && old.started > entry.started)
        {
            entries.rows.retain(|e| e.target != entry.target);
            entries.rows.push_back(entry);
            if entries.rows.len() > MAX_ENTRIES {
                entries.rows.pop_front();
            }
        }
    }

    /// The key, start and assessment of the build that the blocks share.
    fn focus_build(&self, ctx: &Context) -> Option<(String, DateTime<FixedOffset>, Assessment)> {
        let now = focus_views::clock(ctx)?;
        let minute = now.format("%Y-%m-%dT%H:%M%:z");
        let key = format!("{minute} {}", version::cache_version(&ctx.root));
        let (at, assessment) = self.join(&key, now);
        Some((key, at, assessment))
    }

    /// The start and assessment of the build for `key`, made by its first ask.
    fn join(&self, key: &str, now: DateTime<FixedOffset>) -> (DateTime<FixedOffset>, Assessment) {
        let mut shared = self.shared.lock().expect("focus build");
        match shared.as_ref() {
            Some(build) if build.key == key => (build.at, build.assessment.clone()),
            _ => {
                let assessment = Assessment::default();
                *shared = Some(FocusBuild {
                    key: key.to_owned(),
                    at: now,
                    logged: false,
                    assessment: assessment.clone(),
                });
                (now, assessment)
            }
        }
    }

    /// The `day.plan` row of one shared build, logged once.
    fn planned(&self, ctx: &Context, key: &str, tasks: usize, meetings: usize) {
        if let Some(build) = self.shared.lock().expect("focus build").as_mut() {
            if build.key == key && std::mem::replace(&mut build.logged, true) {
                return;
            }
        }
        plan_views::plan_event(ctx, tasks, meetings);
    }

    pub(crate) fn clear(&self) {
        let mut entries = self.entries.lock().expect("response cache entries");
        entries.rows.clear();
        entries.generation = entries.generation.wrapping_add(1);
        // Python's clear also drops the shared build.
        *self.shared.lock().expect("focus build") = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;
    use std::sync::Barrier;

    #[test]
    fn a_link_to_the_same_review_invalidates_the_warm_decision() {
        use std::fs;
        let home = tempfile::tempdir().unwrap();
        let root = home.path().join("data");
        fs::create_dir(&root).unwrap();
        let file = root.join("review.jsonl");
        let other = home.path().join("other");
        let store = careerbrew_vault::store::Store::new(&root, false, &|_| unreachable!());
        let cache = ResponseCache::default();
        let read = || {
            let key = (
                "/api/today",
                "minute".into(),
                version::cache_version(&root),
                Duration::from_secs(60),
            );
            cache
                .cached(key, || {
                    let notice = crate::review_view::last_notice(&store).unwrap_or("none");
                    Some(Ok(notice.as_bytes().to_vec()))
                })
                .unwrap()
                .unwrap()
        };
        assert_eq!(read().0, b"none");
        std::os::unix::fs::symlink(&other, &file).unwrap();
        assert_eq!(read().0, b"unreadable");
        fs::remove_file(&file).unwrap();
        assert_eq!(read().0, b"none");
        fs::create_dir(&file).unwrap();
        assert_eq!(read().0, b"unreadable");
        fs::remove_dir(&file).unwrap();
        fs::write(
            &file,
            r#"{"at":"2026-10-19T09:00:00+00:00","status":{"a":"PIVOT"},"values":{"a":3}}"#,
        )
        .unwrap();
        let regular = version::files_version(&root, version::CHANGE_DIRS);
        assert_eq!(read(), (b"pivot".to_vec(), false));
        assert!(read().1);
        fs::rename(&file, &other).unwrap();
        std::os::unix::fs::symlink(&other, &file).unwrap();
        assert_ne!(version::files_version(&root, version::CHANGE_DIRS), regular);
        assert_eq!(read().0, b"unreadable");
        fs::remove_file(&file).unwrap();
        fs::rename(&other, &file).unwrap();
        assert_eq!(read().0, b"pivot");
    }

    #[test]
    fn a_slow_subscription_does_not_block_the_stale_block() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir(root.join("day")).unwrap();
        std::fs::write(root.join(".plaintext"), "").unwrap();
        std::fs::write(root.join("settings.yaml"), "timezone: Etc/UTC\n").unwrap();
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "response_cache::tests::slow_subscription_child",
                "--ignored",
                "--nocapture",
            ])
            .env_clear()
            .env("HOME", root)
            .env("CAREERBREW_HOME", root)
            .env("CAREERBREW_NOW", "2026-11-30T10:00:00+00:00")
            .output()
            .unwrap();
        assert!(
            out.status.success() && String::from_utf8_lossy(&out.stdout).contains("1 passed"),
            "{out:?}"
        );
    }

    #[test]
    #[ignore = "the parent supplies an isolated synthetic home"]
    fn slow_subscription_child() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        std::env::set_var(
            "SYNTHETIC_ICS",
            format!("http://{}/test.ics", listener.local_addr().unwrap()),
        );
        let ctx = Context::from_env().unwrap();
        std::fs::write(
            ctx.root.join("day/calendars.yaml"),
            "calendars:\n- {kind: ics, url: 'env:SYNTHETIC_ICS'}\n",
        )
        .unwrap();
        let cache = ResponseCache::default();
        let (started, received) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            assert!(socket.read(&mut [0; 4096]).unwrap() > 0);
            started.send(()).unwrap();
            std::thread::sleep(Duration::from_secs(5));
            let body = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:synthetic\r\nEND:VCALENDAR\r\n";
            write!(
                socket,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
        });
        std::thread::scope(|scope| {
            let slow = scope.spawn(|| {
                cache.respond(&ctx, View::Plan("today"), Path::new(""), "/api/focus/today")
            });
            received
                .recv_timeout(Duration::from_secs(10))
                .expect("calendar GET");
            let start = Instant::now();
            let other = cache.respond(
                &ctx,
                View::Focus("stale"),
                Path::new(""),
                "/api/focus/stale",
            );
            let elapsed = start.elapsed();
            assert!(elapsed < Duration::from_secs(1), "stale waited {elapsed:?}");
            other.unwrap().unwrap();
            slow.join().unwrap().unwrap().unwrap();
        });
    }

    #[test]
    fn cached_search_reads_terms_after_the_locked_version() {
        let dir = tempfile::tempdir().unwrap();
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "response_cache::tests::search_order_child",
                "--ignored",
            ])
            .env("HOME", dir.path())
            .env("CAREERBREW_HOME", dir.path())
            .env("CAREERBREW_NOW", "2026-10-20T09:00:00+00:00")
            .output()
            .unwrap();
        assert!(
            out.status.success() && String::from_utf8_lossy(&out.stdout).contains("1 passed"),
            "{out:?}"
        );
    }

    #[test]
    #[ignore = "the parent supplies an isolated synthetic home"]
    fn search_order_child() {
        let ctx = Context::from_env().unwrap();
        let cache = ResponseCache::default();
        let key = (
            View::SEARCH,
            View::Search.clock(&ctx),
            "new".to_owned(),
            POLL * 60,
        );
        cache
            .cached(key, || Some(Ok(b"stale".to_vec())))
            .unwrap()
            .unwrap();
        // Simulate a change while waiting for the lock, without a timer.
        let answer =
            cache.respond_with_version(&ctx, View::Search, Path::new(""), View::SEARCH, |root| {
                assert!(cache.search_rebuild.try_lock().is_err());
                std::fs::create_dir(root.join(careerbrew_setup::redaction::TERMS_FILE)).unwrap();
                "new".into()
            });
        assert!(
            matches!(answer, Some(Err((500, ref why))) if why.contains("fix:")),
            "{answer:?}"
        );
    }

    /// A read that started before a write answers with what it read, and no
    /// later read gets that body.
    #[test]
    fn a_write_during_a_build_keeps_that_body_out_of_the_cache() {
        let cache = ResponseCache::default();
        let ask = |body: &str, write: bool| {
            let key = ("/api/feed/asks", String::new(), String::new(), POLL * 60);
            let answer = cache.cached(key, || {
                if write {
                    cache.clear();
                }
                Some(Ok(body.as_bytes().to_vec()))
            });
            let (body, hit) = answer.unwrap().unwrap();
            (String::from_utf8(body).unwrap(), hit)
        };
        assert_eq!(ask("before", true), ("before".into(), false));
        assert_eq!(ask("after", false), ("after".into(), false));
        assert_eq!(ask("unused", false), ("after".into(), true));
    }

    #[test]
    fn threads_that_ask_at_once_share_one_assessment_made_once() {
        let cache = ResponseCache::default();
        let now = chrono::Utc::now().fixed_offset();
        let (made, together) = (AtomicUsize::new(0), Barrier::new(4));
        let ask = || {
            together.wait();
            let (_, assessment) = cache.join("minute version", now);
            let slow = || {
                made.fetch_add(1, Ordering::SeqCst);
                std::thread::sleep(Duration::from_millis(100));
                let lad = serde_json::json!({});
                let made =
                    promo::assess_inputs("l", "senior", &now, &lad, &[], &Default::default());
                Some(made)
            };
            std::ptr::from_ref(made_once(&assessment, slow).unwrap()) as usize
        };
        let seen: Vec<usize> = std::thread::scope(|scope| {
            let threads: Vec<_> = (0..4).map(|_| scope.spawn(ask)).collect();
            threads.into_iter().map(|t| t.join().unwrap()).collect()
        });
        assert_eq!(made.load(Ordering::SeqCst), 1);
        assert!(seen.iter().all(|at| *at == seen[0]), "{seen:?}");
    }

    #[test]
    fn a_slow_build_cannot_replace_a_newer_calendar() {
        let cache = ResponseCache::default();
        let key = || ("/api/today", String::new(), String::new(), POLL);
        let (body, _) = cache
            .cached(key(), || {
                cache.cached(key(), || Some(Ok(b"new".to_vec())))?.unwrap();
                Some(Ok(b"old".to_vec()))
            })
            .unwrap()
            .unwrap();
        assert_eq!(body, b"old");
        let (kept, hit) = cache.cached(key(), || None).unwrap().unwrap();
        assert!(hit);
        assert_eq!(kept, b"new");
    }

    #[test]
    fn a_build_older_than_a_write_is_dropped_and_the_entries_stay_bounded() {
        let cache = ResponseCache::default();
        let entry = |days: usize| Entry {
            target: format!("/api/week?days={days}"),
            clock: String::new(),
            version: String::new(),
            started: Instant::now(),
            built: Instant::now(),
            ttl: POLL,
            body: Vec::new(),
        };
        let targets = || {
            let entries = cache.entries.lock().unwrap();
            let rows = entries.rows.iter();
            rows.map(|e| e.target.clone()).collect::<Vec<_>>()
        };
        let before_write = cache.entries.lock().unwrap().generation;
        cache.clear();
        cache.keep(before_write, entry(1));
        assert!(targets().is_empty());
        for days in 1..100 {
            cache.keep(before_write + 1, entry(days));
        }
        cache.keep(before_write + 1, entry(99));
        let kept = targets();
        assert_eq!(kept.len(), MAX_ENTRIES);
        assert_eq!(kept.first(), Some(&entry(36).target));
        assert_eq!(kept.last(), Some(&entry(99).target));
    }
}
