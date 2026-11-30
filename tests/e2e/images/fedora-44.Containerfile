FROM fedora:44

ENV CARGO_HOME=/opt/cargo RUSTUP_HOME=/opt/rustup
ENV PATH=/opt/cargo/bin:/usr/local/bin:/usr/bin:/bin
RUN dnf install -y webkit2gtk4.1-devel gtk3-devel libappindicator-gtk3-devel \
    librsvg2-devel libxdo-devel openssl-devel gcc gcc-c++ make pkgconf-pkg-config \
    git curl nodejs npm python3 sqlite xorg-x11-server-Xvfb openbox \
    dbus-x11 procps-ng jq wget gnupg2 tar xz ca-certificates desktop-file-utils \
    && dnf clean all
# rustup-init 1.28.2 checksum: static.rust-lang.org/rustup/archive/1.28.2/x86_64-unknown-linux-gnu/rustup-init.sha256
RUN curl --proto '=https' --tlsv1.2 -fL --retry 2 \
    https://static.rust-lang.org/rustup/archive/1.28.2/x86_64-unknown-linux-gnu/rustup-init \
    -o /tmp/rustup-init && \
    printf '%s  %s\n' '20a06e644b0d9bd2fbdbfd52d42540bdde820ea7df86e92e533c073da0cdd43c' /tmp/rustup-init | sha256sum -c - && \
    chmod +x /tmp/rustup-init && \
    /tmp/rustup-init -y --default-toolchain 1.90.0 --profile minimal --no-modify-path && \
    rustc --version && \
    rm /tmp/rustup-init
RUN npm install -g pnpm@12.11.2
COPY tests/e2e/images/install-browsers.sh /tmp/install-browsers.sh
RUN bash /tmp/install-browsers.sh fedora-44
RUN useradd -m -u 1000 tester
USER tester
ENV HOME=/home/tester
WORKDIR /work
