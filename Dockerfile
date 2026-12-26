# kozak-in: one static, non-root image (design §12). Needs BuildKit (default since Docker 23) for the cache mounts.
# Base images are pinned by digest (tag in the comment); dependabot bumps them.

# --- frontend: TypeScript bundle -> frontend/dist/app.js ---------------------------------------------------------
# node:26-bookworm-slim
FROM node:26-bookworm-slim@sha256:91800df00693b328158b9ed5ed77eb28d63afdba500fed37789eed57dc17e214 AS frontend
WORKDIR /app/frontend
COPY frontend/package.json frontend/package-lock.json ./
RUN npm ci --no-audit --no-fund
COPY frontend/ ./
RUN npm run build

# --- build: static musl binary with the bundle, assets, content and templates embedded ---------------------------
# rust:1.100-bookworm (channel of rust-toolchain.toml)
FROM rust:1.100-bookworm@sha256:ee8a3230f0354f37138a93947f3e75893448215e160623e125340aa2da114b1d AS build
# Use the image's toolchain as is: without this the copied rust-toolchain.toml ("1.100" + rustfmt/clippy) makes
# rustup download another toolchain inside the build.
ENV RUSTUP_TOOLCHAIN=1.100.1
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
# gcr.io/distroless/static-debian13:nonroot
FROM gcr.io/distroless/static-debian13:nonroot@sha256:8ce6dd87e9823c5b48dcfb2c8604714ccb351ce59607327bcc4957448da279b5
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
