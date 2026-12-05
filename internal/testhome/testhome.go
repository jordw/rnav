// Package testhome keeps a test binary's rnav data out of the real home: by
// default rnav keeps an index and plan cache per repository under
// ~/.rnav/repos, and tests that run rnav over throwaway repositories would
// leave a directory there for each one.
//
//	func TestMain(m *testing.M) { testhome.Main(m) }
package testhome

import (
	"fmt"
	"os"
	"testing"
)

// Main runs the package's tests with RNAV_HOME set to a temporary directory
// (inherited by any rnav process a test starts), removed afterwards. An
// RNAV_HOME already in the environment, even empty, is left alone: a test
// that re-runs its own binary as rnav chose that child's RNAV_HOME (and HOME)
// itself. A test can still set either with t.Setenv.
func Main(m *testing.M) {
	os.Exit(run(m))
}

func run(m *testing.M) int {
	if _, set := os.LookupEnv("RNAV_HOME"); set {
		return m.Run()
	}
	dir, err := os.MkdirTemp("", "rnav-test-home-")
	if err != nil {
		fmt.Fprintln(os.Stderr, "testhome:", err)
		return 1
	}
	defer os.RemoveAll(dir)
	if err := os.Setenv("RNAV_HOME", dir); err != nil {
		fmt.Fprintln(os.Stderr, "testhome:", err)
		return 1
	}
	return m.Run()
}
