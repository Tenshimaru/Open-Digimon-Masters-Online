# syntax=docker/dockerfile:1.7
#
# One image carries all three ODMO services; docker-compose.yml picks which
# binary each container runs.
#
# The build MUST happen in /app: odmo-persistence resolves its server-owned
# catalogs (data/server-assets/*.json) relative to CARGO_MANIFEST_DIR at
# compile time, so the runtime image has to keep the same /app layout.

ARG RUST_VERSION=1

FROM rust:${RUST_VERSION}-bookworm AS builder
WORKDIR /app

RUN apt-get update \
    && apt-get install -y --no-install-recommends pkg-config libssl-dev \
    && rm -rf /var/lib/apt/lists/*

# sqlx query! macros are checked against the committed .sqlx metadata
# instead of a live database.
ENV SQLX_OFFLINE=true

COPY . .

RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/usr/local/cargo/git \
    --mount=type=cache,target=/app/target \
    cargo build --release --locked \
        -p odmo-account-service \
        -p odmo-character-service \
        -p odmo-game-service \
    && mkdir -p /out \
    && cp target/release/odmo-account-service \
          target/release/odmo-character-service \
          target/release/odmo-game-service /out/

FROM debian:bookworm-slim AS runtime

RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates libssl3 \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --create-home --home-dir /home/odmo odmo

WORKDIR /app

COPY --from=builder /out/ /usr/local/bin/
COPY data/ /app/data/

# workspace_root() falls back to <manifest dir>/../.. when canonicalize fails;
# keep the manifest directory present so that path still resolves to /app.
RUN mkdir -p /app/crates/odmo-persistence /var/lib/odmo/portal /var/lib/odmo/data \
    && chown -R odmo:odmo /var/lib/odmo

USER odmo

ENV RUST_LOG=info,sqlx::query=warn,sqlx::postgres::notice=warn \
    ODMO_PORTAL_STATE_DIR=/var/lib/odmo/portal \
    ODMO_ACCOUNT_BIND=0.0.0.0:7029 \
    ODMO_CHARACTER_BIND=0.0.0.0:7050 \
    ODMO_GAME_BIND=0.0.0.0:7607

EXPOSE 7029 7050 7607

# The services shut down cleanly (drain connections, flush telemetry) on
# Ctrl+C; Docker's default SIGTERM would be ignored and end in a SIGKILL.
STOPSIGNAL SIGINT

CMD ["odmo-account-service"]
