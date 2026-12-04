# Build context must be the repository root (granit-server depends on the
# granit-api path crate): docker build -f backend/Dockerfile .
FROM rust:1-slim AS builder
WORKDIR /src
# ring / aws-lc-rs and the bundled SQLite need a C toolchain, cmake, and perl
# to build.
RUN apt-get update \
    && apt-get install -y --no-install-recommends build-essential cmake perl pkg-config \
    && rm -rf /var/lib/apt/lists/*
COPY . .
# Compile-time checked queries use the committed .sqlx data, no database needed.
ENV SQLX_OFFLINE=true
RUN cargo build --release -p granit-server

FROM debian:trixie-slim
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/*
# The server runs unprivileged and keeps its state in /data (DATA_DIR), which
# a volume is mounted over; a fresh named volume takes this owner.
RUN useradd --system --user-group --uid 10001 --home-dir /data --no-create-home granit \
    && mkdir /data \
    && chown granit:granit /data
COPY --from=builder /src/target/release/granit-server /usr/local/bin/granit-server
USER granit
VOLUME /data
ENTRYPOINT ["granit-server"]
CMD ["serve"]
