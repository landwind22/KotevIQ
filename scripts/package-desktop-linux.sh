#!/usr/bin/env bash
set -euo pipefail

CALLER_PWD="$(pwd)"
ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"

OUT_DIR=""
LINUX_BUNDLES="deb"
WORKER_EXTRAS="0"
UPDATER_PUBKEY="${TAURI_UPDATER_PUBKEY:-}"
UPDATER_ENDPOINT="${TAURI_UPDATER_ENDPOINT:-}"
VENDOR_PUBKEY="${KOTEV_LICENCE_VENDOR_PUBKEY:-}"

usage() {
  cat <<'EOF'
Usage: scripts/package-desktop-linux.sh [OPTIONS] [OUT_DIR]

Builds reproducible Linux desktop installers inside Ubuntu 24.04 with the bundled
PyInstaller kotev-worker and exports artifacts + SHA256SUMS.txt to OUT_DIR
(default: dist/installers).

Options:
  --bundles LIST            Comma-separated Tauri bundles (default: deb; e.g. deb,appimage)
  --all-extras              Include optional Docling/OCR/Presidio worker extras
  --updater-pubkey KEY      Tauri updater public key (or set TAURI_UPDATER_PUBKEY)
  --updater-endpoint URL    HTTPS Tauri updater endpoint (or set TAURI_UPDATER_ENDPOINT)
  --vendor-pubkey HEX       Licence key of the vendor (or set KOTEV_LICENCE_VENDOR_PUBKEY)
  -h, --help                Show this help message
EOF
}

while [ "$#" -gt 0 ]; do
  case "$1" in
    --bundles) LINUX_BUNDLES="$2"; shift 2 ;;
    --all-extras) WORKER_EXTRAS="1"; shift ;;
    --updater-pubkey) UPDATER_PUBKEY="$2"; shift 2 ;;
    --updater-endpoint) UPDATER_ENDPOINT="$2"; shift 2 ;;
    --vendor-pubkey) VENDOR_PUBKEY="$2"; shift 2 ;;
    -h|--help) usage; exit 0 ;;
    -*) printf 'Unknown option: %s\n' "$1" >&2; usage >&2; exit 2 ;;
    *)
      if [ -n "$OUT_DIR" ]; then
        printf 'Unexpected argument: %s\n' "$1" >&2
        usage >&2
        exit 2
      fi
      OUT_DIR="$1"
      shift
      ;;
  esac
done

if [ -z "$OUT_DIR" ]; then
  OUT_DIR="${ROOT_DIR}/dist/installers"
elif [[ "$OUT_DIR" != /* ]]; then
  OUT_DIR="${CALLER_PWD}/${OUT_DIR}"
fi

if [ -z "$UPDATER_PUBKEY" ] || [[ "$UPDATER_ENDPOINT" != https://* ]]; then
  printf 'ERROR: Release Linux builds require --updater-pubkey and an https:// --updater-endpoint\n' >&2
  printf '(or TAURI_UPDATER_PUBKEY and TAURI_UPDATER_ENDPOINT in the environment).\n' >&2
  exit 1
fi

if [[ ! "$VENDOR_PUBKEY" =~ ^[0-9a-f]{64}$ ]]; then
  printf 'ERROR: Release Linux builds require --vendor-pubkey, the output of kotev-licence public-key\n' >&2
  printf '(or KOTEV_LICENCE_VENDOR_PUBKEY in the environment). Without it the app refuses every licence.\n' >&2
  exit 1
fi

mkdir -p "$OUT_DIR"
cd "$ROOT_DIR"

BUILD_ARGS=(
  -f docker/desktop-builder.Dockerfile
  --target export
  --build-arg "LINUX_BUNDLES=${LINUX_BUNDLES}"
  --build-arg "WORKER_EXTRAS=${WORKER_EXTRAS}"
  --build-arg "TAURI_UPDATER_PUBKEY=${UPDATER_PUBKEY}"
  --build-arg "TAURI_UPDATER_ENDPOINT=${UPDATER_ENDPOINT}"
  --build-arg "KOTEV_LICENCE_VENDOR_PUBKEY=${VENDOR_PUBKEY}"
  --output "type=local,dest=${OUT_DIR}"
  .
)

if command -v docker >/dev/null 2>&1; then
  DOCKER_BUILDKIT=1 docker build "${BUILD_ARGS[@]}"
elif command -v podman >/dev/null 2>&1; then
  podman build "${BUILD_ARGS[@]}"
else
  printf 'ERROR: Neither docker nor podman was found on PATH.\n' >&2
  exit 1
fi

printf '\nExported Linux desktop installers to %s:\n' "$OUT_DIR"
ls -lh "$OUT_DIR"
printf '\nVerify exported Debian package:\n  bash scripts/verify-deb.sh %s/KotevIQ_*.deb --install --test-remove\n' "$OUT_DIR"
