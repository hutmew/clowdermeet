//! The pages: the built web client, and under `/egress/` the one that Egress records. Both come out of
//! `vite build` in apps/web. During development vite serves them itself and passes `/api` on to us.

use std::path::Path;
use std::sync::Arc;

use axum::Router;
use axum::http::{HeaderValue, header};
use tower_http::services::{ServeDir, ServeFile};
use tower_http::set_header::SetResponseHeaderLayer;

use crate::App;

pub fn pages(web_dir: &Path) -> Router<Arc<App>> {
    let index = ServeFile::new(web_dir.join("index.html"));
    // The page finds out from the address what to show.
    let mut pages = Router::new();
    for address in [
        "/new",
        "/meetings/{room_id}",
        "/meetings/{room_id}/recordings",
        "/meetings/{room_id}/recordings/{recording_id}",
        "/settings",
        "/accounts",
        "/server",
        "/password",
        "/register",
        "/forgot",
        "/app-login",
        "/join",
        "/join/{invite}",
    ] {
        pages = pages.route_service(address, index.clone());
    }
    pages = pages.fallback_service(ServeDir::new(web_dir).not_found_service(index));
    for (name, value) in [
        // Otherwise a browser may show an old page that asks for scripts that are gone.
        (header::CACHE_CONTROL, "no-cache"),
        // Another page could show one of ours in a frame and lead somebody to press 許可する in it. Both say the
        // same, the second one to older browsers. Egress opens its page in a window of its own.
        (header::CONTENT_SECURITY_POLICY, "frame-ancestors 'none'"),
        (header::X_FRAME_OPTIONS, "DENY"),
    ] {
        let value = HeaderValue::from_static(value);
        pages = pages.layer(SetResponseHeaderLayer::overriding(name, value));
    }
    pages
}
