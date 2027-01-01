//! careerbrew-web (rust-25): the native localhost HTTP front for the
//! unchanged web UI, and the only web server (#1952). A route with no Rust
//! code goes to a private Python handler.

pub mod actions_run;
pub mod acts;
pub mod backend;
mod blame;
pub mod cases;
pub mod consent;
pub mod day_views;
mod desktop;
pub mod drill_views;
pub mod focus_views;
pub mod goals_act;
pub mod http;
pub mod jobs_views;
pub mod json;
mod labels;
pub use labels::{id_shaped, label};
pub mod mime;
pub mod plan_views;
pub mod pm_send;
mod profession;
pub use profession::SOURCE_READER;
pub mod refusal;
/// `careerbrew jobs profession`, for the command line.
pub use profession::cli as profession_cli;
mod profession_views;
pub mod pyjson;
pub mod reads;
mod response_cache;
mod review_view;
pub mod server;
pub mod setting_values;
pub mod setup_views;
pub mod standup_view;
pub mod teach_view;
mod today_view;
pub mod token;
pub mod tutor_views;
pub mod version;
pub mod views;
pub mod watch_acts;
pub mod watch_input;
mod work_page;
pub mod work_rest;
pub mod work_views;
pub mod workday_view;
