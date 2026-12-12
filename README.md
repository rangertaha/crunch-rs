# crunch-rs

[![Build](https://github.com/rangertaha/crunch-rs/actions/workflows/release.yml/badge.svg)](https://github.com/rangertaha/crunch-rs/actions/workflows/release.yml)
[![Coverage](https://img.shields.io/endpoint?url=https://rangertaha.github.io/crunch-rs/coverage.json)](https://rangertaha.github.io/crunch-rs/)
[![Release](https://img.shields.io/github/v/release/rangertaha/crunch-rs)](https://github.com/rangertaha/crunch-rs/releases/latest)
[![crates.io](https://img.shields.io/crates/v/crunch-rs.svg)](https://crates.io/crates/crunch-rs)
[![Docs](https://img.shields.io/badge/docs-site-blue.svg)](https://rangertaha.github.io/crunch-rs/)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
[![Rust 1.88+](https://img.shields.io/badge/rust-1.88%2B-orange.svg)](https://www.rust-lang.org)
[![Dependencies](https://deps.rs/repo/github/rangertaha/crunch-rs/status.svg)](https://deps.rs/repo/github/rangertaha/crunch-rs)
[![Downloads](https://img.shields.io/github/downloads/rangertaha/crunch-rs/total)](https://github.com/rangertaha/crunch-rs/releases)
[![Stars](https://img.shields.io/github/stars/rangertaha/crunch-rs)](https://github.com/rangertaha/crunch-rs/stargazers)

Generates wordlists from a character set and a length range, from a pattern, or from permutations of given words. Output is streamed, so the whole list is never held in memory.

* Min and max length over a character set (default a-z)
* Patterns with `-t`: @ lowercase (or the given charset), , uppercase, % digits, ^ symbols, other characters literal
* Permutations of given words with `-p`
* Start string with `-s`, duplicate-character limit with `-d`
* Split output by lines (`-c`) or size (`-b`)
* Print the line count and size estimate with `--count`

![crunch-rs generating a wordlist](docs/images/generate.png)

## Requirements

* [Rust](https://www.rust-lang.org/tools/install) 1.88 or newer (edition 2024)

## Installation

Download the `.deb`, `.rpm` or static tarball for your platform from the
[Releases](https://github.com/rangertaha/crunch-rs/releases) page:

```bash
sudo dpkg -i crunch-rs_0.1.0-1_amd64.deb
# or
sudo rpm -i crunch-rs-0.1.0-1.x86_64.rpm
```

From crates.io:

```bash
cargo install crunch-rs
```

From source:

```bash
git clone https://github.com/rangertaha/crunch-rs
cd crunch-rs
cargo build --release
```

## Usage

Every one- and two-character string over a charset:

```
$ crunch-rs 1 2 ab
a
b
aa
ab
ba
bb
```

A pattern with literal text and a trailing digit:

```
$ crunch-rs 0 0 -t pass%
pass0
pass1
...
pass9
```

Check the size before generating:

![crunch-rs printing a count estimate](docs/images/count.png)

Permutations of words:

```
$ crunch-rs -p cat dog
catdog
dogcat
```

Write to a file, split into 1 MB parts:

```
$ crunch-rs 1 6 abc -b 1mb -o out
```

Output goes to stdout (or the file), errors to stderr. Ctrl-C (SIGINT) or
SIGTERM stops a run between two lines and flushes what was generated, so
`-o` and split files end on a whole line; the exit status is the usual 130
or 143.

## Compared with the original

This is a clean-room reimplementation. It was written from the public
[crunch man page](https://linux.die.net/man/1/crunch) and behavior, not from the
original source. The comparison script runs both binaries on the same input and
diffs the output:

```bash
make compare
```

Charset and pattern output matches the original byte for byte (7 of 7 cases in
`scripts/compare.sh`). Three differences are intentional:

* Permutations (`-p`) produce the same set in a different order (Heap's algorithm).
* The symbol set (`^`) uses a different set of characters.
* With `-t`, `-d` limits runs at every position; crunch applies a plain `-d N`
  only to `@` positions.

Side by side on the same pattern:

| crunch-rs | crunch (original) |
|---|---|
| ![crunch-rs](docs/images/rs-pattern.png) | ![original crunch](docs/images/orig-pattern.png) |

## Documentation

The docs site at https://rangertaha.github.io/crunch-rs/ goes live once the
repository is public and Pages publishes. See also
[CONTRIBUTING.md](CONTRIBUTING.md) and the [CHANGELOG](CHANGELOG.md).

## TODO

* Named character sets (like a charset list file)
* Resume from a saved position
* Per-placeholder duplicate limits
