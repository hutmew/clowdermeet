//! Opens the chooser of macOS for a shared screen and prints what comes, without any call. macOS asks for the permission
//! to record the screen if it wants to, so this is only for somebody who sits before the Mac.
//!
//! Worth trying: a window, a whole screen, closing the chooser without a choice, closing the window that is shared, and
//! stopping it in the menu bar.
//!
//!     cargo run -p clowdermeet-desktop --example screen_native -- [SECONDS]

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use clowdermeet_desktop::call::{Equipment, screen};
use livekit::webrtc::video_frame::{I420Buffer, VideoBuffer as _};
use tokio::time::{Instant, sleep, sleep_until};

fn main() -> anyhow::Result<()> {
    let seconds = std::env::args()
        .nth(1)
        .map_or(Ok(30), |text| text.parse())?;
    anyhow::ensure!(screen::can_share(), "the chooser needs macOS 14");
    // The chooser belongs to an app with a main thread that listens to macOS.
    gpui_kit::application().run(move |_| {
        let runtime = tokio::runtime::Runtime::new().expect("tokio starts");
        std::thread::spawn(move || {
            runtime.block_on(watch(Duration::from_secs(seconds)));
            std::process::exit(0);
        });
    });
    Ok(())
}

async fn watch(length: Duration) {
    let (count, size) = (Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(0)));
    let take = {
        let (count, size) = (count.clone(), size.clone());
        Box::new(move |picture: I420Buffer| {
            count.fetch_add(1, Ordering::Relaxed);
            let now = (u64::from(picture.width()) << 32) | u64::from(picture.height());
            if size.swap(now, Ordering::Relaxed) != now {
                println!("pictures of {}x{}", picture.width(), picture.height());
            }
        })
    };
    println!("the chooser opens");
    let mut capture = screen::open(Equipment::Real, take);
    match capture.opened().await {
        Ok(()) => println!("the first picture is there"),
        // This is also what comes if the chooser was closed.
        Err(failure) => return println!("nothing is shared: {failure:?}"),
    }
    let end = Instant::now() + length;
    loop {
        tokio::select! {
            failure = capture.failed() => return println!("it has ended: {failure:?}"),
            () = sleep_until(end) => break,
            () = sleep(Duration::from_secs(1)) => {
                println!("{} pictures in a second", count.swap(0, Ordering::Relaxed));
            }
        }
    }
    capture.close().await;
    println!("closed");
}
