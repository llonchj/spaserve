# syntax=docker/dockerfile:1.7

FROM rust:1-alpine AS builder
RUN apk add --no-cache build-base cmake perl ca-certificates
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
# Build dependencies in their own cached layer so source-only changes reuse them.
RUN mkdir src \
    && echo 'fn main() {}' > src/main.rs \
    && cargo build --release --locked \
    && rm -rf src
COPY src ./src
# Touch the entry point so Cargo always rebuilds the real binary instead of
# reusing the dummy binary from the dependency cache layer (source mtimes may
# be older than the cached dummy build).
RUN touch src/main.rs \
    && cargo build --release --locked

FROM scratch
COPY --from=builder /etc/ssl/certs/ca-certificates.crt /etc/ssl/certs/ca-certificates.crt
COPY --from=builder /src/target/release/spaserve /spaserve
USER 65532:65532
EXPOSE 8080 9090
ENV SPASERVE_ROOT=/srv \
    SPASERVE_ADDR=0.0.0.0:8080 \
    SPASERVE_ADMIN_ADDR=0.0.0.0:9090
STOPSIGNAL SIGTERM
ENTRYPOINT ["/spaserve"]
