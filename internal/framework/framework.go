// Package framework is rnav's web-framework layer: the conventions a framework
// wires by name rather than by code — a partial rendered by a string, a URL
// routed to a controller action — which lexical refs can't follow. Each
// framework is a Plugin detected from the repo's layout; dispatch asks the
// detected plugins first and falls back to plain lexical behaviour when none
// claims the target.
//
// Only Rails is implemented. A Django or Next.js plugin would implement the
// same interface (urls.py / app router for Routes, {% include %} / imports for
// Refs) and register in Detect.
package framework

import (
	"os"
	"path/filepath"
	"regexp"
	"strings"
)

// Plugin is one framework's conventions.
type Plugin interface {
	// Name is the framework's display name ("rails").
	Name() string
	// Refs finds framework-level references to target — for Rails, the render
	// calls of a partial named by path or partial name. ok=false means target
	// isn't something this framework names (dispatch falls back to lexical
	// refs).
	Refs(root, target string) (res RefsResult, ok bool)
	// Routes returns the app's route table in match order (first match wins).
	Routes(root string) ([]Route, error)
	// Handler locates the code a route dispatches to.
	Handler(root string, r Route) Handler
}

// RefsResult is a framework reference search.
type RefsResult struct {
	Kind    string   // what the target is, e.g. "partial"
	Targets []string // the target's resolved names/files, e.g. shared/watch_photo (app/views/shared/_watch_photo.html.erb)
	Hits    []Hit
}

// Hit is one framework reference.
type Hit struct {
	File   string // relative to root
	Line   int    // 1-based
	Role   string // e.g. "render"
	Target string // which resolved target this hit names (when there are several)
	Text   string // the trimmed source line
}

// Route is one routing rule.
type Route struct {
	Verbs      []string // GET, POST, … ("*" for a mount)
	Path       string   // the pattern as the framework writes it: /photos/:id
	Controller string   // controller path, e.g. public/seo ("" when not a controller route)
	Action     string   // e.g. index
	Target     string   // non-controller endpoint: a redirect, a mounted app
	File       string   // defining file, relative to root
	Line       int      // defining line
	re         *regexp.Regexp
}

// Endpoint renders the route's destination: controller#action or its target.
func (r Route) Endpoint() string {
	if r.Controller != "" || r.Action != "" {
		return r.Controller + "#" + r.Action
	}
	return r.Target
}

// Matches reports whether a request path (no query string) hits this route.
func (r Route) Matches(path string) bool { return r.re != nil && r.re.MatchString(path) }

// Handler is where a route's code lives.
type Handler struct {
	Class     string   `json:"class,omitempty"`  // e.g. Public::SeoController
	File      string   `json:"file,omitempty"`   // relative to root; "" if not found on disk
	Symbol    string   `json:"symbol,omitempty"` // the action's name in File, when a def exists
	StartLine int      `json:"start,omitempty"`
	EndLine   int      `json:"end,omitempty"`
	Views     []string `json:"views,omitempty"` // templates an implicit render would use
}

// Detect returns the frameworks the repo at root uses.
func Detect(root string) []Plugin {
	var out []Plugin
	if isRails(root) {
		out = append(out, rails{})
	}
	return out
}

// NormalizeURL reduces a URL, or a log line's request target, to its path:
// the scheme and host, query string and fragment are dropped, a trailing
// slash is trimmed, and a leading slash is ensured.
func NormalizeURL(u string) string {
	if i := strings.Index(u, "://"); i >= 0 {
		u = u[i+3:]
		if j := strings.IndexByte(u, '/'); j >= 0 {
			u = u[j:]
		} else {
			u = "/"
		}
	}
	if i := strings.IndexAny(u, "?#"); i >= 0 {
		u = u[:i]
	}
	if !strings.HasPrefix(u, "/") {
		u = "/" + u
	}
	if len(u) > 1 {
		u = strings.TrimRight(u, "/")
	}
	return u
}

func exists(path string) bool {
	_, err := os.Stat(path)
	return err == nil
}

func rel(root, path string) string {
	if r, err := filepath.Rel(root, path); err == nil {
		return filepath.ToSlash(r)
	}
	return path
}

// MatchPath returns the routes a request hits, in table order — the first is
// the one the framework dispatches to. verb filters when non-empty.
func MatchPath(routes []Route, verb, url string) []Route {
	path := NormalizeURL(url)
	verb = strings.ToUpper(verb)
	var out []Route
	for _, r := range routes {
		if !r.Matches(path) {
			continue
		}
		if verb != "" && !hasVerb(r.Verbs, verb) {
			continue
		}
		out = append(out, r)
	}
	return out
}

func hasVerb(verbs []string, v string) bool {
	for _, x := range verbs {
		if x == v || x == "*" || (v == "HEAD" && x == "GET") {
			return true
		}
	}
	return false
}

// IsHandlerQuery reports whether q names a handler (controller#action, a
// controller class or file) rather than a URL.
func IsHandlerQuery(q string) bool {
	return strings.Contains(q, "#") || strings.HasSuffix(q, "Controller") ||
		strings.HasSuffix(q, "_controller") || strings.HasSuffix(q, "_controller.rb")
}

// MatchHandler returns the routes that dispatch to a handler: controller#action
// or a whole controller, written as a route writes it (public/seo#index), as a
// class (Public::SeoController#index), by its trailing segments (seo#index,
// SeoController), or as its file (app/controllers/public/seo_controller.rb).
// An empty controller (#index) matches the action in every controller.
func MatchHandler(routes []Route, q string) []Route {
	ctrl, action, _ := strings.Cut(q, "#")
	ctrl = strings.TrimPrefix(filepath.ToSlash(ctrl), "app/controllers/")
	ctrl = strings.TrimSuffix(ctrl, ".rb")
	ctrl = strings.TrimSuffix(ctrl, "_controller")
	ctrl = strings.TrimSuffix(ctrl, "Controller")
	ctrl = strings.Trim(strings.ReplaceAll(ctrl, "::", "/"), "/")
	if ctrl == "" && action == "" {
		return nil
	}
	var want []string
	if ctrl != "" {
		want = strings.Split(ctrl, "/")
	}
	var out []Route
	for _, r := range routes {
		if r.Controller == "" || (action != "" && r.Action != action) {
			continue
		}
		have := strings.Split(r.Controller, "/")
		if len(want) > len(have) {
			continue
		}
		ok := true
		for i := range want { // the query's segments match the route's trailing ones
			if foldName(want[len(want)-1-i]) != foldName(have[len(have)-1-i]) {
				ok = false
				break
			}
		}
		if ok {
			out = append(out, r)
		}
	}
	return out
}

// foldName compares Seo, seo and SEO alike, and admin_users with AdminUsers.
func foldName(s string) string {
	return strings.ToLower(strings.ReplaceAll(s, "_", ""))
}
