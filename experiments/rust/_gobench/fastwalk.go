package main

// Go-side tuning of internal/codeindex/walk (RepoFiles + gitignore), to
// separate "what Rust buys" from "what the algorithm costs". Same rules and
// syscalls as rnav's walk; three changes, the same ones the Rust port makes:
//  1. gitignore patterns pre-classified (literal / "*<lit>" / generic),
//  2. repo-relative paths carried down the walk (no filepath.Rel per file),
//  3. per-worker result slices (no channel hop per path).
// The file set must equal walk.RepoFiles' (checked with --list + diff).

import (
	"bufio"
	"io/fs"
	"os"
	"path/filepath"
	"runtime"
	"strings"
	"sync"
	"sync/atomic"
)

var alwaysIgnore = []string{".git", ".rnav", ".claude"}
var defaultIgnore = []string{
	".git", ".claude", "node_modules", "vendor", "__pycache__",
	".venv", "venv", "target", "build", "dist", ".next",
	".idea", ".vscode", "bin", "obj", ".luarocks",
	"zig-cache", "zig-out", ".zig-cache", ".bundle",
}

const (
	kindGeneric = iota
	kindLiteral
	kindStarSuffix
)

type fpat struct {
	pattern                    string
	lit                        string
	kind                       int
	negated, dirOnly, anchored bool
}

type fmatcher struct {
	root     string
	patterns []fpat
	mu       sync.RWMutex
	nested   map[string][]fpat
}

func hasMeta(s string) bool { return strings.ContainsAny(s, `*?[\`) }

func readIgnore(path string) ([]fpat, bool) {
	f, err := os.Open(path)
	if err != nil {
		return nil, false
	}
	defer f.Close()
	var out []fpat
	sc := bufio.NewScanner(f)
	for sc.Scan() {
		line := strings.TrimSpace(sc.Text())
		if line == "" || strings.HasPrefix(line, "#") {
			continue
		}
		p := fpat{}
		if strings.HasPrefix(line, "!") {
			p.negated = true
			line = line[1:]
		}
		if strings.HasSuffix(line, "/") {
			p.dirOnly = true
			line = strings.TrimSuffix(line, "/")
		}
		if strings.Contains(line, "/") {
			p.anchored = true
			line = strings.TrimPrefix(line, "/")
		}
		p.pattern = line
		switch {
		case strings.Contains(line, "**"):
			p.kind = kindGeneric
		case !hasMeta(line):
			p.kind = kindLiteral
		case !p.anchored && strings.HasPrefix(line, "*") && !hasMeta(line[1:]) && !strings.Contains(line[1:], "/"):
			p.kind, p.lit = kindStarSuffix, line[1:]
		}
		out = append(out, p)
	}
	return out, true
}

func base(p string) string {
	if i := strings.LastIndexByte(p, '/'); i >= 0 {
		return p[i+1:]
	}
	return p
}

// matchPattern is rnav's, verbatim (unexported there).
func matchPattern(path, pattern string, anchored bool) bool {
	if strings.Contains(pattern, "**") {
		parts := strings.SplitN(pattern, "**", 2)
		prefix := strings.TrimSuffix(parts[0], "/")
		suffix := strings.TrimPrefix(parts[1], "/")
		if prefix != "" && !strings.HasPrefix(path, prefix+"/") && path != prefix {
			return false
		}
		if suffix == "" {
			return true
		}
		if ok, _ := filepath.Match(suffix, filepath.Base(path)); ok {
			return true
		}
		for i := 0; i < len(path); i++ {
			if path[i] == '/' {
				if ok, _ := filepath.Match(suffix, path[i+1:]); ok {
					return true
				}
			}
		}
		return false
	}
	if anchored {
		ok, _ := filepath.Match(pattern, path)
		return ok
	}
	if ok, _ := filepath.Match(pattern, filepath.Base(path)); ok {
		return true
	}
	ok, _ := filepath.Match(pattern, path)
	return ok
}

func (p *fpat) match(path string) bool {
	switch p.kind {
	case kindLiteral:
		if p.anchored {
			return path == p.pattern
		}
		return base(path) == p.pattern || path == p.pattern
	case kindStarSuffix:
		return strings.HasSuffix(base(path), p.lit)
	}
	return matchPattern(path, p.pattern, p.anchored)
}

func (m *fmatcher) nestedPatterns(dir string) []fpat {
	m.mu.RLock()
	p, seen := m.nested[dir]
	m.mu.RUnlock()
	if seen {
		return p
	}
	p, _ = readIgnore(filepath.Join(m.root, dir, ".gitignore"))
	m.mu.Lock()
	m.nested[dir] = p
	m.mu.Unlock()
	return p
}

func (m *fmatcher) ignored(rel string, isDir bool) bool {
	ign := false
	apply := func(ps []fpat, sub string) {
		for i := range ps {
			p := &ps[i]
			if p.dirOnly && !isDir {
				continue
			}
			if p.match(sub) {
				ign = !p.negated
			}
		}
	}
	apply(m.patterns, rel)
	for i := 0; i < len(rel); i++ {
		if rel[i] == '/' {
			apply(m.nestedPatterns(rel[:i]), rel[i+1:])
		}
	}
	return ign
}

type fwalker struct {
	root string
	gi   *fmatcher
}

func contains(list []string, s string) bool {
	for _, x := range list {
		if x == s {
			return true
		}
	}
	return false
}

func (w *fwalker) ignoreDir(name, rel string) bool {
	if contains(alwaysIgnore, name) {
		return true
	}
	if _, err := os.Stat(filepath.Join(w.root, rel, ".git")); err == nil {
		return true
	}
	if w.gi != nil {
		return w.gi.ignored(rel, true)
	}
	return contains(defaultIgnore, name)
}

func (w *fwalker) admit(rel, name string, d fs.DirEntry) bool {
	if contains(alwaysIgnore, name) || d.Type()&fs.ModeSymlink != 0 {
		return false
	}
	if w.gi != nil && w.gi.ignored(rel, false) {
		return false
	}
	info, err := d.Info()
	return err == nil && info.Size() <= 1<<20
}

func (w *fwalker) walkDir(rel string, out *[]string) {
	ents, err := os.ReadDir(filepath.Join(w.root, rel)) // sorted, like WalkDir
	if err != nil {
		return
	}
	for _, e := range ents {
		name := e.Name()
		child := rel + "/" + name
		if e.IsDir() {
			if !w.ignoreDir(name, child) {
				w.walkDir(child, out)
			}
		} else if w.admit(child, name, e) {
			*out = append(*out, child)
		}
	}
}

// fastRepoFiles returns repo-relative paths (rnav's RepoFiles yields absolute).
func fastRepoFiles(root string) []string {
	w := &fwalker{root: root}
	if ps, ok := readIgnore(filepath.Join(root, ".gitignore")); ok {
		w.gi = &fmatcher{root: root, patterns: ps, nested: map[string][]fpat{}}
	}
	ents, err := os.ReadDir(root)
	if err != nil {
		return nil
	}
	var out, dirs []string
	for _, e := range ents {
		name := e.Name()
		if e.IsDir() {
			if !w.ignoreDir(name, name) {
				dirs = append(dirs, name)
			}
		} else if w.admit(name, name, e) {
			out = append(out, name)
		}
	}
	var next atomic.Int64
	var mu sync.Mutex
	var wg sync.WaitGroup
	for t := 0; t < runtime.NumCPU(); t++ {
		wg.Add(1)
		go func() {
			defer wg.Done()
			var local []string
			for {
				i := int(next.Add(1) - 1)
				if i >= len(dirs) {
					break
				}
				w.walkDir(dirs[i], &local)
			}
			mu.Lock()
			out = append(out, local...)
			mu.Unlock()
		}()
	}
	wg.Wait()
	return out
}
