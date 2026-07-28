FROM rust:1-slim AS build
WORKDIR /build
RUN apt-get update && apt-get install -y --no-install-recommends pkg-config libssl-dev && rm -rf /var/lib/apt/lists/*
COPY Cargo.toml Cargo.lock ./
COPY src ./src
COPY templates ./templates
RUN cargo build --release

FROM debian:bookworm-slim
# `git` is a hard runtime requirement: webring-rs shells out to it to sync
# the members repo (see src/sync.rs) rather than linking libgit2.
RUN apt-get update && apt-get install -y --no-install-recommends git ca-certificates && rm -rf /var/lib/apt/lists/*
WORKDIR /app
COPY --from=build /build/target/release/webring-rs /usr/local/bin/webring-rs
COPY static ./static
VOLUME ["/data"]
EXPOSE 8080
ENTRYPOINT ["/usr/local/bin/webring-rs"]
