FROM rust:1.99-slim AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates crates
# Yalnız doğrulayıcı derlenir; `xborsa-retro` bağımlılıkları (candle) indirilmez.
RUN cargo build --release --locked -p xborsa-cli

FROM debian:stable-slim
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates openssl \
    && rm -rf /var/lib/apt/lists/*
COPY --from=build /src/target/release/xborsa /usr/local/bin/xborsa
USER 65534:65534
WORKDIR /repo
ENTRYPOINT ["xborsa"]
CMD ["verify", "--online", "--source"]
