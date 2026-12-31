.PHONY: build check docs test

# hub --version prints $RELEASE_VERSION when set, else the newest hub-v
# tag from git describe, else Cargo.toml's version. See build.rs.
build:
	cargo build --locked --release --bin hub

# Plain cargo test and clippy's --all-targets both skip the drift tests,
# which Cargo.toml declares with test = false, so check names them.
check:
	cargo fmt --check
	cargo clippy --all-targets -- -D warnings
	cargo clippy --test drift -- -D warnings
	cargo test
	cargo test --test drift

# Rewrites each generated page under docs/ whose text changed. Keep
# docs in .PHONY, or make sees the docs/ folder and runs nothing.
docs:
	cargo run --quiet --bin docs

test:
	cargo test
