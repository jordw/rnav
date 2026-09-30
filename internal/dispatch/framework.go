package dispatch

import (
	"context"
	"fmt"
	"os"
	"strings"
	"text/tabwriter"

	"github.com/jordw/rnav/internal/codeindex/ondemand"
	"github.com/jordw/rnav/internal/framework"
)

// frameworkRefs answers refs for a target a detected framework names by
// convention rather than by identifier — a Rails partial, whose render sites
// spell it as a string. Returns false (printing nothing) when no framework
// claims the target, so runRefs falls through to lexical refs.
func frameworkRefs(root, target string, ballot, asJSON bool) bool {
	for _, p := range framework.Detect(root) {
		res, ok := p.Refs(root, target)
		if !ok {
			continue
		}
		od := ondemand.NewOnDemand(root)
		ctx := context.Background()
		many := len(res.Targets) > 1
		if asJSON {
			type cand struct {
				File   string `json:"file"`
				Line   int    `json:"line"`
				Symbol string `json:"symbol,omitempty"`
				Role   string `json:"role"`
				Where  string `json:"where,omitempty"`
				Target string `json:"target"`
				Text   string `json:"text"`
			}
			cands := []cand{}
			for _, h := range res.Hits {
				cands = append(cands, cand{h.File, h.Line, symName(ctx, od, h.File, h.Line), h.Role, where(h.File), h.Target, h.Text})
			}
			writeJSON(map[string]any{"name": target, "framework": p.Name(), "kind": res.Kind, "targets": res.Targets, "candidates": cands})
			return true
		}
		tw := tabwriter.NewWriter(os.Stdout, 0, 4, 2, ' ', 0)
		for i, h := range res.Hits {
			addr := fmt.Sprintf("%s:%d", h.File, h.Line)
			if s := symName(ctx, od, h.File, h.Line); s != "" {
				addr += " [" + s + "]"
			}
			tag := h.Role
			if w := where(h.File); w != "" {
				tag += "," + w
			}
			if many {
				tag += " → " + h.Target
			}
			if ballot {
				fmt.Fprintf(tw, "[%d] %s\tkind=%s role=%s\n", i, addr, p.Name(), tag)
				fmt.Fprintf(tw, "  %s\n", h.Text)
			} else {
				fmt.Fprintf(tw, "%s\t%s\t%s\n", addr, tag, h.Text)
			}
		}
		tw.Flush()
		fmt.Fprintf(os.Stderr, "\n%s %s %s: %d %s sites\n", p.Name(), res.Kind, strings.Join(res.Targets, ", "), len(res.Hits), rolesOf(res.Hits))
		return true
	}
	return false
}

func symName(ctx context.Context, od *ondemand.OnDemand, file string, line int) string {
	if s := enclosingSymbol(ctx, od, file, line); s != nil {
		return s.Name
	}
	return ""
}

func rolesOf(hs []framework.Hit) string {
	if len(hs) == 0 {
		return "render"
	}
	return hs[0].Role
}

// runRoute maps a URL to the route(s) it hits and the controller action that
// handles it, or a handler back to its routes. Bare, it lists the route table.
//
//	rnav route /p/watches?f=js                 URL → route line → action
//	rnav route POST /photos/1/like             a verb narrows the match
//	rnav route Public::SeoController#index     handler → routes (also seo#index,
//	                                           public/seo, a controller file)
func runRoute(args []string) {
	args, asJSON := takeFlag(args, "--json")
	var pos []string
	for _, a := range args {
		if strings.HasPrefix(a, "-") && a != "-" {
			fmt.Fprintf(os.Stderr, "rnav route: unknown flag %q\n", a)
			os.Exit(2)
		}
		pos = append(pos, a)
	}
	root := mustWd("route")
	var plug framework.Plugin
	for _, p := range framework.Detect(root) {
		plug = p
		break
	}
	if plug == nil {
		fmt.Fprintln(os.Stderr, "rnav route: no web framework detected here (Rails: config/routes.rb or a rails Gemfile); run from the app root")
		os.Exit(1)
	}
	routes, err := plug.Routes(root)
	if err != nil {
		fmt.Fprintln(os.Stderr, "rnav route:", err)
		os.Exit(1)
	}

	verb, query := "", ""
	switch len(pos) {
	case 0:
	case 1:
		query = pos[0]
	case 2:
		verb, query = pos[0], pos[1]
	default:
		fmt.Fprintln(os.Stderr, "rnav route: takes one URL path or controller#action (optionally preceded by a verb)")
		os.Exit(2)
	}

	var matched []framework.Route
	mode := "all"
	switch {
	case query == "":
		matched = routes
	case framework.IsHandlerQuery(query):
		mode = "handler"
		matched = framework.MatchHandler(routes, query)
	default:
		mode = "url"
		matched = framework.MatchPath(routes, verb, query)
	}

	if asJSON {
		type jroute struct {
			Verbs    []string          `json:"verbs"`
			Path     string            `json:"path"`
			Endpoint string            `json:"endpoint"`
			File     string            `json:"file"`
			Line     int               `json:"line"`
			Handler  framework.Handler `json:"handler"`
		}
		out := []jroute{}
		for _, r := range matched {
			out = append(out, jroute{r.Verbs, r.Path, r.Endpoint(), r.File, r.Line, plug.Handler(root, r)})
		}
		writeJSON(map[string]any{"framework": plug.Name(), "query": query, "routes": out})
		return
	}

	if len(matched) == 0 {
		switch mode {
		case "url":
			fmt.Fprintf(os.Stderr, "rnav route: no route matches %s (path %s) in %d routes — `rnav route` lists them\n", query, framework.NormalizeURL(query), len(routes))
		default:
			fmt.Fprintf(os.Stderr, "rnav route: no route dispatches to %s — `rnav route` lists the table\n", query)
		}
		os.Exit(1)
	}

	tw := tabwriter.NewWriter(os.Stdout, 0, 4, 2, ' ', 0)
	for _, r := range matched {
		fmt.Fprintf(tw, "%s\t%s\t%s\t%s:%d\n", strings.Join(r.Verbs, "|"), r.Path, r.Endpoint(), r.File, r.Line)
	}
	if mode == "all" {
		tw.Flush()
		fmt.Fprintf(os.Stderr, "\n%d routes (%s) — `rnav route <path|controller#action>` resolves one to its handler\n", len(routes), plug.Name())
		return
	}
	tw.Flush()

	// Handlers, once each: a URL match lists its dispatch target first.
	fmt.Println()
	seen := map[string]bool{}
	for _, r := range matched {
		if seen[r.Endpoint()] {
			continue
		}
		seen[r.Endpoint()] = true
		printHandler(root, plug, r)
	}
	if mode == "url" && len(matched) > 1 {
		fmt.Fprintf(os.Stderr, "\n%d routes match %s; %s dispatches to the first (%s:%d)\n", len(matched), framework.NormalizeURL(query), plug.Name(), matched[0].File, matched[0].Line)
	}
}

func printHandler(root string, plug framework.Plugin, r framework.Route) {
	if r.Controller == "" {
		fmt.Printf("%s → %s (not a controller action)\n", r.Path, r.Target)
		return
	}
	h := plug.Handler(root, r)
	switch {
	case h.Symbol != "":
		fmt.Printf("%s → rnav focus %s:%s    # %s#%s, lines %d-%d\n", r.Endpoint(), h.File, h.Symbol, h.Class, r.Action, h.StartLine, h.EndLine)
	case h.File != "":
		fmt.Printf("%s → %s has no `def %s` (inherited, or an implicit render) — rnav focus %s\n", r.Endpoint(), h.File, r.Action, h.File)
	default:
		fmt.Printf("%s → %s not found (expected app/controllers/%s_controller.rb)\n", r.Endpoint(), h.Class, r.Controller)
	}
	for _, v := range h.Views {
		fmt.Printf("    view: %s\n", v)
	}
}
