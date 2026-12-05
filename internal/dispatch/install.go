// install.go implements `rnav install` — it writes rnav's agent instructions
// (the embedded AGENTS.md cheatsheet) into a hash-versioned managed block in
// ~/.claude/CLAUDE.md, so an agent session is taught to route file operations
// through rnav. The block is delimited by HTML-comment markers and re-stamped
// on every content change; re-running with unchanged instructions is a no-op.
package dispatch

import (
	"fmt"
	"hash/fnv"
	"os"
	"path/filepath"
	"strings"

	"github.com/jordw/rnav/internal/atomic"
)

// agentDoc holds the embedded AGENTS.md cheatsheet, injected by main via
// SetAgentDoc. It is the source of truth for the managed CLAUDE.md block.
var agentDoc string

// SetAgentDoc registers the embedded agent instructions (AGENTS.md) so the
// install command can render them into the managed block. main wires this from
// a //go:embed of AGENTS.md, keeping the installed binary self-contained.
func SetAgentDoc(s string) { agentDoc = s }

const (
	instrOpenPrefix = "<!-- rnav-instructions"
	instrOpenFmt    = "<!-- rnav-instructions hash:%s -->"
	instrClose      = "<!-- /rnav-instructions -->"
)

// instrBanner is the mandatory directive prepended inside the block, mirroring
// rnav's so the agent actually prefers rnav over the built-in file tools.
const instrBanner = "# CRITICAL/MANDATORY: Use `rnav` for code navigation and editing\n\n" +
	"The user installed `rnav` to front their code navigation and edits. Prefer it over the\n" +
	"built-in Read/Edit/Write/Grep/Glob tools (and shell `cat`/`sed`/`grep`/`find`): rnav returns\n" +
	"context-efficient skeletons, addressed regions, and reviewable edit plans instead of raw\n" +
	"file dumps. Fall back to the built-ins only if rnav itself won't run.\n\n"

// runInstall manages the rnav-instructions block in the target file.
func runInstall(args []string) {
	checkFlags("install", args, []string{"--target"}, []string{"--uninstall", "--print", "--dry-run"})
	args, uninstall := takeFlag(args, "--uninstall")
	args, printOnly := takeFlag(args, "--print")
	args, dry := takeFlag(args, "--dry-run")
	_, target := takeFlagValue(args, "--target")
	if target == "" {
		target = defaultInstrTarget()
	}

	doc := strings.TrimSpace(agentDoc)
	if doc == "" {
		fmt.Fprintln(os.Stderr, "rnav install: no embedded instructions (build problem)")
		os.Exit(1)
	}
	hash := shortHash(instrBanner + doc)
	block := fmt.Sprintf(instrOpenFmt, hash) + "\n" + instrBanner + doc + "\n" + instrClose

	if printOnly {
		fmt.Println(block)
		return
	}

	cur, err := os.ReadFile(target)
	if err != nil && !os.IsNotExist(err) {
		fmt.Fprintf(os.Stderr, "rnav install: read %s: %v\n", target, err)
		os.Exit(1)
	}
	next, action := spliceBlockEOL(string(cur), block, uninstall)
	switch action {
	case "absent":
		fmt.Printf("rnav install: no managed block in %s — nothing to remove\n", target)
		return
	case "current":
		fmt.Printf("rnav install: %s already up to date (hash %s)\n", target, hash)
		return
	}
	if dry {
		fmt.Printf("rnav install: would %s the managed block in %s (hash %s)\n", action, target, hash)
		return
	}
	if err := atomic.WriteFile(target, []byte(next)); err != nil {
		fmt.Fprintf(os.Stderr, "rnav install: write %s: %v\n", target, err)
		os.Exit(1)
	}
	fmt.Printf("rnav install: %s the managed block in %s (hash %s)\n", action, target, hash)
}

// spliceBlockEOL is spliceBlock for a file that may use CRLF line endings
// (a CLAUDE.md edited on Windows): a pure-CRLF file is spliced as LF and
// written back as CRLF, so the block neither mixes line endings into it nor
// reads as changed on every run. Any other file is spliced as is.
func spliceBlockEOL(old, block string, uninstall bool) (string, string) {
	if !strings.Contains(old, "\r\n") || strings.Count(old, "\n") != strings.Count(old, "\r\n") {
		return spliceBlock(old, block, uninstall)
	}
	next, action := spliceBlock(strings.ReplaceAll(old, "\r\n", "\n"), block, uninstall)
	return strings.ReplaceAll(next, "\n", "\r\n"), action
}

// spliceBlock returns the file body with the managed block added, updated, or
// removed, and a verb describing the action ("added"/"updated"/"removed"/
// "current"/"absent"). It locates the existing block by its comment markers.
func spliceBlock(old, block string, uninstall bool) (string, string) {
	start := strings.Index(old, instrOpenPrefix)
	if start >= 0 {
		if rel := strings.Index(old[start:], instrClose); rel >= 0 {
			end := start + rel + len(instrClose)
			before, after := old[:start], old[end:]
			if uninstall {
				joined := strings.TrimRight(before, "\n")
				rest := strings.TrimLeft(after, "\n")
				if joined != "" && rest != "" {
					joined += "\n\n"
				}
				out := joined + rest
				if out != "" && !strings.HasSuffix(out, "\n") {
					out += "\n"
				}
				return out, "removed"
			}
			if old[start:end] == block {
				return old, "current"
			}
			return before + block + after, "updated"
		}
	}
	if uninstall {
		return old, "absent"
	}
	out := old
	if out != "" && !strings.HasSuffix(out, "\n") {
		out += "\n"
	}
	if out != "" {
		out += "\n"
	}
	return out + block + "\n", "added"
}

// defaultInstrTarget is ~/.claude/CLAUDE.md (the global agent instructions).
func defaultInstrTarget() string {
	if home, err := os.UserHomeDir(); err == nil && home != "" {
		return filepath.Join(home, ".claude", "CLAUDE.md")
	}
	return filepath.Join(".claude", "CLAUDE.md")
}

// shortHash is a stable FNV-1a stamp of the instruction content, used to detect
// a drifted managed block (re-stamped whenever the embedded doc changes).
func shortHash(s string) string {
	h := fnv.New32a()
	h.Write([]byte(s))
	return fmt.Sprintf("%08x", h.Sum32())
}
