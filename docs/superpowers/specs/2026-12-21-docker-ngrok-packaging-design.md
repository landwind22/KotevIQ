# Dockerisation, ngrok Tunneling, and Installable Packaging Design

**Date:** 2026-12-21
**Status:** Approved

## Intent

Package KotevIQ into hardened, multi-stage OCI containers runnable with Docker Compose or Podman
Compose behind a single **ngrok** HTTPS tunnel, while supporting both browser-installable PWA
delivery and reproducible Linux/Windows desktop installer builds.

## Goals and Constraints

- **Single-tunnel architecture:** Expose both the KotevIQ web/demo UI (`/`) and the ciphertext-only
  hosted Work Pack API (`/v1/workpacks/*`, `/healthz`) through one unprivileged Nginx gateway so a
  single free ngrok HTTPS endpoint serves the full stack.
- **Exact Ed25519 signature preservation:** Forward `/v1/workpacks/` paths and query strings
  unchanged (`proxy_pass http://workpack-api:8080;` without path rewriting) and disable request
  buffering for up to `130m` sealed section uploads (`128 MiB` API cap).
- **Security hardening (December 2026 OCI standards):**
  - Multi-stage BuildKit Dockerfiles (`# syntax=docker/dockerfile:1.10`) with non-root users
    (`gcr.io/distroless/cc-debian12:nonroot` UID `65532` for `kotev-workpack-api`,
    `nginxinc/nginx-unprivileged:1.27-alpine` UID `101` for `web`).
  - Built-in `kotev-workpack-api --healthcheck` subcommand so distroless containers verify
    `/healthz` without a shell or `curl`.
  - Read-only root filesystems (`read_only: true`), `cap_drop: [ALL]`,
    `no-new-privileges:true`, `tmpfs` scratch mounts, internal bridge network, and `/metrics`
    blocked at the public gateway.
  - Localhost-only host port bindings (`127.0.0.1:8080` and `127.0.0.1:4040`) so external access
    traverses ngrok TLS only.
- **Installability:**
  - Add a Web App Manifest (`manifest.webmanifest`), PNG icons, and a static-shell-only service
    worker (`sw.js`, bypassing `/v1/workpacks/*` and skipped inside Tauri) so browsers offer
    one-click installation over ngrok HTTPS.
  - Add a reproducible Ubuntu 24.04 BuildKit container (`docker/desktop-builder.Dockerfile`) that
    exports installable Linux `.deb` and `.AppImage` desktop packages with bundled PyInstaller
    `kotev-worker`, complementing the existing Windows NSIS/MSI release pipeline in
    [release-build.yml](../../../.github/workflows/release-build.yml).

## Approaches Considered

1. **Unified Nginx gateway + distroless API + Compose `--profile ngrok` + containerized Linux
   desktop builder (Selected):** Preserves Work Pack Ed25519 request signatures, runs on a single
   ngrok endpoint, keeps `/metrics` internal, works on Docker and Podman, and enables both instant
   PWA install and reproducible native `.deb`/`.AppImage` builds.
2. **Two separate ngrok tunnels (UI + API):** Requires a paid ngrok plan with multiple simultaneous
   endpoints and adds CORS complexity. Rejected.
3. **Host-installed binaries without containers:** Requires installing `libwebkit2gtk-4.1-dev`,
   Nginx, and `ngrok` directly on every operator machine and lacks reproducible isolation. Rejected.

## Deliverables

- `services/workpack-api/src/main.rs` (`--healthcheck` mode for distroless containers)
- `.dockerignore`, `docker/workpack-api.Dockerfile`, `docker/web.Dockerfile`,
  `docker/nginx/default.conf`, `docker/desktop-builder.Dockerfile`, `docker/ngrok/ngrok.yml`,
  `docker/config/registry.json`
- `docker-compose.yml`, `.env.example`
- `apps/desktop/public/manifest.webmanifest`, `apps/desktop/public/sw.js`,
  `apps/desktop/public/icons/*`, `apps/desktop/index.html`, `apps/desktop/src/main.tsx`
- `scripts/install-stack.sh`, `scripts/package-desktop-linux.sh`
- `docs/runbooks/docker-and-ngrok.md`
