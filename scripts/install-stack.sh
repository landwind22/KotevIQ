#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT_DIR"

USE_NGROK=0
SKIP_BUILD=0

usage() {
  cat <<'EOF'
Usage: scripts/install-stack.sh [--ngrok] [--no-build]

Options:
  --ngrok     Start the ngrok HTTPS tunnel profile alongside the KotevIQ stack.
              Requires NGROK_AUTHTOKEN in .env (or in the environment).
  --no-build  Skip rebuilding container images before starting.
  -h, --help  Show this help message.
EOF
}

while [ "$#" -gt 0 ]; do
  case "$1" in
    --ngrok) USE_NGROK=1 ;;
    --no-build) SKIP_BUILD=1 ;;
    -h|--help) usage; exit 0 ;;
    *) printf 'Unknown option: %s\n' "$1" >&2; usage >&2; exit 2 ;;
  esac
  shift
done

if ! command -v curl >/dev/null 2>&1; then
  printf 'ERROR: curl is required for gateway health checks.\n' >&2
  exit 1
fi

detect_compose() {
  if command -v docker >/dev/null 2>&1 && docker compose version >/dev/null 2>&1; then
    COMPOSE_CMD=(docker compose)
  elif command -v podman >/dev/null 2>&1 && podman compose version >/dev/null 2>&1; then
    COMPOSE_CMD=(podman compose)
    PODMAN_COMPOSE_VERSION="$(podman compose version 2>&1 || true)"
    case "$PODMAN_COMPOSE_VERSION" in
      *podman-compose*) COMPOSE_CMD+=(-f docker-compose.yml -f docker-compose.podman.yml) ;;
    esac
  elif command -v docker-compose >/dev/null 2>&1; then
    COMPOSE_CMD=(docker-compose)
  else
    printf 'ERROR: Neither Docker Compose nor Podman Compose was found on PATH.\n' >&2
    exit 1
  fi
}

read_env_value() {
  local key="$1"
  if [ -n "${!key:-}" ]; then
    printf '%s' "${!key}"
    return
  fi
  if [ -f .env ]; then
    awk -F= -v k="$key" '
      $1 == k {
        sub(/^[^=]*=/, "")
        gsub(/\r$/, "")
        gsub(/^[[:space:]]+|[[:space:]]+$/, "")
        if ((substr($0, 1, 1) == "\"" && substr($0, length($0), 1) == "\"") ||
            (substr($0, 1, 1) == "\x27" && substr($0, length($0), 1) == "\x27")) {
          $0 = substr($0, 2, length($0) - 2)
        }
        val = $0
      }
      END { printf "%s", val }
    ' .env
  fi
}

detect_compose

if [ ! -f .env ]; then
  install -m 0600 .env.example .env
  printf 'Created .env (mode 0600) from .env.example.\n'
fi

BIND_HOST="$(read_env_value KOTEV_BIND_HOST)"
BIND_HOST="${BIND_HOST:-127.0.0.1}"
case "$BIND_HOST" in
  0.0.0.0|"::"|"[::]") PROBE_HOST="127.0.0.1" ;;
  *) PROBE_HOST="$BIND_HOST" ;;
esac
HTTP_PORT="$(read_env_value KOTEV_HTTP_PORT)"
HTTP_PORT="${HTTP_PORT:-8080}"
INSPECT_PORT="$(read_env_value NGROK_INSPECT_PORT)"
INSPECT_PORT="${INSPECT_PORT:-4040}"

UP_ARGS=(up -d)
if [ "$SKIP_BUILD" -eq 0 ]; then
  UP_ARGS+=(--build)
fi

COMPOSE_ARGS=()
if [ "$USE_NGROK" -eq 1 ]; then
  TOKEN="$(read_env_value NGROK_AUTHTOKEN)"
  if [ -z "$TOKEN" ]; then
    printf 'ERROR: --ngrok requires NGROK_AUTHTOKEN in .env or the environment.\n' >&2
    printf 'Get a token at https://dashboard.ngrok.com/get-started/your-authtoken\n' >&2
    exit 1
  fi
  COMPOSE_ARGS+=(--profile ngrok)
fi

printf 'Starting KotevIQ stack via: %s %s %s\n' "${COMPOSE_CMD[*]}" "${COMPOSE_ARGS[*]:-}" "${UP_ARGS[*]}"
"${COMPOSE_CMD[@]}" ${COMPOSE_ARGS[@]+"${COMPOSE_ARGS[@]}"} "${UP_ARGS[@]}"

printf 'Waiting for KotevIQ gateway on http://%s:%s/healthz ...\n' "$PROBE_HOST" "$HTTP_PORT"
for _ in $(seq 1 45); do
  if curl -fsS "http://${PROBE_HOST}:${HTTP_PORT}/healthz" >/dev/null 2>&1; then
    break
  fi
  sleep 1
done

if ! curl -fsS "http://${PROBE_HOST}:${HTTP_PORT}/healthz" >/dev/null 2>&1; then
  printf 'ERROR: KotevIQ gateway did not become healthy on %s:%s.\n' "$PROBE_HOST" "$HTTP_PORT" >&2
  "${COMPOSE_CMD[@]}" ps >&2 || true
  exit 1
fi

printf '\nKotevIQ is live:\n'
printf '  Web UI / PWA:       http://%s:%s/\n' "$PROBE_HOST" "$HTTP_PORT"
printf '  Work Pack API:      http://%s:%s/v1/workpacks/ (Ed25519 signed)\n' "$PROBE_HOST" "$HTTP_PORT"
printf '  Health check:       http://%s:%s/healthz\n' "$PROBE_HOST" "$HTTP_PORT"

if [ "$USE_NGROK" -eq 1 ]; then
  PUBLIC_URL=""
  for _ in $(seq 1 20); do
    PUBLIC_URL="$(curl -fsS "http://127.0.0.1:${INSPECT_PORT}/api/tunnels" 2>/dev/null \
      | sed -n 's/.*"public_url":"\(https:\/\/[^"]*\)".*/\1/p' | head -n 1 || true)"
    [ -n "$PUBLIC_URL" ] && break
    sleep 1
  done
  if [ -n "$PUBLIC_URL" ]; then
    printf '  ngrok HTTPS URL:    %s/\n' "$PUBLIC_URL"
    printf '  ngrok Inspector:    http://127.0.0.1:%s/\n' "$INSPECT_PORT"
    printf '  Work Pack URL:      %s (set as "workpack_url" in desktop settings.json)\n' "$PUBLIC_URL"
  else
    printf '  ngrok started; inspect tunnel status at http://127.0.0.1:%s/\n' "$INSPECT_PORT"
  fi
fi
