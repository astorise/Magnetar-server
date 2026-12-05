FROM rust:1.100-slim-bookworm AS builder
RUN apt-get update && apt-get install -y --no-install-recommends git ca-certificates pkg-config && rm -rf /var/lib/apt/lists/*
WORKDIR /app
COPY . .
RUN cargo build --locked --release

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates && rm -rf /var/lib/apt/lists/*
COPY --from=builder /app/target/release/magnetar-server /usr/local/bin/magnetar-server
ENV MAGNETAR_HOST=0.0.0.0
ENV MAGNETAR_PORT=11434
EXPOSE 11434
ENTRYPOINT ["magnetar-server"]
