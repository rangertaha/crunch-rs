NAME := crunch-rs
VERSION := $(shell sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)

.PHONY: build test e2e compare deb rpm clean fmt clippy all

all: fmt clippy test e2e

build:
	cargo build --release --locked

fmt:
	cargo fmt --all -- --check

clippy:
	cargo clippy --all-targets --locked -- -D warnings

test:
	cargo test --locked

e2e:
	cargo test --locked --test e2e

compare: build
	bash scripts/compare.sh

deb: build
	cargo deb

rpm: build
	cargo generate-rpm

clean:
	cargo clean
