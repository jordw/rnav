//go:build windows

package store

import (
	"io"
	"os"
)

// mapReadOnly reads the first size bytes of f into memory. Windows has
// no syscall.Mmap; a plain read keeps the same contract (the callers
// map, read and release within one function) without a dependency on
// golang.org/x/sys. Reading instead of mapping also leaves no section
// handle open that would block a concurrent rename over the file.
func mapReadOnly(f *os.File, size int) (data []byte, release func(), err error) {
	data = make([]byte, size)
	if _, err := io.ReadFull(io.NewSectionReader(f, 0, int64(size)), data); err != nil {
		return nil, nil, err
	}
	return data, func() {}, nil
}
