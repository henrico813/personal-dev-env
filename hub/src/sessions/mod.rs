//! Starts, tracks, parks and closes agent sessions.

pub mod closing;
pub(crate) mod context;
pub(crate) mod facts;
pub mod handing_off;
pub(crate) mod hub_line;
pub(crate) mod hub_names;
pub mod launching;
pub(crate) mod lifecycle;
pub mod liveness;
pub(crate) mod parking;
pub(crate) mod session_review;
pub mod starting;
pub(crate) mod starting_values;
pub mod status_table;
pub(crate) mod tab_still_free;
#[cfg(test)]
pub(crate) mod test_values;
pub(crate) mod tidy;
