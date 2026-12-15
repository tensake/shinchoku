#!/bin/sh
set -eu

# Package a native build or a binary copied from the final Docker stage.
cd "$(dirname "$0")/.."
arch=${1:?Expected x86_64 or aarch64}
binary=${2:?Expected a path to the compiled server}
case "$arch" in
    x86_64|aarch64) ;;
    *) echo "Unsupported architecture: $arch" >&2; exit 1 ;;
esac
version=$(awk -F '"' '/^version = / { print $2; exit }' Cargo.toml)
name="shinchoku-$version-linux-$arch"
mkdir -p dist
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
mkdir "$tmp/$name"
install -m 755 "$binary" "$tmp/$name/shinchoku"
cp README.md LICENSE CHANGELOG.md .env.example "$tmp/$name/"
cp -R docs "$tmp/$name/"
mkdir "$tmp/$name/assets"
cp assets/*-LICENSE assets/favicon.svg "$tmp/$name/assets/"
tar -czf "dist/$name.tar.gz" -C "$tmp" "$name"
