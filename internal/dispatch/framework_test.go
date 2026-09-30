package dispatch

import (
	"path/filepath"
	"strings"
	"testing"
)

func railsFixture(t *testing.T) string {
	t.Helper()
	root, err := filepath.Abs("../framework/testdata/railsapp")
	if err != nil {
		t.Fatal(err)
	}
	t.Chdir(root)
	return root
}

// A URL from a log resolves to its route line and a focus-ready action address.
func TestRouteURLToAction(t *testing.T) {
	railsFixture(t)
	out, _ := captureOutput(t, func() { runRoute([]string{"/p/watches/rolex?f=js"}) })
	for _, want := range []string{
		"GET  /p/*path  public/seo#index  config/routes.rb:5",
		"rnav focus app/controllers/public/seo_controller.rb:index",
		"Public::SeoController#index, lines 3-6",
		"view: app/views/public/seo/index.html.erb",
	} {
		if !strings.Contains(out, want) {
			t.Errorf("route output lacks %q:\n%s", want, out)
		}
	}
}

func TestRouteHandlerToRoutes(t *testing.T) {
	railsFixture(t)
	out, _ := captureOutput(t, func() { runRoute([]string{"Admin::UsersController#destroy"}) })
	if !strings.Contains(out, "DELETE  /admin/users/:id  admin/users#destroy  config/routes.rb:23") ||
		!strings.Contains(out, "has no `def destroy`") {
		t.Errorf("reverse route output:\n%s", out)
	}
}

func TestRefsPartial(t *testing.T) {
	root := railsFixture(t)
	var handled bool
	out, errOut := captureOutput(t, func() {
		handled = frameworkRefs(root, "app/views/shared/_watch_photo.html.erb", false, false)
	})
	if !handled {
		t.Fatal("partial target not claimed by the rails plugin")
	}
	if n := strings.Count(out, "\n"); n != 5 {
		t.Errorf("want 5 render sites, got %d:\n%s", n, out)
	}
	if !strings.Contains(out, "app/views/shared/_frame.html.erb:2") || !strings.Contains(errOut, "rails partial shared/watch_photo") {
		t.Errorf("partial refs:\n%s\n%s", out, errOut)
	}
	if frameworkRefs(root, "recent", false, false) {
		t.Error("a plain symbol was claimed as a framework target")
	}
}
