package ondemand

import (
	"path/filepath"
	"regexp"
	"strings"

	"github.com/jordw/rnav/internal/langspec"
)

// ImportEntry represents one import statement found in a source file.
type ImportEntry struct {
	Raw string // the raw import string as written (e.g., "sched.h", "torch.autograd")
}

// SupportsImports reports whether ParseImports can extract imports from
// files of the given extension. Delegates to the langspec registry —
// the single source of truth for which languages have an import parser.
func SupportsImports(ext string) bool {
	c := langspec.ByExt(ext)
	return c != nil && c.ParseImports
}

// importParsers dispatches by extension to a hand-written parser +
// adapter that yields []ImportEntry. Map form (rather than a switch)
// so drift tests can introspect the registered key set.
var importParsers = map[string]func(src []byte) []ImportEntry{
	".rb":    func(s []byte) []ImportEntry { return importEntriesFrom(ParseRuby(s).Imports, func(i RubyImport) string { return i.Path }) },
	".js":    func(s []byte) []ImportEntry { return importEntriesFrom(ParseTS(s).Imports, func(i TSImport) string { return i.Path }) },
	".jsx":   func(s []byte) []ImportEntry { return importEntriesFrom(ParseTS(s).Imports, func(i TSImport) string { return i.Path }) },
	".mjs":   func(s []byte) []ImportEntry { return importEntriesFrom(ParseTS(s).Imports, func(i TSImport) string { return i.Path }) },
	".cjs":   func(s []byte) []ImportEntry { return importEntriesFrom(ParseTS(s).Imports, func(i TSImport) string { return i.Path }) },
	".ts":    func(s []byte) []ImportEntry { return importEntriesFrom(ParseTS(s).Imports, func(i TSImport) string { return i.Path }) },
	".tsx":   func(s []byte) []ImportEntry { return importEntriesFrom(ParseTS(s).Imports, func(i TSImport) string { return i.Path }) },
	".mts":   func(s []byte) []ImportEntry { return importEntriesFrom(ParseTS(s).Imports, func(i TSImport) string { return i.Path }) },
	".cts":   func(s []byte) []ImportEntry { return importEntriesFrom(ParseTS(s).Imports, func(i TSImport) string { return i.Path }) },
	".go":    func(s []byte) []ImportEntry { return importEntriesFrom(ParseGo(s).Imports, func(i GoImport) string { return i.Path }) },
	".py":    func(s []byte) []ImportEntry { return importEntriesFrom(ParsePython(s).Imports, func(i PyImport) string { return i.Path }) },
	".pyi":   func(s []byte) []ImportEntry { return importEntriesFrom(ParsePython(s).Imports, func(i PyImport) string { return i.Path }) },
	".rs":    func(s []byte) []ImportEntry { return importEntriesFrom(ParseRust(s).Imports, func(i RustImport) string { return i.Path }) },
	".java":  func(s []byte) []ImportEntry { return importEntriesFrom(ParseJava(s).Imports, func(i JavaImport) string { return i.Path }) },
	".cs":    func(s []byte) []ImportEntry { return importEntriesFrom(ParseCSharp(s).Imports, func(i CSharpImport) string { return i.Path }) },
	".c":     func(s []byte) []ImportEntry { return importEntriesFrom(ParseCpp(s).Imports, func(i CppImport) string { return i.Path }) },
	".h":     func(s []byte) []ImportEntry { return importEntriesFrom(ParseCpp(s).Imports, func(i CppImport) string { return i.Path }) },
	".cc":    func(s []byte) []ImportEntry { return importEntriesFrom(ParseCpp(s).Imports, func(i CppImport) string { return i.Path }) },
	".cpp":   func(s []byte) []ImportEntry { return importEntriesFrom(ParseCpp(s).Imports, func(i CppImport) string { return i.Path }) },
	".cxx":   func(s []byte) []ImportEntry { return importEntriesFrom(ParseCpp(s).Imports, func(i CppImport) string { return i.Path }) },
	".hpp":   func(s []byte) []ImportEntry { return importEntriesFrom(ParseCpp(s).Imports, func(i CppImport) string { return i.Path }) },
	".hxx":   func(s []byte) []ImportEntry { return importEntriesFrom(ParseCpp(s).Imports, func(i CppImport) string { return i.Path }) },
	".hh":    func(s []byte) []ImportEntry { return importEntriesFrom(ParseCpp(s).Imports, func(i CppImport) string { return i.Path }) },
	".kt":    func(s []byte) []ImportEntry { return importEntriesFrom(ParseKotlin(s).Imports, func(i KotlinImport) string { return i.Path }) },
	".kts":   func(s []byte) []ImportEntry { return importEntriesFrom(ParseKotlin(s).Imports, func(i KotlinImport) string { return i.Path }) },
	".swift": func(s []byte) []ImportEntry { return importEntriesFrom(ParseSwift(s).Imports, func(i SwiftImport) string { return i.Path }) },
	".scala": func(s []byte) []ImportEntry { return importEntriesFrom(ParseScala(s).Imports, func(i ScalaImport) string { return i.Path }) },
	".sc":    func(s []byte) []ImportEntry { return importEntriesFrom(ParseScala(s).Imports, func(i ScalaImport) string { return i.Path }) },
	".php":   func(s []byte) []ImportEntry { return importEntriesFrom(ParsePHP(s).Imports, func(i PhpImport) string { return i.Path }) },
	".lua":   func(s []byte) []ImportEntry { return importEntriesFrom(ParseLua(s).Imports, func(i LuaImport) string { return i.Path }) },
	".zig":   func(s []byte) []ImportEntry { return importEntriesFrom(ParseZig(s).Imports, func(i ZigImport) string { return i.Path }) },
}

// ParseImports extracts imports using the hand-written parser for any
// language that has one, falling back to the regex-based ExtractImports
// for the rest. This is the canonical entry point for import-graph
// construction — adding a language means adding one entry to
// importParsers, with no separate gate to keep in sync.
func ParseImports(path string, src []byte) []ImportEntry {
	ext := strings.ToLower(filepath.Ext(path))
	if fn := importParsers[ext]; fn != nil {
		return fn(src)
	}
	return ExtractImports(src, ext)
}

// importEntriesFrom converts any per-language Imports slice into a
// flat []ImportEntry. The closure is the only per-language piece —
// every parsed Import struct has the raw path on a different field
// name, so a generic getter keeps the dispatch above to one line per
// language.
func importEntriesFrom[T any](in []T, getPath func(T) string) []ImportEntry {
	out := make([]ImportEntry, 0, len(in))
	seen := make(map[string]bool, len(in))
	for _, x := range in {
		p := getPath(x)
		if p == "" || seen[p] {
			continue
		}
		seen[p] = true
		out = append(out, ImportEntry{Raw: p})
	}
	return out
}

// Language-specific import patterns. Each returns the imported path/module.
var importPatterns = map[string][]*regexp.Regexp{
	// C/C++: #include "foo.h" or #include <foo.h>
	".c":   {regexp.MustCompile(`#include\s*["<]([^">]+)[">]`)},
	".h":   {regexp.MustCompile(`#include\s*["<]([^">]+)[">]`)},
	".cc":  {regexp.MustCompile(`#include\s*["<]([^">]+)[">]`)},
	".cpp": {regexp.MustCompile(`#include\s*["<]([^">]+)[">]`)},
	".hpp": {regexp.MustCompile(`#include\s*["<]([^">]+)[">]`)},

	// Go: handled by extractGoImports (supports import blocks)
	".go": nil,

	// Python: from X import Y, import X
	".py": {
		regexp.MustCompile(`from\s+([\w.]+)\s+import`),
		regexp.MustCompile(`(?m)^import\s+([\w.]+)`),
	},

	// JavaScript/TypeScript: import ... from 'path', require('path')
	".js":  {regexp.MustCompile(`(?:from|require\s*\()\s*['"]([^'"]+)['"]`)},
	".ts":  {regexp.MustCompile(`(?:from|require\s*\()\s*['"]([^'"]+)['"]`)},
	".tsx": {regexp.MustCompile(`(?:from|require\s*\()\s*['"]([^'"]+)['"]`)},
	".jsx": {regexp.MustCompile(`(?:from|require\s*\()\s*['"]([^'"]+)['"]`)},

	// Rust: use path::to::module
	".rs": {regexp.MustCompile(`use\s+([\w:]+)`)},

	// Ruby: require 'path' and require_relative 'path'
	".rb": {
		regexp.MustCompile(`require\s+['"]([^'"]+)['"]`),
		regexp.MustCompile(`require_relative\s+['"]([^'"]+)['"]`),
	},

	// Java: import package.Class and import static package.Class.method
	".java": {regexp.MustCompile(`import\s+(?:static\s+)?([\w.]+)`)},
}

// ExtractImports extracts import/include statements from source code.
// Returns raw import strings (not resolved to file paths).
func ExtractImports(src []byte, ext string) []ImportEntry {
	ext = strings.ToLower(ext)

	// Language-specific extractors for languages with block syntax
	switch ext {
	case ".go":
		return extractGoImports(src)
	case ".rs":
		return extractRustImports(src)
	}

	patterns, ok := importPatterns[ext]
	if !ok || patterns == nil {
		return nil
	}

	// Only scan the first 200 lines (imports are at the top)
	chunk := scanHead(src, 200)

	var imports []ImportEntry
	seen := map[string]bool{}
	for _, re := range patterns {
		for _, match := range re.FindAllSubmatch(chunk, -1) {
			if len(match) < 2 {
				continue
			}
			raw := string(match[1])
			if raw == "" || seen[raw] {
				continue
			}
			seen[raw] = true
			imports = append(imports, ImportEntry{Raw: raw})
		}
	}
	return imports
}

// scanHead returns the first N lines of src.
func scanHead(src []byte, lines int) []byte {
	newlines := 0
	for i, b := range src {
		if b == '\n' {
			newlines++
			if newlines >= lines {
				return src[:i]
			}
		}
	}
	return src
}

// extractGoImports handles both single-line and block imports:
//
//	import "fmt"
//	import (
//	    "os"
//	    foo "github.com/foo/bar"
//	)
func extractGoImports(src []byte) []ImportEntry {
	chunk := scanHead(src, 200)
	var imports []ImportEntry
	seen := map[string]bool{}

	// Match quoted strings inside import statements/blocks
	re := regexp.MustCompile(`"([^"]+)"`)
	lines := strings.Split(string(chunk), "\n")
	inBlock := false

	for _, line := range lines {
		trimmed := strings.TrimSpace(line)
		if strings.HasPrefix(trimmed, "import (") {
			inBlock = true
			continue
		}
		if inBlock && trimmed == ")" {
			inBlock = false
			continue
		}
		if inBlock || strings.HasPrefix(trimmed, "import ") {
			// Extract quoted path from this line
			if m := re.FindStringSubmatch(trimmed); len(m) >= 2 {
				raw := m[1]
				if raw != "" && !seen[raw] {
					seen[raw] = true
					imports = append(imports, ImportEntry{Raw: raw})
				}
			}
		}
	}
	return imports
}

// extractRustImports handles use statements and mod declarations:
//
//	use std::collections::HashMap;
//	use tokio::runtime::{self, Runtime};
//	mod config;
func extractRustImports(src []byte) []ImportEntry {
	chunk := scanHead(src, 200)
	var imports []ImportEntry
	seen := map[string]bool{}

	useRe := regexp.MustCompile(`(?m)^use\s+([\w:]+)`)
	modRe := regexp.MustCompile(`(?m)^mod\s+(\w+)\s*;`)

	for _, re := range []*regexp.Regexp{useRe, modRe} {
		for _, match := range re.FindAllSubmatch(chunk, -1) {
			if len(match) < 2 {
				continue
			}
			raw := string(match[1])
			if raw != "" && !seen[raw] {
				seen[raw] = true
				imports = append(imports, ImportEntry{Raw: raw})
			}
		}
	}
	return imports
}
