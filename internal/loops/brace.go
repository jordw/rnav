package loops

import (
	"bytes"

	"github.com/jordw/rnav/internal/lexkit"
)

// braceIterators are callback-taking iteration methods across the brace
// languages: JS/TS arrays, Java streams, Kotlin/Swift/Scala collections, Rust
// iterators. The callback — the call's parens, or a trailing-lambda brace —
// runs per element.
var braceIterators = setOf(
	"forEach", "for_each", "map", "flatMap", "flat_map", "filter", "filter_map", "reduce",
	"reduceRight", "fold", "some", "every", "find", "findIndex", "findLast", "any", "all",
	"each", "forEachIndexed", "mapIndexed", "mapNotNull", "onEach", "compactMap", "sortBy",
	"sortedBy", "groupBy", "associateBy", "sumOf", "count", "retain", "take_while", "skip_while",
	"try_for_each", "par_iter_map", "forEachOrdered",
)

// braceLoopKeywords open a loop whose body is the next `{` at the same depth.
var braceLoopKeywords = setOf("for", "while", "foreach", "do", "repeat", "loop")

type braceFrame struct {
	kind  byte // '{', '(', '['
	loop  bool
	label string
	open  int
}

// scanBrace finds for/while/do/foreach loops with a braced body, and iterator
// calls (.forEach(...), .map { ... }), in C-family source. Brace-less bodies
// (`for (...) stmt;`) are not tracked. mode adds JS/TS string rules and, for
// JSX files, steps over JSX text (see jsxScan); braceC is everything else.
func scanBrace(src []byte, mode braceMode) []Loop {
	js, jsx := mode != braceC, mode == braceJSX
	s := lexkit.New(src)
	var stack []braceFrame
	type span struct {
		label     string
		open, end int
	}
	var out []span
	// A loop keyword waits for its body's `{` at the same depth. A C-style
	// header is parenthesized, so a `;` after it means a brace-less body; a
	// Go/Rust header isn't (`for i := 0; i < n; i++ {`), so its own `;` must
	// not cancel it — the end of the line does instead.
	pendKw, pendAt, pendDepth, pendParen := "", 0, -1, false
	lastIdent, lastDot, value := "", false, false
	// JSX: jsxWait holds the elements whose `{…}` expression is being lexed
	// as code, each resumed when its frame closes. snap is the state before
	// the outermost element, restored if that element never closes: the scan
	// then resumes just after its `<`, so a misread `<` loses nothing the
	// plain scan would have found. Rescans are charged to jsxBudget (one
	// file's length) to stay linear; once it's spent JSX is off, and so are
	// the JS string rules, leaving exactly the plain C-family scan.
	var jsxWait []jsxState
	type snapshot struct {
		pos, out, pendAt, pendDepth int
		// Frames below low are as they were at the snapshot; saved holds the
		// ones popped since from below its stack length, top first.
		low       int
		saved     []braceFrame
		pendKw    string
		pendParen bool
	}
	var snap *snapshot
	jsxOff, jsxBudget, failAt := false, len(src), len(src)
	// strayQuote[0] (") and [1] (') is the last failed JS string scan's span.
	strayQuote := [2][2]int{{-1, -1}, {-1, -1}}
	// runJSX scans JSX from i in state st up to the element's end, its next
	// `{` (pushed as a code frame, the element waiting on it) or a failure,
	// which jumps to EOF to rewind.
	runJSX := func(st jsxState, i int) {
		i, r := jsxScan(src, i, &st)
		s.Pos = i
		lastIdent, lastDot, value = "", false, true
		switch r {
		case jsxExpr:
			st.frame = len(stack)
			jsxWait = append(jsxWait, st)
			stack = append(stack, braceFrame{kind: '{', open: i})
			s.Pos++
			value = false
		case jsxFail:
			failAt, s.Pos = i, len(src) // rewind
		case jsxDone:
			if len(jsxWait) == 0 {
				snap = nil
			}
		}
	}
	pop := func(kind byte, end int) {
		for i := len(stack) - 1; i >= 0; i-- {
			if stack[i].kind == kind {
				for j := len(stack) - 1; j >= i; j-- {
					if stack[j].loop {
						out = append(out, span{stack[j].label, stack[j].open, end})
					}
				}
				if snap != nil {
					for ; snap.low > i; snap.low-- {
						snap.saved = append(snap.saved, stack[snap.low-1])
					}
				}
				stack = stack[:i]
				return
			}
		}
	}
	for {
		if s.EOF() {
			if snap == nil {
				break
			}
			stack = stack[:snap.low]
			for i := len(snap.saved) - 1; i >= 0; i-- {
				stack = append(stack, snap.saved[i])
			}
			out = out[:snap.out]
			pendKw, pendAt, pendDepth, pendParen = snap.pendKw, snap.pendAt, snap.pendDepth, snap.pendParen
			jsxBudget -= failAt - snap.pos
			failAt = len(src)
			s.Pos = snap.pos + 1
			lastIdent, lastDot, value = "", false, false
			jsxWait, snap, jsxOff = nil, nil, jsxBudget <= 0
			continue
		}
		c := s.Peek()
		switch {
		case c == '/' && (s.PeekAt(1) == '/' || s.PeekAt(1) == '*'):
			lexkit.CFamilyStrings(&s)
		case js && !jsxOff && (c == '"' || c == '\''):
			// A JS string closes on its line (a backslash-newline continues
			// it); a quote with no close is stray — step over just it. A
			// failed scan from p to e saw every same quote inside as `\"`, so
			// one of them is stray too: scanning from it would fail the same
			// way, and rescanning each would be quadratic (`x=\"\"\"…`).
			q := 0
			if c == '\'' {
				q = 1
			}
			if f := strayQuote[q]; s.Pos > f[0] && s.Pos < f[1] {
				s.Pos++
			} else if end, ok := jsStringEnd(src, s.Pos); ok {
				for ; s.Pos < end; s.Pos++ {
					if src[s.Pos] == '\n' {
						s.Line++
					}
				}
			} else {
				strayQuote[q] = [2]int{s.Pos, end}
				s.Pos++
			}
			lastIdent, value = "", true
		case jsx && !jsxOff && c == '<' && !value && (s.Pos == 0 || src[s.Pos-1] != '<') && jsxLooksLikeTag(src, s.Pos):
			// (`x<<k`: the second `<` follows an operator but isn't a tag.)
			if snap == nil && len(jsxWait) == 0 {
				snap = &snapshot{pos: s.Pos, out: len(out), low: len(stack),
					pendKw: pendKw, pendAt: pendAt, pendDepth: pendDepth, pendParen: pendParen}
			}
			runJSX(jsxState{inTag: true}, s.Pos+1)
		case c == '"' || c == '`':
			lexkit.CFamilyStrings(&s)
			lastIdent, value = "", true
		case c == '\'':
			// A char literal closes on its own line; otherwise it's a Rust
			// lifetime / label ('a) — step over the quote.
			end := s.Pos + 1
			for end < len(src) && src[end] != '\'' && src[end] != '\n' {
				if src[end] == '\\' {
					end++
				}
				end++
			}
			if end < len(src) && src[end] == '\'' && end-s.Pos <= 12 {
				s.Pos = end + 1
			} else {
				s.Pos++
			}
			lastIdent, value = "", true
		case c == '/' && !value:
			// A regex literal can't span lines (JS/TS); a `/` with no closing
			// `/` on its line — a JSX `</div>`, a misjudged division — is an
			// operator, or the regex scan would swallow later lines' braces.
			// A Swift extended literal `#/ … /#` may span lines: it ends at `/#`.
			// A `</` is a JSX closing tag, never a regex: read as one, `</p> // {`
			// would hide the comment and lex its `{` as code.
			if s.Pos > 0 && src[s.Pos-1] == '<' {
				s.Pos++
				lastIdent, value = "", false
			} else if s.Pos > 0 && src[s.Pos-1] == '#' {
				if end := extendedRegexEnd(src, s.Pos); end > 0 {
					for ; s.Pos < end; s.Pos++ {
						if src[s.Pos] == '\n' {
							s.Line++
						}
					}
					value = true
				} else {
					s.Pos++
					lastIdent, value = "", false
				}
			} else if regexClosesOnLine(src, s.Pos) {
				s.ScanSlashRegex()
				value = true
			} else {
				s.Pos++
				lastIdent, value = "", false
			}
		case lexkit.DefaultIdentStart[c]:
			start := s.Pos
			s.ScanIdentTable(&lexkit.DefaultIdentStart, &lexkit.DefaultIdentCont)
			word := string(src[start:s.Pos])
			if !lastDot && braceLoopKeywords[word] {
				if word != "loop" && word != "repeat" || nextNonSpaceAt(src, s.Pos) == '{' {
					pendKw, pendAt, pendDepth = word, start, len(stack)
					pendParen = nextNonSpaceAt(src, s.Pos) == '('
				}
				lastIdent, value = "", false
			} else if js && !lastDot && jsOperandKeywords[word] {
				lastIdent, value = "", false // `return <p/>`, `return /re/`
			} else {
				lastIdent, value = word, true
			}
			if lastDot {
				lastIdent = "." + word
			}
			lastDot = false
		case c == '.':
			s.Pos++
			lastDot = true
			value = false
		case c == '(' || c == '[' || c == '{':
			f := braceFrame{kind: c, open: s.Pos}
			if c == '{' && pendKw != "" && pendDepth == len(stack) {
				f.loop, f.label, f.open = true, pendKw, pendAt
				pendKw = ""
			} else if c != '[' && len(lastIdent) > 1 && lastIdent[0] == '.' && braceIterators[lastIdent[1:]] {
				f.loop, f.label = true, lastIdent
			}
			stack = append(stack, f)
			s.Pos++
			lastIdent, lastDot, value = "", false, false
		case c == ')' || c == ']' || c == '}':
			s.Pos++
			switch c {
			case ')':
				pop('(', s.Pos)
			case ']':
				pop('[', s.Pos)
			default:
				pop('{', s.Pos)
			}
			if c == '}' && pendDepth > len(stack) {
				pendKw = ""
			}
			lastIdent, lastDot, value = "", false, c != '}'
			if n := len(jsxWait); n > 0 && len(stack) <= jsxWait[n-1].frame {
				st := jsxWait[n-1]
				jsxWait = jsxWait[:n-1]
				runJSX(st, s.Pos)
			}
		case c == ';':
			s.Pos++
			if pendDepth == len(stack) && pendParen {
				pendKw = "" // a brace-less body, or `} while (x);`
			}
			lastIdent, lastDot, value = "", false, false
		case c == '\n':
			s.Next()
			if pendKw != "" && !pendParen && pendDepth == len(stack) && nextNonSpaceAt(src, s.Pos) != '{' {
				pendKw = ""
			}
		case c == ' ' || c == '\t' || c == '\r':
			s.Next()
		case lexkit.IsASCIIDigit(c):
			for !s.EOF() && (lexkit.IsASCIIAlnum(s.Peek()) || s.Peek() == '_') {
				s.Pos++
			}
			lastIdent, value = "", true
		case js && value && (c == '+' || c == '-') && s.PeekAt(1) == c:
			s.Pos += 2 // postfix `i++`, `n--`: still a value (`i++<n`)
			lastIdent = ""
		default:
			s.Pos++
			if c != '?' && c != '!' { // x?.map / x!.map keep the chain
				lastIdent, value = "", false
			} else if js && c == '?' {
				value = false // `a ? <p/> : …`
			}
		}
	}
	for len(stack) > 0 {
		pop(stack[len(stack)-1].kind, len(src))
	}
	lt := newLineTable(src)
	loops := make([]Loop, 0, len(out))
	for _, sp := range out {
		l, c := lt.pos(sp.open)
		el, ec := lt.pos(max(sp.end-1, sp.open))
		loops = append(loops, Loop{Kind: sp.label, Line: l, Col: c, EndLine: el, EndCol: ec})
	}
	return loops
}

func nextNonSpaceAt(src []byte, i int) byte {
	for i < len(src) && (src[i] == ' ' || src[i] == '\t' || src[i] == '\n' || src[i] == '\r') {
		i++
	}
	if i < len(src) {
		return src[i]
	}
	return 0
}

// extendedRegexEnd returns the offset just past the `/#` closing the Swift
// extended regex literal whose opening `/` (after `#`) is at i, honouring `\`
// escapes, or -1 if it never closes.
func extendedRegexEnd(src []byte, i int) int {
	for i++; i < len(src); i++ {
		switch {
		case src[i] == '\\':
			i++
		case src[i] == '/' && i+1 < len(src) && src[i+1] == '#':
			return i + 2
		}
	}
	return -1
}

// regexClosesOnLine reports whether the `/` at i has a closing `/` before the
// next newline, outside a `[...]` class and honouring `\` escapes.
func regexClosesOnLine(src []byte, i int) bool {
	inClass := false
	for i++; i < len(src) && src[i] != '\n'; i++ {
		switch src[i] {
		case '\\':
			if i+1 < len(src) && src[i+1] == '\n' {
				return false
			}
			i++
		case '[':
			inClass = true
		case ']':
			inClass = false
		case '/':
			if !inClass {
				return true
			}
		}
	}
	return false
}

// jsStringEnd returns the end of the JS '…' or "…" string at i: just past its
// closing quote, with ok; or, not ok, at the unescaped newline (or EOF) that
// cuts it off. A backslash-newline continues the string.
func jsStringEnd(src []byte, i int) (end int, ok bool) {
	q := src[i]
	for i++; i < len(src); i++ {
		switch src[i] {
		case '\\':
			i++
			if i+1 < len(src) && src[i] == '\r' && src[i+1] == '\n' {
				i++
			}
		case q:
			return i + 1, true
		case '\n':
			return i, false
		}
	}
	return len(src), false
}

// braceMode picks scanBrace's dialect: plain C-family, JS/TS (strings end
// at a newline), or JSX-bearing JS (.js .jsx .mjs .cjs .tsx), whose element
// text is stepped over.
type braceMode int

const (
	braceC braceMode = iota
	braceJS
	braceJSX
)

// jsOperandKeywords are JS keywords after which an operand — a regex, a JSX
// element — may follow.
var jsOperandKeywords = setOf("return", "typeof", "void", "delete", "throw", "new", "in", "of",
	"instanceof", "yield", "await", "case", "else", "do")

// jsxState is where a JSX element scan stands: depth open elements, and
// whether it is inside a tag (attributes) or in children (text). frame is
// the stack index of the `{…}` expression frame it waits on.
type jsxState struct {
	depth, frame int
	inTag        bool
}

const (
	jsxDone = iota // the outermost element closed
	jsxExpr        // stopped at a `{` expression
	jsxFail        // ran out of source, or met something not JSX
)

// jsxScan steps over JSX from i: tag names, attribute strings (raw, may span
// lines) and children text (raw: quotes, apostrophes and slashes are text),
// tracking nested elements. It stops at the element's end, at a `{` (in a
// tag or in children), or where it fails (EOF, a malformed closing tag),
// returning the position and why.
func jsxScan(src []byte, i int, st *jsxState) (int, int) {
	for i < len(src) {
		c := src[i]
		if st.inTag {
			switch {
			case c == '{':
				return i, jsxExpr
			case c == '>':
				i++
				st.inTag = false
				st.depth++
			case c == '/' && i+1 < len(src) && src[i+1] == '>':
				i += 2
				st.inTag = false
				if st.depth == 0 {
					return i, jsxDone
				}
			case c == '/' && i+1 < len(src) && src[i+1] == '*':
				k := bytes.Index(src[i+2:], []byte("*/"))
				if k < 0 {
					return len(src), jsxFail
				}
				i += k + 4
			case c == '/' && i+1 < len(src) && src[i+1] == '/':
				for i < len(src) && src[i] != '\n' {
					i++
				}
			case c == '"' || c == '\'':
				k := bytes.IndexByte(src[i+1:], c)
				if k < 0 {
					return len(src), jsxFail
				}
				i += k + 2
			default:
				i++
			}
			continue
		}
		switch c {
		case '{':
			return i, jsxExpr
		case '<':
			j := i + 1
			for j < len(src) && (src[j] == ' ' || src[j] == '\t' || src[j] == '\r' || src[j] == '\n') {
				j++
			}
			switch {
			case j < len(src) && src[j] == '/':
				// `</name>`; anything else means this wasn't JSX after all.
				k := skipSpace(src, j+1)
				for k < len(src) && (lexkit.DefaultIdentCont[src[k]] || src[k] == '.' || src[k] == '-' || src[k] == ':') {
					k++
				}
				if k = skipSpace(src, k); k >= len(src) || src[k] != '>' {
					return k, jsxFail
				}
				i = k + 1
				if st.depth--; st.depth <= 0 {
					return i, jsxDone
				}
			case j == i+1 && j < len(src) && (src[j] == '>' || lexkit.DefaultIdentStart[src[j]]):
				i++
				st.inTag = true
			default:
				i++
			}
		default:
			i++
		}
	}
	return len(src), jsxFail
}

// jsxLooksLikeTag reports whether the `<` at i, in operand position, opens
// a JSX element rather than a TSX generic arrow or type parameter list:
// `<T,>(x) => x`, `<T extends U>(x) => x` and a bare `<T>` followed by `(`
// are not JSX (the rules of ondemand's tsLooksLikeJSX), nor are `<T = U>`,
// `<const T>`, `<in T>` and `<out T>`.
func jsxLooksLikeTag(src []byte, i int) bool {
	i++
	if i < len(src) && src[i] == '>' {
		return true // fragment <>
	}
	if i >= len(src) || !lexkit.DefaultIdentStart[src[i]] {
		return false
	}
	name := i
	for i < len(src) && (lexkit.DefaultIdentCont[src[i]] || src[i] == '.' || src[i] == '-' || src[i] == ':') {
		i++
	}
	k := skipSpace(src, i)
	if k >= len(src) {
		return false
	}
	switch c := src[k]; {
	case c == ',' || c == '=':
		return false // `<T,>`, `<T = string>`
	case lexkit.DefaultIdentStart[c] && jsTypeParamModifiers[string(src[name:i])]:
		return false // `<const T>`, `<in T>`, `<out T>`
	case c == '>':
		m := skipSpace(src, k+1)
		return m >= len(src) || src[m] != '('
	case lexkit.DefaultIdentStart[c]:
		e := k
		for e < len(src) && lexkit.DefaultIdentCont[src[e]] {
			e++
		}
		if string(src[k:e]) == "extends" {
			// `<T extends X>` is a type parameter; `<Foo extends="x">`,
			// `<Foo extends>` and `<Foo extends/>` are attributes.
			m := skipSpace(src, e)
			if m < len(src) && src[m] != '=' && src[m] != '>' && src[m] != '/' {
				return false
			}
		}
	}
	return true
}

// jsTypeParamModifiers may precede a TS type parameter's name.
var jsTypeParamModifiers = setOf("const", "in", "out")

func skipSpace(src []byte, i int) int {
	for i < len(src) && (src[i] == ' ' || src[i] == '\t' || src[i] == '\r' || src[i] == '\n') {
		i++
	}
	return i
}
