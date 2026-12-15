#!/usr/bin/env bash
# Speed and memory of crunch-rs and the original crunch on the same work.
# Both write to /dev/null, or to the same kind of temp directory with -o START.
# Times are the median of RUNS runs; memory is the peak of any run, from a
# fresh cgroup per run (scripts/bench.py).
#
# crunch sleeps about 3 seconds before it writes anything (after its size
# preamble). The "pause" line measures that on a one-line run, so it can be
# taken off the other times.
set -euo pipefail

cd "$(dirname "$0")/.."
TARGET_DIR="${CARGO_TARGET_DIR:-target}"
RS="$TARGET_DIR/release/crunch-rs"
ORIG="${ORIG_BIN:-crunch}"
RUNS="${RUNS:-5}"
bench() { python3 scripts/bench.py -n "$RUNS" "$@"; }

if ! command -v "$ORIG" >/dev/null 2>&1; then
    echo "original crunch not found, nothing to compare with"
    exit 0
fi
cargo build --release --locked --quiet
ORIG="$(command -v "$ORIG")"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

echo "crunch-rs $("$RS" --version | awk '{print $2}'), crunch $(dpkg-query -W -f '${Version}' crunch 2>/dev/null || echo '?')"
echo "$RUNS runs each"
echo

echo "== start-up (crunch-rs --version, crunch with no arguments prints its usage)"
bench -n 20 -- crunch "$ORIG" -- crunch-rs "$RS --version"
echo
echo "== pause: one line (1 1 a)"
bench -- crunch "$ORIG 1 1 a" -- crunch-rs "$RS 1 1 a"
echo
echo "== charset: 6 6 abcdefghijklmnop (16.8M lines, 117 MB)"
bench -- crunch "$ORIG 6 6 abcdefghijklmnop" -- crunch-rs "$RS 6 6 abcdefghijklmnop"
echo
echo "== pattern: -t @@@%%% (17.6M lines, 123 MB)"
bench -- crunch "$ORIG 6 6 -t @@@%%%" -- crunch-rs "$RS 6 6 -t @@@%%%"
echo
echo "== permutations: -p abcdefghij (3.6M lines, 40 MB)"
bench -- crunch "$ORIG 10 10 -p abcdefghij" -- crunch-rs "$RS 10 10 -p abcdefghij"
echo
echo "== duplicate limit: 5 5 -d 1@ (10.2M lines, 61 MB)"
bench -- crunch "$ORIG 5 5 -d 1@" -- crunch-rs "$RS 5 5 -d 1@"
echo
echo "== split files: 5 5 -b 10mb -o START (71 MB in 8 files)"
mkdir -p "$work/orig" "$work/rs"
bench --shell -- crunch "cd $work/orig && rm -f -- * && $ORIG 5 5 -b 10mb -o START" \
    -- crunch-rs "cd $work/rs && rm -f -- * && $RS 5 5 -b 10mb -o START"
echo

echo "== binary size (stripped)"
strip -o "$work/crunch-rs" "$RS"
printf '%-34s %8s bytes\n' "crunch-rs (host build, glibc)" "$(stat -c %s "$work/crunch-rs")"
if rustup target list --installed 2>/dev/null | grep -q x86_64-unknown-linux-musl; then
    cargo build --release --locked --quiet --target x86_64-unknown-linux-musl
    strip -o "$work/crunch-rs-musl" "$TARGET_DIR/x86_64-unknown-linux-musl/release/crunch-rs"
    printf '%-34s %8s bytes\n' "crunch-rs (static musl, as released)" "$(stat -c %s "$work/crunch-rs-musl")"
fi
printf '%-34s %8s bytes\n' "crunch" "$(stat -c %s "$ORIG")"
ldd "$ORIG" | awk '/=> \// {print $1, $3}' | while read -r lib file; do
    printf '%-34s %8s bytes\n' "  + $lib" "$(stat -L -c %s "$file")"
done
