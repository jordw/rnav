package structedit

import (
	"fmt"
	"strings"
	"unicode/utf8"
)

// Op is one set (or delete) by path.
type Op struct {
	Path   string
	Value  string
	String bool // write Value as a string whatever it looks like
	Delete bool // remove the key / item instead of setting it
	Create bool // also create missing intermediate maps (a missing final key is always inserted)
}

// Result is the single splice that performs the op: replace src[Start:End]
// with Text. Nothing outside that span changes.
type Result struct {
	Start, End int
	Text       string
	Action     string // "replace" | "insert" | "delete"
	Old        string // the bytes replaced or deleted
	Path       string // the path, normalized
}

// Apply splices r into src.
func (r Result) Apply(src []byte) []byte {
	out := make([]byte, 0, len(src)-(r.End-r.Start)+len(r.Text))
	out = append(out, src[:r.Start]...)
	out = append(out, r.Text...)
	return append(out, src[r.End:]...)
}

// NotFoundError is a path that does not resolve: Matched is the deepest prefix
// that did, Detail what is actually there (sibling keys, list bounds).
type NotFoundError struct {
	Path    string
	Matched string
	Missing string
	Detail  string
}

func (e *NotFoundError) Error() string {
	m := e.Matched
	if m == "" {
		m = "(root)"
	}
	return fmt.Sprintf("path %q not found: %s %s", e.Path, m, e.Detail)
}

type editor struct {
	src   []byte
	f     Format
	lit   literal
	yp    *yamlParser
	unit  int    // YAML indent step
	junit string // JSON indent step ("" = minified)
}

// Set computes the splice that sets (or, with op.Delete, removes) the value at
// op.Path in src. A missing final key in an existing map is inserted (missing
// intermediate maps too); list items are never created.
func Set(src []byte, f Format, op Op) (Result, error) {
	// JSON and YAML text is UTF-8: a key or value that isn't would be written
	// with U+FFFD in place of its bad bytes — a different key than asked for.
	if !utf8.ValidString(op.Path) || !utf8.ValidString(op.Value) {
		return Result{}, fmt.Errorf("path and value must be valid UTF-8")
	}
	segs, err := parsePath(op.Path)
	if err != nil {
		return Result{}, err
	}
	root, err := parse(src, f)
	if err != nil {
		return Result{}, err
	}
	ed := &editor{src: src, f: f, lit: parseLiteral(op.Value, op.String)}
	if f == YAML {
		ed.yp = newYAMLParser(src)
		ed.unit = yamlUnit(ed.yp)
	} else {
		ed.junit = jsonUnit(src)
	}
	r, err := ed.set(root, segs, op)
	if nf, ok := err.(*NotFoundError); ok {
		nf.Path = op.Path
	}
	if err != nil {
		return Result{}, err
	}
	r.Path = formatPath(segs)
	r.Old = string(src[r.Start:r.End])
	return r, nil
}

func (ed *editor) set(root *node, segs []seg, op Op) (Result, error) {
	del := op.Delete
	if root == nil { // empty YAML document: only an insert makes sense
		if del || !allKeys(segs) {
			return Result{}, &NotFoundError{Detail: "is empty"}
		}
		if len(segs) > 1 && !op.Create {
			return Result{}, &NotFoundError{Detail: "is empty (--create adds the missing maps)"}
		}
		text, err := ed.yamlEntry(segs, 0)
		if err != nil {
			return Result{}, err
		}
		if n := len(ed.src); n > 0 && ed.src[n-1] != '\n' {
			text = "\n" + text
		}
		return Result{Start: len(ed.src), End: len(ed.src), Text: text + "\n", Action: "insert"}, nil
	}
	cur := root
	var owner *entry
	for i, s := range segs {
		e := child(cur, s)
		if e == nil {
			if !del && ed.insertable(cur, owner) && allKeys(segs[i:]) && (op.Create || i == len(segs)-1) {
				return ed.insert(cur, owner, segs[i:])
			}
			err := notFound(segs, i, cur, ed.src)
			if !del && ed.insertable(cur, owner) && allKeys(segs[i:]) {
				err.(*NotFoundError).Detail += " (--create adds the missing maps)"
			}
			return Result{}, err
		}
		if i == len(segs)-1 {
			if del {
				return ed.remove(cur, e), nil
			}
			return ed.replace(cur, e)
		}
		cur, owner = e.val, e
	}
	panic("unreachable")
}

func child(cur *node, s seg) *entry {
	switch cur.kind {
	case kMap:
		// A numeric bracket on a map is its key text: [04] finds "04".
		for _, e := range cur.entries {
			if e.key == s.key {
				return e
			}
		}
	case kSeq:
		if s.isIndex {
			if s.index < len(cur.entries) {
				return cur.entries[s.index]
			}
			return nil
		}
		for _, e := range cur.entries {
			if e.label != "" && e.label == s.key {
				return e
			}
		}
	}
	return nil
}

func allKeys(segs []seg) bool {
	for _, s := range segs {
		if s.isIndex {
			return false
		}
	}
	return true
}

// insertable: a map, or (YAML) an empty value in block context — `push:` with
// nothing after it becomes the map the new key lives in.
func (ed *editor) insertable(cur *node, owner *entry) bool {
	if cur.kind == kMap {
		return true
	}
	return ed.f == YAML && owner != nil && cur.isNull() && cur.start == owner.sep
}

func notFound(segs []seg, i int, cur *node, src []byte) error {
	s := segs[i]
	nf := &NotFoundError{Matched: formatPath(segs[:i]), Missing: formatPath(segs[i : i+1])}
	switch cur.kind {
	case kMap:
		keys := make([]string, 0, len(cur.entries))
		for _, e := range cur.entries {
			keys = append(keys, e.key)
		}
		what := fmt.Sprintf("has no key %q", s.key)
		if s.isIndex {
			what = fmt.Sprintf("is a map, not a list (no [%d])", s.index)
		}
		if len(keys) == 0 {
			nf.Detail = what + " — it is empty"
		} else {
			nf.Detail = what + " — keys there: " + capList(keys)
		}
	case kSeq:
		n := len(cur.entries)
		var labels []string
		for k, e := range cur.entries {
			if e.label != "" {
				labels = append(labels, fmt.Sprintf("[%d] %s", k, e.label))
			}
		}
		what := fmt.Sprintf("has no item named %q", s.key)
		if s.isIndex {
			what = fmt.Sprintf("has no [%d]", s.index)
		}
		switch {
		case n == 0:
			nf.Detail = what + " — the list is empty"
		case len(labels) > 0:
			nf.Detail = fmt.Sprintf("%s — %d item(s) [0]-[%d]; named: %s", what, n, n-1, capList(labels))
		default:
			nf.Detail = fmt.Sprintf("%s — %d item(s) [0]-[%d]", what, n, n-1)
		}
	default:
		v := strings.TrimSpace(string(src[cur.start:cur.end]))
		if v == "" {
			v = "empty"
		}
		nf.Detail = fmt.Sprintf("is a scalar (%s), not a map or list", excerpt(v))
	}
	return nf
}

func capList(xs []string) string {
	const max = 20
	if len(xs) > max {
		return strings.Join(xs[:max], ", ") + fmt.Sprintf(", … (+%d more)", len(xs)-max)
	}
	return strings.Join(xs, ", ")
}

func excerpt(s string) string {
	s = strings.ReplaceAll(s, "\n", "⏎")
	if len(s) > 40 {
		return s[:37] + "…"
	}
	return s
}

// linePrefix returns the text from the start of pos's line up to pos, and
// whether it is pure indentation.
func linePrefix(src []byte, pos int) (string, bool) {
	ls := pos
	for ls > 0 && src[ls-1] != '\n' {
		ls--
	}
	p := string(src[ls:pos])
	return p, strings.TrimLeft(p, " \t") == ""
}

func indentOf(src []byte, pos int) string {
	p, _ := linePrefix(src, pos)
	return p[:len(p)-len(strings.TrimLeft(p, " \t"))]
}

func (ed *editor) flowContext(parent *node) bool { return ed.f == JSON || parent.flow }

// renderFlow is the value text in JSON or inside a YAML flow collection.
func (ed *editor) renderFlow(old *node) (string, error) {
	if ed.f == JSON {
		return renderJSON(ed.lit)
	}
	if ed.lit.block {
		return "", fmt.Errorf("a multi-line block value can't go inside a flow collection ([…] / {…}); pass a flow literal")
	}
	q := byte(0)
	if old != nil {
		q = old.quote
	}
	return renderYAML(ed.lit, q), nil
}

func (ed *editor) replace(parent *node, e *entry) (Result, error) {
	v := e.val
	if ed.flowContext(parent) {
		text, err := ed.renderFlow(v)
		if err != nil {
			return Result{}, err
		}
		text = indentLines(text, indentOf(ed.src, e.start))
		return Result{Start: v.start, End: v.end, Text: text, Action: "replace"}, nil
	}
	// YAML block context.
	owner := e.start - ed.yp.lines[ed.yp.lineAt(e.start)].start
	inner := strings.Repeat(" ", owner+ed.unit)
	start := e.sep
	if v.pre > 0 {
		start = v.pre // after the &anchor / !tag, which stay
	}
	end := v.end
	if v.isNull() {
		end = start
	}
	if ed.lit.block {
		body := indentBlock(dedent(ed.lit.raw), inner)
		return Result{Start: start, End: end, Text: "\n" + body, Action: "replace"}, nil
	}
	text := indentLines(renderYAML(ed.lit, v.quote), inner)
	if v.block || v.isNull() {
		return Result{Start: start, End: end, Text: " " + text, Action: "replace"}, nil
	}
	return Result{Start: v.start, End: v.end, Text: text, Action: "replace"}, nil
}

func (ed *editor) remove(parent *node, e *entry) Result {
	idx := 0
	for k, x := range parent.entries {
		if x == e {
			idx = k
		}
	}
	n := len(parent.entries)
	if ed.flowContext(parent) {
		switch {
		case n == 1:
			return Result{Start: parent.start + 1, End: parent.end - 1, Action: "delete"}
		case idx < n-1:
			return Result{Start: e.start, End: parent.entries[idx+1].start, Action: "delete"}
		default:
			return Result{Start: parent.entries[idx-1].val.end, End: e.val.end, Action: "delete"}
		}
	}
	lastEnd := ed.yp.lines[e.last].end
	if _, pure := linePrefix(ed.src, e.start); !pure {
		// The first key of a "- key: v" item shares the dash's line: pull the
		// next key up onto it, or leave an empty item.
		if n > 1 && idx == 0 {
			return Result{Start: e.start, End: parent.entries[1].start, Action: "delete"}
		}
		return Result{Start: e.start, End: lastEnd, Action: "delete"}
	}
	start := ed.yp.lines[ed.yp.lineAt(e.start)].start
	end := lastEnd
	if i := strings.IndexByte(string(ed.src[end:]), '\n'); i >= 0 {
		end += i + 1
	}
	return Result{Start: start, End: end, Action: "delete"}
}

func (ed *editor) insert(cur *node, owner *entry, rest []seg) (Result, error) {
	if ed.f == YAML && cur.kind != kMap {
		// An empty block value (`push:`) becomes a map holding the new key.
		col := owner.start - ed.yp.lines[ed.yp.lineAt(owner.start)].start + ed.unit
		text, err := ed.yamlEntry(rest, col)
		if err != nil {
			return Result{}, err
		}
		pos := ed.yp.lines[ed.yp.lineAt(owner.sep)].end
		return Result{Start: pos, End: pos, Text: "\n" + strings.Repeat(" ", col) + text, Action: "insert"}, nil
	}
	if !ed.flowContext(cur) {
		last := cur.entries[len(cur.entries)-1]
		text, err := ed.yamlEntry(rest, cur.col)
		if err != nil {
			return Result{}, err
		}
		pos := ed.yp.lines[last.last].end
		return Result{Start: pos, End: pos, Text: "\n" + strings.Repeat(" ", cur.col) + text, Action: "insert"}, nil
	}
	val, err := ed.renderFlow(nil)
	if err != nil {
		return Result{}, err
	}
	keyText := func(k string) string {
		if ed.f == JSON {
			return jsonString(k)
		}
		return yamlKeyText(k)
	}
	if len(cur.entries) == 0 {
		base := indentOf(ed.src, cur.start)
		if ed.f == JSON && ed.junit != "" {
			in := base + ed.junit
			body := keyText(rest[0].key) + ": " + ed.flowNested(rest[1:], val, in, true, keyText)
			return Result{Start: cur.start + 1, End: cur.end - 1, Text: "\n" + in + body + "\n" + base, Action: "insert"}, nil
		}
		body := keyText(rest[0].key) + ": " + ed.flowNested(rest[1:], val, base, false, keyText)
		return Result{Start: cur.start + 1, End: cur.end - 1, Text: body, Action: "insert"}, nil
	}
	last := cur.entries[len(cur.entries)-1]
	sepText := ": "
	if ed.f == JSON {
		sepText = string(ed.src[last.keyEnd:last.val.start])
	}
	multi := lineOf(ed.src, cur.start) != lineOf(ed.src, last.start)
	if multi {
		in, pure := linePrefix(ed.src, last.start)
		if !pure {
			in = indentOf(ed.src, cur.start) + ed.indentStep()
		}
		body := keyText(rest[0].key) + sepText + ed.flowNested(rest[1:], val, in, true, keyText)
		return Result{Start: last.val.end, End: last.val.end, Text: ",\n" + in + body, Action: "insert"}, nil
	}
	between := ", "
	if !strings.Contains(sepText, " ") {
		between = "," // minified: {"a":1} gains ,"b":2
	}
	if len(cur.entries) >= 2 {
		between = string(ed.src[cur.entries[0].val.end:cur.entries[1].start])
	}
	body := keyText(rest[0].key) + sepText + ed.flowNested(rest[1:], val, "", false, keyText)
	return Result{Start: last.val.end, End: last.val.end, Text: between + body, Action: "insert"}, nil
}

func (ed *editor) indentStep() string {
	if ed.f == JSON {
		if ed.junit != "" {
			return ed.junit
		}
		return "  "
	}
	return strings.Repeat(" ", ed.unit)
}

// flowNested wraps val in one object per remaining key: {"b": {"c": val}}, laid
// out one key per line at indent in when multi.
func (ed *editor) flowNested(segs []seg, val, in string, multi bool, keyText func(string) string) string {
	if len(segs) == 0 {
		if multi {
			return indentLines(val, in)
		}
		return val
	}
	if !multi {
		return "{" + keyText(segs[0].key) + ": " + ed.flowNested(segs[1:], val, in, false, keyText) + "}"
	}
	inner := in + ed.indentStep()
	return "{\n" + inner + keyText(segs[0].key) + ": " + ed.flowNested(segs[1:], val, inner, true, keyText) + "\n" + in + "}"
}

// yamlEntry renders "key: value" (nested one level per remaining key) for a
// block map whose keys sit at column col. The first line carries no indent.
func (ed *editor) yamlEntry(segs []seg, col int) (string, error) {
	key := yamlKeyText(segs[0].key)
	inner := strings.Repeat(" ", col+ed.unit)
	if len(segs) > 1 {
		rest, err := ed.yamlEntry(segs[1:], col+ed.unit)
		if err != nil {
			return "", err
		}
		return key + ":\n" + inner + rest, nil
	}
	if ed.lit.block {
		return key + ":\n" + indentBlock(dedent(ed.lit.raw), inner), nil
	}
	return key + ": " + indentLines(renderYAML(ed.lit, 0), inner), nil
}

// dedent removes the indentation common to every non-blank line.
func dedent(s string) string {
	lines := strings.Split(s, "\n")
	common := -1
	for _, l := range lines {
		if strings.TrimSpace(l) == "" {
			continue
		}
		n := len(l) - len(strings.TrimLeft(l, " "))
		if common < 0 || n < common {
			common = n
		}
	}
	if common <= 0 {
		return s
	}
	for i, l := range lines {
		if len(l) >= common {
			lines[i] = l[common:]
		} else {
			lines[i] = strings.TrimLeft(l, " ")
		}
	}
	return strings.Join(lines, "\n")
}

// yamlUnit is the document's indent step: the smallest positive indentation
// of a content line (2 when there is none).
func yamlUnit(p *yamlParser) int {
	unit := 0
	for i, l := range p.lines {
		if l.indent > 0 && p.isContent(i) && (unit == 0 || l.indent < unit) {
			unit = l.indent
		}
	}
	if unit == 0 {
		return 2
	}
	return unit
}

// jsonUnit is the whitespace indenting the first indented line ("" when the
// document is on one line).
func jsonUnit(src []byte) string {
	for _, l := range strings.Split(string(src), "\n") {
		t := strings.TrimLeft(l, " \t")
		if t != "" && len(t) < len(l) {
			return l[:len(l)-len(t)]
		}
	}
	return ""
}
