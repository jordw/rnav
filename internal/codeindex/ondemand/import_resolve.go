package ondemand

import (
	"os"
	"path/filepath"
	"strings"
	"sync"
)

// SuffixIndex maps file name suffixes to relative paths for fast import resolution.
// "sched.h" → ["include/linux/sched.h", "kernel/sched/sched.h"]
type SuffixIndex map[string][]string

// BuildSuffixIndex builds a suffix index from a list of relative file paths.
// For each file, indexes the filename and progressively longer path suffixes.
// E.g., "kernel/sched/core.c" → "core.c", "sched/core.c", "kernel/sched/core.c"
func BuildSuffixIndex(relPaths []string) SuffixIndex {
	idx := make(SuffixIndex, len(relPaths)*2)
	for _, rel := range relPaths {
		slashed := filepath.ToSlash(rel)
		parts := strings.Split(slashed, "/")
		// Index each suffix: "core.c", "sched/core.c", "kernel/sched/core.c"
		for i := len(parts) - 1; i >= 0; i-- {
			suffix := strings.Join(parts[i:], "/")
			idx[suffix] = append(idx[suffix], rel)
		}
		// Index directory suffixes for Go import resolution.
		// "pkg/apis/core/types.go" → dir entries for "pkg/apis/core", "apis/core", "core"
		if dir := filepath.Dir(slashed); dir != "." {
			dirParts := strings.Split(dir, "/")
			for i := len(dirParts) - 1; i >= 0; i-- {
				dirSuffix := strings.Join(dirParts[i:], "/")
				key := "\x00dir:" + dirSuffix // prefix to avoid collision with file suffixes
				idx[key] = append(idx[key], rel)
			}
		}
	}
	return idx
}

// ResolveImport tries to resolve a raw import string to file paths in the repo.
// Returns all matching relative paths. Uses the suffix index for C-style includes
// and module-to-path conversion for Go/Python/Java/Rust imports.
func ResolveImport(idx SuffixIndex, raw string, importerPath string, ext string) []string {
	raw = strings.TrimSpace(raw)
	if raw == "" {
		return nil
	}

	ext = strings.ToLower(ext)

	switch ext {
	case ".c", ".h", ".cc", ".cpp", ".cxx", ".hpp", ".hxx", ".hh":
		// C/C++: raw is a path suffix like "linux/sched.h" or "sched.h"
		return idx[filepath.ToSlash(raw)]

	case ".go":
		// Go: raw is a module path like "k8s.io/kubernetes/pkg/apis/core"
		// Strip the go.mod module prefix to get a repo-relative directory,
		// then look up directory entries in the suffix ondemand.
		return resolveGoImport(idx, raw, importerPath)

	case ".py", ".pyi":
		// Python: raw is a dotted module like "torch.autograd"
		// Convert to path: torch/autograd → look for __init__.py or module.py
		pathForm := strings.ReplaceAll(raw, ".", "/")
		if matches := idx[pathForm+"/__init__.py"]; len(matches) > 0 {
			return matches
		}
		if matches := idx[pathForm+".py"]; len(matches) > 0 {
			return matches
		}
		if matches := idx[pathForm+".pyi"]; len(matches) > 0 {
			return matches
		}
		// Try suffix match
		return idx[pathForm]

	case ".js", ".jsx", ".mjs", ".cjs", ".ts", ".tsx", ".mts", ".cts":
		// JS/TS: raw might be relative ("./foo") or package ("react")
		raw = strings.TrimPrefix(raw, "./")
		raw = strings.TrimPrefix(raw, "../")
		raw = filepath.ToSlash(raw)
		// Try with common extensions
		for _, tryExt := range []string{"", ".ts", ".tsx", ".mts", ".cts", ".js", ".jsx", ".mjs", ".cjs", "/index.ts", "/index.js"} {
			if matches := idx[raw+tryExt]; len(matches) > 0 {
				return matches
			}
		}
		return nil

	case ".rs":
		// Rust: raw is a :: path like "tokio::runtime::Runtime"
		// Convert to slash path, look for mod.rs or file.rs
		pathForm := strings.ReplaceAll(raw, "::", "/")
		// Remove the last component (it's the item name, not a file)
		if lastSlash := strings.LastIndex(pathForm, "/"); lastSlash > 0 {
			dir := pathForm[:lastSlash]
			if matches := idx[dir+"/mod.rs"]; len(matches) > 0 {
				return matches
			}
			if matches := idx[dir+".rs"]; len(matches) > 0 {
				return matches
			}
		}
		if matches := idx[pathForm+".rs"]; len(matches) > 0 {
			return matches
		}
		return nil

	case ".rb":
		// Ruby: raw is a path like "active_record/base"
		raw = filepath.ToSlash(raw)
		if matches := idx[raw+".rb"]; len(matches) > 0 {
			return matches
		}
		return idx[raw]

	case ".java":
		// Java: raw is a dotted package like "org.springframework.context.ApplicationContext"
		pathForm := strings.ReplaceAll(raw, ".", "/")
		if matches := idx[pathForm+".java"]; len(matches) > 0 {
			return matches
		}
		// Try without the last component (class name might match file name)
		if lastSlash := strings.LastIndex(pathForm, "/"); lastSlash > 0 {
			if matches := idx[pathForm[lastSlash+1:]+".java"]; len(matches) > 0 {
				return matches
			}
		}
		return nil

	case ".kt", ".kts":
		// Kotlin: raw is a dotted package like "kotlinx.coroutines.flow.Flow".
		// Same shape as Java. Try .kt first; .kts is rare in libraries but
		// supported for build-script imports.
		return resolveDottedToFile(idx, raw, ".kt", ".kts")

	case ".scala", ".sc":
		// Scala: raw is a dotted package like "akka.actor.ActorSystem".
		// Same shape as Java.
		return resolveDottedToFile(idx, raw, ".scala", ".sc")

	case ".cs":
		// C#: raw is a dotted namespace like "System.Collections.Generic".
		// C# decouples namespaces from filenames, so this is best-effort:
		// look for a same-named file in the namespace path, then fall back
		// to any .cs file under that directory suffix.
		return resolveDottedToFile(idx, raw, ".cs")

	case ".php":
		// PHP: raw is a backslash-separated namespace like
		// "App\\Controllers\\HomeController". PSR-4 typically maps
		// each segment to a directory and the final to the filename.
		raw = strings.ReplaceAll(raw, "\\", "/")
		raw = strings.TrimPrefix(raw, "/")
		if matches := idx[raw+".php"]; len(matches) > 0 {
			return matches
		}
		// Try without the last component in case the import names a const
		// or function inside the file rather than the file itself.
		if lastSlash := strings.LastIndex(raw, "/"); lastSlash > 0 {
			if matches := idx[raw[:lastSlash]+".php"]; len(matches) > 0 {
				return matches
			}
		}
		return nil

	case ".lua":
		// Lua: raw is a dotted module like "foo.bar.baz" passed to
		// require(). Convention is foo/bar/baz.lua or foo/bar/baz/init.lua.
		pathForm := strings.ReplaceAll(raw, ".", "/")
		if matches := idx[pathForm+".lua"]; len(matches) > 0 {
			return matches
		}
		if matches := idx[pathForm+"/init.lua"]; len(matches) > 0 {
			return matches
		}
		return idx[pathForm]

	case ".zig":
		// Zig: raw is a literal path passed to @import("…") — typically
		// already "foo/bar.zig". The std/builtin pseudo-imports name the
		// stdlib and have no in-repo file; suffix lookup naturally returns
		// nothing for those.
		raw = filepath.ToSlash(raw)
		if matches := idx[raw]; len(matches) > 0 {
			return matches
		}
		if !strings.HasSuffix(raw, ".zig") {
			return idx[raw+".zig"]
		}
		return nil

	case ".swift":
		// Swift import names a module (e.g. "Foundation"), not a file —
		// the language has no convention mapping module names to file paths,
		// so file-level resolution is not meaningful. ParseImports still
		// surfaces the raw imports for any future module-level use.
		return nil
	}

	return nil
}

// resolveDottedToFile maps a Java-style dotted import ("a.b.C") to
// candidate file paths, trying each provided extension. Used by Java,
// Kotlin, Scala, and C# — all of which use namespace-as-path-prefix
// conventions where the final dotted component may name either the
// file or a class inside it.
func resolveDottedToFile(idx SuffixIndex, raw string, exts ...string) []string {
	pathForm := strings.ReplaceAll(raw, ".", "/")
	for _, ext := range exts {
		if matches := idx[pathForm+ext]; len(matches) > 0 {
			return matches
		}
	}
	// Drop the last component — sometimes the import names a class
	// inside the file rather than the file itself.
	if lastSlash := strings.LastIndex(pathForm, "/"); lastSlash > 0 {
		parent := pathForm[:lastSlash]
		for _, ext := range exts {
			if matches := idx[parent+ext]; len(matches) > 0 {
				return matches
			}
		}
	}
	return nil
}

// --- Go import resolution ---

var (
	goModCache   = map[string]string{} // root → module path
	goModCacheMu sync.Mutex
)

// goModulePath reads the module path from go.mod, cached per root.
func goModulePath(root string) string {
	goModCacheMu.Lock()
	defer goModCacheMu.Unlock()
	if mod, ok := goModCache[root]; ok {
		return mod
	}
	mod := ""
	data, err := os.ReadFile(filepath.Join(root, "go.mod"))
	if err == nil {
		for _, line := range strings.SplitN(string(data), "\n", 10) {
			line = strings.TrimSpace(line)
			if strings.HasPrefix(line, "module ") {
				mod = strings.TrimSpace(strings.TrimPrefix(line, "module "))
				break
			}
		}
	}
	goModCache[root] = mod
	return mod
}

// resolveGoImport resolves a Go import path to repo-relative file paths.
// Uses go.mod module prefix stripping + direct directory lookup in suffix ondemand.
func resolveGoImport(idx SuffixIndex, raw string, importerPath string) []string {
	// Infer repo root from the importer path and try go.mod prefix stripping.
	// The suffix index has directory entries keyed as "\x00dir:<dirpath>".
	//
	// Strategy:
	// 1. If raw starts with the go.mod module path, strip it for an exact dir lookup
	// 2. Otherwise try the last 1-3 path components as directory suffixes
	// Both use O(1) map lookups instead of scanning.

	// Try module prefix stripping first (handles internal imports)
	// We need the root to read go.mod, but we only have importerPath (relative).
	// The caller (extractAllImports) sets this from the repo root walk,
	// so we can find go.mod relative to cwd or use a cached value.

	// Try progressively longer suffixes of the import path as directory lookups
	parts := strings.Split(raw, "/")
	for i := len(parts) - 1; i >= 0; i-- {
		dirSuffix := strings.Join(parts[i:], "/")
		candidates := idx["\x00dir:"+dirSuffix]
		if len(candidates) == 0 {
			continue
		}
		// Filter to .go files, exclude tests
		var matches []string
		for _, c := range candidates {
			if strings.HasSuffix(c, ".go") && !strings.HasSuffix(c, "_test.go") {
				matches = append(matches, c)
			}
		}
		if len(matches) > 0 {
			return matches
		}
	}
	return nil
}
