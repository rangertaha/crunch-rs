#!/usr/bin/env bash
# Black-box comparison with the original crunch. Runs both binaries on the same
# inputs and diffs the output. Never reads the original's source.
# crunch pauses about 3 seconds before every run, so this takes a while.
set -u

RS="${RS_BIN:-./target/release/crunch-rs}"
ORIG="${ORIG_BIN:-crunch}"
LST="${CHARSET_LST:-/usr/share/crunch/charset.lst}"

if ! command -v "$ORIG" >/dev/null 2>&1; then
    echo "original crunch not found, skipping comparison"
    exit 0
fi
if [ ! -x "$RS" ]; then
    echo "build the release binary first: cargo build --release"
    exit 1
fi
RS="$(cd "$(dirname "$RS")" && pwd)/$(basename "$RS")"
ORIG="$(command -v "$ORIG")"

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
printf 'dog\nCat\n\nbird\n' >"$work/words.txt"

pass=0
diffs=0
known=0

report() {
    local label="$1" a="$2" b="$3"
    if [ "$a" = "$b" ]; then
        echo "ok    $label"
        pass=$((pass + 1))
    elif [[ $label == *"(by design)"* ]]; then
        echo "known $label"
        known=$((known + 1))
    else
        echo "DIFF  $label"
        diff <(printf '%s\n' "$a") <(printf '%s\n' "$b") | head -8
        diffs=$((diffs + 1))
    fi
}

# Standard output of both, for the same arguments. crunch writes files in
# the current directory, so each run gets an empty one.
run_case() {
    local label="$1"
    shift
    local a b
    a="$(mkdir "$work/a" && cd "$work/a" && "$ORIG" "$@" 2>/dev/null </dev/null)"
    b="$(mkdir "$work/b" && cd "$work/b" && "$RS" "$@" 2>/dev/null </dev/null)"
    rm -rf "$work/a" "$work/b"
    report "$label" "$a" "$b"
}

# The files both write (names and contents), for the same arguments.
files_case() {
    local label="$1"
    shift
    local a b
    a="$(mkdir "$work/a" && cd "$work/a" && "$ORIG" "$@" >/dev/null 2>&1 </dev/null && for f in *; do echo "== $f"; cat -- "$f"; done)"
    b="$(mkdir "$work/b" && cd "$work/b" && "$RS" "$@" >/dev/null 2>&1 </dev/null && for f in *; do echo "== $f"; cat -- "$f"; done)"
    rm -rf "$work/a" "$work/b"
    report "$label" "$a" "$b"
}

# Like files_case, starting from a START file holding the given lines, as
# left by a run that was stopped.
resume_case() {
    local label="$1" lines="$2"
    shift 2
    local a b
    a="$(mkdir "$work/a" && cd "$work/a" && printf "$lines" >START && "$ORIG" "$@" >/dev/null 2>&1 </dev/null && for f in *; do echo "== $f"; cat -- "$f"; done)"
    b="$(mkdir "$work/b" && cd "$work/b" && printf "$lines" >START && "$RS" "$@" >/dev/null 2>&1 </dev/null && for f in *; do echo "== $f"; cat -- "$f"; done)"
    rm -rf "$work/a" "$work/b"
    report "$label" "$a" "$b"
}

# The gzip files both write, decompressed.
gzip_case() {
    local label="$1"
    shift
    local a b
    a="$(mkdir "$work/a" && cd "$work/a" && "$ORIG" "$@" >/dev/null 2>&1 </dev/null && for f in *; do echo "== $f"; gzip -dc -- "$f"; done)"
    b="$(mkdir "$work/b" && cd "$work/b" && "$RS" "$@" >/dev/null 2>&1 </dev/null && for f in *; do echo "== $f"; gzip -dc -- "$f"; done)"
    rm -rf "$work/a" "$work/b"
    report "$label" "$a" "$b"
}

# The first lines of standard output, for runs too big to finish.
head_case() {
    local label="$1" n="$2"
    shift 2
    local a b
    a="$(mkdir "$work/a" && cd "$work/a" && "$ORIG" "$@" 2>/dev/null </dev/null | head -n "$n" | md5sum)"
    b="$(mkdir "$work/b" && cd "$work/b" && "$RS" "$@" 2>/dev/null </dev/null | head -n "$n" | md5sum)"
    rm -rf "$work/a" "$work/b"
    report "$label" "$a" "$b"
}

# The names and checksums of the files both write, for big outputs.
sum_case() {
    local label="$1"
    shift
    local a b
    a="$(mkdir "$work/a" && cd "$work/a" && "$ORIG" "$@" >/dev/null 2>&1 </dev/null; md5sum -- * 2>/dev/null)"
    b="$(mkdir "$work/b" && cd "$work/b" && "$RS" "$@" >/dev/null 2>&1 </dev/null; md5sum -- * 2>/dev/null)"
    rm -rf "$work/a" "$work/b"
    report "$label" "$a" "$b"
}

run_case "debian autopkgtest: 4 4" 4 4
run_case "charset 1 3 ab" 1 3 ab
run_case "charset 2 2 abc" 2 2 abc
run_case "min 0" 0 1 ab
run_case "charset with space" 1 2 "a b"
run_case "start string" 2 2 ab -s ba
run_case "end string" 2 3 abc -s ab -e bca
run_case "invert" 1 3 abc -i
run_case "invert with start and end" 2 2 abc -i -s ba -e bc
run_case "dupes" 3 3 ab -d 1
run_case "dupes 2@ (example 19 style)" 4 4 abc -d 2@
run_case "line limit" 2 2 abc -c 3
run_case "-u and --stdout" 1 1 ab -u --stdout
run_case "pattern @@%" 3 3 -t "@@%"
run_case "pattern literals" 5 5 -t "pass%"
run_case "pattern uppercase+digit" 3 3 -t "A%!"
run_case "pattern with charset" 3 3 xyz -t "@@%"
run_case "symbols ^" 1 1 -t "^"
run_case "example 11" 3 3 abc + 123 "!@#" -t "@%^"
run_case "example 12" 3 3 abc + 123 "!@#" -t "^%@"
run_case "example 13" 4 4 + + 123 + -t "%%@^"
run_case "example 15 (-l)" 7 7 -t "p@ss,%^" -l "a@aaaaa"
run_case "example 17 (-d 2@ -t)" 5 5 -d 2@ -t "@@@%%"
run_case "-d per placeholder" 4 4 ab + 01 -t "@@%%" -d 1%
run_case "-t with start" 3 3 -t "a@%" -s ab5
run_case "-t with end" 3 3 -t "a@%" -e ab3
run_case "example 7 (-p chars)" 4 5 -p abc
run_case "example 8 (-p words)" 4 5 -p dog cat bird
run_case "-p sorts bytewise" 1 1 -p dog Cat bird
run_case "-q file" 1 1 -q "$work/words.txt"
if [ -f "$LST" ]; then
    run_case "-f hex-lower" 2 2 -f "$LST" hex-lower
    run_case "-f two names with -t" 2 2 -f "$LST" numeric lalpha -t "@,"
    run_case "-f unicode set" 1 1 -f "$LST" lalpha-sv
fi
files_case "-o file" 2 2 abc -o out.txt
files_case "-o START" 2 2 ab -o START
files_case "-o START -c (example 9 style)" 2 2 abc -c 3 -o START
files_case "-o START -c, uneven" 1 2 ab -c 4 -o START
files_case "-o START -b (example 10 style)" 4 4 abcdef -b 1kb -o START
files_case "-o START with -i" 2 2 abc -i -c 3 -o START
files_case "-o START with -p" 1 1 -c 6 -o START -p abcd
resume_case "-r with -o START" 'aa\nab\n' 2 2 abc -o START -r
if command -v gzip >/dev/null 2>&1; then
    gzip_case "-z gzip with -o START" 2 2 abc -c 3 -o START -z gzip
fi

# The 20 examples of crunch's man page, as written there, and the charset
# file shipped with crunch's source for testing unicode charsets (its three
# lines are copied below). Runs that would write terabytes compare their
# first 200000 lines instead, on stdout.
section_pass=$pass section_diffs=$diffs section_known=$known
cat >"$work/unicode_test.lst" <<'LST'
the-greeks = [αβγδεζηθικλμνξοπρςστυφχψω]
japanese = [日本語]
lower = [abcdefghijklmnopqrstuvwxyz]
LST
head_case "man example 1 (first 200000 lines)" 200000 1 8
run_case "man example 2" 1 6 abcdefg
run_case "man example 3" 1 6 "abcdefg "
if [ -f "$LST" ]; then
    head_case "man example 4 (stdout, first 200000 lines)" 200000 1 8 -f "$LST" mixalpha-numeric-all-space
    head_case "man example 5 (stdout, first 200000 lines)" 200000 8 8 -f "$LST" mixalpha-numeric-all-space -t "@@dog@@@" -s cbdogaaa
    run_case "man example 6" 2 3 -f "$LST" ualpha -s BB
fi
run_case "man example 7" 4 5 -p abc
run_case "man example 8" 4 5 -p dog cat bird
if command -v gzip >/dev/null 2>&1; then
    sum_case "man example 9, 1 4 as timed there (by design)" 1 4 -o START -c 6000 -z gzip
fi
sum_case "man example 10" 4 5 -b 20mib -o START
run_case "man example 11" 3 3 abc + 123 "!@#" -t "@%^"
run_case "man example 12" 3 3 abc + 123 "!@#" -t "^%@"
run_case "man example 13" 4 4 + + 123 + -t "%%@^"
files_case "man example 14, -t with -p (by design)" 5 5 -t "ddd@@" -o j -p dog cat bird
run_case "man example 15" 7 7 -t "p@ss,%^" -l "a@aaaaa"
files_case "man example 16, a / in a part name (by design)" 5 5 -s "@4#S2" -t "@%^,2" -e "@8 Q2" -l "@dddd" -b 10KB -o START
run_case "man example 17" 5 5 -d 2@ -t "@@@%%"
head_case "man example 18 (stdout, first 200000 lines)" 200000 10 10 -t "@@@^%%%%^^" -d 2@ -d 3%
head_case "man example 19 (first 200000 lines)" 200000 8 8 -d 2@
run_case "man example 20" 4 4 -f "$work/unicode_test.lst" japanese -t "@@%%" -l "@xdd"
run_case "unicode_test.lst the-greeks" 1 2 -f "$work/unicode_test.lst" the-greeks
run_case "unicode_test.lst lower with -t" 3 3 -f "$work/unicode_test.lst" lower -t "@x@"
echo "man page examples: matched $((pass - section_pass)), differing $((diffs - section_diffs)), by design $((known - section_known))"

echo
echo "matched: $pass  differing: $diffs  differing by design: $known"
echo
echo "Known intentional differences (not counted above):"
echo "  - -c N with -o START: crunch adds the remainder to the last full part"
echo "  - -b with -o START: crunch lets each part go one line over the size"
echo "  - -r with -c: lines already in START count towards its -c"
echo "  - no size preamble on stderr and no 3 second pause"
echo "  - -t together with -p is an error"
echo "  - a / in an -o START part name is written as %2F (crunch writes a space)"
