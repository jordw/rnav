package dispatch

// A failed --verify used to end in the raw log. The agent's next move is always
// "find the failing line and read it", so we do the finding: pull every
// first-party file:line out of the output, resolve each to its enclosing
// symbol, and print addresses that a `rnav focus` takes directly.

import (
	"bufio"
	"bytes"
	"context"
	"fmt"
	"os"
	"os/exec"
	"path"
	"path/filepath"
	"regexp"
	"strconv"
	"strings"

	"github.com/jordw/rnav/internal/codeindex/ondemand"
)

// failure is one location the verify output points at.
type failure struct {
	file string // repo-relative
	line int    // 0 when only a symbol is known (pytest node id)
	sym  string // symbol named by the tool (pytest), else resolved later
}

var (
	// path:line[:col] — compilers, go test, rspec, minitest, cargo, eslint, tsc -p.
	// Separators may be '/' or '\' (Windows tools), with a drive letter.
	reFileLine = regexp.MustCompile(`(?:^|[\s(\[\x60'"=])((?:[A-Za-z]:[\\/])?(?:\.{0,2}[\\/])?[\w@+.-]+(?:[\\/][\w@+.-]+)*\.[A-Za-z][\w]{0,5}):(\d+)`)
	// tsc: path(line,col)
	reParenLine = regexp.MustCompile(`(?:^|\s)((?:[A-Za-z]:)?[\w@+./\\-]+\.[A-Za-z]{1,5})\((\d+),\d+\)`)
	// Python traceback: File "path", line N
	rePyFrame = regexp.MustCompile(`File "([^"]+)", line (\d+)`)
	// pytest node id: path.py::Class::test_name[param]
	rePyNode = regexp.MustCompile(`([\w./\\-]+\.py)::([\w:]+)`)
)

// parseFailures extracts first-party locations from verify output, in order of
// first appearance, deduplicated. resolve maps a path as printed to a
// repo-relative path ("" = not ours: stdlib, gems, node_modules).
func parseFailures(out []byte, resolve func(string) string) []failure {
	var fs []failure
	seen := map[string]bool{}
	add := func(p string, line int, sym string) {
		// Windows tools print backslashes; paths inside rnav are slash-form.
		rel := resolve(strings.ReplaceAll(p, `\`, "/"))
		if rel == "" {
			return
		}
		key := rel + ":" + strconv.Itoa(line) + ":" + sym
		if seen[key] {
			return
		}
		seen[key] = true
		fs = append(fs, failure{rel, line, sym})
	}
	sc := bufio.NewScanner(bytes.NewReader(out))
	sc.Buffer(make([]byte, 64*1024), 4*1024*1024)
	for sc.Scan() {
		ln := sc.Text()
		for _, m := range rePyNode.FindAllStringSubmatch(ln, -1) {
			parts := strings.Split(m[2], "::")
			add(m[1], 0, parts[len(parts)-1])
		}
		for _, m := range rePyFrame.FindAllStringSubmatch(ln, -1) {
			n, _ := strconv.Atoi(m[2])
			add(m[1], n, "")
		}
		for _, m := range reParenLine.FindAllStringSubmatch(ln, -1) {
			n, _ := strconv.Atoi(m[2])
			add(m[1], n, "")
		}
		for _, m := range reFileLine.FindAllStringSubmatch(ln, -1) {
			n, _ := strconv.Atoi(m[2])
			add(m[1], n, "")
		}
	}
	return fs
}

// failureResolver resolves printed paths against root. Absolute and
// root-relative paths are checked directly; a bare or package-relative name
// (go test prints `x_test.go:12`) falls back to a unique suffix match over the
// repo's tracked files, preferring ones in the changed files' directories.
func failureResolver(root string, changed []string) func(string) string {
	var tracked []string
	loaded := false
	cache := map[string]string{}
	return func(p string) string {
		if r, ok := cache[p]; ok {
			return r
		}
		r := resolveFailurePath(root, p, changed, func() []string {
			if !loaded {
				tracked, loaded = gitLsFiles(root), true
			}
			return tracked
		})
		cache[p] = r
		return r
	}
}

func resolveFailurePath(root, p string, changed []string, tracked func() []string) string {
	p = strings.TrimPrefix(p, "./")
	abs := p
	if !filepath.IsAbs(abs) {
		abs = filepath.Join(root, p)
	}
	if st, err := os.Stat(abs); err == nil && !st.IsDir() {
		rel := relPath(abs, root)
		if thirdParty(rel) {
			return ""
		}
		return rel
	}
	if filepath.IsAbs(p) || strings.HasPrefix(p, "../") {
		return ""
	}
	var hits []string
	for _, f := range tracked() {
		if f == p || strings.HasSuffix(f, "/"+p) {
			hits = append(hits, f)
		}
	}
	if len(hits) > 1 {
		// Ambiguous basename: keep the ones next to what was just edited.
		var near []string
		for _, h := range hits {
			for _, c := range changed {
				if path.Dir(h) == path.Dir(c) {
					near = append(near, h)
					break
				}
			}
		}
		hits = near
	}
	if len(hits) != 1 || thirdParty(hits[0]) {
		return ""
	}
	return hits[0]
}

// thirdParty is vendored or installed code — never the agent's to fix.
func thirdParty(rel string) bool {
	if strings.HasPrefix(rel, "..") {
		return true
	}
	for _, d := range []string{"vendor/", "node_modules/", ".bundle/", "site-packages/", "target/", ".venv/"} {
		if strings.HasPrefix(rel, d) || strings.Contains(rel, "/"+d) {
			return true
		}
	}
	return false
}

func gitLsFiles(root string) []string {
	c := exec.Command("git", "ls-files")
	c.Dir = root
	out, err := c.Output()
	if err != nil {
		return nil
	}
	return strings.Split(strings.TrimSpace(string(out)), "\n")
}

// reportFailures prints the failing locations as focusable addresses with their
// source line. It returns how many it printed.
func reportFailures(root string, fs []failure) int {
	if len(fs) == 0 {
		return 0
	}
	const max = 12
	od := ondemand.NewOnDemand(root)
	ctx := context.Background()
	fmt.Fprintf(os.Stderr, "verify: failures point at (%d location(s), first-party only):\n", len(fs))
	first := ""
	for i, f := range fs {
		if i == max {
			fmt.Fprintf(os.Stderr, "  … (+%d more in the log above)\n", len(fs)-max)
			break
		}
		abs := filepath.Join(root, f.file)
		addr, src := "", ""
		switch {
		case f.line > 0:
			if s := enclosingSymbol(ctx, od, abs, f.line); s != nil {
				addr = shellAddr(f.file, s.Name) + fmt.Sprintf("  (line %d)", f.line)
			} else {
				addr = fmt.Sprintf("%s:%d", f.file, f.line)
			}
			src = strings.TrimSpace(readLineRange(abs, f.line, f.line))
		default:
			addr = shellAddr(f.file, f.sym)
		}
		if len(src) > 100 {
			src = src[:100] + "…"
		}
		if src != "" {
			fmt.Fprintf(os.Stderr, "  %s\n      %s\n", addr, src)
		} else {
			fmt.Fprintf(os.Stderr, "  %s\n", addr)
		}
		if first == "" {
			first = strings.SplitN(addr, "  (line", 2)[0]
		}
	}
	fmt.Fprintf(os.Stderr, "  next: rnav focus %s\n", first)
	return len(fs)
}

// logTail keeps the last n lines of out, saying how many it dropped and where
// the full log went.
func logTail(out []byte, n int, saved string) []byte {
	lines := bytes.SplitAfter(out, []byte("\n"))
	if len(lines) > 0 && len(lines[len(lines)-1]) == 0 {
		lines = lines[:len(lines)-1]
	}
	if len(lines) <= n {
		return out
	}
	var b bytes.Buffer
	fmt.Fprintf(&b, "… (%d earlier line(s) omitted; full log: %s)\n", len(lines)-n, saved)
	for _, l := range lines[len(lines)-n:] {
		b.Write(l)
	}
	return b.Bytes()
}

// saveVerifyLog writes the full verify output under the per-repo rnav dir
// (never into the repo — that would itself be a side effect).
func saveVerifyLog(root string, out []byte) string {
	p := filepath.Join(ondemand.HomeRnavDir(root), "last-verify.log")
	if err := os.WriteFile(p, out, 0600); err != nil {
		return "(not saved)"
	}
	return p
}
