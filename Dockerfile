FROM rust:slim-bookworm AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock build.rs ./
COPY core/ core/
COPY src/ src/
RUN cargo build --locked --release --bin mymedia-translation

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/*
COPY LICENSE docs/NOTICE /usr/share/doc/mymedia-translation/
COPY --from=build /src/target/release/mymedia-translation /usr/local/bin/
ARG VERSION
ARG REVISION
LABEL org.opencontainers.image.version="$VERSION" \
      org.opencontainers.image.revision="$REVISION" \
      org.opencontainers.image.source="https://github.com/guangl/mymedia-translation" \
      org.opencontainers.image.documentation="https://guangl.github.io/mymedia-translation/" \
      org.opencontainers.image.licenses="Apache-2.0"
ENV MYMEDIA_BIND=0.0.0.0:8788
EXPOSE 8788
USER 65532:65532
ENTRYPOINT ["/usr/local/bin/mymedia-translation"]
