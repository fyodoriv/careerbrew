//! Optional public facts provider for one server instance. The shipped
//! server uses the native reader. A replay can supply recorded facts.
pub type PublicFacts = Box<dyn Fn(&serde_json::Value) -> Option<serde_json::Value> + Send + Sync>;
