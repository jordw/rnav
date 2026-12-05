package atomic

import (
	"errors"
	"os"
	"path/filepath"
	"testing"
	"time"
)

var errBusy = errors.New("busy")

func TestRenameRetry_SucceedsAfterTransientFailures(t *testing.T) {
	calls := 0
	var slept time.Duration
	err := renameRetry("a", "b", func(string, string) error {
		calls++
		if calls < 4 {
			return errBusy
		}
		return nil
	}, func(err error) bool { return err == errBusy }, func(d time.Duration) { slept += d })
	if err != nil {
		t.Fatalf("err = %v", err)
	}
	if calls != 4 {
		t.Fatalf("calls = %d, want 4", calls)
	}
	if slept != 70*time.Millisecond {
		t.Fatalf("slept %v, want 70ms", slept)
	}
}

func TestRenameRetry_GivesUpAfterAboutASecond(t *testing.T) {
	calls := 0
	var slept time.Duration
	err := renameRetry("a", "b", func(string, string) error { calls++; return errBusy },
		func(error) bool { return true }, func(d time.Duration) { slept += d })
	if err != errBusy {
		t.Fatalf("err = %v, want errBusy", err)
	}
	if calls != len(renameBackoff)+1 {
		t.Fatalf("calls = %d", calls)
	}
	if slept < 900*time.Millisecond || slept > 1500*time.Millisecond {
		t.Fatalf("total backoff %v, want ~1s", slept)
	}
}

func TestRenameRetry_PermanentErrorNotRetried(t *testing.T) {
	calls := 0
	err := renameRetry("a", "b", func(string, string) error { calls++; return errBusy },
		func(error) bool { return false }, func(time.Duration) { t.Fatal("slept") })
	if err != errBusy || calls != 1 {
		t.Fatalf("err=%v calls=%d", err, calls)
	}
}

// TestRename_ReplacesOpenTarget replaces a file another handle holds
// open — the case that fails transiently on Windows.
func TestRename_ReplacesOpenTarget(t *testing.T) {
	dir := t.TempDir()
	src, dst := filepath.Join(dir, "src"), filepath.Join(dir, "dst")
	if err := os.WriteFile(src, []byte("new"), 0o600); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(dst, []byte("old"), 0o600); err != nil {
		t.Fatal(err)
	}
	f, err := os.Open(dst)
	if err != nil {
		t.Fatal(err)
	}
	done := make(chan struct{})
	go func() { time.Sleep(50 * time.Millisecond); f.Close(); close(done) }()
	if err := Rename(src, dst); err != nil {
		t.Fatal(err)
	}
	<-done
	got, _ := os.ReadFile(dst)
	if string(got) != "new" {
		t.Fatalf("dst = %q", got)
	}
}
