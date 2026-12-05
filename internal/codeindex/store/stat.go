package store

import (
	"encoding/binary"
	"os"
	"path/filepath"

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
	d, _ := statChanges(root, rnavDir)
	return d
}

// statChanges is StatChanges, also returning the directories to watch on the
// next scan (staleness.DirScan.Watch), which recordWalk persists. The scan
// lists only directories changed since the last recorded walk started.
func statChanges(root, rnavDir string) (*staleness.Diff, []string) {
	snap := snapshotFromTrigram(rnavDir)
	if snap == nil {
		return nil, nil
	}
	since, watched := readWalkStamp(rnavDir)
	f := walk.NewIgnoreFilter(root)
	scan := staleness.CheckWithDirMtimes(root, snap, staleness.DirOptions{
		IsIgnored: walk.IsAlwaysIgnoredPath,
		SkipDir:   func(rel string) bool { return f.SkipsDir(root, rel) },
		Since:     since,
		Watch:     watched,
	})
	d := scan.Diff
	// The scan finds new paths by listing directories, which also turns up
	// symlinks, gitignored and oversized files the walk never indexes. Keep only
	// what the walk would admit, or those paths read as "added" on every tick
	// and each tick rewrites the whole index.
	if d != nil && len(d.Added) > 0 {
		kept := d.Added[:0]
		for _, rel := range d.Added {
			if f.Admits(root, rel) {
				kept = append(kept, rel)
			}
		}
		d.Added = kept
	}
	return d, scan.Watch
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
	data, release, err := mapReadOnly(f, int(fi.Size()))
	if err != nil {
		return nil
	}
	defer release()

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
// isBinary is the walker's rule (a NUL in the first 8000 bytes), so the index
// and every content reader agree on what is binary.
//
// recordBinary: a binary file is still recorded in the file table, with no
// trigrams or symbols. Leaving it out made every staleness walk report it as
// newly added, and each such "change" rewrote the whole index: on linux that
// was a 770 MB write, ~7 s, once per walkTTL.
func isBinary(data []byte) bool { return walk.IsBinary(data) }
