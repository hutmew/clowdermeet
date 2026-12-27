//! What the log says. Alone in its program, because whoever else writes to a log at the same time decides for
//! everybody whether a line is written at all.

use std::sync::Mutex;
use std::sync::atomic::Ordering::SeqCst;

mod support;
use support::fakes::*;

/// When a stop has taken long, the log is all that is left to find out why.
#[tokio::test]
async fn the_log_says_how_long_each_part_of_a_stop_took() {
    let log = tempfile::NamedTempFile::new().unwrap();
    let subscriber = tracing_subscriber::fmt()
        .with_ansi(false)
        .with_writer(Mutex::new(log.reopen().unwrap()))
        .finish();
    // For this thread, on which everything here runs.
    let _here = tracing::subscriber::set_default(subscriber);
    let server = server().await;
    let room = server.room().await;
    let steps = || -> Vec<(String, u64)> {
        let log = std::fs::read_to_string(log.path()).unwrap();
        let lines = log
            .lines()
            .filter_map(|line| line.split_once("stopping a recording: "));
        let step = |(_, line): (&str, &str)| {
            let (what, fields) = line.split_once(" id=").unwrap();
            let (_, after) = fields.split_once("after_ms=").unwrap();
            (what.to_owned(), after.parse().unwrap())
        };
        lines.map(step).collect()
    };

    server.record_video(&room).await;
    server.audio.stop_delay_ms.store(300, SeqCst);
    server.delete(&room.host).await;
    let video = steps();
    let names: Vec<&str> = video.iter().map(|(what, _)| &**what).collect();
    assert_eq!(
        names,
        [
            "the room was told",
            "the video was asked to end",
            "the video has ended",
            "the audio has ended",
            "the room was told how it went",
        ]
    );
    let after = |step: usize| video[step].1;
    assert!(after(3) >= 300 && after(3) - after(2) >= 200, "{video:?}");
    assert!(after(4) >= after(3), "{video:?}");

    server.put(&room.host, "audio").await;
    server.delete(&room.host).await;
    let audio = steps().split_off(video.len());
    let names: Vec<&str> = audio.iter().map(|(what, _)| &**what).collect();
    let expected = [
        "the room was told",
        "the audio has ended",
        "the room was told how it went",
    ];
    assert_eq!(names, expected);
}
