# Changelog

All notable changes to this project are kept here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and this project uses
[Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.1.0] - 2026-12-12

### Added

- Generate a wordlist from a character set and a min/max length range.
- Pattern mode with -t: @ lowercase (or the given charset), , uppercase, % digits, ^ symbols, other characters literal.
- Permutations of given words with -p.
- Start string with -s, duplicate-character limit with -d.
- Output to a file with -o, split by lines with -c or by size with -b.
- Line count and size estimate with --count.
- Streaming output, so the whole list is never held in memory.
- Man page and bash, zsh and fish completions in the .deb, .rpm and release tarballs.

### Fixed

- A single -p argument now permutes its characters, as the help text says.
- -s now works with -t, and a start string that can never be reached (wrong
  length or characters) is an error instead of being silently ignored.
- -b now reads kb, mb and gb as powers of 1000 and accepts kib, mib and gib
  for powers of 1024, matching crunch.
- -t now uses the given charset for @, as crunch does, and a min or max that
  does not match the pattern length is an error instead of being ignored.
- --count now takes -s and -d into account, so it matches the lines and
  bytes actually written.
- --count shows sizes in the same powers of 1000 that -b uses.
- Split file numbers get more digits when a run needs over 999 files, so the
  names still sort in output order.
- SIGINT and SIGTERM now stop a run between two lines and flush its output,
  so -o and split files no longer end in a half-written line.
- The aarch64 tarball now includes the man page and completions.

[Unreleased]: https://github.com/rangertaha/crunch-rs/compare/v0.1.0...HEAD
[0.1.0]: https://github.com/rangertaha/crunch-rs/releases/tag/v0.1.0
