// Package langspec is the single source of truth for which languages
// rnav supports and which capabilities are wired up for each.
//
// Across the codebase, language support has grown into ~7 parallel
// dispatch tables — symbol parsing (ondemand.Parse), import parsing
// (ondemand.ParseImports), scope (scopestore.Parse), cross-file rename
// (dispatch.crossFileRenamers), refs-to (dispatch.crossRefsRegistry),
// scope-aware rename gate (dispatch.scopeSupported), and the eval
// harness corpus. They drift: a parser is added but its language is
// missing from imports, or a renamer claims an extension that has no
// parser, etc.
//
// This package centralizes the matrix. The Registry is declarative
// metadata only — no function references — so it can be a leaf
// package with no dependencies on the rest of rnav. Drift tests live
// in the packages that own each dispatch table (langs_drift_test.go,
// scope_drift_test.go, cross_file_drift_test.go) and assert that the
// table's keys match the registry's claim for the corresponding
// capability.
//
// When a defect is found, the fix is to either (a) update the
// registry to reflect reality, or (b) update the dispatch table to
// match the registry — whichever is correct. Either way, the gap
// becomes visible at test time instead of silently shipping.
package langspec

import (
	"path/filepath"
	"strings"
)

// Capability records what rnav can do for a single language. Each
// boolean corresponds to one dispatch table elsewhere in the codebase
// (see the package doc). A true value means "for every extension in
// Extensions, this capability is wired up and tested." A false value
// is a deliberate gap — language partly supported, with the missing
// piece tracked here rather than as silent map drift.
type Capability struct {
	// ID is the canonical language identifier used by the symbol index
	// (LangID), scope builders, and any logs/output. Stable; do not
	// rename without updating ondemand.LangID and codeindex expectations.
	ID string

	// DisplayName is the human-friendly form for capability reports.
	DisplayName string

	// Extensions is the canonical set of file extensions for this
	// language, lowercased and dot-prefixed (e.g. ".go", ".tsx"). One
	// language can own many extensions; one extension belongs to at
	// most one language entry.
	Extensions []string

	// ParseSymbols: ondemand.Parse(path, src) returns []SymbolInfo for
	// these extensions (i.e. there is a hand-written parse_<lang>.go).
	ParseSymbols bool

	// ParseImports: ondemand.ParseImports(path, src) returns import
	// entries (i.e. the parser populates an Imports field).
	ParseImports bool

	// Scope: codeindex/scopestore.Parse returns a *scope.Result, and
	// internal/scope/<id> has a builder feeding the scope graph.
	Scope bool

	// SameFileRename: rnav rename works inside a single file. Almost
	// always implied by Scope, but kept explicit so a language can
	// land cross-file work in stages.
	SameFileRename bool

	// CrossFileRename: dispatch.crossFileRenamers has an entry. Means
	// rnav rename --cross-file walks references in other files.
	CrossFileRename bool

	// RefsTo: dispatch.crossRefsRegistry has an entry. Means
	// rnav refs-to walks beyond the symbol's defining file.
	RefsTo bool

	// EvalTier classifies how thoroughly the language is exercised by
	// scripts/eval — "primary" (compiler-oracle fixtures + corpus
	// dogfood), "verified" (fixtures only), "experimental" (no eval
	// harness coverage).
	EvalTier string

	// KnownLimitations lists publicly-acknowledged gaps that are not
	// blocking (i.e. the language is shipped despite them). Drift
	// tests don't fire on these — they're informational, surfaced by
	// the capability report.
	KnownLimitations []string
}

// Registry is the canonical list. Order is stable for deterministic
// output in capability reports; new entries append.
var Registry = []Capability{
	{
		ID:              "go",
		DisplayName:     "Go",
		Extensions:      []string{".go"},
		ParseSymbols:    true,
		ParseImports:    true,
		Scope:           true,
		SameFileRename:  true,
		CrossFileRename: true,
		RefsTo:          true,
		EvalTier:        "primary",
	},
	{
		// JavaScript and TypeScript share parser (ParseTS/ParseTSX) and all
		// downstream feature wiring, but LangID distinguishes them so
		// downstream consumers can tell which extension was indexed.
		// Keep them as separate registry entries to match.
		ID:              "javascript",
		DisplayName:     "JavaScript",
		Extensions:      []string{".js", ".jsx", ".mjs", ".cjs"},
		ParseSymbols:    true,
		ParseImports:    true,
		Scope:           true,
		SameFileRename:  true,
		CrossFileRename: true,
		RefsTo:          true,
		EvalTier:        "primary",
	},
	{
		ID:              "typescript",
		DisplayName:     "TypeScript",
		Extensions:      []string{".ts", ".tsx", ".mts", ".cts"},
		ParseSymbols:    true,
		ParseImports:    true,
		Scope:           true,
		SameFileRename:  true,
		CrossFileRename: true,
		RefsTo:          true,
		EvalTier:        "primary",
	},
	{
		ID:              "python",
		DisplayName:     "Python",
		Extensions:      []string{".py", ".pyi"},
		ParseSymbols:    true,
		ParseImports:    true,
		Scope:           true,
		SameFileRename:  true,
		CrossFileRename: true,
		RefsTo:          true,
		EvalTier:        "primary",
	},
	{
		ID:              "java",
		DisplayName:     "Java",
		Extensions:      []string{".java"},
		ParseSymbols:    true,
		ParseImports:    true,
		Scope:           true,
		SameFileRename:  true,
		CrossFileRename: true,
		RefsTo:          true,
		EvalTier:        "primary",
	},
	{
		ID:              "rust",
		DisplayName:     "Rust",
		Extensions:      []string{".rs"},
		ParseSymbols:    true,
		ParseImports:    true,
		Scope:           true,
		SameFileRename:  true,
		CrossFileRename: true,
		RefsTo:          true,
		EvalTier:        "primary",
	},
	{
		ID:              "ruby",
		DisplayName:     "Ruby",
		Extensions:      []string{".rb"},
		ParseSymbols:    true,
		ParseImports:    true,
		Scope:           true,
		SameFileRename:  true,
		CrossFileRename: true,
		RefsTo:          true,
		EvalTier:        "verified",
		KnownLimitations: []string{
			"dynamic dispatch / send-style metaprogramming not modeled",
		},
	},
	{
		ID:              "c",
		DisplayName:     "C",
		Extensions:      []string{".c", ".h"},
		ParseSymbols:    true,
		ParseImports:    true,
		Scope:           true,
		SameFileRename:  true,
		CrossFileRename: true,
		RefsTo:          true,
		EvalTier:        "verified",
	},
	{
		ID:              "cpp",
		DisplayName:     "C++",
		Extensions:      []string{".cpp", ".cc", ".cxx", ".hpp", ".hxx", ".hh"},
		ParseSymbols:    true,
		ParseImports:    true,
		Scope:           true,
		SameFileRename:  true,
		CrossFileRename: true,
		RefsTo:          true,
		EvalTier:        "verified",
		KnownLimitations: []string{
			"multiple inheritance ambiguity not disambiguated",
			"template fields not modeled",
			".c++ / .h++ extensions intentionally excluded",
		},
	},
	{
		ID:              "csharp",
		DisplayName:     "C#",
		Extensions:      []string{".cs"},
		ParseSymbols:    true,
		ParseImports:    true,
		Scope:           true,
		SameFileRename:  true,
		CrossFileRename: true,
		RefsTo:          true,
		EvalTier:        "verified",
	},
	{
		ID:              "kotlin",
		DisplayName:     "Kotlin",
		Extensions:      []string{".kt", ".kts"},
		ParseSymbols:    true,
		ParseImports:    true,
		Scope:           true,
		SameFileRename:  true,
		CrossFileRename: true,
		RefsTo:          true,
		EvalTier:        "verified",
		KnownLimitations: []string{
			"extension function call sites not always tracked",
		},
	},
	{
		ID:              "swift",
		DisplayName:     "Swift",
		Extensions:      []string{".swift"},
		ParseSymbols:    true,
		ParseImports:    true,
		Scope:           true,
		SameFileRename:  true,
		CrossFileRename: true,
		RefsTo:          true,
		EvalTier:        "verified",
	},
	{
		ID:              "php",
		DisplayName:     "PHP",
		Extensions:      []string{".php"},
		ParseSymbols:    true,
		ParseImports:    true,
		Scope:           true,
		SameFileRename:  true,
		CrossFileRename: true,
		RefsTo:          true,
		EvalTier:        "verified",
		KnownLimitations: []string{
			".phtml templates intentionally excluded — not pure PHP",
		},
	},
	{
		ID:              "lua",
		DisplayName:     "Lua",
		Extensions:      []string{".lua"},
		ParseSymbols:    true,
		ParseImports:    true,
		Scope:           true,
		SameFileRename:  true,
		CrossFileRename: true,
		RefsTo:          true,
		EvalTier:        "verified",
	},
	{
		ID:              "zig",
		DisplayName:     "Zig",
		Extensions:      []string{".zig"},
		ParseSymbols:    true,
		ParseImports:    true,
		Scope:           true,
		SameFileRename:  true,
		CrossFileRename: true,
		RefsTo:          true,
		EvalTier:        "verified",
		KnownLimitations: []string{
			"@import graph walked one hop only — multi-hop indirect importers not rewritten",
		},
	},
	{
		// Scala has symbol + import parsers but no scope graph or
		// cross-file rename. Keep the entry honest: parser-only.
		ID:              "scala",
		DisplayName:     "Scala",
		Extensions:      []string{".scala", ".sc"},
		ParseSymbols:    true,
		ParseImports:    true,
		Scope:           false,
		SameFileRename:  false,
		CrossFileRename: false,
		RefsTo:          false,
		EvalTier:        "experimental",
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

// ByID returns the capability entry for the given canonical ID, or
// nil if no such language exists. ID is case-sensitive.
func ByID(id string) *Capability {
	for i := range Registry {
		if Registry[i].ID == id {
			return &Registry[i]
		}
	}
	return nil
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

// IDs returns every canonical language ID in registry order. Useful
// for capability reports and stable iteration.
func IDs() []string {
	out := make([]string, 0, len(Registry))
	for i := range Registry {
		out = append(out, Registry[i].ID)
	}
	return out
}

// ExtensionsWith returns every extension whose owning capability
// satisfies pred, in registry order. Empty slice if no language matches.
// Drift tests use this to derive the expected key-set of a dispatch table:
//
//	want := langspec.ExtensionsWith(func(c *langspec.Capability) bool { return c.Scope })
func ExtensionsWith(pred func(*Capability) bool) []string {
	var out []string
	for i := range Registry {
		if pred(&Registry[i]) {
			out = append(out, Registry[i].Extensions...)
		}
	}
	return out
}

// HasParseSymbols reports whether path's extension is in a language
// that has a symbol parser.
func HasParseSymbols(path string) bool {
	c := ByPath(path)
	return c != nil && c.ParseSymbols
}

// HasParseImports reports whether path's extension is in a language
// whose parser populates Imports.
func HasParseImports(path string) bool {
	c := ByPath(path)
	return c != nil && c.ParseImports
}

// HasScope reports whether path's extension is in a language with a
// scope graph builder.
func HasScope(path string) bool {
	c := ByPath(path)
	return c != nil && c.Scope
}

// HasSameFileRename reports whether path's extension is in a language
// with same-file scope-aware rename support. Languages with this false
// (e.g. Scala) are explicitly NOT admitted for writes; rename refuses
// rather than degrading to name-match.
func HasSameFileRename(path string) bool {
	c := ByPath(path)
	return c != nil && c.SameFileRename
}

// HasCrossFileRename reports whether path's extension is in a language
// with a registered cross-file renamer.
func HasCrossFileRename(path string) bool {
	c := ByPath(path)
	return c != nil && c.CrossFileRename
}

// HasRefsTo reports whether path's extension is in a language with
// cross-file refs-to support.
func HasRefsTo(path string) bool {
	c := ByPath(path)
	return c != nil && c.RefsTo
}
