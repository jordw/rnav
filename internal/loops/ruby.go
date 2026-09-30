package loops

import (
	"regexp"
	"strings"

	"github.com/jordw/rnav/internal/lexkit"
)

// rubyIterators are the methods whose block runs once per element (or per
// batch/count). A block on any other method — transaction, respond_to,
// describe, form_with — runs once and is not a loop.
var rubyIterators = setOf(
	"each", "each_with_index", "each_with_object", "each_index", "each_key", "each_value",
	"each_pair", "each_char", "each_line", "each_byte", "each_entry", "each_cons", "each_slice",
	"reverse_each", "with_index", "with_object", "each_child",
	"map", "map!", "flat_map", "collect", "collect!", "collect_concat", "filter_map",
	"select", "select!", "filter", "filter!", "reject", "reject!", "partition",
	"find_each", "find_in_batches", "in_batches",
	"times", "upto", "downto", "step", "cycle", "loop",
	"sum", "count", "group_by", "sort_by", "sort_by!", "min_by", "max_by", "minmax_by",
	"index_by", "index_with", "uniq", "uniq!", "tally_by", "to_h",
	"find", "detect", "find_all", "find_index", "any?", "all?", "none?", "one?",
	"inject", "reduce", "zip", "chunk_while", "slice_when", "take_while", "drop_while",
	"delete_if", "keep_if", "each_with_index_by",
)

func setOf(ss ...string) map[string]bool {
	m := make(map[string]bool, len(ss))
	for _, s := range ss {
		m[s] = true
	}
	return m
}

// rbKind classifies the previous significant token: whether the next token
// starts an expression (so `if` opens a block, `/` starts a regex) or follows
// a value (so `if` is a modifier, `/` divides).
const (
	rbExpr  = iota // statement start, after an operator or expression keyword
	rbValue        // after an identifier, literal, or closing bracket
)

type rbFrame struct {
	kind      byte // 'k' keyword block, 'd' do-block, '{', '(', '['
	loop      bool
	label     string
	open      int    // byte offset of the opener
	saveIdent string // lastIdent of the enclosing expression, restored on close
	saveDot   bool
}

type rbScanner struct {
	s         lexkit.Scanner
	stack     []rbFrame
	out       []rbSpan
	prev      int
	stmtStart bool
	lastIdent string // the most recent method-ish identifier on this statement
	lastDot   bool   // ...and whether it was called with a receiver (x.each)
	pendDot   bool   // a `.` / `::` / `&.` was just consumed: the next identifier is a method
	doPending bool   // a while/until/for header whose optional `do` is still ahead
	heredocs  []rbHeredoc
	underAt   int
	underflow int // closers with nothing to close — a mis-lex signal (tests)
}

type rbSpan struct {
	label      string
	open, end_ int
}

type rbHeredoc struct{ tag string }

func scanRuby(src []byte) []Loop {
	p := &rbScanner{s: lexkit.New(src), stmtStart: true}
	p.run()
	for len(p.stack) > 0 { // unclosed at EOF: run to the end
		p.pop(len(p.stack)-1, len(src))
	}
	lt := newLineTable(src)
	loops := make([]Loop, 0, len(p.out))
	for _, sp := range p.out {
		l, c := lt.pos(sp.open)
		el, ec := lt.pos(max(sp.end_-1, sp.open))
		loops = append(loops, Loop{Kind: sp.label, Line: l, Col: c, EndLine: el, EndCol: ec})
	}
	return loops
}

func (p *rbScanner) push(f rbFrame) {
	f.saveIdent, f.saveDot = p.lastIdent, p.lastDot
	p.stack = append(p.stack, f)
}

// pop closes frame i (and anything left open above it — malformed input) at
// byte offset end, recording it when it was a loop.
func (p *rbScanner) pop(i, end int) {
	for j := len(p.stack) - 1; j >= i; j-- {
		f := p.stack[j]
		if f.loop {
			p.out = append(p.out, rbSpan{f.label, f.open, end})
		}
	}
	f := p.stack[i]
	p.stack = p.stack[:i]
	p.lastIdent, p.lastDot = f.saveIdent, f.saveDot
}

// popNearest closes the innermost frame whose kind is in kinds.
func (p *rbScanner) popNearest(kinds string, end int) {
	for i := len(p.stack) - 1; i >= 0; i-- {
		if strings.IndexByte(kinds, p.stack[i].kind) >= 0 {
			p.pop(i, end)
			return
		}
	}
	if p.underflow == 0 {
		p.underAt = end
	}
	p.underflow++
}

func (p *rbScanner) newStatement() {
	p.stmtStart = true
	p.prev = rbExpr
	p.lastIdent, p.lastDot, p.pendDot = "", false, false
	p.doPending = false
}

func (p *rbScanner) value() {
	p.prev = rbValue
	p.stmtStart = false
}

func (p *rbScanner) operator() {
	p.prev = rbExpr
	p.stmtStart = false
}

func (p *rbScanner) run() {
	for !p.s.EOF() {
		c := p.s.Peek()
		switch {
		case c == ' ' || c == '\t' || c == '\r':
			p.s.Pos++
		case c == '\\' && p.s.PeekAt(1) == '\n':
			p.s.Advance(2)
		case c == '\n':
			p.s.Next()
			if len(p.heredocs) > 0 {
				hs := p.heredocs
				p.heredocs = nil
				for _, h := range hs {
					p.skipHeredoc(h)
				}
			}
			if p.continues() {
				continue // a trailing operator or leading .method carries the statement on
			}
			p.newStatement()
			if p.atLineStart("=begin") {
				p.skipPod()
			} else if p.atLineStart("__END__") {
				return
			}
		case c == ';':
			p.s.Pos++
			p.newStatement()
		case c == '#':
			p.s.SkipLineComment()
		case c == '"' || c == '`':
			p.s.ScanInterpolatedString(c, "#{", rbSkipInterp)
			p.lastIdent = ""
			p.value()
		case c == '\'':
			p.s.ScanSimpleString('\'')
			p.lastIdent = ""
			p.value()
		case c == '/' && (p.prev == rbExpr || p.argStart()):
			p.s.ScanSlashRegex()
			p.value()
		case c == '%' && (p.prev == rbExpr || p.argStart()) && p.percentLiteral():
			p.value()
		case c == '<' && p.s.PeekAt(1) == '<' && p.heredocStart():
			p.value()
		case c == ':' && p.s.PeekAt(1) == ':':
			p.s.Advance(2)
			p.pendDot = true
			p.stmtStart = false
		case c == ':' && (lexkit.DefaultIdentStart[p.s.PeekAt(1)] || p.s.PeekAt(1) == '"' || p.s.PeekAt(1) == '\'') && p.symbolOK():
			p.s.Pos++ // a symbol
			switch p.s.Peek() {
			case '"':
				p.s.ScanInterpolatedString('"', "#{", rbSkipInterp)
			case '\'':
				p.s.ScanSimpleString('\'')
			default:
				p.s.ScanIdentTable(&lexkit.DefaultIdentStart, &lexkit.DefaultIdentCont)
				if b := p.s.Peek(); b == '?' || b == '!' || b == '=' && p.s.PeekAt(1) != '>' && p.s.PeekAt(1) != '=' {
					p.s.Pos++
				}
			}
			p.lastIdent = ""
			p.value()
		case c == '$' && p.s.PeekAt(1) != 0 && !lexkit.DefaultIdentStart[p.s.PeekAt(1)]:
			// Special globals: $` $' $~ $! $/ $1 $-w ...
			p.s.Advance(2)
			if p.s.PeekAt(-1) == '-' {
				p.s.Pos++
			}
			p.lastIdent = ""
			p.value()
		case c == ':' && strings.IndexByte("+-*/%<=>!~^&|[", p.s.PeekAt(1)) >= 0 && p.s.PeekAt(1) != 0 && p.symbolOK():
			// operator symbols: :+ :/ :<=> :[] :==
			p.s.Pos++
			for !p.s.EOF() && strings.IndexByte("+-*/%<=>!~^&|[]@", p.s.Peek()) >= 0 {
				p.s.Pos++
			}
			p.lastIdent = ""
			p.value()
		case c == '?' && p.prev == rbExpr && p.charLiteral():
			p.lastIdent = ""
			p.value()
		case c == '@' || c == '$':
			p.s.Pos++
			if p.s.Peek() == '@' {
				p.s.Pos++
			}
			p.s.ScanIdentTable(&lexkit.DefaultIdentStart, &lexkit.DefaultIdentCont)
			p.lastIdent, p.lastDot = "@", false
			p.value()
		case lexkit.DefaultIdentStart[c]:
			p.ident()
		case lexkit.IsASCIIDigit(c):
			for !p.s.EOF() && (lexkit.IsASCIIAlnum(p.s.Peek()) || p.s.Peek() == '_' ||
				p.s.Peek() == '.' && lexkit.IsASCIIDigit(p.s.PeekAt(1))) {
				p.s.Pos++
			}
			p.lastIdent = ""
			p.value()
		case c == '.' || c == '&' && p.s.PeekAt(1) == '.':
			if c == '&' {
				p.s.Pos++
			}
			p.s.Pos++
			if p.s.Peek() == '.' { // a range: .. / ...
				for p.s.Peek() == '.' {
					p.s.Pos++
				}
				p.lastIdent = ""
				p.operator()
				continue
			}
			p.pendDot = true
			p.stmtStart = false
		case c == '(' || c == '[':
			f := rbFrame{kind: c, open: p.s.Pos}
			// items.map(&:comments) — a block-pass to an iterator runs per item.
			if c == '(' && p.prev == rbValue && rubyIterators[p.lastIdent] && p.nextNonSpace(1) == '&' {
				f.loop, f.label = true, p.label()
			}
			p.push(f)
			p.s.Pos++
			p.lastIdent = ""
			p.operator()
		case c == ')' || c == ']':
			p.s.Pos++
			if c == ')' {
				p.popNearest("(", p.s.Pos)
			} else {
				p.popNearest("[", p.s.Pos)
			}
			p.value()
		case c == '{':
			f := rbFrame{kind: '{', open: p.s.Pos}
			// A brace after a method name (or its argument list) is a block;
			// anywhere else it is a hash literal.
			if p.prev == rbValue && rubyIterators[p.lastIdent] {
				f.loop, f.label = true, p.label()
			}
			p.push(f)
			p.s.Pos++
			p.lastIdent = ""
			p.operator()
			p.stmtStart = true // `{ |x| while ... }` is rare but legal
		case c == '}':
			p.s.Pos++
			p.popNearest("{", p.s.Pos)
			p.value()
		case c == '-' && p.s.PeekAt(1) == '>':
			p.s.Advance(2)
			p.lastIdent = "->"
			p.value() // `-> {` / `->(x) {` is a lambda body, never a loop
		default:
			p.s.Pos++
			p.lastIdent = ""
			p.operator()
		}
	}
}

// continues reports whether the statement carries over the newline just
// consumed: the next line starts with `.meth` / `&.meth`, or the previous
// line ended in an operator (prev == rbExpr and not at statement start).
func (p *rbScanner) continues() bool {
	i := p.s.Pos
	src := p.s.Src
	for i < len(src) && (src[i] == ' ' || src[i] == '\t') {
		i++
	}
	if i < len(src) && (src[i] == '.' && (i+1 >= len(src) || src[i+1] != '.') || src[i] == '&' && i+1 < len(src) && src[i+1] == '.') {
		return true
	}
	if p.stmtStart || p.prev == rbValue {
		return false
	}
	// After an operator the expression continues — but not after the `|x|`
	// of block params or a keyword like `do`/`else`, which end a header.
	return p.trailingOperator()
}

// trailingOperator inspects the last non-space byte before the newline.
func (p *rbScanner) trailingOperator() bool {
	src := p.s.Src
	i := p.s.Pos - 2 // the byte before '\n'
	for i >= 0 && (src[i] == ' ' || src[i] == '\t' || src[i] == '\r') {
		i--
	}
	if i < 0 {
		return false
	}
	switch src[i] {
	case ',', '(', '[', '+', '-', '*', '=', '<', '>', '&', '?', ':', '\\':
		return !(src[i] == '>' && i > 0 && src[i-1] == '%') // ERB tag close
	case '|':
		return i > 0 && src[i-1] == '|'
	}
	return false
}

func (p *rbScanner) atLineStart(word string) bool {
	if !p.s.StartsWith(word) {
		return false
	}
	n := p.s.Pos + len(word)
	return n >= len(p.s.Src) || p.s.Src[n] == '\n' || p.s.Src[n] == '\r' || p.s.Src[n] == ' '
}

func (p *rbScanner) skipPod() {
	for !p.s.EOF() {
		start := p.s.Pos
		for !p.s.EOF() && p.s.Peek() != '\n' {
			p.s.Pos++
		}
		line := strings.TrimRight(string(p.s.Src[start:p.s.Pos]), "\r ")
		p.s.Next()
		if strings.HasPrefix(line, "=end") {
			return
		}
	}
}

// symbolOK reports whether a `:` at the cursor can start a symbol: after an
// operator, or after whitespace/`(`/`,` (`validates :name`), but not straight
// after a value (`a ? b :c` aside, that is `x::Y` or a hash label).
func (p *rbScanner) symbolOK() bool {
	if p.prev == rbExpr {
		return true
	}
	if p.s.Pos == 0 {
		return true
	}
	b := p.s.Src[p.s.Pos-1]
	return b == ' ' || b == '\t' || b == '(' || b == ','
}

// charLiteral consumes a character literal (?a, ?/, ?\n) at the cursor; false
// when this `?` is a ternary operator.
func (p *rbScanner) charLiteral() bool {
	src := p.s.Src
	i := p.s.Pos + 1
	if i >= len(src) || src[i] == ' ' || src[i] == '\t' || src[i] == '\n' || src[i] == '\r' {
		return false
	}
	if src[i] == '\\' {
		i += 2
	} else {
		i++
	}
	if i < len(src) && (lexkit.DefaultIdentCont[src[i]] || src[i] == '\'' || src[i] == '"') {
		return false
	}
	p.s.Pos = i
	return true
}

// argStart reports a `/` or `%` that opens a literal argument after a method
// name (`split /,/`, `sub %r{x}, ”`): space before it, none after.
func (p *rbScanner) argStart() bool {
	if p.lastIdent == "" || p.s.Pos == 0 || p.s.Src[p.s.Pos-1] != ' ' {
		return false
	}
	n := p.s.PeekAt(1)
	return n != ' ' && n != '=' && n != '\n' && n != 0
}

func (p *rbScanner) nextNonSpace(off int) byte {
	i := p.s.Pos + off
	for i < len(p.s.Src) && (p.s.Src[i] == ' ' || p.s.Src[i] == '\t') {
		i++
	}
	if i < len(p.s.Src) {
		return p.s.Src[i]
	}
	return 0
}

func (p *rbScanner) label() string {
	if p.lastDot {
		return "." + p.lastIdent
	}
	return p.lastIdent
}

var rbExprKeywords = setOf("and", "or", "not", "then", "else", "elsif", "when", "in",
	"unless", "if", "while", "until", "case", "rescue", "ensure")

func (p *rbScanner) ident() {
	start := p.s.Pos
	p.s.ScanIdentTable(&lexkit.DefaultIdentStart, &lexkit.DefaultIdentCont)
	if b := p.s.Peek(); (b == '?' || b == '!') && p.s.PeekAt(1) != '=' {
		p.s.Pos++
	}
	word := string(p.s.Src[start:p.s.Pos])
	dotted := p.pendDot
	p.pendDot = false

	// `if:` / `class:` are hash labels, and `x.class` / `x.end` are method
	// calls — neither is a keyword.
	label := p.s.Peek() == ':' && p.s.PeekAt(1) != ':'
	if label || dotted {
		p.lastIdent, p.lastDot = word, dotted
		if label {
			p.s.Pos++
			p.lastIdent = ""
			p.operator()
			return
		}
		p.value()
		return
	}

	switch word {
	case "def":
		if !endlessDef(p.s.Src[p.s.Pos:]) {
			p.push(rbFrame{kind: 'k', open: start})
		}
		p.operator()
		// The method name is a name even when it spells a keyword (def for,
		// def end?) or an operator (def /(x), def <<(v), def `(cmd)) — never
		// a block opener, regex, heredoc, or string.
		for p.s.Peek() == ' ' || p.s.Peek() == '\t' {
			p.s.Pos++
		}
		for {
			if lexkit.DefaultIdentStart[p.s.Peek()] {
				p.s.ScanIdentTable(&lexkit.DefaultIdentStart, &lexkit.DefaultIdentCont)
				if b := p.s.Peek(); b == '?' || b == '!' || b == '=' && p.s.PeekAt(1) == '(' {
					p.s.Pos++
				}
			} else {
				for !p.s.EOF() && strings.IndexByte("+-*/%<=>!~^&|[]@`", p.s.Peek()) >= 0 {
					p.s.Pos++
				}
			}
			if p.s.Peek() != '.' {
				break
			}
			p.s.Pos++ // def self.name / def Klass.name
		}
		p.lastIdent = ""
		p.value()
		return
	case "class", "module", "begin", "case":
		p.push(rbFrame{kind: 'k', open: start})
		p.operator()
		if word == "class" { // class << self: the << is not a heredoc
			for p.s.Peek() == ' ' {
				p.s.Pos++
			}
			if p.s.StartsWith("<<") {
				p.s.Advance(2)
			}
		}
		return
	case "if", "unless":
		if p.prev == rbExpr { // statement or expression position; else a modifier
			p.push(rbFrame{kind: 'k', open: start})
		}
		p.operator()
		return
	case "while", "until", "for":
		if p.prev == rbExpr {
			p.push(rbFrame{kind: 'k', open: start, loop: true, label: word})
			p.doPending = true
		}
		p.operator()
		return
	case "do":
		if p.doPending {
			p.doPending = false
		} else {
			f := rbFrame{kind: 'd', open: start}
			if rubyIterators[p.lastIdent] {
				f.loop, f.label = true, p.label()
			}
			p.push(f)
		}
		p.lastIdent = ""
		p.operator()
		p.stmtStart = true
		return
	case "end":
		p.popNearest("kd", p.s.Pos)
		p.value()
		return
	case "self", "nil", "true", "false", "__method__",
		"return", "break", "next", "redo", "retry", "yield", "super":
		// `return if x` / `break unless y`: what follows is a modifier.
		p.lastIdent = ""
		p.value()
		return
	}
	if rbExprKeywords[word] {
		p.lastIdent = ""
		p.operator()
		return
	}
	p.lastIdent = word
	p.value()
}

// endlessDef reports whether the rest of a `def` line is an endless method
// (`def name(args) = expr`), which has no `end`. Setters (`def x=(v)`) and
// operator methods (`def ==(o)`) are not.
func endlessDef(rest []byte) bool {
	if i := indexByte(rest, '\n'); i >= 0 {
		rest = rest[:i]
	}
	i := 0
	for i < len(rest) && (rest[i] == ' ' || rest[i] == '\t') {
		i++
	}
	if len(rest)-i >= 5 && string(rest[i:i+5]) == "self." {
		i += 5
	}
	if i < len(rest) && lexkit.DefaultIdentStart[rest[i]] {
		for i < len(rest) && lexkit.DefaultIdentCont[rest[i]] {
			i++
		}
		if i < len(rest) && (rest[i] == '?' || rest[i] == '!') {
			i++
		}
		if i < len(rest) && rest[i] == '=' {
			return false // a setter name: def x=(v)
		}
	} else {
		for i < len(rest) && rest[i] != ' ' && rest[i] != '(' {
			i++
		}
	}
	for i < len(rest) && rest[i] == ' ' {
		i++
	}
	if i < len(rest) && rest[i] == '(' {
		depth := 0
		for ; i < len(rest); i++ {
			if rest[i] == '(' {
				depth++
			} else if rest[i] == ')' {
				depth--
				if depth == 0 {
					i++
					break
				}
			}
		}
	}
	for i < len(rest) && rest[i] == ' ' {
		i++
	}
	if i >= len(rest) || rest[i] != '=' {
		return false
	}
	return i+1 >= len(rest) || strings.IndexByte("=~>", rest[i+1]) < 0
}

func indexByte(b []byte, c byte) int {
	for i, x := range b {
		if x == c {
			return i
		}
	}
	return -1
}

// heredocStart consumes `<<~TAG`, `<<-TAG`, `<<TAG`, `<<'TAG'`, `<<"TAG"` at
// the cursor and queues its body; false (consuming nothing) when this `<<` is
// an operator (`list << item`).
func (p *rbScanner) heredocStart() bool {
	src := p.s.Src
	j := p.s.Pos + 2
	if j < len(src) && (src[j] == '~' || src[j] == '-') {
		j++
	}
	var quote byte
	if j < len(src) && (src[j] == '\'' || src[j] == '"' || src[j] == '`') {
		quote = src[j]
		j++
	}
	if j >= len(src) || !lexkit.DefaultIdentStart[src[j]] {
		return false
	}
	// `x <<y` after a value is a shift unless the tag looks like a heredoc tag
	// (quoted, squiggly/dash, or ALLCAPS) and follows whitespace.
	if p.prev == rbValue {
		if p.s.Pos == 0 || src[p.s.Pos-1] != ' ' {
			return false
		}
		if quote == 0 && src[p.s.Pos+2] != '~' && src[p.s.Pos+2] != '-' && !(src[j] >= 'A' && src[j] <= 'Z') {
			return false
		}
	}
	tagStart := j
	for j < len(src) && lexkit.DefaultIdentCont[src[j]] {
		j++
	}
	tag := string(src[tagStart:j])
	if quote != 0 {
		if j >= len(src) || src[j] != quote {
			return false
		}
		j++
	}
	p.s.Pos = j
	p.heredocs = append(p.heredocs, rbHeredoc{tag: tag})
	p.lastIdent = ""
	return true
}

func (p *rbScanner) skipHeredoc(h rbHeredoc) {
	for !p.s.EOF() {
		start := p.s.Pos
		for !p.s.EOF() && p.s.Peek() != '\n' {
			p.s.Pos++
		}
		line := strings.TrimSpace(string(p.s.Src[start:p.s.Pos]))
		p.s.Next()
		if line == h.tag {
			return
		}
	}
}

// percentLiteral consumes %w[..] %i(..) %q{..} %Q<..> %(..) %r{..} at the
// cursor; false when this `%` is the modulo operator.
func (p *rbScanner) percentLiteral() bool {
	src := p.s.Src
	j := p.s.Pos + 1
	if j < len(src) && strings.IndexByte("qQwWiIrsx", src[j]) >= 0 {
		j++
	}
	if j >= len(src) {
		return false
	}
	open := src[j]
	if lexkit.IsASCIIAlnum(open) || open == ' ' || open == '\n' || open == '\t' || open == '=' {
		return false
	}
	close := open
	switch open {
	case '(':
		close = ')'
	case '[':
		close = ']'
	case '{':
		close = '}'
	case '<':
		close = '>'
	}
	p.s.Pos = j + 1
	depth := 1
	for !p.s.EOF() {
		b := p.s.Peek()
		if b == '\\' {
			p.s.Advance(2)
			continue
		}
		if b == close && close != open {
			depth--
		} else if b == close {
			depth = 0
		} else if b == open {
			depth++
		}
		p.s.Next()
		if depth == 0 {
			break
		}
	}
	return true
}

// rbSkipInterp consumes the body of a "#{...}" interpolation to its '}',
// counting braces and nested double-quoted strings.
func rbSkipInterp(s *lexkit.Scanner) {
	depth := 1
	for !s.EOF() && depth > 0 {
		switch s.Peek() {
		case '{':
			depth++
			s.Pos++
		case '}':
			depth--
			s.Pos++
		case '"':
			s.ScanInterpolatedString('"', "#{", rbSkipInterp)
		default:
			// Single quotes are not tracked: inside interpolated code they are
			// as often a regex or %q body ("#{v.gsub(/'/, '')}") as a string.
			s.Next()
		}
	}
}

// Collection renders: `render partial: 'x', collection: @xs`, `render @photos`,
// `render(@user.posts)`. The partial executes once per element.
var (
	renderRe         = regexp.MustCompile(`\brender\b`)
	renderCollection = regexp.MustCompile(`\bcollection:|:collection\s*=>`)
	// render @photos / render(@photos) / render @user.photos / render current_user.posts
	renderPlural = regexp.MustCompile(`\brender[\s(]+(@{0,2}[a-z_]\w*(?:\.[a-z_]\w*)*)\s*(?:\)|,|%>|-%>|$|\s+%>)`)
)

// pluralRender extracts the object expression of `render <expr>` when it looks
// like a collection: an ivar or method chain whose last segment is plural.
func pluralRender(line string) string {
	m := renderPlural.FindStringSubmatch(line)
	if m == nil {
		return ""
	}
	expr := m[1]
	last := expr[strings.LastIndexByte(expr, '.')+1:]
	last = strings.TrimLeft(last, "@")
	if !strings.HasPrefix(expr, "@") && !strings.Contains(expr, ".") {
		return "" // a bare local — too ambiguous (render nothing, render json...)
	}
	if len(last) < 2 || !strings.HasSuffix(last, "s") || strings.HasSuffix(last, "ss") {
		return ""
	}
	return expr
}

// isCollectionRender reports whether a render statement renders a collection.
func isCollectionRender(stmt string) bool {
	if !renderRe.MatchString(stmt) {
		return false
	}
	return renderCollection.MatchString(stmt) || pluralRender(stmt) != ""
}

// rubyRenders marks the lines of collection render calls in a Ruby file. A
// render whose arguments continue onto following lines (a trailing comma or
// open paren) is read as one statement, up to a few lines.
func rubyRenders(src []byte) map[int]bool {
	if !strings.Contains(string(src), "render") {
		return nil
	}
	lines := strings.Split(string(src), "\n")
	var out map[int]bool
	for i := 0; i < len(lines); i++ {
		if !renderRe.MatchString(lines[i]) {
			continue
		}
		j := i
		stmt := lines[i]
		for j+1 < len(lines) && j-i < 4 && continuesLine(lines[j]) {
			j++
			stmt += " " + lines[j]
		}
		if isCollectionRender(stmt) {
			if out == nil {
				out = map[int]bool{}
			}
			for k := i; k <= j; k++ {
				out[k+1] = true
			}
		}
	}
	return out
}

func continuesLine(l string) bool {
	t := strings.TrimRight(l, " \t\r")
	return strings.HasSuffix(t, ",") || strings.HasSuffix(t, "(")
}
