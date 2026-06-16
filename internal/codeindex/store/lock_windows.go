//go:build windows

package store

import "os"

// Windows lacks an unqualified flock equivalent; rnav parallel-agent
// usage is unix-only today. Stubs always succeed so behavior degrades
// to the pre-flock last-writer-wins shape rather than failing
// outright. Swap in a LockFileEx-backed implementation when Windows
// parallel-agent support lands.
func lockScopeFile(f *os.File) error { return nil }
func unlockScopeFile(f *os.File)     {}
