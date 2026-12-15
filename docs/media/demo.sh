#!/usr/bin/env bash
# Sets up the empty directory the screenshots and videos are recorded in.
#
#   demo.sh setup    link crunch-rs into $CRUNCH_DEMO/bin and make $CRUNCH_DEMO/work
#   demo.sh clean    empty $CRUNCH_DEMO/work
#
# Everything lives under $CRUNCH_DEMO (default $TMPDIR/crunch-demo).
set -euo pipefail

demo=${CRUNCH_DEMO:-${TMPDIR:-/tmp}/crunch-demo}
bin=${CRUNCH_BIN:-target/release/crunch-rs}

setup() {
	mkdir -p "$demo/bin" "$demo/work"
	ln -sf "$(realpath "$bin")" "$demo/bin/crunch-rs"
}

clean() {
	rm -rf "$demo/work"
	mkdir -p "$demo/work"
}

case ${1:-} in
setup) setup ;;
clean) clean ;;
*)
	echo "usage: $0 setup|clean" >&2
	exit 2
	;;
esac
