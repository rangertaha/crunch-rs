#!/usr/bin/env bash
# Package a built release binary for TARGET into dist/ with its man page and
# shell completions, which the binary generates itself.
set -euo pipefail

target="$1"
bin_name=crunch-rs
version="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
bin="target/$target/release/$bin_name"
name="$bin_name-$version-$target"
stage="dist/$name"

mkdir -p "$stage/completions"
cp "$bin" README.md LICENSE "$stage/"
"$bin" --man > "$stage/$bin_name.1"
"$bin" --completions bash > "$stage/completions/$bin_name.bash"
"$bin" --completions zsh > "$stage/completions/_$bin_name"
"$bin" --completions fish > "$stage/completions/$bin_name.fish"
tar -C dist -czf "dist/$name.tar.gz" "$name"
rm -rf "$stage"
