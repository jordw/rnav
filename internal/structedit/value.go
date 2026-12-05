package structedit

import (
	"bytes"
	"encoding/json"
	"fmt"
	"strings"
)

// literal is the parsed command-line value.
type literal struct {
	raw    string // as given, trimmed
	v      any    // string, bool, nil, json.Number, []any, []kv
	flow   bool   // raw is a flow collection or quoted scalar that parsed whole
	block  bool   // raw is multi-line YAML block text (not a flow literal)
	forced bool   // --string
}

type kv struct {
	k string
	v any
}

// parseLiteral reads the value argument as a JSON/YAML scalar or flow literal:
// http2and3 is a string, true/false/null booleans and null, 42 a number,
// [master] and {"a": 1} collections. Multi-line text that is not a flow
// literal is a YAML block value. With asString every value is a string.
func parseLiteral(raw string, asString bool) literal {
	if asString {
		return literal{raw: raw, v: raw, forced: true}
	}
	t := strings.TrimSpace(raw)
	lit := literal{raw: t}
	if t != "" && strings.IndexByte("[{\"'", t[0]) >= 0 {
		if n, ok := parseFlowLiteral(t); ok {
			lit.v, lit.flow = n, true
			return lit
		}
	}
	if strings.Contains(t, "\n") {
		lit.block = true
		lit.v = t
		return lit
	}
	if t == "" {
		lit.v = "" // an empty argument is the empty string, not null
		return lit
	}
	lit.v = typedScalar(t)
	return lit
}

func parseFlowLiteral(t string) (v any, ok bool) {
	defer func() {
		if recover() != nil {
			ok = false
		}
	}()
	src := []byte(t)
	fp := &flowParser{src: src, yaml: true}
	n := fp.value()
	fp.ws()
	if fp.pos != len(src) {
		return nil, false
	}
	return toValue(n), true
}

func toValue(n *node) any {
	switch n.kind {
	case kMap:
		out := []kv{}
		for _, e := range n.entries {
			out = append(out, kv{e.key, toValue(e.val)})
		}
		return out
	case kSeq:
		out := []any{}
		for _, e := range n.entries {
			out = append(out, toValue(e.val))
		}
		return out
	}
	if n.quote != 0 {
		return n.str
	}
	return typedScalar(n.str)
}

func typedScalar(s string) any {
	switch s {
	case "true":
		return true
	case "false":
		return false
	case "null", "~", "":
		return nil
	}
	if isJSONNumber(s) {
		return json.Number(s)
	}
	return s
}

// encodeJSON renders v as compact JSON with a space after ':' and ','.
func encodeJSON(v any) string {
	var b strings.Builder
	writeJSON(&b, v)
	return b.String()
}

func writeJSON(b *strings.Builder, v any) {
	switch x := v.(type) {
	case nil:
		b.WriteString("null")
	case bool:
		fmt.Fprint(b, x)
	case json.Number:
		b.WriteString(string(x))
	case string:
		b.WriteString(jsonString(x))
	case []any:
		b.WriteByte('[')
		for i, e := range x {
			if i > 0 {
				b.WriteString(", ")
			}
			writeJSON(b, e)
		}
		b.WriteByte(']')
	case []kv:
		b.WriteByte('{')
		for i, e := range x {
			if i > 0 {
				b.WriteString(", ")
			}
			b.WriteString(jsonString(e.k))
			b.WriteString(": ")
			writeJSON(b, e.v)
		}
		b.WriteByte('}')
	}
}

func jsonString(s string) string {
	var buf bytes.Buffer
	enc := json.NewEncoder(&buf)
	enc.SetEscapeHTML(false)
	_ = enc.Encode(s)
	return strings.TrimRight(buf.String(), "\n")
}

// renderJSON is the value text for a JSON document. Text that is already valid
// JSON is kept as typed (its spacing included); anything else is encoded.
func renderJSON(lit literal) (string, error) {
	if lit.forced {
		return jsonString(lit.raw), nil
	}
	if lit.block {
		return "", fmt.Errorf("value is multi-line but not a JSON literal")
	}
	if lit.raw != "" && json.Valid([]byte(lit.raw)) {
		return lit.raw, nil
	}
	return encodeJSON(lit.v), nil
}

// renderYAML is the value text for a YAML document. oldQuote is the quote style
// of the scalar being replaced (0 for plain or none): a string written over a
// quoted string keeps its quotes.
func renderYAML(lit literal, oldQuote byte) string {
	s, isStr := lit.v.(string)
	switch {
	case lit.block:
		return lit.raw
	case lit.forced || (isStr && !lit.flow):
		if oldQuote == '\'' {
			return "'" + strings.ReplaceAll(s, "'", "''") + "'"
		}
		if oldQuote == 0 && plainSafe(s) && (!lit.forced || !looksTyped(s)) {
			return s
		}
		return jsonString(s)
	case lit.flow:
		return lit.raw
	}
	return lit.raw
}

// yamlKeyText renders a mapping key, quoting it when plain would misparse.
func yamlKeyText(k string) string {
	if plainSafe(k) {
		return k
	}
	return jsonString(k)
}

// plainSafe reports whether s can be written as a YAML plain scalar and read
// back as the same string (ignoring typing, see looksTyped).
func plainSafe(s string) bool {
	if s == "" || s != strings.TrimSpace(s) || strings.ContainsAny(s, "\n\r\t") {
		return false
	}
	if strings.IndexByte("?:,[]{}#&*!|>'\"%@`", s[0]) >= 0 {
		return false
	}
	// Flow indicators end a plain scalar inside [ ] / { }: x,y written into a
	// flow list would become two items. Quote them anywhere.
	if strings.ContainsAny(s, ",[]{}") {
		return false
	}
	if s[0] == '-' && (len(s) == 1 || s[1] == ' ' || strings.HasPrefix(s, "---")) {
		return false
	}
	return !strings.Contains(s, ": ") && !strings.Contains(s, " #") && !strings.HasSuffix(s, ":")
}

// looksTyped reports whether a plain s would be read back as something other
// than a string (bool, null, number).
func looksTyped(s string) bool {
	switch strings.ToLower(s) {
	case "true", "false", "yes", "no", "on", "off", "y", "n", "null", "~", ".inf", "-.inf", ".nan":
		return true
	}
	if isJSONNumber(s) {
		return true
	}
	// YAML 1.1/1.2 numeric forms JSON lacks: +1, .5, 0x1F, 0o17, 1_000.
	t := strings.TrimLeft(s, "+-")
	if t == "" {
		return false
	}
	if strings.HasPrefix(t, "0x") || strings.HasPrefix(t, "0o") {
		return true
	}
	digits := 0
	for _, c := range t {
		switch {
		case c >= '0' && c <= '9':
			digits++
		case c == '.' || c == '_' || c == 'e' || c == 'E':
		default:
			return false
		}
	}
	return digits > 0
}

// indentLines prefixes every line after the first with prefix.
func indentLines(s, prefix string) string {
	if !strings.Contains(s, "\n") {
		return s
	}
	lines := strings.Split(s, "\n")
	for i := 1; i < len(lines); i++ {
		if lines[i] != "" {
			lines[i] = prefix + lines[i]
		}
	}
	return strings.Join(lines, "\n")
}

// indentBlock prefixes every non-blank line with prefix.
func indentBlock(s, prefix string) string {
	lines := strings.Split(s, "\n")
	for i := range lines {
		if strings.TrimSpace(lines[i]) != "" {
			lines[i] = prefix + lines[i]
		}
	}
	return strings.Join(lines, "\n")
}
