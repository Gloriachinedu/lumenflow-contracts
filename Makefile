NETWORK ?= local
WASM    := target/wasm32v1-none/release/lumenflow.wasm

.PHONY: build test lint deny deploy clean help

## build: compile the contract to WASM (release)
build:
	cargo build --target wasm32v1-none --release --package lumenflow

## test: run the full test suite
test:
	cargo test --all-features

## lint: run rustfmt check and clippy
lint:
	cargo fmt --all -- --check
	cargo clippy --all-targets --all-features -- -D warnings

## deny: check dependency licenses, advisories, bans and sources
deny:
	cargo deny check licenses advisories bans sources

## deploy: build and deploy to NETWORK (default: local)
deploy: build
	NETWORK=$(NETWORK) SOURCE_ACCOUNT=$(SOURCE_ACCOUNT) ./scripts/deploy.sh

## clean: remove build artifacts
clean:
	cargo clean

## help: print available targets
help:
	@grep -E '^## ' $(MAKEFILE_LIST) | sed 's/## //'