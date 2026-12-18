# The environment the C comparison tests pass in: Ubuntu 24.04 with a C toolchain, cmake (C tool builds) and
# node (webp-wasm), run as an ordinary user. Tests find the oracle under ~/curiva/libpng-rs, linked to /work.
#
#   docker build -t libpng-rs-test - < test.Dockerfile
#   docker run --rm -v "$PWD":/work -v png-target:/home/tester/target -v png-registry:/home/tester/.cargo/registry \
#     libpng-rs-test sh -c 'cargo xtask fetch-oracle && cargo test --release --workspace'
FROM ubuntu:24.04
RUN apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
        build-essential make cmake pkg-config git curl ca-certificates locales python3 nodejs \
        zlib1g-dev gzip bzip2 xz-utils zip unzip \
    && rm -rf /var/lib/apt/lists/*
RUN useradd -m tester
USER tester
RUN curl -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal --component clippy,rustfmt \
    && mkdir -p /home/tester/target /home/tester/.cargo/registry /home/tester/curiva \
    && ln -s /work /home/tester/curiva/libpng-rs
ENV PATH=/home/tester/.cargo/bin:$PATH CARGO_TARGET_DIR=/home/tester/target
WORKDIR /work
