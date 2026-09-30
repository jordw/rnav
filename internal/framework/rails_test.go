package framework

import (
	"fmt"
	"path/filepath"
	"strings"
	"testing"
)

const fixture = "testdata/railsapp"

func railsPlugin(t *testing.T) (Plugin, string) {
	t.Helper()
	root, err := filepath.Abs(fixture)
	if err != nil {
		t.Fatal(err)
	}
	ps := Detect(root)
	if len(ps) != 1 || ps[0].Name() != "rails" {
		t.Fatalf("Detect(%s) = %v, want [rails]", fixture, ps)
	}
	return ps[0], root
}

func TestDetectNotRails(t *testing.T) {
	if ps := Detect(t.TempDir()); len(ps) != 0 {
		t.Fatalf("empty dir detected as %v", ps)
	}
}

func routeLines(rs []Route) []string {
	var out []string
	for _, r := range rs {
		out = append(out, fmt.Sprintf("%s %s %s :%d", strings.Join(r.Verbs, "|"), r.Path, r.Endpoint(), r.Line))
	}
	return out
}

func TestRailsRoutesTable(t *testing.T) {
	p, root := railsPlugin(t)
	rs, err := p.Routes(root)
	if err != nil {
		t.Fatal(err)
	}
	want := []string{
		"GET / home#index :2",
		"GET /p/*path public/seo#index :5",
		"GET /about pages#about :6",
		"GET|POST /search search#show :7",
		"GET /photos/search photos#search :8",
		"GET /photos photos#index :10",
		"POST /photos photos#create :10",
		"GET /photos/new photos#new :10",
		"GET /photos/:id photos#show :10",
		"GET /photos/:photo_id/comments comments#index :11",
		"POST /photos/:photo_id/comments comments#create :11",
		"GET /photos/:photo_id/comments/new comments#new :11",
		"GET /photos/:photo_id/comments/:id/edit comments#edit :11",
		"GET /photos/:photo_id/comments/:id comments#show :11",
		"PATCH|PUT /photos/:photo_id/comments/:id comments#update :11",
		"POST /photos/:id/like photos#like :13",
		"GET /photos/popular photos#popular :16",
		"GET /profile/edit profiles#edit :20",
		"GET /profile profiles#show :20",
		"PATCH|PUT /profile profiles#update :20",
		"GET /admin/users admin/users#index :23",
		"POST /admin/users admin/users#create :23",
		"GET /admin/users/new admin/users#new :23",
		"GET /admin/users/:id/edit admin/users#edit :23",
		"GET /admin/users/:id admin/users#show :23",
		"PATCH|PUT /admin/users/:id admin/users#update :23",
		"DELETE /admin/users/:id admin/users#destroy :23",
		"GET /admin/stats admin/dashboard#stats :24",
		"GET /faq public/pages#faq :28",
		"GET /api/status api/health#show :32",
		"* /sidekiq Sidekiq::Web :35",
		"GET /old redirect(…) :36",
	}
	got := routeLines(rs)
	if strings.Join(got, "\n") != strings.Join(want, "\n") {
		t.Errorf("routes:\n%s\nwant:\n%s", strings.Join(got, "\n"), strings.Join(want, "\n"))
	}
}

func TestRailsRouteMatching(t *testing.T) {
	p, root := railsPlugin(t)
	rs, _ := p.Routes(root)
	cases := []struct{ verb, url, want string }{
		{"", "/p/watches/rolex?f=js", "public/seo#index"},
		{"", "https://example.com/p/x", "public/seo#index"},
		{"", "/?f=js", "home#index"},
		{"", "/photos/42", "photos#show"},
		{"", "/photos/42.json", "photos#show"},
		{"", "/photos/search", "photos#search"}, // declared first, beats photos#show
		{"POST", "/photos/42/like", "photos#like"},
		{"DELETE", "/admin/users/7", "admin/users#destroy"},
		{"", "/sidekiq/queues/default", "Sidekiq::Web"},
		{"", "/api/status/", "api/health#show"},
	}
	for _, c := range cases {
		m := MatchPath(rs, c.verb, c.url)
		if len(m) == 0 || m[0].Endpoint() != c.want {
			t.Errorf("MatchPath(%q %q) = %v, want first %s", c.verb, c.url, routeLines(m), c.want)
		}
	}
	if m := MatchPath(rs, "", "/nope/deeper"); len(m) != 0 {
		t.Errorf("unrouted path matched %v", routeLines(m))
	}
}

func TestRailsMatchHandler(t *testing.T) {
	p, root := railsPlugin(t)
	rs, _ := p.Routes(root)
	for _, q := range []string{"public/seo#index", "Public::SeoController#index", "SeoController#index", "seo#index", "app/controllers/public/seo_controller.rb"} {
		m := MatchHandler(rs, q)
		if len(m) != 1 || m[0].Line != 5 {
			t.Errorf("MatchHandler(%q) = %v, want the /p/*path route", q, routeLines(m))
		}
	}
	if m := MatchHandler(rs, "Admin::UsersController"); len(m) != 7 {
		t.Errorf("Admin::UsersController: %d routes, want 7", len(m))
	}
	if m := MatchHandler(rs, "#show"); len(m) != 6 {
		t.Errorf("#show: %v, want 6 routes", routeLines(m))
	}
	h := p.Handler(root, m0(MatchHandler(rs, "seo#index")))
	if h.Class != "Public::SeoController" || h.File != "app/controllers/public/seo_controller.rb" || h.Symbol != "index" || h.StartLine != 3 || h.EndLine != 6 {
		t.Errorf("handler = %+v", h)
	}
	h = p.Handler(root, m0(MatchHandler(rs, "pages#about")))
	if h.File != "" || h.Class != "PagesController" {
		t.Errorf("missing controller handler = %+v", h)
	}
}

func m0(rs []Route) Route {
	if len(rs) == 0 {
		return Route{}
	}
	return rs[0]
}

func TestRailsPartialRefs(t *testing.T) {
	p, root := railsPlugin(t)
	want := []string{
		"app/controllers/public/seo_controller.rb:5",
		"app/views/photos/show.html.erb:2",
		"app/views/photos/show.html.erb:3",
		"app/views/public/seo/index.html.erb:1",
		"app/views/shared/_frame.html.erb:2", // relative render "watch_photo" from shared/
	}
	for _, target := range []string{
		"app/views/shared/_watch_photo.html.erb",
		"shared/watch_photo",
		"shared/_watch_photo",
	} {
		res, ok := p.Refs(root, target)
		if !ok {
			t.Fatalf("Refs(%q) not claimed", target)
		}
		var got []string
		for _, h := range res.Hits {
			got = append(got, fmt.Sprintf("%s:%d", h.File, h.Line))
		}
		if strings.Join(got, "\n") != strings.Join(want, "\n") {
			t.Errorf("Refs(%q):\n%s\nwant:\n%s", target, strings.Join(got, "\n"), strings.Join(want, "\n"))
		}
	}
	// A bare _name covers every partial of that name; photos/show's relative
	// render resolves to photos/watch_photo.
	res, _ := p.Refs(root, "_watch_photo")
	if len(res.Targets) != 2 || len(res.Hits) != 6 {
		t.Errorf("_watch_photo: targets %v, %d hits, want 2 targets / 6 hits", res.Targets, len(res.Hits))
	}
	for _, h := range res.Hits {
		if h.File == "app/views/photos/show.html.erb" && h.Line == 4 && h.Target != "photos/watch_photo" {
			t.Errorf("relative render resolved to %s", h.Target)
		}
	}
	for _, notPartial := range []string{"watch_photo", "Photo", "app/models/photo.rb:title", "nope/missing"} {
		if _, ok := p.Refs(root, notPartial); ok {
			t.Errorf("Refs(%q) claimed a non-partial target", notPartial)
		}
	}
}
