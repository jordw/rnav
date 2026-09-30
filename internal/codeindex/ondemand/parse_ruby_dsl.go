package ondemand

import (
	"strings"

	"github.com/jordw/rnav/internal/lexkit"
)

// Rails / test-framework DSL calls that define a method (or a method-like
// member) without a `def`. Each is read by a lookahead over the statement — the
// main scanner then walks the same bytes normally, so a lambda's do…end or a
// string in the arguments keeps the block stack balanced.
//
// Kinds follow the parser's existing vocabulary: a call that defines behaviour
// (scope, delegate, define_method, alias_method, a test) is a "method"; one that
// defines an accessor for state (associations, attribute, attachments) is a
// "field", like attr_accessor; enum values are "constant", like enum cases in
// the C-family parsers. RSpec describe/context are "block", as in ERB.
var rbDSLKind = map[string]string{
	"scope":                   "method",
	"define_method":           "method",
	"alias_method":            "method",
	"delegate":                "method",
	"has_one":                 "field",
	"has_many":                "field",
	"belongs_to":              "field",
	"has_and_belongs_to_many": "field",
	"has_one_attached":        "field",
	"has_many_attached":       "field",
	"has_rich_text":           "field",
	"attribute":               "field",
	"alias_attribute":         "field",
	"enum":                    "field",
	// Test blocks: `test "x" do` defines test_x (ActiveSupport::Testing::
	// Declarative); RSpec examples and groups are named by their string.
	"test":     "method",
	"it":       "method",
	"specify":  "method",
	"scenario": "method",
	"describe": "block",
	"context":  "block",
	"feature":  "block",
}

// rbTok is one token of a DSL call's argument list.
type rbTok struct {
	kind  byte   // 's' symbol, 'q' plain string, 'i' interpolated string, 'l' label (key:), 'w' ident, 'W' %i/%w word, 'p' punctuation
	text  string // name / content / punctuation
	depth int    // bracket depth the token sits at
}

// parseDSL emits the symbols a DSL call defines. It returns false (emitting
// nothing) when the call's shape doesn't match — a local variable named
// `scope`, a `test` without a literal name — so the caller treats the word as
// an ordinary identifier.
func (p *rbParser) parseDSL(word, kind string) bool {
	parent := p.stack.NearestSym()
	inClass := parent >= 0 && (p.result.Symbols[parent].Type == "class" || p.result.Symbols[parent].Type == "module")
	// A test block's body can be the whole file (describe); only its call
	// line matters, so don't tokenize the body.
	block := kind == "block" || word == "test" || word == "it" || word == "specify" || word == "scenario"
	toks, endLine := rbStatementTokens(p.s.Src, p.s.Pos, p.s.Line, block)
	argDepth := 0
	if len(toks) > 0 && toks[0].kind == 'p' && toks[0].text == "(" {
		argDepth = 1
		toks = toks[1:]
	}
	if len(toks) == 0 {
		return false
	}
	start := p.s.Line
	emit := func(typ, name string) int {
		p.result.Symbols = append(p.result.Symbols, RubySymbol{
			Type: typ, Name: name, StartLine: start, EndLine: endLine, Parent: parent,
		})
		return len(p.result.Symbols) - 1
	}
	first := toks[0]
	name := ""
	if first.depth == argDepth && (first.kind == 's' || first.kind == 'q') {
		name = first.text
	}

	switch word {
	case "test", "it", "specify", "scenario", "describe", "context", "feature":
		// A string-named block whose `do` is on this line. `describe Foo` (a
		// constant) is skipped: its name would shadow the class it describes.
		if first.kind != 'q' || first.depth != argDepth || !rbHasDo(toks) {
			return false
		}
		if word == "test" {
			if !inClass {
				return false
			}
			name = "test_" + strings.Join(strings.Fields(name), "_")
		}
		idx := len(p.result.Symbols)
		p.result.Symbols = append(p.result.Symbols, RubySymbol{Type: kind, Name: name, StartLine: start, Parent: parent})
		p.pendingBlockSym = idx
		return true
	}

	if !inClass {
		return false
	}
	switch word {
	case "delegate":
		return p.dslDelegate(toks, argDepth, emit)
	case "enum":
		return p.dslEnum(toks, argDepth, emit)
	}
	if name == "" || !validRubyIdent(name) {
		return false
	}
	emit(kind, name)
	return true
}

// dslDelegate handles `delegate :a, :b, to: :x, prefix: true|:p`.
func (p *rbParser) dslDelegate(toks []rbTok, argDepth int, emit func(string, string) int) bool {
	var names []string
	opts := map[string]rbTok{}
	for i := 0; i < len(toks); i++ {
		t := toks[i]
		if t.depth != argDepth {
			continue
		}
		key := ""
		switch {
		case t.kind == 'l':
			key = t.text
		case (t.kind == 's' || t.kind == 'q') && i+1 < len(toks) && toks[i+1].text == "=>":
			key = t.text // :to => :x
			i++
		case t.kind == 's' || t.kind == 'q':
			names = append(names, t.text)
			continue
		default:
			continue
		}
		if i+1 < len(toks) {
			opts[key] = toks[i+1]
			i++
		}
	}
	to, ok := opts["to"]
	if !ok || len(names) == 0 {
		return false
	}
	prefix := ""
	if pt, ok := opts["prefix"]; ok {
		switch {
		case pt.kind == 'w' && pt.text == "true":
			prefix = to.text + "_"
		case pt.kind == 's' || pt.kind == 'q':
			prefix = pt.text + "_"
		}
	}
	emitted := false
	for _, n := range names {
		if n = prefix + n; validRubyIdent(n) {
			emit("method", n)
			emitted = true
		}
	}
	return emitted
}

// rbEnumOptions are enum's option keywords, never values.
var rbEnumOptions = map[string]bool{
	"prefix": true, "suffix": true, "_prefix": true, "_suffix": true, "default": true,
	"_default": true, "scopes": true, "_scopes": true, "validate": true, "instance_methods": true,
}

// dslEnum handles `enum status: { active: 0 }`, `enum status: [:a, :b]`,
// `enum :status, { a: 0 }`, `enum :status, %i[a b]` and the Rails 7 keyword
// form `enum :status, active: 0, archived: 1`. The enum's name is a "field";
// each value is a "constant".
func (p *rbParser) dslEnum(toks []rbTok, argDepth int, emit func(string, string) int) bool {
	first := toks[0]
	if first.depth != argDepth {
		return false
	}
	name := first.text
	var vals []string
	rest := toks[1:]
	switch first.kind {
	case 'l':
	case 's', 'q':
		// Rails 7 keyword values: labels at the argument depth.
		for _, t := range rest {
			if t.depth == argDepth && t.kind == 'l' && !rbEnumOptions[t.text] {
				vals = append(vals, t.text)
			}
		}
	default:
		return false
	}
	if len(vals) == 0 {
		// Values in the first container after the name: { k: v } or [:a] / %i[a].
		for i, t := range rest {
			if t.depth == argDepth && t.kind == 'W' {
				vals = append(vals, strings.Fields(t.text)...)
				break
			}
			if t.depth == argDepth && t.kind == 'p' && (t.text == "{" || t.text == "[") {
				hash := t.text == "{"
				for j := i + 1; j < len(rest) && rest[j].depth > argDepth; j++ {
					v := rest[j]
					if v.depth != argDepth+1 {
						continue
					}
					switch {
					case hash && v.kind == 'l':
						vals = append(vals, v.text)
					case hash && (v.kind == 's' || v.kind == 'q') && j+1 < len(rest) && rest[j+1].text == "=>":
						vals = append(vals, v.text)
					case !hash && (v.kind == 's' || v.kind == 'q'):
						vals = append(vals, v.text)
					}
				}
				break
			}
		}
	}
	if !validRubyIdent(name) {
		return false
	}
	emit("field", name)
	for _, v := range vals {
		if validRubyIdent(v) {
			emit("constant", v)
		}
	}
	return true
}

func rbHasDo(toks []rbTok) bool {
	for _, t := range toks {
		if t.kind == 'w' && t.text == "do" {
			return true
		}
	}
	return false
}

// rbStatementTokens tokenizes the Ruby statement starting at pos (just past the
// call's name) and returns its tokens and the line it ends on. The statement
// runs to a newline at bracket depth 0 that doesn't follow a continuation (`,`,
// `\`, an operator, an open `do`/`{`). Block bodies (do…end, {…}) are part of
// the statement, so a multi-line `scope :x, -> do … end` spans all its lines.
// Only the tokens a DSL reader needs are recognized; everything else is skipped.
//
// oneLine stops at the first newline regardless, for callers that only need
// the call's own line.
func rbStatementTokens(src []byte, pos, line int, oneLine bool) ([]rbTok, int) {
	var toks []rbTok
	depth := 0 // (, [, {, do/keyword blocks
	cont := false
	lineStart := false // at the first token of a continuation line
	i := pos
	for i < len(src) {
		c := src[i]
		switch {
		case c == '\n':
			if oneLine || (depth == 0 && !cont) {
				return toks, line
			}
			line++
			i++
			lineStart = true
			continue
		case c == ' ' || c == '\t' || c == '\r':
			i++
			continue
		case c == '\\' && i+1 < len(src) && src[i+1] == '\n':
			line++
			i += 2
			continue
		case c == '#':
			for i < len(src) && src[i] != '\n' {
				i++
			}
			continue
		}
		atLineStart := lineStart
		lineStart = false
		cont = false
		switch {
		case c == '"' || c == '\'' || c == '`':
			j, text, interp, nl := rbScanQuoted(src, i)
			line += nl
			k := byte('q')
			if interp {
				k = 'i'
			}
			if j < len(src) && src[j] == ':' && (j+1 >= len(src) || src[j+1] != ':') {
				k = 'l' // "key": value
				j++
			}
			toks = append(toks, rbTok{kind: k, text: text, depth: depth})
			i = j
		case c == ':' && i+1 < len(src) && (lexkit.DefaultIdentStart[src[i+1]] || src[i+1] == '"' || src[i+1] == '\''):
			if src[i+1] == '"' || src[i+1] == '\'' {
				j, text, interp, nl := rbScanQuoted(src, i+1)
				line += nl
				if !interp {
					toks = append(toks, rbTok{kind: 's', text: text, depth: depth})
				}
				i = j
				continue
			}
			j := rbIdentEnd(src, i+1)
			toks = append(toks, rbTok{kind: 's', text: string(src[i+1 : j]), depth: depth})
			i = j
		case c == '%' && i+2 < len(src) && (src[i+1] == 'i' || src[i+1] == 'w') && strings.IndexByte("[({<", src[i+2]) >= 0:
			closer := map[byte]byte{'[': ']', '(': ')', '{': '}', '<': '>'}[src[i+2]]
			j := i + 3
			for j < len(src) && src[j] != closer {
				if src[j] == '\n' {
					line++
				}
				j++
			}
			toks = append(toks, rbTok{kind: 'W', text: string(src[i+3 : j]), depth: depth})
			i = j + 1
		case lexkit.DefaultIdentStart[c]:
			j := rbIdentEnd(src, i)
			w := string(src[i:j])
			if j < len(src) && src[j] == ':' && (j+1 >= len(src) || src[j+1] != ':') {
				toks = append(toks, rbTok{kind: 'l', text: w, depth: depth})
				i = j + 1
				cont = true
				continue
			}
			i = j
			switch w {
			case "do":
				toks = append(toks, rbTok{kind: 'w', text: w, depth: depth})
				depth++
				continue
			case "end":
				if depth > 0 {
					depth--
				}
			case "if", "unless", "while", "until", "case", "begin", "def":
				if atLineStart {
					depth++
				}
			}
			toks = append(toks, rbTok{kind: 'w', text: w, depth: depth})
		case c == '(' || c == '[' || c == '{':
			toks = append(toks, rbTok{kind: 'p', text: string(c), depth: depth})
			depth++
			i++
		case c == ')' || c == ']' || c == '}':
			if depth > 0 {
				depth--
			}
			toks = append(toks, rbTok{kind: 'p', text: string(c), depth: depth})
			i++
		case c == '=' && i+1 < len(src) && src[i+1] == '>':
			toks = append(toks, rbTok{kind: 'p', text: "=>", depth: depth})
			i += 2
			cont = true
		case c == ',':
			toks = append(toks, rbTok{kind: 'p', text: ",", depth: depth})
			i++
			cont = true
		default:
			// Operators (->, ||, +, .) — a trailing one continues the line.
			cont = strings.IndexByte("-+*/|&.=<>?", c) >= 0
			i++
		}
	}
	return toks, line
}

func rbIdentEnd(src []byte, i int) int {
	j := i
	for j < len(src) && lexkit.DefaultIdentCont[src[j]] {
		j++
	}
	if j < len(src) && (src[j] == '?' || src[j] == '!') && (j+1 >= len(src) || src[j+1] != '=') {
		j++
	}
	return j
}

// rbScanQuoted reads a quoted literal starting at src[i] (the quote) and
// returns the index past it, its content, whether it interpolates (#{…} in a
// double-quoted string), and the newlines it spans.
func rbScanQuoted(src []byte, i int) (end int, text string, interp bool, newlines int) {
	q := src[i]
	j := i + 1
	var b strings.Builder
	for j < len(src) && src[j] != q {
		switch {
		case src[j] == '\\' && j+1 < len(src):
			b.WriteByte(src[j+1])
			j += 2
			continue
		case q != '\'' && src[j] == '#' && j+1 < len(src) && src[j+1] == '{':
			interp = true
		case src[j] == '\n':
			newlines++
		}
		b.WriteByte(src[j])
		j++
	}
	if j < len(src) {
		j++
	}
	return j, b.String(), interp, newlines
}
