package dispatch

import (
	"context"
	"fmt"
	"io"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"github.com/jordw/rnav/internal/codeindex/ondemand"
)

const workflowYAML = `name: Deploy
on:
  push:
    branches: [main]
jobs:
  build:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4
      - name: Build image
        run: docker build .
  deploy:
    needs: build
    steps:
      - name: Verify rollout
        run: |
          kubectl rollout status deploy/app
      - name: Notify
        run: echo done
`

// captureOutput runs fn with stdout and stderr redirected, returning both.
func captureOutput(t *testing.T, fn func()) (stdout, stderr string) {
	t.Helper()
	oldOut, oldErr := os.Stdout, os.Stderr
	ro, wo, _ := os.Pipe()
	re, we, _ := os.Pipe()
	os.Stdout, os.Stderr = wo, we
	outC, errC := make(chan string), make(chan string)
	go func() { b, _ := io.ReadAll(ro); outC <- string(b) }()
	go func() { b, _ := io.ReadAll(re); errC <- string(b) }()
	defer func() { os.Stdout, os.Stderr = oldOut, oldErr }()
	fn()
	wo.Close()
	we.Close()
	return <-outC, <-errC
}

// scopedRepo writes a workflow into a temp repo and chdirs there, since focus
// targets are cwd-relative paths.
func scopedRepo(t *testing.T, name, src string) (*ondemand.OnDemand, string) {
	t.Helper()
	dir := t.TempDir()
	path := filepath.Join(dir, name)
	if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(path, []byte(src), 0o644); err != nil {
		t.Fatal(err)
	}
	t.Chdir(dir)
	od := ondemand.NewOnDemand(dir)
	return od, od.Root() // normalized: t.TempDir sits under a symlink on macOS
}

// A workflow step is addressable by its qualified path, by the quoted form it
// reads as in YAML, and by any unique trailing path — and the region printed
// is the step's block, not a drifting line range.
func TestFocusYAMLAddresses(t *testing.T) {
	const wf = ".github/workflows/deploy.yml"
	od, dir := scopedRepo(t, wf, workflowYAML)
	ctx := context.Background()

	for _, addr := range []string{
		`jobs.deploy.steps[Verify rollout]`,
		`jobs.deploy.steps["Verify rollout"]`,
		`jobs.deploy.steps['Verify rollout']`,
		`deploy.steps[Verify rollout]`,
		`Verify rollout`,
	} {
		var ok bool
		out, errOut := captureOutput(t, func() { ok = focusTarget(ctx, od, dir, wf+":"+addr, 0) })
		if !ok {
			t.Errorf("focus %s:%s failed: %s", wf, addr, errOut)
			continue
		}
		wantHead := wf + ":15-17  item jobs.deploy.steps[Verify rollout]\n"
		if !strings.HasPrefix(out, wantHead) || !strings.Contains(out, "kubectl rollout status") ||
			strings.Contains(out, "Notify") {
			t.Errorf("focus %s:%s printed\n%s\nwant header %q and only the step's block", wf, addr, out, wantHead)
		}
	}

	// A unique leaf resolves; a leaf shared by two jobs ballots instead of guessing.
	if out, _ := captureOutput(t, func() { focusTarget(ctx, od, dir, wf+":deploy", 0) }); !strings.HasPrefix(out, wf+":12-19  key jobs.deploy\n") {
		t.Errorf("focus %s:deploy printed\n%s", wf, out)
	}
	var ok bool
	_, errOut := captureOutput(t, func() { ok = focusTarget(ctx, od, dir, wf+":steps", 0) })
	if ok || !strings.Contains(errOut, "jobs.build.steps") || !strings.Contains(errOut, "jobs.deploy.steps") {
		t.Errorf("focus %s:steps = ok %v, stderr\n%s\nwant a ballot of both steps keys", wf, ok, errOut)
	}
}

// `focus deploy.yml` on a short workflow shows the source (under the outline
// floor) but lists the addresses, which the source never spells out; a long
// one prints the outline itself, one qualified name per row.
func TestFocusYAMLOutline(t *testing.T) {
	const wf = "deploy.yml"
	od, _ := scopedRepo(t, wf, workflowYAML)
	ctx := context.Background()

	out, errOut := captureOutput(t, func() { focusOutline(ctx, od, wf) })
	if !strings.Contains(out, "1\tname: Deploy") {
		t.Errorf("short file should render source, got\n%s", out)
	}
	for _, want := range []string{"addresses (rnav focus 'deploy.yml:<name>')", "item  jobs.deploy.steps[Verify rollout]"} {
		if !strings.Contains(errOut, want) {
			t.Errorf("short-file stderr missing %q:\n%s", want, errOut)
		}
	}

	var long strings.Builder
	long.WriteString(workflowYAML)
	long.WriteString("  lint:\n    steps:\n")
	for i := 0; i < 60; i++ {
		fmt.Fprintf(&long, "      - name: Check %d\n        run: make check-%d\n", i, i)
	}
	if err := os.WriteFile(wf, []byte(long.String()), 0o644); err != nil {
		t.Fatal(err)
	}
	out, _ = captureOutput(t, func() { focusOutline(ctx, od, wf) })
	for _, want := range []string{"key   jobs.deploy\n", "item  jobs.deploy.steps[Verify rollout]\n", "item  jobs.lint.steps[Check 59]\n"} {
		if !strings.Contains(out, want) {
			t.Errorf("long-file outline missing %q:\n%s", want, out)
		}
	}
	if strings.Contains(out, "kubectl") {
		t.Errorf("long-file outline should not render source:\n%s", out)
	}
}

func TestFocusERBAddresses(t *testing.T) {
	const view = "app/views/products/show.html.erb"
	src := "<% content_for :sidebar do %>\n" +
		"  <%= render \"shared/nav\" %>\n" +
		"<% end %>\n" +
		"<% @products.each do |product| %>\n" +
		"  <%= render product %>\n" +
		"<% end %>\n"
	od, dir := scopedRepo(t, view, src)
	ctx := context.Background()
	for addr, head := range map[string]string{
		"content_for:sidebar": view + ":1-3  section content_for:sidebar\n",
		"sidebar":             view + ":1-3  section content_for:sidebar\n",
		"@products.each":      view + ":4-6  block @products.each\n",
		"render:shared/nav":   view + ":2-2  render render:shared/nav\n",
	} {
		out, errOut := captureOutput(t, func() { focusTarget(ctx, od, dir, view+":"+addr, 0) })
		if !strings.HasPrefix(out, head) {
			t.Errorf("focus %s:%s printed %q (stderr %q), want header %q", view, addr, out, errOut, head)
		}
	}
}

// File-scoped names stay out of the repo-wide index: a YAML key must never
// compete with a code symbol of the same name in bare-name resolution.
func TestIndexExtractorSkipsFileScoped(t *testing.T) {
	ex := indexExtractor()
	if got := ex("deploy.yml", []byte(workflowYAML)); got != nil {
		t.Errorf("indexExtractor(deploy.yml) = %d symbols, want none", len(got))
	}
	if got := ex("x.go", []byte("package p\nfunc F() {}\n")); len(got) != 1 {
		t.Errorf("indexExtractor(x.go) = %d symbols, want 1", len(got))
	}
}

func TestShellAddr(t *testing.T) {
	cases := map[[2]string]string{
		{"a/deploy.yml", "jobs.deploy"}:                "a/deploy.yml:jobs.deploy",
		{"v.erb", "render:shared/nav"}:                 "v.erb:render:shared/nav",
		{"d.yml", "jobs.deploy.steps[Verify rollout]"}: "'d.yml:jobs.deploy.steps[Verify rollout]'",
		{"d.yml", "steps[it's]"}:                       `'d.yml:steps[it'\''s]'`,
	}
	for in, want := range cases {
		if got := shellAddr(in[0], in[1]); got != want {
			t.Errorf("shellAddr(%q, %q) = %s, want %s", in[0], in[1], got, want)
		}
	}
}
