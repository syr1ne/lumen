# syntax=docker/dockerfile:1.7
# Multi-stage, multi-arch (linux/amd64, linux/arm64) build of lumen-server.
# Produces a fully static musl binary plus the WASM UI on an empty distroless base,
# with dependencies cached by cargo-chef so code changes rebuild quickly.

ARG RUST_VERSION=1.95
FROM rust:${RUST_VERSION}-alpine AS chef
# musl-dev: static libc; perl/make/cmake: building aws-lc (TLS) and bundled SQLite.
RUN apk add --no-cache musl-dev perl make cmake \
 && cargo install cargo-chef --locked --version 0.1.78
WORKDIR /src

FROM chef AS planner
COPY . .
RUN cargo chef prepare --recipe-path recipe.json

FROM chef AS builder
COPY --from=planner /src/recipe.json recipe.json
RUN cargo chef cook --release --locked --recipe-path recipe.json -p lumen-server
COPY . .
RUN cargo build --release --locked -p lumen-server \
 && mkdir -p /out/data \
 && cp target/release/lumen-server /out/

# ── Web UI (Leptos → WASM via trunk; Tailwind via npm) ──────────────────────
# Debian trixie: trunk's prebuilt wasm-bindgen needs glibc >= 2.38.
FROM node:22-trixie-slim AS web
COPY --from=rust:1.95-trixie /usr/local/cargo /usr/local/cargo
COPY --from=rust:1.95-trixie /usr/local/rustup /usr/local/rustup
ENV RUSTUP_HOME=/usr/local/rustup CARGO_HOME=/usr/local/cargo PATH=/usr/local/cargo/bin:$PATH
RUN apt-get update && apt-get install -y --no-install-recommends gcc libc6-dev ca-certificates \
 && rm -rf /var/lib/apt/lists/* \
 && rustup target add wasm32-unknown-unknown \
 && cargo install trunk --locked --version 0.21.14
WORKDIR /src
COPY crates/web/package.json crates/web/package-lock.json crates/web/
RUN cd crates/web && npm ci --no-audit --no-fund
COPY . .
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cd crates/web && trunk build --release

# Empty base: CA certificates, tzdata, /etc/passwd, non-root user (uid 65532). No libc, no shell.
FROM gcr.io/distroless/static-debian12:nonroot
COPY --from=builder --chown=nonroot:nonroot /out/data /data
COPY --from=builder /out/lumen-server /usr/local/bin/lumen-server
COPY --from=web /src/crates/web/dist /web
ENV APP_BIND=0.0.0.0 \
    APP_PORT=8420 \
    DATA_DIR=/data \
    WEB_DIR=/web \
    RUST_LOG=info,sqlx=warn
VOLUME ["/data"]
EXPOSE 8420
HEALTHCHECK --interval=30s --timeout=5s --start-period=10s --retries=3 \
  CMD ["/usr/local/bin/lumen-server", "--healthcheck"]
ENTRYPOINT ["/usr/local/bin/lumen-server"]
