package store

import (
	"encoding/binary"
	"os"
	"path/filepath"
	"syscall"

	"github.com/jordw/rnav/internal/codeindex/staleness"
	"github.com/jordw/rnav/internal/codeindex/walk"
)

// StatChanges reads the trigram file table and parallel-stats every
// indexed file to find modifications, deletions, and new files.
// Implemented on top of staleness.CheckWithDirMtimes — this function
// only converts the trigram on-disk format into a Snapshot and lets
// staleness do the diff. Costs ~66ms on a 93k-file repo (Linux kernel).
// Returns nil if no index exists.
func StatChanges(root, rnavDir string) *staleness.Diff {
	snap := snapshotFromTrigram(rnavDir)
	if snap == nil {
		return nil
	}
	return staleness.CheckWithDirMtimes(root, snap, walk.IsAlwaysIgnoredPath)
}

// snapshotFromTrigram mmaps the trigram index and parses the file
// table into a staleness.Snapshot. Returns nil when no index exists or
// the file is too small to contain even a v2 header.
func snapshotFromTrigram(rnavDir string) *staleness.Snapshot {
	f, err := os.Open(filepath.Join(rnavDir, TrigramFile))
	if err != nil {
		return nil
	}
	defer f.Close()
	fi, err := f.Stat()
	if err != nil || fi.Size() < int64(v2HeaderSize) {
		return nil
	}
	data, err := syscall.Mmap(int(f.Fd()), 0, int(fi.Size()),
		syscall.PROT_READ, syscall.MAP_PRIVATE)
	if err != nil {
		return nil
	}
	defer syscall.Munmap(data)

	h, err := ReadHeaderBytes(data)
	if err != nil || h.NumFiles == 0 {
		return nil
	}

	numFiles := int(h.NumFiles)
	snap := &staleness.Snapshot{Entries: make(map[string]staleness.Entry, numFiles)}
	ftData := data[h.FileTableOff:h.PostingOff]
	pos := 0
	for i := 0; i < numFiles; i++ {
		if pos+2 > len(ftData) {
			break
		}
		pathLen := int(binary.LittleEndian.Uint16(ftData[pos:]))
		pos += 2
		if pos+pathLen+16 > len(ftData) {
			break
		}
		p := string(ftData[pos : pos+pathLen])
		pos += pathLen
		mtime := int64(binary.LittleEndian.Uint64(ftData[pos:]))
		pos += 8
		size := int64(binary.LittleEndian.Uint64(ftData[pos:]))
		pos += 8
		snap.Entries[p] = staleness.Entry{Path: p, Mtime: mtime, Size: size}
	}
	if len(snap.Entries) == 0 {
		return nil
	}
	return snap
}

// isBinary returns true when the first 512 bytes of data contain a NUL.
// Used by build/patch paths to skip binary files.
func isBinary(data []byte) bool {
	check := data
	if len(check) > 512 {
		check = check[:512]
	}
	for _, b := range check {
		if b == 0 {
			return true
		}
	}
	return false
}
