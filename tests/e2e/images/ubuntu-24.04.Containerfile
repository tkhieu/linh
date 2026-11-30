FROM ubuntu:24.04

ENV DEBIAN_FRONTEND=noninteractive CARGO_HOME=/opt/cargo RUSTUP_HOME=/opt/rustup
ENV PATH=/opt/cargo/bin:/usr/local/bin:/usr/local/sbin:/usr/sbin:/usr/bin:/sbin:/bin
RUN apt-get update && apt-get install -y --no-install-recommends \
    libwebkit2gtk-4.1-dev libgtk-3-dev libayatana-appindicator3-dev \
    librsvg2-dev libxdo-dev libssl-dev build-essential pkg-config git curl \
    nodejs npm python3 sqlite3 xvfb openbox dbus-x11 procps jq wget gnupg \
    ca-certificates xz-utils tar desktop-file-utils extrepo \
    && rm -rf /var/lib/apt/lists/*
RUN curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | \
    sh -s -- -y --default-toolchain stable --profile minimal
RUN npm install -g pnpm@10
COPY tests/e2e/images/install-browsers.sh /tmp/install-browsers.sh
RUN bash /tmp/install-browsers.sh ubuntu-24.04
RUN curl -fsSL https://deb.nodesource.com/setup_22.x | bash - && \
    apt-get install -y nodejs && npm install -g pnpm@12.11.2
USER ubuntu
ENV HOME=/home/ubuntu
WORKDIR /work
