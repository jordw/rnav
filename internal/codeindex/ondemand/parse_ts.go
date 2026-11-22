package ondemand

import (
	"github.com/jordw/rnav/internal/lexkit"
)

// ParseTS is a hand-written TypeScript symbol + import extractor built on
// lexkit primitives.
//
// Handles:
//   - function / class / interface / type / enum / namespace / module / const / let / var
//   - class members: methods, getters, setters, constructor, generics, modifiers
//   - async / generator functions, decorators (skipped)
//   - imports: default, named, namespace, side-effect, type-only
//   - line + block comments, single/double/template strings with nested ${}
//   - regex vs division disambiguation (a regex never spans a newline)
//   - arrow functions opening a function scope
//   - JSX elements in operand position (ParseTSX only), skipped as a unit:
//     raw child text, attribute strings, {expressions} with nested JSX
//
// Known gaps:
//   - JSX is opt-in per extension (ParseTSX): in .ts/.mts/.cts `<T>x` is a
//     type assertion, so ParseTS never treats '<' as JSX
//   - In JSX mode a bare `<Name>` followed by '(' is taken as a generic
//     arrow (`<T>(x) => x`), so `<b>(text)</b>` is not skipped as JSX
//   - JSX tag names are not matched: `<a></b>` closes like `<a></a>`
//   - Generic JSX elements (`<Table<Row> rows={r}>`) are not recognised
//   - JSX is skipped in statement code and class field initializers, not in
//     method parameter defaults, return types or template-literal ${}
//   - Once failed JSX probes have scanned 4x the file, '<' stops being
//     tried as JSX (keeps files full of unclosed '<' linear)
//   - Destructuring declarations only extract the first name
//   - Object-literal return types in method signatures may confuse body detection
//   - Computed [key]() method names recorded as the first ident
//   - Nested functions inside function/arrow bodies intentionally skipped
//   - Interface member extraction intentionally skipped

type TSResult struct {
	Symbols []TSSymbol
	Imports []TSImport
}

type TSSymbol struct {
	Type      string
	Name      string
	StartLine int
	EndLine   int
	Parent    int
}

type TSImport struct {
	Path string
	Line int
}

type tsScopeKind int

const (
	tsFile tsScopeKind = iota
	tsBlock
	tsClass
	tsInterface
	tsNamespace
	tsFunction
)

// ParseTS parses TypeScript without JSX: '<' in operand position is a type
// assertion or generic, never an element. Use for .ts/.mts/.cts.
func ParseTS(src []byte) TSResult { return parseTS(src, false) }

// ParseTSX parses TypeScript/JavaScript with JSX: an element in operand
// position (`return <p>Don't</p>`) is skipped as a unit, so its text and
// braces cannot desync the scope stack. Use for .tsx/.jsx/.js/.mjs/.cjs.
func ParseTSX(src []byte) TSResult { return parseTS(src, true) }

func parseTS(src []byte, jsx bool) TSResult {
	p := &tsParser{s: lexkit.New(src), memberStart: true, regexOK: true, jsx: jsx, varSym: -1,
		probeBudget: 4*len(src) + 4096}
	p.run()
	for p.stack.Depth() > 0 {
		e, _ := p.stack.Pop()
		if e.SymIdx >= 0 && p.result.Symbols[e.SymIdx].EndLine == 0 {
			p.result.Symbols[e.SymIdx].EndLine = p.s.Line
		}
	}
	return p.result
}

type tsParser struct {
	s            lexkit.Scanner
	stack        lexkit.ScopeStack[tsScopeKind]
	result       TSResult
	pendingScope *lexkit.Scope[tsScopeKind]
	regexOK      bool
	memberStart  bool
	jsx          bool // recognise JSX elements in operand position
	probeBudget  int  // bytes failed JSX probes may still scan (keeps worst case linear)
	// The last failed regex probe started at regexNoCloseFrom and found no
	// closing '/' before regexNoClose; probes strictly between need only
	// a short scan (see regexClosesOnLine).
	regexNoCloseFrom, regexNoClose int
	// varSym is the index of the const/let/var symbol whose initializer is
	// being scanned (-1 if none); varDepth counts its open ( and [. A
	// function expression named like it inside that initializer
	// (`const P = memo(function P() {})`) is the same symbol. See
	// trackVarInit for where the initializer ends.
	varSym   int
	varDepth int
}

// trackVarInit ends the current declaration's initializer, conservatively,
// at the token c: ';', a ',' or newline outside its parens and brackets,
// an unbalanced ')' or ']', or any brace (a scope push or pop). The worst
// case of ending too early is a duplicate symbol; ending too late would
// merge an unrelated function into the variable.
func (p *tsParser) trackVarInit(c byte) {
	switch c {
	case '(', '[':
		p.varDepth++
	case ')', ']':
		p.varDepth--
		if p.varDepth < 0 {
			p.varSym = -1
		}
	case ',', '\n':
		if p.varDepth == 0 {
			p.varSym = -1
		}
	case ';', '{', '}':
		p.varSym = -1
	}
}

// tsSkipTemplateExpr consumes a "${...}" body up to its matching '}'.
func tsSkipTemplateExpr(s *lexkit.Scanner) {
	depth := 1
	for !s.EOF() && depth > 0 {
		c := s.Peek()
		switch {
		case c == '{':
			depth++
			s.Pos++
		case c == '}':
			depth--
			s.Pos++
		case c == '\'':
			s.ScanSimpleString('\'')
		case c == '"':
			s.ScanSimpleString('"')
		case c == '`':
			s.ScanInterpolatedString('`', "${", tsSkipTemplateExpr)
		case c == '/' && s.PeekAt(1) == '/':
			s.SkipLineComment()
		case c == '/' && s.PeekAt(1) == '*':
			s.Advance(2)
			s.SkipBlockComment("*/")
		case c == '\n':
			s.Next()
		default:
			s.Pos++
		}
	}
}

// tsStringScanner is the StringScanner callback for SkipBalanced.
func tsStringScanner(s *lexkit.Scanner) bool {
	c := s.Peek()
	switch c {
	case '\'':
		s.ScanSimpleString('\'')
		return true
	case '"':
		s.ScanSimpleString('"')
		return true
	case '`':
		s.ScanInterpolatedString('`', "${", tsSkipTemplateExpr)
		return true
	case '/':
		if s.PeekAt(1) == '/' {
			s.SkipLineComment()
			return true
		}
		if s.PeekAt(1) == '*' {
			s.Advance(2)
			s.SkipBlockComment("*/")
			return true
		}
	}
	return false
}

func (p *tsParser) run() {
	for !p.s.EOF() {
		c := p.s.Peek()
		if p.varSym >= 0 {
			p.trackVarInit(c)
		}
		switch {
		case c == ' ' || c == '\t' || c == '\r':
			p.s.Pos++
		case c == '\n':
			p.s.Next()
			p.memberStart = true
			p.regexOK = true
		case c == '/' && p.s.PeekAt(1) == '/':
			p.s.SkipLineComment()
		case c == '/' && p.s.PeekAt(1) == '*':
			p.s.Advance(2)
			p.s.SkipBlockComment("*/")
		case c == '/' && p.regexOK:
			if p.regexClosesOnLine() {
				p.s.ScanSlashRegex()
				p.regexOK = false
			} else {
				// No closing '/' before the newline: not a regex (a JS
				// regex cannot span lines), treat it as an operator.
				p.s.Pos++
				p.regexOK = true
			}
			p.memberStart = false
		case c == '<' && p.jsx && p.regexOK:
			if p.skipJSX() {
				p.regexOK = false
			} else {
				p.s.Pos++
				p.regexOK = true
			}
			p.memberStart = false
		case c == '\'':
			p.s.ScanSimpleString('\'')
			p.regexOK = false
			p.memberStart = false
		case c == '"':
			p.s.ScanSimpleString('"')
			p.regexOK = false
			p.memberStart = false
		case c == '`':
			p.s.ScanInterpolatedString('`', "${", tsSkipTemplateExpr)
			p.regexOK = false
			p.memberStart = false
		case c == '{':
			p.handleOpenBrace()
		case c == '}':
			p.handleCloseBrace()
		case c == ';':
			p.s.Pos++
			p.memberStart = true
			p.regexOK = true
		case c == '=' && p.s.PeekAt(1) == '>':
			p.s.Advance(2)
			save := p.s.Pos
			saveLine := p.s.Line
			p.skipWS()
			if !p.s.EOF() && p.s.Peek() == '{' {
				p.pendingScope = &lexkit.Scope[tsScopeKind]{Data: tsFunction, SymIdx: -1, OpenLine: p.s.Line}
			} else {
				p.s.Pos = save
				p.s.Line = saveLine
			}
			p.regexOK = true
			p.memberStart = false
		case c == '@':
			p.s.Pos++
			p.regexOK = false
			p.memberStart = false
		case lexkit.IsDefaultIdentStart(c) || c == '$':
			word := p.s.ScanIdentTable(&tsIdentStartTable, &tsIdentContTable)
			p.handleIdent(word)
		case lexkit.IsASCIIDigit(c):
			for !p.s.EOF() {
				cc := p.s.Peek()
				if !lexkit.IsASCIIDigit(cc) && cc != '.' && cc != '_' && cc != 'x' && cc != 'e' && cc != 'n' {
					break
				}
				p.s.Pos++
			}
			p.regexOK = false
			p.memberStart = false
		case c == ')' || c == ']':
			p.s.Pos++
			p.regexOK = false
			p.memberStart = false
		default:
			p.s.Pos++
			p.regexOK = true
			p.memberStart = false
		}
	}
}

var (
	tsIdentStartTable [256]bool
	tsIdentContTable  [256]bool
)

func init() {
	for i := 0; i < 256; i++ {
		c := byte(i)
		start := c == '_' || c == '$' || (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z') || c >= 0x80
		tsIdentStartTable[i] = start
		tsIdentContTable[i] = start || (c >= '0' && c <= '9')
	}
}

func tsIdentStart(c byte) bool { return tsIdentStartTable[c] }
func tsIdentCont(c byte) bool  { return tsIdentContTable[c] }

func (p *tsParser) handleOpenBrace() {
	p.s.Pos++
	entry := lexkit.Scope[tsScopeKind]{Data: tsBlock, SymIdx: -1, OpenLine: p.s.Line}
	if p.pendingScope != nil {
		entry = *p.pendingScope
		p.pendingScope = nil
	}
	p.stack.Push(entry)
	p.memberStart = true
	p.regexOK = true
}

func (p *tsParser) handleCloseBrace() {
	p.s.Pos++
	if e, ok := p.stack.Pop(); ok {
		if e.SymIdx >= 0 {
			p.result.Symbols[e.SymIdx].EndLine = p.s.Line
		}
	}
	p.memberStart = true
	p.regexOK = false
}

func (p *tsParser) currentKind() tsScopeKind {
	if t := p.stack.Top(); t != nil {
		return t.Data
	}
	return tsFile
}

func (p *tsParser) inFunction() bool {
	return p.stack.Any(func(k tsScopeKind) bool { return k == tsFunction })
}

func (p *tsParser) handleIdent(word []byte) {
	kind := p.currentKind()
	atMember := p.memberStart

	if p.varSym >= 0 {
		switch string(word) {
		case "class", "interface", "enum", "namespace", "module", "type", "import", "export",
			"const", "let", "var", "if", "else", "for", "while", "do", "switch", "try",
			"return", "throw":
			// A new statement or declaration: the initializer has ended.
			p.varSym = -1
		}
	}

	switch string(word) {
	case "function":
		p.parseFunction()
		return
	case "class":
		p.parseClass()
		return
	case "interface":
		p.parseInterface()
		return
	case "enum":
		p.parseEnum()
		return
	case "namespace", "module":
		if atMember {
			p.parseNamespace()
			return
		}
	case "type":
		if atMember && p.looksLikeTypeAlias() {
			p.parseTypeAlias()
			return
		}
	case "const", "let", "var":
		if atMember && (kind == tsFile || kind == tsNamespace) {
			// `const enum Foo {...}` is a TS compile-time enum, not a var.
			if string(word) == "const" && p.nextIdentIs("enum") {
				p.skipWS()
				p.s.ScanIdentTable(&tsIdentStartTable, &tsIdentContTable) // consume 'enum'
				p.parseEnum()
				return
			}
			p.parseVarDecl(string(word))
			return
		}
	case "import":
		if atMember && kind == tsFile {
			p.parseImport()
			return
		}
	case "export":
		// Check for re-export: export { ... } from "..." or export * from "..."
		// These are treated as imports (the re-exported module is a dependency).
		if atMember && kind == tsFile {
			p.maybeParseReExport()
		}
		p.regexOK = true
		return
	case "default", "declare", "abstract":
		p.regexOK = true
		return
	}

	if atMember && kind == tsClass {
		if string(word) == "constructor" {
			p.parseMethod("constructor")
			return
		}
		if tsIsClassModifier(word) {
			p.regexOK = true
			return
		}
		if p.looksLikeMethodAfterName() {
			p.parseMethod(string(word))
			return
		}
		p.skipToStmtEnd()
		return
	}

	switch string(word) {
	case "return", "typeof", "void", "delete", "throw", "new", "in", "of", "instanceof", "yield", "await":
		p.regexOK = true
	default:
		p.regexOK = false
	}
	p.memberStart = false
}

func tsIsClassModifier(word []byte) bool {
	switch string(word) {
	case "static", "public", "private", "protected", "readonly", "override", "async", "abstract", "declare", "get", "set":
		return true
	}
	return false
}

// nextIdentIs reports whether the next identifier token (after
// whitespace) equals want. The scanner is not advanced.
func (p *tsParser) nextIdentIs(want string) bool {
	save := p.s.Pos
	saveLine := p.s.Line
	p.skipWS()
	defer func() {
		p.s.Pos = save
		p.s.Line = saveLine
	}()
	if p.s.EOF() || !tsIdentStart(p.s.Peek()) {
		return false
	}
	id := p.s.ScanIdentTable(&tsIdentStartTable, &tsIdentContTable)
	return string(id) == want
}

func (p *tsParser) looksLikeTypeAlias() bool {
	save := p.s.Pos
	saveLine := p.s.Line
	p.skipWS()
	if p.s.EOF() || !tsIdentStart(p.s.Peek()) {
		p.s.Pos = save
		p.s.Line = saveLine
		return false
	}
	p.s.ScanIdentTable(&tsIdentStartTable, &tsIdentContTable)
	p.skipWS()
	if !p.s.EOF() && p.s.Peek() == '<' {
		p.s.SkipAngles()
	}
	p.skipWS()
	ok := !p.s.EOF() && p.s.Peek() == '='
	p.s.Pos = save
	p.s.Line = saveLine
	return ok
}

func (p *tsParser) looksLikeMethodAfterName() bool {
	save := p.s.Pos
	saveLine := p.s.Line
	p.skipWS()
	if !p.s.EOF() && p.s.Peek() == '<' {
		p.s.SkipAngles()
	}
	p.skipWS()
	ok := !p.s.EOF() && p.s.Peek() == '('
	p.s.Pos = save
	p.s.Line = saveLine
	return ok
}

func (p *tsParser) parseFunction() {
	startLine := p.s.Line
	p.skipWS()
	if !p.s.EOF() && p.s.Peek() == '*' {
		p.s.Pos++
		p.skipWS()
	}
	var name string
	if !p.s.EOF() && tsIdentStart(p.s.Peek()) {
		name = string(p.s.ScanIdentTable(&tsIdentStartTable, &tsIdentContTable))
	}
	sym := -1
	if name != "" && !p.inFunction() && p.varSym >= 0 &&
		p.result.Symbols[p.varSym].Name == name &&
		p.result.Symbols[p.varSym].Parent == p.stack.NearestSym() {
		// `const Panel = memo(function Panel() {...})` or
		// `var isArray = function isArray() {...}`: the function
		// expression's name is the variable's. One symbol, a function
		// (as arrow-function consts are), from the declaration line to
		// the end of the function body.
		sym = p.varSym
		p.result.Symbols[sym].Type = "function"
		p.varSym = -1
	} else if name != "" && !p.inFunction() {
		parent := p.stack.NearestSym()
		sym = len(p.result.Symbols)
		// EndLine = startLine as a defensive default. For function impls the
		// matching handleCloseBrace overwrites it with the closing-brace
		// line; for overload signatures (`function foo(...): T;`) no body
		// follows, so without this default EndLine stays 0 and downstream
		// hasValidSpan filters the symbol out — making rename of overloaded
		// functions report "symbol not found" on the reverse pass.
		p.result.Symbols = append(p.result.Symbols, TSSymbol{
			Type: "function", Name: name, StartLine: startLine, EndLine: startLine, Parent: parent,
		})
	}
	p.pendingScope = &lexkit.Scope[tsScopeKind]{Data: tsFunction, SymIdx: sym, OpenLine: startLine}
	p.memberStart = false
	p.regexOK = false
}

func (p *tsParser) parseClass() {
	startLine := p.s.Line
	p.skipWS()
	var name string
	if !p.s.EOF() && tsIdentStart(p.s.Peek()) {
		name = string(p.s.ScanIdentTable(&tsIdentStartTable, &tsIdentContTable))
	}
	sym := -1
	if name != "" && !p.inFunction() {
		parent := p.stack.NearestSym()
		sym = len(p.result.Symbols)
		p.result.Symbols = append(p.result.Symbols, TSSymbol{
			Type: "class", Name: name, StartLine: startLine, Parent: parent,
		})
	}
	p.pendingScope = &lexkit.Scope[tsScopeKind]{Data: tsClass, SymIdx: sym, OpenLine: startLine}
	p.memberStart = false
	p.regexOK = false
}

func (p *tsParser) parseInterface() {
	startLine := p.s.Line
	p.skipWS()
	var name string
	if !p.s.EOF() && tsIdentStart(p.s.Peek()) {
		name = string(p.s.ScanIdentTable(&tsIdentStartTable, &tsIdentContTable))
	}
	sym := -1
	if name != "" && !p.inFunction() {
		parent := p.stack.NearestSym()
		sym = len(p.result.Symbols)
		p.result.Symbols = append(p.result.Symbols, TSSymbol{
			Type: "interface", Name: name, StartLine: startLine, Parent: parent,
		})
	}
	p.skipToBraceEnd()
	if sym >= 0 {
		p.result.Symbols[sym].EndLine = p.s.Line
	}
	p.memberStart = false
	p.regexOK = false
}

func (p *tsParser) parseEnum() {
	startLine := p.s.Line
	p.skipWS()
	var name string
	if !p.s.EOF() && tsIdentStart(p.s.Peek()) {
		name = string(p.s.ScanIdentTable(&tsIdentStartTable, &tsIdentContTable))
	}
	sym := -1
	if name != "" && !p.inFunction() {
		parent := p.stack.NearestSym()
		sym = len(p.result.Symbols)
		p.result.Symbols = append(p.result.Symbols, TSSymbol{
			Type: "enum", Name: name, StartLine: startLine, Parent: parent,
		})
	}
	p.skipToBraceEnd()
	if sym >= 0 {
		p.result.Symbols[sym].EndLine = p.s.Line
	}
	p.memberStart = false
	p.regexOK = false
}

func (p *tsParser) parseNamespace() {
	startLine := p.s.Line
	p.skipWS()
	var name string
	if !p.s.EOF() && tsIdentStart(p.s.Peek()) {
		name = string(p.s.ScanIdentTable(&tsIdentStartTable, &tsIdentContTable))
	}
	sym := -1
	if name != "" && !p.inFunction() {
		parent := p.stack.NearestSym()
		sym = len(p.result.Symbols)
		p.result.Symbols = append(p.result.Symbols, TSSymbol{
			Type: "namespace", Name: name, StartLine: startLine, Parent: parent,
		})
	}
	p.pendingScope = &lexkit.Scope[tsScopeKind]{Data: tsNamespace, SymIdx: sym, OpenLine: startLine}
	p.memberStart = false
	p.regexOK = false
}

func (p *tsParser) parseTypeAlias() {
	startLine := p.s.Line
	p.skipWS()
	var name string
	if !p.s.EOF() && tsIdentStart(p.s.Peek()) {
		name = string(p.s.ScanIdentTable(&tsIdentStartTable, &tsIdentContTable))
	}
	if name != "" && !p.inFunction() {
		parent := p.stack.NearestSym()
		p.result.Symbols = append(p.result.Symbols, TSSymbol{
			Type: "type", Name: name, StartLine: startLine, EndLine: startLine, Parent: parent,
		})
	}
	p.memberStart = false
	p.regexOK = true
}

func (p *tsParser) parseVarDecl(kind string) {
	startLine := p.s.Line
	p.skipWS()
	if !p.s.EOF() && tsIdentStart(p.s.Peek()) {
		name := string(p.s.ScanIdentTable(&tsIdentStartTable, &tsIdentContTable))
		if !p.inFunction() {
			parent := p.stack.NearestSym()
			p.varSym = len(p.result.Symbols)
			p.varDepth = 0
			p.result.Symbols = append(p.result.Symbols, TSSymbol{
				Type: kind, Name: name, StartLine: startLine, EndLine: startLine, Parent: parent,
			})
		}
	}
	p.memberStart = false
	p.regexOK = true
}

func (p *tsParser) parseMethod(name string) {
	startLine := p.s.Line
	p.skipWS()
	if !p.s.EOF() && p.s.Peek() == '<' {
		p.s.SkipAngles()
	}
	p.skipWS()
	if p.s.EOF() || p.s.Peek() != '(' {
		p.skipToStmtEnd()
		return
	}
	parent := p.stack.NearestSym()
	sym := len(p.result.Symbols)
	p.result.Symbols = append(p.result.Symbols, TSSymbol{
		Type: "method", Name: name, StartLine: startLine, Parent: parent,
	})
	p.s.SkipBalanced('(', ')', tsStringScanner)
	// Skip return type annotation until '{' or ';'
	for !p.s.EOF() {
		c := p.s.Peek()
		if c == '{' {
			p.pendingScope = &lexkit.Scope[tsScopeKind]{Data: tsFunction, SymIdx: sym, OpenLine: startLine}
			p.memberStart = false
			p.regexOK = false
			return
		}
		if c == ';' || c == '\n' {
			p.result.Symbols[sym].EndLine = p.s.Line
			return
		}
		if c == '/' && p.s.PeekAt(1) == '/' {
			p.s.SkipLineComment()
			continue
		}
		p.s.Pos++
	}
}

// maybeParseReExport checks if an export statement is a re-export
// (export { ... } from "..." or export * from "...") and records the
// path as an import. Restores scanner position if not a re-export.
func (p *tsParser) maybeParseReExport() {
	savedPos := p.s.Pos
	savedLine := p.s.Line
	// Only re-exports start with { or * after optional whitespace/"type".
	// export function/class/const/etc. are declarations, not re-exports.
	p.skipWS()
	if p.s.EOF() {
		p.s.Pos = savedPos
		p.s.Line = savedLine
		return
	}
	// Allow "export type { ... } from ..."
	if p.s.Pos+4 < len(p.s.Src) && string(p.s.Src[p.s.Pos:p.s.Pos+4]) == "type" {
		next := p.s.Pos + 4
		for next < len(p.s.Src) && (p.s.Src[next] == ' ' || p.s.Src[next] == '\t') {
			next++
		}
		if next < len(p.s.Src) && p.s.Src[next] == '{' {
			p.s.Pos = next
		}
	}
	c := p.s.Peek()
	if c != '{' && c != '*' {
		p.s.Pos = savedPos
		p.s.Line = savedLine
		return
	}
	depth := 0
	for !p.s.EOF() {
		c := p.s.Peek()
		if c == ';' || (c == '\n' && depth == 0) {
			break
		}
		if c == '{' {
			depth++
			p.s.Pos++
			continue
		}
		if c == '}' {
			depth--
			p.s.Pos++
			continue
		}
		if c == '\'' || c == '"' {
			quote := c
			p.s.Pos++
			start := p.s.Pos
			for !p.s.EOF() && p.s.Peek() != quote && p.s.Peek() != '\n' {
				p.s.Pos++
			}
			path := string(p.s.Src[start:p.s.Pos])
			if !p.s.EOF() && p.s.Peek() == quote {
				p.s.Pos++
			}
			p.result.Imports = append(p.result.Imports, TSImport{Path: path, Line: savedLine})
			return
		}
		p.s.Pos++
	}
	p.s.Pos = savedPos
	p.s.Line = savedLine
}

func (p *tsParser) parseImport() {
	startLine := p.s.Line
	for !p.s.EOF() {
		c := p.s.Peek()
		if c == ';' {
			return
		}
		if c == '\n' {
			p.s.Next()
			continue
		}
		if c == '/' && p.s.PeekAt(1) == '/' {
			p.s.SkipLineComment()
			continue
		}
		if c == '\'' || c == '"' {
			quote := c
			p.s.Pos++
			start := p.s.Pos
			for !p.s.EOF() && p.s.Peek() != quote && p.s.Peek() != '\n' {
				p.s.Pos++
			}
			path := string(p.s.Src[start:p.s.Pos])
			if !p.s.EOF() && p.s.Peek() == quote {
				p.s.Pos++
			}
			p.result.Imports = append(p.result.Imports, TSImport{Path: path, Line: startLine})
			return
		}
		p.s.Pos++
	}
}

func (p *tsParser) skipToBraceEnd() {
	for !p.s.EOF() {
		c := p.s.Peek()
		if c == '{' {
			p.s.SkipBalanced('{', '}', tsStringScanner)
			return
		}
		if c == ';' || c == '\n' {
			p.s.Next()
			return
		}
		p.s.Pos++
	}
}

// skipToStmtEnd skips a class member that is not a method (a field and its
// initializer). Where an operand may start, a same-line regex
// (`static re = /[<{]/g`) and, in JSX mode, an element
// (`renderX = () => (<p>Don't</p>)`) are skipped whole, as in run().
func (p *tsParser) skipToStmtEnd() {
	depth := 0
	operand := false // called just after the member's name
	for !p.s.EOF() {
		c := p.s.Peek()
		if depth == 0 && (c == ';' || c == '\n') {
			p.s.Next()
			p.memberStart = true
			return
		}
		switch {
		case c == '{' || c == '(' || c == '[':
			depth++
			p.s.Pos++
			operand = true
		case c == '}' || c == ')' || c == ']':
			if depth == 0 {
				return
			}
			depth--
			p.s.Pos++
			operand = false
		case c == '\'':
			p.s.ScanSimpleString('\'')
			operand = false
		case c == '"':
			p.s.ScanSimpleString('"')
			operand = false
		case c == '`':
			p.s.ScanInterpolatedString('`', "${", tsSkipTemplateExpr)
			operand = false
		case c == '/' && p.s.PeekAt(1) == '/':
			p.s.SkipLineComment()
		case c == '/' && p.s.PeekAt(1) == '*':
			p.s.Advance(2)
			p.s.SkipBlockComment("*/")
		case c == '/' && operand && p.regexClosesOnLine():
			p.s.ScanSlashRegex()
			operand = false
		case c == '<' && p.jsx && operand && p.skipJSX():
			operand = false
		case tsIdentStart(c):
			operand = tsOperandAfterWord(p.s.ScanIdentTable(&tsIdentStartTable, &tsIdentContTable))
		case lexkit.IsASCIIDigit(c):
			for !p.s.EOF() && (tsIdentCont(p.s.Peek()) || p.s.Peek() == '.') {
				p.s.Pos++
			}
			operand = false
		case c == ' ' || c == '\t' || c == '\r' || c == '\n':
			p.s.Next()
		default:
			operand = true
			p.s.Pos++
		}
	}
}

func (p *tsParser) skipWS() {
	for !p.s.EOF() {
		c := p.s.Peek()
		if c == ' ' || c == '\t' || c == '\r' {
			p.s.Pos++
			continue
		}
		if c == '\n' {
			p.s.Next()
			continue
		}
		if c == '/' && p.s.PeekAt(1) == '/' {
			p.s.SkipLineComment()
			continue
		}
		if c == '/' && p.s.PeekAt(1) == '*' {
			p.s.Advance(2)
			p.s.SkipBlockComment("*/")
			continue
		}
		break
	}
}

// regexClosesOnLine reports whether the '/' under the scanner starts a regex
// literal that closes on the same line: a '/' outside a [class], honouring
// '\' escapes, before any newline. JS regex literals cannot span lines, so
// a '/' without one (e.g. the '/' of a JSX closing tag `</p>` that reached
// operand position) is an operator, not a regex. lexkit.ScanSlashRegex
// itself crosses newlines because Ruby regexes may.
//
// A failed probe records the range it scanned; a probe starting inside that
// range gets the same answer as a full scan from a short one (see below),
// so a line like `/[/[/[...` stays linear.
func (p *tsParser) regexClosesOnLine() bool {
	src, pos := p.s.Src, p.s.Pos
	if p.regexNoCloseFrom < pos && pos < p.regexNoClose {
		// Inside the range of a failed probe. Had that probe been outside
		// a [class] here, scanning on from pos would retrace it and fail.
		// Had it been inside one, a fresh scan (outside) matches it again
		// at the first '[' or ']' (both are then in or out of a class,
		// in step) and fails from there. So only a '/' reached before any
		// '[' or ']' closes; the scan stops at the first of them, so the
		// probes inside one range scan disjoint stretches.
		for i := pos + 1; i < p.regexNoClose; i++ {
			switch src[i] {
			case '\\':
				i++
			case '[', ']':
				return false
			case '/':
				return true
			}
		}
		return false
	}
	fail := func(end int) bool {
		p.regexNoCloseFrom, p.regexNoClose = pos, end
		return false
	}
	inClass := false
	for i := pos + 1; i < len(src); i++ {
		switch src[i] {
		case '\n':
			return fail(i)
		case '\\':
			if i+1 < len(src) && src[i+1] == '\n' {
				return fail(i)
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
	return fail(len(src))
}

// tsOperandAfterWord reports whether an operand may start after the
// identifier or keyword word: true after keywords like return, false after
// a plain identifier.
func tsOperandAfterWord(word []byte) bool {
	switch string(word) {
	case "return", "typeof", "void", "delete", "throw", "new", "in", "of",
		"instanceof", "yield", "await", "case", "else", "do":
		return true
	}
	return false
}

// tsJSXNameCont reports whether c may continue a JSX tag or attribute name
// (`Foo.Bar`, `my-tag`, `svg:rect`, `aria-label`).
func tsJSXNameCont(c byte) bool {
	return tsIdentCont(c) || c == '.' || c == '-' || c == ':'
}

// tsSkipSpace returns the index of the first non-whitespace byte at or
// after i.
func tsSkipSpace(src []byte, i int) int {
	for i < len(src) && (src[i] == ' ' || src[i] == '\t' || src[i] == '\r' || src[i] == '\n') {
		i++
	}
	return i
}

// tsLooksLikeJSX reports whether the '<' at src[pos], in operand position,
// opens a JSX element rather than a generic arrow or type parameter list:
// `<T,>(x) => x`, `<T extends U>(x) => x` and a bare `<T>` followed by '('
// (`type F = <T>() => void`) are not JSX.
func tsLooksLikeJSX(src []byte, pos int) bool {
	i := pos + 1
	if i >= len(src) {
		return false
	}
	if src[i] == '>' {
		return true // fragment <>
	}
	if !tsIdentStart(src[i]) {
		return false
	}
	for i < len(src) && tsJSXNameCont(src[i]) {
		i++
	}
	k := tsSkipSpace(src, i)
	if k >= len(src) {
		return false
	}
	switch c := src[k]; {
	case c == ',':
		return false
	case c == '>':
		m := tsSkipSpace(src, k+1)
		return m >= len(src) || src[m] != '('
	case tsIdentStart(c):
		e := k
		for e < len(src) && tsIdentCont(src[e]) {
			e++
		}
		if string(src[k:e]) == "extends" {
			// `<T extends X>` is a type parameter; `<Foo extends="x">`,
			// `<Foo extends>` and `<Foo extends/>` are attributes.
			m := tsSkipSpace(src, e)
			if m < len(src) && src[m] != '=' && src[m] != '>' && src[m] != '/' {
				return false
			}
		}
	}
	return true
}

// skipJSX consumes a JSX element starting at the '<' under the scanner, if
// one starts there and closes before EOF. Otherwise the scanner is left
// where it was and false is returned.
func (p *tsParser) skipJSX() bool {
	if p.probeBudget <= 0 || !tsLooksLikeJSX(p.s.Src, p.s.Pos) {
		return false
	}
	save, saveLine := p.s.Pos, p.s.Line
	if p.skipJSXElement() {
		return true
	}
	// A failed scan usually ran to EOF; charge it so a file full of
	// unclosed '<' stays linear instead of rescanning the rest each time.
	p.probeBudget -= p.s.Pos - save
	p.s.Pos, p.s.Line = save, saveLine
	return false
}

// skipJSXElement consumes an element and its children, from its opening
// '<' through its closing tag or '/>'. Child text is raw: quotes, slashes
// and braces in it mean nothing, except '{', which opens an expression.
func (p *tsParser) skipJSXElement() bool {
	depth := 0
	for {
		// At the '<' of a tag.
		if !p.skipJSXTag(&depth) {
			return false
		}
		if depth == 0 {
			return true
		}
		// Children, up to the next tag.
		for {
			if p.s.EOF() {
				return false
			}
			c := p.s.Peek()
			if c == '<' {
				break
			}
			if c == '{' {
				if !p.skipJSXExpr() {
					return false
				}
				continue
			}
			p.s.Next()
		}
	}
}

// skipJSXTag consumes one tag at '<': an opening tag (depth+1), a
// self-closing tag (depth unchanged) or a closing tag (depth-1).
func (p *tsParser) skipJSXTag(depth *int) bool {
	p.s.Pos++ // '<'
	p.skipJSXSpace()
	if !p.s.EOF() && p.s.Peek() == '/' {
		// Closing tag: </name> or </>.
		p.s.Pos++
		p.skipJSXSpace()
		for !p.s.EOF() && tsJSXNameCont(p.s.Peek()) {
			p.s.Pos++
		}
		p.skipJSXSpace()
		if p.s.EOF() || p.s.Peek() != '>' || *depth == 0 {
			return false
		}
		p.s.Pos++
		*depth--
		return true
	}
	// Opening tag: name (empty for a fragment), then attributes.
	for !p.s.EOF() && tsJSXNameCont(p.s.Peek()) {
		p.s.Pos++
	}
	for {
		p.skipJSXSpace()
		if p.s.EOF() {
			return false
		}
		c := p.s.Peek()
		switch {
		case c == '/' && p.s.PeekAt(1) == '*':
			p.s.Advance(2)
			p.s.SkipBlockComment("*/")
		case c == '/' && p.s.PeekAt(1) == '/':
			p.s.SkipLineComment()
		case c == '>':
			p.s.Pos++
			*depth++
			return true
		case c == '/' && p.s.PeekAt(1) == '>':
			p.s.Pos += 2
			return true
		case c == '{': // {...spread}
			if !p.skipJSXExpr() {
				return false
			}
		case tsIdentStart(c):
			for !p.s.EOF() && tsJSXNameCont(p.s.Peek()) {
				p.s.Pos++
			}
			p.skipJSXSpace()
			if p.s.EOF() || p.s.Peek() != '=' {
				continue // boolean attribute
			}
			p.s.Pos++
			p.skipJSXSpace()
			if p.s.EOF() {
				return false
			}
			switch v := p.s.Peek(); v {
			case '"', '\'':
				// JSX attribute strings have no escapes and may span lines.
				p.s.Pos++
				for !p.s.EOF() && p.s.Peek() != v {
					p.s.Next()
				}
				if p.s.EOF() {
					return false
				}
				p.s.Pos++
			case '{':
				if !p.skipJSXExpr() {
					return false
				}
			case '<':
				if !tsLooksLikeJSX(p.s.Src, p.s.Pos) || !p.skipJSXElement() {
					return false
				}
			default:
				return false
			}
		default:
			return false
		}
	}
}

// skipJSXExpr consumes a JSX `{...}` expression through its matching '}'.
// Strings, template literals, comments, regexes and nested JSX elements are
// skipped whole so their braces don't count. operand tracks, roughly, whether
// an operand may start here (where '<' opens an element and '/' a regex).
func (p *tsParser) skipJSXExpr() bool {
	p.s.Pos++ // '{'
	depth := 1
	operand := true
	for !p.s.EOF() {
		c := p.s.Peek()
		switch {
		case c == ' ' || c == '\t' || c == '\r' || c == '\n':
			p.s.Next()
		case c == '{':
			depth++
			p.s.Pos++
			operand = true
		case c == '}':
			depth--
			p.s.Pos++
			if depth == 0 {
				return true
			}
			operand = false
		case c == '\'' || c == '"':
			p.s.ScanSimpleString(c)
			operand = false
		case c == '`':
			p.s.ScanInterpolatedString('`', "${", tsSkipTemplateExpr)
			operand = false
		case c == '/' && p.s.PeekAt(1) == '/':
			p.s.SkipLineComment()
		case c == '/' && p.s.PeekAt(1) == '*':
			p.s.Advance(2)
			p.s.SkipBlockComment("*/")
		case c == '/' && operand && p.regexClosesOnLine():
			p.s.ScanSlashRegex()
			operand = false
		case c == '<' && operand && tsLooksLikeJSX(p.s.Src, p.s.Pos):
			if !p.skipJSXElement() {
				return false
			}
			operand = false
		case c == '=' && p.s.PeekAt(1) == '>':
			p.s.Pos += 2
			operand = true
		case tsIdentStart(c):
			operand = tsOperandAfterWord(p.s.ScanIdentTable(&tsIdentStartTable, &tsIdentContTable))
		case lexkit.IsASCIIDigit(c):
			for !p.s.EOF() && (tsIdentCont(p.s.Peek()) || p.s.Peek() == '.') {
				p.s.Pos++
			}
			operand = false
		case c == ')' || c == ']':
			p.s.Pos++
			operand = false
		default:
			p.s.Pos++
			operand = true
		}
	}
	return false
}

// skipJSXSpace skips whitespace inside a JSX tag, counting newlines.
func (p *tsParser) skipJSXSpace() {
	for !p.s.EOF() {
		switch p.s.Peek() {
		case ' ', '\t', '\r', '\n':
			p.s.Next()
		default:
			return
		}
	}
}
