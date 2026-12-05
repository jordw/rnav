//go:build !windows

package store

import (
	"os"
	"syscall"
)

// mapReadOnly maps the first size bytes of f read-only. The returned
// release func must be called once the caller is done with data; data
// must not be used after that.
func mapReadOnly(f *os.File, size int) (data []byte, release func(), err error) {
	data, err = syscall.Mmap(int(f.Fd()), 0, size, syscall.PROT_READ, syscall.MAP_PRIVATE)
	if err != nil {
		return nil, nil, err
	}
	return data, func() { _ = syscall.Munmap(data) }, nil
}
