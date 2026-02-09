FROM rust:1.85-bookworm AS builder

RUN apt-get update && apt-get install -y --no-install-recommends \
    clang \
    libclang-dev \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /build

# Copy manifests first for better layer caching
COPY Cargo.toml Cargo.lock ./

# Create a dummy src to build dependencies
RUN mkdir src && \
    echo 'pub fn dummy() {}' > src/lib.rs && \
    cargo build --release --lib 2>/dev/null || true && \
    rm -rf src

# Copy real source and build
COPY src/ src/
RUN cargo build --release --lib && \
    cp target/release/libadmission_controller.so /build/libadmission_controller.so

FROM envoyproxy/envoy:v1.37.0

ENV ENVOY_DYNAMIC_MODULES_SEARCH_PATH=/usr/local/lib/envoy-modules

RUN mkdir -p /usr/local/lib/envoy-modules

COPY --from=builder /build/libadmission_controller.so \
     /usr/local/lib/envoy-modules/libadmission_controller.so
