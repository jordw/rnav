//go:build !windows

package atomic

// renameRetryable: outside Windows a rename never fails because the
// target is open, so nothing is retried.
func renameRetryable(error) bool { return false }
