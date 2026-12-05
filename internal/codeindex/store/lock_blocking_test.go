package store

import (
	"path/filepath"
	"testing"
	"time"
)

// TestBlockingLocksWaitForHolder checks that both blocking locks
// (scope and full-rebuild tick) wait until the holder releases, and
// that the non-blocking tick lock fails while a blocking one is held.
func TestBlockingLocksWaitForHolder(t *testing.T) {
	for _, tc := range []struct {
		name    string
		acquire func(string) (func(), error)
	}{
		{"scope", acquireScopeLock},
		{"tick", acquireTickLockBlocking},
	} {
		t.Run(tc.name, func(t *testing.T) {
			rnavDir := filepath.Join(t.TempDir(), ".rnav")
			unlock1, err := tc.acquire(rnavDir)
			if err != nil {
				t.Fatal(err)
			}
			if tc.name == "tick" {
				if u, ok := acquireTickLock(rnavDir); ok {
					u()
					t.Fatal("non-blocking tick lock succeeded while held")
				}
			}
			got := make(chan time.Time, 1)
			go func() {
				unlock2, err := tc.acquire(rnavDir)
				if err != nil {
					t.Error(err)
					got <- time.Time{}
					return
				}
				got <- time.Now()
				unlock2()
			}()
			time.Sleep(100 * time.Millisecond)
			released := time.Now()
			unlock1()
			select {
			case at := <-got:
				if at.Before(released) {
					t.Fatal("second acquire did not wait for the holder")
				}
			case <-time.After(5 * time.Second):
				t.Fatal("second acquire never returned")
			}
		})
	}
}
