package ondemand

import (
	"crypto/sha256"
	"encoding/hex"
	"os"
	"path/filepath"
)

// HomeRnavDir returns the per-repo rnav data directory under ~/.rnav/repos/.
// The directory is keyed by a hash of the absolute repo root path plus the
// basename for human readability: ~/.rnav/repos/<hash12>_<basename>/
// Creates the directory if it doesn't exist.
// Respects RNAV_HOME env var as an override for the base directory.
// Falls back to <root>/.rnav/ if the home directory is unavailable, or the
// chosen directory can't be created or written (a read-only $HOME): without the
// fallback the plan cache and index silently never persist.
func HomeRnavDir(repoRoot string) string {
	abs, err := filepath.Abs(repoRoot)
	if err != nil {
		abs = repoRoot
	}
	// Resolve symlinks so /tmp → /private/tmp (macOS) produces a stable key.
	if resolved, err := filepath.EvalSymlinks(abs); err == nil {
		abs = resolved
	}

	var base string
	if override := os.Getenv("RNAV_HOME"); override != "" {
		base = override
	} else if home, err := os.UserHomeDir(); err == nil {
		base = filepath.Join(home, ".rnav")
	} else {
		return repoRnavDir(abs) // containers, no home dir
	}

	h := sha256.Sum256([]byte(abs))
	key := hex.EncodeToString(h[:])[:12] + "_" + filepath.Base(abs)
	dir := filepath.Join(base, "repos", key)
	if !writableDir(dir) {
		return repoRnavDir(abs)
	}

	// Write breadcrumb for human identification of repo dirs
	breadcrumb := filepath.Join(dir, "root.txt")
	if _, err := os.Stat(breadcrumb); err != nil {
		os.WriteFile(breadcrumb, []byte(abs+"\n"), 0600)
	}
	return dir
}

// repoRnavDir is the in-repo fallback, <root>/.rnav/ (git-ignored).
func repoRnavDir(abs string) string {
	dir := filepath.Join(abs, ".rnav")
	os.MkdirAll(dir, 0700)
	return dir
}

// writableDir creates dir if needed and reports whether a file can be written
// in it.
func writableDir(dir string) bool {
	if err := os.MkdirAll(dir, 0700); err != nil {
		return false
	}
	f, err := os.CreateTemp(dir, ".probe-*")
	if err != nil {
		return false
	}
	name := f.Name()
	f.Close()
	os.Remove(name)
	return true
}
