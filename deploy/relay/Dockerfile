FROM rust:1.88-slim AS builder
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates/akmux-protocol ./crates/akmux-protocol
COPY crates/akmux-relay ./crates/akmux-relay
COPY crates/akmux-config/Cargo.toml ./crates/akmux-config/Cargo.toml
COPY crates/akmux-cef-host/Cargo.toml ./crates/akmux-cef-host/Cargo.toml
COPY crates/akmux-daemon/Cargo.toml ./crates/akmux-daemon/Cargo.toml
COPY crates/akmux-desktop/Cargo.toml ./crates/akmux-desktop/Cargo.toml
RUN mkdir -p crates/akmux-config/src crates/akmux-cef-host/src crates/akmux-daemon/src crates/akmux-desktop/src && \
    touch crates/akmux-config/src/lib.rs crates/akmux-daemon/src/lib.rs crates/akmux-desktop/src/lib.rs && \
    printf 'fn main() {}\n' > crates/akmux-cef-host/src/main.rs && \
    printf 'fn main() {}\n' > crates/akmux-daemon/src/main.rs && \
    printf 'fn main() {}\n' > crates/akmux-desktop/src/main.rs && \
    cargo build --release --locked -p akmux-relay --no-default-features

FROM debian:bookworm-slim
RUN useradd -r -s /usr/sbin/nologin akmux
COPY --from=builder /src/target/release/akmux-relay /usr/local/bin/akmux-relay
USER akmux
EXPOSE 48292
ENTRYPOINT ["/usr/local/bin/akmux-relay", "--bind", "0.0.0.0:48292"]
