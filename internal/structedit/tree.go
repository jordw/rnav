// Package structedit edits one value in a JSON or YAML document by path,
// splicing only the bytes of that value so everything else — indentation, key
// order, comments, quoting style — survives byte-for-byte.
//
// It is not a serializer. Both parsers here are span-trackers: they recover
// just enough structure (maps, sequences, scalars and the byte range of each)
// to find a path and compute one splice. encoding/json and a YAML library
// would re-serialize the whole file, which is exactly the diff an agent's
// load-set-dump script produces and a reviewer can't read.
package structedit

import (
	"bytes"
	"fmt"
	"path/filepath"
	"strings"
)

// Format is the document syntax.
type Format int

const (
	JSON Format = iota
	YAML
)

func (f Format) String() string {
	if f == YAML {
		return "yaml"
	}
	return "json"
}

// FormatFor picks the syntax from the file name, sniffing the first
// significant byte when the extension is not a known one.
func FormatFor(name string, src []byte) Format {
	switch strings.ToLower(filepath.Ext(name)) {
	case ".json", ".jsonc", ".json5", ".geojson", ".webmanifest":
		return JSON
	case ".yml", ".yaml":
		return YAML
	}
	t := bytes.TrimLeft(bytes.TrimPrefix(src, []byte("\xef\xbb\xbf")), " \t\r\n")
	if len(t) > 0 && (t[0] == '{' || t[0] == '[') {
		return JSON
	}
	return YAML
}

type kind int

const (
	kScalar kind = iota
	kMap
	kSeq
)

// node is one value and its byte span in the source.
type node struct {
	kind       kind
	start, end int  // the value's bytes: [start, end)
	block      bool // YAML block collection: rewritten from its entry's separator
	flow       bool // JSON or YAML flow collection: entries are comma-separated
	bscalar    bool // YAML | or > block scalar
	quote      byte // scalar: its opening quote, 0 when plain
	str        string
	col        int // YAML block collection: the column its entries start at
	pre        int // YAML block or empty value: end of its anchor / tag on the key line (0 = none)
	entries    []*entry
}

// entry is one map member or sequence item.
type entry struct {
	key    string // map key; empty for a sequence item
	label  string // sequence item that is a map: its name: (else id:) value
	start  int    // first byte of the key (map), the dash (YAML block item), or the value
	keyEnd int    // map: just past the key token (the key/value separator follows)
	sep    int    // just past ':' or '-': where a value written in block context begins
	last   int    // YAML block: index of the entry's last line
	val    *node
}

func (n *node) isNull() bool { return n.kind == kScalar && n.start == n.end }

// itemLabel is a sequence item's name: (else id:) scalar, the handle YAML path
// addresses use for list items — steps[Verify rollout].
func itemLabel(n *node) string {
	if n == nil || n.kind != kMap {
		return ""
	}
	for _, k := range []string{"name", "id"} {
		for _, e := range n.entries {
			if strings.EqualFold(e.key, k) && e.val.kind == kScalar && e.val.str != "" {
				return e.val.str
			}
		}
	}
	return ""
}

// parseError is raised (via panic) inside the parsers and recovered at the top.
type parseError struct {
	pos int
	msg string
}

func fail(pos int, format string, a ...any) {
	panic(parseError{pos, fmt.Sprintf(format, a...)})
}

func lineOf(src []byte, pos int) int {
	if pos > len(src) {
		pos = len(src)
	}
	return 1 + bytes.Count(src[:pos], []byte{'\n'})
}

// parse builds the span tree for src. A YAML document with no content yields
// a nil root and no error (a key can still be inserted into it).
func parse(src []byte, f Format) (root *node, err error) {
	defer func() {
		if r := recover(); r != nil {
			pe, ok := r.(parseError)
			if !ok {
				panic(r)
			}
			err = fmt.Errorf("%s parse error at line %d: %s", f, lineOf(src, pe.pos), pe.msg)
		}
	}()
	if f == YAML {
		return newYAMLParser(src).document(), nil
	}
	p := &flowParser{src: src}
	if len(src) >= 3 && string(src[:3]) == "\xef\xbb\xbf" {
		p.pos = 3
	}
	root = p.value()
	p.ws()
	if p.pos < len(src) {
		fail(p.pos, "unexpected %q after the document", src[p.pos])
	}
	return root, nil
}
