//! Run the web reader proof in a short native CLI CI job.
// This suite owns its process environment. Keep it in its own test binary.
#[path = "../../web/tests/profession_public.rs"]
mod profession_public;
