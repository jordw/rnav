package plan

import (
	"errors"
	"io/fs"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

// The concurrent-edit contract: a plan is built from one reading of a file and
// is hash-guarded by that same reading, so if another process commits to the
// file at any point after the read, Apply refuses instead of splicing offsets
// computed from the old text into the new one.

const (
	raceSrc   = "package p\n\nvar (\n\tA = 9\n\tB = 7\n)\n"
	raceOther = "package p\n\nvar (\n\tA = 10\n\tB = 7\n)\n" // another process's commit: B's line moves by a byte
)

// withReadFile swaps the planners' file read for the test's duration.
func withReadFile(t *testing.T, f func(string) ([]byte, error)) {
	t.Helper()
	saved := readFile
	readFile = f
	t.Cleanup(func() { readFile = saved })
}

func TestPlan_CommitBetweenReadAndHash_Refuses(t *testing.T) {
	planners := map[string]func(root, file string) (*Plan, error){
		"replace": func(root, file string) (*Plan, error) {
			return Replace(root, "B = 7\n", "B = 8\n", "c.go")
		},
		"replace batch": func(root, file string) (*Plan, error) {
			pl, _, err := ReplaceBatch(root, []Edit{{Old: "B = 7", New: "B = 8"}}, "c.go")
			return pl, err
		},
		"replace range": func(root, file string) (*Plan, error) {
			return ReplaceRange(root, file, 5, 5, "\tB = 8\n")
		},
		"insert": func(root, file string) (*Plan, error) {
			return Insert(root, file, strings.Index(raceSrc, "\tB"), "\tC = 1\n")
		},
		"drop match": func(root, file string) (*Plan, error) {
			return DropMatch(root, "B = 7", "c.go")
		},
	}
	for name, mk := range planners {
		t.Run(name, func(t *testing.T) {
			root := writeFiles(t, map[string]string{"c.go": raceSrc})
			file := filepath.Join(root, "c.go")
			moved := false
			withReadFile(t, func(p string) ([]byte, error) {
				data, err := os.ReadFile(p)
				if p == file && !moved {
					// Another rnav process commits right after this read.
					moved = true
					if werr := os.WriteFile(file, []byte(raceOther), 0o644); werr != nil {
						t.Fatal(werr)
					}
				}
				return data, err
			})
			pl, err := mk(root, file)
			if err != nil {
				t.Fatalf("plan: %v", err)
			}
			if !moved {
				t.Fatal("the planner never read c.go")
			}
			if len(pl.Hunks) == 0 {
				t.Fatal("plan found nothing to edit")
			}
			if _, err := pl.Apply(""); err == nil {
				got, _ := os.ReadFile(file)
				t.Fatalf("Apply wrote a plan made from text the file no longer holds:\n%s", got)
			}
			if got, _ := os.ReadFile(file); string(got) != raceOther {
				t.Fatalf("the other commit's text was changed:\n%s", got)
			}
		})
	}
}

// On Windows, opening a file fails (access denied, sharing violation) while
// another process renames a new version over it, as a concurrent rnav commit
// does. Such a failure must not read as "the text isn't there".
func TestReplace_TransientReadFailure_StillFindsTheFile(t *testing.T) {
	root := writeFiles(t, map[string]string{"c.go": raceSrc})
	file := filepath.Join(root, "c.go")
	failed := false
	withReadFile(t, func(p string) ([]byte, error) {
		if p == file && !failed {
			failed = true
			return nil, &fs.PathError{Op: "open", Path: p, Err: errors.New("Access is denied.")}
		}
		return os.ReadFile(p)
	})
	pl, err := Replace(root, "B = 7\n", "B = 8\n", "c.go")
	if err != nil {
		t.Fatal(err)
	}
	if len(pl.Hunks) != 1 {
		t.Fatalf("got %d hunks after a transient read failure, want 1", len(pl.Hunks))
	}
	if _, err := pl.Apply(""); err != nil {
		t.Fatal(err)
	}
	if got, _ := os.ReadFile(file); string(got) != strings.Replace(raceSrc, "B = 7", "B = 8", 1) {
		t.Fatalf("got:\n%s", got)
	}
}
