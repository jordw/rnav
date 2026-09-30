package framework

import (
	"os"
	"path/filepath"
	"regexp"
	"sort"
	"strings"

	"github.com/jordw/rnav/internal/codeindex"
	"github.com/jordw/rnav/internal/codeindex/ondemand"
)

// rails is the Rails plugin: partial render sites, config/routes.rb, and the
// app/controllers/<path>_controller.rb convention.
type rails struct{}

func (rails) Name() string { return "rails" }

// isRails: a config/routes.rb, or a Gemfile that names the rails gem.
func isRails(root string) bool {
	if exists(filepath.Join(root, "config", "routes.rb")) {
		return true
	}
	data, err := os.ReadFile(filepath.Join(root, "Gemfile"))
	if err != nil {
		return false
	}
	return regexp.MustCompile(`(?m)^\s*gem\s+["']rails["']`).Match(data)
}

// templateExts are the view files a partial can be written in or rendered from.
var templateExts = []string{".erb", ".haml", ".slim", ".jbuilder", ".builder", ".rabl"}

func isTemplate(name string) bool {
	for _, e := range templateExts {
		if strings.HasSuffix(name, e) {
			return true
		}
	}
	return false
}

// partialFiles resolves a partial target to its files, keyed by logical name
// (shared/watch_photo). Accepted forms: a file path (app/views/shared/
// _watch_photo.html.erb), a render name (shared/watch_photo, shared/
// _watch_photo), or a bare partial name with its underscore (_watch_photo),
// which matches that partial in any view directory. A bare word without an
// underscore or a slash is a symbol, not a partial — refs leaves it alone.
func partialFiles(root, target string) map[string]string {
	t := strings.TrimPrefix(filepath.ToSlash(target), "./")
	t = strings.TrimPrefix(t, "app/views/")
	dir, base := "", t
	if i := strings.LastIndexByte(t, '/'); i >= 0 {
		dir, base = t[:i], t[i+1:]
	}
	if dir == "" && !strings.HasPrefix(base, "_") {
		return nil
	}
	if i := strings.IndexByte(base, '.'); i >= 0 {
		base = base[:i] // _watch_photo.html.erb → _watch_photo
	}
	base = strings.TrimPrefix(base, "_")
	if base == "" {
		return nil
	}
	views := filepath.Join(root, "app", "views")
	var pattern string
	if dir != "" {
		pattern = filepath.Join(views, filepath.FromSlash(dir), "_"+base+".*")
	}
	out := map[string]string{}
	add := func(path string) {
		if !isTemplate(path) {
			return
		}
		d := filepath.ToSlash(filepath.Dir(rel(views, path)))
		out[strings.TrimPrefix(d+"/"+base, "./")] = rel(root, path)
	}
	if pattern != "" {
		m, _ := filepath.Glob(pattern)
		for _, p := range m {
			add(p)
		}
		return out
	}
	filepath.WalkDir(views, func(p string, d os.DirEntry, err error) error {
		if err == nil && !d.IsDir() && strings.HasPrefix(d.Name(), "_"+base+".") {
			add(p)
		}
		return nil
	})
	return out
}

// renderRe matches a render call's literal name: render "x", render('x'),
// render partial: "x", render :partial => "x", and jbuilder's json.partial! "x".
// The name is group 3; group 1 is set when the call names a partial
// explicitly (partial: / partial!), which a controller needs — its bare
// render "x" renders a template, not a partial.
var renderRe = regexp.MustCompile(`(?:\brender\b|(\bpartial!))\s*\(?\s*(partial:\s*|:partial\s*=>\s*)?["']([^"'#{}]+)["']`)

// viewDir is the directory a relative render name in file resolves against:
// the template's own directory under app/views, or a controller's (or
// mailer's) view directory. "" when file has no view context.
func viewDir(file string) string {
	f := filepath.ToSlash(file)
	if i := strings.Index(f, "app/views/"); i >= 0 {
		return filepath.ToSlash(filepath.Dir(f[i+len("app/views/"):]))
	}
	for _, base := range []string{"app/controllers/", "app/mailers/"} {
		if i := strings.Index(f, base); i >= 0 {
			rest := strings.TrimSuffix(f[i+len(base):], ".rb")
			rest = strings.TrimSuffix(rest, "_controller")
			return rest
		}
	}
	return ""
}

func (rails) Refs(root, target string) (RefsResult, bool) {
	if strings.Contains(target, ":") {
		return RefsResult{}, false // file:symbol — a symbol target
	}
	parts := partialFiles(root, target)
	if len(parts) == 0 {
		return RefsResult{}, false
	}
	res := RefsResult{Kind: "partial"}
	for name, file := range parts {
		res.Targets = append(res.Targets, name+" ("+file+")")
	}
	sort.Strings(res.Targets)
	codeindex.RepoFiles(root, func(path string) error {
		isRuby := strings.HasSuffix(path, ".rb")
		if !isRuby && !isTemplate(path) {
			return nil
		}
		data, err := os.ReadFile(path)
		if err != nil || !strings.Contains(string(data), "render") && !strings.Contains(string(data), "partial!") {
			return nil
		}
		file := rel(root, path)
		dir := viewDir(file)
		for n, line := range strings.Split(string(data), "\n") {
			if strings.HasPrefix(strings.TrimSpace(line), "#") {
				continue
			}
			for _, m := range renderRe.FindAllStringSubmatch(line, -1) {
				explicit := m[1] != "" || m[2] != ""
				if isRuby && !explicit {
					continue // controller `render "x"` is a template
				}
				for _, name := range renderCandidates(m[3], dir) {
					if _, ok := parts[name]; ok {
						res.Hits = append(res.Hits, Hit{File: file, Line: n + 1, Role: "render", Target: name, Text: strings.TrimSpace(line)})
						break
					}
				}
			}
		}
		return nil
	})
	sort.Slice(res.Hits, func(i, j int) bool {
		if res.Hits[i].File != res.Hits[j].File {
			return res.Hits[i].File < res.Hits[j].File
		}
		return res.Hits[i].Line < res.Hits[j].Line
	})
	return res, true
}

// renderCandidates lists the logical partials a render name can mean from a
// file whose view directory is dir: a name with a slash is rooted at
// app/views; a bare name is looked up in dir, then application/ (the
// ApplicationController fallback).
func renderCandidates(name, dir string) []string {
	name = strings.TrimPrefix(name, "/")
	if i := strings.IndexByte(name, '.'); i >= 0 {
		name = name[:i] // render "x.html"
	}
	if strings.Contains(name, "/") {
		d, b := name[:strings.LastIndexByte(name, '/')], name[strings.LastIndexByte(name, '/')+1:]
		return []string{d + "/" + strings.TrimPrefix(b, "_")}
	}
	name = strings.TrimPrefix(name, "_")
	var out []string
	if dir != "" && dir != "." {
		out = append(out, dir+"/"+name)
	}
	return append(out, "application/"+name)
}

// Handler maps controller#action to app/controllers/<controller>_controller.rb
// and the action's def, plus the templates an implicit render would use.
func (rails) Handler(root string, r Route) Handler {
	h := Handler{}
	if r.Controller == "" {
		return h
	}
	segs := strings.Split(r.Controller, "/")
	for i, s := range segs {
		segs[i] = camelize(s)
	}
	h.Class = strings.Join(segs, "::") + "Controller"
	file := filepath.Join(root, "app", "controllers", filepath.FromSlash(r.Controller)+"_controller.rb")
	if src, err := os.ReadFile(file); err == nil {
		h.File = rel(root, file)
		for _, s := range ondemand.ParseRuby(src).Symbols {
			if s.Type == "method" && s.Name == r.Action {
				h.Symbol, h.StartLine, h.EndLine = s.Name, s.StartLine, s.EndLine
				break
			}
		}
	}
	if r.Action != "" {
		m, _ := filepath.Glob(filepath.Join(root, "app", "views", filepath.FromSlash(r.Controller), r.Action+".*"))
		for _, v := range m {
			h.Views = append(h.Views, rel(root, v))
		}
	}
	return h
}

func camelize(s string) string {
	var b strings.Builder
	for _, part := range strings.Split(s, "_") {
		if part == "" {
			continue
		}
		b.WriteString(strings.ToUpper(part[:1]) + part[1:])
	}
	return b.String()
}
