//! The folder of a finished recording.

use std::path::Path;

use clowdermeet_protocol::{RecordingFile, RecordingFileKind, RecordingManifest};
use tracing::error;

const MANIFEST_FILE: &str = "manifest.json";

/// The files of a recording that may be served.
pub async fn files_to_serve(
    directory: &Path,
    manifest: Option<&RecordingManifest>,
    videos: &[String],
) -> Vec<RecordingFile> {
    let mut wanted = Vec::new();
    if let Some(manifest) = manifest {
        for track in &manifest.participants {
            let kind = RecordingFileKind::ParticipantAudio {
                participant_id: track.participant_id.clone(),
                display_name: track.display_name.clone(),
            };
            wanted.push((track.file.clone(), kind));
        }
        wanted.push((manifest.mixed_file.clone(), RecordingFileKind::MixedAudio));
        wanted.push((MANIFEST_FILE.to_owned(), RecordingFileKind::Manifest));
    }
    for file in videos {
        wanted.push((file.clone(), RecordingFileKind::CompositeVideo));
    }

    let mut files = Vec::new();
    for (name, kind) in wanted {
        if !is_plain_file_name(&name) {
            error!(%name, "not a file name, left out");
            continue;
        }
        // Does not follow links out of the folder.
        match tokio::fs::symlink_metadata(directory.join(&name)).await {
            Ok(metadata) if metadata.is_file() => files.push(RecordingFile {
                name,
                size_bytes: metadata.len(),
                kind,
            }),
            _ => error!(%name, "a file of the recording is missing"),
        }
    }
    files
}

/// One path component that cannot leave its folder.
fn is_plain_file_name(name: &str) -> bool {
    !name.is_empty() && !name.starts_with('.') && !name.contains(['/', '\\', '\0'])
}

#[cfg(test)]
mod tests {
    use super::is_plain_file_name;

    #[test]
    fn only_plain_names_are_files_of_a_recording() {
        assert!(is_plain_file_name("p1.wav"));
        for name in ["", ".", "..", "../x", "a/b", "/etc/passwd", "a\\b", ".env"] {
            assert!(!is_plain_file_name(name), "{name:?}");
        }
    }
}
