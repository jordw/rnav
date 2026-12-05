package refs

import (
	"bytes"
	"path/filepath"
	"strings"
	"unicode/utf8"

	"github.com/jordw/rnav/internal/lexkit"
)

// lang describes one language's comment and string grammar, as far as the
// classifier needs it: enough to tell code from comment and string text. It is
// not a lexer — no numbers or operators — but every construct
// below that can hide or reveal a name is handled.
type lang struct {
	name      string
	known     bool     // a real language table, not the fallback guess
	line      []string // line-comment markers
	hash      hashRule // how '#' behaves
	block     bool     // /* */ block comments
	nestBlock bool     // block comments nest (Rust, Swift, Kotlin, Scala)
	sq        sqRule   // what '…' is
	bt        btRule   // what `…` is
	multiline bool     // "…" and '…' may span lines
	triple    bool     // """…""" strings
	tripleEsc bool     // backslash escapes inside """…"""
	python    bool     // ''' too, r/b/f/u/t prefixes, and f-string {…} fields as code
	rustRaw   bool     // r#"…"#, br"…", cr"…"
	swiftRaw  bool     // #"…"#, #"""…"""#
	csharp    bool     // @"…" verbatim, $@"…", """…""" raw (3+ quotes)
	cppRaw    bool     // R"delim(…)delim" (with u8/u/U/L prefixes)
	luaLong   bool     // [[…]], [==[…]==], --[[…]]
	rubyBlock bool     // =begin … =end at line start
	zig       bool     // \\ line strings; @"…" is a quoted identifier (code)
	heredoc   heredocRule
	yaml      bool // quotes open a string only where a YAML value starts
	regex     bool // /…/ regex literals where an expression starts (JS/TS)
	jsxProse  bool // a ' right after a name is prose (JSX text: don't), not a string
}

type hashRule uint8

const (
	hashNone   hashRule = iota
	hashAlways          // # starts a comment anywhere outside a string (Python, Ruby)
	hashWord            // only at the start of a word (shell, YAML): ${#x} and $# are code
	hashPHP             // # comment, but #[ opens an attribute
)

type sqRule uint8

const (
	sqString sqRule = iota // '…' is a string with backslash escapes
	sqRaw                  // '…' is a string without escapes (shell)
	sqChar                 // a char literal; 1'000 (C++ digit separator) is code
	sqRust                 // a char literal, or a lifetime/label/symbol ('a, 'outer)
)

type btRule uint8

const (
	btNone     btRule = iota // ` is code (or a quoted identifier: Kotlin, Swift, Scala)
	btRaw                    // `…` raw string, no escapes (Go)
	btTemplate               // `…${code}…` template literal (JS/TS)
	btString                 // `…` with escapes, multi-line (shell, PHP, Ruby)
)

type heredocRule uint8

const (
	heredocNone heredocRule = iota
	heredocSh               // <<EOF, <<-EOF, <<'EOF', <<"EOF" (not <<<)
	heredocRuby             // <<~ID, <<-ID, <<ID (bare form needs an uppercase ID)
	heredocPHP              // <<<ID, <<<'ID', <<<"ID"
)

var (
	langGo     = &lang{name: "go", known: true, line: []string{"//"}, block: true, sq: sqChar, bt: btRaw}
	langC      = &lang{name: "c", known: true, line: []string{"//"}, block: true, sq: sqChar}
	langCpp    = &lang{name: "cpp", known: true, line: []string{"//"}, block: true, sq: sqChar, cppRaw: true}
	langJava   = &lang{name: "java", known: true, line: []string{"//"}, block: true, sq: sqChar, triple: true, tripleEsc: true}
	langCS     = &lang{name: "csharp", known: true, line: []string{"//"}, block: true, sq: sqChar, csharp: true}
	langKotlin = &lang{name: "kotlin", known: true, line: []string{"//"}, block: true, nestBlock: true, sq: sqChar, triple: true}
	langSwift  = &lang{name: "swift", known: true, line: []string{"//"}, block: true, nestBlock: true, sq: sqChar, triple: true, tripleEsc: true, swiftRaw: true}
	langScala  = &lang{name: "scala", known: true, line: []string{"//"}, block: true, nestBlock: true, sq: sqRust, triple: true}
	langRust   = &lang{name: "rust", known: true, line: []string{"//"}, block: true, nestBlock: true, sq: sqRust, multiline: true, rustRaw: true}
	langJS     = &lang{name: "js", known: true, line: []string{"//"}, block: true, sq: sqString, bt: btTemplate, regex: true, jsxProse: true}
	langPHP    = &lang{name: "php", known: true, line: []string{"//"}, hash: hashPHP, block: true, sq: sqString, bt: btString, multiline: true, heredoc: heredocPHP}
	langZig    = &lang{name: "zig", known: true, line: []string{"//"}, sq: sqChar, zig: true}
	langPython = &lang{name: "python", known: true, hash: hashAlways, sq: sqString, triple: true, tripleEsc: true, python: true}
	langRuby   = &lang{name: "ruby", known: true, hash: hashAlways, sq: sqString, bt: btString, multiline: true, rubyBlock: true, heredoc: heredocRuby}
	langShell  = &lang{name: "shell", known: true, hash: hashWord, sq: sqRaw, bt: btString, multiline: true, heredoc: heredocSh}
	langLua    = &lang{name: "lua", known: true, line: []string{"--"}, sq: sqString, luaLong: true}
	langYAML   = &lang{name: "yaml", known: true, hash: hashWord, sq: sqString, multiline: true, yaml: true}
	// langGeneric is the guess for an unknown extension: C-style comments and
	// the three common quotes. Its unterminated strings are never "suspect" —
	// prose apostrophes make them routine.
	langGeneric = &lang{name: "generic", line: []string{"//"}, block: true, sq: sqString, bt: btString}
)

var langByExt = map[string]*lang{
	".go": langGo,
	".c":  langC, ".h": langC,
	".cpp": langCpp, ".cc": langCpp, ".cxx": langCpp, ".c++": langCpp, ".hpp": langCpp, ".hxx": langCpp, ".hh": langCpp, ".h++": langCpp,
	".java": langJava,
	".cs":   langCS,
	".kt":   langKotlin, ".kts": langKotlin,
	".swift": langSwift,
	".scala": langScala, ".sc": langScala,
	".rs": langRust,
	".js": langJS, ".jsx": langJS, ".mjs": langJS, ".cjs": langJS,
	".ts": langJS, ".tsx": langJS, ".mts": langJS, ".cts": langJS,
	".php": langPHP,
	".zig": langZig,
	".py":  langPython, ".pyi": langPython,
	".rb": langRuby, ".rake": langRuby, ".gemspec": langRuby,
	".sh": langShell, ".bash": langShell, ".zsh": langShell,
	".lua": langLua,
	".yml": langYAML, ".yaml": langYAML,
}

var langByBase = map[string]*lang{
	"Rakefile": langRuby, "Gemfile": langRuby,
}

// langFor picks the classifier table for a path by extension (or a few
// well-known basenames), falling back to the generic C-like guess.
func langFor(path string) *lang {
	base := filepath.Base(path)
	if lg, ok := langByBase[base]; ok {
		return lg
	}
	if i := strings.LastIndexByte(base, '.'); i >= 0 {
		if lg, ok := langByExt[strings.ToLower(base[i:])]; ok {
			return lg
		}
	}
	return langGeneric
}

// rng is a byte range [start,end) with a non-code class. open marks a string or
// comment that never closed — on a known language that usually means the
// classifier misread something, so occurrences inside it are suspect.
type rng struct {
	start, end int
	class      Class
	open       bool
}

// classifier is one pass over a file, collecting comment and string ranges in
// source order.
type classifier struct {
	src     []byte
	lg      *lang
	out     []rng
	pending []string // heredoc terminators whose bodies start at the next newline
}

// classifiedRanges scans src once and returns its comment and string byte
// ranges, sorted by start.
func classifiedRanges(src []byte, lg *lang) []rng {
	c := &classifier{src: src, lg: lg}
	c.code(0, false)
	return c.out
}

func (c *classifier) add(start, end int, class Class, open bool) {
	if end > len(c.src) {
		end = len(c.src)
	}
	if end > start {
		c.out = append(c.out, rng{start, end, class, open})
	}
}

// code scans code from i to EOF. With interp set it is the inside of a JS
// template's ${…}: it stops just past the '}' that closes it.
func (c *classifier) code(i int, interp bool) int {
	src, n := c.src, len(c.src)
	depth := 0
	for i < n {
		b := src[i]
		if b == '\n' {
			i++
			if len(c.pending) > 0 {
				i = c.heredocBodies(i)
			}
			continue
		}
		if interp {
			if b == '{' {
				depth++
			} else if b == '}' {
				if depth == 0 {
					return i + 1
				}
				depth--
			}
		}
		if j, ok := c.token(i); ok {
			i = j
			continue
		}
		i++
	}
	return n
}

func (c *classifier) prevIdent(i int) bool { return i > 0 && isIdentByte(c.src[i-1]) }

func (c *classifier) atLineStart(i int) bool { return i == 0 || c.src[i-1] == '\n' }

// token recognises a comment or string starting at i, records it, and returns
// the index just past it. ok is false when i starts plain code.
func (c *classifier) token(i int) (int, bool) {
	src, n, lg := c.src, len(c.src), c.lg
	b := src[i]

	if lg.rubyBlock && b == '=' && c.atLineStart(i) && hasPrefixAt(src, i, "=begin") {
		end, closed := n, false
		for j := i; j < n; j++ {
			if src[j] == '\n' && hasPrefixAt(src, j+1, "=end") {
				end, closed = lineEnd(src, j+1), true
				break
			}
		}
		c.add(i, end, Comment, !closed)
		return end, true
	}
	if lg.zig {
		if b == '\\' && i+1 < n && src[i+1] == '\\' {
			end := lineEnd(src, i)
			c.add(i, end, String, false)
			return end, true
		}
		if b == '@' && i+1 < n && src[i+1] == '"' { // @"name" is an identifier
			end, _ := c.scanEscaped(i+2, '"', false)
			return end, true
		}
	}
	if lg.luaLong && b == '-' && hasPrefixAt(src, i, "--") {
		if lvl, ok := luaLongOpen(src, i+2); ok {
			end, closed := luaLongClose(src, i+2, lvl)
			c.add(i, end, Comment, !closed)
			return end, true
		}
	}
	for _, m := range lg.line {
		if hasPrefixAt(src, i, m) {
			end := lineEnd(src, i)
			c.add(i, end, Comment, false)
			return end, true
		}
	}
	if b == '#' && c.hashComment(i) {
		end := lineEnd(src, i)
		c.add(i, end, Comment, false)
		return end, true
	}
	if lg.block && b == '/' && i+1 < n && src[i+1] == '*' {
		end, closed := c.blockComment(i)
		c.add(i, end, Comment, !closed)
		return end, true
	}
	if lg.regex && b == '/' {
		if end, ok := c.regexLiteral(i); ok {
			c.add(i, end, String, false)
			return end, true
		}
	}
	if lg.luaLong && b == '[' {
		if lvl, ok := luaLongOpen(src, i); ok {
			end, closed := luaLongClose(src, i, lvl)
			c.add(i, end, String, !closed)
			return end, true
		}
	}
	if j, ok := c.prefixed(i); ok {
		return j, true
	}
	if lg.heredoc != heredocNone && b == '<' {
		if j, ok := c.heredocStart(i); ok {
			return j, true
		}
	}
	switch b {
	case '"':
		if lg.yaml && !c.yamlValueStart(i) {
			return 0, false
		}
		if lg.csharp && hasPrefixAt(src, i, `"""`) {
			return c.csRaw(i, i), true
		}
		if lg.triple && hasPrefixAt(src, i, `"""`) {
			return c.tripleQuoted(i, i, `"""`, lg.tripleEsc), true
		}
		end, closed := c.scanEscaped(i+1, '"', lg.multiline)
		c.add(i, end, String, !closed)
		return end, true
	case '\'':
		return c.singleQuote(i)
	case '`':
		switch lg.bt {
		case btRaw:
			end, closed := scanUntil(src, i+1, "`")
			c.add(i, end, String, !closed)
			return end, true
		case btTemplate:
			return c.template(i), true
		case btString:
			end, closed := c.scanEscaped(i+1, '`', true)
			c.add(i, end, String, !closed)
			return end, true
		}
	}
	return 0, false
}

// hashComment reports whether the '#' at i starts a comment.
func (c *classifier) hashComment(i int) bool {
	switch c.lg.hash {
	case hashAlways:
		return true
	case hashPHP:
		return !(i+1 < len(c.src) && c.src[i+1] == '[')
	case hashWord:
		if i == 0 {
			return true
		}
		switch c.src[i-1] {
		case ' ', '\t', '\n', '\r', ';', '|', '&', '(', ')':
			return true
		}
	}
	return false
}

// yamlValueStart reports whether a quote at i opens a YAML quoted scalar: the
// first thing on the line, or right after ':', '-', '[', '{', ',' or '?'. An
// apostrophe inside a plain scalar (don't) stays plain text.
func (c *classifier) yamlValueStart(i int) bool {
	j := i - 1
	for j >= 0 && (c.src[j] == ' ' || c.src[j] == '\t') {
		j--
	}
	if j < 0 || c.src[j] == '\n' {
		return true
	}
	return strings.IndexByte(":-[{,?", c.src[j]) >= 0
}

// singleQuote handles '…' per the language's rule.
func (c *classifier) singleQuote(i int) (int, bool) {
	src, n, lg := c.src, len(c.src), c.lg
	if lg.yaml && !c.yamlValueStart(i) {
		return 0, false
	}
	if lg.jsxProse && c.prevIdent(i) {
		return i + 1, true // a name then a quote is never JS; in JSX text it is an apostrophe
	}
	if lg.python && hasPrefixAt(src, i, "'''") {
		return c.tripleQuoted(i, i, "'''", true), true
	}
	switch lg.sq {
	case sqRaw:
		end, closed := scanUntil(src, i+1, "'")
		c.add(i, end, String, !closed)
		return end, true
	case sqChar:
		if c.digitSeparator(i) {
			return i + 1, true
		}
	case sqRust:
		if i+1 < n && src[i+1] != '\\' {
			// 'x' (one char, possibly multi-byte) is a char literal; anything
			// else — 'a MyType, 'outer:, 'sym — is a lifetime, label or symbol.
			_, size := utf8.DecodeRune(src[i+1:])
			if src[i+1] == '\'' || src[i+1] == '\n' || i+1+size >= n || src[i+1+size] != '\'' {
				return i + 1, true
			}
			c.add(i, i+2+size, String, false)
			return i + 2 + size, true
		}
	}
	end, closed := c.scanEscaped(i+1, '\'', lg.multiline)
	c.add(i, end, String, !closed)
	return end, true
}

// digitSeparator reports whether the ' at i sits inside a number (C++14
// 1'000'000, 0xFF'FF): the run of alphanumerics before it starts with a digit.
func (c *classifier) digitSeparator(i int) bool {
	j := i
	for j > 0 {
		p := c.src[j-1]
		if lexkit.IsASCIIAlnum(p) || p == '_' || p == '\'' || p == '.' {
			j--
			continue
		}
		break
	}
	return j < i && lexkit.IsASCIIDigit(c.src[j])
}

// prefixed handles string forms that start with a letter or sigil: Python
// prefixes, Rust raw strings, C++ raw strings, C# verbatim/interpolated
// strings and Swift raw strings. None may follow an identifier character.
func (c *classifier) prefixed(i int) (int, bool) {
	src, n, lg := c.src, len(c.src), c.lg
	if c.prevIdent(i) {
		return 0, false
	}
	b := src[i]
	if lg.python && strings.IndexByte("rRbBfFuUtT", b) >= 0 {
		j := i + 1
		if j < n && strings.IndexByte("rRbBfFtT", src[j]) >= 0 {
			j++
		}
		if j < n && (src[j] == '"' || src[j] == '\'') {
			q := src[j]
			delim := string(q)
			if hasPrefixAt(src, j, strings.Repeat(delim, 3)) {
				delim = strings.Repeat(delim, 3)
			}
			if bytes.ContainsAny(src[i:j], "fFtT") {
				return c.pyFString(i, j, delim), true
			}
			if len(delim) == 3 {
				return c.tripleQuoted(i, j, delim, true), true
			}
			end, closed := c.scanEscaped(j+1, q, false)
			c.add(i, end, String, !closed)
			return end, true
		}
	}
	if lg.rustRaw && (b == 'r' || b == 'b' || b == 'c') {
		j := i
		if b != 'r' && j+1 < n && src[j+1] == 'r' {
			j++
		}
		if src[j] == 'r' {
			k := j + 1
			for k < n && src[k] == '#' {
				k++
			}
			if k < n && src[k] == '"' {
				end, closed := scanUntil(src, k+1, `"`+strings.Repeat("#", k-j-1))
				c.add(i, end, String, !closed)
				return end, true
			}
		}
	}
	if lg.cppRaw {
		j := i
		for _, p := range []string{"u8R", "uR", "UR", "LR", "R"} {
			if hasPrefixAt(src, i, p+`"`) {
				j = i + len(p) + 1
				break
			}
		}
		if j > i {
			k := j
			for k < n && k-j <= 16 && src[k] != '(' && src[k] != '\n' {
				k++
			}
			if k < n && src[k] == '(' {
				end, closed := scanUntil(src, k+1, ")"+string(src[j:k])+`"`)
				c.add(i, end, String, !closed)
				return end, true
			}
		}
	}
	if lg.csharp && (b == '@' || b == '$') {
		j := i
		verbatim := false
		for j < n && (src[j] == '@' || src[j] == '$') {
			verbatim = verbatim || src[j] == '@'
			j++
		}
		if j < n && src[j] == '"' {
			if verbatim {
				end, closed := c.csVerbatim(j + 1)
				c.add(i, end, String, !closed)
				return end, true
			}
			if hasPrefixAt(src, j, `"""`) {
				return c.csRaw(i, j), true
			}
			end, closed := c.scanEscaped(j+1, '"', false)
			c.add(i, end, String, !closed)
			return end, true
		}
	}
	if lg.swiftRaw && b == '#' {
		k := i
		for k < n && src[k] == '#' {
			k++
		}
		if k < n && src[k] == '"' {
			hashes := strings.Repeat("#", k-i)
			closer := `"` + hashes
			if hasPrefixAt(src, k, `"""`) {
				closer = `"""` + hashes
				k += 2
			}
			end, closed := scanUntil(src, k+1, closer)
			c.add(i, end, String, !closed)
			return end, true
		}
	}
	return 0, false
}

// regexLiteral recognises a JS regex literal at the '/' at i and returns the
// index past its flags. A '/' is a regex only where an expression starts (after
// an operator, an opening bracket, ',' ';' or a keyword like return), and only
// if it closes on the same line; otherwise it is division. A '/' after '<' or
// before '>' is JSX (</a>, <A />), never a regex.
func (c *classifier) regexLiteral(i int) (int, bool) {
	src, n := c.src, len(c.src)
	if i+1 >= n || src[i+1] == '>' || !c.exprStart(i) {
		return 0, false
	}
	inClass := false
	for k := i + 1; k < n; k++ {
		switch src[k] {
		case '\\':
			k++
		case '\n', '\r':
			return 0, false
		case '[':
			inClass = true
		case ']':
			inClass = false
		case '/':
			if !inClass {
				k++
				for k < n && lexkit.IsASCIIAlpha(src[k]) {
					k++
				}
				return k, true
			}
		}
	}
	return 0, false
}

// exprStart reports whether an expression may start at i: what precedes it,
// skipping blanks and comments, is an operator, an opening bracket, a
// separator, a keyword that takes an operand, or nothing at all.
func (c *classifier) exprStart(i int) bool {
	src := c.src
	j := i - 1
	last := len(c.out) - 1
	for j >= 0 {
		switch src[j] {
		case ' ', '\t', '\n', '\r':
			j--
			continue
		}
		for last >= 0 && c.out[last].start > j {
			last--
		}
		if last >= 0 && j < c.out[last].end {
			if c.out[last].class != Comment {
				// a string: '…' / x is division; but `…${ opens an expression
				return src[j] == '{' && c.out[last].end == j+1
			}
			j = c.out[last].start - 1
			continue
		}
		break
	}
	if j < 0 {
		return true
	}
	if strings.IndexByte("(,=:[!&|?{};+-*%>~^", src[j]) >= 0 {
		return true
	}
	if !isIdentByte(src[j]) {
		return false
	}
	k := j
	for k > 0 && isIdentByte(src[k-1]) {
		k--
	}
	switch string(src[k : j+1]) {
	case "return", "typeof", "case", "do", "else", "in", "of", "new", "delete", "void", "throw", "yield", "await", "instanceof":
		return true
	}
	return false
}

// scanEscaped scans a quoted body from j (just past the opening quote) to just
// past the closing quote q, honouring backslash escapes. Without multiline an
// unescaped newline ends it, unterminated.
func (c *classifier) scanEscaped(j int, q byte, multiline bool) (int, bool) {
	src, n := c.src, len(c.src)
	for j < n {
		switch src[j] {
		case '\\':
			j += 2
			continue
		case q:
			return j + 1, true
		case '\n':
			if !multiline {
				return j, false
			}
		}
		j++
	}
	return n, false
}

// tripleQuoted records a """…""" or ”'…”' string that opens at quote (its
// range starting at start, to cover a prefix) and returns the index past it.
func (c *classifier) tripleQuoted(start, quote int, delim string, escapes bool) int {
	src, n := c.src, len(c.src)
	j := quote + 3
	for j < n {
		if escapes && src[j] == '\\' {
			j += 2
			continue
		}
		if hasPrefixAt(src, j, delim) {
			end := j + 3
			for end < n && src[end] == delim[0] { // """"x"""" — extra quotes close it
				end++
			}
			c.add(start, end, String, false)
			return end
		}
		j++
	}
	c.add(start, n, String, true)
	return n
}

// pyFString records a Python f-string (or 3.14 t-string) whose prefix starts
// at start and whose quote delim opens at quote: its text is string, each
// {…} replacement field is code (PEP 701: it may hold strings with the same
// quote, and nested f-strings). {{ and }} are literal braces. It returns the
// index past the closing delimiter.
func (c *classifier) pyFString(start, quote int, delim string) int {
	src, n := c.src, len(c.src)
	seg := start
	j := quote + len(delim)
	for j < n {
		switch b := src[j]; {
		case b == '\\':
			if j+1 < n && (src[j+1] == '{' || src[j+1] == '}') {
				j++ // \{ is a backslash, then a field
			} else {
				j += 2
			}
			continue
		case hasPrefixAt(src, j, delim):
			end := j + len(delim)
			for len(delim) == 3 && end < n && src[end] == delim[0] {
				end++
			}
			c.add(seg, end, String, false)
			return end
		case b == '\n' && len(delim) == 1:
			c.add(seg, j, String, true)
			return j
		case b == '{' || b == '}':
			if j+1 < n && src[j+1] == b {
				j += 2
				continue
			}
			if b == '{' {
				c.add(seg, j+1, String, false)
				end, closed := c.pyField(j + 1)
				if !closed {
					return end
				}
				j, seg = end, end-1 // the closing '}' belongs to the string text
				continue
			}
		}
		j++
	}
	c.add(seg, n, String, true)
	return n
}

// pyField scans the inside of an f-string replacement field from i: code up
// to a top-level '!' conversion, ':' format spec or the closing '}'. It
// returns the index past that '}', or EOF and false when there is none.
func (c *classifier) pyField(i int) (int, bool) {
	src, n := c.src, len(c.src)
	depth := 0
	for i < n {
		switch b := src[i]; {
		case b == '(' || b == '[' || b == '{':
			depth++
		case b == ')' || b == ']':
			depth--
		case b == '}':
			if depth == 0 {
				return i + 1, true
			}
			depth--
		case depth == 0 && b == ':':
			return c.pySpec(i + 1)
		case depth == 0 && b == '!' && !(i+1 < n && src[i+1] == '='):
			// !r / !s / !a: the conversion letter is a name to the tokenizer too
		default:
			if j, ok := c.token(i); ok {
				i = j
				continue
			}
		}
		i++
	}
	return n, false
}

// pySpec scans a format spec from i (just past the ':'): text, with nested
// {…} fields as code. It returns the index past the field's closing '}', or
// EOF and false.
func (c *classifier) pySpec(i int) (int, bool) {
	src, n := c.src, len(c.src)
	seg := i
	for i < n {
		switch src[i] {
		case '}':
			c.add(seg, i, String, false)
			return i + 1, true
		case '{':
			c.add(seg, i, String, false)
			end, closed := c.pyField(i + 1)
			if !closed {
				return n, false
			}
			i, seg = end, end
			continue
		}
		i++
	}
	c.add(seg, n, String, true)
	return n, false
}

// csVerbatim scans a C# @"…" body: "" is an escaped quote, no backslash escapes.
func (c *classifier) csVerbatim(j int) (int, bool) {
	src, n := c.src, len(c.src)
	for j < n {
		if src[j] == '"' {
			if j+1 < n && src[j+1] == '"' {
				j += 2
				continue
			}
			return j + 1, true
		}
		j++
	}
	return n, false
}

// csRaw records a C# raw string: k ≥ 3 quotes open it, the same k close it.
func (c *classifier) csRaw(start, quote int) int {
	src, n := c.src, len(c.src)
	k := quote
	for k < n && src[k] == '"' {
		k++
	}
	end, closed := scanUntil(src, k, strings.Repeat(`"`, k-quote))
	c.add(start, end, String, !closed)
	return end
}

// template records a JS/TS template literal opening at i: its text is string,
// each ${…} is code (scanned recursively, so nested templates work).
func (c *classifier) template(i int) int {
	src, n := c.src, len(c.src)
	seg := i
	j := i + 1
	for j < n {
		switch {
		case src[j] == '\\':
			j += 2
			continue
		case src[j] == '`':
			c.add(seg, j+1, String, false)
			return j + 1
		case src[j] == '$' && j+1 < n && src[j+1] == '{':
			c.add(seg, j+2, String, false)
			j = c.code(j+2, true)
			if j >= n {
				return n
			}
			seg = j - 1 // the closing '}' belongs to the template text
			continue
		}
		j++
	}
	c.add(seg, n, String, true)
	return n
}

// blockComment scans a /* */ comment at i, nesting where the language does.
func (c *classifier) blockComment(i int) (int, bool) {
	src, n := c.src, len(c.src)
	depth := 0
	j := i
	for j < n {
		if hasPrefixAt(src, j, "/*") && (depth == 0 || c.lg.nestBlock) {
			depth++
			j += 2
			continue
		}
		if hasPrefixAt(src, j, "*/") {
			depth--
			j += 2
			if depth == 0 {
				return j, true
			}
			continue
		}
		j++
	}
	return n, false
}

// heredocStart recognises a heredoc opener at i, queues its terminator for the
// next newline, and returns the index past the opener (the rest of the line is
// still code).
func (c *classifier) heredocStart(i int) (int, bool) {
	src, n := c.src, len(c.src)
	j := i
	switch c.lg.heredoc {
	case heredocPHP:
		if !hasPrefixAt(src, i, "<<<") {
			return 0, false
		}
		j += 3
		for j < n && (src[j] == ' ' || src[j] == '\t') {
			j++
		}
	case heredocSh:
		if !hasPrefixAt(src, i, "<<") || hasPrefixAt(src, i, "<<<") {
			return 0, false
		}
		j += 2
		if j < n && src[j] == '-' {
			j++
		}
		for j < n && (src[j] == ' ' || src[j] == '\t') {
			j++
		}
	case heredocRuby:
		if !hasPrefixAt(src, i, "<<") {
			return 0, false
		}
		j += 2
		bare := true
		if j < n && (src[j] == '~' || src[j] == '-') {
			j++
			bare = false
		}
		if bare && j < n && !(src[j] >= 'A' && src[j] <= 'Z') && src[j] != '"' && src[j] != '\'' {
			return 0, false // a << b, not a heredoc
		}
	}
	quote := byte(0)
	if j < n && (src[j] == '\'' || src[j] == '"') {
		quote = src[j]
		j++
	}
	k := j
	for k < n && isIdentByte(src[k]) {
		k++
	}
	if k == j || lexkit.IsASCIIDigit(src[j]) {
		return 0, false
	}
	id := string(src[j:k])
	if quote != 0 {
		if k >= n || src[k] != quote {
			return 0, false
		}
		k++
	}
	c.pending = append(c.pending, id)
	return k, true
}

// heredocBodies consumes the bodies queued on the line that just ended (i is
// the start of the next line) and returns the index past the last terminator.
func (c *classifier) heredocBodies(i int) int {
	src, n := c.src, len(c.src)
	for _, id := range c.pending {
		start, closed := i, false
		for i < n {
			e := lineEnd(src, i)
			t := bytes.TrimLeft(src[i:e], " \t")
			if bytes.HasPrefix(t, []byte(id)) && (len(t) == len(id) || !isIdentByte(t[len(id)])) {
				i = e - len(t) + len(id)
				closed = true
				break
			}
			i = e + 1
		}
		if i > n {
			i = n
		}
		c.add(start, i, String, !closed)
	}
	c.pending = c.pending[:0]
	return i
}

// luaLongOpen reports whether a Lua long bracket [[ / [==[ opens at i, and its level.
func luaLongOpen(src []byte, i int) (int, bool) {
	if i >= len(src) || src[i] != '[' {
		return 0, false
	}
	j := i + 1
	for j < len(src) && src[j] == '=' {
		j++
	}
	if j < len(src) && src[j] == '[' {
		return j - i - 1, true
	}
	return 0, false
}

// luaLongClose finds the ]==] matching a level-lvl long bracket opened at i.
func luaLongClose(src []byte, i, lvl int) (int, bool) {
	return scanUntil(src, i+lvl+2, "]"+strings.Repeat("=", lvl)+"]")
}

// scanUntil returns the index past the first closer at or after j, or EOF.
func scanUntil(src []byte, j int, closer string) (int, bool) {
	if j > len(src) {
		return len(src), false
	}
	k := bytes.Index(src[j:], []byte(closer))
	if k < 0 {
		return len(src), false
	}
	return j + k + len(closer), true
}

// lineEnd returns the index of the newline ending the line holding i (or EOF).
func lineEnd(src []byte, i int) int {
	if k := bytes.IndexByte(src[i:], '\n'); k >= 0 {
		return i + k
	}
	return len(src)
}

func hasPrefixAt(src []byte, i int, p string) bool {
	if i < 0 || i+len(p) > len(src) {
		return false
	}
	return string(src[i:i+len(p)]) == p
}
