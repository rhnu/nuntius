# syntax=docker/dockerfile:1
FROM rust:1.100.1-bookworm AS chef
ARG CARGO_BUILD_JOBS=2
ENV CARGO_BUILD_JOBS=${CARGO_BUILD_JOBS}
RUN cargo install cargo-chef --version 0.1.78 --locked
WORKDIR /build

FROM chef AS planner
COPY . .
RUN cargo chef prepare --recipe-path recipe.json

FROM chef AS builder
COPY --from=planner /build/recipe.json recipe.json
RUN cargo chef cook --locked --release --recipe-path recipe.json
COPY . .
RUN cargo build --release --locked --bin nuntius

FROM debian:bookworm-slim AS runtime
RUN apt-get update \
    && apt-get install --no-install-recommends -y ca-certificates gosu \
    && rm -rf /var/lib/apt/lists/* \
    && groupadd --gid 10001 nuntius \
    && useradd --uid 10001 --gid nuntius --no-create-home --shell /usr/sbin/nologin nuntius \
    && install -d -m 0700 -o nuntius -g nuntius /app/data
WORKDIR /app
COPY --from=builder /build/target/release/nuntius /usr/local/bin/nuntius
COPY --chmod=0755 docker-entrypoint.sh /usr/local/bin/docker-entrypoint.sh
VOLUME ["/app/data"]
ENTRYPOINT ["/usr/local/bin/docker-entrypoint.sh"]
