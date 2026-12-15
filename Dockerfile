# syntax=docker/dockerfile:1
FROM rust:1.94-bookworm AS build
WORKDIR /source
ENV CARGO_NET_GIT_FETCH_WITH_CLI=true
COPY Cargo.toml Cargo.lock ./
COPY assets ./assets
COPY docs ./docs
COPY migrations ./migrations
COPY src ./src
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/usr/local/cargo/git \
    --mount=type=cache,target=/source/target \
    cargo build --locked --release --jobs 2 && \
    install -Dm755 target/release/shinchoku /out/shinchoku

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/*
COPY --from=build /out/shinchoku /usr/local/bin/shinchoku
USER 65534:65534
ENTRYPOINT ["/usr/local/bin/shinchoku"]
