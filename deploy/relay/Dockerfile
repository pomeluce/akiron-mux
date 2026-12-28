FROM rust:1.86-slim AS builder
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates/akmux-protocol ./crates/akmux-protocol
COPY crates/akmux-relay ./crates/akmux-relay
RUN sed -i '/akmux-config/d; /akmux-cef-host/d; /akmux-daemon/d; /akmux-desktop/d' Cargo.toml && \
    cargo build --release -p akmux-relay --no-default-features

FROM debian:bookworm-slim
RUN useradd -r -s /usr/sbin/nologin akmux
COPY --from=builder /src/target/release/akmux-relay /usr/local/bin/akmux-relay
USER akmux
EXPOSE 48292
ENTRYPOINT ["/usr/local/bin/akmux-relay", "--bind", "0.0.0.0:48292"]
