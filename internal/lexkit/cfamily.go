package lexkit

// CFamilyStrings is a StringScanner covering the string/comment grammar shared
// by every brace-delimited language rnav supports (Go, JS/TS, Rust, Java,
// C/C++, C#, PHP, Zig, Scala…): "…" and '…' literals, `…` raw/template
// strings, and // line + /* */ block comments. It lets SkipBalanced and other
// delimiter scans ignore brackets that live inside those tokens. Exotic forms
// (Rust r#"…"#, C++ R"(…)") aren't special-cased — they degrade to treating
// the delimiter literally, never worse than a naive byte scan.
func CFamilyStrings(s *Scanner) bool {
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
