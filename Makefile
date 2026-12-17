.PHONY: all install install-dev

all:
	cargo build --release --locked --manifest-path tui/Cargo.toml --target-dir tui/target

install: all
	sh tui/install.sh

install-dev: all
	sh tui/install.sh link
