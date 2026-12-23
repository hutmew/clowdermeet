#!/usr/bin/env bash
# Stops and removes the media stack and PostgreSQL. The data of PostgreSQL, recordings and .env stay.
set -euo pipefail
cd "$(dirname "$0")/.."

docker compose --env-file .env -f infra/compose.yaml down
