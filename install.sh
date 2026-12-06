#!/bin/sh
# Installs ferrocloud, a local emulator of AWS's APIs, on macOS or Linux:
#
#   curl -fsSL https://raw.githubusercontent.com/manimovassagh/ferrocloud/main/install.sh | sh
#
# Downloads the latest release's program for this computer, checks its
# SHA-256, and puts it in ~/.local/bin (or FERROCLOUD_INSTALL_DIR). Set
# FERROCLOUD_VERSION to install a given version, e.g. 0.8.0.
set -eu

repo=manimovassagh/ferrocloud
dir=${FERROCLOUD_INSTALL_DIR:-$HOME/.local/bin}

fail() {
    echo "ferrocloud: $*" >&2
    exit 1
}

case "$(uname -s)" in
    Darwin) os=apple-darwin ;;
    Linux) os=unknown-linux-musl ;;
    *) fail "this script is for macOS and Linux; on Windows, download the .zip from https://github.com/$repo/releases" ;;
esac
case "$(uname -m)" in
    x86_64 | amd64) arch=x86_64 ;;
    arm64 | aarch64) arch=aarch64 ;;
    *) fail "no build for $(uname -m) yet" ;;
esac
target=$arch-$os

if [ -n "${FERROCLOUD_VERSION:-}" ]; then
    version=$FERROCLOUD_VERSION
else
    # The latest release's page redirects to its tag.
    url=$(curl -fsSLI -o /dev/null -w '%{url_effective}' "https://github.com/$repo/releases/latest") \
        || fail "can't reach GitHub"
    version=${url##*/v}
fi
name=ferrocloud-$version-$target
base=https://github.com/$repo/releases/download/v$version

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
echo "Downloading ferrocloud $version for $target"
curl -fsSL "$base/$name.tar.gz" -o "$tmp/$name.tar.gz" || fail "can't download $base/$name.tar.gz"
curl -fsSL "$base/$name.tar.gz.sha256" -o "$tmp/$name.tar.gz.sha256" || fail "can't download its checksum"

expected=$(cut -d' ' -f1 < "$tmp/$name.tar.gz.sha256")
if command -v sha256sum >/dev/null 2>&1; then
    actual=$(sha256sum "$tmp/$name.tar.gz" | cut -d' ' -f1)
else
    actual=$(shasum -a 256 "$tmp/$name.tar.gz" | cut -d' ' -f1)
fi
[ "$expected" = "$actual" ] || fail "the download doesn't match its checksum"

tar -xzf "$tmp/$name.tar.gz" -C "$tmp"
mkdir -p "$dir"
mv "$tmp/$name/ferrocloud" "$dir/ferrocloud"
chmod +x "$dir/ferrocloud"
echo "Installed $dir/ferrocloud"

case ":$PATH:" in
    *":$dir:"*) ;;
    *) echo "Add $dir to your PATH, e.g. in your shell's profile: export PATH=\"$dir:\$PATH\"" ;;
esac
echo "Run it with: ferrocloud start"
