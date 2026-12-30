# Unprivileged Ubuntu 24.04 GitHub Actions self-hosted runner for ReachinStockings.
# Target host: Docker Desktop on WSL2 (24 vCPU / 20 GB RAM allocated).
#
# Security posture:
# - Non-root `runner` user (no sudo by default, no Docker socket mount).
# - Blender 5.3 is NOT baked into this image; it continues to be installed via
#   the verified archive carrier flow (ci/blender/README.md) with an optional
#   local cache volume (/cache/blender-carrier) so GPL/provenance checks stay intact.

FROM ubuntu:24.04

ARG DEBIAN_FRONTEND=noninteractive
ARG RUNNER_VERSION=2.323.0
ARG RUNNER_ARCH=x64
ARG RUNNER_UID=1001
ARG RUNNER_GID=1001
ARG GLTF_VALIDATOR_VERSION=2.0.0-dev.3.10

ENV LANG=C.UTF-8 \
    LC_ALL=C.UTF-8 \
    TZ=UTC \
    CARGO_HOME=/cache/cargo-home \
    RUSTUP_HOME=/opt/rustup \
    CARGO_TARGET_DIR=/cache/target-linux \
    CARGO_BUILD_JOBS=20 \
    CARGO_INCREMENTAL=1 \
    REACHIN_QA_VENV=/opt/reachin-qa-venv \
    REACHIN_BLENDER_CARRIER_CACHE_DIR=/cache/blender-carrier \
    PATH="/opt/reachin-qa-venv/bin:/opt/rustup/toolchains/stable-x86_64-unknown-linux-gnu/bin:/cache/cargo-home/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin"

# System build toolchain, mold linker, Python, Node/npm, and headless Blender runtime libs
RUN apt-get update && apt-get install -y --no-install-recommends \
        build-essential \
        ca-certificates \
        clang \
        curl \
        git \
        jq \
        libegl1 \
        libgl1 \
        libice6 \
        libsm6 \
        libssl-dev \
        libx11-dev \
        libxfixes-dev \
        libxi-dev \
        libxkbcommon-dev \
        libxrender-dev \
        libxxf86vm-dev \
        mold \
        nodejs \
        npm \
        pkg-config \
        python3 \
        python3-pip \
        python3-venv \
        tar \
        unzip \
        xz-utils \
        zstd \
    && rm -rf /var/lib/apt/lists/*

# Pre-install pinned gltf-validator for GLB delivery checks
RUN npm install --global --ignore-scripts --no-audit --no-fund \
        "gltf-validator@${GLTF_VALIDATOR_VERSION}"

# Create unprivileged runner user and persistent cache mountpoints
RUN groupadd --gid "${RUNNER_GID}" runner \
    && useradd --create-home --uid "${RUNNER_UID}" --gid "${RUNNER_GID}" --shell /bin/bash runner \
    && mkdir -p /actions-runner /work /opt/rustup /cache/cargo-home /cache/target-linux /cache/blender-carrier "${REACHIN_QA_VENV}" \
    && chown -R runner:runner /actions-runner /work /opt/rustup /cache "${REACHIN_QA_VENV}"

# Pre-install Python QA virtualenv matching cpu-asset-checks.yml
RUN python3 -m venv "${REACHIN_QA_VENV}" \
    && "${REACHIN_QA_VENV}/bin/pip" install --no-cache-dir --upgrade pip \
    && "${REACHIN_QA_VENV}/bin/pip" install --no-cache-dir \
        'numpy==2.3.5' \
        'OpenEXR==3.5.5' \
        'jsonschema>=4.20,<5' \
        'Pillow>=10,<13' \
    && chown -R runner:runner "${REACHIN_QA_VENV}"

# Download GitHub Actions runner binary (official release archive)
WORKDIR /actions-runner
RUN curl -fsSL -o actions-runner.tar.gz \
        "https://github.com/actions/runner/releases/download/v${RUNNER_VERSION}/actions-runner-linux-${RUNNER_ARCH}-${RUNNER_VERSION}.tar.gz" \
    && tar -xzf actions-runner.tar.gz \
    && rm -f actions-runner.tar.gz \
    && ./bin/installdependencies.sh \
    && rm -rf /var/lib/apt/lists/* \
    && chown -R runner:runner /actions-runner

# Install Rust stable (minimal profile) as the unprivileged runner user
USER runner
RUN curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs \
        | sh -s -- -y --no-modify-path --profile minimal --default-toolchain stable \
    && rustc --version \
    && cargo --version \
    && mold --version

# Use mold linker for fast Linux Rust builds
ENV RUSTFLAGS="-C link-arg=-fuse-ld=mold"

# Entrypoint: expects RUNNER_URL + RUNNER_TOKEN on first start (or pre-configured volume).
# Starts gracefully with a clear message if not yet registered.
COPY --chown=runner:runner <<'EOF' /actions-runner/entrypoint.sh
#!/usr/bin/env bash
set -euo pipefail

cd /actions-runner
if [[ ! -f .runner ]]; then
  if [[ -z "${RUNNER_URL:-}" || -z "${RUNNER_TOKEN:-}" ]]; then
    echo "Runner is not registered yet."
    echo "Provide RUNNER_URL and RUNNER_TOKEN in your local .env (never commit tokens)."
    exit 1
  fi
  ./config.sh \
    --unattended \
    --replace \
    --url "${RUNNER_URL}" \
    --token "${RUNNER_TOKEN}" \
    --name "${RUNNER_NAME:-linux-7945hx-docker}" \
    --labels "${RUNNER_LABELS:-self-hosted,linux,x64,local-7945hx}" \
    --work /work
fi

exec ./run.sh
EOF
RUN chmod +x /actions-runner/entrypoint.sh

ENTRYPOINT ["/actions-runner/entrypoint.sh"]
