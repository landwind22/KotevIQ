# Docker, ngrok Tunneling, and Installable Packaging Runbook

To run the service for a client, use [How to operate the hosted Work Pack](operate-the-hosted-work-pack.md) instead.

This runbook covers running KotevIQ in hardened multi-stage OCI containers, exposing the stack
behind a single **ngrok** HTTPS tunnel, installing the Progressive Web App (PWA), and building
reproducible Linux and Windows desktop installers.

## Architecture

One unprivileged Nginx gateway (`web`, UID `101`) sits in front of the distroless hosted Work Pack
API (`workpack-api`, UID `65532`, zero shell) on an isolated internal container network:

- `GET /` — KotevIQ web/demo UI and installable PWA (`manifest.webmanifest` + static-shell `sw.js`).
- `PUT/GET/DELETE /v1/workpacks/...` — forwarded byte-for-byte (raw URI and query string intact)
  to `workpack-api:8080` so device Ed25519 request signatures verify cleanly, with request
  buffering disabled for sealed section uploads up to `128 MiB`. The API ends a request that takes too long.
- `GET /healthz` — liveness probe forwarded to `workpack-api`.
- `GET /readyz` — whether an upload would be stored now, forwarded to `workpack-api`.
- `GET /metrics` — blocked (`403`) at the public gateway; Prometheus metrics remain internal and
  optionally bearer-token-gated via `KOTEV_METRICS_TOKEN`.

Host ports bind strictly to `127.0.0.1` (`8080` for the gateway, `4040` for the ngrok inspector),
so external traffic traverses ngrok TLS only.

## Prerequisites

- Docker Engine with Compose v2 (`docker compose`) **or** Podman 5+ with `podman compose`.
- `curl` on `PATH` when using `scripts/install-stack.sh`.
- For remote tunneling: an ngrok authtoken from
  [dashboard.ngrok.com](https://dashboard.ngrok.com/get-started/your-authtoken).

## 1. Quick Start (Local Stack or Live ngrok Tunnel)

```bash
install -m 0600 .env.example .env
# Edit .env and set NGROK_AUTHTOKEN (and optionally NGROK_DOMAIN)

# Local-only stack on http://127.0.0.1:8080/
bash scripts/install-stack.sh

# Full stack + live ngrok HTTPS tunnel
bash scripts/install-stack.sh --ngrok
```

Alternatively, run Compose directly:

```bash
docker compose --profile ngrok up -d --build
```

Check container health and logs:

```bash
docker compose ps
docker compose logs -f web workpack-api ngrok
```

### Podman with `podman-compose`

`podman-compose` runs every healthcheck through `/bin/sh -c`, and the distroless `workpack-api`
image has no shell, so its `--healthcheck` always fails and `web` (which waits for a healthy API)
never starts. `scripts/install-stack.sh` detects `podman-compose` and layers
[docker-compose.podman.yml](../../docker-compose.podman.yml), which disables the API healthcheck and
makes `web` wait for `service_started`; the `web` healthcheck still proves the API answers through
the proxy. When running Compose by hand, pass both files:

```bash
podman compose -f docker-compose.yml -f docker-compose.podman.yml up -d --build
```

Docker Compose and Podman with the Docker Compose provider keep the full healthcheck chain and do
not need the override.

The override also sets the restart policy `always`. After a reboot, Podman starts only the containers
that have this policy, and only with its own unit. Enable the unit once, as the user who runs the
containers. For rootless Podman, the usual case, that is your own user, and lingering lets the unit
run before anyone signs in:

```bash
systemctl --user enable podman-restart.service
loginctl enable-linger "$USER"
podman ps -a --filter restart-policy=always   # lists both containers
```

If you run the stack with `sudo podman`, the containers belong to root and the unit of your user does
not see them. Enable the unit of the system instead:

```bash
sudo systemctl enable podman-restart.service
sudo podman ps -a --filter restart-policy=always
```

### Rebuilding with Verified OCI Revision Labels (Podman)

Buildah caches stage-2 `LABEL` instructions when only `ARG VCS_REF` or `ARG BUILD_DATE` values
change. Back up the current tags, pass explicit `--label` overrides alongside `--build-arg`, and
verify the stamped labels before recreating the stack:

```bash
set -euo pipefail
test -z "$(git status --porcelain --untracked-files=all)" || { echo "dirty or untracked files in working tree; build from a clean commit snapshot" >&2; exit 1; }
if [ -z "${KOTEV_TAG:-}" ] && [ -f .env ]; then
  KOTEV_TAG=$(awk -F= '/^[[:space:]]*KOTEV_TAG=/{sub(/^[[:space:]]*KOTEV_TAG=/,""); gsub(/^[[:space:]"'\'']+|[[:space:]"'\''\r]+$/,""); v=$0} END{print v}' .env)
fi
export KOTEV_TAG="${KOTEV_TAG:-local}"
SHA=$(git rev-parse --short HEAD)
NOW=$(date -u +%Y-%m-%dT%H:%M:%SZ)
podman tag "localhost/koteviq/workpack-api:${KOTEV_TAG}" localhost/koteviq/workpack-api:previous
podman tag "localhost/koteviq/web:${KOTEV_TAG}" localhost/koteviq/web:previous
podman build -f docker/workpack-api.Dockerfile \
  --build-arg VCS_REF="$SHA" --build-arg BUILD_DATE="$NOW" \
  --label "org.opencontainers.image.revision=$SHA" --label "org.opencontainers.image.created=$NOW" \
  -t "localhost/koteviq/workpack-api:${KOTEV_TAG}" .
podman build -f docker/web.Dockerfile \
  --build-arg VCS_REF="$SHA" --build-arg BUILD_DATE="$NOW" \
  --label "org.opencontainers.image.revision=$SHA" --label "org.opencontainers.image.created=$NOW" \
  -t "localhost/koteviq/web:${KOTEV_TAG}" .
for img in "localhost/koteviq/workpack-api:${KOTEV_TAG}" "localhost/koteviq/web:${KOTEV_TAG}"; do
  got=$(podman inspect --format '{{index .Config.Labels "org.opencontainers.image.revision"}} {{index .Config.Labels "org.opencontainers.image.created"}}' "$img")
  test "$got" = "$SHA $NOW" || { echo "label mismatch on $img: got '$got', expected '$SHA $NOW'" >&2; exit 1; }
done
podman compose -f docker-compose.yml -f docker-compose.podman.yml up -d --force-recreate --no-build
podman image prune -f
```

After recreating containers (and restarting `koteviq-ngrok.service` if running as a systemd user
unit), verify both `http://127.0.0.1:8080` and the public ngrok HTTPS URL: `/healthz` (`200`),
`/readyz` (`200`), `/metrics` (`403` at the gateway), `/` (`200`), unsigned
`GET /v1/workpacks/test/index` (`400`; `POST` returns `405`), and a hashed `/assets/index-*.js`
response carrying `Content-Encoding: gzip`.

### Connecting Desktop Clients Over ngrok

1. Register your devices and Work Pack IDs in `docker/config/registry.json` (or point
   `KOTEV_CONFIG_DIR` in `.env` at a directory holding `registry.json`). Because the whole config
   directory is mounted read-only at `/config`, atomic file replacements on the host trigger
   `workpack-api` hot-reload cleanly. On SELinux-enforcing Podman hosts, append `:ro,Z` to the
   `/config` bind mount.
2. Set `workpack_url` in each PC's local `settings.json` to the ngrok HTTPS root URL (for example
   `https://your-domain.ngrok-free.app`). All Work Pack payloads are encrypted and signed on the PC
   before upload; neither the gateway nor ngrok sees tender plaintext.

### Switching to Sia S3d Production Storage (ADR-0056)

Set these variables in `.env` and restart `workpack-api`:

```env
KOTEV_STORE=sia-s3d
KOTEV_SIA_ENDPOINT=https://s3d.example.org
KOTEV_SIA_BUCKET=kotev-workpacks
KOTEV_SIA_ACCESS_KEY=...
KOTEV_SIA_SECRET_KEY=...
```

## 2. Installing KotevIQ

### Option A: Browser / Mobile PWA Install (Instant over ngrok HTTPS)

Open the ngrok HTTPS URL in Chromium, Edge, or Safari and click **Install KotevIQ** in the address
bar (or **Add to Home Screen** on mobile). The service worker caches only static UI shell assets,
restricts offline navigation fallbacks to `request.mode === "navigate"`, and bypasses `/v1/*`,
`/healthz`, and `/metrics`. It never keeps the notice that ngrok shows before the first visit.

After you replace the `web` image, a tab that is still open runs the version from before. The files of its screens are
gone from the server, so opening a screen for the first time reloads the page once and shows that screen in the new
version. The sample data starts afresh with the reload.

The `web` image holds a gzip copy of each script and style sheet, made when the image is built, and
sends it to browsers that accept gzip. To check a running gateway, look for `Content-Encoding: gzip`:

```bash
script=$(curl -s http://127.0.0.1:8080/ | grep -oE 'assets/index-[A-Za-z0-9_-]+\.js' | head -1)
curl -s -o /dev/null -D - -H 'Accept-Encoding: gzip' "http://127.0.0.1:8080/$script"
```

### Option B: Linux Native Desktop Installer (`.deb` / `.AppImage`)

Build reproducible Linux installers inside Ubuntu 24.04 without installing WebKitGTK or PyInstaller
on the host. Release builds compile with `--features shell` and enforce non-placeholder Tauri
updater configuration, and the public key that licences are checked with:

```bash
TAURI_UPDATER_PUBKEY="<minisign-pubkey>" \
TAURI_UPDATER_ENDPOINT="https://updates.example.org/desktop/{{target}}/{{arch}}/{{current_version}}" \
KOTEV_LICENCE_VENDOR_PUBKEY="<64 hexadecimal characters>" \
  bash scripts/package-desktop-linux.sh --bundles deb,appimage
# Outputs .deb, .AppImage, and SHA256SUMS.txt into dist/installers/
sudo apt install ./dist/installers/KotevIQ_*.deb
```

Pass `--all-extras` to bundle Docling, text recognition and Presidio with the worker. The build then downloads
about 400 MB of models and checks them. Without it the installed app does not open PDFs.

### Option C: Windows Native Desktop Installer (NSIS / MSI)

Signed Windows NSIS and MSI installers with SLSA v1.2 provenance and CycloneDX 1.7 SBOMs/AIBOM are
built automatically on version tags by [release-build.yml](../../.github/workflows/release-build.yml).

## 3. Container Security Baseline

- **Distroless runtime:** `workpack-api` runs on `gcr.io/distroless/cc-debian12:nonroot` (UID
  `65532`, no shell) using its built-in `--healthcheck` probe in
  [main.rs](../../services/workpack-api/src/main.rs).
- **Unprivileged gateway:** `web` runs on `docker.io/library/nginx:1.30-alpine` as UID `101`, with
  [nginx.conf](../../docker/nginx/nginx.conf) writing to `/tmp` only, applying browser CSP/security headers only to static UI routes so proxied
  `/v1/workpacks/` responses keep `workpack-api`'s stricter `default-src 'none'` policy without
  duplicates.
- **Least privilege:** Every service uses fully-qualified OCI image references, `read_only: true`,
  `cap_drop: [ALL]`, `no-new-privileges:true`, `mode=1777` bounded `tmpfs` mounts, writable `/tmp`
  home/XDG paths for `ngrok`, CPU/memory resource limits, and logs of 50 MB at most.
- **No baked secrets:** `.dockerignore` excludes `.env*`, `*.key`, `*.pem`, `.git`, and local
  worker resources; secrets enter only at runtime via `.env` (mode `0600`) or read-only mounts.
