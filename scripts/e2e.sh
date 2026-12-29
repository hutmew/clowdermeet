#!/usr/bin/env bash
# Tests the whole system: real server, LiveKit, Egress, web client and desktop app, with synthetic
# sound and pictures. Everything runs in a private copy that is removed at the end, so the stack of
# scripts/up.sh does not have to run and is not touched. Its mails go to a mail server of its own on
# 127.0.0.1, and the audio and the lines for transcripts and summaries to services of its own there. They pass nothing
# on, and need no key. Needs macOS, Docker and `pnpm install`.
#
#   scripts/e2e.sh quick     about 5 minutes. Everything that a meeting needs, from the first account to the
#                            recordings on the next day, and who may come in and do what. With a transcript and a summary
#                            from services that the .env of the server sets
#   scripts/e2e.sh parity    about 6 minutes. Whatever people can do in the web client somebody does in the desktop app, from
#                            the first login to a recording that is played and saved days later. Also registering,
#                            another password and another address, with codes from mails, and a transcript that is made,
#                            read, corrected and deleted, with services that both clients set on their pages, for
#                            everybody and for the own meetings. Then on a server without mail, and without services
#   scripts/e2e.sh long      about 33 minutes. MINUTES=5 makes it shorter
#   scripts/e2e.sh failure   about 6 minutes. LiveKit, Egress, the network and the pictures of one person and our
#                            own server break during a recording, and the server while somebody waits to be let in and
#                            while the app plays a file and saves one. The mail server while people register, and server and
#                            services while a transcript is made, with services that an administrator sets on the page
#
# KEEP=1 keeps the recordings, pictures and logs, also those of LiveKit and Egress, and prints where they are.
# Only you can open that folder. The logs can have invites and tokens in them, which open nothing after the run.
# E2E_PORT=29000 takes ports from there on.
set -euo pipefail
cd "$(dirname "$0")/.."

part="${1:-}"
if [[ ! "$part" =~ ^(quick|parity|long|failure)$ ]]; then
  sed -n '2,/^set /s/^# \{0,1\}//p' "$0"
  exit 2
fi

CARGO_TARGET_DIR="$PWD/target/server" cargo build --locked -p clowdermeet-server
CARGO_TARGET_DIR="$PWD/target/desktop" cargo build --locked -p clowdermeet-desktop --features driver
apps/web/node_modules/.bin/tsc -p e2e
exec node --test --test-reporter=spec e2e/lib/*.test.ts "e2e/$part.test.ts"
