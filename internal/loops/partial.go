package loops

import (
	"path"
	"regexp"
	"strings"
)

// PartialKey names the partial a view file is, the way `render` refers to it:
// app/views/photos/_photo.html.erb → "photos/photo". "" when path isn't a
// partial (its basename doesn't start with '_').
func PartialKey(p string) string {
	p = strings.ReplaceAll(p, "\\", "/")
	dir, base := path.Split(p)
	if !strings.HasPrefix(base, "_") {
		return ""
	}
	name := strings.TrimPrefix(base, "_")
	if i := strings.IndexByte(name, '.'); i >= 0 {
		name = name[:i]
	}
	return viewDir(dir) + name
}

// viewDir is a view directory relative to the views root ("photos/"), or the
// whole directory when there is no views/ segment.
func viewDir(dir string) string {
	dir = strings.TrimSuffix(dir, "/")
	if i := strings.LastIndex("/"+dir, "/views/"); i >= 0 {
		dir = ("/" + dir)[i+len("/views/"):]
	} else if strings.HasSuffix("/"+dir, "/views") {
		dir = ""
	}
	if dir == "" {
		return ""
	}
	return dir + "/"
}

var partialArg = regexp.MustCompile(`(?:\bpartial:|:partial\s*=>)\s*["']([^"']+)["']`)

// CollectionTargets returns the partial keys a collection render statement in
// file `from` renders per element: the `partial:` of a `collection:` render,
// or the model partial of `render @photos` (photos/photo). Relative partial
// names resolve against the rendering view's directory.
func CollectionTargets(from, stmt string) []string {
	if !isCollectionRender(stmt) {
		return nil
	}
	var out []string
	if renderCollection.MatchString(stmt) {
		if m := partialArg.FindStringSubmatch(stmt); m != nil {
			name := m[1]
			if !strings.Contains(name, "/") {
				dir, _ := path.Split(strings.ReplaceAll(from, "\\", "/"))
				name = viewDir(dir) + name
			}
			out = append(out, name)
		}
	}
	if expr := pluralRender(stmt); expr != "" {
		last := strings.TrimLeft(expr[strings.LastIndexByte(expr, '.')+1:], "@")
		out = append(out, last+"/"+singular(last))
	}
	return out
}

// singular is the regular-English singular of a plural resource name —
// enough for Rails' conventional to_partial_path, not a full inflector.
func singular(w string) string {
	switch {
	case strings.HasSuffix(w, "ies"):
		return w[:len(w)-3] + "y"
	case strings.HasSuffix(w, "sses"), strings.HasSuffix(w, "xes"), strings.HasSuffix(w, "ches"), strings.HasSuffix(w, "shes"):
		return w[:len(w)-2]
	case strings.HasSuffix(w, "s"):
		return w[:len(w)-1]
	}
	return w
}

// RenderStatement joins a render line with its continuation lines (a trailing
// comma or open paren), up to a few, so a multi-line render call reads whole.
func RenderStatement(lines []string, i int) string {
	stmt := lines[i]
	for j := i; j+1 < len(lines) && j-i < 4 && continuesLine(lines[j]); j++ {
		stmt += " " + lines[j+1]
	}
	return stmt
}
