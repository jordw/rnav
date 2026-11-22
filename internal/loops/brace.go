package loops

import "github.com/jordw/rnav/internal/lexkit"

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
// (`for (...) stmt;`) are not tracked.
func scanBrace(src []byte) []Loop {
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
	pop := func(kind byte, end int) {
		for i := len(stack) - 1; i >= 0; i-- {
			if stack[i].kind == kind {
				for j := len(stack) - 1; j >= i; j-- {
					if stack[j].loop {
						out = append(out, span{stack[j].label, stack[j].open, end})
					}
				}
				stack = stack[:i]
				return
			}
		}
	}
	for !s.EOF() {
		c := s.Peek()
		switch {
		case c == '/' && (s.PeekAt(1) == '/' || s.PeekAt(1) == '*'):
			lexkit.CFamilyStrings(&s)
		case c == '"' || c == '`':
			lexkit.CFamilyStrings(&s)
			lastIdent, value = "", true
		case c == '\'':
			// A char literal closes on its own line; otherwise it's a Rust
			// lifetime / label ('a) — step over the quote. So is an apostrophe
			// inside a word, as in JSX text (`Don't {a ? 'x' : 'y'}`): paired
			// with a later quote it would hide a brace. A prefixed literal
			// like Rust's b'x' closes right after its one char.
			end := s.Pos + 1
			inWord := s.Pos > 0 && lexkit.IsASCIIAlpha(src[s.Pos-1]) &&
				end+1 < len(src) && lexkit.IsASCIIAlpha(src[end]) && src[end+1] != '\''
			for end < len(src) && src[end] != '\'' && src[end] != '\n' {
				if src[end] == '\\' {
					end++
				}
				end++
			}
			if !inWord && end < len(src) && src[end] == '\'' && end-s.Pos <= 12 {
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
		default:
			s.Pos++
			if c != '?' && c != '!' { // x?.map / x!.map keep the chain
				lastIdent, value = "", false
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
