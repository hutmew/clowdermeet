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
    // Otherwise a browser may show an old page that asks for scripts that are gone.
    let ask_again = HeaderValue::from_static("no-cache");
    Router::new()
        .route_service("/join", index.clone())
        .route_service("/join/{invite}", index.clone())
        .fallback_service(ServeDir::new(web_dir).not_found_service(index))
        .layer(SetResponseHeaderLayer::overriding(
            header::CACHE_CONTROL,
            ask_again,
        ))
}
