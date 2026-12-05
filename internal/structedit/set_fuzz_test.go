package structedit

import (
	"bytes"
	"encoding/json"
	"reflect"
	"strings"
	"testing"
)

// jsonUniqueKeys reports whether src is valid JSON with no object holding a
// key twice (encoding/json keeps the last of a duplicate; the model below
// would then disagree with an edit of the first for no fault of Set's).
func jsonUniqueKeys(src []byte) bool {
	if !json.Valid(src) {
		return false
	}
	dec := json.NewDecoder(bytes.NewReader(src))
	type frame struct {
		obj  bool
		keys map[string]bool
		key  bool // next string token in this object is a key
	}
	var st []frame
	for {
		tok, err := dec.Token()
		if err != nil {
			return true // io.EOF: validity was checked above
		}
		top := len(st) - 1
		if d, ok := tok.(json.Delim); ok {
			switch d {
			case '{':
				if top >= 0 && st[top].obj {
					st[top].key = true
				}
				st = append(st, frame{obj: true, keys: map[string]bool{}, key: true})
			case '[':
				if top >= 0 && st[top].obj {
					st[top].key = true
				}
				st = append(st, frame{})
			default:
				st = st[:top]
			}
			continue
		}
		if top >= 0 && st[top].obj {
			if st[top].key {
				s := tok.(string)
				if st[top].keys[s] {
					return false
				}
				st[top].keys[s] = true
				st[top].key = false
			} else {
				st[top].key = true
			}
		}
	}
}

// modelSet sets doc[keys...] = v on decoded JSON, if every intermediate is an
// existing object; ok is false when the path does not resolve that way.
func modelSet(doc any, keys []string, v any, del bool) (any, bool) {
	m, ok := doc.(map[string]any)
	if !ok {
		return nil, false
	}
	if len(keys) == 1 {
		if del {
			if _, ok := m[keys[0]]; !ok {
				return nil, false
			}
			delete(m, keys[0])
		} else {
			m[keys[0]] = v
		}
		return m, true
	}
	child, ok := m[keys[0]]
	if !ok {
		return nil, false
	}
	nc, ok := modelSet(child, keys[1:], v, del)
	if !ok {
		return nil, false
	}
	m[keys[0]] = nc
	return m, true
}

// FuzzSet: Set on arbitrary documents, paths and values never panics; a
// success is a splice inside the document whose Old is the bytes it replaces,
// leaving every byte outside it as it was, a JSON result still parses, and the
// value reads back (setting it again is a no-op). On
// JSON with a plain key path, the decoded result equals the decoded original
// with that one key set (or deleted): no other value changed.
//
//	go test ./internal/structedit -run=x -fuzz=FuzzSet
func FuzzSet(f *testing.F) {
	f.Add([]byte(cf), "DistributionConfig.Enabled", "false", uint8(0))
	f.Add([]byte(cf), "DistributionConfig.Origins.Items[1].Id", "web", uint8(4))
	f.Add([]byte(cf), "DistributionConfig.Aliases.Items", "[a.example.com]", uint8(0))
	f.Add([]byte(cf), "ETag", "", uint8(2))
	f.Add([]byte(`{"a":{"b":[1,2,{"c":null}]},"d":"x"}`), "a.b[2].c", `{"k": [true]}`, uint8(0))
	f.Add([]byte(`{}`), "new.deep.key", "1", uint8(8))
	f.Add([]byte("a:\n  b: 1\n  c: [x, y]\nd: |\n  text\n"), "a.b", "2", uint8(1))
	f.Add([]byte("steps:\n  - name: build\n    run: make\n  - name: test\n"), "steps[test].run", "go test", uint8(1))
	f.Add([]byte("a: {b: 1, c: 2} # note\n"), "a.c", "multi\nline", uint8(1))
	f.Add([]byte("- 1\n- 2\n"), "[1]", "", uint8(3))
	f.Fuzz(func(t *testing.T, src []byte, path, value string, flags uint8) {
		if len(src) > 4096 || len(path) > 128 || len(value) > 256 {
			return
		}
		format := JSON
		if flags&1 != 0 {
			format = YAML
		}
		op := Op{Path: path, Value: value, Delete: flags&2 != 0, String: flags&4 != 0, Create: flags&8 != 0}
		r, err := Set(src, format, op)
		if err != nil {
			return
		}
		if r.Start < 0 || r.Start > r.End || r.End > len(src) {
			t.Fatalf("splice [%d,%d) outside a %d-byte document", r.Start, r.End, len(src))
		}
		if r.Old != string(src[r.Start:r.End]) {
			t.Fatalf("Old %q, but the span holds %q", r.Old, src[r.Start:r.End])
		}
		out := r.Apply(src)
		if !bytes.Equal(out[:r.Start], src[:r.Start]) || !bytes.Equal(out[r.Start+len(r.Text):], src[r.End:]) {
			t.Fatal("bytes outside the splice changed")
		}
		// The YAML parser is lenient (it skips lines that are not entries), so
		// only JSON promises the result parses; YAML must read back, below.
		if _, err := parse(out, format); err != nil && format == JSON {
			t.Fatalf("result no longer parses: %v\nsrc: %q\nop: %+v\nout: %q", err, src, op, out)
		}
		// Setting it again finds exactly what the first set wrote: the value
		// reads back whole (x,y written plain into a flow list would be two
		// items, and the second set would find only x).
		// (Not when it replaced a collection: a list item found by its name:
		// or id: loses that name to the new value. Nor for multi-line values:
		// those are YAML block text, written as given.)
		if !op.Delete && !strings.ContainsAny(r.Old, ":[{\n") && !strings.ContainsAny(value, "\r\n") {
			r2, err := Set(out, format, Op{Path: path, Value: value, String: op.String})
			if err != nil {
				t.Fatalf("set, then the same path no longer resolves: %v\nsrc: %q\nop: %+v\nout: %q", err, src, op, out)
			}
			if r2.Old != r2.Text {
				t.Fatalf("set did not read back: second set replaces %q with %q\nsrc: %q\nop: %+v\nout: %q", r2.Old, r2.Text, src, op, out)
			}
		}
		if format != JSON || !jsonUniqueKeys(src) {
			return
		}
		if !json.Valid(out) {
			t.Fatalf("valid JSON became invalid\nsrc: %q\nop: %+v\nout: %q", src, op, out)
		}
		segs, err := parsePath(path)
		if err != nil || op.Create {
			return
		}
		var keys []string
		for _, s := range segs {
			if s.isIndex || s.bracket {
				return
			}
			keys = append(keys, s.key)
		}
		var want any
		if !op.Delete {
			lit, err := json.Marshal(parseLiteral(value, op.String).v)
			if err != nil || strings.ContainsAny(value, "\n") || !op.String {
				return // only --string values have one obvious JSON form
			}
			json.Unmarshal(lit, &want)
		}
		var doc, got any
		json.Unmarshal(src, &doc)
		json.Unmarshal(out, &got)
		model, ok := modelSet(doc, keys, want, op.Delete)
		if !ok {
			return
		}
		if !reflect.DeepEqual(model, got) {
			t.Fatalf("result differs from the model\nsrc: %q\nop: %+v\nout: %q", src, op, out)
		}
	})
}
