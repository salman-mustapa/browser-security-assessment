# syntax=docker/dockerfile:1.7

# -----------------------------------------------------------------------------
# Stage 1: Standalone Tailwind CSS Compiler (Zero Node.js)
# -----------------------------------------------------------------------------
FROM debian:bookworm-slim AS css-builder
ARG TARGETARCH=amd64
ARG TAILWIND_VERSION=v3.4.17

RUN apt-get update && apt-get install -y --no-install-recommends curl ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && case "${TARGETARCH}" in \
        amd64) TW_ARCH="x64" ;; \
        arm64) TW_ARCH="arm64" ;; \
        *) echo "Unsupported architecture: ${TARGETARCH}" && exit 1 ;; \
       esac \
    && curl -fsSL "https://github.com/tailwindlabs/tailwindcss/releases/download/${TAILWIND_VERSION}/tailwindcss-linux-${TW_ARCH}" \
       -o /usr/local/bin/tailwindcss \
    && chmod +x /usr/local/bin/tailwindcss

WORKDIR /app
COPY tailwind.config.js ./
COPY templates ./templates
COPY static ./static

RUN tailwindcss -i ./static/css/input.css -o ./static/css/app.css --minify

# -----------------------------------------------------------------------------
# Stage 2: Rust Dependency Cache & Release Builder
# -----------------------------------------------------------------------------
FROM rust:1-slim-bookworm AS rust-builder

RUN apt-get update && apt-get install -y --no-install-recommends \
    pkg-config \
    libsqlite3-dev \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /app

# Keep parallel compile jobs bounded for 8 GB RAM hosts
ENV CARGO_BUILD_JOBS=2
ENV CARGO_NET_RETRY=5

COPY Cargo.toml ./
COPY Cargo.lock* ./

# Pre-build dependencies with minimal stub sources for layer caching
RUN mkdir -p src \
    && echo "pub fn _stub() {}" > src/lib.rs \
    && echo "fn main() {}" > src/main.rs \
    && cargo build --release \
    && rm -rf src

# Copy actual source, templates, and migrations
COPY migrations ./migrations
COPY templates ./templates
COPY src ./src

# Touch source files so Cargo recompiles crate artifacts cleanly
RUN touch src/main.rs src/lib.rs \
    && cargo build --release --locked 2>/dev/null || cargo build --release

# -----------------------------------------------------------------------------
# Stage 3: Test & Lint Stage (for CI / verification via --target tester)
# -----------------------------------------------------------------------------
FROM rust-builder AS tester
COPY tests ./tests
COPY static ./static
COPY --from=css-builder /app/static/css/app.css ./static/css/app.css
RUN cargo test -- --nocapture

# -----------------------------------------------------------------------------
# Stage 4: Minimal Non-Root Runtime Image
# -----------------------------------------------------------------------------
FROM debian:bookworm-slim AS runtime

RUN apt-get update && apt-get install -y --no-install-recommends \
    ca-certificates \
    tzdata \
    libsqlite3-0 \
    && rm -rf /var/lib/apt/lists/* \
    && groupadd --gid 10001 bsap \
    && useradd --uid 10001 --gid 10001 --home-dir /app --shell /usr/sbin/nologin bsap \
    && mkdir -p /app/static /data \
    && chown -R bsap:bsap /app /data \
    && chmod 0750 /data

WORKDIR /app

COPY --from=rust-builder --chown=bsap:bsap /app/target/release/bsap /usr/local/bin/bsap
COPY --chown=bsap:bsap static /app/static
COPY --from=css-builder --chown=bsap:bsap /app/static/css/app.css /app/static/css/app.css

RUN rm -f /app/static/css/input.css \
    && chmod 0555 /usr/local/bin/bsap

USER bsap:bsap

ENV APP_HOST=0.0.0.0 \
    APP_PORT=8080 \
    DATABASE_URL=sqlite:///data/bsap.db \
    STATIC_DIR=/app/static \
    RUST_LOG=bsap=info,tower_http=info

EXPOSE 8080
VOLUME ["/data"]

STOPSIGNAL SIGTERM

HEALTHCHECK --interval=30s --timeout=5s --start-period=10s --retries=3 \
    CMD ["/usr/local/bin/bsap", "--healthcheck"]

ENTRYPOINT ["/usr/local/bin/bsap"]
