//! Recordings: starting and stopping them, their video, and everything about their files.

pub mod backends;
mod control;
pub mod egress;
mod files;
pub mod livekit;
mod routes;
mod rules;

pub use control::{Control, Timing};
pub(crate) use routes::{
    file_cookie, require_control, require_file_of, require_recordings, routes,
};
