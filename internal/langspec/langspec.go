// Package langspec is the single source of truth for which languages rnav
// supports: each language's canonical ID, display name and extensions, and
// whether it has a symbol parser.
//
// The Registry is declarative metadata only — no function references — so it
// is a leaf package with no dependencies on the rest of rnav. Drift tests in
// the packages that own a per-language table (ondemand's langs_drift_test.go)
// assert that the table's keys match the registry, so a language added in one
// place and not the other fails at test time instead of shipping silently.
package langspec

import (
	"path/filepath"
	"strings"
)

// Capability records what rnav knows about a single language.
type Capability struct {
	// ID is the canonical language identifier used by the symbol index
	// (LangID), scope builders, and any logs/output. Stable; do not
	// rename without updating ondemand.LangID and codeindex expectations.
	ID string

	// DisplayName is the human-friendly form for messages.
	DisplayName string

	// Extensions is the canonical set of file extensions for this
	// language, lowercased and dot-prefixed (e.g. ".go", ".tsx"). One
	// language can own many extensions; one extension belongs to at
	// most one language entry.
	Extensions []string

	// ParseSymbols: ondemand.Parse(path, src) returns []SymbolInfo for
	// these extensions (i.e. there is a hand-written parse_<lang>.go).
	ParseSymbols bool

	// EvalTier classifies how thoroughly the language is exercised by
	// scripts/eval — "primary" (compiler-oracle fixtures + corpus
	// dogfood), "verified" (fixtures only), "experimental" (no eval
	// harness coverage).
	EvalTier string

	// KnownLimitations lists acknowledged gaps that are not blocking
	// (the language is shipped despite them). Informational only.
	KnownLimitations []string
}

// Registry is the canonical list. Order is stable; new entries append.
var Registry = []Capability{
	{
		ID:           "go",
		DisplayName:  "Go",
		Extensions:   []string{".go"},
		ParseSymbols: true,
		EvalTier:     "primary",
	},
	{
		// JavaScript and TypeScript share parser (ParseTS/ParseTSX) and all
		// downstream feature wiring, but LangID distinguishes them so
		// downstream consumers can tell which extension was indexed.
		// Keep them as separate registry entries to match.
		ID:           "javascript",
		DisplayName:  "JavaScript",
		Extensions:   []string{".js", ".jsx", ".mjs", ".cjs"},
		ParseSymbols: true,
		EvalTier:     "primary",
	},
	{
		ID:           "typescript",
		DisplayName:  "TypeScript",
		Extensions:   []string{".ts", ".tsx", ".mts", ".cts"},
		ParseSymbols: true,
		EvalTier:     "primary",
	},
	{
		ID:           "python",
		DisplayName:  "Python",
		Extensions:   []string{".py", ".pyi"},
		ParseSymbols: true,
		EvalTier:     "primary",
	},
	{
		ID:           "java",
		DisplayName:  "Java",
		Extensions:   []string{".java"},
		ParseSymbols: true,
		EvalTier:     "primary",
	},
	{
		ID:           "rust",
		DisplayName:  "Rust",
		Extensions:   []string{".rs"},
		ParseSymbols: true,
		EvalTier:     "primary",
	},
	{
		ID:           "ruby",
		DisplayName:  "Ruby",
		Extensions:   []string{".rb"},
		ParseSymbols: true,
		EvalTier:     "verified",
		KnownLimitations: []string{
			"dynamic dispatch / send-style metaprogramming not modeled",
		},
	},
	{
		ID:           "c",
		DisplayName:  "C",
		Extensions:   []string{".c", ".h"},
		ParseSymbols: true,
		EvalTier:     "verified",
	},
	{
		ID:           "cpp",
		DisplayName:  "C++",
		Extensions:   []string{".cpp", ".cc", ".cxx", ".hpp", ".hxx", ".hh"},
		ParseSymbols: true,
		EvalTier:     "verified",
		KnownLimitations: []string{
			"multiple inheritance ambiguity not disambiguated",
			"template fields not modeled",
			".c++ / .h++ extensions intentionally excluded",
		},
	},
	{
		ID:           "csharp",
		DisplayName:  "C#",
		Extensions:   []string{".cs"},
		ParseSymbols: true,
		EvalTier:     "verified",
	},
	{
		ID:           "kotlin",
		DisplayName:  "Kotlin",
		Extensions:   []string{".kt", ".kts"},
		ParseSymbols: true,
		EvalTier:     "verified",
		KnownLimitations: []string{
			"extension function call sites not always tracked",
		},
	},
	{
		ID:           "swift",
		DisplayName:  "Swift",
		Extensions:   []string{".swift"},
		ParseSymbols: true,
		EvalTier:     "verified",
	},
	{
		ID:           "php",
		DisplayName:  "PHP",
		Extensions:   []string{".php"},
		ParseSymbols: true,
		EvalTier:     "verified",
		KnownLimitations: []string{
			".phtml templates intentionally excluded — not pure PHP",
		},
	},
	{
		ID:           "lua",
		DisplayName:  "Lua",
		Extensions:   []string{".lua"},
		ParseSymbols: true,
		EvalTier:     "verified",
	},
	{
		ID:           "zig",
		DisplayName:  "Zig",
		Extensions:   []string{".zig"},
		ParseSymbols: true,
		EvalTier:     "verified",
		KnownLimitations: []string{
			"@import graph walked one hop only — multi-hop indirect importers not rewritten",
		},
	},
	{
		// Scala has symbol + import parsers but no scope graph or
		// cross-file rename. Keep the entry honest: parser-only.
		ID:           "scala",
		DisplayName:  "Scala",
		Extensions:   []string{".scala", ".sc"},
		ParseSymbols: true,
		EvalTier:     "experimental",
		KnownLimitations: []string{
			"scope graph not implemented — same-file and cross-file rename unsupported",
		},
	},
	{
		// YAML and ERB get structural outlines only — dotted key paths and
		// template blocks, addressable within their file (`focus deploy.yml:
		// jobs.deploy`). The names are synthesized, so ondemand keeps them out
		// of repo-wide walks and the symbol index (langConfig.fileScoped).
		ID:           "yaml",
		DisplayName:  "YAML",
		Extensions:   []string{".yml", ".yaml"},
		ParseSymbols: true,
		EvalTier:     "experimental",
		KnownLimitations: []string{
			"outline only: keys to depth 3 plus name:-labelled sequence items; file-scoped addresses, not indexed repo-wide",
		},
	},
	{
		ID:           "erb",
		DisplayName:  "ERB",
		Extensions:   []string{".erb"},
		ParseSymbols: true,
		EvalTier:     "experimental",
		KnownLimitations: []string{
			"outline only: content_for, render and do…end blocks; file-scoped addresses, not indexed repo-wide",
		},
	},
}

// ByExt returns the capability that owns the given file extension,
// or nil if the extension is not registered. Extensions are matched
// case-insensitively after lowercasing.
func ByExt(ext string) *Capability {
	ext = strings.ToLower(ext)
	for i := range Registry {
		for _, e := range Registry[i].Extensions {
			if e == ext {
				return &Registry[i]
			}
		}
	}
	return nil
}

// ByPath returns the capability for path's extension, or nil. Convenience
// wrapper around ByExt(filepath.Ext(path)).
func ByPath(path string) *Capability {
	return ByExt(filepath.Ext(path))
}

// ExtensionsWith returns every extension whose owning capability
// satisfies pred, in registry order. Empty slice if no language matches.
// Drift tests use this to derive the expected key-set of a dispatch table:
//
//	want := langspec.ExtensionsWith(func(c *langspec.Capability) bool { return c.ParseSymbols })
func ExtensionsWith(pred func(*Capability) bool) []string {
	var out []string
	for i := range Registry {
		if pred(&Registry[i]) {
			out = append(out, Registry[i].Extensions...)
		}
	}
	return out
}

// NoSymbolsReason explains why path gets no symbol outline when its language
// is registered but has no symbol parser, for an error message. It returns ""
// for an unregistered extension (the caller keeps its own message) and for a
// language that does parse symbols.
func NoSymbolsReason(path string) string {
	c := ByPath(path)
	if c == nil || c.ParseSymbols {
		return ""
	}
	return c.DisplayName + " has no symbol parser"
}
