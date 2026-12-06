package main

import (
	"fmt"
	"path/filepath"
	"strings"
	"sync"
	"testing"
)

// setCounter runs k `commit set`s on one JSON key, each writing i+1. A
// commit refused because the other process changed the file first
// ("splice failed") is retried.
func setCounter(r *e2eRepo, file, key string, k int) (landed, refused int, bad []string) {
	for i := 0; i < k; {
		code, out := r.rnav("", "commit", "set", file, key, fmt.Sprint(i+1))
		switch {
		case code == 0:
			i++
			landed++
		case code == 1 && strings.Contains(out, "splice failed"):
			refused++
		default:
			return landed, refused, append(bad, fmt.Sprintf("set %s=%d: exit %d\n%s", key, i+1, code, out))
		}
	}
	return landed, refused, nil
}

// Two processes setting different keys of ONE JSON file at the same time
// (with RNAV_E2E_RUST, Go and Rust processes interleaved): each set lands
// or is refused cleanly by the hash guard and retried; neither overwrites
// the other's value with a stale copy.
func TestConcurrent_SetsToOneFile(t *testing.T) {
	files := goFiles(3)
	files["cfg/c.json"] = "{\n  \"A\": 0,\n  \"B\": 0\n}\n"
	r := newE2ERepo(t, files)

	const k = 15
	var wg sync.WaitGroup
	landed, refused := make([]int, 2), make([]int, 2)
	results := make([][]string, 2)
	for i, key := range []string{"A", "B"} {
		wg.Add(1)
		go func() {
			defer wg.Done()
			landed[i], refused[i], results[i] = setCounter(r, "cfg/c.json", key, k)
		}()
	}
	wg.Wait()
	t.Logf("refused and retried: %d A, %d B", refused[0], refused[1])
	for _, bad := range results {
		for _, b := range bad {
			t.Error(b)
		}
	}
	if got, want := r.read("cfg/c.json"), fmt.Sprintf("{\n  \"A\": %d,\n  \"B\": %d\n}\n", k, k); got != want {
		t.Errorf("c.json (a lost set?):\n%s", got)
	}
	if leftovers, _ := filepath.Glob(filepath.Join(r.root, "cfg", ".rnav-*")); len(leftovers) > 0 {
		t.Errorf("temp/backup files left behind: %v", leftovers)
	}
}
