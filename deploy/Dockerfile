FROM rust:1-bookworm AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates crates
RUN cargo build --release -p raidgate-server

FROM debian:bookworm-slim
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/*
COPY --from=build /src/target/release/raidgate-server /usr/local/bin/raidgate-server
COPY web /app/web
ENV RAIDGATE_WEB=/app/web
ENV RAIDGATE_BIND=0.0.0.0
ENV RAIDGATE_PORT=8791
EXPOSE 8791
USER nobody
CMD ["raidgate-server"]
