# kozak-in: one static, non-root image (design §12). Needs BuildKit (default since Docker 23) for the cache mounts.
# Base images are pinned by digest (tag in the comment); dependabot bumps them.

# --- frontend: TypeScript bundle -> frontend/dist/app.js ---------------------------------------------------------
# node:24-bookworm-slim
FROM node:24-bookworm-slim@sha256:115c0283a4266dd3efe6c0cd3841738842d8fd66fb8b4fd2eebbaee2ff7d27b8 AS frontend
WORKDIR /app/frontend
COPY frontend/package.json frontend/package-lock.json ./
RUN npm ci --no-audit --no-fund
COPY frontend/ ./
RUN npm run build

# --- build: static musl binary with the bundle, assets, content and templates embedded ---------------------------
# rust:1.92-bookworm (channel of rust-toolchain.toml)
FROM rust:1.99-bookworm@sha256:e6f2cff35d0f309acf8433b4f05878ed77092602c5065cc81801177da0bb3a9c AS build
# Use the image's toolchain as is: without this the copied rust-toolchain.toml ("1.92" + rustfmt/clippy) makes
# rustup download another toolchain inside the build.
ENV RUSTUP_TOOLCHAIN=1.92.0
# musl-tools: musl-gcc for the C parts (aws-lc-sys under rustls). The base image digest pins the Debian snapshot.
# hadolint ignore=DL3008
RUN rustup target add x86_64-unknown-linux-musl \
    && apt-get update \
    && apt-get install -y --no-install-recommends musl-tools \
    && rm -rf /var/lib/apt/lists/*
WORKDIR /app
COPY Cargo.toml Cargo.lock rust-toolchain.toml askama.toml build.rs ./
COPY src/ src/
COPY templates/ templates/
COPY content/ content/
COPY assets/ assets/
COPY --from=frontend /app/frontend/dist/ frontend/dist/
# The registry and target dir live in cache mounts (not in the layer), so the binary is copied out in the same step.
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/app/target \
    cargo build --release --locked --target x86_64-unknown-linux-musl \
    && cp target/x86_64-unknown-linux-musl/release/kozak-in /kozak-in

# --- final: distroless static, nonroot ---------------------------------------------------------------------------
# gcr.io/distroless/static-debian12:nonroot
FROM gcr.io/distroless/static-debian12:nonroot@sha256:afa5c872c891853ca7fcf1f12c3edb23f7eeef36189728842dd51042ff57f7ab
ARG VERSION=dev
ARG REVISION=unknown
LABEL org.opencontainers.image.title="kozak-in" \
      org.opencontainers.image.description="Personal website kozak.in" \
      org.opencontainers.image.source="https://github.com/kozaktomas/personal-web" \
      org.opencontainers.image.url="https://kozak.in" \
      org.opencontainers.image.version="${VERSION}" \
      org.opencontainers.image.revision="${REVISION}"
COPY --from=build /kozak-in /kozak-in
USER 65532:65532
ENV APP_ENV=production
EXPOSE 8080 9090
HEALTHCHECK --interval=30s --timeout=3s --start-period=5s --retries=3 CMD ["/kozak-in", "healthcheck"]
ENTRYPOINT ["/kozak-in"]
