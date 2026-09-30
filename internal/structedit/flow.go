package structedit

import (
	"encoding/json"
	"strings"
)

// flowParser is a span-recording recursive-descent parser for JSON, and — with
// yaml set — for YAML flow collections ([a, b], {k: v}), which are JSON plus
// plain and single-quoted scalars. JSON mode tolerates // and /* */ comments
// and trailing commas, so tsconfig-style JSONC edits too.
type flowParser struct {
	src  []byte
	pos  int
	yaml bool
}

func (p *flowParser) ws() {
	for p.pos < len(p.src) {
		c := p.src[p.pos]
		switch {
		case c == ' ' || c == '\t' || c == '\n' || c == '\r':
			p.pos++
		case !p.yaml && c == '/' && p.pos+1 < len(p.src) && p.src[p.pos+1] == '/':
			p.skipLine()
		case !p.yaml && c == '/' && p.pos+1 < len(p.src) && p.src[p.pos+1] == '*':
			end := strings.Index(string(p.src[p.pos+2:]), "*/")
			if end < 0 {
				fail(p.pos, "unterminated /* comment")
			}
			p.pos += 2 + end + 2
		case p.yaml && c == '#' && (p.pos == 0 || isSpace(p.src[p.pos-1])):
			p.skipLine()
		default:
			return
		}
	}
}

func (p *flowParser) skipLine() {
	for p.pos < len(p.src) && p.src[p.pos] != '\n' {
		p.pos++
	}
}

func isSpace(c byte) bool { return c == ' ' || c == '\t' || c == '\n' || c == '\r' }

func (p *flowParser) value() *node {
	p.ws()
	if p.pos >= len(p.src) {
		fail(p.pos, "unexpected end of input, want a value")
	}
	switch c := p.src[p.pos]; {
	case c == '{':
		return p.collection(kMap, '}')
	case c == '[':
		return p.collection(kSeq, ']')
	case c == '"' || (p.yaml && c == '\''):
		return p.quoted()
	case p.yaml:
		return p.plain()
	default:
		return p.literal()
	}
}

func (p *flowParser) collection(k kind, close byte) *node {
	n := &node{kind: k, flow: true, start: p.pos}
	p.pos++
	for {
		p.ws()
		if p.pos >= len(p.src) {
			fail(n.start, "unclosed %q", p.src[n.start])
		}
		if p.src[p.pos] == close {
			p.pos++
			n.end = p.pos
			return n
		}
		e := &entry{start: p.pos}
		if k == kMap {
			key := p.mapKey()
			e.key, e.keyEnd = key.str, key.end
			p.ws()
			if p.pos >= len(p.src) || p.src[p.pos] != ':' {
				fail(p.pos, "want ':' after key %q", e.key)
			}
			p.pos++
			e.sep = p.pos
			e.val = p.value()
		} else {
			e.val = p.value()
			e.sep = e.val.start
			e.label = itemLabel(e.val)
		}
		n.entries = append(n.entries, e)
		p.ws()
		if p.pos < len(p.src) && p.src[p.pos] == ',' {
			p.pos++
			continue
		}
		if p.pos < len(p.src) && p.src[p.pos] == close {
			continue
		}
		fail(p.pos, "want ',' or %q", close)
	}
}

func (p *flowParser) mapKey() *node {
	c := p.src[p.pos]
	if c == '"' || (p.yaml && c == '\'') {
		return p.quoted()
	}
	if !p.yaml {
		fail(p.pos, "want a quoted key")
	}
	return p.plain()
}

func (p *flowParser) quoted() *node {
	q := p.src[p.pos]
	start := p.pos
	i := p.pos + 1
	for ; i < len(p.src); i++ {
		c := p.src[i]
		if q == '"' && c == '\\' {
			i++
			continue
		}
		if c == q {
			if q == '\'' && i+1 < len(p.src) && p.src[i+1] == '\'' {
				i++
				continue
			}
			break
		}
	}
	if i >= len(p.src) {
		fail(start, "unterminated string")
	}
	p.pos = i + 1
	return &node{kind: kScalar, start: start, end: p.pos, quote: q, str: unquote(string(p.src[start:p.pos]))}
}

// unquote decodes a JSON / YAML double-quoted or YAML single-quoted scalar.
func unquote(s string) string {
	if len(s) < 2 {
		return s
	}
	if s[0] == '\'' {
		return strings.ReplaceAll(s[1:len(s)-1], "''", "'")
	}
	var out string
	if json.Unmarshal([]byte(s), &out) == nil {
		return out
	}
	return s[1 : len(s)-1]
}

// literal reads a JSON number, true, false or null.
func (p *flowParser) literal() *node {
	start := p.pos
	for p.pos < len(p.src) && strings.IndexByte(",]}: \t\r\n/", p.src[p.pos]) < 0 {
		p.pos++
	}
	s := string(p.src[start:p.pos])
	if s == "" {
		fail(start, "unexpected %q", p.src[start])
	}
	if s != "true" && s != "false" && s != "null" && !isJSONNumber(s) {
		fail(start, "invalid JSON value %q (strings need double quotes)", s)
	}
	return &node{kind: kScalar, start: start, end: p.pos, str: s}
}

// plain reads a YAML plain scalar inside a flow collection: it runs to a flow
// indicator, a ": " key separator, or a " #" comment.
func (p *flowParser) plain() *node {
	start := p.pos
	end := start
	for p.pos < len(p.src) {
		c := p.src[p.pos]
		if c == ',' || c == ']' || c == '}' || c == '\n' || c == '\r' {
			break
		}
		if c == ':' && (p.pos+1 == len(p.src) || strings.IndexByte(" \t\r\n,]}", p.src[p.pos+1]) >= 0) {
			break
		}
		if c == '#' && p.pos > start && isSpace(p.src[p.pos-1]) {
			break
		}
		p.pos++
		if !isSpace(c) {
			end = p.pos
		}
	}
	if end == start {
		fail(start, "want a value")
	}
	p.pos = end
	return &node{kind: kScalar, start: start, end: end, str: string(p.src[start:end])}
}

func isJSONNumber(s string) bool {
	i := 0
	if i < len(s) && s[i] == '-' {
		i++
	}
	if i >= len(s) {
		return false
	}
	if s[i] == '0' {
		i++
	} else if s[i] >= '1' && s[i] <= '9' {
		for i < len(s) && s[i] >= '0' && s[i] <= '9' {
			i++
		}
	} else {
		return false
	}
	if i < len(s) && s[i] == '.' {
		i++
		d := i
		for i < len(s) && s[i] >= '0' && s[i] <= '9' {
			i++
		}
		if i == d {
			return false
		}
	}
	if i < len(s) && (s[i] == 'e' || s[i] == 'E') {
		i++
		if i < len(s) && (s[i] == '+' || s[i] == '-') {
			i++
		}
		d := i
		for i < len(s) && s[i] >= '0' && s[i] <= '9' {
			i++
		}
		if i == d {
			return false
		}
	}
	return i == len(s)
}
