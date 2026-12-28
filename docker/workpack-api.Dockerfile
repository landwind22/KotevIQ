# syntax=docker/dockerfile:1.10

FROM docker.io/library/rust:1.100.1-slim-bookworm AS builder

RUN --mount=type=cache,target=/var/cache/apt,sharing=locked \
    --mount=type=cache,target=/var/lib/apt,sharing=locked \
    apt-get update && \
    apt-get install -y --no-install-recommends \
      build-essential \
      pkg-config \
      perl \
      ca-certificates && \
    rm -rf /var/lib/apt/lists/*

WORKDIR /src

# A layer of its own, so that a change in the code does not download the toolchain again.
COPY rust-toolchain.toml ./
RUN rustup toolchain install

COPY Cargo.toml Cargo.lock clippy.toml ./
COPY crates ./crates
COPY services/workpack-api ./services/workpack-api
COPY eval ./eval
COPY apps/desktop/src-tauri ./apps/desktop/src-tauri

RUN --mount=type=cache,target=/usr/local/cargo/registry,sharing=locked \
    --mount=type=cache,target=/usr/local/cargo/git,sharing=locked \
    --mount=type=cache,target=/src/target,sharing=locked \
    cargo build --release --locked -p kotev-workpack-api --bin kotev-workpack-api && \
    cp /src/target/release/kotev-workpack-api /usr/local/bin/kotev-workpack-api

RUN install -d -m 0750 -o 65532 -g 65532 /staging/data /staging/config
COPY --chown=65532:65532 docker/config/registry.json /staging/config/registry.json

FROM gcr.io/distroless/cc-debian12:nonroot AS runtime

ARG VCS_REF=dev
ARG BUILD_DATE=unknown

LABEL org.opencontainers.image.title="KotevIQ Hosted Work Pack API" \
      org.opencontainers.image.description="Ciphertext-only hosted Work Pack sync API (FR-103, ADR-0056)." \
      org.opencontainers.image.source="https://github.com/landwind22/KotevIQ" \
      org.opencontainers.image.revision="${VCS_REF}" \
      org.opencontainers.image.created="${BUILD_DATE}"

COPY --from=builder /usr/local/bin/kotev-workpack-api /usr/local/bin/kotev-workpack-api
COPY --from=builder --chown=65532:65532 /staging/data /data
COPY --from=builder --chown=65532:65532 /staging/config /config

ENV KOTEV_LISTEN="0.0.0.0:8080" \
    KOTEV_DATA_DIR="/data" \
    KOTEV_REGISTRY="/config/registry.json" \
    KOTEV_STORE="fs" \
    RUST_LOG="info"

EXPOSE 8080
VOLUME ["/data"]

USER 65532:65532

HEALTHCHECK --interval=20s --timeout=3s --start-period=5s --retries=3 \
  CMD ["/usr/local/bin/kotev-workpack-api", "--healthcheck"]

ENTRYPOINT ["/usr/local/bin/kotev-workpack-api"]
