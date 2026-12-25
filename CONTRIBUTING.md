# Contributing

Thanks for taking a look. Bug reports and small focused pull requests are welcome.

## Build and test

```bash
make build        # cargo build --release
make test         # unit and integration tests
make e2e          # end-to-end tests against the built binary
make compare      # black-box diff against the original crunch (if installed)
```

You can also run the tools directly:

```bash
cargo test
cargo run -- 1 3 abc
```

## Code style

Run these before opening a pull request:

```bash
cargo fmt
cargo clippy --all-targets -- -D warnings
```

Keep pull requests small and focused on one change. Update CHANGELOG.md when the
change is user-facing.

## Clean-room rule

This is a clean-room reimplementation. Do not copy or translate code or data
from the original GPL tool (crunch). Work from public docs and the man page and
compare behavior only, as a black box. The comparison script runs both binaries
on the same input and diffs the output; it never reads the original's source.

## Releases

1. Bump `version` in `Cargo.toml` and add a section to `CHANGELOG.md`.
2. Commit.
3. Tag `vX.Y.Z` (matching the Cargo.toml version) and push the tag.
4. Start the release: `gh workflow run release.yml --ref vX.Y.Z`

The release workflow builds the `.deb`, `.rpm` and a
static tarball and attaches them to a GitHub Release.

## Code of conduct

This project follows the [Code of Conduct](CODE_OF_CONDUCT.md).
