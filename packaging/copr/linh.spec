# Version is substituted by .github/workflows/copr.yml at SRPM build time
# (from the release tag), so this placeholder never needs a manual bump.
Version:        0.4.4

Name:           linh
Release:        1%{?dist}
Summary:        Open each link in the browser that fits

License:        GPL-3.0-only
URL:            https://github.com/tkhieu/linh
Source0:        https://github.com/tkhieu/linh/archive/refs/tags/v%{version}.tar.gz

# Matches the fedora:44 rpm build container in release.yml/ci.yml, plus the
# Rust/Node toolchain those workflows install separately via rustup/nodejs.
BuildRequires:  webkit2gtk4.1-devel
BuildRequires:  gtk3-devel
BuildRequires:  libappindicator-gtk3-devel
BuildRequires:  librsvg2-devel
BuildRequires:  libxdo-devel
BuildRequires:  openssl-devel
BuildRequires:  gcc
BuildRequires:  gcc-c++
BuildRequires:  make
BuildRequires:  pkgconf-pkg-config
BuildRequires:  cpio
BuildRequires:  file
BuildRequires:  git
BuildRequires:  curl
BuildRequires:  rust >= 1.90
BuildRequires:  cargo >= 1.90
BuildRequires:  nodejs
BuildRequires:  npm
# corepack (which fetches the pinned pnpm from ui/package.json's
# "packageManager" field) is split out of the `nodejs` package on Fedora.
BuildRequires:  nodejs-corepack
BuildRequires:  appstream
BuildRequires:  desktop-file-utils

# From `rpm -qpR` on the GitHub-release rpm (built by the tauri bundler).
Requires:       libappindicator3.so.1()(64bit)
Requires:       libgtk-3.so.0()(64bit)
Requires:       libwebkit2gtk-4.1.so.0()(64bit)

%description
Linh handles HTTP and HTTPS links as your default browser, then opens each
link in a browser, browser profile, private window, or supported app. It can
also show a picker when you want to choose where a link opens.

%prep
%autosetup -n linh-%{version}

%build
export LINH_DIST=copr
export CARGO_NET_GIT_FETCH_WITH_CLI=true
export COREPACK_ENABLE_DOWNLOAD_PROMPT=0
export COREPACK_HOME="$PWD/.corepack"
export CARGO_HOME="$PWD/.cargo-home"
export XDG_CACHE_HOME="$PWD/.cache"
export npm_config_cache="$PWD/.npm-cache"
export TMPDIR="$PWD/.tmp"
mkdir -p "$PWD/.corepack-bin" "$COREPACK_HOME" "$CARGO_HOME" \
    "$XDG_CACHE_HOME" "$npm_config_cache" "$TMPDIR"
export PATH="$PWD/.corepack-bin:$PATH"

# Build the UI exactly the way tauri.conf.json's beforeBuildCommand does.
# corepack reads ui/package.json's "packageManager" field and fetches the
# pinned pnpm release, so this always matches CI's `pnpm@12.11.2` without
# hard-coding the version here.
corepack enable --install-directory "$PWD/.corepack-bin"
( cd ui && corepack pnpm install --frozen-lockfile --store-dir "$PWD/.pnpm-store" && corepack pnpm build )

# `cargo tauri build` always adds `tauri/custom-protocol` itself when the
# app has a `frontendDist` (see tauri-cli's `CustomProtocol` feature
# injection) so the frontend gets embedded in the binary instead of served
# from disk. Pass it through directly rather than installing tauri-cli.
cargo build --release --locked -p linh --features tauri/custom-protocol
# Keep downloaded crate sources out of RPM's debug-source shebang scan.
rm -rf "$CARGO_HOME"

%install
install -Dm0755 target/release/linh %{buildroot}%{_bindir}/linh

mkdir -p %{buildroot}%{_datadir}/applications
cat > %{buildroot}%{_datadir}/applications/linh.desktop <<'EOF'
[Desktop Entry]
Categories=Network;WebBrowser;
Exec=linh %u
StartupWMClass=linh
Icon=linh
Name=Linh
Terminal=false
Type=Application
MimeType=text/html;application/xhtml+xml;x-scheme-handler/http;x-scheme-handler/https
EOF
chmod 0644 %{buildroot}%{_datadir}/applications/linh.desktop

install -Dm0644 src-tauri/icons/32x32.png \
    %{buildroot}%{_datadir}/icons/hicolor/32x32/apps/linh.png
install -Dm0644 src-tauri/icons/128x128.png \
    %{buildroot}%{_datadir}/icons/hicolor/128x128/apps/linh.png
install -Dm0644 src-tauri/icons/128x128@2x.png \
    %{buildroot}%{_datadir}/icons/hicolor/256x256@2/apps/linh.png
install -Dm0644 src-tauri/icons/icon.png \
    %{buildroot}%{_datadir}/icons/hicolor/512x512/apps/linh.png

install -Dm0644 packaging/linux/dev.hieutk.linh.metainfo.xml \
    %{buildroot}%{_datadir}/metainfo/dev.hieutk.linh.metainfo.xml

%check
appstreamcli validate --no-net %{buildroot}%{_datadir}/metainfo/dev.hieutk.linh.metainfo.xml
desktop-file-validate %{buildroot}%{_datadir}/applications/linh.desktop

%files
%license LICENSE
%{_bindir}/linh
%{_datadir}/applications/linh.desktop
%{_datadir}/icons/hicolor/32x32/apps/linh.png
%{_datadir}/icons/hicolor/128x128/apps/linh.png
%{_datadir}/icons/hicolor/256x256@2/apps/linh.png
%{_datadir}/icons/hicolor/512x512/apps/linh.png
%{_datadir}/metainfo/dev.hieutk.linh.metainfo.xml

%changelog
# The date below is replaced with the current UTC date by copr.yml's
# "Build SRPM" step; rpm expands the version macro below when the spec
# is parsed, so this entry always matches the tag actually being built.
* CHANGELOG_DATE Hieu Tran <tr.kimhieu@gmail.com> - %{version}-1
- Built from the v%{version} release tag.
