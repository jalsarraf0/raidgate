#!/bin/bash
# Copy RaidGate onto the NVMe array and start Postgres and the API.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
dest="/mnt/nvmer0/services/raidgate"
src="$dest/src"
envfile="$dest/.env"
hostenv="$dest/host.env"

if ! mountpoint -q /mnt/nvmer0; then
  echo "nvme raid is not mounted" >&2
  exit 1
fi

install -d -m 700 "$dest" "$dest/data/postgres" "$src"
rsync -a --delete \
  --exclude .git \
  --exclude data \
  --exclude .env \
  --exclude host.env \
  "$root/" "$src/"

if [[ ! -f "$envfile" ]]; then
  echo "missing $envfile" >&2
  exit 1
fi

ts="$(tailscale ip -4 | head -n 1)"
port="$(awk -F= '$1=="RAIDGATE_PORT"{print $2}' "$envfile")"
port="${port:-8791}"
password="$(awk -F= '$1=="POSTGRES_PASSWORD"{print $2}' "$envfile")"
peer=""
if [[ -f "$hostenv" ]]; then
  peer="$(awk -F= '$1=="PEER_DATABASE_URL"{print $0}' "$hostenv")"
fi
umask 077
{
  echo "DATABASE_URL=postgresql://raidgate:${password}@127.0.0.1:5436/raidgate"
  echo "TS_BIND=${ts}"
  echo "RAIDGATE_PORT=${port}"
  if [[ -n "$peer" ]]; then
    echo "$peer"
  fi
} > "$hostenv"
chmod 600 "$hostenv"

# TS_BIND must not equal 127.0.0.1 or Docker rejects the duplicate publish.
if [[ -z "$ts" || "$ts" == "127.0.0.1" ]]; then
  echo "tailscale address missing" >&2
  exit 1
fi

set -a
# shellcheck disable=SC1090
source "$envfile"
set +a
export TS_BIND="$ts"
export RAIDGATE_PORT="$port"

docker compose --env-file "$envfile" -f "$src/deploy/compose.yml" up -d --build
echo "RaidGate API on 127.0.0.1:${port} and ${ts}:${port}"
