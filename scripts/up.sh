#!/usr/bin/env bash
# Starts PostgreSQL, LiveKit, Redis and Egress, and waits until they are healthy.
set -euo pipefail
cd "$(dirname "$0")/.."

./scripts/setup-env.sh
# Docker would create a missing mount folder as root-owned on Linux.
mkdir -p recordings
docker compose --env-file .env -f infra/compose.yaml up --detach --wait --wait-timeout 120
node scripts/check.mjs
