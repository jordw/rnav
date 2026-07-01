package ondemand

import (
	"strings"

	"github.com/jordw/rnav/internal/lexkit"
)

// This file gives the outline/signature layer the same string/comment awareness
// the parsers already have. `braceSignature` and `collapseBlocks` used to find
// braces with raw strings.Index / per-rune counting, which miscounts a `{` or
// `}` inside a string, char literal, or comment — truncating a signature at a
// brace in a default value ("func f(x = \"{\")") or collapsing the wrong block
// range. Routing brace-finding through a lexkit scan fixes that class of bug.

// cFamilyStrings is a lexkit StringScanner covering the string/comment grammar
// shared by every brace-delimited language rnav supports (Go, JS/TS, Rust, Java,
// C/C++, C#, PHP, Zig, Scala…): "…" and '…' literals, `…` raw/template strings,
// and // line + /* */ block comments. It lets SkipBalanced and the brace scans
// below ignore braces that live inside those tokens. Exotic forms (Rust r#"…"#,
// C++ R"(…)") aren't special-cased — they degrade to treating the delimiter
// literally, never worse than the naive string.Index this replaces.
func cFamilyStrings(s *lexkit.Scanner) bool {
	switch s.Peek() {
	case '"':
		s.ScanSimpleString('"')
		return true
	case '\'':
		s.ScanSimpleString('\'')
		return true
	case '`':
		s.Next()
		for !s.EOF() && s.Peek() != '`' {
			s.Next()
		}
		if !s.EOF() {
			s.Next()
		}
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

// firstTopLevelBrace returns the byte index of the first '{' in body that is not
// inside a string, char literal, or comment — or -1 if there is none. This is
// the string-aware replacement for strings.Index(body, "{").
func firstTopLevelBrace(body string) int {
	s := lexkit.New([]byte(body))
	for !s.EOF() {
		if cFamilyStrings(&s) {
			continue
		}
		if s.Peek() == '{' {
			return s.Pos
		}
		s.Next()
	}
	return -1
}

// cfKeywords are the control-flow block openers collapseBlocks folds away.
var cfKeywords = []string{
	"if ", "if(", "for ", "for(", "while ", "while(", "switch ", "switch(",
	"try ", "try{", "catch ", "catch(", "else ", "else{", "select ", "select{",
	"match ", "match{",
}

// isControlFlow reports whether a trimmed line opens a control-flow block.
func isControlFlow(trimmed string) bool {
	for _, kw := range cfKeywords {
		if strings.HasPrefix(trimmed, kw) {
			return true
		}
	}
	return false
}

// matchingCloseLine returns the index (into lines) of the line holding the '}'
// that closes the first top-level '{' at or after line start, scanning with
// string/comment awareness so braces inside strings and comments don't miscount.
// Returns -1 if the brace is never closed, or start itself when the block opens
// and closes on one line (nothing to collapse).
func matchingCloseLine(lines []string, start int) int {
	body := strings.Join(lines[start:], "\n")
	s := lexkit.New([]byte(body))
	for !s.EOF() {
		if cFamilyStrings(&s) {
			continue
		}
		if s.Peek() == '{' {
			break
		}
		s.Next()
	}
	if s.EOF() {
		return -1
	}
	openPos := s.Pos
	s.SkipBalanced('{', '}', cFamilyStrings) // leaves Pos just past the matching '}'
	if s.Pos <= openPos+1 {
		return -1 // unterminated
	}
	return start + strings.Count(body[:s.Pos-1], "\n")
}
