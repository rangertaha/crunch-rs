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

Generates wordlists from a character set and a length range, from a pattern, or from permutations of given words. Output is streamed, so the whole list is never held in memory. It takes crunch's command line, so scripts written for crunch work with it (see [Compatibility with crunch](#compatibility-with-crunch)).

![crunch-rs generating wordlists from a charset, a pattern and permutations](docs/images/demo.gif)

* Min and max length over a character set (default a-z)
* Patterns with `-t`: @ lowercase, , uppercase, % digits, ^ symbols, other characters literal; a charset for each placeholder, and `-l` to take placeholders literally
* Named charsets from a charset list file such as crunch's `charset.lst` (`-f`)
* Permutations of given words (`-p`) or of a file's lines (`-q`)
* Start (`-s`) and end (`-e`) strings, inverted order (`-i`), duplicate-character limits per placeholder (`-d`)
* Output to a file, or with `-o START` to parts split by lines (`-c`) or size (`-b`), compressed with `-z` and resumed with `-r`
* Print the line count and size estimate with `--count`

## Requirements

* [Rust](https://www.rust-lang.org/tools/install) 1.88 or newer (edition 2024)

## Installation

Download the `.deb`, `.rpm` or tarball for x86_64 or aarch64 from the
[Releases](https://github.com/rangertaha/crunch-rs/releases) page. All of them
hold a static binary, so they install on any distribution release.

```bash
sudo dpkg -i crunch-rs_0.1.0-1_amd64.deb      # or _arm64.deb
# or
sudo rpm -i crunch-rs-0.1.0-1.x86_64.rpm      # or .aarch64.rpm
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

A charset for each placeholder, in the order @ , % ^ (+ keeps the default):

```
$ crunch-rs 3 3 abc + 123 '!@#' -t @%^
a1!
a1@
...
c3#
```

A named charset from crunch's list:

```
$ crunch-rs 1 8 -f /usr/share/crunch/charset.lst mixalpha-numeric-all-space -o wordlist.txt
```

Write to parts of at most 1 MB, named after their first and last lines, and
compress each one:

```
$ crunch-rs 1 6 abcdefgh -b 1mb -o START -z gzip
$ ls
a-ddbgeb.txt.gz  ddbgec-hgagfc.txt.gz  hgagfd-hhhhhh.txt.gz
```

Output goes to stdout (or the file), errors to stderr. Ctrl-C (SIGINT) or
SIGTERM stops a run between two lines and flushes what was generated, so
`-o` files and `-o START` parts end on a whole line; the exit status is the
usual 130 or 143. The same command with `-r` added carries on after the last
line written.

## Compatibility with crunch

This is a clean-room reimplementation. It was written from the public
[crunch man page](https://linux.die.net/man/1/crunch) and behavior, not from the
original source. It takes crunch 3.6's command line, so scripts and Debian's
autopkgtest for crunch (`crunch 4 4`, kept as an e2e test) work with it
unchanged. The comparison script runs both binaries on the same input and diffs
the output and the files written:

```bash
make compare
```

Output matches the original byte for byte in 61 of the 64 cases of
`scripts/compare.sh`, which cover every option and rerun all 20 examples of
crunch's man page and the sample charset file from crunch's source. The other 3
are differences by design, listed below.

| crunch | crunch-rs |
|---|---|
| `min max [charset]` | same, with up to four charsets for @ , % ^ and `+` for a default |
| `-b number[type]` | same (`--size`): with `-o START`, a size per part; ignored with a warning otherwise |
| `-c number` | same (`--lines`): with `-o START`, lines per part; otherwise stop after that many lines |
| `-d numbersymbol` | same (`--dupes`): `-d 2`, `-d 2@`, `-d 1%`, repeatable |
| `-e string` | same (`--end`) |
| `-f file name...` | same (`--charset-file`), up to four names for @ , % ^ |
| `-i` | same (`--invert`) |
| `-l string` | same (`--literal`) |
| `-m` | not supported: crunch merged it into `-p`; an error says to use `-p` |
| `-o file`, `-o START` | same (`--output`) |
| `-p charset`, `-p word...` | same (`--permute`) |
| `-q file` | same (`--permute-file`) |
| `-r` | same (`--resume`), and also for a plain `-o file` |
| `-s startblock` | same (`--start`) |
| `-t pattern` | same (`--pattern`); not together with `-p`, which is an error |
| `-u` | accepted, does nothing |
| `-z gzip\|bzip2\|lzma\|7z` | same (`--compress`), running the same external programs (`xz` for lzma) |
| `--stdout` (in the man page's examples) | accepted, does nothing |

Differences:

* No size preamble on stderr and no 3 second pause before starting. Use
  `--count` to see the size first.
* With `-o START`, `-c N` parts hold exactly N lines (crunch puts the
  remainder in with the last full part), and `-b` parts never go over the
  size (crunch lets each part go one line over).
* With `-r`, the lines already in `START` count towards its `-c` or `-b`.
* A `/` in an `-o START` part name is written as `%2F` (crunch writes a
  space).
* `-t` together with `-p` is an error. crunch's man page has it as example 14,
  where crunch drops the pattern's literal characters (`-t ddd@@ -p dog cat bird`
  gives `birdcatdogaa` and so on).
* Options may come in any order, including the charsets, and an unknown option
  is an error rather than being ignored. `-d N,`, `-d N%` and `-d N^` need `-t`.
* `-o START` may also be `DIR/START`, `-r` also works with a plain `-o file`,
  and min and max may be left out with `-t`, `-p` and `-q`.

### Metrics

Original project: [crunch on SourceForge](https://sourceforge.net/projects/crunch-wordlist/),
GPL-2.0. Latest release 3.6 on 2014-05-17, which is also the date of the last
commit in its git repository; 3 open bugs and 19 other open tickets; not
archived (SourceForge project page, REST API and git). The comparison ran
against the crunch installed here, Kali's 3.6-3.1: the Debian package with 3
patches over upstream 3.6 (spelling in messages, the man page and the
Makefile), none of which changes the generated output (salsa.debian.org/debian/crunch).

Measured with `make bench` (`scripts/benchmark.sh`) on an Intel N95 x86_64
laptop (4 cores, 16 GB), Linux 6.16. Times are the median of 5 runs (20 for
start-up), memory is the highest cgroup `memory.peak` of those runs, and
output goes to `/dev/null`. crunch-rs is the host release build.

crunch prints its size preamble and then sleeps about 3 seconds before it
writes anything. The "1 1 a" row measures that on a one-line run (3.02 s), and
the "without the pause" column takes it off crunch's times, so the speed-up
there compares only the generating.

| | crunch 3.6 | crunch, without the pause | crunch-rs 0.1.0 | Speed-up (without the pause) | Peak memory, crunch / crunch-rs |
|---|---:|---:|---:|---:|---:|
| Output match (`make compare`) | | | 61 of 64 the same, 3 differ by design | | |
| Man page examples | | | 19 of 22 the same, 3 differ by design | | |
| Options covered | | | 15 of 16 (all but `-m`) | | |
| Start-up (`crunch-rs --version`, crunch's usage) | 6.3 ms | | 5.7 ms | 1.1x | 0.5 / 0.8 MB |
| One line: `1 1 a` (the pause) | 3025 ms | | 6.0 ms | | 0.7 / 1.0 MB |
| Charset: `6 6 abcdefghijklmnop` (16.8M lines, 117 MB) | 4866 ms | 1841 ms | 865 ms | 5.6x (2.1x) | 0.5 / 0.8 MB |
| Pattern: `-t @@@%%%` (17.6M lines, 123 MB) | 5435 ms | 2410 ms | 1608 ms | 3.4x (1.5x) | 0.5 / 1.0 MB |
| Permutations: `-p abcdefghij` (3.6M lines, 40 MB) | 5137 ms | 2112 ms | 360 ms | 14.3x (5.9x) | 0.5 / 0.8 MB |
| Duplicate limit: `5 5 -d 1@` (10.2M lines, 61 MB) | 4257 ms | 1232 ms | 737 ms | 5.8x (1.7x) | 0.5 / 0.8 MB |
| Split files: `5 5 -b 10mb -o START` (71 MB in 8 files) | 5882 ms | 2857 ms | 789 ms | 7.5x (3.6x) | 70.8 / 71.2 MB |
| Binary size, stripped | 58 KB, plus libc (2.0 MB) and libm (1.1 MB) | | 1.6 MB with glibc; 1.6 MB static musl as released | | |

Both stream their output, so memory stays under about 1 MB whatever the size
of the list; crunch uses a little less. In the split-files row the 71 MB is the
page cache of the files written, which the cgroup counts, not the programs'
own memory. crunch's binary is much smaller since it links the system C
library; the released crunch-rs binary is static.

<details>
<summary>Options of crunch 3.6 (from its man page) and what crunch-rs does with them</summary>

All of `-b -c -d -e -f -i -l -o -p -q -r -s -t -u -z` are supported (see the
table above). Not covered: `-m`, which crunch itself merged into `-p`;
crunch-rs gives an error that says to use `-p`.

</details>

Side by side on the same pattern:

| crunch-rs | crunch (original) |
|---|---|
| ![crunch-rs](docs/images/rs-pattern.png) | ![original crunch](docs/images/orig-pattern.png) |

## Documentation

The docs site at https://rangertaha.github.io/crunch-rs/ goes live once the
repository is public and Pages publishes. See also
[CONTRIBUTING.md](CONTRIBUTING.md) and the [CHANGELOG](CHANGELOG.md).
