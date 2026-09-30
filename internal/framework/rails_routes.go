package framework

import (
	"os"
	"path/filepath"
	"regexp"
	"strings"
)

// Routes reads config/routes.rb lexically — no Ruby is evaluated — into the
// route table Rails would build, in declaration (= match) order.
//
// Understood: get/post/put/patch/delete/match (path + to:/controller:/action:,
// the 'path' => 'c#a' rocket, via:, on: :member|:collection), root, resources
// and resource (the REST actions, only:/except:, path:/controller:/module:/
// param:, nesting, member/collection blocks), namespace, scope (path, module:,
// path:, controller:), controller blocks, and mount (=> '/path' or at:). Any
// other `do` block (constraints, defaults, concern, if) is transparent.
//
// Not understood: concerns: expansion, draw(:file) splits, routes built in
// loops or from variables, and constraints (a constrained route still
// matches here). The table is a lexical reading; the route line it prints is
// the thing to check.
func (rails) Routes(root string) ([]Route, error) {
	file := filepath.Join(root, "config", "routes.rb")
	src, err := os.ReadFile(file)
	if err != nil {
		return nil, err
	}
	return parseRoutes(string(src), rel(root, file)), nil
}

type rtFrame struct {
	path       string // prefix for routes declared in this block
	module     string // controller module prefix, "admin/"
	controller string // default controller (resources, controller block)
	member     string // resources: member path /photos/:id
	collection string // resources: collection path /photos
}

type rtok struct {
	kind byte // 'q' string, 's' symbol, 'l' label, 'w' word/const chain, 'W' %i/%w words, 'p' punct, 'n' newline
	text string
	line int
}

type rval struct {
	kind byte // 'q' 's' 'w' (plain), 'a' list, 'c' call, 0 none
	s    string
	list []string
}

func (v rval) str() string {
	if v.kind == 'q' || v.kind == 's' || v.kind == 'w' {
		return v.s
	}
	return ""
}

func (v rval) strs() []string {
	if v.kind == 'a' {
		return v.list
	}
	if s := v.str(); s != "" {
		return []string{s}
	}
	return nil
}

func parseRoutes(src, file string) []Route {
	var out []Route
	stack := []rtFrame{{}}
	for _, st := range routeStatements(src) {
		top := stack[len(stack)-1]
		head := st[0]
		opens := false
		for _, t := range st {
			if t.kind == 'w' && t.text == "do" {
				opens = true
			}
		}
		if head.kind == 'w' && head.text == "end" {
			if len(stack) > 1 {
				stack = stack[:len(stack)-1]
			}
			continue
		}
		if head.kind != 'w' {
			continue
		}
		pos, kw, rockets := routeArgs(st[1:])
		emit := func(verbs []string, path, controller, action, target string) {
			r := Route{Verbs: verbs, Path: path, Controller: controller, Action: action, Target: target, File: file, Line: head.line}
			r.re = routeRegexp(path, target != "" && verbs[0] == "*")
			out = append(out, r)
		}
		child := top // the frame a block opened by this statement gets
		switch head.text {
		case "if", "unless", "case", "begin", "while", "until":
			opens = true
		case "namespace":
			name := first(pos).str()
			p, m := name, name
			if v := kw["path"].str(); v != "" {
				p = v
			}
			if v, ok := kw["module"]; ok {
				m = v.str()
			}
			child = rtFrame{path: joinPath(top.path, p), module: joinModule(top.module, m)}
		case "scope":
			p := first(pos).str()
			if v := kw["path"].str(); v != "" {
				p = v
			}
			child = rtFrame{path: joinPath(top.path, p), module: top.module}
			if v := kw["module"].str(); v != "" {
				child.module = joinModule(top.module, v)
			}
			if v := kw["controller"].str(); v != "" {
				child.controller = child.module + v
			}
		case "controller":
			child.controller = top.module + first(pos).str()
		case "member", "collection":
			if top.member != "" {
				child = top
				child.path = top.member
				if head.text == "collection" {
					child.path = top.collection
				}
			}
		case "resources", "resource":
			singular := head.text == "resource"
			for _, name := range pos {
				n := name.str()
				if n == "" {
					continue
				}
				child = resourceFrame(top, n, kw, singular)
				for _, a := range restActions(singular, kw) {
					p := child.member
					switch a.at {
					case "collection":
						p = child.collection
					}
					emit(a.verbs, p+a.suffix, child.controller, a.action, "")
				}
			}
		case "root":
			to := first(pos).str()
			if v := kw["to"].str(); v != "" {
				to = v
			}
			c, a := splitTo(to, top)
			if v := kw["controller"].str(); v != "" {
				c = top.module + v
			}
			if v := kw["action"].str(); v != "" {
				a = v
			}
			emit([]string{"GET"}, joinPath(top.path, ""), c, a, "")
		case "mount":
			target, at := "", kw["at"].str()
			if len(rockets) > 0 {
				target, at = rockets[0][0].str(), rockets[0][1].str()
			} else {
				target = first(pos).str()
			}
			emit([]string{"*"}, joinPath(top.path, at), "", "", target)
		case "get", "post", "put", "patch", "delete", "match":
			seg, to := first(pos), rval{}
			if len(rockets) > 0 { // get 'about' => 'pages#about'
				seg, to = rockets[0][0], rockets[0][1]
			}
			if v, ok := kw["to"]; ok {
				to = v
			}
			base := top.path
			switch kw["on"].str() {
			case "member":
				if top.member != "" {
					base = top.member
				}
			case "collection":
				if top.collection != "" {
					base = top.collection
				}
			}
			path := joinPath(base, seg.str())
			verbs := []string{strings.ToUpper(head.text)}
			if head.text == "match" {
				verbs = nil
				for _, v := range kw["via"].strs() {
					verbs = append(verbs, strings.ToUpper(v))
				}
				if len(verbs) == 0 || verbs[0] == "ALL" {
					verbs = []string{"*"}
				}
			}
			var c, a, target string
			switch to.kind {
			case 'c', 'w':
				target = to.s // redirect(…), a Rack app
			default:
				c, a = splitTo(to.str(), top)
			}
			if v := kw["controller"].str(); v != "" {
				c = top.module + v
			}
			if v := kw["action"].str(); v != "" {
				a = v
			}
			if target == "" && a == "" {
				// get :popular inside resources; get 'photos/search' → photos#search.
				s := strings.Trim(seg.str(), "/")
				if top.controller != "" && c == "" {
					c, a = top.controller, lastSeg(s)
				} else if i := strings.LastIndexByte(s, '/'); i > 0 && !strings.ContainsAny(s, ":*(") {
					c, a = top.module+s[:i], s[i+1:]
				} else {
					a = s
				}
			}
			if c == "" && a != "" && target == "" {
				c = top.controller
			}
			if target != "" {
				emit(verbs, path, "", "", target)
			} else {
				emit(verbs, path, c, a, "")
			}
		}
		if opens {
			stack = append(stack, child)
		}
	}
	return out
}

func first(vs []rval) rval {
	if len(vs) == 0 {
		return rval{}
	}
	return vs[0]
}

func lastSeg(s string) string {
	if i := strings.LastIndexByte(s, '/'); i >= 0 {
		return s[i+1:]
	}
	return s
}

// splitTo reads a to: 'controller#action' target within frame f. A bare
// 'action' uses the frame's controller.
func splitTo(to string, f rtFrame) (controller, action string) {
	if to == "" {
		return "", ""
	}
	c, a, ok := strings.Cut(to, "#")
	if !ok {
		return f.controller, to
	}
	if c == "" {
		return f.controller, a
	}
	return f.module + c, a
}

func joinPath(prefix, seg string) string {
	seg = strings.Trim(seg, "/")
	p := strings.TrimRight(prefix, "/")
	if seg != "" {
		p += "/" + seg
	}
	if p == "" {
		return "/"
	}
	return p
}

func joinModule(prefix, m string) string {
	m = strings.Trim(m, "/")
	if m == "" {
		return prefix
	}
	return prefix + m + "/"
}

// resourceFrame is the block frame of `resources :name` / `resource :name`.
func resourceFrame(top rtFrame, name string, kw map[string]rval, singular bool) rtFrame {
	seg := name
	if v := kw["path"].str(); v != "" {
		seg = v
	}
	module := top.module
	if v := kw["module"].str(); v != "" {
		module = joinModule(top.module, v)
	}
	controller := name
	if singular {
		controller = pluralize(name)
	}
	if v := kw["controller"].str(); v != "" {
		controller = v
	}
	base := top.path
	coll := joinPath(base, seg)
	f := rtFrame{module: top.module, controller: module + controller, collection: coll, member: coll, path: coll}
	if !singular {
		param := "id"
		if v := kw["param"].str(); v != "" {
			param = v
		}
		f.member = coll + "/:" + param
		f.path = coll + "/:" + singularize(name) + "_" + param
	}
	return f
}

type restAction struct {
	action string
	verbs  []string
	at     string // "collection" or "member"
	suffix string
}

func restActions(singular bool, kw map[string]rval) []restAction {
	all := []restAction{
		{"index", []string{"GET"}, "collection", ""},
		{"create", []string{"POST"}, "collection", ""},
		{"new", []string{"GET"}, "collection", "/new"},
		{"edit", []string{"GET"}, "member", "/edit"},
		{"show", []string{"GET"}, "member", ""},
		{"update", []string{"PATCH", "PUT"}, "member", ""},
		{"destroy", []string{"DELETE"}, "member", ""},
	}
	if singular {
		all = all[1:] // a singular resource has no index
	}
	keep := func(a string) bool { return true }
	if only, ok := kw["only"]; ok {
		set := map[string]bool{}
		for _, s := range only.strs() {
			set[s] = true
		}
		keep = func(a string) bool { return set[a] }
	} else if except, ok := kw["except"]; ok {
		set := map[string]bool{}
		for _, s := range except.strs() {
			set[s] = true
		}
		keep = func(a string) bool { return !set[a] }
	}
	var out []restAction
	for _, a := range all {
		if keep(a.action) {
			out = append(out, a)
		}
	}
	return out
}

// pluralize/singularize cover the regular English forms Rails' inflector
// handles for resource names; irregular words (person/people) are not.
func pluralize(s string) string {
	switch {
	case strings.HasSuffix(s, "y") && len(s) > 1 && !strings.ContainsRune("aeiou", rune(s[len(s)-2])):
		return s[:len(s)-1] + "ies"
	case strings.HasSuffix(s, "s"), strings.HasSuffix(s, "x"), strings.HasSuffix(s, "ch"), strings.HasSuffix(s, "sh"):
		return s + "es"
	}
	return s + "s"
}

func singularize(s string) string {
	switch {
	case strings.HasSuffix(s, "ies"):
		return s[:len(s)-3] + "y"
	case strings.HasSuffix(s, "sses"), strings.HasSuffix(s, "xes"), strings.HasSuffix(s, "ches"), strings.HasSuffix(s, "shes"):
		return s[:len(s)-2]
	case strings.HasSuffix(s, "s") && !strings.HasSuffix(s, "ss"):
		return s[:len(s)-1]
	}
	return s
}

// routeRegexp compiles a Rails path pattern: :seg matches one segment, *glob
// the rest, (…) is optional, and every route but a mount takes the implicit
// (.:format). A mount matches its path and anything under it.
func routeRegexp(path string, mount bool) *regexp.Regexp {
	var b strings.Builder
	b.WriteString("^")
	for i := 0; i < len(path); i++ {
		c := path[i]
		switch {
		case c == ':' || c == '*':
			j := i + 1
			for j < len(path) && (isWordByte(path[j])) {
				j++
			}
			if c == ':' {
				b.WriteString(`[^/.]+`)
			} else {
				b.WriteString(`.+`)
			}
			i = j - 1
		case c == '(':
			b.WriteString("(?:")
		case c == ')':
			b.WriteString(")?")
		default:
			b.WriteString(regexp.QuoteMeta(string(c)))
		}
	}
	if mount {
		if path == "/" {
			b.WriteString(".*")
		} else {
			b.WriteString(`(?:/.*)?`)
		}
	} else {
		b.WriteString(`(?:\.[^/.]+)?`)
	}
	b.WriteString("$")
	re, err := regexp.Compile(b.String())
	if err != nil {
		return nil
	}
	return re
}

func isWordByte(c byte) bool {
	return c == '_' || c >= 'a' && c <= 'z' || c >= 'A' && c <= 'Z' || c >= '0' && c <= '9'
}

// routeArgs splits a call's arguments at top-level commas into positional
// values, keyword options (label: v, or :key => v) and rocket pairs
// ('path' => 'c#a', App => '/at').
func routeArgs(toks []rtok) (pos []rval, kw map[string]rval, rockets [][2]rval) {
	kw = map[string]rval{}
	// Drop the call's own parentheses and everything from a trailing `do`.
	for i, t := range toks {
		if t.kind == 'w' && t.text == "do" {
			toks = toks[:i]
			break
		}
	}
	if len(toks) > 0 && toks[0].text == "(" && toks[0].kind == 'p' {
		if j := matchClose(toks, 0); j > 0 {
			toks = toks[1:j]
		}
	}
	for _, seg := range splitTop(toks) {
		if len(seg) == 0 {
			continue
		}
		if seg[0].kind == 'l' {
			kw[seg[0].text] = routeValue(seg[1:])
			continue
		}
		if i := indexTop(seg, "=>"); i > 0 {
			k, v := routeValue(seg[:i]), routeValue(seg[i+1:])
			if k.kind == 's' {
				kw[k.s] = v
			} else {
				rockets = append(rockets, [2]rval{k, v})
			}
			continue
		}
		pos = append(pos, routeValue(seg))
	}
	return pos, kw, rockets
}

func routeValue(seg []rtok) rval {
	if len(seg) == 0 {
		return rval{}
	}
	t := seg[0]
	switch t.kind {
	case 'q', 's':
		return rval{kind: t.kind, s: t.text}
	case 'W':
		return rval{kind: 'a', list: strings.Fields(t.text)}
	case 'w':
		if len(seg) > 1 && seg[1].text == "(" {
			return rval{kind: 'c', s: t.text + "(…)"}
		}
		return rval{kind: 'w', s: t.text}
	case 'p':
		if t.text == "[" {
			v := rval{kind: 'a'}
			for _, x := range seg[1:] {
				if x.kind == 'q' || x.kind == 's' {
					v.list = append(v.list, x.text)
				}
			}
			return v
		}
	}
	return rval{}
}

func matchClose(toks []rtok, i int) int {
	depth := 0
	for j := i; j < len(toks); j++ {
		if toks[j].kind != 'p' {
			continue
		}
		switch toks[j].text {
		case "(", "[", "{":
			depth++
		case ")", "]", "}":
			depth--
			if depth == 0 {
				return j
			}
		}
	}
	return -1
}

func splitTop(toks []rtok) [][]rtok {
	var out [][]rtok
	depth, start := 0, 0
	for i, t := range toks {
		if t.kind != 'p' {
			continue
		}
		switch t.text {
		case "(", "[", "{":
			depth++
		case ")", "]", "}":
			depth--
		case ",":
			if depth == 0 {
				out = append(out, toks[start:i])
				start = i + 1
			}
		}
	}
	return append(out, toks[start:])
}

func indexTop(toks []rtok, p string) int {
	depth := 0
	for i, t := range toks {
		if t.kind != 'p' {
			continue
		}
		switch t.text {
		case "(", "[", "{":
			depth++
		case ")", "]", "}":
			depth--
		default:
			if depth == 0 && t.text == p {
				return i
			}
		}
	}
	return -1
}

// routeStatements tokenizes routes.rb into statements: token runs ended by a
// newline or `;` outside brackets and not after a continuation (`,` `=>` `\`).
func routeStatements(src string) [][]rtok {
	var out [][]rtok
	var cur []rtok
	depth, line := 0, 1
	cont := false
	flush := func() {
		if len(cur) > 0 {
			out = append(out, cur)
			cur = nil
		}
	}
	for i := 0; i < len(src); {
		c := src[i]
		switch {
		case c == '\n':
			line++
			i++
			if depth == 0 && !cont {
				flush()
			}
			continue
		case c == ';' && depth == 0:
			flush()
			i++
			continue
		case c == ' ' || c == '\t' || c == '\r':
			i++
			continue
		case c == '\\' && i+1 < len(src) && src[i+1] == '\n':
			i++
			continue
		case c == '#':
			for i < len(src) && src[i] != '\n' {
				i++
			}
			continue
		}
		cont = false
		switch {
		case c == '"' || c == '\'':
			j := i + 1
			for j < len(src) && src[j] != c {
				if src[j] == '\\' {
					j++
				} else if src[j] == '\n' {
					line++
				}
				j++
			}
			text := src[i+1 : min(j, len(src))]
			i = j + 1
			k := byte('q')
			if i < len(src) && src[i] == ':' && (i+1 >= len(src) || src[i+1] != ':') {
				k = 'l'
				i++
				cont = true
			}
			cur = append(cur, rtok{k, text, line})
		case c == ':' && i+1 < len(src) && (isWordByte(src[i+1]) || src[i+1] == '"' || src[i+1] == '\''):
			if q := src[i+1]; q == '"' || q == '\'' {
				j := strings.IndexByte(src[i+2:], q)
				if j < 0 {
					j = len(src) - i - 2
				}
				cur = append(cur, rtok{'s', src[i+2 : i+2+j], line})
				i += j + 3
				continue
			}
			j := i + 1
			for j < len(src) && isWordByte(src[j]) {
				j++
			}
			cur = append(cur, rtok{'s', src[i+1 : j], line})
			i = j
		case c == '%' && i+2 < len(src) && (src[i+1] == 'i' || src[i+1] == 'w') && strings.IndexByte("[({<", src[i+2]) >= 0:
			closer := map[byte]byte{'[': ']', '(': ')', '{': '}', '<': '>'}[src[i+2]]
			j := strings.IndexByte(src[i+3:], closer)
			if j < 0 {
				j = len(src) - i - 3
			}
			cur = append(cur, rtok{'W', src[i+3 : i+3+j], line})
			line += strings.Count(src[i+3:i+3+j], "\n")
			i += j + 4
		case isWordByte(c):
			j := i
			for j < len(src) {
				if isWordByte(src[j]) || src[j] == '?' || src[j] == '!' {
					j++
				} else if src[j] == ':' && j+2 < len(src) && src[j+1] == ':' && isWordByte(src[j+2]) {
					j += 2
				} else if src[j] == '.' && j+1 < len(src) && isWordByte(src[j+1]) {
					j++
				} else {
					break
				}
			}
			w := src[i:j]
			i = j
			if i < len(src) && src[i] == ':' && (i+1 >= len(src) || src[i+1] != ':') {
				cur = append(cur, rtok{'l', w, line})
				i++
				cont = true
				continue
			}
			cur = append(cur, rtok{'w', w, line})
		case c == '(' || c == '[' || c == '{':
			depth++
			cur = append(cur, rtok{'p', string(c), line})
			i++
		case c == ')' || c == ']' || c == '}':
			if depth > 0 {
				depth--
			}
			cur = append(cur, rtok{'p', string(c), line})
			i++
		case c == '=' && i+1 < len(src) && src[i+1] == '>':
			cur = append(cur, rtok{'p', "=>", line})
			i += 2
			cont = true
		case c == ',':
			cur = append(cur, rtok{'p', ",", line})
			i++
			cont = true
		default:
			i++
		}
	}
	flush()
	return out
}
