# Changelog

All notable changes to this project are kept here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and this project uses
[Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- A demo video and screenshots recorded from real sessions (`make media`).
- `make bench` compares speed and memory with crunch 3.6; the numbers are in
  the README.
- The comparison script also reruns all 20 examples of crunch's man page and
  the sample charset file from crunch's source.

## [0.1.0] - 2026-12-12

### Added

- Generate a wordlist from a character set and a min/max length range.
- Pattern mode with -t: @ lowercase, , uppercase, % digits, ^ symbols, other
  characters literal, with a charset for each placeholder (+ for a default)
  and -l to take placeholders literally.
- Charsets by name from a charset list file such as crunch's charset.lst
  with -f.
- Permutations of given words with -p, or of a file's lines with -q.
- Start string with -s, end string with -e, inverted order with -i, and
  duplicate-character limits with -d, per placeholder as in crunch (-d 2@,
  -d 1%).
- Output to a file with -o. -o START splits it by lines with -c or by size
  with -b into files named after their first and last lines, as crunch does;
  without -o START, -c stops after that many lines.
- -z compresses each finished file with gzip, bzip2, lzma (xz) or 7z.
- -r resumes a stopped run after the last line of the -o file or START.
- crunch's -u and --stdout are accepted and do nothing; -m is rejected with a
  hint to use -p.
- Line count and size estimate with --count.
- Streaming output, so the whole list is never held in memory.
- .deb, .rpm and tarballs for x86_64 and aarch64, all with a static musl
  binary, a man page (with a compatibility section) and bash, zsh and fish
  completions.
- Debian's crunch autopkgtest (crunch 4 4) runs as an e2e test.

### Fixed

- A single -p argument now permutes its characters, as the help text says.
- -p now lists permutations in crunch's order (the words sorted, then in
  lexicographic order), keeping repeats when words repeat.
- ^ now stands for crunch's 33 symbols in crunch's order, ending in a space.
- A minimum length of 0 now includes the empty line, as in crunch.
- -s now works with -t, and a start string that can never be reached (wrong
  length or characters) is an error instead of being silently ignored.
- -b now reads kb, mb and gb as powers of 1000 and accepts kib, mib and gib
  for powers of 1024, matching crunch.
- -t now uses the given charset for @, as crunch does, and a min or max that
  does not match the pattern length is an error instead of being ignored.
- With -t, a plain -d N now limits only @ positions, as in crunch.
- --count now takes -s and -d into account, so it matches the lines and
  bytes actually written.
- --count shows sizes in the same powers of 1000 that -b uses.
- SIGINT and SIGTERM now stop a run between two lines and flush its output,
  so -o files and -o START parts no longer end in a half-written line.
- The aarch64 tarball now includes the man page and completions.

[Unreleased]: https://github.com/rangertaha/crunch-rs/compare/v0.1.0...HEAD
[0.1.0]: https://github.com/rangertaha/crunch-rs/releases/tag/v0.1.0
