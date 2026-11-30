FROM ubuntu:24.04

ENV DEBIAN_FRONTEND=noninteractive CARGO_HOME=/opt/cargo RUSTUP_HOME=/opt/rustup
ENV PATH=/opt/cargo/bin:/usr/local/bin:/usr/local/sbin:/usr/sbin:/usr/bin:/sbin:/bin
RUN apt-get update && apt-get install -y --no-install-recommends \
    libwebkit2gtk-4.1-dev libgtk-3-dev libayatana-appindicator3-dev \
    librsvg2-dev libxdo-dev libssl-dev build-essential pkg-config git curl \
    python3 sqlite3 xvfb openbox dbus-x11 procps jq wget gnupg \
    ca-certificates xz-utils tar desktop-file-utils extrepo \
    && rm -rf /var/lib/apt/lists/*
# rustup-init 1.28.2 checksum: static.rust-lang.org/rustup/archive/1.28.2/x86_64-unknown-linux-gnu/rustup-init.sha256
RUN curl --proto '=https' --tlsv1.2 -fL --retry 2 \
    https://static.rust-lang.org/rustup/archive/1.28.2/x86_64-unknown-linux-gnu/rustup-init \
    -o /tmp/rustup-init && \
    printf '%s  %s\n' '20a06e644b0d9bd2fbdbfd52d42540bdde820ea7df86e92e533c073da0cdd43c' /tmp/rustup-init | sha256sum -c - && \
    chmod +x /tmp/rustup-init && \
    /tmp/rustup-init -y --default-toolchain 1.90.0 --profile minimal --no-modify-path && \
    rustc --version && \
    rm /tmp/rustup-init
COPY tests/e2e/images/install-browsers.sh /tmp/install-browsers.sh
RUN bash /tmp/install-browsers.sh ubuntu-24.04
# Node 22.23.5 checksum: nodejs.org/dist/v22.23.5/SHASUMS256.txt
RUN curl --proto '=https' --tlsv1.2 -fL --retry 2 \
    https://nodejs.org/dist/v22.23.5/node-v22.23.5-linux-x64.tar.xz \
    -o /tmp/node.tar.xz && \
    printf '%s  %s\n' 'cdeb8670a0c81f51b4dc4ac61919f9b1ad917b304bf8221eb939570663d240f8' /tmp/node.tar.xz | sha256sum -c - && \
    tar -xJf /tmp/node.tar.xz -C /usr/local --strip-components=1 && \
    node --version && npm install -g pnpm@12.11.2 && \
    rm /tmp/node.tar.xz
USER ubuntu
ENV HOME=/home/ubuntu
WORKDIR /work
