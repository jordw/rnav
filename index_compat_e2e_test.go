package main

import (
	"encoding/binary"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"github.com/jordw/rnav/internal/codeindex/store"
)

// An index file rnav can't trust — another format version, a bad magic, a
// truncation, scribbled bytes — is rebuilt, never misread or crashed on:
// every query answers as it does on a fresh index, and the file on disk is a
// good index again afterwards.
func TestIndex_IncompatibleOrCorruptIsRebuilt(t *testing.T) {
	r := newE2ERepo(t, goFiles(60))
	queries := [][]string{
		{"orient", "Func007"},
		{"orient", "Type042"},
		{"files", "return 13"},
		{"refs", "Func021"},
	}
	baseline := make([]string, len(queries))
	for i, q := range queries {
		baseline[i] = r.mustRnav(q...)
	}
	dirs := r.rnavDirs()
	if len(dirs) != 1 {
		t.Fatalf("want one index dir, have %v", dirs)
	}
	idx := filepath.Join(dirs[0], store.TrigramFile)
	good, err := os.ReadFile(idx)
	if err != nil {
		t.Fatal(err)
	}
	if len(good) < 200 {
		t.Fatalf("index only %d bytes", len(good))
	}

	setVersion := func(v uint32) func([]byte) []byte {
		return func(b []byte) []byte { binary.LittleEndian.PutUint32(b[8:12], v); return b }
	}
	scribble := func(from, to int) func([]byte) []byte {
		return func(b []byte) []byte {
			for i := from; i < to && i < len(b); i++ {
				b[i] = byte(i*7 + 3)
			}
			return b
		}
	}
	// The files beside the index: garbage there is ignored or forces a rebuild.
	for _, aux := range []struct{ name, body string }{
		{"trigram.dirty", "\x00\xff garbage\n../../../etc/passwd\n\n" + strings.Repeat("x", 5000) + "\npkg/f007.go\n"},
		{"extractor-version", "\xff\xfe999"},
		{".walk.stamp", "not a time"},
	} {
		t.Run("garbage "+aux.name, func(t *testing.T) {
			if err := os.WriteFile(filepath.Join(dirs[0], aux.name), []byte(aux.body), 0o644); err != nil {
				t.Fatal(err)
			}
			for i, q := range queries {
				if code, out := r.rnav("", q...); code != 0 || out != baseline[i] {
					t.Errorf("rnav %v with a garbage %s: exit %d\n%s\nwant:\n%s", q, aux.name, code, out, baseline[i])
				}
			}
		})
	}
	for _, tc := range []struct {
		name   string
		mutate func([]byte) []byte
	}{
		{"future version", setVersion(99)},
		{"ancient version", setVersion(1)},
		{"older v2 header", setVersion(2)},
		{"previous v3 format", setVersion(3)},
		// What a trigram-only (extractor-less) build writes, under a stamp
		// that still matches: its empty symbol table must not be trusted.
		{"symbol table not complete", func(b []byte) []byte {
			binary.LittleEndian.PutUint32(b[68:72], 0)
			return b
		}},
		{"bad magic", func(b []byte) []byte { copy(b, "NOTRNAV!"); return b }},
		{"empty", func([]byte) []byte { return nil }},
		{"truncated header", func(b []byte) []byte { return b[:20] }},
		{"truncated to half", func(b []byte) []byte { return b[:len(b)/2] }},
		{"one byte short", func(b []byte) []byte { return b[:len(b)-1] }},
		{"scribbled header offsets", scribble(28, 68)},
		{"scribbled body", scribble(len(good)/3, len(good)/3+64)},
		{"scribbled tail", scribble(len(good)-48, len(good))},
	} {
		t.Run(tc.name, func(t *testing.T) {
			bad := tc.mutate(append([]byte(nil), good...))
			if err := os.WriteFile(idx, bad, 0o644); err != nil {
				t.Fatal(err)
			}
			for i, q := range queries {
				code, out := r.rnav("", q...)
				if code != 0 || out != baseline[i] {
					t.Errorf("rnav %v on a %s index: exit %d\n%s\nwant:\n%s", q, tc.name, code, out, baseline[i])
				}
			}
			h, err := store.ReadHeader(dirs[0])
			if err != nil || !store.HasSymbolIndex(dirs[0]) || !store.HasCompleteSymbols(dirs[0]) {
				t.Errorf("index not rebuilt after a %s index: header %+v, %v", tc.name, h, err)
			}
			if _, _, _, _, err := store.LoadSymbolIndex(dirs[0]); err != nil {
				t.Errorf("index unreadable after a %s index: %v", tc.name, err)
			}
			if fs, err := store.LoadFileTable(dirs[0]); err != nil || len(fs) == 0 {
				t.Errorf("file table after a %s index: %d files, %v", tc.name, len(fs), err)
			} else if !strings.HasSuffix(fs[0].Path, ".go") && !strings.HasSuffix(fs[0].Path, ".mod") {
				t.Errorf("file table after a %s index starts with %q", tc.name, fs[0].Path)
			}
		})
	}
}
