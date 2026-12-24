#!/usr/bin/env bash
# Puts a lost video together. If Egress dies during a recording, its MP4 file is gone. The pieces of 4 s
# that it has written until then are still there, because the server deletes them only if there is a video.
#
#   scripts/recover-video.sh recordings/<id>
#
# Writes video.mp4 (or video-2.mp4 and so on) into that folder, with the sound of the audio files. The
# recording has to be over. The app does not list the video. Needs Docker and cargo.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
folder="$(cd "${1:?the folder of a recording}" && pwd)"
image="$(sed -n 's/.*image: *\(livekit\/egress:.*\)/\1/p' "$root/infra/compose.yaml")"

for pieces in "$folder"/*.pieces; do
  if [[ ! -d "$pieces" ]]; then
    echo "there are no pieces of a video in $folder" >&2
    exit 1
  fi
  file="$(basename "$pieces" .pieces)"
  # Egress brings the tools. Nothing is encoded again.
  docker run --rm --network none --volume "$folder:/recording" --entrypoint bash "$image" -euo pipefail -c '
    cat "/recording/$1.pieces/"*.ts |
      gst-launch-1.0 --quiet fdsrc ! tsdemux ! h264parse ! mp4mux ! filesink location="/recording/$1"
    ' - "$file"
  CARGO_TARGET_DIR="$root/target/recorder" cargo run --quiet --locked --manifest-path "$root/Cargo.toml" \
    -p clowdermeet-recorder --bin finish-video -- "$folder" "$file" >&2
  echo "$folder/$file"
done
