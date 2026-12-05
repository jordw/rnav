//go:build windows

package atomic

import (
	"errors"
	"syscall"
)

// Win32 errors a replace-by-rename returns while the target (or the
// source) is open in another process without FILE_SHARE_DELETE.
const (
	errorAccessDenied     syscall.Errno = 5
	errorSharingViolation syscall.Errno = 32
	errorLockViolation    syscall.Errno = 33
)

func renameRetryable(err error) bool {
	var errno syscall.Errno
	if !errors.As(err, &errno) {
		return false
	}
	switch errno {
	case errorAccessDenied, errorSharingViolation, errorLockViolation:
		return true
	}
	return false
}
