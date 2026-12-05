// Command symdump is the differential oracle for the Rust parser port
// (rust/crates/parsers). It reads file paths, one per line, from stdin and
// prints, per file, the symbols ondemand.ParseBytes returns (every
// SymbolInfo field the parsers set) plus the imports of the raw Go, Python
// and TS parsers, as one stable JSON line. The Rust bin `symdump` prints
// the same format; rust/crates/parsers/diff.sh diffs them.
//
// Strings are escaped byte-wise (`"`, `\`, bytes < 0x20 and >= 0x7f as
// \u00XX), so non-UTF-8 names compare exactly.
//
//	-bench N: parse every listed file N times (after loading them all) and
//	print MB/s per language instead of symbols.
//
// Test/dump tooling only: it changes no rnav behaviour.
package main

import (
	"bufio"
	"flag"
	"fmt"
	"os"
	"path/filepath"
	"sort"
	"strconv"
	"strings"
	"time"

	"github.com/jordw/rnav/internal/codeindex/ondemand"
)

func esc(b *strings.Builder, s string) {
	b.WriteByte('"')
	for i := 0; i < len(s); i++ {
		c := s[i]
		switch {
		case c == '"':
			b.WriteString(`\"`)
		case c == '\\':
			b.WriteString(`\\`)
		case c < 0x20 || c >= 0x7f:
			fmt.Fprintf(b, `\u%04x`, c)
		default:
			b.WriteByte(c)
		}
	}
	b.WriteByte('"')
}

func lang(path string) string {
	switch strings.ToLower(filepath.Ext(path)) {
	case ".go":
		return "go"
	case ".py", ".pyi":
		return "py"
	case ".ts", ".mts", ".cts":
		return "ts"
	case ".tsx", ".js", ".jsx", ".mjs", ".cjs":
		return "tsx"
	case ".rb":
		return "rb"
	case ".erb":
		return "erb"
	case ".java":
		return "java"
	case ".kt", ".kts":
		return "kotlin"
	case ".scala", ".sc":
		return "scala"
	case ".lua":
		return "lua"
	case ".yml", ".yaml":
		return "yaml"
	case ".cs":
		return "cs"
	case ".swift":
		return "swift"
	case ".php":
		return "php"
	case ".c", ".h", ".cc", ".cpp", ".cxx", ".hpp", ".hxx", ".hh":
		return "cpp"
	case ".zig":
		return "zig"
	case ".rs":
		return "rs"
	}
	return ""
}

// pathLine formats one `[path,line]` import (the JVM parsers' shape).
func pathLine(path string, line int) string {
	var sb strings.Builder
	sb.WriteByte('[')
	esc(&sb, path)
	sb.WriteString("," + strconv.Itoa(line) + "]")
	return sb.String()
}

// imports runs the raw parser for its imports; panicked reports a recovered panic.
func imports(b *strings.Builder, l string, src []byte) (panicked bool) {
	defer func() {
		if r := recover(); r != nil {
			panicked = true
		}
	}()
	var parts []string
	switch l {
	case "go":
		for _, im := range ondemand.ParseGo(src).Imports {
			var sb strings.Builder
			sb.WriteByte('[')
			esc(&sb, im.Path)
			sb.WriteByte(',')
			esc(&sb, im.Alias)
			sb.WriteString("," + strconv.Itoa(im.Line) + "]")
			parts = append(parts, sb.String())
		}
	case "py":
		for _, im := range ondemand.ParsePython(src).Imports {
			var sb strings.Builder
			sb.WriteByte('[')
			esc(&sb, im.Path)
			sb.WriteString("," + strconv.Itoa(im.Line) + "]")
			parts = append(parts, sb.String())
		}
	case "lua":
		for _, im := range ondemand.ParseLua(src).Imports {
			var sb strings.Builder
			sb.WriteByte('[')
			esc(&sb, im.Path)
			sb.WriteString("," + strconv.Itoa(im.Line) + "]")
			parts = append(parts, sb.String())
		}
	case "ts", "tsx":
		r := ondemand.ParseTS(src)
		if l == "tsx" {
			r = ondemand.ParseTSX(src)
		}
		for _, im := range r.Imports {
			var sb strings.Builder
			sb.WriteByte('[')
			esc(&sb, im.Path)
			sb.WriteString("," + strconv.Itoa(im.Line) + "]")
			parts = append(parts, sb.String())
		}
	case "rb":
		for _, im := range ondemand.ParseRuby(src).Imports {
			var sb strings.Builder
			sb.WriteByte('[')
			esc(&sb, im.Kind)
			sb.WriteByte(',')
			esc(&sb, im.Path)
			sb.WriteString("," + strconv.Itoa(im.Line) + "]")
			parts = append(parts, sb.String())
		}
	case "java":
		for _, im := range ondemand.ParseJava(src).Imports {
			parts = append(parts, pathLine(im.Path, im.Line))
		}
	case "kotlin":
		for _, im := range ondemand.ParseKotlin(src).Imports {
			parts = append(parts, pathLine(im.Path, im.Line))
		}
	case "scala":
		for _, im := range ondemand.ParseScala(src).Imports {
			parts = append(parts, pathLine(im.Path, im.Line))
		}
	case "cs":
		for _, im := range ondemand.ParseCSharp(src).Imports {
			parts = append(parts, pathLine(im.Path, im.Line))
		}
	case "swift":
		for _, im := range ondemand.ParseSwift(src).Imports {
			parts = append(parts, pathLine(im.Path, im.Line))
		}
	case "php":
		for _, im := range ondemand.ParsePHP(src).Imports {
			parts = append(parts, pathLine(im.Path, im.Line))
		}
	case "cpp":
		for _, im := range ondemand.ParseCpp(src).Imports {
			parts = append(parts, pathLine(im.Path, im.Line))
		}
	case "zig":
		for _, im := range ondemand.ParseZig(src).Imports {
			parts = append(parts, pathLine(im.Path, im.Line))
		}
	case "rs":
		for _, im := range ondemand.ParseRust(src).Imports {
			parts = append(parts, pathLine(im.Path, im.Line))
		}
	}
	b.WriteString(strings.Join(parts, ","))
	return false
}

func dump(w *bufio.Writer, path string, src []byte) {
	l := lang(path)
	var b strings.Builder
	b.WriteString(`{"f":`)
	esc(&b, path)
	b.WriteString(`,"s":[`)
	for i, s := range ondemand.ParseBytes(path, src) {
		if s.Body != "" || s.IndexID != 0 || s.File != path {
			panic("symdump: parser set Body/IndexID/File unexpectedly: " + path)
		}
		if i > 0 {
			b.WriteByte(',')
		}
		b.WriteByte('[')
		esc(&b, s.Type)
		b.WriteByte(',')
		esc(&b, s.Name)
		fmt.Fprintf(&b, ",%d,%d,%d,%d,%d,", s.StartLine, s.EndLine, s.StartByte, s.EndByte, s.ParentIndex)
		esc(&b, s.Receiver)
		b.WriteByte(']')
	}
	b.WriteString(`],"i":[`)
	var ib strings.Builder
	panicked := imports(&ib, l, src)
	if panicked {
		b.WriteString(`],"panic":true}`)
	} else {
		b.WriteString(ib.String())
		b.WriteString(`]}`)
	}
	w.WriteString(b.String())
	w.WriteByte('\n')
}

func main() {
	bench := flag.Int("bench", 0, "parse every file N times and print MB/s per language")
	flag.Parse()
	var paths []string
	sc := bufio.NewScanner(os.Stdin)
	sc.Buffer(make([]byte, 1<<20), 1<<20)
	for sc.Scan() {
		if p := sc.Text(); p != "" && lang(p) != "" {
			paths = append(paths, p)
		}
	}
	w := bufio.NewWriterSize(os.Stdout, 1<<16)
	defer w.Flush()
	if *bench > 0 {
		runBench(w, paths, *bench)
		return
	}
	for _, p := range paths {
		src, err := os.ReadFile(p)
		if err != nil {
			fmt.Fprintf(w, "{\"f\":%q,\"err\":true}\n", p)
			continue
		}
		dump(w, p, src)
	}
}

func runBench(w *bufio.Writer, paths []string, n int) {
	type file struct {
		path string
		src  []byte
	}
	byLang := map[string][]file{}
	for _, p := range paths {
		src, err := os.ReadFile(p)
		if err != nil {
			continue
		}
		l := lang(p)
		if l == "tsx" {
			l = "ts"
		}
		byLang[l] = append(byLang[l], file{p, src})
	}
	langs := make([]string, 0, len(byLang))
	for l := range byLang {
		langs = append(langs, l)
	}
	sort.Strings(langs)
	for _, l := range langs {
		files := byLang[l]
		total := 0
		for _, f := range files {
			total += len(f.src)
		}
		var times []float64
		nsyms := 0
		for r := 0; r < n; r++ {
			nsyms = 0
			t0 := time.Now()
			for _, f := range files {
				nsyms += len(ondemand.Parse(f.path, f.src))
			}
			times = append(times, time.Since(t0).Seconds())
		}
		sort.Float64s(times)
		med := times[len(times)/2]
		fmt.Fprintf(w, "go %s files=%d bytes=%d syms=%d median_s=%.4f min_s=%.4f MB/s=%.1f\n",
			l, len(files), total, nsyms, med, times[0], float64(total)/1e6/med)
	}
}
