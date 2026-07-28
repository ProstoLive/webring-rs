FROM rust:1-slim-bookworm AS build
WORKDIR /build
# rust:1-slim ships no C toolchain; build-essential provides `cc`, needed to
# build aws-lc-sys (a transitive TLS dependency of reqwest), and cmake is
# needed by its build script.
RUN apt-get update && apt-get install -y --no-install-recommends build-essential cmake pkg-config libssl-dev && rm -rf /var/lib/apt/lists/*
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
