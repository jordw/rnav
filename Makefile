# rnav — build & self-hosting install.
#
# `make install` builds the binary onto PATH and then writes rnav's agent
# instructions into ~/.claude/CLAUDE.md — and, when a ~/.codex directory exists,
# into ~/.codex/AGENTS.md too — the hash-versioned managed block that teaches an
# agent session to route file ops through rnav. `make uninstall` reverses it
# all. Override the install dir with BIN=... (default ~/.local/bin).

BIN ?= $(HOME)/.local/bin
# go-only-begin
VERSION ?= $(shell git describe --tags --always --dirty 2>/dev/null)
LDFLAGS := -X main.version=$(VERSION)
# go-only-end

.PHONY: build install uninstall instructions test

build:
# go-only-begin
	go build -ldflags "$(LDFLAGS)" -o rnav .
# go-only-else
#	cd rust && cargo build --release --locked -p rnav
#	cp rust/target/release/rnav rnav
# go-only-end

install: build
	mkdir -p "$(BIN)"
	install -m 0755 rnav "$(BIN)/rnav"
	"$(BIN)/rnav" install
	@if [ -d "$(HOME)/.codex" ]; then "$(BIN)/rnav" install --target "$(HOME)/.codex/AGENTS.md"; fi

instructions: build
	"$(BIN)/rnav" install
	@if [ -d "$(HOME)/.codex" ]; then "$(BIN)/rnav" install --target "$(HOME)/.codex/AGENTS.md"; fi

uninstall:
	-"$(BIN)/rnav" install --uninstall
	-if [ -f "$(HOME)/.codex/AGENTS.md" ]; then "$(BIN)/rnav" install --uninstall --target "$(HOME)/.codex/AGENTS.md"; fi
	rm -f "$(BIN)/rnav"

test:
# go-only-begin
	go test ./...
# go-only-else
#	cd rust && cargo test --workspace --locked
#	scripts/rs-ci-diff --check
# go-only-end

# The Lean model of the edit core (spec/README.md). Needs elan; rnav's own
# build and tests don't. `editcore-rs` regenerates the Rust crate
# (rust/crates/editcore/leanto) from it, `editcore-rs-check` fails if the
# committed Rust is stale. `spec-check` checks every spec is proved with no
# sorry and no non-standard axiom.
# `editcore`/`editcore-check`: the same for the Go (internal/editcore).  go-only
.PHONY: editcore editcore-check editcore-rs editcore-rs-check spec-check  # go-only
.PHONY: editcore-rs editcore-rs-check spec-check

editcore-rs:
	rust/crates/editcore/gen.sh

editcore-rs-check:
	rust/crates/editcore/gen.sh --check

# go-only-begin
editcore:
	scripts/gen-editcore.sh

editcore-check:
	scripts/gen-editcore.sh --check
# go-only-end

spec-check:
	cd spec && lake build && lake exe leanto check Specs Proofs
