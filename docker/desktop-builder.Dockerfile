# syntax=docker/dockerfile:1.10

FROM docker.io/library/ubuntu:24.04 AS builder

ARG RUST_VERSION=1.101.0
ARG NODE_MAJOR=24
ARG PNPM_VERSION=11.20.0
ARG UV_VERSION=0.13.4
ARG TAURI_CLI_VERSION=2.13.1
ARG LINUX_BUNDLES=deb
ARG WORKER_EXTRAS=0
ARG TAURI_UPDATER_PUBKEY=""
ARG TAURI_UPDATER_ENDPOINT=""
ARG KOTEV_LICENCE_VENDOR_PUBKEY=""

ENV DEBIAN_FRONTEND=noninteractive \
    CARGO_HOME=/root/.cargo \
    RUSTUP_HOME=/root/.rustup \
    PATH="/root/.cargo/bin:/root/.local/bin:${PATH}"

RUN --mount=type=cache,target=/var/cache/apt,sharing=locked \
    --mount=type=cache,target=/var/lib/apt,sharing=locked \
    apt-get update && \
    apt-get install -y --no-install-recommends \
      build-essential \
      ca-certificates \
      curl \
      file \
      libayatana-appindicator3-dev \
      libdbus-1-dev \
      libgtk-3-dev \
      librsvg2-dev \
      libssl-dev \
      libwebkit2gtk-4.1-dev \
      patchelf \
      perl \
      pkg-config \
      python3 \
      squashfs-tools \
      xdg-utils && \
    rm -rf /var/lib/apt/lists/*

RUN curl -fsSL https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain "${RUST_VERSION}"

RUN curl -fsSL "https://deb.nodesource.com/setup_${NODE_MAJOR}.x" | bash - && \
    apt-get install -y --no-install-recommends nodejs && \
    rm -rf /var/lib/apt/lists/* && \
    corepack enable && \
    corepack prepare "pnpm@${PNPM_VERSION}" --activate && \
    curl -fsSL "https://astral.sh/uv/${UV_VERSION}/install.sh" | sh

RUN --mount=type=cache,target=/root/.cargo/registry,sharing=locked \
    --mount=type=cache,target=/root/.cargo/git,sharing=locked \
    cargo install tauri-cli --version "=${TAURI_CLI_VERSION}" --locked

WORKDIR /src

COPY package.json pnpm-lock.yaml pnpm-workspace.yaml Cargo.toml Cargo.lock rust-toolchain.toml clippy.toml ./
COPY crates ./crates
COPY services ./services
COPY eval ./eval
COPY worker ./worker
COPY apps/desktop ./apps/desktop
COPY governance/ai_risk_manifest.yaml ./governance/ai_risk_manifest.yaml
COPY scripts/bundle-config.mjs scripts/third-party-notices.mjs ./scripts/
COPY scripts/licence-texts ./scripts/licence-texts

RUN --mount=type=cache,target=/root/.cache/uv \
    if [ "${WORKER_EXTRAS}" = "1" ]; then \
      uv run --directory worker --frozen --no-dev --all-extras --group packaging python fetch_models.py && \
      uv run --directory worker --frozen --no-dev --all-extras --group packaging \
        pyinstaller --clean --noconfirm kotev-worker.spec; \
    else \
      uv run --directory worker --frozen --no-dev --group packaging \
        pyinstaller --clean --noconfirm kotev-worker.spec; \
    fi && \
    rm -rf apps/desktop/src-tauri/resources/kotev-worker && \
    mkdir -p apps/desktop/src-tauri/resources && \
    cp -r worker/dist/kotev-worker apps/desktop/src-tauri/resources/kotev-worker && \
    uv run --directory worker --frozen --no-dev --no-sync python list_licences.py > /tmp/worker-licences.json

RUN --mount=type=cache,target=/root/.local/share/pnpm/store \
    pnpm install --frozen-lockfile

RUN --mount=type=cache,target=/root/.cargo/registry,sharing=locked \
    --mount=type=cache,target=/root/.cargo/git,sharing=locked \
    --mount=type=cache,target=/src/target,sharing=locked \
    node scripts/third-party-notices.mjs /tmp/worker-licences.json apps/desktop/src-tauri/resources/THIRD-PARTY-NOTICES.txt && \
    node scripts/bundle-config.mjs > /tmp/linux-bundle.json && \
    rm -rf /src/target/release/bundle && \
    (cd apps/desktop/src-tauri && cargo tauri build --features shell --bundles "${LINUX_BUNDLES}" --config /tmp/linux-bundle.json) && \
    rm -rf /out && mkdir -p /out && \
    find /src/target/release/bundle \( -name '*.deb' -o -name '*.AppImage' \) -exec cp {} /out/ \; && \
    (cd /out && sha256sum * > SHA256SUMS.txt)

FROM scratch AS export
COPY --from=builder /out/ /
