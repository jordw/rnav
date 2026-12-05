package atomic

import (
	"os"
	"time"
)

// Rename moves oldpath over newpath like os.Rename. On Windows a
// replace fails while another process (an editor, a virus scanner,
// a concurrent rnav reading the index) holds newpath open without
// FILE_SHARE_DELETE; those failures are transient, so Rename retries
// them with backoff for about a second before giving up. Elsewhere it
// is a plain os.Rename.
func Rename(oldpath, newpath string) error {
	return renameRetry(oldpath, newpath, os.Rename, renameRetryable, time.Sleep)
}

// renameBackoff is the wait before each retry; ~1s in total.
var renameBackoff = []time.Duration{
	10 * time.Millisecond, 20 * time.Millisecond, 40 * time.Millisecond,
	80 * time.Millisecond, 150 * time.Millisecond, 300 * time.Millisecond,
	400 * time.Millisecond,
}

// renameRetry is Rename with its OS dependencies injected so the retry
// policy is testable on any platform.
func renameRetry(oldpath, newpath string, rename func(string, string) error,
	retryable func(error) bool, sleep func(time.Duration)) error {
	err := rename(oldpath, newpath)
	for _, d := range renameBackoff {
		if err == nil || !retryable(err) {
			return err
		}
		sleep(d)
		err = rename(oldpath, newpath)
	}
	return err
}
