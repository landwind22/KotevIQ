# syntax=docker/dockerfile:1.10

FROM docker.io/library/node:24-bookworm-slim AS builder

ARG PNPM_VERSION=11.20.0

RUN corepack enable && corepack prepare "pnpm@${PNPM_VERSION}" --activate

WORKDIR /src

COPY package.json pnpm-lock.yaml pnpm-workspace.yaml ./
COPY apps/desktop/package.json ./apps/desktop/package.json

RUN --mount=type=cache,target=/root/.local/share/pnpm/store \
    pnpm install --frozen-lockfile --filter @kotev/desktop...

COPY apps/desktop ./apps/desktop

RUN pnpm --dir apps/desktop run build:sample

# Nginx sends these copies to browsers that accept gzip, and the plain files to all others.
RUN find apps/desktop/dist/assets -type f \( -name '*.js' -o -name '*.css' \) -exec gzip -9 -k -n {} +

# The official image: its security fixes arrive weeks before those of the unprivileged variant (ADR-0090).
FROM docker.io/library/nginx:1.30-alpine AS runtime

ARG VCS_REF=dev
ARG BUILD_DATE=unknown

LABEL org.opencontainers.image.title="KotevIQ Web Gateway & PWA" \
      org.opencontainers.image.description="Unprivileged Nginx reverse proxy and installable KotevIQ PWA frontend." \
      org.opencontainers.image.source="https://github.com/landwind22/KotevIQ" \
      org.opencontainers.image.revision="${VCS_REF}" \
      org.opencontainers.image.created="${BUILD_DATE}"

COPY docker/nginx/nginx.conf /etc/nginx/nginx.conf
COPY --chown=101:101 docker/nginx/default.conf /etc/nginx/conf.d/default.conf
COPY --chown=101:101 docker/nginx/security-headers.conf /etc/nginx/snippets/security-headers.conf
COPY --from=builder --chown=101:101 /src/apps/desktop/dist /usr/share/nginx/html

EXPOSE 8080

USER 101:101

HEALTHCHECK --interval=20s --timeout=3s --start-period=5s --retries=3 \
  CMD ["wget", "-qO-", "http://127.0.0.1:8080/healthz"]

ENTRYPOINT ["nginx", "-g", "daemon off;"]
CMD []
