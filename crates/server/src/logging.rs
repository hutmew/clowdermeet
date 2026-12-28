//! What gets into the log, whatever the environment says.
//!
//! What people say, their names and the keys of the services never do. Our own lines do not have them. But the crate for
//! Claude writes whole requests to the log, a crate for HTTP can write what is in a header, and the message of a crash
//! quotes the text that it was about.

use std::io::{self, Write as _};
use std::panic::{self, PanicHookInfo};

use tracing::Subscriber;
use tracing::level_filters::LevelFilter;
use tracing_subscriber::filter::Targets;
use tracing_subscriber::fmt::MakeWriter;
use tracing_subscriber::layer::SubscriberExt as _;
use tracing_subscriber::{EnvFilter, Registry};

/// What nobody can lift. A crate counts together with everything whose name begins with its name.
fn never_more_than() -> Targets {
    let http = ["reqwest", "hyper", "hyper_util", "h2", "rustls"];
    Targets::new()
        .with_default(LevelFilter::TRACE)
        .with_targets(http.map(|target| (target, LevelFilter::WARN)))
        .with_target("anthropic", LevelFilter::OFF)
}

/// Writes what `wanted` lets through, which is `RUST_LOG`, and of that only what may be there.
pub fn subscriber<W>(wanted: EnvFilter, writer: W) -> impl Subscriber + Send + Sync
where
    W: for<'a> MakeWriter<'a> + Send + Sync + 'static,
{
    let lines = tracing_subscriber::fmt::layer().with_writer(writer);
    Registry::default()
        .with(lines)
        .with(wanted)
        .with(never_more_than())
}

/// From now on a crash of any part of the program says where it was and not why. The place is enough to find it.
pub fn hide_messages_of_panics() {
    panic::set_hook(Box::new(|crash: &PanicHookInfo<'_>| {
        let place = crash.location().map(ToString::to_string);
        let place = place.unwrap_or_else(|| "an unknown place".to_owned());
        // Not through the log: that may be what has crashed. If nobody reads this, there is nothing else to do.
        let _ = writeln!(io::stderr(), "clowdermeet-server: crashed at {place}");
    }));
}
