# Build with the same Rust toolchain used for the Windows client.
FROM rust:1.101-alpine AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY src ./src
RUN cargo fetch --locked && cargo build --release --offline --locked --bin takt-relay
FROM scratch
COPY --from=build /src/target/release/takt-relay /takt-relay
USER 65532:65532
EXPOSE 7443/tcp
ENTRYPOINT ["/takt-relay"]
CMD ["0.0.0.0:7443", "--host-key-file", "/run/takt/host.key"]
