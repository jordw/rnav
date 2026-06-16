package walk

import (
	"os"
	"sync"
	"sync/atomic"
	"testing"
)

// Benchmarks compare RepoFiles vs walkPaths against a real
// repo specified via RNAV_BENCH_WALK_ROOT. Without that env var the
// benchmarks fall back to the rnav repo itself (small — useful for
// smoke-testing the harness, not for the actual measurement).
//
//	Example: RNAV_BENCH_WALK_ROOT=/Users/jordw/Documents/GitHub/linux \
//		go test ./internal/walk/ -bench=. -benchmem -benchtime=3x -run=^$
func benchRoot() string {
	if r := os.Getenv("RNAV_BENCH_WALK_ROOT"); r != "" {
		return r
	}
	cwd, _ := os.Getwd()
	return cwd
}

func BenchmarkRepoFiles_Sequential(b *testing.B) {
	root := benchRoot()
	b.ReportAllocs()
	for i := 0; i < b.N; i++ {
		var n int64
		_ = RepoFiles(root, func(path string) error {
			n++
			return nil
		})
		b.ReportMetric(float64(n), "files")
	}
}

func BenchmarkRepoFiles_Parallel(b *testing.B) {
	root := benchRoot()
	b.ReportAllocs()
	for i := 0; i < b.N; i++ {
		var n int64
		_ = walkPaths(root, func(path string) error {
			atomic.AddInt64(&n, 1)
			return nil
		})
		b.ReportMetric(float64(n), "files")
	}
}

// Verify both variants visit the same set of files (modulo order).
// Run with: RNAV_BENCH_WALK_ROOT=... go test ./internal/walk/ -run TestParity_Parallel
func TestParity_Parallel(t *testing.T) {
	root := os.Getenv("RNAV_BENCH_WALK_ROOT")
	if root == "" {
		t.Skip("set RNAV_BENCH_WALK_ROOT to a real repo to compare")
	}
	var seq []string
	if err := RepoFiles(root, func(p string) error {
		seq = append(seq, p)
		return nil
	}); err != nil {
		t.Fatal(err)
	}

	var (
		par []string
		mu  sync.Mutex
	)
	if err := walkPaths(root, func(p string) error {
		mu.Lock()
		par = append(par, p)
		mu.Unlock()
		return nil
	}); err != nil {
		t.Fatal(err)
	}

	if len(seq) != len(par) {
		t.Fatalf("count mismatch: sequential=%d parallel=%d", len(seq), len(par))
	}
	seqSet := make(map[string]struct{}, len(seq))
	for _, p := range seq {
		seqSet[p] = struct{}{}
	}
	missing := 0
	for _, p := range par {
		if _, ok := seqSet[p]; !ok {
			if missing < 5 {
				t.Errorf("parallel saw a file sequential didn't: %s", p)
			}
			missing++
		}
	}
	if missing > 0 {
		t.Fatalf("%d parallel-only files", missing)
	}
}
