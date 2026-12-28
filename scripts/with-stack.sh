#!/usr/bin/env bash
# Runs a command next to a private copy of the media stack and the database, and removes the copy
# afterwards. Several can run at the same time. The stack of scripts/up.sh and .env are not used.
#
#   scripts/with-stack.sh cargo test -p clowdermeet-recorder -- --ignored
#   scripts/with-stack.sh cargo test -p clowdermeet-server --test live -- --ignored
#   scripts/with-stack.sh --server cargo test -p clowdermeet-desktop --test live -- --ignored
#   scripts/with-stack.sh pnpm --filter @clowdermeet/web e2e
#   scripts/with-stack.sh --server pnpm --filter @clowdermeet/web e2e
#
# The command finds the copy in the variables of .env.example. With --server our own server runs too, with
# the built web client. Its address is in CLOWDERMEET_SERVER and the path of its program in E2E_SERVER. It sends no
# mail. A test that wants one that does starts it itself, with the empty database of E2E_DATABASE_FOR_MAIL and a
# mail server of its own on 127.0.0.1. Its transcripts and summaries come from pretend services on 127.0.0.1, which
# pass nothing on. What a real one would refuse is printed at the end, and the run counts as failed. KEEP=1 keeps the
# recordings and logs, see scripts/e2e.sh.
# E2E_PORT=29000 uses the ports from 29000 on, and WEB_E2E_PORT=29500 does so for the web client's tests.
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"

if (($# == 0)); then
  sed -n '2,/^set /s/^# \{0,1\}//p' "$0"
  exit 2
fi
if [[ "$1" == --server ]]; then
  CARGO_TARGET_DIR="$root/target/server" cargo build --locked --manifest-path "$root/Cargo.toml" -p clowdermeet-server
fi
exec node "$root/e2e/with-stack.ts" "$@"
