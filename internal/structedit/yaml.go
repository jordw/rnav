package structedit

import "strings"

// yamlParser recovers the block structure of a YAML document — mappings,
// sequences, and each value's byte span — from indentation alone. Flow
// collections are handed to flowParser; block scalars (| >) and quoted
// scalars that span lines are consumed as one value. It reads the first
// document of a stream. Anchors and tags are skipped over (the value span
// starts after them, so a set keeps them); aliases are opaque scalars.
type yamlParser struct {
	src   []byte
	lines []yline
}

type yline struct {
	start, end int // [start, end) excluding the line break
	indent     int
}

func newYAMLParser(src []byte) *yamlParser {
	p := &yamlParser{src: src}
	start := 0
	for i := 0; i <= len(src); i++ {
		if i == len(src) || src[i] == '\n' {
			end := i
			if end > start && src[end-1] == '\r' {
				end--
			}
			ind := 0
			for start+ind < end && (src[start+ind] == ' ' || src[start+ind] == '\t') {
				ind++
			}
			p.lines = append(p.lines, yline{start: start, end: end, indent: ind})
			start = i + 1
		}
	}
	return p
}

func (p *yamlParser) text(li int) string {
	l := p.lines[li]
	return string(p.src[l.start:l.end])
}

func (p *yamlParser) off(li, col int) int { return p.lines[li].start + col }

func (p *yamlParser) isMarker(li int) bool {
	t := p.text(li)
	return (strings.HasPrefix(t, "---") || strings.HasPrefix(t, "...")) &&
		(len(t) == 3 || t[3] == ' ' || t[3] == '\t')
}


// firstDocEnd is where the first document ends: the start of the "..." or
// next "---" line that closes it, else EOF. An insert into an empty document
// goes there, not after a marker into the next document (or none).
func (p *yamlParser) firstDocEnd() int {
	started := false
	for li := range p.lines {
		if !p.isMarker(li) {
			if p.isContent(li) && !strings.HasPrefix(p.text(li), "%") {
				started = true
			}
			continue
		}
		if strings.HasPrefix(p.text(li), "...") || started {
			return p.lines[li].start
		}
		started = true // the "---" that opens the first document
	}
	return len(p.src)
}

func (p *yamlParser) isContent(li int) bool {
	l := p.lines[li]
	body := p.src[l.start+l.indent : l.end]
	return len(body) > 0 && body[0] != '#'
}

// next returns the first content line at or after li, or len(lines) at the end
// of the document (a --- or ... marker ends it).
func (p *yamlParser) next(li int) int {
	for ; li < len(p.lines); li++ {
		if p.isMarker(li) {
			return len(p.lines)
		}
		if p.isContent(li) {
			return li
		}
	}
	return len(p.lines)
}

func (p *yamlParser) lineAt(pos int) int {
	lo, hi := 0, len(p.lines)-1
	for lo < hi {
		mid := (lo + hi + 1) / 2
		if p.lines[mid].start <= pos {
			lo = mid
		} else {
			hi = mid - 1
		}
	}
	return lo
}

func (p *yamlParser) document() *node {
	li := 0
	for li < len(p.lines) {
		t := p.text(li)
		if p.isMarker(li) && strings.HasPrefix(t, "---") {
			li++
			break
		}
		if p.isContent(li) && !strings.HasPrefix(t, "%") {
			break
		}
		li++
	}
	li = p.next(li)
	if li >= len(p.lines) {
		return nil
	}
	n, _ := p.node(li, p.lines[li].indent, -1)
	return n
}

func isDash(t string) bool {
	return len(t) > 0 && t[0] == '-' && (len(t) == 1 || t[1] == ' ' || t[1] == '\t')
}

// node parses the block node whose first token is at line li, column col
// (mid-line for a map or sequence that opens on a "- " item line). owner is
// the column of the key or dash that owns it. It returns the node and the
// index of its last line.
func (p *yamlParser) node(li, col, owner int) (*node, int) {
	t := p.text(li)[col:]
	if isDash(t) {
		return p.seq(li, col)
	}
	if _, _, ok := yamlKey(t); ok {
		return p.mapping(li, col)
	}
	return p.inline(li, p.off(li, col), owner)
}

func (p *yamlParser) mapping(li, col int) (*node, int) {
	n := &node{kind: kMap, block: true, col: col, start: p.off(li, col)}
	last := li
	for {
		t := p.text(li)[col:]
		if isDash(t) {
			break
		}
		key, rest, ok := yamlKey(t)
		if !ok {
			break
		}
		e := &entry{key: key, start: p.off(li, col), sep: p.off(li, col) + len(t) - len(rest)}
		e.keyEnd = e.sep - 1
		e.val, last = p.after(li, e.sep, col, true)
		last = p.finish(e, last, col)
		n.entries = append(n.entries, e)
		n.end = e.val.end
		if e.val.isNull() {
			n.end = e.sep
		}
		li = p.next(last + 1)
		if li >= len(p.lines) || p.lines[li].indent != col {
			break
		}
	}
	return n, last
}

func (p *yamlParser) seq(li, col int) (*node, int) {
	n := &node{kind: kSeq, block: true, col: col, start: p.off(li, col)}
	last := li
	for {
		t := p.text(li)[col:]
		if !isDash(t) {
			break
		}
		dash := p.off(li, col)
		e := &entry{start: dash, sep: dash + 1}
		j := col + 1
		for j < len(p.text(li)) && (p.text(li)[j] == ' ' || p.text(li)[j] == '\t') {
			j++
		}
		rest := p.text(li)[j:]
		if _, _, isKey := yamlKey(rest); rest != "" && (isDash(rest) || isKey) {
			e.val, last = p.node(li, j, col)
		} else {
			e.val, last = p.after(li, e.sep, col, false)
		}
		last = p.finish(e, last, col)
		e.label = itemLabel(e.val)
		n.entries = append(n.entries, e)
		n.end = e.val.end
		if e.val.isNull() {
			n.end = e.sep
		}
		li = p.next(last + 1)
		if li >= len(p.lines) || p.lines[li].indent != col {
			break
		}
	}
	return n, last
}

// after parses the value following a key's ':' or an item's '-' at byte sep on
// line li: inline on the same line, else a nested block on the lines below
// (indented past owner — or, for a mapping key, a sequence at owner's own
// column), else null.
func (p *yamlParser) after(li, sep, owner int, sameColSeq bool) (*node, int) {
	end := p.lines[li].end
	v := sep
	for v < end && (p.src[v] == ' ' || p.src[v] == '\t') {
		v++
	}
	// Anchors and tags precede the value; the span starts after them. pre marks
	// the end of the last one, so a block value rewritten inline keeps them.
	pre := 0
	for v < end && (p.src[v] == '&' || p.src[v] == '!') {
		for v < end && p.src[v] != ' ' && p.src[v] != '\t' {
			v++
		}
		pre = v
		for v < end && (p.src[v] == ' ' || p.src[v] == '\t') {
			v++
		}
	}
	if v < end && p.src[v] != '#' {
		return p.inline(li, v, owner)
	}
	if nl := p.next(li + 1); nl < len(p.lines) {
		ind := p.lines[nl].indent
		var n *node
		var last int
		switch {
		case ind > owner:
			n, last = p.node(nl, ind, owner)
		case sameColSeq && ind == owner && isDash(p.text(nl)[ind:]):
			n, last = p.seq(nl, ind)
		}
		if n != nil {
			n.pre = pre
			return n, last
		}
	}
	return &node{kind: kScalar, start: sep, end: sep, pre: pre}, li
}

// inline parses a scalar or flow collection starting at byte v on line li.
func (p *yamlParser) inline(li, v, owner int) (*node, int) {
	end := p.lines[li].end
	switch p.src[v] {
	case '|', '>':
		last := li
		for l := li + 1; l < len(p.lines) && !p.isMarker(l); l++ {
			if p.lines[l].start+p.lines[l].indent == p.lines[l].end {
				continue // blank lines belong to the scalar only if content follows
			}
			if p.lines[l].indent <= owner {
				break
			}
			last = l
		}
		return &node{kind: kScalar, bscalar: true, start: v, end: p.lines[last].end}, last
	case '[', '{', '"', '\'':
		fp := &flowParser{src: p.src, pos: v, yaml: true}
		n := fp.value()
		// Only a comment may follow a flow value on its line: in {}0 or "a" b
		// the value is not the whole of what is there, and an edit of it would
		// splice into the middle of the text.
		j := n.end
		for j < len(p.src) && (p.src[j] == ' ' || p.src[j] == '\t' || p.src[j] == '\r') {
			j++
		}
		if j < len(p.src) && p.src[j] != '\n' && (p.src[j] != '#' || j == n.end) {
			fail(j, "unexpected %q after a flow value", p.src[j])
		}
		if n.kind != kScalar {
			for _, e := range n.entries {
				if e.val.kind == kMap {
					e.label = itemLabel(e.val)
				}
			}
		}
		return n, p.lineAt(n.end - 1)
	}
	// Plain scalar: to the end of the line, less any " #" comment.
	e := end
	for i := v; i < end; i++ {
		if p.src[i] == '#' && i > v && (p.src[i-1] == ' ' || p.src[i-1] == '\t') {
			e = i
			break
		}
	}
	for e > v && (p.src[e-1] == ' ' || p.src[e-1] == '\t') {
		e--
	}
	return &node{kind: kScalar, start: v, end: e, str: string(p.src[v:e])}, li
}

// finish closes entry e whose value ended on line last: continuation lines
// indented past col belong to it (a plain scalar wrapped onto the next line is
// one value, so its span grows to cover them).
func (p *yamlParser) finish(e *entry, last, col int) int {
	ext := p.skipDeeper(last, col)
	if ext > last && e.val.kind == kScalar && !e.val.isNull() && !e.val.bscalar && e.val.quote == 0 {
		e.val.end = p.lines[ext].end
	}
	e.last = ext
	return ext
}

// skipDeeper extends last over continuation lines indented past col (a wrapped
// plain scalar, anything this parser does not model) so they are not mistaken
// for the next sibling.
func (p *yamlParser) skipDeeper(last, col int) int {
	for l := p.next(last + 1); l < len(p.lines) && p.lines[l].indent > col; l = p.next(l + 1) {
		last = l
	}
	return last
}

// yamlKey splits "key: value" into its key and the text after the colon;
// false for anything that is not a block-mapping key. (Mirrors the outliner's
// rule in codeindex/ondemand/parse_yaml.go so paths agree with focus.)
func yamlKey(t string) (key, rest string, ok bool) {
	if t == "" {
		return "", "", false
	}
	if t[0] == '"' || t[0] == '\'' {
		end := quoteEnd(t, 1, t[0])
		if end < 0 {
			return "", "", false
		}
		after := strings.TrimLeft(t[end+1:], " \t")
		if after == "" || after[0] != ':' || (len(after) > 1 && after[1] != ' ' && after[1] != '\t') {
			return "", "", false
		}
		return unquote(t[:end+1]), after[1:], true
	}
	if strings.IndexByte("[{&*!|>%@`?#,", t[0]) >= 0 {
		return "", "", false
	}
	for i := 0; i < len(t); i++ {
		switch t[i] {
		case '#':
			if i > 0 && (t[i-1] == ' ' || t[i-1] == '\t') {
				return "", "", false
			}
		case ':':
			if i+1 == len(t) || t[i+1] == ' ' || t[i+1] == '\t' {
				key = strings.TrimSpace(t[:i])
				return key, t[i+1:], key != ""
			}
		}
	}
	return "", "", false
}

func quoteEnd(s string, i int, q byte) int {
	for ; i < len(s); i++ {
		switch {
		case q == '"' && s[i] == '\\':
			i++
		case s[i] == q:
			if q == '\'' && i+1 < len(s) && s[i+1] == '\'' {
				i++
				continue
			}
			return i
		}
	}
	return -1
}
