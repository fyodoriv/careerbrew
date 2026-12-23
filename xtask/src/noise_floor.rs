//! The noise floor registry for `decide`, one entry per step and OS, and the
//! `migration noise-floor --baseline <file>` measurement that proposes one.
//! Rules (docs/rust-migration.md, "Noise floors and normalization rules"):
//! below a measured floor the candidate must be at or under the ceiling; at
//! or above it the 1.10 ratio applies. An unmeasured floor uses the ratio for
//! every case, which is stricter, never looser.
use crate::baseline_verdict::ResourceLimit;
use serde_json::{json, Value};
use std::path::Path;

pub enum Floor {
    /// No floor yet: every case uses the 1.10 ratio.
    Unmeasured,
    Measured {
        cpu: ResourceLimit,
        rss: ResourceLimit,
        /// How it was measured and from which record (content-free).
        method: &'static str,
        record: &'static str,
    },
}

pub struct Entry {
    pub step: &'static str,
    pub os: &'static str,
    pub floor: Floor,
}

/// rust-03 on Linux is measured; every other entry waits for hosted baseline
/// runs on each OS (task issues).
pub const REGISTRY: &[Entry] = &[
    Entry {
        step: "rust-02",
        os: "macos",
        floor: Floor::Unmeasured,
    },
    Entry {
        step: "rust-02",
        os: "linux",
        floor: Floor::Unmeasured,
    },
    Entry {
        step: "rust-03",
        os: "macos",
        floor: Floor::Unmeasured,
    },
    // Measured on hosted ubuntu-24.04 (task rust-00-measure-noise-floors).
    // rust-03 on macos-15 stays unmeasured after two hosted measurements
    // (runs 50804386091 and 51288566183): its CPU noise floors (1.0 s and
    // 1.5 s, then 2.3 s and 4.3 s) sit above the oracle's own p95 (0.8 s to
    // 1.0 s, then 1.1 s to 1.3 s), so the ratio would never apply and the
    // ceiling would let a candidate run 70% to 110% slower (2026-12-21) and
    // about 124% to 275% slower (2026-12-23); the 2026-12-23 paired A/A
    // ratio is 1.151. A pair is registered at its larger floor.
    Entry {
        step: "rust-03",
        os: "linux",
        floor: Floor::Measured {
            cpu: ResourceLimit {
                floor: 160_450,
                absolute: 176_495,
            },
            rss: ResourceLimit {
                floor: 8_110_080,
                absolute: 8_921_088,
            },
            method: "10 x bootstrap 95% interval width of the judged statistic (CPU p95, RSS maximum); 2000 resamples of 30 draws, fixed seed; 100-run baselines, larger floor of 2",
            record: "noise-floor.yml run 50804386091, revision 925e91e31dfbe25282cbc8764fd8d37e4003a4d7",
        },
    },
    Entry {
        step: "rust-04",
        os: "macos",
        floor: Floor::Unmeasured,
    },
    Entry {
        step: "rust-04",
        os: "linux",
        floor: Floor::Unmeasured,
    },
    Entry {
        step: "rust-05",
        os: "macos",
        floor: Floor::Unmeasured,
    },
    Entry {
        step: "rust-05",
        os: "linux",
        floor: Floor::Unmeasured,
    },
    Entry {
        step: "rust-06",
        os: "macos",
        floor: Floor::Unmeasured,
    },
    Entry {
        step: "rust-06",
        os: "linux",
        floor: Floor::Unmeasured,
    },
    Entry {
        step: "rust-07",
        os: "macos",
        floor: Floor::Unmeasured,
    },
    Entry {
        step: "rust-07",
        os: "linux",
        floor: Floor::Unmeasured,
    },
    Entry {
        step: "rust-08",
        os: "macos",
        floor: Floor::Unmeasured,
    },
    Entry {
        step: "rust-08",
        os: "linux",
        floor: Floor::Unmeasured,
    },
    Entry {
        step: "rust-09",
        os: "macos",
        floor: Floor::Unmeasured,
    },
    Entry {
        step: "rust-09",
        os: "linux",
        floor: Floor::Unmeasured,
    },
    Entry {
        step: "rust-10",
        os: "macos",
        floor: Floor::Unmeasured,
    },
    Entry {
        step: "rust-10",
        os: "linux",
        floor: Floor::Unmeasured,
    },
    Entry {
        step: "rust-11",
        os: "macos",
        floor: Floor::Unmeasured,
    },
    Entry {
        step: "rust-11",
        os: "linux",
        floor: Floor::Unmeasured,
    },
    Entry {
        step: "rust-12",
        os: "macos",
        floor: Floor::Unmeasured,
    },
    Entry {
        step: "rust-12",
        os: "linux",
        floor: Floor::Unmeasured,
    },
    Entry {
        step: "rust-13",
        os: "macos",
        floor: Floor::Unmeasured,
    },
    Entry {
        step: "rust-13",
        os: "linux",
        floor: Floor::Unmeasured,
    },
    Entry {
        step: "rust-14",
        os: "macos",
        floor: Floor::Unmeasured,
    },
    Entry {
        step: "rust-14",
        os: "linux",
        floor: Floor::Unmeasured,
    },
    Entry {
        step: "rust-20",
        os: "macos",
        floor: Floor::Unmeasured,
    },
    Entry {
        step: "rust-20",
        os: "linux",
        floor: Floor::Unmeasured,
    },
    Entry {
        step: "rust-15",
        os: "macos",
        floor: Floor::Unmeasured,
    },
    Entry {
        step: "rust-15",
        os: "linux",
        floor: Floor::Unmeasured,
    },
    Entry {
        step: "rust-16",
        os: "macos",
        floor: Floor::Unmeasured,
    },
    Entry {
        step: "rust-16",
        os: "linux",
        floor: Floor::Unmeasured,
    },
    Entry {
        step: "rust-17",
        os: "macos",
        floor: Floor::Unmeasured,
    },
    Entry {
        step: "rust-17",
        os: "linux",
        floor: Floor::Unmeasured,
    },
    Entry {
        step: "rust-18",
        os: "macos",
        floor: Floor::Unmeasured,
    },
    Entry {
        step: "rust-18",
        os: "linux",
        floor: Floor::Unmeasured,
    },
    Entry {
        step: "rust-24",
        os: "macos",
        floor: Floor::Unmeasured,
    },
    Entry {
        step: "rust-24",
        os: "linux",
        floor: Floor::Unmeasured,
    },
    Entry {
        step: "rust-22",
        os: "macos",
        floor: Floor::Unmeasured,
    },
    Entry {
        step: "rust-22",
        os: "linux",
        floor: Floor::Unmeasured,
    },
    Entry {
        step: "rust-25",
        os: "macos",
        floor: Floor::Unmeasured,
    },
    Entry {
        step: "rust-25",
        os: "linux",
        floor: Floor::Unmeasured,
    },
    Entry {
        step: "rust-21",
        os: "macos",
        floor: Floor::Unmeasured,
    },
    Entry {
        step: "rust-21",
        os: "linux",
        floor: Floor::Unmeasured,
    },
    Entry {
        step: "rust-23",
        os: "macos",
        floor: Floor::Unmeasured,
    },
    Entry {
        step: "rust-23",
        os: "linux",
        floor: Floor::Unmeasured,
    },
];

/// The limits decide used, with their state label and provenance.
pub struct Chosen {
    pub cpu: ResourceLimit,
    pub rss: ResourceLimit,
    pub state: &'static str,
    pub method: Option<&'static str>,
    pub record: Option<&'static str>,
}

impl Chosen {
    /// The four limits as content-free JSON, in the test-floor shape.
    pub fn limits_json(&self) -> Value {
        json!({
            "cpu_floor_us": self.cpu.floor,
            "cpu_absolute_us": self.cpu.absolute,
            "rss_floor_bytes": self.rss.floor,
            "rss_absolute_bytes": self.rss.absolute,
        })
    }
}

/// The CPU and RSS limits for one step and OS, with their provenance.
pub fn limits(step: &str, os: &str) -> Result<Chosen, String> {
    let entry = REGISTRY
        .iter()
        .find(|entry| entry.step == step && entry.os == os)
        .ok_or("no noise floor entry for this step and OS")?;
    let ratio = ResourceLimit {
        floor: 0,
        absolute: 0,
    };
    Ok(match &entry.floor {
        Floor::Unmeasured => Chosen {
            cpu: ratio,
            rss: ratio,
            state: "unmeasured",
            method: None,
            record: None,
        },
        Floor::Measured {
            cpu,
            rss,
            method,
            record,
        } => Chosen {
            cpu: *cpu,
            rss: *rss,
            state: "measured",
            method: Some(method),
            record: Some(record),
        },
    })
}

/// Reads a test-only floor: `{cpu_floor_us, cpu_absolute_us,
/// rss_floor_bytes, rss_absolute_bytes}`.
pub fn from_test(value: &Value) -> Result<(ResourceLimit, ResourceLimit), String> {
    let field = |name: &str| {
        value[name]
            .as_u64()
            .ok_or_else(|| format!("malformed test noise floor {name}"))
    };
    Ok((
        ResourceLimit {
            floor: field("cpu_floor_us")?,
            absolute: field("cpu_absolute_us")?,
        },
        ResourceLimit {
            floor: field("rss_floor_bytes")?,
            absolute: field("rss_absolute_bytes")?,
        },
    ))
}

/// Nearest-rank percentile of sorted values, `pct` in whole percent.
fn rank(sorted: &[u64], pct: usize) -> u64 {
    let index = (sorted.len() * pct).div_ceil(100).max(1) - 1;
    sorted[index.min(sorted.len() - 1)]
}

/// Resamples drawn for each bootstrap interval.
const BOOTSTRAP_RESAMPLES: usize = 2000;
/// Fixed seed: the same record always proposes the same floor.
const BOOTSTRAP_SEED: u64 = 0x9E37_79B9_7F4A_7C15;

/// SplitMix64 step (Steele, Lea, Flood 2014); the state is local to one call.
fn splitmix64(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// The statistic `decide` judges for CPU: the nearest-rank p95.
fn p95_of(sorted: &[u64]) -> u64 {
    rank(sorted, 95)
}

/// The statistic `decide` judges for memory: the maximum.
fn max_of(sorted: &[u64]) -> u64 {
    sorted[sorted.len() - 1]
}

/// Width of the bootstrap 95% interval of `statistic` (2.5th to 97.5th
/// percentile of the resampled statistic). It measures the noise of the value
/// `decide` compares, not the spread of single samples. Each resample has
/// `MIN_RUNS` draws, the sample count of a decision, so a baseline of more
/// runs gives a steadier estimate of the same noise.
fn interval_width(values: &[u64], statistic: fn(&[u64]) -> u64) -> u64 {
    let mut state = BOOTSTRAP_SEED;
    let count = values.len() as u64;
    let mut resampled: Vec<u64> = (0..BOOTSTRAP_RESAMPLES)
        .map(|_| {
            let mut draw: Vec<u64> = (0..crate::baseline::MIN_RUNS)
                .map(|_| values[(splitmix64(&mut state) % count) as usize])
                .collect();
            draw.sort_unstable();
            statistic(&draw)
        })
        .collect();
    resampled.sort_unstable();
    resampled[BOOTSTRAP_RESAMPLES * 975 / 1000 - 1] - resampled[BOOTSTRAP_RESAMPLES * 25 / 1000]
}

/// Floor = 10 x interval width; ceiling = floor x 1.10. Also returns the
/// statistic of the baseline itself, to tell whether the floor is usable.
fn floor_of(mut values: Vec<u64>, statistic: fn(&[u64]) -> u64) -> (u64, u64, u64) {
    values.sort_unstable();
    let floor = interval_width(&values, statistic).saturating_mul(10);
    (floor, floor.saturating_mul(11) / 10, statistic(&values))
}

/// Proposes a floor from one baseline record; content-free JSON.
pub fn measure(path: &Path) -> Result<Value, String> {
    if !path.is_absolute() {
        return Err("--baseline must be an absolute path".into());
    }
    let bytes = std::fs::read(path).map_err(|_| "cannot read the baseline record")?;
    let base: Value =
        serde_json::from_slice(&bytes).map_err(|_| "the baseline record is not JSON")?;
    if base["schema"].as_str() != Some(crate::baseline::SCHEMA) {
        return Err("the baseline record has the wrong schema".into());
    }
    let step = crate::baseline::step(base["step"].as_str().unwrap_or(""))?;
    let os = base["os"]
        .as_str()
        .filter(|os| matches!(*os, "macos" | "linux"))
        .ok_or("the baseline record has an unknown OS")?;
    if base["meets_protocol_minimum"].as_bool() != Some(true) {
        return Err("the baseline record is below the protocol minimum".into());
    }
    if base["source_tree_dirty"].as_bool() != Some(false) {
        return Err("the baseline record is from a dirty tree".into());
    }
    if base["cache_state"].as_str() != Some(crate::baseline::CACHE_STATE) {
        return Err("the baseline record has another cache state".into());
    }
    let samples = base["samples"]
        .as_array()
        .filter(|samples| samples.len() >= crate::baseline::MIN_RUNS)
        .ok_or("the baseline record has too few samples")?;
    if base["runs"].as_u64() != Some(samples.len() as u64) {
        return Err("the baseline run count differs from its samples".into());
    }
    let column = |name: &str| {
        samples
            .iter()
            .map(|sample| sample[name].as_u64().ok_or(format!("malformed {name}")))
            .collect::<Result<Vec<_>, _>>()
    };
    let (cpu_floor, cpu_absolute, cpu_oracle) = floor_of(column("tree_cpu_us")?, p95_of);
    let (rss_floor, rss_absolute, rss_oracle) = floor_of(column("tree_max_rss_bytes")?, max_of);
    Ok(json!({
        "step": step.id,
        "os": os,
        "samples": samples.len(),
        "method": "floor = 10 x width of the bootstrap 95% interval of the judged statistic (CPU nearest-rank p95, RSS maximum; 2000 resamples, fixed seed); ceiling = floor x 1.10",
        "cpu_floor_us": cpu_floor,
        "cpu_absolute_us": cpu_absolute,
        "rss_floor_bytes": rss_floor,
        "rss_absolute_bytes": rss_absolute,
        "oracle_cpu_p95_us": cpu_oracle,
        "oracle_rss_max_bytes": rss_oracle,
        // A floor above the oracle's own cost means the 1.10 ratio never
        // applies at that cost; such a proposal stays unregistered.
        "registrable": cpu_floor <= cpu_oracle && rss_floor <= rss_oracle,
    }))
}

/// The step lists stay one shared list each (issue #350 pivot: no step
/// registered here since 2026-11-28). A merge that resolves a conflict by
/// keeping both sides adds a step twice, as rust-15 was on 2026-11-27; these
/// checks fail on that.
#[cfg(test)]
mod registry_ids {
    use std::collections::BTreeSet;

    fn twice(ids: impl Iterator<Item = String>) -> Vec<String> {
        let mut seen = BTreeSet::new();
        ids.filter(|id| !seen.insert(id.clone())).collect()
    }

    #[test]
    fn no_step_is_registered_twice() {
        let steps = crate::baseline::STEPS.iter().map(|s| s.id.to_owned());
        assert_eq!(twice(steps), Vec::<String>::new(), "baseline::STEPS");
        let candidates = crate::measure::CANDIDATES.iter().map(|c| c.step.to_owned());
        assert_eq!(
            twice(candidates),
            Vec::<String>::new(),
            "measure::CANDIDATES"
        );
        let floors = super::REGISTRY
            .iter()
            .map(|e| format!("{} {}", e.step, e.os));
        assert_eq!(twice(floors), Vec::<String>::new(), "noise_floor::REGISTRY");
    }

    #[test]
    fn a_planted_second_entry_is_found() {
        let ids = ["rust-14", "rust-15", "rust-15"].map(str::to_owned);
        assert_eq!(twice(ids.into_iter()), vec!["rust-15".to_owned()]);
    }

    #[test]
    fn every_candidate_and_floor_names_a_registered_step() {
        let known: BTreeSet<&str> = crate::baseline::STEPS.iter().map(|s| s.id).collect();
        for step in crate::measure::CANDIDATES.iter().map(|c| c.step) {
            assert!(
                known.contains(step),
                "{step} has a candidate but no baseline step"
            );
        }
        for step in super::REGISTRY.iter().map(|e| e.step) {
            assert!(
                known.contains(step),
                "{step} has a floor but no baseline step"
            );
        }
    }
}
