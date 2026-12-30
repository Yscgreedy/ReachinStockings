# Generic unprivileged Ubuntu 24.04 GitHub Actions self-hosted runner image.
# Zero repo-specific packages, usernames, or hardware constants.
#
# Optional build args:
#   INSTALL_RUST=1   Install Rust stable (minimal) + mold linker (default: 1)
#   RUNNER_VERSION   GitHub Actions runner version (default: 2.339.1)
#   RUNNER_SHA256    Expected SHA-256 for the runner tarball (set "" to skip when overriding version)
#   RUNNER_UID/GID   Non-root runner UID/GID (default: 1001)

FROM ubuntu:24.04

ARG DEBIAN_FRONTEND=noninteractive
ARG RUNNER_VERSION=2.339.1
ARG RUNNER_SHA256=54f810059f43463d2caf9d57fec2fc04fab8f57fd207c6d77be57ff7f07ba11f
ARG RUNNER_ARCH=x64
ARG RUNNER_UID=1001
ARG RUNNER_GID=1001
ARG INSTALL_RUST=1
ARG CARGO_FORK=""
ARG HUACNLEE_CARGO_VERSION=0.103.0-6
ARG HUACNLEE_CARGO_SHA256=f372e8a1bc0b8d2839c3c3f43684de81d153ee3c33952767cb12abe127fe06ec
ARG APT_MIRROR=""
ARG RUSTUP_DIST_SERVER=""
ARG RUSTUP_UPDATE_ROOT=""

ENV LANG=C.UTF-8 \
    LC_ALL=C.UTF-8 \
    TZ=UTC \
    CARGO_HOME=/cache/cargo-home \
    RUSTUP_HOME=/opt/rustup \
    CARGO_INCREMENTAL=1 \
    PATH="/opt/cargo-fork/bin:/opt/rustup/toolchains/stable-x86_64-unknown-linux-gnu/bin:/cache/cargo-home/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin"

# Base toolchain, Python, curl, git, zstd, mold (generic CI essentials)
RUN if [ -n "${APT_MIRROR}" ]; then \
        for f in /etc/apt/sources.list.d/ubuntu.sources /etc/apt/sources.list; do \
            if [ -f "$f" ]; then \
                sed -i -E "s#https?://(archive|security)\.ubuntu\.com/ubuntu#http://${APT_MIRROR}/ubuntu#g" "$f"; \
            fi; \
        done; \
    fi \
    && apt-get -o Acquire::Retries=3 -o Acquire::http::Timeout=30 update \
    && apt-get -o Acquire::Retries=3 -o Acquire::http::Timeout=30 install -y --no-install-recommends \
        build-essential \
        ca-certificates \
        clang \
        curl \
        git \
        jq \
        mold \
        pkg-config \
        python3 \
        python3-pip \
        python3-venv \
        tar \
        unzip \
        xz-utils \
        zstd \
    && rm -rf /var/lib/apt/lists/*

# Create unprivileged runner user and persistent cache mountpoints
RUN groupadd --gid "${RUNNER_GID}" runner \
    && useradd --create-home --uid "${RUNNER_UID}" --gid "${RUNNER_GID}" --shell /bin/bash runner \
    && mkdir -p /actions-runner /work /opt/rustup /cache/cargo-home /cache/target-linux \
    && chown -R runner:runner /actions-runner /work /opt/rustup /cache

# Download GitHub Actions runner binary (official release archive)
WORKDIR /actions-runner
RUN curl -fsSL --retry 3 --retry-delay 2 -o actions-runner.tar.gz \
        "https://github.com/actions/runner/releases/download/v${RUNNER_VERSION}/actions-runner-linux-${RUNNER_ARCH}-${RUNNER_VERSION}.tar.gz" \
    && if [ -n "${RUNNER_SHA256}" ]; then echo "${RUNNER_SHA256}  actions-runner.tar.gz" | sha256sum -c -; fi \
    && tar -xzf actions-runner.tar.gz \
    && rm -f actions-runner.tar.gz \
    && ./bin/installdependencies.sh \
    && rm -rf /var/lib/apt/lists/* \
    && chown -R runner:runner /actions-runner

# Optionally install Rust stable (minimal) as the unprivileged runner user
USER runner
RUN if [ "${INSTALL_RUST}" = "1" ]; then \
        if [ -n "${RUSTUP_DIST_SERVER}" ]; then export RUSTUP_DIST_SERVER="${RUSTUP_DIST_SERVER}"; fi \
        && if [ -n "${RUSTUP_UPDATE_ROOT}" ]; then export RUSTUP_UPDATE_ROOT="${RUSTUP_UPDATE_ROOT}"; fi \
        && curl --proto '=https' --tlsv1.2 -sSf --retry 3 --retry-delay 2 https://sh.rustup.rs \
            | sh -s -- -y --no-modify-path --profile minimal --default-toolchain stable \
        && rustc --version \
        && cargo --version \
        && mold --version; \
    fi

# Optionally install huacnlee/cargo fork into /opt/cargo-fork/bin (kept separate so rustup layer stays cached)
USER root
RUN mkdir -p /opt/cargo-fork/bin && chown -R runner:runner /opt/cargo-fork
USER runner
RUN if [ "${INSTALL_RUST}" = "1" ] && [ "${CARGO_FORK}" = "huacnlee" ]; then \
        case "$(uname -m)" in \
            x86_64|amd64) FORK_ARCH=x86_64 ;; \
            arm64|aarch64) FORK_ARCH=aarch64 ;; \
            *) echo "Unsupported architecture for huacnlee/cargo: $(uname -m)" >&2; exit 1 ;; \
        esac \
        && curl -fsSL --retry 3 --retry-delay 2 -o /tmp/huacnlee-cargo.tar.gz \
            "https://github.com/huacnlee/cargo/releases/download/v${HUACNLEE_CARGO_VERSION}/cargo-${HUACNLEE_CARGO_VERSION}-${FORK_ARCH}-unknown-linux-gnu.tar.gz" \
        && if [ "${FORK_ARCH}" = "x86_64" ] && [ -n "${HUACNLEE_CARGO_SHA256}" ]; then \
            echo "${HUACNLEE_CARGO_SHA256}  /tmp/huacnlee-cargo.tar.gz" | sha256sum -c -; \
        fi \
        && tar -xzf /tmp/huacnlee-cargo.tar.gz -C /opt/cargo-fork/bin cargo \
        && chmod +x /opt/cargo-fork/bin/cargo \
        && rm -f /tmp/huacnlee-cargo.tar.gz \
        && cargo -V; \
    fi

ENV RUSTFLAGS="-C link-arg=-fuse-ld=mold"

# Entrypoint: registers on first start using RUNNER_URL + RUNNER_TOKEN from .env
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
    --name "${RUNNER_NAME:-linux-local-runner}" \
    --labels "${RUNNER_LABELS:-self-hosted,linux,x64,local-ci}" \
    --work /work
fi

if [[ -z "${CARGO_TARGET_DIR:-}" ]] || (command -v cargo >/dev/null 2>&1 && cargo -V 2>&1 | grep -qi 'huacnlee/cargo'); then
  unset CARGO_TARGET_DIR
  export CARGO_FORK_AUTO_UPDATE=0
fi

exec ./run.sh
EOF
RUN sed -i 's/\r$//' /actions-runner/entrypoint.sh && chmod +x /actions-runner/entrypoint.sh

ENTRYPOINT ["/actions-runner/entrypoint.sh"]
