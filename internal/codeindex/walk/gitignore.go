package walk

import (
	"bufio"
	"os"
	"path"
	"path/filepath"
	"strings"
	"sync"
)

// GitIgnoreMatcher matches file paths against the repo's .gitignore files:
// the root one, plus any in subdirectories, each scoped to its own directory.
// Nested files load lazily on first use and are cached; the matcher is safe
// for concurrent use by the parallel walk.
type GitIgnoreMatcher struct {
	root     string
	patterns []ignorePattern // root .gitignore

	mu     sync.RWMutex
	nested map[string][]ignorePattern // dir (slash-relative) -> its patterns; nil = none
}

type ignorePattern struct {
	pattern  string
	negated  bool
	dirOnly  bool
	anchored bool // contains / so matches full path, not just basename
}

// LoadGitIgnore reads the repo's root .gitignore and returns a matcher that
// also honors nested .gitignore files. Returns nil (not an error) if the root
// .gitignore doesn't exist; callers then fall back to DefaultIgnore.
func LoadGitIgnore(repoRoot string) *GitIgnoreMatcher {
	patterns, ok := readIgnoreFile(filepath.Join(repoRoot, ".gitignore"))
	if !ok {
		return nil
	}
	return &GitIgnoreMatcher{root: repoRoot, patterns: patterns, nested: map[string][]ignorePattern{}}
}

// readIgnoreFile parses one .gitignore; ok is false if it can't be opened.
func readIgnoreFile(path string) (patterns []ignorePattern, ok bool) {
	f, err := os.Open(path)
	if err != nil {
		return nil, false
	}
	defer f.Close()

	scanner := bufio.NewScanner(f)
	for scanner.Scan() {
		line := strings.TrimSpace(scanner.Text())
		if line == "" || strings.HasPrefix(line, "#") {
			continue
		}

		p := ignorePattern{}
		if strings.HasPrefix(line, "!") {
			p.negated = true
			line = line[1:]
		}
		if strings.HasSuffix(line, "/") {
			p.dirOnly = true
			line = strings.TrimSuffix(line, "/")
		}
		// Patterns with / (other than trailing) are anchored to root
		if strings.Contains(line, "/") {
			p.anchored = true
			line = strings.TrimPrefix(line, "/")
		}
		p.pattern = line
		patterns = append(patterns, p)
	}
	return patterns, true
}

// nestedPatterns returns the patterns of dir's own .gitignore (dir is
// slash-separated, relative to the root, non-empty), loading it on first use.
func (m *GitIgnoreMatcher) nestedPatterns(dir string) []ignorePattern {
	m.mu.RLock()
	p, seen := m.nested[dir]
	m.mu.RUnlock()
	if seen {
		return p
	}
	p, _ = readIgnoreFile(filepath.Join(m.root, filepath.FromSlash(dir), ".gitignore"))
	m.mu.Lock()
	m.nested[dir] = p
	m.mu.Unlock()
	return p
}

// IsIgnored returns true if the given relative path should be ignored.
// Patterns apply root first, then each ancestor directory's .gitignore from
// shallowest to deepest, each matched against the path relative to its own
// directory; the last match wins, so deeper files override shallower ones.
func (m *GitIgnoreMatcher) IsIgnored(relPath string, isDir bool) bool {
	if m == nil {
		return false
	}
	relPath = filepath.ToSlash(relPath)

	ignored := false
	apply := func(patterns []ignorePattern, sub string) {
		for _, p := range patterns {
			if p.dirOnly && !isDir {
				continue
			}
			if matchPattern(sub, p.pattern, p.anchored) {
				ignored = !p.negated
			}
		}
	}
	apply(m.patterns, relPath)
	if m.nested != nil {
		for i := 0; i < len(relPath); i++ {
			if relPath[i] == '/' {
				apply(m.nestedPatterns(relPath[:i]), relPath[i+1:])
			}
		}
	}
	return ignored
}

// matchPattern matches a slash path against a .gitignore glob with
// path.Match: '*' never crosses '/', on every OS (filepath.Match on Windows
// would let it, since its separator is '\\').
func matchPattern(p, pattern string, anchored bool) bool {
	// Handle ** patterns
	if strings.Contains(pattern, "**") {
		parts := strings.SplitN(pattern, "**", 2)
		prefix := strings.TrimSuffix(parts[0], "/")
		suffix := strings.TrimPrefix(parts[1], "/")

		if prefix != "" && !strings.HasPrefix(p, prefix+"/") && p != prefix {
			return false
		}
		if suffix == "" {
			return true
		}
		// Match suffix against basename and every subpath
		if ok, _ := path.Match(suffix, path.Base(p)); ok {
			return true
		}
		for i := 0; i < len(p); i++ {
			if p[i] == '/' {
				if ok, _ := path.Match(suffix, p[i+1:]); ok {
					return true
				}
			}
		}
		return false
	}

	if anchored {
		ok, _ := path.Match(pattern, p)
		return ok
	}

	// Unanchored: match against basename and full path
	if ok, _ := path.Match(pattern, path.Base(p)); ok {
		return true
	}
	if ok, _ := path.Match(pattern, p); ok {
		return true
	}
	return false
}
