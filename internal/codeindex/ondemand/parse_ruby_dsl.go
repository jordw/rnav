package ondemand

import (
	"strings"

	"github.com/jordw/rnav/internal/lexkit"
)

// Core-Ruby calls that define a method without a `def` (attr_* is handled by
// parseAttrs). Each is read by a lookahead over the statement — the main
// scanner then walks the same bytes normally, so a block's do…end or a string
// in the arguments keeps the block stack balanced.
//
// Only the language's own Module methods live here: library/framework DSLs
// (ActiveRecord associations, test-framework blocks) are deliberately not
// recognized — rnav stays framework-agnostic.
var rbDSLKind = map[string]string{
	"define_method": "method",
	"alias_method":  "method",
}

// rbTok is one token of a DSL call's argument list.
type rbTok struct {
	kind  byte   // 's' symbol, 'q' plain string, 'i' interpolated string, 'l' label (key:), 'w' ident, 'W' %i/%w word, 'p' punctuation
	text  string // name / content / punctuation
	depth int    // bracket depth the token sits at
}

// parseDSL emits the symbols a DSL call defines. It returns false (emitting
// nothing) when the call's shape doesn't match — outside a class/module, or
// without a literal name — so the caller treats the word as an ordinary
// identifier.
func (p *rbParser) parseDSL(word, kind string) bool {
	parent := p.stack.NearestSym()
	inClass := parent >= 0 && (p.result.Symbols[parent].Type == "class" || p.result.Symbols[parent].Type == "module")
	toks, endLine := rbStatementTokens(p.s.Src, p.s.Pos, p.s.Line, false)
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

	if !inClass || name == "" || !validRubyIdent(name) {
		return false
	}
	emit(kind, name)
	return true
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
