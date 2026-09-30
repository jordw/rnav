package ondemand

import (
	"strconv"
	"strings"
)

// ParseYAML is a hand-written, indentation-driven YAML outliner. It does not
// build a document tree or resolve values — it recovers just enough block
// structure to hand out durable addresses for config and workflow files, where
// the alternative is a line range that drifts on the next edit.
//
// Emits:
//   - mapping keys up to yamlMaxKeyDepth path segments deep → "key", named by
//     their dotted path: jobs, jobs.deploy, jobs.deploy.steps
//   - sequence items that are mappings with a name: (else id:) key → "item",
//     named path[label]: jobs.deploy.steps[Verify rollout], containers[app]
//
// A symbol spans its key line through the last content line of its block.
// Names are qualified, so they are only meaningful inside their file (see
// langConfig.fileScoped); a name repeated in one file (multi-document streams,
// duplicate step labels) gets a #2, #3 … suffix in file order.
//
// Handles: comments, block scalars (| and >, content never read as keys),
// multi-document --- / ... markers, flow collections and quoted scalars that
// span lines (skipped, not parsed), sequences at the same column as their key.
//
// Known gaps:
//   - keys inside a sequence item are not emitted (the item is the address)
//   - unnamed sequence items (and everything beneath them) are not addressable
//   - complex keys (? ), aliases-as-keys and multi-line plain keys are skipped
type YAMLSymbol struct {
	Type      string // "key" | "item"
	Name      string // qualified path
	StartLine int
	EndLine   int
}

// yamlMaxKeyDepth bounds how deep keys are emitted (path segments, counting a
// named item as one). Named items may sit one segment deeper, so a workflow's
// jobs.<id>.steps[<name>] is addressable while the steps' own keys are not.
const yamlMaxKeyDepth = 3

type yamlNode struct {
	parent     int    // index into nodes; -1 = document root
	item       bool   // sequence item (vs mapping key)
	key        string // mapping key
	label      string // item: value of its name: key
	idLabel    string // item: value of its id: key, the fallback label
	labelNode  int    // item: node index of the key its label came from; -1 = none
	indent     int    // column of the key / dash
	contentCol int    // item: column of its direct keys; -1 until the first
	open       bool   // key with no inline value: a nested block may follow
	start, end int    // 1-based lines
}

type yamlScanner struct {
	nodes []yamlNode
	stack []int
	last  int // last content line seen, the end of anything closed now

	blockScalar int  // ≥0: inside a | or > scalar owned by a node at this column
	flowDepth   int  // >0: inside a flow collection spanning lines
	quote       byte // non-zero: inside a quoted scalar spanning lines
}

func ParseYAML(src []byte) []YAMLSymbol {
	p := &yamlScanner{blockScalar: -1}
	for i, raw := range strings.Split(string(src), "\n") {
		p.line(i+1, strings.TrimRight(raw, "\r"))
	}
	p.closeTo(-1)
	return p.symbols()
}

func (p *yamlScanner) line(ln int, line string) {
	indent := 0
	for indent < len(line) && (line[indent] == ' ' || line[indent] == '\t') {
		indent++
	}
	body := line[indent:]
	if p.blockScalar >= 0 {
		if body == "" || indent > p.blockScalar {
			if body != "" {
				p.last = ln
			}
			return
		}
		p.blockScalar = -1
	}
	if p.flowDepth > 0 || p.quote != 0 {
		p.flowDepth, p.quote = yamlScanFlow(line, p.flowDepth, p.quote)
		p.last = ln
		return
	}
	if body == "" || body[0] == '#' {
		return
	}
	if indent == 0 && (strings.HasPrefix(line, "---") || strings.HasPrefix(line, "...")) &&
		(len(line) == 3 || line[3] == ' ' || line[3] == '\t') {
		p.closeTo(-1) // document boundary: everything open ends here
		return
	}
	p.node(ln, indent, body)
	p.last = ln
}

// node consumes one content line starting at column col: any number of
// sequence dashes, then at most one mapping key and its inline value.
func (p *yamlScanner) node(ln, col int, t string) {
	owner := col // column a bare block scalar's content must exceed
	for t[0] == '-' && (len(t) == 1 || t[1] == ' ' || t[1] == '\t') {
		p.pop(col, true)
		p.push(yamlNode{item: true, indent: col, contentCol: -1, labelNode: -1, start: ln})
		owner = col
		n := 1
		for n < len(t) && (t[n] == ' ' || t[n] == '\t') {
			n++
		}
		col += n
		t = t[n:]
		if t == "" || t[0] == '#' {
			return
		}
	}
	key, rest, ok := yamlKey(t)
	if !ok {
		p.value(t, owner) // a bare scalar (list entry or continuation line)
		return
	}
	p.pop(col, false)
	value := yamlValueText(rest)
	if len(p.stack) > 0 {
		if par := &p.nodes[p.stack[len(p.stack)-1]]; par.item {
			if par.contentCol < 0 {
				par.contentCol = col
			}
			if col == par.contentCol {
				switch key {
				case "name":
					par.label, par.labelNode = yamlScalar(value), len(p.nodes)
				case "id":
					par.idLabel = yamlScalar(value)
					if par.label == "" {
						par.labelNode = len(p.nodes)
					}
				}
			}
		}
	}
	p.push(yamlNode{key: key, indent: col, open: yamlStripProps(value) == "", start: ln})
	p.value(value, col)
}

// value inspects an inline value for constructs whose content spans lines.
func (p *yamlScanner) value(v string, ownerCol int) {
	v = yamlStripProps(strings.TrimSpace(v))
	if v == "" {
		return
	}
	switch v[0] {
	case '|', '>':
		p.blockScalar = ownerCol
	case '[', '{', '"', '\'':
		p.flowDepth, p.quote = yamlScanFlow(v, 0, 0)
	}
}

func (p *yamlScanner) push(n yamlNode) {
	n.parent = -1
	if len(p.stack) > 0 {
		n.parent = p.stack[len(p.stack)-1]
	}
	p.nodes = append(p.nodes, n)
	p.stack = append(p.stack, len(p.nodes)-1)
}

// pop closes every open node that a new node at col ends. A dash at the same
// column as an open key is that key's sequence (the `key:\n- item` style), so
// it doesn't close the key; a sibling dash does close the previous item.
func (p *yamlScanner) pop(col int, dash bool) {
	for len(p.stack) > 0 {
		top := &p.nodes[p.stack[len(p.stack)-1]]
		if top.indent < col || (top.indent == col && dash && !top.item && top.open) {
			return
		}
		top.end = p.last
		p.stack = p.stack[:len(p.stack)-1]
	}
}

// closeTo closes everything open (col -1 is below every column).
func (p *yamlScanner) closeTo(col int) {
	p.pop(col, false)
	p.blockScalar, p.flowDepth, p.quote = -1, 0, 0
}

// symbols qualifies each addressable node with its path and applies the depth
// bound. Nodes are in line order, so a parent is always named before its
// children and #n suffixes count in file order.
func (p *yamlScanner) symbols() []YAMLSymbol {
	qname := make([]string, len(p.nodes))
	depth := make([]int, len(p.nodes))
	ok := make([]bool, len(p.nodes)) // addressable: every ancestor item has a label
	seen := map[string]int{}
	var out []YAMLSymbol
	for i := range p.nodes {
		n := &p.nodes[i]
		prefix, d, good := "", 0, true
		if n.parent >= 0 {
			prefix, d, good = qname[n.parent], depth[n.parent], ok[n.parent]
		}
		var name string
		if n.item {
			label := n.label
			if label == "" {
				label = n.idLabel
			}
			good = good && label != ""
			name = prefix + "[" + label + "]"
		} else if prefix == "" {
			name = n.key
		} else {
			name = prefix + "." + n.key
		}
		d++
		emit := good && n.end >= n.start
		if n.item {
			emit = emit && d <= yamlMaxKeyDepth+1
		} else {
			// The key that labels an item is already its address.
			isLabel := n.parent >= 0 && p.nodes[n.parent].labelNode == i
			emit = emit && d <= yamlMaxKeyDepth && !isLabel
		}
		if emit {
			seen[name]++
			if c := seen[name]; c > 1 {
				name += "#" + strconv.Itoa(c)
			}
			typ := "key"
			if n.item {
				typ = "item"
			}
			out = append(out, YAMLSymbol{Type: typ, Name: name, StartLine: n.start, EndLine: n.end})
		}
		qname[i], depth[i], ok[i] = name, d, good
	}
	return out
}

// yamlKey splits "key: value" into its key and the text after the colon.
// Reports false for anything that isn't a block-mapping key.
func yamlKey(t string) (key, rest string, ok bool) {
	if t[0] == '"' || t[0] == '\'' {
		end := yamlQuoteEnd(t, 1, t[0])
		if end < 0 {
			return "", "", false
		}
		after := strings.TrimLeft(t[end+1:], " \t")
		if after == "" || after[0] != ':' || (len(after) > 1 && after[1] != ' ' && after[1] != '\t') {
			return "", "", false
		}
		return yamlScalar(t[:end+1]), after[1:], true
	}
	if strings.IndexByte("[{&*!|>%@`?#,", t[0]) >= 0 {
		return "", "", false
	}
	for i := 0; i < len(t); i++ {
		switch t[i] {
		case '#':
			if i > 0 && (t[i-1] == ' ' || t[i-1] == '\t') {
				return "", "", false // comment before any key colon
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

// yamlValueText trims an inline value and drops a trailing comment, leaving
// quoted scalars intact.
func yamlValueText(v string) string {
	v = strings.TrimSpace(v)
	if v == "" {
		return ""
	}
	if v[0] == '"' || v[0] == '\'' {
		if end := yamlQuoteEnd(v, 1, v[0]); end >= 0 {
			return v[:end+1]
		}
		return v
	}
	if i := strings.Index(v, " #"); i >= 0 {
		v = strings.TrimSpace(v[:i])
	}
	return v
}

// yamlStripProps drops leading anchor (&a) and tag (!t) properties.
func yamlStripProps(v string) string {
	for v != "" && (v[0] == '&' || v[0] == '!') {
		i := strings.IndexAny(v, " \t")
		if i < 0 {
			return ""
		}
		v = strings.TrimLeft(v[i:], " \t")
	}
	return v
}

// yamlScalar unquotes a one-line scalar for use as a label.
func yamlScalar(v string) string {
	v = strings.TrimSpace(v)
	if len(v) >= 2 && (v[0] == '"' || v[0] == '\'') && v[len(v)-1] == v[0] {
		inner := v[1 : len(v)-1]
		if v[0] == '\'' {
			return strings.ReplaceAll(inner, "''", "'")
		}
		return strings.ReplaceAll(inner, `\"`, `"`)
	}
	return v
}

// yamlQuoteEnd returns the index of the quote closing a scalar opened with q
// just before i, or -1 if it doesn't close on this line.
func yamlQuoteEnd(s string, i int, q byte) int {
	for ; i < len(s); i++ {
		switch {
		case q == '"' && s[i] == '\\':
			i++
		case s[i] == q:
			if q == '\'' && i+1 < len(s) && s[i+1] == '\'' {
				i++ // '' is an escaped quote
				continue
			}
			return i
		}
	}
	return -1
}

// yamlScanFlow advances flow-collection depth and open-quote state across one
// line, so a [ … ] or "…" that spans lines is skipped rather than parsed.
func yamlScanFlow(s string, depth int, quote byte) (int, byte) {
	for i := 0; i < len(s); i++ {
		c := s[i]
		if quote != 0 {
			if quote == '"' && c == '\\' {
				i++
			} else if c == quote {
				if quote == '\'' && i+1 < len(s) && s[i+1] == '\'' {
					i++
				} else {
					quote = 0
				}
			}
			continue
		}
		switch c {
		case '"', '\'':
			// A quote opens a scalar only at a token start; don't is plain text.
			if i == 0 || strings.IndexByte(" \t[{,:", s[i-1]) >= 0 {
				quote = c
			}
		case '#':
			if i == 0 || s[i-1] == ' ' || s[i-1] == '\t' {
				return depth, quote
			}
		case '[', '{':
			depth++
		case ']', '}':
			if depth > 0 {
				depth--
			}
		}
	}
	return depth, quote
}
