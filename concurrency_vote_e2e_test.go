package main

import (
	"fmt"
	"path/filepath"
	"strings"
	"sync"
	"testing"
)

// voteEdits runs k plan-then-commit votes. step(i) gives the plan and the
// commit argv of vote i (a one-candidate ballot voted "1"). A vote another
// process overtook is refused (exit 1: "stale plan" when the tree moved
// between plan and commit, "splice failed" when it moved under the commit
// itself, or exit 2 when the other commit's backup copy was on disk and
// added candidates the mask does not cover) and is planned again. It returns how many landed, how many were
// refused, and anything else that went wrong.
func voteEdits(r *e2eRepo, k int, done string, step func(i int) (plan, commit []string)) (landed, refused int, bad []string) {
	for i := 0; i < k; {
		plan, commit := step(i)
		if code, out := r.rnav("", plan...); code != 0 {
			return landed, refused, append(bad, fmt.Sprintf("vote %d: %v: exit %d\n%s", i, plan, code, out))
		}
		code, out := r.rnav("", commit...)
		switch {
		case code == 0 && strings.Contains(out, done):
			i++
			landed++
		case code == 1 && (strings.Contains(out, "stale plan") || strings.Contains(out, "splice failed")):
			refused++
		case code == 2 && strings.Contains(out, "code candidates") && strings.Contains(out, "Nothing applied"):
			// The other process's commit had its backup and temp copies of
			// the file (.rnav-backup-*, .rnav-edit-*) on disk: a walk then
			// sees their candidates too, so the one-vote mask no longer
			// covers the ballot. Go and Rust alike; nothing was applied.
			refused++
		default:
			return landed, refused, append(bad, fmt.Sprintf("vote %d: %v: exit %d\n%s", i, commit, code, out))
		}
	}
	return landed, refused, nil
}

// Two processes voting on one file at once (Go and Rust alternating under
// RNAV_E2E_RUST): A renames VoteA<i> to VoteA<i+1>, B drops the line that
// holds DropB<i>, each through plan and a partial-vote commit, so each
// commit is checked against its plan in the plan cache. Every vote lands
// exactly once: no edit lost, none applied to a ballot the other process
// had moved, no plan cache entry left behind.
func TestConcurrent_VotesOnOneFile(t *testing.T) {
	const k = 10
	var b strings.Builder
	b.WriteString("package pkg\n\nvar VoteA0 = 0\n\n")
	for i := 0; i < k; i++ {
		fmt.Fprintf(&b, "var DropB%d = %d\n", i, i)
	}
	b.WriteString("\nvar Tail = 1\n")
	r := newE2ERepo(t, map[string]string{"go.mod": "module example.com/m\n\ngo 1.24\n", "pkg/v.go": b.String()})

	var wg sync.WaitGroup
	landed, refused := make([]int, 2), make([]int, 2)
	results := make([][]string, 2)
	wg.Add(2)
	go func() {
		defer wg.Done()
		landed[0], refused[0], results[0] = voteEdits(r, k, "committed 1/1", func(i int) ([]string, []string) {
			old, new := fmt.Sprintf("VoteA%d", i), fmt.Sprintf("VoteA%d", i+1)
			return []string{"plan", "rename", old, "--to", new}, []string{"commit", "rename", old, "--to", new, "1"}
		})
	}()
	go func() {
		defer wg.Done()
		landed[1], refused[1], results[1] = voteEdits(r, k, "dropped 1/1", func(i int) ([]string, []string) {
			m := fmt.Sprintf("DropB%d =", i)
			return []string{"plan", "drop", "--match", m}, []string{"commit", "drop", "--match", m, "1"}
		})
	}()
	wg.Wait()
	t.Logf("refused and re-voted: %d A, %d B", refused[0], refused[1])
	for _, bad := range results {
		for _, b := range bad {
			t.Error(b)
		}
	}
	want := fmt.Sprintf("package pkg\n\nvar VoteA%d = 0\n\nvar Tail = 1\n", k)
	if got := r.read("pkg/v.go"); got != want {
		t.Errorf("v.go after %d renames and %d drops reported landed:\n%s\nwant:\n%s", landed[0], landed[1], got, want)
	}
	if left, _ := filepath.Glob(filepath.Join(r.home, "repos", "*", "plans", "*")); len(left) > 0 {
		t.Errorf("plan cache entries left after every vote landed: %v", left)
	}
}
