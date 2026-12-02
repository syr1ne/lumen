# syntax=docker/dockerfile:1.7
# lumen-server: a static musl binary plus the web client on an empty
# distroless base, built for linux/amd64 and linux/arm64 (release builds use
# native runners, no QEMU). Build context: apps/server, with apps/web as the
# named context "web":
#
#   docker build --build-context web=apps/web -t lumen-server apps/server
#
# Rust compiles on half the CPUs the build gets (rounded up), so building on a
# laptop doesn't run it flat out. For all of them (e.g. a release runner):
#   --build-arg CARGO_BUILD_JOBS=0   (0 = every CPU, or give a number)

ARG RUST_VERSION=1.100.0
FROM rust:${RUST_VERSION}-alpine AS chef
ARG CARGO_BUILD_JOBS=
# Picks the job count for the cargo command it runs.
RUN printf '%s\n' '#!/bin/sh' \
      'n="${CARGO_BUILD_JOBS:-}"' \
      'if [ -z "$n" ]; then n=$(( ($(nproc) + 1) / 2 )); fi' \
      'if [ "$n" = 0 ]; then n=$(nproc); fi' \
      'export CARGO_BUILD_JOBS="$n"' \
      'echo "cargo: $n of $(nproc) CPUs" >&2' \
      'exec "$@"' > /usr/local/bin/half-cpus && chmod +x /usr/local/bin/half-cpus
# musl-dev: static libc; perl, make, cmake: building aws-lc (TLS).
RUN apk add --no-cache musl-dev perl make cmake \
 && half-cpus cargo install cargo-chef --locked --version 0.1.78
WORKDIR /src

FROM chef AS planner
COPY . .
RUN cargo chef prepare --recipe-path recipe.json

FROM chef AS builder
ARG CARGO_BUILD_JOBS=
COPY --from=planner /src/recipe.json recipe.json
RUN half-cpus cargo chef cook --release --locked --recipe-path recipe.json -p lumen-server
COPY . .
RUN half-cpus cargo build --release --locked -p lumen-server \
 && cp target/release/lumen-server /lumen-server \
 && mkdir /lumen-data

# ── The web client (TypeScript; static files) ────────────────────────────────
FROM node:24-alpine AS webui
RUN corepack enable
WORKDIR /web
COPY --from=web package.json pnpm-lock.yaml ./
RUN pnpm install --frozen-lockfile
COPY --from=web . .
RUN pnpm build

# Empty base: CA certificates, tzdata, /etc/passwd, non-root user (uid 65532).
# No libc, no shell.
FROM gcr.io/distroless/static-debian12:nonroot
COPY --from=builder /lumen-server /usr/local/bin/lumen-server
COPY --from=webui /web/dist /web
# The data directory (the image cache), writable by the server's user. A
# volume mounted here starts out with that owner.
COPY --from=builder --chown=65532:65532 /lumen-data /var/lib/lumen
ENV LUMEN_LISTEN=0.0.0.0:8080 \
    LUMEN_WEB_DIR=/web \
    LUMEN_DATA_DIR=/var/lib/lumen \
    RUST_LOG=info,sqlx=warn
EXPOSE 8080
HEALTHCHECK --interval=30s --timeout=5s --start-period=20s --retries=3 \
  CMD ["/usr/local/bin/lumen-server", "healthcheck"]
ENTRYPOINT ["/usr/local/bin/lumen-server"]
CMD ["serve"]
