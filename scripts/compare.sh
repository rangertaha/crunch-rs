#!/usr/bin/env bash
# Black-box comparison with the original crunch. Runs both binaries on the same
# inputs and diffs the output. Never reads the original's source or data files.
set -u

RS="${RS_BIN:-./target/release/crunch-rs}"
ORIG="${ORIG_BIN:-crunch}"

if ! command -v "$ORIG" >/dev/null 2>&1; then
    echo "original crunch not found, skipping comparison"
    exit 0
fi
if [ ! -x "$RS" ]; then
    echo "build the release binary first: cargo build --release"
    exit 1
fi

pass=0
diffs=0

# Each case is: a label, then the argument list (same for both binaries).
run_case() {
    local label="$1"
    shift
    local a b
    a="$("$ORIG" "$@" 2>/dev/null)"
    b="$("$RS" "$@" 2>/dev/null)"
    if [ "$a" = "$b" ]; then
        echo "ok    $label"
        pass=$((pass + 1))
    else
        echo "DIFF  $label"
        diff <(printf '%s\n' "$a") <(printf '%s\n' "$b") | head -8
        diffs=$((diffs + 1))
    fi
}

run_case "charset 1 3 ab" 1 3 ab
run_case "charset 2 2 abc" 2 2 abc
run_case "charset with start" 2 2 ab -s ba
run_case "pattern @@%" 3 3 -t "@@%"
run_case "pattern literals" 5 5 -t "pass%"
run_case "pattern uppercase+digit" 3 3 -t "A%!"
run_case "pattern with charset" 3 3 xyz -t "@@%"

echo
echo "matched: $pass  differing: $diffs"
echo
echo "Known intentional differences (not counted above):"
echo "  - permutations (-p): same set, different order (Heap's algorithm)"
echo "  - symbol set (^): different characters and order"
echo "  - -d with -t: applies to every position, not only @ positions"
