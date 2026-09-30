package ondemand

import (
	"strconv"
	"strings"
)

// ParseERB is a hand-written ERB template outliner. It finds the <% … %> tags
// and reads just enough of the Ruby inside them to name a template's
// structure; the HTML around the tags is never parsed.
//
// Emits:
//   - <% content_for :name do %> … <% end %>, and the blockless
//     <% content_for :name, "…" %> → "section", named content_for:name
//   - <%= render "shared/header" %>, render partial: "row", render @items,
//     render Card::Component.new(…) → "render", named render:shared/header,
//     render:row, render:@items, render:Card::Component
//   - any other <% … do %> block → "block", named by its call:
//     @items.each, form_with, cache
//
// A block spans its opening tag through the tag holding its matching end.
// if/unless/case/while/until/for/begin tags open scopes too (so their ends
// balance) but are not emitted. A name repeated in one file gets a #2, #3 …
// suffix in file order, as in ParseYAML.
//
// Known gaps:
//   - brace blocks (<% items.each { |i| %> … <% } %>) are not tracked
//   - a %> inside a Ruby string ends the tag early
//   - modifier if/unless is recognized only by position (first word = scope)
type ERBSymbol struct {
	Type      string // "section" | "render" | "block"
	Name      string
	StartLine int
	EndLine   int
}

type erbOpen struct {
	sym  int // index into out; -1 for a control scope that isn't emitted
	line int
}

func ParseERB(src []byte) []ERBSymbol {
	s := string(src)
	var out []ERBSymbol
	var stack []erbOpen
	line := 1
	pos := 0
	for {
		i := strings.Index(s[pos:], "<%")
		if i < 0 {
			break
		}
		line += strings.Count(s[pos:pos+i], "\n")
		start := pos + i + 2
		j := strings.Index(s[start:], "%>")
		end := len(s)
		if j >= 0 {
			end = start + j
		}
		code := s[start:end]
		startLine := line
		line += strings.Count(code, "\n")
		pos = end
		if j >= 0 {
			pos = end + 2
		}
		if strings.HasPrefix(code, "%") || strings.HasPrefix(code, "#") {
			continue // <%% literal, <%# comment
		}
		code = strings.TrimLeft(code, "=-")
		code = strings.TrimSpace(strings.TrimSuffix(code, "-"))
		erbTag(code, startLine, line, &out, &stack)
	}
	for _, o := range stack { // unclosed at EOF: run to the last line
		if o.sym >= 0 {
			out[o.sym].EndLine = line
		}
	}
	seen := map[string]int{}
	for i := range out {
		seen[out[i].Name]++
		if c := seen[out[i].Name]; c > 1 {
			out[i].Name += "#" + strconv.Itoa(c)
		}
	}
	return out
}

// erbTag applies one tag's Ruby code: scope openers push, ends pop (closing
// the block they match at this tag's last line), render calls emit in place.
func erbTag(code string, startLine, endLine int, out *[]ERBSymbol, stack *[]erbOpen) {
	words := erbWords(code)
	if len(words) == 0 {
		return
	}
	emit := func(typ, name string) int {
		*out = append(*out, ERBSymbol{Type: typ, Name: name, StartLine: startLine, EndLine: endLine})
		return len(*out) - 1
	}
	loopHead := false // while/until/for: an optional `do` is part of the loop
	switch words[0].text {
	case "while", "until", "for":
		loopHead = true
		fallthrough
	case "if", "unless", "case", "begin":
		*stack = append(*stack, erbOpen{sym: -1, line: startLine})
	}
	blockDone := false
	for k, w := range words {
		switch w.text {
		case "do":
			if loopHead {
				loopHead = false
				continue
			}
			if blockDone || strings.TrimSpace(code[:w.at]) == "" {
				*stack = append(*stack, erbOpen{sym: -1, line: startLine})
				continue
			}
			blockDone = true
			typ, name := erbBlockName(code[:w.at])
			*stack = append(*stack, erbOpen{sym: emit(typ, name), line: startLine})
		case "end":
			if n := len(*stack); n > 0 {
				if o := (*stack)[n-1]; o.sym >= 0 {
					(*out)[o.sym].EndLine = endLine
				}
				*stack = (*stack)[:n-1]
			}
		case "render":
			if !blockDone && !erbHasDo(words[k+1:]) {
				emit("render", "render:"+erbRenderTarget(code[w.at+len("render"):]))
			}
		case "content_for":
			if k == 0 && !erbHasDo(words) {
				emit("section", "content_for:"+erbSymbolArg(code[w.at+len("content_for"):]))
			}
		}
	}
}

type erbWord struct {
	text string
	at   int // byte offset in the tag's code
}

// erbWords lists the bare identifiers in code, skipping string literals and
// method-call/symbol forms (x.end, :do, end?) that aren't keywords.
func erbWords(code string) []erbWord {
	var out []erbWord
	for i := 0; i < len(code); {
		c := code[i]
		switch {
		case c == '"' || c == '\'':
			q := c
			i++
			for i < len(code) && code[i] != q {
				if code[i] == '\\' {
					i++
				}
				i++
			}
			i++
		case c == '#':
			return out // Ruby comment to end of tag
		case erbIdentStart(c):
			j := i
			for j < len(code) && erbIdent(code[j]) {
				j++
			}
			if j < len(code) && (code[j] == '?' || code[j] == '!' || code[j] == ':') {
				j++ // predicate/bang method, or a keyword-argument label
				i = j
				continue
			}
			if i == 0 || (code[i-1] != '.' && code[i-1] != ':' && code[i-1] != '@' && code[i-1] != '$') {
				out = append(out, erbWord{text: code[i:j], at: i})
			}
			i = j
		default:
			i++
		}
	}
	return out
}

func erbHasDo(words []erbWord) bool {
	for _, w := range words {
		if w.text == "do" {
			return true
		}
	}
	return false
}

func erbIdentStart(c byte) bool {
	return c == '_' || (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z')
}

func erbIdent(c byte) bool {
	return erbIdentStart(c) || (c >= '0' && c <= '9')
}

// erbBlockName names a do-block by the call that opens it.
func erbBlockName(head string) (typ, name string) {
	head = strings.TrimSpace(head)
	call := head
	if i := strings.IndexAny(call, " \t\n(|{"); i >= 0 {
		call = call[:i]
	}
	args := strings.TrimSpace(head[len(call):])
	switch call {
	case "content_for":
		return "section", "content_for:" + erbSymbolArg(args)
	case "render":
		return "render", "render:" + erbRenderTarget(args)
	}
	if call == "" {
		call = "block"
	}
	return "block", call
}

// erbRenderTarget extracts what a render call renders from its arguments: the
// partial/template/layout string, else the first argument's expression.
func erbRenderTarget(args string) string {
	args = strings.TrimLeft(args, " \t\n(")
	for _, k := range []string{"partial:", "template:", "layout:", "collection:", ":partial =>", ":template =>", ":layout =>"} {
		if i := strings.Index(args, k); i >= 0 && (i == 0 || args[i-1] == ' ' || args[i-1] == '(' || args[i-1] == ',') {
			if s := erbFirstString(strings.TrimSpace(args[i+len(k):])); s != "" {
				return s
			}
		}
	}
	if s := erbFirstString(args); s != "" {
		return s
	}
	end := strings.IndexAny(args, " \t\n(),{")
	if end < 0 {
		end = len(args)
	}
	expr := strings.TrimSuffix(args[:end], ".new")
	if expr == "" {
		return "?"
	}
	return expr
}

// erbFirstString returns the contents of s's leading string literal, or "".
func erbFirstString(s string) string {
	if s == "" || (s[0] != '"' && s[0] != '\'') {
		return ""
	}
	if j := strings.IndexByte(s[1:], s[0]); j >= 0 {
		return s[1 : 1+j]
	}
	return ""
}

// erbSymbolArg reads content_for's first argument: :name, "name" or 'name'.
func erbSymbolArg(args string) string {
	args = strings.TrimLeft(args, " \t\n(")
	if s := erbFirstString(args); s != "" {
		return s
	}
	args = strings.TrimPrefix(args, ":")
	end := 0
	for end < len(args) && (erbIdent(args[end]) || args[end] == '?' || args[end] == '!') {
		end++
	}
	if end == 0 {
		return "?"
	}
	return args[:end]
}
