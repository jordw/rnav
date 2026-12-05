// Package rpath holds rnav's one rule for paths: every repo-relative path
// inside rnav — in memory, in the index, in the plan cache and in output — is
// slash-separated, as git prints them. OS-native separators appear only at
// the boundary: an absolute path handed to the OS, or a path the user typed
// (which may use backslashes on Windows; FromUser normalizes it).
//
// The package path is for slash paths; use path (not path/filepath) for Dir,
// Base, Join and Match on a repo-relative path.
package rpath

import (
	"path"
	"path/filepath"
	"strings"
)

// Rel is filepath.Rel(root, target) in slash form.
func Rel(root, target string) (string, error) {
	r, err := filepath.Rel(root, target)
	if err != nil {
		return "", err
	}
	return filepath.ToSlash(r), nil
}

// Abs joins a repo-relative slash path onto root as an OS path.
func Abs(root, rel string) string {
	return filepath.Join(root, filepath.FromSlash(rel))
}

// FromUser normalizes a path the user typed to slash form: on Windows both
// `internal\plan` and `internal/plan` mean the same directory. Elsewhere a
// backslash is an ordinary file-name byte and is kept.
func FromUser(p string) string {
	return fromUser(p, filepath.Separator)
}

func fromUser(p string, sep byte) string {
	if sep == '\\' {
		return strings.ReplaceAll(p, `\`, "/")
	}
	return p
}

// Clean is path.Clean for a repo-relative path given in either form.
func Clean(p string) string {
	return path.Clean(FromUser(p))
}

// Under reports whether the slash path rel is scope itself or lies beneath
// it. An empty or "." scope contains everything.
func Under(rel, scope string) bool {
	scope = strings.TrimSuffix(scope, "/")
	if scope == "" || scope == "." {
		return true
	}
	return rel == scope || strings.HasPrefix(rel, scope+"/")
}
