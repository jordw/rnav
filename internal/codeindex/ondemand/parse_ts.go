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
//   - async / generator functions
//   - decorators (`@a.b`, `@a<T>(...)`, `@(e)`) skipped whole, leaving the
//     member-start state as they found it (`@Input() x`, `@dec *gen()`)
//   - destructuring declarations (every bound name: renames, defaults,
//     nested, rest, holes, computed keys) and every declarator of a
//     top-level declaration list (`var a = 1,\n  b = 2`)
//   - imports: default, named, namespace, side-effect, type-only
//   - line + block comments, single/double/template strings with nested ${}
//   - regex vs division disambiguation (a regex never spans a newline)
//   - arrow functions opening a function scope
//   - JSX elements in operand position (ParseTSX only), skipped as a unit:
//     raw child text, attribute strings, {expressions} with nested JSX,
//     generic elements (`<Table<Row>>`); closing tags must match the open
//     element. Statement code, class fields, method parameters, interface
//     and enum bodies and template ${} share one expression skipper
//     (skipExpr), so strings, regexes and JSX are skipped the same way in each
//
// Known gaps:
//   - JSX is opt-in per extension (ParseTSX): in .ts/.mts/.cts `<T>x` is a
//     type assertion, so ParseTS never treats '<' as JSX
//   - In JSX mode a bare `<Name>(...)` followed by '=>' or ':' is taken as a
//     generic signature (`type F = <T>() => void`), so JSX text like
//     `<b>(x) => y</b>` or `<b>(note): y</b>` is not skipped as JSX
//   - Once failed JSX probes have scanned 4x the file, '<' stops being
//     tried as JSX (keeps files full of unclosed '<' linear)
//   - A destructuring default with a top-level ',' outside brackets (a
//     generic call `{ a = f<A, B>() }`) makes the pattern unrecognised: none
//     of its names are recorded
//   - A declaration list ends at a newline unless the line ends in an
//     operator, ',' or '=>' or the next starts with ',' or an operator (see
//     declContinues); a comment ending the line hides its last token
//   - In a declaration list, a '<' with a '>' after it on the line is taken
//     as a type list whose commas are not declarators': `a < b, c > d`
//     drops c (missing a declarator beats inventing one); so does a second
//     '<' before a failed lookahead's end (`a < b < c, d = 1` drops d)
//   - A decorator whose arguments never close is a plain '@': members on
//     its own line after it are missed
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
		probeBudget: 4*len(src) + 4096, declBudget: 4*len(src) + 4096,
		decoBudget: 4*len(src) + 4096}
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
	probing      bool // inside a JSX probe (skipJSX): a nested failure fails it
	// starOK: the last token was ';', '{', '}', a class modifier or a
	// decorator at a member start, so a
	// '*' here is a generator method's, not multiplication continuing a
	// field initializer from the line before (no ASI before '*').
	starOK  bool
	jsxOpen [][]byte // names of the JSX elements open in the probe ("" for <>)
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
	// declKind is the kind (const/let/var) of the top-level declaration
	// list being scanned ("" if none); declDepth counts the brackets open
	// in it. A ',' at depth 0 starts the next declarator (see trackDecl).
	declKind  string
	declDepth int
	// declAngleEnd: the end of the type argument/parameter list last seen
	// at depth 0 in the list (its commas are not declarators' ones);
	// declContTo: where the statement goes on after newlines already
	// looked past (see declContinues).
	declAngleEnd, declContTo int
	// angleNoFrom, angleNoTo: the range the last failed angleEnd scanned.
	angleNoFrom, angleNoTo int
	// declBudget: bytes that failed destructuring-pattern and type
	// annotation scans may still cover before they are no longer tried
	// (each failure rescans its bytes; keeps the worst case linear).
	declBudget int
	// decoBudget: the same for decorators whose arguments never close.
	decoBudget int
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

func (p *tsParser) run() {
	for !p.s.EOF() {
		c := p.s.Peek()
		if p.varSym >= 0 {
			p.trackVarInit(c)
		}
		if p.declKind != "" && p.trackDecl(c) {
			continue
		}
		// Whitespace and comments keep starOK; any other token clears it
		// unless its handler sets it again.
		starOK := p.starOK
		p.starOK = false
		switch {
		case c == ' ' || c == '\t' || c == '\r':
			p.s.Pos++
			p.starOK = starOK
		case c == '\n':
			p.s.Next()
			p.memberStart = true
			p.regexOK = true
			p.starOK = starOK
		case c == '/' && p.s.PeekAt(1) == '/':
			p.s.SkipLineComment()
			p.starOK = starOK
		case c == '/' && p.s.PeekAt(1) == '*':
			p.s.Advance(2)
			p.s.SkipBlockComment("*/")
			p.starOK = starOK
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
			p.skipTemplate()
			p.regexOK = false
			p.memberStart = false
		case c == '{':
			p.handleOpenBrace()
		case c == '}':
			p.handleCloseBrace()
		case c == ';':
			p.s.Pos++
			// A body-less declaration (`function f(): T;`, `declare
			// module "m";`) opens no scope: its pending one must not
			// claim a later brace.
			p.pendingScope = nil
			p.memberStart = true
			p.regexOK = true
			p.starOK = true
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
			// A decorator leaves the state as it found it, so a member
			// on the same line still starts one; at a member start it
			// ends any field before it, so a '*' after it is a generator's.
			memberStart, regexOK := p.memberStart, p.regexOK
			at, atLine := p.s.Pos, p.s.Line
			if p.decoBudget > 0 && p.skipDecorator() {
				p.memberStart, p.regexOK = memberStart, regexOK
				p.starOK = starOK || memberStart
				break
			}
			// Unclosed arguments (or no budget left to rescan them): the
			// '@' is a plain character, so they cannot swallow members.
			p.decoBudget -= p.s.Pos - at
			p.s.Pos, p.s.Line = at+1, atLine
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
		case c == '*' && starOK && p.currentKind() == tsClass:
			// `*gen() {}` / `async *gen() {}`: the name still starts a member.
			p.s.Pos++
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
	p.starOK = true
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
	p.starOK = true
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
	if p.declKind != "" && p.declDepth == 0 {
		switch string(word) {
		case "interface", "enum", "export", "const", "let", "var", "if", "else",
			"for", "while", "do", "switch", "try", "return", "throw":
			// A new statement: the declaration list has ended.
			p.declKind = ""
		case "import":
			// Not `import('x')` or `import.meta`: expressions.
			i := p.s.Pos
			for i < len(p.s.Src) && (p.s.Src[i] == ' ' || p.s.Src[i] == '\t') {
				i++
			}
			if i >= len(p.s.Src) || (p.s.Src[i] != '(' && p.s.Src[i] != '.') {
				p.declKind = ""
			}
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
		if tsIsClassModifier(word) && !p.modifierIsName() {
			p.regexOK = true
			p.starOK = true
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

// modifierIsName reports whether the class modifier just scanned is the
// member's name: followed by '(' or '<' (a method `get() {}`, `set<T>(v)`),
// or by '=', ';', ':', '?', '!' or '}' (a field `static = 1`). Before a name,
// '*', '[', '#', a string or '{' (`static {}`) it is a modifier.
func (p *tsParser) modifierIsName() bool {
	save, saveLine := p.s.Pos, p.s.Line
	p.skipWS()
	c := p.s.Peek()
	p.s.Pos, p.s.Line = save, saveLine
	switch c {
	case '(', '<', '=', ';', ':', '?', '!', '}':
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

// parseVarDecl records a top-level const/let/var declaration's first
// declarator and starts following its declaration list (trackDecl) for
// the others.
func (p *tsParser) parseVarDecl(kind string) {
	if !p.inFunction() {
		p.declKind, p.declDepth = kind, 0
		p.parseDeclarator(p.s.Line, true)
	}
	p.memberStart = false
	p.regexOK = true
}

// parseDeclarator records the declarator at the scanner: a name, as a
// symbol from startLine (the keyword's line; for a later declarator its
// own) to its line, or a destructuring pattern, each name it binds as a
// symbol from startLine to the pattern's closing bracket. A type
// annotation after it is skipped too; the initializer is left to run. A
// declarator after the first (first false) must look like one, a name
// followed by '=', ',', ';', ':', '!:' or the line's end, since a ',' at
// depth 0 may also be a generic's (`<T, U>() => ...`).
func (p *tsParser) parseDeclarator(startLine int, first bool) {
	p.skipWS()
	if p.s.EOF() {
		return
	}
	save, saveLine := p.s.Pos, p.s.Line
	if !first {
		startLine = saveLine
	}
	parent := p.stack.NearestSym()
	switch c := p.s.Peek(); {
	case tsIdentStart(c):
		name := string(p.s.ScanIdentTable(&tsIdentStartTable, &tsIdentContTable))
		after := p.s.Pos
		for after < len(p.s.Src) && (p.s.Src[after] == ' ' || p.s.Src[after] == '\t' || p.s.Src[after] == '\r') {
			after++
		}
		next := byte('\n')
		if after < len(p.s.Src) {
			next = p.s.Src[after]
		}
		if next == '!' && after+1 < len(p.s.Src) && p.s.Src[after+1] == ':' {
			next = ':'
			after++
		}
		switch next {
		case '=', ',', ';', ':', '\n':
		default:
			if !first {
				p.s.Pos, p.s.Line = save, saveLine
				return
			}
		}
		p.varSym = len(p.result.Symbols)
		p.varDepth = 0
		p.result.Symbols = append(p.result.Symbols, TSSymbol{
			Type: p.declKind, Name: name, StartLine: startLine, EndLine: saveLine, Parent: parent,
		})
		if next == ':' && p.declBudget > 0 {
			p.s.Pos = after + 1
			p.skipTypeAnnotation()
		}
	case (c == '{' || c == '[') && p.declBudget > 0:
		names, ok := p.parsePattern(nil, 0)
		endLine := p.s.Line
		if ok {
			ok = p.patternInitFollows()
		}
		if !ok {
			p.declBudget -= p.s.Pos - save
			p.s.Pos, p.s.Line = save, saveLine
			return
		}
		p.varSym = -1 // a destructured name is never a function expression's
		for _, name := range names {
			p.result.Symbols = append(p.result.Symbols, TSSymbol{
				Type: p.declKind, Name: name, StartLine: startLine, EndLine: endLine, Parent: parent,
			})
		}
	}
}

// patternInitFollows reports whether the destructuring pattern just
// scanned is followed by its initializer's '=', after an optional type
// annotation (skipped). The scanner is left before the '='.
func (p *tsParser) patternInitFollows() bool {
	p.skipWS()
	if !p.s.EOF() && p.s.Peek() == ':' {
		p.s.Pos++
		if !p.skipTypeAnnotation() {
			return false
		}
	}
	return !p.s.EOF() && p.s.Peek() == '=' && p.s.PeekAt(1) != '='
}

// parsePattern parses the destructuring pattern at the scanner ('{' or
// '['), appending the names it binds to names: shorthand properties, the
// targets of `key: target` (keys may be names, strings, numbers or
// [computed]), array elements (holes allowed), `...rest` and nested
// patterns. Defaults (`= expr`) are skipped with skipExpr. ok is false if
// it is not a pattern (or nests deeper than 64).
func (p *tsParser) parsePattern(names []string, depth int) (_ []string, ok bool) {
	if depth > 64 {
		return names, false
	}
	open, close := p.s.Peek(), byte('}')
	if open == '[' {
		close = ']'
	}
	p.s.Pos++
	for {
		p.skipWS()
		if p.s.EOF() {
			return names, false
		}
		c := p.s.Peek()
		if c == close {
			p.s.Pos++
			return names, true
		}
		if open == '[' && c == ',' { // a hole
			p.s.Pos++
			continue
		}
		target := true
		if c == '.' && p.s.PeekAt(1) == '.' && p.s.PeekAt(2) == '.' {
			p.s.Advance(3)
		} else if open == '{' {
			// The key; a shorthand property binds the key's name.
			switch {
			case tsIdentStart(c):
				key := string(p.s.ScanIdentTable(&tsIdentStartTable, &tsIdentContTable))
				p.skipWS()
				if p.s.EOF() || p.s.Peek() != ':' {
					names = append(names, key)
					target = false
				}
			case c == '\'' || c == '"':
				p.s.ScanSimpleString(c)
			case lexkit.IsASCIIDigit(c):
				for !p.s.EOF() && (tsIdentCont(p.s.Peek()) || p.s.Peek() == '.') {
					p.s.Pos++
				}
			case c == '[':
				p.s.Pos++
				if !p.skipExpr(']') {
					return names, false
				}
			default:
				return names, false
			}
			if target {
				p.skipWS()
				if p.s.EOF() || p.s.Peek() != ':' {
					return names, false
				}
				p.s.Pos++
			}
		}
		if target {
			p.skipWS()
			if p.s.EOF() {
				return names, false
			}
			switch c := p.s.Peek(); {
			case tsIdentStart(c):
				names = append(names, string(p.s.ScanIdentTable(&tsIdentStartTable, &tsIdentContTable)))
			case c == '{' || c == '[':
				if names, ok = p.parsePattern(names, depth+1); !ok {
					return names, false
				}
			default:
				return names, false
			}
		}
		p.skipWS()
		if p.s.EOF() {
			return names, false
		}
		switch c := p.s.Peek(); {
		case c == '=' && p.s.PeekAt(1) != '=' && p.s.PeekAt(1) != '>':
			// A default: skipExpr consumes the ',' after it, or stops
			// before the pattern's closing bracket.
			p.s.Pos++
			if !p.skipExpr(',') && (p.s.EOF() || p.s.Peek() != close) {
				return names, false
			}
		case c == ',':
			p.s.Pos++
		case c != close:
			return names, false
		}
	}
}

// skipTypeAnnotation skips a declarator's type after its ':' up to the
// '=', ',' or ';' that follows it at depth 0 (generic angles count as
// brackets, '=>' closes none), an unbalanced closing bracket, or a newline
// at depth 0 the type does not continue across (a line ending in ':', '|'
// or '&', or the next starting with '|' or '&'). If it reaches EOF
// instead, it restores the scanner and reports false.
func (p *tsParser) skipTypeAnnotation() bool {
	save, saveLine := p.s.Pos, p.s.Line
	depth := 0
	last := byte(':')
	for !p.s.EOF() {
		c := p.s.Peek()
		switch {
		case c == '=' && p.s.PeekAt(1) == '>':
			p.s.Advance(2)
			last = '>'
			continue
		case depth == 0 && (c == '=' || c == ',' || c == ';'):
			return true
		case c == '(' || c == '[' || c == '{' || c == '<':
			depth++
			p.s.Pos++
		case c == ')' || c == ']' || c == '}' || c == '>':
			if depth == 0 {
				return true
			}
			depth--
			p.s.Pos++
		case c == '\n':
			if depth == 0 && last != '|' && last != '&' && last != ':' {
				// Look past the blank and comment lines once: the type
				// goes on at a '|' or '&', else it ended at nl.
				nl, nlLine := p.s.Pos, p.s.Line
				p.skipWS()
				if next := p.s.Peek(); next != '|' && next != '&' {
					p.s.Pos, p.s.Line = nl, nlLine
					return true
				}
				continue
			}
			p.s.Next()
			continue
		case c == ' ' || c == '\t' || c == '\r':
			p.s.Pos++
			continue
		case c == '/' && p.s.PeekAt(1) == '/':
			p.s.SkipLineComment()
			continue
		case c == '/' && p.s.PeekAt(1) == '*':
			p.s.Advance(2)
			p.s.SkipBlockComment("*/")
			continue
		case c == '\'' || c == '"':
			p.s.ScanSimpleString(c)
		case c == '`':
			p.skipTemplate()
		default:
			p.s.Pos++
		}
		last = c
	}
	p.declBudget -= p.s.Pos - save
	p.s.Pos, p.s.Line = save, saveLine
	return false
}

// trackDecl follows a top-level declaration list at the token c: brackets
// change declDepth, and a ',' at depth 0 starts the next declarator, which
// it parses (reporting true: c was consumed). The list ends at a ';' at
// depth 0, an unbalanced closing bracket, a statement keyword at depth 0
// (see handleIdent), or a newline at depth 0 the statement does not
// continue across (see declContinues). A ',' inside a type argument or
// parameter list (`f<A, B, C>()`, `<T, U>(a: T) => a`) is not a
// declarator's: a '<' at depth 0 whose '>' follows (see angleEnd) makes
// the commas up to it plain ones.
func (p *tsParser) trackDecl(c byte) bool {
	switch c {
	case '<':
		src, i := p.s.Src, p.s.Pos
		if p.declDepth != 0 || i < p.declAngleEnd || (i > 0 && src[i-1] == '<') ||
			p.s.PeekAt(1) == '<' || p.s.PeekAt(1) == '=' {
			break
		}
		if p.angleNoFrom < i && i < p.angleNoTo {
			// Inside a failed lookahead's range: this '<' may still open
			// a list closing before the range ends. Rather than rescan,
			// take the commas up to its end as plain (missing a
			// declarator beats inventing one).
			p.declAngleEnd = p.angleNoTo
			break
		}
		if end := p.angleEnd(); end >= 0 {
			p.declAngleEnd = end
		}
	case '(', '[', '{':
		p.declDepth++
	case ')', ']', '}':
		p.declDepth--
		if p.declDepth < 0 {
			p.declKind = ""
		}
	case ';':
		if p.declDepth == 0 {
			p.declKind = ""
		}
	case '\n':
		if p.declDepth == 0 && p.s.Pos >= p.declContTo && p.s.Pos >= p.declAngleEnd && !p.declContinues() {
			p.declKind = ""
		}
	case ',':
		if p.declDepth == 0 && p.s.Pos >= p.declAngleEnd {
			p.s.Pos++
			p.parseDeclarator(p.s.Line, false)
			p.memberStart = false
			p.regexOK = true
			return true
		}
	}
	return false
}

// declContinues reports whether a statement continues across the newline
// under the scanner: its line ends in a binary operator, ',', '.' or '=>'
// (`var a = 1,\n  b = 2`), or the next line starts with ',' (`var a = 1\n
// , b = 2`), '.', '?', ':', '|', '&', '*', '=' or '%'. A comment ending the
// line hides its last token: the list then ends there.
func (p *tsParser) declContinues() bool {
	src, i := p.s.Src, p.s.Pos-1
	for i >= 0 && (src[i] == ' ' || src[i] == '\t' || src[i] == '\r') {
		i--
	}
	if i >= 0 {
		switch src[i] {
		case '=', ',', '?', ':', '|', '&', '*', '%', '.':
			return true
		case '+', '-': // not `x++`
			return i == 0 || src[i-1] != src[i]
		case '>':
			return i > 0 && src[i-1] == '='
		}
	}
	save, saveLine := p.s.Pos, p.s.Line
	p.skipWS()
	next, nextPos := p.s.Peek(), p.s.Pos
	p.s.Pos, p.s.Line = save, saveLine
	switch next {
	case ',', '.', '?', ':', '|', '&', '*', '=', '%':
		// The newlines before nextPos need no second look.
		p.declContTo = nextPos
		return true
	}
	return false
}

// angleEnd reports where the type argument or parameter list opening at
// the '<' under the scanner ends (just past its '>'), or -1 if it looks
// like a less-than: no matching '>' (one in '=>' closes nothing; each of
// '>>' closes one, as in `Map<A, Map<B, C>>`) before a '>=', a ';' or
// unbalanced bracket at depth 0, '&&' or '||', or a newline at depth 0
// after a line not ending in ',', '<', '|' or '&'. Strings and comments
// are skipped. A failed scan records the range it covered (angleNoFrom,
// angleNoTo; see trackDecl), so no byte is scanned twice.
func (p *tsParser) angleEnd() int {
	src, start := p.s.Src, p.s.Pos
	angles, depth := 0, 0
	last := byte(0)
	i := start
scan:
	for ; i < len(src); i++ {
		c := src[i]
		switch c {
		case '<':
			angles++
		case '>':
			if last == '=' && src[i-1] == '=' {
				break // '=>'
			}
			if i+1 < len(src) && src[i+1] == '=' {
				break scan // '>=': a comparison
			}
			if angles--; angles == 0 {
				return i + 1
			}
		case '(', '[', '{':
			depth++
		case ')', ']', '}':
			if depth--; depth < 0 {
				break scan
			}
		case ';':
			if depth == 0 {
				break scan
			}
		case '&', '|':
			if i+1 < len(src) && src[i+1] == c {
				break scan
			}
		case '\n':
			if depth == 0 && last != ',' && last != '<' && last != '|' && last != '&' {
				break scan
			}
		case '\'', '"', '`':
			for i++; i < len(src) && src[i] != c; i++ {
				if src[i] == '\n' && c != '`' {
					i-- // an unclosed string: the newline is looked at next
					break
				}
				if src[i] == '\\' {
					i++
				}
			}
		case '/':
			if i+1 < len(src) && src[i+1] == '/' {
				for i < len(src) && src[i] != '\n' {
					i++
				}
				i-- // the newline is looked at next
				continue
			}
			if i+1 < len(src) && src[i+1] == '*' {
				for i += 2; i+1 < len(src) && !(src[i] == '*' && src[i+1] == '/'); i++ {
				}
				i++
				continue
			}
		}
		if c != ' ' && c != '\t' && c != '\r' && c != '\n' {
			last = c
		}
	}
	p.angleNoFrom, p.angleNoTo = start, min(i, len(src))
	return -1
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
	p.s.Pos++ // '('
	if !p.skipToClose(')') {
		// A stray '}' closes the enclosing scope, not this signature.
		p.result.Symbols[sym].EndLine = p.s.Line
		return
	}
	// Skip the return type annotation (`: "{" | T`) until '{' or ';'.
	for !p.s.EOF() {
		c := p.s.Peek()
		switch {
		case c == '{':
			p.pendingScope = &lexkit.Scope[tsScopeKind]{Data: tsFunction, SymIdx: sym, OpenLine: startLine}
			p.memberStart = false
			p.regexOK = false
			return
		case c == ';' || c == '\n':
			p.result.Symbols[sym].EndLine = p.s.Line
			return
		case c == '/' && p.s.PeekAt(1) == '/':
			p.s.SkipLineComment()
		case c == '/' && p.s.PeekAt(1) == '*':
			p.s.Advance(2)
			p.s.SkipBlockComment("*/")
		case c == '\'' || c == '"':
			p.s.ScanSimpleString(c)
		case c == '`':
			p.skipTemplate()
		default:
			p.s.Pos++
		}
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

// skipDecorator skips a decorator from its '@': `@(expr)`, or a dotted
// name `@a.b.c` with optional type arguments and arguments on its line
// (`@a<T>(...)`), the arguments with skipToClose. It reports false if the
// arguments do not close (they reach the enclosing scope's '}' or EOF), or
// type arguments are not followed by any.
func (p *tsParser) skipDecorator() bool {
	p.s.Pos++ // '@'
	if p.s.Peek() == '(' {
		p.s.Pos++
		return p.skipToClose(')')
	}
	for {
		if p.s.EOF() || !tsIdentStart(p.s.Peek()) {
			return true
		}
		p.s.ScanIdentTable(&tsIdentStartTable, &tsIdentContTable)
		if p.s.Peek() != '.' || !tsIdentStart(p.s.PeekAt(1)) {
			break
		}
		p.s.Pos++
	}
	save, saveLine := p.s.Pos, p.s.Line
	for p.s.Peek() == ' ' || p.s.Peek() == '\t' {
		p.s.Pos++
	}
	angles := p.s.Peek() == '<'
	if angles {
		p.s.SkipAngles()
	}
	if p.s.Peek() != '(' {
		if angles {
			return false
		}
		p.s.Pos, p.s.Line = save, saveLine
		return true
	}
	p.s.Pos++
	return p.skipToClose(')')
}

// skipToBraceEnd skips an interface or enum body, or the rest of the line
// (or statement) if no body follows on it.
func (p *tsParser) skipToBraceEnd() {
	for !p.s.EOF() {
		c := p.s.Peek()
		if c == '{' {
			p.s.Pos++
			p.skipToClose('}')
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
// initializer) through the ';' or newline that ends it; an unbalanced
// closing bracket (the class's '}') ends it too and is left unconsumed.
func (p *tsParser) skipToStmtEnd() {
	if p.skipExpr(0) {
		p.memberStart = true
		p.starOK = p.s.Src[p.s.Pos-1] == ';'
	}
}

// skipExpr skips expression code. With close set (')', ']' or '}'), the
// scanner is just inside an opening bracket, and skipExpr reports whether it
// consumed the matching close. With close ',' it skips one element of a
// list (a destructuring default) and reports whether it consumed the ','
// after it. With close 0 it skips a statement and
// reports whether it consumed the ';' or newline that ends it. Either way
// it stops before any other closing bracket that closes nothing it
// scanned, and at EOF, reporting false.
//
// Strings, template literals (their ${} with skipExpr), comments, and where
// an operand may start, same-line regexes and in JSX mode elements, are
// skipped whole so their brackets don't count. Inside a JSX probe a nested
// element that fails fails the probe (false), keeping failed probes
// linear; outside one, a '<' that opens no element is an operator.
func (p *tsParser) skipExpr(close byte) bool {
	depth := 0
	operand := close != 0 // a statement starts after a member's name
	for !p.s.EOF() {
		c := p.s.Peek()
		switch {
		case close == 0 && depth == 0 && (c == ';' || c == '\n'),
			close == ',' && depth == 0 && c == ',':
			p.s.Next()
			return true
		case c == ' ' || c == '\t' || c == '\r' || c == '\n':
			p.s.Next()
		case c == '{' || c == '(' || c == '[':
			depth++
			p.s.Pos++
			operand = true
		case c == '}' || c == ')' || c == ']':
			if depth == 0 {
				if c != close {
					return false // left for the enclosing code
				}
				p.s.Pos++
				return true
			}
			depth--
			p.s.Pos++
			operand = false
		case c == '\'' || c == '"':
			p.s.ScanSimpleString(c)
			operand = false
		case c == '`':
			if !p.skipTemplate() && p.probing {
				return false
			}
			operand = false
		case c == '/' && p.s.PeekAt(1) == '/':
			p.s.SkipLineComment()
		case c == '/' && p.s.PeekAt(1) == '*':
			p.s.Advance(2)
			p.s.SkipBlockComment("*/")
		case c == '/' && operand && p.regexClosesOnLine():
			p.s.ScanSlashRegex()
			operand = false
		case c == '<' && operand && p.jsx:
			switch {
			case p.probing && tsLooksLikeJSX(p.s.Src, p.s.Pos):
				if !p.skipJSXElement() {
					return false
				}
			case !p.probing && p.skipJSX():
			default:
				p.s.Pos++ // less-than, or a type parameter list
				continue
			}
			operand = false
		case tsIdentStart(c):
			operand = tsOperandAfterWord(p.s.ScanIdentTable(&tsIdentStartTable, &tsIdentContTable))
		case lexkit.IsASCIIDigit(c):
			for !p.s.EOF() && (tsIdentCont(p.s.Peek()) || p.s.Peek() == '.') {
				p.s.Pos++
			}
			operand = false
		default:
			p.s.Pos++
			operand = true
		}
	}
	return false
}

// skipToClose is skipExpr(close) that steps over stray ')' and ']'; it
// stops before a stray '}' (which closes an enclosing scope) and reports
// whether it consumed close.
func (p *tsParser) skipToClose(close byte) bool {
	for !p.skipExpr(close) {
		if p.s.EOF() || p.s.Peek() == '}' {
			return false
		}
		p.s.Pos++
	}
	return true
}

// skipTemplate consumes a template literal from its opening '`', each ${}
// with skipExpr. It reports false if the literal does not close or, inside
// a JSX probe, an expression in it fails.
func (p *tsParser) skipTemplate() bool {
	p.s.Pos++ // '`'
	for !p.s.EOF() {
		switch c := p.s.Peek(); {
		case c == '`':
			p.s.Pos++
			return true
		case c == '\\':
			p.s.Next()
			p.s.Next()
		case c == '$' && p.s.PeekAt(1) == '{':
			p.s.Advance(2)
			if !p.skipExpr('}') && p.probing {
				return false
			}
		default:
			p.s.Next()
		}
	}
	return false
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
// may open a JSX element rather than a generic arrow or type parameter list:
// `<T,>(x) => x` and `<T extends U>(x) => x` are not JSX, nor is a bare
// `<T>` whose parameter list is followed by '=>' or ':' (`type F = <T>() =>
// void`, `{ <T>(x: T): T }`). Other bare `<b>(` are tried as elements, as
// TypeScript itself parses them in .tsx (`<b>(text)</b>`); the probe only
// accepts one closed by a matching `</b>`.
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
		return m >= len(src) || src[m] != '(' || !tsParamsThenArrow(src, m)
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

// tsParamsThenArrow reports whether the '(' at src[i] opens a parameter
// list followed by '=>' or ':'. It looks a bounded distance ahead (so each
// '<' costs O(1)); a list it cannot close there counts as not followed.
func tsParamsThenArrow(src []byte, i int) bool {
	end := min(len(src), i+512)
	depth := 0
	for ; i < end; i++ {
		switch src[i] {
		case '(':
			depth++
		case ')':
			if depth--; depth == 0 {
				k := tsSkipSpace(src, i+1)
				return k < len(src) && (src[k] == ':' || src[k] == '=' && k+1 < len(src) && src[k+1] == '>')
			}
		}
	}
	return false
}

// skipJSX consumes a JSX element starting at the '<' under the scanner, if
// one starts there and closes before EOF. Otherwise the scanner is left
// where it was and false is returned.
func (p *tsParser) skipJSX() bool {
	if p.probeBudget <= 0 || !tsLooksLikeJSX(p.s.Src, p.s.Pos) {
		return false
	}
	save, saveLine := p.s.Pos, p.s.Line
	p.probing = true
	ok := p.skipJSXElement()
	p.probing = false
	if ok {
		return true
	}
	// A failed scan may have run to EOF; charge it so a file full of
	// unclosed '<' stays linear instead of rescanning the rest each time.
	p.probeBudget -= p.s.Pos - save
	p.s.Pos, p.s.Line = save, saveLine
	return false
}

// skipJSXElement consumes an element and its children, from its opening
// '<' through its closing tag or '/>'. Child text is raw: quotes, slashes
// and braces in it mean nothing, except '{', which opens an expression.
// Each closing tag must name the innermost open element.
func (p *tsParser) skipJSXElement() bool {
	base := len(p.jsxOpen) // elements open in an enclosing element's {...}
	ok := p.skipJSXTags(base)
	p.jsxOpen = p.jsxOpen[:base]
	return ok
}

func (p *tsParser) skipJSXTags(base int) bool {
	for {
		// At the '<' of a tag.
		if !p.skipJSXTag(base) {
			return false
		}
		if len(p.jsxOpen) == base {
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

// scanJSXName consumes a tag or attribute name (`Foo.Bar`, `my-el`,
// `svg:rect`), possibly empty, and returns it.
func (p *tsParser) scanJSXName() []byte {
	start := p.s.Pos
	for !p.s.EOF() && tsJSXNameCont(p.s.Peek()) {
		p.s.Pos++
	}
	return p.s.Src[start:p.s.Pos]
}

// skipJSXTag consumes one tag at '<': an opening tag (pushed on
// p.jsxOpen), a self-closing tag, or a closing tag, which must match the
// innermost element open above base and pops it.
func (p *tsParser) skipJSXTag(base int) bool {
	p.s.Pos++ // '<'
	p.skipJSXSpace()
	if !p.s.EOF() && p.s.Peek() == '/' {
		// Closing tag: </name> or </>.
		p.s.Pos++
		p.skipJSXSpace()
		name := p.scanJSXName()
		p.skipJSXSpace()
		n := len(p.jsxOpen)
		if p.s.EOF() || p.s.Peek() != '>' || n == base || string(p.jsxOpen[n-1]) != string(name) {
			return false
		}
		p.s.Pos++
		p.jsxOpen = p.jsxOpen[:n-1]
		return true
	}
	// Opening tag: name (empty for a fragment), type arguments, attributes.
	name := p.scanJSXName()
	if len(name) > 0 {
		p.skipJSXSpace()
		if !p.s.EOF() && p.s.Peek() == '<' && !p.skipJSXTypeArgs() {
			return false
		}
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
			p.jsxOpen = append(p.jsxOpen, name)
			return true
		case c == '/' && p.s.PeekAt(1) == '>':
			p.s.Pos += 2
			return true
		case c == '{': // {...spread}
			if !p.skipJSXExpr() {
				return false
			}
		case tsIdentStart(c):
			p.scanJSXName()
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

// skipJSXTypeArgs consumes the type arguments of a generic element
// (`<Table<Row>`), from '<' through its matching '>'; the '>' of '=>'
// (`<List<(x: A) => B>`) does not count.
func (p *tsParser) skipJSXTypeArgs() bool {
	depth := 0
	for !p.s.EOF() {
		switch c := p.s.Peek(); {
		case c == '<':
			depth++
		case c == '>' && p.s.Src[p.s.Pos-1] != '=':
			if depth--; depth == 0 {
				p.s.Pos++
				return true
			}
		}
		p.s.Next()
	}
	return false
}

// skipJSXExpr consumes a JSX `{...}` expression through its matching '}'.
func (p *tsParser) skipJSXExpr() bool {
	p.s.Pos++ // '{'
	return p.skipExpr('}')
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
