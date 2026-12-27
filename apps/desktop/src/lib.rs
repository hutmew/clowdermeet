//! The desktop client. `call` talks to the media server, `api` to our own server, `login` to the browser, `ui` draws.
//! Network, audio and video conversion run on tokio threads; the UI thread only receives results.

pub mod api;
pub mod backend;
pub mod call;
pub mod dock;
pub mod login;
pub mod options;
pub mod permission;
pub mod playback;
pub mod saving;
pub mod ui;
