#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
DEB=""
EXPECTED_VERSION=""
DO_INSTALL=0
DO_SMOKE_WORKER=0
DO_TEST_REMOVE=0

usage() {
  cat <<'EOF'
Usage: scripts/verify-deb.sh <deb-path> [--expected-version <ver>] [--install] [--smoke-worker] [--test-remove]
EOF
}

while [ "$#" -gt 0 ]; do
  case "$1" in
    --expected-version)
      [ "$#" -ge 2 ] && [ -n "$2" ] || { echo "verify-deb: --expected-version needs a non-empty value" >&2; exit 2; }
      EXPECTED_VERSION="$2"
      shift 2
      ;;
    --install) DO_INSTALL=1; shift ;;
    --smoke-worker) DO_SMOKE_WORKER=1; shift ;;
    --test-remove) DO_TEST_REMOVE=1; shift ;;
    -h|--help) usage; exit 0 ;;
    -*) echo "verify-deb: unknown option $1" >&2; usage >&2; exit 2 ;;
    *)
      [ -z "$DEB" ] || { echo "verify-deb: unexpected argument $1" >&2; usage >&2; exit 2; }
      DEB="$1"
      shift
      ;;
  esac
done

[ -n "$DEB" ] || { usage >&2; exit 2; }
[ -f "$DEB" ] || { echo "verify-deb: missing package $DEB" >&2; exit 1; }
if [ "$DO_SMOKE_WORKER" -eq 1 ] && [ "$DO_INSTALL" -ne 1 ]; then
  echo "verify-deb: --smoke-worker requires --install" >&2
  exit 2
fi
if [ "$DO_TEST_REMOVE" -eq 1 ] && [ "$DO_INSTALL" -ne 1 ]; then
  echo "verify-deb: --test-remove requires --install" >&2
  exit 2
fi

if [ -z "$EXPECTED_VERSION" ]; then
  TAURI_CONF="$ROOT_DIR/apps/desktop/src-tauri/tauri.conf.json"
  if command -v node >/dev/null 2>&1 && [ -f "$TAURI_CONF" ]; then
    EXPECTED_VERSION="$(node -p 'require(process.argv[1]).version' "$TAURI_CONF")"
  else
    echo "verify-deb: pass --expected-version when running outside the repo or without node" >&2
    exit 2
  fi
fi

ABS_DEB="$(realpath "$DEB")"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

pkg="$(dpkg-deb --field "$ABS_DEB" Package)"
arch="$(dpkg-deb --field "$ABS_DEB" Architecture)"
ver="$(dpkg-deb --field "$ABS_DEB" Version)"
deps="$(dpkg-deb --field "$ABS_DEB" Depends)"

[ "$pkg" = "kotev-iq" ] || { echo "verify-deb: Package is '$pkg', expected 'kotev-iq'" >&2; exit 1; }
[ "$arch" = "amd64" ] || { echo "verify-deb: Architecture is '$arch', expected 'amd64'" >&2; exit 1; }
[ "$ver" = "$EXPECTED_VERSION" ] || { echo "verify-deb: Version is '$ver', expected '$EXPECTED_VERSION'" >&2; exit 1; }

for req in 'libdbus-1-3' 'libwebkit2gtk-4\.1-0' 'libgtk-3-0'; do
  if ! printf '%s' "$deps" | grep -Eq "(^|[,[:space:]])${req}($|[,[:space:]\(])"; then
    echo "verify-deb: Depends '$deps' is missing ${req//\\/}" >&2
    exit 1
  fi
done

dpkg-deb --contents "$ABS_DEB" > "$TMP/contents.txt"

for path in \
  'usr/bin/kotev-desktop' \
  'usr/lib/KotevIQ/THIRD-PARTY-NOTICES\.txt' \
  'usr/lib/KotevIQ/kotev-worker/kotev-worker'; do
  if ! grep -Eq "[[:space:]](\./)?${path}$" "$TMP/contents.txt"; then
    echo "verify-deb: package is missing ${path//\\/}" >&2
    exit 1
  fi
done

if grep -iE 'imagemath|_imagingmath' "$TMP/contents.txt" > "$TMP/leaked.txt"; then
  echo "verify-deb: package contains forbidden Pillow ImageMath files:" >&2
  cat "$TMP/leaked.txt" >&2
  exit 1
fi

desktop_entry="$(awk '$NF ~ /^(\.\/)?usr\/share\/applications\/KotevIQ\.desktop$/ { print $NF; exit }' "$TMP/contents.txt")"
metainfo_entry="$(awk '$NF ~ /^(\.\/)?usr\/share\/metainfo\/com\.kotev\.desktop\.metainfo\.xml$/ { print $NF; exit }' "$TMP/contents.txt")"
[ -n "$desktop_entry" ] || { echo "verify-deb: missing usr/share/applications/KotevIQ.desktop" >&2; exit 1; }
[ -n "$metainfo_entry" ] || { echo "verify-deb: missing usr/share/metainfo/com.kotev.desktop.metainfo.xml" >&2; exit 1; }

mkdir -p "$TMP/extract"
dpkg-deb --fsys-tarfile "$ABS_DEB" | tar -C "$TMP/extract" -xf - "$desktop_entry" "$metainfo_entry"

desktop-file-validate "$TMP/extract/usr/share/applications/KotevIQ.desktop"
appstreamcli validate --pedantic --no-net "$TMP/extract/usr/share/metainfo/com.kotev.desktop.metainfo.xml"

echo "verify-deb: package metadata, layout, desktop entry, and AppStream metainfo ok ($pkg $ver $arch)"

if [ "$DO_INSTALL" -eq 1 ]; then
  SUDO=""
  if [ "$(id -u)" -ne 0 ]; then
    SUDO="sudo"
  fi

  $SUDO apt-get install --yes --no-install-recommends "$ABS_DEB"
  status="$(dpkg-query -W -f='${Status}\n' kotev-iq)"
  [ "$status" = "install ok installed" ] || { echo "verify-deb: unexpected dpkg status '$status'" >&2; exit 1; }

  for bin in /usr/bin/kotev-desktop /usr/lib/KotevIQ/kotev-worker/kotev-worker; do
    ldd "$bin" > "$TMP/ldd.txt"
    if grep -q "not found" "$TMP/ldd.txt"; then
      echo "verify-deb: missing shared libraries for $bin:" >&2
      grep "not found" "$TMP/ldd.txt" >&2
      exit 1
    fi
  done

  grep -q "This applies to: .*openssl-src" /usr/lib/KotevIQ/THIRD-PARTY-NOTICES.txt \
    || { echo "verify-deb: THIRD-PARTY-NOTICES.txt is missing openssl-src attribution" >&2; exit 1; }

  printf '%s\n%s\n' \
    '{"jsonrpc":"2.0","id":1,"method":"redact_pii","params":{"text":"Contact ada@example.com"}}' \
    '{"jsonrpc":"2.0","id":2,"method":"build_docx","params":{"paragraphs":[{"runs":[{"text":"Smoke"}]}]}}' \
    | /usr/lib/KotevIQ/kotev-worker/kotev-worker > "$TMP/worker.out"

  grep -q '"id":[[:space:]]*1.*\[EMAIL\]' "$TMP/worker.out" \
    || grep -q '\[EMAIL\].*"id":[[:space:]]*1' "$TMP/worker.out" \
    || { echo "verify-deb: kotev-worker redact_pii check failed" >&2; cat "$TMP/worker.out" >&2; exit 1; }
  grep -q '"id":[[:space:]]*2.*"sha256"' "$TMP/worker.out" \
    || grep -q '"sha256".*"id":[[:space:]]*2' "$TMP/worker.out" \
    || { echo "verify-deb: kotev-worker build_docx check failed" >&2; cat "$TMP/worker.out" >&2; exit 1; }

  echo "verify-deb: install, ldd, notices, and worker JSON-RPC smoke check ok"

  if [ "$DO_SMOKE_WORKER" -eq 1 ]; then
    uv run --directory "$ROOT_DIR/worker" --frozen --no-dev --all-extras --group packaging \
      python tests/smoke_packaged.py /usr/lib/KotevIQ/kotev-worker/kotev-worker
  fi

  if [ "$DO_TEST_REMOVE" -eq 1 ]; then
    $SUDO apt-get remove --yes kotev-iq
    [ ! -e /usr/bin/kotev-desktop ] || { echo "verify-deb: /usr/bin/kotev-desktop remained after remove" >&2; exit 1; }
    [ ! -e /usr/lib/KotevIQ/kotev-worker/kotev-worker ] \
      || { echo "verify-deb: /usr/lib/KotevIQ/kotev-worker/kotev-worker remained after remove" >&2; exit 1; }
    echo "verify-deb: remove check ok"
  fi
fi
