# rnav — build & self-hosting install.
#
# `make install` builds the binary onto PATH and then writes rnav's agent
# instructions into ~/.claude/CLAUDE.md (the hash-versioned managed block that
# teaches an agent session to route file ops through rnav). `make uninstall`
# reverses both. Override the install dir with BIN=... (default ~/.local/bin).

BIN ?= $(HOME)/.local/bin

.PHONY: build install uninstall instructions test

build:
	go build -o rnav .

install: build
	mkdir -p "$(BIN)"
	install -m 0755 rnav "$(BIN)/rnav"
	"$(BIN)/rnav" install

instructions: build
	"$(BIN)/rnav" install

uninstall:
	-"$(BIN)/rnav" install --uninstall
	rm -f "$(BIN)/rnav"

test:
	go test ./...
