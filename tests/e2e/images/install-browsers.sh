#!/usr/bin/env bash
set -u
export PATH=$HOME/.cargo/bin:$PATH CARGO_BUILD_JOBS=4

image=$1
log=/opt/browser-install-results.tsv
: > "$log"

attempt() {
  local name=$1
  shift
  if "$@" >/tmp/browser-install.log 2>&1; then
    printf '%s\tinstalled\n' "$name" | tee -a "$log"
  else
    printf '%s\tfailed: %s\n' "$name" "$(tail -1 /tmp/browser-install.log)" | tee -a "$log"
  fi
}

download_install_deb() {
  local url=$1 file=/tmp/browser.deb
  curl -fL --retry 2 "$url" -o "$file" && apt-get install -y "$file"
}

download_install_rpm() {
  local url=$1 file=/tmp/browser.rpm
  curl -fL --retry 2 "$url" -o "$file" && dnf install -y "$file"
}

install_zen() {
  local archive=/tmp/zen.tar.xz
  curl -fL --retry 2 https://github.com/zen-browser/desktop/releases/latest/download/zen.linux-x86_64.tar.xz -o "$archive" || return
  mkdir -p /opt/zen
  tar -xf "$archive" -C /opt/zen --strip-components=1
  ln -sf /opt/zen/zen /usr/local/bin/zen
  /usr/local/bin/zen --version
}

if [[ $image == fedora-44 ]]; then
  cat >/etc/yum.repos.d/mozilla.repo <<'EOF'
[mozilla]
name=Mozilla Packages
baseurl=https://packages.mozilla.org/rpm/firefox
enabled=1
gpgcheck=1
repo_gpgcheck=0
gpgkey=https://packages.mozilla.org/rpm/firefox/signing-key.gpg
priority=10
EOF
  attempt firefox dnf install -y firefox --repo=mozilla
  attempt chrome-stable download_install_rpm https://dl.google.com/linux/direct/google-chrome-stable_current_x86_64.rpm
  attempt chrome-beta download_install_rpm https://dl.google.com/linux/direct/google-chrome-beta_current_x86_64.rpm
  attempt chrome-unstable download_install_rpm https://dl.google.com/linux/direct/google-chrome-unstable_current_x86_64.rpm
  attempt chromium dnf install -y chromium
  curl -fsSL https://packages.microsoft.com/yumrepos/edge/config.repo -o /etc/yum.repos.d/microsoft-edge.repo || true
  attempt edge dnf install -y microsoft-edge-stable
  curl -fsSL https://brave-browser-rpm-release.s3.brave.com/brave-browser.repo -o /etc/yum.repos.d/brave-browser.repo || true
  attempt brave dnf install -y brave-browser
  curl -fsSL https://repo.vivaldi.com/archive/vivaldi-fedora.repo -o /etc/yum.repos.d/vivaldi.repo || true
  attempt vivaldi dnf install -y vivaldi-stable
  cat >/etc/yum.repos.d/opera.repo <<'EOF'
[opera]
name=Opera packages
baseurl=https://rpm.opera.com/rpm
gpgcheck=1
gpgkey=https://rpm.opera.com/rpmrepo.key
enabled=1
EOF
  attempt opera dnf install -y opera-stable
  cat >/etc/yum.repos.d/yandex-browser.repo <<'EOF'
[yandex-browser]
name=Yandex Browser
baseurl=https://repo.yandex.ru/yandex-browser/rpm/stable/x86_64
gpgcheck=1
gpgkey=https://repo.yandex.ru/yandex-browser/YANDEX-BROWSER-KEY.GPG
enabled=1
EOF
  attempt yandex dnf install -y yandex-browser-stable
  attempt librewolf bash -c 'dnf config-manager addrepo --from-repofile=https://repo.librewolf.net/librewolf.repo && dnf install -y librewolf'
else
  mkdir -p /etc/apt/keyrings
  curl -fsSL https://packages.mozilla.org/apt/repo-signing-key.gpg -o /etc/apt/keyrings/packages.mozilla.org.asc || true
  printf '%s\n' 'deb [signed-by=/etc/apt/keyrings/packages.mozilla.org.asc] https://packages.mozilla.org/apt mozilla main' >/etc/apt/sources.list.d/mozilla.list
  printf '%s\n' 'Package: firefox*' 'Pin: origin packages.mozilla.org' 'Pin-Priority: 1000' >/etc/apt/preferences.d/mozilla
  apt-get update || true
  attempt firefox apt-get install -y firefox
  attempt chrome-stable download_install_deb https://dl.google.com/linux/direct/google-chrome-stable_current_amd64.deb
  attempt chrome-beta download_install_deb https://dl.google.com/linux/direct/google-chrome-beta_current_amd64.deb
  attempt chrome-unstable download_install_deb https://dl.google.com/linux/direct/google-chrome-unstable_current_amd64.deb
  # Ubuntu's chromium-browser deb is only a Snap launcher, which cannot run
  # without snapd in this image. Record it as unavailable instead of claiming
  # that a real Chromium browser was installed.
  printf '%s\t%s\n' chromium 'unavailable: Ubuntu deb requires Snap' | tee -a "$log"
  curl -fsSL https://packages.microsoft.com/keys/microsoft.asc | gpg --dearmor -o /etc/apt/keyrings/microsoft.gpg || true
  printf '%s\n' 'deb [arch=amd64 signed-by=/etc/apt/keyrings/microsoft.gpg] https://packages.microsoft.com/repos/edge stable main' >/etc/apt/sources.list.d/edge.list
  curl -fsSL https://brave-browser-apt-release.s3.brave.com/brave-browser-archive-keyring.gpg -o /etc/apt/keyrings/brave.gpg || true
  printf '%s\n' 'deb [signed-by=/etc/apt/keyrings/brave.gpg] https://brave-browser-apt-release.s3.brave.com/ stable main' >/etc/apt/sources.list.d/brave.list
  curl -fsSL https://repo.vivaldi.com/archive/linux_signing_key.pub | gpg --dearmor -o /etc/apt/keyrings/vivaldi.gpg || true
  printf '%s\n' 'deb [signed-by=/etc/apt/keyrings/vivaldi.gpg] https://repo.vivaldi.com/archive/deb/ stable main' >/etc/apt/sources.list.d/vivaldi.list
  curl -fsSL https://deb.opera.com/archive.key | gpg --dearmor -o /etc/apt/keyrings/opera.gpg || true
  printf '%s\n' 'deb [signed-by=/etc/apt/keyrings/opera.gpg] https://deb.opera.com/opera-stable/ stable non-free' >/etc/apt/sources.list.d/opera.list
  curl -fsSL https://repo.yandex.ru/yandex-browser/YANDEX-BROWSER-KEY.GPG | gpg --dearmor -o /etc/apt/keyrings/yandex.gpg || true
  printf '%s\n' 'deb [signed-by=/etc/apt/keyrings/yandex.gpg] https://repo.yandex.ru/yandex-browser/deb stable main' >/etc/apt/sources.list.d/yandex.list
  extrepo enable librewolf || true
  apt-get update || true
  attempt edge apt-get install -y microsoft-edge-stable
  attempt brave apt-get install -y brave-browser
  attempt vivaldi apt-get install -y vivaldi-stable
  attempt opera apt-get install -y opera-stable
  attempt yandex apt-get install -y yandex-browser-stable
  # Yandex adds its own deb822 source with a different Signed-By path.
  rm -f /etc/apt/sources.list.d/yandex.list
  apt-get update || true
  attempt librewolf apt-get install -y librewolf
fi
attempt zen install_zen
