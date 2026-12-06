#!/usr/bin/env bash
# Packs the release build for one target as people download it, into
# dist/: ferrocloud-<version>-<target>.tar.gz (a .zip on Windows), with
# its SHA-256 beside it.
set -euo pipefail

target=$1
version=$(tr -d '[:space:]' < VERSION)
name="ferrocloud-$version-$target"
mkdir -p dist "stage/$name"
cp README.md LICENSE "stage/$name/"

if [[ $target == *windows* ]]; then
    cp "target/$target/release/ferrocloud.exe" "stage/$name/"
    (cd stage && 7z a -tzip -bso0 "../dist/$name.zip" "$name")
    file="$name.zip"
else
    cp "target/$target/release/ferrocloud" "stage/$name/"
    tar -czf "dist/$name.tar.gz" -C stage "$name"
    file="$name.tar.gz"
fi

cd dist
if command -v sha256sum >/dev/null; then
    sha256sum "$file" > "$file.sha256"
else
    shasum -a 256 "$file" > "$file.sha256"
fi
cat "$file.sha256"
