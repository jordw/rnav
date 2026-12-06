package main

import (
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"sync"
	"testing"
	"time"
)

// counterEdits runs k commits on one file, each turning "<key> = i" into
// "<key> = i+1". A commit may be refused (exit 1) when another process
// changed the file under it ("splice failed": nothing written); it is
// retried. It returns how many commits landed, how many were refused, and
// anything else that went wrong.
func counterEdits(r *e2eRepo, file, key string, k int) (landed, refused int, bad []string) {
	for i := 0; i < k; {
		code, out := r.rnav("", "commit", "replace", "--in", file,
			"--old", fmt.Sprintf("%s = %d\n", key, i), "--new", fmt.Sprintf("%s = %d\n", key, i+1))
		switch code {
		case 0:
			i++
			landed++
		case 1:
			if !strings.Contains(out, "splice failed") {
				return landed, refused, append(bad, fmt.Sprintf("edit %d of %s refused oddly: %s", i, file, out))
			}
			refused++
		default:
			return landed, refused, append(bad, fmt.Sprintf("edit %d of %s: exit %d\n%s", i, file, code, out))
		}
	}
	return landed, refused, nil
}

func counterFile(keys ...string) string {
	var b strings.Builder
	b.WriteString("package pkg\n\nvar (\n")
	for _, k := range keys {
		fmt.Fprintf(&b, "\t%s = 0\n", k)
	}
	b.WriteString(")\n")
	return b.String()
}

// Two processes committing to different files at the same time: every
// commit lands, nothing is lost.
func TestConcurrent_CommitsToDifferentFiles(t *testing.T) {
	files := goFiles(20)
	files["pkg/a.go"] = counterFile("A")
	files["pkg/b.go"] = counterFile("B")
	r := newE2ERepo(t, files)
	r.mustRnav("orient", "Func001") // build the index first

	const k = 12
	var wg sync.WaitGroup
	results := make([][]string, 2)
	for i, f := range []struct{ file, key string }{{"pkg/a.go", "A"}, {"pkg/b.go", "B"}} {
		wg.Add(1)
		go func() {
			defer wg.Done()
			_, _, results[i] = counterEdits(r, f.file, f.key, k)
		}()
	}
	wg.Wait()
	for _, bad := range results {
		for _, b := range bad {
			t.Error(b)
		}
	}
	if got, want := r.read("pkg/a.go"), counterFile("A"); got != strings.Replace(want, "A = 0", fmt.Sprintf("A = %d", k), 1) {
		t.Errorf("a.go:\n%s", got)
	}
	if got, want := r.read("pkg/b.go"), counterFile("B"); got != strings.Replace(want, "B = 0", fmt.Sprintf("B = %d", k), 1) {
		t.Errorf("b.go:\n%s", got)
	}
}

// Two processes editing different lines of ONE file at the same time: each
// commit either lands or is refused cleanly (and retried); no commit's edit
// is overwritten by the other's.
func TestConcurrent_CommitsToOneFile(t *testing.T) {
	files := goFiles(5)
	files["pkg/c.go"] = counterFile("A", "B")
	r := newE2ERepo(t, files)
	r.mustRnav("orient", "Func001")

	const k = 15
	var wg sync.WaitGroup
	landed, refused := make([]int, 2), make([]int, 2)
	results := make([][]string, 2)
	for i, key := range []string{"A", "B"} {
		wg.Add(1)
		go func() {
			defer wg.Done()
			landed[i], refused[i], results[i] = counterEdits(r, "pkg/c.go", key, k)
		}()
	}
	wg.Wait()
	t.Logf("refused and retried: %d A, %d B", refused[0], refused[1])
	for _, bad := range results {
		for _, b := range bad {
			t.Error(b)
		}
	}
	got := r.read("pkg/c.go")
	want := strings.NewReplacer("A = 0", fmt.Sprintf("A = %d", landed[0]), "B = 0", fmt.Sprintf("B = %d", landed[1])).Replace(counterFile("A", "B"))
	if got != want {
		t.Errorf("c.go after %d A and %d B commits reported landed (a lost edit?):\n%s", landed[0], landed[1], got)
	}
	if leftovers, _ := filepath.Glob(filepath.Join(r.root, "pkg", ".rnav-*")); len(leftovers) > 0 {
		t.Errorf("temp/backup files left behind: %v", leftovers)
	}
}

// A process committing while another keeps the index busy — incremental
// ticks after other files change, and full rebuilds — loses no edit, and
// the index ends up agreeing with the tree.
func TestConcurrent_CommitRacesIndexRebuild(t *testing.T) {
	files := goFiles(150)
	files["pkg/a.go"] = counterFile("A")
	r := newE2ERepo(t, files)
	r.mustRnav("orient", "Func001")
	dirs := r.rnavDirs()
	if len(dirs) != 1 {
		t.Fatalf("want one index dir under RNAV_HOME, have %v", dirs)
	}

	const k = 30
	done := make(chan struct{})
	churns := 0
	var bad []string
	var mu sync.Mutex
	report := func(s string) { mu.Lock(); bad = append(bad, s); mu.Unlock() }
	var wg sync.WaitGroup
	wg.Add(1)
	go func() { // the index churner
		defer wg.Done()
		for n := 0; ; n++ {
			select {
			case <-done:
				churns = n
				return
			default:
			}
			if n%2 == 0 {
				os.Remove(filepath.Join(dirs[0], "extractor-version")) // forces a full rebuild
			} else {
				f := fmt.Sprintf("pkg/f%03d.go", n%150)
				r.write(f, strings.Replace(r.read(f), "struct{ N int }", fmt.Sprintf("struct{ N int; M%d int }", n), 1))
			}
			for _, args := range [][]string{{"orient", "Func002"}, {"files", "Type003"}, {"refs", "Func004"}} {
				if code, out := r.rnav("", args...); code != 0 {
					report(fmt.Sprintf("rnav %v during commits: exit %d\n%s", args, code, out))
				}
			}
		}
	}()
	_, _, commitBad := counterEdits(r, "pkg/a.go", "A", k)
	// Then a new symbol, committed while the churn goes on.
	r.mustRnav("commit", "insert", "--after", "pkg/a.go", "--content", "\nfunc AddedLate() int { return A }\n")
	time.Sleep(200 * time.Millisecond)
	close(done)
	wg.Wait()
	t.Logf("%d index churns (full rebuilds and ticks) ran alongside %d commits", churns, k+1)
	for _, b := range append(commitBad, bad...) {
		t.Error(b)
	}
	if got := r.read("pkg/a.go"); !strings.Contains(got, fmt.Sprintf("A = %d\n", k)) || !strings.Contains(got, "func AddedLate()") {
		t.Errorf("a.go lost an edit:\n%s", got)
	}
	// The index agrees with the tree: the new symbol is found where it is,
	// and an old one still resolves.
	if out := r.mustRnav("orient", "AddedLate"); !strings.Contains(out, "pkg/a.go") {
		t.Errorf("orient AddedLate after the race:\n%s", out)
	}
	if out := r.mustRnav("orient", "Func149"); !strings.Contains(out, "pkg/f149.go") {
		t.Errorf("orient Func149 after the race:\n%s", out)
	}
	if out := r.mustRnav("files", "M1 int"); !strings.Contains(out, "pkg/f001.go") {
		t.Errorf("files 'M1 int' after the race:\n%s", out)
	}
}

// Two processes committing to one file with --verify, the check slow and
// writing a file of its own: each landed commit runs its check exactly once
// after its edit (exit 0, "verify: OK"), a refused one runs none, and no
// edit is lost. With RNAV_E2E_RUST, Go and Rust processes alternate.
func TestConcurrent_CommitsWithVerify(t *testing.T) {
	if _, err := exec.LookPath("sh"); err != nil {
		t.Skip("no sh on PATH for the .rnav/verify hook")
	}
	files := goFiles(3)
	files["pkg/c.go"] = counterFile("A", "B")
	files[".rnav/verify"] = "#!/bin/sh\nsleep 0.1\necho \"$RNAV_CHANGED_FILES\" >> checks.log\ngrep -q 'A = ' pkg/c.go\n"
	r := newE2ERepo(t, files)
	if err := os.Chmod(filepath.Join(r.root, ".rnav", "verify"), 0o755); err != nil {
		t.Fatal(err)
	}

	const k = 6
	var wg sync.WaitGroup
	landed, refused := make([]int, 2), make([]int, 2)
	bad := make([][]string, 2)
	for i, key := range []string{"A", "B"} {
		wg.Add(1)
		go func() {
			defer wg.Done()
			for n := 0; n < k; {
				code, out := r.rnav("", "commit", "replace", "--in", "pkg/c.go", "--verify",
					"--old", fmt.Sprintf("%s = %d\n", key, n), "--new", fmt.Sprintf("%s = %d\n", key, n+1))
				switch {
				case code == 0 && strings.Contains(out, "verify: OK (.rnav/verify)\n"):
					n++
					landed[i]++
				case code == 1 && strings.Contains(out, "splice failed") && !strings.Contains(out, "verify:"):
					refused[i]++
				default:
					bad[i] = append(bad[i], fmt.Sprintf("%s edit %d: exit %d\n%s", key, n, code, out))
					return
				}
			}
		}()
	}
	wg.Wait()
	t.Logf("refused and retried: %d A, %d B", refused[0], refused[1])
	for _, b := range append(bad[0], bad[1]...) {
		t.Error(b)
	}
	want := strings.NewReplacer("A = 0", fmt.Sprintf("A = %d", k), "B = 0", fmt.Sprintf("B = %d", k)).Replace(counterFile("A", "B"))
	if got := r.read("pkg/c.go"); got != want {
		t.Errorf("c.go lost an edit:\n%s", got)
	}
	if got := r.read("checks.log"); got != strings.Repeat("pkg/c.go\n", landed[0]+landed[1]) {
		t.Errorf("want one check per landed commit (%d), checks.log:\n%s", landed[0]+landed[1], got)
	}
}
