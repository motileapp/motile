# The gateway (apps/gateway), the ghcr.io/motileapp/motile-gateway image. Build from the repository
# root: docker build -f apps/gateway/Dockerfile .

# ---------- rust toolchain ----------
# Pinned so a new Rust release doesn't throw away the cached dependency layers.
FROM rust:1.98-bookworm AS chef
RUN curl -L --proto '=https' --tlsv1.2 -sSf https://raw.githubusercontent.com/cargo-bins/cargo-binstall/main/install-from-binstall-release.sh | bash \
    && cargo binstall -y cargo-chef@0.1.78
WORKDIR /app

FROM chef AS planner
COPY . .
RUN cargo chef prepare --recipe-path recipe.json

# ---------- motile-gateway ----------
# Only motile-gateway and its dependencies are compiled; the other workspace members are just resolved.
FROM chef AS gateway
COPY --from=planner /app/recipe.json recipe.json
RUN cargo chef cook --release -p motile-gateway --recipe-path recipe.json
COPY . .
# The version scripts/release-version.sh gives a release: the first two numbers in Cargo.toml and
# the commit count as the third. CI runs that script before building and passes no UNBIND_GIT_SHA.
# Unbind builds from a clone of the one commit, which it names in UNBIND_GIT_SHA, so the count
# comes from GitHub: the last page of the commits up to it, one per page.
ARG UNBIND_GIT_SHA
RUN if [ -n "$UNBIND_GIT_SHA" ]; then \
        count="$(curl -fsSI "https://api.github.com/repos/motileapp/motile/commits?sha=$UNBIND_GIT_SHA&per_page=1" \
            | sed -n 's/.*[?&]page=\([0-9]*\)>; rel="last".*/\1/p')" \
        && [ -n "$count" ] \
        && base="$(sed -n 's/^version = "\([0-9]*\.[0-9]*\)\..*"/\1/p' Cargo.toml | head -1)" \
        && sed -i "s/^version = \".*\"/version = \"$base.$count\"/" Cargo.toml \
        && echo "version $base.$count"; \
    fi
RUN cargo build --release -p motile-gateway \
    && mkdir /out && mv target/release/motile-gateway /out/ \
    && rm -rf target

# ---------- runtime ----------
FROM debian:bookworm-slim
LABEL org.opencontainers.image.source=https://github.com/motileapp/motile
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/*
COPY --from=gateway /out/motile-gateway /usr/local/bin/motile-gateway
ENV DATA_DIR=/data RUST_LOG=info
VOLUME /data
CMD ["motile-gateway"]
