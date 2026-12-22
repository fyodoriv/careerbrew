//! The clock and settings reads `standup` and the CLI steps share
//! (`now` and `local_tz` of `calendar.py`). None means Python has to answer.

pub use careerbrew_career::clock::{as_map, py_now, read_map_yaml, zone_name};
