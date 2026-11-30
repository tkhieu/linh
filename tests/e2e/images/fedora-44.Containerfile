FROM fedora:44

ENV CARGO_HOME=/opt/cargo RUSTUP_HOME=/opt/rustup
ENV PATH=/opt/cargo/bin:/usr/local/bin:/usr/bin:/bin
RUN dnf install -y webkit2gtk4.1-devel gtk3-devel libappindicator-gtk3-devel \
    librsvg2-devel libxdo-devel openssl-devel gcc gcc-c++ make pkgconf-pkg-config \
    git curl nodejs npm python3 sqlite xorg-x11-server-Xvfb openbox \
    dbus-x11 procps-ng jq wget gnupg2 tar xz ca-certificates desktop-file-utils \
    && dnf clean all
RUN curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | \
    sh -s -- -y --default-toolchain stable --profile minimal
RUN npm install -g pnpm@12.11.2
COPY tests/e2e/images/install-browsers.sh /tmp/install-browsers.sh
RUN bash /tmp/install-browsers.sh fedora-44
RUN useradd -m -u 1000 tester
USER tester
ENV HOME=/home/tester
WORKDIR /work
