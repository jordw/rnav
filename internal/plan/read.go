package plan

import (
	"errors"
	"io/fs"
	"os"

	"github.com/jordw/rnav/internal/edit"
)

// readFile is the raw read under readSource. A variable so tests can stand in
// for another process changing the file around the read.
var readFile = os.ReadFile

// readSource reads a file a plan is built from. Every planner hashes these
// same bytes for the hunks' TOCTOU guard (never a second read, which another
// process's commit could land between, pairing offsets from the old text with
// the new text's hash).
//
// A read that fails other than for a missing file is retried once under the
// lock commits hold across their write: on Windows, opening a file fails while
// another process renames a new version over it (a concurrent rnav commit),
// and treating that as unreadable made a plan skip the file ("no occurrences").
func readSource(path string) ([]byte, error) {
	data, err := readFile(path)
	if err == nil || errors.Is(err, fs.ErrNotExist) {
		return data, err
	}
	return edit.ReadLocked(path, readFile)
}
