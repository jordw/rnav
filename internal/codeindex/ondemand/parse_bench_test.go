package ondemand

import (
	"os"
	"path/filepath"
	"strings"
	"testing"
)

// Real-repo benchmarks: hand-written parsers vs current RegexParse.
// Set RNAV_RUBY_REPO / RNAV_TS_REPO to override defaults.

func collectFiles(root, ext string, limit int) [][]byte {
	var out [][]byte
	filepath.WalkDir(root, func(path string, d os.DirEntry, err error) error {
		if err != nil || d.IsDir() {
			return nil
		}
		if !strings.HasSuffix(path, ext) {
			return nil
		}
		if ext == ".ts" && strings.HasSuffix(path, ".d.ts") {
			return nil
		}
		b, err := os.ReadFile(path)
		if err != nil {
			return nil
		}
		out = append(out, b)
		if limit > 0 && len(out) >= limit {
			return filepath.SkipAll
		}
		return nil
	})
	return out
}

func rubyRepo() string {
	if v := os.Getenv("RNAV_RUBY_REPO"); v != "" {
		return v
	}
	home, _ := os.UserHomeDir()
	return filepath.Join(home, "Documents/GitHub/rails")
}

func tsRepo() string {
	if v := os.Getenv("RNAV_TS_REPO"); v != "" {
		return v
	}
	home, _ := os.UserHomeDir()
	return filepath.Join(home, "Documents/GitHub/vscode/src")
}

func BenchmarkRuby_Handwritten(b *testing.B) {
	files := collectFiles(rubyRepo(), ".rb", 2000)
	if len(files) == 0 {
		b.Skip("no ruby files")
	}
	var total int
	for _, f := range files {
		total += len(f)
	}
	b.SetBytes(int64(total / len(files)))
	b.ResetTimer()
	var syms int
	for i := 0; i < b.N; i++ {
		f := files[i%len(files)]
		r := ParseRuby(f)
		syms += len(r.Symbols)
	}
	b.ReportMetric(float64(syms)/float64(b.N), "syms/op")
}

func BenchmarkPython_Handwritten(b *testing.B) {
	home, _ := os.UserHomeDir()
	files := collectFiles(home+"/Documents/GitHub/pytorch/torch", ".py", 1000)
	if len(files) == 0 {
		b.Skip("no files")
	}
	var total int
	for _, f := range files {
		total += len(f)
	}
	b.SetBytes(int64(total / len(files)))
	b.ResetTimer()
	var syms int
	for i := 0; i < b.N; i++ {
		r := ParsePython(files[i%len(files)])
		syms += len(r.Symbols)
	}
	b.ReportMetric(float64(syms)/float64(b.N), "syms/op")
}

func BenchmarkGo_Handwritten(b *testing.B) {
	files := collectFiles("../..", ".go", 500)
	if len(files) == 0 {
		b.Skip("no files")
	}
	var total int
	for _, f := range files {
		total += len(f)
	}
	b.SetBytes(int64(total / len(files)))
	b.ResetTimer()
	var syms int
	for i := 0; i < b.N; i++ {
		r := ParseGo(files[i%len(files)])
		syms += len(r.Symbols)
	}
	b.ReportMetric(float64(syms)/float64(b.N), "syms/op")
}

func BenchmarkTS_Handwritten(b *testing.B) {
	files := collectFiles(tsRepo(), ".ts", 2000)
	if len(files) == 0 {
		b.Skip("no ts files")
	}
	var total int
	for _, f := range files {
		total += len(f)
	}
	b.SetBytes(int64(total / len(files)))
	b.ResetTimer()
	var syms int
	for i := 0; i < b.N; i++ {
		f := files[i%len(files)]
		r := ParseTS(f)
		syms += len(r.Symbols)
	}
	b.ReportMetric(float64(syms)/float64(b.N), "syms/op")
}

func benchParser(b *testing.B, root, ext string, limit int, parse func([]byte) int) {
	files := collectFiles(root, ext, limit)
	if len(files) == 0 {
		b.Skipf("no %s files under %s", ext, root)
	}
	var total int
	for _, f := range files {
		total += len(f)
	}
	b.SetBytes(int64(total / len(files)))
	b.ResetTimer()
	var syms int
	for i := 0; i < b.N; i++ {
		syms += parse(files[i%len(files)])
	}
	b.ReportMetric(float64(syms)/float64(b.N), "syms/op")
}

func corpusRoot(env, rel string) string {
	if v := os.Getenv(env); v != "" {
		return v
	}
	home, _ := os.UserHomeDir()
	return filepath.Join(home, "Documents/GitHub", rel)
}

func BenchmarkC_Handwritten(b *testing.B) {
	benchParser(b, corpusRoot("RNAV_C_REPO", "linux/kernel"), ".c", 2000, func(s []byte) int { return len(ParseCpp(s).Symbols) })
}
func BenchmarkCpp_Handwritten(b *testing.B) {
	benchParser(b, corpusRoot("RNAV_CPP_REPO", "pytorch/aten/src"), ".cpp", 2000, func(s []byte) int { return len(ParseCpp(s).Symbols) })
}
func BenchmarkCSharp_Handwritten(b *testing.B) {
	benchParser(b, corpusRoot("RNAV_CS_REPO", "roslyn/src"), ".cs", 2000, func(s []byte) int { return len(ParseCSharp(s).Symbols) })
}
func BenchmarkJava_Handwritten(b *testing.B) {
	benchParser(b, corpusRoot("RNAV_JAVA_REPO", "spring-framework"), ".java", 2000, func(s []byte) int { return len(ParseJava(s).Symbols) })
}
func BenchmarkKotlin_Handwritten(b *testing.B) {
	benchParser(b, corpusRoot("RNAV_KT_REPO", "kotlin/compiler"), ".kt", 2000, func(s []byte) int { return len(ParseKotlin(s).Symbols) })
}
func BenchmarkRust_Handwritten(b *testing.B) {
	benchParser(b, corpusRoot("RNAV_RUST_REPO", "tokio"), ".rs", 2000, func(s []byte) int { return len(ParseRust(s).Symbols) })
}
func BenchmarkSwift_Handwritten(b *testing.B) {
	benchParser(b, corpusRoot("RNAV_SWIFT_REPO", "vapor"), ".swift", 2000, func(s []byte) int { return len(ParseSwift(s).Symbols) })
}
func BenchmarkPHP_Handwritten(b *testing.B) {
	benchParser(b, corpusRoot("RNAV_PHP_REPO", "laravel"), ".php", 2000, func(s []byte) int { return len(ParsePHP(s).Symbols) })
}
func BenchmarkLua_Handwritten(b *testing.B) {
	benchParser(b, corpusRoot("RNAV_LUA_REPO", "neovim"), ".lua", 2000, func(s []byte) int { return len(ParseLua(s).Symbols) })
}
func BenchmarkZig_Handwritten(b *testing.B) {
	benchParser(b, corpusRoot("RNAV_ZIG_REPO", "zig/lib"), ".zig", 2000, func(s []byte) int { return len(ParseZig(s).Symbols) })
}
