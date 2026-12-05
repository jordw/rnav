// Package plancache persists a rename plan's fingerprint between the `plan` and
// `commit` commands so commit can verify — with no flag from the caller — that
// the tree hasn't moved since the ballot the agent voted on (docs/history.md §5.2).
//
// This is the safe-by-default half of the stale-plan guard: a positional vote
// mask only aligns if commit's re-derived plan matches the one the agent saw,
// and the agent shouldn't have to carry a fingerprint by hand for that to hold.
// Each entry is tiny (one fingerprint), keyed by the rename intent, written
// atomically under the repo's machine-local rnav dir, consumed on a successful
// commit, and swept after a short TTL so the directory stays empty in steady
// state.
//
// The cache is a convenience, never a correctness dependency: a miss makes
// commit ask for a re-plan (a pure, sub-second operation), never apply a stale
// vote. So an eviction costs one extra `plan`, not a wrong edit.
package plancache

import (
	"crypto/sha256"
	"encoding/hex"
	"os"
	"path/filepath"
	"strings"
	"time"

	"github.com/jordw/rnav/internal/atomic"
)

// TTL bounds how long a recorded plan is honored. A plan→commit round-trip takes
// seconds; an hour is generous slack for a paused agent while keeping abandoned
// plans from lingering. TTL is hygiene, not correctness: an older entry that
// still matches is still byte-aligned — it just gets swept rather than trusted.
const TTL = time.Hour

// Key is the stable cache key for a voted-edit intent: the intent kind
// ("rename", "drop") plus the same inputs that determine the plan (names,
// scope, round, and the substring mode), so `plan` and `commit` derive an
// identical key. Filesystem-safe (a hex digest).
func Key(kind, oldName, newName, scope, round string, substring bool) string {
	var b strings.Builder
	// NUL separators so distinct field splits can't collide (e.g. old="a",
	// new="bc" vs old="ab", new="c").
	b.WriteString(kind)
	b.WriteByte(0)
	b.WriteString(oldName)
	b.WriteByte(0)
	b.WriteString(newName)
	b.WriteByte(0)
	b.WriteString(scope)
	b.WriteByte(0)
	b.WriteString(round)
	b.WriteByte(0)
	if substring {
		b.WriteByte('S')
	}
	h := sha256.Sum256([]byte(b.String()))
	return hex.EncodeToString(h[:])[:16]
}

func plansDir(rnavDir string) string       { return filepath.Join(rnavDir, "plans") }
func entryPath(rnavDir, key string) string { return filepath.Join(plansDir(rnavDir), key) }

// Write records fingerprint for key and sweeps expired entries. A failure never
// risks a wrong edit — commit just finds no plan and asks for a re-plan — but
// that re-plan fails the same way, so the error is returned for the caller to
// report.
func Write(rnavDir, key, fingerprint string) error {
	err := atomic.WriteFile(entryPath(rnavDir, key), []byte(fingerprint))
	sweep(rnavDir)
	return err
}

// Lookup returns the recorded fingerprint for key, or ok=false if there is none
// or it has expired (older than TTL by file mtime). An expired entry is removed.
func Lookup(rnavDir, key string) (fingerprint string, ok bool) {
	p := entryPath(rnavDir, key)
	fi, err := os.Stat(p)
	if err != nil {
		return "", false
	}
	if time.Since(fi.ModTime()) > TTL {
		_ = os.Remove(p)
		return "", false
	}
	data, err := os.ReadFile(p)
	if err != nil {
		return "", false
	}
	return strings.TrimSpace(string(data)), true
}

// Consume removes the entry for key, called after a successful commit so the
// spent ballot doesn't linger. Best-effort; a no-op if the entry is absent.
func Consume(rnavDir, key string) {
	_ = os.Remove(entryPath(rnavDir, key))
}

// sweep removes entries older than TTL. Best-effort; keeps the dir near-empty in
// steady state (delete-on-consume handles the common path; this catches plans
// that were rendered but never committed).
func sweep(rnavDir string) {
	entries, err := os.ReadDir(plansDir(rnavDir))
	if err != nil {
		return
	}
	for _, e := range entries {
		if e.IsDir() {
			continue
		}
		info, err := e.Info()
		if err != nil {
			continue
		}
		if time.Since(info.ModTime()) > TTL {
			_ = os.Remove(filepath.Join(plansDir(rnavDir), e.Name()))
		}
	}
}
