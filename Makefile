# rnav — build & self-hosting install.
#
# `make install` builds the binary onto PATH and then writes rnav's agent
# instructions into ~/.claude/CLAUDE.md — and, when a ~/.codex directory exists,
# into ~/.codex/AGENTS.md too — the hash-versioned managed block that teaches an
# agent session to route file ops through rnav. `make uninstall` reverses it
# all. Override the install dir with BIN=... (default ~/.local/bin).

BIN ?= $(HOME)/.local/bin
VERSION ?= $(shell git describe --tags --always --dirty 2>/dev/null)
LDFLAGS := -X main.version=$(VERSION)

.PHONY: build install uninstall instructions test

build:
	go build -ldflags "$(LDFLAGS)" -o rnav .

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
	go test ./...

# The Lean model of the edit core (spec/README.md). Needs elan; rnav's own
# build and tests don't. `editcore-rs` regenerates the Rust crate
# (rust/crates/editcore/leanto) from it, `editcore-rs-check` fails if the
# committed Rust is stale; `editcore`/`editcore-check` do the same for the Go
# (internal/editcore) until Go is deleted. `spec-check` checks every spec is
# proved with no sorry and no non-standard axiom.
.PHONY: editcore editcore-check editcore-rs editcore-rs-check spec-check

editcore-rs:
	rust/crates/editcore/gen.sh

editcore-rs-check:
	rust/crates/editcore/gen.sh --check

editcore:
	scripts/gen-editcore.sh

editcore-check:
	scripts/gen-editcore.sh --check

spec-check:
	cd spec && lake build && lake exe leanto check Specs Proofs
