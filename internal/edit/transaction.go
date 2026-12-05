package edit

import (
	"fmt"
	"os"
	"path/filepath"
	"runtime"
	"slices"
	"sort"

	"github.com/jordw/rnav/internal/atomic"
)

// pendingEdit represents a queued edit that has not yet been applied.
type pendingEdit struct {
	File        string
	StartByte   uint32
	EndByte     uint32
	Replacement string
	ExpectHash  string
	CloseGap    bool // a line deletion: also consume the blank lines after it
}

// Transaction collects multiple edits and applies them atomically per file.
type Transaction struct {
	edits []pendingEdit
}

// NewTransaction returns a new empty Transaction.
func NewTransaction() *Transaction {
	return &Transaction{}
}

// Add queues an edit to be applied when Commit is called. If expectHash is
// non-empty, the file's hash will be verified before any edits for that file
// are applied.
func (t *Transaction) Add(file string, startByte, endByte uint32, replacement, expectHash string) {
	t.edits = append(t.edits, pendingEdit{
		File:        file,
		StartByte:   startByte,
		EndByte:     endByte,
		Replacement: replacement,
		ExpectHash:  expectHash,
	})
}

// Commit applies all queued edits with per-file atomicity (write-to-temp
// + fsync + rename, then fsync the directory) and best-effort multi-file
// rollback on in-process errors.
//
// Edits are grouped by file and sorted in reverse byte-offset order so
// earlier offsets remain valid as later spans are replaced. All files are
// validated and transformed in memory first; each file is then written
// via a per-file temp + rename. If a write or hash revalidation fails
// partway through a multi-file commit, completed files are restored from
// in-process backups (also written as siblings in each file's directory).
//
// Limitation: not crash-atomic across files. A process kill or power
// loss between two successful per-file renames leaves the completed
// files mutated, the remaining files unchanged, and ".rnav-backup-*"
// files stranded next to the touched files. Callers needing all-or-
// nothing crash semantics across files must journal externally.
func (t *Transaction) Commit() error {
	// Group edits by file — by its real path: an edit addressed through a
	// symlink lands in the link's target (a temp+rename onto the link's own path
	// would replace the link with a regular-file copy), and two paths naming one
	// file are one group rather than two conflicting rewrites.
	grouped := make(map[string][]pendingEdit)
	for _, e := range t.edits {
		if real, err := filepath.EvalSymlinks(e.File); err == nil {
			e.File = real
		}
		grouped[e.File] = append(grouped[e.File], e)
	}
	// Hold every file's lock from the first read to the last rename: another
	// rnav process committing to one of them waits, then sees this commit's
	// result (and its hash check refuses an edit planned against the old text).
	files := make([]string, 0, len(grouped))
	for f := range grouped {
		files = append(files, f)
	}
	defer lockFiles(files)()

	// Phase 1: Read all files, validate hashes and spans, compute new contents.
	type fileResult struct {
		data     []byte
		mode     os.FileMode
		origHash string // hash of file content at Phase 1 read time
	}
	results := make(map[string]fileResult, len(grouped))

	for file, edits := range grouped {
		// Sort in reverse order by StartByte (last first) to preserve offsets.
		// At one offset the later-added edit is spliced first, so insertions
		// there land in the order they were added (and deterministically:
		// sort.Slice is not stable).
		slices.Reverse(edits)
		sort.SliceStable(edits, func(i, j int) bool {
			return edits[i].StartByte > edits[j].StartByte
		})

		data, err := os.ReadFile(file)
		if err != nil {
			return fmt.Errorf("transaction: read %s: %w", file, err)
		}

		// Verify hash from ALL edits that carry one (not just the first).
		got := HashBytes(data)
		for _, e := range edits {
			if e.ExpectHash != "" && e.ExpectHash != got {
				return fmt.Errorf("transaction: hash mismatch on %s: expected %s, got %s", file, e.ExpectHash, got)
			}
		}

		// Inserted text takes the file's own line ending (the file's existing
		// line endings are never converted).
		eol := LineEnding(data)
		for i := range edits {
			edits[i].Replacement = WithLineEnding(edits[i].Replacement, eol)
		}

		// Validate every span before touching anything: in range, and no two
		// overlapping (spliced in reverse order, an overlap would garble the
		// file). Sorted by descending start, an overlap always shows between
		// neighbours. Two pure insertions at one offset don't overlap.
		for i, e := range edits {
			if int(e.StartByte) > len(data) || int(e.EndByte) > len(data) || e.StartByte > e.EndByte {
				return fmt.Errorf("transaction: span [%d:%d] out of range for %s (len %d)", e.StartByte, e.EndByte, file, len(data))
			}
			if i == 0 {
				continue
			}
			next := edits[i-1]
			if e.EndByte > next.StartByte ||
				(e.StartByte == next.StartByte && (e.EndByte > e.StartByte || next.EndByte > next.StartByte)) {
				return fmt.Errorf("transaction: overlapping edits in %s: [%d:%d] and [%d:%d]; nothing written",
					file, e.StartByte, e.EndByte, next.StartByte, next.EndByte)
			}
		}

		// Apply all edits in-memory in reverse byte order.
		for i, e := range edits {
			sb, eb := e.StartByte, e.EndByte
			// A line deletion (AddDelete) consumes the blank lines after it so
			// the separator before the region is preserved but the gap after it
			// collapses. Only when the span is whole lines: a mid-line deletion
			// must keep its line break, or it would join two lines. It stops at
			// the next edit's start: past it the bytes are that edit's (already
			// spliced) text, and a blank line inserted there must survive.
			limit := len(data)
			if i > 0 {
				limit = int(edits[i-1].StartByte)
			}
			wholeLines := (sb == 0 || data[sb-1] == '\n') && eb > sb && data[eb-1] == '\n'
			if e.CloseGap && e.Replacement == "" && wholeLines {
				for {
					if int(eb) < limit && data[eb] == '\n' {
						eb++
					} else if int(eb)+1 < limit && data[eb] == '\r' && data[eb+1] == '\n' {
						eb += 2 // a blank CRLF line
					} else {
						break
					}
				}
			}
			data = append(data[:sb], append([]byte(e.Replacement), data[eb:]...)...)
		}

		fi, err := os.Stat(file)
		if err != nil {
			return fmt.Errorf("transaction: stat %s: %w", file, err)
		}
		results[file] = fileResult{data: data, mode: fi.Mode().Perm(), origHash: got}
	}

	// Phase 2: Write all files atomically using temp files + rename.
	// Track successfully written files for rollback on failure.
	var completed []written
	rollback := func(cause error) error { return restoreBackups(cause, completed) }

	for file, res := range results {
		// Save original content to a temp file for rollback.
		// Revalidate hash to close TOCTOU window: if an external process
		// modified the file between Phase 1 (read+validate) and now,
		// abort rather than silently overwriting their changes.
		origData, err := os.ReadFile(file)
		if err != nil {
			return rollback(fmt.Errorf("transaction: re-read %s for backup: %w", file, err))
		}
		revalidateHash := HashBytes(origData)
		if revalidateHash != res.origHash {
			return rollback(fmt.Errorf("transaction: file %s was modified externally between read and write (expected %s, got %s)", file, res.origHash, revalidateHash))
		}
		backupFile, err := os.CreateTemp(filepath.Dir(file), ".rnav-backup-*")
		if err != nil {
			return rollback(fmt.Errorf("transaction: create backup for %s: %w", file, err))
		}
		if _, err := backupFile.Write(origData); err != nil {
			backupFile.Close()
			os.Remove(backupFile.Name())
			return rollback(fmt.Errorf("transaction: write backup for %s: %w", file, err))
		}
		if err := backupFile.Sync(); err != nil {
			backupFile.Close()
			os.Remove(backupFile.Name())
			return rollback(fmt.Errorf("transaction: sync backup for %s: %w", file, err))
		}
		backupFile.Close()

		// Write new content via temp file + rename for crash safety
		tmpFile, err := os.CreateTemp(filepath.Dir(file), ".rnav-edit-*")
		if err != nil {
			os.Remove(backupFile.Name())
			return rollback(fmt.Errorf("transaction: create temp for %s: %w", file, err))
		}
		if _, err := tmpFile.Write(res.data); err != nil {
			tmpFile.Close()
			os.Remove(tmpFile.Name())
			os.Remove(backupFile.Name())
			return rollback(fmt.Errorf("transaction: write temp for %s: %w", file, err))
		}
		// fsync the new content before rename so a crash can't leave a
		// renamed-but-empty file (rename durable, contents not flushed).
		if err := tmpFile.Sync(); err != nil {
			tmpFile.Close()
			os.Remove(tmpFile.Name())
			os.Remove(backupFile.Name())
			return rollback(fmt.Errorf("transaction: sync temp for %s: %w", file, err))
		}
		tmpFile.Close()

		if err := os.Chmod(tmpFile.Name(), res.mode); err != nil {
			os.Remove(tmpFile.Name())
			os.Remove(backupFile.Name())
			return rollback(fmt.Errorf("transaction: chmod temp for %s: %w", file, err))
		}
		if err := atomic.Rename(tmpFile.Name(), file); err != nil {
			os.Remove(tmpFile.Name())
			os.Remove(backupFile.Name())
			return rollback(fmt.Errorf("transaction: rename temp to %s: %w", file, err))
		}
		// Best-effort: flush the directory entry so the rename survives a crash.
		syncDir(filepath.Dir(file))

		completed = append(completed, written{file: file, backup: backupFile.Name(), mode: res.mode})
	}

	// Phase 3: Clean up backup files (all writes succeeded).
	for _, w := range completed {
		os.Remove(w.backup)
	}

	return nil
}

// written is one file Commit has replaced, with the backup of its original.
type written struct {
	file   string
	backup string      // temp file holding original content
	mode   os.FileMode // original file permissions
}

// restoreBackups rolls back completed writes after cause. It tries every file:
// one failed restore doesn't stop the others. A restored file's backup is
// removed; a failed one's is kept and named so it can be restored by hand.
func restoreBackups(cause error, completed []written) error {
	failed := ""
	for _, w := range completed {
		orig, err := os.ReadFile(w.backup)
		if err != nil {
			failed += fmt.Sprintf("; read backup for %s: %v", w.file, err)
			continue
		}
		if err := os.WriteFile(w.file, orig, w.mode); err != nil {
			failed += fmt.Sprintf("; restore %s: %v (original kept in %s)", w.file, err, w.backup)
			continue
		}
		os.Remove(w.backup)
	}
	if failed != "" {
		return fmt.Errorf("%w (additionally, rollback failed: %s)", cause, failed[2:])
	}
	return cause
}

// syncDir flushes a directory's entries to disk so a completed rename
// survives a crash. Best-effort: some platforms/filesystems do not permit
// fsync on a directory handle, and a failure here only weakens durability,
// not correctness, so the error is intentionally ignored. On Windows it
// is a no-op: a directory handle cannot be flushed there, and NTFS
// journals the rename itself.
func syncDir(dir string) {
	if runtime.GOOS == "windows" {
		return
	}
	d, err := os.Open(dir)
	if err != nil {
		return
	}
	_ = d.Sync()
	d.Close()
}

// AddDelete queues a whole-line deletion that also closes the gap: blank lines
// immediately after the deleted span are consumed, so the separator before the
// deleted region survives but no double blank is left behind. A span that does
// not cover whole lines is deleted exactly, like Add with an empty replacement.
func (t *Transaction) AddDelete(file string, startByte, endByte uint32, expectHash string) {
	t.edits = append(t.edits, pendingEdit{
		File:       file,
		StartByte:  startByte,
		EndByte:    endByte,
		ExpectHash: expectHash,
		CloseGap:   true,
	})
}

// Preview returns a copy of all queued edits.
func (t *Transaction) Preview() []pendingEdit {
	out := make([]pendingEdit, len(t.edits))
	copy(out, t.edits)
	return out
}
