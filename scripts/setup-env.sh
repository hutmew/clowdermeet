#!/usr/bin/env bash
# Creates .env with random secrets, or adds the lines that an existing one lacks. What is there stays.
set -euo pipefail
cd "$(dirname "$0")/.."

has() {
  grep -Eq "^[[:space:]]*(export[[:space:]]+)?$1[[:space:]]*=" .env
}

existed=true
[[ -e .env ]] || existed=false
lines=""
names=""
while IFS= read -r line; do
  name="${line%%=*}"
  if $existed; then
    [[ "$line" =~ ^[A-Z_]+= ]] || continue
    ! has "$name" || continue
  fi
  case "$line" in
    LIVEKIT_API_KEY=) line+="dev$(openssl rand -hex 8)" ;;
    LIVEKIT_API_SECRET= | POSTGRES_PASSWORD=) line+="$(openssl rand -hex 32)" ;;
  esac
  lines+="$line"$'\n'
  names+=" $name"
done < .env.example

if ! $existed; then
  umask 077
  printf '%s' "$lines" > .env
  echo "created .env"
elif [[ -n "$lines" ]]; then
  # The last line may have no end.
  [[ -z "$(tail -c 1 .env)" ]] || printf '\n' >> .env
  printf '%s' "$lines" >> .env
  echo "added to .env:$names"
else
  echo ".env has everything"
fi
