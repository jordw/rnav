package plan

import (
	"os"

	"github.com/jordw/rnav/internal/edit"
	"github.com/jordw/rnav/internal/structedit"
)

// Set compiles a set-by-path on one JSON or YAML file into a one-hunk Plan: the
// splice covers only the value's bytes (or the inserted / deleted entry), so
// the rest of the file is untouched. Diffs holds the unified-diff preview.
func Set(root, file string, op structedit.Op) (*Plan, structedit.Result, error) {
	fh, err := edit.FileHash(file)
	if err != nil {
		return nil, structedit.Result{}, err
	}
	data, err := os.ReadFile(file)
	if err != nil {
		return nil, structedit.Result{}, err
	}
	r, err := structedit.Set(data, structedit.FormatFor(file, data), op)
	if err != nil {
		return nil, r, err
	}
	h := Hunk{
		File: file, Offset: r.Start, Len: r.End - r.Start, Repl: r.Text,
		FileHash: fh, Line: lineAt(data, r.Start), Text: lineTextAt(data, r.Start),
	}
	pl := &Plan{Intent: "set", Hunks: []Hunk{h}, Total: 1, Diffs: map[string]string{
		file: edit.UnifiedDiff(relTo(root, file), data, r.Apply(data)),
	}}
	return pl, r, nil
}
