package ondemand

import (
	"fmt"
	"os"
	"path/filepath"
	"strings"
)

// Language configuration for the symbol ondemand. This replaces the
// regex-based language detection — all symbol extraction now goes
// through hand-written parsers in parse_*.go.

// ContainerStyle describes how a language delimits container bodies.
type ContainerStyle int

const (
	ContainerBrace   ContainerStyle = iota // { }
	ContainerIndent                        // indentation (Python)
	ContainerKeyword                       // keyword-terminated (Ruby: end)
)

type langConfig struct {
	id             string
	container      ContainerStyle
	containerClose string
	methodsOutside bool
	// fileScoped languages (YAML, ERB) get outlines whose names are synthesized
	// paths (jobs.deploy, content_for:sidebar) that only mean something inside
	// their file. They're parsed for file-addressed reads but kept out of
	// repo-wide walks and the symbol index, so a config key named `version`
	// never competes with a function of that name.
	fileScoped bool
}

var langByExt = map[string]*langConfig{
	".go":    {id: "go", container: ContainerBrace, containerClose: "}", methodsOutside: true},
	".py":    {id: "python", container: ContainerIndent},
	".pyi":   {id: "python", container: ContainerIndent},
	".js":    {id: "javascript", container: ContainerBrace, containerClose: "}"},
	".jsx":   {id: "javascript", container: ContainerBrace, containerClose: "}"},
	".mjs":   {id: "javascript", container: ContainerBrace, containerClose: "}"},
	".cjs":   {id: "javascript", container: ContainerBrace, containerClose: "}"},
	".ts":    {id: "typescript", container: ContainerBrace, containerClose: "}"},
	".tsx":   {id: "typescript", container: ContainerBrace, containerClose: "}"},
	".mts":   {id: "typescript", container: ContainerBrace, containerClose: "}"},
	".cts":   {id: "typescript", container: ContainerBrace, containerClose: "}"},
	".rs":    {id: "rust", container: ContainerBrace, containerClose: "}"},
	".java":  {id: "java", container: ContainerBrace, containerClose: "}"},
	".rb":    {id: "ruby", container: ContainerKeyword, containerClose: "end"},
	".c":     {id: "c", container: ContainerBrace, containerClose: "}"},
	".h":     {id: "c", container: ContainerBrace, containerClose: "}"},
	".cpp":   {id: "cpp", container: ContainerBrace, containerClose: "}"},
	".cc":    {id: "cpp", container: ContainerBrace, containerClose: "}"},
	".hpp":   {id: "cpp", container: ContainerBrace, containerClose: "}"},
	".cxx":   {id: "cpp", container: ContainerBrace, containerClose: "}"},
	".hxx":   {id: "cpp", container: ContainerBrace, containerClose: "}"},
	".hh":    {id: "cpp", container: ContainerBrace, containerClose: "}"},
	".cs":    {id: "csharp", container: ContainerBrace, containerClose: "}"},
	".kt":    {id: "kotlin", container: ContainerBrace, containerClose: "}"},
	".kts":   {id: "kotlin", container: ContainerBrace, containerClose: "}"},
	".swift": {id: "swift", container: ContainerBrace, containerClose: "}"},
	".php":   {id: "php", container: ContainerBrace, containerClose: "}"},
	".scala": {id: "scala", container: ContainerBrace, containerClose: "}"},
	".sc":    {id: "scala", container: ContainerBrace, containerClose: "}"},
	".lua":   {id: "lua", container: ContainerKeyword, containerClose: "end"},
	".zig":   {id: "zig", container: ContainerBrace, containerClose: "}"},
	".yml":   {id: "yaml", container: ContainerIndent, fileScoped: true},
	".yaml":  {id: "yaml", container: ContainerIndent, fileScoped: true},
	".erb":   {id: "erb", container: ContainerKeyword, containerClose: "end", fileScoped: true},
}

func langForFile(path string) *langConfig {
	ext := strings.ToLower(filepath.Ext(path))
	return langByExt[ext]
}

// Supported returns true if the file takes part in repo-wide symbol walks: its
// extension has a hand-written parser and its names are not file-scoped.
func Supported(path string) bool {
	lang := langForFile(path)
	return lang != nil && !lang.fileScoped
}

// Parseable returns true if the file extension has a hand-written parser —
// Supported plus the file-scoped outliners (YAML, ERB), which answer
// file-addressed reads (`focus deploy.yml`, `focus deploy.yml:jobs.deploy`).
func Parseable(path string) bool {
	return langForFile(path) != nil
}

// FileScoped reports whether path's symbol names are only meaningful inside
// the file (synthesized paths such as jobs.deploy.steps[Verify rollout]).
func FileScoped(path string) bool {
	lang := langForFile(path)
	return lang != nil && lang.fileScoped
}

// LangMethodsOutside returns true if methods live outside the type (Go).
func LangMethodsOutside(path string) bool {
	lang := langForFile(path)
	return lang != nil && lang.methodsOutside
}

// LangContainer returns the container style for a file path.
func LangContainer(path string) ContainerStyle {
	lang := langForFile(path)
	if lang == nil {
		return ContainerBrace
	}
	return lang.container
}

// LangContainerClose returns the closing delimiter for a file's container style.
func LangContainerClose(path string) string {
	lang := langForFile(path)
	if lang == nil {
		return "}"
	}
	return lang.containerClose
}

// parsers dispatches by file extension to a hand-written parser +
// adapter. Map form (rather than a switch) so drift tests in
// langs_drift_test.go can introspect the registered key set.
var parsers = map[string]func(path string, src []byte) []SymbolInfo{
	".rb":    func(p string, s []byte) []SymbolInfo { return rubyToSymbolInfo(p, s, ParseRuby(s)) },
	".js":    func(p string, s []byte) []SymbolInfo { return tsToSymbolInfo(p, s, ParseTSX(s)) },
	".jsx":   func(p string, s []byte) []SymbolInfo { return tsToSymbolInfo(p, s, ParseTSX(s)) },
	".mjs":   func(p string, s []byte) []SymbolInfo { return tsToSymbolInfo(p, s, ParseTSX(s)) },
	".cjs":   func(p string, s []byte) []SymbolInfo { return tsToSymbolInfo(p, s, ParseTSX(s)) },
	".ts":    func(p string, s []byte) []SymbolInfo { return tsToSymbolInfo(p, s, ParseTS(s)) },
	".tsx":   func(p string, s []byte) []SymbolInfo { return tsToSymbolInfo(p, s, ParseTSX(s)) },
	".mts":   func(p string, s []byte) []SymbolInfo { return tsToSymbolInfo(p, s, ParseTS(s)) },
	".cts":   func(p string, s []byte) []SymbolInfo { return tsToSymbolInfo(p, s, ParseTS(s)) },
	".go":    func(p string, s []byte) []SymbolInfo { return goToSymbolInfo(p, s, ParseGo(s)) },
	".py":    func(p string, s []byte) []SymbolInfo { return pythonToSymbolInfo(p, s, ParsePython(s)) },
	".pyi":   func(p string, s []byte) []SymbolInfo { return pythonToSymbolInfo(p, s, ParsePython(s)) },
	".java":  func(p string, s []byte) []SymbolInfo { return javaToSymbolInfo(p, s, ParseJava(s)) },
	".cs":    func(p string, s []byte) []SymbolInfo { return csharpToSymbolInfo(p, s, ParseCSharp(s)) },
	".rs":    func(p string, s []byte) []SymbolInfo { return rustToSymbolInfo(p, s, ParseRust(s)) },
	".c":     func(p string, s []byte) []SymbolInfo { return cppToSymbolInfo(p, s, ParseCpp(s)) },
	".h":     func(p string, s []byte) []SymbolInfo { return cppToSymbolInfo(p, s, ParseCpp(s)) },
	".cc":    func(p string, s []byte) []SymbolInfo { return cppToSymbolInfo(p, s, ParseCpp(s)) },
	".cpp":   func(p string, s []byte) []SymbolInfo { return cppToSymbolInfo(p, s, ParseCpp(s)) },
	".cxx":   func(p string, s []byte) []SymbolInfo { return cppToSymbolInfo(p, s, ParseCpp(s)) },
	".hpp":   func(p string, s []byte) []SymbolInfo { return cppToSymbolInfo(p, s, ParseCpp(s)) },
	".hxx":   func(p string, s []byte) []SymbolInfo { return cppToSymbolInfo(p, s, ParseCpp(s)) },
	".hh":    func(p string, s []byte) []SymbolInfo { return cppToSymbolInfo(p, s, ParseCpp(s)) },
	".kt":    func(p string, s []byte) []SymbolInfo { return kotlinToSymbolInfo(p, s, ParseKotlin(s)) },
	".kts":   func(p string, s []byte) []SymbolInfo { return kotlinToSymbolInfo(p, s, ParseKotlin(s)) },
	".swift": func(p string, s []byte) []SymbolInfo { return swiftToSymbolInfo(p, s, ParseSwift(s)) },
	".php":   func(p string, s []byte) []SymbolInfo { return phpToSymbolInfo(p, s, ParsePHP(s)) },
	".scala": func(p string, s []byte) []SymbolInfo { return scalaToSymbolInfo(p, s, ParseScala(s)) },
	".sc":    func(p string, s []byte) []SymbolInfo { return scalaToSymbolInfo(p, s, ParseScala(s)) },
	".lua":   func(p string, s []byte) []SymbolInfo { return luaToSymbolInfo(p, s, ParseLua(s)) },
	".zig":   func(p string, s []byte) []SymbolInfo { return zigToSymbolInfo(p, s, ParseZig(s)) },
	".yml":   func(p string, s []byte) []SymbolInfo { return yamlToSymbolInfo(p, s, ParseYAML(s)) },
	".yaml":  func(p string, s []byte) []SymbolInfo { return yamlToSymbolInfo(p, s, ParseYAML(s)) },
	".erb":   func(p string, s []byte) []SymbolInfo { return erbToSymbolInfo(p, s, ParseERB(s)) },
}

// Parse dispatches to the appropriate hand-written parser based on file
// extension and returns []SymbolInfo. This is the single unified entry
// point used by every caller, including parseFile.
func Parse(path string, src []byte) []SymbolInfo {
	if fn := parsers[strings.ToLower(filepath.Ext(path))]; fn != nil {
		return safeParse(fn, path, src)
	}
	return nil
}

// safeParse runs a hand-written parser with panic recovery. The parsers scan
// arbitrary repo files — minified blobs, truncated source, non-UTF-8, generated
// code — and a single out-of-range slice in any of the ~20 of them would
// otherwise crash the whole command. Recovery degrades that to "no symbols for
// this one file": the caller falls back to live results without the symbol, and
// the rest of the repo is unaffected. This is a backstop, not a license to ship
// buggy parsers — FuzzParsers exercises them raw so panics get found and fixed;
// set RNAV_DEBUG to surface any that reach here in production.
func safeParse(fn func(path string, src []byte) []SymbolInfo, path string, src []byte) (syms []SymbolInfo) {
	defer func() {
		if r := recover(); r != nil {
			syms = nil
			if os.Getenv("RNAV_DEBUG") != "" {
				fmt.Fprintf(os.Stderr, "rnav: parser panic on %s: %v\n", path, r)
			}
		}
	}()
	return fn(path, src)
}

// LangID returns the language identifier for a file path, or "".
func LangID(path string) string {
	lang := langForFile(path)
	if lang == nil {
		return ""
	}
	return lang.id
}
